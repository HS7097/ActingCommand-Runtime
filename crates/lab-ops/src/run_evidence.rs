// SPDX-License-Identifier: AGPL-3.0-only

//! `actingctl run evidence` (Workflow #389 MCP-6; MCP-0 command table v1.1 §4.7), the CLI
//! original of MCP `ac_run_evidence`: what one contained run did, step by step, assembled online
//! from its own ledger events. The run is found as `ac_get_run` finds it (runtime-client
//! `contained_run_status`, by request_id or run_id); its events are read with one Forensic
//! QueryEvents by its request_id, which records nothing. Both sides parse their arguments into
//! one [`EvidenceRequest`], read it with [`read`] and answer [`Evidence::render`]: stdout is one
//! line, the same JSON as the `ac_run_evidence` result, with the outcome `run_evidence_reported`
//! (Workflow #378 A5). Only a caller that passes a budget has steps cut (`truncated`, command
//! table §2.2; Workflow #434 LAB-5D: [`Evidence::within_budget`]; MCP passes its output budget).
//!
//! The answer is `{request_id, run_id?, task_id?, steps, final, next_step?, overlay?, reclaimed?}`
//! (`reclaimed` since 0.12.206, Workflow #285 R9a: what of the run's records was taken out of the
//! ledger because its look-back is over; the module `reclaimed`). A step is
//! `{step_index, page, targets, action?, frames}` in the order the run started its steps:
//! - `page` is the page the step started from;
//! - `targets` are the targets of the recognition the step decided on (the frame its input was
//!   computed on, else the last frame recognised before it started), each `{target, matched,
//!   box?}` as the recognition fact records it (the ledger's recognition fact keeps no score; a
//!   template's score is in the overlay). Workflow #285 (since 0.12.206): where some of the run's
//!   recognitions were taken out of the ledger (`reclaimed`), a step that names no frame by its input
//!   has no targets and no such frame when the last one left before it is not its own by what both say:
//!   it is from before the step before it began, or it recognized another page than the step started
//!   from ([`Evidence::told`]);
//! - `action` is the step's first input, `{kind, point?, rect?}`: `point` where a tap or long tap
//!   lands, `rect` the one box its point was drawn in;
//! - `frames` are the material refs (`{ref}`, for `ac_material`) of the frame the step decided
//!   on and of every frame captured while it ran.
//!
//! Ledger revision 14 (Workflow #501 L-1): a step an external runner performed carries, after
//! `page` and in each of the three row forms below, `external` `{runner, device_access}` as its
//! start recorded it and, when its information probe was on, `probe`, the probe summary its
//! effect recorded, or, for the step the run ended in whose program did not exit on its own (so
//! it has no effect), the one the run's failed or cancelled terminal recorded; a native step's
//! rows keep their bytes.
//!
//! `final` is the terminal's page and the material ref of the run's last frame. `overlay` is the
//! material ref of the run's task diagnostic stream, the JSON with every evaluated target's box
//! and score per frame; `ac_material` reads it, and exports it whole when it is large.
//!
//! #411 A42 (a nine-minute run answered `runtime_event_query_response_too_large`, from_step and
//! limit alike):
//! - The query reads only the record types the evidence folds (`EVIDENCE_EVENT_TYPES`), page by
//!   page (runtime-client `visit_events`), and keeps no page: the run's other records never enter
//!   a page, each page is one QueryEvents answer the Runtime bounds by its response limit, and a
//!   long run has no record count bound.
//! - `--detail summary` (`detail: summary`) answers each step as a summary without its targets
//!   and frames: `{step_index, page, kind?, started_unix_ms, duration_ms?, frames_total,
//!   frame_sequence?, finished?, failure_code?}`, and a page holds up to 100 of them by default.
//! - MCP answers a step that alone is over its output budget with its heavy parts referenced, not
//!   inlined (`Evidence::render_referenced`).

use crate::budget::{self, Budget};
use crate::cli_line;
use crate::codes::{ActingctlCode, ArgumentProblem, RunState};
use crate::front::Connection;
use crate::material_export;
use crate::reclaimed::{self, Absent};
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{CodeStr, Outcome, RawSource};
use actingcommand_contract::{
    ArtifactKind, ArtifactProducer, ArtifactRedactionState, EventPayload, EventQuery, EventType,
    ExternalProbeSummary, ExternalRunnerTag, FrameId, InputAction, InputSamplingEvidence,
    ProjectedArtifactReference, ProjectedEvent, ProjectionPayload, ProjectionProfile,
    ReclaimedClass, RecognizedTarget, RequestId, RunId, RunReclaimed, TaskPayload,
    TaskSemanticFact,
};
use actingcommand_runtime_client::{
    ContainedRunState, RunKey, RunStatusMode, RuntimeClient, RuntimeClientError,
};
use serde_json::{Map, Value, json};
use std::convert::identity;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const COMMAND: &str = "run";
pub const ACTION: &str = "evidence";
const USAGE: &str = "usage: actinglab run evidence <request_id|run_id> [--from-step <n>] [--limit <1-100>] [--detail full|summary]";
pub const DEFAULT_LIMIT: u64 = 20;
pub const MAX_LIMIT: u64 = 100;
/// The largest `from_step`: a step position counts like a step index.
pub const MAX_FROM_STEP: u64 = u32::MAX as u64;
/// How long the CLI reads a run's records: the bound of the whole read it replaced (#411 A42).
const CLI_READ_BUDGET: Duration = Duration::from_secs(60);
/// What a step's start has for its page when no page was recognized before it, as before the one that
/// starts the application (`contracts/linear-steps.md`).
const UNRECOGNIZED_PAGE: &str = "<unrecognized>";
/// The record types the evidence folds (#411 A42): a step's start, first input and finish, the
/// recognition it decided on, the run's terminal, and the verified frames and diagnostic stream.
/// Each is bounded far below the Runtime's response limit by its contract (pages and targets
/// are counted lists, an outcome envelope is at most 32 KiB, an `artifact.verified` record
/// carries one artifact), so every page of them is answerable.
/// Ledger revision 14 (Workflow #501 L-1): and a step's effect, whose external program's result
/// holds the step's probe summary (a native step's effect carries none and changes no row).
const EVIDENCE_EVENT_TYPES: [EventType; 9] = [
    EventType::TaskStepStarted,
    EventType::TaskEffectIntent,
    EventType::TaskEffectCompleted,
    EventType::TaskStepFinished,
    EventType::TaskRecognitionCompleted,
    EventType::TaskCompleted,
    EventType::TaskFailed,
    EventType::TaskCancelled,
    EventType::ArtifactVerified,
];

/// How each step is answered (#411 A42): whole, or as a summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepDetail {
    Full,
    Summary,
}

impl StepDetail {
    /// `full` or `summary`, as `--detail` and `detail` give it; `None` for any other word.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "full" => Some(Self::Full),
            "summary" => Some(Self::Summary),
            _ => None,
        }
    }

    /// The page length when none is given: a page of summaries holds as many steps as a page
    /// may, so that a long run fits in one page or a few.
    pub const fn default_limit(self) -> u64 {
        match self {
            Self::Full => DEFAULT_LIMIT,
            Self::Summary => MAX_LIMIT,
        }
    }
}

/// The arguments both sides take, typed (R2; `--request-id` ↔ `handle`, as for `ac_get_run`).
pub struct EvidenceRequest {
    pub run: RunKey,
    /// The position of the first step to answer, from 0, in the order the run started its steps.
    pub from_step: u64,
    pub limit: u64,
    /// #411 A42: whole steps, or step summaries.
    pub detail: StepDetail,
}

/// Why a run's evidence was refused or failed.
#[derive(Debug)]
pub enum Failure {
    /// A flag or argument is unknown, repeated, missing its value, malformed, out of its range
    /// (`range`) or at odds with another: the CLI flag as given, or the MCP argument's name.
    Argument {
        argument: String,
        problem: ArgumentProblem,
        range: Option<(u64, u64)>,
    },
    /// No run has this request_id (given) or run_id.
    RunUnknown {
        request_id: Option<RequestId>,
    },
    /// A ledger record of the run does not encode as JSON.
    Output(serde_json::Error),
    Runtime(RuntimeClientError),
}

impl Failure {
    pub fn argument(argument: impl AsRef<OsStr>, problem: ArgumentProblem) -> Self {
        Self::Argument {
            argument: argument.as_ref().to_string_lossy().into_owned(),
            problem,
            range: None,
        }
    }

    /// The failure as an outcome (Workflow #378 A5). An argument failure is the CLI's
    /// `actingctl_usage_invalid` with `argument`, `argument_problem` and, for a range,
    /// `range_min` and `range_max` (MCP answers `arguments_invalid` with the same values). A run
    /// nobody has is `run_unknown` with the request_id given and `run_state` `not_found`. A record
    /// that does not encode is `actingctl_output_failed`, caused by the encoder's failure.
    pub fn outcome(&self) -> Outcome {
        match self {
            Self::Argument {
                argument,
                problem,
                range,
            } => {
                let outcome = Outcome::new(ActingctlCode::ActingctlUsageInvalid)
                    .argument(argument.as_str())
                    .argument_problem(*problem);
                match range {
                    Some((minimum, maximum)) => outcome.range_min(*minimum).range_max(*maximum),
                    None => outcome,
                }
            }
            Self::RunUnknown { request_id } => {
                let outcome = Outcome::new(ActingctlCode::RunUnknown).run_state(RunState::NotFound);
                match request_id {
                    Some(request_id) => outcome.request_id(id_text(request_id).as_str()),
                    None => outcome,
                }
            }
            Self::Output(error) => Outcome::new(ActingctlCode::ActingctlOutputFailed).caused_by(
                Outcome::new(ContractCode::ForeignDataError)
                    .raw_source(RawSource::Json)
                    .raw_text(error.to_string()),
            ),
            Self::Runtime(error) => error.outcome(),
        }
    }
}

/// An identifier as its text (also the request and correlation ids of an expired `--wait`,
/// Workflow #389 MCP-21).
pub fn id_text(id: &impl serde::Serialize) -> String {
    match json!(id) {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

/// A request_id as `--request-id` or `handle` gives it; `None` when it is none.
pub fn parse_request_id(text: &str) -> Option<RequestId> {
    serde_json::from_value(json!(text)).ok()
}

/// A run_id as `--run-id` or `run_id` gives it; `None` when it is none.
pub fn parse_run_id(text: &str) -> Option<RunId> {
    serde_json::from_value(json!(text)).ok()
}

/// One run's evidence, before rendering: every step of the run in order, and the page asked
/// for.
pub struct Evidence {
    /// `request_id`, `run_id`, `task_id`.
    pub identity: Map<String, Value>,
    pub steps: Vec<StepEvidence>,
    pub final_: Value,
    pub overlay: Option<Value>,
    /// Workflow #285 R9a: what was reclaimed of the run's records, once [`Evidence::told_reclaimed`]
    /// asked; `None` when nothing was, or nobody asked.
    pub reclaimed: Option<RunReclaimed>,
    /// Workflow #285 (since 0.12.206): the steps that have for their own a recognition that may be an
    /// earlier one (from before the step before them began, or of another page than they started from),
    /// by their places in `steps`, each as it is without that one: what [`Evidence::told`] puts there once
    /// recognitions of the run are known to be gone.
    pub without_earlier: Vec<(usize, StepEvidence)>,
    pub from_step: usize,
    pub limit: usize,
    /// #411 A42: how each step of the page is answered.
    pub detail: StepDetail,
}

/// What MCP leaves out of a step that alone is over its output budget (#411 A42): its frames
/// first, then its targets too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Omit {
    Frames,
    FramesAndTargets,
}

impl Evidence {
    /// Workflow #285 R9a (`contracts/ledger-observer.md` §11.12): the evidence with what was reclaimed of
    /// the run's records, asked through `client` now that the run is read ([`reclaimed::read`]).
    pub fn told_reclaimed(self, client: &RuntimeClient) -> Self {
        let run_id = self
            .identity
            .get("run_id")
            .and_then(Value::as_str)
            .and_then(parse_run_id);
        let said = reclaimed::read(client, run_id).of(run_id).cloned();
        self.told(said)
    }

    /// Workflow #285 (since 0.12.206): the evidence with what is `said` of the reclaiming of the run's
    /// records. Where recognitions of it are gone, the last one left before a step may be an earlier
    /// one, and the step has then none ([`Self::without_earlier`]). Where that is not known, or none
    /// is gone, every step keeps what the ledger has of it.
    pub fn told(mut self, said: Option<RunReclaimed>) -> Self {
        if Absent::of(said.as_ref(), ReclaimedClass::Observations) == Absent::Reclaimed {
            for (place, without) in std::mem::take(&mut self.without_earlier) {
                if let Some(step) = self.steps.get_mut(place) {
                    *step = without;
                }
            }
        }
        self.reclaimed = said;
        self
    }

    /// How many steps the page asked for holds.
    pub fn page_len(&self) -> usize {
        self.steps
            .len()
            .saturating_sub(self.from_step)
            .min(self.limit)
    }

    /// The result with the first `kept` steps of the page, each answered as `detail` asks. With
    /// fewer steps than the page holds it is `truncated`; `next_step` is the position after the
    /// last step answered while steps remain after it.
    pub fn render(&self, kept: usize) -> Value {
        self.render_page(kept, None)
    }

    /// The result with the page's first step alone, its `omit` parts left out and referenced
    /// (#411 A42): MCP's answer when that step alone is over the output budget. A summary is
    /// never cut this way.
    pub fn render_referenced(&self, omit: Omit) -> Value {
        self.render_page(1, Some(omit))
    }

    /// Workflow #434 LAB-5D (moved unchanged from MCP's `ac_run_evidence`): the page within
    /// `budget`: every step of it without one, the page the CLI prints; with one, as many of its
    /// steps, from the first, as the budget takes ([`Self::render`]: `truncated`, `next_step`
    /// after the last step kept). #411 A42: when the page's first step alone does not fit, it is
    /// answered with its frames left out and referenced, and then its targets too
    /// ([`Self::render_referenced`]); a page that does not fit even so is given as it is, for the
    /// caller to refuse.
    pub fn within_budget(&self, budget: Option<&Budget<'_>>) -> Value {
        let mut kept = self.page_len();
        loop {
            let result = self.render(kept);
            if budget::fits(budget, &result) || kept == 0 {
                return result;
            }
            if kept == 1 {
                break;
            }
            kept -= 1;
        }
        // The page's first step alone is over the budget: its frames referenced, else its targets
        // too.
        let frames_referenced = self.render_referenced(Omit::Frames);
        if budget::fits(budget, &frames_referenced) {
            return frames_referenced;
        }
        self.render_referenced(Omit::FramesAndTargets)
    }

    fn render_page(&self, kept: usize, omit: Option<Omit>) -> Value {
        let page_len = self.page_len();
        let kept = kept.min(page_len);
        let start = self.from_step.min(self.steps.len());
        let end = start + kept;
        let rows = self.steps[start..end]
            .iter()
            .map(|step| match (self.detail, omit) {
                (StepDetail::Summary, _) => step.summary_row(),
                (StepDetail::Full, None) => step.full_row(),
                (StepDetail::Full, Some(omit)) => step.referenced_row(omit),
            })
            .collect();
        let mut result = self.identity.clone();
        result.insert("steps".to_owned(), Value::Array(rows));
        result.insert("final".to_owned(), self.final_.clone());
        if end < self.steps.len() {
            result.insert("next_step".to_owned(), json!(end));
        }
        if let Some(overlay) = &self.overlay {
            result.insert("overlay".to_owned(), overlay.clone());
        }
        if let Some(said) = &self.reclaimed {
            result.insert(reclaimed::MEMBER.to_owned(), json!(said));
        }
        if kept < page_len {
            result.insert("truncated".to_owned(), json!(true));
        }
        Value::Object(result)
    }
}

/// One step as the evidence answers it, in three forms (#411 A42): whole, with its heavy parts
/// referenced, and as a summary.
pub struct StepEvidence {
    pub step_index: u32,
    /// The page it started from.
    pub page: String,
    /// The targets of the recognition it decided on, each `{target, matched, box?}`.
    pub targets: Vec<Value>,
    /// Its first input, `{kind, point?, rect?}`.
    pub action: Option<Value>,
    /// The material refs of the frame it decided on, first when known (`decided_frame`), and of
    /// every frame captured while it ran, each with the sequence of its `artifact.verified`.
    pub frames: Vec<(u64, String)>,
    /// Whether the first of `frames` is the frame it decided on.
    pub decided_frame: bool,
    /// The ledger sequences of its first and last record: its recognition, its frames, its
    /// start, its input and its finish.
    pub first_sequence: u64,
    pub last_sequence: u64,
    /// When it started and, once it did, finished.
    pub started_unix_ms: u64,
    pub finished_unix_ms: Option<u64>,
    /// The run's terminal failure, on the step that was running when the run ended.
    pub failure: Option<CodeStr>,
    /// Ledger revision 14 (Workflow #501 L-1, LD3): the tag its start carries when an external
    /// runner performed it; `None` for a native step.
    pub external: Option<ExternalRunnerTag>,
    /// Ledger revision 14 (Workflow #501 L-1, the coordinator's addition of 12-14): what its
    /// information probe kept, as its effect's program result recorded it, or the run's failed
    /// or cancelled terminal's for the step the run ended in; `None` for a native step and an
    /// external step whose probe was off.
    pub probe: Option<ExternalProbeSummary>,
}

impl StepEvidence {
    /// `{step_index, page, external?, probe?, targets, action?, frames}` (command table §4.7;
    /// `external` and `probe` since ledger revision 14, Workflow #501 L-1, only on an external
    /// step, `probe` only when its probe was on).
    pub fn full_row(&self) -> Value {
        let mut row = Map::new();
        row.insert("step_index".to_owned(), json!(self.step_index));
        row.insert("page".to_owned(), json!(self.page));
        self.insert_external(&mut row);
        row.insert("targets".to_owned(), Value::Array(self.targets.clone()));
        if let Some(action) = &self.action {
            row.insert("action".to_owned(), action.clone());
        }
        row.insert("frames".to_owned(), self.frame_refs());
        Value::Object(row)
    }

    /// The step with its `omit` parts left out (#411 A42): `omitted` names them, `frames_total`
    /// and `targets_total` count what was left out, and `ledger_range` `{after_sequence,
    /// through_sequence}` is the run's ledger stretch that holds them (its
    /// `task.recognition_completed` and `artifact.verified` records, for `ac_events` with the
    /// run's request_id).
    pub fn referenced_row(&self, omit: Omit) -> Value {
        let mut row = Map::new();
        row.insert("step_index".to_owned(), json!(self.step_index));
        row.insert("page".to_owned(), json!(self.page));
        self.insert_external(&mut row);
        let mut omitted = vec!["frames"];
        if omit == Omit::FramesAndTargets {
            omitted.push("targets");
            row.insert("targets_total".to_owned(), json!(self.targets.len()));
        } else {
            row.insert("targets".to_owned(), Value::Array(self.targets.clone()));
        }
        if let Some(action) = &self.action {
            row.insert("action".to_owned(), action.clone());
        }
        row.insert("frames_total".to_owned(), json!(self.frames.len()));
        row.insert("omitted".to_owned(), json!(omitted));
        row.insert(
            "ledger_range".to_owned(),
            json!({
                "after_sequence": self.first_sequence.saturating_sub(1),
                "through_sequence": self.last_sequence,
            }),
        );
        Value::Object(row)
    }

    /// `{step_index, page, external?, probe?, kind?, started_unix_ms, duration_ms?, frames_total,
    /// frame_sequence?, finished?, failure_code?}` (#411 A42): its first input's kind; when it
    /// started and how long it took to finish; how many frames it has and the ledger sequence of
    /// the frame it decided on (its `artifact.verified`; the step's whole answer names its material
    /// ref); `finished: false` when it never finished, and then the run's terminal failure code
    /// when the run ended in it. `external` and `probe` as in [`Self::full_row`].
    pub fn summary_row(&self) -> Value {
        let mut row = Map::new();
        row.insert("step_index".to_owned(), json!(self.step_index));
        row.insert("page".to_owned(), json!(self.page));
        self.insert_external(&mut row);
        if let Some(kind) = self.action.as_ref().and_then(|action| action.get("kind")) {
            row.insert("kind".to_owned(), kind.clone());
        }
        row.insert("started_unix_ms".to_owned(), json!(self.started_unix_ms));
        if let Some(finished) = self.finished_unix_ms {
            row.insert(
                "duration_ms".to_owned(),
                json!(finished.saturating_sub(self.started_unix_ms)),
            );
        }
        row.insert("frames_total".to_owned(), json!(self.frames.len()));
        if let Some((sequence, _)) = self.frames.first().filter(|_| self.decided_frame) {
            row.insert("frame_sequence".to_owned(), json!(sequence));
        }
        if self.finished_unix_ms.is_none() {
            row.insert("finished".to_owned(), json!(false));
        }
        // A code's name is not a `json!` key (outcome-code spec §12); it is inserted by name.
        if let Some(failure) = &self.failure {
            row.insert("failure_code".to_owned(), json!(failure));
        }
        Value::Object(row)
    }

    fn frame_refs(&self) -> Value {
        Value::Array(
            self.frames
                .iter()
                .map(|(_, reference)| json!({"ref": reference}))
                .collect(),
        )
    }

    /// Ledger revision 14 (Workflow #501 L-1): `external` `{runner, device_access}` and then
    /// `probe`, its probe summary as recorded, after `page` on each of the three rows of an
    /// external step; a native step's rows keep their bytes.
    fn insert_external(&self, row: &mut Map<String, Value>) {
        if let Some(tag) = &self.external {
            row.insert("external".to_owned(), json!(tag));
        }
        if let Some(probe) = &self.probe {
            row.insert("probe".to_owned(), json!(probe));
        }
    }
}

/// The evidence of the run `request` names, read by `client` until `deadline`: the run is found
/// as `ac_get_run` finds it, then its records of `EVIDENCE_EVENT_TYPES` are read page by page
/// and folded as each page arrives (#411 A42).
pub fn read(
    client: &RuntimeClient,
    request: &EvidenceRequest,
    deadline: Instant,
) -> Result<Evidence, Failure> {
    let status = client
        .contained_run_status(request.run, RunStatusMode::Brief)
        .map_err(Failure::Runtime)?;
    let given = match request.run {
        RunKey::RequestId(request_id) => Some(request_id),
        RunKey::RunId(_) => None,
    };
    let request_id = match (status.state, status.request_id) {
        (ContainedRunState::NotFound, _) | (_, None) => {
            return Err(Failure::RunUnknown { request_id: given });
        }
        (_, Some(request_id)) => request_id,
    };
    let mut assembly = Assembly::default();
    client
        .visit_events(
            EventQuery {
                request_id: Some(request_id),
                event_types: EVIDENCE_EVENT_TYPES.to_vec(),
                ..EventQuery::default()
            },
            ProjectionProfile::Forensic,
            deadline,
            |event| assembly.push(event),
        )
        .map_err(Failure::Runtime)?;
    let mut identity = Map::new();
    identity.insert("request_id".to_owned(), json!(request_id));
    if let Some(run_id) = status.run_id {
        identity.insert("run_id".to_owned(), json!(run_id));
    }
    if let Some(task_id) = status.task_id {
        identity.insert("task_id".to_owned(), json!(task_id));
    }
    let assembled = assembly.finish()?;
    Ok(Evidence {
        identity,
        steps: assembled.steps,
        final_: assembled.final_,
        overlay: assembled.overlay,
        reclaimed: None,
        without_earlier: assembled.without_earlier,
        from_step: usize::try_from(request.from_step).unwrap_or(usize::MAX),
        limit: usize::try_from(request.limit).unwrap_or(usize::MAX),
        detail: request.detail,
    })
}

/// What a run's events show, before paging.
pub struct Assembled {
    pub steps: Vec<StepEvidence>,
    /// [`Evidence::without_earlier`].
    pub without_earlier: Vec<(usize, StepEvidence)>,
    pub final_: Value,
    pub overlay: Option<Value>,
}

/// One step as its facts record it.
struct Step {
    step_index: u32,
    page: String,
    started: u64,
    started_unix_ms: u64,
    finished: Option<u64>,
    finished_unix_ms: Option<u64>,
    /// The sequence of its first input, the frame that input was computed on, and the input.
    effect: Option<(u64, Option<FrameId>, Value)>,
    /// Ledger revision 14 (Workflow #501 L-1): its external runner's tag, from its start.
    external: Option<ExternalRunnerTag>,
    /// Ledger revision 14 (Workflow #501 L-1): its probe summary, from its effect.
    probe: Option<ExternalProbeSummary>,
}

/// One recognition fact: its sequence, its frame, the page it recognized and its targets as the step
/// rows show them.
struct Recognition {
    sequence: u64,
    frame: Option<FrameId>,
    page: Option<String>,
    targets: Vec<Value>,
}

/// A run's records folded as they arrive, oldest first (#411 A42): the steps, the recognitions
/// and frames the step rows are built from, the terminal and the diagnostic stream. The first
/// input that does not encode is kept and fails `finish`.
#[derive(Default)]
struct Assembly {
    steps: Vec<Step>,
    recognitions: Vec<Recognition>,
    /// Every verified capture frame: its sequence, frame and material ref.
    frames: Vec<(u64, Option<FrameId>, String)>,
    final_page: Option<String>,
    failure: Option<CodeStr>,
    /// Ledger revision 14 (Workflow #501 L-1): the probe summary the run's failed or cancelled
    /// terminal recorded for the external step the run ended in, whose program did not exit on
    /// its own.
    ended_probe: Option<ExternalProbeSummary>,
    overlay: Option<String>,
    unencodable: Option<serde_json::Error>,
}

impl Assembly {
    fn push(&mut self, event: &ProjectedEvent) {
        if event.event_type == EventType::ArtifactVerified {
            for artifact in &event.artifacts {
                if artifact.kind == ArtifactKind::CaptureFrame
                    && artifact.producer == ArtifactProducer::CaptureStore
                {
                    let frame = artifact
                        .frame_id
                        .or_else(|| event.links.frame_id().copied());
                    self.frames.push((
                        event.sequence,
                        frame,
                        material_export::material_ref(event, artifact),
                    ));
                }
                if is_task_stream(event, artifact) {
                    self.overlay = Some(material_export::material_ref(event, artifact));
                }
            }
        }
        let ProjectionPayload::Full(payload) = &event.payload else {
            return;
        };
        let EventPayload::Task(TaskPayload::Semantic(semantic)) = payload.as_ref() else {
            return;
        };
        match semantic.fact() {
            TaskSemanticFact::StepStarted {
                step_index,
                from_page,
                external,
                ..
            } => self.steps.push(Step {
                step_index: *step_index,
                page: from_page.clone(),
                started: event.sequence,
                started_unix_ms: event.timestamp_unix_ms,
                finished: None,
                finished_unix_ms: None,
                effect: None,
                external: external.clone(),
                probe: None,
            }),
            // Ledger revision 14 (Workflow #501 L-1): an external step's effect holds what its
            // probe kept; a native step's effect holds nothing the rows show.
            TaskSemanticFact::EffectCompleted {
                step_index,
                external_result: Some(result),
                ..
            } => {
                if let Some(probe) = result.probe
                    && let Some(step) = self
                        .steps
                        .iter_mut()
                        .rev()
                        .find(|step| step.step_index == *step_index && step.finished.is_none())
                {
                    step.probe = Some(probe);
                }
            }
            TaskSemanticFact::EffectIntent {
                step_index, action, ..
            } => {
                if let Some(step) = self
                    .steps
                    .iter_mut()
                    .rev()
                    .find(|step| step.step_index == *step_index && step.finished.is_none())
                    && step.effect.is_none()
                {
                    match action_value(action, semantic.sampling()) {
                        Ok(value) => {
                            step.effect =
                                Some((event.sequence, event.links.frame_id().copied(), value));
                        }
                        Err(error) => {
                            if self.unencodable.is_none() {
                                self.unencodable = Some(error);
                            }
                        }
                    }
                }
            }
            TaskSemanticFact::StepFinished { step_index, .. } => {
                if let Some(step) = self
                    .steps
                    .iter_mut()
                    .rev()
                    .find(|step| step.step_index == *step_index && step.finished.is_none())
                {
                    step.finished = Some(event.sequence);
                    step.finished_unix_ms = Some(event.timestamp_unix_ms);
                }
            }
            TaskSemanticFact::RecognitionCompleted {
                matched_page,
                targets,
                ..
            } => {
                self.recognitions.push(Recognition {
                    sequence: event.sequence,
                    frame: event.links.frame_id().copied(),
                    page: matched_page.clone(),
                    targets: targets.iter().map(target_value).collect(),
                });
            }
            TaskSemanticFact::TerminalCommitted {
                final_page: page,
                outcome,
                external_result,
                ..
            } => {
                self.final_page = page.clone();
                self.failure = outcome.as_ref().map(|outcome| outcome.code().clone());
                self.ended_probe = external_result.as_ref().and_then(|result| result.probe);
            }
            _ => {}
        }
    }

    /// The steps, final and overlay of the folded records.
    fn finish(self) -> Result<Assembled, Failure> {
        if let Some(error) = self.unencodable {
            return Err(Failure::Output(error));
        }
        let last = self.steps.len().checked_sub(1);
        let of_step = |position: usize, step: &Step, recognitions: &[Recognition]| {
            // The step ends with its finish, else where the next step starts.
            let end = step.finished.unwrap_or_else(|| {
                self.steps
                    .get(position + 1)
                    .map_or(u64::MAX, |next| next.started.saturating_sub(1))
            });
            let mut evidence = step_evidence(step, end, recognitions, &self.frames);
            // The run ended in the step it never finished: its terminal failure is there, and
            // (ledger revision 14, Workflow #501 L-1) when an external runner performed it
            // and its effect recorded no probe summary, the one its terminal recorded.
            if Some(position) == last && step.finished.is_none() {
                evidence.failure.clone_from(&self.failure);
                if evidence.external.is_some() && evidence.probe.is_none() {
                    evidence.probe = self.ended_probe;
                }
            }
            evidence
        };
        let steps = self
            .steps
            .iter()
            .enumerate()
            .map(|(position, step)| of_step(position, step, &self.recognitions))
            .collect();
        let without_earlier = self
            .steps
            .iter()
            .enumerate()
            .filter(|(position, step)| {
                let previous = position
                    .checked_sub(1)
                    .and_then(|before| self.steps.get(before));
                may_have_an_earlier_one(previous, step, &self.recognitions)
            })
            .map(|(position, step)| (position, of_step(position, step, &[])))
            .collect();
        let mut final_ = Map::new();
        if let Some(page) = self.final_page {
            final_.insert("page".to_owned(), json!(page));
        }
        if let Some((_, _, reference)) = self.frames.last() {
            final_.insert("frame_ref".to_owned(), json!(reference));
        }
        Ok(Assembled {
            steps,
            without_earlier,
            final_: Value::Object(final_),
            overlay: self.overlay.map(|reference| json!({"ref": reference})),
        })
    }
}

/// Workflow #501 L-1 (tests only): what `events`, oldest first, fold into, as [`read`] folds a
/// run's pages as they arrive.
#[cfg(test)]
pub(crate) fn assemble(events: &[ProjectedEvent]) -> Result<Assembled, Failure> {
    let mut assembly = Assembly::default();
    for event in events {
        assembly.push(event);
    }
    assembly.finish()
}

/// Whether `artifact` of the record `event` is the run's task diagnostic stream: sealed by the
/// artifact store when the run ends, with no frame of its own, and kept private until redacted.
/// Workflow #482 6a: the one test the evidence's `overlay` and the unresolved readings of `run
/// show` and `standard-pack trial` (`crate::unresolved_readings`) find a run's stream by.
pub fn is_task_stream(event: &ProjectedEvent, artifact: &ProjectedArtifactReference) -> bool {
    artifact.kind == ArtifactKind::DiagnosticJson
        && artifact.producer == ArtifactProducer::ArtifactStore
        && artifact.redaction_state == ArtifactRedactionState::Pending
        && event.links.frame_id().is_none()
}

/// The last of `recognitions`, a run's oldest first, before the record at `sequence`.
fn last_before(recognitions: &[Recognition], sequence: u64) -> Option<&Recognition> {
    recognitions
        .iter()
        .rev()
        .find(|recognition| recognition.sequence < sequence)
}

/// Workflow #285 (since 0.12.206): whether the recognition `step` has for its own ([`step_evidence`]) may
/// be an earlier one, where those made since are gone:
/// - it is from before `previous`, the step before it, began. It is the one the step decided on when the
///   run made none since, and an earlier step's otherwise;
/// - it recognized another page than the step started from, which is the page the step's own recognized.
///   The run's first step, which has none before it, is told by this alone.
///
/// One of the same page is taken for the step's own unless it is from before the step before it began.
fn may_have_an_earlier_one(
    previous: Option<&Step>,
    step: &Step,
    recognitions: &[Recognition],
) -> bool {
    !matches!(step.effect, Some((_, Some(_), _)))
        && last_before(recognitions, step.started).is_some_and(|recognition| {
            previous.is_some_and(|previous| recognition.sequence < previous.started)
                || recognition.page.as_deref().unwrap_or(UNRECOGNIZED_PAGE) != step.page
        })
}

/// One step's evidence: the recognition it decided on, its input and its frames.
fn step_evidence(
    step: &Step,
    end: u64,
    recognitions: &[Recognition],
    frames: &[(u64, Option<FrameId>, String)],
) -> StepEvidence {
    // The recognition of the frame the step's input was computed on, else the last one before
    // the step started.
    let recognition = match &step.effect {
        Some((sequence, Some(frame), _)) => recognitions.iter().rev().find(|recognition| {
            recognition.sequence < *sequence && recognition.frame == Some(*frame)
        }),
        _ => last_before(recognitions, step.started),
    };
    let decided_on = match &step.effect {
        Some((_, Some(frame), _)) => Some(*frame),
        _ => recognition.and_then(|recognition| recognition.frame),
    };
    let targets = recognition.map_or_else(Vec::new, |recognition| recognition.targets.clone());
    let mut references: Vec<(u64, String)> = Vec::new();
    if let Some(frame) = decided_on
        && let Some((sequence, _, reference)) = frames
            .iter()
            .rev()
            .find(|(sequence, candidate, _)| *candidate == Some(frame) && *sequence <= end)
    {
        references.push((*sequence, reference.clone()));
    }
    let decided_frame = !references.is_empty();
    for (sequence, _, reference) in frames
        .iter()
        .filter(|(sequence, _, _)| *sequence > step.started && *sequence <= end)
    {
        if !references.iter().any(|(_, known)| known == reference) {
            references.push((*sequence, reference.clone()));
        }
    }
    let effect = step.effect.as_ref().map(|(sequence, _, _)| *sequence);
    let parts = [
        Some(step.started),
        step.finished,
        effect,
        recognition.map(|recognition| recognition.sequence),
    ]
    .into_iter()
    .flatten()
    .chain(references.iter().map(|(sequence, _)| *sequence));
    let (first_sequence, last_sequence) = parts.fold((u64::MAX, 0), |(first, last), sequence| {
        (first.min(sequence), last.max(sequence))
    });
    StepEvidence {
        step_index: step.step_index,
        page: step.page.clone(),
        targets,
        action: step.effect.as_ref().map(|(_, _, action)| action.clone()),
        frames: references,
        decided_frame,
        first_sequence,
        last_sequence,
        started_unix_ms: step.started_unix_ms,
        finished_unix_ms: step.finished_unix_ms,
        failure: None,
        external: step.external.clone(),
        probe: step.probe,
    }
}

/// `{target, matched, box?}`: the target, whether it passed, and its region in frame pixels.
fn target_value(target: &RecognizedTarget) -> Value {
    let mut value = Map::new();
    value.insert("target".to_owned(), json!(target.target_id));
    value.insert("matched".to_owned(), json!(target.passed));
    if let Some(region) = &target.region {
        value.insert("box".to_owned(), json!(region));
    }
    Value::Object(value)
}

/// `{kind, point?, rect?}`: the input's kind; where a tap or long tap lands; the one box its
/// point was drawn in.
fn action_value(
    action: &InputAction,
    sampling: Option<&InputSamplingEvidence>,
) -> Result<Value, serde_json::Error> {
    let input = serde_json::to_value(action)?;
    let mut value = Map::new();
    value.insert("kind".to_owned(), input["kind"].clone());
    if let (Some(x), Some(y)) = (input["x"].as_i64(), input["y"].as_i64()) {
        value.insert("point".to_owned(), json!({"x": x, "y": y}));
    }
    if let Some([region]) = sampling.map(InputSamplingEvidence::source_regions) {
        value.insert(
            "rect".to_owned(),
            json!({
                "x": region.x(),
                "y": region.y(),
                "width": region.width(),
                "height": region.height(),
            }),
        );
    }
    Ok(Value::Object(value))
}

/// Runs `run evidence`; `None` leaves every other command to the CLI, unchanged. One result line
/// on stdout (Workflow #378 A5): the evidence with `run_evidence_reported`, or `{outcome}` with
/// the failure (an argument failure's developer line adds the usage) and exit 1.
pub fn dispatch(arguments: &[OsString]) -> Option<cli_line::Exit> {
    dispatch_on(arguments, Connection::per_call())
}

/// Workflow #434 LAB-5G1: [`dispatch`] on the caller's `connection`.
pub fn dispatch_on(arguments: &[OsString], connection: Connection<'_>) -> Option<cli_line::Exit> {
    dispatch_within(arguments, connection, None)
}

/// Workflow #434 LAB-5G1b: [`dispatch_on`] within the caller's `budget`: none, every step of the
/// page, as the command line prints it; with one, [`Evidence::within_budget`].
pub fn dispatch_within(
    arguments: &[OsString],
    connection: Connection<'_>,
    budget: Option<&Budget<'_>>,
) -> Option<cli_line::Exit> {
    if arguments.first()?.to_str()? != COMMAND || arguments.get(1)?.to_str()? != ACTION {
        return None;
    }
    Some(match run(&arguments[2..], connection, budget) {
        Ok(result) => cli_line::success(result, &Outcome::new(ActingctlCode::RunEvidenceReported)),
        Err(failure @ Failure::Argument { .. }) => {
            cli_line::failure(&failure.outcome(), Some(USAGE))
        }
        Err(failure) => cli_line::failure(&failure.outcome(), None),
    })
}

fn run(
    arguments: &[OsString],
    connection: Connection<'_>,
    budget: Option<&Budget<'_>>,
) -> Result<Map<String, Value>, Failure> {
    let (state_root, request) = parse(arguments)?;
    let client = connection
        .reach(state_root, identity)
        .map_err(Failure::Runtime)?;
    let evidence =
        read(&client, &request, Instant::now() + CLI_READ_BUDGET)?.told_reclaimed(&client);
    // Workflow #434 LAB-5G1b: every step of the page without a budget, as before; with one, cut.
    Ok(cli_line::members(evidence.within_budget(budget), ACTION))
}

/// Workflow #434 LAB-5B1 (test builds and, since Workflow #434 LW-1, the feature `test-hooks`, for
/// `core_ops::handed_refusal`): [`parse`]'s refusal of the words [`dispatch_within`]
/// is given (its command's two words first), if any.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn parse_refusal(arguments: &[OsString]) -> Option<Outcome> {
    parse(&arguments[2..])
        .err()
        .map(|failure| failure.outcome())
}

/// The flags `flags_of` names for `run evidence`, each at most once and with a value; any other
/// word, a repeated flag or a malformed value is `actingctl_usage_invalid` with the word
/// (`argument`) and what is wrong with it (`argument_problem`). Exactly one of `--request-id`
/// and `--run-id`.
fn parse(arguments: &[OsString]) -> Result<(PathBuf, EvidenceRequest), Failure> {
    let takes = crate::flags_of(COMMAND, Some(ACTION)).unwrap_or_default();
    let mut given: Vec<(&str, String)> = Vec::new();
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        let Some(text) = word.to_str() else {
            return Err(Failure::argument(word, ArgumentProblem::NotUtf8));
        };
        let Some(flag) = takes.iter().copied().find(|flag| *flag == text) else {
            return Err(Failure::argument(text, ArgumentProblem::Unknown));
        };
        if given.iter().any(|(name, _)| *name == flag) {
            return Err(Failure::argument(flag, ArgumentProblem::Repeated));
        }
        let value = words
            .next()
            .ok_or_else(|| Failure::argument(flag, ArgumentProblem::ValueMissing))?
            .to_str()
            .ok_or_else(|| Failure::argument(flag, ArgumentProblem::NotUtf8))?;
        if value.trim().is_empty() {
            return Err(Failure::argument(flag, ArgumentProblem::ValueMissing));
        }
        given.push((flag, value.to_owned()));
    }
    let mut value = |flag: &str| {
        given
            .iter()
            .position(|(name, _)| *name == flag)
            .map(|index| given.swap_remove(index).1)
    };
    let state_root = value("--state-root")
        .ok_or_else(|| Failure::argument("--state-root", ArgumentProblem::Required))?;
    let run = match (value("--request-id"), value("--run-id")) {
        (Some(text), None) => RunKey::RequestId(
            parse_request_id(&text)
                .ok_or_else(|| Failure::argument("--request-id", ArgumentProblem::NotRecognised))?,
        ),
        (None, Some(text)) => RunKey::RunId(
            parse_run_id(&text)
                .ok_or_else(|| Failure::argument("--run-id", ArgumentProblem::NotRecognised))?,
        ),
        (Some(_), Some(_)) => {
            return Err(Failure::argument("--run-id", ArgumentProblem::Conflicting));
        }
        (None, None) => {
            return Err(Failure::argument("--request-id", ArgumentProblem::Required));
        }
    };
    let number = |flag: &str, text: Option<String>, minimum: u64, maximum: u64| {
        text.map(|text| match text.parse::<u64>() {
            Ok(number) if (minimum..=maximum).contains(&number) => Ok(number),
            Ok(_) => Err(Failure::Argument {
                argument: flag.to_owned(),
                problem: ArgumentProblem::OutOfRange,
                range: Some((minimum, maximum)),
            }),
            Err(_) => Err(Failure::argument(flag, ArgumentProblem::WrongType)),
        })
        .transpose()
    };
    let from_step = number("--from-step", value("--from-step"), 0, MAX_FROM_STEP)?.unwrap_or(0);
    // #411 A42: `--detail full|summary`, full by default.
    let detail = match value("--detail") {
        None => StepDetail::Full,
        Some(text) => StepDetail::parse(&text)
            .ok_or_else(|| Failure::argument("--detail", ArgumentProblem::NotRecognised))?,
    };
    let limit =
        number("--limit", value("--limit"), 1, MAX_LIMIT)?.unwrap_or(detail.default_limit());
    Ok((
        PathBuf::from(state_root),
        EvidenceRequest {
            run,
            from_step,
            limit,
            detail,
        },
    ))
}

// Test-only: Workflow #389 MCP-6, the refusals of `run evidence` (command table §4.7).
#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::outcome::Category;

    fn words(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[track_caller]
    fn refused(arguments: &[&str]) -> Outcome {
        match parse(&words(arguments)) {
            Ok(_) => panic!("{arguments:?} was taken where a refusal is required"),
            Err(failure) => failure.outcome(),
        }
    }

    #[track_caller]
    fn usage(outcome: &Outcome, argument: &str, problem: &str) {
        assert!(
            outcome.is(ActingctlCode::ActingctlUsageInvalid),
            "{outcome}"
        );
        assert_eq!(outcome.category(), Category::Error);
        assert_eq!(
            (
                outcome.values().get("argument"),
                outcome.values().get("argument_problem")
            ),
            (Some(&json!(argument)), Some(&json!(problem))),
            "{outcome}"
        );
    }

    #[test]
    fn each_refusal_of_run_evidence_carries_its_registered_code() {
        let request_id = "request_0123456789abcdef0123456789abcdef";

        // Command table §4.7: exactly one of the request_id and the run_id, as for ac_get_run.
        usage(
            &refused(&["--state-root", "state"]),
            "--request-id",
            "required",
        );
        usage(
            &refused(&[
                "--state-root",
                "state",
                "--request-id",
                request_id,
                "--run-id",
                "run_0123456789abcdef0123456789abcdef",
            ]),
            "--run-id",
            "conflicting",
        );
        usage(
            &refused(&["--state-root", "state", "--request-id", "neutral"]),
            "--request-id",
            "not_recognised",
        );

        // §4.7: limit is 1-100; from_step counts from 0.
        let limit = refused(&[
            "--state-root",
            "state",
            "--request-id",
            request_id,
            "--limit",
            "101",
        ]);
        usage(&limit, "--limit", "out_of_range");
        assert_eq!(
            (
                limit.values().get("range_min"),
                limit.values().get("range_max")
            ),
            (Some(&json!(1)), Some(&json!(MAX_LIMIT))),
            "{limit}"
        );
        usage(
            &refused(&[
                "--state-root",
                "state",
                "--request-id",
                request_id,
                "--from-step",
                "-1",
            ]),
            "--from-step",
            "wrong_type",
        );

        // §4.7 (run_unknown): no run has the request_id given; the outcome names it and the
        // state not_found.
        let given = parse_request_id(request_id).expect("a request_id");
        let unknown = Failure::RunUnknown {
            request_id: Some(given),
        }
        .outcome();
        assert!(unknown.is(ActingctlCode::RunUnknown), "{unknown}");
        assert_eq!(unknown.category(), Category::Error);
        assert_eq!(
            (
                unknown.values().get("request_id"),
                unknown.values().get("run_state")
            ),
            (Some(&json!(request_id)), Some(&json!("not_found"))),
            "{unknown}"
        );
    }
}
