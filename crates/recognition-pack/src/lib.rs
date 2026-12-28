// SPDX-License-Identifier: AGPL-3.0-only

use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{
    CLICK_DISPLAY_ANCHOR_MEMBER, DISPLAY_ANCHOR_MEMBER, DisplayAnchor, OcrAnchorMatch,
    OcrRegionEvidence, OcrRegionOffset, OcrRegionRect, OcrRegionUnresolvedReason,
};
// #479 TPL-ALLOW: an instance's template score allowance, the one rule of every template
// comparison of its frames, and its evidence.
pub use actingcommand_contract::{
    TemplateAllowance, TemplateAllowanceEvidence, TemplateReach, TemplateSmoothingEvidence,
};
use actingcommand_recognition as recognition;
use recognition::color_area::{ShareRule, ShareRuleError};
use recognition::color_digest::{
    self, ColorDigest, ColorDigestAlgorithm, ColorDigestError, ColorDigestGrid,
    ColorDigestThresholds,
};
use recognition::{MatchMetric, Scene, SceneLayoutKey};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// An OCR region between two templates.
mod between_templates;
mod candidate_consensus;
mod candidate_identity;
mod candidate_layout;
mod codes;
// Workflow #392 DA-V: an evaluator reads each template from an instance's first variant that
// holds it.
#[cfg(test)]
mod gate_392_da_v;
// Workflow #411 B3.
#[cfg(test)]
mod gate_411_b3;
// Workflow #411 A58, #428 CFL-2: recognition preprocessing on OCR reads.
#[cfg(test)]
mod gate_cfl2;
mod ocr_preprocess;
// #463 PRIV-1: the one list of a pack's read regions.
mod read_regions;
// Workflow #392 DA-2b-A: a pack's regions placed for a scene of a translated frame.
mod scene_placement;
mod target_consensus;
// Workflow #396 REC-7.
mod template_mask;
// Workflow #396 REC-5.
mod template_scales;
// Workflow #411 B13: brightness and contrast floors of template targets.
#[cfg(test)]
mod gate_411_bt_b13;
mod template_luma;
// Workflow #396 REC-2.
mod target_unique;
mod text_locate;
mod unmet_target;
// Workflow #396 REC-6.
mod value_test;
// Workflow #411 B1 (slice BT-B1): a number's dictionary, and an agreement admitted.
#[cfg(test)]
mod gate_411_bt_b1;
// Workflow #522 S4b: a box's display anchor, as the pack reader takes and refuses it.
#[cfg(test)]
mod gate_522_s4b;
// Workflow #522 S4d: a target's click's own anchor, as the pack reader takes and refuses it.
#[cfg(test)]
mod gate_522_s4d;
// Workflow #522 S4e: a candidate layout's anchor, as the pack reader takes and refuses it.
#[cfg(test)]
mod gate_522_s4e;
// The share of an area's pixels near a few colors, as the pack reads and evaluates it.
#[cfg(test)]
mod gate_color_share;
pub use ocr_preprocess::{
    OcrPreprocess, OcrPreprocessEvidence, OcrPreprocessScope, OcrSharedReadEvidence,
    PreprocessRefusal, shared_otsu_refusal,
};
pub use read_regions::{
    PackReadArea, PackReadKind, PackReadRegion, PackReadingDeclarations, PackReads,
};
pub use recognition::SearchClock;
pub use target_consensus::{TargetConsensus, TargetSampleRecorder};
pub use target_unique::{TargetUnique, TargetUniquenessEvidence};
pub use template_luma::TemplateLumaFloor;
pub use template_mask::{TEMPLATE_FLAT_FIELD_MARGIN_MILLI, TEMPLATE_MASK_MIN_PIXELS, scored_mask};
pub use template_scales::{TEMPLATE_SCALED_MIN_SIDE, TemplateScales, searched_factors};
pub use text_locate::{
    OcrLocate, OcrLocateBlocks, OcrLocateCells, OcrLocateGapFactor, OcrLocateLineMerge,
    OcrLocateLineMergeKeyword, OcrLocateNormalize, OcrLocatedEvidence, OcrProviderBlocks,
    OcrProviderDetection, TEXT_READ_MAX_CALLS, TextReadBudgetOverrun, TextReadCount,
};
pub use value_test::{
    ValueTestConst, ValueTestEvaluation, ValueTestOperand, ValueTestPart, ValueTestRight,
    ValueTestTarget, ValueTestValue,
};

pub use candidate_consensus::{
    CandidateAggregation, CandidateConsensus, CandidateSampleVariant, k_of_n_value,
};

pub use candidate_identity::{
    CandidateIdentityDeclaration, CandidateIdentityEntry, CandidateIdentityRecognition,
    CandidateIdentityTemplate, MAX_IDENTITY_ENTRIES, MAX_IDENTITY_TEMPLATES, normalize_name,
};
// Workflow #463 SEL-GRID G2: why a name read no identity, in a select's refusal's words.
pub use candidate_identity::CandidateUnreadCause;
// Workflow #503 LIST-A: the mark the mapping gives a read of a name (known, unread, none of the
// wanted keys).
pub use candidate_identity::CandidateNameMark;
// Workflow #503 LIST-A3: the nearest wanted name of a read of a name, and the read with what the
// mapping says of it, for the dry run of a list reading.
pub use candidate_identity::{CandidateNameReading, CandidateNearestName};
// Workflow #503 LIST-B: a `repeated_anchor` layout's picture pool, its two kinds of entry, and the
// judgement of one read of it.
pub use candidate_identity::{
    CandidatePictureKey, CandidatePictureOther, CandidatePictureReading, CandidatePoolScore,
    CandidatePoolTemplate, MAX_LAYOUT_IDENTITY_TEMPLATES,
};

pub use codes::{
    RecognitionPackCode, RecognitionPackLocation, TargetMatchKind, TextReadBudget,
    UnmetTargetProblem, ValueOp, ValueProblem, ValueSide,
};
// Since 0.12.198: why a target that did not pass did not, in one word.
pub use unmet_target::UnmetTarget;

pub use candidate_layout::{
    CANDIDATE_FEATURE_FAILED, CANDIDATE_FEATURE_PROVIDER_MISSING, CANDIDATE_LAYOUT_UNKNOWN,
    CandidateFeatureDeclaration, CandidateFeatureValue, CandidateIntegerDeclaration,
    CandidateLayout, CandidateOrder, CandidateProjectionFailure, CandidateSharedOcr, CandidateSlot,
    TargetSearch, UnknownIdentityHandling,
};
// Workflow #463 SEL-GRID G2: the lines of a shared read's name boxes, and what a name's read saw.
pub use candidate_layout::{CandidateNameBlock, CandidateNameRead, CandidateSharedLines};
// Workflow #503 LIST-B: what the mapping judged of a layout's pool beside a projection.
pub use candidate_layout::{CandidatePoolJudgements, CandidatePoolTiming, JudgedProjection};
// Workflow #506 S5: a check that stands for a number, of a layout's integer or of a reading mark.
pub use candidate_layout::{CandidateSeenFeature, check_confidence_milli};

pub type RecognitionPackResult<T> = Result<T, RecognitionPackError>;

const MAX_VISION_TIMEOUT_MS: u64 = 60_000;
const MAX_VISION_LANGUAGES: usize = 8;
const MAX_VISION_EXPECTED_VALUES: usize = 64;
const MAX_VISION_LABELS: usize = 256;
const MAX_VISION_STRING_BYTES: usize = 4_096;
const MAX_OCR_TEXT_BYTES: usize = 64 * 1024;
const MAX_OCR_BLOCKS: usize = 1_024;
const MAX_VISION_RESULTS: usize = 1_024;
const MAX_TEMPLATE_REGION_EVALUATIONS: usize = 64;
/// The only schema that declares `color_digest` and `composite` targets, a per-target color
/// `max_distance` and `candidate_layouts`. Every other construct keeps its schema 0.6 rules.
const SCHEMA_0_7: &str = "0.7";
const COMPOSITE_MEMBERS: std::ops::RangeInclusive<usize> = 2..=8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RecognitionPackErrorSeverity {
    Fatal,
    Unresolved,
}

/// Each variant names one registered code (Workflow #378 A2-P); its serde spelling is that
/// code's spelling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RecognitionPackErrorCode {
    #[serde(rename = "recognition_pack_invalid")]
    InvalidPackage,
    #[serde(rename = "recognition_pack_target_unsupported")]
    UnsupportedTarget,
    #[serde(rename = "recognition_pack_provider_missing")]
    VisionProviderMissing,
    #[serde(rename = "recognition_pack_provider_failed")]
    VisionProviderFailure,
    #[serde(rename = "recognition_pack_provider_response_invalid")]
    VisionProviderInvalidResponse,
    #[serde(rename = "ocr_region_unresolved")]
    RegionUnresolved,
    /// Workflow #396 REC-1: a text read refused to conclude (its outcome says why).
    #[serde(rename = "recognition_pack_text_read_refused")]
    TextReadRefused,
}

impl RecognitionPackErrorCode {
    /// The registered code this variant names.
    pub const fn code(self) -> Code {
        match self {
            Self::InvalidPackage => RecognitionPackCode::RecognitionPackInvalid.code(),
            Self::UnsupportedTarget => RecognitionPackCode::RecognitionPackTargetUnsupported.code(),
            Self::VisionProviderMissing => {
                RecognitionPackCode::RecognitionPackProviderMissing.code()
            }
            Self::VisionProviderFailure => {
                RecognitionPackCode::RecognitionPackProviderFailed.code()
            }
            Self::VisionProviderInvalidResponse => {
                RecognitionPackCode::RecognitionPackProviderResponseInvalid.code()
            }
            Self::RegionUnresolved => RecognitionPackCode::OcrRegionUnresolved.code(),
            Self::TextReadRefused => RecognitionPackCode::RecognitionPackTextReadRefused.code(),
        }
    }
}

/// SCAN-MEASURED (`contracts/business-identity-consensus.md`, the select step's budget): why a
/// read's time gate refused it before the read started, against its context's sample deadline.
/// A candidate projection's caller tells the two apart by it; the error keeps its message and its
/// code ([`RecognitionPackError::sample_time_refusal`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleTimeRefusal {
    /// The sample deadline had passed when the read was to start.
    DeadlinePassed,
    /// Something was left of the sample deadline, less than the read's own limit `required_ms`:
    /// its declared timeout, or the timeouts of the reads it still had to make.
    BudgetShort { required_ms: u64 },
}

impl SampleTimeRefusal {
    /// The gate of a read that may not start at or past `deadline`: `DeadlinePassed` when `now`
    /// is there.
    pub(crate) fn passed(deadline: std::time::Instant, now: std::time::Instant) -> Option<Self> {
        (now >= deadline).then_some(Self::DeadlinePassed)
    }

    /// The gate of a read whose own limit is `required_ms`: refused when that is longer than what
    /// is left of `deadline` at `now`; `DeadlinePassed` when nothing is left, `BudgetShort`
    /// otherwise.
    pub(crate) fn short_of(
        deadline: std::time::Instant,
        now: std::time::Instant,
        required_ms: u64,
    ) -> Option<Self> {
        let left = deadline.saturating_duration_since(now);
        if std::time::Duration::from_millis(required_ms) <= left {
            None
        } else if left.is_zero() {
            Some(Self::DeadlinePassed)
        } else {
            Some(Self::BudgetShort { required_ms })
        }
    }

    /// The gate of a read that may neither start past `deadline` nor without `required_ms` left
    /// of it: [`Self::passed`], then [`Self::short_of`].
    pub(crate) fn passed_or_short_of(
        deadline: std::time::Instant,
        now: std::time::Instant,
        required_ms: u64,
    ) -> Option<Self> {
        Self::passed(deadline, now).or_else(|| Self::short_of(deadline, now, required_ms))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecognitionPackError {
    severity: RecognitionPackErrorSeverity,
    code: RecognitionPackErrorCode,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<Box<OcrRegionEvidence>>,
    /// Boxed: only a timed template failure carries it, and inline it would put the error,
    /// with the outcome of Workflow #396 REC-1, at clippy's large-error threshold.
    #[serde(skip_serializing_if = "Option::is_none")]
    timing: Option<Box<actingcommand_contract::TemplateMatchTimingObservation>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    declaration_issue: Option<Box<actingcommand_contract::ResourceDeclarationIssue>>,
    #[serde(skip)]
    ppocr_diagnostics: actingcommand_contract::PpocrDiagnostics,
    #[serde(skip_serializing_if = "Option::is_none")]
    sample: Option<Box<actingcommand_contract::TaskDiagnosticSampleData>>,
    /// Workflow #396 REC-1: the registered outcome of a text read that refused to conclude;
    /// REC-2: of a unique template search past its limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<Outcome>,
    /// SCAN-MEASURED: which of its two refusals a read's time gate gave; none for every other
    /// error. Never serialized: the error's bytes are those it had before.
    #[serde(skip)]
    sample_time: Option<SampleTimeRefusal>,
    /// Since 0.12.186: whether the vision provider ran out of the request's own time
    /// ([`Self::provider_timed_out`]). Never serialized, as `sample_time`.
    #[serde(skip)]
    provider_timed_out: bool,
}

impl RecognitionPackError {
    pub fn fatal(message: impl Into<String>) -> Self {
        Self::fatal_with_code(RecognitionPackErrorCode::InvalidPackage, message)
    }

    pub fn fatal_with_code(code: RecognitionPackErrorCode, message: impl Into<String>) -> Self {
        Self {
            severity: RecognitionPackErrorSeverity::Fatal,
            code,
            message: message.into(),
            region: None,
            timing: None,
            declaration_issue: None,
            ppocr_diagnostics: Vec::new(),
            sample: None,
            outcome: None,
            sample_time: None,
            provider_timed_out: false,
        }
    }

    /// SCAN-MEASURED: the refusal of a read's time gate, `refusal`, as the fatal error such a gate
    /// has always returned (`message`, its code unchanged), now saying which of the two it is.
    pub(crate) fn refused_in_time(message: &'static str, refusal: SampleTimeRefusal) -> Self {
        let mut error = Self::fatal(message);
        error.sample_time = Some(refusal);
        error
    }

    /// SCAN-MEASURED: which refusal of a read's time gate this error is, if it is one: the sample
    /// deadline had passed, or less of it was left than the read's own limit.
    pub fn sample_time_refusal(&self) -> Option<SampleTimeRefusal> {
        self.sample_time
    }

    /// Since 0.12.186 (the coordinator's rulings of 12-26 on the review of the unknown screen's
    /// loop, item 4 of those that do not block): whether the vision provider ran out of the
    /// request's own time, its wait for a model another request held included
    /// ([`VisionProviderErrorCode::Timeout`]). Such a failure is of its moment and says nothing of
    /// the frame: the same read made later may end otherwise.
    pub fn provider_timed_out(&self) -> bool {
        self.provider_timed_out
    }

    /// A text read that refused to conclude, under its registered outcome (Workflow #396).
    pub(crate) fn text_read(outcome: Outcome) -> Self {
        let mut error = Self::fatal_with_code(
            RecognitionPackErrorCode::TextReadRefused,
            outcome.to_string(),
        );
        error.outcome = Some(outcome);
        error
    }

    /// Workflow #392 DA-2b-A: a region of `owner` (a target or a candidate layout) that a scene's
    /// layout does not place, under the display adapter's own outcome.
    pub(crate) fn unplaced(owner: &str, member: &str, outcome: Outcome) -> Self {
        let mut error = Self::fatal(format!(
            "'{owner}' {member} is not placed on the scene: {outcome}"
        ));
        error.outcome = Some(outcome);
        error
    }

    /// The registered outcome of an evaluation that refused to conclude: a text read
    /// (Workflow #396 REC-1) or a unique template search past its limit (REC-2); Workflow #392
    /// DA-2b-A: or a region a scene's layout does not place (`display_map_unresolved`).
    pub fn outcome(&self) -> Option<&Outcome> {
        self.outcome.as_ref()
    }

    pub fn severity(&self) -> RecognitionPackErrorSeverity {
        self.severity
    }

    pub fn code(&self) -> RecognitionPackErrorCode {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn sample(&self) -> Option<&actingcommand_contract::TaskDiagnosticSampleData> {
        self.sample.as_deref()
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

    pub fn region(&self) -> Option<&OcrRegionEvidence> {
        self.region.as_deref()
    }

    pub fn timing(&self) -> Option<&actingcommand_contract::TemplateMatchTimingObservation> {
        self.timing.as_deref()
    }

    pub fn declaration_issue(&self) -> Option<&actingcommand_contract::ResourceDeclarationIssue> {
        self.declaration_issue.as_deref()
    }

    fn at_declaration(
        mut self,
        pointer: String,
        reason: actingcommand_contract::ResourceDeclarationReason,
    ) -> Self {
        self.declaration_issue = Some(Box::new(actingcommand_contract::ResourceDeclarationIssue {
            declaration_file: "recognition.pack.json".to_string(),
            field_path: pointer,
            schema_version: None,
            reason,
        }));
        self
    }

    fn with_region(mut self, region: &OcrRegionEvidence) -> Self {
        self.region = Some(Box::new(region.clone()));
        self
    }
}

impl fmt::Display for RecognitionPackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.severity {
            RecognitionPackErrorSeverity::Fatal => {
                write!(f, "fatal recognition pack error: {}", self.message)
            }
            RecognitionPackErrorSeverity::Unresolved => {
                write!(f, "recognition region unresolved: {}", self.message)
            }
        }
    }
}

impl Error for RecognitionPackError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PackRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl From<PackRect> for recognition::Rect {
    fn from(rect: PackRect) -> Self {
        recognition::Rect {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PackRegion {
    TemplateRelative(TemplateRelativeRegion),
    Rect(PackRect),
    Keyword(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum TemplateRelativeRegion {
    TemplateRelative {
        anchor_target_id: String,
        offset: OcrRegionOffset,
        width: i32,
        height: i32,
    },
    /// An OCR region between two templates (`contracts/ocr-fields.md`, "A region between two
    /// templates"): its left bound the left anchor's matched right edge plus `left.inset`, its
    /// right bound the right anchor's matched left edge minus `right.inset`, its top the top of
    /// the `top.from` anchor's match plus `top.offset`, `height` tall; one narrower than
    /// `min_width` is not read. Every member is declared; nothing falls back to a fixed box.
    BetweenTemplates {
        left: BetweenEdge,
        right: BetweenEdge,
        top: BetweenTop,
        height: i32,
        min_width: i32,
    },
}

/// One side of a region between two templates: its anchor template and the inset of its bound
/// from that anchor's matched edge, toward the region.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BetweenEdge {
    pub anchor_target_id: String,
    pub inset: i32,
}

/// The top of a region between two templates: the side whose anchor it follows and its offset
/// from the top of that anchor's match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BetweenTop {
    pub from: actingcommand_contract::OcrBetweenSide,
    pub offset: i32,
}

impl TemplateRelativeRegion {
    /// The anchor templates the region hangs on: one beside a `template_relative` region, the
    /// left and the right one between two templates.
    pub fn anchor_target_ids(&self) -> Vec<&str> {
        match self {
            Self::TemplateRelative {
                anchor_target_id, ..
            } => vec![anchor_target_id.as_str()],
            Self::BetweenTemplates { left, right, .. } => vec![
                left.anchor_target_id.as_str(),
                right.anchor_target_id.as_str(),
            ],
        }
    }
}

/// Whether `region` is a region between two templates.
pub fn is_between_templates(region: &PackRegion) -> bool {
    matches!(
        region,
        PackRegion::TemplateRelative(TemplateRelativeRegion::BetweenTemplates { .. })
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackCoordinateSpace {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecognitionPack {
    pub schema_version: String,
    pub game: Option<String>,
    pub server: Option<String>,
    pub locale: Option<String>,
    pub coordinate_space: Option<PackCoordinateSpace>,
    #[serde(default)]
    pub defaults: RecognitionDefaults,
    pub targets: Vec<RecognitionTarget>,
    /// Schema 0.7: the candidate layouts the pack's pages declare; absent means none.
    #[serde(default)]
    pub candidate_layouts: Vec<CandidateLayout>,
    #[serde(default)]
    pub target_consensus: std::collections::BTreeMap<String, TargetConsensus>,
}

impl RecognitionPack {
    /// The threshold a template target's score is judged by: its own, else the pack's default.
    /// Workflow #392 DA-L0 fix round 1: the one place that order is written; every evaluation of
    /// a template and the Lab's layout probe take it here.
    pub fn template_threshold(&self, target: &TemplateTarget) -> f32 {
        target.threshold.unwrap_or(self.defaults.template_threshold)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct RecognitionDefaults {
    #[serde(default = "default_template_threshold")]
    pub template_threshold: f32,
    #[serde(default = "default_color_max_distance")]
    pub color_max_distance: f32,
    #[serde(default = "default_match_metric")]
    pub match_metric: RecognitionMatchMetric,
}

impl Default for RecognitionDefaults {
    fn default() -> Self {
        Self {
            template_threshold: default_template_threshold(),
            color_max_distance: default_color_max_distance(),
            match_metric: default_match_metric(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecognitionMethod {
    #[default]
    Ncc,
    RgbCount,
    HsvCount,
}

impl RecognitionMethod {
    /// The pack spelling (the serde spelling).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ncc => "ncc",
            Self::RgbCount => "rgb_count",
            Self::HsvCount => "hsv_count",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RecognitionMask {
    Range { lower: u8, upper: u8 },
    Bitmap { path: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecognitionMatchMetric {
    CcorrNormed,
    CcoeffNormed,
}

impl RecognitionMatchMetric {
    fn as_match_metric(self) -> MatchMetric {
        match self {
            Self::CcorrNormed => MatchMetric::CrossCorrelationNormalized,
            Self::CcoeffNormed => MatchMetric::CorrelationCoefficientNormalized,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RecognitionTarget {
    Template(TemplateTarget),
    Color(ColorTarget),
    ClickOnly(ClickOnlyTarget),
    Ocr(OcrTarget),
    Nn(NnTarget),
    ColorDigest(ColorDigestTarget),
    /// Schema 0.7: the share of an area's pixels near one of a few colors (`package` 58).
    ColorShare(ColorShareTarget),
    Composite(CompositeTarget),
    /// Schema 0.7: a comparison of read values (Workflow #396 REC-6).
    ValueTest(ValueTestTarget),
}

#[derive(Debug, Clone, Deserialize)]
pub struct TemplateTarget {
    pub id: String,
    pub template_path: String,
    pub region: PackRegion,
    #[serde(default)]
    pub threshold: Option<f32>,
    #[serde(default)]
    pub method: RecognitionMethod,
    pub mask: Option<RecognitionMask>,
    pub rect_move: Option<PackRect>,
    pub color_check: Option<ColorCheck>,
    pub click: Option<PackRect>,
    /// Schema 0.7: a second place within this margin fails the target (Workflow #396 REC-2).
    #[serde(default)]
    pub unique: Option<TargetUnique>,
    /// Schema 0.7: the factors the template is resampled by and searched at, in the order that
    /// breaks ties (Workflow #396 REC-5); absent means the template as declared.
    #[serde(default)]
    pub scales: Option<TemplateScales>,
    /// Schema 0.7: the least brightness and contrast, relative to the template, of the window a
    /// candidate matched (Workflow #411 B13); absent means no floor.
    #[serde(default)]
    pub luma_floor: Option<TemplateLumaFloor>,
    /// Workflow #522 S4b (`package` 49): the anchor its search region of four numbers moves with
    /// on a translated scene, and its rectangular colour check that names none of its own; absent
    /// means each is placed as before.
    #[serde(default)]
    pub display_anchor: Option<DisplayAnchor>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ColorTarget {
    pub id: String,
    pub region: PackRect,
    pub expected: [u8; 3],
    pub click: Option<PackRect>,
    /// Schema 0.7: this target's color threshold; absent means `defaults.color_max_distance`.
    #[serde(default)]
    pub max_distance: Option<f32>,
    /// Schema 0.7 (Workflow #411 B3): 1..=7 further colors the target accepts besides
    /// `expected`; absent means `expected` alone.
    #[serde(default)]
    pub alternatives: Option<Vec<[u8; 3]>>,
    /// Workflow #522 S4b (`package` 49): the anchor its region moves with on a translated scene;
    /// absent means as before.
    #[serde(default)]
    pub display_anchor: Option<DisplayAnchor>,
    /// Workflow #522 S4d (`package` 51): the anchor its `click` moves with on a translated scene;
    /// absent means [`Self::display_anchor`], and without that as before.
    #[serde(default)]
    pub click_display_anchor: Option<DisplayAnchor>,
}

/// Workflow #411 B3: a color probe or check declares at most this many `alternatives`, so it
/// accepts at most eight colors with `expected`.
pub const MAX_COLOR_ALTERNATIVES: usize = 7;

/// Schema 0.7 `color_digest.v1` verifier of one fixed rectangle. It never locates anything
/// and has no default threshold.
#[derive(Debug, Clone, Deserialize)]
pub struct ColorDigestTarget {
    pub id: String,
    pub region: PackRect,
    pub algorithm: String,
    pub columns: u32,
    pub rows: u32,
    pub cells: String,
    #[serde(default)]
    pub exclude_cells: Vec<u32>,
    pub max_mean_milli: u32,
    #[serde(default)]
    pub max_cell: Option<u32>,
    /// Workflow #522 S4b (`package` 49): the anchor its region moves with on a translated scene;
    /// absent means as before.
    #[serde(default)]
    pub display_anchor: Option<DisplayAnchor>,
}

/// Schema 0.7 `color_share` verifier of one fixed rectangle (`contracts/resource-declarations.md`,
/// "A share of an area's pixels"): it passes when at least `min_milli` thousandths of the region's
/// pixels are near one of `colors`, within `tolerance` on each of R, G and B. It never locates
/// anything, and nothing of it is defaulted.
#[derive(Debug, Clone, Deserialize)]
pub struct ColorShareTarget {
    pub id: String,
    pub region: PackRect,
    pub colors: Vec<[u8; 3]>,
    pub tolerance: u8,
    pub min_milli: u32,
    /// The anchor its region moves with on a translated scene; absent means moved by the zone of
    /// its centre, as every positional box.
    #[serde(default)]
    pub display_anchor: Option<DisplayAnchor>,
}

impl ColorShareTarget {
    /// The one rule of a declared share over this target's region; a region without a positive size
    /// holds no share. On a translated scene a region without an anchor may be cut to the frame, and
    /// the rule is then asked of what is left of it: what it refuses there is an error of the
    /// evaluation, never a verdict.
    fn rule(&self) -> Result<ShareRule, ShareRuleError> {
        let side = |length: i32| u32::try_from(length).unwrap_or(0);
        ShareRule::new(
            self.colors.clone(),
            self.tolerance,
            self.min_milli,
            (side(self.region.width), side(self.region.height)),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompositeMode {
    AllOf,
    AnyOf,
}

/// Schema 0.7 named check over 2..=8 existing targets. Every member is evaluated; the
/// thresholds stay on the members. A composite is never clicked, located or nested.
#[derive(Debug, Clone, Deserialize)]
pub struct CompositeTarget {
    pub id: String,
    pub mode: CompositeMode,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ClickOnlyTarget {
    pub id: String,
    pub click: PackRect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcrMatchMode {
    Exact,
    Contains,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OcrTarget {
    pub id: String,
    pub region: PackRegion,
    pub languages: Vec<String>,
    pub timeout_ms: u64,
    pub match_mode: OcrMatchMode,
    pub expected: Vec<String>,
    pub case_sensitive: bool,
    pub minimum_confidence: f32,
    pub model_ref: String,
    pub model_sha256: String,
    pub click: Option<PackRect>,
    /// Schema 0.7: find the text block by block and give its box (Workflow #396 REC-1).
    #[serde(default)]
    pub locate: Option<OcrLocate>,
    /// Schema 0.7, with `locate`: a second matching block within this margin fails the target
    /// (Workflow #396 REC-2).
    #[serde(default)]
    pub unique: Option<TargetUnique>,
    /// Schema 0.7 (Workflow #428 CFL-2): the chain the target's region passes before the
    /// provider reads it (`contracts/recognition-preprocess.md`); absent means the frame itself.
    #[serde(default)]
    pub preprocess: Option<OcrPreprocess>,
    /// Workflow #522 S4b (`package` 49): the anchor its region of four numbers moves with on a
    /// translated scene (a text area, or a region a text is located in); absent means as before.
    #[serde(default)]
    pub display_anchor: Option<DisplayAnchor>,
    /// Workflow #522 S4d (`package` 51): the anchor its `click` moves with on a translated scene;
    /// absent means [`Self::display_anchor`], and without that as before.
    #[serde(default)]
    pub click_display_anchor: Option<DisplayAnchor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NnSelectionMode {
    Best,
    Label,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NnTarget {
    pub id: String,
    pub region: PackRegion,
    pub model_ref: String,
    pub model_sha256: String,
    pub candidate_labels: Vec<String>,
    pub minimum_score: f32,
    pub selection: NnSelectionMode,
    pub expected_label: Option<String>,
    pub timeout_ms: u64,
    pub click: Option<PackRect>,
    /// Workflow #522 S4b (`package` 49): the anchor its region of four numbers moves with on a
    /// translated scene; absent means as before.
    #[serde(default)]
    pub display_anchor: Option<DisplayAnchor>,
    /// Workflow #522 S4d (`package` 51): the anchor its `click` moves with on a translated scene;
    /// absent means [`Self::display_anchor`], and without that as before.
    #[serde(default)]
    pub click_display_anchor: Option<DisplayAnchor>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ColorCheck {
    pub region: PackRegion,
    pub expected: [u8; 3],
    /// Schema 0.7: this check's color threshold; absent means `defaults.color_max_distance`.
    #[serde(default)]
    pub max_distance: Option<f32>,
    /// Schema 0.7 (Workflow #411 B3): 1..=7 further colors the check accepts besides
    /// `expected`; absent means `expected` alone.
    #[serde(default)]
    pub alternatives: Option<Vec<[u8; 3]>>,
    /// Workflow #522 S4b (`package` 49): the anchor its rectangle moves with on a translated scene;
    /// absent means its template's, and without that as before.
    #[serde(default)]
    pub display_anchor: Option<DisplayAnchor>,
}

impl ColorCheck {
    pub fn validate_for_template(&self, target_id: &str) -> RecognitionPackResult<()> {
        let mut errors = Vec::new();
        match &self.region {
            PackRegion::Rect(rect) => validate_rect_shape(*rect, "color_check.region", &mut errors),
            PackRegion::TemplateRelative(TemplateRelativeRegion::TemplateRelative {
                anchor_target_id,
                width,
                height,
                ..
            }) => {
                if anchor_target_id != target_id {
                    errors.push(
                        "relative color anchor must name the template target itself".to_string(),
                    );
                }
                validate_rect_shape(
                    PackRect {
                        x: 0,
                        y: 0,
                        width: *width,
                        height: *height,
                    },
                    "color_check.region",
                    &mut errors,
                );
            }
            // A region between two templates is an OCR region only.
            PackRegion::TemplateRelative(TemplateRelativeRegion::BetweenTemplates { .. })
            | PackRegion::Keyword(_) => errors
                .push("color_check.region must be a rectangle or template_relative".to_string()),
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(RecognitionPackError::fatal(errors.join("; ")))
        }
    }
}

#[derive(Debug, Clone)]
pub struct RecognitionEvaluator {
    asset_resolver: Arc<dyn AssetResolver>,
    vision_provider: Option<Arc<dyn VisionProvider>>,
    pack: RecognitionPack,
    target_indexes: HashMap<String, usize>,
    unsupported_targets: Vec<UnsupportedRecognitionTarget>,
    /// Workflow #396 REC-2: the clock the 5 s limit of a unique template search is read on.
    search_clock: recognition::SearchClock,
    /// #479 TPL-ALLOW: the template allowance of the instance whose frames this evaluator judges
    /// ([`Self::with_template_allowance`]); none by default. Every template comparison of the
    /// evaluator takes its bar from it ([`TemplateAllowance::bar`]).
    template_allowance: TemplateAllowance,
    /// Workflow #392 DA-V: the variant each template is read from, by its `template_path`, as
    /// [`Self::with_template_variants`] chose it for the instance whose frames this evaluator
    /// judges; empty by default, when every template is read at its own path.
    template_variants: std::collections::BTreeMap<String, String>,
    /// Workflow #392 RM-1: whether a template that did not reach its bar on a scene the frame gate
    /// resampled is compared once more, both sides smoothed ([`Self::with_smoothed_retry`]); on by
    /// default. The Runtime sets it from its configuration's switch, off unless the configuration
    /// turns it on (fix round 1, the coordinator's ruling of 12-06, item 20); since 0.12.199 the
    /// Lab's offline readings set it too, off unless they are told so.
    smoothed_retry: bool,
    /// Workflow #392 DA-2b-A: the layout this evaluator's regions were placed for
    /// ([`Self::on_scene`]); `None` for the package's own evaluator, whose regions are the base's.
    placed_for: Option<SceneLayoutKey>,
    /// Workflow #392 DA-2b-A: this evaluator placed for the layouts of the scenes it was asked
    /// about.
    placed: PlacedEvaluators,
    /// Workflow #522 S4b (`contracts/display-adapter.md` section 8, "A declared anchor"): of a copy
    /// placed for a layout, the targets a box of which, placed with the anchor its package
    /// declares, does not fit the scene, each with its refusal; every lookup of such a target
    /// answers it ([`Self::target`]), so it is read nowhere, and every other target reads as
    /// placed. Empty for the package's own evaluator and for every copy all of whose boxes fit.
    unplaced: std::collections::BTreeMap<String, RecognitionPackError>,
    /// Workflow #522 S4e (`contracts/display-adapter.md` section 8, "Scans"): of a copy placed for a
    /// layout, the candidate layouts a box of which, placed with the anchor the layout declares,
    /// does not fit the scene, each with its refusal; a projection of such a layout answers it
    /// (`SceneEvaluation::project_candidates`), every other layout and every target read as placed.
    /// Empty for the package's own evaluator and for every copy all of whose layouts fit.
    unplaced_layouts: std::collections::BTreeMap<String, RecognitionPackError>,
}

/// Workflow #392 DA-2b-A: the refusal of a scene whose layout is not the one an evaluator's
/// regions were placed for.
const SCENE_NOT_PLACED: &str =
    "the scene's layout is not the one this evaluator's regions were placed for";

/// Workflow #392 DA-2b-A: how many layouts an evaluator keeps its placed copies for; a run's frames
/// keep one map while its geometry holds.
const MAX_PLACED_LAYOUTS: usize = 4;

/// Workflow #392 DA-2b-A: an evaluator placed for one layout, by the layout's key.
type PlacedEntry = (SceneLayoutKey, Arc<RecognitionEvaluator>);

/// Workflow #392 DA-2b-A: the evaluators placed for the layouts of the scenes an evaluator was
/// asked about, the latest [`MAX_PLACED_LAYOUTS`] of them. A clone starts with none, so that a
/// copy whose pack or defaults change never hands out an evaluator placed from the original's.
#[derive(Debug, Default)]
struct PlacedEvaluators(std::sync::Mutex<Vec<PlacedEntry>>);

impl Clone for PlacedEvaluators {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// Workflow #392 DA-2b-A (`contracts/display-adapter.md` sections 4 and 8): an evaluator whose
/// regions lie where a scene shows them ([`RecognitionEvaluator::on_scene`]): the evaluator itself
/// for a scene of base pixels, or a copy of it with every region of its pack placed by the scene's
/// layout.
#[derive(Debug, Clone)]
pub enum PlacedEvaluator<'a> {
    /// The evaluator itself: the scene's pixels are its base's, or it was placed for the scene.
    Base(&'a RecognitionEvaluator),
    /// The evaluator with its regions placed by the scene's layout.
    Placed(Arc<RecognitionEvaluator>),
}

impl std::ops::Deref for PlacedEvaluator<'_> {
    type Target = RecognitionEvaluator;

    fn deref(&self) -> &RecognitionEvaluator {
        match self {
            Self::Base(evaluator) => evaluator,
            Self::Placed(evaluator) => evaluator.as_ref(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct VisionProviderFrame<'a> {
    pub width: u32,
    pub height: u32,
    pub rgb8_pixels: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct OcrProviderRequest<'a> {
    pub frame: VisionProviderFrame<'a>,
    pub region: PackRect,
    pub languages: &'a [String],
    pub timeout_ms: u64,
    pub model_ref: &'a str,
    pub model_sha256: &'a str,
    /// How the region is cut into blocks (Workflow #396 REC-1).
    pub blocks: OcrProviderBlocks,
    /// Workflow #463 SEL-GRID G1: the name boxes a layout's shared read serves on its frame, in
    /// the coordinates of `frame`: the provider recognizes, and counts against the model folder's
    /// `max_boxes`, only the detected blocks that lie in one (by
    /// `actingcommand_contract::candidate_projection::CandidateRect::holds_centre_of`), and
    /// reports their number as [`OcrProviderDetection::served`]. Empty for every other read, which
    /// the provider answers as before.
    pub served: &'a [PackRect],
}

#[derive(Debug, Clone, PartialEq)]
pub struct OcrProviderTextBlock {
    pub text: String,
    pub rect: PackRect,
    pub confidence: Option<f32>,
}

/// Workflow #463 SEL-GRID G2 (`contracts/selection-graph.md`, "The lines of a name box"): the
/// lines the name boxes of a layout's shared read hold, as [`VisionProvider::read_text_lines`] is
/// given them: at most `max` lines of `line_height` pixels of the picture the provider is given
/// (the package's base, which every frame is brought to before recognition, a chain's processed
/// region moving it and never scaling it), as the layout declares them. OCR-BAND: `band_height`,
/// in the same pixels, the middle rows of a served block of one line taller than it that the
/// provider recognizes of it, answering the block with that band as its one strip; `None`, every
/// block as without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OcrProviderLines {
    pub max: u8,
    pub line_height: u32,
    pub band_height: Option<u32>,
}

/// Workflow #463 SEL-GRID G2: a provider's answer to a read with lines: the result as
/// [`VisionProvider::read_text`] gives it, each block's strips beside it (`strips[i]` those of
/// `result.blocks[i]`, top to bottom; empty for a block read whole) and the served blocks lower
/// than half a line, not read (`below_floor`). The detection's `served` counts recognitions: a
/// block read whole one, a cut block its strips, a block below the floor none.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrProviderLinesResult {
    pub result: OcrProviderResult,
    pub strips: Vec<Vec<OcrProviderTextBlock>>,
    pub below_floor: Vec<PackRect>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OcrProviderResult {
    pub ppocr_diagnostics: actingcommand_contract::PpocrDiagnostics,
    pub text: String,
    pub blocks: Vec<OcrProviderTextBlock>,
    pub confidence: Option<f32>,
    /// A `Detect` read's box count before truncation (Workflow #396 REC-1).
    pub detection: Option<OcrProviderDetection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OcrExecutionProviderKind {
    Cpu,
    Cuda,
    /// Workflow #407 GPU-1 C (design `rd-1031/perf-407/design-gpu1.md` §2.4): ONNX Runtime's
    /// DirectML execution provider, requested by a `directml` vision section; its evidence is
    /// admitted in exactly two bindings (see `ocr_execution_provider_binding_is_valid`).
    Directml,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OcrProviderExecutionEvidence {
    pub invocation_id: String,
    pub session_id: String,
    pub session_generation: u64,
    pub requested_provider: OcrExecutionProviderKind,
    pub resolved_provider: OcrExecutionProviderKind,
    pub requested_cuda_ordinal: Option<u32>,
    pub requested_cuda_identity: Option<String>,
    pub resolved_cuda_ordinal: Option<u32>,
    pub resolved_cuda_identity: Option<String>,
    pub provider_implementation: String,
    pub provider_binary_sha256: String,
    pub runtime_version: String,
    pub model_ref: String,
    pub model_sha256: String,
    pub cpu_ep_registered: bool,
    pub cpu_fallback_disabled: bool,
    pub fallback_forbidden: bool,
    pub fallback_observed: Option<bool>,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OcrProviderObservation {
    pub result: OcrProviderResult,
    pub execution: Option<OcrProviderExecutionEvidence>,
}

#[derive(Debug, Clone, Copy)]
pub struct NnProviderRequest<'a> {
    pub frame: VisionProviderFrame<'a>,
    pub region: PackRect,
    pub model_ref: &'a str,
    pub model_sha256: &'a str,
    pub candidate_labels: &'a [String],
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NnProviderLabel {
    pub label: String,
    pub score: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NnProviderResult {
    pub labels: Vec<NnProviderLabel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisionProviderErrorCode {
    Unavailable,
    Timeout,
    ModelMismatch,
    InvalidResponse,
    Internal,
}

impl VisionProviderErrorCode {
    /// The code's spelling, which a caller relays with `Outcome::relayed` (Workflow #378 A3).
    /// The catalog does not register these codes yet (B4), so the relayed spelling stays
    /// visible as the `raw_code` of `outcome_relay_unregistered`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::Timeout => "timeout",
            Self::ModelMismatch => "model_mismatch",
            Self::InvalidResponse => "invalid_response",
            Self::Internal => "internal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisionProviderError {
    code: VisionProviderErrorCode,
    message: String,
    ppocr_diagnostics: actingcommand_contract::PpocrDiagnostics,
}

impl VisionProviderError {
    pub fn new(code: VisionProviderErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            ppocr_diagnostics: Vec::new(),
        }
    }

    pub fn code(&self) -> VisionProviderErrorCode {
        self.code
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
}

impl fmt::Display for VisionProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "vision provider error ({:?}): {}",
            self.code, self.message
        )
    }
}

impl Error for VisionProviderError {}

pub trait VisionProvider: fmt::Debug + Send + Sync {
    fn require_ocr_model(
        &self,
        model_ref: &str,
        model_sha256: &str,
    ) -> Result<(), VisionProviderError>;

    fn require_nn_model(
        &self,
        model_ref: &str,
        model_sha256: &str,
    ) -> Result<(), VisionProviderError>;

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError>;

    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderObservation, VisionProviderError> {
        self.read_text(request)
            .map(|result| OcrProviderObservation {
                result,
                execution: None,
            })
    }

    /// Workflow #463 SEL-GRID G2 (`contracts/selection-graph.md`, "The lines of a name box"): a
    /// shared read whose name boxes declare `lines`, sent with its served name boxes: each served
    /// block lower than half a line is not read, one at least 1.25 lines high is cut into its
    /// lines and each strip recognized on its own, every other block read as by `read_text`. A
    /// provider that cannot cut refuses (`Unavailable`), so that such a read never silently reads
    /// two lines as one.
    fn read_text_lines(
        &self,
        _request: OcrProviderRequest<'_>,
        _lines: OcrProviderLines,
    ) -> Result<OcrProviderLinesResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "this vision provider cannot cut a block into the lines of a name box",
        ))
    }

    fn classify(
        &self,
        request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError>;

    /// #407 PERF-READ (register §1.280): the models loaded now, each with the growth of the
    /// process's private bytes across its load, read from memory without waiting for a model in
    /// use. A provider that keeps no such account answers none.
    fn loaded_models(&self) -> Vec<actingcommand_contract::VisionModelMemoryStatus> {
        Vec::new()
    }

    /// #407 PERF-READ (register §1.280): each model's requests since the start, their waits for
    /// the model's lock and their inference times, read from memory without waiting for a model
    /// in use. A provider that keeps no such account answers none.
    fn model_timings(&self) -> Vec<actingcommand_contract::VisionModelTimingStatus> {
        Vec::new()
    }

    /// Workflow #407 GPU-1 C (design `rd-1031/perf-407/design-gpu1.md` §2.5): the warnings of the
    /// provider's execution now, each a warning `vision_gpu_unavailable`: one for the process
    /// while the configured GPU execution provider cannot be used, and one for each model that
    /// runs on the CPU after a fallback. The status shows what holds now: a warning whose cause
    /// is gone is no longer handed over. Read from memory without waiting for a model in use. A
    /// provider without a GPU execution provider answers none.
    fn execution_warnings(&self) -> Vec<actingcommand_contract::outcome::Outcome> {
        Vec::new()
    }
}

pub trait AssetResolver: fmt::Debug + Send + Sync {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>>;

    fn contains_asset(&self, path: &str) -> bool {
        self.read_asset(path).is_ok()
    }
}

#[derive(Debug, Clone)]
pub struct FsAssetResolver {
    root: PathBuf,
}

impl FsAssetResolver {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl AssetResolver for FsAssetResolver {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        fs::read(self.root.join(path)).map_err(|err| {
            RecognitionPackError::fatal(format!("failed to read asset '{path}': {err}"))
        })
    }

    fn contains_asset(&self, path: &str) -> bool {
        self.root.join(path).is_file()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Template,
    Color,
    ClickOnly,
    Ocr,
    Nn,
    ColorDigest,
    ColorShare,
    Composite,
    ValueTest,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TargetEvaluation {
    pub id: String,
    pub kind: TargetKind,
    pub passed: bool,
    pub template: Option<TemplateEvaluation>,
    pub color: Option<ColorEvaluation>,
    pub ocr: Option<Box<OcrEvaluation>>,
    pub nn: Option<NnEvaluation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_digest: Option<Box<ColorDigestEvaluation>>,
    /// Of a `color_share` target (ledger revision 19): its region, how many of its pixels are near
    /// its colors, the share and its median, beside what it declares; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_share: Option<Box<actingcommand_contract::TaskDiagnosticColorShareData>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub composite: Option<Box<CompositeEvaluation>>,
    /// Workflow #396 REC-6: a value test's sides, comparison and result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_test: Option<Box<ValueTestEvaluation>>,
    /// Why the target did not pass, when a registered reason exists (Workflow #396 REC-1:
    /// `text_locate_not_found`, `text_locate_outside_cells`; REC-2: `target_match_not_unique`;
    /// REC-6: `value_test_unresolved`, `value_test_not_met`; Workflow #390 R-10:
    /// `ocr_region_unresolved` for an OCR target whose anchor did not pass); absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Outcome>,
    /// Workflow #396 REC-2: the uniqueness check of a target that declares `unique` (a second
    /// place makes `failure` `target_match_not_unique`); absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uniqueness: Option<TargetUniquenessEvidence>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sampling: Option<actingcommand_contract::TaskDiagnosticSamplingData>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sample_evaluations: Vec<TargetEvaluation>,
}

impl TargetEvaluation {
    /// Workflow #396 REC-6: a target its consumer did not evaluate (a page recognition's lazy
    /// target on a page that could no longer match): not passed, with no evidence.
    pub fn not_evaluated(target_id: &str, kind: TargetKind) -> Self {
        Self {
            id: target_id.to_owned(),
            kind,
            passed: false,
            template: None,
            color: None,
            ocr: None,
            nn: None,
            color_digest: None,
            color_share: None,
            composite: None,
            value_test: None,
            failure: None,
            uniqueness: None,
            message: "not evaluated".to_owned(),
            sampling: None,
            sample_evaluations: Vec::new(),
        }
    }

    /// A composite carries the reports of all its members, a value test those of its sides;
    /// any other target its own.
    pub fn ppocr_diagnostics(
        &self,
    ) -> &[std::sync::Arc<actingcommand_contract::PpocrNodePlacementDiagnostic>] {
        if let Some(composite) = &self.composite {
            return composite.ppocr_diagnostics.as_slice();
        }
        if let Some(value_test) = &self.value_test {
            return value_test.ppocr_diagnostics.as_slice();
        }
        self.ocr
            .as_ref()
            .map_or(&[], |ocr| ocr.ppocr_diagnostics.as_slice())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ColorDigestEvaluation {
    pub algorithm: String,
    pub columns: u32,
    pub rows: u32,
    pub active_cells: u32,
    pub mean_milli: u32,
    pub max_cell: u32,
    pub worst_cell: u32,
    pub max_mean_milli: u32,
    /// The declared `max_cell` threshold; `None` when the target declares none.
    pub max_cell_threshold: Option<u32>,
    /// The digest of the evaluated frame, in the declaration's hex form.
    pub observed_cells: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CompositeEvaluation {
    pub mode: CompositeMode,
    /// Every member in declaration order.
    pub members: Vec<CompositeMemberEvaluation>,
    #[serde(skip)]
    pub ppocr_diagnostics: actingcommand_contract::PpocrDiagnostics,
}

/// One member's own evaluation. `target_id` names the member so that a member keeps its own
/// privacy treatment wherever the composite is serialized.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CompositeMemberEvaluation {
    pub target_id: String,
    pub passed: bool,
    pub evaluation: TargetEvaluation,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TemplateEvaluation {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub raw_score: f32,
    pub score: f32,
    pub threshold: f32,
    /// Workflow #396 REC-5: the factor the match's template was resampled by, for a target that
    /// declares `scales` (the box is the resampled template's); absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale_milli: Option<u32>,
    /// Workflow #411 B13 (ledger revision 4, register §1.153 LR-2): the brightness and contrast
    /// of the match's window relative to the template, for a target that declares `luma_floor`;
    /// absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub luma: Option<actingcommand_contract::TaskDiagnosticLumaData>,
    /// #479 TPL-ALLOW (ledger revision 12): the comparison under the evaluator's template
    /// allowance, when it is above 0 ([`TemplateAllowance::evidence`]); absent otherwise.
    /// `threshold` stays the declared one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowance: Option<TemplateAllowanceEvidence>,
    /// Workflow #392 RM-1 (ledger revision 13): how the match was found when it reached its bar
    /// only on the second comparison on a resampled scene, both sides smoothed
    /// ([`RecognitionEvaluator::with_smoothed_retry`]); the box and the scores are then that
    /// comparison's. Absent for a match that reached its bar the first time and for one that
    /// reached it neither time, whose box and scores are the first comparison's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smoothed: Option<TemplateSmoothingEvidence>,
}

/// Workflow #392 RM-1: the evidence of a match `found` by a second comparison, both sides smoothed,
/// of a template searched in `region` (the whole scene when `None`), as declared or placed for the
/// scene: the kernel's σ, the factor the scene was read at (as the frame gate resampled it) and how
/// far the box lies outside `region` along each axis ([`TemplateSmoothingEvidence`]).
pub(crate) fn smoothed_evidence(
    found: recognition::TemplateMatch,
    region: Option<recognition::Rect>,
) -> TemplateSmoothingEvidence {
    let outside = |start: i32, length: i32, region_start: i32, region_length: i32| {
        let (start, end) = (i64::from(start), i64::from(start) + i64::from(length));
        let (from, to) = (
            i64::from(region_start),
            i64::from(region_start) + i64::from(region_length),
        );
        let past = if start < from {
            start - from
        } else if end > to {
            end - to
        } else {
            0
        };
        i32::try_from(past).unwrap_or(if past < 0 { i32::MIN } else { i32::MAX })
    };
    let (dx, dy) = region.map_or((0, 0), |region| {
        (
            outside(found.x, found.width, region.x, region.width),
            outside(found.y, found.height, region.y, region.height),
        )
    });
    TemplateSmoothingEvidence {
        sigma_milli: recognition::smoothing::SIGMA_MILLI,
        scale_milli: recognition::resample::SCALE_IDENTITY_MILLI,
        dx,
        dy,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TemplateRegionEvaluationBatch {
    pub target_id: String,
    pub rows: Vec<TemplateRegionEvaluationRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TemplateRegionEvaluationRow {
    pub index: usize,
    pub requested_region: PackRect,
    pub metric: RecognitionMatchMetric,
    pub matched_rect: PackRect,
    pub raw_score: f32,
    pub normalized_score: f32,
    pub threshold: f32,
    pub passed: bool,
    pub selected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<ColorEvaluation>,
}

/// A template target that declares recognition semantics this build cannot evaluate
/// (Workflow #378 A2-P: typed members replace the English list).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedRecognitionTarget {
    pub id: String,
    /// The declared matching method, when it is not `ncc`.
    pub method: Option<RecognitionMethod>,
    /// Whether the target declares a mask.
    pub mask: bool,
}

impl UnsupportedRecognitionTarget {
    /// The unsupported semantics a template target of a pack of `schema_version` declares;
    /// `None` when it declares none. Workflow #396 REC-7: a schema `0.7` pack scores its masks
    /// (admission refuses any but a gray range there).
    fn of_template(target: &TemplateTarget, schema_version: &str) -> Option<Self> {
        let method = (target.method != RecognitionMethod::Ncc).then_some(target.method);
        let mask = target.mask.is_some() && schema_version != SCHEMA_0_7;
        (method.is_some() || mask).then(|| Self {
            id: target.id.clone(),
            method,
            mask,
        })
    }
}

/// Developer text: the unsupported semantics in the pack's own spellings (`method=rgb_count`,
/// `mask`).
impl fmt::Display for UnsupportedRecognitionTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.method, self.mask) {
            (Some(method), true) => write!(formatter, "method={}, mask", method.as_str()),
            (Some(method), false) => write!(formatter, "method={}", method.as_str()),
            (None, true) => formatter.write_str("mask"),
            (None, false) => Ok(()),
        }
    }
}

/// One color measurement. With `alternatives` declared (Workflow #411 B3), `expected` and
/// `distance` are those of the nearest declared color, so the region passes when `distance` is
/// within `max_distance`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ColorEvaluation {
    pub distance: f32,
    pub max_distance: f32,
    pub mean: [u8; 3],
    pub expected: [u8; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<PackRect>,
    /// Workflow #411 B3: which declared color `expected` is, 0 for `expected` and `n` for the
    /// `n`th alternative, when the probe or check declares `alternatives`; absent otherwise.
    /// Read-only and Lab output only: the persisted task diagnostic keeps its shape.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_index: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OcrEvaluation {
    #[serde(skip)]
    pub ppocr_diagnostics: actingcommand_contract::PpocrDiagnostics,
    pub region: Box<OcrRegionEvidence>,
    pub raw_text: String,
    pub block_source_order: Vec<usize>,
    pub text: String,
    pub confidence: Option<f32>,
    pub matched_expected: Option<String>,
    pub match_mode: OcrMatchMode,
    pub blocks: Vec<OcrTextEvidence>,
    /// A locate target's found block and cell (Workflow #396 REC-1); absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub located: Option<OcrLocatedEvidence>,
    /// Workflow #428 CFL-2: the evidence of the target's chain; absent without one. Read-only
    /// and Lab output only: the task diagnostic maps its members explicitly and leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preprocess: Option<OcrPreprocessEvidence>,
    /// Workflow #428 CFL-2: the layout's shared read this evaluation took its text from; absent
    /// for a target that read on its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_read: Option<OcrSharedReadEvidence>,
    /// Workflow #463 SEL-GRID G2: of a shared read whose name boxes declare `lines`, the served
    /// blocks whose centre lies in the target's region and that were lower than half a line: not
    /// read, so in no text of the target, and counted here. Absent otherwise.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub below_floor: Vec<PackRect>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OcrTextEvidence {
    pub text: String,
    pub rect: PackRect,
    pub confidence: Option<f32>,
    /// Workflow #463 SEL-GRID G2: of a block a shared read with `lines` cut into its lines, the
    /// strips that read a text, top to bottom, each recognized on its own; the block's `text` is
    /// theirs joined as the blocks of a name box are and its `confidence` the lowest of theirs.
    /// OCR-BAND: of a block of one line read by its band, the band, its one strip. Absent for
    /// every other block.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub strips: Vec<OcrStripEvidence>,
}

/// Workflow #463 SEL-GRID G2: one strip of a cut block (`OcrTextEvidence::strips`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OcrStripEvidence {
    pub text: String,
    pub rect: PackRect,
    pub confidence: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OcrObservationEvaluation {
    #[serde(skip)]
    pub ppocr_diagnostics: actingcommand_contract::PpocrDiagnostics,
    pub region: OcrRegionEvidence,
    pub target_id: String,
    pub raw_text: String,
    pub block_source_order: Vec<usize>,
    pub text: String,
    pub confidence: Option<f32>,
    pub blocks: Vec<OcrTextEvidence>,
    pub execution: OcrProviderExecutionEvidence,
    /// Workflow #428 CFL-2: the evidence of the target's chain; absent without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preprocess: Option<OcrPreprocessEvidence>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NnEvaluation {
    pub requested_region: PackRect,
    pub selected_label: Option<String>,
    pub selected_score: Option<f32>,
    pub selection: NnSelectionMode,
    pub labels: Vec<NnLabelEvidence>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NnLabelEvidence {
    pub source_index: usize,
    pub label: String,
    pub score: f32,
    pub candidate: bool,
}

pub fn load_pack_from_json_str(json: &str) -> RecognitionPackResult<RecognitionPack> {
    let value: Value = serde_json::from_str(json).map_err(|err| {
        RecognitionPackError::fatal(format!("failed to parse recognition pack JSON: {err}"))
    })?;
    let schema_version = value
        .as_object()
        .and_then(|object| object.get("schema_version"))
        .and_then(Value::as_str)
        .ok_or_else(|| {
            RecognitionPackError::fatal(
                "failed to parse recognition pack JSON: schema_version must be a string",
            )
        })?
        .to_string();

    validate_wire_shape(&value, &schema_version).map_err(|mut error| {
        if let Some(issue) = &mut error.declaration_issue {
            issue.schema_version = Some(schema_version.clone());
        }
        error
    })?;

    let pack: RecognitionPack = serde_json::from_value(value).map_err(|err| {
        RecognitionPackError::fatal(format!("failed to parse recognition pack JSON: {err}"))
    })?;
    let refused = |refusal: text_locate::LocateRefusal| {
        let mut error = RecognitionPackError::fatal(refusal.explanation)
            .at_declaration(refusal.pointer, refusal.reason);
        if let Some(issue) = &mut error.declaration_issue {
            issue.schema_version = Some(schema_version.clone());
        }
        error
    };
    text_locate::validate_locate_declarations(&pack).map_err(refused)?;
    // Workflow #428 CFL-2.
    ocr_preprocess::validate_preprocess_declarations(&pack).map_err(refused)?;
    // Workflow #396 REC-6.
    value_test::validate_value_test_declarations(&pack).map_err(refused)?;
    if matches!(schema_version.as_str(), "0.1" | "0.3" | "0.4" | "0.5")
        && pack
            .targets
            .iter()
            .any(|target| matches!(target, RecognitionTarget::Ocr(_) | RecognitionTarget::Nn(_)))
    {
        return Err(RecognitionPackError::fatal_with_code(
            RecognitionPackErrorCode::UnsupportedTarget,
            format!(
                "recognition target type ocr/nn requires schema_version '0.6', got '{schema_version}'"
            ),
        ));
    }
    Ok(pack)
}

/// The search a joint template and relative color evaluation selects with: the direct joint
/// search, or (Workflow #396 REC-2, REC-7, REC-5) the exact score maps of a template that
/// declares `unique`, `mask` or `scales`, whose limit reports `stage`.
pub(crate) enum JointSearch<'a> {
    Filter {
        template_png: &'a [u8],
        region: Option<recognition::Rect>,
        /// Workflow #392 RM-1: the second comparison on a resampled scene, both sides smoothed
        /// (`Scene::smoothed_match_template_with_filter`); `false` for every first one.
        smoothed: bool,
    },
    Map {
        maps: &'a recognition::ScaledScoreMaps,
        stage: RecognitionPackLocation,
    },
}

/// One candidate under the joint acceptance: its relative color evidence, why that color's
/// region is unresolved, and whether the candidate qualifies.
pub(crate) struct JointCandidate {
    pub(crate) color: Option<ColorEvaluation>,
    pub(crate) unresolved: Option<OcrRegionUnresolvedReason>,
    pub(crate) passed: bool,
}

/// A template cache bound to one immutable Scene and its admitted evaluator.
/// OCR results are not cached, except the text reads of locate targets and value tests, which
/// are remembered per request for this Scene only (Workflow #396 REC-1, REC-6), and the
/// observations of the field and reading targets a page gate evaluates, which are remembered by
/// target for the same frame's collection (REC-6) and count in this consumer's text read budget
/// (REC-8); callers cannot import evaluations from another frame.
pub struct SceneEvaluation<'a> {
    /// Workflow #392 DA-2b-A: the evaluator placed for the scene's layout
    /// ([`RecognitionEvaluator::on_scene`]); the evaluator itself for a scene of base pixels.
    evaluator: PlacedEvaluator<'a>,
    scene: &'a Scene,
    templates: RefCell<HashMap<String, RecognitionPackResult<TargetEvaluation>>>,
    /// The templates evaluated as anchors of an OCR region between two templates, apart from
    /// `templates`: such an anchor's second place is judged by its bar, not its margin.
    between_anchors: RefCell<HashMap<String, RecognitionPackResult<TargetEvaluation>>>,
    sample_scenes: Vec<&'a Scene>,
    sample_recorder: Option<RefCell<&'a mut TargetSampleRecorder<'a>>>,
    consensus_results: RefCell<HashMap<String, RecognitionPackResult<TargetEvaluation>>>,
    sample_deadline: Option<std::time::Instant>,
    text_reads: RefCell<text_locate::TextReads>,
    /// The clock an anchor search reads its time limit from.
    search_clock: fn() -> std::time::Instant,
    /// Workflow #396 REC-2: the transforms of the regions exact template searches search in
    /// (Workflow #404 FS-1: a `repeated_anchor` anchor's enumeration too).
    spectra: RefCell<recognition::RegionSpectra>,
    /// Workflow #396 REC-6: the OCR targets whose provider observation an evaluation here keeps
    /// by target, for the field or reading collection of the same frame.
    remembered_targets: Option<&'a HashSet<String>>,
    /// Workflow #396 REC-6: the observations kept, by target.
    observations: RefCell<RememberedOcrObservations>,
}

/// Workflow #396 REC-6: provider observations of field and reading targets that a page gate
/// evaluated on one frame, by target. Page recognition hands them to the same frame's field
/// collection and readings, which take each once instead of calling the provider again.
#[derive(Debug, Clone, Default)]
pub struct RememberedOcrObservations {
    observations: HashMap<String, RememberedOcrObservation>,
}

#[derive(Debug, Clone)]
struct RememberedOcrObservation {
    region: PackRect,
    region_evidence: OcrRegionEvidence,
    observation: OcrProviderObservation,
    /// Workflow #428 CFL-2: the chain's evidence of the kept read, reused with it; the chain does
    /// not run again.
    preprocess: Option<OcrPreprocessEvidence>,
}

impl SceneEvaluation<'_> {
    pub fn evaluator(&self) -> &RecognitionEvaluator {
        &self.evaluator
    }
    pub fn scene(&self) -> &Scene {
        self.scene
    }

    /// Workflow #396 REC-6: the observations this context kept, taken out of it.
    pub fn take_remembered_observations(&self) -> RememberedOcrObservations {
        std::mem::take(&mut *self.observations.borrow_mut())
    }

    /// Workflow #396 REC-6: observations another context kept on this context's frame. The first
    /// raw OCR observation of each of their targets here takes its kept observation instead of
    /// calling the provider; its PP-OCR reports went with the evaluation that made it.
    pub fn with_remembered_observations(self, observations: RememberedOcrObservations) -> Self {
        *self.observations.borrow_mut() = observations;
        self
    }

    pub fn evaluate_target(&self, target_id: &str) -> RecognitionPackResult<TargetEvaluation> {
        if let Some(refusal) = self
            .sample_deadline
            .and_then(|deadline| SampleTimeRefusal::passed(deadline, std::time::Instant::now()))
        {
            return Err(RecognitionPackError::refused_in_time(
                "recognition sample deadline exceeded before target evaluation",
                refusal,
            ));
        }
        if let Some(consensus) = self.evaluator.pack.target_consensus.get(target_id) {
            if let Some(result) = self.consensus_results.borrow().get(target_id) {
                return result.clone();
            }
            // Workflow #411 B1: a value test's entry is its agreement's; the test reads its
            // frames itself and its agreement decides each side's value.
            let result = if self.evaluator.target_kind(target_id)? == TargetKind::ValueTest {
                self.evaluator.evaluate_target_in_scene(self, target_id)
            } else {
                self.evaluate_consensus(target_id, consensus)
            };
            self.consensus_results
                .borrow_mut()
                .insert(target_id.to_owned(), result.clone());
            return result;
        }
        let provider_ms = match self.evaluator.target(target_id)? {
            RecognitionTarget::Ocr(target) => target.timeout_ms,
            RecognitionTarget::Nn(target) => target.timeout_ms,
            RecognitionTarget::ValueTest(test) => self.evaluator.value_test_provider_ms(test),
            _ => 0,
        };
        if let Some(refusal) = self.sample_deadline.and_then(|deadline| {
            SampleTimeRefusal::short_of(deadline, std::time::Instant::now(), provider_ms)
        }) {
            return Err(RecognitionPackError::refused_in_time(
                "recognition sample budget insufficient before target evaluation",
                refusal,
            ));
        }
        let is_template = self.evaluator.target_kind(target_id)? == TargetKind::Template;
        if is_template && let Some(result) = self.templates.borrow().get(target_id) {
            return result.clone();
        }
        let result = self.evaluator.evaluate_target_in_scene(self, target_id);
        if is_template {
            // target_kind admitted this key; the map cannot exceed the pack's target set.
            self.templates
                .borrow_mut()
                .insert(target_id.to_string(), result.clone());
        }
        result
    }

    pub fn evaluate_ocr_observation(
        &self,
        target_id: &str,
    ) -> RecognitionPackResult<OcrObservationEvaluation> {
        if self.evaluator.pack.target_consensus.contains_key(target_id) {
            return Err(RecognitionPackError::fatal(
                "raw OCR observation does not consume target predicate consensus; declare a separate raw OCR target",
            ));
        }
        self.evaluator
            .evaluate_ocr_observation_in_scene(self, target_id, None)
    }

    fn ocr_region(
        &self,
        target: &OcrTarget,
    ) -> RecognitionPackResult<(PackRect, OcrRegionEvidence)> {
        if let PackRegion::TemplateRelative(TemplateRelativeRegion::BetweenTemplates {
            left,
            right,
            top,
            height,
            min_width,
        }) = &target.region
        {
            return self.between_region(target, left, right, *top, *height, *min_width);
        }
        let PackRegion::TemplateRelative(TemplateRelativeRegion::TemplateRelative {
            anchor_target_id,
            offset,
            width,
            height,
        }) = &target.region
        else {
            let rect = provider_region(self.scene, &target.id, &target.region)?;
            return Ok((
                rect,
                OcrRegionEvidence {
                    frame_width: self.scene.width(),
                    frame_height: self.scene.height(),
                    anchor_target_id: None,
                    anchor_match: None,
                    offset: None,
                    width: rect.width,
                    height: rect.height,
                    roi: Some(rect.into()),
                    unresolved: None,
                    between: None,
                },
            ));
        };
        let evaluated = self.evaluate_target(anchor_target_id)?;
        let matched = evaluated
            .template
            .ok_or_else(|| RecognitionPackError::fatal("relative OCR anchor is not a template"))?;
        let mut evidence = OcrRegionEvidence {
            frame_width: self.scene.width(),
            frame_height: self.scene.height(),
            anchor_target_id: Some(anchor_target_id.clone()),
            anchor_match: Some(OcrAnchorMatch {
                rect: OcrRegionRect {
                    x: matched.x,
                    y: matched.y,
                    width: matched.width,
                    height: matched.height,
                },
                raw_score: matched.raw_score,
                score: matched.score,
                threshold: matched.threshold,
                passed: evaluated.passed,
                // #479 TPL-ALLOW: the anchor's own comparison, as its evaluation recorded it.
                allowance: matched.allowance,
            }),
            offset: Some(*offset),
            width: *width,
            height: *height,
            roi: None,
            unresolved: None,
            between: None,
        };
        let fail = |mut region: OcrRegionEvidence, reason| {
            region.unresolved = Some(reason);
            RecognitionPackError {
                severity: RecognitionPackErrorSeverity::Unresolved,
                code: RecognitionPackErrorCode::RegionUnresolved,
                message: format!("OCR target '{}' region unresolved: {reason:?}", target.id),
                region: Some(Box::new(region)),
                timing: None,
                declaration_issue: None,
                ppocr_diagnostics: Vec::new(),
                sample: None,
                outcome: None,
                sample_time: None,
                provider_timed_out: false,
            }
        };
        if !evaluated.passed {
            return Err(fail(evidence, OcrRegionUnresolvedReason::AnchorNotMatched));
        }
        // Workflow #396 REC-5: the region scales by the factor the anchor matched at; the
        // evidence keeps the declared offset and size, and `roi` the scaled rectangle.
        let Some((offset, width, height)) = template_scales::scaled_relative(
            *offset,
            *width,
            *height,
            matched
                .scale_milli
                .unwrap_or(recognition::resample::SCALE_IDENTITY_MILLI),
        ) else {
            return Err(fail(
                evidence,
                OcrRegionUnresolvedReason::CoordinateOverflow,
            ));
        };
        let rect = match resolve_template_relative_region(
            self.scene,
            PackPoint {
                x: matched.x,
                y: matched.y,
            },
            offset,
            width,
            height,
        ) {
            Ok(rect) => rect,
            Err((rect, reason)) => {
                evidence.roi = rect.map(Into::into);
                return Err(fail(evidence, reason));
            }
        };
        evidence.roi = Some(rect.into());
        Ok((rect, evidence))
    }
}

/// Workflow #390 R-10 (REC-M §8.6): an OCR target whose `template_relative` anchor did not pass
/// cannot be evaluated. Asked for its pass or fail (a page rule, a check member, a guard), it
/// did not pass: `failure` `ocr_region_unresolved`, its region evidence (`unresolved`
/// `anchor_not_matched`), no provider call and no error. Every other error of its region
/// (`out_of_frame`, `coordinate_overflow`, an anchor evaluation that failed) is returned. A
/// region between two templates did not pass the same way when either anchor did not, and when
/// its bounds lie closer than its least width (`region_too_narrow`), which two templates found
/// elsewhere on a frame of another page may well be.
pub(crate) fn anchor_not_matched(
    target: &OcrTarget,
    error: RecognitionPackError,
) -> RecognitionPackResult<TargetEvaluation> {
    let (evidence, message) = match error.region.as_deref() {
        Some(evidence)
            if error.code == RecognitionPackErrorCode::RegionUnresolved
                && evidence.unresolved == Some(OcrRegionUnresolvedReason::AnchorNotMatched) =>
        {
            (
                evidence.clone(),
                "ocr region unresolved: anchor not matched",
            )
        }
        Some(evidence)
            if error.code == RecognitionPackErrorCode::RegionUnresolved
                && evidence.unresolved == Some(OcrRegionUnresolvedReason::RegionTooNarrow) =>
        {
            (evidence.clone(), "ocr region unresolved: region too narrow")
        }
        _ => return Err(error),
    };
    Ok(TargetEvaluation {
        id: target.id.clone(),
        kind: TargetKind::Ocr,
        sample_evaluations: Vec::new(),
        sampling: None,
        passed: false,
        template: None,
        color: None,
        ocr: Some(Box::new(OcrEvaluation {
            ppocr_diagnostics: Vec::new(),
            region: Box::new(evidence),
            raw_text: String::new(),
            block_source_order: Vec::new(),
            text: String::new(),
            confidence: None,
            matched_expected: None,
            match_mode: target.match_mode,
            blocks: Vec::new(),
            located: None,
            preprocess: None,
            shared_read: None,
            below_floor: Vec::new(),
        })),
        nn: None,
        color_digest: None,
        color_share: None,
        composite: None,
        value_test: None,
        failure: Some(Outcome::new(RecognitionPackCode::OcrRegionUnresolved)),
        uniqueness: None,
        message: message.to_owned(),
    })
}

impl<'a> SceneEvaluation<'a> {
    /// Workflow #396 REC-6: an evaluation of one of `targets`, an ordinary OCR target, here keeps
    /// its provider observation (with its execution evidence) by target; a later evaluation of
    /// the same target in this context uses it.
    pub fn with_remembered_targets(mut self, targets: &'a HashSet<String>) -> Self {
        self.remembered_targets = Some(targets);
        self
    }
}

impl From<PackRect> for OcrRegionRect {
    fn from(rect: PackRect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

impl RecognitionEvaluator {
    /// The anchor templates of the OCR target `target_id`: one for a `template_relative` region,
    /// the left and the right one for a region between two templates, none for any other target.
    pub fn ocr_anchor_target_ids(&self, target_id: &str) -> RecognitionPackResult<Vec<&str>> {
        Ok(match self.target(target_id)? {
            RecognitionTarget::Ocr(OcrTarget {
                region: PackRegion::TemplateRelative(region),
                ..
            }) => region.anchor_target_ids(),
            _ => Vec::new(),
        })
    }

    /// Workflow #390 R-10 (REC-M §8.6): the anchor templates of the anchored OCR targets that
    /// `target_id` names: its own anchors when it is an OCR target with a `template_relative`
    /// region (or one between two templates), each such member's anchors when it is a check.
    pub fn ocr_anchors(&self, target_id: &str) -> RecognitionPackResult<Vec<&str>> {
        let members: Vec<&str> = match self.target(target_id)? {
            RecognitionTarget::Composite(composite) => {
                composite.members.iter().map(String::as_str).collect()
            }
            _ => vec![target_id],
        };
        let mut anchors = Vec::new();
        for member in members {
            anchors.extend(self.ocr_anchor_target_ids(member)?);
        }
        Ok(anchors)
    }

    pub fn scene_context<'a>(&'a self, scene: &'a Scene) -> SceneEvaluation<'a> {
        SceneEvaluation {
            // Workflow #392 DA-2b-A: a scene this evaluator cannot be placed for keeps the
            // evaluator itself, whose first evaluation refuses the scene with the placement's own
            // refusal (`validate_coordinate_space`).
            evaluator: self.on_scene(scene).unwrap_or(PlacedEvaluator::Base(self)),
            scene,
            templates: RefCell::new(HashMap::new()),
            between_anchors: RefCell::new(HashMap::new()),
            sample_scenes: vec![scene],
            sample_recorder: None,
            consensus_results: RefCell::new(HashMap::new()),
            sample_deadline: None,
            text_reads: RefCell::new(text_locate::TextReads::default()),
            search_clock: std::time::Instant::now,
            spectra: RefCell::new(recognition::RegionSpectra::default()),
            remembered_targets: None,
            observations: RefCell::new(RememberedOcrObservations::default()),
        }
    }
    pub fn new(pack_root: PathBuf, pack: RecognitionPack) -> RecognitionPackResult<Self> {
        Self::with_asset_resolver(pack, Arc::new(FsAssetResolver::new(pack_root)))
    }

    pub fn with_asset_resolver(
        pack: RecognitionPack,
        asset_resolver: Arc<dyn AssetResolver>,
    ) -> RecognitionPackResult<Self> {
        Self::with_optional_vision_provider(pack, asset_resolver, None)
    }

    pub fn with_vision_provider(
        pack: RecognitionPack,
        asset_resolver: Arc<dyn AssetResolver>,
        vision_provider: Arc<dyn VisionProvider>,
    ) -> RecognitionPackResult<Self> {
        Self::with_optional_vision_provider(pack, asset_resolver, Some(vision_provider))
    }

    fn with_optional_vision_provider(
        mut pack: RecognitionPack,
        asset_resolver: Arc<dyn AssetResolver>,
        vision_provider: Option<Arc<dyn VisionProvider>>,
    ) -> RecognitionPackResult<Self> {
        let mut errors = Vec::new();
        validate_pack(asset_resolver.as_ref(), &pack, &mut errors);
        if !errors.is_empty() {
            return Err(RecognitionPackError::fatal(errors.join("; ")));
        }
        // Workflow #411 B1: a value test whose side declares an agreement is sampled as target
        // consensus is, under the entry its agreement derives (a declared pack holds none for a
        // value test: refused above), so every observation of its consumers takes its frames.
        let agreements = pack
            .targets
            .iter()
            .filter_map(|target| match target {
                RecognitionTarget::ValueTest(test) => test
                    .agreement_consensus()
                    .map(|consensus| (test.id.clone(), consensus)),
                _ => None,
            })
            .collect::<Vec<_>>();
        pack.target_consensus.extend(agreements);

        let target_indexes = pack
            .targets
            .iter()
            .enumerate()
            .map(|(index, target)| (target.id().to_string(), index))
            .collect();
        let unsupported_targets = unsupported_recognition_targets(&pack);

        Ok(Self {
            asset_resolver,
            vision_provider,
            pack,
            target_indexes,
            unsupported_targets,
            search_clock: recognition::SearchClock::system(),
            template_allowance: TemplateAllowance::NONE,
            template_variants: std::collections::BTreeMap::new(),
            smoothed_retry: true,
            placed_for: None,
            placed: PlacedEvaluators::default(),
            unplaced: std::collections::BTreeMap::new(),
            unplaced_layouts: std::collections::BTreeMap::new(),
        })
    }

    /// Workflow #396 REC-2: reads the 5 s limit of unique template searches on `clock` instead
    /// of the system's monotonic clock.
    pub fn with_search_clock(mut self, clock: recognition::SearchClock) -> Self {
        self.search_clock = clock;
        // Workflow #392 DA-2b-A: copies placed before keep the clock they were placed with.
        self.placed = PlacedEvaluators::default();
        self
    }

    /// #479 TPL-ALLOW: the same evaluator judging every template comparison under `allowance`,
    /// the template allowance of the instance whose frames it evaluates: a page's targets, a
    /// check's members, a guard's, a candidate layout's anchor, features and pool, a relative OCR
    /// region's anchor. With [`TemplateAllowance::NONE`] it judges as before, bit for bit.
    pub fn with_template_allowance(mut self, allowance: TemplateAllowance) -> Self {
        self.template_allowance = allowance;
        // Workflow #392 DA-2b-A: copies placed before keep the allowance they were placed with.
        self.placed = PlacedEvaluators::default();
        self
    }

    /// Workflow #392 DA-V (`contracts/runtime-config.md`, "Template variants"): the same evaluator
    /// reading its templates for an instance that names `variants`, in order. Each template is
    /// judged alone, once, here: it is read from `template_variants/<name>/<template_path>` (below
    /// the resource root its asset resolver reads) of the first name whose image of it the
    /// resolver holds, else from its own `template_path`; targets that share a template read it
    /// alike. A name that breaks the rule of variant names (`template_variant_name`) holds no image
    /// (the configuration refuses such a name before). Every read of a template image then takes
    /// its path from the table this builds ([`Self::template_variant`]); with no names, or none
    /// that holds an image, the table is empty and every template is read as before, byte for byte.
    /// It replaces the table of an earlier call, and copies placed before are dropped.
    pub fn with_template_variants(mut self, variants: &[String]) -> Self {
        let mut chosen = std::collections::BTreeMap::new();
        for target in &self.pack.targets {
            let RecognitionTarget::Template(target) = target else {
                continue;
            };
            if variants.is_empty() || chosen.contains_key(&target.template_path) {
                continue;
            }
            let held = variants.iter().find(|name| {
                actingcommand_contract::template_variant_name(name)
                    && self.asset_resolver.contains_asset(
                        &actingcommand_contract::template_variant_path(name, &target.template_path),
                    )
            });
            if let Some(name) = held {
                chosen.insert(target.template_path.clone(), name.clone());
            }
        }
        self.template_variants = chosen;
        // Workflow #392 DA-2b-A: copies placed before read the templates they were placed with.
        self.placed = PlacedEvaluators::default();
        self
    }

    /// Workflow #392 DA-V: the variant the template target `target_id` is read from
    /// ([`Self::with_template_variants`]); `None` for a target read at its own `template_path`,
    /// and for a target that is not a template.
    pub fn template_variant(&self, target_id: &str) -> Option<&str> {
        match self.target(target_id).ok()? {
            RecognitionTarget::Template(target) => self
                .template_variants
                .get(&target.template_path)
                .map(String::as_str),
            _ => None,
        }
    }

    /// Workflow #392 DA-V: the one place every read of a template target's image goes through
    /// (a target's evaluation, its regions' batch, a candidate layout's anchor and the template
    /// admission that reads pixels): the bytes at the path [`Self::with_template_variants`] chose
    /// for its `template_path`, its own path without a variant. A refusal names the target and its
    /// declared `template_path`, as before.
    pub(crate) fn read_template(&self, target: &TemplateTarget) -> RecognitionPackResult<Vec<u8>> {
        let read = match self.template_variants.get(&target.template_path) {
            Some(name) => {
                self.asset_resolver
                    .read_asset(&actingcommand_contract::template_variant_path(
                        name,
                        &target.template_path,
                    ))
            }
            None => self.asset_resolver.read_asset(&target.template_path),
        };
        read.map_err(|err| {
            RecognitionPackError::fatal(format!(
                "failed to read template '{}' for target '{}': {}",
                target.template_path,
                target.id,
                err.message()
            ))
        })
    }

    /// Workflow #522 C2a (the coordinator's rulings of 12-20 on the first-run calibration, item
    /// 3): the size, `(width, height)`, of the image the template target `target` is read from
    /// ([`Self::read_template`]), decoded as recognition decodes it. The tools' check of a game
    /// root's `display-calibration.json` and the calibrated run use it to locate the template.
    pub fn template_size(&self, target: &TemplateTarget) -> RecognitionPackResult<(u32, u32)> {
        self.template_image(target).map(|(_, size)| size)
    }

    /// Workflow #522 C3 (the coordinator's rulings of 12-20 on the first-run calibration, item
    /// 24): the image the template target `target` is read from ([`Self::read_template`], its
    /// variant's where it has one) and its size, decoded as recognition decodes it. A run's
    /// calibration searches a mark with it.
    pub fn template_image(
        &self,
        target: &TemplateTarget,
    ) -> RecognitionPackResult<(Vec<u8>, (u32, u32))> {
        let png = self.read_template(target)?;
        let image = Scene::from_png(&png).map_err(|err| primitive_error(&target.id, err))?;
        let size = (image.width(), image.height());
        Ok((png, size))
    }

    /// Workflow #392 DA-2b-A (`contracts/display-adapter.md` sections 4 and 8): this evaluator as
    /// it reads `scene`. A scene of base pixels (every scene but one the display adapter brought
    /// from a translated frame) and a scene of the layout this evaluator was placed for are read
    /// by the evaluator itself, exactly as before. A scene with another layout is read by a copy of
    /// the evaluator whose pack has every region placed by that layout (its targets', its
    /// candidate layouts' slots, bands and shared reads; lengths, offsets, relative regions and
    /// input boxes as they are) and whose coordinate space is the scene's; the copy is kept for
    /// the next scene of the same layout. A copy placed for one layout never reads a scene of
    /// another, nor of base pixels.
    ///
    /// Workflow #522 S4b (`contracts/display-adapter.md` section 8, "A declared anchor"): a box
    /// whose package declares its anchor is placed with it; one that does not fit the scene leaves
    /// its target alone unread on the copy, which answers that target's refusal
    /// (`display_map_unresolved` naming it) wherever it is read, every other target as placed. A
    /// box without the member that does not fit refuses the whole copy, as before. Workflow #522
    /// S4e: a candidate layout's boxes whose layout declares its anchor are placed with it alike;
    /// one that does not fit leaves that layout alone unprojected on the copy
    /// ([`Self::unplaced_layout_refusal`]).
    pub fn on_scene(&self, scene: &Scene) -> RecognitionPackResult<PlacedEvaluator<'_>> {
        let layout = scene.layout();
        if layout.map(|layout| layout.key()) == self.placed_for {
            return Ok(PlacedEvaluator::Base(self));
        }
        let (Some(layout), None) = (layout, self.placed_for) else {
            return Err(RecognitionPackError::fatal(SCENE_NOT_PLACED));
        };
        let key = layout.key();
        let mut placed = self
            .placed
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, evaluator)) = placed.iter().find(|(known, _)| *known == key) {
            return Ok(PlacedEvaluator::Placed(Arc::clone(evaluator)));
        }
        let mut evaluator = self.clone();
        let placed_pack =
            scene_placement::placed_pack(&self.pack, layout, (scene.width(), scene.height()))?;
        evaluator.pack = placed_pack.pack;
        evaluator.unplaced = placed_pack.unplaced;
        // Workflow #522 S4e: and the layouts whose anchored boxes do not fit it.
        evaluator.unplaced_layouts = placed_pack.unplaced_layouts;
        evaluator.placed_for = Some(key);
        let evaluator = Arc::new(evaluator);
        if placed.len() >= MAX_PLACED_LAYOUTS {
            placed.remove(0);
        }
        placed.push((key, Arc::clone(&evaluator)));
        Ok(PlacedEvaluator::Placed(evaluator))
    }

    /// #479 TPL-ALLOW: the template allowance this evaluator judges under.
    pub fn template_allowance(&self) -> TemplateAllowance {
        self.template_allowance
    }

    /// Workflow #392 RM-1 (`contracts/display-adapter.md` section 8; `contracts/runtime-config.md`,
    /// "A second comparison on a resampled frame"): the same evaluator with the second comparison
    /// on (`true`, the default) or off. On, a template target of a `ccoeff_normed` pack that did
    /// not reach its bar on a scene the frame gate resampled ([`Scene::resampled_from`]), no
    /// candidate of its first search reaching the bar in gray, is compared once more by the same
    /// search, both sides smoothed, on its target's evaluation (a page's targets, a check's
    /// members, a guard's, an anchor's): the default search, the joint search of a luma floor or a
    /// relative colour, and the exact search of `unique`, `mask` or `scales`. A `repeated_anchor`
    /// anchor's enumeration and a template's region batch (a layout's features read at an offset
    /// and its pool) are not, nor (RM-1b) a template read from a variant
    /// ([`Self::with_template_variants`]). Off, every evaluation is as before this switch, byte for
    /// byte; on a scene of a frame's own pixels nothing changes either way. Copies placed before
    /// are dropped.
    pub fn with_smoothed_retry(mut self, enabled: bool) -> Self {
        self.smoothed_retry = enabled;
        self.placed = PlacedEvaluators::default();
        self
    }

    /// Workflow #392 RM-1: whether the second comparison is on ([`Self::with_smoothed_retry`]).
    pub fn smoothed_retry(&self) -> bool {
        self.smoothed_retry
    }

    /// Workflow #392 RM-1: whether a template that did not reach its bar on `scene` is compared
    /// once more: the frame gate resampled the scene, the switch is on, and (fix round 1, the
    /// coordinator's ruling of 12-06, item 11) the pack compares by `ccoeff_normed`. Under
    /// `ccorr_normed` (a pack that declares no metric) a flat window scores the template's
    /// flat-field score, which smoothing raises past the floor admission held the template to, so
    /// such a pack is judged as before on every frame. RM-1b: and `target` is read at its own
    /// `template_path`. A template read from a variant ([`Self::with_template_variants`]), an
    /// image cut for this instance's display, is compared once, its region not widened: smoothing
    /// it again only loosens the comparison.
    pub(crate) fn retries_smoothed(&self, scene: &Scene, target: &TemplateTarget) -> bool {
        scene.resampled_from().is_some()
            && self.smoothed_retry
            && self.default_match_metric() == MatchMetric::CorrelationCoefficientNormalized
            && !self.template_variants.contains_key(&target.template_path)
    }

    /// Workflow #392 RM-1 fix round 1 (the coordinator's ruling of 12-06, item 13): whether the
    /// first comparison of a template target's evaluation reached its bar in gray: its recorded
    /// match, the accepted candidate or else the best one of its search, scores at least its
    /// threshold less the allowance, whatever its colour, its floor or its second place then
    /// decided. Only an evaluation that did not is compared a second time.
    pub(crate) fn reached_in_gray(&self, evaluation: &TargetEvaluation) -> bool {
        evaluation.template.is_some_and(|template| {
            self.template_allowance
                .admits(template.score, template.threshold)
        })
    }

    pub fn pack(&self) -> &RecognitionPack {
        &self.pack
    }

    pub fn evaluate_target(
        &self,
        scene: &Scene,
        target_id: &str,
    ) -> RecognitionPackResult<TargetEvaluation> {
        self.scene_context(scene).evaluate_target(target_id)
    }

    fn evaluate_target_in_scene(
        &self,
        context: &SceneEvaluation<'_>,
        target_id: &str,
    ) -> RecognitionPackResult<TargetEvaluation> {
        let scene = context.scene;
        self.validate_coordinate_space(scene)?;
        let target = self.target(target_id)?;

        match target {
            RecognitionTarget::Template(target) => {
                if let Some(unsupported) =
                    UnsupportedRecognitionTarget::of_template(target, &self.pack.schema_version)
                {
                    return Err(RecognitionPackError::fatal(format!(
                        "template target '{}' uses unsupported recognition semantics: {unsupported}",
                        target.id
                    )));
                }
                self.evaluate_template(
                    context,
                    target,
                    target.unique.map(target_unique::SecondPlace::Margin),
                )
            }
            RecognitionTarget::Color(target) => self.evaluate_color(scene, target),
            RecognitionTarget::ClickOnly(target) => Err(RecognitionPackError::fatal(format!(
                "click-only target '{}' cannot be evaluated",
                target.id
            ))),
            RecognitionTarget::Ocr(target) => self.evaluate_ocr(context, target),
            RecognitionTarget::Nn(target) => self.evaluate_nn(scene, target),
            RecognitionTarget::ColorDigest(target) => self.evaluate_color_digest(scene, target),
            RecognitionTarget::ColorShare(target) => self.evaluate_color_share(scene, target),
            RecognitionTarget::Composite(target) => self.evaluate_composite(context, target),
            RecognitionTarget::ValueTest(target) => self.evaluate_value_test(context, target),
        }
    }

    pub fn evaluate_template_regions(
        &self,
        scene: &Scene,
        target_id: &str,
        regions: &[PackRect],
    ) -> RecognitionPackResult<TemplateRegionEvaluationBatch> {
        // Workflow #392 DA-2b-A: the regions are the scene's pixels; the target is the copy's
        // placed for the scene's layout.
        if let PlacedEvaluator::Placed(placed) = self.on_scene(scene)? {
            return placed.evaluate_template_regions(scene, target_id, regions);
        }
        self.validate_coordinate_space(scene)?;
        let RecognitionTarget::Template(target) = self.target(target_id)? else {
            return Err(RecognitionPackError::fatal(format!(
                "recognition target '{target_id}' is not a template target"
            )));
        };
        if let Some(unsupported) =
            UnsupportedRecognitionTarget::of_template(target, &self.pack.schema_version)
        {
            return Err(RecognitionPackError::fatal(format!(
                "template target '{}' uses unsupported recognition semantics: {unsupported}",
                target.id
            )));
        }
        // Workflow #396 REC-2: a batch of regions does not check uniqueness; it refuses a
        // target that declares it instead of ignoring the declaration.
        if target.unique.is_some() {
            return Err(RecognitionPackError::fatal(format!(
                "template target '{}' declares unique, which template-region batch evaluation does not check",
                target.id
            )));
        }
        // Workflow #396 REC-7: nor does it score a mask.
        if target.mask.is_some() {
            return Err(RecognitionPackError::fatal(format!(
                "template target '{}' declares mask, which template-region batch evaluation does not score",
                target.id
            )));
        }
        // Workflow #396 REC-5: nor does it resample a template.
        if target.scales.is_some() {
            return Err(RecognitionPackError::fatal(format!(
                "template target '{}' declares scales, which template-region batch evaluation does not search",
                target.id
            )));
        }
        // Workflow #411 B13: nor does it check a luma floor.
        if target.luma_floor.is_some() {
            return Err(RecognitionPackError::fatal(format!(
                "template target '{}' declares luma_floor, which template-region batch evaluation does not check",
                target.id
            )));
        }
        if !(1..=MAX_TEMPLATE_REGION_EVALUATIONS).contains(&regions.len()) {
            return Err(RecognitionPackError::fatal(format!(
                "template target '{}' region batch must contain 1..={MAX_TEMPLATE_REGION_EVALUATIONS} regions, got {}",
                target.id,
                regions.len()
            )));
        }

        let scene_bounds = PackRect {
            x: 0,
            y: 0,
            width: i32::try_from(scene.width())
                .map_err(|_| RecognitionPackError::fatal("scene width exceeds i32 range"))?,
            height: i32::try_from(scene.height())
                .map_err(|_| RecognitionPackError::fatal("scene height exceeds i32 range"))?,
        };
        for (index, region) in regions.iter().enumerate() {
            if !rect_is_within(*region, scene_bounds) {
                return Err(RecognitionPackError::fatal(format!(
                    "template target '{}' region[{index}] must be nonempty and within scene bounds",
                    target.id
                )));
            }
            if let Some(first_index) = regions[..index]
                .iter()
                .position(|candidate| candidate == region)
            {
                return Err(RecognitionPackError::fatal(format!(
                    "template target '{}' region[{index}] duplicates region[{first_index}]",
                    target.id
                )));
            }
        }

        // Workflow #392 DA-V: through the one read of a template image.
        let template_png = self.read_template(target)?;
        let metric = self.pack.defaults.match_metric;
        let threshold = self.pack.template_threshold(target);
        let mut rows = Vec::with_capacity(regions.len());
        for (index, requested_region) in regions.iter().copied().enumerate() {
            if target
                .color_check
                .as_ref()
                .is_some_and(|check| matches!(check.region, PackRegion::TemplateRelative(_)))
            {
                let evaluation = self.evaluate_relative_color_template(
                    scene,
                    target,
                    &template_png,
                    Some(requested_region.into()),
                )?;
                let matched = evaluation.template.ok_or_else(|| {
                    RecognitionPackError::fatal(
                        "joint template evaluation omitted template evidence",
                    )
                })?;
                rows.push(TemplateRegionEvaluationRow {
                    index,
                    requested_region,
                    metric,
                    matched_rect: PackRect {
                        x: matched.x,
                        y: matched.y,
                        width: matched.width,
                        height: matched.height,
                    },
                    raw_score: matched.raw_score,
                    normalized_score: matched.score,
                    threshold,
                    passed: evaluation.passed,
                    selected: false,
                    color: evaluation.color,
                });
                continue;
            }
            let matched = scene
                .match_template_with_metric(
                    &template_png,
                    Some(requested_region.into()),
                    metric.as_match_metric(),
                )
                .map_err(|err| primitive_error(&target.id, err))?;
            rows.push(TemplateRegionEvaluationRow {
                index,
                requested_region,
                metric,
                matched_rect: PackRect {
                    x: matched.x,
                    y: matched.y,
                    width: matched.width,
                    height: matched.height,
                },
                raw_score: matched.raw_score,
                normalized_score: matched.score,
                threshold,
                // #479 TPL-ALLOW: the instance's allowance lowers the bar.
                passed: self.template_allowance.admits(matched.score, threshold),
                selected: false,
                color: None,
            });
        }

        let mut selected_index: Option<usize> = None;
        for index in 0..rows.len() {
            if rows[index].passed
                && selected_index.is_none_or(|selected| {
                    rows[index].normalized_score > rows[selected].normalized_score
                })
            {
                selected_index = Some(index);
            }
        }
        if let Some(index) = selected_index {
            rows[index].selected = true;
        }

        Ok(TemplateRegionEvaluationBatch {
            target_id: target.id.clone(),
            rows,
        })
    }

    pub fn evaluate_ocr_observation(
        &self,
        scene: &Scene,
        target_id: &str,
    ) -> RecognitionPackResult<OcrObservationEvaluation> {
        self.scene_context(scene)
            .evaluate_ocr_observation(target_id)
    }

    pub fn evaluate_ocr_observation_with_timeout(
        &self,
        scene: &Scene,
        target_id: &str,
        timeout_ms: u64,
    ) -> RecognitionPackResult<OcrObservationEvaluation> {
        // Workflow #392 DA-2b-A: read by the context's evaluator, the one placed for the scene.
        let context = self.scene_context(scene);
        context
            .evaluator
            .evaluate_ocr_observation_in_scene(&context, target_id, Some(timeout_ms))
    }

    fn evaluate_ocr_observation_in_scene(
        &self,
        context: &SceneEvaluation<'_>,
        target_id: &str,
        timeout_ms: Option<u64>,
    ) -> RecognitionPackResult<OcrObservationEvaluation> {
        let scene = context.scene;
        self.validate_coordinate_space(scene)?;
        let RecognitionTarget::Ocr(target) = self.target(target_id)? else {
            return Err(RecognitionPackError::fatal(format!(
                "post-admission OCR target '{target_id}' is not an OCR target"
            )));
        };
        // Workflow #396 REC-6: the observation a page gate made of this target on this frame,
        // taken once; its PP-OCR reports went with the gate's evaluation.
        let kept = if timeout_ms.is_none() {
            context
                .observations
                .borrow_mut()
                .observations
                .remove(target_id)
        } else {
            None
        };
        let (region, region_evidence) = match &kept {
            Some(kept) => (kept.region, kept.region_evidence.clone()),
            None => context.ocr_region(target)?,
        };
        // Workflow #428 CFL-2: a request budget (a saved frame's OCR) pays for the chain too.
        let request_budget = timeout_ms.is_some();
        let timeout_ms = timeout_ms
            .unwrap_or(target.timeout_ms)
            .min(target.timeout_ms);
        if timeout_ms == 0 {
            return Err(RecognitionPackError::fatal("OCR request budget exhausted"));
        }
        let mut diagnostics = Vec::new();
        (|| {
            let (observation, preprocess) = match kept {
                // Workflow #428 CFL-2: the kept read's evidence, without running the chain again.
                Some(kept) => {
                    let mut observation = kept.observation;
                    observation.result.ppocr_diagnostics = Vec::new();
                    (observation, kept.preprocess)
                }
                None => {
                    let provider = self.vision_provider.as_ref().ok_or_else(|| {
                        RecognitionPackError::fatal_with_code(
                            RecognitionPackErrorCode::VisionProviderMissing,
                            format!("ocr target '{}' has no injected vision provider", target.id),
                        )
                    })?;
                    provider
                        .require_ocr_model(&target.model_ref, &target.model_sha256)
                        .map_err(|error| provider_error(&target.id, "ocr admission", error))?;
                    let started = (context.search_clock)();
                    let hand_over = context.ocr_hand_over(
                        &target.id,
                        region,
                        OcrProviderBlocks::Implicit,
                        target.preprocess.as_ref(),
                        timeout_ms,
                    )?;
                    // The provider's timeout is what the chain left of the request budget, in
                    // whole milliseconds rounded up; nothing left is the budget exhausted.
                    let timeout_ms = if request_budget && hand_over.preprocessed() {
                        let spent = (context.search_clock)()
                            .saturating_duration_since(started)
                            .as_nanos()
                            .div_ceil(1_000_000);
                        let left = u64::try_from(spent)
                            .map_or(0, |spent| timeout_ms.saturating_sub(spent));
                        if left == 0 {
                            return Err(RecognitionPackError::fatal(
                                "OCR request budget exhausted",
                            ));
                        }
                        left
                    } else {
                        timeout_ms
                    };
                    let mut observation = provider
                        .read_text_with_execution_evidence(hand_over.request(
                            &target.languages,
                            timeout_ms,
                            &target.model_ref,
                            &target.model_sha256,
                        ))
                        .map_err(|err| provider_error(&target.id, "ocr observation", err))?;
                    observation.result = hand_over.restore(observation.result)?;
                    (observation, hand_over.into_evidence())
                }
            };
            diagnostics = observation.result.ppocr_diagnostics.clone();
            let execution = observation.execution.ok_or_else(|| {
                RecognitionPackError::fatal_with_code(
                    RecognitionPackErrorCode::VisionProviderInvalidResponse,
                    format!(
                        "ocr observation for target '{}' is missing execution evidence",
                        target.id
                    ),
                )
            })?;
            if execution.model_ref != target.model_ref
                || execution.model_sha256 != target.model_sha256
                || !ocr_execution_provider_binding_is_valid(&execution)
                || !execution.complete
            {
                return Err(RecognitionPackError::fatal_with_code(
                    RecognitionPackErrorCode::VisionProviderInvalidResponse,
                    format!(
                        "ocr observation execution evidence does not match target '{}'",
                        target.id
                    ),
                ));
            }
            let ocr = validate_ocr_result(observation.result, region)?;
            Ok(OcrObservationEvaluation {
                ppocr_diagnostics: ocr.ppocr_diagnostics,
                raw_text: ocr.raw_text,
                block_source_order: ocr.block_source_order,
                region: region_evidence.clone(),
                target_id: target.id.clone(),
                text: ocr.text,
                confidence: ocr.confidence,
                blocks: ocr.blocks,
                execution,
                preprocess,
            })
        })()
        .map_err(|error: RecognitionPackError| {
            let error = if error.ppocr_diagnostics().is_empty() {
                error.with_ppocr_diagnostics(diagnostics)
            } else {
                error
            };
            error.with_region(&region_evidence)
        })
    }

    pub fn get_click_target(&self, target_id: &str) -> RecognitionPackResult<PackRect> {
        let target = self.target(target_id)?;
        match target {
            RecognitionTarget::Template(target) => target.click.ok_or_else(|| {
                RecognitionPackError::fatal(format!(
                    "template target '{}' has no click field",
                    target.id
                ))
            }),
            RecognitionTarget::Color(target) => target.click.ok_or_else(|| {
                RecognitionPackError::fatal(format!(
                    "color target '{}' has no click field",
                    target.id
                ))
            }),
            RecognitionTarget::ClickOnly(target) => Ok(target.click),
            RecognitionTarget::Ocr(target) => target.click.ok_or_else(|| {
                RecognitionPackError::fatal(format!(
                    "ocr target '{}' has no click field",
                    target.id
                ))
            }),
            RecognitionTarget::Nn(target) => target.click.ok_or_else(|| {
                RecognitionPackError::fatal(format!("nn target '{}' has no click field", target.id))
            }),
            RecognitionTarget::ColorDigest(target) => Err(RecognitionPackError::fatal(format!(
                "color_digest target '{}' has no click field",
                target.id
            ))),
            RecognitionTarget::ColorShare(target) => Err(RecognitionPackError::fatal(format!(
                "color_share target '{}' has no click field",
                target.id
            ))),
            RecognitionTarget::Composite(target) => Err(RecognitionPackError::fatal(format!(
                "composite target '{}' cannot be clicked",
                target.id
            ))),
            RecognitionTarget::ValueTest(target) => Err(RecognitionPackError::fatal(format!(
                "value test target '{}' cannot be clicked",
                target.id
            ))),
        }
    }

    pub fn get_template_anchor_rect(
        &self,
        target_id: &str,
    ) -> RecognitionPackResult<Option<PackRect>> {
        match self.target(target_id)? {
            RecognitionTarget::Template(target) => match target.region {
                PackRegion::Rect(rect) => Ok(Some(rect)),
                PackRegion::Keyword(ref value) if value == "full_frame" => Ok(None),
                PackRegion::Keyword(ref value) => Err(RecognitionPackError::fatal(format!(
                    "template target '{}' has unsupported region '{value}'",
                    target.id
                ))),
                PackRegion::TemplateRelative(_) => Err(RecognitionPackError::fatal(
                    "template search region must be static",
                )),
            },
            RecognitionTarget::Color(_)
            | RecognitionTarget::ClickOnly(_)
            | RecognitionTarget::Ocr(_)
            | RecognitionTarget::Nn(_)
            | RecognitionTarget::ColorDigest(_)
            | RecognitionTarget::ColorShare(_)
            | RecognitionTarget::Composite(_)
            | RecognitionTarget::ValueTest(_) => Ok(None),
        }
    }

    pub fn target_kind(&self, target_id: &str) -> RecognitionPackResult<TargetKind> {
        let target = self.target(target_id)?;
        Ok(match target {
            RecognitionTarget::Template(_) => TargetKind::Template,
            RecognitionTarget::Color(_) => TargetKind::Color,
            RecognitionTarget::ClickOnly(_) => TargetKind::ClickOnly,
            RecognitionTarget::Ocr(_) => TargetKind::Ocr,
            RecognitionTarget::Nn(_) => TargetKind::Nn,
            RecognitionTarget::ColorDigest(_) => TargetKind::ColorDigest,
            RecognitionTarget::ColorShare(_) => TargetKind::ColorShare,
            RecognitionTarget::Composite(_) => TargetKind::Composite,
            RecognitionTarget::ValueTest(_) => TargetKind::ValueTest,
        })
    }

    pub fn default_match_metric(&self) -> MatchMetric {
        self.pack.defaults.match_metric.as_match_metric()
    }

    pub fn unsupported_target_count(&self) -> usize {
        self.unsupported_targets.len()
    }

    pub fn unsupported_targets(&self) -> &[UnsupportedRecognitionTarget] {
        &self.unsupported_targets
    }

    /// The template `target` evaluated on `context`'s scene; `unique` is the second place that
    /// fails it (its declared `unique` margin's wherever it is evaluated, its bar's as an anchor
    /// of an OCR region between two templates).
    fn evaluate_template(
        &self,
        context: &SceneEvaluation<'_>,
        target: &TemplateTarget,
        unique: Option<target_unique::SecondPlace>,
    ) -> RecognitionPackResult<TargetEvaluation> {
        let scene = context.scene;
        // Workflow #392 DA-V: through the one read of a template image.
        let template_png = self.read_template(target)?;
        let region = target_region(&target.id, &target.region)?;
        // Workflow #396 REC-2, REC-7 and REC-5: a unique, masked or scaled template is scored
        // exactly.
        let mask = template_mask::scored_mask(&self.pack.schema_version, target);
        // Workflow #411 B13: a declared floor joins the joint acceptance of the search.
        let luma = template_luma::LumaCheck::of(target, &template_png, mask)?;
        if unique.is_some() || mask.is_some() || target.scales.is_some() {
            return self.evaluate_exact_template(
                context,
                target,
                unique,
                mask,
                &template_png,
                region,
                luma.as_ref(),
            );
        }
        if target.luma_floor.is_some()
            || target
                .color_check
                .as_ref()
                .is_some_and(|check| matches!(check.region, PackRegion::TemplateRelative(_)))
        {
            let (evaluation, _) = self.joint_color_evaluation(
                scene,
                target,
                luma.as_ref(),
                JointSearch::Filter {
                    template_png: &template_png,
                    region,
                    smoothed: false,
                },
            )?;
            // Workflow #392 RM-1: on a resampled scene, a search none of whose candidates reached
            // the bar in gray is made once more, both sides smoothed, with the same acceptance on
            // the scene's own pixels; a candidate it accepts is the match. Fix round 1 (the
            // coordinator's ruling of 12-06, item 13): one whose gray reached the bar and whose
            // colour or floor then refused it is judged as it was, with no second comparison.
            if self.retries_smoothed(scene, target) && !self.reached_in_gray(&evaluation) {
                let (mut retried, found) = self.joint_color_evaluation(
                    scene,
                    target,
                    luma.as_ref(),
                    JointSearch::Filter {
                        template_png: &template_png,
                        region,
                        smoothed: true,
                    },
                )?;
                if let Some(found) = found {
                    if let Some(template) = retried.template.as_mut() {
                        template.smoothed = Some(smoothed_evidence(found.matched, region));
                    }
                    return Ok(retried);
                }
            }
            return Ok(evaluation);
        }
        let metric = self.default_match_metric();
        let threshold = self.pack.template_threshold(target);
        let mut matched = scene
            .match_template_with_metric(&template_png, region, metric)
            .map_err(|err| primitive_error(&target.id, err))?;
        let mut smoothed = None;
        // Workflow #392 RM-1: on a resampled scene, a template short of its bar is compared once
        // more by the same search, both sides smoothed; its match counts when it reaches the same
        // bar, and the first comparison's stands otherwise.
        if self.retries_smoothed(scene, target)
            && !self.template_allowance.admits(matched.score, threshold)
        {
            let retried = scene
                .smoothed_match_template_with_metric(&template_png, region, metric)
                .map_err(|err| primitive_error(&target.id, err))?;
            if self.template_allowance.admits(retried.score, threshold) {
                smoothed = Some(smoothed_evidence(retried, region));
                matched = retried;
            }
        }
        let template = TemplateEvaluation {
            x: matched.x,
            y: matched.y,
            width: matched.width,
            height: matched.height,
            raw_score: matched.raw_score,
            score: matched.score,
            threshold,
            scale_milli: None,
            luma: None,
            allowance: self.template_allowance.evidence(matched.score, threshold),
            smoothed,
        };
        // #479 TPL-ALLOW: the instance's allowance lowers the bar.
        let template_ok = self
            .template_allowance
            .admits(template.score, template.threshold);

        let color = match &target.color_check {
            Some(check) => Some(self.evaluate_color_check(scene, &target.id, check)?),
            None => None,
        };
        let color_ok = color
            .as_ref()
            .is_none_or(|color| color.distance <= color.max_distance);
        let passed = template_ok && color_ok;

        Ok(TargetEvaluation {
            id: target.id.clone(),
            kind: TargetKind::Template,
            sample_evaluations: Vec::new(),
            sampling: None,
            passed,
            template: Some(template),
            color,
            ocr: None,
            nn: None,
            color_digest: None,
            color_share: None,
            composite: None,
            value_test: None,
            failure: None,
            uniqueness: None,
            message: template_message(template_ok, color_ok),
        })
    }

    fn evaluate_relative_color_template(
        &self,
        scene: &Scene,
        target: &TemplateTarget,
        template_png: &[u8],
        search_region: Option<recognition::Rect>,
    ) -> RecognitionPackResult<TargetEvaluation> {
        self.joint_color_evaluation(
            scene,
            target,
            None,
            JointSearch::Filter {
                template_png,
                region: search_region,
                smoothed: false,
            },
        )
        .map(|(evaluation, _)| evaluation)
    }

    /// The relative color of `target`'s check at `candidate` (`template-relative-color.md`),
    /// or why its region is unresolved there. Workflow #396 REC-5: the check's offset and size
    /// scale by the factor `scale_milli` the candidate's template was resampled by.
    pub(crate) fn relative_color_at(
        &self,
        scene: &Scene,
        target: &TemplateTarget,
        candidate: recognition::TemplateMatch,
        scale_milli: u32,
    ) -> recognition::RecognitionResult<(Option<ColorEvaluation>, Option<OcrRegionUnresolvedReason>)>
    {
        let relative = target
            .color_check
            .as_ref()
            .and_then(|check| match &check.region {
                PackRegion::TemplateRelative(TemplateRelativeRegion::TemplateRelative {
                    offset,
                    width,
                    height,
                    ..
                }) => Some((check, offset, width, height)),
                _ => None,
            });
        let Some((check, offset, width, height)) = relative else {
            return Err(recognition::RecognitionError::fatal(
                "relative color declaration missing",
            ));
        };
        let Some((offset, width, height)) =
            template_scales::scaled_relative(*offset, *width, *height, scale_milli)
        else {
            return Ok((None, Some(OcrRegionUnresolvedReason::CoordinateOverflow)));
        };
        Ok(
            match resolve_template_relative_region(
                scene,
                PackPoint {
                    x: candidate.x,
                    y: candidate.y,
                },
                offset,
                width,
                height,
            ) {
                Ok(region) => (
                    Some(ColorEvaluation {
                        region: Some(region),
                        ..self.measure_color(
                            scene,
                            region,
                            check.expected,
                            check.alternatives.as_deref(),
                            check.max_distance,
                        )?
                    }),
                    None,
                ),
                Err((_, reason)) => (None, Some(reason)),
            },
        )
    }

    /// The joint acceptance of one candidate of `target` (`template-relative-color.md`): its
    /// relative color, when the target declares one, and (Workflow #411 B13) the brightness and
    /// contrast of its window, when `luma` is given; the candidate qualifies when each holds.
    pub(crate) fn joint_accepts(
        &self,
        scene: &Scene,
        target: &TemplateTarget,
        luma: Option<&template_luma::LumaCheck>,
        candidate: recognition::TemplateMatch,
        scale_milli: u32,
    ) -> recognition::RecognitionResult<JointCandidate> {
        let relative = target
            .color_check
            .as_ref()
            .is_some_and(|check| matches!(check.region, PackRegion::TemplateRelative(_)));
        let (color, unresolved) = if relative {
            self.relative_color_at(scene, target, candidate, scale_milli)?
        } else {
            (None, None)
        };
        let color_ok = !relative || color.is_some_and(|color| color.distance <= color.max_distance);
        let luma_ok = match luma {
            Some(check) if color_ok => {
                check.admits(check.measure(scene, candidate, scale_milli)?)
            }
            _ => true,
        };
        Ok(JointCandidate {
            color,
            unresolved,
            passed: color_ok && luma_ok,
        })
    }

    /// The joint template evaluation of `target`: the selection `search` makes with the joint
    /// acceptance ([`Self::joint_accepts`]), and the accepted candidate with the factor its
    /// template was resampled by (Workflow #396 REC-5; 1000 for the direct joint search). The
    /// target declares a relative color check, or (Workflow #411 B13) `luma` is the check of its
    /// floor; an absolute color check beside a floor holds for every candidate alike and is
    /// measured once.
    pub(crate) fn joint_color_evaluation(
        &self,
        scene: &Scene,
        target: &TemplateTarget,
        luma: Option<&template_luma::LumaCheck>,
        search: JointSearch<'_>,
    ) -> RecognitionPackResult<(TargetEvaluation, Option<recognition::ScaledMatch>)> {
        let relative = target
            .color_check
            .as_ref()
            .is_some_and(|check| matches!(check.region, PackRegion::TemplateRelative(_)));
        if !relative && luma.is_none() {
            return Err(RecognitionPackError::fatal(
                "relative color declaration missing",
            ));
        }
        let absolute_color = match &target.color_check {
            Some(check) if !relative => Some(self.evaluate_color_check(scene, &target.id, check)?),
            _ => None,
        };
        let threshold = self.pack.template_threshold(target);
        // #479 TPL-ALLOW: the search accepts a candidate at the bar the instance's allowance
        // lowered; the evidence keeps the declared threshold.
        let bar = self.template_allowance.bar(threshold);
        let mut best_color_score: Option<f32> = None;
        let mut best_color = None;
        let mut best_color_unresolved = None;
        let mut accepted_color = None;
        let mut accept = |candidate: recognition::TemplateMatch,
                          scale_milli: u32|
         -> recognition::RecognitionResult<bool> {
            let joint = self.joint_accepts(scene, target, luma, candidate, scale_milli)?;
            if best_color_score.is_none_or(|score| candidate.raw_score > score) {
                best_color_score = Some(candidate.raw_score);
                best_color = joint.color;
                best_color_unresolved = joint.unresolved;
            }
            if joint.passed {
                accepted_color = joint.color;
            }
            Ok(joint.passed)
        };
        let as_declared = |matched| recognition::ScaledMatch {
            matched,
            scale_milli: recognition::resample::SCALE_IDENTITY_MILLI,
        };
        let selection = match search {
            JointSearch::Filter {
                template_png,
                region,
                smoothed,
            } => {
                let accept = |candidate: recognition::TemplateMatch| {
                    accept(candidate, recognition::resample::SCALE_IDENTITY_MILLI)
                };
                let selection = if smoothed {
                    // Workflow #392 RM-1: the second comparison on a resampled scene.
                    scene.smoothed_match_template_with_filter(
                        template_png,
                        region,
                        self.default_match_metric(),
                        bar,
                        accept,
                    )
                } else {
                    scene.match_template_with_filter(
                        template_png,
                        region,
                        self.default_match_metric(),
                        bar,
                        accept,
                    )
                }
                .map_err(|err| primitive_error(&target.id, err))?;
                recognition::ScaledSelection {
                    best: as_declared(selection.best_template),
                    accepted: selection.accepted.map(as_declared),
                }
            }
            JointSearch::Map { maps, stage } => maps
                .select(bar, |found| accept(found.matched, found.scale_milli))
                .map_err(|err| target_unique::search_error(&target.id, stage, err))?,
        };
        let chosen = selection.accepted.unwrap_or(selection.best);
        let matched = chosen.matched;
        let accepted = selection.accepted.is_some();
        let (color, unresolved) = if !relative {
            (absolute_color, None)
        } else if accepted {
            (accepted_color, None)
        } else {
            (best_color, best_color_unresolved)
        };
        let color_ok = color.is_none_or(|color| color.distance <= color.max_distance);
        // Workflow #411 B13: the chosen candidate's window, recorded only for a declared floor.
        let luma_evidence = luma
            .map(|check| check.measure(scene, matched, chosen.scale_milli))
            .transpose()
            .map_err(|err| primitive_error(&target.id, err))?;
        let luma_ok = luma
            .zip(luma_evidence)
            .is_none_or(|(check, measured)| check.admits(measured));
        Ok((
            TargetEvaluation {
                id: target.id.clone(),
                kind: TargetKind::Template,
                sample_evaluations: Vec::new(),
                sampling: None,
                passed: accepted && color_ok,
                template: Some(TemplateEvaluation {
                    x: matched.x,
                    y: matched.y,
                    width: matched.width,
                    height: matched.height,
                    raw_score: matched.raw_score,
                    score: matched.score,
                    threshold,
                    scale_milli: target.scales.as_ref().map(|_| chosen.scale_milli),
                    luma: luma_evidence,
                    allowance: self.template_allowance.evidence(matched.score, threshold),
                    smoothed: None,
                }),
                color,
                ocr: None,
                nn: None,
                color_digest: None,
                color_share: None,
                composite: None,
                value_test: None,
                failure: None,
                uniqueness: None,
                message: match unresolved {
                    Some(reason) => format!(
                        "no joint template/color match; best template color region unresolved: {reason:?}"
                    ),
                    None => joint_message(
                        self.template_allowance.admits(matched.score, threshold),
                        color_ok,
                        luma_ok,
                    ),
                },
            },
            selection.accepted,
        ))
    }

    fn evaluate_color(
        &self,
        scene: &Scene,
        target: &ColorTarget,
    ) -> RecognitionPackResult<TargetEvaluation> {
        let color = self.evaluate_color_match(
            scene,
            &target.id,
            target.region,
            target.expected,
            target.alternatives.as_deref(),
            target.max_distance,
        )?;
        let passed = color.distance <= color.max_distance;

        Ok(TargetEvaluation {
            id: target.id.clone(),
            kind: TargetKind::Color,
            sample_evaluations: Vec::new(),
            sampling: None,
            passed,
            template: None,
            color: Some(color),
            ocr: None,
            nn: None,
            color_digest: None,
            color_share: None,
            composite: None,
            value_test: None,
            failure: None,
            uniqueness: None,
            message: if passed {
                "color passed".to_string()
            } else {
                "color failed".to_string()
            },
        })
    }

    fn evaluate_ocr(
        &self,
        context: &SceneEvaluation<'_>,
        target: &OcrTarget,
    ) -> RecognitionPackResult<TargetEvaluation> {
        if let Some(locate) = &target.locate {
            return self.evaluate_located_text(context, target, locate);
        }
        let (region, region_evidence) = match context.ocr_region(target) {
            Ok(region) => region,
            Err(error) => return anchor_not_matched(target, error),
        };
        (|| {
            let provider = self.vision_provider.as_ref().ok_or_else(|| {
                RecognitionPackError::fatal_with_code(
                    RecognitionPackErrorCode::VisionProviderMissing,
                    format!("ocr target '{}' has no injected vision provider", target.id),
                )
            })?;
            provider
                .require_ocr_model(&target.model_ref, &target.model_sha256)
                .map_err(|error| provider_error(&target.id, "ocr admission", error))?;
            // Workflow #428 CFL-2: the read's hand-over, made only when the provider is called.
            let hand_over = || {
                context.ocr_hand_over(
                    &target.id,
                    region,
                    OcrProviderBlocks::Implicit,
                    target.preprocess.as_ref(),
                    target.timeout_ms,
                )
            };
            // Workflow #396 REC-6: a field or reading target keeps its observation for the
            // frame's collection, and a second evaluation here reuses it.
            let (result, preprocess) = if context
                .remembered_targets
                .is_some_and(|targets| targets.contains(&target.id))
            {
                let kept = context
                    .observations
                    .borrow()
                    .observations
                    .get(&target.id)
                    .map(|kept| (kept.observation.result.clone(), kept.preprocess.clone()));
                match kept {
                    Some((mut result, preprocess)) => {
                        result.ppocr_diagnostics = Vec::new();
                        (result, preprocess)
                    }
                    None => {
                        // Workflow #396 REC-8: the gate's read of a kept target is one read of
                        // this page recognition's budget.
                        context.admit_text_read(&target.id, region)?;
                        let hand_over = hand_over()?;
                        let observation =
                            provider.read_text_with_execution_evidence(hand_over.request(
                                &target.languages,
                                target.timeout_ms,
                                &target.model_ref,
                                &target.model_sha256,
                            ));
                        context.count_text_read(region);
                        let mut observation =
                            observation.map_err(|err| provider_error(&target.id, "ocr", err))?;
                        observation.result = hand_over.restore(observation.result)?;
                        let preprocess = hand_over.into_evidence();
                        context.observations.borrow_mut().observations.insert(
                            target.id.clone(),
                            RememberedOcrObservation {
                                region,
                                region_evidence: region_evidence.clone(),
                                observation: observation.clone(),
                                preprocess: preprocess.clone(),
                            },
                        );
                        (observation.result, preprocess)
                    }
                }
            } else {
                let hand_over = hand_over()?;
                let result = provider
                    .read_text(hand_over.request(
                        &target.languages,
                        target.timeout_ms,
                        &target.model_ref,
                        &target.model_sha256,
                    ))
                    .map_err(|err| provider_error(&target.id, "ocr", err))?;
                (hand_over.restore(result)?, hand_over.into_evidence())
            };
            let ocr = validate_ocr_result(result, region)?;
            let (matched_expected, passed, message) =
                ocr_verdict(target, &ocr.text, ocr.confidence);

            Ok(TargetEvaluation {
                id: target.id.clone(),
                kind: TargetKind::Ocr,
                sample_evaluations: Vec::new(),
                sampling: None,
                passed,
                template: None,
                color: None,
                ocr: Some(Box::new(OcrEvaluation {
                    ppocr_diagnostics: ocr.ppocr_diagnostics,
                    raw_text: ocr.raw_text,
                    block_source_order: ocr.block_source_order,
                    region: Box::new(region_evidence.clone()),
                    text: ocr.text,
                    confidence: ocr.confidence,
                    matched_expected,
                    match_mode: target.match_mode,
                    blocks: ocr.blocks,
                    located: None,
                    preprocess,
                    shared_read: None,
                    below_floor: Vec::new(),
                })),
                nn: None,
                color_digest: None,
                color_share: None,
                composite: None,
                value_test: None,
                failure: None,
                uniqueness: None,
                message,
            })
        })()
        .map_err(|error: RecognitionPackError| error.with_region(&region_evidence))
    }

    fn evaluate_nn(
        &self,
        scene: &Scene,
        target: &NnTarget,
    ) -> RecognitionPackResult<TargetEvaluation> {
        let provider = self.vision_provider.as_ref().ok_or_else(|| {
            RecognitionPackError::fatal_with_code(
                RecognitionPackErrorCode::VisionProviderMissing,
                format!("nn target '{}' has no injected vision provider", target.id),
            )
        })?;
        let region = provider_region(scene, &target.id, &target.region)?;
        provider
            .require_nn_model(&target.model_ref, &target.model_sha256)
            .map_err(|error| provider_error(&target.id, "nn admission", error))?;
        let result = provider
            .classify(NnProviderRequest {
                frame: provider_frame(scene),
                region,
                model_ref: &target.model_ref,
                model_sha256: &target.model_sha256,
                candidate_labels: &target.candidate_labels,
                timeout_ms: target.timeout_ms,
            })
            .map_err(|err| provider_error(&target.id, "nn", err))?;
        let labels = validate_nn_result(result, &target.candidate_labels)?;
        let selected = match target.selection {
            NnSelectionMode::Best => labels.iter().find(|label| label.candidate),
            NnSelectionMode::Label => target.expected_label.as_deref().and_then(|expected| {
                labels
                    .iter()
                    .find(|label| label.candidate && label.label == expected)
            }),
        };
        let selected_label = selected.map(|label| label.label.clone());
        let selected_score = selected.map(|label| label.score);
        let passed = selected_score.is_some_and(|score| score >= target.minimum_score);

        Ok(TargetEvaluation {
            id: target.id.clone(),
            kind: TargetKind::Nn,
            sample_evaluations: Vec::new(),
            sampling: None,
            passed,
            template: None,
            color: None,
            ocr: None,
            nn: Some(NnEvaluation {
                requested_region: region,
                selected_label,
                selected_score,
                selection: target.selection,
                labels,
            }),
            color_digest: None,
            color_share: None,
            composite: None,
            value_test: None,
            failure: None,
            uniqueness: None,
            message: if passed {
                "nn passed".to_string()
            } else {
                "nn score below threshold or no eligible label".to_string()
            },
        })
    }

    fn evaluate_color_digest(
        &self,
        scene: &Scene,
        target: &ColorDigestTarget,
    ) -> RecognitionPackResult<TargetEvaluation> {
        let digest_error = |error: ColorDigestError| {
            RecognitionPackError::fatal(format!(
                "color_digest target '{}' failed: {error}",
                target.id
            ))
        };
        let algorithm = ColorDigestAlgorithm::parse(&target.algorithm).map_err(digest_error)?;
        let grid = ColorDigestGrid::new(target.columns, target.rows).map_err(digest_error)?;
        let expected = ColorDigest::from_hex(grid, &target.cells).map_err(digest_error)?;
        let observed =
            ColorDigest::compute(scene, target.region.into(), grid).map_err(digest_error)?;
        let distance = color_digest::distance(&expected, &observed, &target.exclude_cells)
            .map_err(digest_error)?;
        let passed = distance.passes(ColorDigestThresholds {
            max_mean_milli: target.max_mean_milli,
            max_cell: target.max_cell,
        });

        Ok(TargetEvaluation {
            id: target.id.clone(),
            kind: TargetKind::ColorDigest,
            sample_evaluations: Vec::new(),
            sampling: None,
            passed,
            template: None,
            color: None,
            ocr: None,
            nn: None,
            color_digest: Some(Box::new(ColorDigestEvaluation {
                algorithm: algorithm.as_str().to_string(),
                columns: grid.columns(),
                rows: grid.rows(),
                active_cells: distance.active_cells,
                mean_milli: distance.mean_milli,
                max_cell: distance.max_cell,
                worst_cell: distance.worst_cell,
                max_mean_milli: target.max_mean_milli,
                max_cell_threshold: target.max_cell,
                observed_cells: observed.to_hex(),
            })),
            color_share: None,
            composite: None,
            value_test: None,
            failure: None,
            uniqueness: None,
            message: if passed {
                "color digest passed".to_string()
            } else {
                "color digest distance above threshold".to_string()
            },
        })
    }

    /// How much of the target's region is near its colors, with the region's median
    /// ([`ShareRule`]). A target that did not pass has no `failure`: its numbers say why.
    fn evaluate_color_share(
        &self,
        scene: &Scene,
        target: &ColorShareTarget,
    ) -> RecognitionPackResult<TargetEvaluation> {
        let refused = |error: &dyn fmt::Display| {
            RecognitionPackError::fatal(format!(
                "color_share target '{}' failed: {error}",
                target.id
            ))
        };
        let measured = target
            .rule()
            .map_err(|error| refused(&error))?
            .measure(scene, target.region.into())
            .map_err(|error| refused(&error))?;

        Ok(TargetEvaluation {
            id: target.id.clone(),
            kind: TargetKind::ColorShare,
            sample_evaluations: Vec::new(),
            sampling: None,
            passed: measured.passed,
            template: None,
            color: None,
            ocr: None,
            nn: None,
            color_digest: None,
            color_share: Some(Box::new(
                actingcommand_contract::TaskDiagnosticColorShareData {
                    region: target.region.into(),
                    pixels: measured.share.pixels,
                    near_pixels: measured.share.near_pixels,
                    share_milli: measured.share.share_milli(),
                    min_milli: target.min_milli,
                    colors: target.colors.clone(),
                    tolerance: target.tolerance,
                    median: measured.median,
                },
            )),
            composite: None,
            value_test: None,
            failure: None,
            uniqueness: None,
            message: if measured.passed {
                "color share passed".to_string()
            } else {
                "color share below the least share".to_string()
            },
        })
    }

    /// Evaluates every member in declaration order through the same Scene context, so a
    /// template member reuses the template cache; the composite itself is never cached. A
    /// member error is the composite's error: it is never counted as a member that did not
    /// pass. The members' PP-OCR reports travel with the composite on both paths.
    fn evaluate_composite(
        &self,
        context: &SceneEvaluation<'_>,
        target: &CompositeTarget,
    ) -> RecognitionPackResult<TargetEvaluation> {
        let mut members = Vec::with_capacity(target.members.len());
        let mut ppocr_diagnostics = Vec::new();
        for member_id in &target.members {
            match context.evaluate_target(member_id) {
                Ok(evaluation) => {
                    ppocr_diagnostics.extend(evaluation.ppocr_diagnostics().iter().cloned());
                    members.push(CompositeMemberEvaluation {
                        target_id: member_id.clone(),
                        passed: evaluation.passed,
                        evaluation,
                    });
                }
                Err(mut error) => {
                    ppocr_diagnostics.append(&mut error.ppocr_diagnostics);
                    error.ppocr_diagnostics = ppocr_diagnostics;
                    error.message = format!(
                        "composite target '{}' member '{member_id}' failed: {}",
                        target.id, error.message
                    );
                    return Err(error);
                }
            }
        }
        let passed = match target.mode {
            CompositeMode::AllOf => members.iter().all(|member| member.passed),
            CompositeMode::AnyOf => members.iter().any(|member| member.passed),
        };
        let message = if passed {
            "composite passed".to_string()
        } else {
            format!(
                "composite failed; members not passed: {}",
                members
                    .iter()
                    .filter(|member| !member.passed)
                    .map(|member| member.target_id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };

        Ok(TargetEvaluation {
            id: target.id.clone(),
            kind: TargetKind::Composite,
            sample_evaluations: Vec::new(),
            sampling: None,
            passed,
            template: None,
            color: None,
            ocr: None,
            nn: None,
            color_digest: None,
            color_share: None,
            composite: Some(Box::new(CompositeEvaluation {
                mode: target.mode,
                members,
                ppocr_diagnostics,
            })),
            value_test: None,
            failure: None,
            uniqueness: None,
            message,
        })
    }

    fn evaluate_color_check(
        &self,
        scene: &Scene,
        target_id: &str,
        check: &ColorCheck,
    ) -> RecognitionPackResult<ColorEvaluation> {
        let PackRegion::Rect(region) = check.region else {
            return Err(RecognitionPackError::fatal(
                "relative color requires its template candidate",
            ));
        };
        self.evaluate_color_match(
            scene,
            target_id,
            region,
            check.expected,
            check.alternatives.as_deref(),
            check.max_distance,
        )
    }

    fn evaluate_color_match(
        &self,
        scene: &Scene,
        target_id: &str,
        region: PackRect,
        expected: [u8; 3],
        alternatives: Option<&[[u8; 3]]>,
        max_distance: Option<f32>,
    ) -> RecognitionPackResult<ColorEvaluation> {
        self.measure_color(scene, region, expected, alternatives, max_distance)
            .map_err(|err| primitive_error(target_id, err))
    }

    /// The one color acceptance of a color probe, a template's `color_check` and the
    /// `repeated_anchor` color predicate (Workflow #411 B3): the mean of `region` measured
    /// against `expected` and then each of `alternatives`, in declaration order. The nearest
    /// color, the earliest among equal distances, becomes the evaluation's `expected` and
    /// `distance`, so the region passes when that distance is within the one `max_distance`.
    pub(crate) fn measure_color(
        &self,
        scene: &Scene,
        region: PackRect,
        expected: [u8; 3],
        alternatives: Option<&[[u8; 3]]>,
        max_distance: Option<f32>,
    ) -> recognition::RecognitionResult<ColorEvaluation> {
        let measured = scene.compare_color(region.into(), expected)?;
        let mut nearest = (0, expected, measured.distance);
        for (position, alternative) in alternatives.unwrap_or(&[]).iter().enumerate() {
            let distance = scene.compare_color(region.into(), *alternative)?.distance;
            if distance < nearest.2 {
                nearest = (position + 1, *alternative, distance);
            }
        }
        let (index, expected, distance) = nearest;
        Ok(ColorEvaluation {
            distance,
            max_distance: self.color_max_distance(max_distance),
            mean: measured.mean,
            expected,
            region: None,
            expected_index: alternatives.map(|_| index),
        })
    }

    /// The declared per-target threshold, or the package default when none is declared.
    fn color_max_distance(&self, declared: Option<f32>) -> f32 {
        declared.unwrap_or(self.pack.defaults.color_max_distance)
    }

    fn validate_coordinate_space(&self, scene: &Scene) -> RecognitionPackResult<()> {
        // Workflow #392 DA-2b-A: a scene the display adapter brought from a translated frame is
        // read only by an evaluator placed for its layout ([`Self::on_scene`]), and a scene of
        // base pixels only by one that was not placed: a region is never read at its base place
        // in a scene that shows it elsewhere.
        if scene.layout().map(|layout| layout.key()) != self.placed_for {
            return Err(match self.on_scene(scene) {
                Err(refused) => refused,
                Ok(_) => RecognitionPackError::fatal(SCENE_NOT_PLACED),
            });
        }
        if let Some(expected) = self.pack.coordinate_space
            && (scene.width() != expected.width || scene.height() != expected.height)
        {
            return Err(RecognitionPackError::fatal(format!(
                "scene dimensions {}x{} do not match pack coordinate_space {}x{}",
                scene.width(),
                scene.height(),
                expected.width,
                expected.height
            )));
        }
        Ok(())
    }

    fn target(&self, target_id: &str) -> RecognitionPackResult<&RecognitionTarget> {
        // Workflow #522 S4b: a target whose box, placed with its declared anchor, does not fit this
        // copy's scene answers its own refusal, so it is never read at another place.
        if let Some(refused) = self.unplaced.get(target_id) {
            return Err(refused.clone());
        }
        let index = self.target_indexes.get(target_id).ok_or_else(|| {
            RecognitionPackError::fatal(format!("target id not found: {target_id}"))
        })?;
        Ok(&self.pack.targets[*index])
    }

    /// Workflow #522 S4b: the target `target_id` as its package declares it, whether or not this
    /// copy left it unread ([`Self::target`] answers such a target's refusal); `None` for an id the
    /// pack does not declare. What a target is never depends on where its box landed.
    pub(crate) fn declared_target(&self, target_id: &str) -> Option<&RecognitionTarget> {
        self.target_indexes
            .get(target_id)
            .map(|index| &self.pack.targets[*index])
    }

    /// Workflow #522 S4b (`contracts/display-adapter.md` section 8, "A declared anchor"): of a copy
    /// placed for a scene's layout ([`Self::on_scene`]), the refusal of `target_id` when its box,
    /// placed with the anchor its package declares, does not fit the scene
    /// (`display_map_unresolved` naming it), the one every read of it there answers; `None` for
    /// every other target, and always on the package's own evaluator. A page recognition reads no
    /// such target and judges a page by it only where the page's match depends on it.
    pub fn unplaced_refusal(&self, target_id: &str) -> Option<&RecognitionPackError> {
        self.unplaced.get(target_id)
    }

    /// Workflow #522 S4e (`contracts/display-adapter.md` section 8, "Scans"): of a copy placed for
    /// a scene's layout ([`Self::on_scene`]), the refusal of the candidate layout `layout_id` when
    /// one of its boxes, placed with the anchor the layout declares, does not fit the scene
    /// (`display_map_unresolved`), the one every projection of it there answers; `None` for every
    /// other layout, and always on the package's own evaluator.
    pub fn unplaced_layout_refusal(&self, layout_id: &str) -> Option<&RecognitionPackError> {
        self.unplaced_layouts.get(layout_id)
    }
}

pub fn unsupported_recognition_targets(
    pack: &RecognitionPack,
) -> Vec<UnsupportedRecognitionTarget> {
    pack.targets
        .iter()
        .filter_map(|target| match target {
            RecognitionTarget::Template(target) => {
                UnsupportedRecognitionTarget::of_template(target, &pack.schema_version)
            }
            RecognitionTarget::Color(_)
            | RecognitionTarget::ClickOnly(_)
            | RecognitionTarget::Ocr(_)
            | RecognitionTarget::Nn(_)
            | RecognitionTarget::ColorDigest(_)
            | RecognitionTarget::ColorShare(_)
            | RecognitionTarget::Composite(_)
            | RecognitionTarget::ValueTest(_) => None,
        })
        .collect()
}

impl RecognitionTarget {
    fn id(&self) -> &str {
        match self {
            Self::Template(target) => &target.id,
            Self::Color(target) => &target.id,
            Self::ClickOnly(target) => &target.id,
            Self::Ocr(target) => &target.id,
            Self::Nn(target) => &target.id,
            Self::ColorDigest(target) => &target.id,
            Self::ColorShare(target) => &target.id,
            Self::Composite(target) => &target.id,
            Self::ValueTest(target) => &target.id,
        }
    }
}

fn validate_wire_shape(value: &Value, schema: &str) -> RecognitionPackResult<()> {
    let root = value.as_object().ok_or_else(|| {
        RecognitionPackError::fatal("schema 0.6 recognition pack root must be an object")
    })?;
    for field in ["converter_schema_version", "generated", "generated_by"] {
        if root.contains_key(field) {
            return Err(RecognitionPackError::fatal(format!(
                "recognition pack contains unconsumed field '{field}'"
            ))
            .at_declaration(
                format!("/{field}"),
                actingcommand_contract::ResourceDeclarationReason::UnconsumedField,
            ));
        }
    }
    if schema != SCHEMA_0_7
        && (root.contains_key("candidate_layouts") || root.contains_key("target_consensus"))
    {
        return Err(RecognitionPackError::fatal(format!(
            "schema {schema} recognition pack declares candidate_layouts, which requires schema_version '{SCHEMA_0_7}'"
        ))
        .at_declaration(
            "/candidate_layouts".to_string(),
            actingcommand_contract::ResourceDeclarationReason::UnconsumedField,
        ));
    }
    // Past the gate above, only a schema 0.7 root can hold `candidate_layouts`.
    reject_unknown_fields(
        root,
        &[
            "schema_version",
            "game",
            "server",
            "locale",
            "coordinate_space",
            "defaults",
            "targets",
            "candidate_layouts",
            "target_consensus",
        ],
        "",
    )?;
    if let Some(coordinate_space) = root.get("coordinate_space")
        && !coordinate_space.is_null()
    {
        validate_strict_object(coordinate_space, &["width", "height"], "/coordinate_space")?;
    }
    if let Some(defaults) = root.get("defaults") {
        validate_strict_object(
            defaults,
            &["template_threshold", "color_max_distance", "match_metric"],
            "/defaults",
        )?;
    }
    let targets = root
        .get("targets")
        .and_then(Value::as_array)
        .ok_or_else(|| RecognitionPackError::fatal("schema 0.6 targets must be an array"))?;
    for (index, target) in targets.iter().enumerate() {
        let object = target.as_object().ok_or_else(|| {
            RecognitionPackError::fatal(format!("schema 0.6 target[{index}] must be an object"))
        })?;
        let target_type = object.get("type").and_then(Value::as_str).ok_or_else(|| {
            RecognitionPackError::fatal(format!("schema 0.6 target[{index}].type must be a string"))
        })?;
        let allowed = match target_type {
            "template" => {
                // Workflow #396 REC-7: schema 0.7 scores a gray-range mask; 0.6 still refuses
                // every mask.
                if schema == SCHEMA_0_7 {
                    template_mask::validate_mask_wire(object, index)?;
                } else if schema == "0.6" && object.contains_key("mask") {
                    return Err(RecognitionPackError::fatal_with_code(
                        RecognitionPackErrorCode::UnsupportedTarget,
                        format!(
                            "schema {schema} target[{index}].mask is deprecated_in_vNext and must be migrated"
                        ),
                    ).at_declaration(format!("/targets/{index}/mask"), actingcommand_contract::ResourceDeclarationReason::UnconsumedField));
                }
                if let Some(method) = object.get("method").and_then(Value::as_str)
                    && matches!(schema, "0.6" | SCHEMA_0_7)
                    && method != "ncc"
                {
                    return Err(RecognitionPackError::fatal_with_code(
                        RecognitionPackErrorCode::UnsupportedTarget,
                        format!(
                            "schema {schema} target[{index}].method='{method}' is deprecated_in_vNext and must be migrated"
                        ),
                    ).at_declaration(format!("/targets/{index}/method"), actingcommand_contract::ResourceDeclarationReason::UnconsumedField));
                }
                &[
                    "type",
                    "id",
                    "template_path",
                    "region",
                    "threshold",
                    "method",
                    "mask",
                    "rect_move",
                    "color_check",
                    "click",
                    "unique",
                    "scales",
                    "luma_floor",
                    // Workflow #522 S4b.
                    DISPLAY_ANCHOR_MEMBER,
                ][..]
            }
            // Workflow #411 B3: `alternatives`. Workflow #522 S4b: `display_anchor`.
            // Workflow #522 S4d: `click_display_anchor`.
            "color" if schema == SCHEMA_0_7 => &[
                "type",
                "id",
                "region",
                "expected",
                "click",
                "max_distance",
                "alternatives",
                DISPLAY_ANCHOR_MEMBER,
                CLICK_DISPLAY_ANCHOR_MEMBER,
            ][..],
            "color" => &[
                "type",
                "id",
                "region",
                "expected",
                "click",
                DISPLAY_ANCHOR_MEMBER,
                CLICK_DISPLAY_ANCHOR_MEMBER,
            ][..],
            "color_digest" | "color_share" | "composite" | "value_test" if schema != SCHEMA_0_7 => {
                return Err(RecognitionPackError::fatal_with_code(
                    RecognitionPackErrorCode::UnsupportedTarget,
                    format!(
                        "schema {schema} target[{index}] type '{target_type}' requires schema_version '{SCHEMA_0_7}'"
                    ),
                )
                .at_declaration(
                    format!("/targets/{index}/type"),
                    actingcommand_contract::ResourceDeclarationReason::InvalidValue,
                ));
            }
            "color_digest" => &[
                "type",
                "id",
                "region",
                "algorithm",
                "columns",
                "rows",
                "cells",
                "exclude_cells",
                "max_mean_milli",
                "max_cell",
                // Workflow #522 S4b.
                DISPLAY_ANCHOR_MEMBER,
            ][..],
            "color_share" => &[
                "type",
                "id",
                "region",
                "colors",
                "tolerance",
                "min_milli",
                DISPLAY_ANCHOR_MEMBER,
            ][..],
            "composite" => &["type", "id", "mode", "members"][..],
            // Workflow #396 REC-6.
            "value_test" => {
                value_test::validate_value_test_wire(object, index)?;
                &["type", "id", "left", "op", "right"][..]
            }
            "click_only" => &["type", "id", "click"][..],
            "ocr" if schema != SCHEMA_0_7 && object.contains_key("locate") => {
                return Err(RecognitionPackError::fatal_with_code(
                    RecognitionPackErrorCode::UnsupportedTarget,
                    format!(
                        "schema {schema} target[{index}].locate requires schema_version '{SCHEMA_0_7}'"
                    ),
                )
                .at_declaration(
                    format!("/targets/{index}/locate"),
                    actingcommand_contract::ResourceDeclarationReason::UnconsumedField,
                ));
            }
            // Workflow #428 CFL-2.
            "ocr" if schema != SCHEMA_0_7 && object.contains_key("preprocess") => {
                return Err(RecognitionPackError::fatal_with_code(
                    RecognitionPackErrorCode::UnsupportedTarget,
                    format!(
                        "schema {schema} target[{index}].preprocess requires schema_version '{SCHEMA_0_7}'"
                    ),
                )
                .at_declaration(
                    format!("/targets/{index}/preprocess"),
                    actingcommand_contract::ResourceDeclarationReason::UnconsumedField,
                ));
            }
            "ocr" => &[
                "type",
                "id",
                "region",
                "languages",
                "timeout_ms",
                "match_mode",
                "expected",
                "case_sensitive",
                "minimum_confidence",
                "model_ref",
                "model_sha256",
                "click",
                "locate",
                "unique",
                "preprocess",
                // Workflow #522 S4b.
                DISPLAY_ANCHOR_MEMBER,
                // Workflow #522 S4d.
                CLICK_DISPLAY_ANCHOR_MEMBER,
            ][..],
            "nn" => &[
                "type",
                "id",
                "region",
                "model_ref",
                "model_sha256",
                "candidate_labels",
                "minimum_score",
                "selection",
                "expected_label",
                "timeout_ms",
                "click",
                // Workflow #522 S4b.
                DISPLAY_ANCHOR_MEMBER,
                // Workflow #522 S4d.
                CLICK_DISPLAY_ANCHOR_MEMBER,
            ][..],
            other => {
                return Err(RecognitionPackError::fatal_with_code(
                    RecognitionPackErrorCode::UnsupportedTarget,
                    format!("schema 0.6 target[{index}] has unknown type '{other}'"),
                ));
            }
        };
        reject_unknown_fields(object, allowed, &format!("/targets/{index}"))?;
        // Workflow #522 S4b.
        validate_display_anchor_wire(object, index)?;
        // Workflow #522 S4d.
        validate_click_display_anchor_wire(object, index)?;
        // Workflow #396 REC-2.
        target_unique::validate_unique_wire(schema, object, index)?;
        // Workflow #396 REC-5.
        if target_type == "template" {
            template_scales::validate_scales_wire(schema, object, index)?;
            // Workflow #411 B13.
            template_luma::validate_luma_floor_wire(schema, object, index)?;
        }
        if let Some(locate) = object.get("locate") {
            validate_locate_wire(locate, &format!("/targets/{index}/locate"))?;
        }
        // Workflow #428 CFL-2: only an OCR target admits the member (refused above otherwise).
        if let Some(preprocess) = object.get("preprocess") {
            ocr_preprocess::validate_preprocess_wire(
                preprocess,
                &format!("/targets/{index}/preprocess"),
                false,
            )?;
        }
        if target_type == "color_digest"
            && let Some(algorithm) = object.get("algorithm").and_then(Value::as_str)
            && let Err(error) = ColorDigestAlgorithm::parse(algorithm)
        {
            return Err(RecognitionPackError::fatal_with_code(
                RecognitionPackErrorCode::UnsupportedTarget,
                format!("target[{index}].algorithm: {error}"),
            )
            .at_declaration(
                format!("/targets/{index}/algorithm"),
                actingcommand_contract::ResourceDeclarationReason::InvalidValue,
            ));
        }
        if let Some(mask) = object.get("mask").filter(|mask| !mask.is_null()) {
            let fields: &[&str] = match mask.get("type").and_then(Value::as_str) {
                Some("range") => &["type", "lower", "upper"],
                Some("bitmap") => &["type", "path"],
                _ => return Err(RecognitionPackError::fatal("unknown recognition mask type")),
            };
            validate_strict_object(mask, fields, &format!("/targets/{index}/mask"))?;
        }
        for field in ["region", "rect_move", "click"] {
            if let Some(rect) = object.get(field)
                && !rect.is_null()
                && !(field == "region" && rect.is_string())
            {
                if field == "region" && rect.get("mode").is_some() {
                    if target_type != "ocr" {
                        return Err(RecognitionPackError::fatal(
                            "template_relative region is only valid for OCR",
                        ));
                    }
                    // An OCR region between two templates: exactly its members, each side's and
                    // the top's too.
                    if rect.get("mode").and_then(Value::as_str) == Some("between_templates") {
                        let pointer = format!("/targets/{index}/region");
                        validate_strict_object(
                            rect,
                            &["mode", "left", "right", "top", "height", "min_width"],
                            &pointer,
                        )?;
                        for (member, fields) in [
                            ("left", &["anchor_target_id", "inset"][..]),
                            ("right", &["anchor_target_id", "inset"][..]),
                            ("top", &["from", "offset"][..]),
                        ] {
                            validate_strict_object(
                                rect.get(member).ok_or_else(|| {
                                    RecognitionPackError::fatal(format!(
                                        "between_templates region {member} missing"
                                    ))
                                })?,
                                fields,
                                &format!("{pointer}/{member}"),
                            )?;
                        }
                        continue;
                    }
                    validate_strict_object(
                        rect,
                        &["mode", "anchor_target_id", "offset", "width", "height"],
                        &format!("/targets/{index}/region"),
                    )?;
                    validate_strict_object(
                        rect.get("offset").ok_or_else(|| {
                            RecognitionPackError::fatal("relative region offset missing")
                        })?,
                        &["x", "y"],
                        &format!("/targets/{index}/region/offset"),
                    )?;
                    continue;
                }
                validate_strict_object(
                    rect,
                    &["x", "y", "width", "height"],
                    &format!("/targets/{index}/{field}"),
                )?;
            }
        }
        if let Some(color_check) = object.get("color_check")
            && !color_check.is_null()
        {
            let color_check_fields: &[&str] = if schema == SCHEMA_0_7 {
                // Workflow #411 B3: `alternatives`. Workflow #522 S4b: `display_anchor`.
                &[
                    "region",
                    "expected",
                    "max_distance",
                    "alternatives",
                    DISPLAY_ANCHOR_MEMBER,
                ]
            } else {
                &["region", "expected", DISPLAY_ANCHOR_MEMBER]
            };
            let color_check = validate_strict_object(
                color_check,
                color_check_fields,
                &format!("/targets/{index}/color_check"),
            )?;
            if let Some(region) = color_check.get("region") {
                if region.get("mode").is_some() {
                    // A color check's region hangs on its own template alone.
                    if region.get("mode").and_then(Value::as_str) != Some("template_relative") {
                        return Err(RecognitionPackError::fatal(
                            "a color check's region with a mode must be template_relative",
                        )
                        .at_declaration(
                            format!("/targets/{index}/color_check/region/mode"),
                            actingcommand_contract::ResourceDeclarationReason::InvalidValue,
                        ));
                    }
                    validate_strict_object(
                        region,
                        &["mode", "anchor_target_id", "offset", "width", "height"],
                        &format!("/targets/{index}/color_check/region"),
                    )?;
                    validate_strict_object(
                        region.get("offset").ok_or_else(|| {
                            RecognitionPackError::fatal("relative color offset missing")
                        })?,
                        &["x", "y"],
                        &format!("/targets/{index}/color_check/region/offset"),
                    )?;
                } else {
                    validate_strict_object(
                        region,
                        &["x", "y", "width", "height"],
                        &format!("/targets/{index}/color_check/region"),
                    )?;
                }
            }
        }
    }
    if let Some(layouts) = root.get("candidate_layouts") {
        candidate_layout::validate_candidate_layouts_wire(layouts)?;
    }
    Ok(())
}

/// Workflow #522 S4b (`contracts/resource-declarations.md`, "A box's display anchor"): the member
/// `display_anchor` of the target `object` (`/targets/<index>`) and of its `color_check`, one of
/// the nine anchor words, beside a box of the holder's own, a `region` of four numbers. A value
/// that is no text is `InvalidType`, a text outside the nine `InvalidValue`, and the member beside
/// any other region (`full_frame`, a region relative to a match or between two templates) or none
/// `UnconsumedField`, each at the member. A target type that takes no such box (a click-only
/// target, a check, a value test) refuses the name as an unknown member before this, and so does
/// every box that is no recognition region (a `click`).
fn validate_display_anchor_wire(
    object: &Map<String, Value>,
    index: usize,
) -> RecognitionPackResult<()> {
    let check = object.get("color_check").and_then(Value::as_object);
    for (holder, holder_pointer) in [
        (Some(object), format!("/targets/{index}")),
        (check, format!("/targets/{index}/color_check")),
    ] {
        let Some(holder) = holder else {
            continue;
        };
        let Some(anchor) = holder.get(DISPLAY_ANCHOR_MEMBER) else {
            continue;
        };
        let fixed_box = holder
            .get("region")
            .is_some_and(|region| region.is_object() && region.get("mode").is_none());
        let reason = match anchor.as_str() {
            None => actingcommand_contract::ResourceDeclarationReason::InvalidType,
            Some(word) if DisplayAnchor::from_word(word).is_none() => {
                actingcommand_contract::ResourceDeclarationReason::InvalidValue
            }
            Some(_) if !fixed_box => {
                actingcommand_contract::ResourceDeclarationReason::UnconsumedField
            }
            Some(_) => continue,
        };
        let pointer = format!("{holder_pointer}/{DISPLAY_ANCHOR_MEMBER}");
        return Err(RecognitionPackError::fatal(format!(
            "{pointer} must be one of the nine anchor words, beside a region of four numbers"
        ))
        .at_declaration(pointer, reason));
    }
    Ok(())
}

/// Workflow #522 S4d (`contracts/resource-declarations.md`, "A box's display anchor"): the member
/// `click_display_anchor` of the target `object` (`/targets/<index>`), the anchor its `click` moves
/// with: one of the nine anchor words, beside a `click` of the target's own. A value that is no text
/// is `InvalidType`, a text outside the nine `InvalidValue`, and the member beside no `click` (or a
/// `null` one) `UnconsumedField`, each at the member. A target type that takes no such member (a
/// template, whose click follows its match, a click-only target, a colour digest, a check, a value
/// test) refuses the name as an unknown member before this.
fn validate_click_display_anchor_wire(
    object: &Map<String, Value>,
    index: usize,
) -> RecognitionPackResult<()> {
    let Some(anchor) = object.get(CLICK_DISPLAY_ANCHOR_MEMBER) else {
        return Ok(());
    };
    let clicked = object.get("click").is_some_and(Value::is_object);
    let reason = match anchor.as_str() {
        None => actingcommand_contract::ResourceDeclarationReason::InvalidType,
        Some(word) if DisplayAnchor::from_word(word).is_none() => {
            actingcommand_contract::ResourceDeclarationReason::InvalidValue
        }
        Some(_) if !clicked => actingcommand_contract::ResourceDeclarationReason::UnconsumedField,
        Some(_) => return Ok(()),
    };
    let pointer = format!("/targets/{index}/{CLICK_DISPLAY_ANCHOR_MEMBER}");
    Err(RecognitionPackError::fatal(format!(
        "{pointer} must be one of the nine anchor words, beside a click of the target's own"
    ))
    .at_declaration(pointer, reason))
}

/// The wire shape of a schema 0.7 `locate` object (Workflow #396 REC-1): its members, the
/// `line_merge` keyword or object and the integer members of `cells`. Values are checked with
/// the typed declaration.
fn validate_locate_wire(value: &Value, pointer: &str) -> RecognitionPackResult<()> {
    let locate = validate_strict_object(
        value,
        &["normalize", "blocks", "line_merge", "cells"],
        pointer,
    )?;
    let invalid_type = |field: String| {
        RecognitionPackError::fatal(format!("{field} has the wrong type")).at_declaration(
            field,
            actingcommand_contract::ResourceDeclarationReason::InvalidType,
        )
    };
    for field in ["normalize", "blocks"] {
        match locate.get(field) {
            Some(value) if value.is_string() => {}
            Some(_) => return Err(invalid_type(format!("{pointer}/{field}"))),
            None => {
                return Err(
                    RecognitionPackError::fatal(format!("{pointer} lacks {field}")).at_declaration(
                        format!("{pointer}/{field}"),
                        actingcommand_contract::ResourceDeclarationReason::MissingField,
                    ),
                );
            }
        }
    }
    if let Some(line_merge) = locate.get("line_merge") {
        let line_merge_pointer = format!("{pointer}/line_merge");
        if line_merge.is_object() {
            let factor = validate_strict_object(line_merge, &["gap_factor"], &line_merge_pointer)?;
            if !factor.get("gap_factor").is_some_and(Value::is_u64) {
                return Err(invalid_type(format!("{line_merge_pointer}/gap_factor")));
            }
        } else if line_merge.as_str() != Some("none") {
            return Err(RecognitionPackError::fatal(format!(
                "{line_merge_pointer} must be \"none\" or {{\"gap_factor\": n}}"
            ))
            .at_declaration(
                line_merge_pointer,
                actingcommand_contract::ResourceDeclarationReason::InvalidValue,
            ));
        }
    }
    if let Some(cells) = locate.get("cells") {
        let cells_pointer = format!("{pointer}/cells");
        const CELL_FIELDS: [&str; 8] = [
            "x", "y", "width", "height", "pitch_x", "pitch_y", "columns", "rows",
        ];
        let cells = validate_strict_object(cells, &CELL_FIELDS, &cells_pointer)?;
        for field in CELL_FIELDS {
            if !cells.get(field).is_some_and(Value::is_i64) {
                return Err(invalid_type(format!("{cells_pointer}/{field}")));
            }
        }
    }
    Ok(())
}

fn validate_strict_object<'a>(
    value: &'a Value,
    allowed: &[&str],
    label: &str,
) -> RecognitionPackResult<&'a Map<String, Value>> {
    let object = value
        .as_object()
        .ok_or_else(|| RecognitionPackError::fatal(format!("{label} must be an object")))?;
    reject_unknown_fields(object, allowed, label)?;
    Ok(object)
}

fn reject_unknown_fields(
    object: &Map<String, Value>,
    allowed: &[&str],
    label: &str,
) -> RecognitionPackResult<()> {
    if let Some(field) = object
        .keys()
        .find(|field| !allowed.contains(&field.as_str()))
    {
        return Err(RecognitionPackError::fatal(format!(
            "{label} contains unknown field '{field}'"
        ))
        .at_declaration(
            format!("{label}/{}", field.replace('~', "~0").replace('/', "~1")),
            actingcommand_contract::ResourceDeclarationReason::UnknownField,
        ));
    }
    Ok(())
}

fn validate_pack(
    asset_resolver: &dyn AssetResolver,
    pack: &RecognitionPack,
    errors: &mut Vec<String>,
) {
    if !matches!(
        pack.schema_version.as_str(),
        "0.1" | "0.3" | "0.4" | "0.5" | "0.6" | SCHEMA_0_7
    ) {
        errors.push(format!(
            "unsupported schema_version '{}', expected one of '0.1', '0.3', '0.4', '0.5', '0.6', '0.7'",
            pack.schema_version
        ));
    }
    let schema_0_6_rules = matches!(pack.schema_version.as_str(), "0.6" | SCHEMA_0_7);
    let schema_0_7 = pack.schema_version == SCHEMA_0_7;
    match pack.coordinate_space {
        Some(space) if space.width > 0 && space.height > 0 => {}
        Some(space) => errors.push(format!(
            "coordinate_space dimensions must be positive: {}x{}",
            space.width, space.height
        )),
        None => errors.push(
            "coordinate_space is required; packs must declare their authored resolution"
                .to_string(),
        ),
    }
    validate_defaults(pack.defaults, errors);

    let mut seen = HashSet::new();
    for (index, target) in pack.targets.iter().enumerate() {
        let id = target.id();
        if id.is_empty() {
            errors.push(format!("target[{index}] id is empty"));
        } else if !seen.insert(id.to_string()) {
            errors.push(format!("target id '{id}' is duplicated"));
        }

        match target {
            RecognitionTarget::Template(target) => {
                if schema_0_6_rules {
                    if target.method != RecognitionMethod::Ncc {
                        errors.push(format!(
                            "target[{index}] method={:?} is deprecated_in_vNext; migrate to template+ncc, color, ocr, or nn",
                            target.method
                        ));
                    }
                    // Workflow #396 REC-7: schema 0.7 masks are checked with the other mask
                    // rules below.
                    if target.mask.is_some() && !schema_0_7 {
                        errors.push(format!(
                            "target[{index}] mask is deprecated_in_vNext and cannot be declared by schema {}",
                            pack.schema_version
                        ));
                    }
                }
                validate_region_shape(&target.region, &format!("target[{index}].region"), errors);
                if let Some(threshold) = target.threshold {
                    validate_template_threshold(
                        threshold,
                        &format!("target[{index}].threshold"),
                        errors,
                    );
                }
                if let Some(click) = target.click {
                    validate_rect_shape(click, &format!("target[{index}].click"), errors);
                }
                if let Some(rect_move) = target.rect_move {
                    validate_rect_shape(rect_move, &format!("target[{index}].rect_move"), errors);
                }
                if let Some(RecognitionMask::Bitmap { path }) = &target.mask {
                    validate_template_path(path, &format!("target[{index}].mask"), errors);
                }
                if let Some(check) = &target.color_check {
                    if let Err(error) = check.validate_for_template(&target.id) {
                        errors.push(format!("target[{index}]: {}", error.message()));
                    }
                    validate_max_distance(
                        check.max_distance,
                        schema_0_7,
                        &format!("target[{index}].color_check.max_distance"),
                        errors,
                    );
                    validate_color_alternatives(
                        check.expected,
                        check.alternatives.as_deref(),
                        schema_0_7,
                        &format!("target[{index}].color_check.alternatives"),
                        errors,
                    );
                    if let PackRegion::TemplateRelative(
                        TemplateRelativeRegion::TemplateRelative { width, height, .. },
                    ) = &check.region
                    {
                        if !schema_0_6_rules {
                            errors.push(format!(
                                "target[{index}] relative color requires schema_version '0.6' or '0.7'"
                            ));
                        }
                        if pack.coordinate_space.is_some_and(|space| {
                            *width as u32 > space.width || *height as u32 > space.height
                        }) {
                            errors.push(format!(
                                "target[{index}] relative color dimensions exceed coordinate space"
                            ));
                        }
                    }
                }
                validate_template_path(&target.template_path, &format!("target[{index}]"), errors);
                if is_template_path_safe(&target.template_path)
                    && !asset_resolver.contains_asset(&target.template_path)
                {
                    errors.push(format!(
                        "target[{index}] template '{}' does not exist",
                        target.template_path
                    ));
                }
            }
            RecognitionTarget::Color(target) => {
                let label = format!("target[{index}].region");
                validate_rect_shape(target.region, &label, errors);
                // A region past the coordinate space is refused here, as a digest's is. Before
                // `package` 58 it was admitted: its evaluation failed on a frame of base pixels,
                // and on a translated one it was read, cut to the frame.
                validate_region_within_coordinate_space(
                    &PackRegion::Rect(target.region),
                    pack.coordinate_space,
                    &label,
                    errors,
                );
                if let Some(click) = target.click {
                    validate_rect_shape(click, &format!("target[{index}].click"), errors);
                }
                validate_max_distance(
                    target.max_distance,
                    schema_0_7,
                    &format!("target[{index}].max_distance"),
                    errors,
                );
                validate_color_alternatives(
                    target.expected,
                    target.alternatives.as_deref(),
                    schema_0_7,
                    &format!("target[{index}].alternatives"),
                    errors,
                );
            }
            RecognitionTarget::ClickOnly(target) => {
                validate_rect_shape(target.click, &format!("target[{index}].click"), errors);
            }
            RecognitionTarget::Ocr(target) => {
                if !schema_0_6_rules {
                    errors.push(format!(
                        "target[{index}] type=ocr requires schema_version '0.6' or '0.7'"
                    ));
                }
                if let PackRegion::TemplateRelative(TemplateRelativeRegion::TemplateRelative {
                    anchor_target_id,
                    width,
                    height,
                    ..
                }) = &target.region
                {
                    if anchor_target_id.trim().is_empty()
                        || anchor_target_id.len() > MAX_VISION_STRING_BYTES
                    {
                        errors.push(format!("target[{index}] relative anchor id is invalid"));
                    }
                    match pack.targets.iter().find(|candidate| candidate.id() == anchor_target_id) {
                        Some(RecognitionTarget::Template(anchor)) if matches!(&anchor.region, PackRegion::Rect(_) | PackRegion::Keyword(_)) => {},
                        _ => errors.push(format!("target[{index}] relative anchor '{anchor_target_id}' must name a static template target")),
                    }
                    if *width <= 0
                        || *height <= 0
                        || pack.coordinate_space.is_some_and(|space| {
                            *width as u32 > space.width || *height as u32 > space.height
                        })
                    {
                        errors.push(format!(
                            "target[{index}] relative OCR dimensions exceed coordinate space"
                        ));
                    }
                } else if let PackRegion::TemplateRelative(
                    region @ TemplateRelativeRegion::BetweenTemplates { .. },
                ) = &target.region
                {
                    between_templates::validate_between_declaration(pack, index, region, errors);
                } else {
                    validate_region_shape(
                        &target.region,
                        &format!("target[{index}].region"),
                        errors,
                    );
                }
                validate_region_within_coordinate_space(
                    &target.region,
                    pack.coordinate_space,
                    &format!("target[{index}].region"),
                    errors,
                );
                validate_string_list(
                    &target.languages,
                    MAX_VISION_LANGUAGES,
                    "languages",
                    index,
                    errors,
                );
                validate_string_list(
                    &target.expected,
                    MAX_VISION_EXPECTED_VALUES,
                    "expected",
                    index,
                    errors,
                );
                validate_timeout(target.timeout_ms, index, errors);
                validate_unit_score(
                    target.minimum_confidence,
                    &format!("target[{index}].minimum_confidence"),
                    errors,
                );
                validate_model_reference(&target.model_ref, &target.model_sha256, index, errors);
                if let Some(click) = target.click {
                    validate_rect_shape(click, &format!("target[{index}].click"), errors);
                }
            }
            RecognitionTarget::Nn(target) => {
                if !schema_0_6_rules {
                    errors.push(format!(
                        "target[{index}] type=nn requires schema_version '0.6' or '0.7'"
                    ));
                }
                validate_region_shape(&target.region, &format!("target[{index}].region"), errors);
                validate_region_within_coordinate_space(
                    &target.region,
                    pack.coordinate_space,
                    &format!("target[{index}].region"),
                    errors,
                );
                validate_string_list(
                    &target.candidate_labels,
                    MAX_VISION_LABELS,
                    "candidate_labels",
                    index,
                    errors,
                );
                validate_unit_score(
                    target.minimum_score,
                    &format!("target[{index}].minimum_score"),
                    errors,
                );
                validate_timeout(target.timeout_ms, index, errors);
                validate_model_reference(&target.model_ref, &target.model_sha256, index, errors);
                match target.selection {
                    NnSelectionMode::Best if target.expected_label.is_some() => {
                        errors.push(format!(
                            "target[{index}].expected_label must be omitted when selection='best'"
                        ))
                    }
                    NnSelectionMode::Label => match target.expected_label.as_deref() {
                        Some(expected)
                            if target
                                .candidate_labels
                                .iter()
                                .any(|label| label == expected) => {}
                        Some(expected) => errors.push(format!(
                            "target[{index}].expected_label '{expected}' is not in candidate_labels"
                        )),
                        None => errors.push(format!(
                            "target[{index}].expected_label is required when selection='label'"
                        )),
                    },
                    NnSelectionMode::Best => {}
                }
                if let Some(click) = target.click {
                    validate_rect_shape(click, &format!("target[{index}].click"), errors);
                }
            }
            RecognitionTarget::ColorDigest(target) => {
                if !schema_0_7 {
                    errors.push(format!(
                        "target[{index}] type=color_digest requires schema_version '{SCHEMA_0_7}'"
                    ));
                }
                let label = format!("target[{index}].region");
                validate_rect_shape(target.region, &label, errors);
                validate_region_within_coordinate_space(
                    &PackRegion::Rect(target.region),
                    pack.coordinate_space,
                    &label,
                    errors,
                );
                if let Err(error) = validate_color_digest_declaration(target) {
                    errors.push(format!("target[{index}] {error}"));
                }
            }
            RecognitionTarget::ColorShare(target) => {
                if !schema_0_7 {
                    errors.push(format!(
                        "target[{index}] type=color_share requires schema_version '{SCHEMA_0_7}'"
                    ));
                }
                let label = format!("target[{index}].region");
                validate_rect_shape(target.region, &label, errors);
                validate_region_within_coordinate_space(
                    &PackRegion::Rect(target.region),
                    pack.coordinate_space,
                    &label,
                    errors,
                );
                if let Err(error) = target.rule() {
                    errors.push(format!("target[{index}] {error}"));
                }
            }
            RecognitionTarget::Composite(target) => {
                if !schema_0_7 {
                    errors.push(format!(
                        "target[{index}] type=composite requires schema_version '{SCHEMA_0_7}'"
                    ));
                }
                validate_composite_members(pack, index, target, errors);
            }
            RecognitionTarget::ValueTest(target) => {
                if !schema_0_7 {
                    errors.push(format!(
                        "target[{index}] value test '{}' requires schema_version '{SCHEMA_0_7}'",
                        target.id
                    ));
                }
            }
        }
    }
    target_consensus::validate_target_consensus(pack, errors);
    candidate_layout::validate_candidate_layouts(pack, errors);
    if let Err(refusal) = text_locate::validate_locate_declarations(pack) {
        errors.push(format!("{}: {}", refusal.pointer, refusal.explanation));
    }
    // Workflow #396 REC-2.
    target_unique::validate_unique_declarations(pack, errors);
    // Workflow #396 REC-7.
    template_mask::validate_mask_declarations(pack, errors);
    // Workflow #396 REC-5.
    template_scales::validate_scales_declarations(pack, errors);
    // Workflow #411 B13.
    template_luma::validate_luma_floor_declarations(pack, errors);
    // Workflow #396 REC-6.
    if let Err(refusal) = value_test::validate_value_test_declarations(pack) {
        errors.push(format!("{}: {}", refusal.pointer, refusal.explanation));
    }
}

/// Algorithm, grid, grid fit, cells and exclusion list of a digest declaration. The region
/// shape and its place in the coordinate space are checked by the caller.
fn validate_color_digest_declaration(target: &ColorDigestTarget) -> Result<(), ColorDigestError> {
    ColorDigestAlgorithm::parse(&target.algorithm)?;
    let grid = ColorDigestGrid::new(target.columns, target.rows)?;
    if let (Ok(width), Ok(height)) = (
        u32::try_from(target.region.width),
        u32::try_from(target.region.height),
    ) {
        grid.ensure_fits(width, height)?;
    }
    ColorDigest::from_hex(grid, &target.cells)?;
    color_digest::validate_exclude_cells(grid, &target.exclude_cells)?;
    Ok(())
}

/// 2..=8 distinct members, each an existing template, color, color_digest, color_share, OCR or NN
/// target or (Workflow #396 REC-6) value test.
fn validate_composite_members(
    pack: &RecognitionPack,
    index: usize,
    target: &CompositeTarget,
    errors: &mut Vec<String>,
) {
    if !COMPOSITE_MEMBERS.contains(&target.members.len()) {
        errors.push(format!(
            "target[{index}] composite '{}' must have {}..={} members, got {}",
            target.id,
            COMPOSITE_MEMBERS.start(),
            COMPOSITE_MEMBERS.end(),
            target.members.len()
        ));
    }
    let mut seen = HashSet::new();
    for member in &target.members {
        if !seen.insert(member.as_str()) {
            errors.push(format!(
                "target[{index}] composite '{}' repeats member '{member}'",
                target.id
            ));
            continue;
        }
        match pack
            .targets
            .iter()
            .find(|candidate| candidate.id() == member)
        {
            None => errors.push(format!(
                "target[{index}] composite '{}' member '{member}' does not exist",
                target.id
            )),
            Some(RecognitionTarget::Composite(_)) => errors.push(format!(
                "target[{index}] composite '{}' member '{member}' is a composite; composites do not nest",
                target.id
            )),
            Some(RecognitionTarget::ClickOnly(_)) => errors.push(format!(
                "target[{index}] composite '{}' member '{member}' is click-only and cannot be evaluated",
                target.id
            )),
            Some(
                RecognitionTarget::Template(_)
                | RecognitionTarget::Color(_)
                | RecognitionTarget::ColorDigest(_)
                | RecognitionTarget::ColorShare(_)
                | RecognitionTarget::Ocr(_)
                | RecognitionTarget::Nn(_)
                | RecognitionTarget::ValueTest(_),
            ) => {}
        }
    }
}

fn validate_max_distance(
    max_distance: Option<f32>,
    schema_0_7: bool,
    label: &str,
    errors: &mut Vec<String>,
) {
    let Some(max_distance) = max_distance else {
        return;
    };
    if !schema_0_7 {
        errors.push(format!("{label} requires schema_version '{SCHEMA_0_7}'"));
    }
    if !max_distance.is_finite() || max_distance < 0.0 {
        errors.push(format!("{label} must be finite and >= 0.0: {max_distance}"));
    }
}

/// Workflow #411 B3: a color probe's or check's `alternatives`, a schema 0.7 construct of
/// 1..=7 colors, none repeated and none equal to `expected`.
fn validate_color_alternatives(
    expected: [u8; 3],
    alternatives: Option<&[[u8; 3]]>,
    schema_0_7: bool,
    label: &str,
    errors: &mut Vec<String>,
) {
    let Some(alternatives) = alternatives else {
        return;
    };
    if !schema_0_7 {
        errors.push(format!("{label} requires schema_version '{SCHEMA_0_7}'"));
    }
    if !(1..=MAX_COLOR_ALTERNATIVES).contains(&alternatives.len()) {
        errors.push(format!(
            "{label} must hold 1..={MAX_COLOR_ALTERNATIVES} colors, got {}",
            alternatives.len()
        ));
    }
    for (position, color) in alternatives.iter().enumerate() {
        if *color == expected || alternatives[..position].contains(color) {
            errors.push(format!("{label}[{position}] repeats a declared color"));
        }
    }
}

fn validate_defaults(defaults: RecognitionDefaults, errors: &mut Vec<String>) {
    validate_template_threshold(
        defaults.template_threshold,
        "defaults.template_threshold",
        errors,
    );
    if !defaults.color_max_distance.is_finite() || defaults.color_max_distance < 0.0 {
        errors.push(format!(
            "defaults.color_max_distance must be finite and >= 0.0: {}",
            defaults.color_max_distance
        ));
    }
}

fn validate_timeout(timeout_ms: u64, index: usize, errors: &mut Vec<String>) {
    if timeout_ms == 0 || timeout_ms > MAX_VISION_TIMEOUT_MS {
        errors.push(format!(
            "target[{index}].timeout_ms must be in 1..={MAX_VISION_TIMEOUT_MS}: {timeout_ms}"
        ));
    }
}

fn validate_unit_score(score: f32, label: &str, errors: &mut Vec<String>) {
    if !score.is_finite() || !(0.0..=1.0).contains(&score) {
        errors.push(format!("{label} must be finite and in 0.0..=1.0: {score}"));
    }
}

fn validate_string_list(
    values: &[String],
    maximum_count: usize,
    field: &str,
    index: usize,
    errors: &mut Vec<String>,
) {
    if values.is_empty() {
        errors.push(format!(
            "target[{index}].{field} must include at least one value"
        ));
        return;
    }
    if values.len() > maximum_count {
        errors.push(format!(
            "target[{index}].{field} contains {} values, limit is {maximum_count}",
            values.len()
        ));
    }
    let mut seen = HashSet::new();
    for (value_index, value) in values.iter().enumerate() {
        if value.trim().is_empty() {
            errors.push(format!(
                "target[{index}].{field}[{value_index}] must not be blank"
            ));
        }
        if value.len() > MAX_VISION_STRING_BYTES {
            errors.push(format!(
                "target[{index}].{field}[{value_index}] exceeds {MAX_VISION_STRING_BYTES} bytes"
            ));
        }
        if !seen.insert(value) {
            errors.push(format!(
                "target[{index}].{field} contains duplicate value '{value}'"
            ));
        }
    }
}

fn validate_model_reference(
    model_ref: &str,
    model_sha256: &str,
    index: usize,
    errors: &mut Vec<String>,
) {
    if model_ref.trim().is_empty() {
        errors.push(format!("target[{index}].model_ref must not be blank"));
    }
    if model_ref.len() > 255 {
        errors.push(format!("target[{index}].model_ref exceeds 255 bytes"));
    }
    if model_ref.contains(['/', '\\', ':']) || model_ref == "." || model_ref == ".." {
        errors.push(format!(
            "target[{index}].model_ref must be a logical identifier, not a host path"
        ));
    }
    if model_sha256.len() != 64
        || !model_sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        errors.push(format!(
            "target[{index}].model_sha256 must be exactly 64 lowercase hexadecimal characters"
        ));
    }
}

fn validate_region_within_coordinate_space(
    region: &PackRegion,
    coordinate_space: Option<PackCoordinateSpace>,
    label: &str,
    errors: &mut Vec<String>,
) {
    let (PackRegion::Rect(rect), Some(space)) = (region, coordinate_space) else {
        return;
    };
    let right = i64::from(rect.x) + i64::from(rect.width);
    let bottom = i64::from(rect.y) + i64::from(rect.height);
    if right > i64::from(space.width) || bottom > i64::from(space.height) {
        errors.push(format!(
            "{label} exceeds coordinate_space {}x{}",
            space.width, space.height
        ));
    }
}

fn validate_template_threshold(threshold: f32, label: &str, errors: &mut Vec<String>) {
    if !threshold.is_finite() || !(0.0..=1.0).contains(&threshold) {
        errors.push(format!(
            "{label} must be finite and in 0.0..=1.0: {threshold}"
        ));
    }
}

fn validate_template_path(value: &str, label: &str, errors: &mut Vec<String>) {
    if value.is_empty() {
        errors.push(format!("{label} template_path is empty"));
    }
    if value.starts_with('/') {
        errors.push(format!("{label} template_path starts with '/'"));
    }
    if value.starts_with('\\') {
        errors.push(format!("{label} template_path starts with '\\'"));
    }
    if value.contains(':') {
        errors.push(format!("{label} template_path contains ':'"));
    }
    if value.contains('\\') {
        errors.push(format!("{label} template_path contains '\\'"));
    }
    if value
        .split('/')
        .any(|segment| segment == "." || segment == "..")
    {
        errors.push(format!(
            "{label} template_path contains '.' or '..' path segment"
        ));
    }
    if Path::new(value).is_absolute() {
        errors.push(format!("{label} template_path is absolute"));
    }
}

fn is_template_path_safe(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('/')
        && !value.starts_with('\\')
        && !value.contains(':')
        && !value.contains('\\')
        && !value
            .split('/')
            .any(|segment| segment == "." || segment == "..")
        && !Path::new(value).is_absolute()
}

fn validate_rect_shape(rect: PackRect, label: &str, errors: &mut Vec<String>) {
    if rect.x < 0 || rect.y < 0 {
        errors.push(format!(
            "{label} coordinates must be non-negative: ({}, {})",
            rect.x, rect.y
        ));
    }
    if rect.width <= 0 || rect.height <= 0 {
        errors.push(format!(
            "{label} dimensions must be positive: {}x{}",
            rect.width, rect.height
        ));
    }
}

fn resolve_template_relative_region(
    scene: &Scene,
    origin: PackPoint,
    offset: OcrRegionOffset,
    width: i32,
    height: i32,
) -> Result<PackRect, (Option<PackRect>, OcrRegionUnresolvedReason)> {
    let Some((x, y)) = origin
        .x
        .checked_add(offset.x)
        .zip(origin.y.checked_add(offset.y))
    else {
        return Err((None, OcrRegionUnresolvedReason::CoordinateOverflow));
    };
    let rect = PackRect {
        x,
        y,
        width,
        height,
    };
    let Some((right, bottom)) = x.checked_add(width).zip(y.checked_add(height)) else {
        return Err((Some(rect), OcrRegionUnresolvedReason::CoordinateOverflow));
    };
    if x < 0
        || y < 0
        || width <= 0
        || height <= 0
        || right < 0
        || bottom < 0
        || right as u32 > scene.width()
        || bottom as u32 > scene.height()
    {
        return Err((Some(rect), OcrRegionUnresolvedReason::OutOfFrame));
    }
    Ok(rect)
}

fn validate_region_shape(region: &PackRegion, label: &str, errors: &mut Vec<String>) {
    match region {
        PackRegion::TemplateRelative(_) => {
            errors.push(format!("{label} must be static for this target type"))
        }
        PackRegion::Rect(rect) => validate_rect_shape(*rect, label, errors),
        PackRegion::Keyword(value) if value == "full_frame" => {}
        PackRegion::Keyword(value) => errors.push(format!(
            "{label} string region must be 'full_frame', got '{value}'"
        )),
    }
}

fn target_region(
    target_id: &str,
    region: &PackRegion,
) -> RecognitionPackResult<Option<recognition::Rect>> {
    match region {
        PackRegion::TemplateRelative(_) => Err(RecognitionPackError::fatal(
            "template search region must be static",
        )),
        PackRegion::Rect(rect) => Ok(Some((*rect).into())),
        PackRegion::Keyword(value) if value == "full_frame" => Ok(None),
        PackRegion::Keyword(value) => Err(RecognitionPackError::fatal(format!(
            "template target '{target_id}' has unsupported region '{value}'"
        ))),
    }
}

fn provider_frame(scene: &Scene) -> VisionProviderFrame<'_> {
    VisionProviderFrame {
        width: scene.width(),
        height: scene.height(),
        rgb8_pixels: scene.rgb8_pixels(),
    }
}

fn provider_region(
    scene: &Scene,
    target_id: &str,
    region: &PackRegion,
) -> RecognitionPackResult<PackRect> {
    let rect = match region {
        PackRegion::TemplateRelative(_) => {
            return Err(RecognitionPackError::fatal(
                "relative OCR region requires its Scene evaluation context",
            ));
        }
        PackRegion::Rect(rect) => *rect,
        PackRegion::Keyword(value) if value == "full_frame" => PackRect {
            x: 0,
            y: 0,
            width: i32::try_from(scene.width()).map_err(|_| {
                RecognitionPackError::fatal(format!(
                    "vision target '{target_id}' frame width exceeds i32 range"
                ))
            })?,
            height: i32::try_from(scene.height()).map_err(|_| {
                RecognitionPackError::fatal(format!(
                    "vision target '{target_id}' frame height exceeds i32 range"
                ))
            })?,
        },
        PackRegion::Keyword(value) => {
            return Err(RecognitionPackError::fatal(format!(
                "vision target '{target_id}' has unsupported region '{value}'"
            )));
        }
    };
    if !rect_is_within(
        rect,
        PackRect {
            x: 0,
            y: 0,
            width: i32::try_from(scene.width())
                .map_err(|_| RecognitionPackError::fatal("scene width exceeds i32 range"))?,
            height: i32::try_from(scene.height())
                .map_err(|_| RecognitionPackError::fatal("scene height exceeds i32 range"))?,
        },
    ) {
        return Err(RecognitionPackError::fatal(format!(
            "vision target '{target_id}' region exceeds scene bounds"
        )));
    }
    Ok(rect)
}

fn provider_error(
    target_id: &str,
    capability: &str,
    err: VisionProviderError,
) -> RecognitionPackError {
    let code = if err.code() == VisionProviderErrorCode::InvalidResponse {
        RecognitionPackErrorCode::VisionProviderInvalidResponse
    } else {
        RecognitionPackErrorCode::VisionProviderFailure
    };
    let mut error = RecognitionPackError::fatal_with_code(
        code,
        format!(
            "{capability} provider failed for target '{target_id}' with {:?}: {}",
            err.code(),
            err.message()
        ),
    )
    .with_ppocr_diagnostics(err.ppocr_diagnostics().clone());
    error.provider_timed_out = err.code() == VisionProviderErrorCode::Timeout;
    error
}

/// The execution bindings an OCR observation's evidence may carry (Workflow #407 GPU-1 design
/// §2.4; runtime-client's official OCR reads the same four): requested and resolved provider,
/// whether the CPU execution provider was registered, whether CPU fallback was disabled, whether
/// fallback was forbidden, and the fallback observed.
///
/// - CPU on CPU: CPU registered, fallback not disabled, forbidden, none observed.
/// - CUDA on CUDA: CPU not registered, fallback disabled, forbidden, none observed.
/// - DirectML on DirectML (node-level fallback): CPU not registered, fallback not disabled, not
///   forbidden, and an observation either way (whether a role that ran had a node on the CPU).
/// - DirectML on the CPU (whole-model fallback): CPU registered, fallback not disabled, not
///   forbidden, and the fallback observed.
///
/// Every other combination is refused.
fn ocr_execution_provider_binding_is_valid(execution: &OcrProviderExecutionEvidence) -> bool {
    matches!(
        (
            execution.requested_provider,
            execution.resolved_provider,
            execution.cpu_ep_registered,
            execution.cpu_fallback_disabled,
            execution.fallback_forbidden,
            execution.fallback_observed,
        ),
        (
            OcrExecutionProviderKind::Cpu,
            OcrExecutionProviderKind::Cpu,
            true,
            false,
            true,
            None,
        ) | (
            OcrExecutionProviderKind::Cuda,
            OcrExecutionProviderKind::Cuda,
            false,
            true,
            true,
            None,
        ) | (
            OcrExecutionProviderKind::Directml,
            OcrExecutionProviderKind::Directml,
            false,
            false,
            false,
            Some(_),
        ) | (
            OcrExecutionProviderKind::Directml,
            OcrExecutionProviderKind::Cpu,
            true,
            false,
            false,
            Some(true),
        )
    )
}

#[derive(Debug)]
struct ValidatedOcrResult {
    ppocr_diagnostics: actingcommand_contract::PpocrDiagnostics,
    raw_text: String,
    block_source_order: Vec<usize>,
    text: String,
    confidence: Option<f32>,
    blocks: Vec<OcrTextEvidence>,
}

fn validate_ocr_result(
    result: OcrProviderResult,
    requested_region: PackRect,
) -> RecognitionPackResult<ValidatedOcrResult> {
    let diagnostics = result.ppocr_diagnostics.clone();
    (|| {
        if result.text.len() > MAX_OCR_TEXT_BYTES {
            return Err(invalid_provider_response(format!(
                "OCR aggregate text exceeds {MAX_OCR_TEXT_BYTES} bytes"
            )));
        }
        validate_optional_provider_score(result.confidence, "OCR aggregate confidence")?;
        if result.blocks.len() > MAX_OCR_BLOCKS {
            return Err(invalid_provider_response(format!(
                "OCR returned {} blocks, limit is {MAX_OCR_BLOCKS}",
                result.blocks.len()
            )));
        }

        let mut blocks = Vec::with_capacity(result.blocks.len());
        for (index, block) in result.blocks.into_iter().enumerate() {
            if block.text.len() > MAX_VISION_STRING_BYTES {
                return Err(invalid_provider_response(format!(
                    "OCR block[{index}] text exceeds {MAX_VISION_STRING_BYTES} bytes"
                )));
            }
            validate_optional_provider_score(
                block.confidence,
                &format!("OCR block[{index}] confidence"),
            )?;
            if !rect_is_within(block.rect, requested_region) {
                return Err(invalid_provider_response(format!(
                    "OCR block[{index}] rect is outside the requested ROI"
                )));
            }
            blocks.push((
                index,
                OcrTextEvidence {
                    text: block.text,
                    rect: block.rect,
                    confidence: block.confidence,
                    strips: Vec::new(),
                },
            ));
        }
        blocks.sort_by(|left, right| {
            let (left, right) = (&left.1, &right.1);
            (
                left.rect.y,
                left.rect.x,
                left.rect.height,
                left.rect.width,
                &left.text,
            )
                .cmp(&(
                    right.rect.y,
                    right.rect.x,
                    right.rect.height,
                    right.rect.width,
                    &right.text,
                ))
        });
        let (block_source_order, blocks): (Vec<_>, Vec<_>) = blocks.into_iter().unzip();
        let raw_text = result.text;
        let text = if blocks.is_empty() {
            raw_text.clone()
        } else {
            let text = blocks
                .iter()
                .map(|block| block.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if text.len() > MAX_OCR_TEXT_BYTES {
                return Err(invalid_provider_response(format!(
                    "sorted OCR block text exceeds {MAX_OCR_TEXT_BYTES} bytes"
                )));
            }
            text
        };
        Ok(ValidatedOcrResult {
            ppocr_diagnostics: result.ppocr_diagnostics,
            raw_text,
            block_source_order,
            text,
            confidence: result.confidence,
            blocks,
        })
    })()
    .map_err(|error: RecognitionPackError| error.with_ppocr_diagnostics(diagnostics))
}

fn validate_nn_result(
    result: NnProviderResult,
    candidate_labels: &[String],
) -> RecognitionPackResult<Vec<NnLabelEvidence>> {
    if result.labels.len() > MAX_VISION_RESULTS {
        return Err(invalid_provider_response(format!(
            "NN returned {} labels, limit is {MAX_VISION_RESULTS}",
            result.labels.len()
        )));
    }
    let candidates: HashSet<&str> = candidate_labels.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    let mut labels = Vec::with_capacity(result.labels.len());
    for (index, label) in result.labels.into_iter().enumerate() {
        if label.label.trim().is_empty() || label.label.len() > MAX_VISION_STRING_BYTES {
            return Err(invalid_provider_response(format!(
                "NN label[{index}] must be non-blank and at most {MAX_VISION_STRING_BYTES} bytes"
            )));
        }
        if !seen.insert(label.label.clone()) {
            return Err(invalid_provider_response(format!(
                "NN provider returned duplicate label '{}'",
                label.label
            )));
        }
        validate_provider_score(label.score, &format!("NN label[{index}] score"))?;
        labels.push(NnLabelEvidence {
            source_index: index,
            candidate: candidates.contains(label.label.as_str()),
            label: label.label,
            score: label.score,
        });
    }
    labels.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.label.cmp(&right.label))
    });
    Ok(labels)
}

fn validate_optional_provider_score(score: Option<f32>, label: &str) -> RecognitionPackResult<()> {
    if let Some(score) = score {
        validate_provider_score(score, label)?;
    }
    Ok(())
}

fn validate_provider_score(score: f32, label: &str) -> RecognitionPackResult<()> {
    if !score.is_finite() || !(0.0..=1.0).contains(&score) {
        return Err(invalid_provider_response(format!(
            "{label} must be finite and in 0.0..=1.0, got {score}"
        )));
    }
    Ok(())
}

fn invalid_provider_response(message: impl Into<String>) -> RecognitionPackError {
    RecognitionPackError::fatal_with_code(
        RecognitionPackErrorCode::VisionProviderInvalidResponse,
        message,
    )
}

fn rect_is_within(inner: PackRect, outer: PackRect) -> bool {
    if inner.x < outer.x
        || inner.y < outer.y
        || inner.width <= 0
        || inner.height <= 0
        || outer.width <= 0
        || outer.height <= 0
    {
        return false;
    }
    let inner_right = i64::from(inner.x) + i64::from(inner.width);
    let inner_bottom = i64::from(inner.y) + i64::from(inner.height);
    let outer_right = i64::from(outer.x) + i64::from(outer.width);
    let outer_bottom = i64::from(outer.y) + i64::from(outer.height);
    inner_right <= outer_right && inner_bottom <= outer_bottom
}

/// The verdict of an OCR target without `locate` on its text and confidence: the `expected`
/// value the text matches, whether the target passed (a match with a confidence of at least
/// `minimum_confidence`), and the developer message.
fn ocr_verdict(
    target: &OcrTarget,
    text: &str,
    confidence: Option<f32>,
) -> (Option<String>, bool, String) {
    let matched_expected = target
        .expected
        .iter()
        .find(|expected| ocr_text_matches(text, expected, target))
        .cloned();
    let confidence_ok =
        confidence.is_some_and(|confidence| confidence >= target.minimum_confidence);
    let passed = matched_expected.is_some() && confidence_ok;
    let message = match (matched_expected.is_some(), confidence_ok) {
        (true, true) => "ocr passed",
        (false, true) => "ocr text did not match",
        (true, false) => "ocr confidence below threshold",
        (false, false) => "ocr text did not match and confidence below threshold",
    }
    .to_string();
    (matched_expected, passed, message)
}

fn ocr_text_matches(text: &str, expected: &str, target: &OcrTarget) -> bool {
    if target.case_sensitive {
        match target.match_mode {
            OcrMatchMode::Exact => text == expected,
            OcrMatchMode::Contains => text.contains(expected),
        }
    } else {
        let text = text.to_lowercase();
        let expected = expected.to_lowercase();
        match target.match_mode {
            OcrMatchMode::Exact => text == expected,
            OcrMatchMode::Contains => text.contains(&expected),
        }
    }
}

fn primitive_error(target_id: &str, err: recognition::RecognitionError) -> RecognitionPackError {
    use actingcommand_contract::{
        ObservedMicroseconds, TemplateMatchTimingObservation, TemplateMatchTimingStage,
        TimingObservationClock, TimingObservationIssue,
    };
    let mut error = RecognitionPackError::fatal(format!(
        "recognition primitive failed for target '{target_id}': {err}"
    ));
    error.timing = err.timing().map(|timing| {
        Box::new(TemplateMatchTimingObservation {
            clock: TimingObservationClock::ProcessInstant,
            stage: match timing.stage {
                recognition::TemplateMatchTimingStage::Exact => TemplateMatchTimingStage::Exact,
                recognition::TemplateMatchTimingStage::Coarse => TemplateMatchTimingStage::Coarse,
                recognition::TemplateMatchTimingStage::Refinement => {
                    TemplateMatchTimingStage::Refinement
                }
                recognition::TemplateMatchTimingStage::ImageprocReturned => {
                    TemplateMatchTimingStage::ImageprocReturned
                }
                recognition::TemplateMatchTimingStage::JointTemplateColor => {
                    TemplateMatchTimingStage::JointTemplateColor
                }
            },
            elapsed_us: timing.elapsed_us.map_or(
                ObservedMicroseconds::Unavailable {
                    reason: TimingObservationIssue::DurationOverflow,
                },
                |value| ObservedMicroseconds::Measured { value },
            ),
            limit_us: timing.limit_us.map_or(
                ObservedMicroseconds::Unavailable {
                    reason: TimingObservationIssue::DurationOverflow,
                },
                |value| ObservedMicroseconds::Measured { value },
            ),
        })
    });
    error
}

fn template_message(template_ok: bool, color_ok: bool) -> String {
    match (template_ok, color_ok) {
        (true, true) => "template passed".to_string(),
        (false, true) => "template score below threshold".to_string(),
        (true, false) => "color check failed".to_string(),
        (false, false) => "template score below threshold and color check failed".to_string(),
    }
}

/// Workflow #411 B13: [`template_message`] of a joint evaluation, which also says when the
/// chosen window is below its luma floor.
fn joint_message(template_ok: bool, color_ok: bool, luma_ok: bool) -> String {
    match (template_ok && color_ok, luma_ok) {
        (_, true) => template_message(template_ok, color_ok),
        (true, false) => "luma floor not met".to_string(),
        (false, false) => format!(
            "{} and luma floor not met",
            template_message(template_ok, color_ok)
        ),
    }
}

fn default_template_threshold() -> f32 {
    0.90
}

fn default_color_max_distance() -> f32 {
    20.0
}

fn default_match_metric() -> RecognitionMatchMetric {
    RecognitionMatchMetric::CcorrNormed
}

#[cfg(test)]
mod tests {
    const PPOCR_V6_MEDIUM_MODEL_REF: &str = "PP-OCRv6_medium";

    use super::*;
    use std::io;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEST_DIR_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn json_pack_parses() {
        let pack = load_pack_from_json_str(&template_pack_json("templates/button.png"))
            .expect("pack parsed");

        assert_eq!(pack.schema_version, "0.1");
        assert_eq!(pack.targets.len(), 1);
    }

    #[test]
    fn default_thresholds_are_usable() {
        let pack = load_pack_from_json_str(
            r#"{
                "schema_version": "0.1",
                "coordinate_space": {"width": 20, "height": 20},
                "targets": [
                    {"type": "click_only", "id": "tap", "click": {"x": 1, "y": 2, "width": 3, "height": 4}}
                ]
            }"#,
        )
        .expect("pack parsed");

        assert_eq!(pack.defaults.template_threshold, 0.90);
        assert_eq!(pack.defaults.color_max_distance, 20.0);
        assert_eq!(
            pack.defaults.match_metric,
            RecognitionMatchMetric::CcorrNormed
        );
        RecognitionEvaluator::new(TestDir::new().path.clone(), pack).expect("defaults valid");
    }

    #[test]
    fn schema_0_3_pack_is_supported() {
        let pack = load_pack_from_json_str(
            r#"{
                "schema_version": "0.3",
                "coordinate_space": {"width": 20, "height": 20},
                "defaults": {"match_metric": "ccoeff_normed"},
                "targets": [
                    {"type": "click_only", "id": "tap", "click": {"x": 1, "y": 2, "width": 3, "height": 4}}
                ]
            }"#,
        )
        .expect("pack parsed");

        let evaluator = RecognitionEvaluator::new(TestDir::new().path.clone(), pack)
            .expect("schema 0.3 accepted");
        assert_eq!(
            evaluator.default_match_metric(),
            MatchMetric::CorrelationCoefficientNormalized
        );
        assert_eq!(evaluator.unsupported_target_count(), 0);
        assert!(evaluator.unsupported_targets().is_empty());
    }

    #[test]
    fn schema_0_4_pack_round_trips_template_color_and_click_targets() {
        let fixture = TemplateFixture::new();
        let pack = load_pack_from_json_str(
            r#"{
                "schema_version": "0.4",
                "coordinate_space": {"width": 64, "height": 48},
                "defaults": {"match_metric": "ccoeff_normed"},
                "targets": [
                    {
                        "type": "template",
                        "id": "page/home",
                        "template_path": "templates/button.png",
                        "region": {"x": 12, "y": 10, "width": 28, "height": 24},
                        "threshold": 0.90
                    },
                    {
                        "type": "color",
                        "id": "color/ap",
                        "region": {"x": 0, "y": 0, "width": 6, "height": 6},
                        "expected": [30, 31, 32],
                        "click": {"x": 1, "y": 2, "width": 3, "height": 4}
                    },
                    {
                        "type": "click_only",
                        "id": "tap/settings",
                        "click": {"x": 5, "y": 6, "width": 7, "height": 8}
                    }
                ]
            }"#,
        )
        .expect("pack parsed");
        let evaluator =
            RecognitionEvaluator::new(fixture.dir.path.clone(), pack).expect("schema 0.4 accepted");

        assert_eq!(
            evaluator.default_match_metric(),
            MatchMetric::CorrelationCoefficientNormalized
        );
        assert!(evaluator.unsupported_targets().is_empty());
        assert!(
            evaluator
                .evaluate_target(&fixture.scene_with_template(), "page/home")
                .expect("template evaluation")
                .passed
        );
        assert!(
            evaluator
                .evaluate_target(&fixture.blank_scene(), "color/ap")
                .expect("color evaluation")
                .passed
        );
        assert_eq!(
            evaluator.get_click_target("tap/settings").expect("click"),
            rect(5, 6, 7, 8)
        );
    }

    #[test]
    fn schema_0_5_pack_loads_method_mask_and_fails_loud_when_used() {
        let fixture = TemplateFixture::new();
        let pack = load_pack_from_json_str(
            r#"{
                "schema_version": "0.5",
                "coordinate_space": {"width": 64, "height": 48},
                "targets": [
                    {
                        "type": "template",
                        "id": "template",
                        "template_path": "templates/button.png",
                        "region": {"x": 12, "y": 10, "width": 28, "height": 24},
                        "method": "rgb_count",
                        "mask": {"type": "range", "lower": 1, "upper": 255},
                        "rect_move": {"x": 0, "y": 10, "width": 5, "height": 2}
                    }
                ]
            }"#,
        )
        .expect("pack parsed");
        let evaluator =
            RecognitionEvaluator::new(fixture.dir.path.clone(), pack).expect("schema 0.5 accepted");

        assert_eq!(evaluator.unsupported_target_count(), 1);
        assert_eq!(evaluator.unsupported_targets()[0].id, "template");
        assert_eq!(
            evaluator.unsupported_targets()[0].method,
            Some(RecognitionMethod::RgbCount)
        );
        assert!(evaluator.unsupported_targets()[0].mask);
        let err = evaluator
            .evaluate_target(&fixture.blank_scene(), "template")
            .expect_err("unsupported target fails loud");

        assert_fatal_contains(err, "unsupported recognition semantics");
    }

    #[test]
    fn supported_schemas_reject_unknown_fields() {
        let legacy = load_pack_from_json_str(
            r#"{
                "schema_version": "0.5",
                "coordinate_space": {"width": 2, "height": 1},
                "legacy_extension": true,
                "targets": [
                    {
                        "type": "click_only",
                        "id": "tap",
                        "click": {"x": 0, "y": 0, "width": 1, "height": 1},
                        "legacy_target_extension": true
                    }
                ]
            }"#,
        )
        .expect_err("unknown fields are rejected in every supported declaration format");
        assert_fatal_contains(legacy, "unknown field 'legacy_extension'");

        let err = load_pack_from_json_str(
            r#"{
                "schema_version": "0.6",
                "converter_schema_version": "0.5",
                "generated": true,
                "generated_by": "actingcommand-resource-convert",
                "coordinate_space": {"width": 2, "height": 1},
                "targets": []
            }"#,
        )
        .expect_err("unconsumed metadata is rejected before recognition admission");
        let issue = err
            .declaration_issue()
            .expect("structured declaration issue");
        assert_eq!(issue.field_path, "/converter_schema_version");
        assert_eq!(
            issue.reason,
            actingcommand_contract::ResourceDeclarationReason::UnconsumedField
        );

        let err = load_pack_from_json_str(
            r#"{
                "schema_version": "0.6",
                "generated": "true",
                "coordinate_space": {"width": 2, "height": 1},
                "targets": []
            }"#,
        )
        .expect_err("unconsumed declaration is rejected regardless of its value");
        assert_fatal_contains(err, "unconsumed field 'generated'");

        let err = load_pack_from_json_str(
            r#"{
                "schema_version": "0.6",
                "coordinate_space": {"width": 2, "height": 1},
                "unexpected": true,
                "targets": []
            }"#,
        )
        .expect_err("v0.6 unknown root field rejected");
        assert_fatal_contains(err, "unknown field 'unexpected'");

        let err = load_pack_from_json_str(
            r#"{
                "schema_version": "0.6",
                "coordinate_space": {"width": 2, "height": 1},
                "targets": [
                    {
                        "type": "click_only",
                        "id": "tap",
                        "click": {"x": 0, "y": 0, "width": 1, "height": 1},
                        "unexpected": true
                    }
                ]
            }"#,
        )
        .expect_err("v0.6 unknown target field rejected");
        assert_fatal_contains(err, "unknown field 'unexpected'");
    }

    #[test]
    fn schema_0_6_rejects_deprecated_template_primitives() {
        for (field, value, expected) in [
            ("method", r#""rgb_count""#, "deprecated_in_vNext"),
            (
                "mask",
                r#"{"type":"range","lower":1,"upper":255}"#,
                "deprecated_in_vNext",
            ),
        ] {
            let json = format!(
                r#"{{
                    "schema_version": "0.6",
                    "coordinate_space": {{"width": 2, "height": 1}},
                    "targets": [{{
                        "type": "template",
                        "id": "legacy",
                        "template_path": "templates/legacy.png",
                        "region": "full_frame",
                        "{field}": {value}
                    }}]
                }}"#
            );
            let err = load_pack_from_json_str(&json).expect_err("deprecated primitive rejected");
            assert_eq!(err.code(), RecognitionPackErrorCode::UnsupportedTarget);
            assert_fatal_contains(err, expected);
        }
    }

    #[test]
    fn schema_0_6_ocr_exact_and_contains_are_runtime_owned() {
        let scene = Scene::from_rgb8(2, 1, &[1, 2, 3, 4, 5, 6]).expect("scene");
        let provider = Arc::new(TestVisionProvider {
            execution: None,
            ocr: Ok(OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: "provider aggregate is not authoritative".to_string(),
                blocks: vec![OcrProviderTextBlock {
                    text: "Hello Runtime".to_string(),
                    rect: rect(0, 0, 2, 1),
                    confidence: Some(0.95),
                }],
                confidence: Some(0.95),
                detection: None,
            }),
            nn: Err(VisionProviderError::new(
                VisionProviderErrorCode::Unavailable,
                "unused",
            )),
        });
        let exact = vision_evaluator(
            ocr_pack_json("exact", "hello runtime", 0.90),
            provider.clone(),
        );
        let contains = vision_evaluator(ocr_pack_json("contains", "runtime", 0.90), provider);

        let exact_result = exact.evaluate_target(&scene, "ocr/page").expect("exact");
        assert!(exact_result.passed);
        assert_eq!(exact_result.kind, TargetKind::Ocr);
        assert_eq!(
            exact_result.ocr.expect("ocr evidence").text,
            "Hello Runtime"
        );
        assert!(
            contains
                .evaluate_target(&scene, "ocr/page")
                .expect("contains")
                .passed
        );
        // WF345 R1/R3: the existing OCR specification now includes its business projection
        // and bounded consensus; source strings, not backend repeatability, determine votes.
        use actingcommand_contract::{CandidateFeature, CandidateUnknownReason};
        let identity: CandidateIdentityDeclaration = serde_json::from_value(serde_json::json!({
            "entries":[{"id":"first","aliases":["hello runtime","HELLO　RUNTIME"]},{"id":"second","aliases":["other name"]}],
            "recognition":{"kind":"ocr_aliases","max_distance":1,"minimum_margin":1,"minimum_confidence_milli":800,"confusions":{"0":"o"}}
        })).unwrap();
        identity.validate().unwrap();
        assert!(
            matches!(identity.map_ocr("Ｈｅｌｌ０　Ｒｕｎｔｉｍｅ", Some(950)), CandidateFeature::Identity { value, .. } if value == "first")
        );
        assert!(matches!(
            identity.map_ocr("hello runtime", None),
            CandidateFeature::Unknown {
                reason: CandidateUnknownReason::LowConfidence,
                ..
            }
        ));
        let mut ambiguous = identity.clone();
        ambiguous.entries[1].aliases = vec!["hello runtime".to_owned()];
        assert!(matches!(
            ambiguous.map_ocr("hello runtime", Some(950)),
            CandidateFeature::Unknown {
                reason: CandidateUnknownReason::Ambiguous,
                ..
            }
        ));
        let consensus = CandidateConsensus {
            samples: (0..3)
                .map(|frame| CandidateSampleVariant {
                    frame,
                    ..CandidateSampleVariant::default()
                })
                .collect(),
            aggregate: CandidateAggregation::Majority { k: 2 },
        };
        let values = [
            identity.map_ocr("hello runtime", Some(950)),
            identity.map_ocr("hell0 runtime", Some(950)),
            identity.map_ocr("other name", Some(950)),
        ];
        assert!(
            matches!(consensus.aggregate(&values), CandidateFeature::Identity { value, .. } if value == "first")
        );
        assert!(matches!(
            consensus.aggregate(&values[..2]),
            CandidateFeature::Unknown {
                reason: CandidateUnknownReason::NoConsensus,
                ..
            }
        ));
        let median = CandidateConsensus {
            samples: (0..4)
                .map(|frame| CandidateSampleVariant {
                    frame,
                    ..CandidateSampleVariant::default()
                })
                .collect(),
            aggregate: CandidateAggregation::Median,
        };
        assert_eq!(
            median.aggregate(&[9, 2, 5, 3].map(|value| CandidateFeature::Integer {
                value,
                confidence: None
            })),
            CandidateFeature::Integer {
                value: 3,
                confidence: None
            }
        );
        let mut projected = exact.clone();
        projected.pack.schema_version = "0.7".into();
        projected.pack.candidate_layouts = vec![serde_json::from_value(serde_json::json!({
            "id":"choices","page_id":"home","kind":"fixed_slots",
            "sample_interval_ms":1,
            "features":[{"name":"business_id","value":"identity","identity":identity,"consensus":{"samples":[{"frame":0},{"frame":1},{"frame":2}],"aggregate":{"kind":"majority","k":2}}}],
            "slots":[{"rect":{"x":0,"y":0,"width":2,"height":1},"click":{"x":0,"y":0,"width":2,"height":1},"targets":{"business_id":"ocr/page"}}]
        })).unwrap()];
        let second = Scene::from_rgb8(2, 1, &[1, 2, 3, 4, 5, 6]).unwrap();
        let third = Scene::from_rgb8(2, 1, &[1, 2, 3, 4, 5, 6]).unwrap();
        let projection = projected
            .scene_context(&third)
            .project_candidates_with_samples(
                "choices",
                &[&scene, &second, &third],
                &mut |_, _, _, _| Ok(()),
            )
            .unwrap();
        projection.validate().unwrap();
        assert_eq!(projection.recognition_evidence()[0].samples.len(), 3);
        let repeated = CandidateConsensus {
            samples: vec![CandidateSampleVariant::default(); 3],
            aggregate: CandidateAggregation::KOfN { k: 2 },
        };
        assert!(repeated.validate(CandidateFeatureValue::Passed).is_err());
        assert!(matches!(
            repeated.aggregate(&[true; 3].map(|value| CandidateFeature::Boolean {
                value,
                confidence: None
            })),
            CandidateFeature::Unknown { .. }
        ));
        let mut predicate = exact.clone();
        predicate.pack.target_consensus.insert(
            "ocr/page".into(),
            TargetConsensus {
                samples: consensus.samples.clone(),
                k: 2,
                sample_interval_ms: 1,
            },
        );
        assert!(
            predicate
                .scene_context(&scene)
                .evaluate_target("ocr/page")
                .is_err()
        );
        let context = predicate
            .scene_context_with_samples(&[&scene, &second, &third])
            .unwrap();
        let result = context.evaluate_target("ocr/page").unwrap();
        assert!(result.passed);
        assert_eq!(result.sample_evaluations.len(), 3);
        assert!(matches!(
            result.sampling,
            Some(actingcommand_contract::TaskDiagnosticSamplingData::Consensus { k: 2, .. })
        ));
        assert!(
            predicate
                .scene_context_with_samples(&[&scene, &scene, &third])
                .is_err()
        );
        let RecognitionTarget::Ocr(target) = predicate.target("ocr/page").unwrap() else {
            unreachable!()
        };
        assert_eq!(
            predicate
                .maximum_provider_ms(["ocr/page", "ocr/page"])
                .unwrap(),
            target.timeout_ms * 3,
            "one sampled target context shares its completed transaction"
        );
        assert_eq!(
            exact.maximum_provider_ms(["ocr/page", "ocr/page"]).unwrap(),
            target.timeout_ms * 2,
            "ordinary OCR references remain distinct calls"
        );
        let expired = std::time::Instant::now() - std::time::Duration::from_millis(1);
        assert!(
            predicate
                .scene_context_with_samples(&[&scene, &second, &third])
                .unwrap()
                .with_sample_deadline(expired)
                .evaluate_target("ocr/page")
                .unwrap_err()
                .message()
                .contains("deadline")
        );
        assert!(
            exact
                .scene_context(&scene)
                .with_sample_deadline(expired)
                .evaluate_target("ocr/page")
                .unwrap_err()
                .message()
                .contains("deadline")
        );
        assert!(
            matches!(&projection.candidates()[0].features["business_id"], CandidateFeature::Identity { value, .. } if value == "first")
        );
        let mut changed = projection.candidates().to_vec();
        if let CandidateFeature::Identity { value, .. } =
            changed[0].features.get_mut("business_id").unwrap()
        {
            *value = "second".into();
        }
        let changed = actingcommand_contract::CandidateProjection::new(
            "home",
            "choices",
            projection.layout_kind(),
            projection.frame(),
            changed,
        )
        .unwrap();
        assert_ne!(
            projection.candidate_set_sha256(),
            changed.candidate_set_sha256()
        );
        projected.pack.candidate_layouts[0].features[0]
            .consensus
            .as_mut()
            .unwrap()
            .samples[2]
            .frame = 1;
        projected.pack.candidate_layouts[0].sample_interval_ms = 1;
        assert_eq!(
            projected
                .scene_context(&scene)
                .project_candidates("choices")
                .unwrap_err()
                .code()
                .as_str(),
            "candidate_samples_unavailable"
        );
    }

    #[test]
    fn post_admission_ocr_requires_execution_evidence_without_changing_normal_evaluation() {
        let provider = Arc::new(TestVisionProvider {
            execution: None,
            ocr: Ok(OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: "hello".to_string(),
                blocks: vec![OcrProviderTextBlock {
                    text: "hello".to_string(),
                    rect: rect(0, 0, 2, 1),
                    confidence: Some(1.0),
                }],
                confidence: Some(1.0),
                detection: None,
            }),
            nn: Err(VisionProviderError::new(
                VisionProviderErrorCode::Unavailable,
                "unused",
            )),
        });
        let evaluator = vision_evaluator(ocr_pack_json("exact", "hello", 0.0), provider);
        let scene = Scene::from_rgb8(2, 1, &[0; 6]).expect("scene");

        assert!(
            evaluator
                .evaluate_target(&scene, "ocr/page")
                .expect("normal OCR compatibility path")
                .passed
        );
        let error = evaluator
            .evaluate_ocr_observation(&scene, "ocr/page")
            .expect_err("attestation-free observation must fail closed");
        assert_eq!(
            error.code(),
            RecognitionPackErrorCode::VisionProviderInvalidResponse
        );
        assert!(error.message().contains("missing execution evidence"));
    }

    #[test]
    fn post_admission_ocr_requires_provider_specific_execution_evidence() {
        let scene = Scene::from_rgb8(2, 1, &[0; 6]).expect("scene");
        for provider in [
            OcrExecutionProviderKind::Cpu,
            OcrExecutionProviderKind::Cuda,
        ] {
            let evaluator = observation_evaluator(execution_evidence(provider));
            let evaluation = evaluator
                .evaluate_ocr_observation(&scene, "ocr/page")
                .expect("valid provider-specific execution evidence");
            assert_eq!(evaluation.text, "hello");
            assert_eq!(evaluation.execution.requested_provider, provider);
            assert_eq!(evaluation.execution.resolved_provider, provider);
        }

        let valid_cpu = execution_evidence(OcrExecutionProviderKind::Cpu);
        let valid_cuda = execution_evidence(OcrExecutionProviderKind::Cuda);
        let mut invalid = Vec::new();

        let mut cpu_fallback_disabled = valid_cpu.clone();
        cpu_fallback_disabled.cpu_fallback_disabled = true;
        invalid.push(("CPU fallback-disable inversion", cpu_fallback_disabled));

        let mut cpu_ep_missing = valid_cpu.clone();
        cpu_ep_missing.cpu_ep_registered = false;
        invalid.push(("CPU EP missing", cpu_ep_missing));

        let mut cuda_cpu_ep_registered = valid_cuda.clone();
        cuda_cpu_ep_registered.cpu_ep_registered = true;
        invalid.push(("CUDA registered CPU EP", cuda_cpu_ep_registered));

        let mut cuda_fallback_enabled = valid_cuda.clone();
        cuda_fallback_enabled.cpu_fallback_disabled = false;
        invalid.push(("CUDA CPU fallback enabled", cuda_fallback_enabled));

        let mut provider_mismatch = valid_cpu.clone();
        provider_mismatch.resolved_provider = OcrExecutionProviderKind::Cuda;
        invalid.push(("requested/resolved mismatch", provider_mismatch));

        let mut model_mismatch = valid_cpu.clone();
        model_mismatch.model_sha256 = "b".repeat(64);
        invalid.push(("model mismatch", model_mismatch));

        let mut incomplete = valid_cpu.clone();
        incomplete.complete = false;
        invalid.push(("incomplete evidence", incomplete));

        let mut fallback_allowed = valid_cpu.clone();
        fallback_allowed.fallback_forbidden = false;
        invalid.push(("fallback allowed", fallback_allowed));

        let mut fallback_observed = valid_cpu;
        fallback_observed.fallback_observed = Some(true);
        invalid.push(("fallback observed", fallback_observed));

        for (label, execution) in invalid {
            let error = observation_evaluator(execution)
                .evaluate_ocr_observation(&scene, "ocr/page")
                .expect_err(label);
            assert_eq!(
                error.code(),
                RecognitionPackErrorCode::VisionProviderInvalidResponse,
                "{label}"
            );
            assert!(
                error
                    .message()
                    .contains("execution evidence does not match target"),
                "{label}: {}",
                error.message()
            );
        }
    }

    /// Workflow #407 GPU-1 C (design `rd-1031/perf-407/design-gpu1.md` §2.4): DirectML evidence
    /// is admitted in exactly two bindings. On DirectML (node-level fallback) the CPU execution
    /// provider is not registered, CPU fallback is neither disabled nor forbidden, and the
    /// observation says either way whether a role that ran had a node on the CPU. On the CPU
    /// after a whole-model fallback the CPU execution provider is registered, fallback is
    /// neither disabled nor forbidden, and the fallback is observed. Every other combination
    /// that names DirectML, and the DirectML flags beside a CPU request, is refused.
    #[test]
    fn directml_evidence_admits_its_two_bindings_and_nothing_else() {
        let scene = Scene::from_rgb8(2, 1, &[0; 6]).expect("scene");
        let on_directml = |observed: bool| OcrProviderExecutionEvidence {
            requested_provider: OcrExecutionProviderKind::Directml,
            resolved_provider: OcrExecutionProviderKind::Directml,
            cpu_ep_registered: false,
            cpu_fallback_disabled: false,
            fallback_forbidden: false,
            fallback_observed: Some(observed),
            ..execution_evidence(OcrExecutionProviderKind::Cpu)
        };
        let on_cpu_after_fallback = OcrProviderExecutionEvidence {
            requested_provider: OcrExecutionProviderKind::Directml,
            resolved_provider: OcrExecutionProviderKind::Cpu,
            cpu_ep_registered: true,
            cpu_fallback_disabled: false,
            fallback_forbidden: false,
            fallback_observed: Some(true),
            ..execution_evidence(OcrExecutionProviderKind::Cpu)
        };

        for (label, execution) in [
            ("on DirectML with a CPU node", on_directml(true)),
            ("on DirectML without a CPU node", on_directml(false)),
            (
                "on the CPU after a whole-model fallback",
                on_cpu_after_fallback.clone(),
            ),
        ] {
            let evaluation = observation_evaluator(execution.clone())
                .evaluate_ocr_observation(&scene, "ocr/page")
                .expect(label);
            assert_eq!(evaluation.text, "hello", "{label}");
            assert_eq!(evaluation.execution, execution, "{label}");
        }

        let mut invalid = Vec::new();
        let mut unobserved = on_directml(true);
        unobserved.fallback_observed = None;
        invalid.push(("DirectML without an observation", unobserved));
        let mut forbidden = on_directml(true);
        forbidden.fallback_forbidden = true;
        invalid.push(("DirectML with fallback forbidden", forbidden));
        let mut cpu_registered = on_directml(true);
        cpu_registered.cpu_ep_registered = true;
        invalid.push(("DirectML with the CPU EP registered", cpu_registered));
        let mut disabled = on_directml(true);
        disabled.cpu_fallback_disabled = true;
        invalid.push(("DirectML with CPU fallback disabled", disabled));
        let mut on_cuda = on_directml(true);
        on_cuda.resolved_provider = OcrExecutionProviderKind::Cuda;
        invalid.push(("DirectML resolved on CUDA", on_cuda));
        let mut incomplete = on_directml(true);
        incomplete.complete = false;
        invalid.push(("incomplete DirectML evidence", incomplete));

        let mut not_observed = on_cpu_after_fallback.clone();
        not_observed.fallback_observed = Some(false);
        invalid.push(("whole-model fallback not observed", not_observed));
        let mut unobserved = on_cpu_after_fallback.clone();
        unobserved.fallback_observed = None;
        invalid.push(("whole-model fallback without an observation", unobserved));
        let mut forbidden = on_cpu_after_fallback.clone();
        forbidden.fallback_forbidden = true;
        invalid.push(("whole-model fallback forbidden", forbidden));
        let mut cpu_missing = on_cpu_after_fallback.clone();
        cpu_missing.cpu_ep_registered = false;
        invalid.push(("whole-model fallback without the CPU EP", cpu_missing));
        let mut disabled = on_cpu_after_fallback.clone();
        disabled.cpu_fallback_disabled = true;
        invalid.push(("whole-model fallback with CPU fallback disabled", disabled));

        let mut cpu_requested = on_cpu_after_fallback;
        cpu_requested.requested_provider = OcrExecutionProviderKind::Cpu;
        invalid.push(("a CPU request with DirectML's fallback", cpu_requested));
        let mut cpu_on_directml = on_directml(true);
        cpu_on_directml.requested_provider = OcrExecutionProviderKind::Cpu;
        invalid.push(("a CPU request resolved on DirectML", cpu_on_directml));
        let mut cuda_on_directml = on_directml(true);
        cuda_on_directml.requested_provider = OcrExecutionProviderKind::Cuda;
        invalid.push(("a CUDA request resolved on DirectML", cuda_on_directml));
        let mut directml_strict = execution_evidence(OcrExecutionProviderKind::Cpu);
        directml_strict.requested_provider = OcrExecutionProviderKind::Directml;
        invalid.push((
            "DirectML on the CPU with CPU's strict flags",
            directml_strict,
        ));

        for (label, execution) in invalid {
            let error = observation_evaluator(execution)
                .evaluate_ocr_observation(&scene, "ocr/page")
                .expect_err(label);
            assert_eq!(
                error.code(),
                RecognitionPackErrorCode::VisionProviderInvalidResponse,
                "{label}"
            );
            assert!(
                error
                    .message()
                    .contains("execution evidence does not match target"),
                "{label}: {}",
                error.message()
            );
        }
    }

    #[test]
    fn mixed_vision_pack_constructs_and_non_vision_targets_evaluate_without_provider() {
        let fixture = TemplateFixture::new();
        let evaluator =
            RecognitionEvaluator::new(fixture.dir.path.clone(), fixture.mixed_vision_pack())
                .expect("mixed evaluator does not require an unselected vision provider");
        let scene = fixture.scene_with_template();

        assert!(
            evaluator
                .evaluate_target(&scene, "template")
                .expect("template evaluation")
                .passed
        );
        assert!(
            evaluator
                .evaluate_target(&scene, "color")
                .expect("color evaluation")
                .passed
        );

        for target_id in ["ocr/page", "nn/page"] {
            let error = evaluator
                .evaluate_target(&scene, target_id)
                .expect_err("selected vision target requires a provider");
            assert_eq!(
                error.code(),
                RecognitionPackErrorCode::VisionProviderMissing
            );
            assert!(error.message().contains(target_id), "{}", error.message());
        }
    }

    #[test]
    fn vision_model_requirements_are_selected_target_scoped() {
        let fixture = TemplateFixture::new();
        let provider = Arc::new(TrackingVisionProvider::new(false));
        let evaluator = RecognitionEvaluator::with_vision_provider(
            fixture.mixed_vision_pack(),
            Arc::new(FsAssetResolver::new(fixture.dir.path.clone())),
            provider.clone(),
        )
        .expect("mixed evaluator");
        let scene = fixture.scene_with_template();

        assert_eq!(provider.counts(), (0, 0, 0, 0));
        evaluator
            .evaluate_target(&scene, "template")
            .expect("template evaluation");
        evaluator
            .evaluate_target(&scene, "color")
            .expect("color evaluation");
        assert_eq!(provider.counts(), (0, 0, 0, 0));

        evaluator
            .evaluate_target(&scene, "ocr/page")
            .expect("ocr evaluation");
        assert_eq!(provider.counts(), (1, 0, 1, 0));

        evaluator
            .evaluate_target(&scene, "nn/page")
            .expect("nn evaluation");
        assert_eq!(provider.counts(), (1, 1, 1, 1));
    }

    #[test]
    fn vision_model_mismatch_prevents_inference() {
        let fixture = TemplateFixture::new();
        let provider = Arc::new(TrackingVisionProvider::new(true));
        let evaluator = RecognitionEvaluator::with_vision_provider(
            fixture.mixed_vision_pack(),
            Arc::new(FsAssetResolver::new(fixture.dir.path.clone())),
            provider.clone(),
        )
        .expect("mixed evaluator");
        let scene = fixture.scene_with_template();

        let ocr_error = evaluator
            .evaluate_ocr_observation(&scene, "ocr/page")
            .expect_err("OCR model mismatch is fail-closed");
        assert_eq!(
            ocr_error.code(),
            RecognitionPackErrorCode::VisionProviderFailure
        );
        assert!(ocr_error.message().contains("ocr admission"));
        assert_eq!(provider.counts(), (1, 0, 0, 0));

        let nn_error = evaluator
            .evaluate_target(&scene, "nn/page")
            .expect_err("NN model mismatch is fail-closed");
        assert_eq!(
            nn_error.code(),
            RecognitionPackErrorCode::VisionProviderFailure
        );
        assert!(nn_error.message().contains("nn admission"));
        assert_eq!(provider.counts(), (1, 1, 0, 0));
    }

    #[test]
    fn ocr_invalid_confidence_and_out_of_roi_blocks_fail_closed() {
        for result in [
            OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: "hello".to_string(),
                blocks: Vec::new(),
                confidence: Some(f32::NAN),
                detection: None,
            },
            OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: "hello".to_string(),
                blocks: vec![OcrProviderTextBlock {
                    text: "hello".to_string(),
                    rect: rect(1, 0, 2, 1),
                    confidence: Some(1.0),
                }],
                confidence: Some(1.0),
                detection: None,
            },
        ] {
            let evaluator = vision_evaluator(
                ocr_pack_json("exact", "hello", 0.0),
                Arc::new(TestVisionProvider {
                    execution: None,
                    ocr: Ok(result),
                    nn: Err(VisionProviderError::new(
                        VisionProviderErrorCode::Unavailable,
                        "unused",
                    )),
                }),
            );
            let scene = Scene::from_rgb8(2, 1, &[0; 6]).expect("scene");
            let err = evaluator
                .evaluate_target(&scene, "ocr/page")
                .expect_err("invalid provider output rejected");
            assert_eq!(
                err.code(),
                RecognitionPackErrorCode::VisionProviderInvalidResponse
            );
        }
        let fixture = TemplateFixture::new();
        fixture
            .dir
            .write(
                "templates/relative.png",
                &encode_png(&blank_image(1, 1, [255, 0, 0])),
            )
            .unwrap();
        let relative_pack = |offset: i32| {
            let mut value: Value =
                serde_json::from_str(&ocr_pack_json("exact", "hello", 0.0)).unwrap();
            value["targets"][0]["region"] = serde_json::json!({"mode":"template_relative","anchor_target_id":"item/icon","offset":{"x":offset,"y":0},"width":1,"height":1});
            value["targets"].as_array_mut().unwrap().push(serde_json::json!({"type":"template","id":"item/icon","template_path":"templates/relative.png","region":"full_frame","threshold":0.99}));
            load_pack_from_json_str(&value.to_string()).unwrap()
        };
        let provider = Arc::new(TestVisionProvider {
            execution: Some(execution_evidence(OcrExecutionProviderKind::Cpu)),
            ocr: Ok(OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: "hello".into(),
                blocks: vec![],
                confidence: Some(1.0),
                detection: None,
            }),
            nn: Err(VisionProviderError::new(
                VisionProviderErrorCode::Unavailable,
                "unused",
            )),
        });
        for (pixels, x, offset) in [
            (vec![255, 0, 0, 0, 0, 0], 0, 0),
            (vec![0, 0, 0, 255, 0, 0], 1, 0),
            (vec![0, 0, 0, 255, 0, 0], 1, -1),
        ] {
            let evaluator = RecognitionEvaluator::with_vision_provider(
                relative_pack(offset),
                Arc::new(FsAssetResolver::new(fixture.dir.path.clone())),
                provider.clone(),
            )
            .unwrap();
            let scene = Scene::from_rgb8(2, 1, &pixels).unwrap();
            let context = evaluator.scene_context(&scene);
            let anchor = context.evaluate_target("item/icon").unwrap();
            assert_eq!(anchor.template.unwrap().x, x);
            let observed = context.evaluate_ocr_observation("ocr/page").unwrap();
            assert_eq!(observed.region.roi.unwrap().x, x + offset);
            assert_eq!(observed.region.anchor_match.as_ref().unwrap().rect.x, x);
            assert_eq!(
                observed.region.anchor_match.as_ref().unwrap().threshold,
                0.99
            );
            assert_eq!(context.templates.borrow().len(), 1);
            let evaluated = context.evaluate_target("ocr/page").unwrap();
            assert_eq!(*evaluated.ocr.unwrap().region, observed.region);
        }
        for (pixels, offset, reason) in [
            (vec![0; 6], 0, OcrRegionUnresolvedReason::AnchorNotMatched),
            (
                vec![0, 0, 0, 255, 0, 0],
                1,
                OcrRegionUnresolvedReason::OutOfFrame,
            ),
            (
                vec![0, 0, 0, 255, 0, 0],
                i32::MAX,
                OcrRegionUnresolvedReason::CoordinateOverflow,
            ),
            (
                vec![255, 0, 0, 0, 0, 0],
                -1,
                OcrRegionUnresolvedReason::OutOfFrame,
            ),
        ] {
            // No provider is installed: an unresolved ROI must finish before provider admission.
            let evaluator =
                RecognitionEvaluator::new(fixture.dir.path.clone(), relative_pack(offset)).unwrap();
            let scene = Scene::from_rgb8(2, 1, &pixels).unwrap();
            let error = evaluator
                .evaluate_ocr_observation(&scene, "ocr/page")
                .unwrap_err();
            assert_eq!(error.code(), RecognitionPackErrorCode::RegionUnresolved);
            assert_eq!(error.region().unwrap().unresolved, Some(reason));
            // Workflow #390 R-10: a target evaluation whose anchor did not pass did not pass;
            // an out-of-frame or overflowing region stays an error.
            match evaluator.evaluate_target(&scene, "ocr/page") {
                Ok(evaluation) if reason == OcrRegionUnresolvedReason::AnchorNotMatched => {
                    assert!(!evaluation.passed);
                    assert!(evaluation.failure.as_ref().is_some_and(|failure| {
                        failure.is(RecognitionPackCode::OcrRegionUnresolved)
                    }));
                    assert_eq!(*evaluation.ocr.unwrap().region, *error.region().unwrap());
                }
                Err(error) if reason != OcrRegionUnresolvedReason::AnchorNotMatched => {
                    assert_eq!(error.code(), RecognitionPackErrorCode::RegionUnresolved);
                    assert_eq!(error.region().unwrap().unresolved, Some(reason));
                }
                other => panic!("{reason:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn nn_label_selection_ignores_unknown_labels_and_sorts_deterministically() {
        let provider = Arc::new(TestVisionProvider {
            execution: None,
            ocr: Err(VisionProviderError::new(
                VisionProviderErrorCode::Unavailable,
                "unused",
            )),
            nn: Ok(NnProviderResult {
                labels: vec![
                    NnProviderLabel {
                        label: "home".to_string(),
                        score: 0.80,
                    },
                    NnProviderLabel {
                        label: "provider.private".to_string(),
                        score: 0.99,
                    },
                    NnProviderLabel {
                        label: "settings".to_string(),
                        score: 0.70,
                    },
                ],
            }),
        });
        let evaluator = vision_evaluator(nn_pack_json(), provider);
        let scene = Scene::from_rgb8(2, 1, &[0; 6]).expect("scene");

        let evaluation = evaluator.evaluate_target(&scene, "nn/page").expect("nn");

        assert!(evaluation.passed);
        let nn = evaluation.nn.expect("nn evidence");
        assert_eq!(nn.selected_label.as_deref(), Some("home"));
        assert_eq!(nn.selected_score, Some(0.80));
        assert_eq!(nn.labels[0].label, "provider.private");
        assert!(!nn.labels[0].candidate);
    }

    #[test]
    fn template_target_hit_passes() {
        let fixture = TemplateFixture::new();
        let evaluator = fixture.template_evaluator(0.90);
        let scene = fixture.scene_with_template();

        let evaluation = evaluator
            .evaluate_target(&scene, "template")
            .expect("evaluation");

        assert!(evaluation.passed);
        assert_eq!(evaluation.kind, TargetKind::Template);
        let template = evaluation.template.expect("template result");
        assert!(template.score >= 0.99, "score was {}", template.score);
    }

    #[test]
    fn template_target_below_threshold_fails() {
        let fixture = TemplateFixture::new();
        let evaluator = fixture.template_evaluator(0.99);
        let scene = fixture.blank_scene();

        let evaluation = evaluator
            .evaluate_target(&scene, "template")
            .expect("evaluation");

        assert!(!evaluation.passed);
        let template = evaluation.template.expect("template result");
        assert!(template.score < template.threshold);
    }

    #[test]
    fn ccoeff_match_metric_evaluates_template_targets() {
        let fixture = TemplateFixture::new();
        let evaluator = fixture.template_evaluator_with_defaults(
            RecognitionDefaults {
                match_metric: RecognitionMatchMetric::CcoeffNormed,
                ..RecognitionDefaults::default()
            },
            None,
        );
        let scene = fixture.scene_with_template();

        let evaluation = evaluator
            .evaluate_target(&scene, "template")
            .expect("evaluation");

        assert!(evaluation.passed);
        assert_eq!(
            evaluator.default_match_metric(),
            MatchMetric::CorrelationCoefficientNormalized
        );
        let template = evaluation.template.expect("template result");
        assert!(
            template.raw_score >= 0.99,
            "score was {}",
            template.raw_score
        );
    }

    #[test]
    fn full_frame_region_evaluates_template_targets() {
        let fixture = TemplateFixture::new();
        let evaluator =
            fixture.template_evaluator_with_region(PackRegion::Keyword("full_frame".to_string()));
        let scene = fixture.scene_with_template();

        let evaluation = evaluator
            .evaluate_target(&scene, "template")
            .expect("evaluation");

        assert!(evaluation.passed);
    }

    #[test]
    fn target_threshold_overrides_default_threshold() {
        let fixture = TemplateFixture::new();
        let evaluator = fixture.template_evaluator_with_defaults(
            RecognitionDefaults {
                template_threshold: 1.0,
                ..RecognitionDefaults::default()
            },
            Some(0.90),
        );
        let scene = fixture.scene_with_template();

        let evaluation = evaluator
            .evaluate_target(&scene, "template")
            .expect("evaluation");

        let template = evaluation.template.expect("template result");
        assert_eq!(template.threshold, 0.90);
        assert!(evaluation.passed);
    }

    #[test]
    fn template_evaluation_returns_raw_and_normalized_scores() {
        let fixture = TemplateFixture::new();
        let evaluator = fixture.template_evaluator(0.90);
        let scene = fixture.scene_with_template();

        let evaluation = evaluator
            .evaluate_target(&scene, "template")
            .expect("evaluation");
        let template = evaluation.template.expect("template result");

        assert!(template.raw_score >= 0.99);
        assert!((0.0..=1.0).contains(&template.score));
        assert_eq!((template.width, template.height), (8, 6));
    }

    #[test]
    fn template_region_evaluation_returns_ordered_rows_and_selected_winner() {
        let fixture = TemplateFixture::new();
        let evaluator = fixture.template_evaluator_with_defaults(
            RecognitionDefaults {
                template_threshold: 0.90,
                match_metric: RecognitionMatchMetric::CcoeffNormed,
                ..RecognitionDefaults::default()
            },
            None,
        );
        let scene = fixture.scene_with_template();
        let regions = [rect(0, 0, 16, 16), rect(12, 10, 28, 24)];

        let batch = evaluator
            .evaluate_template_regions(&scene, "template", &regions)
            .expect("region evaluation");

        assert_eq!(batch.target_id, "template");
        assert_eq!(batch.rows.len(), 2);
        let first = &batch.rows[0];
        assert_eq!(first.index, 0);
        assert_eq!(first.requested_region, regions[0]);
        assert_eq!(first.metric, RecognitionMatchMetric::CcoeffNormed);
        assert!(first.raw_score.is_finite());
        assert!((0.0..=1.0).contains(&first.normalized_score));
        assert_eq!(first.threshold, 0.90);
        assert!(!first.passed);
        assert!(!first.selected);

        let winner = &batch.rows[1];
        assert_eq!(winner.index, 1);
        assert_eq!(winner.requested_region, regions[1]);
        assert_eq!(winner.metric, RecognitionMatchMetric::CcoeffNormed);
        assert_eq!(winner.matched_rect, rect(20, 15, 8, 6));
        assert!(winner.raw_score >= 0.99);
        assert!(winner.normalized_score >= 0.99);
        assert_eq!(winner.threshold, 0.90);
        assert!(winner.passed);
        assert!(winner.selected);

        let stored = serde_json::to_value(&batch).expect("serialized region evaluation");
        assert_eq!(stored["target_id"], "template");
        assert_eq!(stored["rows"][1]["index"], 1);
        assert_eq!(stored["rows"][1]["metric"], "ccoeff_normed");
        assert_eq!(stored["rows"][1]["requested_region"]["x"], 12);
        assert_eq!(stored["rows"][1]["matched_rect"]["x"], 20);
        assert_eq!(stored["rows"][1]["selected"], true);
    }

    #[test]
    fn template_region_evaluation_uses_lowest_index_tie_and_selects_none_when_all_fail() {
        let fixture = TemplateFixture::new();
        let evaluator = fixture.template_evaluator(0.90);
        let scene = fixture.scene_with_template();
        let tied_regions = [rect(12, 10, 28, 24), rect(18, 13, 16, 12)];

        let tied = evaluator
            .evaluate_template_regions(&scene, "template", &tied_regions)
            .expect("tied region evaluation");

        assert!(tied.rows.iter().all(|row| row.passed));
        assert_eq!(tied.rows[0].normalized_score, tied.rows[1].normalized_score);
        assert!(tied.rows[0].selected);
        assert!(!tied.rows[1].selected);

        let none_evaluator = fixture.template_evaluator(1.0);
        let failed = none_evaluator
            .evaluate_template_regions(
                &fixture.blank_scene(),
                "template",
                &[rect(0, 0, 16, 16), rect(16, 0, 16, 16)],
            )
            .expect("below-threshold region evaluation");
        assert!(failed.rows.iter().all(|row| !row.passed));
        assert!(failed.rows.iter().all(|row| !row.selected));
    }

    #[test]
    fn template_region_evaluation_rejects_invalid_batch_without_partial_result() {
        let fixture = TemplateFixture::new();
        let evaluator = fixture.template_evaluator(0.90);
        let scene = fixture.scene_with_template();

        assert_fatal_contains(
            evaluator
                .evaluate_template_regions(&scene, "template", &[])
                .expect_err("empty batch rejected"),
            "1..=64",
        );
        assert_fatal_contains(
            evaluator
                .evaluate_template_regions(&scene, "template", &vec![rect(0, 0, 8, 6); 65])
                .expect_err("oversized batch rejected"),
            "1..=64",
        );
        assert_fatal_contains(
            evaluator
                .evaluate_template_regions(
                    &scene,
                    "template",
                    &[rect(12, 10, 28, 24), rect(12, 10, 28, 24)],
                )
                .expect_err("duplicate region rejected"),
            "duplicates region[0]",
        );
        assert_fatal_contains(
            evaluator
                .evaluate_template_regions(
                    &scene,
                    "template",
                    &[rect(12, 10, 28, 24), rect(60, 40, 8, 8)],
                )
                .expect_err("out-of-bounds region rejected"),
            "region[1] must be nonempty and within scene bounds",
        );

        let non_template = RecognitionEvaluator::new(fixture.dir.path.clone(), click_pack())
            .expect("non-template evaluator");
        assert_fatal_contains(
            non_template
                .evaluate_template_regions(&red_scene(), "tap", &[rect(0, 0, 8, 8)])
                .expect_err("non-template target rejected"),
            "is not a template target",
        );
    }

    #[test]
    fn color_target_red_expected_red_passes() {
        let dir = TestDir::new();
        let evaluator = RecognitionEvaluator::new(dir.path.clone(), color_pack([255, 0, 0]))
            .expect("evaluator");
        let scene = red_scene();

        let evaluation = evaluator.evaluate_target(&scene, "color").expect("color");

        assert!(evaluation.passed);
        assert_eq!(evaluation.kind, TargetKind::Color);
        assert_eq!(evaluation.color.expect("color result").mean, [255, 0, 0]);
    }

    #[test]
    fn color_target_red_expected_blue_fails() {
        let dir = TestDir::new();
        let evaluator = RecognitionEvaluator::new(dir.path.clone(), color_pack([0, 0, 255]))
            .expect("evaluator");
        let scene = red_scene();

        let evaluation = evaluator.evaluate_target(&scene, "color").expect("color");

        assert!(!evaluation.passed);
        assert!(evaluation.color.expect("color result").distance > 300.0);
    }

    #[test]
    fn click_only_target_loads() {
        let dir = TestDir::new();
        let evaluator =
            RecognitionEvaluator::new(dir.path.clone(), click_pack()).expect("evaluator");

        assert_eq!(
            evaluator.get_click_target("tap").expect("click"),
            PackRect {
                x: 10,
                y: 20,
                width: 30,
                height: 40
            }
        );
    }

    #[test]
    fn click_only_target_cannot_be_evaluated() {
        let dir = TestDir::new();
        let evaluator =
            RecognitionEvaluator::new(dir.path.clone(), click_pack()).expect("evaluator");
        let err = evaluator
            .evaluate_target(&red_scene(), "tap")
            .expect_err("click-only evaluation rejected");

        assert_fatal_contains(err, "click-only target");
    }

    #[test]
    fn missing_template_file_is_fatal_in_new() {
        let dir = TestDir::new();
        let pack =
            load_pack_from_json_str(&template_pack_json("templates/missing.png")).expect("pack");
        let err = RecognitionEvaluator::new(dir.path.clone(), pack).expect_err("missing template");

        assert_fatal_contains(err, "does not exist");
    }

    #[test]
    fn broken_template_png_is_fatal_in_evaluate() {
        let dir = TestDir::new();
        dir.write("templates/broken.png", b"not png")
            .expect("write broken");
        let pack =
            load_pack_from_json_str(&template_pack_json("templates/broken.png")).expect("pack");
        let evaluator = RecognitionEvaluator::new(dir.path.clone(), pack).expect("evaluator");

        let err = evaluator
            .evaluate_target(&red_scene(), "template")
            .expect_err("broken PNG");

        assert_fatal_contains(err, "recognition primitive failed");
    }

    #[test]
    fn empty_id_is_fatal() {
        let dir = TestDir::new();
        let pack = click_pack_with_id("");
        let err = RecognitionEvaluator::new(dir.path.clone(), pack).expect_err("empty id");

        assert_fatal_contains(err, "id is empty");
    }

    #[test]
    fn duplicate_id_is_fatal() {
        let dir = TestDir::new();
        let pack = RecognitionPack {
            targets: vec![click_target("same"), click_target("same")],
            ..base_pack()
        };
        let err = RecognitionEvaluator::new(dir.path.clone(), pack).expect_err("duplicate id");

        assert_fatal_contains(err, "duplicated");
    }

    #[test]
    fn empty_template_path_is_fatal() {
        let dir = TestDir::new();
        let pack = load_pack_from_json_str(&template_pack_json("")).expect("pack");
        let err = RecognitionEvaluator::new(dir.path.clone(), pack).expect_err("empty path");

        assert_fatal_contains(err, "template_path is empty");
    }

    #[test]
    fn absolute_template_path_is_fatal() {
        let dir = TestDir::new();
        let pack =
            load_pack_from_json_str(&template_pack_json("C:/tmp/template.png")).expect("pack");
        let err = RecognitionEvaluator::new(dir.path.clone(), pack).expect_err("absolute path");

        assert_fatal_contains(err, "contains ':'");
    }

    #[test]
    fn unsafe_template_path_segments_are_fatal() {
        for path in [
            "templates/../button.png",
            "templates/./button.png",
            "templates\\button.png",
            "templates:button.png",
        ] {
            let dir = TestDir::new();
            let pack = load_pack_from_json_str(&template_pack_json(path)).expect("pack");
            let err = RecognitionEvaluator::new(dir.path.clone(), pack).expect_err("unsafe path");
            assert_eq!(err.severity(), RecognitionPackErrorSeverity::Fatal);
        }
    }

    #[test]
    fn template_threshold_out_of_range_is_fatal() {
        for threshold in [-0.1, 1.1] {
            let dir = TestDir::new();
            let pack = RecognitionPack {
                defaults: RecognitionDefaults {
                    template_threshold: threshold,
                    ..RecognitionDefaults::default()
                },
                ..click_pack()
            };
            let err = RecognitionEvaluator::new(dir.path.clone(), pack).expect_err("threshold");
            assert_fatal_contains(err, "template_threshold");
        }
    }

    #[test]
    fn color_max_distance_negative_is_fatal() {
        let dir = TestDir::new();
        let pack = RecognitionPack {
            defaults: RecognitionDefaults {
                color_max_distance: -0.1,
                ..RecognitionDefaults::default()
            },
            ..click_pack()
        };
        let err = RecognitionEvaluator::new(dir.path.clone(), pack).expect_err("distance");

        assert_fatal_contains(err, "color_max_distance");
    }

    #[test]
    fn nan_and_infinite_thresholds_are_fatal() {
        let invalid_defaults = [
            RecognitionDefaults {
                template_threshold: f32::NAN,
                ..RecognitionDefaults::default()
            },
            RecognitionDefaults {
                template_threshold: f32::INFINITY,
                ..RecognitionDefaults::default()
            },
            RecognitionDefaults {
                color_max_distance: f32::NAN,
                ..RecognitionDefaults::default()
            },
            RecognitionDefaults {
                color_max_distance: f32::INFINITY,
                ..RecognitionDefaults::default()
            },
        ];

        for defaults in invalid_defaults {
            let dir = TestDir::new();
            let pack = RecognitionPack {
                defaults,
                ..click_pack()
            };
            let err = RecognitionEvaluator::new(dir.path.clone(), pack).expect_err("invalid");
            assert_eq!(err.severity(), RecognitionPackErrorSeverity::Fatal);
        }
    }

    #[test]
    fn template_with_passing_color_check_passes() {
        let fixture = TemplateFixture::new();
        let evaluator = fixture.template_with_color_evaluator([30, 31, 32]);
        let scene = fixture.scene_with_template();

        let evaluation = evaluator
            .evaluate_target(&scene, "template")
            .expect("evaluation");

        assert!(evaluation.passed);
        assert!(evaluation.color.is_some());
    }

    #[test]
    fn template_with_failing_color_check_fails() {
        let fixture = TemplateFixture::new();
        let evaluator = fixture.template_with_color_evaluator([255, 0, 0]);
        let scene = fixture.scene_with_template();

        let evaluation = evaluator
            .evaluate_target(&scene, "template")
            .expect("evaluation");

        assert!(!evaluation.passed);
        assert!(evaluation.template.expect("template").score >= 0.99);
        assert!(evaluation.color.expect("color").distance > 20.0);
    }

    #[test]
    fn relative_color_rejects_a_high_scoring_gray_status_row() {
        // Workflow #279 B19 first red: the status color belongs to the matched row.
        let fixture = TemplateFixture::new();
        let evaluator =
            fixture.template_with_relative_color_evaluator(0.90, OcrRegionOffset { x: 8, y: 0 });
        let evaluation = evaluator
            .evaluate_target(&fixture.scene_with_template(), "template")
            .expect("evaluation");
        assert!(!evaluation.passed);
        let template = evaluation.template.expect("template evidence");
        assert_eq!((template.x, template.y), (20, 15));
        assert!(template.score >= 0.99);
        let color = evaluation.color.expect("sampled status color");
        assert_eq!(color.region, Some(rect(28, 15, 2, 2)));
        assert_eq!(color.mean, [30, 31, 32]);
        assert!(color.distance > color.max_distance);
    }

    #[test]
    fn relative_color_selects_the_valid_candidate_and_tracks_its_movement() {
        let fixture = TemplateFixture::new();
        let evaluator =
            fixture.template_with_relative_color_evaluator(0.90, OcrRegionOffset { x: 8, y: 0 });
        for (x, y) in [(12_u32, 28_u32), (34, 30)] {
            let mut frame = blank_image(64, 48, [30, 31, 32]);
            paste(&mut frame, &fixture.template, 12, 8);
            paste(&mut frame, &fixture.template, x, y);
            frame.set(x, y, [80, 85, 90]);
            paste(&mut frame, &blank_image(2, 2, [255, 0, 0]), x + 8, y);
            let scene = Scene::from_png(&encode_png(&frame)).expect("scene");
            let grayscale = scene
                .match_template_with_metric(
                    &encode_png(&fixture.template),
                    None,
                    MatchMetric::CrossCorrelationNormalized,
                )
                .expect("grayscale match");
            assert_eq!((grayscale.x, grayscale.y), (12, 8));
            let evaluation = evaluator
                .evaluate_target(&scene, "template")
                .expect("joint match");
            assert!(evaluation.passed);
            let matched = evaluation.template.expect("template");
            assert_eq!((matched.x, matched.y), (x as i32, y as i32));
            assert!(matched.score < grayscale.score);
            let color = evaluation.color.expect("color");
            assert_eq!(color.region, Some(rect(x as i32 + 8, y as i32, 2, 2)));
            assert_eq!(color.mean, [255, 0, 0]);
            assert_eq!(color.distance, 0.0);
            let stored = serde_json::to_value(&evaluation).expect("evaluation evidence");
            assert_eq!(stored["color"]["region"]["x"], x + 8);
            assert_eq!(stored["template"]["y"], y);
            let batch = evaluator
                .evaluate_template_regions(
                    &scene,
                    "template",
                    &[rect(8, 4, 20, 14), rect(x as i32 - 4, y as i32 - 4, 20, 14)],
                )
                .expect("same joint rule in region batch");
            assert!(!batch.rows[0].passed);
            assert!(!batch.rows[0].selected);
            assert!(batch.rows[1].passed && batch.rows[1].selected);
            assert_eq!(batch.rows[1].matched_rect, rect(x as i32, y as i32, 8, 6));
            assert_eq!(batch.rows[1].color, Some(color));
        }
    }

    #[test]
    fn relative_color_does_not_match_without_the_template() {
        let fixture = TemplateFixture::new();
        let evaluator =
            fixture.template_with_relative_color_evaluator(1.0, OcrRegionOffset { x: 8, y: 0 });
        let scene = Scene::from_png(&encode_png(&blank_image(64, 48, [255, 0, 0]))).expect("scene");
        let evaluation = evaluator
            .evaluate_target(&scene, "template")
            .expect("evaluation");
        assert!(!evaluation.passed);
        assert!(evaluation.template.expect("best template evidence").score < 1.0);
    }

    #[test]
    fn relative_color_declaration_and_resolved_region_fail_closed() {
        let fixture = TemplateFixture::new();
        let mut value: Value = serde_json::from_str(&template_pack_json("templates/button.png"))
            .expect("fixture JSON");
        value["schema_version"] = serde_json::json!("0.6");
        let valid = serde_json::json!({"region":{"mode":"template_relative","anchor_target_id":"template","offset":{"x":8,"y":0},"width":2,"height":2},"expected":[255,0,0]});
        for (pointer, bad) in [
            ("/region/mode", serde_json::json!("unknown")),
            (
                "/region/anchor_target_id",
                serde_json::json!("another-template"),
            ),
            ("/region/offset/x", serde_json::json!(2147483648_u64)),
            ("/region/width", serde_json::json!(0)),
            ("/region/height", serde_json::json!(100)),
        ] {
            let mut check = valid.clone();
            *check.pointer_mut(pointer).expect("declared field") = bad;
            value["targets"][0]["color_check"] = check;
            let result = load_pack_from_json_str(&value.to_string())
                .and_then(|pack| RecognitionEvaluator::new(fixture.dir.path.clone(), pack));
            assert!(result.is_err(), "accepted invalid {pointer}");
        }
        value["targets"][0]["color_check"] = valid.clone();
        value["targets"][0]["color_check"]["region"]["offset"]["extra"] = serde_json::json!(1);
        assert!(load_pack_from_json_str(&value.to_string()).is_err());
        value["targets"][0] = serde_json::json!({"type":"color","id":"color","region":{"x":0,"y":0,"width":2,"height":2},"expected":[255,0,0],"color_check":valid});
        assert!(load_pack_from_json_str(&value.to_string()).is_err());

        for offset in [
            OcrRegionOffset { x: i32::MAX, y: 0 },
            OcrRegionOffset { x: -24, y: 0 },
        ] {
            let evaluator = fixture.template_with_relative_color_evaluator(0.90, offset);
            let evaluation = evaluator
                .evaluate_target(&fixture.scene_with_template(), "template")
                .expect("unmatched region");
            assert!(!evaluation.passed);
            assert!(evaluation.color.is_none());
            assert!(evaluation.message.contains("region unresolved"));
        }
    }

    #[test]
    fn coordinate_space_mismatch_is_fatal() {
        let dir = TestDir::new();
        let pack = RecognitionPack {
            coordinate_space: Some(PackCoordinateSpace {
                width: 11,
                height: 22,
            }),
            targets: vec![click_target("tap")],
            ..base_pack()
        };
        let evaluator = RecognitionEvaluator::new(dir.path.clone(), pack).expect("evaluator");
        let err = evaluator
            .evaluate_target(&red_scene(), "tap")
            .expect_err("coordinate mismatch");

        assert_fatal_contains(err, "coordinate_space");
    }

    #[test]
    fn missing_coordinate_space_is_fatal_in_new() {
        let dir = TestDir::new();
        let pack = RecognitionPack {
            coordinate_space: None,
            targets: vec![click_target("tap")],
            ..base_pack()
        };
        let err = RecognitionEvaluator::new(dir.path.clone(), pack)
            .expect_err("missing coordinate_space");

        assert_fatal_contains(err, "coordinate_space is required");
    }

    #[test]
    fn get_click_target_handles_all_target_kinds() {
        let fixture = TemplateFixture::new();
        let pack = RecognitionPack {
            targets: vec![
                RecognitionTarget::ClickOnly(ClickOnlyTarget {
                    id: "tap".to_string(),
                    click: rect(1, 2, 3, 4),
                }),
                RecognitionTarget::Template(TemplateTarget {
                    id: "template".to_string(),
                    template_path: "templates/button.png".to_string(),
                    region: PackRegion::Rect(rect(12, 10, 28, 24)),
                    threshold: None,
                    method: RecognitionMethod::Ncc,
                    mask: None,
                    rect_move: None,
                    color_check: None,
                    click: Some(rect(5, 6, 7, 8)),
                    unique: None,
                    scales: None,
                    luma_floor: None,
                    display_anchor: None,
                }),
                RecognitionTarget::Color(ColorTarget {
                    id: "color".to_string(),
                    region: rect(0, 0, 10, 10),
                    expected: [255, 0, 0],
                    click: Some(rect(9, 10, 11, 12)),
                    max_distance: None,
                    alternatives: None,
                    display_anchor: None,
                    click_display_anchor: None,
                }),
                RecognitionTarget::Color(ColorTarget {
                    id: "no-click".to_string(),
                    region: rect(0, 0, 10, 10),
                    expected: [255, 0, 0],
                    click: None,
                    max_distance: None,
                    alternatives: None,
                    display_anchor: None,
                    click_display_anchor: None,
                }),
            ],
            ..base_pack()
        };
        let evaluator = RecognitionEvaluator::new(fixture.dir.path.clone(), pack).expect("eval");

        assert_eq!(
            evaluator.get_click_target("tap").expect("tap"),
            rect(1, 2, 3, 4)
        );
        assert_eq!(
            evaluator.get_click_target("template").expect("template"),
            rect(5, 6, 7, 8)
        );
        assert_eq!(
            evaluator.get_click_target("color").expect("color"),
            rect(9, 10, 11, 12)
        );
        assert_fatal_contains(
            evaluator
                .get_click_target("no-click")
                .expect_err("missing click"),
            "has no click",
        );
        assert_fatal_contains(
            evaluator
                .get_click_target("missing")
                .expect_err("missing id"),
            "not found",
        );
    }

    #[test]
    fn new_collects_multiple_errors() {
        let dir = TestDir::new();
        let pack = RecognitionPack {
            defaults: RecognitionDefaults {
                template_threshold: 1.5,
                color_max_distance: -1.0,
                ..RecognitionDefaults::default()
            },
            targets: vec![
                RecognitionTarget::Template(TemplateTarget {
                    id: "".to_string(),
                    template_path: "".to_string(),
                    region: PackRegion::Rect(rect(-1, 0, 0, 4)),
                    threshold: None,
                    method: RecognitionMethod::Ncc,
                    mask: None,
                    rect_move: None,
                    color_check: None,
                    click: None,
                    unique: None,
                    scales: None,
                    luma_floor: None,
                    display_anchor: None,
                }),
                RecognitionTarget::Color(ColorTarget {
                    id: "".to_string(),
                    region: rect(0, -1, 4, 0),
                    expected: [0, 0, 0],
                    click: None,
                    max_distance: None,
                    alternatives: None,
                    display_anchor: None,
                    click_display_anchor: None,
                }),
            ],
            ..base_pack()
        };
        let err = RecognitionEvaluator::new(dir.path.clone(), pack).expect_err("many errors");
        let message = err.message();

        assert!(message.contains("template_threshold"));
        assert!(message.contains("color_max_distance"));
        assert!(message.contains("target[0] id is empty"));
        assert!(message.contains("target[1] id is empty"));
        assert!(message.contains("template_path is empty"));
        assert!(message.contains("dimensions must be positive"));
    }

    fn template_pack_json(path: &str) -> String {
        format!(
            r#"{{
                "schema_version": "0.1",
                "coordinate_space": {{"width": 20, "height": 20}},
                "defaults": {{"template_threshold": 0.90, "color_max_distance": 20.0}},
                "targets": [
                    {{
                        "type": "template",
                        "id": "template",
                        "template_path": "{path}",
                        "region": {{"x": 12, "y": 10, "width": 28, "height": 24}}
                    }}
                ]
            }}"#
        )
    }

    fn base_pack() -> RecognitionPack {
        RecognitionPack {
            schema_version: "0.1".to_string(),
            game: None,
            server: None,
            locale: None,
            coordinate_space: Some(PackCoordinateSpace {
                width: 20,
                height: 20,
            }),
            defaults: RecognitionDefaults::default(),
            target_consensus: Default::default(),
            candidate_layouts: Vec::new(),
            targets: Vec::new(),
        }
    }

    fn click_pack() -> RecognitionPack {
        RecognitionPack {
            targets: vec![click_target("tap")],
            ..base_pack()
        }
    }

    fn click_pack_with_id(id: &str) -> RecognitionPack {
        RecognitionPack {
            targets: vec![click_target(id)],
            ..base_pack()
        }
    }

    fn click_target(id: &str) -> RecognitionTarget {
        RecognitionTarget::ClickOnly(ClickOnlyTarget {
            id: id.to_string(),
            click: rect(10, 20, 30, 40),
        })
    }

    fn color_pack(expected: [u8; 3]) -> RecognitionPack {
        RecognitionPack {
            targets: vec![RecognitionTarget::Color(ColorTarget {
                id: "color".to_string(),
                region: rect(0, 0, 20, 20),
                expected,
                click: None,
                max_distance: None,
                alternatives: None,
                display_anchor: None,
                click_display_anchor: None,
            })],
            ..base_pack()
        }
    }

    fn rect(x: i32, y: i32, width: i32, height: i32) -> PackRect {
        PackRect {
            x,
            y,
            width,
            height,
        }
    }

    struct TemplateFixture {
        dir: TestDir,
        template: RgbImage,
    }

    impl TemplateFixture {
        fn new() -> Self {
            let dir = TestDir::new();
            let template = template_image();
            dir.write("templates/button.png", &encode_png(&template))
                .expect("write template");
            Self { dir, template }
        }

        fn template_evaluator(&self, threshold: f32) -> RecognitionEvaluator {
            self.template_evaluator_with_defaults(
                RecognitionDefaults {
                    template_threshold: threshold,
                    ..RecognitionDefaults::default()
                },
                None,
            )
        }

        fn template_evaluator_with_defaults(
            &self,
            defaults: RecognitionDefaults,
            target_threshold: Option<f32>,
        ) -> RecognitionEvaluator {
            self.template_evaluator_with_options(
                defaults,
                PackRegion::Rect(rect(12, 10, 28, 24)),
                target_threshold,
            )
        }

        fn template_evaluator_with_region(&self, region: PackRegion) -> RecognitionEvaluator {
            self.template_evaluator_with_options(RecognitionDefaults::default(), region, None)
        }

        fn template_evaluator_with_options(
            &self,
            defaults: RecognitionDefaults,
            region: PackRegion,
            target_threshold: Option<f32>,
        ) -> RecognitionEvaluator {
            let pack = RecognitionPack {
                coordinate_space: Some(PackCoordinateSpace {
                    width: 64,
                    height: 48,
                }),
                defaults,
                targets: vec![RecognitionTarget::Template(TemplateTarget {
                    id: "template".to_string(),
                    template_path: "templates/button.png".to_string(),
                    region,
                    threshold: target_threshold,
                    method: RecognitionMethod::Ncc,
                    mask: None,
                    rect_move: None,
                    color_check: None,
                    click: None,
                    unique: None,
                    scales: None,
                    luma_floor: None,
                    display_anchor: None,
                })],
                ..base_pack()
            };
            RecognitionEvaluator::new(self.dir.path.clone(), pack).expect("evaluator")
        }

        fn template_with_color_evaluator(&self, expected: [u8; 3]) -> RecognitionEvaluator {
            let pack = RecognitionPack {
                coordinate_space: Some(PackCoordinateSpace {
                    width: 64,
                    height: 48,
                }),
                targets: vec![RecognitionTarget::Template(TemplateTarget {
                    id: "template".to_string(),
                    template_path: "templates/button.png".to_string(),
                    region: PackRegion::Rect(rect(12, 10, 28, 24)),
                    threshold: None,
                    method: RecognitionMethod::Ncc,
                    mask: None,
                    rect_move: None,
                    color_check: Some(ColorCheck {
                        region: PackRegion::Rect(rect(0, 0, 8, 8)),
                        expected,
                        max_distance: None,
                        alternatives: None,
                        display_anchor: None,
                    }),
                    click: None,
                    unique: None,
                    scales: None,
                    luma_floor: None,
                    display_anchor: None,
                })],
                ..base_pack()
            };
            RecognitionEvaluator::new(self.dir.path.clone(), pack).expect("evaluator")
        }

        fn template_with_relative_color_evaluator(
            &self,
            threshold: f32,
            offset: OcrRegionOffset,
        ) -> RecognitionEvaluator {
            let mut pack = self.template_with_color_evaluator([255, 0, 0]).pack;
            pack.schema_version = "0.6".to_string();
            let RecognitionTarget::Template(target) = &mut pack.targets[0] else {
                panic!("template fixture")
            };
            target.region = PackRegion::Rect(rect(0, 0, 64, 48));
            target.threshold = Some(threshold);
            target.color_check = Some(ColorCheck {
                region: PackRegion::TemplateRelative(TemplateRelativeRegion::TemplateRelative {
                    anchor_target_id: target.id.clone(),
                    offset,
                    width: 2,
                    height: 2,
                }),
                expected: [255, 0, 0],
                max_distance: None,
                alternatives: None,
                display_anchor: None,
            });
            RecognitionEvaluator::new(self.dir.path.clone(), pack).expect("relative evaluator")
        }

        fn mixed_vision_pack(&self) -> RecognitionPack {
            RecognitionPack {
                schema_version: "0.6".to_string(),
                coordinate_space: Some(PackCoordinateSpace {
                    width: 64,
                    height: 48,
                }),
                targets: vec![
                    RecognitionTarget::Template(TemplateTarget {
                        id: "template".to_string(),
                        template_path: "templates/button.png".to_string(),
                        region: PackRegion::Rect(rect(12, 10, 28, 24)),
                        threshold: None,
                        method: RecognitionMethod::Ncc,
                        mask: None,
                        rect_move: None,
                        color_check: None,
                        click: None,
                        unique: None,
                        scales: None,
                        luma_floor: None,
                        display_anchor: None,
                    }),
                    RecognitionTarget::Color(ColorTarget {
                        id: "color".to_string(),
                        region: rect(0, 0, 4, 4),
                        expected: [30, 31, 32],
                        click: None,
                        max_distance: None,
                        alternatives: None,
                        display_anchor: None,
                        click_display_anchor: None,
                    }),
                    RecognitionTarget::Ocr(OcrTarget {
                        id: "ocr/page".to_string(),
                        region: PackRegion::Rect(rect(0, 0, 2, 1)),
                        languages: vec!["en".to_string()],
                        timeout_ms: 1_000,
                        match_mode: OcrMatchMode::Exact,
                        expected: vec!["hello".to_string()],
                        case_sensitive: false,
                        minimum_confidence: 0.9,
                        model_ref: PPOCR_V6_MEDIUM_MODEL_REF.to_string(),
                        model_sha256: "a".repeat(64),
                        click: None,
                        locate: None,
                        unique: None,
                        preprocess: None,
                        display_anchor: None,
                        click_display_anchor: None,
                    }),
                    RecognitionTarget::Nn(NnTarget {
                        id: "nn/page".to_string(),
                        region: PackRegion::Rect(rect(0, 0, 2, 1)),
                        model_ref: "fixture-page-model".to_string(),
                        model_sha256: "b".repeat(64),
                        candidate_labels: vec!["home".to_string(), "settings".to_string()],
                        minimum_score: 0.75,
                        selection: NnSelectionMode::Label,
                        expected_label: Some("home".to_string()),
                        timeout_ms: 1_000,
                        click: None,
                        display_anchor: None,
                        click_display_anchor: None,
                    }),
                ],
                ..base_pack()
            }
        }

        fn scene_with_template(&self) -> Scene {
            let mut frame = blank_image(64, 48, [30, 31, 32]);
            paste(&mut frame, &self.template, 20, 15);
            Scene::from_png(&encode_png(&frame)).expect("scene")
        }

        fn blank_scene(&self) -> Scene {
            Scene::from_png(&encode_png(&blank_image(64, 48, [30, 31, 32]))).expect("scene")
        }
    }

    #[derive(Debug)]
    struct TestVisionProvider {
        execution: Option<OcrProviderExecutionEvidence>,
        ocr: Result<OcrProviderResult, VisionProviderError>,
        nn: Result<NnProviderResult, VisionProviderError>,
    }

    impl VisionProvider for TestVisionProvider {
        fn require_ocr_model(
            &self,
            model_ref: &str,
            model_sha256: &str,
        ) -> Result<(), VisionProviderError> {
            if model_ref == PPOCR_V6_MEDIUM_MODEL_REF
                && model_sha256
                    == "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            {
                Ok(())
            } else {
                Err(VisionProviderError::new(
                    VisionProviderErrorCode::ModelMismatch,
                    "unexpected OCR model identity",
                ))
            }
        }

        fn require_nn_model(
            &self,
            model_ref: &str,
            model_sha256: &str,
        ) -> Result<(), VisionProviderError> {
            if model_ref == "fixture-page-model"
                && model_sha256
                    == "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            {
                Ok(())
            } else {
                Err(VisionProviderError::new(
                    VisionProviderErrorCode::ModelMismatch,
                    "unexpected NN model identity",
                ))
            }
        }

        fn read_text(
            &self,
            request: OcrProviderRequest<'_>,
        ) -> Result<OcrProviderResult, VisionProviderError> {
            assert_eq!(request.model_ref, PPOCR_V6_MEDIUM_MODEL_REF);
            assert_eq!(
                request.model_sha256,
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            );
            assert_eq!(request.frame.rgb8_pixels.len(), 6);
            self.ocr.clone()
        }

        fn read_text_with_execution_evidence(
            &self,
            request: OcrProviderRequest<'_>,
        ) -> Result<OcrProviderObservation, VisionProviderError> {
            self.read_text(request)
                .map(|result| OcrProviderObservation {
                    result,
                    execution: self.execution.clone(),
                })
        }

        fn classify(
            &self,
            request: NnProviderRequest<'_>,
        ) -> Result<NnProviderResult, VisionProviderError> {
            assert_eq!(request.model_ref, "fixture-page-model");
            assert_eq!(
                request.model_sha256,
                "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            );
            assert_eq!(request.frame.rgb8_pixels.len(), 6);
            self.nn.clone()
        }
    }

    #[derive(Debug)]
    struct TrackingVisionProvider {
        reject_models: bool,
        ocr_requirements: AtomicUsize,
        nn_requirements: AtomicUsize,
        ocr_inferences: AtomicUsize,
        nn_inferences: AtomicUsize,
    }

    impl TrackingVisionProvider {
        fn new(reject_models: bool) -> Self {
            Self {
                reject_models,
                ocr_requirements: AtomicUsize::new(0),
                nn_requirements: AtomicUsize::new(0),
                ocr_inferences: AtomicUsize::new(0),
                nn_inferences: AtomicUsize::new(0),
            }
        }

        fn counts(&self) -> (usize, usize, usize, usize) {
            (
                self.ocr_requirements.load(Ordering::SeqCst),
                self.nn_requirements.load(Ordering::SeqCst),
                self.ocr_inferences.load(Ordering::SeqCst),
                self.nn_inferences.load(Ordering::SeqCst),
            )
        }
    }

    impl VisionProvider for TrackingVisionProvider {
        fn require_ocr_model(
            &self,
            model_ref: &str,
            model_sha256: &str,
        ) -> Result<(), VisionProviderError> {
            self.ocr_requirements.fetch_add(1, Ordering::SeqCst);
            if self.reject_models
                || model_ref != PPOCR_V6_MEDIUM_MODEL_REF
                || model_sha256
                    != "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            {
                Err(VisionProviderError::new(
                    VisionProviderErrorCode::ModelMismatch,
                    "OCR model mismatch",
                ))
            } else {
                Ok(())
            }
        }

        fn require_nn_model(
            &self,
            model_ref: &str,
            model_sha256: &str,
        ) -> Result<(), VisionProviderError> {
            self.nn_requirements.fetch_add(1, Ordering::SeqCst);
            if self.reject_models
                || model_ref != "fixture-page-model"
                || model_sha256
                    != "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            {
                Err(VisionProviderError::new(
                    VisionProviderErrorCode::ModelMismatch,
                    "NN model mismatch",
                ))
            } else {
                Ok(())
            }
        }

        fn read_text(
            &self,
            _request: OcrProviderRequest<'_>,
        ) -> Result<OcrProviderResult, VisionProviderError> {
            self.ocr_inferences.fetch_add(1, Ordering::SeqCst);
            Ok(OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: "hello".to_string(),
                blocks: vec![OcrProviderTextBlock {
                    text: "hello".to_string(),
                    rect: rect(0, 0, 2, 1),
                    confidence: Some(1.0),
                }],
                confidence: Some(1.0),
                detection: None,
            })
        }

        fn classify(
            &self,
            _request: NnProviderRequest<'_>,
        ) -> Result<NnProviderResult, VisionProviderError> {
            self.nn_inferences.fetch_add(1, Ordering::SeqCst);
            Ok(NnProviderResult {
                labels: vec![NnProviderLabel {
                    label: "home".to_string(),
                    score: 0.9,
                }],
            })
        }
    }

    fn vision_evaluator(json: String, provider: Arc<dyn VisionProvider>) -> RecognitionEvaluator {
        let pack = load_pack_from_json_str(&json).expect("vision pack parses");
        RecognitionEvaluator::with_vision_provider(
            pack,
            Arc::new(FsAssetResolver::new(PathBuf::new())),
            provider,
        )
        .expect("vision evaluator")
    }

    fn execution_evidence(provider: OcrExecutionProviderKind) -> OcrProviderExecutionEvidence {
        let cuda = provider == OcrExecutionProviderKind::Cuda;
        OcrProviderExecutionEvidence {
            invocation_id: "fixture-invocation".to_string(),
            session_id: "fixture-session".to_string(),
            session_generation: 1,
            requested_provider: provider,
            resolved_provider: provider,
            requested_cuda_ordinal: cuda.then_some(0),
            requested_cuda_identity: cuda.then(|| "fixture-cuda-0".to_string()),
            resolved_cuda_ordinal: cuda.then_some(0),
            resolved_cuda_identity: cuda.then(|| "fixture-cuda-0".to_string()),
            provider_implementation: "fixture-ocr".to_string(),
            provider_binary_sha256: "b".repeat(64),
            runtime_version: "fixture-runtime".to_string(),
            model_ref: PPOCR_V6_MEDIUM_MODEL_REF.to_string(),
            model_sha256: "a".repeat(64),
            cpu_ep_registered: !cuda,
            cpu_fallback_disabled: cuda,
            fallback_forbidden: true,
            fallback_observed: None,
            complete: true,
        }
    }

    fn observation_evaluator(execution: OcrProviderExecutionEvidence) -> RecognitionEvaluator {
        vision_evaluator(
            ocr_pack_json("exact", "hello", 0.0),
            Arc::new(TestVisionProvider {
                execution: Some(execution),
                ocr: Ok(OcrProviderResult {
                    ppocr_diagnostics: Vec::new(),
                    text: "hello".to_string(),
                    blocks: vec![OcrProviderTextBlock {
                        text: "hello".to_string(),
                        rect: rect(0, 0, 2, 1),
                        confidence: Some(1.0),
                    }],
                    confidence: Some(1.0),
                    detection: None,
                }),
                nn: Err(VisionProviderError::new(
                    VisionProviderErrorCode::Unavailable,
                    "unused",
                )),
            }),
        )
    }

    fn ocr_pack_json(match_mode: &str, expected: &str, minimum_confidence: f32) -> String {
        format!(
            r#"{{
                "schema_version": "0.6",
                "coordinate_space": {{"width": 2, "height": 1}},
                "targets": [{{
                    "type": "ocr",
                    "id": "ocr/page",
                    "region": "full_frame",
                    "languages": ["en"],
                    "timeout_ms": 1000,
                    "match_mode": "{match_mode}",
                    "expected": ["{expected}"],
                    "case_sensitive": false,
                    "minimum_confidence": {minimum_confidence},
                    "model_ref": "PP-OCRv6_medium",
                    "model_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                }}]
            }}"#
        )
    }

    fn nn_pack_json() -> String {
        r#"{
            "schema_version": "0.6",
            "coordinate_space": {"width": 2, "height": 1},
            "targets": [{
                "type": "nn",
                "id": "nn/page",
                "region": "full_frame",
                "model_ref": "fixture-page-model",
                "model_sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "candidate_labels": ["home", "settings"],
                "minimum_score": 0.75,
                "selection": "label",
                "expected_label": "home",
                "timeout_ms": 1000
            }]
        }"#
        .to_string()
    }

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("time")
                .as_nanos();
            let sequence = TEST_DIR_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "actingcommand-recognition-pack-{}-{unique}-{sequence}",
                std::process::id(),
            ));
            fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }

        fn write(&self, relative: &str, bytes: &[u8]) -> io::Result<()> {
            let path = self.path.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, bytes)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[derive(Clone)]
    struct RgbImage {
        width: u32,
        height: u32,
        pixels: Vec<[u8; 3]>,
    }

    fn blank_image(width: u32, height: u32, color: [u8; 3]) -> RgbImage {
        RgbImage {
            width,
            height,
            pixels: vec![color; (width * height) as usize],
        }
    }

    fn template_image() -> RgbImage {
        let mut image = blank_image(8, 6, [0, 0, 0]);
        for y in 0..image.height {
            for x in 0..image.width {
                image.set(
                    x,
                    y,
                    [
                        ((x * 17 + y * 7) % 251) as u8,
                        ((x * 11 + y * 19 + 23) % 239) as u8,
                        ((x * 5 + y * 29 + 41) % 227) as u8,
                    ],
                );
            }
        }
        image
    }

    fn red_scene() -> Scene {
        Scene::from_png(&encode_png(&blank_image(20, 20, [255, 0, 0]))).expect("scene")
    }

    fn paste(frame: &mut RgbImage, template: &RgbImage, x_offset: u32, y_offset: u32) {
        for y in 0..template.height {
            for x in 0..template.width {
                frame.set(x_offset + x, y_offset + y, template.get(x, y));
            }
        }
    }

    impl RgbImage {
        fn get(&self, x: u32, y: u32) -> [u8; 3] {
            self.pixels[(y * self.width + x) as usize]
        }

        fn set(&mut self, x: u32, y: u32, value: [u8; 3]) {
            self.pixels[(y * self.width + x) as usize] = value;
        }
    }

    fn encode_png(image: &RgbImage) -> Vec<u8> {
        let mut scanlines = Vec::with_capacity((image.width * image.height * 3) as usize);
        for y in 0..image.height {
            scanlines.push(0);
            for x in 0..image.width {
                scanlines.extend_from_slice(&image.get(x, y));
            }
        }

        let mut png = Vec::new();
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");

        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&image.width.to_be_bytes());
        ihdr.extend_from_slice(&image.height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        write_chunk(&mut png, b"IHDR", &ihdr);

        let mut zlib = vec![0x78, 0x01];
        write_uncompressed_deflate(&mut zlib, &scanlines);
        zlib.extend_from_slice(&adler32(&scanlines).to_be_bytes());
        write_chunk(&mut png, b"IDAT", &zlib);
        write_chunk(&mut png, b"IEND", &[]);
        png
    }

    fn write_uncompressed_deflate(out: &mut Vec<u8>, data: &[u8]) {
        for (index, chunk) in data.chunks(65_535).enumerate() {
            let is_last = index == data.len().div_ceil(65_535) - 1;
            out.push(u8::from(is_last));
            let len = chunk.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(chunk);
        }
    }

    fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc_input = Vec::with_capacity(kind.len() + data.len());
        crc_input.extend_from_slice(kind);
        crc_input.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    }

    fn adler32(data: &[u8]) -> u32 {
        const MOD: u32 = 65_521;
        let mut a = 1_u32;
        let mut b = 0_u32;
        for byte in data {
            a = (a + u32::from(*byte)) % MOD;
            b = (b + a) % MOD;
        }
        (b << 16) | a
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffff_u32;
        for byte in data {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                let mask = 0_u32.wrapping_sub(crc & 1);
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }

    fn assert_fatal_contains(err: RecognitionPackError, needle: &str) {
        assert_eq!(err.severity(), RecognitionPackErrorSeverity::Fatal);
        assert!(
            err.message().contains(needle),
            "expected '{needle}' in '{}'",
            err.message()
        );
    }

    /// Workflow #308 list selector slice L1: `repeated_anchor` layouts on synthetic neutral
    /// frames, drawn noise markers and color squares only.
    mod repeated_anchor {
        use super::*;
        use crate::codes::{RecognitionPackCode, RecognitionPackLocation};
        use actingcommand_contract::CandidateFeature;
        use actingcommand_contract::candidate_projection::{
            CandidateLayoutKind, CandidateProjection, CandidateRect,
        };
        use actingcommand_contract::outcome::Category;
        use serde_json::json;
        use std::cell::Cell;
        use std::time::{Duration, Instant};

        const MARKER: &str = "assets/marker.png";

        #[derive(Debug)]
        struct MarkerAssets(Vec<u8>);

        impl AssetResolver for MarkerAssets {
            fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
                if path == MARKER {
                    Ok(self.0.clone())
                } else {
                    Err(RecognitionPackError::fatal(format!("no asset {path}")))
                }
            }
        }

        /// An 8x6 block of deterministic noise: a shifted copy correlates with it near zero.
        fn marker() -> RgbImage {
            let mut state = 0x2545_f491_4f6c_dd1d_u64;
            let mut channel = || {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (state >> 56) as u8
            };
            let mut image = blank_image(8, 6, [0, 0, 0]);
            for y in 0..6 {
                for x in 0..8 {
                    image.set(x, y, [channel(), channel(), channel()]);
                }
            }
            image
        }

        fn rows_pack(layout: Value) -> Value {
            json!({
                "schema_version": "0.7",
                "coordinate_space": {"width": 96, "height": 72},
                "defaults": {"match_metric": "ccoeff_normed"},
                "targets": [
                    {"type": "template", "id": "ui/row_marker", "template_path": MARKER,
                     "region": "full_frame", "threshold": 0.95},
                    {"type": "color", "id": "state/row_open",
                     "region": {"x": 0, "y": 0, "width": 4, "height": 4}, "expected": [0, 200, 0]},
                    {"type": "nn", "id": "model/row_kind", "region": "full_frame",
                     "model_ref": "fixture-page-model", "model_sha256": "b".repeat(64),
                     "candidate_labels": ["open", "closed"], "minimum_score": 0.75,
                     "selection": "label", "expected_label": "open", "timeout_ms": 1000},
                    {"type": "composite", "id": "check/row_ready", "mode": "all_of",
                     "members": ["state/row_open", "ui/row_marker"]}
                ],
                "candidate_layouts": [layout]
            })
        }

        fn rows_layout() -> Value {
            json!({
                "id": "layout/rows", "page_id": "list_page", "kind": "repeated_anchor",
                "anchor": "ui/row_marker", "max_instances": 4, "order": "top_to_bottom",
                "instance_rect": {"x": -2, "y": -2, "width": 40, "height": 12},
                "click": {"x": 10, "y": 0, "width": 20, "height": 6},
                "features": [{"name": "open", "value": "passed", "target": "state/row_open",
                              "offset": {"x": 30, "y": 1}}]
            })
        }

        fn rows_evaluator(layout: Value) -> RecognitionPackResult<RecognitionEvaluator> {
            let pack = load_pack_from_json_str(&rows_pack(layout).to_string())?;
            RecognitionEvaluator::with_asset_resolver(
                pack,
                Arc::new(MarkerAssets(encode_png(&marker()))),
            )
        }

        /// Markers at (4, 10) with its open square, (50, 10), (4, 40) and (60, 62); the last
        /// instance rectangle reaches past the right edge of the frame.
        fn rows_scene() -> Scene {
            let mut frame = blank_image(96, 72, [30, 31, 32]);
            for (x, y) in [(4, 10), (50, 10), (4, 40), (60, 62)] {
                paste(&mut frame, &marker(), x, y);
            }
            for y in 11..15 {
                for x in 34..38 {
                    frame.set(x, y, [0, 200, 0]);
                }
            }
            Scene::from_png(&encode_png(&frame)).expect("scene")
        }

        fn project(layout: Value) -> CandidateProjection {
            rows_evaluator(layout)
                .expect("layout admitted")
                .scene_context(&rows_scene())
                .project_candidates("layout/rows")
                .expect("projection")
        }

        /// Each candidate's rectangle origin, whether it is actionable, and its `open` value.
        fn summary(projection: &CandidateProjection) -> Vec<(i32, i32, bool, Option<bool>)> {
            projection
                .candidates()
                .iter()
                .map(|candidate| {
                    let open = match candidate.features.get("open") {
                        None => None,
                        Some(CandidateFeature::Boolean { value, .. }) => Some(*value),
                        Some(other) => panic!("unexpected feature {other:?}"),
                    };
                    (
                        candidate.rect.x,
                        candidate.rect.y,
                        candidate.actionable,
                        open,
                    )
                })
                .collect()
        }

        /// Reads the start instant for the anchor search and its checks before rows 0..=10 of the
        /// score map's sums, then a time past the 5 s limit.
        fn clock_past_row_ten() -> Instant {
            thread_local! {
                static START: Instant = Instant::now();
                static CALLS: Cell<u32> = const { Cell::new(0) };
            }
            let calls = CALLS.with(|calls| {
                let current = calls.get();
                calls.set(current + 1);
                current
            });
            let start = START.with(|start| *start);
            if calls <= 11 {
                start
            } else {
                start + Duration::from_secs(6)
            }
        }

        #[test]
        fn repeated_anchor_projects_every_instance_with_edge_and_band_actionability() {
            let projection = project(rows_layout());
            assert_eq!(
                projection.layout_kind(),
                CandidateLayoutKind::RepeatedAnchor
            );
            // top_to_bottom numbers the matches by (y, x). The last instance reaches past the
            // frame, so it is not actionable and carries no features.
            assert_eq!(
                summary(&projection),
                [
                    (2, 8, true, Some(true)),
                    (48, 8, true, Some(false)),
                    (2, 38, true, Some(false)),
                    (58, 60, false, None),
                ]
            );
            assert_eq!(
                projection.candidates()[0].click,
                CandidateRect {
                    x: 14,
                    y: 10,
                    width: 20,
                    height: 6
                }
            );
            assert_eq!(projection.candidates()[3].id, "layout/rows#03");
            assert_eq!(
                projection.candidate_set_sha256(),
                "69a3bdfe911c4871f42bbfa7f080253dac4f8416a286c4ac18435a457fb381c8"
            );

            // A readable band that ends above the third row leaves that row unreadable.
            let mut banded = rows_layout();
            banded["readable_band"] = json!({"x": 0, "y": 0, "width": 96, "height": 40});
            assert_eq!(
                summary(&project(banded)),
                [
                    (2, 8, true, Some(true)),
                    (48, 8, true, Some(false)),
                    (2, 38, false, None),
                    (58, 60, false, None),
                ]
            );

            // left_to_right numbers the same matches by (x, y).
            let mut columns = rows_layout();
            columns["order"] = json!("left_to_right");
            assert_eq!(
                project(columns)
                    .candidates()
                    .iter()
                    .map(|candidate| (candidate.rect.x, candidate.rect.y))
                    .collect::<Vec<_>>(),
                [(2, 8), (2, 38), (48, 8), (58, 60)]
            );
        }

        #[test]
        fn repeated_anchor_overflow_and_search_limit_fail_without_a_partial_set() {
            let scene = rows_scene();
            let mut three = rows_layout();
            three["max_instances"] = json!(3);
            let overflow = rows_evaluator(three)
                .expect("layout admitted")
                .scene_context(&scene)
                .project_candidates("layout/rows")
                .expect_err("four matches exceed three instances");
            assert_eq!(
                overflow.code().as_str(),
                "candidate_projection_budget_exceeded"
            );
            assert_eq!(overflow.item(), "candidates");
            assert_eq!(
                overflow.detail(),
                "layout_id=layout/rows count=4 limit_count=3"
            );

            let evaluator = rows_evaluator(rows_layout()).expect("layout admitted");
            let incomplete = evaluator
                .scene_context(&scene)
                .with_search_clock(clock_past_row_ten)
                .project_candidates("layout/rows")
                .expect_err("the search runs past its limit at row 11");
            assert_eq!(
                incomplete.code(),
                RecognitionPackCode::CandidateSearchIncomplete.code()
            );
            assert_eq!(
                RecognitionPackCode::CandidateSearchIncomplete.category(),
                Category::Error
            );
            assert_eq!(incomplete.item(), "anchor");
            // Workflow #404 FS-1: the anchor is scored on the exact score map, whose sums pass
            // the limit at row 11, before any position is taken.
            assert_eq!(
                incomplete.detail(),
                format!(
                    "stage={} timeout_ms=5000 count=0",
                    RecognitionPackLocation::CandidateSearchRepeatedAnchor.as_str()
                )
            );
        }

        /// The rows layout with six OCR features, each read at its own offset, built without a
        /// vision provider.
        fn ocr_rows_evaluator(readable_band: Option<Value>) -> RecognitionEvaluator {
            let mut layout = rows_layout();
            layout["features"] = (0..6)
                .map(|index| {
                    json!({
                        "name": format!("label_{index}"), "value": "passed",
                        "target": "text/row_label", "offset": {"x": 2 + 5 * index, "y": 1}
                    })
                })
                .collect();
            if let Some(band) = readable_band {
                layout["readable_band"] = band;
            }
            let mut pack = rows_pack(layout);
            pack["targets"]
                .as_array_mut()
                .expect("targets")
                .push(json!({
                    "type": "ocr", "id": "text/row_label",
                    "region": {"x": 0, "y": 0, "width": 4, "height": 4},
                    "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact",
                    "expected": ["open"], "case_sensitive": false, "minimum_confidence": 0.9,
                    "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)
                }));
            RecognitionEvaluator::with_asset_resolver(
                load_pack_from_json_str(&pack.to_string()).expect("pack"),
                Arc::new(MarkerAssets(encode_png(&marker()))),
            )
            .expect("layout admitted")
        }

        #[test]
        fn repeated_anchor_provider_budget_counts_every_actionable_instance() {
            let scene = rows_scene();
            // Six OCR evaluations per instance on the three actionable rows make 18.
            let over = ocr_rows_evaluator(None)
                .scene_context(&scene)
                .project_candidates("layout/rows")
                .expect_err("18 OCR evaluations exceed the budget of 16");
            assert_eq!(over.code().as_str(), "candidate_projection_budget_exceeded");
            assert_eq!(over.item(), "provider_evaluations");
            assert_eq!(
                over.detail(),
                "layout_id=layout/rows count=18 limit_count=16"
            );

            // A readable band that leaves two rows actionable needs 12, within the budget, so
            // the features are read; offline, without a provider, that is refused as such.
            let within =
                ocr_rows_evaluator(Some(json!({"x": 0, "y": 0, "width": 96, "height": 40})))
                    .scene_context(&scene)
                    .project_candidates("layout/rows")
                    .expect_err("no vision provider reads the OCR features");
            assert_eq!(within.code().as_str(), "candidate_feature_provider_missing");
        }

        #[test]
        fn repeated_anchor_declarations_are_refused_with_their_pointer() {
            let edit = |change: fn(&mut Value)| {
                let mut layout = rows_layout();
                change(&mut layout);
                layout
            };
            let fixed_slots = json!({
                "id": "layout/slots", "page_id": "list_page", "kind": "fixed_slots",
                "readable_band": {"x": 0, "y": 0, "width": 96, "height": 40},
                "features": [{"name": "open", "value": "passed"}],
                "slots": [{"rect": {"x": 0, "y": 0, "width": 8, "height": 8},
                           "click": {"x": 0, "y": 0, "width": 8, "height": 8},
                           "targets": {"open": "state/row_open"}}]
            });
            // The wire shape is refused while the pack is read, at the field's pointer.
            for (layout, pointer) in [
                (
                    edit(|layout| layout["kind"] = json!("grid")),
                    "/candidate_layouts/0/kind",
                ),
                (
                    edit(|layout| layout["slots"] = json!([])),
                    "/candidate_layouts/0/slots",
                ),
                (
                    edit(|layout| layout["order"] = json!("row_major")),
                    "/candidate_layouts/0/order",
                ),
                (fixed_slots, "/candidate_layouts/0/readable_band"),
            ] {
                let error =
                    load_pack_from_json_str(&rows_pack(layout).to_string()).expect_err(pointer);
                assert_eq!(
                    error
                        .declaration_issue()
                        .map(|issue| issue.field_path.as_str()),
                    Some(pointer)
                );
            }
            // The package rules are refused when the evaluator is built, led by the pointer.
            for (layout, message) in [
                (
                    edit(|layout| layout["max_instances"] = json!(65)),
                    "/candidate_layouts/0/max_instances must be 1..=64",
                ),
                (
                    edit(|layout| layout["anchor"] = json!("state/row_open")),
                    "/candidate_layouts/0/anchor: 'state/row_open' is not a template target",
                ),
                (
                    edit(|layout| layout["features"][0]["offset"] = json!({"x": 36, "y": 1})),
                    "/candidate_layouts/0/features/0/offset: the feature region lies outside instance_rect",
                ),
                (
                    edit(|layout| layout["features"][0]["target"] = json!("model/row_kind")),
                    "/candidate_layouts/0/features/0/target: target 'model/row_kind' cannot be read at an offset",
                ),
                (
                    edit(|layout| layout["features"][0]["target"] = json!("check/row_ready")),
                    "/candidate_layouts/0/features/0/target: target 'check/row_ready' cannot be read at an offset",
                ),
                (
                    edit(|layout| {
                        layout["sample_interval_ms"] = json!(1);
                        layout["features"][0]["consensus"] = json!({
                            "samples": [{"frame": 0}, {"frame": 1}],
                            "aggregate": {"kind": "k_of_n", "k": 2}
                        });
                    }),
                    "/candidate_layouts/0/features/0/consensus: a repeated_anchor layout samples one frame",
                ),
                (
                    edit(|layout| {
                        layout["features"][0]
                            .as_object_mut()
                            .expect("feature object")
                            .remove("offset");
                    }),
                    "/candidate_layouts/0/features/0: a repeated_anchor feature reads a target at an offset",
                ),
            ] {
                assert_fatal_contains(rows_evaluator(layout).expect_err(message), message);
            }
        }
    }
}
