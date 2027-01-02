// SPDX-License-Identifier: AGPL-3.0-only

//! The in-task select step (Workflow #308; `contracts/selection-graph.md`, section Select step).
//!
//! A select step names a candidate layout of its page and a selection-policy document of its
//! own task. Admission seals the document by the SHA-256 of its bytes in the package, reads it
//! with the selection-policy crate's own rules and checks it against the layout. One attempt
//! projects the layout on the step's frame, asks the runtime for the instance's fact snapshot
//! and the evaluation instant, evaluates the policy, and confirms a selected candidate on a
//! fresh frame: the same page, the step's guard, and a candidate set that hashes like the
//! evaluated one. Only then is one tap sampled inside the candidate's click rectangle, bound to
//! the confirmation frame. An attempt that reaches a decision records it exactly once, before
//! any input and before any failure return; every selection failure comes before the input.
//! EMPTY-CONFIRM: a single-frame select whose decision ends it on its one frame confirms that end
//! on a further frame, whose decision it records too ("Confirming a one-frame end"), so such a step
//! holds two records, or three when it took a further frame up once.
//!
//! Workflow #308 slice SEL-L4b (frozen selector model S0 v2.1 §1.2-§1.4, §2.1, §3.2): a step may
//! declare `scan`, a select over a list read across viewports (the scan session's `select`), and
//! `on_empty`, which ends the run normally when nobody listed is present and nothing is unknown.
//! Admission checks both declarations; a single-frame select that declares `on_empty` also
//! applies the unknown-instance rules before its confirmation.
//!
//! Workflow #411 B4 (B-train plan §2.4, D3; ledger revision 4, register §1.153 LR-1): a
//! single-frame select may declare `confirm: "decision"`. Its confirmation frame is then projected
//! and decided again with the same fact snapshot and instant, and only the two decisions are
//! compared, by a hash over the actionable candidates' IDs, click rectangles and statuses, the
//! selected IDs and the outcome key; a feature value that changes without changing the decision no
//! longer stops the tap. Without it (`"candidate_set"`, the default) the candidate sets compare as
//! before.
//!
//! Workflow #404 FS-3 (design `model-gpu0-404.md` §2.3, §2.4; ledger revision 7, register
//! §1.284): a single-frame select over a `repeated_anchor` layout may declare `confirm: "track"`
//! with `track_px` (1..=64). Its confirmation frame is decided again as for `"decision"`, and the
//! choice stands when that decision selects one candidate whose anchor match origin lies within
//! `track_px` (Chebyshev) of the evaluated choice's; the tap then goes into that candidate's click
//! box on the confirmation frame, so a target that moved between the two frames is still tapped
//! where it now is.

// Workflow #506 S2: a round's readings, which a select of a loop's body decides with.
use super::linear_loop::RoundReadings;
// EMPTY-CONFIRM: the Runtime's one frame-change measure, which a one-frame end's wait reads, and
// the observation that recognizes the frame that wait ended on.
use super::observation_window::StillScreen;
use super::sample_retry::FirstCapture;
use super::scan::{
    Bound, CellPlace, PassedOverCell, RuntimeScanSource, ScanDeclaration, ScanSelectEnd,
    ScanSelection, ScanSession, SelectionKind, bound_inputs, cell_blocking, decision_blocking,
    ends_passed_over, passed_over_row, record_bound, result_blocked,
};
use super::{
    ClickRect, ContainedTaskError, ContainedTaskGuardOutcome, ContainedTaskRunError,
    ContainedTaskRuntime, ContainedTaskRuntimeErrorClass, ContainedTaskTimingContext,
    ContainedTaskTrace, PageObservation, PointDraw, PreparedContainedTask, Resolution,
    RunParameters, SampleRetries, TaskControl, TaskIdentityTemplate, TaskOperation, TaskProgram,
    TouchChoice, drawn_tap, safe_task_local_path, sample_budget_insufficient, step_point_draw,
};
use crate::ObservedFrame;
use crate::codes::ExecutionKernelCode;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{
    CandidateFeature, CandidateLayoutKind, CandidateProjection, CandidateRect, DisplayAnchor,
    InputAction, InputSamplingEvidence, InstanceFactSnapshot, PolicyReasonRecord,
    TASK_SELECTION_MAX_TRACK_PX, TaskSelectionBlocking, TaskSelectionConfirmation,
    TaskSelectionGateResult, TaskSelectionOutcome, TaskSelectionPolicy, TaskSelectionRecord,
    TaskSelectionTermResult, TaskSelectionUnknownCheck, TaskSelectionVerdict,
    validate_candidate_layout_id,
};
use actingcommand_device::Frame;
use actingcommand_pack_containment::LoadedBundle;
use actingcommand_recognition::{Rect, Scene};
use actingcommand_recognition_pack::{
    CandidateFeatureValue, CandidateIdentityDeclaration, CandidateIdentityRecognition,
    CandidateLayout, CandidateNameMark, CandidateNameRead, CandidatePoolJudgements,
    CandidateProjectionFailure, JudgedProjection, MAX_IDENTITY_TEMPLATES, PackPoint, PackRegion,
    RecognitionEvaluator, RecognitionTarget, SampleTimeRefusal, TargetKind,
    UnknownIdentityHandling,
};
use actingcommand_selection_policy::{
    Candidate, CandidateStatus, CandidateVerdict, DecisionReason, GateUnknownHandling,
    MAX_DOCUMENT_BYTES, ScalarValue, SelectionDecision, SelectionFactSnapshot, SelectionMode,
    SelectionOutcome, SelectionPolicy, SelectionTables, TermUnknownHandling, ValueRef, ValueType,
    evaluate_with_tables, parse_canonical_json, upper_bound_with_tables,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

const SELECT_INVALID: Code = ExecutionKernelCode::ContainedTaskSelectInvalid.code();
const SELECT_POLICY_MISSING: Code = ExecutionKernelCode::ContainedTaskSelectPolicyMissing.code();
const SELECT_POLICY_INVALID: Code = ExecutionKernelCode::ContainedTaskSelectPolicyInvalid.code();
const SELECT_POLICY_MISMATCH: Code = ExecutionKernelCode::ContainedTaskSelectPolicyMismatch.code();
const SELECTION_STATE_UNAVAILABLE: Code = ExecutionKernelCode::SelectionStateUnavailable.code();
const SELECTION_FACT_CONTEXT_MISMATCH: Code =
    ExecutionKernelCode::SelectionFactContextMismatch.code();
const SELECTION_EVALUATION_FAILED: Code = ExecutionKernelCode::SelectionEvaluationFailed.code();
const SELECTION_NOT_SELECTED: Code = ExecutionKernelCode::SelectionNotSelected.code();
const SELECTION_PAGE_CHANGED: Code = ExecutionKernelCode::SelectionPageChanged.code();
const SELECTION_PROJECTION_MISMATCH: Code = ExecutionKernelCode::SelectionProjectionMismatch.code();
/// Workflow #411 B4: a select step that confirms by its decision decided otherwise on its
/// confirmation frame.
const SELECTION_DECISION_MISMATCH: Code = ExecutionKernelCode::SelectionDecisionMismatch.code();
/// The confirmation code a record carries when the runtime's own capture of the confirmation
/// frame fails, nonfatally or fatally; the task then fails with the runtime's error.
const SELECTION_CONFIRMATION_CAPTURE_FAILED: Code =
    ExecutionKernelCode::SelectionConfirmationCaptureFailed.code();
/// A dry run's frame is not the step's page.
const SELECT_PAGE_MISMATCH: Code = ExecutionKernelCode::SelectPageMismatch.code();
/// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): the longest a
/// single-frame select waits for its slots to be still before it takes the frame that confirms a
/// one-frame end. A kernel constant: no configuration key sets it.
const END_CONFIRMATION_STILL_MS: u64 = 1_000;

/// What a select step asks its runtime for (Workflow #308).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionStateRequest {
    pub step_index: u32,
    pub operation_label: String,
    /// The package's declared game and server (`control.json`). The snapshot's context must
    /// name the same game and server, or the step fails with `selection_fact_context_mismatch`.
    pub game: String,
    pub server: String,
}

/// The instance facts and the instant one select step evaluates with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionState {
    /// The runtime has no fact snapshot or clock for a select step.
    Unavailable,
    /// One ledger-pinned instance fact snapshot and the evaluation instant; the decision
    /// records the snapshot's ID, its ledger position and the instant.
    Snapshot {
        snapshot: InstanceFactSnapshot,
        now_unix_ms: u64,
    },
}

/// One select step evaluated on a saved frame by [`dry_run_select`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SelectionDryRun {
    pub candidate_projection: CandidateProjection,
    pub decision: SelectionDecision,
    /// The decision used an author's draft policy instead of the package's sealed document.
    pub policy_override: bool,
    /// Workflow #463 SEL-GRID G2 (`contracts/lab-recording.md`, the refusal
    /// `select_name_unread`): what the OCR read of each actionable candidate's identity feature
    /// saw, for the Lab's refusal of a name that reads no known name. Not serialized: the dry
    /// run's answer is what it was.
    #[serde(skip)]
    pub name_reads: Vec<CandidateNameRead>,
    /// Since 0.12.206 (`contracts/candidate-projection.md`, "Generation"): how many anchor matches
    /// of the frame the layout's `instance_suppress_iou_milli` left out, 0 among them, which the
    /// projection cannot show; absent for a layout that does not declare it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suppressed_instances: Option<usize>,
}

/// The `select` of a task operation: `{layout_id, policy: {path}, scan?, on_empty?, confirm?,
/// track_px?}`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TaskSelect {
    layout_id: String,
    policy: TaskSelectPolicy,
    /// Workflow #308 SEL-L4b (S0 §2.1): the list is read across viewports by a scan session.
    #[serde(default)]
    scan: Option<ScanDeclaration>,
    /// Workflow #308 SEL-L4b (S0 §1.4): nobody listed is present, and nothing is unknown, ends
    /// the run normally with this outcome key.
    #[serde(default)]
    on_empty: Option<TaskSelectOnEmpty>,
    /// Workflow #411 B4 (b-plan §2.4): how a single-frame select confirms its choice; absent is
    /// [`SelectConfirm::CandidateSet`]. A member of `package` revision 6.
    #[serde(default)]
    confirm: Option<SelectConfirm>,
    /// Workflow #404 FS-3: how far, in pixels, the choice's anchor match may move between the
    /// two frames of a step that declares `confirm: "track"`, which needs it (1..=64). A member
    /// of `package` revision 7.
    #[serde(default)]
    track_px: Option<u32>,
    /// Workflow #482 K1-S1 (`package` revision 38): what the step does with a candidate whose
    /// name the identity mapping reads as none of its keys; absent (or `null`), every unknown
    /// candidate is bounded as before.
    #[serde(default)]
    others: Option<SelectOthers>,
}

/// Workflow #482 K1-S1: the closed vocabulary of `select.others`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SelectOthers {
    /// A candidate the identity mapping marks none of the step's keys on every read is passed
    /// over: it stays an unknown instance, and when the step selects, its upper bound leaves out
    /// the key the step chose.
    PassOver,
}

/// Workflow #411 B4 (b-plan §2.4, D3): what a single-frame select compares on its confirmation
/// frame F2. A select over a scan confirms the chosen identity instead and declares neither.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SelectConfirm {
    /// F2's candidate set hashes like the evaluated one (`matched` / `mismatched`).
    #[default]
    CandidateSet,
    /// F2 is projected and decided again with the same fact snapshot and instant, and its
    /// decision hash equals the decision's (`decision_matched` / `decision_mismatched`).
    Decision,
    /// Workflow #404 FS-3: F2 is projected and decided again as for `Decision`, and its choice
    /// stands when it is one candidate whose anchor match origin lies within the step's
    /// `track_px` of the evaluated choice's (`tracked` / `track_lost`); only on a
    /// `repeated_anchor` layout, never beside `scan`.
    Track,
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #404 FS-3: the confirmation a failed single-frame select declared, as its
    /// `selection_decision_mismatch` names it (the vocabulary `selection_confirm`).
    enum ConfirmValue: "selection_confirm" {
        Track => "track",
    }
}

/// A select step's `on_empty` (Workflow #308 SEL-L4b, S0 §1.4): `{outcome_key}`. Workflow #482
/// K1-S2 (`package` revision 39): and `passed_over_key`, the key of an empty decision whose every
/// unknown instance the step passed over (`others: pass_over`), an uncertain end.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskSelectOnEmpty {
    outcome_key: String,
    #[serde(default)]
    passed_over_key: Option<String>,
}

/// The task-local policy document a select step names. Workflow #336 PKG-S2 (option 丙, D5):
/// a `sha256` the step may still declare is an `IgnoredPin`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskSelectPolicy {
    path: String,
    #[serde(default, rename = "sha256")]
    _ignored_sha256: actingcommand_contract::IgnoredPin,
}

impl TaskSelect {
    /// The outcome key of the step's `on_empty`, when it declares one (Workflow #308 SEL-L4b).
    pub(super) fn on_empty_key(&self) -> Option<&str> {
        self.on_empty
            .as_ref()
            .map(|on_empty| on_empty.outcome_key.as_str())
    }

    /// Workflow #482 K1-S2: the `passed_over_key` of the step's `on_empty`, when it declares one.
    pub(super) fn passed_over_key(&self) -> Option<&str> {
        self.on_empty
            .as_ref()
            .and_then(|on_empty| on_empty.passed_over_key.as_deref())
    }

    /// The step's `scan`, when it declares one (Workflow #308 SEL-L4b).
    pub(super) fn scan(&self) -> Option<&ScanDeclaration> {
        self.scan.as_ref()
    }

    /// The step's `confirm`, the default when it declares none (Workflow #411 B4).
    pub(super) fn confirm(&self) -> SelectConfirm {
        self.confirm.unwrap_or_default()
    }

    /// The layout ID has the candidate layout grammar; the document is a `policies/<name>.json`
    /// path of the task directory.
    pub(super) fn validate(&self, operation_id: &str) -> Result<(), ContainedTaskError> {
        if validate_candidate_layout_id(&self.layout_id).is_err()
            || !safe_task_local_path(&self.policy.path)
            || !self.policy.path.starts_with("policies/")
            || !self.policy.path.ends_with(".json")
        {
            return Err(ContainedTaskError::with_detail(
                SELECT_INVALID,
                format!("operation={operation_id} select declaration is malformed"),
            ));
        }
        Ok(())
    }
}

/// An admitted select step: its layout and its parsed, sealed policy document.
#[derive(Debug)]
pub(super) struct PreparedSelect {
    layout_id: String,
    /// The document's package path, `operations/<task>/<declared path>`, below the resource root.
    path: String,
    policy: SelectionPolicy,
    /// Workflow #308 SEL-L4b: the admitted `scan`.
    scan: Option<ScanDeclaration>,
    /// Workflow #308 SEL-L4b: the admitted `on_empty` outcome key.
    on_empty_key: Option<String>,
    /// Workflow #308 SEL-L4b: the feature whose identity is the step's choice (the scan's
    /// `identity_feature`, or the layout's one identity feature); `expect_identity` maps its
    /// reading through it.
    identity_feature: Option<String>,
    /// Workflow #411 B4: the admitted `confirm` of a single-frame select.
    confirm: SelectConfirm,
    /// Workflow #404 FS-3: the admitted `track_px` of a step that confirms by tracking.
    track_px: Option<u32>,
    /// Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): the step opens each round
    /// of its task's linear loop, so its `empty` decision with nothing unknown is the loop's exit,
    /// decided as a step that declares `on_empty` decides it.
    exits_loop: bool,
    /// Workflow #482 K1-S1: the step declares `others: pass_over`.
    pass_over: bool,
    /// Workflow #482 K1-S2: the admitted `passed_over_key` of the step's `on_empty`, beside
    /// `others: pass_over` only.
    passed_over_key: Option<String>,
}

impl PreparedSelect {
    /// Workflow #482 K1-S1: the step declares `others: pass_over`, so its scan's viewports mark
    /// each candidate's name as the identity mapping marks it.
    pub(super) const fn passes_over(&self) -> bool {
        self.pass_over
    }

    /// Whether an `empty` decision with nothing unknown ends the step normally: it declares
    /// `on_empty` (Workflow #308 SEL-L4b) or opens a round of a linear loop (Workflow #506 S1).
    fn ends_empty(&self) -> bool {
        self.on_empty_key.is_some() || self.exits_loop
    }

    /// The step's candidate layout (Workflow #308 SEL-L3: a scan session's layout).
    pub(super) fn layout_id(&self) -> &str {
        &self.layout_id
    }

    /// The step's sealed policy document (Workflow #308 SEL-L3: a scan session evaluates every
    /// viewport with it).
    pub(super) fn policy(&self) -> &SelectionPolicy {
        &self.policy
    }

    /// The feature whose identity is the step's choice (Workflow #308 SEL-L4b).
    pub(super) fn identity_feature(&self) -> Option<&str> {
        self.identity_feature.as_deref()
    }

    /// Workflow #463 K-R3a: the step's admitted `scan`, when it declares one.
    pub(super) fn scan(&self) -> Option<&ScanDeclaration> {
        self.scan.as_ref()
    }
}

#[cfg(test)]
impl PreparedSelect {
    /// A prepared select step for the gate tests outside this module (Workflow #386 SR-1): the
    /// layout `layout_id` and the sealed document `policy`.
    pub(super) fn for_test(layout_id: &str, policy: SelectionPolicy) -> Self {
        Self {
            layout_id: layout_id.to_owned(),
            path: "operations/task/policies/select.json".to_owned(),
            policy,
            scan: None,
            on_empty_key: None,
            identity_feature: None,
            confirm: SelectConfirm::default(),
            track_px: None,
            exits_loop: false,
            pass_over: false,
            passed_over_key: None,
        }
    }

    /// Workflow #411 B4: [`Self::for_test`] for the operation's declared `select`, with its
    /// layout and the `confirm` (Workflow #404 FS-3: and `track_px`) admission takes from it.
    pub(super) fn for_test_declared(select: &TaskSelect, policy: SelectionPolicy) -> Self {
        Self {
            confirm: select.confirm(),
            track_px: select.track_px,
            ..Self::for_test(&select.layout_id, policy)
        }
    }
}

/// A select step's confirmed candidate: the guard outcome on the confirmation frame, the
/// candidate's click rectangle and the confirmation frame, whose input context binds the tap.
/// Workflow #308 SEL-L4b: also the business ID of the step's identity feature, when the chosen
/// candidate read one (`expect_identity` compares with it).
pub(super) struct SelectedCandidate {
    pub(super) guard: ContainedTaskGuardOutcome,
    click: ClickRect,
    pub(super) frame: PageObservation,
    pub(super) identity: Option<String>,
    /// The step's action seed when the attempt already drew it (a scan's moves are sampled with
    /// it); the runtime gives a step's seed once, so the selecting tap reuses it. Workflow #406
    /// T12: with the touch keys the scan was handed.
    pub(super) draw: Option<PointDraw>,
    /// Workflow #392 DA-2b-B: whether the click rectangle was found on the frame (a
    /// `repeated_anchor` layout places it from its anchor's match) rather than declared (a fixed
    /// slot's `click`, kept in base pixels): under a translation a found rectangle lies in the
    /// scale frame and goes back to its base box before the tap is drawn.
    found: bool,
    /// Workflow #522 S4e fix round 1 (the coordinator's rulings of 12-20 on anchored scans, item
    /// 10): the anchor the candidate's layout declares (`display_anchor`), with which its slots,
    /// its band and its shared read are read, so its tap is placed with it too; `None` without one.
    anchor: Option<DisplayAnchor>,
}

/// How one attempt of a select step ended without a failure (Workflow #308 SEL-L4b).
pub(super) enum SelectAttempt {
    /// A candidate was confirmed; its tap follows. Boxed: it holds the confirmation frame, and
    /// inline it would be the one large variant (clippy `large_enum_variant`).
    Selected(Box<SelectedCandidate>),
    /// Nobody listed is present and nothing is unknown, and the step declares `on_empty` (S0
    /// §1.4, path P4): the run ends Completed with `outcome_key`, on the page `page_label` of
    /// the step's last frame. Workflow #506 S1: or the step opens a round of its task's linear
    /// loop, whose exit this is. `last_frame` is that last frame when a scan's moves took it
    /// (boxed, as `Selected` is), `None` when it is the frame the attempt was handed.
    /// EMPTY-CONFIRM: a single-frame select's end is on the frame that confirmed it, or that the
    /// attempt took up, when it is not the frame the attempt was handed.
    Empty {
        outcome_key: String,
        page_label: String,
        last_frame: Option<Box<PageObservation>>,
    },
}

impl SelectedCandidate {
    /// Workflow #392 DA-2b-B: whether a candidate of a layout of `kind` has its click rectangle
    /// found on the frame: a `repeated_anchor` layout places it from its anchor's match; a fixed
    /// slot's `click` is declared in base pixels.
    pub(super) fn found_by(kind: CandidateLayoutKind) -> bool {
        kind == CandidateLayoutKind::RepeatedAnchor
    }

    /// Tests only (Workflow #392 DA-2b-B fix round 1, review item 4): the candidate of a layout of
    /// `kind` whose click rectangle is `click` on the confirmation frame `frame`, its guard a
    /// trusted coordinate, no identity, no draw of a scan.
    #[cfg(test)]
    pub(super) fn for_test(
        click: ClickRect,
        frame: PageObservation,
        kind: CandidateLayoutKind,
    ) -> Self {
        Self {
            guard: ContainedTaskGuardOutcome::TrustedCoordinate,
            click,
            frame,
            identity: None,
            draw: None,
            found: Self::found_by(kind),
            anchor: None,
        }
    }

    /// Tests only (Workflow #522 S4e fix round 1): [`Self::for_test`] of a layout that declares
    /// `anchor`.
    #[cfg(test)]
    pub(super) fn for_test_anchored(
        click: ClickRect,
        frame: PageObservation,
        kind: CandidateLayoutKind,
        anchor: Option<DisplayAnchor>,
    ) -> Self {
        Self {
            anchor,
            ..Self::for_test(click, frame, kind)
        }
    }

    /// One tap sampled inside the candidate's click rectangle, as a `rect` click samples one
    /// (Workflow #406 T12: drawn by `draw`, landing where `choose` chooses). Workflow #392
    /// DA-2b-B: a rectangle found on a translated frame is first brought back to the base box the
    /// frame's map places there (`between_zones` when none is).
    ///
    /// Workflow #522 S4e fix round 1 (the coordinator's rulings of 12-20 on anchored scans, items
    /// 10 and 13): on a translation the tap of a candidate whose layout declares its anchor goes
    /// where the layout's boxes are read, by the same map. A found rectangle goes back to the base
    /// box the anchor's zones move onto it (`base_click_box_anchored`: never `between_zones`), a
    /// fixed slot's `click` stays its base box; either must lie wholly inside the scale frame where
    /// the anchor places it, else `display_map_unresolved` (`outside_frame`) at
    /// `display_input_map` before anything is drawn, and every sampling region of the tap carries
    /// the anchor (`ledger` 17's member), so the host sends it, and the task evidence pairs it, in
    /// the anchor's zones. Without one, and under every map but a translation, as before, byte for
    /// byte.
    pub(super) fn draw_input<E>(
        &self,
        resolution: &Resolution,
        draw: PointDraw,
        choose: &mut TouchChoice<'_, E>,
    ) -> Result<(InputAction, Option<InputSamplingEvidence>), ContainedTaskRunError<E>> {
        let map = &self.frame.display_map;
        let anchor = self
            .anchor
            .filter(|_| map.kind() == actingcommand_contract::DisplayMapKind::Translate);
        let click = if self.found {
            super::display_gate::base_click_box_anchored(map, self.click, anchor)?
        } else {
            super::display_gate::own_box_fits(map, self.click, anchor)?;
            self.click
        };
        click.validate(resolution)?;
        let (action, sampling) = drawn_tap(click, draw, choose)?;
        let sampling = sampling.map(|sampling| sampling.with_display_anchor(anchor));
        action.validate().map_err(|_| {
            ContainedTaskError::new(ExecutionKernelCode::ContainedTaskOperationInvalid.code())
        })?;
        if let InputAction::Tap { x, y } = &action {
            resolution.validate_point(*x, *y)?;
        }
        Ok((action, sampling))
    }
}

/// Contained task admission of every select step, after the program and the page set are
/// validated: the layout is a candidate layout of the recognition pack on the step's `from`
/// page; the policy document is present in the package, it reads as a selection-policy
/// document, and it applies to the layout (`contracts/selection-graph.md`, section Select
/// step). A `sha256` it may still declare is ignored (Workflow #336 PKG-S2).
pub(super) fn prepare_select_steps(
    program: &mut TaskProgram,
    control: &TaskControl,
    bundle: &LoadedBundle,
    evaluator: &RecognitionEvaluator,
) -> Result<(), ContainedTaskError> {
    let task_id = program.task_id.clone();
    let scheduled = program.scheduling_outcome.is_some();
    // Workflow #506 S1: the operation that opens each round of the task's linear loop, if any.
    let loop_first = program
        .linear_loop
        .as_ref()
        .map(|linear_loop| linear_loop.first().to_owned());
    // Workflow #506 S2: the operations of the loop's body, and the keys the marks its `reads`
    // names publish, which a round reads for the selects of its body.
    let loop_body = program
        .linear_loop
        .as_ref()
        .and_then(|linear_loop| linear_loop.body_indexes(&program.operations));
    let round_keys = program
        .linear_loop
        .as_ref()
        .map(|linear_loop| {
            linear_loop.read_keys(program.resource_readings.as_deref().unwrap_or_default())
        })
        .unwrap_or_default();
    for (index, operation) in program.operations.iter_mut().enumerate() {
        let Some(select) = &operation.select else {
            continue;
        };
        let exits_loop = loop_first.as_deref() == Some(operation.id.as_str());
        let in_body = loop_body.as_ref().is_some_and(|body| body.contains(&index));
        let failure = |code: Code, detail: String| {
            ContainedTaskError::with_detail(code, format!("operation={} {detail}", operation.id))
        };
        let layout = evaluator
            .candidate_layout(&select.layout_id)
            .ok_or_else(|| {
                failure(
                    SELECT_INVALID,
                    format!(
                        "layout={} is not a candidate layout of the recognition pack",
                        select.layout_id
                    ),
                )
            })?;
        if crate::canonical_page_anchor(&control.game, &layout.page_id)
            != crate::canonical_page_anchor(&control.game, &operation.from)
        {
            return Err(failure(
                SELECT_INVALID,
                format!(
                    "layout={} belongs to page {}, the step runs from {}",
                    layout.id, layout.page_id, operation.from
                ),
            ));
        }
        // Workflow #503 LIST-B (`contracts/selection-graph.md`, "Rules"): no select step, with a
        // scan or without, chooses over a `repeated_anchor` layout whose identity is read from
        // pictures in this release; left open, not closed off.
        if layout.reads_pictures() {
            return Err(failure(
                SELECT_INVALID,
                format!("select/layout_id layout={} identity=pictures", layout.id),
            ));
        }
        let path = format!("operations/{task_id}/{}", select.policy.path);
        let bytes = bundle
            .resource_entry(&path)
            .map_err(|_| failure(SELECT_POLICY_MISSING, format!("policy={path}")))?;
        let policy = read_policy(bytes)
            .map_err(|reason| failure(SELECT_POLICY_INVALID, format!("policy={path} {reason}")))?;
        check_policy(&policy, layout)
            .map_err(|reason| failure(SELECT_POLICY_MISMATCH, format!("policy={path} {reason}")))?;
        // Workflow #404 FS-3: `confirm: "track"` and its `track_px` (1..=64) come together, on a
        // single-frame select over a `repeated_anchor` layout, and nowhere else.
        if let Some(detail) = track_refusal(select, layout) {
            return Err(failure(SELECT_INVALID, detail));
        }
        // Workflow #308 SEL-L4b: the static checks of a scan (S0 §2.1) and the admission of
        // `on_empty` (§1.4 (a), (b) and §1.2); the route's terminal for `on_empty` is the
        // coverage or phase check's, and the post-admission refusals are the task's.
        let identity_feature = match &select.scan {
            Some(scan) => {
                if let Some(detail) = scan.admission_refusal(
                    layout,
                    Some(&policy),
                    evaluator,
                    (control.resolution.width, control.resolution.height),
                    control.task_timeout().milliseconds,
                ) {
                    return Err(failure(SELECT_INVALID, detail));
                }
                // Workflow #500 SEEK: a scan that seeks its page by one of the package's variables.
                if let Some(detail) = scan.seek_refusal(
                    layout,
                    &control.variables,
                    select.on_empty.is_some() || exits_loop,
                ) {
                    return Err(failure(SELECT_INVALID, detail));
                }
                Some(scan.identity_feature().to_owned())
            }
            None => single_identity_feature(layout),
        };
        if select.on_empty.is_some() {
            if let Some(detail) = on_empty_mode_refusal(&policy) {
                return Err(failure(SELECT_INVALID, detail));
            }
            if !scheduled {
                return Err(failure(
                    SELECT_INVALID,
                    "on_empty scheduling_outcome=absent".to_owned(),
                ));
            }
            if select.scan.is_none() && layout.kind != CandidateLayoutKind::FixedSlots {
                return Err(failure(
                    SELECT_INVALID,
                    "on_empty layout=not_fixed_slots".to_owned(),
                ));
            }
        }
        // Workflow #482 K1-S1 (`contracts/selection-graph.md`, "Passing over a name out of the
        // dictionary"): what admits `others: pass_over`.
        if select.others.is_some()
            && let Some(detail) =
                others_refusal(select, layout, identity_feature.as_deref(), exits_loop)
        {
            return Err(failure(SELECT_INVALID, detail));
        }
        // Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): a select step that
        // opens each round of a linear loop decides `empty` as one that declares `on_empty` does,
        // its empty decision with nothing unknown being the loop's exit: a `none_allowed` policy,
        // which alone decides `empty`; over a scan one that reads to its `end`, which alone covers
        // its list; on a single frame `fixed_slots`, whose slots a projection reads every time.
        if exits_loop {
            if policy.selection.mode != SelectionMode::NoneAllowed {
                return Err(failure(
                    SELECT_INVALID,
                    "loop mode=not_none_allowed".to_owned(),
                ));
            }
            match &select.scan {
                Some(scan) if !scan.declares_end() => {
                    return Err(failure(SELECT_INVALID, "loop scan_end=absent".to_owned()));
                }
                None if layout.kind != CandidateLayoutKind::FixedSlots => {
                    return Err(failure(
                        SELECT_INVALID,
                        "loop layout=not_fixed_slots".to_owned(),
                    ));
                }
                _ => {}
            }
        }
        // Fix round 1 (the coordinator's ruling 1): a policy's facts come from a snapshot of the
        // store taken outside the run, and the run's own readings are published at its end, so
        // from the second round on a stored fact is the one from before the run: a purchase
        // decided on it would be decided on weak evidence. Such a select reads the dispatch's
        // values, the overlay no store write reaches; what it reads on its frame, a candidate's
        // features, it reads anew. Workflow #506 S2 (ruling 5): every select of the body, and
        // beside them the keys the round itself reads (`reads`), which hold the round's reading
        // in place of the store's record; any other stored key is refused.
        if in_body
            && policy.facts.iter().any(|fact| {
                !fact
                    .fact_key
                    .starts_with(super::remedies::RUN_PARAMETERS_KEY_PREFIX)
                    && !round_keys.contains(&fact.fact_key)
            })
        {
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskLinearInvalid.code(),
                format!("reason=loop_select_fact operation={}", operation.id),
            ));
        }
        // Workflow #506 S2, fix round 1 (the coordinator's ruling 3): a round's reading that the
        // frame did not give is unknown, and a purchase is never decided on weak evidence, so no
        // select of the body reads a key a mark of `reads` publishes through a rule that stands in
        // for it when it is unknown with a pass: a gate whose `on_unknown` is `substitute_verdict`
        // with `passes` true, or a term whose `on_unknown` is `substitute_milli`.
        if in_body
            && let Some(rule) =
                policy.unknown_fact_passed_by(|fact_key| round_keys.contains(fact_key))
        {
            return Err(ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskLinearInvalid.code(),
                format!(
                    "reason=loop_reads_substitute operation={} rule={rule}",
                    operation.id
                ),
            ));
        }
        if select.scan.is_some()
            || select.on_empty.is_some()
            || exits_loop
            || select.others.is_some()
        {
            bound_inputs(layout, &policy, identity_feature.as_deref())
                .map_err(|detail| failure(SELECT_INVALID, format!("upper_bound {detail}")))?;
        }
        // Workflow #411 B4 (D3): the decision mode is a single-frame select's; a select over a
        // scan confirms the chosen identity.
        if select.scan.is_some() && select.confirm() == SelectConfirm::Decision {
            return Err(failure(
                SELECT_INVALID,
                "confirm=decision scan=declared".to_owned(),
            ));
        }
        let prepared = PreparedSelect {
            layout_id: select.layout_id.clone(),
            path,
            policy,
            scan: select.scan.clone(),
            on_empty_key: select.on_empty_key().map(str::to_owned),
            identity_feature,
            confirm: select.confirm(),
            track_px: select.track_px,
            exits_loop,
            pass_over: select.others == Some(SelectOthers::PassOver),
            passed_over_key: select.passed_over_key().map(str::to_owned),
        };
        operation.prepared_select = Some(Box::new(prepared));
    }
    // Workflow #482 K1-S2: no `uncertain` mapping maps an end no select step can reach.
    if let Some(detail) = uncertain_mapping_refusal(program, control) {
        return Err(ContainedTaskError::with_detail(
            ExecutionKernelCode::ContainedTaskOutcomeDeclarationInvalid.code(),
            detail,
        ));
    }
    validate_expect_identities(program, control, evaluator)
}

/// Workflow #482 K1-S2 (`contracts/selection-graph.md`, "A second key for a passed-over end"): why
/// admission refuses the program's `uncertain` mappings, if it does, the first that holds: a
/// mapping whose key is no select step's `passed_over_key`
/// (`uncertain_mapping outcome_key=<key> passed_over_key=absent`), or one that lists a page that is
/// not the `from` page of a step whose `passed_over_key` it is (`uncertain_mapping
/// outcome_key=<key> page=<page> passed_over_step=absent`). Pages compare by their canonical
/// anchors. A program without `scheduling_outcome` has none.
fn uncertain_mapping_refusal(program: &TaskProgram, control: &TaskControl) -> Option<String> {
    let declaration = program.scheduling_outcome.as_ref()?;
    for mapping in declaration
        .mappings()
        .iter()
        .filter(|mapping| mapping.uncertain())
    {
        let key = mapping.outcome_key();
        let steps = program
            .operations
            .iter()
            .filter(|operation| {
                operation
                    .select
                    .as_ref()
                    .and_then(TaskSelect::passed_over_key)
                    == Some(key)
            })
            .collect::<Vec<_>>();
        if steps.is_empty() {
            return Some(format!(
                "uncertain_mapping outcome_key={key} passed_over_key=absent"
            ));
        }
        if let Some(page) = mapping.terminal_pages().iter().find(|page| {
            !steps.iter().any(|step| {
                crate::canonical_page_anchor(&control.game, &step.from)
                    == crate::canonical_page_anchor(&control.game, page)
            })
        }) {
            return Some(format!(
                "uncertain_mapping outcome_key={key} page={page} passed_over_step=absent"
            ));
        }
    }
    None
}

/// Workflow #308 SEL-L4b (S0 §1.4 (a)): why admission refuses the policy of a select step that
/// declares `on_empty`, if it does: only a `none_allowed` policy decides `empty`. Workflow #463
/// K-R3a, fix round K-a: a dry run's draft in place of such a step's sealed document is held to
/// it too (`dry_run_scan_decide`).
pub(super) fn on_empty_mode_refusal(policy: &SelectionPolicy) -> Option<String> {
    if policy.selection.mode == SelectionMode::NoneAllowed {
        None
    } else {
        Some("on_empty mode=not_none_allowed".to_owned())
    }
}

/// Workflow #404 FS-3: why admission refuses a step's `confirm: "track"` or `track_px`, if it
/// does: `track_px` without `track`, `track` without `track_px` or with one outside
/// 1..=[`TASK_SELECTION_MAX_TRACK_PX`], `track` beside `scan` (a scan confirms the chosen
/// identity) or on a layout that is not `repeated_anchor` (a slot does not move).
fn track_refusal(select: &TaskSelect, layout: &CandidateLayout) -> Option<String> {
    let track = select.confirm() == SelectConfirm::Track;
    match (track, select.track_px) {
        (false, None) => None,
        (false, Some(_)) => Some("track_px=declared confirm=not_track".to_owned()),
        (true, None) => Some("confirm=track track_px=absent".to_owned()),
        (true, Some(track_px)) if !(1..=TASK_SELECTION_MAX_TRACK_PX).contains(&track_px) => Some(
            format!("confirm=track track_px={track_px} range=1..={TASK_SELECTION_MAX_TRACK_PX}"),
        ),
        (true, Some(_)) if select.scan.is_some() => Some("confirm=track scan=declared".to_owned()),
        (true, Some(_)) if layout.kind != CandidateLayoutKind::RepeatedAnchor => {
            Some("confirm=track layout=not_repeated_anchor".to_owned())
        }
        (true, Some(_)) => None,
    }
}

/// Workflow #482 K1-S1 (`contracts/selection-graph.md`, "Passing over a name out of the
/// dictionary"): why admission refuses a step's `others: pass_over`, if it does, the first that
/// holds: the step opens a round of a linear loop (`others loop=declared`), its scan seeks its page
/// (`others seek=declared`), its layout does not reject an unknown identity (`others
/// layout=not_reject`), it has no identity feature (`others identity=absent`) or one that is not
/// read as text (`others identity=not_text`: only an OCR read is marked none of the keys), or it
/// is a single-frame select whose layout is not `fixed_slots` (`others layout=not_fixed_slots`,
/// the layout whose every slot one frame reads, as for `on_empty`).
fn others_refusal(
    select: &TaskSelect,
    layout: &CandidateLayout,
    identity_feature: Option<&str>,
    exits_loop: bool,
) -> Option<String> {
    let identity = identity_feature
        .and_then(|name| layout.features.iter().find(|feature| feature.name == name))
        .and_then(|feature| feature.identity.as_ref());
    let refusal = if exits_loop {
        "others loop=declared"
    } else if select
        .scan
        .as_ref()
        .is_some_and(ScanDeclaration::declares_seek)
    {
        "others seek=declared"
    } else if layout.unknown_identity != UnknownIdentityHandling::Reject {
        "others layout=not_reject"
    } else if identity.is_none() {
        "others identity=absent"
    } else if !identity.is_some_and(|identity| {
        matches!(
            identity.recognition,
            CandidateIdentityRecognition::OcrAliases { .. }
        )
    }) {
        "others identity=not_text"
    } else if select.scan.is_none() && layout.kind != CandidateLayoutKind::FixedSlots {
        "others layout=not_fixed_slots"
    } else {
        return None;
    };
    Some(refusal.to_owned())
}

/// The layout's one identity feature, when it declares exactly one (Workflow #308 SEL-L4b): the
/// identity a single-frame select chooses.
fn single_identity_feature(layout: &CandidateLayout) -> Option<String> {
    let mut identities = layout
        .features
        .iter()
        .filter(|feature| feature.identity.is_some());
    match (identities.next(), identities.next()) {
        (Some(feature), None) => Some(feature.name.clone()),
        _ => None,
    }
}

/// Workflow #308 SEL-L4b (S0 §1.3, admission of `expect_identity`): `choice_of` names a select
/// operation of the same task that is the declaring one or precedes it (in phase order, or in
/// declaration order without phases), and that step has an identity feature; the declaring
/// operation is not retryable, because a retry would tap again after a mismatch; and exactly
/// one of the two paths is declared. The text path (`target_id`) needs a text-based identity,
/// because the read text is mapped through it, and an OCR target. The template path
/// (SEL-L4b-T, `templates`) is admitted for any identity kind and is checked by
/// [`validate_identity_templates`]. Every refusal is `contained_task_select_invalid`.
fn validate_expect_identities(
    program: &TaskProgram,
    control: &TaskControl,
    evaluator: &RecognitionEvaluator,
) -> Result<(), ContainedTaskError> {
    let phase_of = |id: &str| {
        program.phases.as_ref().and_then(|phases| {
            phases
                .iter()
                .position(|phase| phase.operations.iter().any(|operation| operation == id))
        })
    };
    for (index, operation) in program.operations.iter().enumerate() {
        let Some(expect) = operation
            .expect_after
            .as_ref()
            .and_then(|expectation| expectation.expect_identity.as_ref())
        else {
            continue;
        };
        let refuse = |detail: &str| {
            ContainedTaskError::with_detail(
                SELECT_INVALID,
                format!("operation={} expect_identity {detail}", operation.id),
            )
        };
        let Some((choice_index, choice)) = program
            .operations
            .iter()
            .enumerate()
            .find(|(_, candidate)| candidate.id == expect.choice_of)
        else {
            return Err(refuse("choice_of=undeclared"));
        };
        let Some(prepared) = choice.prepared_select.as_deref() else {
            return Err(refuse("choice_of=not_a_select_step"));
        };
        let precedes = match &program.phases {
            Some(_) => matches!(
                (phase_of(&choice.id), phase_of(&operation.id)),
                (Some(choice), Some(current)) if choice <= current
            ),
            None => choice_index <= index,
        };
        if !precedes {
            return Err(refuse("choice_of=after_the_step"));
        }
        // SEL-L4b-T: a step without an identity feature has no identity to read back.
        let Some(identity) = evaluator
            .candidate_layout(&prepared.layout_id)
            .zip(prepared.identity_feature())
            .and_then(|(layout, name)| layout.features.iter().find(|feature| feature.name == name))
            .and_then(|feature| feature.identity.as_ref())
        else {
            return Err(refuse("choice_of=no_identity"));
        };
        match (&expect.target_id, &expect.templates) {
            (Some(_), Some(_)) => return Err(refuse("expect_identity=target_and_templates")),
            (None, None) => return Err(refuse("expect_identity=neither")),
            (Some(_), None) | (None, Some(_)) => {}
        }
        if expect.target_id.is_some()
            && !matches!(
                identity.recognition,
                CandidateIdentityRecognition::OcrAliases { .. }
            )
        {
            return Err(refuse("choice_of=identity_not_text"));
        }
        if operation
            .retry_policy(program.defaults, control.task_timeout().milliseconds)?
            .is_some_and(|policy| policy.retryable())
        {
            return Err(refuse("operation=retryable"));
        }
        if let Some(target_id) = &expect.target_id {
            if !matches!(evaluator.target_kind(target_id), Ok(TargetKind::Ocr)) {
                return Err(refuse("target=not_ocr"));
            }
        } else if let Some(pool) = &expect.templates {
            validate_identity_templates(pool, identity, evaluator, refuse)?;
        }
    }
    Ok(())
}

/// Workflow #308 SEL-L4b-T (L4b-T.3): the template pool of an `expect_identity`. It holds
/// 1..=16 entries (`templates=count`). Each entry names a template target of the pack
/// (`template=not_template`) once (`template=duplicate`), an `id` that is an entry ID of the
/// `choice_of` identity (`template=out_of_domain`), and a target whose effective threshold is
/// above 0 (`template=threshold_zero`: a target that always passes, which REC-7 skips) and whose
/// region is a `rect` (`template=region_not_rect`); every entry searches the same rect
/// (`template=regions_differ`), the destination's one identity region. REC-7's flat-field floor
/// and mask minimums hold for every template target at pack admission already. Every refusal is
/// `contained_task_select_invalid`, built by the caller's `refuse` from the detail token.
fn validate_identity_templates(
    pool: &[TaskIdentityTemplate],
    identity: &CandidateIdentityDeclaration,
    evaluator: &RecognitionEvaluator,
    refuse: impl Fn(&str) -> ContainedTaskError,
) -> Result<(), ContainedTaskError> {
    if !(1..=MAX_IDENTITY_TEMPLATES).contains(&pool.len()) {
        return Err(refuse("templates=count"));
    }
    let pack = evaluator.pack();
    let mut targets = BTreeSet::new();
    let mut region = None;
    for entry in pool {
        let Some(target) = pack.targets.iter().find_map(|target| match target {
            RecognitionTarget::Template(template) if template.id == entry.target_id => {
                Some(template)
            }
            _ => None,
        }) else {
            return Err(refuse("template=not_template"));
        };
        if !targets.insert(entry.target_id.as_str()) {
            return Err(refuse("template=duplicate"));
        }
        if !identity.entries.iter().any(|known| known.id == entry.id) {
            return Err(refuse("template=out_of_domain"));
        }
        if pack.template_threshold(target) <= 0.0 {
            return Err(refuse("template=threshold_zero"));
        }
        let PackRegion::Rect(rect) = target.region else {
            return Err(refuse("template=region_not_rect"));
        };
        match region {
            None => region = Some(rect),
            Some(first) if first == rect => {}
            Some(_) => return Err(refuse("template=regions_differ")),
        }
    }
    Ok(())
}

pub(super) fn page_recognition_budget_ms(
    evaluator: &RecognitionEvaluator,
    detector: &actingcommand_page_detector::PageDetector,
    candidates: Option<&[&str]>,
) -> Result<u64, ContainedTaskError> {
    let targets = detector
        .page_definitions()
        .iter()
        .filter(|page| candidates.is_none_or(|ids| ids.contains(&page.id.as_str())))
        .flat_map(|page| {
            page.required
                .iter()
                .chain(page.any_of.iter().flatten())
                .chain(page.optional.iter())
                .chain(page.forbidden.iter())
                .map(String::as_str)
        });
    evaluator
        .maximum_provider_ms(targets)
        .map(|provider| provider.saturating_add(evaluator.target_sample_wait_ms()))
        .map_err(|error| ContainedTaskError::with_detail(SELECT_INVALID, error.to_string()))
}

/// Known calls and declared waits on one complete pre-input path. Initial page recognition
/// precedes StepStarted; each additional candidate frame and H2 capture recognizes pages.
pub(super) fn sampling_budget_ms(
    operation: &TaskOperation,
    evaluator: &RecognitionEvaluator,
    detector: &actingcommand_page_detector::PageDetector,
) -> Result<Option<u64>, ContainedTaskError> {
    let layout = operation
        .select
        .as_ref()
        .map(|select| {
            evaluator
                .candidate_layout(&select.layout_id)
                .ok_or_else(|| ContainedTaskError::new(SELECT_INVALID))
        })
        .transpose()?;
    if evaluator.pack().target_consensus.is_empty()
        && layout.is_none_or(|layout| !layout.has_consensus())
    {
        return Ok(None);
    }
    let guard = if operation.unguarded_trusted_coordinate {
        0
    } else {
        evaluator
            .maximum_provider_ms(operation.guard.iter().map(|guard| guard.target_id.as_str()))
            .map_err(|error| ContainedTaskError::with_detail(SELECT_INVALID, error.to_string()))?
    };
    let required = if let Some(layout) = layout {
        let frames = layout.required_frames() as u64;
        let pages = page_recognition_budget_ms(evaluator, detector, None)?;
        // H1/H2 each add F-1 frames; H2 starts with another fresh page capture. Its guard
        // runs before projection and again on the last frame when the projection adds frames.
        layout
            .maximum_provider_and_wait_ms(evaluator)
            .saturating_mul(2)
            .saturating_add(pages.saturating_mul(2 * frames - 1))
            .saturating_add(guard.saturating_mul(if frames > 1 { 2 } else { 1 }))
    } else {
        guard
    };
    Ok(Some(required))
}

/// Workflow #448 SBUD-1 (register §1.333): the one rule of a candidate projection's declared
/// provider need. A layout that has consensus, or a feature that reads an identity or an integer,
/// is projected through its candidate sampling, which checks, once its frames are taken, that what
/// is left of the step's deadline holds the layout's declared worst provider time plus waits
/// ([`CandidateLayout::maximum_provider_and_wait_ms`]) less the waits between its frames, spent by
/// then: that need is the answer. Any other layout is projected on the step's frame alone,
/// unchecked: `None`. Admission compares it with the step's limit ([`step_provider_need_ms`]).
/// SCAN-MEASURED: the run compares it with what is left on a single-frame select, a confirmation,
/// a list reading and the first viewport a select's scan reads; a later viewport of a select's
/// scan compares the smaller of it and what the scan measured ([`ProjectionNeed`]).
pub(super) fn candidate_provider_need_ms(
    layout: &CandidateLayout,
    evaluator: &RecognitionEvaluator,
) -> Option<u64> {
    let sampled = layout.has_consensus()
        || layout
            .features
            .iter()
            .any(|feature| feature.identity.is_some() || feature.integer.is_some());
    sampled.then(|| {
        layout
            .maximum_provider_and_wait_ms(evaluator)
            .saturating_sub(
                layout.required_frames().saturating_sub(1) as u64
                    * u64::from(layout.sample_interval_ms),
            )
    })
}

/// SCAN-MEASURED (`contracts/business-identity-consensus.md`, the select step's budget): the need
/// a candidate projection's two time checks compare with what is left of the step's deadline,
/// the transaction's before a layout with consensus takes its frames and the provider's before
/// the recognition. Admission is unchanged: it compares the declared worst need with the step's
/// limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProjectionNeed {
    /// The layout's declared worst need, every time: a single-frame select's projection, its
    /// confirmation's, a list reading's, and the first viewport a select's scan reads.
    Declared,
    /// A viewport of a select's scan after one it read: the longest projection the scan has
    /// measured on the budget clock, times `margin_milli` thousandths (rounded up to the
    /// millisecond), where that is less than the declared worst need; the declared worst need
    /// otherwise.
    Measured {
        longest: Duration,
        margin_milli: u32,
    },
}

impl ProjectionNeed {
    /// What a check whose declared worst need is `declared_ms` compares, in milliseconds, and
    /// whether that is the measured need (less than the declared one).
    fn of(self, declared_ms: u64) -> (u64, bool) {
        let Self::Measured {
            longest,
            margin_milli,
        } = self
        else {
            return (declared_ms, false);
        };
        let measured = longest
            .as_nanos()
            .saturating_mul(u128::from(margin_milli))
            .div_ceil(1_000_000_000);
        match u64::try_from(measured) {
            Ok(measured) if measured < declared_ms => (measured, true),
            _ => (declared_ms, false),
        }
    }
}

/// The run's refusal of a candidate projection whose need, `(required_ms, measured)`, is more
/// than `remaining`: `candidate_sample_budget_insufficient` with both, and (SCAN-MEASURED)
/// `required_measured` when the need is the measured one ([`ProjectionNeed::of`]).
fn candidate_budget_insufficient(
    (required_ms, measured): (u64, bool),
    remaining: Duration,
) -> ContainedTaskError {
    ContainedTaskError::valued(
        ExecutionKernelCode::CandidateSampleBudgetInsufficient.code(),
        |outcome| {
            let outcome = outcome.required_ms(required_ms).remaining_ms(remaining);
            if measured {
                outcome.required_measured(true)
            } else {
                outcome
            }
        },
    )
}

/// Workflow #448 SBUD-1 (register §1.333): what admission compares with a step's limit for its
/// candidate projection, [`candidate_provider_need_ms`] of the layout the step projects in a run:
/// a select step's, single-frame or over a scan, and a list reading's. `None` for any other step
/// and for a layout the check does not apply to. Admission calls it once the select steps and
/// the list readings are prepared, so the layout is the recognition pack's.
pub(super) fn step_provider_need_ms(
    operation: &TaskOperation,
    evaluator: &RecognitionEvaluator,
) -> Result<Option<u64>, ContainedTaskError> {
    let layout_id = match (
        operation.prepared_select.as_deref(),
        operation.prepared_list.as_deref(),
    ) {
        (Some(select), _) => select.layout_id(),
        (None, Some(list)) => list.layout_id(),
        (None, None) => return Ok(None),
    };
    let layout = evaluator.candidate_layout(layout_id).ok_or_else(|| {
        ContainedTaskError::with_detail(
            SELECT_INVALID,
            format!(
                "operation={} layout={layout_id} is not a candidate layout of the recognition pack",
                operation.id
            ),
        )
    })?;
    Ok(candidate_provider_need_ms(layout, evaluator))
}

/// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): what the frame
/// that confirms a single-frame select's one-frame end needs of the step's time, in milliseconds,
/// as `(checked, taken)`. `checked` is what the checks of the step's time on that frame compare.
/// Where the step's selection has a sampling budget (`scoped`, [`sampling_budget_ms`]), it is the
/// part of that sum the confirmation frame of a selected candidate takes, which admission already
/// counted: one page capture `P`, the projection `C` with its further frames `(F-1)·P`, and the
/// guard `G` once, or twice when the projection adds frames. Otherwise only the candidate
/// projection compares with the step's deadline, by its own need
/// ([`candidate_provider_need_ms`]), and a layout without one needs nothing. `taken` is what the
/// frame takes once the wait for the slots to be still has ended, which that wait leaves: the same
/// where the selection is scoped; otherwise `checked` with the frame's own page capture `P` and
/// its guard `G` before it (such a layout declares no consensus, so its projection adds no frame).
fn end_confirmation_need_ms(
    operation: &TaskOperation,
    layout: &CandidateLayout,
    evaluator: &RecognitionEvaluator,
    detector: &actingcommand_page_detector::PageDetector,
    scoped: bool,
) -> Result<(u64, u64), ContainedTaskError> {
    let guard = if operation.unguarded_trusted_coordinate {
        0
    } else {
        evaluator
            .maximum_provider_ms(operation.guard.iter().map(|guard| guard.target_id.as_str()))
            .map_err(|error| ContainedTaskError::with_detail(SELECT_INVALID, error.to_string()))?
    };
    let pages = page_recognition_budget_ms(evaluator, detector, None)?;
    if !scoped {
        let checked = candidate_provider_need_ms(layout, evaluator).unwrap_or(0);
        return Ok((checked, checked.saturating_add(pages).saturating_add(guard)));
    }
    let frames = layout.required_frames() as u64;
    let checked = layout
        .maximum_provider_and_wait_ms(evaluator)
        .saturating_add(pages.saturating_mul(frames))
        .saturating_add(guard.saturating_mul(if frames > 1 { 2 } else { 1 }));
    Ok((checked, checked))
}

/// The selection-policy crate's own reading: the byte limit, the typed decode, the canonical
/// form (no floats, no unsafe integers, no duplicate keys) and the document validation.
fn read_policy(bytes: &[u8]) -> Result<SelectionPolicy, String> {
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err(format!(
            "{} bytes exceed the {MAX_DOCUMENT_BYTES}-byte document limit",
            bytes.len()
        ));
    }
    let policy: SelectionPolicy =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    parse_canonical_json(bytes).map_err(|error| error.to_string())?;
    policy.validate().map_err(|error| error.to_string())?;
    Ok(policy)
}

/// The document applies to `layout`: it names the layout, reads only features the layout
/// declares with their type (`passed` as boolean, `measure_milli`, `ocr_integer` and, Workflow
/// #404 FS-2, `anchor_milli` as integer), and requires exactly one candidate. A document that
/// reads a record list through `keyed_fact` needs a
/// layout that rejects unknown identities, so the evaluator never meets an unknown key. Workflow
/// #357 DB-2 (K3): so does a document that declares a shared table, and each `table` read keys
/// its rows by the layout's identity field. Admission reads the document only, never a table.
fn check_policy(policy: &SelectionPolicy, layout: &CandidateLayout) -> Result<(), String> {
    if policy.applies_to.candidate_layout_id != layout.id {
        return Err(format!(
            "applies_to={} differs from layout={}",
            policy.applies_to.candidate_layout_id, layout.id
        ));
    }
    for field in &policy.fields {
        let feature = layout
            .features
            .iter()
            .find(|feature| feature.name == field.name);
        match (feature.map(|feature| feature.value), &field.value_type) {
            (Some(CandidateFeatureValue::Passed), ValueType::Boolean)
            | (
                Some(CandidateFeatureValue::MeasureMilli | CandidateFeatureValue::OcrInteger),
                ValueType::Integer,
            ) => {}
            // Workflow #404 FS-2b: on the one layout kind that carries the feature.
            (Some(CandidateFeatureValue::AnchorMilli), ValueType::Integer)
                if layout.kind == CandidateLayoutKind::RepeatedAnchor => {}
            (Some(CandidateFeatureValue::Identity), ValueType::EnumString { allowed })
                if feature
                    .and_then(|feature| feature.identity.as_ref())
                    .is_some_and(|identity| {
                        let mut allowed = allowed.clone();
                        allowed.sort();
                        identity.domain() == allowed
                    }) => {}
            (None, _) => {
                return Err(format!(
                    "field={} is not a feature of layout={}",
                    field.name, layout.id
                ));
            }
            (Some(_), _) => {
                return Err(format!(
                    "field={} is typed unlike its feature of layout={}",
                    field.name, layout.id
                ));
            }
        }
    }
    if layout.features.iter().any(|feature| {
        feature.identity.is_some() || feature.integer.is_some() || feature.consensus.is_some()
    }) && policy.gates.iter().any(|gate| {
        matches!(
            gate.on_unknown,
            GateUnknownHandling::SubstituteVerdict { passes: true }
        )
    }) {
        return Err(
            "declared identity, integer or consensus selection requires fail-closed hard gates"
                .into(),
        );
    }
    if layout.unknown_identity == UnknownIdentityHandling::ReadableAttributes {
        for term in &policy.scoring {
            if let TermUnknownHandling::SubstituteMilli { value_milli } = term.on_unknown {
                let identity_term = matches!(&term.value, ValueRef::Field { field }
                    if layout.features.iter().any(|feature| feature.name == *field && feature.identity.is_some()));
                if !identity_term || i128::from(value_milli) * i128::from(term.weight_milli) > 0 {
                    return Err("readable_attributes permits only a nonpositive identity substitution; other scoring inputs must be known".into());
                }
            }
        }
    }
    if policy.uses_record_lists() && layout.unknown_identity != UnknownIdentityHandling::Reject {
        return Err(format!(
            "layout={} unknown_identity=readable_attributes record_list=declared",
            layout.id
        ));
    }
    if policy.uses_tables() {
        if layout.unknown_identity != UnknownIdentityHandling::Reject {
            return Err(format!(
                "layout={} unknown_identity=readable_attributes tables=declared",
                layout.id
            ));
        }
        for key_field in policy.table_key_fields() {
            if !layout
                .features
                .iter()
                .any(|feature| feature.name == key_field && feature.identity.is_some())
            {
                return Err(format!(
                    "layout={} key_field={key_field} identity=undeclared",
                    layout.id
                ));
            }
        }
    }
    if policy.selection.required_count != 1 {
        return Err(format!(
            "required_count={} where a select step chooses one candidate",
            policy.selection.required_count
        ));
    }
    Ok(())
}

/// The layout's candidate projection on one scene; a projection failure keeps its code. Workflow
/// #463 SEL-GRID G2: the dry run projects with its names' reads (`project_candidates_read`), so
/// this form is the tests' alone.
#[cfg(test)]
fn project(
    evaluator: &RecognitionEvaluator,
    scene: &Scene,
    layout_id: &str,
) -> Result<CandidateProjection, ContainedTaskError> {
    project_placed(evaluator, scene, layout_id).map(|(projection, _, _)| projection)
}

/// Workflow #404 FS-3: the layout's candidate projection on one scene with each candidate's
/// origin, in candidate order (the anchor match's top-left corner of a `repeated_anchor`
/// instance); a projection failure keeps its code. Workflow #503 LIST-B: and what the identity
/// mapping judged of the layout's picture pool beside it.
fn project_placed(
    evaluator: &RecognitionEvaluator,
    scene: &Scene,
    layout_id: &str,
) -> Result<JudgedProjection, ContainedTaskError> {
    evaluator
        .scene_context(scene)
        .project_candidates_judged(layout_id)
        .map_err(projection_error)
}

/// Workflow #503 LIST-B: a step's projection ([`PreparedContainedTask::project_transaction_judged`]):
/// the projection, each candidate's origin, what the identity mapping judged of the layout's
/// picture pool beside it, and the last frame the transaction sampled, if any.
pub(super) struct TransactionProjection {
    pub(super) projection: CandidateProjection,
    pub(super) origins: Vec<PackPoint>,
    pub(super) judged: CandidatePoolJudgements,
    pub(super) last: Option<PageObservation>,
}

/// A projection's failure as a select step's error, its code kept (Workflow #463 SEL-GRID G2: one
/// mapping for [`project_placed`] and the dry run's read projection). Workflow #522 S4e: a failure
/// whose cause's outcome has its own code (a layout whose anchored box does not fit the scene,
/// `display_map_unresolved`) keeps that outcome's values too; every other failure as before.
fn projection_error(failure: CandidateProjectionFailure) -> ContainedTaskError {
    let error = ContainedTaskError::with_detail(failure.code(), failure.detail())
        .with_ppocr_diagnostics(
            failure
                .cause()
                .map(|cause| cause.ppocr_diagnostics().clone())
                .unwrap_or_default(),
        );
    match failure
        .cause()
        .and_then(|cause| cause.outcome())
        .filter(|outcome| outcome.is(failure.code()))
    {
        Some(outcome) => error.with_values(outcome.clone()),
        None => error,
    }
}

/// Workflow #404 FS-3: the Chebyshev distance in pixels between the anchor match origins of
/// `candidate_id` in one projection and `tracked_id` in another, each found by its instance
/// index in its own origins.
fn anchor_shift(
    (projection, origins): (&CandidateProjection, &[PackPoint]),
    candidate_id: &str,
    (tracked, tracked_origins): (&CandidateProjection, &[PackPoint]),
    tracked_id: &str,
) -> Result<u32, ContainedTaskError> {
    let origin = |projection: &CandidateProjection, origins: &[PackPoint], id: &str| {
        projection
            .candidate(id)
            .and_then(|candidate| usize::try_from(candidate.instance_index).ok())
            .and_then(|index| origins.get(index).copied())
            .ok_or_else(|| {
                ContainedTaskError::with_detail(
                    SELECTION_EVALUATION_FAILED,
                    format!("selected candidate {id} has no anchor match origin"),
                )
            })
    };
    let from = origin(projection, origins, candidate_id)?;
    let to = origin(tracked, tracked_origins, tracked_id)?;
    Ok(from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)))
}

/// The evaluator's decision over the actionable candidates of `projection`, each feature a
/// field of its name: a boolean or an integer as the projection carries it.
fn decide(
    policy: &SelectionPolicy,
    tables: &SelectionTables,
    layout: &CandidateLayout,
    projection: &CandidateProjection,
    facts: &SelectionFactSnapshot,
    now_unix_ms: u64,
) -> Result<SelectionDecision, ContainedTaskError> {
    let candidates = projection
        .candidates()
        .iter()
        .filter(|candidate| candidate.actionable)
        .filter(|candidate| {
            layout
                .features
                .iter()
                .filter(|feature| feature.consensus.is_some())
                .all(|feature| {
                    candidate
                        .features
                        .get(&feature.name)
                        .is_some_and(|value| !matches!(value, CandidateFeature::Unknown { .. }))
                })
        })
        .filter(|candidate| {
            layout.unknown_identity == UnknownIdentityHandling::ReadableAttributes
                || layout
                    .features
                    .iter()
                    .filter(|feature| feature.identity.is_some())
                    .all(|feature| {
                        matches!(
                            candidate.features.get(&feature.name),
                            Some(CandidateFeature::Identity { .. })
                        )
                    })
        })
        .map(|candidate| Candidate {
            candidate_id: candidate.id.clone(),
            fields: candidate
                .features
                .iter()
                .filter_map(|(name, feature)| {
                    let value = match feature {
                        CandidateFeature::Boolean { value, .. } => ScalarValue::Boolean(*value),
                        CandidateFeature::Integer { value, .. } => ScalarValue::Integer(*value),
                        CandidateFeature::Identity { value, .. } => {
                            ScalarValue::String(value.clone())
                        }
                        CandidateFeature::Unknown { .. } => return None,
                    };
                    Some((name.clone(), value))
                })
                .collect(),
        })
        .collect::<Vec<_>>();
    evaluate_with_tables(policy, tables, &candidates, facts, now_unix_ms).map_err(|error| {
        ContainedTaskError::with_detail(SELECTION_EVALUATION_FAILED, error.to_string())
    })
}

/// Workflow #357 DB-2 (TB7): the tables this select step's document declares, as its runtime
/// answers for them from the run's preparation. No file is read. A table bound in preparation
/// binds again; a refusal here means the runtime answered with another table, and a table it
/// cannot answer for is the evaluator's `dangling_reference`: both `selection_evaluation_failed`.
fn step_tables<R: ContainedTaskRuntime>(
    runtime: &mut R,
    policy: &SelectionPolicy,
) -> Result<SelectionTables, ContainedTaskError> {
    super::run_tables::evaluation_tables(runtime, policy).map_err(|refusal| {
        ContainedTaskError::with_detail(SELECTION_EVALUATION_FAILED, refusal.to_string())
    })
}

/// The one chosen candidate of a `selected` decision; `None` for every other outcome.
fn chosen(decision: &SelectionDecision) -> Result<Option<&str>, ContainedTaskError> {
    match (&decision.outcome, decision.selected.as_slice()) {
        (SelectionOutcome::Selected { .. }, [candidate_id]) => Ok(Some(candidate_id.as_str())),
        (SelectionOutcome::Selected { count }, _) => Err(ContainedTaskError::with_detail(
            SELECTION_EVALUATION_FAILED,
            format!("selected count={count} where one candidate is required"),
        )),
        _ => Ok(None),
    }
}

/// Workflow #411 B4 (b-plan §2.4; register §1.166): the decision hash of `decision` over
/// `projection`, the SHA-256 as 64 lowercase hexadecimal digits of the compact JSON
/// `{"candidates":[{"id","click":{"x","y","width","height"},"status"}],"selected","outcome_key"}`:
/// the projection's actionable candidates in projection order, each with its click rectangle and
/// its verdict's status (`ranked`, `gate_rejected` or `unknown_dropped`; `null` for a candidate
/// [`decide`] keeps from the evaluator), the selected IDs in the decision's order and the outcome
/// key. No feature value enters it, so a reading that changes without changing the decision
/// keeps it. A reader never recomputes it.
fn decision_hash(
    projection: &CandidateProjection,
    decision: &SelectionDecision,
) -> Result<String, ContainedTaskError> {
    #[derive(Serialize)]
    struct DecidedCandidate<'a> {
        id: &'a str,
        click: CandidateRect,
        status: Option<CandidateStatus>,
    }
    #[derive(Serialize)]
    struct Decided<'a> {
        candidates: Vec<DecidedCandidate<'a>>,
        selected: &'a [String],
        outcome_key: &'a str,
    }
    let status = |candidate_id: &str| {
        decision
            .candidates
            .iter()
            .find(|verdict| verdict.candidate_id == candidate_id)
            .map(|verdict| verdict.status)
    };
    let decided = Decided {
        candidates: projection
            .candidates()
            .iter()
            .filter(|candidate| candidate.actionable)
            .map(|candidate| DecidedCandidate {
                id: &candidate.id,
                click: candidate.click,
                status: status(&candidate.id),
            })
            .collect(),
        selected: &decision.selected,
        outcome_key: &decision.outcome_key,
    };
    let bytes = serde_json::to_vec(&decided).map_err(|error| {
        ContainedTaskError::with_detail(
            SELECTION_EVALUATION_FAILED,
            format!("decision hash: {error}"),
        )
    })?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

/// The `kind` of a decision outcome, as its serde tag names it.
fn outcome_kind(outcome: &SelectionOutcome) -> &'static str {
    match outcome {
        SelectionOutcome::Selected { .. } => "selected",
        SelectionOutcome::Empty => "empty",
        SelectionOutcome::Insufficient { .. } => "insufficient",
        SelectionOutcome::Ambiguous { .. } => "ambiguous",
        SelectionOutcome::Unknown { .. } => "unknown",
    }
}

/// The contract's mirror of one evaluator value, through their shared serde shape
/// (`contracts/selection-graph.md`, section Evaluator mirror).
fn mirror<T: Serialize, U: DeserializeOwned>(value: &T) -> Result<U, ContainedTaskError> {
    serde_json::to_value(value)
        .and_then(serde_json::from_value)
        .map_err(|error| {
            ContainedTaskError::with_detail(
                SELECTION_EVALUATION_FAILED,
                format!("decision record: {error}"),
            )
        })
}

/// The record's outcome of the decision (ledger revision 3): an unknown outcome keeps its
/// reason, and the evaluator's `detail` text stays out of the record.
fn record_outcome(outcome: &SelectionOutcome) -> Result<TaskSelectionOutcome, ContainedTaskError> {
    match outcome {
        SelectionOutcome::Unknown { reason, .. } => Ok(TaskSelectionOutcome::Unknown {
            reason: mirror(reason)?,
        }),
        other => mirror(other),
    }
}

/// The record's reason chain (ledger revision 3): each reason's outcome, its code with its
/// values; the evaluator's English `detail` stays out of the record.
fn record_reasons(reasons: &[DecisionReason]) -> Vec<PolicyReasonRecord> {
    reasons
        .iter()
        .map(|reason| PolicyReasonRecord(reason.outcome.clone()))
        .collect()
}

/// The record's per-candidate breakdown: each gate's and term's result as its
/// `selection_result` (ledger revision 3), each reason as [`record_reasons`] keeps it.
fn record_verdicts(
    verdicts: &[CandidateVerdict],
) -> Result<Vec<TaskSelectionVerdict>, ContainedTaskError> {
    verdicts
        .iter()
        .map(|verdict| {
            Ok(TaskSelectionVerdict {
                candidate_id: verdict.candidate_id.clone(),
                status: mirror(&verdict.status)?,
                score_milli: verdict.score_milli,
                rank: verdict.rank,
                gates: verdict
                    .gates
                    .iter()
                    .map(|gate| {
                        Ok(TaskSelectionGateResult {
                            gate_id: gate.gate_id.clone(),
                            selection_result: mirror(&gate.outcome)?,
                        })
                    })
                    .collect::<Result<_, ContainedTaskError>>()?,
                terms: verdict
                    .terms
                    .iter()
                    .map(|term| {
                        Ok(TaskSelectionTermResult {
                            term_id: term.term_id.clone(),
                            selection_result: mirror(&term.outcome)?,
                            weight_milli: term.weight_milli,
                            contribution_milli: term.contribution_milli,
                        })
                    })
                    .collect::<Result<_, ContainedTaskError>>()?,
                reasons: record_reasons(&verdict.reasons),
            })
        })
        .collect()
}

/// The decision's record, mirrored before the confirmation frame is captured; the attempt
/// sets its `confirmation`.
fn selection_record(
    prepared: &PreparedSelect,
    projection: &CandidateProjection,
    snapshot: &InstanceFactSnapshot,
    now_unix_ms: u64,
    decision: &SelectionDecision,
) -> Result<TaskSelectionRecord, ContainedTaskError> {
    Ok(TaskSelectionRecord {
        layout_id: projection.layout_id().to_owned(),
        page_id: projection.page_id().to_owned(),
        projection: projection.clone().into(),
        policy: TaskSelectionPolicy {
            path: prepared.path.clone(),
            policy_sha256: decision.policy_sha256.clone(),
            policy_id: decision.policy_id.clone(),
        },
        fact_snapshot_id: decision.fact_snapshot_id.clone(),
        input_ledger_position: snapshot.ledger_position,
        input_fact_revisions: None,
        now_unix_ms,
        input_sha256: decision.input_sha256.clone(),
        selection_result: record_outcome(&decision.outcome)?,
        outcome_key: decision.outcome_key.clone(),
        selected: decision.selected.clone(),
        verdicts: record_verdicts(&decision.candidates)?,
        reasons: record_reasons(&decision.reasons),
        confirmation: TaskSelectionConfirmation::NotAttempted,
        unknown_check: None,
        multi_select: None,
    })
}

/// How a confirmation ended: the record's `confirmation`, and the candidate to tap or the
/// failure the attempt returns once the record is written.
type Confirmation<E> = (
    TaskSelectionConfirmation,
    Result<SelectedCandidate, ContainedTaskRunError<E>>,
);

/// What a single-frame select step evaluated, as its confirmation frame is checked against it:
/// the projection with each candidate's anchor match origin (`origins`, in candidate order;
/// Workflow #404 FS-3), the decision, and the facts, tables and instant it was decided with.
struct Evaluated<'a> {
    projection: &'a CandidateProjection,
    origins: &'a [PackPoint],
    decision: &'a SelectionDecision,
    facts: &'a SelectionFactSnapshot,
    tables: &'a SelectionTables,
    now_unix_ms: u64,
}

/// The pinned state a single-frame select decides with: the instance fact snapshot, the facts and
/// tables read from it and the instant. EMPTY-CONFIRM: every frame of one attempt is decided with
/// the same, as a confirmation frame decided again is (Workflow #411 B4).
struct Pinned<'a> {
    snapshot: &'a InstanceFactSnapshot,
    facts: &'a SelectionFactSnapshot,
    tables: &'a SelectionTables,
    now_unix_ms: u64,
}

/// EMPTY-CONFIRM: one frame's decision in a single-frame select's attempt, with the record it
/// writes (its `confirmation` set once the attempt knows it), the unknown check and passed-over
/// cells beside it, and the `passed_over_key` it ends on when every unknown instance was passed
/// over (Workflow #482 K1-S2). Since 0.12.206 also how many anchor matches of the frame the
/// layout's `instance_suppress_iou_milli` left out, which the record does not hold.
struct Decided {
    projection: CandidateProjection,
    origins: Vec<PackPoint>,
    decision: SelectionDecision,
    record: TaskSelectionRecord,
    checked: Option<(TaskSelectionUnknownCheck, Vec<PassedOverCell>)>,
    passed_over_end: Option<String>,
    suppressed_instances: Option<usize>,
}

/// EMPTY-CONFIRM: the frame that confirms a one-frame end and the layout's projection on it.
type EndFrame = (PageObservation, TransactionProjection);

/// EMPTY-CONFIRM: how one frame's decision would end a single-frame select's attempt: its one
/// chosen candidate, whose confirmation follows; a one-frame end; or a failure, before any input.
enum Verdict {
    Select(String),
    End(FrameEnd),
    Fail(ContainedTaskError),
}

/// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): a successful end a
/// single-frame select decides on one frame: `on_empty` (Workflow #308 SEL-L4b) or a linear loop's
/// exit (Workflow #506 S1) with `outcome_key` the step's `on_empty` key, empty for an exit without
/// one; or, `passed_over`, the end on the step's `passed_over_key` (Workflow #482 K1-S2). Two
/// frames decide the same end when these are equal.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FrameEnd {
    passed_over: bool,
    outcome_key: String,
}

impl Decided {
    /// The decision on one frame's projection `projected`, with `pinned`'s facts, tables and
    /// instant, as a single-frame select decides: its record, the unknown-instance rules of a
    /// step that may end empty or passes over, and the end of a step whose every unknown instance
    /// was passed over.
    fn on(
        prepared: &PreparedSelect,
        layout: &CandidateLayout,
        pinned: &Pinned<'_>,
        projected: TransactionProjection,
    ) -> Result<Self, ContainedTaskError> {
        let TransactionProjection {
            projection,
            origins,
            judged,
            ..
        } = projected;
        let decision = decide(
            &prepared.policy,
            pinned.tables,
            layout,
            &projection,
            pinned.facts,
            pinned.now_unix_ms,
        )?;
        let mut record = selection_record(
            prepared,
            &projection,
            pinned.snapshot,
            pinned.now_unix_ms,
            &decision,
        )?;
        // Workflow #482 K1-S1: the candidates a step that declares `others: pass_over` passes
        // over; none for every other step.
        let passed_over = if prepared.pass_over {
            passed_over_candidates(layout, &projection, &judged, prepared.identity_feature())
        } else {
            BTreeSet::new()
        };
        // Workflow #308 SEL-L4b: rules 2 and 3 of S0 §3.2 apply to a single-frame select that
        // declares `on_empty`, whose record then carries `unknown_check` (§1.9). Workflow #506
        // S1: and to one that opens a round of a linear loop. Workflow #482 K1-S1: and to one
        // that passes over, whose passed-over candidates those rules judge.
        let checked = if prepared.ends_empty() || prepared.pass_over {
            Some(single_frame_unknown_check(
                prepared,
                layout,
                &projection,
                &decision,
                &passed_over,
                (pinned.facts, pinned.tables, pinned.now_unix_ms),
            )?)
        } else {
            None
        };
        record.unknown_check = checked.as_ref().map(|(check, _)| *check);
        // Workflow #482 K1-S2 (`contracts/selection-graph.md`, "A second key for a passed-over
        // end"): an empty decision whose every unknown instance the step passed over ends on its
        // `passed_over_key`, the record as a blocked one's; any other unknown instance keeps it
        // blocked.
        let passed_over_end = prepared.passed_over_key.clone().filter(|_| {
            checked
                .as_ref()
                .is_some_and(|(check, cells)| ends_passed_over(&decision, check, cells.len()))
        });
        Ok(Self {
            projection,
            origins,
            decision,
            record,
            checked,
            passed_over_end,
            suppressed_instances: judged.suppressed_instances(),
        })
    }

    /// How this decision ends the attempt (S0 §3.4, the paths of a single-frame select): a
    /// passed-over end; a decision unknown instances block (`selection_result_blocked`); an empty
    /// one with nothing unknown of a step that ends empty; any other decision that chose nobody
    /// (`selection_not_selected`); or the one chosen candidate. A `selected` decision that chose
    /// more than one is `selection_evaluation_failed`, before any record.
    fn verdict(&self, prepared: &PreparedSelect) -> Result<Verdict, ContainedTaskError> {
        let chosen = chosen(&self.decision)?;
        let unknown_check = self.record.unknown_check;
        if let (None, Some(_), Some(outcome_key)) = (chosen, unknown_check, &self.passed_over_end) {
            return Ok(Verdict::End(FrameEnd {
                passed_over: true,
                outcome_key: outcome_key.clone(),
            }));
        }
        Ok(match (chosen, unknown_check) {
            (_, Some(check)) if check.blocking != TaskSelectionBlocking::None => Verdict::Fail(
                result_blocked(&self.decision, check.blocking, check.unknown_instances),
            ),
            (None, Some(_))
                if prepared.ends_empty()
                    && matches!(self.decision.outcome, SelectionOutcome::Empty) =>
            {
                Verdict::End(FrameEnd {
                    passed_over: false,
                    outcome_key: prepared.on_empty_key.clone().unwrap_or_default(),
                })
            }
            (None, _) => Verdict::Fail(ContainedTaskError::with_detail(
                SELECTION_NOT_SELECTED,
                format!(
                    "{}:{}",
                    outcome_kind(&self.decision.outcome),
                    self.decision.outcome_key
                ),
            )),
            (Some(candidate_id), _) => Verdict::Select(candidate_id.to_owned()),
        })
    }
}

/// EMPTY-CONFIRM: the slots of a `fixed_slots` layout as the Runtime's one frame-change measure
/// compares two frames, each slot's rectangle at the default threshold of a recheck's
/// `still_frames` (Workflow #411 B12): the slots are still while no slot's rectangle changed by
/// more. Workflow #522 S4e: each slot with the anchor its layout declares (`display_anchor`), where
/// the layout's projection reads it on a translated frame.
struct StillSlots(Vec<StillScreen>);

impl StillSlots {
    fn of(layout: &CandidateLayout) -> Self {
        Self(
            layout
                .slots
                .iter()
                .map(|slot| StillScreen::of_region(Rect::from(slot.rect), layout.display_anchor))
                .collect(),
        )
    }

    /// Each slot's frame-change digest of `scene`.
    fn digests(&self, scene: &Scene) -> Result<Vec<super::ColorDigest>, ContainedTaskError> {
        self.0.iter().map(|still| still.digest(scene)).collect()
    }

    /// Whether any slot changed by more than the threshold between `previous` and `current`.
    fn moved(
        &self,
        previous: &[super::ColorDigest],
        current: &[super::ColorDigest],
    ) -> Result<bool, ContainedTaskError> {
        for ((still, before), after) in self.0.iter().zip(previous).zip(current) {
            if still.moved(before, after)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// EMPTY-CONFIRM: whether `error` is a check of the step's time on the frame that confirms a
/// one-frame end: the sampling budget or deadline of its page recognition or of its candidate
/// projection.
fn short_of_time(error: &ContainedTaskError) -> bool {
    [
        ExecutionKernelCode::RecognitionSampleBudgetInsufficient,
        ExecutionKernelCode::RecognitionSampleDeadlineExceeded,
        ExecutionKernelCode::CandidateSampleBudgetInsufficient,
        ExecutionKernelCode::CandidateSampleDeadlineExceeded,
    ]
    .into_iter()
    .any(|code| error.code().as_str() == code.as_str())
}

/// EMPTY-CONFIRM: the failure of a frame that was to confirm the one-frame end `end` of a step that
/// already took a frame up once, and that decided otherwise (`decision`, of the kind
/// `selection_kind`): `selection_decision_mismatch`, before any input.
fn end_not_confirmed(
    operation_id: &str,
    end: &FrameEnd,
    decision: &SelectionDecision,
) -> ContainedTaskError {
    let kind = SelectionKind::of(&decision.outcome);
    ContainedTaskError::with_detail(
        SELECTION_DECISION_MISMATCH,
        format!(
            "operation={operation_id} end={} passed_over={} selection_kind={kind}",
            end.outcome_key, end.passed_over
        ),
    )
    .with_values(Outcome::new(SELECTION_DECISION_MISMATCH).selection_kind(kind))
}

impl PreparedContainedTask {
    /// The layout's projection on `first` as a select step takes it: candidate sampling and
    /// its budget against `deadline`, every candidate evaluation recorded. A scan session
    /// (Workflow #308 SEL-L3) projects each viewport frame with it; Workflow #503 LIST-B: through
    /// [`Self::project_transaction_judged`], so this form is the tests' alone.
    #[cfg(test)]
    pub(super) fn project_transaction<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        first: &PageObservation,
        layout: &CandidateLayout,
        timing: ContainedTaskTimingContext,
        deadline: Instant,
    ) -> Result<(CandidateProjection, Option<PageObservation>), ContainedTaskRunError<R::Error>>
    {
        self.project_transaction_placed(runtime, operation, first, layout, timing, deadline)
            .map(|(projection, _, last)| (projection, last))
    }

    /// Workflow #404 FS-3: [`Self::project_transaction`] with each candidate's origin, in
    /// candidate order, on the frame the projection was taken on (the anchor match's top-left
    /// corner of a `repeated_anchor` instance).
    #[allow(clippy::type_complexity)]
    fn project_transaction_placed<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        first: &PageObservation,
        layout: &CandidateLayout,
        timing: ContainedTaskTimingContext,
        deadline: Instant,
    ) -> Result<
        (CandidateProjection, Vec<PackPoint>, Option<PageObservation>),
        ContainedTaskRunError<R::Error>,
    > {
        self.project_transaction_judged(runtime, operation, first, layout, timing, deadline)
            .map(|taken| (taken.projection, taken.origins, taken.last))
    }

    /// Workflow #503 LIST-B (`contracts/business-identity-consensus.md`, "A layout's pool"):
    /// [`Self::project_transaction_placed`] with what the identity mapping judged of each read of
    /// the layout's picture pool beside the projection, which a list reading's scan hands to
    /// [`CandidateLayout::name_mark`] and keeps no longer than its viewport (its dry run keeps
    /// the readings). Each pool's template evaluations count in the run's timing in aggregate,
    /// one evaluation of the pool's time for each projection that read it
    /// (`ContainedTaskRuntime::record_candidate_pool`); no row is written for a template that
    /// was evaluated, and a template whose evaluation failed is recorded as any failed
    /// evaluation is. SCAN-MEASURED: its checks compare the layout's declared worst need
    /// ([`ProjectionNeed::Declared`], [`Self::project_transaction_needing`]).
    pub(super) fn project_transaction_judged<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        first: &PageObservation,
        layout: &CandidateLayout,
        timing: ContainedTaskTimingContext,
        deadline: Instant,
    ) -> Result<TransactionProjection, ContainedTaskRunError<R::Error>> {
        self.project_transaction_needing(
            runtime,
            operation,
            first,
            layout,
            (timing, deadline, ProjectionNeed::Declared),
        )
    }

    /// SCAN-MEASURED (`contracts/business-identity-consensus.md`, the select step's budget):
    /// [`Self::project_transaction_judged`] whose two time checks compare `need`
    /// ([`ProjectionNeed::of`]): a layout with consensus the transaction's need before it takes
    /// its frames, every sampled layout the provider's need before its recognition. The check
    /// before each further frame (its interval) is unchanged. A recognition its own time gate in
    /// the recognition pack refused before it started ends the projection with the same codes:
    /// `candidate_sample_deadline_exceeded` when the deadline had passed,
    /// `candidate_sample_budget_insufficient` (that recognition's own limit and what is left)
    /// when less was left than its limit; every other failure of the projection keeps its code.
    pub(super) fn project_transaction_needing<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        first: &PageObservation,
        layout: &CandidateLayout,
        (timing, deadline, need): (ContainedTaskTimingContext, Instant, ProjectionNeed),
    ) -> Result<TransactionProjection, ContainedTaskRunError<R::Error>> {
        // Workflow #448 SBUD-1 (register §1.333): which layouts are sampled and checked, and the
        // declared need the check below compares, are the rule admission compares with the step's
        // limit.
        let Some(provider_ms) = candidate_provider_need_ms(layout, &self.evaluator) else {
            let (projection, origins, judged) =
                project_placed(&self.evaluator, &first.scene, &layout.id)?;
            return Ok(TransactionProjection {
                projection,
                origins,
                judged,
                last: None,
            });
        };
        // Workflow #386 SR-1 (scheduling model §2.1): the deadline is compared on the
        // observation clock; past it the candidate sampling timed out. #385 P-k (performance
        // model v1.4.2 §5.2–§5.3): `deadline` is a budget instant of `timing`'s budget clock, and
        // the pauses between samples last their interval × f.
        let pace = timing.pace();
        let check_deadline = |now: Instant| {
            if now >= deadline {
                Err(ContainedTaskError::new(
                    ExecutionKernelCode::CandidateSampleDeadlineExceeded.code(),
                ))
            } else {
                Ok(())
            }
        };
        // SCAN-MEASURED: a need and whether it is the measured one ([`ProjectionNeed::of`]).
        let insufficient = |required: (u64, bool), now: Instant| {
            candidate_budget_insufficient(required, deadline.saturating_duration_since(now))
        };
        check_deadline(super::budget_observation_now(runtime, pace))?;
        if layout.has_consensus() {
            // Workflow #386 SR-1 (§2.2): whether the runtime samples is its own answer; the
            // checkpoint only answers cancellation.
            if !runtime.sampling_supported() {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::CandidateSamplingRuntimeUnsupported.code(),
                )
                .into());
            }
            runtime
                .candidate_sampling_checkpoint()
                .map_err(ContainedTaskRunError::operation::<R>)?;
            let transaction_ms = layout
                .maximum_provider_and_wait_ms(&self.evaluator)
                .saturating_add(
                    page_recognition_budget_ms(&self.evaluator, &self.detector, None)?
                        .saturating_mul(layout.required_frames().saturating_sub(1) as u64),
                );
            let required = need.of(transaction_ms);
            let now = super::budget_observation_now(runtime, pace);
            if Duration::from_millis(required.0) > deadline.saturating_duration_since(now) {
                return Err(insufficient(required, now).into());
            }
        }
        let mut frames = Vec::with_capacity(layout.required_frames().saturating_sub(1));
        for _ in 1..layout.required_frames() {
            check_deadline(super::budget_observation_now(runtime, pace))?;
            let interval = Duration::from_millis(u64::from(layout.sample_interval_ms));
            let now = super::budget_observation_now(runtime, pace);
            if interval > deadline.saturating_duration_since(now) {
                return Err(
                    insufficient((u64::from(layout.sample_interval_ms), false), now).into(),
                );
            }
            let boundary = actingcommand_contract::TaskTimingBoundary::PageRecognitionWait;
            let identity = runtime.task_boundary_identity(boundary);
            let started = runtime.monotonic_now();
            super::pace_pause(runtime, pace, interval);
            let ended = runtime.monotonic_now();
            runtime.observe_task_boundary(super::ContainedTaskBoundaryTiming {
                boundary,
                identity,
                context: timing,
                started,
                ended,
                succeeded: true,
            });
            check_deadline(super::budget_observation_now(runtime, pace))?;
            let frame = self
                .capture_frame(runtime, None, None, timing, None, Some(deadline))?
                .ok_or_else(|| ContainedTaskError::new(SELECTION_PAGE_CHANGED))?;
            // Workflow #392 DA-2a (model 392 v1.2 §5.1, C11): a sample under another display map
            // than the first frame's is a changed geometry, though their scale frames match.
            if !crate::page_anchor_matches(&self.control.game, &frame.page_label, &operation.from)
                || frame.scene.width() != first.scene.width()
                || frame.scene.height() != first.scene.height()
                || frame.display_map != first.display_map
                || match (&frame.input_context, &first.input_context) {
                    (Some(current), Some(first)) => !current.same_geometry(first),
                    (None, None) => false,
                    _ => true,
                }
            {
                return Err(ContainedTaskError::new(
                    ExecutionKernelCode::CandidateSamplePageOrGeometryChanged.code(),
                )
                .into());
            }
            frames.push(frame);
        }
        let scenes = std::iter::once(&first.scene)
            .chain(frames.iter().map(|frame| &frame.scene))
            .collect::<Vec<_>>();
        let required = need.of(provider_ms);
        let now = super::budget_observation_now(runtime, pace);
        if Duration::from_millis(required.0) > deadline.saturating_duration_since(now) {
            return Err(insufficient(required, now).into());
        }
        let mut recording_error = None;
        // Workflow #386 SR-1 (§2.1): a candidate recognition that ran past the deadline is the
        // candidate sampling's timeout, not a projection failure.
        let mut deadline_passed = false;
        // #385 P-k: the recognition pack compares its sample deadline with the wall clock, so it
        // is handed the wall instant the budget deadline falls on.
        let pack_deadline = super::wall_deadline_now(runtime, pace, deadline);
        let projection = self.evaluator.scene_context(scenes[scenes.len() - 1]).with_sample_deadline(pack_deadline).project_candidates_judged_with_samples(
            &layout.id, &scenes, &mut |target, result, started, ended| {
                let measured = super::ContainedTaskEvaluationTiming {
                    elapsed_us: super::observe_instant_span(started, ended), budget_before: timing.budget_at(started),
                    result: if result.is_ok() { actingcommand_contract::TaskTimingResult::Ok } else { actingcommand_contract::TaskTimingResult::Err },
                };
                if let Err(error) = runtime.record_candidate_evaluation(target, result, measured) {
                    recording_error = Some(error);
                    return Err(actingcommand_recognition_pack::CandidateProjectionFailure::recording_failed("runtime rejected candidate sample recording"));
                }
                check_deadline(super::budget_observation_now(runtime, pace)).map_err(|error| {
                    deadline_passed = true;
                    actingcommand_recognition_pack::CandidateProjectionFailure::recording_failed(error.code().as_str())
                })
            });
        if let Some(error) = recording_error {
            return Err(ContainedTaskRunError::Boundary(error));
        }
        if deadline_passed {
            return Err(ContainedTaskError::new(
                ExecutionKernelCode::CandidateSampleDeadlineExceeded.code(),
            )
            .into());
        }
        let (projection, origins, judged) = match projection {
            Ok(projected) => projected,
            Err(failure) => {
                // SCAN-MEASURED: a recognition the pack's own time gate refused before it started
                // is the sampling's time, by the codes of the checks above, never a feature
                // failure; what is left is read on the budget clock, as theirs is.
                return Err(match failure.sample_time_refusal() {
                    Some(SampleTimeRefusal::DeadlinePassed) => ContainedTaskError::new(
                        ExecutionKernelCode::CandidateSampleDeadlineExceeded.code(),
                    ),
                    Some(SampleTimeRefusal::BudgetShort { required_ms }) => insufficient(
                        (required_ms, false),
                        super::budget_observation_now(runtime, pace),
                    ),
                    // Workflow #522 S4e: by the one mapping, which keeps the values of a layout
                    // whose anchored box does not fit.
                    None => projection_error(failure),
                }
                .into());
            }
        };
        // Workflow #503 LIST-B: each pool's evaluations of this projection, in aggregate.
        for pool in judged.timings() {
            runtime
                .record_candidate_pool(
                    &pool.feature,
                    super::ContainedTaskEvaluationTiming {
                        elapsed_us: super::observe_instant_span(
                            pool.started,
                            pool.started + pool.elapsed,
                        ),
                        budget_before: timing.budget_at(pool.started),
                        result: actingcommand_contract::TaskTimingResult::Ok,
                    },
                )
                .map_err(ContainedTaskRunError::Boundary)?;
        }
        check_deadline(super::budget_observation_now(runtime, pace))?;
        Ok(TransactionProjection {
            projection,
            origins,
            judged,
            last: frames.pop(),
        })
    }

    /// One attempt of a select step on its step frame `observation`. A failure before the
    /// decision (projection, snapshot, context, evaluation) returns without a record: no
    /// decision exists to record, and the task fails with that code. Once a decision exists,
    /// exactly one `SelectionEvaluated` trace precedes the return, whether a candidate is
    /// confirmed or the attempt fails. Only a decision that cannot be recorded
    /// (`selection_record_too_large`, an invalid record) and a record boundary failure, which
    /// forbids further records, return without one; neither reaches an input. After a fatal
    /// failure of the runtime's confirmation capture the record goes to the runtime as
    /// `run_ending` and the capture's error is returned unchanged: a failure to write that
    /// record, including the runtime's own validation of it, stays with the runtime.
    ///
    /// Workflow #386 SR-1: `sampling` is the step's observe-only retries and its window; a
    /// confirmation that ended by a sampling timeout records that timeout with the retries made
    /// so far.
    ///
    /// Workflow #506 S2 (`contracts/linear-steps.md`, "What a round reads"): with
    /// `round_readings`, a select of the body of a loop that declares `reads`, the facts the policy
    /// reads hold each key the round read as the round's entry for it, in place of the snapshot's
    /// record ([`RoundReadings::overlay`]), for the decision and its confirmation alike; without
    /// them (every other select, the page graph's) the facts are the snapshot's as before.
    ///
    /// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): a decision
    /// that ends a single-frame select on its frame (`on_empty`, a passed-over end, a linear
    /// loop's exit) is recorded at once and confirmed on a further frame before the step ends
    /// ([`Self::end_confirmation`]): that frame's decision, with the same pinned state, is
    /// recorded too. The same end there ends the step on that frame; its record writes no row of
    /// what the step passed over, the end's row being its own frame's. A selected candidate or
    /// another end takes that frame up as the step's frame, once: a selected candidate is then
    /// confirmed as on any frame, another end on a further frame, where anything but that end or
    /// a failure is recorded (`not_attempted`) and fails `selection_decision_mismatch`
    /// ([`end_not_confirmed`]). A failure the frame decides is the step's. With too little of the
    /// step's time left the end stands on its own frame, unconfirmed: its one record. A selected
    /// candidate's path is unchanged.
    pub(super) fn select_attempt<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        observation: &PageObservation,
        (step_index, timing): (u32, ContainedTaskTimingContext),
        sampling: (&SampleRetries, Duration),
        round_readings: Option<&RoundReadings>,
    ) -> Result<SelectAttempt, ContainedTaskRunError<R::Error>> {
        let prepared = operation.prepared_select.as_deref().ok_or_else(|| {
            ContainedTaskError::with_detail(
                SELECT_INVALID,
                format!("operation={} has no admitted select step", operation.id),
            )
        })?;
        // Workflow #308 SEL-L4b: a select over a scan (S0 §2.2).
        if let Some(scan) = &prepared.scan {
            return self.scan_select_attempt(
                runtime,
                operation,
                observation,
                (step_index, timing),
                (prepared, scan),
                round_readings,
            );
        }
        let layout = self
            .evaluator
            .candidate_layout(&prepared.layout_id)
            .ok_or_else(|| ContainedTaskError::new(SELECT_INVALID))?;
        let deadline = timing.deadline();
        let sampling_budget = sampling_budget_ms(operation, &self.evaluator, &self.detector)?;
        if let Some(required_ms) = sampling_budget {
            // Workflow #386 SR-1 (§2.3): too little time left for the selection ends the run
            // before any capture, with what it needs and what is left.
            let remaining = deadline
                .saturating_duration_since(super::budget_observation_now(runtime, timing.pace()));
            if remaining.is_zero() || Duration::from_millis(required_ms) > remaining {
                return Err(sample_budget_insufficient(
                    ExecutionKernelCode::CandidateSampleBudgetInsufficient,
                    required_ms,
                    remaining,
                )
                .into());
            }
        }
        // Workflow #482 K1-S1: with what the identity mapping judged beside the projection, which
        // a step that passes over marks its candidates' names by.
        let projected = self.project_transaction_judged(
            runtime,
            operation,
            observation,
            layout,
            timing,
            deadline,
        )?;
        let (snapshot, now_unix_ms) = self.pinned_state(runtime, operation, step_index)?;
        // The rows of the record lists the document declares, which `keyed_fact` reads; every
        // other record list stays unusable, so a document without one hashes as before.
        let mut facts = SelectionFactSnapshot::from_instance_snapshot_with_lists(
            &snapshot,
            now_unix_ms,
            &prepared.policy.record_list_keys(),
        );
        // Workflow #506 S2: the round's readings in place of the store's record of their keys.
        if let Some(round_readings) = round_readings {
            round_readings.overlay(&mut facts);
        }
        let tables = step_tables(runtime, &prepared.policy)?;
        let pinned = Pinned {
            snapshot: &snapshot,
            facts: &facts,
            tables: &tables,
            now_unix_ms,
        };
        let mut decided = Decided::on(prepared, layout, &pinned, projected)?;
        // EMPTY-CONFIRM: the frame a later decision was taken on (`None`: the step's own frame),
        // the one-frame end that frame is to confirm, and whether the attempt may still take a
        // frame that decided otherwise up as its step frame.
        let mut latest: Option<PageObservation> = None;
        let mut confirming: Option<FrameEnd> = None;
        let mut redo_left = true;
        loop {
            let verdict = decided.verdict(prepared)?;
            if let Some(end) = confirming.take() {
                match &verdict {
                    // The end held on the further frame: the step ends there, confirmed. Its
                    // record writes no row of what the step passed over: the end's row is the
                    // one after the record of the frame it was decided on, written once.
                    Verdict::End(again) if *again == end => {
                        let page_label = latest.as_ref().unwrap_or(observation).page_label.clone();
                        self.record_decided(
                            runtime,
                            (operation, step_index, prepared),
                            Decided {
                                checked: None,
                                ..decided
                            },
                            TaskSelectionConfirmation::NotAttempted,
                            Ok(()),
                            (timing, deadline, false),
                        )?;
                        return Ok(SelectAttempt::Empty {
                            outcome_key: end.outcome_key,
                            page_label,
                            last_frame: latest.map(Box::new),
                        });
                    }
                    // A failure the frame decided is the step's, below.
                    Verdict::Fail(_) => {}
                    // A selected candidate or another end: the frame is taken up, once.
                    _ if redo_left => redo_left = false,
                    // Its one redo spent: the frame's decision is recorded, then the step fails.
                    _ => {
                        let failure = end_not_confirmed(&operation.id, &end, &decided.decision);
                        return self.record_decided(
                            runtime,
                            (operation, step_index, prepared),
                            decided,
                            TaskSelectionConfirmation::NotAttempted,
                            Err(failure.into()),
                            (timing, deadline, false),
                        );
                    }
                }
            }
            match verdict {
                Verdict::Select(candidate_id) => {
                    let (confirmation, selected) = self.confirm(
                        runtime,
                        operation,
                        Evaluated {
                            projection: &decided.projection,
                            origins: &decided.origins,
                            decision: &decided.decision,
                            facts: &facts,
                            tables: &tables,
                            now_unix_ms,
                        },
                        &candidate_id,
                        timing,
                        deadline,
                        sampling,
                    )?;
                    return self.record_decided(
                        runtime,
                        (operation, step_index, prepared),
                        decided,
                        confirmation,
                        selected.map(|selected| SelectAttempt::Selected(Box::new(selected))),
                        (timing, deadline, sampling_budget.is_some()),
                    );
                }
                Verdict::Fail(error) => {
                    return self.record_decided(
                        runtime,
                        (operation, step_index, prepared),
                        decided,
                        TaskSelectionConfirmation::NotAttempted,
                        Err(error.into()),
                        (timing, deadline, false),
                    );
                }
                Verdict::End(end) => {
                    // The end's record comes first. On the step's own frame the step's deadline
                    // stands for it as before; on a frame taken up the end is never failed for
                    // the confirmation's time.
                    let own_frame = latest.is_none();
                    self.record_decided(
                        runtime,
                        (operation, step_index, prepared),
                        decided,
                        TaskSelectionConfirmation::NotAttempted,
                        Ok(()),
                        (timing, deadline, own_frame && sampling_budget.is_some()),
                    )?;
                    let frame = latest.as_ref().unwrap_or(observation);
                    let confirmation = self.end_confirmation(
                        runtime,
                        operation,
                        layout,
                        frame,
                        (timing, deadline, sampling_budget.is_some()),
                    )?;
                    let Some((next, projected)) = confirmation else {
                        // Too little of the step's time left: the end stands unconfirmed.
                        let page_label = frame.page_label.clone();
                        return Ok(SelectAttempt::Empty {
                            outcome_key: end.outcome_key,
                            page_label,
                            last_frame: latest.map(Box::new),
                        });
                    };
                    decided = Decided::on(prepared, layout, &pinned, projected)?;
                    latest = Some(next);
                    confirming = Some(end);
                }
            }
        }
    }

    /// The record of one frame's decision `decided` with its `confirmation`, and after it the row
    /// of what a step that passes over passed over (`selection_passed_over`, 0 included), for
    /// every end but a run-ending one; the attempt then goes on with `result`. Only a decision
    /// that cannot be recorded (`selection_record_too_large`, an invalid record) and a record
    /// boundary failure return without one. After a fatal failure of the runtime's confirmation
    /// capture the record goes to the runtime as `run_ending` and the capture's error is returned
    /// unchanged: a failure to write that record stays with the runtime. With `deadline_checked`
    /// (a step whose selection has a sampling budget), a result that stands once the record is
    /// written past `deadline` is `candidate_sample_deadline_exceeded`.
    fn record_decided<R: ContainedTaskRuntime, T>(
        &self,
        runtime: &mut R,
        (operation, step_index, prepared): (&TaskOperation, u32, &PreparedSelect),
        decided: Decided,
        confirmation: TaskSelectionConfirmation,
        result: Result<T, ContainedTaskRunError<R::Error>>,
        (timing, deadline, deadline_checked): (ContainedTaskTimingContext, Instant, bool),
    ) -> Result<T, ContainedTaskRunError<R::Error>> {
        let Decided {
            mut record,
            checked,
            suppressed_instances,
            ..
        } = decided;
        record.confirmation = confirmation;
        let run_ending = matches!(result, Err(ContainedTaskRunError::Boundary(_)));
        if !run_ending {
            record.validate_for_append().map_err(|error| {
                ContainedTaskError::with_detail(error.code(), format!("field={}", error.field()))
            })?;
        }
        let recorded = runtime.record(ContainedTaskTrace::SelectionEvaluated {
            step_index,
            operation_label: operation.id.clone(),
            selection: Box::new(record),
            run_ending,
        });
        // Since 0.12.206: beside the decision's record, which has no place for it, how many anchor
        // matches of its frame the layout's second suppression left out; nothing for a layout that
        // declares none.
        let recorded = match (recorded, suppressed_instances) {
            (Ok(()), Some(suppressed)) => {
                runtime.record_suppressed_instances(step_index, suppressed)
            }
            (recorded, _) => recorded,
        };
        // Workflow #482 K1-S1: after the decision's record, the row of what a step that passes
        // over passed over (`selection_passed_over`, 0 included), for every end but a run-ending
        // one.
        let recorded = match (recorded, &checked) {
            (Ok(()), Some((_, cells))) if prepared.pass_over && !run_ending => {
                runtime.record_select_passed_over(passed_over_row(&operation.id, cells))
            }
            (recorded, _) => recorded,
        };
        let now = super::budget_observation_now(runtime, timing.pace());
        match recorded {
            Err(error) if !run_ending => Err(ContainedTaskRunError::Boundary(error)),
            Ok(()) if result.is_ok() && deadline_checked && now >= deadline => {
                Err(ContainedTaskError::new(
                    ExecutionKernelCode::CandidateSampleDeadlineExceeded.code(),
                )
                .into())
            }
            // A `run_ending` record's failure stays with the runtime; the capture's error is
            // returned unchanged.
            _ => result,
        }
    }

    /// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): the frame
    /// that confirms the one-frame end a single-frame select decided on `frame`, and its
    /// projection, within the step's `deadline`; `None` when what is left of the step's time
    /// holds less than the checks of that frame need ([`end_confirmation_need_ms`]), or when a
    /// check of the step's time on that frame refuses it: the end then stands unconfirmed, as
    /// before this confirmation existed. A layout without consensus waits first for its slots to
    /// be still ([`Self::end_confirmation_frame`]), [`END_CONFIRMATION_STILL_MS`] at most and never
    /// into the time the frame then takes: its page recognition and guard as well as its
    /// projection, so that a wait does not leave that frame too little time.
    fn end_confirmation<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        layout: &CandidateLayout,
        frame: &PageObservation,
        (timing, deadline, scoped): (ContainedTaskTimingContext, Instant, bool),
    ) -> Result<Option<EndFrame>, ContainedTaskRunError<R::Error>> {
        let (checked, taken) =
            end_confirmation_need_ms(operation, layout, &self.evaluator, &self.detector, scoped)?;
        let left = deadline
            .saturating_duration_since(super::budget_observation_now(runtime, timing.pace()));
        if left.is_zero() || Duration::from_millis(checked) > left {
            return Ok(None);
        }
        let still_for = Duration::from_millis(END_CONFIRMATION_STILL_MS)
            .min(left.saturating_sub(Duration::from_millis(taken)));
        match self.end_confirmation_frame(
            runtime,
            operation,
            layout,
            frame,
            (timing, deadline, scoped),
            still_for,
        ) {
            Err(ContainedTaskRunError::Task(error)) if short_of_time(&error) => Ok(None),
            confirmed => confirmed.map(Some),
        }
    }

    /// EMPTY-CONFIRM: the frame that confirms a one-frame end decided on `first`, recognized like
    /// a selected candidate's confirmation frame (no stability sampling, no post-admission OCR).
    /// A layout with consensus takes it at once, as a selected candidate's is taken. Any other
    /// first waits, up to `still_for`, for its slots to be still ([`Self::still_slots_frame`]):
    /// the frames of that wait are compared by their slots alone, and only the frame it ends on
    /// is recognized, as the observation's first capture ([`FirstCapture::holding`]). It must be
    /// the step's page (`selection_page_changed` otherwise) and the step's guard must pass on it;
    /// then the layout is projected on it, and when the projection takes further frames the last
    /// of them is the frame, its guard judged again.
    fn end_confirmation_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        layout: &CandidateLayout,
        first: &PageObservation,
        (timing, deadline, scoped): (ContainedTaskTimingContext, Instant, bool),
        still_for: Duration,
    ) -> Result<EndFrame, ContainedTaskRunError<R::Error>> {
        let observation = if layout.has_consensus() {
            FirstCapture::default()
        } else {
            let (held, started) =
                self.still_slots_frame(runtime, &StillSlots::of(layout), first, timing, still_for)?;
            FirstCapture::holding(held, started)
        };
        let captured = self.capture_frame_from(
            runtime,
            observation,
            None,
            None,
            timing,
            None,
            scoped.then_some(deadline),
            None,
            None,
        )?;
        let mut frame = match captured {
            Ok(frame)
                if crate::page_anchor_matches(
                    &self.control.game,
                    &frame.page_label,
                    &operation.from,
                ) =>
            {
                frame
            }
            other => {
                let observed =
                    other.map_or_else(|_| "<unrecognized>".to_owned(), |frame| frame.page_label);
                return Err(ContainedTaskError::with_detail(
                    SELECTION_PAGE_CHANGED,
                    format!(
                        "operation={} from={} observed_page={observed}",
                        operation.id, operation.from
                    ),
                )
                .into());
            }
        };
        operation.guard_outcome(
            &self.control,
            &frame,
            &self.evaluator,
            runtime,
            Some(timing),
        )?;
        let mut projected =
            self.project_transaction_judged(runtime, operation, &frame, layout, timing, deadline)?;
        if let Some(last) = projected.last.take() {
            frame = last;
            operation.guard_outcome(
                &self.control,
                &frame,
                &self.evaluator,
                runtime,
                Some(timing),
            )?;
        }
        Ok((frame, projected))
    }

    /// EMPTY-CONFIRM (`contracts/selection-graph.md`, "Confirming a one-frame end"): the wait of a
    /// layout without consensus for its slots to be still before the frame that confirms the
    /// one-frame end decided on `first`. It captures a frame at once and compares each of its slots
    /// with the frame before ([`StillSlots`]; `first` for the first frame). No frame of this wait
    /// is recognized as a page, and none writes a recognition record. While a slot changed by more
    /// than the frame-change default and `still_for` has not passed since the wait began, the
    /// frame's capture is recorded as every capture is (`CaptureCompleted`, within the `CapturePage`
    /// timing boundary), and the wait pauses one capture interval (a page-recognition wait) and
    /// captures another. The frame the wait ends on is returned with the instant its capture
    /// started and its capture not yet recorded: the observation that recognizes it records it.
    fn still_slots_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        slots: &StillSlots,
        first: &PageObservation,
        timing: ContainedTaskTimingContext,
        still_for: Duration,
    ) -> Result<(ObservedFrame, Instant), ContainedTaskRunError<R::Error>> {
        let pace = timing.pace();
        let mut before = slots.digests(&first.scene)?;
        let still_until = super::budget_observation_now(runtime, pace) + still_for;
        let interval = Duration::from_millis(self.control.capture_interval().milliseconds);
        loop {
            let capture = actingcommand_contract::TaskTimingBoundary::CapturePage;
            let identity = runtime.task_boundary_identity(capture);
            let started = runtime.monotonic_now();
            let (frame, digests) = match self.slot_frame(runtime, slots) {
                Ok(taken) => taken,
                Err(failure) => {
                    let ended = runtime.monotonic_now();
                    runtime.observe_task_boundary(super::ContainedTaskBoundaryTiming {
                        boundary: capture,
                        identity,
                        context: timing,
                        started,
                        ended,
                        succeeded: false,
                    });
                    return Err(failure);
                }
            };
            let moved = slots.moved(&before, &digests)?;
            let now = super::budget_observation_now(runtime, pace);
            if !moved || now >= still_until {
                return Ok((frame, started));
            }
            runtime
                .record(ContainedTaskTrace::CaptureCompleted {
                    width: frame.width,
                    height: frame.height,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
            let ended = runtime.monotonic_now();
            runtime.observe_task_boundary(super::ContainedTaskBoundaryTiming {
                boundary: capture,
                identity,
                context: timing,
                started,
                ended,
                succeeded: true,
            });
            before = digests;
            let wait = actingcommand_contract::TaskTimingBoundary::PageRecognitionWait;
            let identity = runtime.task_boundary_identity(wait);
            let started = runtime.monotonic_now();
            super::pace_pause(
                runtime,
                pace,
                interval.min(still_until.saturating_duration_since(now)),
            );
            let ended = runtime.monotonic_now();
            runtime.observe_task_boundary(super::ContainedTaskBoundaryTiming {
                boundary: wait,
                identity,
                context: timing,
                started,
                ended,
                succeeded: true,
            });
        }
    }

    /// EMPTY-CONFIRM: one frame of the wait for still slots ([`Self::still_slots_frame`]):
    /// captured, noted as the run's latest capture (Workflow #450 FL-1b), passed through the
    /// frame gate, and the frame-change digest of each of its slots; nothing else is read of it.
    fn slot_frame<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        slots: &StillSlots,
    ) -> Result<(ObservedFrame, Vec<super::ColorDigest>), ContainedTaskRunError<R::Error>> {
        let frame = runtime
            .capture()
            .map_err(ContainedTaskRunError::operation::<R>)?;
        self.note_capture(frame.captured_at);
        let scene = self
            .control
            .resolution
            .validate_frame_with(
                &frame,
                runtime.display_layout(),
                runtime.read_back_safe_insets(),
            )?
            .scene()?;
        let digests = slots.digests(&scene)?;
        Ok((frame, digests))
    }

    /// The confirmation of `candidate_id` on a fresh frame, captured and recognized like any
    /// frame but feeding neither stability sampling nor post-admission OCR: it is the step's
    /// page, the step's guard passes on it, and its candidate set hashes like the evaluated
    /// `projection`. A failure of the runtime's capture that it classifies nonfatal or fatal
    /// is the confirmation `capture_failed`, returned unchanged after the record; any other
    /// boundary failure returns as the outer error.
    ///
    /// Workflow #411 B4: a step that declares `confirm: decision` decides the frame's projection
    /// again with the evaluated `decision`'s facts and instant, and compares the two decision
    /// hashes instead ([`decision_hash`]); a failure of that decision is `capture_failed` with
    /// its code, as a projection failure of the frame is.
    ///
    /// Workflow #404 FS-3: a step that declares `confirm: track` decides the frame's projection
    /// again in the same way and confirms the candidate that decision selects when its anchor
    /// match origin lies within the step's `track_px` of `candidate_id`'s in `projection`
    /// (`origins` holds each evaluated candidate's): the tap goes into that candidate's click box
    /// on the frame (`tracked`). Otherwise the step fails `selection_decision_mismatch` with
    /// `confirm` `track` and the distance `shift_px`, or `selection_kind` when the frame's
    /// decision selected nobody (`track_lost`).
    #[allow(clippy::too_many_arguments)]
    fn confirm<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        Evaluated {
            projection,
            origins,
            decision,
            facts,
            tables,
            now_unix_ms,
        }: Evaluated<'_>,
        candidate_id: &str,
        timing: ContainedTaskTimingContext,
        deadline: Instant,
        sampling: (&SampleRetries, Duration),
    ) -> Result<Confirmation<R::Error>, ContainedTaskRunError<R::Error>> {
        // Workflow #386 SR-1: a failure's outcome as the record names it, a sampling timeout with
        // the retries made so far.
        let (retries, window) = sampling;
        let outcome_of = |error: &ContainedTaskError| retries.outcome(error, window);
        let prepared = operation
            .prepared_select
            .as_deref()
            .ok_or_else(|| ContainedTaskError::new(SELECT_INVALID))?;
        let scoped = sampling_budget_ms(operation, &self.evaluator, &self.detector)?.is_some();
        let frame = match self.capture_frame(
            runtime,
            None,
            None,
            timing,
            None,
            scoped.then_some(deadline),
        ) {
            Ok(frame) => frame,
            Err(ContainedTaskRunError::Task(error)) => {
                return Ok((
                    TaskSelectionConfirmation::CaptureFailed {
                        outcome: outcome_of(&error),
                    },
                    Err(error.into()),
                ));
            }
            Err(ContainedTaskRunError::NonfatalOperation(error)) => {
                return Ok((
                    TaskSelectionConfirmation::CaptureFailed {
                        outcome: Outcome::new(SELECTION_CONFIRMATION_CAPTURE_FAILED),
                    },
                    Err(ContainedTaskRunError::NonfatalOperation(error)),
                ));
            }
            // A fatal capture failure ends the run; the decision is still recorded.
            Err(ContainedTaskRunError::Boundary(error))
                if R::classify_error(&error) == ContainedTaskRuntimeErrorClass::Fatal =>
            {
                return Ok((
                    TaskSelectionConfirmation::CaptureFailed {
                        outcome: Outcome::new(SELECTION_CONFIRMATION_CAPTURE_FAILED),
                    },
                    Err(ContainedTaskRunError::Boundary(error)),
                ));
            }
            Err(error) => return Err(error),
        };
        let mut frame = match frame {
            Some(frame)
                if crate::page_anchor_matches(
                    &self.control.game,
                    &frame.page_label,
                    &operation.from,
                ) =>
            {
                frame
            }
            other => {
                let observed =
                    other.map_or_else(|| "<unrecognized>".to_owned(), |frame| frame.page_label);
                return Ok((
                    TaskSelectionConfirmation::PageChanged,
                    Err(ContainedTaskError::with_detail(
                        SELECTION_PAGE_CHANGED,
                        format!(
                            "operation={} from={} observed_page={observed}",
                            operation.id, operation.from
                        ),
                    )
                    .into()),
                ));
            }
        };
        let mut guard = match operation.guard_outcome(
            &self.control,
            &frame,
            &self.evaluator,
            runtime,
            Some(timing),
        ) {
            Ok((guard, _)) => guard,
            Err(ContainedTaskRunError::Task(error)) => {
                return Ok((
                    TaskSelectionConfirmation::GuardFailed {
                        outcome: outcome_of(&error),
                    },
                    Err(error.into()),
                ));
            }
            Err(error) => return Err(error),
        };
        let layout = self
            .evaluator
            .candidate_layout(&prepared.layout_id)
            .ok_or_else(|| ContainedTaskError::new(SELECT_INVALID))?;
        let (confirmed, confirmed_origins) = match self
            .project_transaction_placed(runtime, operation, &frame, layout, timing, deadline)
        {
            Ok((confirmed, confirmed_origins, last)) => {
                if let Some(last) = last {
                    frame = last;
                    guard = match operation.guard_outcome(
                        &self.control,
                        &frame,
                        &self.evaluator,
                        runtime,
                        Some(timing),
                    ) {
                        Ok((guard, _)) => guard,
                        Err(ContainedTaskRunError::Task(error)) => {
                            return Ok((
                                TaskSelectionConfirmation::GuardFailed {
                                    outcome: outcome_of(&error),
                                },
                                Err(error.into()),
                            ));
                        }
                        Err(error) => return Err(error),
                    };
                }
                (confirmed, confirmed_origins)
            }
            Err(ContainedTaskRunError::Task(error)) => {
                return Ok((
                    TaskSelectionConfirmation::CaptureFailed {
                        outcome: outcome_of(&error),
                    },
                    Err(error.into()),
                ));
            }
            Err(ContainedTaskRunError::NonfatalOperation(error)) => {
                return Ok((
                    TaskSelectionConfirmation::CaptureFailed {
                        outcome: Outcome::new(SELECTION_CONFIRMATION_CAPTURE_FAILED),
                    },
                    Err(ContainedTaskRunError::NonfatalOperation(error)),
                ));
            }
            Err(ContainedTaskRunError::Boundary(error))
                if R::classify_error(&error) == ContainedTaskRuntimeErrorClass::Fatal =>
            {
                return Ok((
                    TaskSelectionConfirmation::CaptureFailed {
                        outcome: Outcome::new(SELECTION_CONFIRMATION_CAPTURE_FAILED),
                    },
                    Err(ContainedTaskRunError::Boundary(error)),
                ));
            }
            Err(error) => return Err(error),
        };
        let candidate_set_sha256 = confirmed.candidate_set_sha256().to_owned();
        let evidence =
            (!confirmed.recognition_evidence().is_empty()).then(|| Box::new(confirmed.clone()));
        // The confirmation, and the candidate of the confirmation frame the tap goes to.
        let (confirmation, tapped) = match prepared.confirm {
            SelectConfirm::CandidateSet => {
                if candidate_set_sha256 != projection.candidate_set_sha256() {
                    return Ok((
                        TaskSelectionConfirmation::Mismatched {
                            candidate_set_sha256: candidate_set_sha256.clone(),
                            projection: evidence,
                        },
                        Err(ContainedTaskError::with_detail(
                            SELECTION_PROJECTION_MISMATCH,
                            format!(
                                "operation={} evaluated={} confirmation={candidate_set_sha256}",
                                operation.id,
                                projection.candidate_set_sha256()
                            ),
                        )
                        .into()),
                    ));
                }
                (
                    TaskSelectionConfirmation::Matched {
                        candidate_set_sha256,
                        projection: evidence,
                    },
                    candidate_id.to_owned(),
                )
            }
            // Workflow #411 B4 (b-plan §2.4): F2 decided again with the decision's facts and
            // instant; only the decisions compare, never the feature values.
            SelectConfirm::Decision => {
                let hashes = decision_hash(projection, decision).and_then(|evaluated| {
                    let again = decide(
                        &prepared.policy,
                        tables,
                        layout,
                        &confirmed,
                        facts,
                        now_unix_ms,
                    )?;
                    Ok((evaluated, decision_hash(&confirmed, &again)?))
                });
                let (evaluated, decision_sha256) = match hashes {
                    Ok(hashes) => hashes,
                    Err(error) => {
                        return Ok((
                            TaskSelectionConfirmation::CaptureFailed {
                                outcome: outcome_of(&error),
                            },
                            Err(error.into()),
                        ));
                    }
                };
                if decision_sha256 != evaluated {
                    return Ok((
                        TaskSelectionConfirmation::DecisionMismatched {
                            candidate_set_sha256,
                            decision_sha256: decision_sha256.clone(),
                            projection: evidence,
                        },
                        Err(ContainedTaskError::with_detail(
                            SELECTION_DECISION_MISMATCH,
                            format!(
                                "operation={} evaluated={evaluated} confirmation={decision_sha256}",
                                operation.id
                            ),
                        )
                        .into()),
                    ));
                }
                (
                    TaskSelectionConfirmation::DecisionMatched {
                        candidate_set_sha256,
                        decision_sha256,
                        projection: evidence,
                    },
                    candidate_id.to_owned(),
                )
            }
            // Workflow #404 FS-3: F2 decided again as for `Decision`; its choice stands for the
            // evaluated one when its anchor match origin lies within `track_px`, and the tap
            // follows it into its click box on F2.
            SelectConfirm::Track => {
                let track_px = prepared
                    .track_px
                    .ok_or_else(|| ContainedTaskError::new(SELECT_INVALID))?;
                let tracked = decide(
                    &prepared.policy,
                    tables,
                    layout,
                    &confirmed,
                    facts,
                    now_unix_ms,
                )
                .and_then(|again| {
                    let decision_sha256 = decision_hash(&confirmed, &again)?;
                    let shift = match chosen(&again)? {
                        Some(tracked_id) => Some((
                            tracked_id.to_owned(),
                            anchor_shift(
                                (projection, origins),
                                candidate_id,
                                (&confirmed, &confirmed_origins),
                                tracked_id,
                            )?,
                        )),
                        None => None,
                    };
                    Ok((SelectionKind::of(&again.outcome), decision_sha256, shift))
                });
                let (kind, decision_sha256, shift) = match tracked {
                    Ok(tracked) => tracked,
                    Err(error) => {
                        return Ok((
                            TaskSelectionConfirmation::CaptureFailed {
                                outcome: outcome_of(&error),
                            },
                            Err(error.into()),
                        ));
                    }
                };
                match shift {
                    Some((tracked_id, shift_px)) if shift_px <= track_px => (
                        TaskSelectionConfirmation::Tracked {
                            candidate_set_sha256,
                            decision_sha256,
                            shift_px,
                            projection: evidence,
                        },
                        tracked_id,
                    ),
                    shift => {
                        let shift_px = shift.map(|(_, shift_px)| shift_px);
                        let error =
                            track_lost(&operation.id, kind, shift_px, track_px, &decision_sha256);
                        return Ok((
                            TaskSelectionConfirmation::TrackLost {
                                candidate_set_sha256,
                                decision_sha256,
                                shift_px,
                                projection: evidence,
                            },
                            Err(error.into()),
                        ));
                    }
                }
            }
        };
        // Equal hashes, of the candidate sets or of the decisions, cover every actionable
        // candidate's ID and click rectangle, so the confirmation frame's rectangle is the
        // evaluated one; a tracked choice is the confirmation frame's own candidate.
        let selected: Result<SelectedCandidate, ContainedTaskRunError<R::Error>> = confirmed
            .candidate(&tapped)
            .map(|candidate| SelectedCandidate {
                guard,
                click: ClickRect {
                    x: candidate.click.x,
                    y: candidate.click.y,
                    width: candidate.click.width,
                    height: candidate.click.height,
                },
                frame,
                draw: None,
                found: SelectedCandidate::found_by(layout.kind),
                // Workflow #522 S4e fix round 1: tapped where the layout's anchor reads it.
                anchor: layout.display_anchor,
                identity: prepared.identity_feature().and_then(|name| {
                    match candidate.features.get(name) {
                        Some(CandidateFeature::Identity { value, .. }) => Some(value.clone()),
                        _ => None,
                    }
                }),
            })
            .ok_or_else(|| {
                ContainedTaskError::with_detail(
                    SELECTION_EVALUATION_FAILED,
                    format!("selected candidate {tapped} is not in the projection"),
                )
                .into()
            });
        Ok((confirmation, selected))
    }
}

/// Workflow #404 FS-3: the failure of a step that confirms by tracking, before any input:
/// `selection_decision_mismatch` with `confirm` `track` and the distance `shift_px` of the
/// confirmation frame's choice, or `selection_kind`, the kind of its decision, when it chose
/// nobody.
fn track_lost(
    operation_id: &str,
    kind: SelectionKind,
    shift_px: Option<u32>,
    track_px: u32,
    decision_sha256: &str,
) -> ContainedTaskError {
    let outcome = Outcome::new(SELECTION_DECISION_MISMATCH).confirm(ConfirmValue::Track);
    let (outcome, detail) = match shift_px {
        Some(shift_px) => (
            outcome.shift_px(shift_px),
            format!(
                "operation={operation_id} confirm=track shift_px={shift_px} track_px={track_px} confirmation={decision_sha256}"
            ),
        ),
        None => (
            outcome.selection_kind(kind),
            format!(
                "operation={operation_id} confirm=track selection_kind={kind} confirmation={decision_sha256}"
            ),
        ),
    };
    ContainedTaskError::with_detail(SELECTION_DECISION_MISMATCH, detail).with_values(outcome)
}

impl PreparedContainedTask {
    /// The instance fact snapshot and the instant one select step evaluates with: a valid
    /// snapshot of the package's own game and server, else `selection_state_unavailable` or
    /// `selection_fact_context_mismatch`.
    fn pinned_state<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        step_index: u32,
    ) -> Result<(InstanceFactSnapshot, u64), ContainedTaskRunError<R::Error>> {
        let state = runtime
            .selection_state(SelectionStateRequest {
                step_index,
                operation_label: operation.id.clone(),
                game: self.control.game.clone(),
                server: self.control.server.clone(),
            })
            .map_err(ContainedTaskRunError::operation::<R>)?;
        let SelectionState::Snapshot {
            snapshot,
            now_unix_ms,
        } = state
        else {
            return Err(ContainedTaskError::with_detail(
                SELECTION_STATE_UNAVAILABLE,
                format!("operation={}", operation.id),
            )
            .into());
        };
        if now_unix_ms == 0 || snapshot.validate().is_err() {
            return Err(ContainedTaskError::with_detail(
                SELECTION_STATE_UNAVAILABLE,
                format!(
                    "operation={} the runtime's fact snapshot or instant is invalid",
                    operation.id
                ),
            )
            .into());
        }
        if snapshot.context.game_id != self.control.game
            || snapshot.context.server_id != self.control.server
        {
            return Err(ContainedTaskError::with_detail(
                SELECTION_FACT_CONTEXT_MISMATCH,
                format!(
                    "operation={} snapshot game={} server={}, package game={} server={}",
                    operation.id,
                    snapshot.context.game_id,
                    snapshot.context.server_id,
                    self.control.game,
                    self.control.server
                ),
            )
            .into());
        }
        Ok((snapshot, now_unix_ms))
    }

    /// Workflow #308 SEL-L4b: one attempt of a select step that declares `scan` (S0 §2.2), from
    /// the step's dispatched frame `first`. `Pin` takes one fact snapshot and one instant for the
    /// whole attempt; the session then scans, decides, returns and confirms (`ScanSession::select`)
    /// within the scan's deadline, `timing`'s. A failure before the decision exists returns
    /// without a record (S0 §3.4 P1); once it exists, exactly one record precedes the return,
    /// with the v2 projection and `unknown_check`. A failure of the runtime itself after the
    /// decision is recorded only when the runtime classifies it fatal (`run_ending`, as a
    /// single-frame confirmation records it); any other returns without a record. A confirmed
    /// member is tapped in its click rectangle, bound to F2. Workflow #506 S2: with
    /// `round_readings`, the pinned facts hold the round's entries for the keys it read, for the
    /// whole attempt, as a single-frame select's do ([`Self::select_attempt`]).
    fn scan_select_attempt<R: ContainedTaskRuntime>(
        &self,
        runtime: &mut R,
        operation: &TaskOperation,
        first: &PageObservation,
        (step_index, timing): (u32, ContainedTaskTimingContext),
        (prepared, scan): (&PreparedSelect, &ScanDeclaration),
        round_readings: Option<&RoundReadings>,
    ) -> Result<SelectAttempt, ContainedTaskRunError<R::Error>> {
        let layout = self
            .evaluator
            .candidate_layout(&prepared.layout_id)
            .ok_or_else(|| ContainedTaskError::new(SELECT_INVALID))?;
        let (snapshot, now_unix_ms) = self.pinned_state(runtime, operation, step_index)?;
        // Workflow #500 SEEK: and the rows of the variable a scan that seeks its page reads.
        let seek_key = scan.seek_fact_key();
        let mut record_lists = prepared.policy.record_list_keys();
        record_lists.extend(seek_key.as_deref());
        let mut facts = SelectionFactSnapshot::from_instance_snapshot_with_lists(
            &snapshot,
            now_unix_ms,
            &record_lists,
        );
        if let Some(round_readings) = round_readings {
            round_readings.overlay(&mut facts);
        }
        let tables = step_tables(runtime, &prepared.policy)?;
        let deadline = timing.deadline();
        // #385 P-k: the scan's remaining time is budget time.
        let remaining = deadline
            .saturating_duration_since(super::budget_observation_now(runtime, timing.pace()));
        let mut session = ScanSession::with_tables(
            scan,
            layout,
            &prepared.policy,
            &tables,
            &facts,
            now_unix_ms,
            (first.scene.width(), first.scene.height()),
            remaining,
        )?;
        // Workflow #392 DA-2b-S: on a translated frame its tracking area and readable band lie
        // where the dispatched frame's map places them, for the whole scan.
        session.place_on(&first.display_map)?;
        session.pin_seek(&self.control.package_id)?;
        // Workflow #482 K1-S1: a step that passes over marks each viewport's names and judges
        // its positions by those marks.
        if prepared.pass_over {
            session.passing_over();
        }
        // Workflow #482 K1-S2: and one that declares `passed_over_key` ends there when every unknown
        // position is one it passed over.
        if prepared.passed_over_key.is_some() {
            session.ending_passed_over();
        }
        let draw = step_point_draw(runtime, step_index, &operation.id)?;
        let mut source = RuntimeScanSource::new(
            self,
            runtime,
            operation,
            scan,
            layout,
            first,
            (step_index, timing, deadline, draw),
            false,
        )
        .marking_names(prepared.pass_over);
        // Workflow #506 S1: a step that opens a round of a linear loop ends empty as one that
        // declares `on_empty` does.
        let selection = session.select(
            &mut source,
            prepared.on_empty_key.is_some() || prepared.exits_loop,
        );
        let (latest, guard) = source.into_parts();
        let ScanSelection {
            decision,
            coverage,
            unknown_check,
            confirmation,
            end,
            passed_over,
            passed_over_end,
        } = selection?;
        let end = match end {
            ScanSelectEnd::Failed(ContainedTaskRunError::Boundary(error))
                if R::classify_error(&error) != ContainedTaskRuntimeErrorClass::Fatal =>
            {
                return Err(ContainedTaskRunError::Boundary(error));
            }
            end => end,
        };
        let record = scan_selection_record(
            &prepared.path,
            (snapshot.ledger_position, now_unix_ms),
            &decision,
            session.projection(coverage)?,
            unknown_check,
            confirmation,
        )?;
        let result: Result<SelectAttempt, ContainedTaskRunError<R::Error>> = match end {
            ScanSelectEnd::Confirmed { identity, rect } => match (latest, guard) {
                (Some(frame), Some(guard)) => scan_click(layout, rect)
                    .map(|click| {
                        SelectAttempt::Selected(Box::new(SelectedCandidate {
                            guard,
                            click,
                            frame,
                            identity: Some(identity),
                            draw: Some(draw),
                            // Workflow #392 DA-2b-S: the click is placed from the anchor F2 found,
                            // on its scale frame, as a projection's of the same layout, so on a
                            // translated frame it goes back to its base box before it is drawn.
                            found: SelectedCandidate::found_by(layout.kind),
                            // Workflow #522 S4e fix round 1: in the layout's anchor's zones.
                            anchor: layout.display_anchor,
                        }))
                    })
                    .map_err(ContainedTaskRunError::Task),
                _ => Err(ContainedTaskError::with_detail(
                    SELECTION_EVALUATION_FAILED,
                    "scan confirmation frame missing",
                )
                .into()),
            },
            // Workflow #482 K1-S2: an uncertain end takes the step's `passed_over_key`.
            ScanSelectEnd::Empty => Ok(SelectAttempt::Empty {
                outcome_key: if passed_over_end {
                    prepared.passed_over_key.clone()
                } else {
                    prepared.on_empty_key.clone()
                }
                .unwrap_or_default(),
                page_label: latest.as_ref().map_or_else(
                    || first.page_label.clone(),
                    |frame| frame.page_label.clone(),
                ),
                // Workflow #506 S1: the scan's last viewport, which a loop's next operation
                // decides on.
                last_frame: latest.map(Box::new),
            }),
            ScanSelectEnd::Failed(error) => Err(error),
        };
        let run_ending = matches!(result, Err(ContainedTaskRunError::Boundary(_)));
        if !run_ending {
            record.validate_for_append().map_err(|error| {
                ContainedTaskError::with_detail(error.code(), format!("field={}", error.field()))
            })?;
        }
        let recorded = runtime.record(ContainedTaskTrace::SelectionEvaluated {
            step_index,
            operation_label: operation.id.clone(),
            selection: Box::new(record),
            run_ending,
        });
        // Workflow #482 K1-S1: after the decision's record, the row of what a scan that passes
        // over passed over, as a single-frame select writes it.
        let recorded = match (recorded, passed_over) {
            (Ok(()), Some(cells)) if !run_ending => {
                runtime.record_select_passed_over(passed_over_row(&operation.id, &cells))
            }
            (recorded, _) => recorded,
        };
        match recorded {
            Err(error) if !run_ending => Err(ContainedTaskRunError::Boundary(error)),
            _ => result,
        }
    }
}

/// The record of a select over a scan (Workflow #308 SEL-L4b, S0 §1.9, §3.4): the policy at
/// `path`, the pinned ledger position and instant, the decision verbatim, the v2 `projection`,
/// `unknown_check` and `confirmation`. An abort keeps no verdict, because it has no complete
/// breakdown (path rule 6).
pub(super) fn scan_selection_record(
    path: &str,
    (input_ledger_position, now_unix_ms): (u64, u64),
    decision: &SelectionDecision,
    projection: actingcommand_contract::ScanCandidateProjection,
    unknown_check: TaskSelectionUnknownCheck,
    confirmation: TaskSelectionConfirmation,
) -> Result<TaskSelectionRecord, ContainedTaskError> {
    let aborted = matches!(decision.outcome, SelectionOutcome::Unknown { .. });
    Ok(TaskSelectionRecord {
        layout_id: projection.layout_id().to_owned(),
        page_id: projection.page_id().to_owned(),
        projection: projection.into(),
        policy: TaskSelectionPolicy {
            path: path.to_owned(),
            policy_sha256: decision.policy_sha256.clone(),
            policy_id: decision.policy_id.clone(),
        },
        fact_snapshot_id: decision.fact_snapshot_id.clone(),
        input_ledger_position,
        input_fact_revisions: None,
        now_unix_ms,
        input_sha256: decision.input_sha256.clone(),
        selection_result: record_outcome(&decision.outcome)?,
        outcome_key: decision.outcome_key.clone(),
        selected: decision.selected.clone(),
        verdicts: if aborted {
            Vec::new()
        } else {
            record_verdicts(&decision.candidates)?
        },
        reasons: record_reasons(&decision.reasons),
        confirmation,
        unknown_check: Some(unknown_check),
        multi_select: None,
    })
}

/// The click rectangle of a scan's confirmed instance (Workflow #308 SEL-L4b): the layout's
/// `click`, placed by the instance rectangle `rect` on F2 (both relative to the anchor match).
fn scan_click(
    layout: &CandidateLayout,
    rect: CandidateRect,
) -> Result<ClickRect, ContainedTaskError> {
    let placed = layout
        .instance_rect
        .zip(layout.click)
        .and_then(|(instance, click)| {
            Some(ClickRect {
                x: rect.x.checked_sub(instance.x)?.checked_add(click.x)?,
                y: rect.y.checked_sub(instance.y)?.checked_add(click.y)?,
                width: click.width,
                height: click.height,
            })
        });
    placed.ok_or_else(|| {
        ContainedTaskError::with_detail(
            SELECT_INVALID,
            format!("layout={} scan click=unplaced", layout.id),
        )
    })
}

/// Rules 2 and 3 of S0 §3.2 for a single-frame select that declares `on_empty` (Workflow #308
/// SEL-L4b, §1.4, §3.4): its unknown instances are the actionable candidates the kernel kept
/// from the evaluator (an unresolved consensus feature, an identity feature that read no
/// identity) and those the evaluator dropped as unknown, each bounded at its Known identity, or
/// over the whole domain without one, with the pinned `facts` at their instant. Workflow #357
/// DB-2 (M-357a v1.1 §4.3): a static table drop is no unknown instance.
///
/// Workflow #482 K1-S1: a candidate of `passed_over` stays an unknown instance; when the decision
/// selected, its bound leaves the chosen candidate's identity out of the domain. Beside the check,
/// each passed-over candidate as the row `selection_passed_over` names it: its slot (its
/// `instance_index`) and, when it is one the decision did not stand by, why.
fn single_frame_unknown_check(
    prepared: &PreparedSelect,
    layout: &CandidateLayout,
    projection: &CandidateProjection,
    decision: &SelectionDecision,
    passed_over: &BTreeSet<String>,
    (facts, tables, now_unix_ms): (&SelectionFactSnapshot, &SelectionTables, u64),
) -> Result<(TaskSelectionUnknownCheck, Vec<PassedOverCell>), ContainedTaskError> {
    let evaluated = decision
        .candidates
        .iter()
        .filter(|verdict| {
            !matches!(verdict.status, CandidateStatus::UnknownDropped) || verdict.static_table_drop
        })
        .map(|verdict| verdict.candidate_id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let unknown = projection
        .candidates()
        .iter()
        .filter(|candidate| candidate.actionable && !evaluated.contains(candidate.id.as_str()))
        .collect::<Vec<_>>();
    let identity_of = |candidate: &actingcommand_contract::ProjectedCandidate| {
        prepared
            .identity_feature()
            .and_then(|name| match candidate.features.get(name) {
                Some(CandidateFeature::Identity { value, .. }) => Some(value.clone()),
                _ => None,
            })
    };
    // Workflow #482 K1-S1: the identity of the candidate the decision chose, if it chose one, for
    // a step that passed over a candidate.
    let chosen_identity = if passed_over.is_empty() {
        None
    } else {
        chosen(decision)?
            .and_then(|candidate_id| projection.candidate(candidate_id))
            .and_then(identity_of)
    };
    // Each unknown instance's own bound, in projection order.
    let mut bounds = Vec::with_capacity(unknown.len());
    if !unknown.is_empty() {
        let (field_domains, domain) =
            bound_inputs(layout, &prepared.policy, prepared.identity_feature()).map_err(
                |detail| {
                    ContainedTaskError::with_detail(SELECT_INVALID, format!("upper_bound {detail}"))
                },
            )?;
        for &candidate in &unknown {
            let mut identities =
                identity_of(candidate).map_or_else(|| domain.clone(), |identity| vec![identity]);
            if passed_over.contains(&candidate.id)
                && let Some(chosen) = &chosen_identity
            {
                identities.retain(|identity| identity != chosen);
            }
            let bound = upper_bound_with_tables(
                &prepared.policy,
                tables,
                facts,
                now_unix_ms,
                &identities,
                &field_domains,
            )
            .map_err(|error| {
                ContainedTaskError::with_detail(SELECTION_EVALUATION_FAILED, error.to_string())
            })?;
            bounds.push(Bound::from(bound));
        }
    }
    let upper = (!unknown.is_empty()).then(|| bounds.iter().copied().fold(Bound::None, Bound::max));
    let unknown_instances = u32::try_from(unknown.len()).unwrap_or(u32::MAX);
    let blocking = decision_blocking(decision, upper, unknown_instances)?;
    let cells = unknown
        .iter()
        .zip(&bounds)
        .filter(|(candidate, _)| passed_over.contains(&candidate.id))
        .map(|(candidate, bound)| {
            Ok(PassedOverCell {
                place: CellPlace::Slot(candidate.instance_index),
                blocking: cell_blocking(decision, blocking, *bound)?,
            })
        })
        .collect::<Result<Vec<_>, ContainedTaskError>>()?;
    Ok((
        TaskSelectionUnknownCheck {
            unknown_instances,
            blocking,
            upper_bound: record_bound(upper),
        },
        cells,
    ))
}

/// Workflow #482 K1-S1 (`contracts/selection-graph.md`, "Passing over a name out of the
/// dictionary"): the actionable candidates of `projection` whose identity feature `identity_feature`
/// the identity mapping marked none of the step's keys, by the one judgement a list reading passes
/// over by ([`CandidateLayout::name_mark`]): a name read, at or above its confidence floor, further
/// than `max_distance + minimum_margin` from every alias. None without an identity feature.
fn passed_over_candidates(
    layout: &CandidateLayout,
    projection: &CandidateProjection,
    judged: &CandidatePoolJudgements,
    identity_feature: Option<&str>,
) -> BTreeSet<String> {
    let Some(feature) = identity_feature else {
        return BTreeSet::new();
    };
    projection
        .candidates()
        .iter()
        .filter(|candidate| {
            candidate.actionable
                && layout.name_mark(projection, judged, &candidate.id, feature)
                    == CandidateNameMark::NoneOfTheKeys
        })
        .map(|candidate| candidate.id.clone())
        .collect()
}

/// One select step evaluated offline on a saved frame (Workflow #308; the `actinglab select`
/// tool of a later slice uses it). The frame must be recognized as the step's `from` page
/// (`select_page_mismatch` otherwise). The step's layout is projected on it and the step's
/// sealed policy, or `policy_override` checked against the same layout, is evaluated with
/// `snapshot` at `now_unix_ms`. A dry run's confirmation frame is the same frame, so it matches.
///
/// #411 Lab RP (contracts/remedies.md section 4): the step reads `run_parameters` as a run does,
/// overlaid on `snapshot` (the package's declared defaults, or given values replacing them,
/// [`PreparedContainedTask::given_run_parameters`]); the policy evaluates the rows of the record
/// lists it declares, as the select step's own evaluation does.
pub fn dry_run_select(
    task: &PreparedContainedTask,
    operation_id: &str,
    frame: &Frame,
    (snapshot, now_unix_ms): (&InstanceFactSnapshot, u64),
    run_parameters: &RunParameters,
    policy_override: Option<&SelectionPolicy>,
) -> Result<SelectionDryRun, ContainedTaskError> {
    let mut snapshot = snapshot.clone();
    run_parameters.overlay(&mut snapshot, now_unix_ms);
    let sealed = task
        .program
        .operations
        .iter()
        .find(|operation| operation.id == operation_id)
        .and_then(|operation| operation.prepared_select.as_deref())
        .map(|prepared| &prepared.policy);
    let record_lists = policy_override
        .or(sealed)
        .map(SelectionPolicy::record_list_keys)
        .unwrap_or_default();
    let facts = SelectionFactSnapshot::from_instance_snapshot_with_lists(
        &snapshot,
        now_unix_ms,
        &record_lists,
    );
    dry_run_select_with_facts(
        task,
        operation_id,
        frame,
        (&facts, now_unix_ms),
        policy_override,
    )
}

/// [`dry_run_select`] over `facts` as they are given, with no run parameters (the step's
/// evaluation before #411 Lab RP).
pub(super) fn dry_run_select_with_facts(
    task: &PreparedContainedTask,
    operation_id: &str,
    frame: &Frame,
    (facts, now_unix_ms): (&SelectionFactSnapshot, u64),
    policy_override: Option<&SelectionPolicy>,
) -> Result<SelectionDryRun, ContainedTaskError> {
    let operation = task
        .program
        .operations
        .iter()
        .find(|operation| operation.id == operation_id)
        .ok_or_else(|| {
            ContainedTaskError::with_detail(
                ExecutionKernelCode::ContainedTaskOperationMissing.code(),
                operation_id,
            )
        })?;
    let prepared = operation.prepared_select.as_deref().ok_or_else(|| {
        ContainedTaskError::with_detail(
            SELECT_INVALID,
            format!("operation={operation_id} is not a select step"),
        )
    })?;
    // Workflow #392 DA-2a: the Lab's dry run passes the frame gate without a declaration.
    let scene = task
        .control
        .resolution
        .validate_frame(frame, None)?
        .scene()?;
    let evaluations = task
        .detector
        .evaluate_all(&task.evaluator, &scene)
        .map_err(|error| {
            ContainedTaskError::with_detail(
                SharedCode::ContainedTaskRecognitionFailed.code(),
                error.to_string(),
            )
            .with_ppocr_diagnostics(error.ppocr_diagnostics())
        })?;
    let matched = evaluations
        .iter()
        .filter(|evaluation| evaluation.matched)
        .map(|evaluation| evaluation.page_id.as_str())
        .collect::<Vec<_>>();
    if !matches!(
        matched.as_slice(),
        [page] if crate::page_anchor_matches(&task.control.game, page, &operation.from)
    ) {
        return Err(ContainedTaskError::with_detail(
            SELECT_PAGE_MISMATCH,
            format!(
                "operation={operation_id} from={} matched_pages={}",
                operation.from,
                matched.join(",")
            ),
        ));
    }
    let policy = match policy_override {
        Some(policy) => {
            check_policy_override(task, prepared, policy)?;
            policy
        }
        None => &prepared.policy,
    };
    // Workflow #463 SEL-GRID G2: the same projection, with what each name's read saw.
    let (candidate_projection, name_reads, suppressed_instances) = task
        .evaluator
        .scene_context(&scene)
        .project_candidates_read(&prepared.layout_id)
        .map_err(projection_error)?;
    let layout = task
        .evaluator
        .candidate_layout(&prepared.layout_id)
        .ok_or_else(|| ContainedTaskError::new(SELECT_INVALID))?;
    // A saved frame's dry run has no run preparation: a document that declares a table is the
    // evaluator's `dangling_reference`, and `actinglab replay` answers for a whole run instead.
    let decision = decide(
        policy,
        SelectionTables::none(),
        layout,
        &candidate_projection,
        facts,
        now_unix_ms,
    )?;
    Ok(SelectionDryRun {
        candidate_projection,
        decision,
        policy_override: policy_override.is_some(),
        name_reads,
        suppressed_instances,
    })
}

/// A dry run's draft document in place of the select step's sealed one, checked as admission
/// checks the sealed one: the selection-policy crate's own validation, and it applies to the
/// step's layout, which it returns. Workflow #463 K-R3a: `dry_run_scan_decide` checks its draft
/// with it too.
pub(super) fn check_policy_override<'t>(
    task: &'t PreparedContainedTask,
    prepared: &PreparedSelect,
    policy: &SelectionPolicy,
) -> Result<&'t CandidateLayout, ContainedTaskError> {
    let layout = task
        .evaluator
        .candidate_layout(&prepared.layout_id)
        .ok_or_else(|| {
            ContainedTaskError::with_detail(
                SELECT_INVALID,
                format!(
                    "layout={} is not in the recognition pack",
                    prepared.layout_id
                ),
            )
        })?;
    policy.validate().map_err(|error| {
        ContainedTaskError::with_detail(SELECT_POLICY_INVALID, error.to_string())
    })?;
    check_policy(policy, layout)
        .map_err(|reason| ContainedTaskError::with_detail(SELECT_POLICY_MISMATCH, reason))?;
    Ok(layout)
}

#[cfg(test)]
mod tests {
    use super::super::scene_from_frame;
    use super::*;
    use actingcommand_contract::CandidateRect;
    use actingcommand_recognition_pack::{AssetResolver, RecognitionPackResult};
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    #[derive(Debug)]
    struct MarkerAssets(Vec<u8>);

    impl AssetResolver for MarkerAssets {
        fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
            assert_eq!(path, "assets/marker.png");
            Ok(self.0.clone())
        }
    }

    /// Deterministic pixel noise: a shifted copy of it correlates with it near zero.
    fn noise(x: u32, y: u32) -> [u8; 3] {
        let mut state = u64::from(y * 64 + x).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491;
        let mut next = || {
            state ^= state >> 33;
            state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
            state ^= state >> 33;
            (state & 0xff) as u8
        };
        [next(), next(), next()]
    }

    fn frame(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Frame {
        let pixel = &pixel;
        Frame::from_pixels(
            width,
            height,
            (0..height)
                .flat_map(|y| (0..width).flat_map(move |x| pixel(x, y)))
                .collect(),
            actingcommand_device::PixelFormat::Rgb8,
            actingcommand_device::CaptureBackendName::FixtureSimulation,
        )
        .expect("fixture frame")
    }

    /// Workflow #308 list selector slice L1: a single-frame select step's existing path (policy
    /// admission, projection, decision) over the rows of a `repeated_anchor` layout.
    #[test]
    fn a_single_frame_select_decides_over_the_actionable_rows_of_a_repeated_anchor_layout() {
        let pack = actingcommand_recognition_pack::load_pack_from_json_str(
            &json!({
                "schema_version": "0.7",
                "coordinate_space": {"width": 96, "height": 72},
                "defaults": {"match_metric": "ccoeff_normed"},
                "targets": [
                    {"type": "template", "id": "ui/row_marker", "template_path": "assets/marker.png",
                     "region": "full_frame", "threshold": 0.95},
                    {"type": "color", "id": "state/row_open",
                     "region": {"x": 0, "y": 0, "width": 4, "height": 4}, "expected": [0, 200, 0]}
                ],
                "candidate_layouts": [{
                    "id": "layout/rows", "page_id": "list_page", "kind": "repeated_anchor",
                    "anchor": "ui/row_marker", "max_instances": 8, "order": "top_to_bottom",
                    "instance_rect": {"x": -2, "y": -2, "width": 40, "height": 12},
                    "click": {"x": 10, "y": 0, "width": 20, "height": 6},
                    "features": [{"name": "open", "value": "passed", "target": "state/row_open",
                                  "offset": {"x": 30, "y": 1}}]
                }]
            })
            .to_string(),
        )
        .expect("pack");
        let marker = frame(8, 6, noise).png_for_artifact().expect("marker PNG");
        let evaluator =
            RecognitionEvaluator::with_asset_resolver(pack, Arc::new(MarkerAssets(marker)))
                .expect("evaluator");
        // The first row is cut by the frame's top edge although its open square is drawn; the
        // second row is closed and the third is open.
        let markers = [(4_u32, 1_u32), (4, 30), (50, 30)];
        let open_squares = [(34_u32, 2_u32), (80, 31)];
        let rows = frame(96, 72, |x, y| {
            for (left, top) in markers {
                if (left..left + 8).contains(&x) && (top..top + 6).contains(&y) {
                    return noise(x - left, y - top);
                }
            }
            if open_squares
                .iter()
                .any(|(left, top)| (*left..left + 4).contains(&x) && (*top..top + 4).contains(&y))
            {
                return [0, 200, 0];
            }
            [30, 31, 32]
        });
        let scene = scene_from_frame(&rows).expect("scene");
        let policy: SelectionPolicy = serde_json::from_value(json!({
            "schema_version": "actingcommand.selection-policy.v1",
            "policy_id": "rows-open",
            "applies_to": {
                "candidate_layout_id": "layout/rows",
                "outcome_keys": {"selected": "row_selected", "empty": "row_empty",
                                 "insufficient": "row_insufficient",
                                 "ambiguous": "row_ambiguous", "unknown": "row_unknown"}
            },
            "fields": [{"name": "open", "value_type": {"type": "boolean"}}],
            "facts": [],
            "gates": [{"gate_id": "open",
                       "predicate": {"kind": "boolean_equals",
                                     "value": {"source": "field", "field": "open"},
                                     "expected": true},
                       "on_unknown": {"kind": "drop_candidate"}}],
            "scoring": [],
            "selection": {"mode": "exactly_one", "required_count": 1},
            "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
        }))
        .expect("policy");
        policy.validate().expect("valid policy");
        let layout = evaluator
            .candidate_layout("layout/rows")
            .expect("declared layout");
        check_policy(&policy, layout).expect("the policy applies to the rows");

        let projection = project(&evaluator, &scene, "layout/rows").expect("projection");
        assert_eq!(
            projection
                .candidates()
                .iter()
                .map(|candidate| candidate.actionable)
                .collect::<Vec<_>>(),
            [false, true, true]
        );
        let facts = SelectionFactSnapshot {
            snapshot_id: "empty".into(),
            snapshot_at_unix_ms: 0,
            facts: BTreeMap::new(),
        };
        let decision = decide(
            &policy,
            SelectionTables::none(),
            layout,
            &projection,
            &facts,
            0,
        )
        .expect("decision");
        // Only actionable rows are evaluated: the cut first row, which would read open and win
        // the lowest-ID tie-break, is neither a verdict nor the choice.
        assert_eq!(
            decision
                .candidates
                .iter()
                .map(|verdict| verdict.candidate_id.as_str())
                .collect::<Vec<_>>(),
            ["layout/rows#01", "layout/rows#02"]
        );
        assert_eq!(
            chosen(&decision).expect("one choice"),
            Some("layout/rows#02")
        );
        assert_eq!(
            projection
                .candidate("layout/rows#02")
                .expect("chosen row")
                .click,
            CandidateRect {
                x: 60,
                y: 30,
                width: 20,
                height: 6
            }
        );
    }

    fn identity_layout(unknown_identity: &str) -> CandidateLayout {
        serde_json::from_value(serde_json::json!({
            "id": "layout-list", "page_id": "neutral/home", "kind": "fixed_slots",
            "unknown_identity": unknown_identity,
            "features": [{"name": "member", "value": "identity", "identity": {
                "entries": [
                    {"id": "member-a", "aliases": ["a"]},
                    {"id": "member-b", "aliases": ["b"]},
                    {"id": "member-c", "aliases": ["c"]}
                ],
                "recognition": {"kind": "ocr_aliases", "max_distance": 1, "minimum_margin": 1,
                                "minimum_confidence_milli": 800}
            }}],
            "slots": [{"rect": {"x": 0, "y": 0, "width": 2, "height": 1},
                       "click": {"x": 0, "y": 0, "width": 2, "height": 1},
                       "targets": {"member": "candidate/name"}}]
        }))
        .expect("layout decodes")
    }

    /// A document that gates and scores on a record list read through `keyed_fact`.
    fn keyed_policy() -> SelectionPolicy {
        let list = serde_json::json!({
            "source": "keyed_fact", "fact_key": "session.example.list.targets",
            "key_field": "member", "value_column": "rank",
            "absent": {"type": "integer", "value": 0}
        });
        serde_json::from_value(serde_json::json!({
            "schema_version": "actingcommand.selection-policy.v1",
            "policy_id": "policy-list",
            "applies_to": {"candidate_layout_id": "layout-list", "outcome_keys": {
                "selected": "list-selected", "empty": "list-empty",
                "insufficient": "list-insufficient", "ambiguous": "list-ambiguous",
                "unknown": "list-unknown"}},
            "fields": [{"name": "member", "value_type": {
                "type": "enum_string", "allowed": ["member-a", "member-b", "member-c"]}}],
            "facts": [{"fact_key": "session.example.list.targets",
                       "value_type": {"type": "record_list", "key_column": "id",
                                      "columns": {"rank": {"type": "integer"}}},
                       "max_age_ms": 3_600_000, "minimum_confidence_milli": 1_000}],
            "gates": [{"gate_id": "gate-listed",
                       "predicate": {"kind": "integer_at_least", "value": list.clone(),
                                     "threshold": 1},
                       "on_unknown": {"kind": "abort_evaluation"}}],
            "scoring": [{"term_id": "term-rank", "value": list,
                         "transform": {"kind": "identity"}, "weight_milli": 1_000,
                         "on_unknown": {"kind": "abort_evaluation"}}],
            "selection": {"mode": "none_allowed", "required_count": 1},
            "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
        }))
        .expect("keyed policy decodes")
    }

    /// A document that reads a shared table by its identity field `key_field`.
    fn table_policy(key_field: &str, required_count: u32) -> SelectionPolicy {
        serde_json::from_value(json!({
            "schema_version": actingcommand_selection_policy::SELECTION_POLICY_SCHEMA_VERSION,
            "policy_id": "policy-table",
            "applies_to": {"candidate_layout_id": "layout-list", "outcome_keys": {
                "selected": "s", "empty": "e", "insufficient": "i", "ambiguous": "a", "unknown": "u"
            }},
            "fields": keyed_policy().fields,
            "facts": [],
            "tables": [{"table_id": "unit_scores", "path": "tables/unit_scores.json",
                        "row_key": ["unit"], "columns": {"score_milli": {"type": "integer"}}}],
            "gates": [],
            "scoring": [{"term_id": "term-score",
                         "value": {"source": "table", "table_id": "unit_scores",
                                   "key_field": key_field, "pins": [],
                                   "value_column": "score_milli"},
                         "transform": {"kind": "identity"}, "weight_milli": 1000,
                         "on_unknown": {"kind": "drop_candidate"}}],
            "selection": {"mode": "none_allowed", "required_count": required_count},
            "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
        }))
        .expect("the table document decodes")
    }

    /// Workflow #357 DB-2 (K3, TB6; coordinator decision 2): admission reads the document only:
    /// it needs a layout that rejects unknown identities and the layout's identity field as its
    /// key, and a select step still chooses one candidate. No table is read here.
    #[test]
    fn db2_a_table_document_needs_a_rejecting_layout_its_identity_key_and_one_candidate() {
        let identity_field = keyed_policy().fields[0].name.clone();
        let policy = table_policy(&identity_field, 1);
        policy.validate().expect("a valid document");
        check_policy(&policy, &identity_layout("reject")).expect("a rejecting layout admits it");
        let readable = check_policy(&policy, &identity_layout("readable_attributes"))
            .expect_err("readable attributes would hand the table an unknown key");
        assert!(
            readable.contains("unknown_identity=readable_attributes tables=declared"),
            "{readable}"
        );
        let two = table_policy(&identity_field, 2);
        let refusal = check_policy(&two, &identity_layout("reject")).expect_err("one candidate");
        assert!(refusal.contains("required_count=2"), "{refusal}");
    }

    #[test]
    fn a_keyed_fact_document_needs_a_layout_that_rejects_unknown_identities() {
        let policy = keyed_policy();
        policy.validate().expect("keyed policy validates");
        check_policy(&policy, &identity_layout("reject")).expect("a rejecting layout admits it");
        let refusal = check_policy(&policy, &identity_layout("readable_attributes"))
            .expect_err("readable attributes would hand the evaluator an unknown key");
        assert!(
            refusal.contains("unknown_identity=readable_attributes"),
            "{refusal}"
        );

        // The kernel reports the refusal under its code: a dry run checks the same document,
        // given as an override, against the step's layout.
        let task = select_task(identity_layout("readable_attributes"));
        let snapshot = InstanceFactSnapshot {
            snapshot_id: "snapshot-a".to_owned(),
            ledger_position: 1,
            context: actingcommand_contract::InstanceFactContext {
                instance_id: "instance-a".to_owned(),
                server_id: "test".to_owned(),
                game_id: "neutral".to_owned(),
            },
            records: Vec::new(),
        };
        let error = dry_run_select(
            &task,
            "pick",
            &home_frame(),
            (&snapshot, 1_000_000),
            &task.default_run_parameters(),
            Some(&policy),
        )
        .expect_err("the document does not apply to the layout");
        assert_eq!(
            error.code().as_str(),
            "contained_task_select_policy_mismatch"
        );
    }

    /// A prepared task whose one select step `pick` runs from the home page on `layout`, with
    /// the keyed document as its sealed policy.
    fn select_task(layout: CandidateLayout) -> PreparedContainedTask {
        let control: TaskControl = serde_json::from_value(serde_json::json!({
            "schema_version": "Lab-1y.control.v1",
            "package_id": "neutral.semantic.task",
            "execution_mode": "navigable_route",
            "game": "neutral",
            "server": "test",
            "resolution": {"width": 2, "height": 1},
            "entry_task_id": "task",
            "capture_interval_ms": 1,
            "step_timeout_ms": 2
        }))
        .expect("task control");
        let mut program: TaskProgram = serde_json::from_value(serde_json::json!({
            "schema_version": "0.6",
            "task_id": "task",
            "game": "neutral",
            "coordinate_space": {"width": 2, "height": 1},
            "operations": [{
                "id": "pick", "from": "home",
                "select": {"layout_id": "layout-list",
                           "policy": {"path": "policies/list.json", "sha256": "0".repeat(64)}}
            }]
        }))
        .expect("task program");
        program.operations[0].prepared_select = Some(Box::new(PreparedSelect {
            layout_id: "layout-list".to_owned(),
            path: "operations/task/policies/list.json".to_owned(),
            policy: keyed_policy(),
            scan: None,
            on_empty_key: None,
            identity_feature: None,
            confirm: SelectConfirm::CandidateSet,
            track_px: None,
            exits_loop: false,
            pass_over: false,
            passed_over_key: None,
        }));
        let mut pack: actingcommand_recognition_pack::RecognitionPack =
            serde_json::from_value(serde_json::json!({
                "schema_version": "0.7",
                "game": "neutral",
                "server": "test",
                "coordinate_space": {"width": 2, "height": 1},
                "defaults": {"color_max_distance": 0.0},
                "targets": [
                    {"type": "color", "id": "page/home",
                     "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                     "expected": [255, 0, 0]},
                    {"type": "ocr", "id": "candidate/name",
                     "region": {"x": 0, "y": 0, "width": 1, "height": 1},
                     "languages": ["en"], "timeout_ms": 2000, "match_mode": "exact",
                     "expected": ["a"], "case_sensitive": true, "minimum_confidence": 0.8,
                     "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)}
                ]
            }))
            .expect("recognition pack");
        pack.candidate_layouts = vec![layout];
        let evaluator = RecognitionEvaluator::new(std::path::PathBuf::new(), pack)
            .expect("recognition evaluator");
        let page_set: actingcommand_page_detector::PageSet =
            serde_json::from_value(serde_json::json!({
                "schema_version": "0.3",
                "pages": [{"id": "neutral/home", "required": ["page/home"]}]
            }))
            .expect("page set");
        let detector =
            actingcommand_page_detector::PageDetector::new(page_set).expect("page detector");
        PreparedContainedTask {
            control,
            program,
            evaluator,
            detector,
            entry_page: None,
            scheduling_outcome: None,
            post_admission_ocr: None,
            post_admission_fields: None,
            entry_count: 1,
            task_count: 1,
        }
    }

    /// The home page of [`select_task`].
    fn home_frame() -> Frame {
        Frame::from_pixels(
            2,
            1,
            [255, 0, 0, 0, 0, 0].to_vec(),
            actingcommand_device::PixelFormat::Rgb8,
            actingcommand_device::CaptureBackendName::FixtureSimulation,
        )
        .expect("fixture frame")
    }
}
