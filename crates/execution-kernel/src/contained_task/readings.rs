// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #384 D2-S2 (`rd-1009/d2/model-d2-fact-refresh.md` §3.2, §3.4, §3.5): reading marks
//! on any page of the task. When a run reaches a marked page, the frame it reached the page on is
//! handed to recognition and the run goes on without waiting for the result. A successful run
//! joins its readings before `Finalizing`, in hand-off order and within the runtime's join
//! timeout. A mark that gives no reading is a warning of its own and never fails the run. A
//! requested key set reads only the marks of its keys, and a linear package runs only the
//! segments that reach one of them.
//!
//! Workflow #384 D2-S3 (§3.6): an operation that declares resource adjustments is confirmed on
//! the frame its step finished on; an adjustment that reads the change the screen shows hands
//! that frame to recognition for its amount, and the run joins the amounts after the readings.

use super::*;
use actingcommand_contract::{IntegerAgreement, ocr_confidence_milli};
use actingcommand_recognition_pack::{
    OcrObservationEvaluation, RecognitionPackResult, RememberedOcrObservations, SceneEvaluation,
    check_confidence_milli, k_of_n_value,
};
use std::sync::mpsc;
use std::time::UNIX_EPOCH;

/// The recognition results of one handed-off frame, one per mark in mark order.
type MarkResults = Vec<MarkRead>;

/// Workflow #506 S5 (`contracts/resource-readings.md`, "A check that stands for the number"): what
/// recognition gave one mark on one frame: the checks of its `when_seen` it evaluated, in their
/// order, each with its target and its result; the entry that passed, when one did, with the
/// confidence its evaluation gives; and its text's OCR evaluation, read only when no check passed.
/// A mark without `when_seen`, and an adjustment's amount, evaluate no check and read their text.
struct MarkRead {
    checks: Vec<(String, RecognitionPackResult<TargetEvaluation>)>,
    held: Option<(usize, Option<u16>)>,
    text: Option<RecognitionPackResult<OcrObservationEvaluation>>,
}

/// Workflow #506 S5: the work of one mark on one frame: its text's OCR target, and the checks of
/// its `when_seen`, in their order.
struct JobMark {
    target: String,
    seen: Vec<String>,
}

impl JobMark {
    /// The work of `declaration`: its target and its checks.
    fn of(declaration: &ResourceReadingDeclaration) -> Self {
        Self {
            target: declaration.target_id.clone(),
            seen: declaration
                .when_seen
                .iter()
                .flatten()
                .map(|seen| seen.target_id.clone())
                .collect(),
        }
    }

    /// The work of an adjustment's amount, which reads its text alone.
    fn text(target: &str) -> Self {
        Self {
            target: target.to_owned(),
            seen: Vec::new(),
        }
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why one reading mark gave no reading on a frame handed to recognition (the vocabulary
    /// `reading_problem`).
    pub enum ResourceReadingProblem: "reading_problem" {
        /// The trimmed text is empty.
        Empty => "empty",
        /// The text is not an integer of the declared format.
        InvalidInteger => "invalid_integer",
        /// The integer does not fit 64 bits.
        Overflow => "overflow",
        /// The integer is outside the declared range.
        OutOfRange => "out_of_range",
        /// The OCR target's region could not be placed on the frame.
        RegionUnresolved => "region_unresolved",
        /// The OCR provider failed, or the recognition ended without an answer.
        ProviderFailed => "provider_failed",
        /// The provider gave no confidence.
        ConfidenceMissing => "confidence_missing",
        /// The confidence is below the mark's floor.
        LowConfidence => "low_confidence",
        /// The recognition had not returned when the join timeout ended.
        JoinTimeout => "join_timeout",
        /// Workflow #411 B1 (register §1.163): the frames of the mark's agreement did not all
        /// read the same value.
        NoAgreement => "no_agreement",
        /// Workflow #428 S168-4: a position of a list was readable at least once but holds no
        /// fixed Known reading of its identity or of a column's feature. Workflow #450 FL-1b: a
        /// frame of a field list whose key or a column is not resolved at the list's floor.
        ListPositionUnread => "list_position_unread",
        /// Workflow #428 S168-4: two positions of a list read the same business ID. Workflow #450
        /// FL-1b: two frames of a field list read the same key.
        ListDuplicateKey => "list_duplicate_key",
        /// Workflow #428 S168-4: a list showed more positions than one fact holds; its scan
        /// stopped there. Since S168-LB1a (0.12.55) the bound is 1024, so at the 1025th.
        ListRowsExceeded => "list_rows_exceeded",
        /// Workflow #428 S168-LB1a (since 0.12.55): a list read whole, within the row bound,
        /// whose record is larger than one observation holds (512 KiB); nothing is cut to fit.
        ListBytesExceeded => "list_bytes_exceeded",
        /// Workflow #450 FL-1b: a field list's first frame did not meet its `start`.
        ListStartUnseen => "list_start_unseen",
        /// Workflow #450 FL-1b: a successful run collected frames of a field list and met no
        /// `end`.
        ListEndUnseen => "list_end_unseen",
    }
}

impl ResourceReadingProblem {
    /// The problem of a text the declaration's parser refused. The parser gives only the four
    /// reasons of a text it could not read as the declared integer; every other reason of the
    /// shared set names a field result the parser never gives and reads as no integer.
    const fn of_parse(reason: OcrFieldReason) -> Self {
        match reason {
            OcrFieldReason::Empty => Self::Empty,
            OcrFieldReason::Overflow => Self::Overflow,
            OcrFieldReason::OutOfRange => Self::OutOfRange,
            OcrFieldReason::InvalidInteger
            | OcrFieldReason::Resolved
            | OcrFieldReason::UnknownEntry
            | OcrFieldReason::AmbiguousEntry
            | OcrFieldReason::LimitExceeded
            | OcrFieldReason::ProviderFailed
            | OcrFieldReason::RegionUnresolved
            | OcrFieldReason::NotCollected
            | OcrFieldReason::LowConfidence => Self::InvalidInteger,
        }
    }
}

/// One reading mark that gave no reading on a frame handed to recognition (model §3.5). In
/// memory only; the runtime reports it as the warning `contained_task_resource_reading_unresolved`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceReadingMiss {
    pub declaration: ResourceReadingDeclaration,
    pub problem: ResourceReadingProblem,
}

impl ResourceReadingMiss {
    /// The warning of this miss: `contained_task_resource_reading_unresolved` with the mark's
    /// `reading_id`, `fact_key` and `reading_problem`.
    pub fn outcome(&self) -> Outcome {
        Outcome::new(ExecutionKernelCode::ContainedTaskResourceReadingUnresolved)
            .reading_id(self.declaration.id.as_str())
            .fact_key(self.declaration.fact_key.as_str())
            .reading_problem(self.problem)
    }
}

/// Workflow #384 D2-S3: the change one adjustment read on its confirmation frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceAdjustmentAmountValue {
    pub value: u64,
    pub confidence_milli: u16,
}

/// Workflow #384 D2-S3 (model §3.6): one adjustment of a confirmed operation, joined before
/// `Finalizing`. An adjustment that reads its amount carries the amount or why it gave none
/// (a miss is the warning `contained_task_resource_reading_unresolved` of the adjustment); one
/// read after its operation carries none. In memory only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceAdjustmentResult {
    pub declaration: ResourceAdjustmentDeclaration,
    pub amount: Option<Result<ResourceAdjustmentAmountValue, ResourceReadingProblem>>,
}

impl ResourceAdjustmentResult {
    /// The warning of an amount that gave no reading: `contained_task_resource_reading_unresolved`
    /// with the adjustment's id as `reading_id`, its `fact_key` and the `reading_problem`.
    pub fn amount_miss(&self) -> Option<Outcome> {
        let Some(Err(problem)) = self.amount else {
            return None;
        };
        Some(
            Outcome::new(ExecutionKernelCode::ContainedTaskResourceReadingUnresolved)
                .reading_id(self.declaration.id.as_str())
                .fact_key(self.declaration.fact_key.as_str())
                .reading_problem(problem),
        )
    }
}

/// Workflow #384 D2-S3: judges one adjustment amount's OCR evaluation: the shared trim and
/// parse of a change (at most one sign of its direction), then the floor its OCR target
/// declares (`minimum_confidence`).
pub fn judge_resource_adjustment_amount(
    amount: &ResourceAdjustmentAmount,
    minimum_confidence: f32,
    result: &RecognitionPackResult<OcrObservationEvaluation>,
) -> Result<ResourceAdjustmentAmountValue, ResourceReadingProblem> {
    let evaluated = match result {
        Ok(evaluated) => evaluated,
        Err(error) if error.code() == RecognitionPackErrorCode::RegionUnresolved => {
            return Err(ResourceReadingProblem::RegionUnresolved);
        }
        Err(_) => return Err(ResourceReadingProblem::ProviderFailed),
    };
    let value = amount
        .parse(&evaluated.text)
        .map_err(ResourceReadingProblem::of_parse)?;
    let confidence_milli = ocr_confidence_milli(evaluated.confidence)
        .ok_or(ResourceReadingProblem::ConfidenceMissing)?;
    if ocr_confidence_milli(Some(minimum_confidence)).is_some_and(|floor| confidence_milli < floor)
    {
        return Err(ResourceReadingProblem::LowConfidence);
    }
    Ok(ResourceAdjustmentAmountValue {
        value,
        confidence_milli,
    })
}

/// Judges one mark's OCR evaluation: the shared trim and parse, then the confidence floor. The
/// readings of a mark that held: its value, and (Workflow #390 READ-1) for a mark that declares
/// `capacity_fact_key` then its capacity, both at the evaluation's confidence. A mark gives
/// both readings or none.
pub fn judge_resource_reading(
    declaration: &ResourceReadingDeclaration,
    result: &RecognitionPackResult<OcrObservationEvaluation>,
) -> Result<Vec<ResourceReadingValue>, ResourceReadingProblem> {
    let evaluated = match result {
        Ok(evaluated) => evaluated,
        Err(error) if error.code() == RecognitionPackErrorCode::RegionUnresolved => {
            return Err(ResourceReadingProblem::RegionUnresolved);
        }
        Err(_) => return Err(ResourceReadingProblem::ProviderFailed),
    };
    let parts = declaration
        .parse_parts(&evaluated.text)
        .map_err(ResourceReadingProblem::of_parse)?;
    let confidence_milli = ocr_confidence_milli(evaluated.confidence)
        .ok_or(ResourceReadingProblem::ConfidenceMissing)?;
    if confidence_milli < declaration.minimum_confidence_milli {
        return Err(ResourceReadingProblem::LowConfidence);
    }
    let reading = |fact_key: &str, value: u64| ResourceReadingValue {
        declaration: declaration.clone(),
        fact_key: fact_key.to_owned(),
        value,
        confidence_milli,
    };
    let mut readings = vec![reading(declaration.fact_key.as_str(), parts.value)];
    if let (Some(capacity_fact_key), Some(capacity)) =
        (declaration.capacity_fact_key.as_deref(), parts.capacity)
    {
        readings.push(reading(capacity_fact_key, capacity));
    }
    Ok(readings)
}

/// Workflow #506 S5 (`contracts/resource-readings.md`, "A check that stands for the number"): one
/// mark's judgement on one frame. Where a check of its `when_seen` passed, the reading is that
/// entry's number, checked against the range as every reading is (`out_of_range`), at the
/// confidence the check's evaluation gives (`confidence_missing` when it gives none); the text was
/// not read. Where none passed, the text as [`judge_resource_reading`] judges it.
fn judge_mark(
    declaration: &ResourceReadingDeclaration,
    read: &MarkRead,
) -> Result<Vec<ResourceReadingValue>, ResourceReadingProblem> {
    if let Some((entry, confidence)) = read.held {
        let value = declaration
            .seen_value(entry)
            .map_err(ResourceReadingProblem::of_parse)?;
        let confidence_milli = confidence.ok_or(ResourceReadingProblem::ConfidenceMissing)?;
        return Ok(vec![ResourceReadingValue {
            declaration: declaration.clone(),
            fact_key: declaration.fact_key.clone(),
            value,
            confidence_milli,
        }]);
    }
    match &read.text {
        Some(result) => judge_resource_reading(declaration, result),
        None => Err(ResourceReadingProblem::ProviderFailed),
    }
}

/// Workflow #506 S5: records what recognition gave one mark on the frame captured at
/// `captured_at`: each check it evaluated, in its order, then its text's evaluation when it read
/// its text. A mark without `when_seen` records its text's evaluation alone, as before.
fn record_mark<R: ContainedTaskRuntime>(
    runtime: &mut R,
    captured_at: SystemTime,
    declaration: &ResourceReadingDeclaration,
    read: &MarkRead,
) -> Result<(), ContainedTaskRunError<R::Error>> {
    for (target_id, check) in &read.checks {
        runtime
            .record_reading_check(captured_at, target_id, check)
            .map_err(ContainedTaskRunError::Boundary)?;
    }
    if let Some(text) = &read.text {
        runtime
            .record_reading_evaluation(captured_at, &declaration.target_id, text)
            .map_err(ContainedTaskRunError::Boundary)?;
    }
    Ok(())
}

/// One frame's judgement of a mark with an agreement: the frame's device capture time and what
/// the mark read on it.
type AgreementJudgement = (
    SystemTime,
    Result<Vec<ResourceReadingValue>, ResourceReadingProblem>,
);

/// Workflow #411 B1 (B-train plan §2.1 items 2 and 3, register §1.163): a mark with an
/// agreement, from its judgements on its frames, the handed-off frame first: it holds only when
/// every frame read the same readings (its `k` is `frames`), and its readings are the handed-off
/// frame's at the lowest confidence of its frames. A frame whose recognition failed or did not
/// return gives that problem; any other difference is `no_agreement`. There is no default and
/// no last value. SCH-M CF-2: a completion-time mark's frames agree on the instants they convert
/// to ([`instants_agree`]), not on the countdowns they show.
fn agreed_readings(
    declaration: &ResourceReadingDeclaration,
    agreement: IntegerAgreement,
    frames: Vec<AgreementJudgement>,
) -> Result<Vec<ResourceReadingValue>, ResourceReadingProblem> {
    if let Some(problem) = frames.iter().find_map(|(_, frame)| match frame {
        Err(
            problem
            @ (ResourceReadingProblem::ProviderFailed | ResourceReadingProblem::JoinTimeout),
        ) => Some(*problem),
        _ => None,
    }) {
        return Err(problem);
    }
    let agreed = if declaration.value.is_timestamp() {
        instants_agree(agreement, &frames)
    } else {
        let values = frames.iter().map(|(_, frame)| {
            frame.as_ref().ok().map(|readings| {
                readings
                    .iter()
                    .map(|reading| reading.value)
                    .collect::<Vec<_>>()
            })
        });
        k_of_n_value(values, agreement.required()).is_some()
    };
    if frames.len() != agreement.frame_count() || !agreed {
        return Err(ResourceReadingProblem::NoAgreement);
    }
    let confidence_milli = frames
        .iter()
        .filter_map(|(_, frame)| frame.as_ref().ok())
        .flatten()
        .map(|reading| reading.confidence_milli)
        .min();
    let mut readings = frames
        .into_iter()
        .next()
        .and_then(|(_, frame)| frame.ok())
        .ok_or(ResourceReadingProblem::NoAgreement)?;
    if let Some(confidence_milli) = confidence_milli {
        for reading in &mut readings {
            reading.confidence_milli = confidence_milli;
        }
    }
    Ok(readings)
}

/// SCH-M CF-2 (frozen model D-9): the frames of a completion-time mark agree when each gave its
/// reading and the instants they convert to, each frame's capture time plus the countdown it
/// showed, lie within (frames - 1) × `interval_ms` + 1000 ms of one another (the latest minus
/// the earliest), so a running countdown agrees with itself.
fn instants_agree(agreement: IntegerAgreement, frames: &[AgreementJudgement]) -> bool {
    let instants = frames
        .iter()
        .map(|(captured_at, frame)| {
            let [reading] = frame.as_ref().ok()?.as_slice() else {
                return None;
            };
            let captured_at_ms = captured_at.duration_since(UNIX_EPOCH).ok()?.as_millis();
            Some(captured_at_ms + u128::from(reading.value) * 1_000)
        })
        .collect::<Option<Vec<u128>>>();
    let Some(instants) = instants else {
        return false;
    };
    let (Some(earliest), Some(latest)) = (instants.iter().min(), instants.iter().max()) else {
        return false;
    };
    let tolerance =
        u128::from(agreement.frames.saturating_sub(1)) * u128::from(agreement.interval_ms) + 1_000;
    latest - earliest <= tolerance
}

/// Workflow #411 B1: the judgement of the mark at position `mark` of its handed-off frame on one
/// frame captured after it for its agreement: that frame's answer for the mark, judged as on any
/// frame. A recognition that had not returned at the join is `join_timeout`; one that ended
/// without an answer for the mark is `provider_failed`.
fn agreement_frame_judgement(
    declaration: &ResourceReadingDeclaration,
    mark: usize,
    frame: &AgreementFrame,
    answer: &Result<MarkResults, mpsc::RecvTimeoutError>,
) -> Result<Vec<ResourceReadingValue>, ResourceReadingProblem> {
    match answer {
        Ok(results) => match frame
            .marks
            .iter()
            .position(|candidate| *candidate == mark)
            .and_then(|position| results.get(position))
        {
            Some(read) => judge_mark(declaration, read),
            None => Err(ResourceReadingProblem::ProviderFailed),
        },
        Err(mpsc::RecvTimeoutError::Timeout) => Err(ResourceReadingProblem::JoinTimeout),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(ResourceReadingProblem::ProviderFailed),
    }
}

/// Workflow #384 D2-S2: the package id and the reading-mark keys of a package, read from its
/// declarations without preparing it as a task (D2 model §3.2, the binding checks a Runtime
/// start makes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadingMarks {
    pub package_id: String,
    /// The keys of its reading marks, in declaration order (Workflow #390 READ-1: a mark's
    /// capacity key after its key).
    pub fact_keys: Vec<String>,
}

impl PreparedContainedTask {
    /// Workflow #384 D2-S2: the [`ReadingMarks`] of the package `locator` names, admitted by its
    /// path through the metadata-only containment as [`Self::describe_path`] admits it, but
    /// without preparing the task: its qualification as a reader is not decided here.
    pub fn read_reading_marks(
        instance_label: &str,
        locator: &std::path::Path,
        deadline: Instant,
    ) -> Result<ReadingMarks, ContainedTaskError> {
        let bundle =
            ExternallyVerifiedBundle::load_metadata_path(instance_label, locator, deadline)
                .map_err(contained_task_admission_error)?;
        let bundle = bundle.loaded_bundle();
        let control = bundle.control().cloned().ok_or_else(|| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskControlMissing.code())
        })?;
        let control = parse_task_control_declaration(control)?;
        let readings = match bundle.operation().get("resource_readings") {
            None => Vec::new(),
            Some(value) => serde_json::from_value::<Vec<ResourceReadingDeclaration>>(value.clone())
                .map_err(|_| {
                    ContainedTaskError::new(
                        ExecutionKernelCode::ContainedTaskResourceReadingInvalid.code(),
                    )
                })?,
        };
        Ok(ReadingMarks {
            package_id: control.package_id,
            fact_keys: readings
                .iter()
                .flat_map(|reading| reading.fact_keys())
                .map(str::to_owned)
                .collect(),
        })
    }
}

/// One frame handed to recognition: its device capture time, the marks of its page and the
/// channel its recognition answers on; (Workflow #411 B1) the frames captured after it for the
/// agreements of its marks, in capture order.
#[derive(Debug)]
struct HandedOffFrame {
    captured_at: SystemTime,
    declarations: Vec<ResourceReadingDeclaration>,
    results: mpsc::Receiver<MarkResults>,
    later: Vec<AgreementFrame>,
}

/// Workflow #411 B1: one frame captured after a handed-off frame for the agreements of its marks:
/// its device capture time, the marks (positions in the handed-off frame's marks) whose
/// agreement reads it, and the channel its recognition answers on, one result per mark.
#[derive(Debug)]
struct AgreementFrame {
    captured_at: SystemTime,
    marks: Vec<usize>,
    results: mpsc::Receiver<MarkResults>,
}

/// Workflow #384 D2-S3: one adjustment of a confirmed operation, with its amount's recognition
/// when it reads one.
#[derive(Debug)]
struct ConfirmedAdjustment {
    declaration: ResourceAdjustmentDeclaration,
    amount: Option<mpsc::Receiver<MarkResults>>,
}

/// Workflow #384 D2-S3: one confirmation of an operation that declares adjustments: the
/// confirmation frame's device capture time and the operation's adjustments.
#[derive(Debug)]
struct Confirmation {
    captured_at: SystemTime,
    adjustments: Vec<ConfirmedAdjustment>,
}

/// The reading marks of one ordinary run and the frames it handed to recognition (model §3.5);
/// Workflow #384 D2-S3: its adjustments and the confirmations of their operations (§3.6).
#[derive(Debug, Default)]
pub(super) struct ReadingRelay<'a> {
    declarations: &'a [ResourceReadingDeclaration],
    adjustments: &'a [ResourceAdjustmentDeclaration],
    /// The requested key set (model §3.4); `None` reads every mark.
    requested: Option<&'a BTreeSet<String>>,
    /// The run's recognition evaluator, shared with its recognition threads once a frame is
    /// handed off.
    evaluator: Option<Arc<RecognitionEvaluator>>,
    /// The page of the last frame offered: a stay on one page is one pass.
    last_page: Option<String>,
    frames: Vec<HandedOffFrame>,
    confirmations: Vec<Confirmation>,
}

impl<'a> ReadingRelay<'a> {
    pub(super) fn new(
        declarations: &'a [ResourceReadingDeclaration],
        adjustments: &'a [ResourceAdjustmentDeclaration],
        requested: Option<&'a BTreeSet<String>>,
    ) -> Self {
        Self {
            declarations,
            adjustments,
            requested,
            ..Self::default()
        }
    }

    /// The requested key set, when the run was given one.
    pub(super) fn requested(&self) -> Option<&'a BTreeSet<String>> {
        self.requested
    }

    /// Every reading mark of the run, whether or not the requested key set reads it.
    pub(super) fn declarations(&self) -> &'a [ResourceReadingDeclaration] {
        self.declarations
    }

    /// Workflow #390 READ-1: a key set reads a mark when it requests any key the mark writes.
    fn wanted(&self, declaration: &ResourceReadingDeclaration) -> bool {
        self.requested
            .is_none_or(|keys| declaration.fact_keys().any(|key| keys.contains(key)))
    }

    /// Whether the run reads a mark on `page`.
    pub(super) fn marks_wanted_on(&self, game: &str, page: &str) -> bool {
        self.declarations.iter().any(|declaration| {
            crate::page_anchor_matches(game, page, &declaration.page_id) && self.wanted(declaration)
        })
    }

    /// The marks the run reads on a frame of `page_label`, when that frame starts a new pass
    /// of the page; empty when it does not or the page has none.
    fn pass(&mut self, game: &str, page_label: &str) -> Vec<ResourceReadingDeclaration> {
        if self.last_page.as_deref() == Some(page_label) {
            return Vec::new();
        }
        self.last_page = Some(page_label.to_owned());
        self.declarations
            .iter()
            .filter(|declaration| {
                crate::page_anchor_matches(game, page_label, &declaration.page_id)
                    && self.wanted(declaration)
            })
            .cloned()
            .collect()
    }

    /// Hands `scene` to recognition for `declarations` and returns at once. The recognition
    /// runs on its own thread; when no thread can be started, it runs here, so the marks are
    /// still read. Workflow #396 REC-6: a mark's target that the page gate observed on this
    /// frame (`remembered`) takes that observation instead of calling the provider again.
    /// Workflow #411 B1: each frame of `agreement_frames` (captured after `scene`, in order) goes
    /// to recognition for the marks whose agreement reads it. Workflow #506 S5: on each frame a
    /// mark's checks go with its target.
    fn hand_off(
        &mut self,
        evaluator: &RecognitionEvaluator,
        scene: &Scene,
        captured_at: SystemTime,
        declarations: Vec<ResourceReadingDeclaration>,
        remembered: RememberedOcrObservations,
        agreement_frames: Vec<(SystemTime, Scene)>,
    ) -> Result<(), ContainedTaskError> {
        let jobs = declarations.iter().map(JobMark::of).collect::<Vec<_>>();
        let results = self.recognize(evaluator, scene, jobs, remembered)?;
        let mut later = Vec::with_capacity(agreement_frames.len());
        for (index, (frame_captured_at, frame_scene)) in agreement_frames.into_iter().enumerate() {
            let marks = declarations
                .iter()
                .enumerate()
                .filter(|(_, declaration)| {
                    declaration
                        .agreement
                        .is_some_and(|agreement| agreement.frame_count() > index + 1)
                })
                .map(|(mark, _)| mark)
                .collect::<Vec<_>>();
            let jobs = marks
                .iter()
                .map(|mark| JobMark::of(&declarations[*mark]))
                .collect();
            let results = self.recognize(
                evaluator,
                &frame_scene,
                jobs,
                RememberedOcrObservations::default(),
            )?;
            later.push(AgreementFrame {
                captured_at: frame_captured_at,
                marks,
                results,
            });
        }
        self.frames.push(HandedOffFrame {
            captured_at,
            declarations,
            results,
            later,
        });
        Ok(())
    }

    /// Evaluates the work of `marks` on `scene` on a thread of its own and returns the channel its
    /// answer arrives on; when no thread can be started, it evaluates them here.
    fn recognize(
        &mut self,
        evaluator: &RecognitionEvaluator,
        scene: &Scene,
        marks: Vec<JobMark>,
        remembered: RememberedOcrObservations,
    ) -> Result<mpsc::Receiver<MarkResults>, ContainedTaskError> {
        let evaluator = Arc::clone(
            self.evaluator
                .get_or_insert_with(|| Arc::new(evaluator.clone())),
        );
        // Workflow #392 DA-2b-A, fix round 1: a translated frame's scene goes whole, its map
        // (shared) with it, so that the thread reads it with the evaluator placed for that map,
        // never at the base place; a scene of base pixels is rebuilt from its pixels as before.
        let scene = if scene.layout().is_some() {
            scene.clone()
        } else {
            Scene::from_rgb8(scene.width(), scene.height(), scene.rgb8_pixels()).map_err(|_| {
                ContainedTaskError::new(ExecutionKernelCode::ContainedTaskFrameInvalid.code())
            })?
        };
        let job = Arc::new(ReadingJob {
            evaluator,
            scene,
            marks,
            remembered,
        });
        let (sender, results) = mpsc::channel();
        let here = sender.clone();
        let thread_job = Arc::clone(&job);
        let spawned = thread::Builder::new()
            .name("contained-task-reading".to_owned())
            .spawn(move || {
                // The join may already have given up on this frame; its answer is then unread.
                let _unread = sender.send(read_marks(&thread_job));
            });
        if spawned.is_err() {
            let _unread = here.send(read_marks(&job));
        }
        Ok(results)
    }
}

/// Waits for one recognition's answer, until `deadline` when the runtime has a join timeout.
/// The time left is read on the runtime's clock (test plan E-3).
fn receive<R: ContainedTaskRuntime>(
    runtime: &mut R,
    results: &mpsc::Receiver<MarkResults>,
    deadline: Option<Instant>,
) -> Result<MarkResults, mpsc::RecvTimeoutError> {
    match deadline {
        None => results
            .recv()
            .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        Some(deadline) => {
            results.recv_timeout(deadline.saturating_duration_since(runtime.monotonic_now()))
        }
    }
}

/// One handed-off frame's recognition work: the run's evaluator, the frame, its marks' work
/// (their targets and, Workflow #506 S5, their checks) in mark order and the page gate's
/// observations of them on that frame (Workflow #396 REC-6).
struct ReadingJob {
    evaluator: Arc<RecognitionEvaluator>,
    scene: Scene,
    marks: Vec<JobMark>,
    remembered: RememberedOcrObservations,
}

/// What recognition gives every mark on one handed-off frame, in mark order.
fn read_marks(job: &ReadingJob) -> MarkResults {
    let context = job
        .evaluator
        .scene_context(&job.scene)
        .with_remembered_observations(job.remembered.clone());
    job.marks
        .iter()
        .map(|mark| read_mark(&context, mark))
        .collect()
}

/// Workflow #506 S5 (`contracts/resource-readings.md`, "A check that stands for the number"): one
/// mark on one frame. Its checks are evaluated in their order until one passes; a check whose
/// evaluation fails cannot be judged, counts as not seen, and the next is judged. When none
/// passed, its text's OCR target is evaluated, as for a mark without checks.
fn read_mark(context: &SceneEvaluation<'_>, mark: &JobMark) -> MarkRead {
    let mut checks = Vec::with_capacity(mark.seen.len());
    let mut held = None;
    for (entry, target) in mark.seen.iter().enumerate() {
        let result = context.evaluate_target(target);
        if let Ok(evaluation) = &result
            && evaluation.passed
        {
            held = Some((entry, check_confidence_milli(evaluation)));
        }
        checks.push((target.clone(), result));
        if held.is_some() {
            break;
        }
    }
    let text = held
        .is_none()
        .then(|| context.evaluate_ocr_observation(&mark.target));
    MarkRead { checks, held, text }
}

impl PreparedContainedTask {
    /// The run reached `page_label` on the frame it captured last, at `captured_at`. When the
    /// frame starts a pass of a page the run reads marks on, the runtime is told the frame was
    /// handed off and the frame goes to recognition; the run does not wait (model §3.5).
    /// `remembered` holds the page gate's observations of the run's reading targets on that frame
    /// (Workflow #396 REC-6), which the recognition takes instead of calling the provider again.
    /// Workflow #411 B1: a mark that declares an agreement also reads the frames captured after
    /// this one for it ([`Self::capture_agreement_frames`]), at the step's `pace`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn hand_off_reading_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        page_label: &str,
        scene: &Scene,
        captured_at: SystemTime,
        remembered: RememberedOcrObservations,
        pace: PaceClock,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        let Some(relay) = ocr_collector.reading_relay.as_mut() else {
            return Ok(());
        };
        let declarations = relay.pass(&self.control.game, page_label);
        if declarations.is_empty() {
            return Ok(());
        }
        runtime
            .record(ContainedTaskTrace::ResourceReadingFrame { captured_at })
            .map_err(ContainedTaskRunError::Boundary)?;
        let agreement_frames = self.capture_agreement_frames(runtime, &declarations, pace)?;
        relay.hand_off(
            &self.evaluator,
            scene,
            captured_at,
            declarations,
            remembered,
            agreement_frames,
        )?;
        Ok(())
    }

    /// Workflow #411 B1 (B-train plan §2.1 items 2 and 3, register §1.163): the frames after a
    /// handed-off frame that the agreements of its marks read: as many as the largest agreement
    /// needs beyond that frame, each the largest declared interval after the one before (at the
    /// step's `pace`), captured and recorded as a sample is and each recorded as a frame handed
    /// to recognition. None without an agreement. A runtime that does not sample refuses as for
    /// target consensus (`recognition_sampling_runtime_unsupported`); a cancellation or a capture
    /// failure ends the run, as during a sample.
    pub(super) fn capture_agreement_frames<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        declarations: &[ResourceReadingDeclaration],
        pace: PaceClock,
    ) -> Result<Vec<(SystemTime, Scene)>, ContainedTaskRunError<R::Error>> {
        let Some((frames, interval_ms)) = declarations
            .iter()
            .filter_map(|declaration| declaration.agreement)
            .map(|agreement| (agreement.frame_count(), agreement.interval_ms))
            .reduce(|(frames, interval_ms), (more, other)| {
                (frames.max(more), interval_ms.max(other))
            })
        else {
            return Ok(Vec::new());
        };
        if !runtime.sampling_supported() {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::RecognitionSamplingRuntimeUnsupported.code(),
            )
            .into());
        }
        let mut captured = Vec::with_capacity(frames.saturating_sub(1));
        for _ in 1..frames {
            pace_pause(runtime, pace, Duration::from_millis(interval_ms));
            runtime
                .candidate_sampling_checkpoint()
                .map_err(ContainedTaskRunError::operation::<R>)?;
            let frame = runtime
                .capture()
                .map_err(ContainedTaskRunError::operation::<R>)?;
            // Workflow #450 FL-1b: the frame captured last, until the next capture.
            self.note_capture(frame.captured_at);
            let scale = self.control.resolution.validate_frame_with(
                &frame,
                runtime.display_layout(),
                runtime.read_back_safe_insets(),
            )?;
            runtime
                .record(ContainedTaskTrace::CaptureCompleted {
                    width: frame.width,
                    height: frame.height,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
            runtime
                .record(ContainedTaskTrace::ResourceReadingFrame {
                    captured_at: frame.captured_at,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
            captured.push((frame.captured_at, scale.scene()?));
        }
        Ok(captured)
    }

    /// Before `Finalizing` of a successful run: waits for the readings of every handed-off
    /// frame, in hand-off order, until the runtime's join timeout ends, records each mark's
    /// evaluation against its frame, and records each frame's readings and misses. A mark whose
    /// recognition had not returned is the miss `join_timeout`; a recognition thread that ended
    /// without an answer is `provider_failed` for each of its marks.
    ///
    /// #385 P-k (performance model v1.4.2 §5.3): the join timeout is budget time on the run's
    /// budget clock `pace`. The answers are awaited on the wall clock, so the join's deadline is
    /// the wall instant its budget deadline falls on: now + timeout × f / 1000.
    pub(super) fn join_resource_readings<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        relay: ReadingRelay<'_>,
        pace: PaceClock,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        if relay.frames.is_empty() && relay.confirmations.is_empty() {
            return Ok(());
        }
        let join_timeout = runtime
            .reading_join_timeout()
            .map_err(ContainedTaskRunError::operation::<R>)?;
        let deadline =
            join_timeout.map(|timeout| runtime.monotonic_now() + pace.wall_span(timeout));
        for frame in relay.frames {
            let answer = receive(runtime, &frame.results, deadline);
            // Workflow #411 B1: the answers of the frames captured after it for its marks'
            // agreements, within the same join timeout.
            let mut later = Vec::with_capacity(frame.later.len());
            for agreement_frame in frame.later {
                let answer = receive(runtime, &agreement_frame.results, deadline);
                later.push((agreement_frame, answer));
            }
            let mut readings = Vec::new();
            let mut unresolved = Vec::new();
            match answer {
                Ok(results) => {
                    for (mark, (declaration, read)) in
                        frame.declarations.iter().zip(&results).enumerate()
                    {
                        // Workflow #506 S5: the checks the mark evaluated, then its text's
                        // evaluation when it read it.
                        record_mark(runtime, frame.captured_at, declaration, read)?;
                        let judged = judge_mark(declaration, read);
                        // Workflow #411 B1: a mark with an agreement holds on all its frames;
                        // SCH-M CF-2: each with its capture time.
                        let judged = match declaration.agreement {
                            None => judged,
                            Some(agreement) => agreed_readings(
                                declaration,
                                agreement,
                                std::iter::once((frame.captured_at, judged))
                                    .chain(
                                        later
                                            .iter()
                                            .take(agreement.frame_count().saturating_sub(1))
                                            .map(|(agreement_frame, answer)| {
                                                (
                                                    agreement_frame.captured_at,
                                                    agreement_frame_judgement(
                                                        declaration,
                                                        mark,
                                                        agreement_frame,
                                                        answer,
                                                    ),
                                                )
                                            }),
                                    )
                                    .collect(),
                            ),
                        };
                        match judged {
                            Ok(held) => readings.extend(held),
                            Err(problem) => unresolved.push(ResourceReadingMiss {
                                declaration: declaration.clone(),
                                problem,
                            }),
                        }
                    }
                }
                Err(timeout) => {
                    let problem = match timeout {
                        mpsc::RecvTimeoutError::Timeout => ResourceReadingProblem::JoinTimeout,
                        mpsc::RecvTimeoutError::Disconnected => {
                            ResourceReadingProblem::ProviderFailed
                        }
                    };
                    unresolved.extend(frame.declarations.iter().cloned().map(|declaration| {
                        ResourceReadingMiss {
                            declaration,
                            problem,
                        }
                    }));
                }
            }
            runtime
                .record(ContainedTaskTrace::ResourceReadings {
                    captured_at: frame.captured_at,
                    readings,
                    unresolved,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
            // Workflow #411 B1: each later frame's evaluations, recorded against it, then its
            // readings: none of its own, since its marks' readings are the handed-off frame's.
            for (agreement_frame, answer) in later {
                if let Ok(results) = answer {
                    for (mark, read) in agreement_frame.marks.iter().zip(&results) {
                        record_mark(
                            runtime,
                            agreement_frame.captured_at,
                            &frame.declarations[*mark],
                            read,
                        )?;
                    }
                }
                runtime
                    .record(ContainedTaskTrace::ResourceReadings {
                        captured_at: agreement_frame.captured_at,
                        readings: Vec::new(),
                        unresolved: Vec::new(),
                    })
                    .map_err(ContainedTaskRunError::Boundary)?;
            }
        }
        // Workflow #384 D2-S3 (model §3.6): the amounts of the confirmed adjustments, within the
        // same join timeout, confirmation by confirmation.
        for confirmation in relay.confirmations {
            let mut adjustments = Vec::with_capacity(confirmation.adjustments.len());
            for adjustment in confirmation.adjustments {
                let amount = match (&adjustment.declaration.amount, adjustment.amount) {
                    (Some(declared), Some(results)) => Some(self.join_adjustment_amount(
                        runtime,
                        confirmation.captured_at,
                        declared,
                        &results,
                        deadline,
                    )?),
                    _ => None,
                };
                adjustments.push(ResourceAdjustmentResult {
                    declaration: adjustment.declaration,
                    amount,
                });
            }
            runtime
                .record(ContainedTaskTrace::ResourceAdjustments {
                    captured_at: confirmation.captured_at,
                    adjustments,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
        }
        Ok(())
    }

    /// Workflow #384 D2-S3: waits for one adjustment amount's recognition, records its
    /// evaluation on the confirmation frame and judges it.
    fn join_adjustment_amount<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        captured_at: SystemTime,
        amount: &ResourceAdjustmentAmount,
        results: &mpsc::Receiver<MarkResults>,
        deadline: Option<Instant>,
    ) -> Result<
        Result<ResourceAdjustmentAmountValue, ResourceReadingProblem>,
        ContainedTaskRunError<R::Error>,
    > {
        let result = match receive(runtime, results, deadline) {
            Ok(mut results) => match results.pop().and_then(|read| read.text) {
                Some(result) => result,
                None => return Ok(Err(ResourceReadingProblem::ProviderFailed)),
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Ok(Err(ResourceReadingProblem::JoinTimeout));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Ok(Err(ResourceReadingProblem::ProviderFailed));
            }
        };
        runtime
            .record_adjustment_evaluation(captured_at, &amount.target_id, &result)
            .map_err(ContainedTaskRunError::Boundary)?;
        let minimum_confidence = ocr_target_minimum_confidence(&self.evaluator, &amount.target_id)?;
        Ok(judge_resource_adjustment_amount(
            amount,
            minimum_confidence,
            &result,
        ))
    }

    /// Workflow #384 D2-S3 (model §3.6): the run confirmed `operation_label` on `observation`,
    /// the frame its step finished on. When the operation declares adjustments, the runtime is
    /// told so, and each adjustment that reads its amount hands the frame to recognition for
    /// it; the run does not wait. Workflow #522 BOOK-B2: first, when a booking of the task counts
    /// the operation, the runtime is told so once (`ResourceBookingConfirmed`), whatever the run
    /// reads.
    pub(super) fn confirm_resource_adjustments<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        ocr_collector: &mut PostAdmissionOcrCollector<'_>,
        operation_label: &str,
        observation: &PageObservation,
    ) -> Result<(), ContainedTaskRunError<R::Error>> {
        if self
            .resource_bookings()
            .iter()
            .any(|booking| booking.operation_id() == Some(operation_label))
        {
            runtime
                .record(ContainedTaskTrace::ResourceBookingConfirmed {
                    captured_at: observation.captured_at,
                    operation_label: operation_label.to_owned(),
                })
                .map_err(ContainedTaskRunError::Boundary)?;
        }
        let Some(relay) = ocr_collector.reading_relay.as_mut() else {
            return Ok(());
        };
        let declarations = relay
            .adjustments
            .iter()
            .filter(|adjustment| adjustment.operation_id == operation_label)
            .cloned()
            .collect::<Vec<_>>();
        if declarations.is_empty() {
            return Ok(());
        }
        runtime
            .record(ContainedTaskTrace::ResourceAdjustmentConfirmed {
                captured_at: observation.captured_at,
                operation_label: operation_label.to_owned(),
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        let mut adjustments = Vec::with_capacity(declarations.len());
        for declaration in declarations {
            let amount = match &declaration.amount {
                Some(amount) => Some(relay.recognize(
                    &self.evaluator,
                    &observation.scene,
                    vec![JobMark::text(&amount.target_id)],
                    RememberedOcrObservations::default(),
                )?),
                None => None,
            };
            adjustments.push(ConfirmedAdjustment {
                declaration,
                amount,
            });
        }
        relay.confirmations.push(Confirmation {
            captured_at: observation.captured_at,
            adjustments,
        });
        Ok(())
    }
}

// SCH-M CF-2: a countdown mark (`timestamp_ms`) and its agreement over the frames' instants.
// Workflow #479 IOS-BLACK fix round 1: `gate_479_ios_black` borrows its package and frames.
#[cfg(test)]
#[path = "gate_405_cf2.rs"]
pub(super) mod gate_405_cf2;

// Workflow #506 S5: a declared word and a check of the page that stand for a mark's number, and a
// sold-out card's 0 as a list and a select read it.
#[cfg(test)]
#[path = "gate_506_s5.rs"]
mod gate_506_s5;
