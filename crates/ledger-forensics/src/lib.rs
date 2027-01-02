// SPDX-License-Identifier: AGPL-3.0-only

#![forbid(unsafe_code)]

use actingcommand_artifact_store::{
    ArtifactStoreError, EvidenceManifest, open_projected_stream, read_projected_verified,
    verify_evidence_archive, verify_projected_read_only,
};
use actingcommand_contract::ArtifactProducer;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, Location, Outcome};
use actingcommand_contract::{
    ActionId, ArtifactKind, ArtifactRedactionState, DiagnosticCode, EFFECTIVE_CONFIGURATION_SCHEMA,
    EffectiveConfigurationFacts, EffectiveConfigurationRecord, EventQuery, EventType, FrameId,
    MAX_EFFECTIVE_CONFIGURATION_BYTES, ProjectedArtifactReference, RequestId, RunId, TaskId,
};
pub use actingcommand_contract::{MAX_SIGNATURE_PAGE_ROWS, SignaturePageRequest};
use actingcommand_ledger::{
    GlobalLedger, GlobalLedgerCorruptTail, GlobalLedgerError, GlobalLedgerEvidence,
    GlobalLedgerEvidenceConfig, GlobalLedgerRangeRequest, GlobalLedgerRepairRecord,
    GlobalLedgerStorageSnapshot, GlobalLedgerWriterMetadataObservation, LedgerIoKind,
    LedgerRetentionUnchecked, PerformanceLedgerSample, PerformanceProcessOwnership,
    PerformanceProcessSummary, PersistedEvent,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};

mod bindings;
mod codes;
mod frames;
mod input_pairing;
mod material;
mod runtime_facts;
mod signatures;
mod task_records;
mod views;
mod whole_read;
pub use bindings::{InstanceBinding, InstanceBindings, instance_bindings};
pub use codes::{ForensicsCode, ForensicsLocation};
pub use frames::{
    ClearedFolderReport, ErrorPointFramesReport, ForensicFramesRequest, FrameClassFilter,
    FrameClassTotals, FrameCount, FrameErrorPointReport, FramePathReport, FrameSwitchesReport,
    FrameTotals, FramesReport, KEPT_FOLDER_CLEARED_FACT_KEY, KeptFolderReport, LocalDate,
    NonFrameTotals, list_frames,
};
// Workflow #392 DA-2b-R: an effect intent's input as the product sent it, by its run's records.
pub use input_pairing::{SentInput, input_as_sent};
pub use material::{
    ForensicMaterialCompleteResult, ForensicMaterialPhase, ForensicMaterialRequest,
    read_material_complete, read_material_to, read_material_to_per_phase,
};
pub use runtime_facts::{
    ForensicFactsPhase, ForensicRuntimeFactsResult, ForensicRuntimeFactsUnavailable,
    runtime_facts_at, runtime_facts_at_per_phase,
};
pub use signatures::{
    ForensicSignatureRequest, SignatureReplayReport, replay_signatures_read_only,
};
pub use task_records::{TaskDiagnosticGap, TaskDiagnosticPage, TaskRecordsRequest};
pub use views::{ForensicViewOptions, ForensicViewRequest, run_views};
pub use whole_read::WholeLedgerRead;

pub const MAX_FORENSIC_EVENTS: usize = 1_024;
pub const MAX_FORENSIC_REPAIRS: usize = 1_024;
pub const MAX_STABILITY_ARTIFACT_BYTES: u64 = 16 * 1_024;
const STABILITY_SCHEMA: &str = "actingcommand.runtime.contained-task-stability-comparison.v1";
const STABILITY_SCHEMA_PREFIX: &str = "actingcommand.runtime.contained-task-stability-comparison.";
pub const EVIDENCE_ARCHIVE_VERIFIER: &str = "actingcommand_artifact_store::verify_evidence_archive";
const MAX_REQUEST_ID_BYTES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForensicCommand {
    Open,
    Events,
    Chain { request_id: String },
    Tail,
    Repairs,
    Export,
    Performance,
    Stability,
    TaskEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForensicReplayRequest {
    zip_path: PathBuf,
    expected_sha256: String,
}

impl ForensicReplayRequest {
    pub fn new(zip_path: impl AsRef<Path>, expected_sha256: impl Into<String>) -> Self {
        Self {
            zip_path: zip_path.as_ref().to_path_buf(),
            expected_sha256: expected_sha256.into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ForensicEventFilter {
    pub origin_module: Option<String>,
    /// The typed diagnostic code the caller parsed from its token (ledger revision 3,
    /// Workflow #378 A3); it travels to the query as the typed value.
    pub diagnostic_code: Option<DiagnosticCode>,
    pub severity: Option<String>,
    pub correlation_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exclude_event_types: Vec<String>,
}

impl ForensicEventFilter {
    pub fn new(
        origin_module: Option<String>,
        diagnostic_code: Option<DiagnosticCode>,
        severity: Option<String>,
        correlation_id: Option<String>,
    ) -> ForensicResult<Self> {
        let filter = Self {
            origin_module,
            diagnostic_code,
            severity,
            correlation_id,
            exclude_event_types: Vec::new(),
        };
        filter.query()?;
        Ok(filter)
    }

    /// Replaces the excluded wire event types; the typed query validates the set.
    pub fn with_exclude_event_types(mut self, event_types: Vec<String>) -> ForensicResult<Self> {
        self.exclude_event_types = event_types;
        self.query()?;
        Ok(self)
    }

    fn query(&self) -> ForensicResult<EventQuery> {
        let mut query: EventQuery = serde_json::from_value(json!({
            "origin_module": self.origin_module,
            "minimum_severity": self.severity,
            "maximum_severity": self.severity,
            "correlation_id": self.correlation_id,
            "exclude_event_types": self.exclude_event_types,
        }))
        .map_err(|_| {
            ForensicError::new(
                ForensicsCode::InvalidEventFilter.code(),
                ForensicsLocation::ValidateEventFilter.location(),
                "event filter contains an unknown enum or invalid token",
            )
        })?;
        query.diagnostic_code = self.diagnostic_code;
        query.validate().map_err(|error| {
            ForensicError::new(
                error.code(),
                ForensicsLocation::ValidateEventFilter.location(),
                "event filter violates the typed query rules",
            )
        })?;
        Ok(query)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForensicEventsRequest {
    filter: ForensicEventFilter,
    after_sequence: u64,
    through_sequence: Option<u64>,
    limit: usize,
}

impl ForensicEventsRequest {
    pub fn new(
        filter: ForensicEventFilter,
        after_sequence: u64,
        through_sequence: Option<u64>,
        limit: usize,
    ) -> ForensicResult<Self> {
        if limit == 0
            || limit > MAX_FORENSIC_EVENTS
            || through_sequence.is_some_and(|through| after_sequence > through)
        {
            return Err(ForensicError::new(
                ForensicsCode::InvalidEventPage.code(),
                ForensicsLocation::ValidateEventPage.location(),
                "event page limit or sequence boundary is invalid",
            ));
        }
        Ok(Self {
            filter,
            after_sequence,
            through_sequence,
            limit,
        })
    }
}

impl Default for ForensicEventsRequest {
    fn default() -> Self {
        Self {
            filter: ForensicEventFilter::default(),
            after_sequence: 0,
            through_sequence: None,
            limit: MAX_FORENSIC_EVENTS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForensicRequest {
    pub state_root: PathBuf,
    pub command: ForensicCommand,
    events: ForensicEventsRequest,
    task_records: TaskRecordsRequest,
    /// #285 S2: what a command that reads the whole ledger may read; `events` and `export
    /// --performance` read only their range and do not ask.
    whole_ledger: WholeLedgerRead,
}

impl ForensicRequest {
    pub fn new(state_root: impl AsRef<Path>, command: ForensicCommand) -> Self {
        Self {
            state_root: state_root.as_ref().to_path_buf(),
            command,
            events: ForensicEventsRequest::default(),
            task_records: TaskRecordsRequest::default(),
            whole_ledger: WholeLedgerRead::default(),
        }
    }

    pub fn events(state_root: impl AsRef<Path>, events: ForensicEventsRequest) -> Self {
        Self {
            events,
            ..Self::new(state_root, ForensicCommand::Events)
        }
    }

    pub fn performance(state_root: impl AsRef<Path>, events: ForensicEventsRequest) -> Self {
        Self {
            events,
            ..Self::new(state_root, ForensicCommand::Performance)
        }
    }

    pub fn stability(state_root: impl AsRef<Path>, events: ForensicEventsRequest) -> Self {
        Self {
            events,
            ..Self::new(state_root, ForensicCommand::Stability)
        }
    }

    pub fn task_evidence(state_root: impl AsRef<Path>, events: ForensicEventsRequest) -> Self {
        Self {
            events,
            ..Self::new(state_root, ForensicCommand::TaskEvidence)
        }
    }

    /// #285 S2: this request with `whole_ledger` in place of the default limit.
    pub fn with_whole_ledger_read(mut self, whole_ledger: WholeLedgerRead) -> Self {
        self.whole_ledger = whole_ledger;
        self
    }

    pub fn with_task_records(mut self, records: TaskRecordsRequest) -> ForensicResult<Self> {
        if self.command != ForensicCommand::TaskEvidence
            || records.limit == 0
            || records.limit > actingcommand_contract::MAX_TASK_DIAGNOSTIC_PAGE_RECORDS
        {
            return Err(ForensicError::new(
                ForensicsCode::InvalidTaskRecordPage.code(),
                ForensicsLocation::TaskEvidence.location(),
                "invalid task record pagination",
            ));
        }
        self.task_records = records;
        Ok(self)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "command", content = "data", rename_all = "snake_case")]
pub enum ForensicReport {
    MaterialRead(Box<actingcommand_contract::RuntimeMaterialReadResult>),
    Facts(Box<ForensicRuntimeFactsResult>),
    Views(Box<actingcommand_contract::RuntimeEventQueryPage>),
    Signatures(Box<SignatureReplayReport>),
    Open(Box<OpenReport>),
    Events(EventsReport),
    Performance(Box<PerformanceReport>),
    Stability(Box<StabilityReport>),
    TaskEvidence(Box<TaskEvidenceReport>),
    Chain(ChainReport),
    Tail(TailReport),
    Repairs(RepairsReport),
    Replay(Box<ReplayReport>),
    Frames(Box<FramesReport>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum WriterObservationReport {
    Absent,
    Readable {
        schema_version: String,
        owner_id: String,
        pid: u32,
        active: bool,
        started_at_unix_ms: u64,
        closed_at_unix_ms: Option<u64>,
    },
    Locked {
        byte_count: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CorruptTailReport {
    /// Why the tail does not parse (ledger revision 3, Workflow #378 A3; was `code`).
    pub outcome: Outcome,
    pub segment_index: u64,
    pub byte_offset: u64,
    pub dangling_byte_count: u64,
    pub tail_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepairReport {
    pub schema_version: String,
    pub repair_id: String,
    pub completed: bool,
    pub segment_index: u64,
    pub original_len: u64,
    pub repaired_len: u64,
    pub tail_sha256: String,
    pub quarantine_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenReport {
    pub storage_backend: &'static str,
    pub read_complete: bool,
    pub storage_snapshot: Option<Box<GlobalLedgerStorageSnapshot>>,
    pub latest_sequence: u64,
    pub event_count: usize,
    /// `None` (JSON `null`): an SQLite metadata command did not read artifact material.
    pub artifact_material_complete: Option<bool>,
    pub listed_through_segment: Option<u64>,
    pub writer: WriterObservationReport,
    pub repair_count: Option<usize>,
    pub corrupt_tail: Option<CorruptTailReport>,
    /// Workflow #285 R2 (since 0.12.206, `contracts/ledger-observer.md` §11.12): of how many segments
    /// of records the row that says which are reclaimed cannot be trusted; left out when of none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reclaimed_unreadable_segments: Option<u64>,
    /// Workflow #285 R2 (since 0.12.206): why the opening did not check the retention records against
    /// the earlier records they go by; left out when it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retention_unchecked: Option<LedgerRetentionUnchecked>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EventsReport {
    pub filter: ForensicEventFilter,
    pub after_sequence: u64,
    pub through_sequence: u64,
    pub limit: usize,
    pub events: Vec<PersistedEvent>,
    pub artifact_evictions: Vec<actingcommand_contract::ArtifactEvictionProof>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_after_sequence: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskEvidenceRelation {
    pub state: &'static str,
    pub source_sequences: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskFrameEvidence {
    pub frame_id: Option<FrameId>,
    pub capture: TaskEvidenceRelation,
    pub png: TaskEvidenceRelation,
    pub artifacts: Vec<ProjectedArtifactReference>,
    pub capture_summary: TaskEvidenceRelation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskInputEvidence {
    pub intent_sequence: u64,
    pub physical_action_id: Option<ActionId>,
    pub intent: actingcommand_contract::InputIntentPayload,
    pub source_step: TaskEvidenceRelation,
    pub outcome: TaskEvidenceRelation,
    pub before_frame: TaskFrameEvidence,
    pub after_capture: TaskEvidenceRelation,
    pub after_frame: TaskFrameEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskStepEvidence {
    pub effect_intent_sequence: u64,
    pub physical_inputs: TaskEvidenceRelation,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TaskEvidenceReport {
    pub page: EventsReport,
    pub inputs: Vec<TaskInputEvidence>,
    pub steps: Vec<TaskStepEvidence>,
    pub window_complete: bool,
    pub corrupt_tail: Option<CorruptTailReport>,
    pub failures: Vec<StabilityFailure>,
    /// Workflow #375 R5b: artifacts whose file does not exist (a frame deleted by hand, say),
    /// one entry per artifact. On an SQLite root they are listed here, not as failures.
    pub material_missing: Vec<ProjectedArtifactReference>,
    pub gaps: Vec<&'static str>,
    pub diagnostics: Vec<TaskDiagnosticPage>,
    pub diagnostic_gaps: Vec<TaskDiagnosticGap>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PerformanceReport {
    pub after_sequence: u64,
    pub through_sequence: u64,
    pub limit: usize,
    pub snapshot_latest_sequence: u64,
    pub scanned_event_count: usize,
    pub scanned_through_sequence: u64,
    pub stutter_count: usize,
    pub clock_jump_count: usize,
    pub summary_count: usize,
    pub rows: Vec<PerformanceRow>,
    pub next_after_sequence: Option<u64>,
    pub has_more: bool,
    pub window_complete: bool,
    pub corrupt_tail: Option<CorruptTailReport>,
    pub gaps: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StabilityReport {
    pub after_sequence: u64,
    pub through_sequence: u64,
    pub limit: usize,
    pub artifact_byte_limit: u64,
    pub snapshot_latest_sequence: u64,
    pub scanned_event_count: usize,
    pub scanned_through_sequence: u64,
    pub scanned_diagnostic_count: usize,
    pub matched_count: usize,
    pub rows: Vec<StabilityRow>,
    pub failures: Vec<StabilityFailure>,
    /// Workflow #375 R5b: artifacts whose file does not exist, one entry per artifact; on an
    /// SQLite root they are listed here, not as failures.
    pub material_missing: Vec<ProjectedArtifactReference>,
    pub next_after_sequence: Option<u64>,
    pub has_more: bool,
    pub window_complete: bool,
    pub corrupt_tail: Option<CorruptTailReport>,
    pub gaps: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StabilityRow {
    pub event: PersistedEvent,
    pub artifact: ProjectedArtifactReference,
    pub comparison: StabilityComparison,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StabilityFailure {
    // Snapshot verification may fail before the source event is admitted.
    pub source_sequence: Option<u64>,
    pub artifact: ProjectedArtifactReference,
    /// The failure: the relayed store or forensic code with its `operation` (ledger revision 3,
    /// Workflow #378 A3; was `code` and `operation`).
    pub outcome: Outcome,
}

/// Read-side representation of the existing v1 artifact, without derived values. The kernel's
/// stop reason is its outcome (ledger revision 3, Workflow #378 A3; the artifact's
/// `terminal_reason`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StabilityComparison {
    pub schema_version: String,
    pub task_id: TaskId,
    pub run_id: RunId,
    pub action_id: ActionId,
    pub step_index: u32,
    pub operation_label: String,
    pub previous_frame_id: FrameId,
    pub current_frame_id: FrameId,
    pub region: StabilityRegion,
    pub comparison_mode: String,
    pub comparison_parameters: serde_json::Map<String, serde_json::Value>,
    pub result: String,
    pub prior_consecutive_unchanged: u32,
    pub new_consecutive_unchanged: u32,
    pub consecutive_unchanged_threshold: u32,
    #[serde(default)]
    pub max_steps: Option<u32>,
    pub outcome: Option<Outcome>,
}

/// The v1 stability artifact exactly as the execution kernel writes it: its stop reason is
/// present (`null` while the run goes on) and spells the code that stopped the run.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StabilityArtifact {
    schema_version: String,
    task_id: TaskId,
    run_id: RunId,
    action_id: ActionId,
    step_index: u32,
    operation_label: String,
    previous_frame_id: FrameId,
    current_frame_id: FrameId,
    region: StabilityRegion,
    comparison_mode: String,
    comparison_parameters: serde_json::Map<String, serde_json::Value>,
    result: String,
    prior_consecutive_unchanged: u32,
    new_consecutive_unchanged: u32,
    consecutive_unchanged_threshold: u32,
    #[serde(default)]
    max_steps: Option<u32>,
    #[serde(deserialize_with = "Option::<StabilityStop>::deserialize")]
    terminal_reason: Option<StabilityStop>,
}

/// The two stop reasons of the v1 artifact, spelled as their shared codes.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StabilityStop {
    ConsecutiveUnchangedThresholdReached,
    MaxStepsReached,
}

impl StabilityStop {
    fn outcome(self) -> Outcome {
        Outcome::new(match self {
            Self::ConsecutiveUnchangedThresholdReached => {
                SharedCode::ConsecutiveUnchangedThresholdReached
            }
            Self::MaxStepsReached => SharedCode::MaxStepsReached,
        })
    }
}

impl StabilityArtifact {
    fn into_comparison(self) -> StabilityComparison {
        StabilityComparison {
            schema_version: self.schema_version,
            task_id: self.task_id,
            run_id: self.run_id,
            action_id: self.action_id,
            step_index: self.step_index,
            operation_label: self.operation_label,
            previous_frame_id: self.previous_frame_id,
            current_frame_id: self.current_frame_id,
            region: self.region,
            comparison_mode: self.comparison_mode,
            comparison_parameters: self.comparison_parameters,
            result: self.result,
            prior_consecutive_unchanged: self.prior_consecutive_unchanged,
            new_consecutive_unchanged: self.new_consecutive_unchanged,
            consecutive_unchanged_threshold: self.consecutive_unchanged_threshold,
            max_steps: self.max_steps,
            outcome: self.terminal_reason.map(StabilityStop::outcome),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StabilityRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PerformanceRow {
    pub event: PersistedEvent,
    pub observation: PerformanceObservation,
    pub thread_identity: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PerformanceObservation {
    ResourceSample {
        sampled_at_unix_ms: u64,
        ledger_commits: Option<PerformanceLedgerSample>,
        foreground: Option<PerformanceProcessMemory>,
        owned_processes: Vec<PerformanceProcessMemory>,
        third_party_high_load: Vec<PerformanceProcessMemory>,
    },
    Stutter {
        frame_gap_ms: u64,
        capture_latency_ms: Option<u64>,
        recognition_latency_ms: Option<u64>,
        action_effect_latency_ms: Option<u64>,
    },
    ClockJump {
        magnitude_ms: Option<i64>,
        instance_id: Option<String>,
        host_responsiveness_basis_points: Option<u16>,
        third_party_pressure_basis_points: Option<u16>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PerformanceProcessMemory {
    pub pid: u32,
    pub process_name: String,
    pub ownership: PerformanceProcessOwnership,
    pub process_created_at_windows_100ns: Option<u64>,
    pub working_set_bytes: u64,
    pub peak_working_set_bytes: Option<u64>,
}

impl From<&PerformanceProcessSummary> for PerformanceProcessMemory {
    fn from(value: &PerformanceProcessSummary) -> Self {
        Self {
            pid: value.pid,
            process_name: value.process_name.clone(),
            ownership: value.ownership,
            process_created_at_windows_100ns: value.process_created_at_windows_100ns,
            working_set_bytes: value.working_set_bytes,
            peak_working_set_bytes: value.peak_working_set_bytes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChainReport {
    pub request_id: String,
    pub through_sequence: u64,
    pub limit: usize,
    pub events: Vec<PersistedEvent>,
    pub artifact_evictions: Vec<actingcommand_contract::ArtifactEvictionProof>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TailReport {
    pub storage_backend: &'static str,
    pub physical_observation_applicable: bool,
    pub corrupt_tail: Option<CorruptTailReport>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepairsReport {
    pub storage_backend: &'static str,
    pub limit: usize,
    pub repairs: Option<Vec<RepairReport>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReplayReport {
    pub verifier: &'static str,
    pub zip_byte_count: u64,
    pub zip_sha256: String,
    pub manifest_sha256: String,
    pub manifest: EvidenceManifest,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ForensicOutput {
    Machine(ForensicReport),
    Human(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForensicError {
    code: &'static str,
    operation: &'static str,
    detail: String,
    io_kind: Option<LedgerIoKind>,
}

impl ForensicError {
    /// A forensic failure with a registered code and location.
    fn new(code: Code, operation: Location, detail: impl Into<String>) -> Self {
        Self::relayed(code.as_str(), operation.as_str(), detail)
    }

    /// A failure that relays a ledger or artifact store error's code and operation. They stay
    /// spelled as they came: those errors carry strings until slice A2b types the runtime
    /// host's codes that fill them (Workflow #378).
    fn relayed(code: &'static str, operation: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            operation,
            detail: detail.into(),
            io_kind: None,
        }
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn operation(&self) -> &'static str {
        self.operation
    }

    /// This failure as an outcome (ledger revision 3, Workflow #378 A3): its relayed code, with
    /// its `operation` when the catalog lists the spelling.
    pub fn outcome(&self) -> Outcome {
        let outcome = Outcome::relayed(self.code);
        match Location::relayed(self.operation) {
            Some(location) => outcome.operation(location),
            None => outcome,
        }
    }

    /// Kind of the `std::io::Error` behind a ledger failure, if any.
    pub fn io_kind(&self) -> Option<LedgerIoKind> {
        self.io_kind
    }
}

impl fmt::Display for ForensicError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} during {}: {}",
            self.code, self.operation, self.detail
        )
    }
}

impl Error for ForensicError {}

pub type ForensicResult<T> = Result<T, ForensicError>;

pub fn run(request: ForensicRequest) -> ForensicResult<ForensicOutput> {
    if request.state_root.as_os_str().is_empty() {
        return Err(ForensicError::new(
            ForensicsCode::InvalidStateRoot.code(),
            ForensicsLocation::ValidateForensicRequest.location(),
            "state root is empty",
        ));
    }
    if let ForensicCommand::Chain { request_id } = &request.command
        && (request_id.is_empty() || request_id.len() > MAX_REQUEST_ID_BYTES)
    {
        return Err(ForensicError::new(
            ForensicsCode::InvalidRequestId.code(),
            ForensicsLocation::ValidateForensicRequest.location(),
            "request id is empty or exceeds the bounded length",
        ));
    }

    // Workflow #411 A4: on an SQLite root `events` and `export --performance` read only their
    // range (`GlobalLedger::open_range`); a segment root is read whole below, as before.
    match request.command {
        ForensicCommand::Events => {
            if let Some(report) = events_range_report(&request.state_root, &request.events)? {
                return Ok(ForensicOutput::Machine(ForensicReport::Events(report)));
            }
        }
        ForensicCommand::Performance => {
            if let Some(report) = performance_range_report(&request.state_root, &request.events)? {
                return Ok(ForensicOutput::Machine(ForensicReport::Performance(
                    Box::new(report),
                )));
            }
        }
        // #285 S2: every other command reads the whole ledger, a large one only when asked to.
        _ => request.whole_ledger.admit(&request.state_root)?,
    }

    let artifact_root = request.state_root.clone();
    let stability = request.command == ForensicCommand::Stability;
    let export = request.command == ForensicCommand::Export;
    let task_evidence = request.command == ForensicCommand::TaskEvidence;
    let material = stability || export || task_evidence;
    let config = GlobalLedgerEvidenceConfig::new(&request.state_root);
    // Each failed artifact with its store error.
    let mut opening_failures: Vec<(ProjectedArtifactReference, ArtifactStoreError)> = Vec::new();
    let snapshot = GlobalLedger::open_evidence(
        if material {
            config.sqlite_material_per_artifact()
        } else {
            config.sqlite_material_not_read()
        },
        |reference| {
            let verified = if stability && reference.kind == ArtifactKind::DiagnosticJson {
                // Workflow #375 R5b: a file that does not exist keeps its native NotFound, so
                // it is listed as `material_missing` instead of a task-stream failure.
                // Any other open result is reported by the reads below, as before.
                let present = match open_projected_stream(&artifact_root, reference) {
                    Err(error) if error.is_material_missing() => Err(error),
                    _ => Ok(()),
                };
                let size = present.and_then(|()| {
                    match task_records::is_task_stream(&artifact_root, reference) {
                        Ok(true) => Ok(()),
                        Ok(false) => check_diagnostic_artifact_size(
                            &artifact_root,
                            reference,
                            MAX_STABILITY_ARTIFACT_BYTES,
                        ),
                        Err(error) => Err(ArtifactStoreError::fatal(
                            error.code(),
                            error.operation(),
                            error.to_string(),
                        )),
                    }
                });
                size.and_then(|()| verify_projected_read_only(&artifact_root, reference))
            } else {
                verify_projected_read_only(&artifact_root, reference)
            };
            match verified {
                Ok(verified) => Some(verified),
                Err(error) => {
                    if stability || export || task_evidence {
                        opening_failures.push((reference.clone(), error));
                    }
                    None
                }
            }
        },
    )
    .map_err(map_ledger_error)?;
    // Workflow #375 R5b: on an SQLite root an artifact whose file does not exist is listed
    // once as `material_missing`, not as a failure; a Segment root keeps its behavior.
    let mut failed_artifacts = Vec::new();
    let mut material_missing: Vec<ProjectedArtifactReference> = Vec::new();
    for (artifact, error) in opening_failures {
        if error.is_material_missing() && snapshot.segment().is_none() {
            if !material_missing
                .iter()
                .any(|known| known.artifact_id == artifact.artifact_id)
            {
                material_missing.push(artifact);
            }
        } else {
            failed_artifacts.push((artifact, map_artifact_store_error(error)));
        }
    }

    if export && let Some((_, failure)) = failed_artifacts.first() {
        let mut detail = format!(
            "{} artifact(s) failed material verification; raw content withheld: ",
            failed_artifacts.len()
        );
        for (index, (artifact, failed)) in failed_artifacts.iter().take(64).enumerate() {
            let id = serde_json::to_value(artifact.artifact_id).map_err(serialization_error)?;
            let id = id.as_str().map_or_else(|| id.to_string(), str::to_owned);
            if index > 0 {
                detail.push_str(", ");
            }
            detail.push_str(&format!("{id}={}", failed.code()));
        }
        if failed_artifacts.len() > 64 {
            detail.push_str(&format!(" … and {} more", failed_artifacts.len() - 64));
        }
        return Err(ForensicError::relayed(
            failure.code(),
            failure.operation(),
            detail,
        ));
    }
    let artifact_failures = failed_artifacts
        .into_iter()
        .map(|(artifact, error)| StabilityFailure {
            source_sequence: None,
            artifact,
            outcome: error.outcome(),
        })
        .collect::<Vec<_>>();

    match request.command {
        ForensicCommand::Open => Ok(ForensicOutput::Machine(ForensicReport::Open(Box::new(
            open_report(&snapshot),
        )))),
        ForensicCommand::Events => Ok(ForensicOutput::Machine(ForensicReport::Events(
            events_report(&snapshot, request.events)?,
        ))),
        ForensicCommand::Performance => Ok(ForensicOutput::Machine(ForensicReport::Performance(
            Box::new(performance_report(&snapshot, request.events)?),
        ))),
        ForensicCommand::Stability => Ok(ForensicOutput::Machine(ForensicReport::Stability(
            Box::new(stability_report(
                &snapshot,
                &artifact_root,
                request.events,
                artifact_failures,
                material_missing,
            )?),
        ))),
        ForensicCommand::TaskEvidence => {
            let mut report = task_evidence_report(
                &snapshot,
                request.events,
                artifact_failures,
                material_missing,
            )?;
            task_records::expand(&artifact_root, &request.task_records, &mut report)?;
            Ok(ForensicOutput::Machine(ForensicReport::TaskEvidence(
                Box::new(report),
            )))
        }
        ForensicCommand::Chain { request_id } => {
            let query =
                serde_json::from_value(json!({ "request_id": request_id })).map_err(query_error)?;
            let through_sequence = snapshot.latest_sequence();
            let events = snapshot
                .query_page(&query, 0, through_sequence, MAX_FORENSIC_EVENTS)
                .map_err(map_ledger_error)?;
            Ok(ForensicOutput::Machine(ForensicReport::Chain(
                ChainReport {
                    request_id,
                    through_sequence,
                    limit: MAX_FORENSIC_EVENTS,
                    artifact_evictions: eviction_proofs(&events),
                    events,
                },
            )))
        }
        ForensicCommand::Tail => Ok(ForensicOutput::Machine(ForensicReport::Tail(TailReport {
            storage_backend: snapshot.backend(),
            physical_observation_applicable: snapshot.segment().is_some(),
            corrupt_tail: snapshot.corrupt_tail().map(corrupt_tail_report),
        }))),
        ForensicCommand::Repairs => Ok(ForensicOutput::Machine(ForensicReport::Repairs(
            RepairsReport {
                storage_backend: snapshot.backend(),
                limit: MAX_FORENSIC_REPAIRS,
                repairs: repair_reports(&snapshot),
            },
        ))),
        ForensicCommand::Export => Ok(ForensicOutput::Human(render_export(
            &snapshot,
            &artifact_root,
            &material_missing,
        )?)),
    }
}

/// Reads an already opened evidence snapshot with the Runtime page contract.
/// Opening/validating the source remains the ledger owner's responsibility.
pub fn query_view_page(
    snapshot: &actingcommand_ledger::GlobalLedgerMetadata,
    query: &EventQuery,
    profile: actingcommand_contract::ProjectionProfile,
    page: &actingcommand_contract::RuntimeEventQueryPageRequest,
) -> ForensicResult<actingcommand_contract::RuntimeEventQueryPage> {
    snapshot
        .project_view_page(query, profile, page)
        .map_err(map_ledger_error)
}

pub fn replay(request: ForensicReplayRequest) -> ForensicResult<ForensicOutput> {
    if request.zip_path.as_os_str().is_empty() {
        return Err(ForensicError::new(
            ForensicsCode::InvalidEvidenceArchivePath.code(),
            ForensicsLocation::ValidateForensicReplay.location(),
            "evidence archive path is empty",
        ));
    }
    let verification = verify_evidence_archive(&request.zip_path, &request.expected_sha256)
        .map_err(map_artifact_store_error)?;
    Ok(ForensicOutput::Machine(ForensicReport::Replay(Box::new(
        ReplayReport {
            verifier: EVIDENCE_ARCHIVE_VERIFIER,
            zip_byte_count: verification.zip_byte_count,
            zip_sha256: verification.zip_sha256,
            manifest_sha256: verification.manifest_sha256,
            manifest: verification.manifest,
        },
    ))))
}

fn task_evidence_report(
    snapshot: &GlobalLedgerEvidence,
    request: ForensicEventsRequest,
    failures: Vec<StabilityFailure>,
    material_missing: Vec<ProjectedArtifactReference>,
) -> ForensicResult<TaskEvidenceReport> {
    use actingcommand_contract::{EventPayload, InputPayload, TaskPayload, TaskSemanticFact};
    if request.filter != ForensicEventFilter::default() {
        return Err(ForensicError::new(
            ForensicsCode::InvalidEventPage.code(),
            ForensicsLocation::TaskEvidence.location(),
            "task evidence accepts only sequence page bounds",
        ));
    }
    let page = events_report(snapshot, request)?;
    let limited = page.after_sequence != 0
        || page.next_after_sequence.is_some()
        || page.through_sequence != snapshot.latest_sequence()
        || !snapshot.read_complete()
        || snapshot.corrupt_tail().is_some();
    let events = &page.events;
    // Workflow #392 DA-3 fix 2: the run's geometry record that names its map is looked up in the
    // whole snapshot, backwards from the effect intent, not only in this page.
    let display_maps = input_pairing::RunDisplayMaps::new(snapshot.events(), page.after_sequence);
    let presses = press_requests(snapshot.events());
    let mut inputs = Vec::new();
    let mut steps = Vec::new();
    let mut gaps = std::collections::BTreeSet::new();
    for event in events {
        if let EventPayload::Input(InputPayload::Intent(intent)) = event.payload() {
            let physical = event.links().action_id().copied();
            let provenance = intent.provenance();
            let step_id = provenance.and_then(|value| value.source_step_action_id);
            let before = provenance.and_then(|value| value.before_frame_id);
            // Workflow #308 SEL-L4b (M-357b D34): one step action may hold several effect intents
            // (a scan's moves, a multi select's taps), each linked to the frame it was sampled
            // on; an input's intent is the one linked to the input's own `before_frame_id`, so
            // the step's intents are narrowed by that frame before the pairing is judged unique.
            // Workflow #392 DA-3 fix 1: the effect intent's input (base pixels) and the input's
            // (device pixels) are compared in the device's, through the product's conversion
            // under the run's map; under the plain identity byte for byte, as before.
            let source_step = if let Some(step_id) = step_id {
                task_evidence_relation(
                    event,
                    events
                        .iter()
                        .filter(|candidate| {
                            candidate.event_type() == EventType::TaskEffectIntent
                                && candidate.links().action_id() == Some(&step_id)
                                && candidate.links().frame_id().copied() == before
                        })
                        .collect(),
                    limited,
                    true,
                    |candidate| {
                        candidate.sequence() < event.sequence()
                            && matches!(candidate.payload(), EventPayload::Task(TaskPayload::Semantic(payload))
                            if matches!(payload.fact(), TaskSemanticFact::EffectIntent { action, frame_extent, .. }
                                if provenance.is_some_and(|value| input_pairing::sent_as_recorded(
                                    &value.input_action,
                                    action,
                                    payload.sampling(),
                                    *frame_extent,
                                    display_maps.in_effect(candidate),
                                ))))
                    },
                )
            } else {
                TaskEvidenceRelation {
                    state: "not_recorded",
                    source_sequences: Vec::new(),
                }
            };
            let outcome = task_evidence_relation(
                event,
                events
                    .iter()
                    .filter(|candidate| {
                        physical.is_some()
                            && candidate.links().action_id().copied() == physical
                            && matches!(
                                candidate.event_type(),
                                EventType::InputCommitted | EventType::InputFailed
                            )
                    })
                    .collect(),
                limited,
                true,
                |candidate| {
                    candidate.sequence() > event.sequence()
                        && candidate.payload().action() == intent.action()
                },
            );
            let after_candidates = events
                .iter()
                .filter(|candidate| {
                    physical.is_some()
                        && candidate.event_type() == EventType::CaptureRequested
                        && candidate.links().action_id().copied() == physical
                })
                .collect::<Vec<_>>();
            let mut after_capture = task_evidence_relation(
                event,
                after_candidates.clone(),
                limited,
                true,
                |candidate| {
                    candidate.sequence() > event.sequence()
                        && outcome.state == "linked"
                        && outcome.source_sequences[0] < candidate.sequence()
                        && events.iter().any(|outcome_event| {
                            outcome_event.sequence() == outcome.source_sequences[0]
                                && outcome_event.event_type() == EventType::InputCommitted
                        })
                },
            );
            if after_candidates.is_empty()
                && let Some(told) = physical.and_then(|action| told_without_picture(events, action))
            {
                after_capture = TaskEvidenceRelation {
                    state: "not_produced",
                    source_sequences: vec![told.sequence()],
                };
            }
            let after = if after_capture.state == "linked" {
                after_candidates[0].links().frame_id().copied()
            } else {
                None
            };
            let before_frame = task_frame_evidence(events, event, before, limited, true, &presses);
            let after_frame = task_frame_evidence(events, event, after, limited, false, &presses);
            if provenance.is_none() {
                gaps.insert("provenance_not_recorded");
            }
            for relation in [
                &source_step,
                &outcome,
                &before_frame.capture,
                &before_frame.png,
                &before_frame.capture_summary,
                &after_capture,
                &after_frame.capture,
                &after_frame.png,
                &after_frame.capture_summary,
            ] {
                if matches!(
                    relation.state,
                    "missing" | "identity_conflict" | "ambiguous" | "source_mismatch"
                ) {
                    gaps.insert(relation.state);
                }
            }
            inputs.push(TaskInputEvidence {
                intent_sequence: event.sequence(),
                physical_action_id: physical,
                intent: intent.clone(),
                source_step,
                outcome,
                before_frame,
                after_capture,
                after_frame,
            });
        }
        if event.event_type() == EventType::TaskEffectIntent {
            // Workflow #308 SEL-L4b (M-357b D34): only the inputs sampled on this intent's frame
            // are its own.
            let physical_inputs = task_evidence_relation(
                event,
                events.iter().filter(|candidate| {
                    matches!(candidate.payload(), EventPayload::Input(InputPayload::Intent(intent))
                        if intent.provenance().is_some_and(|value| value.source_step_action_id.is_some()
                            && value.source_step_action_id.as_ref() == event.links().action_id()
                            && value.before_frame_id == event.links().frame_id().copied()))
                }).collect(),
                limited, false,
                |candidate| candidate.sequence() > event.sequence(),
            );
            if matches!(
                physical_inputs.state,
                "missing" | "identity_conflict" | "source_mismatch"
            ) {
                gaps.insert(physical_inputs.state);
            }
            steps.push(TaskStepEvidence {
                effect_intent_sequence: event.sequence(),
                physical_inputs,
            });
        }
    }
    let corrupt_tail = snapshot.corrupt_tail().map(corrupt_tail_report);
    if corrupt_tail.is_some() {
        gaps.insert("corrupt_tail");
    }
    if !snapshot.read_complete() {
        gaps.insert("storage_read_incomplete");
    }
    if page.through_sequence > snapshot.latest_sequence() {
        gaps.insert("through_sequence_unavailable");
    }
    if !failures.is_empty() {
        gaps.insert("artifact_unverifiable");
    }
    Ok(TaskEvidenceReport {
        window_complete: !limited && gaps.is_empty(),
        page,
        inputs,
        steps,
        corrupt_tail,
        failures,
        material_missing,
        gaps: gaps.into_iter().collect(),
        diagnostics: Vec::new(),
        diagnostic_gaps: Vec::new(),
    })
}

fn task_evidence_relation(
    source: &PersistedEvent,
    candidates: Vec<&PersistedEvent>,
    limited: bool,
    unique: bool,
    consistent: impl Fn(&PersistedEvent) -> bool,
) -> TaskEvidenceRelation {
    let state = if candidates.is_empty() {
        if limited {
            "outside_window_or_missing"
        } else {
            "missing"
        }
    } else if candidates.iter().any(|candidate| {
        let left = source.links();
        let right = candidate.links();
        left.request_id().is_none()
            || left.correlation_id().is_none()
            || left.instance_id().is_none()
            || left.lease_id().is_none()
            || left.request_id() != right.request_id()
            || left.correlation_id() != right.correlation_id()
            || left.instance_id() != right.instance_id()
            || left.lease_id() != right.lease_id()
            || left.task_id() != right.task_id()
            || left.run_id() != right.run_id()
    }) {
        "identity_conflict"
    } else if unique && candidates.len() != 1 {
        "ambiguous"
    } else if candidates.iter().any(|candidate| !consistent(candidate)) {
        "source_mismatch"
    } else {
        "linked"
    };
    TaskEvidenceRelation {
        state,
        source_sequences: candidates.iter().map(|event| event.sequence()).collect(),
    }
}

/// Since 0.12.206: the requests of the presses made on a window's live video, over the whole snapshot
/// and not only the page being judged: a picture of a press can be stored under the request of an
/// earlier press. Such a press is told by the record of what it was made on, known by the value that
/// says what became of its picture. An input of any other kind has none: the picture a tool takes of
/// its own before it presses is no picture of a press, however late it is recorded.
fn press_requests(events: &[PersistedEvent]) -> BTreeSet<RequestId> {
    events
        .iter()
        .filter(|event| {
            event.links().run_id().is_none()
                && event
                    .payload()
                    .outcome()
                    .is_some_and(|outcome| outcome.value("live_view_press_picture").is_some())
        })
        .filter_map(|event| event.links().request_id().copied())
        .collect()
}

/// Since 0.12.206: whether `record` is of a picture stored for a press on a window's video, as far as
/// `input` is concerned: written under a press's own request (`presses`) and no run's, while the
/// lease of `input` held its instance. Such a picture is stored behind the press it is for, and once
/// for every press on its frame: neither its place after the intent nor the other press's request is
/// against it. A capture an input's own request took before the input relates as it did.
fn stored_for_a_press(
    presses: &BTreeSet<RequestId>,
    input: &PersistedEvent,
    record: &PersistedEvent,
) -> bool {
    let (input, record) = (input.links(), record.links());
    input.run_id().is_none()
        && record.run_id().is_none()
        && input.lease_id().is_some()
        && input.lease_id() == record.lease_id()
        && input.instance_id().is_some()
        && input.instance_id() == record.instance_id()
        && record
            .request_id()
            .is_some_and(|request| presses.contains(request))
}

/// Since 0.12.206: the record by which the press `action` on a window's video says that no picture of
/// the screen after it was taken, known by the value that says why.
fn told_without_picture(events: &[PersistedEvent], action: ActionId) -> Option<&PersistedEvent> {
    events.iter().find(|event| {
        event.links().action_id() == Some(&action)
            && event
                .payload()
                .outcome()
                .is_some_and(|outcome| outcome.value("live_view_picture_absence").is_some())
    })
}

/// Since 0.12.206: the relation to the picture `candidates` are the records of, all of them stored
/// for a press: to its one `stored` record, whatever failed before it (a later press on the same
/// frame stores it again), else `failed`. A `limited` page cannot say that no later press did.
fn press_picture_relation(
    candidates: &[&PersistedEvent],
    stored: EventType,
    limited: bool,
) -> TaskEvidenceRelation {
    let kept = candidates
        .iter()
        .filter(|candidate| candidate.event_type() == stored)
        .collect::<Vec<_>>();
    let (state, sources) = match kept.len() {
        0 if limited => ("outside_window_or_missing", candidates.iter().collect()),
        0 => ("failed", candidates.iter().collect()),
        1 => ("linked", kept),
        _ => ("ambiguous", kept),
    };
    TaskEvidenceRelation {
        state,
        source_sequences: sources.iter().map(|event| event.sequence()).collect(),
    }
}

fn task_frame_evidence(
    events: &[PersistedEvent],
    input: &PersistedEvent,
    frame_id: Option<FrameId>,
    limited: bool,
    before: bool,
    presses: &BTreeSet<RequestId>,
) -> TaskFrameEvidence {
    use actingcommand_contract::{CapturePayload, EventPayload};
    let Some(frame) = frame_id else {
        let absent = TaskEvidenceRelation {
            state: "not_recorded",
            source_sequences: Vec::new(),
        };
        return TaskFrameEvidence {
            frame_id,
            capture: absent.clone(),
            png: absent.clone(),
            artifacts: Vec::new(),
            capture_summary: absent,
        };
    };
    let capture_candidates = events
        .iter()
        .filter(|event| {
            event.links().frame_id() == Some(&frame)
                && matches!(
                    event.event_type(),
                    EventType::CaptureCompleted | EventType::CaptureFailed
                )
        })
        .collect::<Vec<_>>();
    let pressed = |candidates: &[&PersistedEvent]| {
        !candidates.is_empty()
            && candidates
                .iter()
                .all(|record| stored_for_a_press(presses, input, record))
    };
    let capture = if pressed(&capture_candidates) {
        press_picture_relation(&capture_candidates, EventType::CaptureCompleted, limited)
    } else {
        let mut capture =
            task_evidence_relation(input, capture_candidates.clone(), limited, true, |event| {
                if before {
                    event.sequence() < input.sequence()
                } else {
                    event.sequence() > input.sequence()
                }
            });
        if capture.state == "linked"
            && capture_candidates[0].event_type() == EventType::CaptureFailed
        {
            capture.state = "failed";
        }
        capture
    };
    let png_candidates = events
        .iter()
        .filter(|event| {
            event.event_type() == EventType::ArtifactVerified
                && event.links().frame_id() == Some(&frame)
                && event.artifacts().iter().any(|artifact| {
                    artifact.kind() == ArtifactKind::CaptureFrame
                        && artifact.producer() == ArtifactProducer::CaptureStore
                })
        })
        .collect::<Vec<_>>();
    let mut png = if pressed(&png_candidates) {
        press_picture_relation(&png_candidates, EventType::ArtifactVerified, limited)
    } else {
        task_evidence_relation(input, png_candidates.clone(), limited, true, |event| {
            (if before {
                event.sequence() < input.sequence()
            } else {
                event.sequence() > input.sequence()
            }) && event
                .artifacts()
                .iter()
                .filter(|artifact| {
                    artifact.kind() == ArtifactKind::CaptureFrame
                        && artifact.producer() == ArtifactProducer::CaptureStore
                })
                .count()
                == 1
                && event.artifacts().iter().all(|artifact| {
                    artifact.frame_id() == Some(&frame)
                        && artifact.run_id() == input.links().run_id()
                        && artifact.correlation_id() == input.links().correlation_id()
                })
        })
    };
    if capture.state == "failed" && png_candidates.is_empty() {
        png.state = "not_produced";
    }
    let artifacts = if png.state == "linked" {
        png_candidates[0]
            .artifacts()
            .iter()
            .filter(|artifact| {
                artifact.kind() == ArtifactKind::CaptureFrame
                    && artifact.producer() == ArtifactProducer::CaptureStore
            })
            .map(|artifact| artifact.project(true))
            .collect()
    } else {
        Vec::new()
    };
    if png.state == "linked"
        && let Some(artifact) = png_candidates[0]
            .artifacts()
            .iter()
            .find(|artifact| artifact.kind() == ArtifactKind::CaptureFrame)
    {
        png.state = match artifact.availability() {
            actingcommand_ledger::ArtifactAvailability::Available(_) => "linked",
            actingcommand_ledger::ArtifactAvailability::Unrecorded => "material_unverified",
            actingcommand_ledger::ArtifactAvailability::Evicted(_) => "evicted",
            actingcommand_ledger::ArtifactAvailability::PendingEviction(_) => "pending_eviction",
            actingcommand_ledger::ArtifactAvailability::FailedEviction(_) => "eviction_failed",
        };
    }
    let mut capture_summary = task_evidence_relation(
        input,
        events.iter().filter(|event| {
            matches!(event.payload(), EventPayload::Capture(CapturePayload::SummaryCommitted(payload))
                if payload.summary().frames().iter().any(|value| value.artifact().frame_id == Some(frame))
                    || payload.summary().pinned().iter().any(|value| value.artifact().is_some_and(|artifact| artifact.frame_id == Some(frame))))
        }).collect(),
        limited, true, |event| event.sequence() > input.sequence(),
    );
    if input.links().run_id().is_none() && capture_summary.source_sequences.is_empty() {
        capture_summary.state = "not_applicable";
    }
    TaskFrameEvidence {
        frame_id,
        capture,
        png,
        artifacts,
        capture_summary,
    }
}

/// Workflow #411 A4: the `events` page of an SQLite root from its range opening: the rows after
/// `after_sequence` through the bound until one more than `limit` match, with the eviction proofs
/// of the page's artifacts. `None` for a segment root, which `run` reads whole.
fn events_range_report(
    state_root: &Path,
    request: &ForensicEventsRequest,
) -> ForensicResult<Option<EventsReport>> {
    let range = GlobalLedger::open_range(
        state_root,
        &GlobalLedgerRangeRequest {
            query: request.filter.query()?,
            after_sequence: request.after_sequence,
            through_sequence: request.through_sequence,
            matches: request.limit + 1,
            eviction_proofs: true,
        },
    )
    .map_err(map_ledger_error)?;
    let Some(range) = range else {
        return Ok(None);
    };
    let through_sequence = request
        .through_sequence
        .unwrap_or_else(|| range.head_sequence());
    check_event_page(request.after_sequence, through_sequence)?;
    Ok(Some(page_report(
        request.clone(),
        through_sequence,
        range.into_events(),
    )))
}

fn check_event_page(after_sequence: u64, through_sequence: u64) -> ForensicResult<()> {
    if after_sequence > through_sequence {
        return Err(ForensicError::new(
            ForensicsCode::InvalidEventPage.code(),
            ForensicsLocation::ValidateEventPage.location(),
            "after sequence exceeds the frozen through sequence",
        ));
    }
    Ok(())
}

fn events_report(
    snapshot: &GlobalLedgerEvidence,
    request: ForensicEventsRequest,
) -> ForensicResult<EventsReport> {
    let through_sequence = request
        .through_sequence
        .unwrap_or_else(|| snapshot.latest_sequence());
    check_event_page(request.after_sequence, through_sequence)?;
    let query = request.filter.query()?;
    let mut events = Vec::with_capacity(request.limit);
    let mut after = request.after_sequence;
    while after < through_sequence && events.len() <= request.limit {
        let page = snapshot
            .query_page(
                &query,
                after,
                through_sequence,
                (request.limit + 1 - events.len()).min(MAX_FORENSIC_EVENTS),
            )
            .map_err(map_ledger_error)?;
        let Some(last) = page.last() else {
            break;
        };
        after = last.sequence();
        events.extend(page);
    }
    Ok(page_report(request, through_sequence, events))
}

/// The `events` page from at most one more than `limit` matching events in ledger order.
fn page_report(
    request: ForensicEventsRequest,
    through_sequence: u64,
    mut events: Vec<PersistedEvent>,
) -> EventsReport {
    let has_more = events.len() > request.limit;
    events.truncate(request.limit);
    let next_after_sequence = has_more.then(|| {
        events
            .last()
            .expect("a full positive-limit page has a final event")
            .sequence()
    });
    EventsReport {
        filter: request.filter,
        after_sequence: request.after_sequence,
        through_sequence,
        limit: request.limit,
        artifact_evictions: eviction_proofs(&events),
        events,
        next_after_sequence,
    }
}

/// Workflow #411 A4: the `export --performance` page of an SQLite root from its range opening:
/// the rows after `after_sequence` through the bound, at most one more than `limit` of them.
/// `None` for a segment root, which `run` reads whole.
fn performance_range_report(
    state_root: &Path,
    request: &ForensicEventsRequest,
) -> ForensicResult<Option<PerformanceReport>> {
    let range = GlobalLedger::open_range(
        state_root,
        &GlobalLedgerRangeRequest {
            query: EventQuery::default(),
            after_sequence: request.after_sequence,
            through_sequence: request.through_sequence,
            matches: request.limit + 1,
            eviction_proofs: false,
        },
    )
    .map_err(map_ledger_error)?;
    let Some(range) = range else {
        return Ok(None);
    };
    let head = range.head_sequence();
    let through_sequence = request.through_sequence.unwrap_or(head);
    check_performance_page(request, through_sequence)?;
    let mut page = range.into_events();
    let has_more = page.len() > request.limit;
    page.truncate(request.limit);
    Ok(Some(performance_page(
        request,
        through_sequence,
        head,
        &page,
        has_more,
        Vec::new(),
        None,
    )))
}

fn check_performance_page(
    request: &ForensicEventsRequest,
    through_sequence: u64,
) -> ForensicResult<()> {
    if request.after_sequence > through_sequence || request.filter != ForensicEventFilter::default()
    {
        return Err(ForensicError::new(
            ForensicsCode::InvalidEventPage.code(),
            ForensicsLocation::ValidatePerformancePage.location(),
            "performance pages require an ordered sequence range and no event filters",
        ));
    }
    Ok(())
}

fn performance_report(
    snapshot: &GlobalLedgerEvidence,
    request: ForensicEventsRequest,
) -> ForensicResult<PerformanceReport> {
    let through_sequence = request
        .through_sequence
        .unwrap_or_else(|| snapshot.latest_sequence());
    check_performance_page(&request, through_sequence)?;
    // Snapshot validation remains owned by GlobalLedger. The report's page budget
    // counts raw facts, including unrelated families, before projecting payloads.
    let events = snapshot.events();
    let start = events.partition_point(|event| event.sequence() <= request.after_sequence);
    let end = events.partition_point(|event| event.sequence() <= through_sequence);
    let page_end = start + (end - start).min(request.limit);
    let corrupt_tail = snapshot.corrupt_tail().map(corrupt_tail_report);
    let mut gaps = Vec::new();
    if !snapshot.read_complete() {
        gaps.push("storage_read_incomplete");
    }
    if corrupt_tail.is_some() {
        gaps.push("corrupt_tail");
    }
    Ok(performance_page(
        &request,
        through_sequence,
        snapshot.latest_sequence(),
        &events[start..page_end],
        page_end < end,
        gaps,
        corrupt_tail,
    ))
}

/// The performance page of `page`, the raw facts after `after_sequence` in ledger order;
/// `gaps` holds the source's gaps before the through bound's.
fn performance_page(
    request: &ForensicEventsRequest,
    through_sequence: u64,
    latest_sequence: u64,
    page: &[PersistedEvent],
    has_more: bool,
    mut gaps: Vec<&'static str>,
    corrupt_tail: Option<CorruptTailReport>,
) -> PerformanceReport {
    let scanned_through_sequence = page
        .last()
        .map_or(request.after_sequence, PersistedEvent::sequence);
    let mut rows = Vec::new();
    let mut stutter_count = 0;
    let mut clock_jump_count = 0;
    let mut summary_count = 0;
    for event in page {
        let observation = if let Some(stutter) = event.payload().performance_stutter() {
            stutter_count += 1;
            PerformanceObservation::Stutter {
                frame_gap_ms: stutter.frame_gap_ms(),
                capture_latency_ms: stutter.capture_latency_ms(),
                recognition_latency_ms: stutter.recognition_latency_ms(),
                action_effect_latency_ms: stutter.action_effect_latency_ms(),
            }
        } else if let Some(control) = event.payload().performance_clock_jump() {
            clock_jump_count += 1;
            PerformanceObservation::ClockJump {
                magnitude_ms: None,
                instance_id: control.instance_id().map(str::to_owned),
                host_responsiveness_basis_points: control.host_responsiveness_basis_points(),
                third_party_pressure_basis_points: control.third_party_pressure_basis_points(),
            }
        } else if let Some(summary) = event.payload().performance_summary() {
            summary_count += 1;
            PerformanceObservation::ResourceSample {
                sampled_at_unix_ms: summary.context().window_end_unix_ms,
                ledger_commits: summary.ledger_commits().cloned(),
                foreground: summary.foreground().map(|value| (&value.process).into()),
                owned_processes: summary.owned_processes().iter().map(Into::into).collect(),
                third_party_high_load: summary
                    .third_party_high_load()
                    .iter()
                    .map(Into::into)
                    .collect(),
            }
        } else {
            continue;
        };
        rows.push(PerformanceRow {
            event: event.clone(),
            observation,
            thread_identity: None,
        });
    }
    if through_sequence > latest_sequence {
        gaps.push("through_sequence_unavailable");
    }
    PerformanceReport {
        after_sequence: request.after_sequence,
        through_sequence,
        limit: request.limit,
        snapshot_latest_sequence: latest_sequence,
        scanned_event_count: page.len(),
        scanned_through_sequence,
        stutter_count,
        clock_jump_count,
        summary_count,
        rows,
        next_after_sequence: has_more.then_some(scanned_through_sequence),
        has_more,
        window_complete: !has_more && gaps.is_empty(),
        corrupt_tail,
        gaps,
    }
}

fn check_diagnostic_artifact_size(
    root: &Path,
    reference: &ProjectedArtifactReference,
    byte_limit: u64,
) -> Result<(), ArtifactStoreError> {
    reference.validate().map_err(|_| {
        ArtifactStoreError::new(
            SharedCode::ArtifactReferenceInvalid.code(),
            ForensicsLocation::BoundStabilityArtifact.location(),
            "invalid reference",
        )
    })?;
    if reference.byte_count > byte_limit {
        return Err(ArtifactStoreError::new(
            if byte_limit == MAX_STABILITY_ARTIFACT_BYTES {
                ForensicsCode::StabilityArtifactTooLarge.code()
            } else {
                SharedCode::EffectiveConfigurationTooLarge.code()
            },
            ForensicsLocation::BoundStabilityArtifact.location(),
            "declared bytes exceed limit",
        ));
    }
    let key = reference.object_key().ok_or_else(|| {
        ArtifactStoreError::new(
            SharedCode::ArtifactObjectKeyMissing.code(),
            ForensicsLocation::BoundStabilityArtifact.location(),
            "missing object key",
        )
    })?;
    // ArtifactStore publishes immutable objects. Check actual size as well as the
    // ledger declaration before its canonical reader allocates the object bytes.
    let metadata = std::fs::metadata(root.join(key)).map_err(|_| {
        ArtifactStoreError::new(
            SharedCode::ArtifactReadFailed.code(),
            ForensicsLocation::BoundStabilityArtifact.location(),
            "cannot inspect referenced object",
        )
    })?;
    if !metadata.is_file() {
        return Err(ArtifactStoreError::new(
            SharedCode::ArtifactReadFailed.code(),
            ForensicsLocation::BoundStabilityArtifact.location(),
            "referenced object is not a file",
        ));
    }
    if metadata.len() > byte_limit {
        return Err(ArtifactStoreError::new(
            if byte_limit == MAX_STABILITY_ARTIFACT_BYTES {
                ForensicsCode::StabilityArtifactTooLarge.code()
            } else {
                SharedCode::EffectiveConfigurationTooLarge.code()
            },
            ForensicsLocation::BoundStabilityArtifact.location(),
            "stored bytes exceed limit",
        ));
    }
    Ok(())
}

fn stability_report(
    snapshot: &GlobalLedgerEvidence,
    root: &Path,
    request: ForensicEventsRequest,
    mut failures: Vec<StabilityFailure>,
    material_missing: Vec<ProjectedArtifactReference>,
) -> ForensicResult<StabilityReport> {
    let through_sequence = request
        .through_sequence
        .unwrap_or_else(|| snapshot.latest_sequence());
    if request.after_sequence > through_sequence || request.filter != ForensicEventFilter::default()
    {
        return Err(ForensicError::new(
            ForensicsCode::InvalidEventPage.code(),
            ForensicsLocation::ValidateStabilityPage.location(),
            "stability pages require an ordered sequence range and no event filters",
        ));
    }
    let events = snapshot.events();
    let start = events.partition_point(|event| event.sequence() <= request.after_sequence);
    let end = events.partition_point(|event| event.sequence() <= through_sequence);
    let page_end = start + (end - start).min(request.limit);
    let page = &events[start..page_end];
    let scanned_through_sequence = page
        .last()
        .map_or(request.after_sequence, PersistedEvent::sequence);
    let mut rows = Vec::new();
    let mut scanned_diagnostic_count = 0;
    let mut matched_count = 0;
    for event in page {
        for artifact in event
            .artifacts()
            .iter()
            .filter(|artifact| artifact.kind() == ArtifactKind::DiagnosticJson)
        {
            scanned_diagnostic_count += 1;
            let reference = artifact.project(true);
            // Workflow #375 R5b: a missing file is already listed in `material_missing`.
            if material_missing
                .iter()
                .any(|missing| missing.artifact_id == reference.artifact_id)
            {
                continue;
            }
            let result = project_stability(root, event, &reference, &mut matched_count);
            match result {
                Ok(Some(comparison)) => rows.push(StabilityRow {
                    event: event.clone(),
                    artifact: reference,
                    comparison,
                }),
                Ok(None) => {}
                Err(error) => failures.push(StabilityFailure {
                    source_sequence: Some(event.sequence()),
                    artifact: reference,
                    outcome: error.outcome(),
                }),
            }
        }
    }
    let has_more = page_end < end;
    let corrupt_tail = snapshot.corrupt_tail().map(corrupt_tail_report);
    let mut gaps = Vec::new();
    if !snapshot.read_complete() {
        gaps.push("storage_read_incomplete");
    }
    if corrupt_tail.is_some() {
        gaps.push("corrupt_tail");
    }
    if through_sequence > snapshot.latest_sequence() {
        gaps.push("through_sequence_unavailable");
    }
    if !failures.is_empty() {
        gaps.push("artifact_projection_failed");
    }
    Ok(StabilityReport {
        after_sequence: request.after_sequence,
        through_sequence,
        limit: request.limit,
        artifact_byte_limit: MAX_STABILITY_ARTIFACT_BYTES,
        snapshot_latest_sequence: snapshot.latest_sequence(),
        scanned_event_count: page.len(),
        scanned_through_sequence,
        scanned_diagnostic_count,
        matched_count,
        rows,
        failures,
        material_missing,
        next_after_sequence: has_more.then_some(scanned_through_sequence),
        has_more,
        window_complete: !has_more && gaps.is_empty(),
        corrupt_tail,
        gaps,
    })
}

fn project_stability(
    root: &Path,
    event: &PersistedEvent,
    reference: &ProjectedArtifactReference,
    matched_count: &mut usize,
) -> ForensicResult<Option<StabilityComparison>> {
    if task_records::is_task_stream(root, reference)? {
        return Ok(None);
    }
    let invalid = |code| {
        ForensicError::new(
            code,
            ForensicsLocation::ProjectStabilityArtifact.location(),
            "diagnostic could not be projected; raw content withheld",
        )
    };
    if reference.redaction_state == ArtifactRedactionState::Pending {
        return Err(invalid(ForensicsCode::ArtifactRedactionPending.code()));
    }
    check_diagnostic_artifact_size(root, reference, MAX_STABILITY_ARTIFACT_BYTES)
        .map_err(map_artifact_store_error)?;
    let bytes = read_projected_verified(root, reference).map_err(map_artifact_store_error)?;
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| invalid(ForensicsCode::DiagnosticJsonInvalid.code()))?;
    let schema = value
        .get("schema_version")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| invalid(ForensicsCode::DiagnosticSchemaUnavailable.code()))?;
    if !schema.starts_with(STABILITY_SCHEMA_PREFIX) {
        return Ok(None);
    }
    *matched_count += 1;
    if schema != STABILITY_SCHEMA {
        return Err(invalid(ForensicsCode::StabilitySchemaUnsupported.code()));
    }
    // The stop reason is one of the two typed reasons; any other spelling does not parse.
    let comparison = serde_json::from_value::<StabilityArtifact>(value)
        .map_err(|_| invalid(ForensicsCode::StabilityFieldsInvalid.code()))?
        .into_comparison();
    if comparison.comparison_mode != "exact_pixels_v1"
        || !comparison.comparison_parameters.is_empty()
        || !matches!(comparison.result.as_str(), "changed" | "unchanged")
    {
        return Err(invalid(ForensicsCode::StabilityFieldsInvalid.code()));
    }
    let links = event.links();
    if links.task_id() != Some(&comparison.task_id)
        || links.run_id() != Some(&comparison.run_id)
        || links.action_id() != Some(&comparison.action_id)
        || links.frame_id() != Some(&comparison.current_frame_id)
        || reference.run_id.as_ref() != Some(&comparison.run_id)
        || reference.frame_id.as_ref() != Some(&comparison.current_frame_id)
    {
        return Err(invalid(ForensicsCode::StabilitySourceLinksMismatch.code()));
    }
    Ok(Some(comparison))
}

fn eviction_proofs(
    events: &[PersistedEvent],
) -> Vec<actingcommand_contract::ArtifactEvictionProof> {
    events
        .iter()
        .flat_map(PersistedEvent::artifact_evictions)
        .map(|proof| (proof.identity.artifact.artifact_id, proof.clone()))
        .collect::<std::collections::BTreeMap<_, _>>()
        .into_values()
        .collect()
}

fn open_report(snapshot: &GlobalLedgerEvidence) -> OpenReport {
    let extent = snapshot.read_extent();
    OpenReport {
        storage_backend: snapshot.backend(),
        read_complete: snapshot.read_complete(),
        storage_snapshot: snapshot
            .segment()
            .map(|source| Box::new(source.storage_snapshot().clone())),
        latest_sequence: snapshot.latest_sequence(),
        event_count: snapshot.events().len(),
        artifact_material_complete: snapshot.material_checked().then(|| {
            snapshot
                .events()
                .iter()
                .flat_map(PersistedEvent::artifacts)
                .all(|artifact| {
                    matches!(
                        artifact.availability(),
                        actingcommand_ledger::ArtifactAvailability::Available(_)
                    )
                })
        }),
        listed_through_segment: snapshot
            .segment()
            .and_then(|source| source.listed_through_segment()),
        writer: writer_report(snapshot.writer_metadata()),
        repair_count: snapshot.segment().map(|source| source.repairs().len()),
        corrupt_tail: snapshot.corrupt_tail().map(corrupt_tail_report),
        reclaimed_unreadable_segments: Some(extent.reclaimed_unreadable_segments)
            .filter(|segments| *segments > 0),
        retention_unchecked: extent.retention_unchecked,
    }
}

fn writer_report(observation: &GlobalLedgerWriterMetadataObservation) -> WriterObservationReport {
    match observation {
        GlobalLedgerWriterMetadataObservation::Absent => WriterObservationReport::Absent,
        GlobalLedgerWriterMetadataObservation::Readable(metadata) => {
            WriterObservationReport::Readable {
                schema_version: metadata.schema_version().to_owned(),
                owner_id: metadata.owner_id().to_owned(),
                pid: metadata.pid(),
                active: metadata.active(),
                started_at_unix_ms: metadata.started_at_unix_ms(),
                closed_at_unix_ms: metadata.closed_at_unix_ms(),
            }
        }
        GlobalLedgerWriterMetadataObservation::Locked { byte_count } => {
            WriterObservationReport::Locked {
                byte_count: *byte_count,
            }
        }
    }
}

fn corrupt_tail_report(tail: &GlobalLedgerCorruptTail) -> CorruptTailReport {
    CorruptTailReport {
        outcome: Outcome::new(tail.code),
        segment_index: tail.segment_index,
        byte_offset: tail.byte_offset,
        dangling_byte_count: tail.dangling_byte_count,
        tail_sha256: tail.tail_sha256.clone(),
    }
}

fn repair_reports(snapshot: &GlobalLedgerEvidence) -> Option<Vec<RepairReport>> {
    snapshot.segment().map(|source| {
        source
            .repairs()
            .iter()
            .take(MAX_FORENSIC_REPAIRS)
            .map(repair_report)
            .collect()
    })
}

fn repair_report(repair: &GlobalLedgerRepairRecord) -> RepairReport {
    RepairReport {
        schema_version: repair.schema_version().to_owned(),
        repair_id: repair.repair_id().to_owned(),
        completed: repair.completed(),
        segment_index: repair.segment_index(),
        original_len: repair.original_len(),
        repaired_len: repair.repaired_len(),
        tail_sha256: repair.tail_sha256().to_owned(),
        quarantine_key: repair.quarantine_key().to_owned(),
    }
}

fn render_export(
    snapshot: &GlobalLedgerEvidence,
    root: &Path,
    material_missing: &[ProjectedArtifactReference],
) -> ForensicResult<String> {
    let open = open_report(snapshot);
    let repairs = repair_reports(snapshot);
    let query = serde_json::from_value(json!({})).map_err(query_error)?;
    let events = snapshot
        .query_page(&query, 0, snapshot.latest_sequence(), MAX_FORENSIC_EVENTS)
        .map_err(map_ledger_error)?;
    let mut report = String::new();
    writeln!(report, "ActingCommand ledger forensic export").expect("write String");
    writeln!(report, "storage_backend: {}", open.storage_backend).expect("write String");
    writeln!(report, "read_complete: {}", open.read_complete).expect("write String");
    writeln!(report, "latest_sequence: {}", open.latest_sequence).expect("write String");
    writeln!(report, "event_count: {}", open.event_count).expect("write String");
    writeln!(
        report,
        "artifact_material_complete: {}",
        match open.artifact_material_complete {
            Some(true) => "true",
            Some(false) => "false",
            None => "not_checked",
        }
    )
    .expect("write String");
    writeln!(
        report,
        "storage_snapshot: {}",
        serde_json::to_string(&open.storage_snapshot).map_err(|error| {
            ForensicError::new(
                ForensicsCode::ReportSerializationFailed.code(),
                ForensicsLocation::RenderStorageSnapshot.location(),
                error.to_string(),
            )
        })?
    )
    .expect("write String");
    writeln!(
        report,
        "listed_through_segment: {}",
        open.listed_through_segment.map_or_else(
            || if snapshot.segment().is_some() {
                "none"
            } else {
                "not_applicable"
            }
            .to_owned(),
            |value| value.to_string()
        )
    )
    .expect("write String");
    match &open.writer {
        WriterObservationReport::Absent => writeln!(report, "writer: absent"),
        WriterObservationReport::Readable {
            schema_version,
            owner_id,
            pid,
            active,
            started_at_unix_ms,
            closed_at_unix_ms,
        } => writeln!(
            report,
            "writer: readable schema={schema_version} owner={owner_id} pid={pid} active={active} started={started_at_unix_ms} closed={}",
            closed_at_unix_ms.map_or_else(|| "none".to_owned(), |value| value.to_string())
        ),
        WriterObservationReport::Locked { byte_count } => {
            writeln!(report, "writer: locked bytes={byte_count}")
        }
    }
    .expect("write String");
    if let Some(tail) = &open.corrupt_tail {
        writeln!(
            report,
            "corrupt_tail: {} segment={} offset={} bytes={} sha256={}",
            tail.outcome.code(),
            tail.segment_index,
            tail.byte_offset,
            tail.dangling_byte_count,
            tail.tail_sha256
        )
        .expect("write String");
    } else {
        writeln!(
            report,
            "corrupt_tail: {}",
            if snapshot.segment().is_some() {
                "none"
            } else {
                "not_applicable"
            }
        )
        .expect("write String");
    }
    // Workflow #285 R2: what the open report leaves out, this leaves out.
    if let Some(segments) = open.reclaimed_unreadable_segments {
        writeln!(report, "reclaimed_unreadable_segments: {segments}").expect("write String");
    }
    if let Some(why) = open.retention_unchecked {
        let why = match why {
            LedgerRetentionUnchecked::RecordsReclaimed => "records_reclaimed",
        };
        writeln!(report, "retention_unchecked: {why}").expect("write String");
    }
    if repairs.is_none() {
        writeln!(report, "repairs: not_applicable").expect("write String");
    } else {
        writeln!(report, "repairs:").expect("write String");
    }
    for repair in repairs.iter().flatten() {
        writeln!(
            report,
            "- id={} completed={} segment={} original={} repaired={} tail_sha256={} quarantine={}",
            repair.repair_id,
            repair.completed,
            repair.segment_index,
            repair.original_len,
            repair.repaired_len,
            repair.tail_sha256,
            repair.quarantine_key
        )
        .expect("write String");
    }
    writeln!(report, "events:").expect("write String");
    for event in &events {
        let line = serde_json::to_string(&event).map_err(serialization_error)?;
        writeln!(report, "- {line}").expect("write String");
    }
    writeln!(
        report,
        "artifact_evictions: {}",
        serde_json::to_string(&eviction_proofs(&events)).map_err(serialization_error)?
    )
    .expect("write String");
    // The effective configurations are read before the missing artifacts are written: a store
    // diagnostic whose object left the store since the open verified it (the frame cleaner
    // removes the diagnostic JSON objects of ended runs) is missing too, not a failure.
    let mut missing = material_missing.to_vec();
    let mut configurations = String::new();
    for event in &events {
        if event.event_type() != EventType::ArtifactVerified {
            continue;
        }
        for artifact in event.artifacts().iter().filter(|artifact| {
            artifact.kind() == ArtifactKind::DiagnosticJson
                && artifact.producer() == ArtifactProducer::ArtifactStore
        }) {
            let reference = artifact.project(true);
            if missing
                .iter()
                .any(|known| known.artifact_id == reference.artifact_id)
            {
                continue;
            }
            let bytes = match read_stored_diagnostic(root, &reference)? {
                StoredDiagnostic::TaskStream => continue,
                StoredDiagnostic::Missing => {
                    missing.push(reference);
                    continue;
                }
                StoredDiagnostic::Bytes(bytes) => bytes,
            };
            let invalid = |code| {
                ForensicError::new(
                    code,
                    ForensicsLocation::ProjectEffectiveConfiguration.location(),
                    "configuration could not be projected; raw content withheld",
                )
            };
            let value: serde_json::Value = serde_json::from_slice(&bytes)
                .map_err(|_| invalid(ForensicsCode::DiagnosticJsonInvalid.code()))?;
            let Some(schema) = value
                .get("schema_version")
                .and_then(serde_json::Value::as_str)
            else {
                continue;
            };
            if !schema.starts_with("actingcommand.runtime.effective-task-configuration.") {
                continue;
            }
            if schema != EFFECTIVE_CONFIGURATION_SCHEMA {
                return Err(invalid(
                    ForensicsCode::EffectiveConfigurationSchemaUnsupported.code(),
                ));
            }
            let record: EffectiveConfigurationRecord = serde_json::from_value(value)
                .map_err(|_| invalid(ForensicsCode::EffectiveConfigurationFieldsInvalid.code()))?;
            let links = event.links();
            if links.request_id() != Some(&record.request_id)
                || links.task_id() != Some(&record.task_id)
                || links.run_id() != Some(&record.run_id)
                || links.frame_id() != record.frame_id.as_ref()
                || links.action_id() != record.action_id.as_ref()
                || reference.run_id.as_ref() != Some(&record.run_id)
                || reference.frame_id.as_ref() != record.frame_id.as_ref()
            {
                return Err(invalid(
                    ForensicsCode::EffectiveConfigurationSourceLinksMismatch.code(),
                ));
            }
            match &record.facts {
                EffectiveConfigurationFacts::Initial {
                    capture_observed,
                    input_observed,
                    host_remaining_ms,
                    host_deadline_monotonic_ms,
                    observed_at_monotonic_ms,
                    ..
                } => {
                    if *capture_observed
                        || *input_observed
                        || record.source_sequence.is_some()
                        || record.frame_id.is_some()
                        || record.action_id.is_some()
                        || *host_remaining_ms
                            != host_deadline_monotonic_ms.saturating_sub(*observed_at_monotonic_ms)
                    {
                        return Err(invalid(
                            ForensicsCode::EffectiveConfigurationFieldsInvalid.code(),
                        ));
                    }
                }
                EffectiveConfigurationFacts::EntryRecovery { package_label, .. } => {
                    // Workflow #336 PKG-S2: the layer's `package_id`, bounded as a task label.
                    if package_label.is_empty()
                        || package_label.len() > 256
                        || package_label.chars().any(char::is_control)
                        || record.source_sequence.is_some()
                        || record.frame_id.is_some()
                        || record.action_id.is_some()
                    {
                        return Err(invalid(
                            ForensicsCode::EffectiveConfigurationFieldsInvalid.code(),
                        ));
                    }
                }
                EffectiveConfigurationFacts::Capture { .. }
                | EffectiveConfigurationFacts::Input { .. } => {
                    let sequence = record.source_sequence.ok_or_else(|| {
                        invalid(ForensicsCode::EffectiveConfigurationSourceMissing.code())
                    })?;
                    let source = snapshot
                        .events()
                        .iter()
                        .find(|source| {
                            source.sequence() == sequence && source.sequence() < event.sequence()
                        })
                        .ok_or_else(|| {
                            invalid(ForensicsCode::EffectiveConfigurationSourceMissing.code())
                        })?;
                    let capture =
                        matches!(record.facts, EffectiveConfigurationFacts::Capture { .. });
                    if source.links().request_id() != Some(&record.request_id)
                        || source.links().run_id() != Some(&record.run_id)
                        || (capture
                            && (record.frame_id.is_none()
                                || source.event_type() != EventType::CaptureRequested
                                || source.links().frame_id() != record.frame_id.as_ref()))
                        || (!capture
                            && (record.action_id.is_none()
                                || source.event_type() != EventType::InputCommitted
                                || source.links().action_id() != record.action_id.as_ref()))
                    {
                        return Err(invalid(
                            ForensicsCode::EffectiveConfigurationSourceLinksMismatch.code(),
                        ));
                    }
                    if capture
                        && !snapshot.events().iter().any(|frame| {
                            frame.event_type() == EventType::ArtifactVerified
                                && frame.sequence() > sequence
                                && frame.sequence() < event.sequence()
                                && frame.links().request_id() == Some(&record.request_id)
                                && frame.links().run_id() == Some(&record.run_id)
                                && frame.links().frame_id() == record.frame_id.as_ref()
                                && frame
                                    .artifacts()
                                    .iter()
                                    .any(|artifact| artifact.kind() == ArtifactKind::CaptureFrame)
                        })
                    {
                        return Err(invalid(
                            ForensicsCode::EffectiveConfigurationCaptureEvidenceMissing.code(),
                        ));
                    }
                }
            }
            let line = serde_json::to_string(&json!({"source_sequence":event.sequence(),"artifact":reference,"configuration":record})).map_err(serialization_error)?;
            writeln!(configurations, "- {line}").expect("write String");
        }
    }
    // Workflow #375 R5b: artifacts whose file does not exist; the export still completes.
    if !missing.is_empty() {
        writeln!(
            report,
            "material_missing: {}",
            serde_json::to_string(&missing).map_err(serialization_error)?
        )
        .expect("write String");
    }
    writeln!(report, "effective_configuration:").expect("write String");
    report.push_str(&configurations);
    Ok(report)
}

/// What the export reads of a store diagnostic for its effective configuration.
#[derive(Debug, PartialEq, Eq)]
enum StoredDiagnostic {
    /// A task diagnostic stream, which holds no configuration.
    TaskStream,
    /// Its object left the store after the open verified it: listed as missing.
    Missing,
    /// Its verified bytes.
    Bytes(Vec<u8>),
}

/// The export's read of the store diagnostic `reference`, which the open verified: whether it is
/// a task stream, then its redaction, its size and its verified bytes, in that order. When a step
/// fails because the object is no longer in the store (the frame cleaner removes the diagnostic
/// JSON objects of ended runs at any time), the diagnostic is missing, as the open would have
/// listed it; a redaction still pending, and any other failure, fail the export as before.
fn read_stored_diagnostic(
    root: &Path,
    reference: &ProjectedArtifactReference,
) -> ForensicResult<StoredDiagnostic> {
    let task_stream = match task_records::is_task_stream(root, reference) {
        Ok(task_stream) => task_stream,
        Err(_) if object_gone(root, reference) => return Ok(StoredDiagnostic::Missing),
        Err(error) => return Err(error),
    };
    if task_stream {
        return Ok(StoredDiagnostic::TaskStream);
    }
    if reference.redaction_state == ArtifactRedactionState::Pending {
        return Err(ForensicError::new(
            ForensicsCode::ArtifactRedactionPending.code(),
            ForensicsLocation::ProjectEffectiveConfiguration.location(),
            "configuration could not be projected; raw content withheld",
        ));
    }
    match check_diagnostic_artifact_size(root, reference, MAX_EFFECTIVE_CONFIGURATION_BYTES)
        .and_then(|()| read_projected_verified(root, reference))
    {
        Ok(bytes) => Ok(StoredDiagnostic::Bytes(bytes)),
        Err(error) if error.is_material_missing() || object_gone(root, reference) => {
            Ok(StoredDiagnostic::Missing)
        }
        Err(error) => Err(map_artifact_store_error(error)),
    }
}

/// Whether the object of `reference` is no longer in the store: an open finds nothing at its
/// object key (nor, for a frame, in `kept\`).
fn object_gone(root: &Path, reference: &ProjectedArtifactReference) -> bool {
    matches!(
        open_projected_stream(root, reference),
        Err(error) if error.is_material_missing()
    )
}

#[cfg(test)]
#[path = "export/tests.rs"]
mod export_tests;
// Workflow #285 R2: what the open report and the export say of a ledger without its reclaimed
// records.
#[cfg(test)]
#[path = "export/tests/gate_285_r2.rs"]
mod gate_285_r2;

fn map_ledger_error(error: GlobalLedgerError) -> ForensicError {
    let mut mapped = ForensicError::relayed(error.code(), error.operation(), error.to_string());
    mapped.io_kind = error.io_kind();
    mapped
}

fn map_artifact_store_error(error: ArtifactStoreError) -> ForensicError {
    ForensicError::relayed(error.code(), error.operation(), error.to_string())
}

fn query_error(error: serde_json::Error) -> ForensicError {
    ForensicError::new(
        ForensicsCode::InvalidRequestId.code(),
        ForensicsLocation::ParseEventQuery.location(),
        error.to_string(),
    )
}

fn serialization_error(error: serde_json::Error) -> ForensicError {
    ForensicError::new(
        SharedCode::SerializationFailed.code(),
        ForensicsLocation::SerializeForensicExport.location(),
        error.to_string(),
    )
}
