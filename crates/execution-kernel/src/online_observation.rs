// SPDX-License-Identifier: AGPL-3.0-only

//! One contained, read-only observation over the existing recognition owners.

use crate::codes::{ExecutionKernelCode, ExecutionKernelLocation};
use crate::{
    ContainedTaskCode, ContainedTaskError, DriveNavigationClick, DriveSemanticInput,
    ExternallyVerifiedBundle, drive_rect_center, lab_scene_on_base, lab_scene_under,
};
use actingcommand_contract::codes::{ContractLocation, PageProjectionCode};
use actingcommand_contract::outcome::{Code, Location, Outcome};
use actingcommand_contract::page_projection::{
    self as projection, ActionKey, ElementInput, ElementResolution, ElementRole, FieldInput,
    FrameIdentity, Geometry, MissingTarget, NotEvaluatedReason, PageProjection, Privacy,
    ProjectionInput,
};
use actingcommand_contract::{
    CaptureInsets, DisplayMapKind, MAX_OBSERVATION_FRAMES, MAX_OBSERVATION_SERIES_FRAMES,
    ObservationFacts, ObservationFramePlan, ObservationSeriesPlan, PageObservationStatus,
    PpocrDiagnostics, RealtimeBox, RealtimeClick, RealtimeTargetBox, RuntimeContractResult,
    StandardPackDisplayLayout,
};
use actingcommand_display_adapter::{
    DisplayCode, DisplayMap, DisplayMapUnresolved, Rect as DisplayRect, RegionClass,
};
use actingcommand_page_detector::{PageDetector, PageTargetEvaluation, PageTargetRole};
use actingcommand_recognition::Scene;
use actingcommand_recognition_pack::{
    CandidateLayout, CandidateProjectionFailure, PackRect, RecognitionEvaluator, RecognitionTarget,
    TargetEvaluation, TargetKind, TemplateAllowance, VisionProvider,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub struct OnlineObservationError {
    code: Code,
    stage: Location,
    cause: String,
    ppocr_diagnostics: PpocrDiagnostics,
    /// Workflow #392 DA-5ab: the outcome with the values its code declares, for a frame the
    /// display map refuses (`display_map_unresolved` with its `display_problem`, its `stage` and
    /// the frame's and the base's sizes); `None` for every other failure.
    values: Option<Box<Outcome>>,
}
impl std::fmt::Debug for OnlineObservationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}
impl OnlineObservationError {
    fn new(code: Code, stage: Location, cause: impl ToString) -> Self {
        Self {
            code,
            stage,
            cause: cause.to_string(),
            ppocr_diagnostics: Vec::new(),
            values: None,
        }
    }

    /// Workflow #392 DA-5ab: a frame of the observation the frame gate refuses, with the run's
    /// code for it and the values that code carries, at the frame's decoding.
    fn frame_refused(error: &ContainedTaskError) -> Self {
        let code = match error.code() {
            ContainedTaskCode::Registered(code) => code,
            ContainedTaskCode::Host { .. } => ExecutionKernelCode::ObservationFrameInvalid.code(),
        };
        let mut refused = Self::new(
            code,
            ExecutionKernelLocation::DecodeObservationFrame.location(),
            "the frame does not map onto the package's base",
        );
        if error.has_values() {
            refused.values = Some(Box::new(error.outcome()));
        }
        refused
    }

    /// Workflow #392 DA-2b-C1: a declared box of the projection (a non-template target's `click`,
    /// an element's own box) that the frame's map refuses to place on its scale frame:
    /// `display_map_unresolved` with the map's values, at the projection.
    fn declared_box_refused(refused: DisplayMapUnresolved) -> Self {
        let mut error = Self::new(
            DisplayCode::MapUnresolved.code(),
            ExecutionKernelLocation::ProjectObservation.location(),
            "a declared box does not map onto the scale frame",
        );
        error.values = Some(Box::new(refused.outcome()));
        error
    }

    pub const fn code(&self) -> Code {
        self.code
    }
    pub const fn stage(&self) -> Location {
        self.stage
    }
    pub fn cause(&self) -> &str {
        &self.cause
    }

    /// Workflow #392 DA-5ab: the outcome with its values, when the failure carries them.
    pub fn values(&self) -> Option<&Outcome> {
        self.values.as_deref()
    }

    pub fn ppocr_diagnostics(&self) -> &PpocrDiagnostics {
        &self.ppocr_diagnostics
    }

    pub fn with_ppocr_diagnostics(mut self, diagnostics: PpocrDiagnostics) -> Self {
        self.ppocr_diagnostics.extend(diagnostics);
        self
    }
}
impl std::fmt::Display for OnlineObservationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} during {}", self.code, self.stage)
    }
}
impl std::error::Error for OnlineObservationError {}

struct ObservationElement {
    action: ActionKey,
    purpose: String,
    source: String,
    input: DriveNavigationClick,
    /// Workflow #522 S4d (`contracts/display-adapter.md` section 11): the anchor the element's own
    /// click declares for its box or point (`display_anchor`), which its declared box is placed and
    /// pressed with on a translation; `None` without one, and for an element that follows a target.
    display_anchor: Option<actingcommand_contract::DisplayAnchor>,
}

pub struct PreparedPageObservation {
    bundle: ExternallyVerifiedBundle,
    elements: Vec<ObservationElement>,
    targets: Vec<String>,
    frame_plan: ObservationFramePlan,
    series_plan: ObservationSeriesPlan,
    /// #479 TPL-ALLOW: the template allowance of the instance whose frames the observation reads
    /// ([`Self::with_template_allowance`]); none by default.
    template_allowance: TemplateAllowance,
    /// Workflow #392 DA-V: the template variants of the instance whose frames the observation
    /// reads, in order ([`Self::with_template_variants`]); none by default.
    template_variants: Vec<String>,
    /// Workflow #392 RM-1: whether a template that did not reach its bar on a frame the gate
    /// resampled is compared once more, both sides smoothed ([`Self::with_smoothed_retry`]); on by
    /// default, as the admitted evaluator is.
    smoothed_retry: bool,
    /// Workflow #392 DA-2b-C1: the game the package's control names, whose standard-pack root a
    /// run's preparation reads its display declaration from.
    game: String,
    /// Workflow #392 DA-2b-C1: the display layout rule a run of the instance whose frames the
    /// observation reads maps them under ([`Self::with_display_layout`]); none by default.
    display_layout: Option<StandardPackDisplayLayout>,
    /// Workflow #392 DA-2b-C1 fix round 1: the safe area's insets its frames, read back from their
    /// pictures, take under that rule ([`Self::with_display_layout`]); none by default.
    safe_insets: Option<CaptureInsets>,
}

/// #411 Lab L5: what an online observation is for. `observe` inspects the page and projects the
/// matched page's candidate layouts as before; a Lab `do`'s before, after and arrival
/// observations are page observations, which, like the kernel's page waits and guards, do not
/// project a layout that needs more than one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationMode {
    Inspect,
    Page,
}

/// #411 Lab L5: the frames one online observation of `evaluator`'s package takes, its target
/// consensus's frame count and interval (unscaled): the host captures them and the Lab's client
/// allows for them. One frame without target consensus.
pub fn observation_frame_plan(
    evaluator: &RecognitionEvaluator,
) -> Result<ObservationFramePlan, OnlineObservationError> {
    ObservationFramePlan::new(
        evaluator.target_sample_frames(),
        evaluator.target_sample_interval_ms(),
    )
    .ok_or_else(|| {
        OnlineObservationError::new(
            ExecutionKernelCode::ObservationResourcesInvalid.code(),
            ExecutionKernelLocation::LoadObservationResources.location(),
            "target consensus frame count out of range",
        )
    })
}

/// #411 Lab L5b: where an `observe` takes the further page transactions of its page's candidate
/// layout series. The host supplies it; the kernel decides what is taken and when.
pub trait ObservationFrameSource {
    /// Why the source took no transaction; the observation ends with it at once.
    type Error;

    /// Captures one further page transaction of the observation: the frames its package's
    /// target consensus needs ([`PreparedPageObservation::frame_plan`]), PNG-encoded, oldest
    /// first, the last its current frame.
    fn capture(&mut self) -> Result<Vec<Vec<u8>>, Self::Error>;

    /// Waits `ms` milliseconds, a layout's declared interval, before its next transaction.
    fn pause(&mut self, ms: u64);
}

/// #411 Lab L5b: why an observation that takes candidate layout series ended without an answer.
#[derive(Debug)]
pub enum ObservationSeriesError<E> {
    /// The observation failed as [`PreparedPageObservation::evaluate_frames`] fails.
    Observation(OnlineObservationError),
    /// The frame source took no transaction; the PP-OCR reports of the evaluations made before
    /// travel with its error.
    Source {
        error: E,
        ppocr_diagnostics: PpocrDiagnostics,
    },
}

impl<E> From<OnlineObservationError> for ObservationSeriesError<E> {
    fn from(error: OnlineObservationError) -> Self {
        Self::Observation(error)
    }
}

/// The source of an observation that takes no series.
enum NoFrameSource {}

impl ObservationFrameSource for NoFrameSource {
    type Error = std::convert::Infallible;

    fn capture(&mut self) -> Result<Vec<Vec<u8>>, Self::Error> {
        match *self {}
    }

    fn pause(&mut self, _ms: u64) {
        match *self {}
    }
}

/// #411 Lab L5b: the candidate layouts of `page_id` whose series an `observe` takes, in catalog
/// order, with the frames the observation then takes. Its transactions take `transaction`
/// frames; a layout that needs F_l > 1 frames gets its series, F_l - 1 further transactions,
/// while the whole series still fits [`MAX_OBSERVATION_SERIES_FRAMES`] after the observation's
/// own transaction and the series admitted before it, and a later layout is still tried. Each
/// admitted series counts whole, so which layouts get one depends on the package alone.
fn admitted_series<'a>(
    evaluator: &'a RecognitionEvaluator,
    page_id: &str,
    transaction: usize,
) -> (Vec<&'a CandidateLayout>, usize) {
    let mut taken = transaction;
    let mut admitted = Vec::new();
    for layout in evaluator
        .pack()
        .candidate_layouts
        .iter()
        .filter(|layout| layout.page_id == page_id && layout.required_frames() > 1)
    {
        let series = (layout.required_frames() - 1).saturating_mul(transaction);
        if taken.saturating_add(series) <= MAX_OBSERVATION_SERIES_FRAMES {
            taken += series;
            admitted.push(layout);
        }
    }
    (admitted, taken)
}

/// #411 Lab L5b: the most frames and the longest waits one `observe` of the package takes over
/// its pages: its transaction (`transaction`) and, on each page, the series [`admitted_series`]
/// admits, each further transaction the layout's interval after the frame before it.
fn observation_series_plan(
    evaluator: &RecognitionEvaluator,
    detector: &PageDetector,
    transaction: ObservationFramePlan,
) -> Result<ObservationSeriesPlan, OnlineObservationError> {
    let own = ObservationSeriesPlan::from(transaction);
    let (mut frames, mut wait_ms) = (own.frames(), own.wait_ms());
    for page_id in detector.page_ids() {
        let (admitted, taken) = admitted_series(evaluator, page_id, transaction.frames());
        let waits =
            admitted.iter().fold(own.wait_ms(), |total, layout| {
                let further = u64::try_from(layout.required_frames() - 1).unwrap_or(u64::MAX);
                total.saturating_add(further.saturating_mul(
                    u64::from(layout.sample_interval_ms).saturating_add(own.wait_ms()),
                ))
            });
        frames = frames.max(taken);
        wait_ms = wait_ms.max(waits);
    }
    ObservationSeriesPlan::new(frames, wait_ms).ok_or_else(|| {
        OnlineObservationError::new(
            ExecutionKernelCode::ObservationResourcesInvalid.code(),
            ExecutionKernelLocation::LoadObservationResources.location(),
            "candidate layout series frame count out of range",
        )
    })
}

pub struct EvaluatedPageObservation {
    pub projection: PageProjection,
    pub status: PageObservationStatus,
    pub rgb8_sha256: String,
    pub facts: ObservationFacts,
    pub private_facts: ObservationFacts,
    pub ppocr_diagnostics: PpocrDiagnostics,
    /// Realtime S3: the ids of the package's pages that matched the observation's frame, as the
    /// detector names them, in its order; read beside `status` (a partial evaluation names only the
    /// pages it could judge).
    pub matched_pages: Vec<String>,
    /// Realtime S3: what each click [`PreparedPageObservation::evaluate_frames_with_clicks`] was
    /// given resolves to on the frame, in its order (`None` where it does not resolve there);
    /// empty for every other evaluation.
    pub clicks: Vec<Option<Geometry>>,
}

impl PreparedPageObservation {
    /// Workflow #336 PKG-S1: admits the package `locator` names, the loader chosen by the path
    /// (since PKG-S5 no reference is taken).
    pub fn load_path(
        instance: &str,
        locator: &std::path::Path,
        targets: &[String],
        provider: Option<Arc<dyn VisionProvider>>,
        deadline: std::time::Instant,
    ) -> Result<Self, OnlineObservationError> {
        let bundle =
            ExternallyVerifiedBundle::load_path(instance, locator, true, provider, deadline)
                .map_err(|error| {
                    OnlineObservationError::new(
                        ExecutionKernelCode::ObservationContainmentFailed.code(),
                        ContractLocation::AdmitContainedObservation.location(),
                        error,
                    )
                })?;
        Self::from_bundle(bundle, targets)
    }

    pub fn load(
        instance: &str,
        bytes: &[u8],
        targets: &[String],
        provider: Option<Arc<dyn VisionProvider>>,
    ) -> Result<Self, OnlineObservationError> {
        let bundle = ExternallyVerifiedBundle::load_observation(instance, bytes, provider)
            .map_err(|error| {
                OnlineObservationError::new(
                    ExecutionKernelCode::ObservationContainmentFailed.code(),
                    ContractLocation::AdmitContainedObservation.location(),
                    error,
                )
            })?;
        Self::from_bundle(bundle, targets)
    }

    fn from_bundle(
        bundle: ExternallyVerifiedBundle,
        targets: &[String],
    ) -> Result<Self, OnlineObservationError> {
        let loaded = bundle.loaded_bundle();
        let invalid = |cause: &str| {
            OnlineObservationError::new(
                ExecutionKernelCode::ObservationResourcesInvalid.code(),
                ExecutionKernelLocation::LoadObservationResources.location(),
                cause,
            )
        };
        let metadata = loaded
            .projection_metadata()
            .ok_or_else(|| invalid("verified catalog missing"))?;
        let evaluator = loaded
            .evaluator()
            .ok_or_else(|| invalid("recognition pack missing"))?;
        let detector = loaded.detector().ok_or_else(|| invalid("pages missing"))?;
        detector
            .validate(evaluator)
            .map_err(|error| invalid(error.message()))?;
        evaluator
            .pack()
            .validate_candidate_layout_pages(|page_id| detector.contains_page(page_id))
            .map_err(|error| invalid(error.message()))?;
        for target in targets {
            if evaluator
                .target_kind(target)
                .map_err(|error| invalid(error.message()))?
                == TargetKind::ClickOnly
            {
                return Err(invalid("explicit target is not evaluable"));
            }
        }
        let navigation = loaded
            .navigation()
            .ok_or_else(|| invalid("navigation missing"))?;
        // Workflow #392 DA-2b-C1: an observation's package names its game in its control (the
        // Lab layout requires it).
        let game = loaded
            .control()
            .and_then(|control| control.get("game"))
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("control names no game"))?
            .to_owned();
        let mut elements = Vec::new();
        for action in &metadata.catalog().actions {
            let (array, id) = match action.role {
                ElementRole::Navigate => ("navigation", "id"),
                ElementRole::PageOp => ("page_operations", "id"),
                ElementRole::ControlPoint => ("control_points", "name"),
            };
            let row = navigation[array]
                .as_array()
                .and_then(|rows| {
                    rows.iter().find(|row| {
                        row[id].as_str() == Some(&action.resource_id)
                            && (action.role != ElementRole::PageOp
                                || row["task_id"].as_str() == Some(&action.task_id))
                            && (action.role == ElementRole::ControlPoint
                                || row[if action.role == ElementRole::Navigate {
                                    "from_page"
                                } else {
                                    "page"
                                }]
                                .as_str()
                                    == action.page.as_deref())
                    })
                })
                .ok_or_else(|| invalid("catalog action source missing"))?;
            // #411 Lab L2: a navigation edge's or page operation's click may be a segmented drag;
            // a control point's is a tap, as before.
            let input = match (row.get("click"), action.role) {
                (Some(click), ElementRole::ControlPoint) => DriveNavigationClick::Input(
                    crate::drive::parse_navigation_input(click)
                        .map_err(|error| invalid(error.message()))?,
                ),
                (Some(click), _) => crate::drive::parse_navigation_click(click)
                    .map_err(|error| invalid(error.message()))?,
                (None, ElementRole::ControlPoint) => {
                    let rect = crate::drive::parse_control_point_rect(row)
                        .map_err(|error| invalid(error.message()))?;
                    DriveNavigationClick::Input(DriveSemanticInput::Tap {
                        rect,
                        point: drive_rect_center(rect).map_err(|error| invalid(error.message()))?,
                    })
                }
                (None, _) => return Err(invalid("action input missing")),
            };
            match &input {
                DriveNavigationClick::Input(
                    DriveSemanticInput::TargetCenter { target_id }
                    | DriveSemanticInput::TargetOffset { target_id, .. },
                ) => {
                    if !metadata.catalog().targets.contains(target_id) {
                        return Err(invalid("action target is not declared"));
                    }
                }
                DriveNavigationClick::Input(input) => geometry(input)?
                    .validate(metadata.catalog().width, metadata.catalog().height)
                    .map_err(|_| invalid("declared action geometry invalid"))?,
                // #411 Lab L2: its two declared boxes lie in the coordinate space, as a drag's do.
                DriveNavigationClick::SegmentedDrag(drag) => {
                    for rect in [drag.from_rect, drag.corner_rect] {
                        geometry(&DriveSemanticInput::Tap {
                            rect,
                            point: drive_rect_center(rect)
                                .map_err(|error| invalid(error.message()))?,
                        })?
                        .validate(metadata.catalog().width, metadata.catalog().height)
                        .map_err(|_| invalid("declared action geometry invalid"))?;
                    }
                }
                // Workflow #406 T3: a path drag's box lies in the coordinate space.
                DriveNavigationClick::PathDrag(drag) => {
                    geometry(&DriveSemanticInput::Tap {
                        rect: drag.box_rect,
                        point: drive_rect_center(drag.box_rect)
                            .map_err(|error| invalid(error.message()))?,
                    })?
                    .validate(metadata.catalog().width, metadata.catalog().height)
                    .map_err(|_| invalid("declared action geometry invalid"))?;
                }
            }
            // Workflow #522 S4d: the anchor the element's own click declares (`display_anchor`),
            // which the declaration gate holds to the nine words; one that follows a target takes
            // the target's instead.
            let display_anchor = match (&input, row.get("click")) {
                (
                    DriveNavigationClick::Input(
                        DriveSemanticInput::TargetCenter { .. }
                        | DriveSemanticInput::TargetOffset { .. },
                    ),
                    _,
                )
                | (_, None) => None,
                (_, Some(click)) => click
                    .get(actingcommand_contract::DISPLAY_ANCHOR_MEMBER)
                    .map(|word| {
                        word.as_str()
                            .and_then(actingcommand_contract::DisplayAnchor::from_word)
                            .ok_or_else(|| invalid("declared action anchor invalid"))
                    })
                    .transpose()?,
            };
            elements.push(ObservationElement {
                action: action.clone(),
                purpose: row["purpose"]
                    .as_str()
                    .unwrap_or(&action.resource_id)
                    .to_string(),
                source: row["source"].as_str().unwrap_or(array).to_string(),
                input,
                display_anchor,
            });
        }
        let frame_plan = observation_frame_plan(evaluator)?;
        let series_plan = observation_series_plan(evaluator, detector, frame_plan)?;
        Ok(Self {
            bundle,
            elements,
            targets: targets.to_vec(),
            frame_plan,
            series_plan,
            template_allowance: TemplateAllowance::NONE,
            template_variants: Vec::new(),
            smoothed_retry: true,
            game,
            display_layout: None,
            safe_insets: None,
        })
    }

    /// #479 TPL-ALLOW: the same observation judging every template comparison under `allowance`,
    /// the template allowance of the instance whose frames it reads, as that instance's runs do.
    pub fn with_template_allowance(mut self, allowance: TemplateAllowance) -> Self {
        self.template_allowance = allowance;
        self
    }

    /// Workflow #392 DA-V: the same observation reading the package's templates for the instance
    /// whose frames it reads, which names `variants` in order, as that instance's runs read them.
    pub fn with_template_variants(mut self, variants: &[String]) -> Self {
        self.template_variants = variants.to_vec();
        self
    }

    /// Workflow #392 RM-1: the same observation with the second comparison on a frame the gate
    /// resampled on or off, from the configuration in effect, as the instance's runs judge.
    pub fn with_smoothed_retry(mut self, enabled: bool) -> Self {
        self.smoothed_retry = enabled;
        self
    }

    /// Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): the same observation
    /// mapping every frame it reads under `layout`, the display layout rule a run of the instance
    /// whose frames they are maps under (its game's declaration, else the instance's rule; `None`
    /// without one, as before). Fix round 1 (review item 2): with `safe_insets`, the insets the
    /// Runtime gives the instance's frames under that rule, from the source a run's frames take
    /// theirs from (`None` when there are none: such a rule on the safe area refuses the frame).
    pub fn with_display_layout(
        mut self,
        layout: Option<StandardPackDisplayLayout>,
        safe_insets: Option<CaptureInsets>,
    ) -> Self {
        self.display_layout = layout;
        self.safe_insets = safe_insets;
        self
    }

    /// Workflow #392 DA-2b-C1: the rule [`Self::with_display_layout`] gave; `None` without one.
    pub fn display_layout(&self) -> Option<&StandardPackDisplayLayout> {
        self.display_layout.as_ref()
    }

    /// Workflow #392 DA-2b-C1 fix round 1: the insets [`Self::with_display_layout`] gave; `None`
    /// without them.
    pub fn safe_insets(&self) -> Option<CaptureInsets> {
        self.safe_insets
    }

    /// Workflow #522 S5 (`contracts/display-adapter.md` sections 9.3 and 11): the rule and the
    /// insets the frames of the next evaluation take, in place of those
    /// [`Self::with_display_layout`] gave, for what only a captured frame settles: an instance that
    /// declares a device model under a rule on the safe area takes, for each frame the Runtime
    /// captured for a request, the insets its declaration gives that frame's display and rotation,
    /// as a run's frame takes them; and one whose rule is `calibrated` takes the factor stored for
    /// that frame's shape (section 15).
    pub fn set_display_layout(
        &mut self,
        layout: Option<StandardPackDisplayLayout>,
        safe_insets: Option<CaptureInsets>,
    ) {
        self.display_layout = layout;
        self.safe_insets = safe_insets;
    }

    /// Workflow #392 DA-2b-C1: the game the package's control names.
    pub fn game(&self) -> &str {
        &self.game
    }

    /// Workflow #522 (`contracts/display-adapter.md` section 15): the server the package's control
    /// names, whose feature package an instance's stored calibration was measured with; `None` when
    /// the control names none.
    pub fn server(&self) -> Option<&str> {
        self.bundle
            .loaded_bundle()
            .control()
            .and_then(|control| control.get("server"))
            .and_then(Value::as_str)
    }

    /// Workflow #522 S4c (`contracts/display-adapter.md` section 11): the anchor the package's
    /// recognition target `target_id` declares for its box (`display_anchor`), which an element that
    /// follows the target (its centre or an offset from it) is pressed with on a translation; `None`
    /// for a target that declares none or that the package does not have.
    pub fn target_display_anchor(
        &self,
        target_id: &str,
    ) -> Option<actingcommand_contract::DisplayAnchor> {
        crate::contained_task::declared_display_anchor(
            self.bundle.loaded_bundle().evaluator()?,
            target_id,
        )
    }

    /// Workflow #522 S4d (`contracts/display-adapter.md` section 11): the anchor the projection's
    /// element `element` (as the projection lists it) was placed with, which its press brings its
    /// box back and sends it with on a translation: for an element that follows a recognition
    /// target (`target_id`), the anchor of the box it presses (a template's found box: the
    /// template's own anchor; any other target's declared `click`: that click's own anchor, else
    /// the target's); for an element of a declared box, the anchor its own click declares
    /// (`display_anchor`). `None` for an element that names neither, and for one the observation
    /// does not list.
    pub fn element_display_anchor(
        &self,
        element: &Value,
    ) -> Option<actingcommand_contract::DisplayAnchor> {
        if let Some(target_id) = element["target_id"].as_str() {
            return crate::contained_task::declared_click_anchor(
                self.bundle.loaded_bundle().evaluator()?,
                target_id,
            );
        }
        let id = element["id"].as_str()?;
        self.elements
            .iter()
            .find(|declared| {
                serde_json::to_string(&(
                    declared.action.role,
                    &declared.action.task_id,
                    &declared.source,
                    &declared.action.resource_id,
                ))
                .is_ok_and(|identity| identity == id)
            })
            .and_then(|declared| declared.display_anchor)
    }

    /// #479 TPL-ALLOW: the package's evaluator under the observation's allowance: the admitted
    /// one itself without an allowance, otherwise a copy that judges under it. Workflow #392
    /// DA-V: and reading its templates for the observation's template variants; without either the
    /// admitted one itself. Workflow #392 RM-1: and with the observation's second comparison on a
    /// resampled frame, the admitted one's unless it differs.
    fn allowed_evaluator<'e>(
        &self,
        admitted: &'e RecognitionEvaluator,
    ) -> std::borrow::Cow<'e, RecognitionEvaluator> {
        if self.template_allowance.is_none()
            && self.template_variants.is_empty()
            && self.smoothed_retry == admitted.smoothed_retry()
        {
            std::borrow::Cow::Borrowed(admitted)
        } else {
            std::borrow::Cow::Owned(
                admitted
                    .clone()
                    .with_template_allowance(self.template_allowance)
                    .with_template_variants(&self.template_variants)
                    .with_smoothed_retry(self.smoothed_retry),
            )
        }
    }

    /// Workflow #392 DA-5ab: the package's base (width, height), the coordinate space of its
    /// projection: every frame of its observations is brought to it and every coordinate of a Lab
    /// operation on it is given in it.
    pub fn base(&self) -> (u32, u32) {
        let metadata = self
            .bundle
            .loaded_bundle()
            .projection_metadata()
            .expect("admitted metadata");
        (metadata.catalog().width, metadata.catalog().height)
    }

    /// #411 Lab L5: the frames each online observation of this package takes.
    pub fn frame_plan(&self) -> ObservationFramePlan {
        self.frame_plan
    }

    /// #411 Lab L5b: the most frames and the longest waits one online `observe` of this package
    /// takes, its transaction and its page's candidate layout series
    /// ([`Self::evaluate_with_series`]); the Lab's client allows for them.
    pub fn series_plan(&self) -> ObservationSeriesPlan {
        self.series_plan
    }

    /// Workflow #336 PKG-S2 (option 丙): the package's `package_id` as its control declares
    /// it, `None` when the control declares none; the evidence's `package_label`.
    pub fn package_label(&self) -> Option<String> {
        self.bundle
            .loaded_bundle()
            .control()
            .and_then(|control| control.get("package_id"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    }

    pub fn contains_page(&self, page_id: &str) -> bool {
        self.bundle
            .loaded_bundle()
            .projection_metadata()
            .expect("admitted metadata")
            .catalog()
            .pages
            .contains(page_id)
    }

    /// #411 A37: whether `target_id` is the id of a recognition target the package declares.
    pub fn declares_target(&self, target_id: &str) -> bool {
        self.bundle
            .loaded_bundle()
            .projection_metadata()
            .expect("admitted metadata")
            .catalog()
            .targets
            .contains(target_id)
    }

    /// The one-frame observation: [`Self::evaluate_frames`] over `png` alone, inspecting.
    pub fn evaluate(
        &self,
        png: &[u8],
        frame: FrameIdentity,
    ) -> Result<EvaluatedPageObservation, OnlineObservationError> {
        self.evaluate_frames(&[png], frame, ObservationMode::Inspect)
    }

    /// #411 Lab L5: one observation over the frames of its transaction, oldest first, the last
    /// the current frame (`frame` is its identity). Pages, explicit targets, elements and fields
    /// are evaluated over the whole set, so target consensus aggregates its declared frames as
    /// a task's observation does; geometry, the RGB8 hash and every candidate layout come from
    /// the current frame. Frames of different sizes fail the observation with
    /// `recognition_sample_geometry_changed`. It takes no candidate layout series, so in
    /// inspect mode the recognition pack refuses a layout that needs more frames
    /// (`candidate_samples_unavailable`).
    pub fn evaluate_frames(
        &self,
        frames: &[&[u8]],
        frame: FrameIdentity,
        mode: ObservationMode,
    ) -> Result<EvaluatedPageObservation, OnlineObservationError> {
        self.evaluate_frames_with_clicks(frames, frame, mode, &[])
    }

    /// Realtime S3 (`contracts/runtime-interface.md`, `RealtimeControl`): [`Self::evaluate_frames`]
    /// that also resolves `clicks`, a realtime declaration's pause and resume clicks, on the
    /// observation's frame, each as the projection resolves an element of the same click: a
    /// `target` click the box its target's evaluation gives, an `offset` click the box at the
    /// corner of the box its template matched, a `rect` click its declared box (placed on a
    /// translation's scale frame); `None` where the target did not pass, gives no box or was not
    /// read, or its evaluations disagree. The observation is otherwise the same, row for row. A
    /// click that follows a target the package's pages do not read is read only if the
    /// observation was loaded with that target among its explicit targets.
    pub fn evaluate_frames_with_clicks(
        &self,
        frames: &[&[u8]],
        frame: FrameIdentity,
        mode: ObservationMode,
        clicks: &[RealtimeClick],
    ) -> Result<EvaluatedPageObservation, OnlineObservationError> {
        self.evaluate_observation(frames, frame, mode, None::<&mut NoFrameSource>, clicks)
            .map_err(|error| match error {
                ObservationSeriesError::Observation(error) => error,
                ObservationSeriesError::Source { error, .. } => match error {},
            })
    }

    /// #411 Lab L5b: an `observe` (inspect mode) over its transaction's `frames`, as
    /// [`Self::evaluate_frames`]. When it is complete and recognises exactly one page, each
    /// candidate layout of that page that needs F_l > 1 frames and whose series fits the
    /// observation's 25 frames (each admitted series counted whole) gets it from `source`: F_l - 1 further page transactions, the layout's
    /// `sample_interval_ms` (unscaled) apart, after the current frame. Each must show the same
    /// single page on the same frame size, else the layout's row is a
    /// `candidate_projection_failure` with `candidate_sample_page_or_geometry_changed` and the
    /// observation is partial; the layout is projected over the current frame and each further
    /// transaction's current frame, as a select step projects it, with coverage
    /// `{F_l, F_l, production_owner}`. A layout the bound leaves out is projected over the
    /// current frame alone, which the recognition pack refuses. The observation's frame,
    /// projection, elements, fields, explicit targets and every other row are its transaction's.
    pub fn evaluate_with_series<S: ObservationFrameSource>(
        &self,
        frames: &[&[u8]],
        frame: FrameIdentity,
        source: &mut S,
    ) -> Result<EvaluatedPageObservation, ObservationSeriesError<S::Error>> {
        self.evaluate_observation(frames, frame, ObservationMode::Inspect, Some(source), &[])
    }

    /// #411 Lab L5b: whether a further transaction of a layout's series shows the observation's
    /// page alone on its frame size: every frame of `current`'s size, and page detection over
    /// the transaction (target consensus as in the observation) complete with exactly `page_id`
    /// matched. The detection's PP-OCR reports go to `reports`.
    fn shows_page(
        &self,
        transaction: &[Scene],
        page_id: &str,
        current: &Scene,
        reports: &mut PpocrDiagnostics,
    ) -> bool {
        if transaction
            .iter()
            .any(|frame| frame.width() != current.width() || frame.height() != current.height())
        {
            return false;
        }
        let loaded = self.bundle.loaded_bundle();
        let allowed = self.allowed_evaluator(loaded.evaluator().expect("admitted evaluator"));
        let evaluator: &RecognitionEvaluator = &allowed;
        let detector = loaded.detector().expect("admitted detector");
        let frames = transaction.iter().collect::<Vec<_>>();
        let Ok(context) = evaluator.scene_context_with_samples(&frames) else {
            return false;
        };
        match detector.evaluate_all_outcomes_in_context(&context) {
            Ok(pages) => {
                reports.extend(pages.iter().flat_map(|page| match &page.result {
                    Ok(value) => value.ppocr_diagnostics(),
                    Err(error) => error.ppocr_diagnostics(),
                }));
                pages.iter().all(|page| page.result.is_ok())
                    && pages
                        .iter()
                        .filter_map(|page| page.result.as_ref().ok())
                        .filter(|page| page.matched)
                        .map(|page| page.page_id.as_str())
                        .eq([page_id])
            }
            Err(error) => {
                reports.extend(error.ppocr_diagnostics());
                false
            }
        }
    }

    /// The observation of [`Self::evaluate_frames`] and [`Self::evaluate_with_series`]: with a
    /// `source`, inspect mode takes the candidate layout series. Realtime S3: `clicks` resolved on
    /// its frame ([`Self::evaluate_frames_with_clicks`]).
    fn evaluate_observation<S: ObservationFrameSource>(
        &self,
        frames: &[&[u8]],
        frame: FrameIdentity,
        mode: ObservationMode,
        mut source: Option<&mut S>,
        clicks: &[RealtimeClick],
    ) -> Result<EvaluatedPageObservation, ObservationSeriesError<S::Error>> {
        let loaded = self.bundle.loaded_bundle();
        let metadata = loaded.projection_metadata().expect("admitted metadata");
        // #479 TPL-ALLOW: under the instance's allowance, as its runs judge.
        let allowed = self.allowed_evaluator(loaded.evaluator().expect("admitted evaluator"));
        let evaluator: &RecognitionEvaluator = &allowed;
        let detector = loaded.detector().expect("admitted detector");
        let decode_error = |cause: String| {
            OnlineObservationError::new(
                ExecutionKernelCode::ObservationFrameInvalid.code(),
                ExecutionKernelLocation::DecodeObservationFrame.location(),
                cause,
            )
        };
        if frames.is_empty() || frames.len() > MAX_OBSERVATION_FRAMES {
            return Err(decode_error(format!(
                "an observation takes 1..={MAX_OBSERVATION_FRAMES} frames, got {}",
                frames.len()
            ))
            .into());
        }
        let decoded = frames
            .iter()
            .map(|png| Scene::from_png(png).map_err(|error| decode_error(error.to_string())))
            .collect::<Result<Vec<_>, _>>()?;
        let current = decoded.last().expect("one frame at least");
        let device = (current.width(), current.height());
        if decoded
            .iter()
            .any(|sample| (sample.width(), sample.height()) != device)
        {
            return Err(OnlineObservationError::new(
                ExecutionKernelCode::RecognitionSampleGeometryChanged.code(),
                ExecutionKernelLocation::DecodeObservationFrame.location(),
                "the frames of one observation differ in size",
            )
            .into());
        }
        // Workflow #392 DA-5ab (`contracts/display-adapter.md` section 11): every frame is brought
        // to the package's base as a run's frame is, and evaluated and projected there; a frame of
        // the base's size is used as it is. The projection's frame is the device frame's artifact
        // at the base's size. Workflow #392 DA-2b-C1: under the rule a run of the instance takes;
        // under a translation every frame is brought to its scale frame instead, recognition
        // places the regions it reads as a run's does, and the projection is of that scale frame
        // (`translation`, the current frame's map, places its declared boxes).
        let base = (metadata.catalog().width, metadata.catalog().height);
        let mut translation = None;
        let mut scenes = Vec::with_capacity(decoded.len());
        for scene in decoded {
            let (scene, map) = self.scene_on_base(base, scene)?;
            translation = map;
            scenes.push(scene);
        }
        let scene = scenes.last().expect("one frame at least");
        let frame = if device == base {
            frame
        } else {
            FrameIdentity {
                width: scene.width(),
                height: scene.height(),
                ..frame
            }
        };
        let scene_set = scenes.iter().collect::<Vec<_>>();
        let sample_facts = std::cell::RefCell::new(ObservationFacts::default());
        let sample_reports = std::cell::RefCell::new(PpocrDiagnostics::new());
        let mut sample_recorder =
            |target: &str,
             result: &actingcommand_recognition_pack::RecognitionPackResult<TargetEvaluation>,
             _started: std::time::Instant,
             _ended: std::time::Instant| {
                let reports = match result {
                    Ok(value) => value.ppocr_diagnostics(),
                    Err(error) => error.ppocr_diagnostics(),
                };
                sample_reports.borrow_mut().extend_from_slice(reports);
                let row = json!({"kind":"recognition_sample","target_id":target,"result":result});
                let mut facts = sample_facts.borrow_mut();
                facts.push(row, 1).map_err(|error| {
                    actingcommand_recognition_pack::RecognitionPackError::fatal(error.to_string())
                })?;
                if facts.omitted_count > 0 {
                    return Err(actingcommand_recognition_pack::RecognitionPackError::fatal(
                        "recognition sample evidence exceeds observation budget",
                    ));
                }
                Ok(())
            };
        let context = evaluator
            .scene_context_with_samples(&scene_set)
            .map_err(|error| decode_error(error.to_string()))?
            .with_sample_recorder(&mut sample_recorder);
        let (pages, batch_error) = match detector.evaluate_all_outcomes_in_context(&context) {
            Ok(pages) => (pages, None),
            Err(error) => (error.completed.clone(), Some(error)),
        };
        // Reports travel separately from the bounded, serialized observation facts.
        let mut ppocr_diagnostics: PpocrDiagnostics = match &batch_error {
            Some(error) => error.ppocr_diagnostics(),
            None => pages
                .iter()
                .flat_map(|page| match &page.result {
                    Ok(value) => value.ppocr_diagnostics(),
                    Err(error) => error.ppocr_diagnostics(),
                })
                .collect(),
        };
        let mut complete = batch_error.is_none() && pages.iter().all(|page| page.result.is_ok());
        // #411 A21: both collections admit the required evidence first, then the rows of the
        // explicitly requested targets, then the others ([`ObservationFactRows`]).
        let mut rows = ObservationFactRows::default();
        // The deferred `target_evaluation` row of each actual page target evaluation, by its
        // evaluation index; an explicit target that reuses the evaluation requests the row.
        let mut evaluation_rows = Vec::new();
        let consensus = !evaluator.pack().target_consensus.is_empty();
        if consensus {
            // #411 Lab L5: the transaction supplies the frames target consensus requires.
            let supported = scenes.len() >= evaluator.target_sample_frames();
            complete &= supported;
            let row = json!({"kind":"recognition_coverage","provided_frames":scenes.len(),"required_frames":evaluator.target_sample_frames(),"aggregation":if supported { "production_owner" } else { "not_completed" }});
            if !rows.require(row.clone(), row, 0).map_err(fact_error)? {
                return Err(
                    fact_error("recognition sample evidence exceeds observation budget").into(),
                );
            }
        }
        let mut actual: Vec<(Option<String>, PageTargetEvaluation)> = Vec::new();
        let mut matched_pages = Vec::new();
        for page in &pages {
            let values = match &page.result {
                Ok(value) => {
                    if value.matched {
                        matched_pages.push(value.page_id.clone());
                    }
                    &value.target_results
                }
                Err(error) => &error.completed_targets,
            };
            actual.extend(
                values
                    .iter()
                    .cloned()
                    .map(|value| (Some(page.page_id.clone()), value)),
            );
            let mut summary = serde_json::to_value(page).map_err(|error| {
                fact_error(error).with_ppocr_diagnostics(ppocr_diagnostics.clone())
            })?;
            for branch in ["Ok", "Err"] {
                if let Some(result) = summary["result"][branch].as_object_mut() {
                    result.remove("target_results");
                    result.remove("completed_targets");
                }
            }
            let row = json!({"kind":"page_evaluation", "stage":ExecutionKernelLocation::EvaluatePage.as_str(), "outcome":summary, "target_evaluation_count":values.len()});
            let public = redact_row(row.clone(), metadata);
            rows.defer(DeferredTier::Other, row, public, 0);
            for (index, value) in values.iter().enumerate() {
                let row = json!({"kind":"target_evaluation", "stage":ExecutionKernelLocation::EvaluatePageTarget.as_str(), "page_id":page.page_id, "page_index":page.index,
                    "evaluation_index":actual.len() - values.len() + index, "target":value});
                let public = redact_row(row.clone(), metadata);
                evaluation_rows.push(rows.defer(DeferredTier::Other, row, public, 1));
            }
            if let Err(error) = &page.result {
                let definition = &detector.page_definitions()[page.index];
                let mut declared = Vec::new();
                let mut groups = vec![(PageTargetRole::Required, None, &definition.required)];
                groups.extend(
                    definition
                        .any_of
                        .iter()
                        .enumerate()
                        .map(|(index, targets)| (PageTargetRole::AnyOf, Some(index), targets)),
                );
                groups.push((PageTargetRole::Optional, None, &definition.optional));
                groups.push((PageTargetRole::Forbidden, None, &definition.forbidden));
                for (role, group, targets) in groups {
                    for (index, target) in targets.iter().enumerate() {
                        declared.push((role, group, index, target));
                    }
                }
                let attempted = values.len() + usize::from(error.failed_target.is_some());
                for (role, group, index, target) in declared.into_iter().skip(attempted) {
                    let row = json!({"kind":PageProjectionCode::TargetNotEvaluated.as_str(), "stage":ExecutionKernelLocation::EvaluatePageTarget.as_str(), "page_id":page.page_id,
                        "page_index":page.index, "target_id":target, "role":role, "group_index":group, "target_index":index,
                        "state":"not_evaluated", "reason":ExecutionKernelCode::EarlierTargetFailed.as_str()});
                    rows.defer(DeferredTier::Other, row.clone(), row, 0);
                }
            }
        }
        if let Some(error) = batch_error {
            let row = json!({"kind":"page_batch_failure", "stage":ExecutionKernelLocation::EvaluatePages.as_str(), "cause":error.cause, "unexecuted":error.unexecuted});
            let public = redact_row(row.clone(), metadata);
            rows.defer(DeferredTier::Other, row, public, 0);
        }
        for target in &self.targets {
            let uses = actual
                .iter()
                .enumerate()
                .filter(|(_, (_, value))| value.target_id == *target)
                .map(|(index, _)| index)
                .collect::<Vec<_>>();
            if !uses.is_empty() {
                for evaluation in &uses {
                    if let Some(deferred) = evaluation_rows.get(*evaluation) {
                        rows.request(*deferred);
                    }
                }
                let row = json!({"kind":"explicit_target_uses", "target_id":target, "evaluation_uses":uses});
                rows.defer(DeferredTier::Requested, row.clone(), row, 0);
                continue;
            }
            // A target which failed in this frame is not called again for projection.
            if pages.iter().any(|page| {
                page.result
                    .as_ref()
                    .err()
                    .and_then(|error| error.failed_target.as_ref())
                    .is_some_and(|failed| failed.target_id == *target)
            }) {
                let row = json!({"kind":"explicit_target_uses_failure", "target_id":target});
                rows.defer(DeferredTier::Requested, row.clone(), row, 0);
                continue;
            }
            match context.evaluate_target(target) {
                Ok(value) => {
                    ppocr_diagnostics.extend(value.ppocr_diagnostics().iter().cloned());
                    let evaluated = PageTargetEvaluation {
                        target_id: target.clone(),
                        role: PageTargetRole::Optional,
                        passed: value.passed,
                        message: value.message.clone(),
                        group_index: None,
                        target_index: 0,
                        evaluation: value,
                        skipped: None,
                    };
                    let row = json!({"kind":"explicit_target", "stage":ExecutionKernelLocation::EvaluateRequestedTarget.as_str(), "target":evaluated});
                    let public = redact_row(row.clone(), metadata);
                    rows.defer(DeferredTier::Requested, row, public, 1);
                    actual.push((None, evaluated));
                }
                Err(error) => {
                    ppocr_diagnostics.extend(error.ppocr_diagnostics().iter().cloned());
                    complete = false;
                    let row = json!({"kind":"target_failure", "stage":ExecutionKernelLocation::EvaluateRequestedTarget.as_str(), "target_id":target, "cause":error});
                    let public = redact_row(row.clone(), metadata);
                    rows.defer(DeferredTier::Requested, row, public, 0);
                }
            }
        }
        if complete && matched_pages.len() == 1 {
            let mut public_sets = Vec::new();
            // #411 Lab L5b: the layouts whose series this observation takes, given a source.
            let (admitted, _) =
                admitted_series(evaluator, &matched_pages[0], self.frame_plan.frames());
            for layout in evaluator
                .pack()
                .candidate_layouts
                .iter()
                .filter(|layout| layout.page_id == matched_pages[0])
            {
                // #411 Lab L5: a page observation does not project a layout that needs more
                // than one frame, as the kernel projects layouts only in select steps; the
                // skipped layout does not make the observation partial.
                if mode == ObservationMode::Page && layout.required_frames() > 1 {
                    let row = json!({"kind":"candidate_projection_skipped", "layout_id":layout.id, "coverage":{"provided_frames":scenes.len(),"required_frames":layout.required_frames(),"aggregation":"not_requested"}});
                    if !rows.require(row.clone(), row, 0).map_err(fact_error)? {
                        return Err(fact_error(
                            "candidate projection evidence exceeds observation budget",
                        )
                        .with_ppocr_diagnostics(ppocr_diagnostics)
                        .into());
                    }
                    continue;
                }
                // #411 Lab L5b: an `observe` given a source takes an admitted layout's series:
                // F_l - 1 further page transactions, the layout's interval (unscaled) apart, each
                // showing the observation's page alone on its frame size, as a select step
                // takes its layout's frames.
                let mut further = Vec::new();
                let mut changed = false;
                let series = match source.as_deref_mut() {
                    Some(source) if admitted.iter().any(|admitted| admitted.id == layout.id) => {
                        for _ in 1..layout.required_frames() {
                            source.pause(u64::from(layout.sample_interval_ms));
                            let pngs = match source.capture() {
                                Ok(pngs) => pngs,
                                Err(error) => {
                                    ppocr_diagnostics
                                        .extend(sample_reports.borrow().iter().cloned());
                                    return Err(ObservationSeriesError::Source {
                                        error,
                                        ppocr_diagnostics,
                                    });
                                }
                            };
                            if pngs.len() != self.frame_plan.frames() {
                                return Err(decode_error(format!(
                                    "a further transaction takes {} frames, got {}",
                                    self.frame_plan.frames(),
                                    pngs.len()
                                ))
                                .with_ppocr_diagnostics(ppocr_diagnostics)
                                .into());
                            }
                            let mut transaction = Vec::with_capacity(pngs.len());
                            for png in &pngs {
                                match Scene::from_png(png) {
                                    Ok(decoded) => transaction.push(decoded),
                                    Err(error) => {
                                        return Err(decode_error(error.to_string())
                                            .with_ppocr_diagnostics(ppocr_diagnostics)
                                            .into());
                                    }
                                }
                            }
                            // Workflow #392 DA-5ab: a further transaction shows the observation's
                            // device frame size, and is then brought to the base as its frames
                            // were.
                            if transaction
                                .iter()
                                .any(|sample| (sample.width(), sample.height()) != device)
                            {
                                changed = true;
                                break;
                            }
                            let mut mapped = Vec::with_capacity(transaction.len());
                            for sample in transaction {
                                match self.scene_on_base(base, sample) {
                                    Ok((based, _)) => mapped.push(based),
                                    Err(error) => {
                                        return Err(error
                                            .with_ppocr_diagnostics(ppocr_diagnostics)
                                            .into());
                                    }
                                }
                            }
                            let mut transaction = mapped;
                            if !self.shows_page(
                                &transaction,
                                &matched_pages[0],
                                scene,
                                &mut ppocr_diagnostics,
                            ) {
                                changed = true;
                                break;
                            }
                            further.extend(transaction.pop());
                        }
                        true
                    }
                    _ => false,
                };
                // The frames the projection is given: the current frame, then each further
                // transaction's current frame.
                let provided = 1 + further.len();
                let failure_row = |code: Code, item: &str| json!({"kind":"candidate_projection_failure", "layout_id":layout.id, "code":code.as_str(), "item":item, "coverage":{"provided_frames":provided,"required_frames":layout.required_frames(),"aggregation":"not_completed"}});
                if changed {
                    complete = false;
                    let row = failure_row(
                        ExecutionKernelCode::CandidateSamplePageOrGeometryChanged.code(),
                        "frame",
                    );
                    if !rows.require(row.clone(), row, 0).map_err(fact_error)? {
                        return Err(fact_error(
                            "candidate projection evidence exceeds observation budget",
                        )
                        .with_ppocr_diagnostics(ppocr_diagnostics)
                        .into());
                    }
                    continue;
                }
                // #411 A21: a sample is admitted only while the row this projection ends with when
                // a sample does not fit still fits after it, so such a projection is recorded.
                let reserved = CandidateProjectionFailure::recording_failed("");
                let reserve = failure_row(reserved.code(), reserved.item());
                let mut record =
                    |target: &str,
                     result: &actingcommand_recognition_pack::RecognitionPackResult<
                        TargetEvaluation,
                    >,
                     started: std::time::Instant,
                     ended: std::time::Instant|
                     -> Result<(), CandidateProjectionFailure> {
                        match result {
                            Ok(value) => {
                                ppocr_diagnostics.extend(value.ppocr_diagnostics().iter().cloned())
                            }
                            Err(error) => {
                                ppocr_diagnostics.extend(error.ppocr_diagnostics().iter().cloned())
                            }
                        }
                        let row = json!({"kind":"candidate_sample", "target_id":target, "evaluation":result, "elapsed_us":crate::observe_instant_span(started, ended)});
                        let public = redact_row(row.clone(), metadata);
                        if !rows
                            .require_before(row, public, 1, &reserve)
                            .map_err(|error| {
                                CandidateProjectionFailure::recording_failed(error.to_string())
                            })?
                        {
                            return Err(CandidateProjectionFailure::recording_failed(
                                "candidate sample evidence exceeds observation budget",
                            ));
                        }
                        Ok(())
                    };
                let projected = match further.last() {
                    // As a select step: the series' last frame is the projection's scene.
                    Some(last) if series => {
                        let frames = std::iter::once(scene)
                            .chain(further.iter())
                            .collect::<Vec<_>>();
                        evaluator
                            .scene_context(last)
                            .project_candidates_judged_with_samples(
                                &layout.id,
                                &frames,
                                &mut record,
                            )
                    }
                    _ => context.project_candidates_judged_with_samples(
                        &layout.id,
                        &[scene],
                        &mut record,
                    ),
                };
                let (private, public) = match projected {
                    Ok((projected, _, judged)) => {
                        let (public, _) = projected
                            .split(
                                &layout.candidate_privacy(metadata, projected.candidates().len()),
                            )
                            .map_err(fact_error)?;
                        public_sets.push(public.clone());
                        actingcommand_contract::validate_candidate_sets_budget(&public_sets)
                            .map_err(fact_error)?;
                        let mut pair = (
                            json!({"kind":"candidate_projection", "projection":projected}),
                            json!({"kind":"candidate_projection", "projection":public}),
                        );
                        // #411 Lab L5b: a layout projected over its series covers its frames.
                        if series {
                            let coverage = json!({"provided_frames":provided,"required_frames":layout.required_frames(),"aggregation":"production_owner"});
                            pair.0["coverage"] = coverage.clone();
                            pair.1["coverage"] = coverage;
                        }
                        // Since 0.12.206 (`contracts/candidate-projection.md`, "Generation"): how
                        // many anchor matches the layout's `instance_suppress_iou_milli` left out,
                        // which the projection cannot show; no member for a layout without it.
                        if let Some(suppressed) = judged.suppressed_instances() {
                            pair.0["suppressed_instances"] = json!(suppressed);
                            pair.1["suppressed_instances"] = json!(suppressed);
                        }
                        pair
                    }
                    Err(error) => {
                        complete = false;
                        let row = failure_row(error.code(), error.item());
                        (row.clone(), row)
                    }
                };
                if !rows.require(private, public, 0).map_err(fact_error)? {
                    return Err(fact_error(
                        "candidate projection evidence exceeds observation budget",
                    )
                    .with_ppocr_diagnostics(ppocr_diagnostics)
                    .into());
                }
            }
        }
        ppocr_diagnostics.extend(sample_reports.borrow().iter().cloned());
        // With target consensus the recognition samples are required evidence; without it no
        // recognition requires them.
        let mut samples_fit = sample_facts.borrow().omitted_count == 0;
        for row in &sample_facts.borrow().rows {
            let public = redact_row(row.clone(), metadata);
            if consensus {
                samples_fit &= rows.require(row.clone(), public, 1).map_err(fact_error)?;
            } else {
                rows.defer(DeferredTier::Other, row.clone(), public, 1);
            }
        }
        if consensus && !samples_fit {
            return Err(
                fact_error("recognition sample evidence exceeds observation budget")
                    .with_ppocr_diagnostics(ppocr_diagnostics)
                    .into(),
            );
        }
        let (private_facts, facts) = rows
            .finish()
            .map_err(|error| fact_error(error).with_ppocr_diagnostics(ppocr_diagnostics.clone()))?;
        let status = if !complete {
            PageObservationStatus::Partial
        } else {
            match matched_pages.len() {
                0 => PageObservationStatus::NoMatch,
                1 => PageObservationStatus::Recognized,
                _ => PageObservationStatus::Conflict,
            }
        };
        let mut elements = Vec::new();
        let selected_page =
            (complete && matched_pages.len() == 1).then(|| matched_pages[0].as_str());
        for element in &self.elements {
            if element
                .action
                .page
                .as_deref()
                .is_some_and(|page| Some(page) != selected_page)
            {
                continue;
            }
            let resolution = match &element.input {
                // #411 Lab L2: a segmented drag is listed from the page declaration with no input;
                // Workflow #406 T3: a path drag too.
                DriveNavigationClick::SegmentedDrag(_) | DriveNavigationClick::PathDrag(_) => {
                    ElementResolution::GestureNotProjectable
                }
                DriveNavigationClick::Input(input) => match input {
                    DriveSemanticInput::TargetCenter { target_id }
                    | DriveSemanticInput::TargetOffset { target_id, .. } => {
                        let values = actual
                            .iter()
                            .filter(|(page, value)| {
                                value.target_id == *target_id
                                    && (page.as_deref() == selected_page || page.is_none())
                            })
                            .map(|(_, value)| &value.evaluation)
                            .collect::<Vec<_>>();
                        match values.as_slice() {
                            [value] if element.action.role != ElementRole::ControlPoint => {
                                let geometry = match input {
                                    DriveSemanticInput::TargetOffset { offset, .. } => {
                                        offset_target_geometry(value, *offset)
                                            .map(TargetGeometry::Resolved)
                                    }
                                    _ => target_geometry(value, evaluator, translation.as_ref()),
                                }
                                .map_err(|error| {
                                    error.with_ppocr_diagnostics(ppocr_diagnostics.clone())
                                })?;
                                match geometry {
                                    TargetGeometry::Resolved(geometry) => {
                                        ElementResolution::Target {
                                            target_id: target_id.clone(),
                                            passed: value.passed,
                                            geometry,
                                        }
                                    }
                                    // Workflow #522 S4c fix round 1: a declared click its anchor
                                    // does not fit leaves this element alone not actionable.
                                    TargetGeometry::OutsideFrame => {
                                        ElementResolution::TargetOutsideFrame {
                                            target_id: target_id.clone(),
                                        }
                                    }
                                }
                            }
                            [_, _, ..] => ElementResolution::Ambiguous {
                                target_id: target_id.clone(),
                            },
                            _ => ElementResolution::NotEvaluated {
                                target_id: target_id.clone(),
                                reason: NotEvaluatedReason::Unscoped,
                            },
                        }
                    }
                    // Workflow #392 DA-2b-C1: a declared box placed on a translation's scale frame.
                    // Workflow #522 S4d: with the anchor its own click declares, strictly, as the
                    // press places it; one that anchor does not place wholly inside the frame
                    // leaves this element alone not actionable.
                    input => {
                        let anchor = element.display_anchor;
                        let declared = geometry(input).map_err(|error| {
                            error.with_ppocr_diagnostics(ppocr_diagnostics.clone())
                        })?;
                        if declared_fits(&declared, translation.as_ref(), anchor) {
                            ElementResolution::Declared(
                                placed_geometry(declared, translation.as_ref(), anchor).map_err(
                                    |error| error.with_ppocr_diagnostics(ppocr_diagnostics.clone()),
                                )?,
                            )
                        } else {
                            ElementResolution::DeclaredOutsideFrame
                        }
                    }
                },
            };
            elements.push(ElementInput {
                action: element.action.clone(),
                purpose: element.purpose.clone(),
                source: element.source.clone(),
                resolution,
            });
        }
        let mut missing = Vec::new();
        for page in pages
            .iter()
            .filter_map(|page| page.result.as_ref().ok())
            .filter(|page| Some(page.page_id.as_str()) == selected_page)
        {
            for target in &page.target_results {
                missing.push(MissingTarget {
                    passed: target.passed,
                    id: target.target_id.clone(),
                    role: role_name(target.role).to_string(),
                    group_index: target.group_index,
                    group_satisfied: target.group_index.map(|index| {
                        page.target_results.iter().any(|value| {
                            value.role == PageTargetRole::AnyOf
                                && value.group_index == Some(index)
                                && value.passed
                        })
                    }),
                });
            }
        }
        // Realtime S3: each click asked, on this frame, as an element of the same click resolves.
        let mut resolved_clicks = Vec::with_capacity(clicks.len());
        for click in clicks {
            resolved_clicks.push(
                realtime_click_geometry(click, &actual, evaluator, translation.as_ref())
                    .map_err(|error| error.with_ppocr_diagnostics(ppocr_diagnostics.clone()))?,
            );
        }
        let matched = matched_pages.clone();
        let fields = observation_fields(metadata, &actual, |_| true);
        let input = ProjectionInput {
            frame,
            matched_pages,
            elements,
            missing,
            fields,
        };
        // Workflow #392 DA-2b-C1: under a translation the projection is of the scale frame the
        // observation was evaluated on, the size of the current frame's map.
        let projected = match translation {
            Some(map) => {
                let extent = map.scale_frame_extent();
                projection::project_observation_on_scale_frame(
                    input,
                    metadata,
                    complete,
                    (extent.width(), extent.height()),
                )
            }
            None => projection::project_observation(input, metadata, complete),
        };
        let projection = projected.map_err(|error| {
            OnlineObservationError::new(
                ExecutionKernelCode::ObservationProjectionFailed.code(),
                ExecutionKernelLocation::ProjectObservation.location(),
                error,
            )
            .with_ppocr_diagnostics(ppocr_diagnostics.clone())
        })?;
        Ok(EvaluatedPageObservation {
            projection,
            status,
            rgb8_sha256: format!("{:x}", Sha256::digest(scene.rgb8_pixels())),
            facts,
            private_facts,
            ppocr_diagnostics,
            matched_pages: matched,
            clicks: resolved_clicks,
        })
    }
}

/// The value entries (`fields`) of an observation's projection: for each catalog target, in
/// catalog order, that `include` admits and that has evaluations among `evaluations` (the
/// observation's target evaluations in order, each with the page it was evaluated for, `None`
/// for an explicitly requested target), one entry holding all of them and one more per declared
/// field of the target, with that field's privacy. #411 Lab L6: offline `observe` fills its
/// entries with it too.
pub fn observation_fields(
    metadata: &projection::VerifiedProjectionMetadata,
    evaluations: &[(Option<String>, PageTargetEvaluation)],
    include: impl Fn(&str) -> bool,
) -> Vec<FieldInput> {
    let mut fields = Vec::new();
    for target in metadata
        .catalog()
        .targets
        .iter()
        .filter(|target| include(target))
    {
        let values = evaluations.iter().enumerate().filter(|(_, (_, value))| value.target_id == *target)
            .map(|(index, (page, value))| json!({"evaluation_index":index,"page":page,"group_index":value.group_index,"target_index":value.target_index,"role":value.role,"evaluation":value.evaluation})).collect::<Vec<_>>();
        if values.is_empty() {
            continue;
        }
        let input = FieldInput {
            target_id: target.clone(),
            field: None,
            parsed: false,
            raw_text: None,
            value: Some(json!({"evaluations":values})),
            detail: None,
            privacy: metadata.target_privacy(target),
        };
        fields.push(input.clone());
        for field in metadata
            .catalog()
            .fields
            .iter()
            .filter(|field| field.target_id == *target)
        {
            let mut bound = input.clone();
            bound.field = Some(field.clone());
            bound.privacy = metadata.field_privacy(field);
            fields.push(bound);
        }
    }
    fields
}

/// Workflow #392 DA-5ab (`contracts/display-adapter.md` section 11): an observation's frame on its
/// package's base `base` (width, height), by the frame gate's own map and resample
/// ([`lab_scene_on_base`]): a frame of the base's size as it is, a pure scale's scale frame; a
/// frame the map refuses fails the observation with the run's code for it and its values.
fn on_base(base: (u32, u32), scene: Scene) -> Result<Scene, OnlineObservationError> {
    match lab_scene_on_base(base, &scene) {
        Ok(None) => Ok(scene),
        Ok(Some(mapped)) => Ok(mapped.scene),
        Err(error) => Err(OnlineObservationError::frame_refused(&error)),
    }
}

impl PreparedPageObservation {
    /// Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): an observation's frame
    /// on its package's base `base` (width, height) under the observation's display layout rule
    /// ([`Self::with_display_layout`]). Without one it is [`on_base`], as before. With one the frame
    /// takes the frame gate's code with the rule ([`lab_scene_under`]): the identity's frame, a pure
    /// scale's or a translation's scale frame; under a translation the frame's map comes with it,
    /// which places the projection's declared boxes. A frame the map refuses fails the observation
    /// with the run's code for it and its values. Fix round 1: with the observation's safe insets.
    fn scene_on_base(
        &self,
        base: (u32, u32),
        scene: Scene,
    ) -> Result<(Scene, Option<DisplayMap>), OnlineObservationError> {
        let Some(layout) = self.display_layout.as_ref() else {
            return on_base(base, scene).map(|scene| (scene, None));
        };
        match lab_scene_under(base, &scene, Some(layout), self.safe_insets) {
            Ok(None) => Ok((scene, None)),
            Ok(Some(mapped)) => {
                let translation =
                    (mapped.map.kind() == DisplayMapKind::Translate).then_some(mapped.map);
                Ok((mapped.scene, translation))
            }
            Err(error) => Err(OnlineObservationError::frame_refused(&error)),
        }
    }
}

/// Workflow #392 DA-2b-C1 (`contracts/display-adapter.md` section 11): a declared box of the
/// projection (a non-template target's `click`, a navigation edge's, page operation's or control
/// point's own box), in base pixels, on the scale frame of a translation `translation` as an input
/// box is placed there: moved whole with the zone of its centre, its size kept
/// (`DisplayMap::map_region`, positional), the point drawn in it moved with it. Without a
/// translation the geometry itself, in base pixels as before. A box the map refuses is
/// `display_map_unresolved` with its values. Workflow #522 S4c: a target's `click` whose target
/// declares its anchor (`anchor`) moves whole with that anchor, placed strictly as an input box
/// with one is (`DisplayMap::map_input_box`). Fix round 1: such a click that is not wholly inside
/// the scale frame never gets here ([`target_geometry`] leaves its element alone not actionable);
/// any other refusal of it is `display_map_unresolved` with its values, as before.
fn placed_geometry(
    geometry: Geometry,
    translation: Option<&DisplayMap>,
    anchor: Option<actingcommand_contract::DisplayAnchor>,
) -> Result<Geometry, OnlineObservationError> {
    let Some(map) = translation else {
        return Ok(geometry);
    };
    let anchor = anchor.map(actingcommand_display_adapter::Anchor::from);
    let place = |rect: projection::Rect,
                 point: projection::Point|
     -> Result<(projection::Rect, projection::Point), OnlineObservationError> {
        let region = DisplayRect::new(
            i64::from(rect.x),
            i64::from(rect.y),
            i64::from(rect.width),
            i64::from(rect.height),
        );
        // Workflow #522 S4c: with an anchor, wholly inside the scale frame as the input box is.
        if anchor.is_some() {
            map.map_input_box(region, anchor)
                .map_err(OnlineObservationError::declared_box_refused)?;
        }
        let placed = map
            .map_region(region, anchor, RegionClass::Positional)
            .map_err(OnlineObservationError::declared_box_refused)?;
        let (across, down) = (placed.x - i64::from(rect.x), placed.y - i64::from(rect.y));
        let integer = |value: i64| {
            u32::try_from(value).map_err(|_| fact_error("placed geometry outside the frame"))
        };
        Ok((
            projection::Rect {
                x: integer(placed.x)?,
                y: integer(placed.y)?,
                width: integer(placed.width)?,
                height: integer(placed.height)?,
            },
            projection::Point {
                x: integer(i64::from(point.x) + across)?,
                y: integer(i64::from(point.y) + down)?,
            },
        ))
    };
    Ok(match geometry {
        Geometry::Tap { rect, point } => {
            let (rect, point) = place(rect, point)?;
            Geometry::Tap { rect, point }
        }
        Geometry::Drag {
            from_rect,
            to_rect,
            from,
            to,
            duration_ms,
        } => {
            let (from_rect, from) = place(from_rect, from)?;
            let (to_rect, to) = place(to_rect, to)?;
            Geometry::Drag {
                from_rect,
                to_rect,
                from,
                to,
                duration_ms,
            }
        }
    })
}

/// Workflow #522 S4d (`contracts/display-adapter.md` section 11): whether every box of `geometry`,
/// a declared box of the projection (a navigation edge's, page operation's or control point's own
/// click) whose click declares `anchor`, lies wholly inside the scale frame of `translation` where
/// that anchor places it (`DisplayMap::map_input_box`, as its press places it). Without a
/// translation or an anchor, and for a box the map refuses otherwise ([`placed_geometry`] refuses it
/// as before), it does.
fn declared_fits(
    geometry: &Geometry,
    translation: Option<&DisplayMap>,
    anchor: Option<actingcommand_contract::DisplayAnchor>,
) -> bool {
    let (Some(map), Some(anchor)) = (translation, anchor) else {
        return true;
    };
    let fits = |rect: &projection::Rect| {
        !matches!(
            map.map_input_box(
                DisplayRect::new(
                    i64::from(rect.x),
                    i64::from(rect.y),
                    i64::from(rect.width),
                    i64::from(rect.height),
                ),
                Some(actingcommand_display_adapter::Anchor::from(anchor)),
            ),
            Err(refused)
                if refused.problem == actingcommand_display_adapter::DisplayProblem::OutsideFrame
        )
    };
    match geometry {
        Geometry::Tap { rect, .. } => fits(rect),
        Geometry::Drag {
            from_rect, to_rect, ..
        } => fits(from_rect) && fits(to_rect),
    }
}

fn fact_error(error: impl ToString) -> OnlineObservationError {
    OnlineObservationError::new(
        ExecutionKernelCode::ObservationFactFailed.code(),
        ExecutionKernelLocation::EncodeObservationFact.location(),
        error,
    )
}

/// #411 A21: the tier of a row that waits for the required evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DeferredTier {
    /// A row of an explicitly requested target, or a page target evaluation such a target
    /// reuses.
    Requested,
    /// Every other row no recognition requires.
    Other,
}

/// #411 A21: one fact collection whose rows are admitted out of production order and answered
/// in it.
#[derive(Default)]
struct TieredFacts {
    /// The admitted rows, in admission order, with the collection's counts.
    facts: ObservationFacts,
    /// The production position of each admitted row.
    positions: Vec<usize>,
}

impl TieredFacts {
    /// Tries `row` as [`ObservationFacts::push`] does; whether it was admitted.
    fn admit(
        &mut self,
        position: usize,
        row: Value,
        target_count: usize,
    ) -> RuntimeContractResult<bool> {
        let admitted = self.facts.rows.len();
        self.facts.push(row, target_count)?;
        let kept = self.facts.rows.len() > admitted;
        if kept {
            self.positions.push(position);
        }
        Ok(kept)
    }

    /// Whether `row` fits and `reserve` still fits after it once one more row of
    /// `target_count` evaluations was counted as omitted.
    fn fits_before(
        &self,
        row: &Value,
        target_count: usize,
        reserve: &Value,
    ) -> RuntimeContractResult<bool> {
        let mut trial = self.facts.clone();
        let admitted = trial.rows.len();
        trial.push(row.clone(), target_count)?;
        trial.omit(target_count);
        trial.push(reserve.clone(), 0)?;
        Ok(trial.rows.len() == admitted + 2)
    }

    /// The collection, its admitted rows in production order.
    fn finish(self) -> ObservationFacts {
        let Self { facts, positions } = self;
        let ObservationFacts {
            rows,
            item_count,
            omitted_count,
            target_evaluation_count,
            omitted_target_evaluation_count,
            truncated,
        } = facts;
        let mut ordered = positions.into_iter().zip(rows).collect::<Vec<_>>();
        ordered.sort_by_key(|(position, _)| *position);
        ObservationFacts {
            rows: ordered.into_iter().map(|(_, row)| row).collect(),
            item_count,
            omitted_count,
            target_evaluation_count,
            omitted_target_evaluation_count,
            truncated,
        }
    }
}

/// A row that waits for the required evidence, with its controlled and public forms.
struct DeferredFact {
    tier: DeferredTier,
    position: usize,
    private: Value,
    public: Value,
    target_count: usize,
}

/// #411 A21: the controlled (`private_facts`) and public (`facts`) collections of one
/// observation. A row a recognition requires (the matched page's candidate evidence and, with
/// target consensus, the recognition samples and their coverage) is admitted when it is
/// produced, ahead of every other row; the other rows wait, and are admitted after it: first
/// those of the explicitly requested targets, then the rest, each in production order, while
/// each still fits. Both collections keep their admitted rows in production order and count
/// the omitted ones as [`ObservationFacts::push`] does, so when every row fits they are those
/// of a collection filled in production order.
#[derive(Default)]
struct ObservationFactRows {
    private: TieredFacts,
    public: TieredFacts,
    deferred: Vec<DeferredFact>,
    produced: usize,
}

impl ObservationFactRows {
    fn next_position(&mut self) -> usize {
        self.produced += 1;
        self.produced - 1
    }

    /// A required row; whether both collections hold it.
    fn require(
        &mut self,
        private: Value,
        public: Value,
        target_count: usize,
    ) -> RuntimeContractResult<bool> {
        let position = self.next_position();
        let private = self.private.admit(position, private, target_count)?;
        let public = self.public.admit(position, public, target_count)?;
        Ok(private && public)
    }

    /// A required row that is admitted only while `reserve`, a later required row, still fits
    /// after it in both collections; otherwise both count it as omitted. Whether it was
    /// admitted.
    fn require_before(
        &mut self,
        private: Value,
        public: Value,
        target_count: usize,
        reserve: &Value,
    ) -> RuntimeContractResult<bool> {
        if self.private.fits_before(&private, target_count, reserve)?
            && self.public.fits_before(&public, target_count, reserve)?
        {
            return self.require(private, public, target_count);
        }
        self.private.facts.omit(target_count);
        self.public.facts.omit(target_count);
        Ok(false)
    }

    /// A row of `tier`, admitted by [`Self::finish`]; its index for [`Self::request`].
    fn defer(
        &mut self,
        tier: DeferredTier,
        private: Value,
        public: Value,
        target_count: usize,
    ) -> usize {
        let position = self.next_position();
        self.deferred.push(DeferredFact {
            tier,
            position,
            private,
            public,
            target_count,
        });
        self.deferred.len() - 1
    }

    /// Moves the waiting row `index` to the requested tier.
    fn request(&mut self, index: usize) {
        if let Some(row) = self.deferred.get_mut(index) {
            row.tier = DeferredTier::Requested;
        }
    }

    /// Admits the waiting rows, the requested ones first, and answers
    /// `(private_facts, facts)`.
    fn finish(mut self) -> RuntimeContractResult<(ObservationFacts, ObservationFacts)> {
        let mut deferred = std::mem::take(&mut self.deferred);
        // A stable sort: each tier keeps its production order.
        deferred.sort_by_key(|row| row.tier);
        for row in deferred {
            self.private
                .admit(row.position, row.private, row.target_count)?;
            self.public
                .admit(row.position, row.public, row.target_count)?;
        }
        Ok((self.private.finish(), self.public.finish()))
    }
}
fn role_name(role: PageTargetRole) -> &'static str {
    match role {
        PageTargetRole::Required => "required",
        PageTargetRole::AnyOf => "any_of",
        PageTargetRole::Optional => "optional",
        PageTargetRole::Forbidden => "forbidden",
    }
}

fn geometry(input: &DriveSemanticInput) -> Result<Geometry, OnlineObservationError> {
    let integer = |value: i32| u32::try_from(value).map_err(|_| fact_error("negative geometry"));
    let rect = |value: PackRect| -> Result<projection::Rect, OnlineObservationError> {
        Ok(projection::Rect {
            x: integer(value.x)?,
            y: integer(value.y)?,
            width: integer(value.width)?,
            height: integer(value.height)?,
        })
    };
    let point = |value: crate::DrivePoint| -> Result<projection::Point, OnlineObservationError> {
        Ok(projection::Point {
            x: integer(value.x)?,
            y: integer(value.y)?,
        })
    };
    match input {
        DriveSemanticInput::Tap {
            rect: value,
            point: position,
        } => Ok(Geometry::Tap {
            rect: rect(*value)?,
            point: point(*position)?,
        }),
        DriveSemanticInput::Drag {
            from_rect,
            to_rect,
            from,
            to,
            duration_ms,
        } => Ok(Geometry::Drag {
            from_rect: rect(*from_rect)?,
            to_rect: rect(*to_rect)?,
            from: point(*from)?,
            to: point(*to)?,
            duration_ms: *duration_ms,
        }),
        DriveSemanticInput::TargetCenter { .. } | DriveSemanticInput::TargetOffset { .. } => {
            Err(fact_error("target geometry unresolved"))
        }
    }
}

/// Workflow #390 LAB-2 item 7: an `offset` click's box on this frame, from the box its template
/// matched ([`crate::drive_offset_rect`]); a target that did not pass, or matched no template
/// box, gives none.
fn offset_target_geometry(
    value: &TargetEvaluation,
    offset: PackRect,
) -> Result<Option<Geometry>, OnlineObservationError> {
    let Some(template) = value.template.filter(|_| value.passed) else {
        return Ok(None);
    };
    let rect = crate::drive_offset_rect(
        PackRect {
            x: template.x,
            y: template.y,
            width: template.width,
            height: template.height,
        },
        template.scale_milli,
        offset,
    )
    .map_err(fact_error)?;
    geometry(&DriveSemanticInput::Tap {
        rect,
        point: drive_rect_center(rect).map_err(fact_error)?,
    })
    .map(Some)
}

/// Workflow #522 S4c fix round 1: an element's geometry from the target it follows
/// ([`target_geometry`], [`offset_target_geometry`]).
enum TargetGeometry {
    /// The box and its point, or none (a target that did not pass, or that gives no box).
    Resolved(Option<Geometry>),
    /// The target's declared `click`, placed with the anchor the target declares, does not lie
    /// wholly inside the scale frame (`outside_frame`): this element alone is not actionable.
    OutsideFrame,
}

/// A passed target's box on this frame and the point at its centre: the box its template matched,
/// as found (Workflow #392 DA-2b-C1: on a translation's scale frame, in its pixels); else the
/// target's declared `click`, in base pixels, placed on a translation's scale frame as a declared
/// box is ([`placed_geometry`]). A target that did not pass, or declares no click, gives none.
/// Workflow #522 S4c fix round 1: a declared click whose target declares its anchor and which that
/// anchor does not place wholly inside the scale frame is [`TargetGeometry::OutsideFrame`], not a
/// refusal of the whole observation: a run never presses that box.
fn target_geometry(
    value: &TargetEvaluation,
    evaluator: &RecognitionEvaluator,
    translation: Option<&DisplayMap>,
) -> Result<TargetGeometry, OnlineObservationError> {
    if !value.passed {
        return Ok(TargetGeometry::Resolved(None));
    }
    let (rect, declared) = if let Some(template) = value.template {
        let found = PackRect {
            x: template.x,
            y: template.y,
            width: template.width,
            height: template.height,
        };
        (found, false)
    } else {
        let declared = evaluator
            .pack()
            .targets
            .iter()
            .find_map(|target| {
                let (id, click) = match target {
                    RecognitionTarget::Template(target) => (&target.id, target.click),
                    RecognitionTarget::Color(target) => (&target.id, target.click),
                    RecognitionTarget::Ocr(target) => (&target.id, target.click),
                    RecognitionTarget::Nn(target) => (&target.id, target.click),
                    RecognitionTarget::ClickOnly(target) => (&target.id, Some(target.click)),
                    // A digest or a share verifies a place and a composite is a check; none is
                    // clicked.
                    RecognitionTarget::ColorDigest(target) => (&target.id, None),
                    RecognitionTarget::ColorShare(target) => (&target.id, None),
                    RecognitionTarget::Composite(target) => (&target.id, None),
                    // Workflow #396 REC-6: a value test compares read values; it is not clicked.
                    RecognitionTarget::ValueTest(target) => (&target.id, None),
                };
                (id == &value.id).then_some(click)
            })
            .ok_or_else(|| fact_error("actual target identity missing from admitted pack"))?;
        let Some(rect) = declared else {
            return Ok(TargetGeometry::Resolved(None));
        };
        (rect, true)
    };
    let tap = geometry(&DriveSemanticInput::Tap {
        rect,
        point: drive_rect_center(rect).map_err(fact_error)?,
    })?;
    if !declared {
        return Ok(TargetGeometry::Resolved(Some(tap)));
    }
    // Workflow #522 S4c: a target that declares its anchor has its click placed with it. Fix round
    // 1: placed strictly, as the press would place it; one that does not fit is this element's
    // alone (`invalid_frame_geometry` in the projection). Workflow #522 S4d: with the anchor its
    // click declares of its own (`click_display_anchor`) when it declares one.
    let anchor = crate::contained_task::declared_click_anchor(evaluator, &value.id);
    if let (Some(map), Some(anchor)) = (translation, anchor)
        && let Err(refused) = map.map_input_box(
            DisplayRect::new(
                i64::from(rect.x),
                i64::from(rect.y),
                i64::from(rect.width),
                i64::from(rect.height),
            ),
            Some(actingcommand_display_adapter::Anchor::from(anchor)),
        )
        && refused.problem == actingcommand_display_adapter::DisplayProblem::OutsideFrame
    {
        return Ok(TargetGeometry::OutsideFrame);
    }
    placed_geometry(tap, translation, anchor).map(|placed| TargetGeometry::Resolved(Some(placed)))
}

/// Realtime S3 (`contracts/runtime-interface.md`, `RealtimeControl`): a pause or resume click of a
/// realtime declaration on an observation's frame, as the projection resolves an element of the
/// same click. A `target` click is the box the target's evaluation gives ([`target_geometry`]), an
/// `offset` click the box at the corner of the box its template matched
/// ([`offset_target_geometry`]), each from the target's evaluations on the frame (`actual`); a
/// `rect` click is its declared box, placed on a translation's scale frame as a declared box is
/// ([`placed_geometry`]). `None` where the target did not pass, gives no box, does not lie inside
/// the scale frame, was not evaluated, or its evaluations disagree, and for a box beyond an `i32`:
/// such a click is not pressed on this frame. Realtime S3 fix round 1 (the coordinator's rulings of
/// 12-20 on S3, item 7): a click that follows a target resolves only where the one judgement of a
/// click's box, [`RealtimeClick::presses_on`] over [`crate::realtime_target_box`], gives it one,
/// the judgement the tools' check of the declaration reads too.
fn realtime_click_geometry(
    click: &RealtimeClick,
    actual: &[(Option<String>, PageTargetEvaluation)],
    evaluator: &RecognitionEvaluator,
    translation: Option<&DisplayMap>,
) -> Result<Option<Geometry>, OnlineObservationError> {
    if let Some(target_id) = click.target_id() {
        let boxed = crate::contained_task::realtime_target_box_of(evaluator, target_id);
        if !boxed.is_some_and(|boxed: RealtimeTargetBox| click.presses_on(boxed)) {
            return Ok(None);
        }
    }
    let pack = |value: &RealtimeBox| -> Option<PackRect> {
        Some(PackRect {
            x: i32::try_from(value.x).ok()?,
            y: i32::try_from(value.y).ok()?,
            width: i32::try_from(value.width).ok()?,
            height: i32::try_from(value.height).ok()?,
        })
    };
    let (target_id, offset) = match click {
        RealtimeClick::Rect(declared) => {
            let Some(rect) = pack(declared) else {
                return Ok(None);
            };
            let tap = geometry(&DriveSemanticInput::Tap {
                rect,
                point: drive_rect_center(rect).map_err(fact_error)?,
            })?;
            return placed_geometry(tap, translation, None).map(Some);
        }
        RealtimeClick::Target { target_id } => (target_id, None),
        RealtimeClick::Offset { target_id, offset } => match pack(offset) {
            Some(offset) => (target_id, Some(offset)),
            None => return Ok(None),
        },
    };
    let mut resolved = Vec::new();
    for (_, value) in actual
        .iter()
        .filter(|(_, value)| value.target_id == *target_id)
    {
        resolved.push(match offset {
            Some(offset) => offset_target_geometry(&value.evaluation, offset)?,
            None => match target_geometry(&value.evaluation, evaluator, translation)? {
                TargetGeometry::Resolved(geometry) => geometry,
                TargetGeometry::OutsideFrame => None,
            },
        });
    }
    Ok(match resolved.split_first() {
        Some((first, rest)) if rest.iter().all(|other| other == first) => first.clone(),
        _ => None,
    })
}

fn redact_row(mut value: Value, metadata: &projection::VerifiedProjectionMetadata) -> Value {
    fn visit(
        value: &mut Value,
        metadata: &projection::VerifiedProjectionMetadata,
        restricted: bool,
    ) {
        match value {
            Value::Array(values) => {
                for value in values {
                    visit(value, metadata, restricted);
                }
            }
            Value::Object(object) => {
                let local = object
                    .get("target_id")
                    .and_then(Value::as_str)
                    .map(|id| metadata.target_privacy(id) != Some(Privacy::Public));
                let restricted = local.unwrap_or(restricted);
                if restricted {
                    for key in ["message", "evaluation", "text", "value", "detail"] {
                        if object.contains_key(key) {
                            object.insert(key.to_string(), Value::Null);
                        }
                    }
                    if local.is_some() {
                        object.insert("redacted".to_string(), Value::Bool(true));
                    }
                }
                // A page/batch error message can contain nested target details; typed cause stays.
                if object.contains_key("completed_targets") {
                    object.insert("message".to_string(), Value::Null);
                }
                for value in object.values_mut() {
                    visit(value, metadata, restricted);
                }
            }
            _ => {}
        }
    }
    visit(&mut value, metadata, true);
    value
}
