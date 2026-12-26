// SPDX-License-Identifier: AGPL-3.0-only

use super::{
    ArtifactId, CorrelationId, FrameId, IssuedCorrelationId, IssuedFrameId, IssuedRunId, RunId,
    SanitizationError, Sensitivity,
};
use super::{IdentifierIssuanceError, IdentifierIssuer};
use crate::codes::{SanitizationCode, SharedCode};
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::Read;

pub const EFFECTIVE_CONFIGURATION_SCHEMA: &str =
    "actingcommand.runtime.effective-task-configuration.v1";
pub const MAX_EFFECTIVE_CONFIGURATION_BYTES: u64 = 1_048_576;

/// The first task stream schema. Readers still accept it with its closed v1 row set.
pub const TASK_DIAGNOSTIC_SCHEMA: &str = "actingcommand.runtime.task-diagnostic.v1";
/// The task stream schema the Runtime writes: v1 plus `color_digest` rows and
/// `composite_member` target sources.
pub const TASK_DIAGNOSTIC_SCHEMA_V2: &str = "actingcommand.runtime.task-diagnostic.v2";
pub const MAX_TASK_DIAGNOSTIC_RECORD_BYTES: usize = 1_048_576;
pub const MAX_TASK_DIAGNOSTIC_PAGE_RECORDS: usize = 64;
/// Ledger revision 4 (Workflow #411 B18, register §1.153 LR-4; writer BT-B18): the guard phase
/// of a refusal marker's evaluation, in `target` and `error` rows.
pub const TASK_DIAGNOSTIC_PHASE_REFUSAL: &str = "refusal";
/// Ledger revision 4 (Workflow #411 B1, register §1.153 LR-6; writer BT-B1): the guard phase of
/// each agreement frame's value-test evaluation, in `target` and `error` rows.
pub const TASK_DIAGNOSTIC_PHASE_AGREEMENT_SAMPLE: &str = "agreement_sample";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticHeader {
    pub schema_version: String,
    pub request_id: super::RequestId,
    pub correlation_id: CorrelationId,
    pub task_id: super::TaskId,
    pub run_id: RunId,
    pub instance_id: super::InstanceId,
    pub lease_id: super::LeaseId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskDiagnosticKind {
    Page,
    Target,
    Ocr,
    OcrBlock,
    Nn,
    NnLabel,
    Error,
    Unexecuted,
    StepStarted,
    StepElapsed,
    Artifact,
    Terminal,
    ColorDigest,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskDiagnosticRecord {
    pub index: u64,
    pub frame_id: Option<FrameId>,
    pub step_action_id: Option<super::ActionId>,
    pub physical_action_id: Option<super::ActionId>,
    /// Index of the actual page/target record that owns this row, when applicable.
    pub parent_index: Option<u64>,
    pub payload: TaskDiagnosticPayload,
}

impl Serialize for TaskDiagnosticRecord {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire<'a> {
            index: u64,
            frame_id: Option<FrameId>,
            step_action_id: Option<super::ActionId>,
            physical_action_id: Option<super::ActionId>,
            parent_index: Option<u64>,
            #[serde(flatten)]
            payload: &'a TaskDiagnosticPayload,
        }
        // Expand native f32 values identically in the artifact and its read-only export.
        // This intermediate contains one bounded record, never the whole task.
        serde_json::to_value(Wire {
            index: self.index,
            frame_id: self.frame_id,
            step_action_id: self.step_action_id,
            physical_action_id: self.physical_action_id,
            parent_index: self.parent_index,
            payload: &self.payload,
        })
        .map_err(serde::ser::Error::custom)?
        .serialize(serializer)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum TaskDiagnosticPayload {
    Page(Box<TaskDiagnosticPageData>),
    Target(Box<TaskDiagnosticTargetData>),
    Ocr(Box<TaskDiagnosticOcrData>),
    OcrBlock(TaskDiagnosticOcrBlockData),
    Nn(TaskDiagnosticNnData),
    NnLabel(TaskDiagnosticNnLabelData),
    Error(Box<TaskDiagnosticErrorData>),
    Unexecuted(TaskDiagnosticUnexecutedData),
    StepStarted(TaskDiagnosticStepStartedData),
    StepElapsed(TaskDiagnosticStepElapsedData),
    Artifact(Box<TaskDiagnosticArtifactData>),
    Terminal(TaskDiagnosticTerminalData),
    /// task-diagnostic.v2: child of a `color_digest` target row.
    ColorDigest(Box<TaskDiagnosticColorDigestData>),
}

// Decode the bounded wire record strictly before exposing its typed payload.
// The private intermediate also rejects unknown envelope fields.
impl<'de> Deserialize<'de> for TaskDiagnosticRecord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            index: u64,
            frame_id: Option<FrameId>,
            step_action_id: Option<super::ActionId>,
            physical_action_id: Option<super::ActionId>,
            parent_index: Option<u64>,
            kind: TaskDiagnosticKind,
            data: serde_json::Value,
        }
        let wire = Wire::deserialize(deserializer)?;
        let payload = match wire.kind {
            TaskDiagnosticKind::Page => TaskDiagnosticPayload::Page(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::Target => TaskDiagnosticPayload::Target(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::Ocr => TaskDiagnosticPayload::Ocr(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::OcrBlock => TaskDiagnosticPayload::OcrBlock(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::Nn => TaskDiagnosticPayload::Nn(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::NnLabel => TaskDiagnosticPayload::NnLabel(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::Error => TaskDiagnosticPayload::Error(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::Unexecuted => TaskDiagnosticPayload::Unexecuted(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::StepStarted => TaskDiagnosticPayload::StepStarted(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::StepElapsed => TaskDiagnosticPayload::StepElapsed(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::Artifact => TaskDiagnosticPayload::Artifact(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::Terminal => TaskDiagnosticPayload::Terminal(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
            TaskDiagnosticKind::ColorDigest => TaskDiagnosticPayload::ColorDigest(
                serde_json::from_value(wire.data).map_err(de::Error::custom)?,
            ),
        };
        Ok(Self {
            index: wire.index,
            frame_id: wire.frame_id,
            step_action_id: wire.step_action_id,
            physical_action_id: wire.physical_action_id,
            parent_index: wire.parent_index,
            payload,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum TaskDiagnosticPageData {
    Evaluated {
        phase: String,
        index: usize,
        page_id: String,
        matched: bool,
        required_passed: usize,
        required_total: usize,
        any_of_passed: usize,
        any_of_total: usize,
        optional_passed: usize,
        optional_total: usize,
        forbidden_passed: usize,
        forbidden_total: usize,
    },
    /// The page's error text is not persisted (ledger revision 3); `failed_target` names the
    /// target whose recognition failed.
    Failed {
        phase: String,
        index: usize,
        page_id: String,
        failed_target: Option<TaskDiagnosticTargetFailure>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticTargetFailure {
    pub target_id: String,
    pub role: String,
    pub group_index: Option<usize>,
    pub target_index: usize,
    pub cause: TaskDiagnosticRecognitionError,
}

/// A recognition error: its outcome, region, timing and sample; its text is not persisted
/// (ledger revision 3), and its category replaces the copied severity (Workflow #378 A2-P,
/// M378 section 8.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticRecognitionError {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<Box<crate::OcrRegionEvidence>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<super::TemplateMatchTimingObservation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<Box<TaskDiagnosticSampleData>>,
    /// The error's outcome: the registered outcome of an evaluation that refused to conclude
    /// (Workflow #396 REC-1 `text_read_budget_exceeded`, `text_read_blocks_truncated`; REC-2
    /// `target_match_search_incomplete`), else the recognition pack's registered code of the
    /// error (`recognition_pack_invalid`, `ocr_region_unresolved`, ...).
    pub outcome: crate::outcome::Outcome,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticTargetData {
    pub id: String,
    pub kind: String,
    pub passed: bool,
    pub template: Option<TaskDiagnosticTemplateData>,
    pub color: Option<TaskDiagnosticColorData>,
    pub source: TaskDiagnosticTargetSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampling: Option<TaskDiagnosticSamplingData>,
    /// Workflow #396 REC-1: why a target did not pass, when a registered reason exists
    /// (`text_locate_not_found`, `text_locate_outside_cells`, and from REC-2
    /// `target_match_not_unique`); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<crate::outcome::Outcome>,
    /// Workflow #396 REC-2: the uniqueness check of a target that declares `unique`; absent
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uniqueness: Option<TaskDiagnosticUniquenessData>,
    /// Workflow #383 register X9 (model 392 §5.3, §8.4; first writer DA-2): how far the match
    /// lay from its mapped region in the correction window; absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correction: Option<TaskDiagnosticCorrectionData>,
    /// Workflow #396 REC-6: the sides, comparison and result of a value test target; absent
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_test: Option<Box<TaskDiagnosticValueTestData>>,
    /// Workflow #396 REC-6: a page target the page recognition did not evaluate, and why; it did
    /// not pass and has no evidence. Absent for an evaluated target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<TaskDiagnosticTargetSkip>,
    /// Ledger revision 19: how much of its area is near its colors, for a target that asks for a
    /// share of them; absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_share: Option<Box<TaskDiagnosticColorShareData>>,
    /// Ledger revision 19: how two areas of the frame differ, for a target that compares them;
    /// absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_compare: Option<Box<TaskDiagnosticColorCompareData>>,
}

/// Ledger revision 19: the share of an area's pixels that are near one of the declared colors,
/// within `tolerance` on each of R, G and B. `share_milli` is `floor(1000 * near_pixels / pixels)`;
/// the target passed when it is at least `min_milli`. `median`, the area's per-channel median,
/// tells an area that shows another color from one whose threshold or place is a little off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticColorShareData {
    pub region: crate::OcrRegionRect,
    pub pixels: u64,
    pub near_pixels: u64,
    pub share_milli: u32,
    pub min_milli: u32,
    pub colors: Vec<[u8; 3]>,
    pub tolerance: u8,
    pub median: [u8; 3],
}

/// Ledger revision 19: two areas of one frame, each by its per-channel median, and the first less
/// the second: in luma, in whole levels, beside the least difference asked, or on each of R, G and
/// B beside the difference expected and the tolerance on each channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "measure", rename_all = "snake_case", deny_unknown_fields)]
pub enum TaskDiagnosticColorCompareData {
    Luma {
        region: crate::OcrRegionRect,
        against: crate::OcrRegionRect,
        region_median: [u8; 3],
        against_median: [u8; 3],
        luma_delta: i16,
        min_delta: u8,
    },
    Rgb {
        region: crate::OcrRegionRect,
        against: crate::OcrRegionRect,
        region_median: [u8; 3],
        against_median: [u8; 3],
        rgb_delta: [i16; 3],
        expected_delta: [i16; 3],
        tolerance: u8,
    },
}

/// Workflow #383 register X9: the match's top-left corner minus the mapped region's, in
/// scale-frame pixels (base pixels, like REC-5's `scale_milli`), so the resource side can
/// compare it with the package's numbers. The correction radius bounds it (at most 64).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticCorrectionData {
    pub dx: i16,
    pub dy: i16,
}

/// Workflow #396 REC-6: why a page recognition left a page target unevaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskDiagnosticTargetSkip {
    /// The page's immediate targets, or one of its required located text and value tests,
    /// already ruled the page out.
    PageUnmatched,
}

/// Workflow #396 REC-6: one value test's evaluation. A side that read carries its text and
/// value; a side that did not carries its problem. `right` is absent for `parses`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticValueTestData {
    pub left: TaskDiagnosticValueOperand,
    pub op: crate::ValueTestOp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<TaskDiagnosticValueRight>,
    pub passed: bool,
}

/// One side of a value test that reads an OCR target: the text the target read, the value of
/// its declared part, or why no value was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticValueOperand {
    pub target_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<crate::ValueTestProblem>,
}

/// The right side of a value test: a constant, or another read value times `mul` plus `add`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TaskDiagnosticValueRight {
    Const {
        #[serde(rename = "const")]
        constant: u64,
    },
    Operand {
        operand: TaskDiagnosticValueOperand,
        mul: u64,
        add: i64,
    },
}

/// Workflow #396 REC-2: the best match's score and the declared margin, in milli, and the
/// second place within that margin when one exists (the target then did not pass).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticUniquenessData {
    pub score_milli: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_score_milli: Option<u32>,
    pub margin_milli: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_rect: Option<crate::OcrRegionRect>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticSampleData {
    pub frame_index: u8,
    pub frame_rgb8_sha256: String,
    pub dx: i16,
    pub dy: i16,
    pub template_metric: Option<String>,
    pub elapsed_us: u64,
    pub passed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TaskDiagnosticSamplingData {
    Sample {
        sample: TaskDiagnosticSampleData,
    },
    Consensus {
        k: u8,
        samples: Vec<TaskDiagnosticSampleData>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum TaskDiagnosticTargetSource {
    Page {
        role: String,
        group_index: Option<usize>,
        target_index: usize,
        target_id: String,
        passed: bool,
    },
    Guard {
        phase: String,
    },
    /// task-diagnostic.v2: a member's own target row under its composite target row.
    /// `member_index` is the member's 0-based position in the composite's declaration.
    CompositeMember {
        composite_target_id: String,
        member_index: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticTemplateData {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub raw_score: f32,
    pub score: f32,
    pub threshold: f32,
    /// Workflow #396 REC-5: the factor in milli the template was resampled by when it matched,
    /// for a target that declares `scales` (the box is the resampled template's); absent
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_milli: Option<u32>,
    /// Ledger revision 4 (Workflow #411 B13, register §1.153 LR-2; writer BT-B13): the measured
    /// brightness and contrast of a target that declares `luma_floor`; absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub luma: Option<TaskDiagnosticLumaData>,
    /// Ledger revision 12 (#479 TPL-ALLOW): the allowance the comparison used and how the score
    /// stood (`threshold`, `allowance`, `neither`), for a target evaluated on the frame of an
    /// instance whose template allowance is above 0; absent otherwise. `threshold` stays the
    /// declared one, so a mark that passed only by the allowance (a required mark seen, a
    /// forbidden mark counted present) tells itself from one that reached its threshold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowance: Option<crate::TemplateAllowanceEvidence>,
    /// Ledger revision 13 (Workflow #392 RM-1): how the match was found when it reached its bar
    /// only on the template's second comparison on a resampled frame, both sides smoothed (σ, the
    /// factor, and how far the box lies outside its search region); absent otherwise, so a row of
    /// a comparison that reached its bar the first time, or neither time, keeps its bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smoothed: Option<crate::TemplateSmoothingEvidence>,
}

/// Ledger revision 4 (register §1.153 LR-2): the window's mean and its standard deviation over
/// the scored pixels, each divided by the template's own and times 1000.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticLumaData {
    pub mean_ratio_milli: u32,
    pub contrast_ratio_milli: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticColorData {
    pub distance: f32,
    pub max_distance: f32,
    pub mean: [u8; 3],
    pub expected: [u8; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<crate::OcrRegionRect>,
}

/// task-diagnostic.v2: the actual `color_digest.v1` evaluation of the parent target row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticColorDigestData {
    pub algorithm: String,
    pub columns: u32,
    pub rows: u32,
    pub active_cells: u32,
    pub mean_milli: u32,
    pub max_cell: u32,
    pub worst_cell: u32,
    pub max_mean_milli: u32,
    /// The declared `max_cell` threshold; null when the target declares none.
    pub max_cell_threshold: Option<u32>,
    /// The digest of the evaluated frame, in the declaration's lowercase hex form.
    pub observed_cells: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum TaskDiagnosticOcrData {
    Evaluated {
        region: crate::OcrRegionEvidence,
        raw_text: String,
        derived_text: String,
        confidence: Option<f32>,
        matched_expected: Option<String>,
        match_mode: String,
        block_count: usize,
        /// Workflow #396 REC-1: where a locate target found its text; absent otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        located: Option<TaskDiagnosticOcrLocatedData>,
    },
    Observed {
        phase: String,
        target_id: String,
        region: crate::OcrRegionEvidence,
        raw_text: String,
        derived_text: String,
        confidence: Option<f32>,
        block_count: usize,
        execution: Box<TaskDiagnosticOcrExecution>,
    },
}

/// Workflow #396 REC-1: the block a locate OCR target found, and the declared cell holding its
/// center when the target declares cells. `block_index` is the block's `derived_rank` among
/// the OCR row's block rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticOcrLocatedData {
    pub block_index: usize,
    pub rect: crate::OcrRegionRect,
    pub confidence_milli: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_rect: Option<crate::OcrRegionRect>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticOcrExecution {
    pub invocation_id: String,
    pub session_id: String,
    pub session_generation: u64,
    pub requested_provider: String,
    pub resolved_provider: String,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticOcrBlockData {
    pub source_index: usize,
    pub derived_rank: usize,
    pub raw: TaskDiagnosticOcrBlock,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticOcrBlock {
    pub text: String,
    pub rect: crate::OcrRegionRect,
    pub confidence: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticNnData {
    pub requested_region: crate::OcrRegionRect,
    pub selected_label: Option<String>,
    pub selected_score: Option<f32>,
    pub selection: String,
    pub label_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticNnLabelData {
    pub source_index: usize,
    pub raw: TaskDiagnosticNnLabel,
    pub derived: TaskDiagnosticNnRank,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticNnLabel {
    pub label: String,
    pub score: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticNnRank {
    pub candidate: bool,
    pub rank: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum TaskDiagnosticErrorData {
    /// The batch failure that ended page recognition (ledger revision 3; was `message`).
    Page {
        phase: String,
        outcome: crate::outcome::Outcome,
    },
    Recognition {
        phase: String,
        target_id: Option<String>,
        error: TaskDiagnosticRecognitionError,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum TaskDiagnosticUnexecutedData {
    Page {
        phase: String,
        page: TaskDiagnosticUnexecutedPage,
    },
    /// Why the guard target was not evaluated (ledger revision 3; was `reason`).
    Guard {
        phase: String,
        target_id: Option<String>,
        outcome: crate::outcome::Outcome,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticUnexecutedPage {
    pub index: usize,
    pub page_id: String,
    /// Why the page was not evaluated (ledger revision 3; was `reason`).
    pub outcome: crate::outcome::Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticStepStartedData {
    pub step_index: u32,
    pub monotonic_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticStepElapsedData {
    pub step_index: u32,
    pub started_monotonic_ms: u64,
    pub ended_monotonic_ms: u64,
    pub elapsed_ms: u64,
    pub completed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticArtifactData {
    pub source_sequence: u64,
    pub artifact: ProjectedArtifactReference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskTimingScope {
    Task,
    PageRecognition,
    Postcondition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskTimingStage {
    EntryRecognition,
    Dispatch,
    BeforeInput,
    PostInputDelay,
    PageRecognition,
    Postcondition,
    RetryDelay,
}

/// The owner's monotonic observation at the existing timing decision.
/// A required delay means the remaining budget could not admit that wait;
/// absence means the measured limit had elapsed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskTimingFailure {
    pub scope: TaskTimingScope,
    pub stage: TaskTimingStage,
    pub elapsed_ms: u64,
    pub limit_ms: u64,
    pub required_delay_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "execution", rename_all = "snake_case", deny_unknown_fields)]
pub enum TaskDiagnosticTerminalData {
    Returned {
        task_result: crate::TaskOutcome,
        executed_steps: u32,
        final_page: Option<String>,
    },
    /// The run's task failure (ledger revision 3; was `code` and `detail`).
    TaskError {
        outcome: crate::outcome::Outcome,
        executed_steps: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timing: Option<TaskTimingFailure>,
    },
    /// The operation failure that ended the run (ledger revision 3; was `code`).
    OperationError {
        outcome: crate::outcome::Outcome,
        executed_steps: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskDiagnosticCursor {
    pub artifact_id: ArtifactId,
    pub sha256: String,
    pub after_index: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveDeviceConfiguration {
    pub input_backend: String,
    pub capture_backend: String,
    pub input_adb: String,
    pub capture_adb: String,
    pub configured_serial: Option<String>,
    pub resolved_serial: String,
    pub input_command_timeout_ms: u64,
    pub capture_command_timeout_ms: u64,
    pub capture_timeout_ms: u64,
    pub configured_mumu_root: Option<std::path::PathBuf>,
    pub configured_capture_dll: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectiveTimingSource {
    Control,
    Default,
    ExpectAfter,
    Operation,
    NotSpecified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveTimingValue {
    pub milliseconds: u64,
    pub source: EffectiveTimingSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveOperationTiming {
    pub operation_id: String,
    pub expect_after: bool,
    pub timeout: EffectiveTimingValue,
    pub interval: EffectiveTimingValue,
    pub postdelay: EffectiveTimingValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveTaskTiming {
    pub task_timeout_ms: Option<u64>,
    pub control_timeout_ms: Option<u64>,
    pub task_timeout: EffectiveTimingValue,
    pub step_timeout: EffectiveTimingValue,
    pub capture_interval: EffectiveTimingValue,
    pub operations: Vec<EffectiveOperationTiming>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveCaptureSelection {
    pub requested_backend: String,
    pub configured_adb: String,
    pub configured_serial: Option<String>,
    pub resolved_adb: String,
    pub selected_serial: String,
    pub mumu: Option<EffectiveMumuInstallation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveMumuInstallation {
    pub root: std::path::PathBuf,
    pub adb_path: std::path::PathBuf,
    pub capture_dll_path: std::path::PathBuf,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveInputSelection {
    pub backend: String,
    pub serial: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case", deny_unknown_fields)]
pub enum EffectiveConfigurationFacts {
    Initial {
        device: Option<EffectiveDeviceConfiguration>,
        timing: EffectiveTaskTiming,
        request_timeout_ms: u64,
        host_deadline_monotonic_ms: u64,
        observed_at_monotonic_ms: u64,
        host_remaining_ms: u64,
        capture_observed: bool,
        input_observed: bool,
    },
    /// Workflow #336 PKG-S2: the layer's package by its `package_id`.
    EntryRecovery {
        package_label: String,
        timing: EffectiveTaskTiming,
    },
    Capture {
        backend: String,
        selection: Option<EffectiveCaptureSelection>,
    },
    Input {
        selection: Option<EffectiveInputSelection>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveConfigurationRecord {
    pub schema_version: String,
    pub request_id: super::RequestId,
    pub task_id: super::TaskId,
    pub run_id: RunId,
    pub frame_id: Option<FrameId>,
    pub action_id: Option<super::ActionId>,
    pub source_sequence: Option<u64>,
    pub facts: EffectiveConfigurationFacts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ArtifactKind {
    #[serde(rename = "capture.frame")]
    CaptureFrame,
    #[serde(rename = "diagnostic.json")]
    DiagnosticJson,
    #[serde(rename = "evidence.archive")]
    EvidenceArchive,
    #[serde(rename = "evidence.manifest")]
    EvidenceManifest,
    #[serde(rename = "report.text")]
    TextReport,
    #[serde(rename = "report.strategy")]
    StrategyReport,
}

impl ArtifactKind {
    pub const fn media_type(self) -> ArtifactMediaType {
        match self {
            Self::CaptureFrame => ArtifactMediaType::ImagePng,
            Self::DiagnosticJson | Self::EvidenceManifest | Self::StrategyReport => {
                ArtifactMediaType::ApplicationJson
            }
            Self::EvidenceArchive => ArtifactMediaType::ApplicationZip,
            Self::TextReport => ArtifactMediaType::TextPlain,
        }
    }

    pub const fn default_retention_class(self) -> RetentionClass {
        match self {
            Self::CaptureFrame
            | Self::DiagnosticJson
            | Self::EvidenceArchive
            | Self::EvidenceManifest
            | Self::TextReport
            | Self::StrategyReport => RetentionClass::Adaptive,
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::CaptureFrame => "png",
            Self::DiagnosticJson | Self::EvidenceManifest | Self::StrategyReport => "json",
            Self::EvidenceArchive => "zip",
            Self::TextReport => "txt",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ArtifactMediaType {
    #[serde(rename = "image/png")]
    ImagePng,
    #[serde(rename = "application/json")]
    ApplicationJson,
    #[serde(rename = "application/zip")]
    ApplicationZip,
    #[serde(rename = "text/plain")]
    TextPlain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactProducer {
    CaptureStore,
    CapturePipeline,
    ArtifactStore,
    EvidenceExporter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetentionClass {
    DebugFull,
    Adaptive,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactRedactionState {
    NotRequired,
    Applied,
    Pending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArtifactIssuePolicy {
    producer: ArtifactProducer,
    retention_class: RetentionClass,
    redaction_state: ArtifactRedactionState,
}

impl ArtifactIssuePolicy {
    pub const fn new(
        producer: ArtifactProducer,
        retention_class: RetentionClass,
        redaction_state: ArtifactRedactionState,
    ) -> Self {
        Self {
            producer,
            retention_class,
            redaction_state,
        }
    }
}

macro_rules! non_disclosing_enum_deserialize {
    ($name:ident { $($wire:literal => $variant:ident),+ $(,)? }) => {
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                struct EnumVisitor;

                impl Visitor<'_> for EnumVisitor {
                    type Value = $name;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str("a schema-owned artifact value")
                    }

                    fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
                    where
                        E: de::Error,
                    {
                        match value {
                            $($wire => Ok($name::$variant)),+,
                            _ => Err(E::custom("invalid schema-owned artifact value")),
                        }
                    }
                }

                deserializer.deserialize_str(EnumVisitor)
            }
        }
    };
}

non_disclosing_enum_deserialize!(ArtifactKind {
    "capture.frame" => CaptureFrame,
    "diagnostic.json" => DiagnosticJson,
    "evidence.archive" => EvidenceArchive,
    "evidence.manifest" => EvidenceManifest,
    "report.text" => TextReport,
    "report.strategy" => StrategyReport,
});
non_disclosing_enum_deserialize!(ArtifactMediaType {
    "image/png" => ImagePng,
    "application/json" => ApplicationJson,
    "application/zip" => ApplicationZip,
    "text/plain" => TextPlain,
});
non_disclosing_enum_deserialize!(ArtifactProducer {
    "capture_store" => CaptureStore,
    "capture_pipeline" => CapturePipeline,
    "artifact_store" => ArtifactStore,
    "evidence_exporter" => EvidenceExporter,
});
non_disclosing_enum_deserialize!(RetentionClass {
    "debug_full" => DebugFull,
    "adaptive" => Adaptive,
    "light" => Light,
});
non_disclosing_enum_deserialize!(ArtifactRedactionState {
    "not_required" => NotRequired,
    "applied" => Applied,
    "pending" => Pending,
});

/// Store-facing correlations. Transport IDs cannot be promoted into these slots.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtifactLinksDraft {
    run_id: Option<IssuedRunId>,
    frame_id: Option<IssuedFrameId>,
    correlation_id: Option<IssuedCorrelationId>,
}

impl ArtifactLinksDraft {
    pub fn with_run_id(mut self, value: IssuedRunId) -> Self {
        self.run_id = Some(value);
        self
    }

    pub fn with_frame_id(mut self, value: IssuedFrameId) -> Self {
        self.frame_id = Some(value);
        self
    }

    pub fn with_correlation_id(mut self, value: IssuedCorrelationId) -> Self {
        self.correlation_id = Some(value);
        self
    }
}

/// Opaque material calculated from actual bytes, without an identity or publication authority.
pub struct ArtifactMaterial {
    byte_count: u64,
    sha256: String,
}

impl ArtifactMaterial {
    /// Consumes a reader to EOF using a fixed 64 KiB buffer. Declared hashes are not inputs.
    pub fn read_from(reader: &mut impl Read) -> std::io::Result<Self> {
        let mut material = ArtifactMaterialAccumulator::default();
        let mut buffer = [0_u8; 65_536];
        loop {
            let count = reader.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            material.update(&buffer[..count])?;
        }
        Ok(material.finish())
    }

    pub const fn byte_count(&self) -> u64 {
        self.byte_count
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

/// Bounded calculation state. Only bytes can contribute to the resulting material.
#[derive(Default)]
pub struct ArtifactMaterialAccumulator {
    byte_count: u64,
    hasher: Sha256,
}

impl ArtifactMaterialAccumulator {
    pub fn update(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.byte_count = self
            .byte_count
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| std::io::Error::other("artifact byte count exceeds u64"))?;
        self.hasher.update(bytes);
        Ok(())
    }

    pub const fn byte_count(&self) -> u64 {
        self.byte_count
    }

    pub fn finish(self) -> ArtifactMaterial {
        ArtifactMaterial {
            byte_count: self.byte_count,
            sha256: format!("sha256:{:x}", self.hasher.finalize()),
        }
    }
}

/// Actual bytes or previously calculated opaque material for the store's sole issuance entry.
pub enum ArtifactIssueInput<'a> {
    Bytes(&'a [u8]),
    Material(ArtifactMaterial),
}

impl<'a, T: AsRef<[u8]> + ?Sized> From<&'a T> for ArtifactIssueInput<'a> {
    fn from(bytes: &'a T) -> Self {
        Self::Bytes(bytes.as_ref())
    }
}

impl From<ArtifactMaterial> for ArtifactIssueInput<'_> {
    fn from(material: ArtifactMaterial) -> Self {
        Self::Material(material)
    }
}

/// Mints artifact attachment capabilities for the durable artifact-store boundary.
///
/// Workspace architecture guards restrict construction to `actingcommand-artifact-store` and
/// contract tests. Transport metadata cannot be promoted back into this authority.
pub struct ArtifactStoreIssuer {
    identifiers: IdentifierIssuer,
}

impl ArtifactStoreIssuer {
    pub fn new() -> Result<Self, IdentifierIssuanceError> {
        Ok(Self {
            identifiers: IdentifierIssuer::new()?,
        })
    }

    pub fn issue<'a>(
        &self,
        kind: ArtifactKind,
        links: ArtifactLinksDraft,
        input: impl Into<ArtifactIssueInput<'a>>,
        created_at_unix_ms: u64,
        policy: ArtifactIssuePolicy,
    ) -> Result<StoreIssuedArtifact, SanitizationError> {
        let material = match input.into() {
            ArtifactIssueInput::Bytes(bytes) => {
                let mut material = ArtifactMaterialAccumulator::default();
                material.update(bytes).map_err(|_| {
                    SanitizationError::new(SanitizationCode::InvalidArtifactByteCount, "byte_count")
                })?;
                material.finish()
            }
            ArtifactIssueInput::Material(material) => material,
        };
        if material.byte_count == 0 {
            return Err(SanitizationError::new(
                SanitizationCode::InvalidArtifactByteCount,
                "byte_count",
            ));
        }
        if created_at_unix_ms == 0 {
            return Err(SanitizationError::new(
                SharedCode::InvalidArtifactTimestamp,
                "created_at_unix_ms",
            ));
        }
        let artifact_id = self
            .identifiers
            .mint_artifact_id()
            .map_err(|_| {
                SanitizationError::new(SanitizationCode::ArtifactIdIssuanceFailed, "artifact_id")
            })?
            .into_transport();
        let ArtifactMaterial { byte_count, sha256 } = material;
        let object_key = object_key_for(&artifact_id, kind, &sha256);
        let reference = ArtifactReference {
            artifact_id,
            kind,
            run_id: links.run_id.map(IssuedRunId::into_transport),
            frame_id: links.frame_id.map(IssuedFrameId::into_transport),
            correlation_id: links
                .correlation_id
                .map(IssuedCorrelationId::into_transport),
            object_key,
            media_type: kind.media_type(),
            byte_count,
            sha256,
            created_at_unix_ms,
            producer: policy.producer,
            retention_class: policy.retention_class,
            redaction_state: policy.redaction_state,
        };
        reference.validate()?;
        Ok(StoreIssuedArtifact { reference })
    }

    pub fn verify_existing(
        &self,
        projected: ProjectedArtifactReference,
        bytes: &[u8],
    ) -> Result<VerifiedArtifactReference, SanitizationError> {
        let material = ArtifactMaterial {
            byte_count: u64::try_from(bytes.len()).map_err(|_| {
                SanitizationError::new(SanitizationCode::InvalidArtifactByteCount, "byte_count")
            })?,
            sha256: canonical_sha256(bytes),
        };
        self.verify_existing_material(projected, material)
    }

    pub fn verify_existing_material(
        &self,
        projected: ProjectedArtifactReference,
        material: ArtifactMaterial,
    ) -> Result<VerifiedArtifactReference, SanitizationError> {
        projected.validate()?;
        let object_key = projected.object_key.ok_or_else(|| {
            SanitizationError::new(SharedCode::InvalidArtifactReference, "object_key")
        })?;
        if material.byte_count != projected.byte_count || material.sha256 != projected.sha256 {
            return Err(SanitizationError::new(
                SanitizationCode::ArtifactVerificationFailed,
                "artifact",
            ));
        }
        let reference = ArtifactReference {
            artifact_id: projected.artifact_id,
            kind: projected.kind,
            run_id: projected.run_id,
            frame_id: projected.frame_id,
            correlation_id: projected.correlation_id,
            object_key,
            media_type: projected.media_type,
            byte_count: projected.byte_count,
            sha256: projected.sha256,
            created_at_unix_ms: projected.created_at_unix_ms,
            producer: projected.producer,
            retention_class: projected.retention_class,
            redaction_state: projected.redaction_state,
        };
        reference.validate()?;
        Ok(VerifiedArtifactReference { reference })
    }
}

#[cfg(test)]
impl fmt::Debug for ArtifactStoreIssuer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ArtifactStoreBoundary(<opaque>)")
    }
}

#[cfg(test)]
pub(super) fn issue_pending_for_tests(
    kind: ArtifactKind,
    links: ArtifactLinksDraft,
    bytes: &[u8],
    created_at_unix_ms: u64,
) -> Result<StoreIssuedArtifact, SanitizationError> {
    ArtifactStoreIssuer::new()
        .map_err(|_| {
            SanitizationError::new(SanitizationCode::ArtifactIdIssuanceFailed, "artifact_id")
        })?
        .issue(
            kind,
            links,
            bytes,
            created_at_unix_ms,
            ArtifactIssuePolicy::new(
                ArtifactProducer::CaptureStore,
                kind.default_retention_class(),
                ArtifactRedactionState::Pending,
            ),
        )
}

/// An attachment capability returned by the artifact-store issuer. It is neither serializable nor
/// deserializable, so a transport reference cannot be promoted back into producer ingress.
#[derive(Clone, PartialEq, Eq)]
pub struct StoreIssuedArtifact {
    reference: ArtifactReference,
}

impl StoreIssuedArtifact {
    pub const fn reference(&self) -> &ArtifactReference {
        &self.reference
    }

    pub(crate) fn into_reference(self) -> ArtifactReference {
        self.reference
    }
}

impl fmt::Debug for StoreIssuedArtifact {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("StoreIssuedArtifact(<opaque>)")
    }
}

/// Non-serializable authority returned only after the artifact-store verifies persisted bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct VerifiedArtifactReference {
    reference: ArtifactReference,
}

impl VerifiedArtifactReference {
    pub const fn reference(&self) -> &ArtifactReference {
        &self.reference
    }

    pub fn into_reference(self) -> ArtifactReference {
        self.reference
    }
}

impl fmt::Debug for VerifiedArtifactReference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("VerifiedArtifactReference(<opaque>)")
    }
}

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactReference {
    artifact_id: ArtifactId,
    kind: ArtifactKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    run_id: Option<RunId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    frame_id: Option<FrameId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    correlation_id: Option<CorrelationId>,
    object_key: String,
    media_type: ArtifactMediaType,
    byte_count: u64,
    sha256: String,
    created_at_unix_ms: u64,
    producer: ArtifactProducer,
    retention_class: RetentionClass,
    redaction_state: ArtifactRedactionState,
}

impl ArtifactReference {
    pub const fn artifact_id(&self) -> &ArtifactId {
        &self.artifact_id
    }

    pub const fn kind(&self) -> ArtifactKind {
        self.kind
    }

    pub const fn run_id(&self) -> Option<&RunId> {
        self.run_id.as_ref()
    }

    pub const fn frame_id(&self) -> Option<&FrameId> {
        self.frame_id.as_ref()
    }

    pub const fn correlation_id(&self) -> Option<&CorrelationId> {
        self.correlation_id.as_ref()
    }

    pub fn object_key(&self) -> &str {
        &self.object_key
    }

    pub const fn media_type(&self) -> ArtifactMediaType {
        self.media_type
    }

    pub const fn byte_count(&self) -> u64 {
        self.byte_count
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    pub const fn created_at_unix_ms(&self) -> u64 {
        self.created_at_unix_ms
    }

    pub const fn producer(&self) -> ArtifactProducer {
        self.producer
    }

    pub const fn retention_class(&self) -> RetentionClass {
        self.retention_class
    }

    pub const fn redaction_state(&self) -> ArtifactRedactionState {
        self.redaction_state
    }

    pub const fn sensitivity(&self) -> Sensitivity {
        match self.redaction_state {
            ArtifactRedactionState::Pending => Sensitivity::Secret,
            ArtifactRedactionState::Applied => Sensitivity::Sensitive,
            ArtifactRedactionState::NotRequired => Sensitivity::Internal,
        }
    }

    pub fn validate(&self) -> Result<(), SanitizationError> {
        let valid = self.byte_count > 0
            && self.created_at_unix_ms > 0
            && is_sha256(&self.sha256)
            && self.media_type == self.kind.media_type()
            && self.object_key == object_key_for(&self.artifact_id, self.kind, &self.sha256);
        if valid {
            Ok(())
        } else {
            Err(SanitizationError::new(
                SharedCode::InvalidArtifactReference,
                "artifact",
            ))
        }
    }

    pub fn project(&self, include_object_key: bool) -> ProjectedArtifactReference {
        ProjectedArtifactReference {
            artifact_id: self.artifact_id,
            kind: self.kind,
            run_id: self.run_id,
            frame_id: self.frame_id,
            correlation_id: self.correlation_id,
            object_key: include_object_key.then(|| self.object_key.clone()),
            media_type: self.media_type,
            byte_count: self.byte_count,
            sha256: self.sha256.clone(),
            created_at_unix_ms: self.created_at_unix_ms,
            producer: self.producer,
            retention_class: self.retention_class,
            redaction_state: self.redaction_state,
        }
    }
}

impl fmt::Debug for ArtifactReference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArtifactReference")
            .field("artifact_id", &self.artifact_id)
            .field("kind", &self.kind)
            .field("object_key", &"<redacted-object-key>")
            .field("media_type", &self.media_type)
            .field("byte_count", &self.byte_count)
            .field("sha256", &"<redacted-digest>")
            .field("retention_class", &self.retention_class)
            .field("redaction_state", &self.redaction_state)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectedArtifactReference {
    pub artifact_id: ArtifactId,
    pub kind: ArtifactKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<RunId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_id: Option<FrameId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub correlation_id: Option<CorrelationId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object_key: Option<String>,
    pub media_type: ArtifactMediaType,
    pub byte_count: u64,
    pub sha256: String,
    pub created_at_unix_ms: u64,
    pub producer: ArtifactProducer,
    pub retention_class: RetentionClass,
    pub redaction_state: ArtifactRedactionState,
}

impl ProjectedArtifactReference {
    pub fn validate(&self) -> Result<(), SanitizationError> {
        // Workflow #355 D1: the object key is derived from the digest, so it is compared only
        // after `is_sha256` has accepted the digest (same order as `ArtifactReference::validate`).
        let valid = self.byte_count > 0
            && self.created_at_unix_ms > 0
            && is_sha256(&self.sha256)
            && self.media_type == self.kind.media_type()
            && self.object_key.as_ref().is_none_or(|object_key| {
                object_key == &object_key_for(&self.artifact_id, self.kind, &self.sha256)
            });
        if valid {
            Ok(())
        } else {
            Err(SanitizationError::new(
                SanitizationCode::InvalidProjectedArtifactReference,
                "artifact",
            ))
        }
    }

    pub fn object_key(&self) -> Option<&str> {
        self.object_key.as_deref()
    }

    pub const fn kind(&self) -> ArtifactKind {
        self.kind
    }

    pub const fn frame_id(&self) -> Option<&FrameId> {
        self.frame_id.as_ref()
    }

    pub const fn media_type(&self) -> ArtifactMediaType {
        self.media_type
    }

    pub const fn byte_count(&self) -> u64 {
        self.byte_count
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    pub const fn redaction_state(&self) -> ArtifactRedactionState {
        self.redaction_state
    }
}

impl fmt::Debug for ProjectedArtifactReference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectedArtifactReference")
            .field("artifact_id", &self.artifact_id)
            .field("kind", &self.kind)
            .field(
                "object_key",
                &self.object_key.as_ref().map(|_| "<redacted>"),
            )
            .field("media_type", &self.media_type)
            .field("byte_count", &self.byte_count)
            .field("sha256", &"<redacted-digest>")
            .field("retention_class", &self.retention_class)
            .field("redaction_state", &self.redaction_state)
            .finish()
    }
}

/// Callers pass a digest already accepted by `is_sha256` (Workflow #355 D1).
fn object_key_for(artifact_id: &ArtifactId, kind: ArtifactKind, sha256: &str) -> String {
    debug_assert!(is_sha256(sha256));
    let shard = &sha256[7..9];
    format!(
        "artifacts/{shard}/{}.{}",
        artifact_id.canonical(),
        kind.extension()
    )
}

fn is_sha256(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    })
}

fn canonical_sha256(bytes: &[u8]) -> String {
    let digest = sha256(bytes);
    let mut value = String::with_capacity(71);
    value.push_str("sha256:");
    for byte in digest {
        use std::fmt::Write as _;
        write!(value, "{byte:02x}").expect("writing to a String cannot fail");
    }
    value
}

// FIPS 180-4 SHA-256 compression. This keeps the contract dependency budget unchanged.
fn sha256(input: &[u8]) -> [u8; 32] {
    const INITIAL: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    const ROUND: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(input.len() + 72);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut state = INITIAL;
    for chunk in padded.as_chunks::<64>().0 {
        let mut schedule = [0_u32; 64];
        for (index, word) in schedule.iter_mut().take(16).enumerate() {
            let offset = index * 4;
            *word = u32::from_be_bytes([
                chunk[offset],
                chunk[offset + 1],
                chunk[offset + 2],
                chunk[offset + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let upper_e = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ ((!e) & g);
            let temporary_one = h
                .wrapping_add(upper_e)
                .wrapping_add(choose)
                .wrapping_add(ROUND[index])
                .wrapping_add(schedule[index]);
            let upper_a = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temporary_two = upper_a.wrapping_add(majority);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temporary_one);
            d = c;
            c = b;
            b = a;
            a = temporary_one.wrapping_add(temporary_two);
        }
        for (slot, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(value);
        }
    }

    let mut digest = [0_u8; 32];
    for (index, word) in state.into_iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}
