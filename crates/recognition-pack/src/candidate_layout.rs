// SPDX-License-Identifier: AGPL-3.0-only

//! Candidate layouts of recognition pack schema `0.7` and the one producer of
//! `actingcommand.candidate-projection.v1` (Workflow #308; `contracts/selection-graph.md`,
//! section Candidate layouts, and `contracts/candidate-projection.md`, section Generation).
//!
//! A `fixed_slots` layout declares, for one page, its slots: each slot's rectangle, the
//! rectangle an input may be sampled in, and which existing recognition target each declared
//! feature reads in that slot. A `repeated_anchor` layout declares one anchor template instead:
//! every accepted match of the anchor on the frame is an instance, whose rectangle, click and
//! feature regions lie at declared offsets from the match (Workflow #404 FS-1: scaled by the
//! factor the match's template was resampled by; FS-2: an `anchor_milli` feature carries the
//! match's own score). An instance is actionable, and its features are evaluated, only when its
//! rectangle and its click lie inside the layout's readable band, the whole frame by default. A
//! feature of either kind may read one target at
//! an `offset` from its instance's origin. [`SceneEvaluation::project_candidates`] evaluates
//! those targets on one scene and returns the contract projection with its sealed hash; the
//! in-task select step, the online observation and the offline Lab share this one entry, so the
//! same scene and pack give the same bytes everywhere. A budget is an error, never a
//! truncation, and a value the backend does not give is absent, never defaulted.
//!
//! Workflow #463 SEL-2L (since 0.12.74): a layout of either kind may declare one shared OCR
//! read (`shared_ocr`); a `repeated_anchor` layout's read covers its readable band, and every
//! actionable instance takes the text of its targets from it, block by block as a slot does.
//!
//! Workflow #503 LIST-D (since 0.12.99): a layout of either kind may declare its own budget of OCR
//! and NN evaluations for one projection (`provider_evaluations`, 17..=64); every reader of the
//! budget takes it through [`CandidateLayout::provider_evaluation_budget`].
//!
//! Since 0.12.206: a `repeated_anchor` layout may declare `instance_suppress_iou_milli`, by which its
//! instances are also suppressed by the overlap of their instance rectangles; the projection and a
//! scan take a layout's instances through the one [`SceneEvaluation::evaluate_layout_anchor`].

use crate::codes::{RecognitionPackCode, RecognitionPackLocation};
use crate::{
    CandidateConsensus, CandidateIdentityDeclaration, CandidateIdentityRecognition,
    CandidateIdentityTemplate, CandidateNameMark, CandidateNameReading, CandidatePictureReading,
    CandidatePoolScore, CandidatePoolTemplate, CandidateSampleVariant, OcrEvaluation,
    OcrLocateBlocks, OcrLocateLineMerge, OcrPreprocess, OcrPreprocessEvidence, OcrProviderBlocks,
    OcrSharedReadEvidence, OcrTarget, PackCoordinateSpace, PackPoint, PackRect, PackRegion,
    RecognitionEvaluator, RecognitionPack, RecognitionPackError, RecognitionPackErrorCode,
    RecognitionPackResult, RecognitionTarget, SCHEMA_0_7, SampleTimeRefusal, SceneEvaluation,
    TargetEvaluation, TargetKind, TemplateEvaluation, UnsupportedRecognitionTarget, ValueTestPart,
    ocr_verdict, primitive_error, provider_error, provider_region, rect_is_within,
    reject_unknown_fields, target_region, template_message, validate_ocr_result,
    validate_rect_shape, validate_region_within_coordinate_space,
};
use actingcommand_contract::candidate_projection::{
    CANDIDATE_PROJECTION_MAX_CANDIDATES, CANDIDATE_PROJECTION_MAX_DECLARED_PROVIDER_EVALUATIONS,
    CANDIDATE_PROJECTION_MAX_FEATURES, CANDIDATE_PROJECTION_MAX_LAYOUTS_PER_PACKAGE,
    CANDIDATE_PROJECTION_MAX_LAYOUTS_PER_PAGE, CANDIDATE_PROJECTION_MAX_PROVIDER_EVALUATIONS,
    CandidateFeature, CandidateFeatureMap, CandidateFrame, CandidateLayoutKind,
    CandidateProjection, CandidateProjectionError, CandidateRecognitionEvidence,
    CandidateRecognitionInput, CandidateRecognitionSample, CandidateRect, CandidateUnknownReason,
    INVALID_CANDIDATE_PROJECTION, NAME_BOX_BAND_HEIGHT_MIN, NAME_BOX_LINE_HEIGHT_MIN,
    NAME_BOX_LINES_MAX, ProjectedCandidate, candidate_id, validate_candidate_feature_name,
    validate_candidate_layout_id,
};
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{DISPLAY_ANCHOR_MEMBER, DisplayAnchor, ResourceDeclarationReason};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::time::{Duration, Instant};

/// The recognition pack declares no layout with the requested ID that this runtime projects.
pub const CANDIDATE_LAYOUT_UNKNOWN: Code = RecognitionPackCode::CandidateLayoutUnknown.code();
/// A feature's target could not be evaluated; the detail names the target and the recognition
/// error code, and the recognition error travels as the cause.
pub const CANDIDATE_FEATURE_FAILED: Code = RecognitionPackCode::CandidateFeatureFailed.code();
/// A feature's target needs an OCR or NN provider the evaluator was built without.
pub const CANDIDATE_FEATURE_PROVIDER_MISSING: Code =
    RecognitionPackCode::CandidateFeatureProviderMissing.code();

const PAGE_ID_MAX_BYTES: usize = 256;
/// Larger magnitudes cannot be held by an `i64` milli value.
const MILLI_MAGNITUDE_LIMIT: f64 = 9.0e18;
/// The highest overlap suppression a `repeated_anchor` layout may declare, of its anchor matches and
/// of its instance rectangles.
const MAX_SUPPRESS_IOU_MILLI: u16 = 999;

const LAYOUT_FIELDS: &[&str] = &[
    "id",
    "page_id",
    "kind",
    "anchor",
    "max_instances",
    "order",
    "suppress_iou_milli",
    LAYOUT_INSTANCE_SUPPRESS,
    "instance_rect",
    "click",
    "readable_band",
    "features",
    "slots",
    "unknown_identity",
    "sample_interval_ms",
    "shared_ocr",
    // Workflow #503 LIST-B.
    "identity_templates",
    // Workflow #503 LIST-D.
    LAYOUT_PROVIDER_EVALUATIONS,
    // Workflow #522 S4e.
    DISPLAY_ANCHOR_MEMBER,
];
const FIXED_SLOTS_FIELDS: &[&str] = &[
    "id",
    "page_id",
    "kind",
    "features",
    "slots",
    "unknown_identity",
    "sample_interval_ms",
    "shared_ocr",
    // Workflow #503 LIST-D.
    LAYOUT_PROVIDER_EVALUATIONS,
    // Workflow #522 S4e.
    DISPLAY_ANCHOR_MEMBER,
];
const REPEATED_ANCHOR_FIELDS: &[&str] = &[
    "id",
    "page_id",
    "kind",
    "anchor",
    "max_instances",
    "order",
    "suppress_iou_milli",
    LAYOUT_INSTANCE_SUPPRESS,
    "instance_rect",
    "click",
    "readable_band",
    "features",
    "unknown_identity",
    "sample_interval_ms",
    // Workflow #463 SEL-2L.
    "shared_ocr",
    // Workflow #503 LIST-B: the pools of its picture identity features.
    "identity_templates",
    // Workflow #503 LIST-D: its own budget of OCR and NN evaluations, as a `fixed_slots` layout's.
    LAYOUT_PROVIDER_EVALUATIONS,
    // Workflow #522 S4e: its display anchor, as a `fixed_slots` layout's.
    DISPLAY_ANCHOR_MEMBER,
];
/// Workflow #503 LIST-D (`package` revision 31; `contracts/candidate-projection.md`, "Budgets"):
/// the member of a layout of either kind that raises the OCR and NN evaluations one projection of
/// it may perform.
const LAYOUT_PROVIDER_EVALUATIONS: &str = "provider_evaluations";
/// Since 0.12.206 (`package` revision 60; `contracts/candidate-projection.md`, "Generation"): the
/// member of a `repeated_anchor` layout by which its instances are also suppressed by the overlap of
/// their instance rectangles.
const LAYOUT_INSTANCE_SUPPRESS: &str = "instance_suppress_iou_milli";
const FEATURE_FIELDS: &[&str] = &[
    "name",
    "value",
    "identity",
    "consensus",
    "integer",
    "target",
    "offset",
    // Workflow #503 LIST-B: where a picture identity of a `repeated_anchor` layout is scored.
    "region",
];
/// Workflow #503 LIST-B: the members of an entry of a layout's pool.
const POOL_ENTRY_FIELDS: &[&str] = &["id", "variant", "other", "target_id"];
/// Workflow #396 REC-8: the members of a layout's `shared_ocr`.
const SHARED_OCR_FIELDS: &[&str] = &[
    "region",
    "languages",
    "timeout_ms",
    "model_ref",
    "model_sha256",
    "blocks",
    "line_merge",
    // Workflow #428 CFL-2.
    "preprocess",
    // Workflow #463 SEL-GRID G2.
    "lines",
];
/// Workflow #463 SEL-GRID G2: the members of a shared read's `lines`, and (OCR-BAND, `package`
/// revision 42) its one optional member `band_height`.
const SHARED_OCR_LINES_FIELDS: &[&str] = &["max", "line_height", "band_height"];
/// The members of a shared read's `lines` it may leave out.
const SHARED_OCR_LINES_OPTIONAL: &[&str] = &["band_height"];
/// The longest OCR timeout a shared read declares, as for an OCR target.
const MAX_SHARED_OCR_TIMEOUT_MS: u64 = 60_000;
/// Workflow #506 S5: why a layout refuses an entry of an integer's `when_seen`
/// ([`CandidateLayout::misplaced_seen_feature`]): it names no `passed` feature declared before the
/// integer; (fix round 1) it names a check an earlier entry names; it names a check that reads the
/// integer's own target at the same place, the very text it would stand beside.
const SEEN_FEATURE_NOT_A_CHECK: &str = "a check that stands for a number is a passed feature of the same layout declared before the \
     integer";
const SEEN_FEATURE_REPEATED: &str = "a check that stands for a number is named by one entry only";
const SEEN_FEATURE_OWN_TARGET: &str =
    "a check that stands for a number reads another target than the integer's own text";

/// One candidate layout of the pack's top-level `candidate_layouts` (schema `0.7`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateLayout {
    pub id: String,
    /// The page the layout belongs to; the loader that holds the page set checks it with
    /// [`RecognitionPack::validate_candidate_layout_pages`].
    pub page_id: String,
    pub kind: CandidateLayoutKind,
    /// `repeated_anchor`: the template target whose accepted matches are the instances; its
    /// region is the search region, and its threshold and relative color check apply.
    #[serde(default)]
    pub anchor: Option<String>,
    /// `repeated_anchor`: 1..=64; more accepted matches fail the projection.
    #[serde(default)]
    pub max_instances: Option<u32>,
    /// `repeated_anchor`: how instance indexes are assigned.
    #[serde(default)]
    pub order: Option<CandidateOrder>,
    /// `repeated_anchor`: overlap suppression in milli, 0..=999; absent means 0, which
    /// suppresses any overlap.
    #[serde(default)]
    pub suppress_iou_milli: Option<u16>,
    /// Since 0.12.206 (`package` revision 60; `contracts/candidate-projection.md`, "Generation"):
    /// `repeated_anchor`: a second overlap suppression in milli, 0..=999, of the matches the first
    /// one leaves, over their instance rectangles (`instance_rect` placed at each match): for a
    /// narrow anchor, two matches of which on one object need not overlap. Absent, there is no such
    /// step; 0 suppresses any overlap of two instance rectangles.
    #[serde(default)]
    pub instance_suppress_iou_milli: Option<u16>,
    /// `repeated_anchor`: the instance rectangle, relative to the anchor match's top-left
    /// corner.
    #[serde(default)]
    pub instance_rect: Option<PackRect>,
    /// `repeated_anchor`: where an input may be sampled, relative to the anchor match's
    /// top-left corner.
    #[serde(default)]
    pub click: Option<PackRect>,
    /// `repeated_anchor`: the frame rectangle an instance must lie in to be actionable; absent
    /// means the whole frame.
    #[serde(default)]
    pub readable_band: Option<PackRect>,
    /// 1..=8 features, in declaration order.
    pub features: Vec<CandidateFeatureDeclaration>,
    /// `fixed_slots`: 1..=64 slots; slot `k` is the candidate with instance index `k`.
    #[serde(default)]
    pub slots: Vec<CandidateSlot>,
    #[serde(default)]
    pub unknown_identity: UnknownIdentityHandling,
    /// Required for multiple capture frames; one bounded interval between successive frames.
    #[serde(default)]
    pub sample_interval_ms: u16,
    /// `fixed_slots`, Workflow #396 REC-8, and (Workflow #463 SEL-2L) `repeated_anchor`: one
    /// detection read the OCR targets of the slots and features share.
    #[serde(default)]
    pub shared_ocr: Option<CandidateSharedOcr>,
    /// Workflow #503 LIST-B (`package` revision 29; `contracts/selection-graph.md`, "Rules";
    /// `contracts/business-identity-consensus.md`, "A layout's pool"): `repeated_anchor` only:
    /// the pool of each picture identity feature, by the feature's name, one for every instance
    /// (not by slot), 1..=[`crate::MAX_LAYOUT_IDENTITY_TEMPLATES`] entries.
    #[serde(default)]
    pub identity_templates: BTreeMap<String, Vec<CandidatePoolTemplate>>,
    /// Workflow #503 LIST-D (`package` revision 31; `contracts/candidate-projection.md`,
    /// "Budgets"): either kind: the most OCR and NN evaluations one projection of this layout may
    /// perform, 17..=[`CANDIDATE_PROJECTION_MAX_DECLARED_PROVIDER_EVALUATIONS`]; absent,
    /// [`CANDIDATE_PROJECTION_MAX_PROVIDER_EVALUATIONS`]. Every reader takes it through
    /// [`CandidateLayout::provider_evaluation_budget`].
    #[serde(default)]
    pub provider_evaluations: Option<u64>,
    /// Workflow #522 S4e (`package` 55; `contracts/display-adapter.md` sections 3, 4 and 8; the
    /// coordinator's rulings of 12-20 on anchored scans, item 1): either kind: the anchor the game
    /// moves the layout's boxes with on a display of another shape than the base (its slots'
    /// rectangles, its readable band, its shared read's rectangle), and the tracking area and the
    /// drags of every scan of it; absent means each is placed as before.
    #[serde(default)]
    pub display_anchor: Option<DisplayAnchor>,
}

/// Workflow #396 REC-8: one OCR detection read of a `fixed_slots` layout. Every OCR target its
/// slots or features read whose model and languages are the read's and whose region, as
/// resolved for the sample, lies inside the read's region takes its text from the read: the
/// blocks whose center lies in its region, in `(y, x)` order joined by line feeds, with the
/// lowest of their confidences. Each frame's read is one provider call of the projection.
/// Workflow #463 SEL-2L: of a `repeated_anchor` layout too, whose read covers its readable band:
/// there every such target of an actionable instance takes its text from the read, its region
/// placed at the instance, by the same rules.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateSharedOcr {
    /// A rectangle or `full_frame`, inside the frame.
    pub region: PackRegion,
    pub languages: Vec<String>,
    pub timeout_ms: u64,
    pub model_ref: String,
    pub model_sha256: String,
    /// `detect` only.
    pub blocks: OcrLocateBlocks,
    /// Required with `detect`.
    #[serde(default)]
    pub line_merge: Option<OcrLocateLineMerge>,
    /// Workflow #428 CFL-2: the chain the read's region passes, pixel by pixel only (no `otsu`);
    /// absent means the frame itself.
    #[serde(default)]
    pub preprocess: Option<OcrPreprocess>,
    /// Workflow #463 SEL-GRID G2 (`contracts/selection-graph.md`, "The lines of a name box"): the
    /// lines the read's name boxes hold. With them the provider cuts a served block too tall for
    /// one line into its lines before it recognizes it, and does not read one lower than half a
    /// line; absent, every block is read as before.
    #[serde(default)]
    pub lines: Option<CandidateSharedLines>,
}

/// Workflow #463 SEL-GRID G2: a shared read's `lines`: its name boxes hold at most `max` lines (1 to
/// 3) of `line_height` pixels of the package's base (at least 8). OCR-BAND (`package` revision 42;
/// `contracts/selection-graph.md`, "A band of one line"): `band_height`, in the same pixels (8 to
/// `line_height`), the middle rows of a served block of one line taller than it that the provider
/// recognizes of it; absent, every block is read as without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateSharedLines {
    pub max: u8,
    pub line_height: u32,
    #[serde(default)]
    pub band_height: Option<u32>,
}

impl CandidateSharedOcr {
    /// Workflow #463 SEL-GRID G2: the read's lines as the provider is given them: the declared
    /// line height, in the package's base, is in the picture the provider is given, which is the
    /// base (every frame is brought to it before recognition) or a chain's processed region of it
    /// (moved, never scaled), as the name boxes are; so is (OCR-BAND) the declared band.
    fn provider_lines(&self) -> Option<crate::OcrProviderLines> {
        self.lines.map(|lines| crate::OcrProviderLines {
            max: lines.max,
            line_height: lines.line_height,
            band_height: lines.band_height,
        })
    }

    /// Whether the read gives `target` its text: an OCR target without `locate` whose model,
    /// languages and (Workflow #428 CFL-2) chain are the read's, both without a chain or with
    /// equal chains. Its region decides whether it lies inside the read.
    fn reads_text_of(&self, target: &OcrTarget) -> bool {
        self.would_read_text_of(target) && target.preprocess == self.preprocess
    }

    /// Workflow #428 CFL-2: whether the read would give `target` its text if their chains were
    /// equal: an OCR target without `locate` whose model and languages are the read's.
    fn would_read_text_of(&self, target: &OcrTarget) -> bool {
        target.locate.is_none()
            && target.model_ref == self.model_ref
            && target.model_sha256 == self.model_sha256
            && target.languages == self.languages
    }

    /// The provider request's block mode: the detector, with the declared line merge.
    fn provider_blocks(&self) -> OcrProviderBlocks {
        OcrProviderBlocks::Detect {
            line_merge_gap_factor: match self.line_merge {
                Some(OcrLocateLineMerge::Factor(factor)) => Some(factor.gap_factor),
                _ => None,
            },
        }
    }

    /// The read's rectangle in `coordinate_space`; `None` for a region that is neither a
    /// rectangle nor `full_frame`, and for `full_frame` without a coordinate space.
    fn rect(&self, coordinate_space: Option<PackCoordinateSpace>) -> Option<PackRect> {
        match &self.region {
            PackRegion::Rect(rect) => Some(*rect),
            PackRegion::Keyword(value) if value == "full_frame" => coordinate_space.map(space_rect),
            _ => None,
        }
    }

    /// Workflow #463 SEL-2L: whether the read covers `band`, a `repeated_anchor` layout's
    /// readable band, or the whole of `coordinate_space` when the layout declares none:
    /// `full_frame`, or a rectangle that holds it.
    fn covers_band(
        &self,
        band: Option<PackRect>,
        coordinate_space: Option<PackCoordinateSpace>,
    ) -> bool {
        match &self.region {
            PackRegion::Keyword(value) if value == "full_frame" => true,
            PackRegion::Rect(rect) => band
                .or_else(|| coordinate_space.map(space_rect))
                .is_some_and(|band| rect_is_within(band, *rect)),
            _ => false,
        }
    }
}

/// The whole coordinate space as a rectangle.
fn space_rect(space: PackCoordinateSpace) -> PackRect {
    PackRect {
        x: 0,
        y: 0,
        width: i32::try_from(space.width).unwrap_or(i32::MAX),
        height: i32::try_from(space.height).unwrap_or(i32::MAX),
    }
}

/// One frame's shared read: its blocks in the sorted order, each block's index in the provider's
/// order, and the PP-OCR reports, which go with the first target the read serves. Workflow #428
/// CFL-2: also its rectangle, the detector's count, and with a chain its evidence and processed
/// region, from which each served target's evidence is counted. Workflow #463 SEL-GRID G1: and the
/// name boxes it was sent, in frame coordinates (empty: none, every detected block recognized).
/// Workflow #463 SEL-GRID G2: with `lines`, each cut block carries its strips, and the served
/// blocks below the floor, not read, are kept in frame coordinates.
#[derive(Debug, Clone)]
pub(crate) struct SharedTextRead {
    blocks: Vec<crate::OcrTextEvidence>,
    source_order: Vec<usize>,
    diagnostics: actingcommand_contract::PpocrDiagnostics,
    rect: PackRect,
    detection: Option<crate::OcrProviderDetection>,
    preprocess: Option<OcrPreprocessEvidence>,
    processed: Option<std::sync::Arc<Vec<u8>>>,
    name_boxes: Vec<PackRect>,
    below_floor: Vec<PackRect>,
}

/// Workflow #463 SEL-GRID G2: what a read with lines answered beside its blocks: the lines it was
/// given, each block's strips in the provider's order of its blocks, and the served blocks below
/// the floor.
struct ReadCuts {
    lines: crate::OcrProviderLines,
    strips: Vec<Vec<crate::OcrProviderTextBlock>>,
    below_floor: Vec<PackRect>,
}

impl ReadCuts {
    /// The strips and the blocks below the floor in frame coordinates, as `hand_over` moves a
    /// block back ([`crate::ocr_preprocess::OcrHandOver::restored`]).
    fn restored(
        self,
        hand_over: &crate::ocr_preprocess::OcrHandOver<'_>,
    ) -> RecognitionPackResult<Self> {
        let strips = self
            .strips
            .into_iter()
            .map(|cut| {
                cut.into_iter()
                    .map(|strip| {
                        Ok(crate::OcrProviderTextBlock {
                            rect: hand_over.restored(strip.rect)?,
                            ..strip
                        })
                    })
                    .collect::<RecognitionPackResult<Vec<_>>>()
            })
            .collect::<RecognitionPackResult<Vec<_>>>()?;
        let below_floor = self
            .below_floor
            .into_iter()
            .map(|rect| hand_over.restored(rect))
            .collect::<RecognitionPackResult<Vec<_>>>()?;
        Ok(Self {
            lines: self.lines,
            strips,
            below_floor,
        })
    }

    /// Gives each cut block of `ocr` (its blocks sorted, `block_source_order` their places in the
    /// provider's answer) its strips, and returns the blocks below the floor. A cut block's text
    /// and confidence are its strips' by the one join and the one lowest confidence of a name box
    /// ([`joined_text`], [`lowest_confidence`]): a block whose text or confidence is not, a strip
    /// outside its block or before the strip above it, more strips than the lines, strips for
    /// another number of blocks, or a block below the floor outside the read's rectangle `rect`
    /// is the provider's invalid response.
    fn apply(
        self,
        ocr: &mut crate::ValidatedOcrResult,
        rect: PackRect,
    ) -> RecognitionPackResult<Vec<PackRect>> {
        if self.strips.len() != ocr.blocks.len() {
            return Err(crate::invalid_provider_response(format!(
                "OCR read with lines answered the strips of {} blocks for {} blocks",
                self.strips.len(),
                ocr.blocks.len()
            )));
        }
        let mut strips = self.strips.into_iter().map(Some).collect::<Vec<_>>();
        for (block, source) in ocr.blocks.iter_mut().zip(&ocr.block_source_order) {
            let cut = strips
                .get_mut(*source)
                .and_then(Option::take)
                .ok_or_else(|| {
                    crate::invalid_provider_response(format!(
                        "OCR block[{source}] of a read with lines has no strips of its own"
                    ))
                })?;
            if cut.is_empty() {
                continue;
            }
            let ordered = cut.windows(2).all(|pair| {
                i64::from(pair[0].rect.y) + i64::from(pair[0].rect.height)
                    <= i64::from(pair[1].rect.y)
            });
            if cut.len() > usize::from(self.lines.max)
                || !ordered
                || cut
                    .iter()
                    .any(|strip| !rect_is_within(strip.rect, block.rect))
            {
                return Err(crate::invalid_provider_response(format!(
                    "OCR block[{source}] holds strips outside it, out of order or more than {} lines",
                    self.lines.max
                )));
            }
            let text = joined_text(
                &cut.iter()
                    .map(|strip| strip.text.as_str())
                    .collect::<Vec<_>>(),
            );
            let confidence = lowest_confidence(cut.iter().map(|strip| strip.confidence));
            if text != block.text || confidence != block.confidence {
                return Err(crate::invalid_provider_response(format!(
                    "OCR block[{source}] is not the text and confidence of its strips"
                )));
            }
            block.strips = cut
                .into_iter()
                .map(|strip| crate::OcrStripEvidence {
                    text: strip.text,
                    rect: strip.rect,
                    confidence: strip.confidence,
                })
                .collect();
        }
        if self
            .below_floor
            .iter()
            .any(|floor| !rect_is_within(*floor, rect))
        {
            return Err(crate::invalid_provider_response(
                "OCR block below the floor lies outside the shared read",
            ));
        }
        Ok(self.below_floor)
    }
}

/// Workflow #463 SEL-GRID G1: a frame's shared read as a layout makes it: the read, the layout's
/// kind, and the name boxes the read serves on the frame, placed before its first call
/// ([`SceneEvaluation::served_name_boxes`]); `None` sends the provider no box, so that it
/// recognizes every detected block, as every shared read did before G1.
#[derive(Clone, Copy)]
struct SharedReadPlan<'p> {
    shared: &'p CandidateSharedOcr,
    kind: CandidateLayoutKind,
    name_boxes: Option<&'p [PackRect]>,
}

/// Workflow #463 SEL-GRID G1: a target a frame's shared read serves, as
/// [`SceneEvaluation::shared_target`] places it: the OCR target placed and sampled, the region it
/// takes its blocks from and that region's evidence, and the read's rectangle.
struct SharedTarget {
    target: OcrTarget,
    region: PackRect,
    region_evidence: actingcommand_contract::OcrRegionEvidence,
    shared_rect: PackRect,
}

/// How a `repeated_anchor` layout numbers its instances: `top_to_bottom` by (`y`, `x`),
/// `left_to_right` by (`x`, `y`) of the anchor match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateOrder {
    TopToBottom,
    LeftToRight,
}

/// The result of [`SceneEvaluation::evaluate_target_all`].
#[derive(Debug, Clone, PartialEq)]
pub enum TargetSearch {
    /// Every accepted match after overlap suppression, in acceptance order: score descending,
    /// then the earlier declared factor, then `y`, then `x`.
    Complete(Vec<TemplateEvaluation>),
    /// The search reached its time limit, while it scored, ordered or suppressed; nothing
    /// partial is returned. `found` counts the positions that had passed the threshold and the
    /// relative color check by then.
    Incomplete { found: usize, timeout_ms: u64 },
}

/// Only explicit resource opt-in allows ranking an unknown identity on fresh attributes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownIdentityHandling {
    #[default]
    Reject,
    ReadableAttributes,
}

/// One declared feature: its name and which value of its target it carries.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateFeatureDeclaration {
    pub name: String,
    pub value: CandidateFeatureValue,
    #[serde(default)]
    pub identity: Option<CandidateIdentityDeclaration>,
    #[serde(default)]
    pub consensus: Option<CandidateConsensus>,
    #[serde(default)]
    pub integer: Option<CandidateIntegerDeclaration>,
    /// The target this feature reads at `offset` from each instance's origin: the anchor
    /// match's top-left corner, or a slot rectangle's origin. The region keeps the target's own
    /// size. Declared with `offset`, and then never mapped by a slot.
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub offset: Option<PackPoint>,
    /// Workflow #503 LIST-B (`package` revision 29): a picture identity feature of a
    /// `repeated_anchor` layout only: the rectangle, relative to its instance's origin, in which
    /// each picture of the layout's pool for the feature is scored. Its corner moves with the
    /// instance as an `offset` does (scaled by the factor the anchor matched at), its size is
    /// kept, and a sample's jitter shifts it.
    #[serde(default)]
    pub region: Option<PackRect>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateIntegerDeclaration {
    pub min: u64,
    pub max: u64,
    #[serde(default)]
    pub format: actingcommand_contract::OcrUnsignedIntegerFormat,
    /// Workflow #411 B2: which part of a `current_capacity` text the feature reads, as a value
    /// test side's `part`; without it, the current (left-hand) part. Declared only with
    /// `current_capacity`.
    #[serde(default)]
    pub part: Option<ValueTestPart>,
    pub minimum_confidence_milli: u16,
    /// Workflow #506 S5 (register §1.571; `package` revision 35): the number's dictionary, the
    /// one a reading mark's value declares (its `words` first), applied after the trim and before
    /// the parser. Absent, the text is parsed as before.
    #[serde(default)]
    pub dictionary: Option<actingcommand_contract::IntegerDictionary>,
    /// Workflow #506 S5: 1..=4 checks of the same card that stand for a number, each a `passed`
    /// feature of the layout declared before this one, judged in their order before the text is
    /// read. Absent, the text is read as before.
    #[serde(default)]
    pub when_seen: Option<Vec<CandidateSeenFeature>>,
}

/// Workflow #506 S5 (register §1.571): one entry of an `ocr_integer` feature's `when_seen`: a
/// `passed` feature of the same layout, by its name, and the number the feature is on a card whose
/// check passed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateSeenFeature {
    pub feature: String,
    pub value: u64,
}

impl CandidateIntegerDeclaration {
    /// The declaration's own rules; (Workflow #506 S5) its dictionary's
    /// (`IntegerDictionary::refused_member`, `IntegerDictionary::refused_beside`) and the bounds
    /// of its `when_seen`. Which feature an entry names is the layout's rule
    /// ([`CandidateLayout::misplaced_seen_feature`]).
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.min > self.max
            || self.max > actingcommand_contract::MAX_RESOURCE_READING_VALUE
            || !(1..=1000).contains(&self.minimum_confidence_milli)
        {
            Err("invalid OCR integer bounds or confidence")
        } else if self.part.is_some()
            && self.format != actingcommand_contract::OcrUnsignedIntegerFormat::CurrentCapacity
        {
            Err("part is declared only with format current_capacity")
        } else if self
            .dictionary
            .as_ref()
            .is_some_and(|dictionary| dictionary.refused_member().is_some())
        {
            Err(
                "a dictionary declares 1..=32 confusions of one character to one ASCII digit, \
                 none repeated, affixes of 1..=64 bytes, digits within 1..=20 and 1..=16 words of \
                 1..=64 bytes, none repeated and none with a blank at either end",
            )
        } else if self.dictionary.as_ref().is_some_and(|dictionary| {
            dictionary
                .refused_beside(self.format, (self.min, self.max))
                .is_some()
        }) {
            Err(
                "a word stands for a number within min..=max, its text one the format does not \
                 read as a number, never beside format current_capacity or clock_hms",
            )
        } else if self.when_seen.as_deref().is_some_and(|seen| {
            !(1..=actingcommand_contract::MAX_WHEN_SEEN).contains(&seen.len())
                || !self.format.admits_stand_in()
                || seen
                    .iter()
                    .any(|entry| !(self.min..=self.max).contains(&entry.value))
        }) {
            Err(
                "when_seen names 1..=4 checks, each for a number within min..=max, never beside \
                 format current_capacity or clock_hms",
            )
        } else {
            Ok(())
        }
    }

    /// Parses an already-trimmed text: (Workflow #506 S5) a declared word first, its number
    /// checked against `min..=max`; else the declared dictionary, then the declared part, checked
    /// against `min..=max`.
    fn parse(&self, text: &str) -> Result<u64, actingcommand_contract::OcrFieldReason> {
        if let Some(value) = self
            .dictionary
            .as_ref()
            .and_then(|dictionary| dictionary.word_value(text))
        {
            return if (self.min..=self.max).contains(&value) {
                Ok(value)
            } else {
                Err(actingcommand_contract::OcrFieldReason::OutOfRange)
            };
        }
        let text = match &self.dictionary {
            Some(dictionary) => dictionary.apply(text)?,
            None => std::borrow::Cow::Borrowed(text),
        };
        match self.part {
            Some(ValueTestPart::Capacity) => {
                let capacity = self
                    .format
                    .parse_parts(&text)?
                    .capacity
                    .ok_or(actingcommand_contract::OcrFieldReason::InvalidInteger)?;
                if (self.min..=self.max).contains(&capacity) {
                    Ok(capacity)
                } else {
                    Err(actingcommand_contract::OcrFieldReason::OutOfRange)
                }
            }
            Some(ValueTestPart::Current) | None => self.format.parse(&text, self.min, self.max),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateFeatureValue {
    /// The target's verdict, a boolean, for every evaluable target kind.
    Passed,
    /// The target's measure in integer milli, for every evaluable kind except composite.
    MeasureMilli,
    Identity,
    OcrInteger,
    /// Workflow #404 FS-2: a `repeated_anchor` instance's own anchor match score in integer
    /// milli, rounded down; it reads no target and takes no offset. `package` revision 7
    /// (`contracts/component-interfaces.md`).
    AnchorMilli,
}

/// One slot of a `fixed_slots` layout.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CandidateSlot {
    pub rect: PackRect,
    pub click: PackRect,
    /// Feature name to the ID of the existing target the feature reads in this slot. A
    /// declared feature without an entry is absent from this slot's candidate.
    pub targets: BTreeMap<String, String>,
    #[serde(default)]
    pub identity_templates: BTreeMap<String, Vec<CandidateIdentityTemplate>>,
}

/// Why no candidate projection was produced. Nothing is truncated or defaulted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateProjectionFailure {
    code: Code,
    item: &'static str,
    detail: String,
    cause: Option<Box<RecognitionPackError>>,
}

impl CandidateProjectionFailure {
    pub fn recording_failed(detail: impl Into<String>) -> Self {
        Self::new(
            RecognitionPackCode::CandidateSampleRecordFailed.code(),
            "recognition_evidence",
            detail,
        )
    }

    fn new(code: Code, item: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            item,
            detail: detail.into(),
            cause: None,
        }
    }

    fn feature(target_id: &str, error: RecognitionPackError) -> Self {
        let code = if error.code() == RecognitionPackErrorCode::VisionProviderMissing {
            CANDIDATE_FEATURE_PROVIDER_MISSING
        } else {
            CANDIDATE_FEATURE_FAILED
        };
        Self {
            code,
            item: "features",
            detail: format!(
                "target '{target_id}' failed with {:?}: {}",
                error.code(),
                error.message()
            ),
            cause: Some(Box::new(error)),
        }
    }

    /// Workflow #522 S4e (`contracts/display-adapter.md` section 8, "Scans"; the coordinator's
    /// rulings of 12-20 on anchored scans, item 4): a layout a box of which, placed with the anchor
    /// the layout declares, does not fit the scene, `refused` being that placement's refusal: the
    /// failure keeps the refusal's own registered code (`display_map_unresolved`) and the refusal as
    /// its cause, whose outcome holds the values, so a caller reports the code with them.
    fn unplaced_layout(refused: RecognitionPackError) -> Self {
        let code = refused
            .outcome()
            .and_then(|outcome| outcome.code().registered())
            .unwrap_or(INVALID_CANDIDATE_PROJECTION);
        Self {
            code,
            item: "layout_id",
            detail: refused.message().to_owned(),
            cause: Some(Box::new(refused)),
        }
    }

    /// `candidate_search_incomplete`: the anchor search ran out of time.
    fn search_incomplete(found: usize, timeout_ms: u64) -> Self {
        Self::new(
            RecognitionPackCode::CandidateSearchIncomplete.code(),
            "anchor",
            format!(
                "stage={} timeout_ms={timeout_ms} count={found}",
                RecognitionPackLocation::CandidateSearchRepeatedAnchor.as_str()
            ),
        )
    }

    fn unmeasurable(evaluation: &TargetEvaluation, reason: &str) -> Self {
        Self::new(
            CANDIDATE_FEATURE_FAILED,
            "features",
            format!(
                "target '{}' of kind {:?} {reason}",
                evaluation.id, evaluation.kind
            ),
        )
    }

    /// `candidate_projection_budget_exceeded`, `invalid_candidate_projection`,
    /// `invalid_candidate_id`, [`CANDIDATE_LAYOUT_UNKNOWN`], [`CANDIDATE_FEATURE_FAILED`],
    /// [`CANDIDATE_FEATURE_PROVIDER_MISSING`] or `candidate_search_incomplete`; Workflow #522 S4e:
    /// or the refusal's own code of a layout whose anchored box does not fit the scene, its cause
    /// holding the refusal's outcome.
    pub const fn code(&self) -> Code {
        self.code
    }

    /// The budget item or field the failure concerns, e.g. `candidates` or `features`.
    pub const fn item(&self) -> &'static str {
        self.item
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// The recognition error behind a feature failure, with its PP-OCR reports and region.
    pub fn cause(&self) -> Option<&RecognitionPackError> {
        self.cause.as_deref()
    }

    /// SCAN-MEASURED (`contracts/business-identity-consensus.md`, the select step's budget): when
    /// the projection ended because a read's time gate refused it before it started, which of the
    /// two refusals ([`RecognitionPackError::sample_time_refusal`] of its cause). Such a failure
    /// keeps [`CANDIDATE_FEATURE_FAILED`] here; the select step's caller reports it by its time
    /// codes. `None` for every other failure.
    pub fn sample_time_refusal(&self) -> Option<SampleTimeRefusal> {
        self.cause
            .as_deref()
            .and_then(RecognitionPackError::sample_time_refusal)
    }
}

impl From<CandidateProjectionError> for CandidateProjectionFailure {
    fn from(error: CandidateProjectionError) -> Self {
        Self::new(error.code(), error.item(), error.detail())
    }
}

impl fmt::Display for CandidateProjectionFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} at {}: {}", self.code, self.item, self.detail)
    }
}

impl std::error::Error for CandidateProjectionFailure {}

impl RecognitionEvaluator {
    /// The declared candidate layout with this ID.
    pub fn candidate_layout(&self, layout_id: &str) -> Option<&CandidateLayout> {
        self.pack
            .candidate_layouts
            .iter()
            .find(|layout| layout.id == layout_id)
    }
}

impl RecognitionPack {
    /// The load-site check of `page_id`: every candidate layout names a page of the package's
    /// page set. The pack carries no pages, so the loader that holds both runs this after the
    /// page set is validated against the pack.
    pub fn validate_candidate_layout_pages(
        &self,
        is_declared_page: impl Fn(&str) -> bool,
    ) -> RecognitionPackResult<()> {
        for (index, layout) in self.candidate_layouts.iter().enumerate() {
            if !is_declared_page(&layout.page_id) {
                let pointer = format!("/candidate_layouts/{index}/page_id");
                return Err(declaration(
                    pointer.clone(),
                    ResourceDeclarationReason::InvalidValue,
                    format!(
                        "{pointer}: candidate layout '{}' names page '{}', which the page set does not declare",
                        layout.id, layout.page_id
                    ),
                ));
            }
        }
        Ok(())
    }
}

impl SceneEvaluation<'_> {
    /// The candidate set the declared layout `layout_id` yields on this scene.
    ///
    /// Slot `k` becomes candidate `{layout_id}#{k:02}`, actionable, with the slot's rectangles.
    /// A `repeated_anchor` layout enumerates the anchor's matches instead: the `k`-th match in
    /// the declared order becomes candidate `{layout_id}#{k:02}`, actionable only when its
    /// rectangle and click lie inside the readable band, and only an actionable instance has
    /// its features evaluated. Each feature reads its target's verdict (`passed`) or measure
    /// (`measure_milli`); each distinct target is evaluated once per projection, a template
    /// through the scene's template cache, and a target read at an offset once per instance.
    /// The candidate, feature and provider-evaluation budgets are checked before any feature is
    /// evaluated. Any evaluation error fails the whole projection; a measure or confidence the
    /// backend does not give is absent.
    pub fn project_candidates(
        &self,
        layout_id: &str,
    ) -> Result<CandidateProjection, CandidateProjectionFailure> {
        self.project_candidates_placed(layout_id)
            .map(|(projection, _)| projection)
    }

    /// Workflow #404 FS-3: [`Self::project_candidates`] with each candidate's origin, in
    /// candidate order: the top-left corner of a `repeated_anchor` instance's anchor match, or a
    /// slot rectangle's origin. The origins are not part of the projection: they enter no hash
    /// and no record.
    pub fn project_candidates_placed(
        &self,
        layout_id: &str,
    ) -> Result<(CandidateProjection, Vec<PackPoint>), CandidateProjectionFailure> {
        self.project_candidates_placed_with_samples(layout_id, &[self.scene], &mut |_, _, _, _| {
            Ok(())
        })
    }

    /// The supplied scenes are one observation transaction, oldest first. A caller incapable
    /// of supplying the declared frame set gets an explicit refusal before any recognition.
    /// The callback records each actual backend result (including an error) before it is used.
    pub fn project_candidates_with_samples(
        &self,
        layout_id: &str,
        scenes: &[&crate::Scene],
        record: &mut impl FnMut(
            &str,
            &RecognitionPackResult<TargetEvaluation>,
            Instant,
            Instant,
        ) -> Result<(), CandidateProjectionFailure>,
    ) -> Result<CandidateProjection, CandidateProjectionFailure> {
        self.project_candidates_placed_with_samples(layout_id, scenes, record)
            .map(|(projection, _)| projection)
    }

    /// Workflow #404 FS-3: [`Self::project_candidates_with_samples`] with each candidate's
    /// origin, as [`Self::project_candidates_placed`] gives it; a `repeated_anchor` instance's
    /// origin is its match on this context's scene, the one its instances are enumerated on.
    pub fn project_candidates_placed_with_samples(
        &self,
        layout_id: &str,
        scenes: &[&crate::Scene],
        record: &mut impl FnMut(
            &str,
            &RecognitionPackResult<TargetEvaluation>,
            Instant,
            Instant,
        ) -> Result<(), CandidateProjectionFailure>,
    ) -> Result<(CandidateProjection, Vec<PackPoint>), CandidateProjectionFailure> {
        self.project_candidates_judged_with_samples(layout_id, scenes, record)
            .map(|(projection, origins, _)| (projection, origins))
    }

    /// Workflow #503 LIST-B (`contracts/candidate-projection.md`, "Generation"; `contracts/
    /// business-identity-consensus.md`, "A layout's pool"): [`Self::project_candidates_placed_with_
    /// samples`], and beside the projection what the identity mapping judged of each read of a
    /// `repeated_anchor` layout's picture pool, with the pool's evaluations in aggregate
    /// ([`CandidatePoolJudgements`]). The projection is the same one; the judgements enter no hash
    /// and no record. Every other projection of this layout drops them.
    pub fn project_candidates_judged_with_samples(
        &self,
        layout_id: &str,
        scenes: &[&crate::Scene],
        record: &mut impl FnMut(
            &str,
            &RecognitionPackResult<TargetEvaluation>,
            Instant,
            Instant,
        ) -> Result<(), CandidateProjectionFailure>,
    ) -> Result<JudgedProjection, CandidateProjectionFailure> {
        let mut judged = CandidatePoolJudgements::default();
        let (projection, origins) =
            self.project_reading(layout_id, scenes, record, None, &mut judged)?;
        Ok((projection, origins, judged))
    }

    /// Workflow #503 LIST-B: [`Self::project_candidates_placed`] with what the identity mapping
    /// judged of each read of a layout's picture pool ([`Self::project_candidates_judged_with_
    /// samples`] on this context's scene, recording nothing).
    pub fn project_candidates_judged(
        &self,
        layout_id: &str,
    ) -> Result<JudgedProjection, CandidateProjectionFailure> {
        self.project_candidates_judged_with_samples(layout_id, &[self.scene], &mut |_, _, _, _| {
            Ok(())
        })
    }

    /// Workflow #463 SEL-GRID G2 (`contracts/lab-recording.md`, the refusal `select_name_unread`):
    /// [`Self::project_candidates`] on this context's scene, and beside the projection what the
    /// OCR read of each actionable instance's identity feature saw ([`CandidateNameRead`]), in the
    /// order the projection reads them. The projection is the same one, byte for byte; the reads
    /// enter no hash and no record. Since 0.12.206 also how many anchor matches the layout's
    /// `instance_suppress_iou_milli` took out ([`CandidatePoolJudgements::suppressed_instances`]).
    pub fn project_candidates_read(
        &self,
        layout_id: &str,
    ) -> Result<
        (CandidateProjection, Vec<CandidateNameRead>, Option<usize>),
        CandidateProjectionFailure,
    > {
        let mut reads = Vec::new();
        let mut judged = CandidatePoolJudgements::default();
        let (projection, _) = self.project_reading(
            layout_id,
            &[self.scene],
            &mut |_, _, _, _| Ok(()),
            Some(&mut reads),
            &mut judged,
        )?;
        Ok((projection, reads, judged.suppressed_instances()))
    }

    /// [`Self::project_candidates_placed_with_samples`], and (Workflow #463 SEL-GRID G2) into
    /// `reads`, when given, what the OCR read of each actionable instance's identity feature saw.
    /// Only the Lab's dry run gives it ([`Self::project_candidates_read`]); every other projection
    /// passes `None` and makes no name read, maps no cause and copies nothing. Workflow #503
    /// LIST-B: into `judged`, what the mapping judged of each read of a layout's picture pool.
    fn project_reading(
        &self,
        layout_id: &str,
        scenes: &[&crate::Scene],
        record: &mut impl FnMut(
            &str,
            &RecognitionPackResult<TargetEvaluation>,
            Instant,
            Instant,
        ) -> Result<(), CandidateProjectionFailure>,
        mut reads: Option<&mut Vec<CandidateNameRead>>,
        judged: &mut CandidatePoolJudgements,
    ) -> Result<(CandidateProjection, Vec<PackPoint>), CandidateProjectionFailure> {
        let evaluator: &RecognitionEvaluator = &self.evaluator;
        let layout = evaluator.candidate_layout(layout_id).ok_or_else(|| {
            CandidateProjectionFailure::new(
                CANDIDATE_LAYOUT_UNKNOWN,
                "layout_id",
                format!("the recognition pack declares no candidate layout '{layout_id}'"),
            )
        })?;
        // Workflow #522 S4e: a layout a box of which, placed with the anchor it declares, does not
        // fit this copy's scene projects nothing there; it answers that placement's refusal before
        // any recognition.
        if let Some(refused) = evaluator.unplaced_layout_refusal(layout_id) {
            return Err(CandidateProjectionFailure::unplaced_layout(refused.clone()));
        }
        if scenes.len() != layout.required_frames() || scenes.is_empty() || scenes.len() > 5 {
            return Err(CandidateProjectionFailure::new(
                RecognitionPackCode::CandidateSamplesUnavailable.code(),
                "frames",
                format!(
                    "layout '{layout_id}' requires {} frames, got {}",
                    layout.required_frames(),
                    scenes.len()
                ),
            ));
        }
        for scene in scenes {
            if scene.width() != self.scene.width() || scene.height() != self.scene.height() {
                return Err(CandidateProjectionFailure::new(
                    RecognitionPackCode::CandidateSampleGeometryChanged.code(),
                    "frame",
                    "sample geometry differs within this transaction",
                ));
            }
            evaluator
                .validate_coordinate_space(scene)
                .map_err(|error| CandidateProjectionFailure::feature(layout_id, error))?;
        }
        if scenes.iter().enumerate().any(|(index, scene)| {
            scenes[..index]
                .iter()
                .any(|prior| std::ptr::eq(*prior, *scene))
        }) {
            return Err(CandidateProjectionFailure::new(
                RecognitionPackCode::CandidateSamplesUnavailable.code(),
                "frames",
                "frame references must name distinct captures",
            ));
        }
        evaluator
            .validate_coordinate_space(self.scene)
            .map_err(|error| {
                CandidateProjectionFailure::new(
                    INVALID_CANDIDATE_PROJECTION,
                    "frame",
                    error.message(),
                )
            })?;
        if layout.slots.len() > CANDIDATE_PROJECTION_MAX_CANDIDATES {
            return Err(CandidateProjectionError::budget_exceeded(
                "candidates",
                format!(
                    "layout '{layout_id}' declares {} slots above the {CANDIDATE_PROJECTION_MAX_CANDIDATES}-candidate budget",
                    layout.slots.len()
                ),
            )
            .into());
        }
        if layout.features.len() > CANDIDATE_PROJECTION_MAX_FEATURES {
            return Err(CandidateProjectionError::budget_exceeded(
                "features",
                format!(
                    "layout '{layout_id}' declares {} features above the {CANDIDATE_PROJECTION_MAX_FEATURES}-feature budget",
                    layout.features.len()
                ),
            )
            .into());
        }
        let provider = provider_evaluations(
            layout,
            evaluator.pack.defaults.match_metric,
            evaluator.pack.coordinate_space,
            |target_id| evaluator.target(target_id).ok(),
        );
        // Workflow #503 LIST-D: the layout's own budget, else the contract's.
        let budget = layout.provider_evaluation_budget();
        let one = provider.for_instances(1);
        if one > budget {
            return Err(CandidateProjectionError::budget_exceeded(
                "provider_evaluations",
                format!(
                    "layout '{layout_id}' needs {one} OCR and NN evaluations above the {budget}-evaluation budget"
                ),
            )
            .into());
        }

        let frame = CandidateFrame {
            width: self.scene.width(),
            height: self.scene.height(),
        };
        let contexts = scenes
            .iter()
            .map(|scene| {
                let mut context = evaluator.scene_context(scene);
                context.sample_deadline = self.sample_deadline;
                context
            })
            .collect::<Vec<_>>();
        let frame_hashes = (layout.has_consensus()
            || layout
                .features
                .iter()
                .any(|feature| feature.identity.is_some() || feature.integer.is_some()))
        .then(|| {
            scenes
                .iter()
                .map(|scene| format!("{:x}", Sha256::digest(scene.rgb8_pixels())))
                .collect::<Vec<_>>()
        });
        let instances = match layout.kind {
            CandidateLayoutKind::FixedSlots => layout
                .slots
                .iter()
                .map(|slot| LayoutInstance {
                    rect: candidate_rect(slot.rect),
                    click: candidate_rect(slot.click),
                    actionable: true,
                    origin: PackPoint {
                        x: slot.rect.x,
                        y: slot.rect.y,
                    },
                    slot: Some(slot),
                    scale_milli: actingcommand_recognition::resample::SCALE_IDENTITY_MILLI,
                    anchor_milli: None,
                })
                .collect::<Vec<_>>(),
            CandidateLayoutKind::RepeatedAnchor => {
                let instances = self.anchor_instances(layout, judged)?;
                // `provider` counts one instance's own evaluations, which each actionable instance
                // repeats; Workflow #463 SEL-2L: the shared read is called once a frame, whatever
                // the instances.
                let needed = provider.for_instances(
                    instances
                        .iter()
                        .filter(|instance| instance.actionable)
                        .count(),
                );
                if needed > budget {
                    return Err(CandidateProjectionError::budget_exceeded(
                        "provider_evaluations",
                        format!("layout_id={layout_id} count={needed} limit_count={budget}"),
                    )
                    .into());
                }
                instances
            }
        };
        let mut evaluations = BTreeMap::<SampleKey, TargetEvaluation>::new();
        // Workflow #396 REC-8: the layout's shared read, once per frame.
        let mut shared_reads = BTreeMap::<u8, RecognitionPackResult<SharedTextRead>>::new();
        // Workflow #463 SEL-GRID G1: before any read, the name boxes each frame's read serves; a
        // region depends on its frame alone, so each frame's context places them.
        let name_boxes = match &layout.shared_ocr {
            None => Vec::new(),
            Some(shared) => contexts
                .iter()
                .zip(0_u8..)
                .map(|(context, frame)| {
                    context.served_name_boxes(layout, shared, &instances, frame)
                })
                .collect::<Vec<_>>(),
        };
        let mut evidence = Vec::new();
        let mut candidates = Vec::with_capacity(instances.len());
        for (index, instance) in instances.iter().enumerate() {
            let instance_index = u32::try_from(index).map_err(|_| {
                CandidateProjectionError::budget_exceeded(
                    "candidates",
                    format!("slot {index} has no instance index"),
                )
            })?;
            let mut features = CandidateFeatureMap::new();
            // An instance that is not actionable carries no features.
            for feature in layout.features.iter().filter(|_| instance.actionable) {
                // Workflow #506 S5 (`contracts/business-identity-consensus.md`, "A check that
                // stands for a number"): an integer whose check of this card, judged before it,
                // passed is the number that check stands for, at the check's confidence; its text
                // is not read, and its evidence's one sample takes the check's value as its input.
                if let Some((check, value)) = seen_integer(feature, &features) {
                    let frame_index = scenes
                        .iter()
                        .position(|scene| std::ptr::eq(*scene, self.scene))
                        .unwrap_or(scenes.len().saturating_sub(1));
                    evidence.push(CandidateRecognitionEvidence {
                        candidate_id: candidate_id(&layout.id, instance_index)?,
                        feature: feature.name.clone(),
                        samples: vec![CandidateRecognitionSample {
                            frame_index: u8::try_from(frame_index).unwrap_or(u8::MAX),
                            frame_rgb8_sha256: frame_hashes
                                .as_ref()
                                .and_then(|hashes| hashes.get(frame_index))
                                .cloned()
                                .unwrap_or_default(),
                            input: CandidateRecognitionInput::Scalar { value: Some(check) },
                            value: value.clone(),
                        }],
                    });
                    features.insert(feature.name.clone(), value);
                    continue;
                }
                let samples = layout.feature_samples(feature);
                let placement =
                    layout.feature_placement(feature, instance.origin, instance.scale_milli)?;
                // Workflow #503 LIST-B: a picture identity read from the layout's pool, judged
                // beside the projection (`judged`); its scores go nowhere else.
                let pooled = layout.layout_pool(feature);
                let mut pictures = Vec::new();
                let mut observed = Vec::with_capacity(samples.len());
                for sample in &samples {
                    let mut evaluate = |target_id: &str,
                                        at: Option<PackPoint>|
                     -> Result<TargetEvaluation, CandidateProjectionFailure> {
                        let key = sample_key(
                            sample.effective(evaluator.pack.defaults.match_metric),
                            target_id,
                            at,
                        );
                        if let Some(value) = evaluations.get(&key) {
                            return Ok(value.clone());
                        }
                        let started = Instant::now();
                        let frame_index = usize::from(sample.frame);
                        let in_frame = std::ptr::eq(scenes[frame_index], self.scene);
                        // Workflow #396 REC-8: a target inside the shared read takes its blocks;
                        // Workflow #463 SEL-2L: on a `repeated_anchor` layout, every target the
                        // read gives text to. Workflow #463 SEL-GRID G1: the read is sent the
                        // name boxes it serves on the sample's frame.
                        let shared = match &layout.shared_ocr {
                            None => Ok(None),
                            Some(shared) => {
                                let plan = SharedReadPlan {
                                    shared,
                                    kind: layout.kind,
                                    name_boxes: name_boxes
                                        .get(frame_index)
                                        .and_then(Option::as_deref),
                                };
                                if in_frame {
                                    self.layout_shared_text(
                                        plan,
                                        target_id,
                                        at,
                                        *sample,
                                        &mut shared_reads,
                                    )
                                } else {
                                    contexts[frame_index].layout_shared_text(
                                        plan,
                                        target_id,
                                        at,
                                        *sample,
                                        &mut shared_reads,
                                    )
                                }
                            }
                        };
                        let mut result = match (shared, at) {
                            (Err(error), _) => Err(error),
                            (Ok(Some(evaluation)), _) => Ok(evaluation),
                            (Ok(None), Some(origin)) if in_frame => {
                                self.evaluate_placed(target_id, origin, *sample)
                            }
                            (Ok(None), Some(origin)) => {
                                contexts[frame_index].evaluate_placed(target_id, origin, *sample)
                            }
                            (Ok(None), None) if in_frame => {
                                if feature.consensus.is_some() {
                                    self.evaluate_candidate_sample(target_id, *sample)
                                } else {
                                    self.evaluate_target(target_id)
                                }
                            }
                            (Ok(None), None) => {
                                let context = &contexts[frame_index];
                                if feature.consensus.is_some() {
                                    context.evaluate_candidate_sample(target_id, *sample)
                                } else {
                                    context.evaluate_target(target_id)
                                }
                            }
                        };
                        let ended = Instant::now();
                        if let Some(hashes) = &frame_hashes {
                            let sample_data = diagnostic_sample(
                                evaluator,
                                *sample,
                                hashes,
                                target_id,
                                (started, ended),
                                result.as_ref().ok().map(|value| value.passed),
                            );
                            match &mut result {
                                Ok(value) => value.sampling = Some(actingcommand_contract::TaskDiagnosticSamplingData::Sample { sample: sample_data }),
                                Err(error) => error.sample = Some(Box::new(sample_data)),
                            }
                        }
                        record(target_id, &result, started, ended)?;
                        let result = result.map_err(|error| {
                            CandidateProjectionFailure::feature(target_id, error)
                        })?;
                        evaluations.insert(key, result.clone());
                        Ok(result)
                    };
                    let (value, input) = if feature.value == CandidateFeatureValue::AnchorMilli {
                        // Workflow #404 FS-2: the instance's own anchor match score, which is
                        // its confidence too; no target is read.
                        let milli = instance.anchor_milli.ok_or_else(|| {
                            CandidateProjectionFailure::new(
                                CANDIDATE_FEATURE_FAILED,
                                "features",
                                format!(
                                    "layout_id={} feature={} has no anchor match",
                                    layout.id, feature.name
                                ),
                            )
                        })?;
                        let value = CandidateFeature::Integer {
                            value: milli,
                            confidence: Some(milli),
                        };
                        (
                            Some(value.clone()),
                            CandidateRecognitionInput::Scalar { value: Some(value) },
                        )
                    } else if let Some((identity, pool)) = pooled {
                        // Workflow #503 LIST-B: every picture of the layout's pool scored in the
                        // feature's region at this instance, then judged once by the mapping. A
                        // successful evaluation writes no row of its own (the pool's evaluations
                        // count in aggregate, `judged`'s timing); a failed one is recorded as any
                        // failed evaluation is, and fails the projection.
                        let frame_index = usize::from(sample.frame);
                        let in_frame = std::ptr::eq(scenes[frame_index], self.scene);
                        let region = layout.pool_region(
                            feature,
                            instance.origin,
                            instance.scale_milli,
                            *sample,
                        )?;
                        let mut scores = Vec::with_capacity(pool.len());
                        for entry in pool {
                            let started = Instant::now();
                            let result = if in_frame {
                                self.evaluate_pool_entry(&entry.target_id, region, *sample)
                            } else {
                                contexts[frame_index].evaluate_pool_entry(
                                    &entry.target_id,
                                    region,
                                    *sample,
                                )
                            };
                            let ended = Instant::now();
                            let evaluation = match result {
                                Ok(evaluation) => evaluation,
                                Err(mut error) => {
                                    if let Some(hashes) = &frame_hashes {
                                        error.sample = Some(Box::new(diagnostic_sample(
                                            evaluator,
                                            *sample,
                                            hashes,
                                            &entry.target_id,
                                            (started, ended),
                                            None,
                                        )));
                                    }
                                    record(&entry.target_id, &Err(error.clone()), started, ended)?;
                                    return Err(CandidateProjectionFailure::feature(
                                        &entry.target_id,
                                        error,
                                    ));
                                }
                            };
                            let timing = judged.timing(&feature.name, pool.len(), started);
                            timing.evaluations = timing.evaluations.saturating_add(1);
                            timing.elapsed = timing
                                .elapsed
                                .saturating_add(ended.saturating_duration_since(started));
                            scores.push(pool_score(evaluator, &entry.target_id, &evaluation)?);
                        }
                        let (value, reading) = identity.read_pool(pool, &scores);
                        pictures.push(reading);
                        (
                            Some(value),
                            CandidateRecognitionInput::Scalar { value: None },
                        )
                    } else if let Some(identity) = &feature.identity
                        && matches!(
                            identity.recognition,
                            CandidateIdentityRecognition::IconTemplates { .. }
                        )
                    {
                        let templates = instance
                            .slot
                            .and_then(|slot| slot.identity_templates.get(&feature.name))
                            .ok_or_else(|| {
                                CandidateProjectionFailure::new(
                                    CANDIDATE_FEATURE_FAILED,
                                    "identity_templates",
                                    "admitted identity pool is missing",
                                )
                            })?;
                        let mut scores = Vec::with_capacity(templates.len());
                        for template in templates {
                            let evaluation = evaluate(&template.target_id, None)?;
                            let score = template_score_milli(&evaluation)?;
                            scores.push(
                                u16::try_from(score)
                                    .ok()
                                    .filter(|score| *score <= 1000)
                                    .ok_or_else(|| {
                                        CandidateProjectionFailure::unmeasurable(
                                            &evaluation,
                                            "has an invalid normalized template score",
                                        )
                                    })?,
                            );
                        }
                        (
                            Some(identity.map_icons(templates, &scores)),
                            CandidateRecognitionInput::Icons {
                                scores_milli: scores,
                            },
                        )
                    } else if let Some(target_id) = feature.target.as_ref().or_else(|| {
                        instance
                            .slot
                            .and_then(|slot| slot.targets.get(&feature.name))
                    }) {
                        let evaluation = evaluate(target_id, placement)?;
                        let value = feature_value(feature, &evaluation)?;
                        // Workflow #463 SEL-GRID G2: what the identity's read saw, for a select's
                        // refusal, only when the Lab's dry run asks; nothing of the projection
                        // depends on it.
                        if let (Some(name_reads), Some(identity), Some(ocr)) =
                            (reads.as_mut(), &feature.identity, evaluation.ocr.as_deref())
                        {
                            name_reads.push(name_read(
                                (instance_index, feature.name.as_str(), sample.frame),
                                identity,
                                ocr,
                            ));
                        }
                        let input = if feature.identity.is_some() || feature.integer.is_some() {
                            let ocr = evaluation.ocr.as_deref().ok_or_else(|| {
                                CandidateProjectionFailure::unmeasurable(
                                    &evaluation,
                                    "has no identity OCR evidence",
                                )
                            })?;
                            CandidateRecognitionInput::Ocr {
                                text: ocr.text.clone(),
                                confidence_milli: actingcommand_contract::ocr_confidence_milli(
                                    ocr.confidence,
                                ),
                            }
                        } else {
                            CandidateRecognitionInput::Scalar {
                                value: value.clone(),
                            }
                        };
                        (value, input)
                    } else {
                        (None, CandidateRecognitionInput::Scalar { value: None })
                    };
                    if value.is_some()
                        || feature.consensus.is_some()
                        || feature.identity.is_some()
                        || feature.integer.is_some()
                    {
                        observed.push(CandidateRecognitionSample {
                            frame_index: sample.frame,
                            frame_rgb8_sha256: frame_hashes
                                .as_ref()
                                .map(|hashes| hashes[usize::from(sample.frame)].clone())
                                .unwrap_or_default(),
                            input,
                            value: value.unwrap_or(CandidateFeature::Unknown {
                                reason: CandidateUnknownReason::Missing,
                                source: feature
                                    .identity
                                    .as_ref()
                                    .map(CandidateIdentityDeclaration::source),
                            }),
                        });
                    }
                }
                let value = match &feature.consensus {
                    Some(consensus) => Some(
                        consensus.aggregate(
                            &observed
                                .iter()
                                .map(|sample| sample.value.clone())
                                .collect::<Vec<_>>(),
                        ),
                    ),
                    None => observed.first().map(|sample| sample.value.clone()),
                };
                if let Some(mut value) = value {
                    if let CandidateFeature::Unknown { source, .. } = &mut value {
                        *source = feature
                            .identity
                            .as_ref()
                            .map(CandidateIdentityDeclaration::source);
                    }
                    features.insert(feature.name.clone(), value);
                    // Workflow #503 LIST-B: a feature of a layout's pool carries no evidence in
                    // the projection (its scores stay beside it, judged once); every other
                    // feature carries what it carried.
                    if pooled.is_some() {
                        judged.read(
                            candidate_id(&layout.id, instance_index)?,
                            &feature.name,
                            pictures,
                        );
                    } else if feature.consensus.is_some()
                        || feature.identity.is_some()
                        || feature.integer.is_some()
                    {
                        evidence.push(CandidateRecognitionEvidence {
                            candidate_id: candidate_id(&layout.id, instance_index)?,
                            feature: feature.name.clone(),
                            samples: observed,
                        });
                    }
                }
            }
            candidates.push(ProjectedCandidate {
                id: candidate_id(&layout.id, instance_index)?,
                instance_index,
                actionable: instance.actionable,
                rect: instance.rect,
                click: instance.click,
                features,
            });
        }
        CandidateProjection::new(
            layout.page_id.clone(),
            layout.id.clone(),
            layout.kind,
            frame,
            candidates,
        )
        .and_then(|projection| projection.with_recognition_evidence(evidence))
        .map(|projection| {
            let origins = instances.iter().map(|instance| instance.origin).collect();
            (projection, origins)
        })
        .map_err(CandidateProjectionFailure::from)
    }
}

impl SceneEvaluation<'_> {
    /// Every accepted match of the template target `target_id` on this scene, for a
    /// `repeated_anchor` layout's anchor (Workflow #308).
    ///
    /// The target's region is the search region, and its threshold and a `template_relative`
    /// color check apply to every position; a color check at a fixed rectangle cannot follow
    /// the matches and is refused. Workflow #404 FS-1: every position is scored on the exact
    /// score map, never through the downsampled pyramid, with the target's `mask` (only the
    /// pixels it selects) and at each of its `scales` (one map per factor); the matches of every
    /// factor are merged, ordered and suppressed together by `suppress_iou_milli`, and the
    /// relative color region scales with the factor a position matched at
    /// ([`actingcommand_recognition::Scene::match_template_all_scaled`]). Scoring, ordering and
    /// suppression count against one 5 s limit read on this context's anchor search clock; a
    /// search that runs out of it is [`TargetSearch::Incomplete`], never a partial list. A match
    /// of a target that declares `scales` carries the factor as its `scale_milli`.
    pub fn evaluate_target_all(
        &self,
        target_id: &str,
        suppress_iou_milli: u16,
    ) -> RecognitionPackResult<TargetSearch> {
        if let Some(refusal) = self
            .sample_deadline
            .and_then(|deadline| SampleTimeRefusal::passed(deadline, Instant::now()))
        {
            return Err(RecognitionPackError::refused_in_time(
                "recognition sample deadline exceeded before target evaluation",
                refusal,
            ));
        }
        let evaluator: &RecognitionEvaluator = &self.evaluator;
        evaluator.validate_coordinate_space(self.scene)?;
        let RecognitionTarget::Template(target) = evaluator.target(target_id)? else {
            return Err(RecognitionPackError::fatal(format!(
                "instance anchor '{target_id}' is not a template target"
            )));
        };
        if let Some(unsupported) =
            UnsupportedRecognitionTarget::of_template(target, &evaluator.pack.schema_version)
        {
            return Err(RecognitionPackError::fatal(format!(
                "template target '{}' uses unsupported recognition semantics: {unsupported}",
                target.id
            )));
        }
        let relative = match &target.color_check {
            None => false,
            Some(check) => match &check.region {
                PackRegion::TemplateRelative(_) => true,
                _ => {
                    return Err(RecognitionPackError::fatal(format!(
                        "instance anchor '{}' declares a color_check that is not template_relative",
                        target.id
                    )));
                }
            },
        };
        // Workflow #392 DA-V: through the one read of a template image.
        let template_png = evaluator.read_template(target)?;
        let region = target_region(&target.id, &target.region)?;
        let threshold = evaluator.pack.template_threshold(target);
        // #479 TPL-ALLOW: every position is accepted at the bar the instance's allowance lowered.
        let allowance = evaluator.template_allowance;
        let scene = self.scene;
        // Workflow #404 FS-1: the anchor's mask and factors, as every exact search reads them.
        let mask = crate::template_mask::scored_mask(&evaluator.pack.schema_version, target);
        let factors = crate::template_scales::searched_factors(target);
        let search = scene
            .match_template_all_scaled(
                &template_png,
                region,
                evaluator.default_match_metric(),
                mask,
                &factors,
                allowance.bar(threshold),
                suppress_iou_milli,
                |candidate| {
                    if !relative {
                        return Ok(true);
                    }
                    // Workflow #411 B3: any declared color qualifies the position; REC-5: the
                    // color region scales with the factor; an unresolved region does not
                    // qualify it.
                    let (color, _) = evaluator.relative_color_at(
                        scene,
                        target,
                        candidate.matched,
                        candidate.scale_milli,
                    )?;
                    Ok(color.is_some_and(|color| color.distance <= color.max_distance))
                },
                &mut self.spectra.borrow_mut(),
                &actingcommand_recognition::SearchClock::new(self.search_clock),
            )
            .map_err(|err| primitive_error(&target.id, err))?;
        Ok(match search {
            actingcommand_recognition::TemplateSearch::Complete(matches) => TargetSearch::Complete(
                matches
                    .into_iter()
                    .map(|found| TemplateEvaluation {
                        x: found.matched.x,
                        y: found.matched.y,
                        width: found.matched.width,
                        height: found.matched.height,
                        raw_score: found.matched.raw_score,
                        score: found.matched.score,
                        threshold,
                        scale_milli: target.scales.as_ref().map(|_| found.scale_milli),
                        luma: None,
                        allowance: allowance.evidence(found.matched.score, threshold),
                        // Workflow #392 RM-1: an enumeration is not compared a second time.
                        smoothed: None,
                    })
                    .collect(),
            ),
            actingcommand_recognition::TemplateSearch::Incomplete { found, limit } => {
                TargetSearch::Incomplete {
                    found,
                    timeout_ms: u64::try_from(limit.as_millis()).unwrap_or(u64::MAX),
                }
            }
        })
    }

    /// The matches of `anchor`, the anchor of the `repeated_anchor` layout `layout`, that are its
    /// instances on this scene: [`Self::evaluate_target_all`] with the layout's
    /// `suppress_iou_milli`, and, since 0.12.206, where the layout declares
    /// `instance_suppress_iou_milli`, those of them whose instance rectangles it keeps
    /// (`CandidateLayout::suppress_instances`), in the same order, with how many that step took out
    /// (`None` for a layout that declares no such step). The one enumeration of a layout's
    /// instances: a projection numbers what it gives, and a scan settles on the same ones, so a
    /// match the projection drops cannot keep a list from standing still.
    pub fn evaluate_layout_anchor(
        &self,
        layout: &CandidateLayout,
        anchor: &str,
    ) -> RecognitionPackResult<(TargetSearch, Option<usize>)> {
        let search = self.evaluate_target_all(anchor, layout.suppress_iou_milli.unwrap_or(0))?;
        Ok(match search {
            TargetSearch::Complete(matches) => {
                let (kept, suppressed) = layout.suppress_instances(matches);
                (TargetSearch::Complete(kept), suppressed)
            }
            incomplete @ TargetSearch::Incomplete { .. } => (incomplete, None),
        })
    }

    /// The instances of a `repeated_anchor` layout on this scene, in the declared order: each
    /// accepted anchor match places the instance rectangle and click at their offsets, and an
    /// instance is actionable when both lie inside the readable band. Since 0.12.206 `judged` is
    /// told how many matches the layout's `instance_suppress_iou_milli` took out, before they are
    /// counted against `max_instances` and numbered.
    fn anchor_instances<'l>(
        &self,
        layout: &'l CandidateLayout,
        judged: &mut CandidatePoolJudgements,
    ) -> Result<Vec<LayoutInstance<'l>>, CandidateProjectionFailure> {
        let (Some(anchor), Some(max_instances), Some(order), Some(instance_rect), Some(click)) = (
            layout.anchor.as_deref(),
            layout.max_instances,
            layout.order,
            layout.instance_rect,
            layout.click,
        ) else {
            return Err(CandidateProjectionFailure::new(
                CANDIDATE_LAYOUT_UNKNOWN,
                "layout_kind",
                format!("layout_id={}", layout.id),
            ));
        };
        let (search, suppressed) = self
            .evaluate_layout_anchor(layout, anchor)
            .map_err(|error| CandidateProjectionFailure::feature(anchor, error))?;
        let mut matches = match search {
            TargetSearch::Complete(matches) => matches,
            TargetSearch::Incomplete { found, timeout_ms } => {
                return Err(CandidateProjectionFailure::search_incomplete(
                    found, timeout_ms,
                ));
            }
        };
        judged.suppressed_instances = suppressed;
        if matches.len() > usize::try_from(max_instances).unwrap_or(usize::MAX) {
            // A layout without the second suppression is told in the words it always was.
            let suppressed = suppressed
                .map(|count| format!(" suppressed_instances={count}"))
                .unwrap_or_default();
            return Err(CandidateProjectionError::budget_exceeded(
                "candidates",
                format!(
                    "layout_id={} count={} limit_count={max_instances}{suppressed}",
                    layout.id,
                    matches.len()
                ),
            )
            .into());
        }
        match order {
            CandidateOrder::TopToBottom => matches.sort_by_key(|matched| (matched.y, matched.x)),
            CandidateOrder::LeftToRight => matches.sort_by_key(|matched| (matched.x, matched.y)),
        }
        let frame = PackRect {
            x: 0,
            y: 0,
            width: i32::try_from(self.scene.width()).unwrap_or(i32::MAX),
            height: i32::try_from(self.scene.height()).unwrap_or(i32::MAX),
        };
        let band = layout.readable_band.unwrap_or(frame);
        matches
            .iter()
            .map(|matched| {
                let origin = PackPoint {
                    x: matched.x,
                    y: matched.y,
                };
                let scale_milli = matched_scale_milli(matched);
                let (Some(rect), Some(click)) = (
                    placed_at_match(matched, instance_rect),
                    placed_at_match(matched, click),
                ) else {
                    return Err(CandidateProjectionFailure::new(
                        INVALID_CANDIDATE_PROJECTION,
                        "rect",
                        format!("layout_id={} x={} y={}", layout.id, matched.x, matched.y),
                    ));
                };
                Ok(LayoutInstance {
                    rect: candidate_rect(rect),
                    click: candidate_rect(click),
                    actionable: rect_is_within(rect, band) && rect_is_within(click, band),
                    origin,
                    slot: None,
                    scale_milli,
                    // Workflow #404 FS-2: the match's own score, rounded down.
                    anchor_milli: Some(floor_milli(anchor, matched.score)?),
                })
            })
            .collect()
    }

    /// One evaluation of `target_id` with its region moved so that its top-left corner lies at
    /// `origin`, keeping its own size, then shifted by the sample's jitter. A template is
    /// evaluated through [`RecognitionEvaluator::evaluate_template_regions`].
    fn evaluate_placed(
        &self,
        target_id: &str,
        origin: PackPoint,
        sample: CandidateSampleVariant,
    ) -> RecognitionPackResult<TargetEvaluation> {
        let evaluator: &RecognitionEvaluator = &self.evaluator;
        let target = evaluator.target(target_id)?;
        let provider_ms = match target {
            RecognitionTarget::Ocr(target) => target.timeout_ms,
            _ => 0,
        };
        if let Some(refusal) = self.sample_deadline.and_then(|deadline| {
            SampleTimeRefusal::passed_or_short_of(deadline, Instant::now(), provider_ms)
        }) {
            return Err(RecognitionPackError::refused_in_time(
                "recognition sample budget insufficient before backend evaluation",
                refusal,
            ));
        }
        let placed = sample.target(&placed_target(target, origin)?)?;
        match &placed {
            RecognitionTarget::Template(moved) => {
                let PackRegion::Rect(region) = &moved.region else {
                    return Err(RecognitionPackError::fatal(format!(
                        "template target '{target_id}' read at an offset has no rectangle region"
                    )));
                };
                self.evaluate_template_in(target_id, *region, sample.template_metric)
            }
            RecognitionTarget::Ocr(moved) => evaluator.evaluate_ocr(self, moved),
            RecognitionTarget::Color(moved) => evaluator.evaluate_color(self.scene, moved),
            RecognitionTarget::ColorDigest(moved) => {
                evaluator.evaluate_color_digest(self.scene, moved)
            }
            _ => Err(RecognitionPackError::fatal(format!(
                "target '{target_id}' cannot be read at an offset"
            ))),
        }
    }

    /// The template target `target_id` matched in `region` of this context's scene through
    /// [`RecognitionEvaluator::evaluate_template_regions`], with the sample's template metric
    /// `metric` when it declares one: the target's image and, when it declares one, its
    /// `template_relative` colour check at the match. Workflow #503 LIST-B: the one evaluation of
    /// a target read at an offset ([`Self::evaluate_placed`]) and of a layout pool's entry
    /// ([`Self::evaluate_pool_entry`]).
    fn evaluate_template_in(
        &self,
        target_id: &str,
        region: PackRect,
        metric: Option<crate::RecognitionMatchMetric>,
    ) -> RecognitionPackResult<TargetEvaluation> {
        let evaluator: &RecognitionEvaluator = &self.evaluator;
        let overridden;
        let evaluator = match metric {
            Some(metric) if metric != evaluator.pack.defaults.match_metric => {
                let mut copy = evaluator.clone();
                copy.pack.defaults.match_metric = metric;
                overridden = copy;
                &overridden
            }
            _ => evaluator,
        };
        let row = evaluator
            .evaluate_template_regions(self.scene, target_id, &[region])?
            .rows
            .into_iter()
            .next()
            .ok_or_else(|| {
                RecognitionPackError::fatal(format!(
                    "template target '{target_id}' region evaluation returned no row"
                ))
            })?;
        // #479 TPL-ALLOW: the row was judged under the evaluator's allowance, and so is this.
        let allowance = evaluator.template_allowance;
        let template_ok = allowance.admits(row.normalized_score, row.threshold);
        let color_ok = row
            .color
            .is_none_or(|color| color.distance <= color.max_distance);
        Ok(TargetEvaluation {
            id: target_id.to_owned(),
            kind: TargetKind::Template,
            passed: row.passed,
            template: Some(TemplateEvaluation {
                x: row.matched_rect.x,
                y: row.matched_rect.y,
                width: row.matched_rect.width,
                height: row.matched_rect.height,
                raw_score: row.raw_score,
                score: row.normalized_score,
                threshold: row.threshold,
                scale_milli: None,
                luma: None,
                allowance: allowance.evidence(row.normalized_score, row.threshold),
                // Workflow #392 RM-1: a region batch is not compared a second time.
                smoothed: None,
            }),
            color: row.color,
            ocr: None,
            nn: None,
            color_digest: None,
            color_share: None,
            composite: None,
            value_test: None,
            failure: None,
            uniqueness: None,
            message: template_message(template_ok, color_ok),
            sampling: None,
            sample_evaluations: Vec::new(),
        })
    }

    /// Workflow #503 LIST-B (`contracts/business-identity-consensus.md`, "A layout's pool"): one
    /// entry of a layout's pool, the template target `target_id`, scored in `region` (the
    /// feature's region placed at an instance and shifted by the sample's jitter) with the
    /// sample's template metric. Of the target its image is used and its colour check, which must
    /// be `template_relative`; its own region, the search region it declares, is not. Refused
    /// past the sample's deadline, as every evaluation of a projection is.
    fn evaluate_pool_entry(
        &self,
        target_id: &str,
        region: PackRect,
        sample: CandidateSampleVariant,
    ) -> RecognitionPackResult<TargetEvaluation> {
        if let Some(refusal) = self
            .sample_deadline
            .and_then(|deadline| SampleTimeRefusal::passed(deadline, Instant::now()))
        {
            return Err(RecognitionPackError::refused_in_time(
                "recognition sample deadline exceeded before target evaluation",
                refusal,
            ));
        }
        self.evaluate_template_in(target_id, region, sample.template_metric)
    }

    /// Workflow #396 REC-8: `layout_shared_text` of a `fixed_slots` layout's read, sent no name
    /// box (Workflow #463 SEL-GRID G1), as every shared read was before G1.
    #[cfg(test)]
    pub(crate) fn shared_text(
        &self,
        shared: &CandidateSharedOcr,
        target_id: &str,
        placement: Option<PackPoint>,
        sample: CandidateSampleVariant,
        reads: &mut BTreeMap<u8, RecognitionPackResult<SharedTextRead>>,
    ) -> RecognitionPackResult<Option<TargetEvaluation>> {
        self.layout_shared_text(
            SharedReadPlan {
                shared,
                kind: CandidateLayoutKind::FixedSlots,
                name_boxes: None,
            },
            target_id,
            placement,
            sample,
            reads,
        )
    }

    /// Workflow #396 REC-8: the evaluation of `target_id` from the shared read of this frame of a
    /// layout of `plan.kind`, when `target_id` is an OCR target the read gives text to and its
    /// region, moved to `placement` and shifted by the sample, lies inside the read's region;
    /// `None` for any other target, which reads on its own. The frame's read calls the provider
    /// once; its result, an error too, is kept in `reads` under the sample's frame. Workflow #463
    /// SEL-2L: on a `repeated_anchor` layout, whose read covers its readable band
    /// (`validate_shared_ocr`) and whose features are read only on an instance inside the band,
    /// every target the read gives text to takes it from the read, so no instance falls back to a
    /// read of its own (a region placed at a scaled match may reach past the band, where the read
    /// holds no block); the blocks it takes, their order, their joining and their confidence are a
    /// slot's. Workflow #463 SEL-GRID G1: the frame's read is sent `plan.name_boxes`, the regions
    /// of every target it serves on the frame, and a target whose region is not among the boxes a
    /// read was sent fails loud, since the read recognized no block outside them.
    fn layout_shared_text(
        &self,
        plan: SharedReadPlan<'_>,
        target_id: &str,
        placement: Option<PackPoint>,
        sample: CandidateSampleVariant,
        reads: &mut BTreeMap<u8, RecognitionPackResult<SharedTextRead>>,
    ) -> RecognitionPackResult<Option<TargetEvaluation>> {
        let shared = plan.shared;
        let Some(declared) = self.served_target(shared, target_id)? else {
            return Ok(None);
        };
        if let Some(refusal) = self
            .sample_deadline
            .and_then(|deadline| SampleTimeRefusal::passed(deadline, Instant::now()))
        {
            return Err(RecognitionPackError::refused_in_time(
                "recognition sample deadline exceeded before target evaluation",
                refusal,
            ));
        }
        let Some(SharedTarget {
            target,
            region,
            region_evidence,
            shared_rect,
        }) = self.shared_target(plan.kind, shared, declared, target_id, placement, sample)?
        else {
            return Ok(None);
        };
        let first = !reads.contains_key(&sample.frame);
        let read = reads
            .entry(sample.frame)
            .or_insert_with(|| {
                self.read_shared_text(shared, shared_rect, target_id, plan.name_boxes)
            })
            .clone();
        let mut read = match read {
            Ok(read) => read,
            Err(mut error) => {
                if !first {
                    error.ppocr_diagnostics = Vec::new();
                }
                return Err(error.with_region(&region_evidence));
            }
        };
        if !read.name_boxes.is_empty() && !read.name_boxes.contains(&region) {
            return Err(RecognitionPackError::fatal(format!(
                "the shared read of frame {} was not sent the name box of target '{target_id}'",
                sample.frame
            ))
            .with_region(&region_evidence));
        }
        if !first {
            read.diagnostics = Vec::new();
        }
        // Workflow #428 CFL-2: with a chain, the target's evidence is counted over its own region
        // of the processed region, without running the chain again; the read's own evidence and
        // the detector's count come with it, with or without a chain.
        let preprocess = match (&read.preprocess, &read.processed) {
            (Some(evidence), Some(processed)) => Some(
                crate::ocr_preprocess::shared_evidence(
                    evidence,
                    processed.as_slice(),
                    read.rect,
                    region,
                )
                .map_err(|error| error.with_region(&region_evidence))?,
            ),
            _ => None,
        };
        let shared_read = OcrSharedReadEvidence {
            rect: read.rect,
            detected: read.detection.map(|detection| detection.detected),
            limit: read.detection.map(|detection| detection.limit),
            served: read.detection.and_then(|detection| detection.served),
            kept_milli: read.preprocess.as_ref().map(|evidence| evidence.kept_milli),
            threshold_value: read
                .preprocess
                .as_ref()
                .and_then(|evidence| evidence.threshold_value),
        };
        let (blocks, block_source_order): (Vec<_>, Vec<_>) = read
            .blocks
            .into_iter()
            .zip(read.source_order)
            .filter(|(block, _)| center_is_within(block.rect, region))
            .unzip();
        // Workflow #463 SEL-GRID G2: the served blocks below the floor that the region holds, by
        // the same rule; in no text.
        let below_floor = read
            .below_floor
            .iter()
            .copied()
            .filter(|rect| center_is_within(*rect, region))
            .collect::<Vec<_>>();
        let text = joined_text(
            &blocks
                .iter()
                .map(|block| block.text.as_str())
                .collect::<Vec<_>>(),
        );
        let confidence = lowest_confidence(blocks.iter().map(|block| block.confidence));
        let (matched_expected, passed, message) = ocr_verdict(&target, &text, confidence);
        Ok(Some(TargetEvaluation {
            id: target_id.to_owned(),
            kind: TargetKind::Ocr,
            passed,
            template: None,
            color: None,
            ocr: Some(Box::new(OcrEvaluation {
                ppocr_diagnostics: read.diagnostics,
                region: Box::new(region_evidence),
                raw_text: text.clone(),
                block_source_order,
                text,
                confidence,
                matched_expected,
                match_mode: target.match_mode,
                blocks,
                located: None,
                preprocess,
                shared_read: Some(shared_read),
                below_floor,
            })),
            nn: None,
            color_digest: None,
            color_share: None,
            composite: None,
            value_test: None,
            failure: None,
            uniqueness: None,
            message,
            sampling: None,
            sample_evaluations: Vec::new(),
        }))
    }

    /// Workflow #396 REC-8: the one provider call of a shared read on this frame, for the
    /// target `served` it serves first. A read whose detector found more boxes than the model
    /// folder's `max_boxes` fails with `text_read_blocks_truncated`: a slot may lack its blocks.
    /// Workflow #463 SEL-GRID G1: the read is sent `name_boxes`, in the picture the provider is
    /// given (the hand-over's conversion), and the provider recognizes and counts only the blocks
    /// that lie in one; the read then fails only when those blocks are more than `max_boxes`, and
    /// the outcome names their number as `requested` beside the detected `count`.
    fn read_shared_text(
        &self,
        shared: &CandidateSharedOcr,
        rect: PackRect,
        served: &str,
        name_boxes: Option<&[PackRect]>,
    ) -> RecognitionPackResult<SharedTextRead> {
        if let Some(refusal) = self.sample_deadline.and_then(|deadline| {
            SampleTimeRefusal::short_of(deadline, Instant::now(), shared.timeout_ms)
        }) {
            return Err(RecognitionPackError::refused_in_time(
                "recognition sample budget insufficient before backend evaluation",
                refusal,
            ));
        }
        let provider = self.evaluator.vision_provider.as_ref().ok_or_else(|| {
            RecognitionPackError::fatal_with_code(
                RecognitionPackErrorCode::VisionProviderMissing,
                format!("ocr target '{served}' has no injected vision provider"),
            )
        })?;
        provider
            .require_ocr_model(&shared.model_ref, &shared.model_sha256)
            .map_err(|error| provider_error(served, "ocr admission", error))?;
        // Workflow #428 CFL-2: the chain runs once over the read's region, which is kept for the
        // targets the read serves; after it, the sample budget is checked again.
        let hand_over = crate::ocr_preprocess::hand_over(
            self.scene,
            served,
            rect,
            shared.provider_blocks(),
            shared.preprocess.as_ref(),
            true,
        )?;
        if hand_over.preprocessed() {
            self.recheck_sample_budget(shared.timeout_ms)?;
        }
        let boxes = name_boxes.unwrap_or_default().to_vec();
        let picture_boxes = hand_over.in_picture(&boxes)?;
        let request = crate::OcrProviderRequest {
            served: &picture_boxes,
            ..hand_over.request(
                &shared.languages,
                shared.timeout_ms,
                &shared.model_ref,
                &shared.model_sha256,
            )
        };
        // Workflow #463 SEL-GRID G2: a read whose name boxes declare lines, sent its boxes, has its
        // too tall blocks cut and its blocks below the floor left unread; a read sent no box (none
        // could be placed: the evaluation of the target that lacks one fails the projection, and
        // admission refuses lines on a read that serves a `template_relative` target) reads as
        // before.
        let (result, cuts) = match shared
            .provider_lines()
            .filter(|_| !picture_boxes.is_empty())
        {
            None => (
                provider
                    .read_text(request)
                    .map_err(|error| provider_error(served, "ocr", error))?,
                None,
            ),
            Some(lines) => {
                let read = provider
                    .read_text_lines(request, lines)
                    .map_err(|error| provider_error(served, "ocr", error))?;
                let cuts = ReadCuts {
                    lines,
                    strips: read.strips,
                    below_floor: read.below_floor,
                };
                (read.result, Some(cuts))
            }
        };
        let result = hand_over.restore(result)?;
        let cuts = cuts
            .map(|cuts| cuts.restored(&hand_over))
            .transpose()
            .map_err(|error| error.with_ppocr_diagnostics(result.ppocr_diagnostics.clone()))?;
        let (preprocess, processed) = hand_over.into_shared();
        let detection = result.detection;
        let mut ocr = validate_ocr_result(result, rect)?;
        let below_floor = match cuts {
            None => Vec::new(),
            Some(cuts) => cuts
                .apply(&mut ocr, rect)
                .map_err(|error| error.with_ppocr_diagnostics(ocr.ppocr_diagnostics.clone()))?,
        };
        if let Some(detection) = detection.filter(|detection| detection.truncated()) {
            let outcome = Outcome::new(RecognitionPackCode::TextReadBlocksTruncated)
                .target_id(served)
                .count(detection.detected)
                .limit_count(detection.limit);
            // Workflow #463 SEL-GRID G1: the blocks the read was to recognize, the count over the
            // cap, when it served name boxes.
            let outcome = match detection.served {
                Some(count) => outcome.requested(count),
                None => outcome,
            };
            return Err(RecognitionPackError::text_read(
                outcome.stage(RecognitionPackLocation::TextReadShared),
            )
            .with_ppocr_diagnostics(ocr.ppocr_diagnostics));
        }
        Ok(SharedTextRead {
            blocks: ocr.blocks,
            source_order: ocr.block_source_order,
            diagnostics: ocr.ppocr_diagnostics,
            rect,
            detection,
            name_boxes: boxes,
            preprocess,
            processed,
            below_floor,
        })
    }

    /// Workflow #463 SEL-GRID G1 (#396 REC-8's first test of `layout_shared_text`): the declared
    /// `target_id` when it is an OCR target the read `shared` gives text to (`reads_text_of`),
    /// `None` for any other target, which reads on its own.
    fn served_target(
        &self,
        shared: &CandidateSharedOcr,
        target_id: &str,
    ) -> RecognitionPackResult<Option<&RecognitionTarget>> {
        let declared = self.evaluator.target(target_id)?;
        Ok(
            matches!(declared, RecognitionTarget::Ocr(target) if shared.reads_text_of(target))
                .then_some(declared),
        )
    }

    /// Workflow #463 SEL-GRID G1 (#396 REC-8's placement in `layout_shared_text`): the target
    /// `declared`, which the read `shared` gives text to, as this frame's read serves it for
    /// `sample`: moved to `placement` and shifted by the sample's jitter, its region resolved on
    /// this frame, and the read's rectangle; `None` on a `fixed_slots` layout when the region does
    /// not lie inside the read's, so that the target reads on its own. The one placement of a
    /// served target, for the read and for the name boxes it is sent.
    fn shared_target(
        &self,
        kind: CandidateLayoutKind,
        shared: &CandidateSharedOcr,
        declared: &RecognitionTarget,
        target_id: &str,
        placement: Option<PackPoint>,
        sample: CandidateSampleVariant,
    ) -> RecognitionPackResult<Option<SharedTarget>> {
        let placed = match placement {
            Some(origin) => placed_target(declared, origin)?,
            None => declared.clone(),
        };
        let RecognitionTarget::Ocr(target) = sample.target(&placed)? else {
            return Err(RecognitionPackError::fatal(format!(
                "OCR target '{target_id}' changed its kind when sampled"
            )));
        };
        let (region, region_evidence) = self.ocr_region(&target)?;
        let shared_rect = provider_region(self.scene, target_id, &shared.region)?;
        if kind == CandidateLayoutKind::FixedSlots && !rect_is_within(region, shared_rect) {
            return Ok(None);
        }
        Ok(Some(SharedTarget {
            target,
            region,
            region_evidence,
            shared_rect,
        }))
    }

    /// Workflow #463 SEL-GRID G1: the name boxes the shared read `shared` of `layout` serves on
    /// frame `frame`, placed before the frame's first read: the region of every target the read
    /// gives text to, on every actionable instance and for each sample of the instance's
    /// features on that frame, as [`Self::shared_target`] places it for the read itself (an
    /// anchor's score reads no target and an icon identity its template pool, as the projection
    /// reads them). `None` when such a target's region is known only on the frame by its anchor
    /// (`template_relative`), or when a target cannot be placed or resolved, an error its own
    /// evaluation then fails the projection with, as before: the read is then sent no box and
    /// recognizes every detected block, as before G1.
    fn served_name_boxes(
        &self,
        layout: &CandidateLayout,
        shared: &CandidateSharedOcr,
        instances: &[LayoutInstance<'_>],
        frame: u8,
    ) -> Option<Vec<PackRect>> {
        let mut boxes = Vec::new();
        for instance in instances.iter().filter(|instance| instance.actionable) {
            for feature in &layout.features {
                let icons = feature.identity.as_ref().is_some_and(|identity| {
                    matches!(
                        identity.recognition,
                        CandidateIdentityRecognition::IconTemplates { .. }
                    )
                });
                if feature.value == CandidateFeatureValue::AnchorMilli || icons {
                    continue;
                }
                let Some(target_id) = feature.target.as_ref().or_else(|| {
                    instance
                        .slot
                        .and_then(|slot| slot.targets.get(&feature.name))
                }) else {
                    continue;
                };
                let Some(declared) = self.served_target(shared, target_id).ok()? else {
                    continue;
                };
                if let RecognitionTarget::Ocr(target) = declared
                    && matches!(target.region, PackRegion::TemplateRelative(_))
                {
                    return None;
                }
                let placement = layout
                    .feature_placement(feature, instance.origin, instance.scale_milli)
                    .ok()?;
                for sample in layout
                    .feature_samples(feature)
                    .into_iter()
                    .filter(|sample| sample.frame == frame)
                {
                    if let Some(served) = self
                        .shared_target(layout.kind, shared, declared, target_id, placement, sample)
                        .ok()?
                    {
                        boxes.push(served.region);
                    }
                }
            }
        }
        Some(boxes)
    }
}

/// Whether the center `(x + floor(w/2), y + floor(h/2))` of `block` lies in `region`: the one rule
/// of the contract crate (Workflow #463 SEL-GRID G1, `CandidateRect::holds_centre_of`), by which
/// the text provider keeps the blocks of the name boxes a shared read serves.
fn center_is_within(block: PackRect, region: PackRect) -> bool {
    candidate_rect(region).holds_centre_of(candidate_rect(block))
}

/// The text of the blocks a name box holds, in their order (top, then left): their texts joined by
/// line feeds. Workflow #463 SEL-GRID G2: the one join, of the blocks of a name box and of the
/// strips of a cut block alike, so that a name read through a cut is the name read when its lines
/// were detected apart.
fn joined_text(texts: &[&str]) -> String {
    texts.join("\n")
}

/// The lowest of the confidences of the blocks a name box holds; none without blocks or when one
/// has none. Workflow #463 SEL-GRID G2: and of the strips of a cut block.
fn lowest_confidence(confidences: impl Iterator<Item = Option<f32>>) -> Option<f32> {
    confidences
        .reduce(|lowest, confidence| lowest.zip(confidence).map(|(a, b)| a.min(b)))
        .flatten()
}

/// Workflow #463 SEL-GRID G2 (`contracts/lab-recording.md`, the refusal `select_name_unread`):
/// what the OCR read of one actionable instance's identity feature saw on one sample: the text and
/// the confidence its identity was mapped from, the blocks its region held (a cut block with its
/// strips), the served blocks below the floor its region held, and, when it named no identity,
/// why ([`crate::CandidateIdentityDeclaration::map_ocr_with_cause`], the mapping itself). Not part
/// of the projection: it enters no hash and no record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CandidateNameRead {
    pub instance_index: u32,
    pub feature: String,
    pub frame_index: u8,
    pub text: String,
    pub confidence_milli: Option<u16>,
    pub blocks: Vec<CandidateNameBlock>,
    pub below_floor: Vec<PackRect>,
    pub unread: Option<crate::CandidateUnreadCause>,
}

/// Workflow #463 SEL-GRID G2: one block a name's read held, or one strip of a cut block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CandidateNameBlock {
    pub rect: PackRect,
    pub text: String,
    pub confidence_milli: Option<u16>,
    /// A cut block's strips, top to bottom; empty for a block read whole and for a strip.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub strips: Vec<CandidateNameBlock>,
}

/// Workflow #463 SEL-GRID G2: the read `ocr` of the identity feature `feature` of the instance
/// `instance_index`, on the sample's frame `frame_index`, mapped by `identity`.
fn name_read(
    (instance_index, feature, frame_index): (u32, &str, u8),
    identity: &CandidateIdentityDeclaration,
    ocr: &OcrEvaluation,
) -> CandidateNameRead {
    let confidence_milli = actingcommand_contract::ocr_confidence_milli(ocr.confidence);
    CandidateNameRead {
        instance_index,
        feature: feature.to_owned(),
        frame_index,
        text: ocr.text.clone(),
        confidence_milli,
        blocks: ocr
            .blocks
            .iter()
            .map(|block| CandidateNameBlock {
                rect: block.rect,
                text: block.text.clone(),
                confidence_milli: actingcommand_contract::ocr_confidence_milli(block.confidence),
                strips: block
                    .strips
                    .iter()
                    .map(|strip| CandidateNameBlock {
                        rect: strip.rect,
                        text: strip.text.clone(),
                        confidence_milli: actingcommand_contract::ocr_confidence_milli(
                            strip.confidence,
                        ),
                        strips: Vec::new(),
                    })
                    .collect(),
            })
            .collect(),
        below_floor: ocr.below_floor.clone(),
        unread: identity.map_ocr_with_cause(&ocr.text, confidence_milli).1,
    }
}

/// Workflow #503 LIST-B: a projection with each candidate's origin and what the identity mapping
/// judged beside it ([`SceneEvaluation::project_candidates_judged_with_samples`]).
pub type JudgedProjection = (CandidateProjection, Vec<PackPoint>, CandidatePoolJudgements);

/// Workflow #503 LIST-B (`contracts/business-identity-consensus.md`, "A layout's pool";
/// `contracts/resource-readings.md`, "List readings"): what the identity mapping judged, beside one
/// projection, of each read of a `repeated_anchor` layout's picture pool (one reading per sample of
/// each actionable instance's feature, [`crate::CandidateIdentityDeclaration::read_pool`]), and the
/// pool's evaluations in aggregate. Not part of the projection: no hash, no record. A reader takes
/// a position's mark from [`CandidateLayout::name_mark`], never from these readings' scores. Since
/// 0.12.206 also how many anchor matches the layout's second suppression took out before the
/// instances were numbered ([`Self::suppressed_instances`]), which the projection cannot show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CandidatePoolJudgements {
    reads: Vec<CandidatePoolRead>,
    timings: Vec<CandidatePoolTiming>,
    suppressed_instances: Option<usize>,
}

/// The judged reads of one pool feature of one candidate, one per sample.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CandidatePoolRead {
    candidate_id: String,
    feature: String,
    samples: Vec<CandidatePictureReading>,
}

/// Workflow #503 LIST-B: the evaluations of one pool feature's templates on one projection, in
/// aggregate: the pool's entries, the instances it was read on, the template evaluations made,
/// when the first began and the time they took together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidatePoolTiming {
    pub feature: String,
    pub templates: usize,
    pub instances: usize,
    pub evaluations: usize,
    pub started: Instant,
    pub elapsed: Duration,
}

impl CandidatePoolJudgements {
    /// The judged reads of the pool feature `feature` of the candidate `candidate_id`, one per
    /// sample, in the order the projection read them; none for any other feature or candidate.
    pub fn samples(&self, candidate_id: &str, feature: &str) -> &[CandidatePictureReading] {
        self.reads
            .iter()
            .find(|read| read.candidate_id == candidate_id && read.feature == feature)
            .map_or(&[], |read| read.samples.as_slice())
    }

    /// Each pool feature's evaluations on the projection, in the order the projection first read
    /// it; none for a projection that read no pool.
    pub fn timings(&self) -> &[CandidatePoolTiming] {
        &self.timings
    }

    /// Since 0.12.206: how many anchor matches of a `repeated_anchor` layout its
    /// `instance_suppress_iou_milli` took out of this projection, 0 among them; `None` for a layout
    /// that does not declare it.
    pub const fn suppressed_instances(&self) -> Option<usize> {
        self.suppressed_instances
    }

    /// The aggregate of the pool feature `feature` of `templates` entries, begun at `started`
    /// when this is its first evaluation.
    fn timing(
        &mut self,
        feature: &str,
        templates: usize,
        started: Instant,
    ) -> &mut CandidatePoolTiming {
        let index = match self
            .timings
            .iter()
            .position(|timing| timing.feature == feature)
        {
            Some(index) => index,
            None => {
                self.timings.push(CandidatePoolTiming {
                    feature: feature.to_owned(),
                    templates,
                    instances: 0,
                    evaluations: 0,
                    started,
                    elapsed: Duration::ZERO,
                });
                self.timings.len() - 1
            }
        };
        &mut self.timings[index]
    }

    /// The judged reads `samples` of the pool feature `feature` of the candidate `candidate_id`,
    /// one more instance of the feature's aggregate.
    fn read(&mut self, candidate_id: String, feature: &str, samples: Vec<CandidatePictureReading>) {
        if let Some(timing) = self
            .timings
            .iter_mut()
            .find(|timing| timing.feature == feature)
        {
            timing.instances = timing.instances.saturating_add(1);
        }
        self.reads.push(CandidatePoolRead {
            candidate_id,
            feature: feature.to_owned(),
            samples,
        });
    }
}

/// The sampling data of one evaluation of `target_id` on the frame of `sample`, whose frames hash
/// to `hashes`, from `started` to `ended`, for its diagnostic row.
fn diagnostic_sample(
    evaluator: &RecognitionEvaluator,
    sample: CandidateSampleVariant,
    hashes: &[String],
    target_id: &str,
    (started, ended): (Instant, Instant),
    passed: Option<bool>,
) -> actingcommand_contract::TaskDiagnosticSampleData {
    actingcommand_contract::TaskDiagnosticSampleData {
        frame_index: sample.frame,
        frame_rgb8_sha256: hashes[usize::from(sample.frame)].clone(),
        dx: sample.dx,
        dy: sample.dy,
        template_metric: matches!(
            evaluator.target(target_id),
            Ok(RecognitionTarget::Template(_))
        )
        .then(|| {
            match sample
                .template_metric
                .unwrap_or(evaluator.pack.defaults.match_metric)
            {
                crate::RecognitionMatchMetric::CcorrNormed => "ccorr_normed",
                crate::RecognitionMatchMetric::CcoeffNormed => "ccoeff_normed",
            }
            .to_owned()
        }),
        elapsed_us: u64::try_from(ended.duration_since(started).as_micros()).unwrap_or(u64::MAX),
        passed,
    }
}

/// Workflow #503 LIST-B: what the mapping takes of one evaluation of the pool entry `target_id`:
/// its template score in normalized integer milli, and, for a target that declares a colour check,
/// whether the check held where the template matched (the colour evaluation's own verdict). Fix
/// round 1 (the review): a colour is measured only where the template reaches its target's own
/// threshold, so an entry whose score stays below it was due no verdict (`None`, as a target
/// without a check has) and competes on its score; counting it as a failed check took it out of
/// the comparison, and a key just under its threshold no longer held an `other` picture to the
/// margin. Where the template did reach its threshold a verdict was due: the colour held, or it
/// did not (a colour that could not be read there did not hold). Admission keeps that threshold at
/// or below the identity's ([`validate_layout_pool`]), so a score that could win has had its colour
/// judged.
fn pool_score(
    evaluator: &RecognitionEvaluator,
    target_id: &str,
    evaluation: &TargetEvaluation,
) -> Result<CandidatePoolScore, CandidateProjectionFailure> {
    let score_milli = u16::try_from(template_score_milli(evaluation)?)
        .ok()
        .filter(|score| *score <= 1000)
        .ok_or_else(|| {
            CandidateProjectionFailure::unmeasurable(
                evaluation,
                "has an invalid normalized template score",
            )
        })?;
    let checked = matches!(
        evaluator.target(target_id),
        Ok(RecognitionTarget::Template(template)) if template.color_check.is_some()
    );
    // #479 TPL-ALLOW: the colour is measured where the template reaches the bar the instance's
    // allowance lowered, so a verdict is due there.
    let reached = evaluation.template.as_ref().is_some_and(|template| {
        evaluator
            .template_allowance
            .admits(template.score, template.threshold)
    });
    Ok(CandidatePoolScore {
        score_milli,
        colour_held: (checked && reached).then(|| {
            evaluation
                .color
                .as_ref()
                .is_some_and(|colour| colour.distance <= colour.max_distance)
        }),
    })
}

#[cfg(test)]
impl SceneEvaluation<'_> {
    /// The clock the anchor search reads its time limit from, for tests.
    pub(crate) fn with_search_clock(mut self, clock: fn() -> Instant) -> Self {
        self.search_clock = clock;
        self
    }
}

/// One instance of a projection: its rectangles, whether it is actionable, the origin its
/// offset features are read from, and its slot (`fixed_slots` only). Workflow #404: a
/// `repeated_anchor` instance also has the factor its anchor matched at, which scales its
/// feature offsets (FS-1), and its anchor match score in milli (FS-2).
struct LayoutInstance<'l> {
    rect: CandidateRect,
    click: CandidateRect,
    actionable: bool,
    origin: PackPoint,
    slot: Option<&'l CandidateSlot>,
    scale_milli: u32,
    anchor_milli: Option<i64>,
}

/// `rect`, relative to `origin`, in frame coordinates; `None` when a coordinate overflows.
fn offset_rect(origin: PackPoint, rect: PackRect) -> Option<PackRect> {
    let x = origin.x.checked_add(rect.x)?;
    let y = origin.y.checked_add(rect.y)?;
    x.checked_add(rect.width)?;
    y.checked_add(rect.height)?;
    Some(PackRect {
        x,
        y,
        width: rect.width,
        height: rect.height,
    })
}

/// Workflow #404 FS-1: the factor the anchor match `matched` was found at, 1000 for an anchor that
/// declares no `scales`.
fn matched_scale_milli(matched: &TemplateEvaluation) -> u32 {
    matched
        .scale_milli
        .unwrap_or(actingcommand_recognition::resample::SCALE_IDENTITY_MILLI)
}

/// Workflow #404 FS-1: `declared`, a rectangle relative to the anchor match `matched`, in frame
/// coordinates: scaled by the factor the anchor matched at (REC-5's rounding) and placed at the
/// match's top-left corner; `None` when a coordinate overflows.
fn placed_at_match(matched: &TemplateEvaluation, declared: PackRect) -> Option<PackRect> {
    let scaled = crate::template_scales::scaled_rect(declared, matched_scale_milli(matched))?;
    offset_rect(
        PackPoint {
            x: matched.x,
            y: matched.y,
        },
        scaled,
    )
}

/// Since 0.12.206: whether the instance rectangle `taken` suppresses `candidate`:
/// `1000 * intersection > suppress_iou_milli * union`, areas in whole pixels, as the anchor matches'
/// own boxes are compared (`actingcommand_recognition`). A declared rectangle has no upper bound of
/// its own, so the areas are held in `i128`.
fn instance_suppresses(taken: PackRect, candidate: PackRect, suppress_iou_milli: u16) -> bool {
    let shared = |(a_start, a_length): (i32, i32), (b_start, b_length): (i32, i32)| {
        let end = (i128::from(a_start) + i128::from(a_length))
            .min(i128::from(b_start) + i128::from(b_length));
        (end - i128::from(a_start.max(b_start))).max(0)
    };
    let area = |rect: PackRect| i128::from(rect.width) * i128::from(rect.height);
    let intersection = shared((taken.x, taken.width), (candidate.x, candidate.width))
        * shared((taken.y, taken.height), (candidate.y, candidate.height));
    let union = area(taken) + area(candidate) - intersection;
    1000 * intersection > i128::from(suppress_iou_milli) * union
}

/// `target` with its rectangle region moved so that its top-left corner lies at `origin`,
/// keeping its own size. Only template, OCR, color and color digest targets with a rectangle
/// region move, and a template's color check must be relative to its match.
fn placed_target(
    target: &RecognitionTarget,
    origin: PackPoint,
) -> RecognitionPackResult<RecognitionTarget> {
    let refused = || {
        RecognitionPackError::fatal(format!(
            "target '{}' cannot be read at an offset",
            target.id()
        ))
    };
    let place = |rect: &mut PackRect| {
        rect.x = origin.x;
        rect.y = origin.y;
    };
    let mut placed = target.clone();
    match &mut placed {
        RecognitionTarget::Template(template) => {
            if template
                .color_check
                .as_ref()
                .is_some_and(|check| !matches!(check.region, PackRegion::TemplateRelative(_)))
            {
                return Err(refused());
            }
            match &mut template.region {
                PackRegion::Rect(rect) => place(rect),
                _ => return Err(refused()),
            }
        }
        RecognitionTarget::Ocr(ocr) => match &mut ocr.region {
            PackRegion::Rect(rect) => place(rect),
            _ => return Err(refused()),
        },
        RecognitionTarget::Color(color) => place(&mut color.region),
        RecognitionTarget::ColorDigest(digest) => place(&mut digest.region),
        _ => return Err(refused()),
    }
    Ok(placed)
}

/// A sample's frame, jitter, effective template metric and target, and for a target read at
/// an offset the top-left corner it is placed at.
type SampleKey = (u8, i16, i16, u8, String, Option<(i32, i32)>);

fn sample_key(
    sample: CandidateSampleVariant,
    target: &str,
    placement: Option<PackPoint>,
) -> SampleKey {
    (
        sample.frame,
        sample.dx,
        sample.dy,
        match sample.template_metric {
            None => 0,
            Some(crate::RecognitionMatchMetric::CcorrNormed) => 1,
            Some(crate::RecognitionMatchMetric::CcoeffNormed) => 2,
        },
        target.to_owned(),
        placement.map(|point| (point.x, point.y)),
    )
}

impl CandidateLayout {
    /// Since 0.12.206 (`package` revision 60; `contracts/candidate-projection.md`, "Generation"):
    /// of `matches`, this layout's anchor matches after their own suppression in the order that
    /// took them (score descending, then the earlier factor, then `y`, then `x`), the ones its
    /// `instance_suppress_iou_milli` keeps, in that order, and how many it took out. In that order a
    /// match is left out when its instance rectangle ([`placed_at_match`]) is suppressed by that of
    /// one already kept ([`instance_suppresses`]), so of two the one of the higher score stays,
    /// however they were found. A layout without the member keeps every match, and no count.
    ///
    /// A match whose instance rectangle leaves the coordinates' range is kept and suppresses
    /// nothing: the projection fails on it as it does without the member. The comparisons are at most
    /// one for each pair of matches, which the first suppression made of the same matches within the
    /// search's own time limit, so this step needs none of its own.
    fn suppress_instances(
        &self,
        matches: Vec<TemplateEvaluation>,
    ) -> (Vec<TemplateEvaluation>, Option<usize>) {
        let (Some(suppress_iou_milli), Some(instance_rect)) =
            (self.instance_suppress_iou_milli, self.instance_rect)
        else {
            return (matches, None);
        };
        let found = matches.len();
        let mut taken = Vec::<PackRect>::new();
        let mut kept = Vec::with_capacity(found);
        for matched in matches {
            if let Some(rect) = placed_at_match(&matched, instance_rect) {
                if taken
                    .iter()
                    .any(|earlier| instance_suppresses(*earlier, rect, suppress_iou_milli))
                {
                    continue;
                }
                taken.push(rect);
            }
            kept.push(matched);
        }
        let suppressed = found - kept.len();
        (kept, Some(suppressed))
    }

    /// Workflow #503 LIST-A (`contracts/resource-readings.md`, "List readings", "A list of the
    /// wanted keys only"): the mark the identity mapping gives the identity feature `feature` of
    /// the candidate `candidate_id` of `projection`, a projection of this layout.
    /// [`CandidateNameMark::Known`] when the feature names an identity;
    /// [`CandidateNameMark::NoneOfTheKeys`] when every sample the projection mapped it from is an
    /// OCR read the mapping marks so ([`CandidateIdentityDeclaration::mark_ocr`], on the text and
    /// the confidence the projection's evidence keeps of that read); [`CandidateNameMark::Unread`]
    /// otherwise (no such feature or sample, an icon identity, or a sample it marks otherwise).
    /// The mapping judges; this only hands it the reads it already mapped.
    ///
    /// Workflow #503 LIST-B (`contracts/resource-readings.md`, "A list of the wanted keys only"):
    /// the one function that gives every reader a position's mark, for a text identity and a
    /// picture identity alike. A feature read from the layout's pool ([`Self::layout_pool`]) is
    /// [`CandidateNameMark::Known`] when it names an identity, [`CandidateNameMark::NoneOfTheKeys`]
    /// when the mapping judged every sample of it so beside the projection (`judged`, whose
    /// readings this takes as they are: nothing here compares a score), and
    /// [`CandidateNameMark::Unread`] otherwise; a text identity is judged again from the
    /// projection's evidence, as before, and `judged` plays no part in it.
    pub fn name_mark(
        &self,
        projection: &CandidateProjection,
        judged: &CandidatePoolJudgements,
        candidate_id: &str,
        feature: &str,
    ) -> CandidateNameMark {
        let Some(declared) = self
            .features
            .iter()
            .find(|declared| declared.name == feature)
        else {
            return CandidateNameMark::Unread;
        };
        let Some(identity) = declared.identity.as_ref() else {
            return CandidateNameMark::Unread;
        };
        let read = projection
            .candidate(candidate_id)
            .and_then(|candidate| candidate.features.get(feature));
        if matches!(read, Some(CandidateFeature::Identity { .. })) {
            return CandidateNameMark::Known;
        }
        if self.layout_pool(declared).is_some() {
            let samples = judged.samples(candidate_id, feature);
            return if !samples.is_empty()
                && samples
                    .iter()
                    .all(|sample| sample.mark == CandidateNameMark::NoneOfTheKeys)
            {
                CandidateNameMark::NoneOfTheKeys
            } else {
                CandidateNameMark::Unread
            };
        }
        let Some(evidence) = projection
            .recognition_evidence()
            .iter()
            .find(|evidence| evidence.candidate_id == candidate_id && evidence.feature == feature)
        else {
            return CandidateNameMark::Unread;
        };
        let none_of_the_keys = !evidence.samples.is_empty()
            && evidence.samples.iter().all(|sample| match &sample.input {
                CandidateRecognitionInput::Ocr {
                    text,
                    confidence_milli,
                } => identity.mark_ocr(text, *confidence_milli) == CandidateNameMark::NoneOfTheKeys,
                CandidateRecognitionInput::Icons { .. }
                | CandidateRecognitionInput::Scalar { .. } => false,
            });
        if none_of_the_keys {
            CandidateNameMark::NoneOfTheKeys
        } else {
            CandidateNameMark::Unread
        }
    }

    /// Workflow #503 LIST-A3 (`contracts/resource-readings.md`, "List readings", "Offline"): what
    /// the identity mapping says of each OCR sample the projection mapped the identity feature
    /// `feature` of the candidate `candidate_id` of `projection` from
    /// ([`CandidateIdentityDeclaration::read_ocr`], on the text and the confidence the projection's
    /// evidence keeps of that read: its mark, why it names no key, the nearest wanted name and its
    /// distance), in the evidence's order, from the evidence [`Self::name_mark`] reads; none for a
    /// feature without an identity, a candidate without evidence, or an icon or scalar sample. The
    /// mapping judges; this only hands it the reads it already mapped.
    pub fn name_readings(
        &self,
        projection: &CandidateProjection,
        candidate_id: &str,
        feature: &str,
    ) -> Vec<CandidateNameReading> {
        let Some(identity) = self
            .features
            .iter()
            .find(|declared| declared.name == feature)
            .and_then(|declared| declared.identity.as_ref())
        else {
            return Vec::new();
        };
        projection
            .recognition_evidence()
            .iter()
            .find(|evidence| evidence.candidate_id == candidate_id && evidence.feature == feature)
            .map(|evidence| {
                evidence
                    .samples
                    .iter()
                    .filter_map(|sample| match &sample.input {
                        CandidateRecognitionInput::Ocr {
                            text,
                            confidence_milli,
                        } => Some(identity.read_ocr(text, *confidence_milli)),
                        CandidateRecognitionInput::Icons { .. }
                        | CandidateRecognitionInput::Scalar { .. } => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// One privacy per candidate: the strictest privacy of the targets its features read. A
    /// `fixed_slots` candidate reads its slot's targets, so the result has one entry per slot;
    /// every instance of a `repeated_anchor` layout reads the same targets, so the result
    /// repeats one privacy for each of the projection's `candidates`.
    pub fn candidate_privacy(
        &self,
        metadata: &actingcommand_contract::page_projection::VerifiedProjectionMetadata,
        candidates: usize,
    ) -> Vec<actingcommand_contract::page_projection::Privacy> {
        let placed = self
            .features
            .iter()
            .filter_map(|feature| feature.target.as_deref());
        match self.kind {
            CandidateLayoutKind::FixedSlots => self
                .slots
                .iter()
                .map(|slot| {
                    strictest_privacy(
                        metadata,
                        slot.targets
                            .values()
                            .map(String::as_str)
                            .chain(
                                slot.identity_templates
                                    .values()
                                    .flatten()
                                    .map(|template| template.target_id.as_str()),
                            )
                            .chain(placed.clone()),
                    )
                })
                .collect(),
            // Workflow #503 LIST-B: and the templates of the layout's pools, which every
            // instance reads.
            CandidateLayoutKind::RepeatedAnchor => {
                let pooled = self
                    .identity_templates
                    .values()
                    .flatten()
                    .map(|template| template.target_id.as_str());
                vec![strictest_privacy(metadata, placed.chain(pooled)); candidates]
            }
        }
    }

    /// Workflow #503 LIST-B: the identity and the layout's pool of `feature` when it is a picture
    /// identity of a `repeated_anchor` layout that declares one; `None` for every other feature
    /// (a slot's pool is the slot's).
    pub fn layout_pool<'l>(
        &'l self,
        feature: &'l CandidateFeatureDeclaration,
    ) -> Option<(
        &'l CandidateIdentityDeclaration,
        &'l [CandidatePoolTemplate],
    )> {
        let identity = feature.identity.as_ref().filter(|identity| {
            matches!(
                identity.recognition,
                CandidateIdentityRecognition::IconTemplates { .. }
            )
        })?;
        if self.kind != CandidateLayoutKind::RepeatedAnchor {
            return None;
        }
        self.identity_templates
            .get(&feature.name)
            .map(|pool| (identity, pool.as_slice()))
    }

    /// Workflow #503 LIST-B (`contracts/selection-graph.md`, "Rules"): whether this is a
    /// `repeated_anchor` layout with a feature whose identity is read from pictures, over which
    /// no select step and no scan that selects is admitted in this release.
    pub fn reads_pictures(&self) -> bool {
        self.kind == CandidateLayoutKind::RepeatedAnchor
            && self.features.iter().any(|feature| {
                feature.identity.as_ref().is_some_and(|identity| {
                    matches!(
                        identity.recognition,
                        CandidateIdentityRecognition::IconTemplates { .. }
                    )
                })
            })
    }

    /// Workflow #503 LIST-B: where the pictures of `feature`'s pool are scored for an instance at
    /// `origin` whose anchor matched at `scale_milli`, on the sample `sample`: the feature's
    /// `region` with its corner at `origin` plus its offset scaled as an `offset` is (Workflow
    /// #404 FS-1), its size kept, shifted by the sample's jitter.
    fn pool_region(
        &self,
        feature: &CandidateFeatureDeclaration,
        origin: PackPoint,
        scale_milli: u32,
        sample: CandidateSampleVariant,
    ) -> Result<PackRect, CandidateProjectionFailure> {
        let placed = feature.region.and_then(|region| {
            let dx = actingcommand_recognition::resample::scale_signed(region.x, scale_milli)?;
            let dy = actingcommand_recognition::resample::scale_signed(region.y, scale_milli)?;
            let x = origin
                .x
                .checked_add(dx)?
                .checked_add(i32::from(sample.dx))?;
            let y = origin
                .y
                .checked_add(dy)?
                .checked_add(i32::from(sample.dy))?;
            Some(PackRect {
                x,
                y,
                width: region.width,
                height: region.height,
            })
        });
        placed.ok_or_else(|| {
            CandidateProjectionFailure::new(
                INVALID_CANDIDATE_PROJECTION,
                "features",
                format!("layout_id={} feature={} region", self.id, feature.name),
            )
        })
    }

    /// Where `feature` reads its own target for an instance at `origin`: `origin` plus the
    /// feature's offset, scaled (Workflow #404 FS-1) by the factor `scale_milli` the instance's
    /// anchor matched at; `None` for a feature without one.
    fn feature_placement(
        &self,
        feature: &CandidateFeatureDeclaration,
        origin: PackPoint,
        scale_milli: u32,
    ) -> Result<Option<PackPoint>, CandidateProjectionFailure> {
        let (Some(_), Some(offset)) = (&feature.target, feature.offset) else {
            return Ok(None);
        };
        let scaled = actingcommand_recognition::resample::scale_signed(offset.x, scale_milli).zip(
            actingcommand_recognition::resample::scale_signed(offset.y, scale_milli),
        );
        match scaled.and_then(|(dx, dy)| origin.x.checked_add(dx).zip(origin.y.checked_add(dy))) {
            Some((x, y)) => Ok(Some(PackPoint { x, y })),
            None => Err(CandidateProjectionFailure::new(
                INVALID_CANDIDATE_PROJECTION,
                "features",
                format!("layout_id={} feature={}", self.id, feature.name),
            )),
        }
    }

    pub fn required_frames(&self) -> usize {
        self.features
            .iter()
            .filter_map(|feature| feature.consensus.as_ref())
            .flat_map(|consensus| &consensus.samples)
            .map(|sample| usize::from(sample.frame) + 1)
            .max()
            .unwrap_or(1)
    }

    fn feature_samples(
        &self,
        feature: &CandidateFeatureDeclaration,
    ) -> Vec<CandidateSampleVariant> {
        feature
            .consensus
            .as_ref()
            .map(|consensus| consensus.samples.clone())
            .unwrap_or_else(|| {
                vec![CandidateSampleVariant {
                    frame: (self.required_frames() - 1) as u8,
                    ..CandidateSampleVariant::default()
                }]
            })
    }

    pub fn has_consensus(&self) -> bool {
        self.features
            .iter()
            .any(|feature| feature.consensus.is_some())
    }

    /// Workflow #506 S5 (`contracts/business-identity-consensus.md`, "A check that stands for a
    /// number"): the first entry of an `ocr_integer` feature's `when_seen` the layout refuses, as
    /// (the feature's index, the entry's index, why); `None` when every entry holds. An entry
    /// names a `passed` feature of this layout declared before that feature: a card's features are
    /// judged in their declared order, so the check an entry names has its verdict for the same
    /// card when the integer is judged. Fix round 1, a reading that is not judged at all: no two
    /// entries name the same check, and a check does not read the integer's own target at the
    /// same place (`reads_one_target`).
    pub fn misplaced_seen_feature(&self) -> Option<(usize, usize, &'static str)> {
        self.features
            .iter()
            .enumerate()
            .find_map(|(index, feature)| {
                let seen = feature.integer.as_ref()?.when_seen.as_deref()?;
                seen.iter().enumerate().find_map(|(entry, named)| {
                    let check = self.features[..index].iter().find(|earlier| {
                        earlier.name == named.feature
                            && earlier.value == CandidateFeatureValue::Passed
                    });
                    let refused = match check {
                        None => Some(SEEN_FEATURE_NOT_A_CHECK),
                        Some(_)
                            if seen[..entry]
                                .iter()
                                .any(|earlier| earlier.feature == named.feature) =>
                        {
                            Some(SEEN_FEATURE_REPEATED)
                        }
                        Some(check) if self.reads_one_target(check, feature) => {
                            Some(SEEN_FEATURE_OWN_TARGET)
                        }
                        Some(_) => None,
                    };
                    refused.map(|why| (index, entry, why))
                })
            })
    }

    /// Workflow #506 S5 fix round 1: whether the features `check` and `integer` read one target at
    /// one place of a card: both declare the same `target` at the same `offset`, or a slot maps
    /// both names to one target.
    fn reads_one_target(
        &self,
        check: &CandidateFeatureDeclaration,
        integer: &CandidateFeatureDeclaration,
    ) -> bool {
        (check.target.is_some() && check.target == integer.target && check.offset == integer.offset)
            || self.slots.iter().any(|slot| {
                slot.targets
                    .get(&check.name)
                    .is_some_and(|target| slot.targets.get(&integer.name) == Some(target))
            })
    }

    /// Workflow #503 LIST-D (`contracts/candidate-projection.md`, "Budgets"): the most OCR and NN
    /// evaluations one projection of this layout may perform, the one rule every reader of the
    /// budget calls: the layout's declared `provider_evaluations`, else
    /// [`CANDIDATE_PROJECTION_MAX_PROVIDER_EVALUATIONS`]. Admission holds a declared number to
    /// 17..=[`CANDIDATE_PROJECTION_MAX_DECLARED_PROVIDER_EVALUATIONS`].
    pub fn provider_evaluation_budget(&self) -> usize {
        self.provider_evaluations
            .and_then(|declared| usize::try_from(declared).ok())
            .unwrap_or(CANDIDATE_PROJECTION_MAX_PROVIDER_EVALUATIONS)
    }

    /// Declared worst provider time plus waits. Capture/CPU work still uses the original
    /// task and step deadline; this admission lower bound never allocates another budget. A
    /// `repeated_anchor` layout counts its per-instance provider time once for each instance
    /// the provider-evaluation budget lets one projection evaluate, at most `max_instances`
    /// (Workflow #503 LIST-D: the layout's own budget, [`Self::provider_evaluation_budget`]).
    /// Workflow #463 SEL-2L: its shared read takes its timeout once on each frame it serves, as a
    /// `fixed_slots` layout's does, whatever the instances, and leaves the instances what is left
    /// of the evaluation budget after it.
    pub fn maximum_provider_and_wait_ms(&self, evaluator: &RecognitionEvaluator) -> u64 {
        let lookup = |target_id: &str| evaluator.target(target_id).ok();
        // Workflow #396 REC-8: a call the shared read serves takes no provider time of its own;
        // the shared read takes its timeout once on each frame it serves.
        let (served, shared_frames) = shared_calls(
            self,
            evaluator.pack.defaults.match_metric,
            evaluator.pack.coordinate_space,
            &lookup,
            false,
        );
        let shared_ms = self.shared_ocr.as_ref().map_or(0, |shared| {
            shared
                .timeout_ms
                .saturating_mul(u64::try_from(shared_frames.len()).unwrap_or(u64::MAX))
        });
        let provider = sample_calls(self, evaluator.pack.defaults.match_metric)
            .keys()
            .filter(|key| !served.contains(*key))
            .map(|key| match evaluator.target(&key.4).ok() {
                Some(RecognitionTarget::Ocr(target)) => target.timeout_ms,
                Some(RecognitionTarget::Nn(target)) => target.timeout_ms,
                Some(RecognitionTarget::Composite(target)) => target
                    .members
                    .iter()
                    .map(|id| match evaluator.target(id).ok() {
                        Some(RecognitionTarget::Ocr(target)) => target.timeout_ms,
                        Some(RecognitionTarget::Nn(target)) => target.timeout_ms,
                        _ => 0,
                    })
                    .sum(),
                _ => 0,
            })
            .sum::<u64>();
        let instances = match self.kind {
            CandidateLayoutKind::FixedSlots => 1,
            CandidateLayoutKind::RepeatedAnchor => {
                let calls = provider_evaluations(
                    self,
                    evaluator.pack.defaults.match_metric,
                    evaluator.pack.coordinate_space,
                    lookup,
                );
                // Workflow #503 LIST-D: as many as the layout's own budget lets one projection
                // evaluate.
                let budgeted = self
                    .provider_evaluation_budget()
                    .saturating_sub(calls.shared)
                    .checked_div(calls.own)
                    .unwrap_or(0);
                u64::from(self.max_instances.unwrap_or(0))
                    .min(u64::try_from(budgeted).unwrap_or(u64::MAX))
            }
        };
        provider.saturating_mul(instances).saturating_add(shared_ms)
            + (self.required_frames().saturating_sub(1) as u64) * u64::from(self.sample_interval_ms)
    }
}

/// Workflow #396 REC-8: the sample calls of `layout` its shared read serves on every frame, and
/// the frames whose shared read they use. A call is served when it reads an OCR target the read
/// gives text to, at a rectangle known before the frame (the target's own rectangle or
/// `full_frame`, or its rectangle moved to a slot, shifted by the sample's jitter) that lies
/// inside the read's region. A `template_relative` region is known only on the frame, so the
/// count keeps its call; the frame may still serve it. Workflow #428 CFL-2: with `any_chain`, a
/// target counts whatever its chain (the calls the read would serve if the chains were equal).
/// Workflow #463 SEL-2L: a `repeated_anchor` instance's place is known only on the frame, but the
/// layout's read covers its readable band (`validate_shared_ocr`) and the frame's read serves
/// every call of an OCR target it gives text to on an instance inside the band
/// (`SceneEvaluation::layout_shared_text`), so every such call is served.
pub(crate) fn shared_calls<'t>(
    layout: &CandidateLayout,
    default_metric: crate::RecognitionMatchMetric,
    coordinate_space: Option<PackCoordinateSpace>,
    target: &impl Fn(&str) -> Option<&'t RecognitionTarget>,
    any_chain: bool,
) -> (BTreeSet<SampleKey>, BTreeSet<u8>) {
    let mut served = BTreeSet::new();
    let mut frames = BTreeSet::new();
    let Some(shared) = &layout.shared_ocr else {
        return (served, frames);
    };
    let Some(shared_rect) = shared.rect(coordinate_space) else {
        return (served, frames);
    };
    for key in sample_calls(layout, default_metric).into_keys() {
        let Some(RecognitionTarget::Ocr(ocr)) = target(&key.4) else {
            continue;
        };
        let serves = if any_chain {
            shared.would_read_text_of(ocr)
        } else {
            shared.reads_text_of(ocr)
        };
        if !serves {
            continue;
        }
        if layout.kind == CandidateLayoutKind::FixedSlots {
            let (dx, dy) = (i32::from(key.1), i32::from(key.2));
            let region = match (key.5, &ocr.region) {
                (Some((x, y)), PackRegion::Rect(rect)) => PackRect {
                    x: x.saturating_add(dx),
                    y: y.saturating_add(dy),
                    ..*rect
                },
                (None, PackRegion::Rect(rect)) => PackRect {
                    x: rect.x.saturating_add(dx),
                    y: rect.y.saturating_add(dy),
                    ..*rect
                },
                (None, PackRegion::Keyword(value))
                    if value == "full_frame" && dx == 0 && dy == 0 =>
                {
                    match coordinate_space {
                        Some(space) => space_rect(space),
                        None => continue,
                    }
                }
                _ => continue,
            };
            if !rect_is_within(region, shared_rect) {
                continue;
            }
        }
        frames.insert(key.0);
        served.insert(key);
    }
    (served, frames)
}

/// The distinct backend evaluations one projection of `layout` performs; for a
/// `repeated_anchor` layout, those of one instance, which every actionable instance repeats.
fn sample_calls(
    layout: &CandidateLayout,
    default_metric: crate::RecognitionMatchMetric,
) -> BTreeMap<SampleKey, CandidateSampleVariant> {
    let origins = match layout.kind {
        CandidateLayoutKind::FixedSlots => layout
            .slots
            .iter()
            .map(|slot| {
                (
                    PackPoint {
                        x: slot.rect.x,
                        y: slot.rect.y,
                    },
                    Some(slot),
                )
            })
            .collect::<Vec<_>>(),
        CandidateLayoutKind::RepeatedAnchor => vec![(PackPoint { x: 0, y: 0 }, None)],
    };
    let mut calls = BTreeMap::new();
    for (origin, slot) in origins {
        for feature in &layout.features {
            for sample in layout.feature_samples(feature) {
                if let (Some(target), Some(offset)) = (&feature.target, feature.offset) {
                    let placement = PackPoint {
                        x: origin.x.saturating_add(offset.x),
                        y: origin.y.saturating_add(offset.y),
                    };
                    calls.insert(
                        sample_key(sample.effective(default_metric), target, Some(placement)),
                        sample,
                    );
                    continue;
                }
                let Some(slot) = slot else {
                    continue;
                };
                if let Some(target) = slot.targets.get(&feature.name) {
                    calls.insert(
                        sample_key(sample.effective(default_metric), target, None),
                        sample,
                    );
                }
                if let Some(templates) = slot.identity_templates.get(&feature.name) {
                    for template in templates {
                        calls.insert(
                            sample_key(sample.effective(default_metric), &template.target_id, None),
                            sample,
                        );
                    }
                }
            }
        }
    }
    calls
}

/// `Personal` when any of `targets` is not public, otherwise `Public`.
fn strictest_privacy<'t>(
    metadata: &actingcommand_contract::page_projection::VerifiedProjectionMetadata,
    targets: impl IntoIterator<Item = &'t str>,
) -> actingcommand_contract::page_projection::Privacy {
    use actingcommand_contract::page_projection::Privacy;
    if targets
        .into_iter()
        .any(|target| metadata.target_privacy(target) != Some(Privacy::Public))
    {
        Privacy::Personal
    } else {
        Privacy::Public
    }
}

fn candidate_rect(rect: PackRect) -> CandidateRect {
    CandidateRect {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

/// Workflow #506 S5 (`contracts/business-identity-consensus.md`, "A check that stands for a
/// number"): for an `ocr_integer` feature that declares `when_seen`, the first entry, in its order,
/// whose `passed` feature this card already carries as true: that check's value, and the integer it
/// stands for, the entry's number at the check's confidence (checked against the feature's range
/// as a read text is: outside it, `out_of_domain`). A check the card carries as false, or does not
/// carry at all (its slot maps no target to it), is not seen. `None` when no entry holds: the text
/// is read as before.
fn seen_integer(
    feature: &CandidateFeatureDeclaration,
    features: &CandidateFeatureMap,
) -> Option<(CandidateFeature, CandidateFeature)> {
    let integer = feature.integer.as_ref()?;
    integer.when_seen.as_deref()?.iter().find_map(|entry| {
        let Some(CandidateFeature::Boolean {
            value: true,
            confidence,
        }) = features.get(&entry.feature)
        else {
            return None;
        };
        let check = CandidateFeature::Boolean {
            value: true,
            confidence: *confidence,
        };
        let value = match i64::try_from(entry.value) {
            Ok(value) if (integer.min..=integer.max).contains(&entry.value) => {
                CandidateFeature::Integer {
                    value,
                    confidence: *confidence,
                }
            }
            _ => CandidateFeature::Unknown {
                reason: CandidateUnknownReason::OutOfDomain,
                source: None,
            },
        };
        Some((check, value))
    })
}

/// Workflow #506 S5 (`contracts/resource-readings.md`, "A check that stands for the number"): the
/// confidence a check's evaluation gives the reading its `when_seen` entry stands for, in milli
/// within 0..=1000, as a feature of the same evaluation carries it: a template's score, an OCR
/// result's confidence, an NN target's selected score; `None` for a kind that gives none, or an
/// evaluation without one.
pub fn check_confidence_milli(evaluation: &TargetEvaluation) -> Option<u16> {
    confidence_milli(evaluation)
        .ok()
        .flatten()
        .and_then(|milli| u16::try_from(milli.clamp(0, 1000)).ok())
}

fn feature_value(
    feature: &CandidateFeatureDeclaration,
    evaluation: &TargetEvaluation,
) -> Result<Option<CandidateFeature>, CandidateProjectionFailure> {
    let confidence = confidence_milli(evaluation)?;
    Ok(match feature.value {
        CandidateFeatureValue::Passed => Some(CandidateFeature::Boolean {
            value: evaluation.passed,
            confidence: passed_confidence(evaluation, confidence),
        }),
        CandidateFeatureValue::MeasureMilli => {
            measure_milli(evaluation)?.map(|value| CandidateFeature::Integer { value, confidence })
        }
        CandidateFeatureValue::Identity => {
            let identity = feature.identity.as_ref().ok_or_else(|| {
                CandidateProjectionFailure::unmeasurable(evaluation, "has no identity declaration")
            })?;
            let ocr = evaluation.ocr.as_deref().ok_or_else(|| {
                CandidateProjectionFailure::unmeasurable(
                    evaluation,
                    "has no OCR text for its identity",
                )
            })?;
            Some(identity.map_ocr(
                &ocr.text,
                actingcommand_contract::ocr_confidence_milli(ocr.confidence),
            ))
        }
        CandidateFeatureValue::OcrInteger => {
            let integer = feature.integer.as_ref().ok_or_else(|| {
                CandidateProjectionFailure::unmeasurable(evaluation, "has no integer declaration")
            })?;
            let ocr = evaluation.ocr.as_deref().ok_or_else(|| {
                CandidateProjectionFailure::unmeasurable(evaluation, "has no integer OCR evidence")
            })?;
            Some(
                if confidence
                    .is_none_or(|value| value < i64::from(integer.minimum_confidence_milli))
                {
                    CandidateFeature::Unknown {
                        reason: CandidateUnknownReason::LowConfidence,
                        source: None,
                    }
                } else {
                    match integer.parse(ocr.text.trim()) {
                        Ok(value) => CandidateFeature::Integer {
                            value: value as i64,
                            confidence,
                        },
                        Err(_) => CandidateFeature::Unknown {
                            reason: CandidateUnknownReason::OutOfDomain,
                            source: None,
                        },
                    }
                },
            )
        }
        // Workflow #404 FS-2: taken from the instance's anchor match, never from a target.
        CandidateFeatureValue::AnchorMilli => {
            return Err(CandidateProjectionFailure::unmeasurable(
                evaluation,
                "is a target, which an anchor_milli feature does not read",
            ));
        }
    })
}

/// The confidence of a `passed` feature, given `confidence`, the evaluation's own
/// (`confidence_milli`): a template that did not pass is as sure of its "no" as its score is low,
/// so it carries 1000 less its score, the score held to 0..=1000 first; every other verdict, a
/// template's that passed included, carries the evaluation's own.
fn passed_confidence(evaluation: &TargetEvaluation, confidence: Option<i64>) -> Option<i64> {
    if matches!(evaluation.kind, TargetKind::Template) && !evaluation.passed {
        confidence.map(|score| 1000 - score.clamp(0, 1000))
    } else {
        confidence
    }
}

/// The backend's own confidence in integer milli: the template score, the OCR confidence and
/// the selected NN score; none for color, color digest, color share and composite targets, and none
/// when the OCR or NN result carries none.
fn confidence_milli(
    evaluation: &TargetEvaluation,
) -> Result<Option<i64>, CandidateProjectionFailure> {
    match evaluation.kind {
        TargetKind::Template => template_score_milli(evaluation).map(Some),
        TargetKind::Ocr => ocr_confidence_milli(evaluation),
        TargetKind::Nn => nn_score_milli(evaluation),
        TargetKind::Color
        | TargetKind::ColorDigest
        | TargetKind::ColorShare
        | TargetKind::Composite => Ok(None),
        TargetKind::ClickOnly | TargetKind::ValueTest => Err(
            CandidateProjectionFailure::unmeasurable(evaluation, "cannot be evaluated"),
        ),
    }
}

/// `measure_milli`: template `floor(score*1000)`, color `floor(distance*1000)`, color digest
/// `mean_milli`, color share `share_milli` (the larger the nearer, unlike the two before it), OCR
/// the shared confidence conversion and NN `floor(selected_score*1000)`.
fn measure_milli(evaluation: &TargetEvaluation) -> Result<Option<i64>, CandidateProjectionFailure> {
    match evaluation.kind {
        TargetKind::Template => template_score_milli(evaluation).map(Some),
        TargetKind::Color => {
            let color = evaluation.color.as_ref().ok_or_else(|| {
                CandidateProjectionFailure::unmeasurable(evaluation, "carries no color evidence")
            })?;
            floor_milli(&evaluation.id, color.distance).map(Some)
        }
        TargetKind::ColorDigest => {
            let digest = evaluation.color_digest.as_deref().ok_or_else(|| {
                CandidateProjectionFailure::unmeasurable(evaluation, "carries no digest evidence")
            })?;
            Ok(Some(i64::from(digest.mean_milli)))
        }
        TargetKind::ColorShare => {
            let share = evaluation.color_share.as_deref().ok_or_else(|| {
                CandidateProjectionFailure::unmeasurable(evaluation, "carries no share evidence")
            })?;
            Ok(Some(i64::from(share.share_milli)))
        }
        TargetKind::Ocr => ocr_confidence_milli(evaluation),
        TargetKind::Nn => nn_score_milli(evaluation),
        TargetKind::Composite | TargetKind::ClickOnly | TargetKind::ValueTest => Err(
            CandidateProjectionFailure::unmeasurable(evaluation, "has no measure"),
        ),
    }
}

fn template_score_milli(evaluation: &TargetEvaluation) -> Result<i64, CandidateProjectionFailure> {
    let template = evaluation.template.as_ref().ok_or_else(|| {
        CandidateProjectionFailure::unmeasurable(evaluation, "carries no template evidence")
    })?;
    floor_milli(&evaluation.id, template.score)
}

/// The OCR confidence through the one shared conversion of the contract crate
/// (`contracts/resource-readings.md`), so a reading and a feature of the same OCR result agree.
fn ocr_confidence_milli(
    evaluation: &TargetEvaluation,
) -> Result<Option<i64>, CandidateProjectionFailure> {
    let ocr = evaluation.ocr.as_deref().ok_or_else(|| {
        CandidateProjectionFailure::unmeasurable(evaluation, "carries no OCR evidence")
    })?;
    Ok(actingcommand_contract::ocr_confidence_milli(ocr.confidence).map(i64::from))
}

fn nn_score_milli(
    evaluation: &TargetEvaluation,
) -> Result<Option<i64>, CandidateProjectionFailure> {
    let nn = evaluation.nn.as_ref().ok_or_else(|| {
        CandidateProjectionFailure::unmeasurable(evaluation, "carries no NN evidence")
    })?;
    nn.selected_score
        .map(|score| floor_milli(&evaluation.id, score))
        .transpose()
}

/// `floor(value * 1000)`, computed in `f64`, for template, color and NN values.
fn floor_milli(target_id: &str, value: f32) -> Result<i64, CandidateProjectionFailure> {
    let milli = (f64::from(value) * 1000.0).floor();
    if !milli.is_finite() || milli.abs() >= MILLI_MAGNITUDE_LIMIT {
        return Err(CandidateProjectionFailure::new(
            CANDIDATE_FEATURE_FAILED,
            "features",
            format!("target '{target_id}' gave {value}, which has no integer milli value"),
        ));
    }
    Ok(milli as i64)
}

/// Workflow #463 SEL-2L: the OCR and NN evaluations of one projection, in their two parts: `own`,
/// those of the targets read on their own (for a `repeated_anchor` layout, those of one instance,
/// which every actionable instance repeats), and `shared`, the shared read's, one on each frame
/// it serves, whatever the instances.
#[derive(Clone, Copy)]
struct ProviderEvaluations {
    own: usize,
    shared: usize,
}

impl ProviderEvaluations {
    /// The evaluations of a projection whose features are read on `instances` instances: their
    /// own evaluations each, and the shared read's once.
    fn for_instances(self, instances: usize) -> usize {
        self.own
            .saturating_mul(instances)
            .saturating_add(self.shared)
    }
}

/// OCR and NN evaluations one projection of `layout` performs: one per distinct OCR or NN
/// target its slots read, and one per OCR or NN member of each distinct composite they read.
/// For a `repeated_anchor` layout, the evaluations of one instance. Workflow #396 REC-8: a
/// target the shared read serves counts none, and the shared read one on each frame it serves
/// (Workflow #463 SEL-2L: apart, so that a `repeated_anchor` layout's instances do not repeat it).
fn provider_evaluations<'t>(
    layout: &CandidateLayout,
    default_metric: crate::RecognitionMatchMetric,
    coordinate_space: Option<PackCoordinateSpace>,
    target: impl Fn(&str) -> Option<&'t RecognitionTarget>,
) -> ProviderEvaluations {
    let is_provider = |target_id: &str| {
        matches!(
            target(target_id),
            Some(RecognitionTarget::Ocr(_) | RecognitionTarget::Nn(_))
        )
    };
    let (served, shared_frames) =
        shared_calls(layout, default_metric, coordinate_space, &target, false);
    let own = sample_calls(layout, default_metric)
        .into_keys()
        .filter(|key| !served.contains(key))
        .map(|key| match target(&key.4) {
            Some(RecognitionTarget::Ocr(_) | RecognitionTarget::Nn(_)) => 1,
            Some(RecognitionTarget::Composite(composite)) => composite
                .members
                .iter()
                .filter(|member| is_provider(member.as_str()))
                .count(),
            _ => 0,
        })
        .sum::<usize>();
    ProviderEvaluations {
        own,
        shared: shared_frames.len(),
    }
}

/// The wire shape of the schema `0.7` top-level `candidate_layouts`: unknown fields, a field
/// of the other layout kind, wrong JSON types, and a layout kind, order or feature value this
/// runtime does not know are refused with the pointer of the offending field.
pub(crate) fn validate_candidate_layouts_wire(value: &Value) -> RecognitionPackResult<()> {
    let layouts = wire_array(value, "/candidate_layouts")?;
    for (index, layout) in layouts.iter().enumerate() {
        let pointer = format!("/candidate_layouts/{index}");
        let layout = wire_object(layout, LAYOUT_FIELDS, &pointer)?;
        match layout.get("kind") {
            Some(kind) if kind.as_str() == Some("fixed_slots") => {
                reject_unknown_fields(layout, FIXED_SLOTS_FIELDS, &pointer)?
            }
            Some(kind) if kind.as_str() == Some("repeated_anchor") => {
                reject_unknown_fields(layout, REPEATED_ANCHOR_FIELDS, &pointer)?
            }
            Some(kind) => {
                return Err(declaration(
                    format!("{pointer}/kind"),
                    ResourceDeclarationReason::InvalidValue,
                    format!(
                        "{pointer}/kind {kind} is not a layout kind this runtime projects; expected \"fixed_slots\" or \"repeated_anchor\""
                    ),
                ));
            }
            None => {}
        }
        // Workflow #522 S4e (`contracts/resource-declarations.md`, "A box's display anchor"): a
        // layout's display anchor, of either kind, is one of the nine anchor words: a value that is
        // no text is `InvalidType`, a text outside the nine `InvalidValue`, at the member.
        if let Some(anchor) = layout.get(DISPLAY_ANCHOR_MEMBER) {
            let reason = match anchor.as_str() {
                None => Some(ResourceDeclarationReason::InvalidType),
                Some(word) if DisplayAnchor::from_word(word).is_none() => {
                    Some(ResourceDeclarationReason::InvalidValue)
                }
                Some(_) => None,
            };
            if let Some(reason) = reason {
                let field = format!("{pointer}/{DISPLAY_ANCHOR_MEMBER}");
                let message = format!("{field} must be one of the nine anchor words");
                return Err(declaration(field, reason, message));
            }
        }
        if let Some(order) = layout.get("order")
            && !matches!(order.as_str(), Some("top_to_bottom" | "left_to_right"))
        {
            return Err(declaration(
                format!("{pointer}/order"),
                ResourceDeclarationReason::InvalidValue,
                format!("{pointer}/order {order} is not top_to_bottom or left_to_right"),
            ));
        }
        for field in ["instance_rect", "click", "readable_band"] {
            if let Some(rect) = layout.get(field) {
                wire_object(
                    rect,
                    &["x", "y", "width", "height"],
                    &format!("{pointer}/{field}"),
                )?;
            }
        }
        if let Some(shared) = layout.get("shared_ocr") {
            validate_shared_ocr_wire(shared, &format!("{pointer}/shared_ocr"))?;
        }
        // Workflow #503 LIST-D: a layout's own budget of evaluations is an unsigned integer; its
        // bounds are the pack's rules (`validate_candidate_layouts`). Since 0.12.206 the suppression
        // of its instance rectangles too: written `null` it is refused, never taken as left out.
        for member in [LAYOUT_PROVIDER_EVALUATIONS, LAYOUT_INSTANCE_SUPPRESS] {
            if layout
                .get(member)
                .is_some_and(|declared| !declared.is_u64())
            {
                let field = format!("{pointer}/{member}");
                let message = format!("{field} must be an unsigned integer");
                return Err(declaration(
                    field,
                    ResourceDeclarationReason::InvalidType,
                    message,
                ));
            }
        }
        if let Some(features) = layout.get("features") {
            let features_pointer = format!("{pointer}/features");
            for (feature_index, feature) in
                wire_array(features, &features_pointer)?.iter().enumerate()
            {
                let feature_pointer = format!("{features_pointer}/{feature_index}");
                let feature = wire_object(feature, FEATURE_FIELDS, &feature_pointer)?;
                if let Some(offset) = feature.get("offset") {
                    wire_object(offset, &["x", "y"], &format!("{feature_pointer}/offset"))?;
                }
                // Workflow #503 LIST-B.
                if let Some(region) = feature.get("region") {
                    wire_object(
                        region,
                        &["x", "y", "width", "height"],
                        &format!("{feature_pointer}/region"),
                    )?;
                }
                // Workflow #506 S5: an integer's dictionary and its checks, refused at the member
                // their shape rules name; their values are the pack's rules.
                if let Some(integer) = feature.get("integer").and_then(Value::as_object) {
                    let integer_pointer = format!("{feature_pointer}/integer");
                    let refused = integer
                        .get("dictionary")
                        .and_then(actingcommand_contract::integer_dictionary_refusal)
                        .map(|(member, reason)| (format!("dictionary{member}"), reason))
                        .or_else(|| {
                            integer.get("when_seen").and_then(|seen| {
                                actingcommand_contract::when_seen_shape_refusal(seen, "feature")
                                    .map(|(member, reason)| (format!("when_seen{member}"), reason))
                            })
                        });
                    if let Some((member, reason)) = refused {
                        let field = format!("{integer_pointer}/{member}");
                        let message = format!("{field} is refused");
                        return Err(declaration(field, reason, message));
                    }
                }
                if let Some(value) = feature.get("value")
                    && !matches!(
                        value.as_str(),
                        Some(
                            "passed"
                                | "measure_milli"
                                | "identity"
                                | "ocr_integer"
                                | "anchor_milli"
                        )
                    )
                {
                    return Err(declaration(
                        format!("{feature_pointer}/value"),
                        ResourceDeclarationReason::InvalidValue,
                        format!(
                            "{feature_pointer}/value {value} is not passed, measure_milli, identity, ocr_integer or anchor_milli"
                        ),
                    ));
                }
            }
        }
        // Workflow #503 LIST-B: a `repeated_anchor` layout's pools (a `fixed_slots` layout is
        // refused the member above): an object of arrays of entries, each of its four members at
        // most, `other` only `true`.
        if let Some(pools) = layout.get("identity_templates") {
            validate_pools_wire(pools, &format!("{pointer}/identity_templates"), true)?;
        }
        if let Some(slots) = layout.get("slots") {
            let slots_pointer = format!("{pointer}/slots");
            for (slot_index, slot) in wire_array(slots, &slots_pointer)?.iter().enumerate() {
                let slot_pointer = format!("{slots_pointer}/{slot_index}");
                let slot = wire_object(
                    slot,
                    &["rect", "click", "targets", "identity_templates"],
                    &slot_pointer,
                )?;
                // Workflow #503 LIST-B: a slot's pool takes no `other` entry.
                if let Some(pools) = slot.get("identity_templates") {
                    validate_pools_wire(
                        pools,
                        &format!("{slot_pointer}/identity_templates"),
                        false,
                    )?;
                }
                for field in ["rect", "click"] {
                    if let Some(rect) = slot.get(field) {
                        wire_object(
                            rect,
                            &["x", "y", "width", "height"],
                            &format!("{slot_pointer}/{field}"),
                        )?;
                    }
                }
                if let Some(targets) = slot.get("targets") {
                    let targets_pointer = format!("{slot_pointer}/targets");
                    let targets = targets.as_object().ok_or_else(|| {
                        declaration(
                            targets_pointer.clone(),
                            ResourceDeclarationReason::InvalidType,
                            format!("{targets_pointer} must be an object"),
                        )
                    })?;
                    for (name, target_id) in targets {
                        if !target_id.is_string() {
                            let target_pointer =
                                format!("{targets_pointer}/{}", pointer_token(name));
                            return Err(declaration(
                                target_pointer.clone(),
                                ResourceDeclarationReason::InvalidType,
                                format!("{target_pointer} must be a target ID string"),
                            ));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// The package-internal rules of the declared candidate layouts, as messages that start with
/// the pointer of the offending field: IDs, counts and budgets, rectangles inside the
/// coordinate space, feature targets that exist and can be evaluated, the fields of each
/// layout kind, and feature regions read at an offset inside their slot or instance
/// rectangle. A layout's page is checked where the page set is loaded
/// ([`RecognitionPack::validate_candidate_layout_pages`]).
pub(crate) fn validate_candidate_layouts(pack: &RecognitionPack, errors: &mut Vec<String>) {
    let layouts = &pack.candidate_layouts;
    if layouts.is_empty() {
        return;
    }
    if pack.schema_version != SCHEMA_0_7 {
        errors.push(format!(
            "/candidate_layouts requires schema_version '{SCHEMA_0_7}', got '{}'",
            pack.schema_version
        ));
    }
    if layouts.len() > CANDIDATE_PROJECTION_MAX_LAYOUTS_PER_PACKAGE {
        errors.push(format!(
            "/candidate_layouts declares {} layouts above the {CANDIDATE_PROJECTION_MAX_LAYOUTS_PER_PACKAGE}-layout package budget",
            layouts.len()
        ));
    }
    let mut targets = HashMap::new();
    for target in &pack.targets {
        targets.entry(target.id()).or_insert(target);
    }
    let mut layout_ids = HashSet::new();
    let mut page_layouts = HashMap::<&str, usize>::new();
    for (index, layout) in layouts.iter().enumerate() {
        let pointer = format!("/candidate_layouts/{index}");
        let frame_count = layout.required_frames();
        if frame_count > 5
            || (frame_count > 1 && !(1..=1000).contains(&layout.sample_interval_ms))
            || (frame_count == 1 && layout.sample_interval_ms != 0)
        {
            errors.push(format!("{pointer}: multiple frames require sample_interval_ms 1..=1000, a single frame requires 0"));
        }
        let used = layout
            .features
            .iter()
            .flat_map(|feature| layout.feature_samples(feature))
            .map(|sample| usize::from(sample.frame))
            .collect::<BTreeSet<_>>();
        if used != (0..frame_count).collect() {
            errors.push(format!(
                "{pointer}: every captured frame must be consumed by a declared sample"
            ));
        }
        if let Err(error) = validate_candidate_layout_id(&layout.id) {
            errors.push(format!("{pointer}/id: {}", error.detail()));
        } else if !layout_ids.insert(layout.id.as_str()) {
            errors.push(format!(
                "{pointer}/id: candidate layout '{}' is declared more than once",
                layout.id
            ));
        }
        if layout.page_id.is_empty()
            || layout.page_id.len() > PAGE_ID_MAX_BYTES
            || layout.page_id.chars().any(char::is_control)
        {
            errors.push(format!(
                "{pointer}/page_id: the page ID is empty, longer than {PAGE_ID_MAX_BYTES} bytes or holds a control character"
            ));
        }
        let page_count = page_layouts.entry(layout.page_id.as_str()).or_default();
        *page_count += 1;
        if *page_count == CANDIDATE_PROJECTION_MAX_LAYOUTS_PER_PAGE + 1 {
            errors.push(format!(
                "{pointer}/page_id: page '{}' declares more than {CANDIDATE_PROJECTION_MAX_LAYOUTS_PER_PAGE} candidate layouts",
                layout.page_id
            ));
        }
        if !(1..=CANDIDATE_PROJECTION_MAX_FEATURES).contains(&layout.features.len()) {
            errors.push(format!(
                "{pointer}/features must declare 1..={CANDIDATE_PROJECTION_MAX_FEATURES} features, got {}",
                layout.features.len()
            ));
        }
        let mut features = HashMap::new();
        for (feature_index, feature) in layout.features.iter().enumerate() {
            if (feature.value == CandidateFeatureValue::OcrInteger) != feature.integer.is_some() {
                errors.push(format!("{pointer}/features/{feature_index}: ocr_integer value and integer declaration must appear together"));
            }
            if let Some(integer) = &feature.integer
                && let Err(error) = integer.validate()
            {
                errors.push(format!(
                    "{pointer}/features/{feature_index}/integer: {error}"
                ));
            }
            if let Some(consensus) = &feature.consensus
                && let Err(error) = consensus.validate(feature.value)
            {
                errors.push(format!(
                    "{pointer}/features/{feature_index}/consensus: {error}"
                ));
            }
            if (feature.value == CandidateFeatureValue::Identity) != feature.identity.is_some() {
                errors.push(format!("{pointer}/features/{feature_index}: identity value and declaration must appear together"));
            }
            if let Some(identity) = &feature.identity
                && let Err(error) = identity.validate()
            {
                errors.push(format!(
                    "{pointer}/features/{feature_index}/identity: {error}"
                ));
            }
            if let Err(error) = validate_candidate_feature_name(&feature.name) {
                errors.push(format!(
                    "{pointer}/features/{feature_index}/name: {}",
                    error.detail()
                ));
            } else if features
                .insert(feature.name.as_str(), feature.value)
                .is_some()
            {
                errors.push(format!(
                    "{pointer}/features/{feature_index}/name: feature '{}' is declared more than once",
                    feature.name
                ));
            }
            let feature_pointer = format!("{pointer}/features/{feature_index}");
            // Workflow #404 FS-2: the score of an instance's own anchor match, which only a
            // `repeated_anchor` instance has; it reads no target.
            if feature.value == CandidateFeatureValue::AnchorMilli {
                if layout.kind != CandidateLayoutKind::RepeatedAnchor {
                    errors.push(format!(
                        "{feature_pointer}/value: anchor_milli is the score of a repeated_anchor instance's anchor match; a fixed_slots layout has no anchor"
                    ));
                }
                if feature.target.is_some() || feature.offset.is_some() {
                    errors.push(format!(
                        "{feature_pointer}: an anchor_milli feature reads no target and takes no offset"
                    ));
                }
            }
            // Workflow #503 LIST-B: `region` is a picture identity's of a `repeated_anchor`
            // layout, which reads no target at an offset.
            if let Some(region) = feature.region {
                let picture = feature.identity.as_ref().is_some_and(|identity| {
                    matches!(
                        identity.recognition,
                        CandidateIdentityRecognition::IconTemplates { .. }
                    )
                });
                if layout.kind != CandidateLayoutKind::RepeatedAnchor || !picture {
                    errors.push(format!(
                        "{feature_pointer}/region: only a picture identity feature of a repeated_anchor layout declares a region"
                    ));
                }
                if feature.target.is_some() || feature.offset.is_some() {
                    errors.push(format!(
                        "{feature_pointer}/region: a feature scored in a region reads no target at an offset"
                    ));
                }
                if region.width <= 0 || region.height <= 0 {
                    errors.push(format!(
                        "{feature_pointer}/region dimensions must be positive: {}x{}",
                        region.width, region.height
                    ));
                }
            }
            match (&feature.target, feature.offset) {
                (None, None) => {}
                (Some(target_id), Some(_)) => validate_placed_feature(
                    pack,
                    &targets,
                    feature,
                    target_id,
                    &feature_pointer,
                    errors,
                ),
                _ => errors.push(format!(
                    "{feature_pointer}: target and offset must appear together"
                )),
            }
        }
        // Workflow #506 S5: each check an integer's `when_seen` names is a `passed` feature of
        // this layout declared before it, judged first on the same card; (fix round 1) named
        // once, and not one that reads the integer's own target.
        if let Some((feature_index, entry, why)) = layout.misplaced_seen_feature() {
            errors.push(format!(
                "{pointer}/features/{feature_index}/integer/when_seen/{entry}/feature: {why}"
            ));
        }
        match layout.kind {
            CandidateLayoutKind::FixedSlots => {
                validate_fixed_slots_fields(layout, &pointer, errors)
            }
            CandidateLayoutKind::RepeatedAnchor => {
                validate_repeated_anchor(pack, &targets, layout, &pointer, errors)
            }
        }
        if layout.kind == CandidateLayoutKind::FixedSlots
            && !(1..=CANDIDATE_PROJECTION_MAX_CANDIDATES).contains(&layout.slots.len())
        {
            errors.push(format!(
                "{pointer}/slots must declare 1..={CANDIDATE_PROJECTION_MAX_CANDIDATES} slots, got {}",
                layout.slots.len()
            ));
        }
        for (slot_index, slot) in layout.slots.iter().enumerate() {
            let slot_pointer = format!("{pointer}/slots/{slot_index}");
            for (field, rect) in [("rect", slot.rect), ("click", slot.click)] {
                let label = format!("{slot_pointer}/{field}");
                validate_rect_shape(rect, &label, errors);
                validate_region_within_coordinate_space(
                    &PackRegion::Rect(rect),
                    pack.coordinate_space,
                    &label,
                    errors,
                );
            }
            for (name, target_id) in &slot.targets {
                let target_pointer = format!("{slot_pointer}/targets/{}", pointer_token(name));
                let Some(value) = features.get(name.as_str()) else {
                    errors.push(format!(
                        "{target_pointer}: '{name}' is not a feature of candidate layout '{}'",
                        layout.id
                    ));
                    continue;
                };
                if layout
                    .features
                    .iter()
                    .any(|feature| feature.name == *name && feature.target.is_some())
                {
                    errors.push(format!(
                        "{target_pointer}: feature '{name}' reads its own target at an offset"
                    ));
                }
                match targets.get(target_id.as_str()).copied() {
                    None => errors.push(format!(
                        "{target_pointer}: target '{target_id}' does not exist"
                    )),
                    Some(RecognitionTarget::ClickOnly(_)) => errors.push(format!(
                        "{target_pointer}: target '{target_id}' is click-only and cannot be evaluated"
                    )),
                    // A region between two templates is read on its own, never as a slot's.
                    Some(target)
                        if crate::between_templates::reads_between_templates(
                            pack,
                            target.id(),
                        ) =>
                    {
                        errors.push(format!(
                            "{target_pointer}: target '{target_id}' reads between two templates, which a candidate layout does not read"
                        ))
                    }
                    Some(RecognitionTarget::Composite(_))
                        if *value == CandidateFeatureValue::MeasureMilli =>
                    {
                        errors.push(format!(
                            "{target_pointer}: composite target '{target_id}' has no measure; a composite feature is 'passed'"
                        ))
                    }
                    Some(target) if matches!(*value, CandidateFeatureValue::Identity | CandidateFeatureValue::OcrInteger) && !matches!(target, RecognitionTarget::Ocr(_)) => {
                        errors.push(format!("{target_pointer}: identity target must be OCR; icon identities use identity_templates"));
                    }
                    Some(_) => {}
                }
            }
            for feature in &layout.features {
                if let Some(consensus) = &feature.consensus {
                    let ids = slot
                        .targets
                        .get(&feature.name)
                        .into_iter()
                        .map(String::as_str)
                        .chain(
                            slot.identity_templates
                                .get(&feature.name)
                                .into_iter()
                                .flatten()
                                .map(|template| template.target_id.as_str()),
                        );
                    for id in ids {
                        if let Some(target) = targets.get(id) {
                            crate::target_consensus::validate_sample_variants(
                                pack,
                                target,
                                &consensus.samples,
                                errors,
                            );
                            for sample in &consensus.samples {
                                match sample.target(target) {
                                    Err(error) => errors.push(format!(
                                        "{slot_pointer}/{}: {}",
                                        feature.name,
                                        error.message()
                                    )),
                                    Ok(target) => {
                                        let region = match &target {
                                            RecognitionTarget::Ocr(target) => target.region.clone(),
                                            RecognitionTarget::Template(target) => {
                                                target.region.clone()
                                            }
                                            RecognitionTarget::Color(target) => {
                                                PackRegion::Rect(target.region)
                                            }
                                            RecognitionTarget::ColorDigest(target) => {
                                                PackRegion::Rect(target.region)
                                            }
                                            _ => continue,
                                        };
                                        validate_region_within_coordinate_space(
                                            &region,
                                            pack.coordinate_space,
                                            &slot_pointer,
                                            errors,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                let Some(identity) = &feature.identity else {
                    continue;
                };
                let pool = slot.identity_templates.get(&feature.name);
                match &identity.recognition {
                    CandidateIdentityRecognition::OcrAliases { .. } if pool.is_some() => errors
                        .push(format!(
                            "{slot_pointer}: OCR identity cannot carry an icon pool"
                        )),
                    CandidateIdentityRecognition::IconTemplates { .. } => {
                        if slot.targets.contains_key(&feature.name) {
                            errors.push(format!(
                                "{slot_pointer}: icon identity cannot also name an OCR target"
                            ));
                        }
                        let Some(pool) = pool else {
                            errors.push(format!(
                                "{slot_pointer}: icon identity has no template pool"
                            ));
                            continue;
                        };
                        if !(1..=crate::candidate_identity::MAX_IDENTITY_TEMPLATES)
                            .contains(&pool.len())
                        {
                            errors.push(format!(
                                "{slot_pointer}: icon pool must contain 1..=16 templates"
                            ));
                        }
                        let mut distinct = BTreeSet::new();
                        for template in pool {
                            if !distinct.insert(&template.target_id)
                                || !matches!(
                                    targets.get(template.target_id.as_str()),
                                    Some(RecognitionTarget::Template(_))
                                )
                                || !identity.entries.iter().any(|entry| {
                                    entry.id == template.id && entry.variant == template.variant
                                })
                            {
                                errors.push(format!("{slot_pointer}: icon pool has an invalid, duplicate or out-of-domain template '{}'", template.target_id));
                            }
                        }
                    }
                    _ => {}
                }
            }
            for feature in &layout.features {
                let origin = PackPoint {
                    x: slot.rect.x,
                    y: slot.rect.y,
                };
                if placed_regions(&targets, layout, feature)
                    .into_iter()
                    .filter_map(|region| offset_rect(origin, region))
                    .any(|region| !rect_is_within(region, slot.rect))
                {
                    errors.push(format!(
                        "{slot_pointer}: feature '{}' read at an offset lies outside the slot rect",
                        feature.name
                    ));
                }
            }
            for name in slot.identity_templates.keys() {
                if !layout
                    .features
                    .iter()
                    .any(|feature| feature.name == *name && feature.identity.is_some())
                {
                    errors.push(format!(
                        "{slot_pointer}/identity_templates/{name}: undeclared identity feature"
                    ));
                }
            }
            for id in slot.targets.values().chain(
                slot.identity_templates
                    .values()
                    .flatten()
                    .map(|template| &template.target_id),
            ) {
                if pack.target_consensus.contains_key(id)
                    || matches!(targets.get(id.as_str()), Some(RecognitionTarget::Composite(composite)) if composite.members.iter().any(|member| pack.target_consensus.contains_key(member)))
                {
                    errors.push(format!("{slot_pointer}: candidate feature '{id}' requires raw targets throughout its reference closure"));
                }
            }
        }
        let provider = provider_evaluations(
            layout,
            pack.defaults.match_metric,
            pack.coordinate_space,
            |target_id| targets.get(target_id).copied(),
        )
        .for_instances(1);
        // Workflow #503 LIST-D: the layout's own budget, raised only, 17..=64, as `max_instances`
        // is bounded; the count is held to the budget the layout gives itself.
        let raised = CANDIDATE_PROJECTION_MAX_PROVIDER_EVALUATIONS + 1
            ..=CANDIDATE_PROJECTION_MAX_DECLARED_PROVIDER_EVALUATIONS;
        if layout.provider_evaluations.is_some_and(|declared| {
            !usize::try_from(declared).is_ok_and(|count| raised.contains(&count))
        }) {
            errors.push(format!(
                "{pointer}/{LAYOUT_PROVIDER_EVALUATIONS} must be {}..={}",
                raised.start(),
                raised.end()
            ));
        }
        let budget = layout.provider_evaluation_budget();
        if provider > budget {
            let field = match layout.kind {
                CandidateLayoutKind::FixedSlots => "slots",
                CandidateLayoutKind::RepeatedAnchor => "features",
            };
            errors.push(format!(
                "{pointer}/{field}: {provider} OCR and NN evaluations exceed the {budget}-evaluation projection budget"
            ));
        }
        if let Some(shared) = &layout.shared_ocr {
            validate_shared_ocr(pack, &targets, layout, shared, &pointer, errors);
        }
    }
}

/// Workflow #396 REC-8: a layout's `shared_ocr` reads a rectangle inside `coordinate_space` or
/// `full_frame` with the detector and a declared line merge, within the OCR timeout, and gives
/// text to at least one OCR target its slots or features read (a shared read nothing uses is
/// refused). Workflow #463 SEL-2L: a `repeated_anchor` layout declares it too (a `fixed_slots`
/// layout only before it), and its region covers the layout's `readable_band`, or the whole
/// frame when the layout declares none.
fn validate_shared_ocr(
    pack: &RecognitionPack,
    targets: &HashMap<&str, &RecognitionTarget>,
    layout: &CandidateLayout,
    shared: &CandidateSharedOcr,
    pointer: &str,
    errors: &mut Vec<String>,
) {
    let pointer = format!("{pointer}/shared_ocr");
    let region = format!("{pointer}/region");
    match &shared.region {
        PackRegion::Rect(rect) => {
            validate_rect_shape(*rect, &region, errors);
            validate_region_within_coordinate_space(
                &shared.region,
                pack.coordinate_space,
                &region,
                errors,
            );
        }
        PackRegion::Keyword(value) if value == "full_frame" => {}
        _ => errors.push(format!(
            "{region}: a shared read reads a rectangle or full_frame"
        )),
    }
    if layout.kind == CandidateLayoutKind::RepeatedAnchor
        && !shared.covers_band(layout.readable_band, pack.coordinate_space)
    {
        errors.push(format!(
            "{region}: the shared read of a repeated_anchor layout covers its readable_band, or the whole frame when it declares none"
        ));
    }
    match (shared.blocks, shared.line_merge) {
        (OcrLocateBlocks::Region, _) => errors.push(format!(
            "{pointer}/blocks: a shared read runs the detector; blocks must be 'detect'"
        )),
        (OcrLocateBlocks::Detect, None) => errors.push(format!(
            "{pointer}/line_merge: blocks 'detect' requires line_merge"
        )),
        (OcrLocateBlocks::Detect, Some(OcrLocateLineMerge::Factor(factor)))
            if factor.gap_factor > crate::text_locate::TEXT_LOCATE_MAX_GAP_FACTOR =>
        {
            errors.push(format!(
                "{pointer}/line_merge/gap_factor must be in 0..={}",
                crate::text_locate::TEXT_LOCATE_MAX_GAP_FACTOR
            ))
        }
        _ => {}
    }
    if !(1..=MAX_SHARED_OCR_TIMEOUT_MS).contains(&shared.timeout_ms) {
        errors.push(format!(
            "{pointer}/timeout_ms must be in 1..={MAX_SHARED_OCR_TIMEOUT_MS}"
        ));
    }
    // Workflow #463 SEL-GRID G2: the lines of the name boxes, which the read sends with the name
    // boxes it places before the frame's read, so no target it gives text to may be placed only on
    // the frame (`template_relative`), whose box is never sent.
    if let Some(lines) = shared.lines {
        if !(1..=NAME_BOX_LINES_MAX).contains(&lines.max) {
            errors.push(format!(
                "{pointer}/lines/max must be in 1..={NAME_BOX_LINES_MAX}"
            ));
        }
        if lines.line_height < NAME_BOX_LINE_HEIGHT_MIN {
            errors.push(format!(
                "{pointer}/lines/line_height must be at least {NAME_BOX_LINE_HEIGHT_MIN}"
            ));
        }
        // OCR-BAND: the band is a strip of one line, no lower than a strip and no taller than the
        // line.
        if let Some(band_height) = lines.band_height
            && !(NAME_BOX_BAND_HEIGHT_MIN..=lines.line_height).contains(&band_height)
        {
            errors.push(format!(
                "{pointer}/lines/band_height must be in {NAME_BOX_BAND_HEIGHT_MIN}..=line_height ({})",
                lines.line_height
            ));
        }
        let placed_on_frame = sample_calls(layout, pack.defaults.match_metric)
            .into_keys()
            .filter(|key| {
                matches!(
                    targets.get(key.4.as_str()).copied(),
                    Some(RecognitionTarget::Ocr(target))
                        if shared.reads_text_of(target)
                            && matches!(target.region, PackRegion::TemplateRelative(_))
                )
            })
            .map(|key| key.4)
            .collect::<BTreeSet<_>>();
        for target_id in placed_on_frame {
            errors.push(format!(
                "{pointer}/lines: the read gives text to '{target_id}', whose region is template_relative; a read that declares lines sends the name boxes it places before the frame, which such a region is not"
            ));
        }
    }
    // Workflow #428 CFL-2: a target serves only with the read's chain.
    let (served, _) = shared_calls(
        layout,
        pack.defaults.match_metric,
        pack.coordinate_space,
        &|target_id: &str| targets.get(target_id).copied(),
        false,
    );
    if served.is_empty() {
        errors.push(format!(
            "{pointer}: no slot or feature target reads its text from the shared read"
        ));
    }
}

impl RecognitionPack {
    /// Workflow #428 CFL-2 (design CF v2 §5.6, the resource side's request): each OCR target a
    /// `fixed_slots` layout's slots or features read inside its shared read (Workflow #463
    /// SEL-2L: or a `repeated_anchor` layout's features read), with the read's model and
    /// languages, whose chain differs from the read's (colors in another order too), so that it
    /// reads on its own instead: `(layout index, target id)`, once per pair, in layout order and
    /// then in the order of the layout's sample calls. `standard-pack check` warns of each.
    pub fn preprocess_divergences(&self) -> Vec<(usize, String)> {
        let lookup = |target_id: &str| self.targets.iter().find(|target| target.id() == target_id);
        let mut divergences = Vec::new();
        for (index, layout) in self.candidate_layouts.iter().enumerate() {
            let Some(shared) = &layout.shared_ocr else {
                continue;
            };
            let (would, _) = shared_calls(
                layout,
                self.defaults.match_metric,
                self.coordinate_space,
                &lookup,
                true,
            );
            for key in would {
                let Some(RecognitionTarget::Ocr(target)) = lookup(&key.4) else {
                    continue;
                };
                let pair = (index, key.4);
                if target.preprocess != shared.preprocess && !divergences.contains(&pair) {
                    divergences.push(pair);
                }
            }
        }
        divergences
    }
}

/// A feature that reads its own target at an offset: the target exists, it is a template, OCR,
/// color or color digest target with a rectangle region (`nn` and `composite` features cannot
/// move), a template's color check is relative to its match, an identity or integer feature
/// reads OCR, an icon identity reads its pool instead, and the target is raw.
fn validate_placed_feature(
    pack: &RecognitionPack,
    targets: &HashMap<&str, &RecognitionTarget>,
    feature: &CandidateFeatureDeclaration,
    target_id: &str,
    pointer: &str,
    errors: &mut Vec<String>,
) {
    let target_pointer = format!("{pointer}/target");
    let target = targets.get(target_id).copied();
    match target {
        None => errors.push(format!(
            "{target_pointer}: target '{target_id}' does not exist"
        )),
        Some(RecognitionTarget::Template(template)) => {
            if !matches!(template.region, PackRegion::Rect(_)) {
                errors.push(format!(
                    "{target_pointer}: template '{target_id}' read at an offset needs a rectangle region"
                ));
            }
            if template
                .color_check
                .as_ref()
                .is_some_and(|check| !matches!(check.region, PackRegion::TemplateRelative(_)))
            {
                errors.push(format!(
                    "{target_pointer}: template '{target_id}' read at an offset may declare only a template_relative color_check"
                ));
            }
        }
        Some(RecognitionTarget::Ocr(ocr)) => {
            if !matches!(ocr.region, PackRegion::Rect(_)) {
                errors.push(format!(
                    "{target_pointer}: OCR target '{target_id}' read at an offset needs a rectangle region"
                ));
            }
        }
        Some(RecognitionTarget::Color(_) | RecognitionTarget::ColorDigest(_)) => {}
        Some(
            RecognitionTarget::Nn(_)
            | RecognitionTarget::ColorShare(_)
            | RecognitionTarget::Composite(_)
            | RecognitionTarget::ClickOnly(_)
            | RecognitionTarget::ValueTest(_),
        ) => errors.push(format!(
            "{target_pointer}: target '{target_id}' cannot be read at an offset; such a feature reads a template, color, color_digest or ocr target"
        )),
    }
    if matches!(
        feature.value,
        CandidateFeatureValue::Identity | CandidateFeatureValue::OcrInteger
    ) && !matches!(target, Some(RecognitionTarget::Ocr(_)))
    {
        errors.push(format!(
            "{target_pointer}: identity target must be OCR; icon identities use identity_templates"
        ));
    }
    if feature.identity.as_ref().is_some_and(|identity| {
        matches!(
            identity.recognition,
            CandidateIdentityRecognition::IconTemplates { .. }
        )
    }) {
        errors.push(format!(
            "{pointer}/identity: an icon identity reads its template pool, not a target at an offset"
        ));
    }
    if pack.target_consensus.contains_key(target_id) {
        errors.push(format!(
            "{target_pointer}: candidate feature '{target_id}' requires raw targets throughout its reference closure"
        ));
    }
    if let (Some(consensus), Some(target)) = (&feature.consensus, target) {
        for sample in &consensus.samples {
            if let Err(error) = sample.target(target) {
                errors.push(format!("{pointer}/consensus: {}", error.message()));
            }
        }
    }
}

/// The rectangles a feature read at an offset covers, relative to its instance's origin: one
/// per sample, each with the target's own size, shifted by the sample's jitter. Empty for a
/// feature without an offset or whose target has no rectangle region.
fn placed_regions(
    targets: &HashMap<&str, &RecognitionTarget>,
    layout: &CandidateLayout,
    feature: &CandidateFeatureDeclaration,
) -> Vec<PackRect> {
    let (Some(target_id), Some(offset)) = (&feature.target, feature.offset) else {
        return Vec::new();
    };
    let size = match targets.get(target_id.as_str()).copied() {
        Some(RecognitionTarget::Template(template)) => match template.region {
            PackRegion::Rect(rect) => rect,
            _ => return Vec::new(),
        },
        Some(RecognitionTarget::Ocr(ocr)) => match ocr.region {
            PackRegion::Rect(rect) => rect,
            _ => return Vec::new(),
        },
        Some(RecognitionTarget::Color(color)) => color.region,
        Some(RecognitionTarget::ColorDigest(digest)) => digest.region,
        _ => return Vec::new(),
    };
    layout
        .feature_samples(feature)
        .into_iter()
        .map(|sample| PackRect {
            x: offset.x.saturating_add(i32::from(sample.dx)),
            y: offset.y.saturating_add(i32::from(sample.dy)),
            width: size.width,
            height: size.height,
        })
        .collect()
}

/// A `fixed_slots` layout declares none of the `repeated_anchor` fields.
fn validate_fixed_slots_fields(layout: &CandidateLayout, pointer: &str, errors: &mut Vec<String>) {
    for (field, declared) in [
        ("anchor", layout.anchor.is_some()),
        ("max_instances", layout.max_instances.is_some()),
        ("order", layout.order.is_some()),
        ("suppress_iou_milli", layout.suppress_iou_milli.is_some()),
        (
            LAYOUT_INSTANCE_SUPPRESS,
            layout.instance_suppress_iou_milli.is_some(),
        ),
        ("instance_rect", layout.instance_rect.is_some()),
        ("click", layout.click.is_some()),
        ("readable_band", layout.readable_band.is_some()),
        // Workflow #503 LIST-B.
        ("identity_templates", !layout.identity_templates.is_empty()),
    ] {
        if declared {
            errors.push(format!(
                "{pointer}/{field}: only a repeated_anchor layout declares it"
            ));
        }
    }
}

/// A `repeated_anchor` layout: a static template anchor, 1..=64 instances, an order, a
/// suppression of 0..=999 milli (and, since 0.12.206, one of its instance rectangles, of
/// 0..=999 too), non-empty instance and click rectangles, a readable band
/// inside the coordinate space, no slots, features that each read a target at an offset whose
/// regions lie inside the instance rectangle (Workflow #404 FS-2: an `anchor_milli` feature
/// reads none), and same-frame consensus only (a scan layout cannot capture further frames,
/// Workflow #308 S0 section 1.8). Workflow #404 FS-1: the anchor may declare `mask` and
/// `scales`.
fn validate_repeated_anchor(
    pack: &RecognitionPack,
    targets: &HashMap<&str, &RecognitionTarget>,
    layout: &CandidateLayout,
    pointer: &str,
    errors: &mut Vec<String>,
) {
    if !layout.slots.is_empty() {
        errors.push(format!(
            "{pointer}/slots: a repeated_anchor layout declares no slots"
        ));
    }
    let anchor_pointer = format!("{pointer}/anchor");
    match layout.anchor.as_deref() {
        None => errors.push(format!("{anchor_pointer}: the layout names no anchor")),
        Some(anchor) => {
            match targets.get(anchor).copied() {
                Some(RecognitionTarget::Template(template)) => {
                    if matches!(template.region, PackRegion::TemplateRelative(_)) {
                        errors.push(format!(
                            "{anchor_pointer}: the search region must be static"
                        ));
                    }
                    if template.color_check.as_ref().is_some_and(|check| {
                        !matches!(check.region, PackRegion::TemplateRelative(_))
                    }) {
                        errors.push(format!(
                            "{anchor_pointer}: its color_check must be template_relative"
                        ));
                    }
                    if pack.target_consensus.contains_key(anchor) {
                        errors.push(format!("{anchor_pointer}: '{anchor}' must be a raw target"));
                    }
                }
                _ => errors.push(format!(
                    "{anchor_pointer}: '{anchor}' is not a template target"
                )),
            }
        }
    }
    if !layout.max_instances.is_some_and(|max| {
        usize::try_from(max)
            .is_ok_and(|max| (1..=CANDIDATE_PROJECTION_MAX_CANDIDATES).contains(&max))
    }) {
        errors.push(format!(
            "{pointer}/max_instances must be 1..={CANDIDATE_PROJECTION_MAX_CANDIDATES}"
        ));
    }
    if layout.order.is_none() {
        errors.push(format!(
            "{pointer}/order: a repeated_anchor layout declares top_to_bottom or left_to_right"
        ));
    }
    for (field, milli) in [
        ("suppress_iou_milli", layout.suppress_iou_milli),
        (LAYOUT_INSTANCE_SUPPRESS, layout.instance_suppress_iou_milli),
    ] {
        if milli.is_some_and(|milli| milli > MAX_SUPPRESS_IOU_MILLI) {
            errors.push(format!(
                "{pointer}/{field} must be 0..={MAX_SUPPRESS_IOU_MILLI}"
            ));
        }
    }
    for (field, rect) in [
        ("instance_rect", layout.instance_rect),
        ("click", layout.click),
    ] {
        match rect {
            None => errors.push(format!(
                "{pointer}/{field}: a repeated_anchor layout declares it"
            )),
            Some(rect) if rect.width <= 0 || rect.height <= 0 => errors.push(format!(
                "{pointer}/{field} dimensions must be positive: {}x{}",
                rect.width, rect.height
            )),
            Some(_) => {}
        }
    }
    if let Some(band) = layout.readable_band {
        let label = format!("{pointer}/readable_band");
        validate_rect_shape(band, &label, errors);
        validate_region_within_coordinate_space(
            &PackRegion::Rect(band),
            pack.coordinate_space,
            &label,
            errors,
        );
    }
    for (feature_index, feature) in layout.features.iter().enumerate() {
        let feature_pointer = format!("{pointer}/features/{feature_index}");
        // Workflow #503 LIST-B: a picture identity is scored in its `region` from the layout's
        // pool, and reads no target at an offset.
        let picture = feature.identity.as_ref().is_some_and(|identity| {
            matches!(
                identity.recognition,
                CandidateIdentityRecognition::IconTemplates { .. }
            )
        });
        if picture {
            validate_layout_pool(
                pack,
                targets,
                layout,
                feature,
                (pointer, &feature_pointer),
                errors,
            );
        }
        // Workflow #404 FS-2: an `anchor_milli` feature reads its instance's anchor match.
        if feature.value != CandidateFeatureValue::AnchorMilli
            && !picture
            && (feature.target.is_none() || feature.offset.is_none())
        {
            errors.push(format!(
                "{feature_pointer}: a repeated_anchor feature reads a target at an offset"
            ));
        }
        if feature
            .consensus
            .as_ref()
            .is_some_and(|consensus| consensus.samples.iter().any(|sample| sample.frame != 0))
        {
            errors.push(format!(
                "{feature_pointer}/consensus: a repeated_anchor layout samples one frame; consensus over more than one frame is refused"
            ));
        }
        if let Some(instance_rect) = layout.instance_rect
            && placed_regions(targets, layout, feature)
                .into_iter()
                .any(|region| !rect_is_within(region, instance_rect))
        {
            errors.push(format!(
                "{feature_pointer}/offset: the feature region lies outside instance_rect"
            ));
        }
    }
    // Workflow #503 LIST-B: every pool names a picture identity feature of the layout.
    for name in layout.identity_templates.keys() {
        let declared = layout.features.iter().any(|feature| {
            feature.name == *name
                && feature.identity.as_ref().is_some_and(|identity| {
                    matches!(
                        identity.recognition,
                        CandidateIdentityRecognition::IconTemplates { .. }
                    )
                })
        });
        if !declared {
            errors.push(format!(
                "{pointer}/identity_templates/{}: the layout declares no picture identity feature of this name",
                pointer_token(name)
            ));
        }
    }
}

/// Workflow #503 LIST-B (`contracts/selection-graph.md`, "Rules"; `contracts/business-identity-
/// consensus.md`, "A layout's pool"): the picture identity `feature` of the `repeated_anchor`
/// layout `layout` at `pointer` declares a `region` with a positive size that lies, for each of
/// its samples, inside `instance_rect`, and the layout declares its pool: 1 to
/// [`crate::MAX_LAYOUT_IDENTITY_TEMPLATES`] entries, at least one of them a key entry, no target
/// twice; a key entry `{id, variant?}` names an entry of the feature's identity and declares no
/// `other`; an `other` entry names no `id` and no `variant`; every entry's target is a raw
/// `template` target without `mask`, `scales`, `unique` or `luma_floor`, whose `color_check`, when
/// it declares one, is `template_relative`. Each refusal names its pointer.
fn validate_layout_pool(
    pack: &RecognitionPack,
    targets: &HashMap<&str, &RecognitionTarget>,
    layout: &CandidateLayout,
    feature: &CandidateFeatureDeclaration,
    (pointer, feature_pointer): (&str, &str),
    errors: &mut Vec<String>,
) {
    let Some(identity) = &feature.identity else {
        return;
    };
    match (feature.region, layout.instance_rect) {
        (None, _) => errors.push(format!(
            "{feature_pointer}/region: a picture identity of a repeated_anchor layout declares the region its pool is scored in"
        )),
        (Some(region), Some(instance_rect)) => {
            let outside = layout.feature_samples(feature).into_iter().any(|sample| {
                let shifted = PackRect {
                    x: region.x.saturating_add(i32::from(sample.dx)),
                    y: region.y.saturating_add(i32::from(sample.dy)),
                    ..region
                };
                !rect_is_within(shifted, instance_rect)
            });
            if outside {
                errors.push(format!(
                    "{feature_pointer}/region: the feature region lies outside instance_rect"
                ));
            }
        }
        (Some(_), None) => {}
    }
    let pool_pointer = format!(
        "{pointer}/identity_templates/{}",
        pointer_token(&feature.name)
    );
    let Some(pool) = layout.identity_templates.get(&feature.name) else {
        errors.push(format!(
            "{pool_pointer}: a picture identity of a repeated_anchor layout has no pool"
        ));
        return;
    };
    if !(1..=crate::MAX_LAYOUT_IDENTITY_TEMPLATES).contains(&pool.len()) {
        errors.push(format!(
            "{pool_pointer}: a layout's pool holds 1..={} entries, got {}",
            crate::MAX_LAYOUT_IDENTITY_TEMPLATES,
            pool.len()
        ));
    }
    if !pool.iter().any(|entry| entry.keyed().is_some()) {
        errors.push(format!(
            "{pool_pointer}: a layout's pool holds at least one key entry"
        ));
    }
    let mut distinct = BTreeSet::new();
    for (index, entry) in pool.iter().enumerate() {
        let entry_pointer = format!("{pool_pointer}/{index}");
        if !distinct.insert(entry.target_id.as_str()) {
            errors.push(format!(
                "{entry_pointer}/target_id: target '{}' is named by an earlier entry of the pool",
                entry.target_id
            ));
        }
        if entry.other {
            if entry.id.is_some() || entry.variant.is_some() {
                errors.push(format!(
                    "{entry_pointer}: an other entry names no id and no variant"
                ));
            }
        } else {
            let in_domain = entry.id.as_ref().is_some_and(|id| {
                identity
                    .entries
                    .iter()
                    .any(|known| known.id == *id && known.variant == entry.variant)
            });
            if !in_domain {
                errors.push(format!(
                    "{entry_pointer}/id: a key entry names an entry of the feature's identity"
                ));
            }
        }
        let target_pointer = format!("{entry_pointer}/target_id");
        match targets.get(entry.target_id.as_str()).copied() {
            Some(RecognitionTarget::Template(template)) => {
                if template.mask.is_some()
                    || template.scales.is_some()
                    || template.unique.is_some()
                    || template.luma_floor.is_some()
                {
                    errors.push(format!(
                        "{target_pointer}: template '{}' of a layout's pool declares no mask, scales, unique or luma_floor",
                        entry.target_id
                    ));
                }
                if template
                    .color_check
                    .as_ref()
                    .is_some_and(|check| !matches!(check.region, PackRegion::TemplateRelative(_)))
                {
                    errors.push(format!(
                        "{target_pointer}: template '{}' of a layout's pool may declare only a template_relative color_check",
                        entry.target_id
                    ));
                }
                // Fix round 1 (the review): a colour is measured only where the template reaches
                // its own threshold, so that threshold may not pass the identity's: a score that
                // could win has then had its colour judged.
                if let CandidateIdentityRecognition::IconTemplates {
                    minimum_score_milli,
                    ..
                } = identity.recognition
                    && template.color_check.is_some()
                    && pack.template_threshold(template) > f32::from(minimum_score_milli) / 1000.0
                {
                    errors.push(format!(
                        "{target_pointer}: template '{}' of a layout's pool declares a color_check, so its threshold may not exceed the identity's minimum_score_milli",
                        entry.target_id
                    ));
                }
                if pack.target_consensus.contains_key(entry.target_id.as_str()) {
                    errors.push(format!(
                        "{target_pointer}: candidate feature '{}' requires raw targets throughout its reference closure",
                        entry.target_id
                    ));
                }
            }
            _ => errors.push(format!(
                "{target_pointer}: '{}' is not a template target of the pack",
                entry.target_id
            )),
        }
    }
}

/// Workflow #396 REC-8: the wire shape of a layout's `shared_ocr`: its members, of which only
/// `line_merge` may be left out, a `blocks` of `detect` or `region`, the `line_merge` keyword
/// `none` or `{"gap_factor": n}`, and a rectangle region's members. Values are checked with the
/// typed declaration.
fn validate_shared_ocr_wire(value: &Value, pointer: &str) -> RecognitionPackResult<()> {
    let shared = wire_object(value, SHARED_OCR_FIELDS, pointer)?;
    if let Some(field) = SHARED_OCR_FIELDS.iter().find(|field| {
        !matches!(**field, "line_merge" | "preprocess" | "lines") && !shared.contains_key(**field)
    }) {
        return Err(declaration(
            format!("{pointer}/{field}"),
            ResourceDeclarationReason::MissingField,
            format!("{pointer} lacks {field}"),
        ));
    }
    if !matches!(
        shared.get("blocks").and_then(Value::as_str),
        Some("detect" | "region")
    ) {
        return Err(declaration(
            format!("{pointer}/blocks"),
            ResourceDeclarationReason::InvalidValue,
            format!("{pointer}/blocks is not detect or region"),
        ));
    }
    if let Some(line_merge) = shared.get("line_merge") {
        let line_merge_pointer = format!("{pointer}/line_merge");
        if line_merge.is_object() {
            let factor = wire_object(line_merge, &["gap_factor"], &line_merge_pointer)?;
            if !factor.get("gap_factor").is_some_and(Value::is_u64) {
                return Err(declaration(
                    format!("{line_merge_pointer}/gap_factor"),
                    ResourceDeclarationReason::InvalidType,
                    format!("{line_merge_pointer}/gap_factor must be an unsigned integer"),
                ));
            }
        } else if line_merge.as_str() != Some("none") {
            return Err(declaration(
                line_merge_pointer.clone(),
                ResourceDeclarationReason::InvalidValue,
                format!("{line_merge_pointer} must be \"none\" or {{\"gap_factor\": n}}"),
            ));
        }
    }
    if let Some(region) = shared.get("region")
        && region.is_object()
        && region.get("mode").is_none()
    {
        wire_object(
            region,
            &["x", "y", "width", "height"],
            &format!("{pointer}/region"),
        )?;
    }
    // Workflow #428 CFL-2: a chain that works pixel by pixel; `otsu` is refused.
    if let Some(preprocess) = shared.get("preprocess") {
        crate::ocr_preprocess::validate_preprocess_wire(
            preprocess,
            &format!("{pointer}/preprocess"),
            true,
        )?;
    }
    // Workflow #463 SEL-GRID G2: `{"max": m, "line_height": h}`, both unsigned integers; OCR-BAND:
    // and `band_height`, an unsigned integer when it is written.
    if let Some(lines) = shared.get("lines") {
        let lines_pointer = format!("{pointer}/lines");
        let lines = wire_object(lines, SHARED_OCR_LINES_FIELDS, &lines_pointer)?;
        for field in SHARED_OCR_LINES_FIELDS {
            match lines.get(*field) {
                None if SHARED_OCR_LINES_OPTIONAL.contains(field) => {}
                None => {
                    return Err(declaration(
                        format!("{lines_pointer}/{field}"),
                        ResourceDeclarationReason::MissingField,
                        format!("{lines_pointer} lacks {field}"),
                    ));
                }
                Some(value) if !value.is_u64() => {
                    return Err(declaration(
                        format!("{lines_pointer}/{field}"),
                        ResourceDeclarationReason::InvalidType,
                        format!("{lines_pointer}/{field} must be an unsigned integer"),
                    ));
                }
                Some(_) => {}
            }
        }
    }
    Ok(())
}

/// Workflow #503 LIST-B: the wire shape of the pools at `pointer`. A layout's (`layout`) is an
/// object of arrays of entries, each an object of [`POOL_ENTRY_FIELDS`] whose `other`, when it
/// is written, is `true` (`InvalidValue` at it otherwise). A slot's pool takes no `other`
/// (`UnknownField` at it); nothing else of a slot's pool is checked here, so a slot's pool
/// without the member is refused, or not, as before.
fn validate_pools_wire(pools: &Value, pointer: &str, layout: bool) -> RecognitionPackResult<()> {
    let Some(pools) = pools.as_object() else {
        return if layout {
            Err(declaration(
                pointer.to_owned(),
                ResourceDeclarationReason::InvalidType,
                format!("{pointer} must be an object"),
            ))
        } else {
            Ok(())
        };
    };
    for (name, pool) in pools {
        let pool_pointer = format!("{pointer}/{}", pointer_token(name));
        let entries = if layout {
            wire_array(pool, &pool_pointer)?.as_slice()
        } else {
            pool.as_array().map_or(&[][..], Vec::as_slice)
        };
        for (index, entry) in entries.iter().enumerate() {
            let entry_pointer = format!("{pool_pointer}/{index}");
            let other = entry.get("other");
            if !layout {
                if other.is_some() {
                    return Err(declaration(
                        format!("{entry_pointer}/other"),
                        ResourceDeclarationReason::UnknownField,
                        format!(
                            "{entry_pointer}/other: a slot's pool holds the pictures of keys only; an other entry belongs to a repeated_anchor layout's pool"
                        ),
                    ));
                }
                continue;
            }
            wire_object(entry, POOL_ENTRY_FIELDS, &entry_pointer)?;
            if other.is_some_and(|other| other.as_bool() != Some(true)) {
                return Err(declaration(
                    format!("{entry_pointer}/other"),
                    ResourceDeclarationReason::InvalidValue,
                    format!("{entry_pointer}/other is written only as true"),
                ));
            }
        }
    }
    Ok(())
}

fn wire_array<'v>(value: &'v Value, pointer: &str) -> RecognitionPackResult<&'v Vec<Value>> {
    value.as_array().ok_or_else(|| {
        declaration(
            pointer.to_owned(),
            ResourceDeclarationReason::InvalidType,
            format!("{pointer} must be an array"),
        )
    })
}

fn wire_object<'v>(
    value: &'v Value,
    allowed: &[&str],
    pointer: &str,
) -> RecognitionPackResult<&'v Map<String, Value>> {
    let object = value.as_object().ok_or_else(|| {
        declaration(
            pointer.to_owned(),
            ResourceDeclarationReason::InvalidType,
            format!("{pointer} must be an object"),
        )
    })?;
    reject_unknown_fields(object, allowed, pointer)?;
    Ok(object)
}

fn declaration(
    pointer: String,
    reason: ResourceDeclarationReason,
    message: String,
) -> RecognitionPackError {
    RecognitionPackError::fatal(message).at_declaration(pointer, reason)
}

fn pointer_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

// Workflow #396 REC-8.
#[cfg(test)]
#[path = "shared_read_tests.rs"]
mod shared_read_tests;

// Workflow #411 B2.
#[cfg(test)]
#[path = "gate_411_b2.rs"]
mod gate_411_b2;

// Workflow #404 FS-1, FS-2.
#[cfg(test)]
#[path = "anchor_search_tests.rs"]
mod anchor_search_tests;

// Workflow #463 SEL-2L: a `repeated_anchor` layout's shared read.
#[cfg(test)]
#[path = "gate_463_sel2l.rs"]
mod gate_463_sel2l;

// Workflow #463 SEL-GRID G1: a shared read recognizes and counts only the blocks of the name boxes
// it serves.
#[cfg(test)]
#[path = "gate_463_g1.rs"]
mod gate_463_g1;

// Workflow #463 SEL-GRID G2: a shared read may declare the lines of its name boxes.
#[cfg(test)]
#[path = "gate_463_g2.rs"]
mod gate_463_g2;

// Workflow #503 LIST-B: a `repeated_anchor` layout's picture pool, judged beside the projection.
#[cfg(test)]
#[path = "gate_503_list_b.rs"]
mod gate_503_list_b;

// Workflow #503 LIST-D: a layout's own budget of OCR and NN evaluations for one projection.
#[cfg(test)]
#[path = "gate_503_list_d.rs"]
mod gate_503_list_d;

// Workflow #506 S5: a word and a check of the same card that stand for an integer's number.
#[cfg(test)]
#[path = "gate_506_s5.rs"]
mod gate_506_s5;

// PASSED-CONF: a template's `passed` feature that did not pass carries 1000 less its score.
#[cfg(test)]
#[path = "gate_passed_conf.rs"]
mod gate_passed_conf;
