// SPDX-License-Identifier: AGPL-3.0-only

use crate::codes::{ClientCode, ClientLocation};
use crate::ipc::{DEFAULT_RUNTIME_MAX_FRAME_BYTES, ReceiptReadDeadline, exchange};
use crate::{RuntimeClientError, RuntimeClientResult};
use actingcommand_contract::codes::{ContractLocation, RuntimeContractCode, SharedCode};
use actingcommand_contract::outcome::{Code, Detail, Location, Outcome};
use actingcommand_contract::{
    ApplicationLifecycleAction, ArtifactKind, ArtifactProducer, ArtifactRedactionState,
    CaptureSequenceSpec, CatalogProposal, ClientActionRecord, ContainedTaskCancellationReason,
    ContainedTaskCancellationStatus, ContainedTaskRequest, CorrelationId, DeclaredInitiator,
    EffectDisposition, EmulatorInstanceAction, EventActor, EventId, EventPayload, EventQuery,
    EventSource, EventType, FactRecord, FactScope, FrameId, HolderId, IdentifierIssuer,
    InputAction, InputFrameReference, InputPayload, IssuedCorrelationId, LeaseQueuePolicy,
    LeaseQueueStatus, LeaseToken, MAX_RUNTIME_EVENT_QUERY_EVENTS, OCR_FIELDS_REPORT_SCHEMA,
    OcrFieldPrivacy, OcrFieldReason, OcrFieldResult, OcrFieldType, OcrFieldValue,
    OcrFieldsDeclaration, OcrFieldsReport, OriginModule, OwnerEpoch, PackageDebugRequest,
    PolicyExecutionOutcome, PolicyFailureClass, PolicyFailureDisposition, PolicyPayload,
    ProjectDecisionPageCursor, ProjectDecisionPageRequest, ProjectInterfaceRequest,
    ProjectLedgerSnapshot, ProjectedArtifactReference, ProjectedEvent, ProjectionPayload,
    ProjectionProfile, ProposalPreview, ProposalPromotion, RUNTIME_INFO_FILE, RequestId,
    ResourceAuthoringEvent, RetentionClass, RunId, RuntimeControlPlaneStatus, RuntimeDebugEvent,
    RuntimeErrorCode, RuntimeEventBatch, RuntimeEventQueryPage, RuntimeEventQueryPageRequest,
    RuntimeEvidenceExportRequest, RuntimeFactSnapshot, RuntimeForwardProjectionRequest,
    RuntimeInfo, RuntimeInstanceDiscovery, RuntimeMaintenanceQuery, RuntimeMonitorInstanceStatus,
    RuntimeMonitorPolicy, RuntimeMonitorRegistryStatus, RuntimeOperation, RuntimePlanningDocument,
    RuntimePlanningDocumentKind, RuntimePolicyInputIdentity, RuntimeReceipt, RuntimeRequest,
    RuntimeResult, RuntimeStrategicReportRequest, RuntimeSubscriptionRequest,
    SCHEDULING_PAUSE_CHECKPOINT_GRACE_MS, SchedulingPauseExpectation, SchedulingPauseMode,
    SchedulingPauseReason, SchedulingPauseScope, TaskId, TaskOutcome, TaskPayload,
    TaskSemanticFact, TerminalEvent,
};
use actingcommand_policy::{
    EvaluationFacts, EvaluationResources, EvaluationTime, ForwardProjection,
    ForwardProjectionConfig, MaintenanceAssessment, MaintenanceTrendPolicy, StrategicProjection,
    StrategicReport,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// Workflow #389 U-2: every frontend names its channel when it builds its configuration; Workflow
// #434 LAB-6S1a: a Lab frontend may name its initiator.
pub use actingcommand_contract::{ChannelBinding, ChannelVia, Initiator, RuntimeChannel};

mod online_observation;
pub use online_observation::VerifiedPageObservation;
#[cfg(test)]
pub(crate) use online_observation::observe_response_timeout;
mod lab_operation;
pub use lab_operation::VerifiedLabOperation;
#[cfg(test)]
pub(crate) use lab_operation::lab_operation_response_timeout;
// #412 Lab B-3 S2 (apps key 90): the receipt wait of a declared operation.
#[cfg(test)]
pub(crate) use lab_operation::lab_declared_operation_response_timeout;
mod run_status;
pub use run_status::{
    ContainedRunEvidence, ContainedRunLease, ContainedRunPage, ContainedRunProgress,
    ContainedRunState, ContainedRunStatus, ContainedRunTerminal, ExternalStepProbe,
    ListedContainedRun, NamedRunStatus, RecentContainedRuns, RunDispatch, RunKey, RunListFilter,
    RunListPosition, RunOrigin, RunStatusMode, WindowRun, WindowRunListing, WindowRunStatus,
};
// Workflow #429 R-7a (register §1.233): the player hold's methods and their settlement.
mod player_hold;
pub(crate) use player_hold::player_hold_receipt_waits;
#[cfg(test)]
pub(crate) use player_hold::tests_override as player_hold_waits_for_test;
pub use player_hold::{PreparedPlayerHoldAcquire, PreparedPlayerHoldRelease};
mod handset_binding;
pub use handset_binding::{HandsetBindingTerminal, PreparedHandsetBinding};
// Workflow #407 GPU-1 C: official OCR reads DirectML evidence.
#[cfg(test)]
mod gate_407_gpu1c;
// The evidence of an OCR region between two templates (ledger revision 15).
#[cfg(test)]
mod gate_ocr_between;

#[cfg(feature = "test-observation")]
use crate::test_observation::{
    ObservationOperation, ObservationOutcome, ObservationStage, ObservationThreadRole,
    record_active,
};

const DEFAULT_RUNTIME_IO_TIMEOUT: Duration = Duration::from_secs(5);
/// One vendor status read. The client does not link the provider; gate_c1 checks its bound.
const EMULATOR_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// The client has no copy of the instance configuration. Use actingd's maximum
/// command_timeout_ms per ADB process and the device runner's 500 ms child-stop and
/// shared 500 ms pipe-close allowances for every command, including vendor reads.
const APPLICATION_ADB_MAX_MS: u64 = 120_000;
const COMMAND_CLEANUP_MS: u64 = 500 + 500;
const APPLICATION_ADB_WAIT_MS: u64 = APPLICATION_ADB_MAX_MS + COMMAND_CLEANUP_MS;
const EMULATOR_NAME_CHECK: Duration =
    Duration::from_millis(2 * (EMULATOR_READ_TIMEOUT.as_secs() * 1_000 + COMMAND_CLEANUP_MS));
/// One 5 s claim wait and a 10 s transport margin, including for a two-phase restart.
const CONTROL_MARGIN_SECS: u64 = 15;
/// Stop: process inventory, name check, 60 s control, 120 s readiness, last poll and
/// process listing, then a status read and possible name confirmation on failure.
const STOP_SECS: u64 = 5 + 20 + 60 + 120 + 10 + 10 + 20;
/// Start: host placement/withdrawal allowance, two 20 s identity checks and two possible
/// 60 s launches, readiness and its last poll with confirmation, ADB and preparation.
const START_SECS: u64 = 30 + 2 * (20 + 60) + 120 + 20 + 30 + 30;
/// The old emulator's two possible waits each cover the last read and its confirmation.
/// Before a forced end allow a fresh name check and the 5 s process-end allowance.
const PREVIOUS_EXIT_SECS: u64 = 2 * (300 + 20) + 20 + 5;

/// The receipt wait of one `ControlEmulatorInstance` action (Workflow #381 B, test plan C-3).
pub(crate) fn emulator_control_response_timeout(action: EmulatorInstanceAction) -> Duration {
    Duration::from_secs(
        CONTROL_MARGIN_SECS
            + match action {
                EmulatorInstanceAction::Start => START_SECS,
                EmulatorInstanceAction::Stop => STOP_SECS,
                EmulatorInstanceAction::Restart => STOP_SECS + PREVIOUS_EXIT_SECS + START_SECS,
            },
    )
}
/// Receipt wait for `DiscoverInstances`: the provider runs two vendor commands (`version`,
/// then `info -v all`), each bounded at 10 s (`MUMU_MANAGER_COMMAND_TIMEOUT`); 25 s covers
/// both plus the IO margin.
pub(crate) const INSTANCE_DISCOVERY_RESPONSE_TIMEOUT: Duration = Duration::from_secs(25);
const DEFAULT_BACKEND_OPEN_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_RUNTIME_IO_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_BACKEND_OPEN_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_RUNTIME_INFO_BYTES: u64 = 64 * 1024;
const MAX_RUN_SUMMARY_EVENTS: usize = 16_384;
const MAX_RUN_SUMMARY_PAGES: usize = 64;
const MAX_RUN_SUMMARY_RESIDENT_BYTES: usize = 64 * 1024 * 1024;
const MAX_COMPLETE_EVENT_QUERY_EVENTS: usize = 16_384;
const MAX_COMPLETE_EVENT_QUERY_PAGES: usize = 64;
const MAX_COMPLETE_EVENT_QUERY_DURATION: Duration = Duration::from_secs(60);
const MAX_OFFICIAL_OCR_ARTIFACTS: usize = 257;
pub(crate) const MAX_OFFICIAL_OCR_ARTIFACT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_OFFICIAL_OCR_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_OFFICIAL_OCR_PROJECTION_DURATION: Duration = Duration::from_secs(60);
const MAX_OFFICIAL_OCR_FRAMES: u32 = 256;
const MAX_OFFICIAL_OCR_ITEMS: usize = 4_096;
const MAX_OFFICIAL_OCR_MAPPING_FACTS: usize = 16_384;
const OFFICIAL_OCR_PROJECTION_SCHEMA: &str = "actingcommand.runtime.official-ocr-projection.v3";
pub(crate) const OCR_OBSERVATION_SCHEMA: &str =
    "actingcommand.runtime.post-admission-ocr-observation.v1";
pub(crate) const OCR_COMPARISON_ENVELOPE_SCHEMA: &str =
    "actingcommand.runtime.post-admission-ocr-comparison-envelope.v1";
const OCR_COMPARISON_SCHEMA_V1: &str = "actingcommand.runtime.post-admission-ocr-comparison.v1";
pub(crate) const OCR_COMPARISON_SCHEMA_V2: &str =
    "actingcommand.runtime.post-admission-ocr-comparison.v2";

/// Discovery, identity, framing, and timeout configuration for one local Runtime session.
#[derive(Clone)]
pub struct RuntimeClientConfig {
    state_root: PathBuf,
    /// Workflow #389 U-2 (model section 3.2): the channel every connection of the session binds,
    /// and on the Lab channel the counter that forwarded the work. No configuration exists
    /// without a channel.
    channel: RuntimeChannel,
    via: Option<ChannelVia>,
    /// Workflow #434 LAB-6S1a: the initiator every connection of a Lab session declares.
    initiator: Option<Initiator>,
    actor: EventActor,
    source: EventSource,
    io_timeout: Duration,
    backend_open_timeout: Duration,
    maximum_frame_bytes: usize,
    deadline: Option<Instant>,
    detail: Option<Detail>,
}

impl RuntimeClientConfig {
    /// A session of the frontend whose channel is `channel` (Workflow #389 U-2): `actingctl` is
    /// `cli`, `actingctl mcp-serve` `mcp`, the console `ui`, actinglab `lab`. The envelope
    /// (`actor`, `source`) is still each frontend's own until U-6.
    pub fn new(
        state_root: impl Into<PathBuf>,
        channel: RuntimeChannel,
        actor: EventActor,
        source: EventSource,
    ) -> Self {
        Self {
            state_root: state_root.into(),
            channel,
            via: None,
            initiator: None,
            actor,
            source,
            io_timeout: DEFAULT_RUNTIME_IO_TIMEOUT,
            backend_open_timeout: DEFAULT_BACKEND_OPEN_TIMEOUT,
            maximum_frame_bytes: DEFAULT_RUNTIME_MAX_FRAME_BYTES,
            deadline: None,
            detail: None,
        }
    }

    /// Workflow #389 U-2 (model section 3.2 rule 7): the counter that forwarded this Lab session's
    /// work, set only by that counter's program; a session of another channel with `via` is
    /// refused at connect (`runtime_client_config_invalid`).
    pub fn with_via(mut self, via: ChannelVia) -> Self {
        self.via = Some(via);
        self
    }

    /// Workflow #434 LAB-6S1a (`runtime-client` 8): the initiator every connection of this Lab
    /// session declares in `BindChannel`, one of the five Lab words, and the handshake requires
    /// the Runtime to echo. A session of another channel, with `via`, or naming `UI` is refused
    /// at connect (`runtime_client_config_invalid`). A Runtime before LAB-6S1a cannot decode such
    /// a `BindChannel` and drops the connection: the session then goes on unbound (U-2).
    pub fn with_initiator(mut self, initiator: Initiator) -> Self {
        self.initiator = Some(initiator);
        self
    }

    /// The binding this session declares (Workflow #389 U-2; its initiator, Workflow #434
    /// LAB-6S1a).
    pub const fn channel(&self) -> ChannelBinding {
        ChannelBinding {
            channel: self.channel,
            via: self.via,
            initiator: self.initiator,
        }
    }

    /// Workflow #378 A4 (request v4): every request of the session asks for this receipt detail
    /// instead of the class default of its source (codes only for `source: ui`, the full outcome
    /// for every other source).
    pub fn with_detail(mut self, detail: Detail) -> Self {
        self.detail = Some(detail);
        self
    }

    /// Workflow #381 A R1′: one deadline for the whole session. The connect and every later
    /// exchange wait at most until `deadline` (and never longer than their own timeout); an
    /// exchange that starts at or after it waits 1 ms, so it fails with its ordinary timeout.
    pub fn with_deadline(mut self, deadline: Instant) -> Self {
        self.deadline = Some(deadline);
        self
    }

    pub const fn io_timeout(&self) -> Duration {
        self.io_timeout
    }

    pub const fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    pub fn with_io_timeout(mut self, io_timeout: Duration) -> Self {
        self.io_timeout = io_timeout;
        self
    }

    pub fn with_maximum_frame_bytes(mut self, maximum_frame_bytes: usize) -> Self {
        self.maximum_frame_bytes = maximum_frame_bytes;
        self
    }

    pub fn with_backend_open_timeout(mut self, backend_open_timeout: Duration) -> Self {
        self.backend_open_timeout = backend_open_timeout;
        self
    }

    pub fn state_root(&self) -> &Path {
        &self.state_root
    }

    fn validate(&self) -> RuntimeClientResult<()> {
        if self.state_root.as_os_str().is_empty()
            || self.io_timeout.is_zero()
            || self.io_timeout > MAX_RUNTIME_IO_TIMEOUT
            || self.backend_open_timeout.is_zero()
            || self.backend_open_timeout > MAX_BACKEND_OPEN_TIMEOUT
            || self.maximum_frame_bytes == 0
            || self.maximum_frame_bytes > DEFAULT_RUNTIME_MAX_FRAME_BYTES
            || !self.channel().is_valid()
        {
            return Err(RuntimeClientError::fatal(
                ClientCode::RuntimeClientConfigInvalid,
                ClientLocation::ConnectRuntime.location(),
            ));
        }
        Ok(())
    }
}

impl fmt::Debug for RuntimeClientConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeClientConfig")
            .field("state_root", &"<redacted>")
            .field("channel", &self.channel)
            .field("via", &self.via)
            .field("initiator", &self.initiator)
            .field("actor", &self.actor)
            .field("source", &self.source)
            .field("io_timeout", &self.io_timeout)
            .field("backend_open_timeout", &self.backend_open_timeout)
            .field("maximum_frame_bytes", &self.maximum_frame_bytes)
            .field("deadline", &self.deadline)
            .field("detail", &self.detail)
            .finish()
    }
}

struct RuntimeConnection {
    stream: TcpStream,
    /// Allocated only when preparing a binding. No prepared write survives a reconnect.
    binding_transport: Option<Arc<()>>,
    ids: IdentifierIssuer,
    /// Workflow #389 U-2: the binding every connection of this session declares.
    channel: ChannelBinding,
    /// Workflow #389 U-2: the Runtime dropped the connection on `BindChannel` (an actingd
    /// before U-2); later reconnects of this client send no `BindChannel`.
    channel_unsupported: bool,
    /// A confirmed `window_for` open dedicates this connection to that window. A dropped
    /// receipt here is not evidence of an old decoder and must not clear the failure latch.
    device_window: bool,
    actor: EventActor,
    source: EventSource,
    io_timeout: Duration,
    backend_open_timeout: Duration,
    maximum_frame_bytes: usize,
    deadline: Option<Instant>,
    detail: Option<Detail>,
    terminal_error: Option<RuntimeClientError>,
}

struct RuntimeClientShared {
    info: RuntimeInfo,
    state_root: PathBuf,
    connection: Mutex<RuntimeConnection>,
}

/// Cloneable handle to one connection-bound Runtime IPC session.
#[derive(Clone)]
pub struct RuntimeClient {
    shared: Arc<RuntimeClientShared>,
    correlation: Option<IssuedCorrelationId>,
}

/// Read-only project projection client. It exposes neither device operations nor ledger writes.
#[derive(Clone)]
pub struct RuntimeProjectClient {
    client: RuntimeClient,
}

/// Correlation-scoped authoring ingress. Runtime remains the only global-ledger writer.
#[derive(Clone)]
pub struct RuntimeAuthoringSession {
    client: RuntimeClient,
    correlation: IssuedCorrelationId,
}

/// Correlation-scoped Lab adapter for Runtime-owned capture, scheduling, input, and ledger facts.
#[derive(Clone)]
pub struct RuntimeDebugSession {
    client: RuntimeClient,
    correlation: IssuedCorrelationId,
}

/// Host receipt plus its correlation-scoped durable ledger projection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeFlowOutput {
    receipt: RuntimeReceipt,
    events: Vec<ProjectedEvent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    official_ocr_projection: Option<RuntimeOfficialOcrProjection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    official_ocr_fields_projection: Option<RuntimeOfficialOcrFieldsProjection>,
}

/// One contained task whose identity exists before its frame is written (Workflow #338 R2).
/// Only `submit_prepared` on the client handle that prepared it writes it, once.
#[must_use = "a prepared contained task runs only through submit_prepared"]
pub struct PreparedContainedTask {
    shared: Arc<RuntimeClientShared>,
    selected_correlation: Option<CorrelationId>,
    instance_alias: String,
    holder: HolderId,
    response_timeout: Duration,
    runtime_request: RuntimeRequest,
}

impl PreparedContainedTask {
    pub const fn request_id(&self) -> RequestId {
        self.runtime_request.request_id()
    }

    pub const fn correlation_id(&self) -> CorrelationId {
        self.runtime_request.correlation_id()
    }

    pub const fn holder(&self) -> HolderId {
        self.holder
    }
}

impl fmt::Debug for PreparedContainedTask {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PreparedContainedTask")
            .field("request_id", &self.request_id())
            .field("correlation_id", &self.correlation_id())
            .finish()
    }
}

/// The result of `cancel_contained_task_and_reset`: the last cancellation status observed and
/// the reset, which is `None` while the run is still pending.
#[must_use = "inspect the cancellation status and the reset"]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainedTaskCancelAndReset {
    pub status: ContainedTaskCancellationStatus,
    pub reset: Option<ContainedTaskResetOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainedTaskResetOutcome {
    /// `safe_reset` completed after this call saw the run end cancelled by a client.
    Done,
    /// The run ended otherwise, or had ended before this call; no reset was sent.
    NotNeeded,
    /// The reset was sent and failed; the failure is kept, not retried.
    Failed(RuntimeClientError),
}

/// The result of `configure_settings` (Workflow #429 R-0c, register §1.216): each changed key as
/// it is in effect afterwards, in request order, and the settings' version after the change
/// (`SettingsConfigured.config_version`, the `expected_version` of the next change; an opaque
/// token compared only for equality), absent while the Runtime does not fill it (before R-4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredSettings {
    pub settings: Vec<actingcommand_contract::ConfiguredSetting>,
    pub config_version: Option<u64>,
}

/// The result of `stop_instance_run` (Workflow #429 R-0c, register §1.216): the stop the
/// Runtime answered and its completed receipt's outcome, unchanged. A failed reset
/// (`reset: failed`) carries its failure's code in that outcome, where R-6's contract puts it,
/// so the caller shows why without another read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoppedRun {
    pub stopped: actingcommand_contract::InstanceRunStop,
    pub outcome: Outcome,
}

/// #480 PG-2c (register §1.472, `runtime-client` 12): what `pause_scheduling_as` answers: the
/// `SchedulingPaused` result and its completed receipt's outcome, unchanged. A `stand` pause that
/// answered before its instance was quiet carries `scheduling_pause_standing` (its stage and what
/// is in the way) as the success code's cause, so the caller shows it without another read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchedulingPauseAnswer {
    pub result: RuntimeResult,
    pub outcome: Outcome,
}

/// #480 PG-2d (register §1.481; no wire change, `runtime-client` stays 12): what
/// `resume_scheduling_as` and `resume_scheduling_expected_as` answer, in the shape of
/// [`SchedulingPauseAnswer`]: the `SchedulingResumed` result and its completed receipt's outcome,
/// unchanged. A resume that ran no reconnect carries one cause of three on its success code, so the
/// caller can say "resumed; not reconnected" without another read: a person's pause that was not
/// quiet yet, `scheduling_resume_without_reconnect`; (Workflow #479 F-2) an instance whose device
/// system has no backend in this build, an iOS handset, `scheduling_resume_without_backend`; or
/// (RESUME-DEFER, Runtime 0.12.164) a member of a device group whose device another member held,
/// its reconnect deferred until the device is free, `scheduling_resume_reconnect_deferred`. An
/// ordinary resume carries none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchedulingResumeAnswer {
    pub result: RuntimeResult,
    pub outcome: Outcome,
}

/// The only writes made by the Lab's hot-only emulator installer. The wire requests
/// are the existing ones. A return can lift only a specific pause in this epoch.
#[derive(Clone, Copy)]
pub enum InstallInstanceWrite<'a> {
    Pause { alias: &'a str, drain_ms: u64 },
    Apply { config_sha256: &'a str },
    Return { alias: &'a str, revision: u64 },
}

/// Since 0.12.197 (no wire change): what `realtime_control_as` answers, in the shape of
/// [`SchedulingPauseAnswer`]: the Runtime's answer and its completed receipt's outcome, unchanged. A
/// `hand_over` completed with a warning (`realtime_hand_over_unresumed`,
/// `realtime_hand_over_unwatched`, `realtime_hand_over_unrecorded`) carries it as the success code's
/// cause; the last one the answer does not say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealtimeControlCompleted {
    pub answer: actingcommand_contract::RealtimeControlAnswer,
    pub outcome: Outcome,
}

/// The result of `instance_fact_snapshot_by_prefix` (Workflow #428 S168-LB1a): the view, the
/// read's state source, and the instance's records before the request's key prefix kept some of
/// them (`None` for a read without one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceFactRead {
    pub snapshot: actingcommand_contract::InstanceFactView,
    pub source: actingcommand_contract::RuntimeStateSource,
    pub records_total: Option<u32>,
}

/// The result of `instance_fact_snapshot_page` (Workflow #503 FACT-P, `runtime-client` 16): the
/// page as an `InstanceFactRead` of its records, how many records the view held when the page was
/// read (after the key prefix), and the next page's cursor, `None` on the last page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceFactPageRead {
    pub read: InstanceFactRead,
    pub view_records: u32,
    pub next: Option<actingcommand_contract::InstanceFactCursor>,
}

/// The result of `instance_fact_snapshot_whole` (Workflow #503 FACT-P fix round 1, ruling 4): the
/// instance's facts whole, and whether its view changed while its pages were read (always `false`
/// for a read answered in one frame, which is one instant's view).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceFactWholeRead {
    pub read: InstanceFactRead,
    pub view_changed: bool,
}

/// FACT-PREFIX (`runtime-client` 27): the Runtime's own facts whose key starts with one of the
/// read's prefixes, the settings' version read with them (absent while the Runtime fills none), and
/// how many records the store held before the prefixes kept some of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeFactRead {
    pub snapshot: RuntimeFactSnapshot,
    pub config_version: Option<u64>,
    pub records_total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrFieldsProjection {
    schema_version: &'static str,
    run_id: RunId,
    task_id: TaskId,
    report_artifact: ProjectedArtifactReference,
    report_created_event_id: EventId,
    report_verified_event_id: EventId,
    declaration: OcrFieldsDeclaration,
    observations: Vec<RuntimeOfficialOcrObservation>,
    records: Vec<RuntimeOfficialOcrFieldRecord>,
    failure: Option<OcrFieldReason>,
    /// One entry per provider binding (Workflow #360: each target keeps one model).
    provider_executions: Vec<RuntimeOfficialOcrProviderExecution>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrFieldRecord {
    frame_artifact: Option<ProjectedArtifactReference>,
    frame_id: FrameId,
    frame_index: u32,
    page_id: String,
    group: String,
    observation_artifact: ProjectedArtifactReference,
    fields: Vec<OcrFieldResult>,
}

/// Authoritative OCR comparison and provider facts resolved from this run's durable artifacts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrProjection {
    schema_version: &'static str,
    run_id: RunId,
    task_id: TaskId,
    comparison_artifact: ProjectedArtifactReference,
    comparison_artifact_created_event_id: EventId,
    comparison_artifact_created_sequence: u64,
    comparison_artifact_verified_event_id: EventId,
    comparison_artifact_verified_sequence: u64,
    observations: Vec<RuntimeOfficialOcrObservation>,
    summary: RuntimeOfficialOcrSummary,
    /// One entry per provider binding (Workflow #360: each target keeps one model).
    provider_executions: Vec<RuntimeOfficialOcrProviderExecution>,
    comparison: RuntimeOfficialOcrComparison,
}

/// One durable OCR observation and its complete target coverage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrObservation {
    frame_artifact: Option<ProjectedArtifactReference>,
    frame_id: FrameId,
    frame_index: u32,
    artifact: ProjectedArtifactReference,
    artifact_created_event_id: EventId,
    artifact_created_sequence: u64,
    artifact_verified_event_id: EventId,
    artifact_verified_sequence: u64,
    target_ids: Vec<String>,
}

/// Stable human- and machine-readable index over the complete comparison payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrSummary {
    unique_canonical_count: usize,
    canonical_names: Vec<String>,
    screen_coverage: Vec<RuntimeOfficialOcrScreenCoverage>,
    duplicates: Vec<RuntimeOfficialOcrDuplicate>,
    unmatched_raw_readings: Vec<RuntimeOfficialOcrUnmatchedReading>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrScreenCoverage {
    frame_index: u32,
    target_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrDuplicate {
    name: String,
    occurrences: u32,
}

/// Complete authoritative comparison emitted by the execution owner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrComparison {
    schema_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target_ids: Option<Vec<String>>,
    truth_set_path: String,
    normalization: RuntimeOfficialOcrNormalization,
    comparison: RuntimeOfficialOcrComparisonMode,
    outcome_key: String,
    frames_collected: u32,
    items_collected: u32,
    discarded_empty_items: u32,
    total_observed_utf8_bytes: u64,
    exact_match: bool,
    truth: Vec<String>,
    observed: Vec<RuntimeOfficialOcrObservedValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    classification_contract: Option<RuntimeOfficialOcrClassificationContract>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mapping_evidence: Option<Vec<RuntimeOfficialOcrMappingEvidence>>,
    missed: Vec<String>,
    unexpected: Vec<String>,
    duplicates: Vec<RuntimeOfficialOcrDuplicateEvidence>,
}

impl Eq for RuntimeOfficialOcrComparison {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeOfficialOcrNormalization {
    TrimLowercaseV1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeOfficialOcrComparisonMode {
    ExactSetV1,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrObservedValue {
    value: String,
    occurrences: u32,
    confidences: Vec<Option<f32>>,
}

impl Eq for RuntimeOfficialOcrObservedValue {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrClassificationContract {
    predicate: String,
    max_substitutions: u8,
    max_retry_index: u32,
    max_candidate_checks: u64,
    candidate_checks: u64,
    max_scalar_comparisons: u64,
    scalar_comparisons: u64,
    max_candidate_witnesses: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrMappingEvidence {
    frame_index: u32,
    retry_index: u32,
    target_id: String,
    raw_text: String,
    normalized_text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    canonical: Option<String>,
    confidence: Option<f32>,
    candidate_count: u32,
    candidates: Vec<RuntimeOfficialOcrCandidateEvidence>,
    disposition: RuntimeOfficialOcrMappingDisposition,
}

impl Eq for RuntimeOfficialOcrMappingEvidence {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrCandidateEvidence {
    canonical: String,
    differing_scalars: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeOfficialOcrMappingDisposition {
    CanonicalExact,
    AliasExact,
    TolerantUnique,
    RetryRequiredAbsent,
    RetryRequiredAmbiguous,
    UnmatchedAfterRetry,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrDuplicateEvidence {
    value: String,
    occurrences: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrUnmatchedReading {
    frame_index: u32,
    retry_index: u32,
    target_id: String,
    raw_text: String,
    normalized_text: String,
    disposition: RuntimeOfficialOcrMappingDisposition,
}

/// Actual provider stream binding plus the persisted invocation witnesses for this run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrProviderExecution {
    requested_provider: RuntimeOfficialOcrProviderKind,
    actual_provider: RuntimeOfficialOcrProviderKind,
    requested_cuda_ordinal: Option<u32>,
    requested_cuda_identity: Option<String>,
    actual_cuda_ordinal: Option<u32>,
    actual_cuda_identity: Option<String>,
    provider_implementation: String,
    provider_binary_sha256: String,
    runtime_version: String,
    model_ref: String,
    model_sha256: String,
    cpu_ep_registered: bool,
    cpu_fallback_disabled: bool,
    fallback_forbidden: bool,
    fallback_observed: Option<bool>,
    strict_no_fallback: bool,
    complete: bool,
    session_id: String,
    session_generation: u64,
    evidence: Vec<RuntimeOfficialOcrProviderEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeOfficialOcrProviderEvidence {
    frame_index: u32,
    target_id: String,
    invocation_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeOfficialOcrProviderKind {
    Cpu,
    Cuda,
    /// Workflow #407 GPU-1 C (design `rd-1031/perf-407/design-gpu1.md` §2.4): ONNX Runtime's
    /// DirectML execution provider, read in exactly the recognition pack's two bindings.
    Directml,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaseAdmission {
    Granted(LeaseToken),
    Queued(LeaseQueueStatus),
}

/// Typed client projection of one strategic report preparation completed by resident Runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeStrategicPlan {
    report: ProjectedArtifactReference,
    projection: StrategicProjection,
    proposal: Option<CatalogProposal>,
    preview: Option<ProposalPreview>,
}

impl RuntimeStrategicPlan {
    pub const fn report(&self) -> &ProjectedArtifactReference {
        &self.report
    }

    pub const fn projection(&self) -> &StrategicProjection {
        &self.projection
    }

    pub const fn proposal(&self) -> Option<&CatalogProposal> {
        self.proposal.as_ref()
    }

    pub const fn preview(&self) -> Option<&ProposalPreview> {
        self.preview.as_ref()
    }
}

/// Typed maintenance query converted to the policy-independent wire envelope at send time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PredictiveMaintenanceRequest {
    transport: RuntimeMaintenanceQuery,
}

impl PredictiveMaintenanceRequest {
    pub fn new(
        instance_id: impl Into<String>,
        task_id: impl Into<String>,
        fact_scope: FactScope,
        fact_key: impl Into<String>,
        as_of_ledger_position: u64,
        as_of_unix_ms: u64,
        trend_policy: MaintenanceTrendPolicy,
    ) -> RuntimeClientResult<Self> {
        trend_policy.validate().map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::MaintenanceTrendPolicyInvalid,
                ClientLocation::BuildPredictiveMaintenanceRequest.location(),
            )
        })?;
        let policy = encode_policy_document(
            RuntimePlanningDocumentKind::MaintenanceTrendPolicy,
            &trend_policy,
            ClientLocation::BuildPredictiveMaintenanceRequest.location(),
        )?;
        let transport = RuntimeMaintenanceQuery::new(
            instance_id,
            task_id,
            fact_scope,
            fact_key,
            as_of_ledger_position,
            as_of_unix_ms,
            policy,
        )
        .map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::PredictiveMaintenanceRequestInvalid,
                ClientLocation::BuildPredictiveMaintenanceRequest.location(),
            )
        })?;
        Ok(Self { transport })
    }
}

/// Selects one committed material for `RuntimeClient::read_material_complete`, mirroring the
/// offline `LedgerArtifactSelection`; the helper chooses every range and reply bound itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeMaterialSelection {
    pub event: actingcommand_contract::LedgerEventPosition,
    pub artifact_id: actingcommand_contract::ArtifactId,
    pub snapshot_position: u64,
    pub sha256: String,
    pub byte_count: u64,
    pub run_id: Option<RunId>,
    pub frame_id: Option<FrameId>,
    pub request_id: Option<RequestId>,
    pub correlation_id: Option<CorrelationId>,
}

/// A complete online material result. Only Verified owns bytes; an unfinished assembly is dropped.
/// `failure` is the Runtime's typed range failure when a receipt carried one, and `error` is the
/// client error that ended the assembly (refusal, transport or client-side verification).
#[must_use = "inspect material availability and failure before consuming the result"]
#[derive(Clone, PartialEq, Eq)]
pub enum RuntimeMaterialCompleteResult {
    Verified {
        source: actingcommand_contract::RuntimeMaterialReadSource,
        bytes: Vec<u8>,
    },
    NotProvided {
        source: Option<actingcommand_contract::RuntimeMaterialReadSource>,
        limit: actingcommand_contract::RuntimeMaterialReadLimit,
        failure: Option<actingcommand_contract::RuntimeMaterialReadFailure>,
        error: Option<RuntimeClientError>,
    },
    Failed {
        source: Option<actingcommand_contract::RuntimeMaterialReadSource>,
        state: actingcommand_contract::RuntimeMaterialReadState,
        failure: Option<actingcommand_contract::RuntimeMaterialReadFailure>,
        error: RuntimeClientError,
    },
}

impl RuntimeFlowOutput {
    pub const fn receipt(&self) -> &RuntimeReceipt {
        &self.receipt
    }

    pub fn events(&self) -> &[ProjectedEvent] {
        &self.events
    }

    pub const fn official_ocr_projection(&self) -> Option<&RuntimeOfficialOcrProjection> {
        self.official_ocr_projection.as_ref()
    }

    pub const fn official_ocr_fields_projection(
        &self,
    ) -> Option<&RuntimeOfficialOcrFieldsProjection> {
        self.official_ocr_fields_projection.as_ref()
    }
}

impl RuntimeOfficialOcrFieldsProjection {
    pub const fn run_id(&self) -> RunId {
        self.run_id
    }
    pub const fn task_id(&self) -> TaskId {
        self.task_id
    }
    pub fn declaration(&self) -> &OcrFieldsDeclaration {
        &self.declaration
    }
    pub fn records(&self) -> &[RuntimeOfficialOcrFieldRecord] {
        &self.records
    }
    pub const fn failure(&self) -> Option<OcrFieldReason> {
        self.failure
    }
    pub fn report_artifact(&self) -> &ProjectedArtifactReference {
        &self.report_artifact
    }
}

impl RuntimeOfficialOcrFieldRecord {
    pub const fn frame_id(&self) -> FrameId {
        self.frame_id
    }
    pub const fn frame_index(&self) -> u32 {
        self.frame_index
    }
    pub fn page_id(&self) -> &str {
        &self.page_id
    }
    pub fn group(&self) -> &str {
        &self.group
    }
    pub fn fields(&self) -> &[OcrFieldResult] {
        &self.fields
    }
    pub fn observation_artifact(&self) -> &ProjectedArtifactReference {
        &self.observation_artifact
    }
}

impl RuntimeOfficialOcrProjection {
    pub const fn run_id(&self) -> RunId {
        self.run_id
    }

    pub const fn task_id(&self) -> TaskId {
        self.task_id
    }

    pub const fn comparison_artifact(&self) -> &ProjectedArtifactReference {
        &self.comparison_artifact
    }

    pub const fn comparison_artifact_created_sequence(&self) -> u64 {
        self.comparison_artifact_created_sequence
    }

    pub const fn comparison_artifact_created_event_id(&self) -> EventId {
        self.comparison_artifact_created_event_id
    }

    pub const fn comparison_artifact_verified_sequence(&self) -> u64 {
        self.comparison_artifact_verified_sequence
    }

    pub const fn comparison_artifact_verified_event_id(&self) -> EventId {
        self.comparison_artifact_verified_event_id
    }

    pub fn observations(&self) -> &[RuntimeOfficialOcrObservation] {
        &self.observations
    }

    pub const fn summary(&self) -> &RuntimeOfficialOcrSummary {
        &self.summary
    }

    pub fn provider_executions(&self) -> &[RuntimeOfficialOcrProviderExecution] {
        &self.provider_executions
    }

    pub const fn comparison(&self) -> &RuntimeOfficialOcrComparison {
        &self.comparison
    }
}

impl RuntimeOfficialOcrObservation {
    pub const fn frame_id(&self) -> FrameId {
        self.frame_id
    }

    pub const fn frame_index(&self) -> u32 {
        self.frame_index
    }

    pub const fn artifact(&self) -> &ProjectedArtifactReference {
        &self.artifact
    }

    pub const fn artifact_created_sequence(&self) -> u64 {
        self.artifact_created_sequence
    }

    pub const fn artifact_created_event_id(&self) -> EventId {
        self.artifact_created_event_id
    }

    pub const fn artifact_verified_sequence(&self) -> u64 {
        self.artifact_verified_sequence
    }

    pub const fn artifact_verified_event_id(&self) -> EventId {
        self.artifact_verified_event_id
    }

    pub fn target_ids(&self) -> &[String] {
        &self.target_ids
    }
}

impl RuntimeClient {
    pub fn connect(config: RuntimeClientConfig) -> RuntimeClientResult<Self> {
        config.validate()?;
        let info = read_runtime_info(config.state_root())?;
        let address = info.socket_addr().map_err(|_| {
            RuntimeClientError::fatal(
                SharedCode::RuntimeInfoInvalid,
                ClientLocation::ConnectRuntime.location(),
            )
        })?;
        let stream = connect_runtime_stream(
            address,
            within_deadline(config.io_timeout, config.deadline),
            ClientLocation::ConnectRuntime.location(),
        )?;
        let channel = config.channel();
        let client = Self {
            shared: Arc::new(RuntimeClientShared {
                info,
                state_root: config.state_root,
                connection: Mutex::new(RuntimeConnection {
                    stream,
                    binding_transport: None,
                    ids: IdentifierIssuer::new().map_err(|_| {
                        RuntimeClientError::fatal(
                            ClientCode::RuntimeIdentifierIssuerFailed,
                            ClientLocation::ConnectRuntime.location(),
                        )
                    })?,
                    channel,
                    channel_unsupported: false,
                    device_window: false,
                    actor: config.actor,
                    source: config.source,
                    io_timeout: config.io_timeout,
                    backend_open_timeout: config.backend_open_timeout,
                    maximum_frame_bytes: config.maximum_frame_bytes,
                    deadline: config.deadline,
                    detail: config.detail,
                    terminal_error: None,
                }),
            }),
            correlation: None,
        };
        client.handshake(ClientLocation::ConnectRuntime.location())?;
        Ok(client)
    }

    /// The handshake of every new connection (Workflow #389 U-2, model section 3.2 rule 2):
    /// `Health` checks the owner epoch, then `BindChannel` binds the session's channel. `connect`,
    /// `reconnect_in_owner_epoch` and `recover_contained_task_timeout` all call it, so a
    /// reconnect keeps the channel and (Workflow #434 LAB-6S1a) the initiator. Another owner
    /// epoch latches `runtime_owner_epoch_changed`.
    fn handshake(&self, operation: Location) -> RuntimeClientResult<()> {
        if self.health()? != self.shared.info.owner_epoch() {
            let error = RuntimeClientError::fatal(ClientCode::RuntimeOwnerEpochChanged, operation);
            return Err(self.connection(operation)?.latch(error));
        }
        self.bind_channel()
    }

    /// `BindChannel` on this connection (Workflow #389 U-2). An actingd before U-2 cannot decode
    /// it and drops the connection without a receipt (`send_or_dropped`): the client then
    /// reconnects once in the same owner epoch, goes on unbound, reports
    /// `client_channel_unsupported` once per process through the frontend's reporter and sends no
    /// `BindChannel` on its later reconnects (model section 3.2 rule 8). Every other failure, a
    /// refusal included, is returned. Workflow #434 LAB-6S1a: a Lab session's initiator is sent
    /// with the channel, and an answer that does not echo both is refused as a channel that does
    /// not match.
    fn bind_channel(&self) -> RuntimeClientResult<()> {
        const OPERATION: Location = ClientLocation::RuntimeBindChannel.location();
        let channel = {
            let connection = self.connection(OPERATION)?;
            if connection.channel_unsupported {
                return Ok(());
            }
            connection.channel
        };
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::BindChannel {
                channel: channel.channel,
                via: channel.via,
                initiator: channel.initiator.map(DeclaredInitiator::from),
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::ChannelBound {
                    channel: bound,
                    via,
                    initiator,
                } if bound == channel.channel
                    && via == channel.via
                    && initiator == channel.initiator =>
                {
                    Ok(())
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => {
                self.connection(OPERATION)?.channel_unsupported = true;
                self.reconnect_in_owner_epoch(OPERATION)
                    .map_err(|reconnect| error.with_related(reconnect))?;
                report_channel_unsupported(
                    &Outcome::new(ClientCode::ClientChannelUnsupported).operation(OPERATION),
                );
                Ok(())
            }
        }
    }

    /// Whether this client goes on unbound because its Runtime does not know `BindChannel`
    /// (Workflow #389 U-2, `client_channel_unsupported`).
    pub fn channel_unsupported(&self) -> RuntimeClientResult<bool> {
        Ok(self
            .connection(ClientLocation::RuntimeBindChannel.location())?
            .channel_unsupported)
    }

    pub fn runtime_info(&self) -> &RuntimeInfo {
        &self.shared.info
    }

    /// Checks that the selected state root still names the exact Runtime this client reached.
    /// Reuses the bounded discovery read; it does not reconnect or follow a replacement owner.
    pub fn verify_current_owner(&self, state_root: &Path) -> RuntimeClientResult<()> {
        const OPERATION: Location = ClientLocation::DiscoverRuntime.location();
        let changed = || RuntimeClientError::fatal(ClientCode::RuntimeOwnerEpochChanged, OPERATION);
        let address = self.shared.info.socket_addr().map_err(|_| changed())?;
        if state_root != self.shared.state_root.as_path()
            || read_runtime_info(state_root)? != self.shared.info
            || self
                .connection(OPERATION)?
                .stream
                .peer_addr()
                .map_err(|_| changed())?
                != address
        {
            return Err(changed());
        }
        Ok(())
    }

    /// Starts a new local interaction on this same connection. Each operation still has its own request.
    pub fn begin_interaction(&self) -> RuntimeClientResult<Self> {
        let correlation = self
            .connection(ClientLocation::BeginInteraction.location())?
            .issue_correlation(ClientLocation::BeginInteraction.location(), None)?;
        Ok(Self {
            shared: Arc::clone(&self.shared),
            correlation: Some(correlation),
        })
    }

    /// Observes this handle's selected correlation; it grants no additional authority.
    pub fn correlation_id(&self) -> Option<CorrelationId> {
        self.correlation.as_ref().map(|value| *value.transport())
    }

    pub fn health(&self) -> RuntimeClientResult<OwnerEpoch> {
        match self.execute(
            ClientLocation::RuntimeHealth.location(),
            RuntimeOperation::Health,
        )? {
            RuntimeResult::Health { owner_epoch } => Ok(owner_epoch),
            _ => Err(self.unexpected_result(ClientLocation::RuntimeHealth.location())),
        }
    }

    /// Submits once to the owner frozen at connect time. Accepted is not a close result.
    pub fn request_shutdown(&self) -> RuntimeClientResult<RuntimeReceipt> {
        let target = self.shared.info.shutdown_target();
        let receipt = self
            .execute_receipt(
                ContractLocation::RequestRuntimeShutdown.location(),
                RuntimeOperation::RequestShutdown { target },
                None,
            )
            .map_err(|error| {
                if error.projection().is_some() {
                    error
                } else {
                    RuntimeClientError::fatal(
                        ClientCode::RuntimeShutdownReceiptUnconfirmed,
                        ContractLocation::RequestRuntimeShutdown.location(),
                    )
                    .with_related(error)
                }
            })?;
        if !matches!(receipt.result(), Some(RuntimeResult::ShutdownAccepted { target: accepted }) if *accepted == target)
        {
            return Err(self.unexpected_result(ContractLocation::RequestRuntimeShutdown.location()));
        }
        Ok(receipt)
    }

    pub fn status(&self) -> RuntimeClientResult<RuntimeControlPlaneStatus> {
        match self.execute(
            ClientLocation::RuntimeStatus.location(),
            RuntimeOperation::status(),
        )? {
            RuntimeResult::Status { status } => Ok(status),
            _ => Err(self.unexpected_result(ClientLocation::RuntimeStatus.location())),
        }
    }

    /// FGBG-1 (`runtime-client` 25): [`Self::status`] that asks `emulator_host.pending_move` too
    /// (`Status.with_pending_move`). A caller sends it only to a Runtime whose manifest declares
    /// `runtime-client` 25 or later; a Runtime that does not know the member and drops the
    /// connection is reported as `runtime_operation_unsupported`, as `pool_view` reports it.
    pub fn status_with_pending_move(&self) -> RuntimeClientResult<RuntimeControlPlaneStatus> {
        self.extended_status(RuntimeOperation::status_with_pending_move())
    }

    /// Asks for each instance pause's deadline, if any, on a console connection. Set
    /// `with_pending_move` to ask for the pending move in the same read. Call only when the
    /// connected Runtime's manifest includes `runtime-client` 49. An older Runtime that drops
    /// the request is reported as for [`Self::status_with_pending_move`]; no read is replayed.
    pub fn status_with_pause_expiry(
        &self,
        with_pending_move: bool,
    ) -> RuntimeClientResult<RuntimeControlPlaneStatus> {
        self.extended_status(RuntimeOperation::status_with_pause_expiry(
            with_pending_move,
        ))
    }

    /// The effective phone bindings, including unbound handsets, from the same registry read
    /// as the status. Call only when this Runtime's manifest includes `runtime-client` 50.
    /// A dropped request is handled as for [`Self::status_with_pending_move`], without replay.
    pub fn status_with_handset_bindings(&self) -> RuntimeClientResult<RuntimeControlPlaneStatus> {
        self.extended_status(RuntimeOperation::status_with_handset_bindings())
    }

    /// Workflow #526 standby read: [`Self::status`] that asks how each instance's standby stands
    /// too (`RuntimeInstanceStatus::standby`), in the same read as the pending move and the pause
    /// deadlines where the caller shows those. An idle check that holds them longer than a status
    /// waits costs the answer the standbys alone, and it says so
    /// (`RuntimeControlPlaneStatus::standby_unread`). Call only when the connected Runtime's manifest
    /// includes `runtime-client` 53. A dropped request is handled as for
    /// [`Self::status_with_pending_move`], without replay.
    pub fn status_with_standby(
        &self,
        with_pending_move: bool,
        with_pause_expiry: bool,
    ) -> RuntimeClientResult<RuntimeControlPlaneStatus> {
        self.extended_status(RuntimeOperation::status_with_standby(
            with_pending_move,
            with_pause_expiry,
        ))
    }

    fn extended_status(
        &self,
        request: RuntimeOperation,
    ) -> RuntimeClientResult<RuntimeControlPlaneStatus> {
        const OPERATION: Location = ClientLocation::RuntimeStatus.location();
        match self.send_or_dropped(OPERATION, request)? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::Status { status } => Ok(status),
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Re-runs the provider's instance discovery through the Runtime and returns every
    /// reported instance with its bound alias. Binds nothing; see `DiscoverInstances`.
    pub fn discover_instances(&self) -> RuntimeClientResult<RuntimeInstanceDiscovery> {
        match self.execute_with_timeout(
            ContractLocation::DiscoverInstances.location(),
            RuntimeOperation::DiscoverInstances,
            Some(INSTANCE_DISCOVERY_RESPONSE_TIMEOUT),
        )? {
            RuntimeResult::InstancesDiscovered { discovery } => Ok(discovery),
            _ => Err(self.unexpected_result(ContractLocation::DiscoverInstances.location())),
        }
    }

    /// Reads the sealed image of the Runtime's own fact store at the ledger's latest sequence.
    pub fn runtime_fact_snapshot(&self) -> RuntimeClientResult<RuntimeFactSnapshot> {
        self.runtime_fact_snapshot_versioned()
            .map(|(snapshot, _)| snapshot)
    }

    /// Reads the sealed image of the Runtime's own fact store, as [`Self::runtime_fact_snapshot`]
    /// does, with the settings' version beside it (Workflow #429 R-0c, register §1.216:
    /// `RuntimeFactSnapshot.config_version`, the `expected_version` of the next
    /// `configure_settings`; an opaque token compared only for equality), absent while the
    /// Runtime does not fill it (before R-4).
    pub fn runtime_fact_snapshot_versioned(
        &self,
    ) -> RuntimeClientResult<(RuntimeFactSnapshot, Option<u64>)> {
        match self.execute(
            ClientLocation::RuntimeFactSnapshot.location(),
            RuntimeOperation::runtime_fact_snapshot(),
        )? {
            RuntimeResult::RuntimeFactSnapshot {
                snapshot,
                config_version,
                records_total: None,
            } => Ok((snapshot, config_version)),
            _ => Err(self.unexpected_result(ClientLocation::RuntimeFactSnapshot.location())),
        }
    }

    /// FACT-PREFIX (`runtime-client` 27; `contracts/runtime-fact-store.md`, "Read operation"): the
    /// Runtime's own facts whose key starts with one of `key_prefixes`, which the Runtime keeps
    /// before it builds and measures its answer (a store whose whole image is over one frame is
    /// answered for prefixes whose records fit), with `records_total`, the store's records before
    /// them. A caller sends it only to a Runtime whose manifest declares `runtime-client` 27 or
    /// later: a Runtime of 26 or lower passes over the member and answers the whole store, without
    /// `records_total`, which this read refuses as an unexpected result, as it refuses an answer
    /// that holds a record no prefix starts.
    pub fn runtime_fact_snapshot_by_prefixes<S: AsRef<str>>(
        &self,
        key_prefixes: &[S],
    ) -> RuntimeClientResult<RuntimeFactRead> {
        const OPERATION: Location = ClientLocation::RuntimeFactSnapshot.location();
        let kept = |key: &str| {
            key_prefixes
                .iter()
                .any(|prefix| key.starts_with(prefix.as_ref()))
        };
        match self.execute(
            OPERATION,
            RuntimeOperation::runtime_fact_snapshot_by_prefixes(key_prefixes),
        )? {
            RuntimeResult::RuntimeFactSnapshot {
                snapshot,
                config_version,
                records_total: Some(records_total),
            } if snapshot.records.iter().all(|record| kept(&record.key)) => Ok(RuntimeFactRead {
                snapshot,
                config_version,
                records_total,
            }),
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// FACT-PREFIX (`runtime-client` 27; `contracts/runtime-fact-store.md`, "Read operation"): the
    /// Runtime's own facts whose key starts with one of `key_prefixes`, read the one way its
    /// revision allows. With `by_prefixes`, which the caller sets only for a Runtime whose manifest
    /// declares `runtime-client` 27 or later, the Runtime keeps them
    /// ([`Self::runtime_fact_snapshot_by_prefixes`]). Otherwise the whole read every revision
    /// answers ([`Self::runtime_fact_snapshot_versioned`]), its failure (a store whose whole image
    /// is over one frame is refused `runtime_fact_snapshot_too_large_for_frame`) answered as it is,
    /// and they are kept here, in the same order; `records_total` the whole image's count.
    pub fn runtime_fact_snapshot_kept<S: AsRef<str>>(
        &self,
        key_prefixes: &[S],
        by_prefixes: bool,
    ) -> RuntimeClientResult<RuntimeFactRead> {
        if by_prefixes {
            return self.runtime_fact_snapshot_by_prefixes(key_prefixes);
        }
        let (mut snapshot, config_version) = self.runtime_fact_snapshot_versioned()?;
        let records_total = u32::try_from(snapshot.records.len()).unwrap_or(u32::MAX);
        snapshot.records.retain(|record| {
            key_prefixes
                .iter()
                .any(|prefix| record.key.starts_with(prefix.as_ref()))
        });
        Ok(RuntimeFactRead {
            snapshot,
            config_version,
            records_total,
        })
    }

    /// Reads one instance's facts (`InstanceFactSnapshot`, Workflow #389 MCP-4, register W2):
    /// every active record that applies to the registered instance `instance_alias`, the server
    /// and game the Runtime resolved for it, and the read's state source (register W1). Read-only:
    /// the Runtime records nothing. An answer for another instance is an unexpected result.
    pub fn instance_fact_snapshot(
        &self,
        instance_alias: &str,
    ) -> RuntimeClientResult<(
        actingcommand_contract::InstanceFactView,
        actingcommand_contract::RuntimeStateSource,
    )> {
        self.instance_fact_snapshot_by_prefix(instance_alias, None)
            .map(|read| (read.snapshot, read.source))
    }

    /// Workflow #428 S168-LB1a (since 0.12.55, `runtime-client` 7): `instance_fact_snapshot` of
    /// the records whose key starts with `key_prefix`, which the Runtime keeps before it builds
    /// and measures the view (an instance whose whole view is over one frame is answered for a
    /// prefix that fits), with `records_total`, the instance's records before the filter. Without
    /// a prefix the request is the one before, and the answer carries no total.
    pub fn instance_fact_snapshot_by_prefix(
        &self,
        instance_alias: &str,
        key_prefix: Option<&str>,
    ) -> RuntimeClientResult<InstanceFactRead> {
        const OPERATION: Location = ClientLocation::RuntimeInstanceFactSnapshot.location();
        match self.execute(
            OPERATION,
            RuntimeOperation::InstanceFactSnapshot {
                instance: instance_alias.to_owned(),
                key_prefix: key_prefix.map(str::to_owned),
                page: None,
            },
        )? {
            RuntimeResult::InstanceFactSnapshot {
                snapshot,
                source,
                records_total,
                page: None,
            } if snapshot.instance_alias == instance_alias
                && records_total.is_some() == key_prefix.is_some() =>
            {
                Ok(InstanceFactRead {
                    snapshot: *snapshot,
                    source,
                    records_total,
                })
            }
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// Workflow #503 FACT-P (since 0.12.105, `runtime-client` 16; `contracts/instance-fact-store.md`,
    /// "The frame bound with long lists"): one page of `instance_fact_snapshot_by_prefix`: the
    /// records of the view's order (key, then scope) after `after` (`None`: from the first), as
    /// many as one page holds and at least one while any remain, with how many records the view
    /// held and the next page's cursor, absent on the last page. Each page reads the store as it is
    /// then. An answer for another instance, without its page, or with a record that does not come
    /// after `after` is an unexpected result. A Runtime that does not know the member drops the
    /// connection, which this call reports as `runtime_operation_unsupported`, as `goal_page_view`
    /// does; the whole read ([`Self::instance_fact_snapshot_whole`]) asks a page only after the read
    /// without one was refused, and reports that refusal instead.
    pub fn instance_fact_snapshot_page(
        &self,
        instance_alias: &str,
        key_prefix: Option<&str>,
        after: Option<actingcommand_contract::InstanceFactCursor>,
    ) -> RuntimeClientResult<InstanceFactPageRead> {
        self.instance_fact_page(instance_alias, key_prefix, after, None)
    }

    /// One page, as [`Self::instance_fact_snapshot_page`] answers it. A connection that ends
    /// before the page's receipt is settled as `unsupported_after_drop` settles it: alone, or,
    /// after `refusal` (the whole read's own refusal past the frame), as that refusal's related
    /// failure (Workflow #503 FACT-P fix round 1, ruling 1).
    fn instance_fact_page(
        &self,
        instance_alias: &str,
        key_prefix: Option<&str>,
        after: Option<actingcommand_contract::InstanceFactCursor>,
        refusal: Option<&RuntimeClientError>,
    ) -> RuntimeClientResult<InstanceFactPageRead> {
        const OPERATION: Location = ClientLocation::RuntimeInstanceFactSnapshot.location();
        let operation = RuntimeOperation::InstanceFactSnapshot {
            instance: instance_alias.to_owned(),
            key_prefix: key_prefix.map(str::to_owned),
            page: Some(actingcommand_contract::InstanceFactPage {
                after: after.clone(),
            }),
        };
        match self.send_or_dropped(OPERATION, operation)? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::InstanceFactSnapshot {
                    snapshot,
                    source,
                    records_total,
                    page: Some(page),
                } if snapshot.instance_alias == instance_alias
                    && records_total.is_some() == key_prefix.is_some()
                    && snapshot.records.iter().all(|record| {
                        after.as_ref().is_none_or(|after| after.precedes(record))
                    }) =>
                {
                    let page = *page;
                    Ok(InstanceFactPageRead {
                        read: InstanceFactRead {
                            snapshot: *snapshot,
                            source,
                            records_total,
                        },
                        view_records: page.view_records,
                        next: page.next,
                    })
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => {
                let settled = self.unsupported_after_drop(OPERATION, error);
                Err(match refusal {
                    Some(refusal) => refusal.clone().with_related(settled),
                    None => settled,
                })
            }
        }
    }

    /// Workflow #503 FACT-P (`runtime-client` 16; fix round 1, ruling 1): the instance's facts
    /// whole. First the read without pages, `instance_fact_snapshot_by_prefix`, the request a
    /// client of 15 sends: an answer that fits one frame is the view of one instant, and a Runtime
    /// that does not know the member `page` never sees it unless that read failed there. Only when
    /// that read is refused with its own refusal past the frame
    /// (`instance_fact_snapshot_too_large_for_frame`) are the pages read, from the first to the
    /// last after each page's `next`, with the same prefix: the pages' records in their order under
    /// the first page's instance, server and game, with the last page's state source and
    /// `records_total`. Each page reads the store as it is then: a record that stays in the store
    /// while the pages are read is answered once, a record changed meanwhile is answered as its
    /// page read it, and none is answered twice; `view_changed` says when the pages disagree (a
    /// view count or `records_total` that differs from the first page's, or a record observed after
    /// the first page's read began). A page of another server or game is an unexpected result.
    /// When a page's connection ends before its receipt (a Runtime before 0.12.105, which cannot
    /// decode the member), the answer is the read's own refusal, with that drop as its related
    /// failure, settled as `instance_fact_snapshot_page` settles it; never
    /// `runtime_operation_unsupported` on top. Every other failure of the read without pages is
    /// answered as it is.
    pub fn instance_fact_snapshot_whole(
        &self,
        instance_alias: &str,
        key_prefix: Option<&str>,
    ) -> RuntimeClientResult<InstanceFactWholeRead> {
        const OPERATION: Location = ClientLocation::RuntimeInstanceFactSnapshot.location();
        let refusal = match self.instance_fact_snapshot_by_prefix(instance_alias, key_prefix) {
            Ok(read) => {
                return Ok(InstanceFactWholeRead {
                    read,
                    view_changed: false,
                });
            }
            // The read's own refusal past the frame, the host's code, which this crate does not
            // link (`contracts/instance-fact-store.md`, "The frame bound with long lists").
            Err(error)
                if error.receipt_outcome().is_some_and(|outcome| {
                    outcome.code().as_str() == "instance_fact_snapshot_too_large_for_frame"
                }) =>
            {
                error
            }
            Err(error) => return Err(error),
        };
        let first = self.instance_fact_page(instance_alias, key_prefix, None, Some(&refusal))?;
        let started_at = first.read.source.sampled_started_at_unix_ms;
        let observed_after_start = |record: &FactRecord| record.observed_at_unix_ms > started_at;
        let (view_records, records_total) = (first.view_records, first.read.records_total);
        let mut view_changed = first.read.snapshot.records.iter().any(observed_after_start);
        let mut whole = first.read;
        let mut next = first.next;
        while let Some(after) = next {
            let page =
                self.instance_fact_page(instance_alias, key_prefix, Some(after), Some(&refusal))?;
            if page.read.snapshot.server_id != whole.snapshot.server_id
                || page.read.snapshot.game_id != whole.snapshot.game_id
            {
                return Err(self.unexpected_result(OPERATION));
            }
            view_changed = view_changed
                || page.view_records != view_records
                || page.read.records_total != records_total
                || page.read.snapshot.records.iter().any(observed_after_start);
            whole.snapshot.records.extend(page.read.snapshot.records);
            whole.source = page.read.source;
            whole.records_total = page.read.records_total;
            next = page.next;
        }
        Ok(InstanceFactWholeRead {
            read: whole,
            view_changed,
        })
    }

    pub fn publish_fact(&self, record: FactRecord) -> RuntimeClientResult<EventId> {
        match self.execute(
            ContractLocation::PublishFact.location(),
            RuntimeOperation::PublishFact { record },
        )? {
            RuntimeResult::FactPublished { event_id } => Ok(event_id),
            _ => Err(self.unexpected_result(ContractLocation::PublishFact.location())),
        }
    }

    /// Publishes the complete adapter observation through the Runtime fact owner.
    pub fn publish_facts(
        &self,
        observation: actingcommand_contract::FactObservation,
    ) -> RuntimeClientResult<EventId> {
        match self.execute(
            ContractLocation::PublishFacts.location(),
            RuntimeOperation::PublishFacts { observation },
        )? {
            RuntimeResult::FactPublished { event_id } => Ok(event_id),
            _ => Err(self.unexpected_result(ContractLocation::PublishFacts.location())),
        }
    }

    /// Applies one instance resource target policy through the Runtime's formal entry
    /// (Workflow #308 RT-S1a). Only the document length is checked here; the Runtime parses
    /// and checks the content, and a refused document's receipt, with its field position, is
    /// the error's `received_receipt()`. Workflow #429 R-0c (register §1.216): `expected_version`
    /// is sent as given, absent from the request when `None`; a Runtime before R-13c refuses a
    /// request that names it `not_implemented` and changes nothing.
    pub fn apply_resource_targets(
        &self,
        document_json: String,
        expected_version: Option<u64>,
    ) -> RuntimeClientResult<actingcommand_contract::ResourceTargetsApplied> {
        if document_json.is_empty()
            || document_json.len() > actingcommand_contract::MAX_RESOURCE_TARGETS_DOCUMENT_BYTES
        {
            return Err(RuntimeClientError::fatal(
                SharedCode::ResourceTargetsDocumentInvalid,
                ContractLocation::ApplyResourceTargets.location(),
            ));
        }
        match self.execute(
            ContractLocation::ApplyResourceTargets.location(),
            RuntimeOperation::ApplyResourceTargets {
                document_json,
                expected_version,
            },
        )? {
            RuntimeResult::ResourceTargetsApplied { applied } => Ok(*applied),
            _ => Err(self.unexpected_result(ContractLocation::ApplyResourceTargets.location())),
        }
    }

    pub fn project_snapshot(
        &self,
        request: ProjectInterfaceRequest,
    ) -> RuntimeClientResult<ProjectLedgerSnapshot> {
        match self.execute(
            ClientLocation::RuntimeProjectInterface.location(),
            RuntimeOperation::ProjectInterface { request },
        )? {
            RuntimeResult::ProjectInterface { response } => {
                response.into_snapshot().map_err(|_| {
                    RuntimeClientError::fatal(
                        ClientCode::RuntimeProjectInterfaceInvalid,
                        ClientLocation::RuntimeProjectInterface.location(),
                    )
                })
            }
            _ => Err(self.unexpected_result(ClientLocation::RuntimeProjectInterface.location())),
        }
    }

    pub fn monitor_status(&self) -> RuntimeClientResult<RuntimeMonitorRegistryStatus> {
        match self.execute(
            ClientLocation::RuntimeMonitorStatus.location(),
            RuntimeOperation::MonitorStatus,
        )? {
            RuntimeResult::MonitorStatus { status } => Ok(status),
            _ => Err(self.unexpected_result(ClientLocation::RuntimeMonitorStatus.location())),
        }
    }

    /// Reads the shadow measurement's status (`PerformanceStatus`, Workflow #385 P-m, PERF §4.6;
    /// register §1.61 W15): the host row, one row per registered instance, both views and the
    /// stage that takes effect. Read-only: the Runtime reads and records nothing in the ledger.
    /// Since 0.12.196 it asks how far the ledger's background check is too (`ledger_check`); a
    /// Runtime of `runtime-client` 41 or lower passes over that and answers without it.
    pub fn performance_status(
        &self,
    ) -> RuntimeClientResult<actingcommand_contract::RuntimePerformanceStatus> {
        const OPERATION: Location = ClientLocation::RuntimePerformanceStatus.location();
        match self.execute(
            OPERATION,
            RuntimeOperation::performance_status_with_ledger_check(),
        )? {
            RuntimeResult::PerformanceStatus { status } => Ok(*status),
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// Reads what the scheduler's fact refresh waits for now (`FactRefreshStatus`, Workflow #384
    /// D2-S5, D2 model §6 S5; register §1.68): per instance the keys its candidates wait for,
    /// each with the latest cycle's reason, the recognition maintenance package that serves it
    /// and when the wait began. Read-only: the Runtime reads and records nothing in the ledger.
    pub fn fact_refresh_status(
        &self,
    ) -> RuntimeClientResult<actingcommand_contract::RuntimeFactRefreshStatus> {
        const OPERATION: Location = ClientLocation::RuntimeFactRefreshStatus.location();
        match self.execute(OPERATION, RuntimeOperation::FactRefreshStatus)? {
            RuntimeResult::FactRefreshStatus { status } => Ok(*status),
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// Reads why each candidate of the latest policy evaluation did not run
    /// (`ScheduleExplanation`, Workflow #386 SR-6b, MCP-19a; register §1.143, §3 W5): per
    /// instance its not-running row, its selected task and, when `candidates` asks for them, every
    /// candidate that did not run with its why, its reason codes and its wake. `instance` names
    /// one registered instance alias (every instance when absent). Read-only: the Runtime reads
    /// and records nothing in the ledger. An answer that names another instance is an unexpected
    /// result.
    pub fn schedule_explanation(
        &self,
        instance: Option<&str>,
        candidates: bool,
    ) -> RuntimeClientResult<actingcommand_contract::RuntimeScheduleExplanation> {
        self.schedule_explanation_asking(instance, candidates, false)
    }

    /// Since 0.12.198 (`runtime-client` 45): [`Self::schedule_explanation`] that also asks for every
    /// task a pause holds, of `instance` or of every one (`with_paused_tasks`; the answer's
    /// `paused_tasks`): each with the dispatch that paused it, why, and since when, whatever gate the
    /// latest evaluation stopped at. An answer without the list, or whose list names another
    /// instance, is an unexpected result. Send it only to a Runtime whose manifest declares
    /// `runtime-client` 45 or later: an earlier one cannot decode the request and ends the connection,
    /// which this call reports as `runtime_operation_unsupported` once the same Runtime answers a new
    /// one (since 0.12.205); the client goes on over that one.
    pub fn schedule_explanation_with_paused_tasks(
        &self,
        instance: Option<&str>,
        candidates: bool,
    ) -> RuntimeClientResult<actingcommand_contract::RuntimeScheduleExplanation> {
        self.schedule_explanation_asking(instance, candidates, true)
    }

    fn schedule_explanation_asking(
        &self,
        instance: Option<&str>,
        candidates: bool,
        with_paused_tasks: bool,
    ) -> RuntimeClientResult<actingcommand_contract::RuntimeScheduleExplanation> {
        const OPERATION: Location = ClientLocation::RuntimeScheduleExplanation.location();
        let operation = RuntimeOperation::ScheduleExplanation {
            instance: instance.map(str::to_owned),
            candidates,
            with_paused_tasks,
        };
        // Only a request with the member can meet a Runtime that does not decode it.
        let result = if with_paused_tasks {
            match self.send_or_dropped(OPERATION, operation)? {
                SentOutcome::Answered(result) => *result,
                SentOutcome::Dropped(error) => {
                    return Err(self.unsupported_after_drop(OPERATION, error));
                }
            }
        } else {
            self.execute(OPERATION, operation)?
        };
        match result {
            RuntimeResult::ScheduleExplanation { explanation }
                if explanation.paused_tasks.is_some() == with_paused_tasks
                    && instance.is_none_or(|wanted| {
                        explanation
                            .instances
                            .iter()
                            .map(|entry| &entry.instance_alias)
                            .chain(
                                explanation
                                    .paused_tasks
                                    .iter()
                                    .flat_map(|paused| &paused.tasks)
                                    .map(|row| &row.instance_alias),
                            )
                            .all(|alias| alias == wanted)
                    }) =>
            {
                Ok(*explanation)
            }
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// Reads what the Runtime knows about its own start (`StartReport`, Workflow #421 INST-2;
    /// #421 deploy design §4): the ledger open, the tagged state, the recovery, the pauses and
    /// instructions restored, the instances bound, the standard packs registered and the
    /// dispatches admitted since the start. Read-only: the Runtime reads and records nothing in
    /// the ledger. A Runtime that does not know the operation (every build before it) drops the
    /// connection without a receipt: only when this call wrote its own frame and that connection
    /// then ended before the receipt header (`send_or_dropped`) does the client reconnect and, in
    /// the same owner epoch, report `runtime_operation_unsupported`. Every other failure is
    /// returned unchanged. Since 0.12.205 it asks how long the start took too, stage by stage and
    /// instance by instance (`timings`); a Runtime below `runtime-client` 55 answers without.
    pub fn start_report(&self) -> RuntimeClientResult<actingcommand_contract::RuntimeStartReport> {
        const OPERATION: Location = ClientLocation::RuntimeStartReport.location();
        match self.send_or_dropped(OPERATION, RuntimeOperation::start_report_with_timings())? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::StartReport { report }
                    if report.owner_epoch == self.shared.info.owner_epoch() =>
                {
                    Ok(*report)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => match self.reconnect_in_owner_epoch(OPERATION) {
                Ok(()) => Err(RuntimeClientError::fatal(
                    ClientCode::RuntimeOperationUnsupported,
                    OPERATION,
                )
                .with_related(error)),
                Err(reconnect) => Err(error.with_related(reconnect)),
            },
        }
    }

    pub fn configure_monitor(
        &self,
        instance_alias: &str,
        policy: RuntimeMonitorPolicy,
    ) -> RuntimeClientResult<RuntimeMonitorInstanceStatus> {
        match self.execute(
            ClientLocation::RuntimeMonitorConfigure.location(),
            RuntimeOperation::ConfigureMonitor {
                instance_alias: instance_alias.to_string(),
                policy,
            },
        )? {
            RuntimeResult::MonitorConfigured { status } => Ok(status),
            _ => Err(self.unexpected_result(ClientLocation::RuntimeMonitorConfigure.location())),
        }
    }

    pub fn clear_monitor(
        &self,
        instance_alias: &str,
    ) -> RuntimeClientResult<RuntimeMonitorInstanceStatus> {
        match self.execute(
            ClientLocation::RuntimeMonitorClear.location(),
            RuntimeOperation::ClearMonitor {
                instance_alias: instance_alias.to_string(),
            },
        )? {
            RuntimeResult::MonitorCleared { status } => Ok(status),
            _ => Err(self.unexpected_result(ClientLocation::RuntimeMonitorClear.location())),
        }
    }

    /// Changes settings the Runtime may change while it runs, all of them or none (Workflow #387
    /// D1b, model v1.2 §5.6). Returns each changed key as it is in effect afterwards; a refusal
    /// (`config_key_unknown`, `config_key_not_settable`, `config_value_invalid`) is the error with
    /// the receipt. Workflow #429 R-0c (register §1.216): `expected_version` is sent as given,
    /// absent from the request when `None`, and the answer's `config_version` is returned beside
    /// the settings; a Runtime before R-4 refuses a request that names `expected_version`
    /// `not_implemented` and changes nothing.
    pub fn configure_settings(
        &self,
        changes: Vec<actingcommand_contract::ConfigSettingChange>,
        expected_version: Option<u64>,
    ) -> RuntimeClientResult<ConfiguredSettings> {
        match self.execute(
            ClientLocation::RuntimeConfigureSettings.location(),
            RuntimeOperation::ConfigureSettings {
                changes,
                expected_version,
            },
        )? {
            RuntimeResult::SettingsConfigured {
                settings,
                config_version,
            } => Ok(ConfiguredSettings {
                settings,
                config_version,
            }),
            _ => Err(self.unexpected_result(ClientLocation::RuntimeConfigureSettings.location())),
        }
    }

    /// Runs now, as a direct run, the package `package_id` that a task bound to `instance_alias`
    /// references (`RunInstanceTask`, Workflow #429 R-0c, register §1.216; the behaviour is
    /// R-5's): the Runtime resolves the path. The holder is minted on this connection, as for
    /// `prepare_contained_task`, and the request always carries `response_deadline_ms`;
    /// `response_deadline` outside 1 ms to `ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS` is
    /// refused with `invalid_contained_task_response_deadline` before anything is sent. The
    /// Runtime resets the device itself before it writes a cancelled run's receipt, so the
    /// receipt wait is the deadline plus the reset's wait (an `Input` `reset`'s) plus the IO
    /// margin. A completed run answers its flow, as `run_contained_task`; a cancelled run is the
    /// error its reason maps to, and the client sends no `SafeReset`. A receipt that never came
    /// is returned as it is, with no `CancelContainedTask` and no reset (both are the Lab's),
    /// and latches this connection, as every receipt timeout does: the caller reads `Status`'
    /// `activity` and sends `stop_instance_run` when it needs to, both on a new connection (a
    /// new `RuntimeClient`).
    pub fn run_instance_task(
        &self,
        instance_alias: &str,
        package_id: &str,
        response_deadline: Duration,
    ) -> RuntimeClientResult<RuntimeFlowOutput> {
        const OPERATION: Location = ClientLocation::RuntimeRunInstanceTask.location();
        let response_deadline_ms = u64::try_from(response_deadline.as_millis())
            .ok()
            .filter(|ms| (1..=ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS).contains(ms))
            .ok_or_else(|| {
                RuntimeClientError::fatal(
                    RuntimeContractCode::InvalidContainedTaskResponseDeadline,
                    OPERATION,
                )
            })?;
        let connection = self.connection(OPERATION)?;
        let correlation = connection.issue_correlation(OPERATION, self.correlation)?;
        let holder = connection.ids.mint_holder_id().map_err(|_| {
            RuntimeClientError::fatal(SharedCode::RuntimeIdentifierIssueFailed, OPERATION)
        })?;
        let correlation_id = *correlation.transport();
        drop(connection);
        let receipt = self.execute_receipt_with_correlation(
            OPERATION,
            RuntimeOperation::RunInstanceTask {
                instance_alias: instance_alias.to_owned(),
                package_id: package_id.to_owned(),
                holder_id: *holder.transport(),
                response_deadline_ms: Some(response_deadline_ms),
            },
            correlation,
            None,
        )?;
        match receipt.result() {
            Some(RuntimeResult::ContainedTaskCompleted { .. }) => {}
            Some(RuntimeResult::ContainedTaskCancelled { reason, .. }) => {
                return Err(RuntimeClientError::fatal(
                    contained_task_cancelled_code(*reason),
                    OPERATION,
                ));
            }
            _ => return Err(self.unexpected_result(OPERATION)),
        }
        self.flow_output(receipt, correlation_id)
    }

    /// Stops the instance's run `request_id`, a scheduled or a client-started one
    /// (`StopInstanceRun`, Workflow #429 R-0c, register §1.216; the behaviour is R-6's); the
    /// Runtime resets the device itself before it answers, once the run ended or after `wait`.
    /// Returns the stop with its completed receipt's outcome unchanged ([`StoppedRun`]): a failed
    /// reset's code travels there, wherever R-6 puts it. The receipt wait is `wait` plus the
    /// reset's wait (an `Input` `reset`'s) plus the IO margin. An answer for another run, a
    /// still-stopping answer (`settled: false`) with a `reset`, or a settled one without it, is
    /// unexpected. A receipt timeout latches this connection, as every receipt timeout does: the
    /// caller reads `Status` and stops again on a new connection.
    pub fn stop_instance_run(
        &self,
        instance_alias: &str,
        request_id: RequestId,
        wait: Duration,
    ) -> RuntimeClientResult<StoppedRun> {
        const OPERATION: Location = ClientLocation::RuntimeStopInstanceRun.location();
        let wait_ms = u64::try_from(wait.as_millis()).map_err(|_| {
            RuntimeClientError::fatal(ClientCode::RuntimeReceiptTimeoutOverflow, OPERATION)
        })?;
        let receipt = self.execute_receipt(
            OPERATION,
            RuntimeOperation::StopInstanceRun {
                instance_alias: instance_alias.to_owned(),
                request_id,
                wait_ms,
            },
            None,
        )?;
        match receipt.result() {
            Some(RuntimeResult::InstanceRunStopped { stopped })
                if stopped.request_id == request_id
                    && stopped.settled == stopped.reset.is_some() =>
            {
                Ok(StoppedRun {
                    stopped: *stopped,
                    outcome: receipt.outcome().clone(),
                })
            }
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// Replaces the rows of `package_id` in `scope`'s `session.pack.schedule` list
    /// (`EditPackSchedule`, Workflow #429 R-0c, register §1.216; the behaviour is R-8's), only
    /// while the list's version is `expected_version` when one is given (absent from the request
    /// when `None`). Returns the list's version after the edit and the event that holds it.
    pub fn edit_pack_schedule(
        &self,
        scope: FactScope,
        package_id: &str,
        rows: Vec<actingcommand_contract::PackScheduleEditRow>,
        expected_version: Option<u64>,
    ) -> RuntimeClientResult<actingcommand_contract::PackScheduleEdited> {
        const OPERATION: Location = ClientLocation::RuntimeEditPackSchedule.location();
        match self.execute(
            OPERATION,
            RuntimeOperation::EditPackSchedule {
                scope,
                package_id: package_id.to_owned(),
                rows,
                expected_version,
            },
        )? {
            RuntimeResult::PackScheduleEdited { edited } => Ok(edited),
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// One change of `instance_alias`'s resource target table, only while the table's version is
    /// `expected_version` (`EditResourceTarget`, Workflow #429 R-0c, register §1.216; the
    /// behaviour is R-13c's): `ResourceTargetView`'s `active.version`, or `0` while the view has
    /// no `active`. Answers as `apply_resource_targets`; an answer for another instance is
    /// unexpected.
    pub fn edit_resource_target(
        &self,
        instance_alias: &str,
        expected_version: u64,
        op: actingcommand_contract::ResourceTargetEdit,
    ) -> RuntimeClientResult<actingcommand_contract::ResourceTargetsApplied> {
        const OPERATION: Location = ClientLocation::RuntimeEditResourceTarget.location();
        match self.execute(
            OPERATION,
            RuntimeOperation::EditResourceTarget {
                instance_alias: instance_alias.to_owned(),
                expected_version,
                op,
            },
        )? {
            RuntimeResult::ResourceTargetsApplied { applied }
                if applied.instance_alias == instance_alias =>
            {
                Ok(*applied)
            }
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// Reads the routine summary's health statistics from the Runtime's memory, for `instance`
    /// or every instance, by `granularity`, and with `since_revision` only the buckets changed
    /// after it (`RoutineSummary`, Workflow #429 R-0c, register §1.216; the behaviour is R-12's).
    /// Read-only: the Runtime reads and records nothing in the ledger. An answer that names
    /// another instance is unexpected. A Runtime that does not know the operation drops the
    /// connection, which this call reports as `runtime_operation_unsupported` once it reconnected
    /// in the same owner epoch, as `start_report` does.
    pub fn routine_summary(
        &self,
        instance: Option<&str>,
        granularity: actingcommand_contract::RoutineSummaryGranularity,
        since_revision: Option<u64>,
    ) -> RuntimeClientResult<actingcommand_contract::RoutineSummaryPage> {
        const OPERATION: Location = ClientLocation::RuntimeRoutineSummary.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::RoutineSummary {
                instance: instance.map(str::to_owned),
                granularity,
                since_revision,
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::RoutineSummary { summary }
                    if instance.is_none_or(|wanted| {
                        summary
                            .instances
                            .iter()
                            .all(|entry| entry.instance_alias == wanted)
                    }) =>
                {
                    Ok(*summary)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Reads, for `instance_alias`, each scope's pack schedule list version and, per package,
    /// whether it is schedulable now and which layer decided (`PackScheduleView`, Workflow #429
    /// R-0c, register §1.216; the behaviour is R-8's). Read-only. An answer for another instance
    /// is unexpected. A Runtime that does not know the operation drops the connection, which
    /// this call reports as `runtime_operation_unsupported`, as `routine_summary` does.
    pub fn pack_schedule_view(
        &self,
        instance_alias: &str,
    ) -> RuntimeClientResult<actingcommand_contract::PackScheduleView> {
        const OPERATION: Location = ClientLocation::RuntimePackScheduleView.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::PackScheduleView {
                instance_alias: instance_alias.to_owned(),
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::PackScheduleViewed { view }
                    if view.instance_alias == instance_alias =>
                {
                    Ok(*view)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Reads `instance_alias`'s goal page (`GoalView`, Workflow #463 V3, register §1.383,
    /// `runtime-client` 9): every entry of its game's `goals.json`, every variable a bound package
    /// declares, each with its default, its stored value and whether it is in effect. Read-only. An
    /// answer for another instance is unexpected. A Runtime that does not know the operation drops
    /// the connection, which this call reports as `runtime_operation_unsupported`, as
    /// `pack_schedule_view` does.
    pub fn goal_view(
        &self,
        instance_alias: &str,
    ) -> RuntimeClientResult<actingcommand_contract::GoalView> {
        const OPERATION: Location = ClientLocation::RuntimeGoalView.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::GoalView {
                instance_alias: instance_alias.to_owned(),
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::GoalViewed { view } if view.instance_alias == instance_alias => {
                    Ok(*view)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Reads one page of the part `part` of `instance_alias`'s goal page (`GoalPageView`, Workflow
    /// #455 RR4b-1, register §1.557, `runtime-client` 15; the parts `needs`, `items` and `lines`,
    /// Workflow #455 RR4b-2, §1.562, `runtime-client` 16): after `cursor` (the page before's
    /// `next`; `None`: the first page), at most `limit` rows (`None`: the part's default).
    /// Read-only. An answer for another instance is unexpected. A Runtime that does not know the
    /// operation, or (one of 15) the part, drops the connection, which this call reports as
    /// `runtime_operation_unsupported`, as `goal_view` does: a client then shows the goal page of
    /// revision 14, or of 15 without those parts.
    pub fn goal_page_view(
        &self,
        instance_alias: &str,
        part: actingcommand_contract::GoalPagePart,
        cursor: Option<actingcommand_contract::GoalPageCursor>,
        limit: Option<u32>,
    ) -> RuntimeClientResult<actingcommand_contract::GoalPageView> {
        self.goal_page_view_asking(instance_alias, part, cursor, limit, false)
    }

    /// Workflow #522 BOOK-B5-3 (`runtime-client` 41): [`Self::goal_page_view`] that also asks the
    /// part `needs` which holdings of its numbers came from the application's resource book
    /// (`GoalPageView.with_book`): the row `set` then names their pools (`booked_pools`, empty when
    /// there is none); every other part answers as without it. A row `set` that does not say is
    /// unexpected. Send it only to a Runtime whose manifest declares `runtime-client` 41 or later:
    /// one that does not know the member drops the connection, which this call reports as
    /// `runtime_operation_unsupported`.
    pub fn goal_page_view_with_book(
        &self,
        instance_alias: &str,
        part: actingcommand_contract::GoalPagePart,
        cursor: Option<actingcommand_contract::GoalPageCursor>,
        limit: Option<u32>,
    ) -> RuntimeClientResult<actingcommand_contract::GoalPageView> {
        self.goal_page_view_asking(instance_alias, part, cursor, limit, true)
    }

    /// One page of the goal page, the book asked for or not (`with_book`): a row `set` names the
    /// booked pools exactly when it was asked.
    fn goal_page_view_asking(
        &self,
        instance_alias: &str,
        part: actingcommand_contract::GoalPagePart,
        cursor: Option<actingcommand_contract::GoalPageCursor>,
        limit: Option<u32>,
        with_book: bool,
    ) -> RuntimeClientResult<actingcommand_contract::GoalPageView> {
        const OPERATION: Location = ClientLocation::RuntimeGoalPageView.location();
        let as_asked = |row: &actingcommand_contract::GoalPageRow| match row {
            actingcommand_contract::GoalPageRow::Set { booked_pools, .. } => {
                booked_pools.is_some() == with_book
            }
            _ => true,
        };
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::GoalPageView {
                instance_alias: instance_alias.to_owned(),
                part,
                cursor,
                limit,
                with_book,
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::GoalPageViewed { page }
                    if page.instance_alias == instance_alias && page.rows.iter().all(as_asked) =>
                {
                    Ok(*page)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Asks the Runtime which one instance a configuration file changes against the configuration
    /// in use (`ApplyInstanceChange`, Workflow #513 B1-1a, `runtime-client` 21): with `dry_run`,
    /// the candidate `part` (a file name beside the configuration file, never a path) whose sha256
    /// is `config_sha256`, and nothing changes; without it the change is applied, which a Runtime
    /// that applies no change refuses. A refusal (`instance_change_refused` with its
    /// `instance_change_problem`) is the error with the receipt. An answer for another hash or
    /// another `dry_run`, or one that does not hold together, is unexpected. A Runtime that does
    /// not know the request drops the connection, which this call reports as
    /// `runtime_operation_unsupported`.
    pub fn apply_instance_change(
        &self,
        config_sha256: &str,
        part: Option<&str>,
        dry_run: bool,
    ) -> RuntimeClientResult<actingcommand_contract::InstanceChange> {
        self.apply_instance_change_asking(config_sha256, part, dry_run, false, false)
    }

    /// External runners E4 (`runtime-client` 40): the apply of [`Self::apply_instance_change`] that
    /// also asks for the tasks a pause of their own rule still holds over an external runner it
    /// registered (`InstanceChange.paused_tasks`, empty when there is none). Send it only to a Runtime
    /// whose manifest declares `runtime-client` 40 or later: one that does not know the member drops
    /// the connection, nothing applied, which this call reports as `runtime_operation_unsupported`.
    pub fn apply_instance_change_with_paused_tasks(
        &self,
        config_sha256: &str,
    ) -> RuntimeClientResult<actingcommand_contract::InstanceChange> {
        self.apply_instance_change_asking(config_sha256, None, false, true, false)
    }

    /// Since 0.12.200 (`runtime-client` 46): the apply of [`Self::apply_instance_change`] that also asks
    /// for the device the instance had and the one it has now (`InstanceChange.device`, `None` for a
    /// change that registers no instance anew). Send it only to a Runtime whose manifest declares
    /// `runtime-client` 46 or later: one that does not know the member drops the connection, nothing
    /// applied, which this call reports as `runtime_operation_unsupported`.
    pub fn apply_instance_change_with_device(
        &self,
        config_sha256: &str,
    ) -> RuntimeClientResult<actingcommand_contract::InstanceChange> {
        self.apply_instance_change_asking(config_sha256, None, false, false, true)
    }

    /// For an installed Lab transaction only. Record both original ids before writing
    /// the frame. No reconnect, fallback, or retry. The caller needs the complete
    /// receipt (including a Denied answer), not just a decoded change.
    pub fn install_instance_once(
        &self,
        write: InstallInstanceWrite<'_>,
        record: &mut dyn FnMut(RequestId, CorrelationId) -> Result<(), Outcome>,
    ) -> Result<RuntimeReceipt, Outcome> {
        let scope = |alias: &str| SchedulingPauseScope::Instance {
            instance_alias: alias.to_owned(),
        };
        let (name, operation) = match write {
            InstallInstanceWrite::Pause { alias, drain_ms } => (
                ContractLocation::PauseScheduling.location(),
                RuntimeOperation::PauseScheduling {
                    scope: scope(alias),
                    pause_reason: SchedulingPauseReason::new("instance.removing")
                        .map_err(|error| Outcome::new(error.code()))?,
                    drain_timeout_ms: drain_ms,
                    pause_mode: SchedulingPauseMode::QuietOrLift,
                    expires_at_unix_ms: None,
                },
            ),
            InstallInstanceWrite::Apply { config_sha256 } => (
                ClientLocation::RuntimeApplyInstanceChange.location(),
                RuntimeOperation::ApplyInstanceChange {
                    config_sha256: config_sha256.to_owned(),
                    part: None,
                    dry_run: false,
                    with_paused_tasks: false,
                    with_device: false,
                    expected_binding: None,
                    expected_group_binding: None,
                },
            ),
            InstallInstanceWrite::Return { alias, revision } => (
                ContractLocation::ResumeScheduling.location(),
                RuntimeOperation::ResumeScheduling {
                    scope: scope(alias),
                    expected: Some(SchedulingPauseExpectation {
                        owner_epoch: self.runtime_info().owner_epoch(),
                        revision,
                    }),
                    person_dealt_with: false,
                },
            ),
        };
        let mut connection = self.connection(name).map_err(|error| error.outcome())?;
        if let Some(error) = &connection.terminal_error {
            return Err(error.outcome());
        }
        if connection.channel_unsupported
            || connection.device_window
            || connection.actor != EventActor::Cli
            || connection.source != EventSource::Cli
            || !matches!(
                connection.channel,
                ChannelBinding {
                    channel: RuntimeChannel::Lab,
                    via: None,
                    initiator: Some(
                        Initiator::LabCli
                            | Initiator::LabRescue
                            | Initiator::LabMcp
                            | Initiator::LabAuthoring
                    ),
                }
            )
        {
            return Err(Outcome::new(ClientCode::RuntimeRequestInvalid).operation(name));
        }
        let wait = match write {
            InstallInstanceWrite::Pause { drain_ms, .. } => Some(
                pause_scheduling_response_timeout(drain_ms, connection.io_timeout)
                    .map_err(|error| error.outcome())?,
            ),
            _ => None,
        };
        let request = connection
            .request(name, operation.clone(), self.correlation)
            .map_err(|error| error.outcome())?;
        record(request.request_id(), request.correlation_id())?;
        match self.exchange_receipt(&mut connection, name, operation, request, wait) {
            Ok(receipt) => Ok(receipt),
            Err(error) => match error.received_receipt() {
                Some(receipt)
                    if receipt.state() == actingcommand_contract::RuntimeReceiptState::Denied =>
                {
                    Ok(receipt.clone())
                }
                _ => Err(error.outcome()),
            },
        }
    }

    /// The change of the file whose hash is `config_sha256`, the paused tasks and the device asked for
    /// or not (`with_paused_tasks`, `with_device`): an answer names either only when it was asked.
    fn apply_instance_change_asking(
        &self,
        config_sha256: &str,
        part: Option<&str>,
        dry_run: bool,
        with_paused_tasks: bool,
        with_device: bool,
    ) -> RuntimeClientResult<actingcommand_contract::InstanceChange> {
        const OPERATION: Location = ClientLocation::RuntimeApplyInstanceChange.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::ApplyInstanceChange {
                config_sha256: config_sha256.to_owned(),
                part: part.map(str::to_owned),
                dry_run,
                with_paused_tasks,
                with_device,
                expected_binding: None,
                expected_group_binding: None,
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::InstanceChangeApplied { change }
                    if change.config_sha256 == config_sha256
                        && change.dry_run == dry_run
                        && (with_paused_tasks || change.paused_tasks.is_empty())
                        && (with_device || change.device.is_none())
                        && change.is_well_formed() =>
                {
                    Ok(change)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Asks how the Runtime's own frame gate judges a frame of `frame` size (width, height, device
    /// pixels) on `instance_alias` for a package of `game` whose base is `base` (`DisplayRuleView`,
    /// Workflow #392, `runtime-client` 22; `None`: the one coordinate space of the game's packages
    /// the Runtime holds as admitted): where the display layout rule comes from (the game root's
    /// declaration, the instance's rule, none) and the kind of the frame's map, or the gate's
    /// refusal itself, an outcome (`display_map_unresolved` with its `display_problem`, `stage`
    /// and sizes). `rotation` (the coordinator's rulings of 12-05, item 19) is the display's
    /// rotation as a frame's capture geometry records it; `None` (or `not_provided_by_source`):
    /// unknown, which an instance that declares a device model under a rule on the safe area is
    /// answered `rotation_unknown` for. Read-only; the Runtime touches no device. An answer that
    /// does not hold together is unexpected. Send it only to a Runtime whose manifest declares
    /// `runtime-client` 22 or later: one that does not know the request drops the connection,
    /// which this call reports as `runtime_operation_unsupported`.
    pub fn display_rule_view(
        &self,
        instance_alias: &str,
        game: &str,
        frame: (u32, u32),
        base: Option<(u32, u32)>,
        rotation: Option<actingcommand_contract::CaptureRotationObservation>,
    ) -> RuntimeClientResult<actingcommand_contract::DisplayRuleView> {
        self.display_rule_view_asking(instance_alias, game, frame, base, rotation, None)
    }

    /// Since 0.12.198 (`runtime-client` 45): [`Self::display_rule_view`] of the frame `frame_id`,
    /// which the Runtime answered an observation of `instance_alias` with, of `frame` size: the
    /// Runtime judges it at the rotation the frame's producer recorded, which no answer of an
    /// observation carries, and says it (`frame_rotation`); of a frame it no longer holds, or holds
    /// of another size, it says none and judges with the rotation unknown. Send it only to a Runtime
    /// whose manifest declares `runtime-client` 45 or later: an earlier one cannot decode the
    /// request, which this call reports as `runtime_operation_unsupported`.
    pub fn display_rule_view_of_frame(
        &self,
        instance_alias: &str,
        game: &str,
        frame: (u32, u32),
        base: Option<(u32, u32)>,
        frame_id: actingcommand_contract::FrameId,
    ) -> RuntimeClientResult<actingcommand_contract::DisplayRuleView> {
        self.display_rule_view_asking(instance_alias, game, frame, base, None, Some(frame_id))
    }

    fn display_rule_view_asking(
        &self,
        instance_alias: &str,
        game: &str,
        frame: (u32, u32),
        base: Option<(u32, u32)>,
        rotation: Option<actingcommand_contract::CaptureRotationObservation>,
        frame_id: Option<actingcommand_contract::FrameId>,
    ) -> RuntimeClientResult<actingcommand_contract::DisplayRuleView> {
        const OPERATION: Location = ClientLocation::RuntimeDisplayRuleView.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::DisplayRuleView {
                instance_alias: instance_alias.to_owned(),
                game: game.to_owned(),
                frame_width: frame.0,
                frame_height: frame.1,
                base_width: base.map(|base| base.0),
                base_height: base.map(|base| base.1),
                rotation,
                frame_id,
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::DisplayRuleViewed { view }
                    if view.is_well_formed()
                        && (frame_id.is_some() || view.frame_rotation.is_none()) =>
                {
                    Ok(view)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Reads the pools of the application `instance_alias` uses (`PoolView`, POOL-VIEW,
    /// `runtime-client` 23): for each pool of the active catalog that covers it, its reading as it
    /// stands now (or why there is none), where it comes from, its capacity, its regeneration rule
    /// and the names its game root gives it, the rows cut past their bound with `pools_total` every
    /// row. Read-only; the Runtime records nothing. An answer for another instance, or one that does
    /// not hold together, is unexpected. Send it only to a Runtime whose manifest declares
    /// `runtime-client` 23 or later: one that does not know the request drops the connection, which
    /// this call reports as `runtime_operation_unsupported`.
    pub fn pool_view(
        &self,
        instance_alias: &str,
    ) -> RuntimeClientResult<actingcommand_contract::PoolView> {
        self.pool_view_asking(instance_alias, false)
    }

    /// Workflow #522 BOOK-B5-1 (`runtime-client` 39): [`Self::pool_view`] that also asks what the
    /// application's resource book says beside the readings (`PoolView.with_book`): whether the
    /// scheduler reads the book (`book_in_use`) and, for each pool whose key it reads otherwise
    /// because of it, what it reads (`book`). An answer that does not say whether books are in use is
    /// unexpected. Send it only to a Runtime whose manifest declares `runtime-client` 39 or later:
    /// one that does not know the member drops the connection, which this call reports as
    /// `runtime_operation_unsupported`.
    pub fn pool_view_with_book(
        &self,
        instance_alias: &str,
    ) -> RuntimeClientResult<actingcommand_contract::PoolView> {
        self.pool_view_asking(instance_alias, true)
    }

    /// The pool view of `instance_alias`, the book asked for or not (`with_book`): an answer says
    /// whether books are in use exactly when it was asked.
    fn pool_view_asking(
        &self,
        instance_alias: &str,
        with_book: bool,
    ) -> RuntimeClientResult<actingcommand_contract::PoolView> {
        const OPERATION: Location = ClientLocation::RuntimePoolView.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::PoolView {
                instance_alias: instance_alias.to_owned(),
                with_book,
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::PoolViewed { view }
                    if view.instance_alias == instance_alias
                        && view.book_in_use.is_some() == with_book
                        && view.is_well_formed() =>
                {
                    Ok(*view)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Reads what is in front of the device of `instance_alias` now (`ForegroundView`, Workflow
    /// #515 FOCUS-READ, `runtime-client` 31): the activity Android reports as resumed, as the
    /// switch before a run reads it, and the window that holds the focus of each display. Read-only;
    /// the Runtime records nothing and writes no fact. An answer for another instance, or one that
    /// does not hold together, is unexpected. Send it only to a Runtime whose manifest declares
    /// `runtime-client` 31 or later: one that does not know the request drops the connection,
    /// which this call reports as `runtime_operation_unsupported`.
    pub fn foreground_view(
        &self,
        instance_alias: &str,
    ) -> RuntimeClientResult<actingcommand_contract::ForegroundView> {
        const OPERATION: Location = ClientLocation::RuntimeForegroundView.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::ForegroundView {
                instance_alias: instance_alias.to_owned(),
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::ForegroundViewed { view }
                    if view.instance_alias == instance_alias && view.is_well_formed() =>
                {
                    Ok(view)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Reads one page of the runs of a window (`QueryRuns`, Workflow #468 S4b, `runtime-client`
    /// 32): `request` is sent as it is, its cursor and filters included, and the page is answered
    /// as the Runtime read it, its coverage (`complete`, `partial` or `unavailable`) and `next`
    /// included; what to read the old way under `partial` or `unavailable` is the caller's. A
    /// request the contract refuses is not sent (`runtime_request_invalid`); a page that its
    /// contract type's own check refuses is `invalid_query_runs`; the Runtime's refusals and
    /// failures (`ledger_run_inconsistent`, `query_runs_window_too_wide`, ...) come with their
    /// code. Read-only; the Runtime records nothing. Send it only to a Runtime whose manifest
    /// declares `runtime-client` 32 or later: one that does not know the request drops the
    /// connection, which this call reports as `runtime_operation_unsupported`.
    pub fn query_runs(
        &self,
        request: actingcommand_contract::QueryRunsRequest,
    ) -> RuntimeClientResult<actingcommand_contract::QueryRunsPage> {
        const OPERATION: Location = ContractLocation::QueryRuntimeRuns.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::QueryRuns {
                request: Box::new(request),
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::RunsQueried { page } => match page.validate() {
                    Ok(()) => Ok(*page),
                    Err(invalid) => Err(RuntimeClientError::fatal(invalid.code(), OPERATION)),
                },
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// A takeover's realtime state (`RealtimeControl`, Realtime S2, `runtime-client` 33): `action`
    /// on the application `instance_alias` under the hold whose pause reason is `hold_reason`,
    /// `holder_id` the holder of the request's own lease where an action presses. Answers the
    /// application's mode and, for a realtime declaration, what it declares. A request the contract
    /// refuses is not sent (`runtime_request_invalid`); an answer for another application is
    /// unexpected, and one that its contract type's own check refuses is
    /// `invalid_realtime_control`; the Runtime's refusals (`realtime_hold_missing`,
    /// `realtime_declaration_absent`, `realtime_declaration_invalid`, `realtime_not_declared`,
    /// ...) come with their code. Realtime S3 (`runtime-client` 35): a judgement that fell short
    /// (`realtime_not_pressed`, `realtime_unconfirmed`) comes as such an error, its answer on the
    /// error's received receipt; the receipt is waited for as long as the action judges at most
    /// (`actingcommand_contract::realtime_control_receipt_wait`). Send it only to a Runtime whose
    /// manifest declares `runtime-client` 33 or later (35 or later for a realtime takeover's
    /// judgement, 42 or later for the action `press`, 44 or later for `hand_over`, whose answer says
    /// itself where it is completed with a warning, `RealtimeControlAnswer::handed_over_unresumed` and
    /// `handed_over_unwatched`; that its terminal record was not written is in the receipt and the
    /// daemon's log alone, not in what this call answers, but in [`Self::realtime_control_as`]'s): one
    /// that does not know the request or the action drops the connection, which this call reports as
    /// `runtime_operation_unsupported`.
    pub fn realtime_control(
        &self,
        instance_alias: &str,
        holder_id: HolderId,
        hold_reason: SchedulingPauseReason,
        action: actingcommand_contract::RealtimeAction,
    ) -> RuntimeClientResult<actingcommand_contract::RealtimeControlAnswer> {
        self.realtime_control_as(instance_alias, holder_id, hold_reason, action)
            .map(|completed| completed.answer)
    }

    /// Since 0.12.197: [`Self::realtime_control`], the same request, receipt wait, refusals and
    /// failures, returning the answer with its completed receipt's outcome
    /// ([`RealtimeControlCompleted`]), whose cause is the warning a `hand_over` was completed with.
    pub fn realtime_control_as(
        &self,
        instance_alias: &str,
        holder_id: HolderId,
        hold_reason: SchedulingPauseReason,
        action: actingcommand_contract::RealtimeAction,
    ) -> RuntimeClientResult<RealtimeControlCompleted> {
        const OPERATION: Location = ContractLocation::RealtimeControl.location();
        let receipt = match self.send_or_dropped_receipt(
            OPERATION,
            RuntimeOperation::RealtimeControl {
                instance_alias: instance_alias.to_owned(),
                holder_id,
                hold_reason,
                action,
            },
        )? {
            SentReceipt::Answered(receipt) => receipt,
            SentReceipt::Dropped(error) => {
                return Err(self.unsupported_after_drop(OPERATION, error));
            }
        };
        match receipt.result() {
            Some(RuntimeResult::RealtimeControlled { answer })
                if answer.instance_alias == instance_alias =>
            {
                match answer.validate() {
                    Ok(()) => Ok(RealtimeControlCompleted {
                        answer: answer.as_ref().clone(),
                        outcome: receipt.outcome().clone(),
                    }),
                    Err(invalid) => Err(RuntimeClientError::fatal(invalid.code(), OPERATION)),
                }
            }
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// Opens a live view of the device of the application `instance_alias` (`OpenLiveView`, the
    /// console's live view S0, `runtime-client` 34): `request` is the size of the pictures, the most
    /// frames a second and the lease. Answers the view, its surface, its source, cap and lease. A
    /// request the contract refuses is not sent (`runtime_request_invalid`); an answer that does not
    /// hold together is unexpected; the Runtime's refusals come with their code (served since S2,
    /// 0.12.182; `contracts/live-view.md`, "Refusals"). A read; since 0.12.194 the Runtime records
    /// that the view opened and that it ended ("The two records of a view" there).
    /// Send it only to a Runtime whose manifest declares `runtime-client` 34 or later, **47 or
    /// later** with `request.window_for` and **54 or later** with `request.ios_window`: an earlier
    /// one does not know the request and drops the
    /// connection (`runtime_operation_unsupported`). For a video window use a dedicated
    /// [`Self::connect`] for its lifetime, not a clone; pass the selected instance's id with its
    /// alias. A successful open does not mean the stream has delivered its first picture.
    pub fn open_live_view(
        &self,
        instance_alias: &str,
        request: actingcommand_contract::LiveViewRequest,
    ) -> RuntimeClientResult<actingcommand_contract::LiveViewOpened> {
        const OPERATION: Location = ContractLocation::LiveViewOpen.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::OpenLiveView {
                instance_alias: instance_alias.to_owned(),
                request,
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::LiveViewOpened { opened } if opened.matches_request(&request) => {
                    Ok(*opened)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Controls a video window opened on this very connection (`runtime-client` 48; control on the
    /// live video itself, 57). A completed `Waiting` is not a grant. Only `Held` permits a refresh;
    /// only the resulting frame permits a single input. Held on the video, a press names a frame the
    /// window showed. The full receipt preserves an input's action and terminal, a press's too.
    /// A lost or invalid reply latches the connection. Never reconnect or replay to settle it.
    pub fn live_view_control(
        &self,
        instance_alias: &str,
        view_id: u64,
        action: actingcommand_contract::LiveViewControlAction,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        self.execute_receipt(
            ContractLocation::LiveViewControl.location(),
            RuntimeOperation::LiveViewControl {
                instance_alias: instance_alias.to_owned(),
                view_id,
                action,
            },
            None,
        )
    }

    /// Renews the lease of the view `view_id` (`RenewLiveView`, the console's live view S0,
    /// `runtime-client` 34). Answers when the lease ends now; an answer for another view is
    /// unexpected; the Runtime's refusals come with their code (a view another connection opened is
    /// unknown to this one). Read-only; the Runtime records nothing. Send it only to a Runtime whose
    /// manifest declares `runtime-client` 34 or later, as [`Self::open_live_view`].
    pub fn renew_live_view(
        &self,
        view_id: u64,
    ) -> RuntimeClientResult<actingcommand_contract::LiveViewRenewed> {
        const OPERATION: Location = ContractLocation::LiveViewRenew.location();
        match self.send_or_dropped(OPERATION, RuntimeOperation::RenewLiveView { view_id })? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::LiveViewRenewed { renewed } if renewed.view_id == view_id => {
                    Ok(renewed)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Hands back and closes a device window with one `CloseLiveView` on its own connection.
    /// The Runtime may have to close a held backend. Preserve an uncertain receipt as such;
    /// never reconnect, replay the close or precede it with a release that would resume video.
    pub fn close_device_window(
        &self,
        view_id: u64,
    ) -> RuntimeClientResult<actingcommand_contract::LiveViewClosed> {
        const OPERATION: Location = ContractLocation::LiveViewClose.location();
        let mut connection = self.connection(OPERATION)?;
        let operation = RuntimeOperation::CloseLiveView { view_id };
        let request = connection.request(OPERATION, operation.clone(), self.correlation)?;
        let wait = release_response_timeout(
            connection.io_timeout,
            connection.backend_open_timeout,
            OPERATION,
        )?;
        let receipt =
            self.exchange_receipt(&mut connection, OPERATION, operation, request, Some(wait))?;
        match receipt.result() {
            Some(RuntimeResult::LiveViewClosed { closed })
                if closed.view_id == view_id
                    && receipt.state()
                        == actingcommand_contract::RuntimeReceiptState::Completed =>
            {
                Ok(*closed)
            }
            _ => Err(connection.latch(RuntimeClientError::fatal(
                ClientCode::RuntimeResultUnexpected,
                OPERATION,
            ))),
        }
    }

    /// Closes the view `view_id` (`CloseLiveView`, the console's live view S0, `runtime-client`
    /// 34). Answers how many frames the view wrote and left out; an answer for another view is
    /// unexpected; the Runtime's refusals come with their code (a view another connection opened is
    /// unknown to this one). Read-only; the Runtime records nothing. Send it only to a Runtime whose
    /// manifest declares `runtime-client` 34 or later, as [`Self::open_live_view`].
    pub fn close_live_view(
        &self,
        view_id: u64,
    ) -> RuntimeClientResult<actingcommand_contract::LiveViewClosed> {
        const OPERATION: Location = ContractLocation::LiveViewClose.location();
        let window = self.connection(OPERATION)?.device_window;
        if window {
            return self.close_device_window(view_id);
        }
        match self.send_or_dropped(OPERATION, RuntimeOperation::CloseLiveView { view_id })? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::LiveViewClosed { closed } if closed.view_id == view_id => Ok(closed),
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Reads the view `view_id`, or without it every view this client's connection opened
    /// (`LiveViewStatus`, the console's live view S0, `runtime-client` 34): each view's state with
    /// its pause or end, its cap and counts. An answer that does not hold together, or that lists
    /// a view other than the one named, is unexpected; the Runtime's refusals come with their code.
    /// Read-only; the Runtime records nothing. Send it only to a Runtime whose manifest declares
    /// `runtime-client` 34 or later, as [`Self::open_live_view`].
    pub fn live_view_status(
        &self,
        view_id: Option<u64>,
    ) -> RuntimeClientResult<actingcommand_contract::LiveViewStatusRead> {
        const OPERATION: Location = ContractLocation::LiveViewStatus.location();
        match self.send_or_dropped(OPERATION, RuntimeOperation::LiveViewStatus { view_id })? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::LiveViewStatusRead { status }
                    if status.is_well_formed()
                        && view_id.is_none_or(|named| {
                            status.views.iter().all(|view| view.view_id == named)
                        }) =>
                {
                    Ok(status)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Lifts the pause that holds the pair (`task_id`, the application `instance_alias`)
    /// (`LiftTaskPause`, a pause lifted by hand, `runtime-client` 36), with `decision_id` only
    /// while the pause is that dispatch's, `reason` the closed word of why. Answers the pause
    /// lifted: its dispatch, why it paused, its failure, the word and whether this request recorded
    /// the lift. A request the contract refuses is not sent (`runtime_request_invalid`); an answer
    /// for another pair or another dispatch than the one named is unexpected; the Runtime's
    /// refusals (`policy_task_pause_not_held`, `policy_task_pause_decision_mismatch`,
    /// `policy_task_pause_fact_refresh`, `policy_task_pause_unidentified`) come with their code.
    /// Send it only to a Runtime whose manifest declares `runtime-client` 36 or later: one that
    /// does not know the request drops the connection, which this call reports as
    /// `runtime_operation_unsupported`.
    pub fn lift_task_pause(
        &self,
        instance_alias: &str,
        task_id: &str,
        decision_id: Option<&str>,
        reason: actingcommand_contract::TaskPauseLiftReason,
    ) -> RuntimeClientResult<actingcommand_contract::TaskPauseLift> {
        const OPERATION: Location = ContractLocation::TaskPauseLift.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::LiftTaskPause {
                instance_alias: instance_alias.to_owned(),
                task_id: task_id.to_owned(),
                decision_id: decision_id.map(str::to_owned),
                reason,
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::TaskPauseLifted { lifted }
                    if lifted.instance_alias == instance_alias
                        && lifted.task_id == task_id
                        && decision_id.is_none_or(|named| lifted.decision_id == named) =>
                {
                    Ok(lifted)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Makes one ledger hold, lets one go or takes in exported ones, as `action` says (`LedgerHold`,
    /// Workflow #285, `runtime-client` 56). Returns the holds made, let go or taken in and how many
    /// there are now. The Runtime's refusals (`ledger_hold_name_taken`, `ledger_hold_unknown`,
    /// `ledger_hold_limit_reached`, `ledger_hold_run_unknown`, `ledger_hold_range_unrecorded`,
    /// `instance_unknown`) come with their code, nothing written. Send it only to a Runtime whose
    /// manifest declares `runtime-client` 56 or later: one that does not know the request drops the
    /// connection, which this call reports as `runtime_operation_unsupported`.
    pub fn ledger_hold(
        &self,
        action: actingcommand_contract::LedgerHoldAction,
    ) -> RuntimeClientResult<actingcommand_contract::LedgerHoldChange> {
        use actingcommand_contract::LedgerHoldAction as Action;
        const OPERATION: Location = ContractLocation::LedgerHold.location();
        let named = match &action {
            Action::Add { name, .. } | Action::Release { name } => vec![name.clone()],
            Action::Import { holds } => holds.iter().map(|hold| hold.name.clone()).collect(),
        };
        match self.send_or_dropped(OPERATION, RuntimeOperation::LedgerHold { action })? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::LedgerHoldChanged { change }
                    if change.holds.iter().all(|hold| named.contains(&hold.name)) =>
                {
                    Ok(change)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Every ledger hold, with the alias its application has now (`LedgerHoldView`, Workflow #285,
    /// `runtime-client` 56), recording nothing. Send it only to a Runtime whose manifest declares that
    /// revision or later, as [`Self::ledger_hold`].
    pub fn ledger_holds(&self) -> RuntimeClientResult<actingcommand_contract::LedgerHoldView> {
        const OPERATION: Location = ContractLocation::LedgerHoldView.location();
        match self.send_or_dropped(OPERATION, RuntimeOperation::LedgerHoldView)? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::LedgerHoldsRead { view } => Ok(view),
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Of `runs` (1 to `MAX_RECLAIMED_RUNS`, each once), those the ledger says some records of were
    /// reclaimed, with which class of them, how many and when (`ReclaimedRuns`, Workflow #285,
    /// `runtime-client` 58), recording nothing. Ask it after the run was read: what is missing of a run
    /// that is not in the answer was then never recorded. A Runtime that does not know the request drops
    /// the connection, which this call reports as `runtime_operation_unsupported`; such a build is older
    /// than any ledger with reclaimed records.
    pub fn reclaimed_runs(
        &self,
        runs: &[actingcommand_contract::RunId],
    ) -> RuntimeClientResult<actingcommand_contract::ReclaimedRunsView> {
        const OPERATION: Location = ContractLocation::ReclaimedRuns.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::ReclaimedRuns {
                runs: runs.to_vec(),
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::ReclaimedRunsRead { view } if view.answers(runs) => Ok(view),
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => Err(self.unsupported_after_drop(OPERATION, error)),
        }
    }

    /// Sets or clears one value of `instance_alias`'s goal page by its name (`EditGoal`, Workflow
    /// #463 V3, register §1.383, `runtime-client` 9), only while the goal record's version is
    /// `expected_version` when one is given (absent from the request when `None`). Returns the
    /// record's version after the edit and the event that holds it.
    pub fn edit_goal(
        &self,
        instance_alias: &str,
        expected_version: Option<u64>,
        op: actingcommand_contract::GoalEdit,
    ) -> RuntimeClientResult<actingcommand_contract::GoalEdited> {
        const OPERATION: Location = ClientLocation::RuntimeEditGoal.location();
        match self.execute(
            OPERATION,
            RuntimeOperation::EditGoal {
                instance_alias: instance_alias.to_owned(),
                expected_version,
                op,
            },
        )? {
            RuntimeResult::GoalEdited { edited } => Ok(edited),
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// The end of a `send_or_dropped` read whose connection ended before its receipt: once a new
    /// connection reaches the same owner epoch, `runtime_operation_unsupported` with the drop as
    /// its related failure; otherwise the drop with the reconnect's failure (as `start_report`).
    fn unsupported_after_drop(
        &self,
        operation: Location,
        error: RuntimeClientError,
    ) -> RuntimeClientError {
        match self.reconnect_in_owner_epoch(operation) {
            Ok(()) => RuntimeClientError::fatal(ClientCode::RuntimeOperationUnsupported, operation)
                .with_related(error),
            Err(reconnect) => error.with_related(reconnect),
        }
    }

    /// Starts, stops or restarts the emulator instance through the Runtime (no lease is
    /// acquired; the host fences the instance itself). Returns the
    /// `RuntimeResult::EmulatorInstanceControlled` result verbatim. The receipt wait is
    /// `emulator_control_response_timeout(action)` because the host waits for readiness.
    pub fn control_emulator_instance(
        &self,
        instance_alias: &str,
        action: EmulatorInstanceAction,
    ) -> RuntimeClientResult<RuntimeResult> {
        let correlation =
            self.issue_correlation(ContractLocation::ControlEmulatorInstance.location())?;
        let receipt = self.execute_receipt_with_correlation(
            ContractLocation::ControlEmulatorInstance.location(),
            RuntimeOperation::ControlEmulatorInstance {
                instance_alias: instance_alias.to_string(),
                action,
            },
            correlation,
            Some(emulator_control_response_timeout(action)),
        )?;
        match receipt.result() {
            Some(
                result @ RuntimeResult::EmulatorInstanceControlled {
                    instance_alias: completed_alias,
                    action: completed_action,
                    ..
                },
            ) if completed_alias == instance_alias && *completed_action == action => {
                Ok(result.clone())
            }
            _ => Err(self.unexpected_result(ContractLocation::ControlEmulatorInstance.location())),
        }
    }

    /// Pauses scheduling (`PauseScheduling`, Workflow #191 ps1) and returns the
    /// `RuntimeResult::SchedulingPaused` result verbatim. An instance pause answers at the latest
    /// once its drain and the host's checkpoint grace (`SCHEDULING_PAUSE_CHECKPOINT_GRACE_MS`) have
    /// passed, so the receipt wait is `drain_timeout_ms` plus that grace plus the IO margin. #480
    /// PG-2c (`runtime-client` 12): the pause is a person's, `stand` ([`Self::pause_scheduling_as`]
    /// sends another mode and returns the receipt's outcome too).
    pub fn pause_scheduling(
        &self,
        scope: SchedulingPauseScope,
        pause_reason: SchedulingPauseReason,
        drain_timeout_ms: u64,
    ) -> RuntimeClientResult<RuntimeResult> {
        self.pause_scheduling_as(
            scope,
            pause_reason,
            drain_timeout_ms,
            SchedulingPauseMode::Stand,
        )
        .map(|answer| answer.result)
    }

    /// #480 PG-2c (register §1.472, `runtime-client` 12): pauses scheduling with `pause_mode`
    /// (`stand` for a person's pause, `quiet_or_lift` for a tool's hold) and returns the
    /// `RuntimeResult::SchedulingPaused` result with its receipt's outcome: the success code, with
    /// `scheduling_pause_standing` (a `stand` pause that answered before its instance was quiet:
    /// its stage and what is in the way), `scheduling_pause_kept_at_shutdown` or
    /// `scheduling_pause_lifted_by_resume` as its cause when the Runtime gave one. The receipt
    /// wait is [`Self::pause_scheduling`]'s. A Runtime of revision 11 or lower cannot decode the
    /// request: it ends the connection without a receipt, and this call reports that.
    pub fn pause_scheduling_as(
        &self,
        scope: SchedulingPauseScope,
        pause_reason: SchedulingPauseReason,
        drain_timeout_ms: u64,
        pause_mode: SchedulingPauseMode,
    ) -> RuntimeClientResult<SchedulingPauseAnswer> {
        let io_timeout = self
            .connection(ContractLocation::PauseScheduling.location())?
            .io_timeout;
        let response_timeout = pause_scheduling_response_timeout(drain_timeout_ms, io_timeout)?;
        let receipt = self.execute_receipt(
            ContractLocation::PauseScheduling.location(),
            RuntimeOperation::PauseScheduling {
                scope: scope.clone(),
                pause_reason,
                drain_timeout_ms,
                pause_mode,
                expires_at_unix_ms: None,
            },
            Some(response_timeout),
        )?;
        match receipt.result() {
            Some(result @ RuntimeResult::SchedulingPaused { scope: paused, .. })
                if *paused == scope =>
            {
                Ok(SchedulingPauseAnswer {
                    result: result.clone(),
                    outcome: receipt.outcome().clone(),
                })
            }
            _ => Err(self.unexpected_result(ContractLocation::PauseScheduling.location())),
        }
    }

    /// PAUSE-EXPIRY (`runtime-client` 28; `contracts/scheduling-pause.md`, "Persistence and
    /// expiry"): [`Self::pause_scheduling_as`] of a tool's hold of the instance `instance_alias`
    /// (`quiet_or_lift`, the only mode a deadline is taken with) that the Runtime lifts by itself at
    /// `expires_at_unix_ms`, a moment of the Runtime's clock one minute to one day ahead; only this
    /// call writes the member, with the same receipt wait. A Runtime of revision 27 or lower cannot
    /// decode the request and ends the connection without a receipt, pausing nothing: only when
    /// this call wrote its own frame and that connection then ended before the receipt header does
    /// the client reconnect and, in the same owner epoch, report `runtime_operation_unsupported`, as
    /// `status_with_pending_move` reports it. Every other failure is returned unchanged.
    pub fn pause_scheduling_expiring_as(
        &self,
        instance_alias: &str,
        pause_reason: SchedulingPauseReason,
        drain_timeout_ms: u64,
        expires_at_unix_ms: u64,
    ) -> RuntimeClientResult<SchedulingPauseAnswer> {
        const OPERATION: Location = ContractLocation::PauseScheduling.location();
        let io_timeout = self.connection(OPERATION)?.io_timeout;
        let response_timeout = pause_scheduling_response_timeout(drain_timeout_ms, io_timeout)?;
        let scope = SchedulingPauseScope::Instance {
            instance_alias: instance_alias.to_owned(),
        };
        let receipt = match self.send_or_dropped_receipt_within(
            OPERATION,
            RuntimeOperation::PauseScheduling {
                scope: scope.clone(),
                pause_reason,
                drain_timeout_ms,
                pause_mode: SchedulingPauseMode::QuietOrLift,
                expires_at_unix_ms: Some(expires_at_unix_ms),
            },
            Some(response_timeout),
        )? {
            SentReceipt::Answered(receipt) => receipt,
            SentReceipt::Dropped(error) => {
                return Err(self.unsupported_after_drop(OPERATION, error));
            }
        };
        match receipt.result() {
            Some(result @ RuntimeResult::SchedulingPaused { scope: paused, .. })
                if *paused == scope =>
            {
                Ok(SchedulingPauseAnswer {
                    result: result.clone(),
                    outcome: receipt.outcome().clone(),
                })
            }
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// Lifts a scheduling pause (`ResumeScheduling`, Workflow #191 ps1) and returns the
    /// `RuntimeResult::SchedulingResumed` result verbatim. An instance resume reconnects the
    /// device, so its receipt wait is `CONNECTION_PREPARATION_WAIT_MS` (Workflow #191 h2) plus
    /// the reconnect claim's wait in the instance's queue, `CONNECTION_PREPARATION_CLAIM_WAIT_MS`
    /// (Workflow #369 W-3), plus the IO margin: 33 000 ms + IO; a global resume keeps the IO
    /// timeout. #480 PG-2d: [`Self::resume_scheduling_as`] returns the receipt's outcome too.
    pub fn resume_scheduling(
        &self,
        scope: SchedulingPauseScope,
    ) -> RuntimeClientResult<RuntimeResult> {
        self.resume_scheduling_as(scope).map(|answer| answer.result)
    }

    /// #480 PG-2d (register §1.481): [`Self::resume_scheduling`], the same request and receipt
    /// wait, returning the `RuntimeResult::SchedulingResumed` result with its receipt's outcome
    /// ([`SchedulingResumeAnswer`], the shape of [`Self::pause_scheduling_as`]): the success code,
    /// with a cause when the Runtime ran no reconnect, one of three:
    /// `scheduling_resume_without_reconnect` when it lifted a person's pause that was not quiet
    /// yet, `scheduling_resume_without_backend` (Workflow #479 F-2) when the instance's device
    /// system has no backend in this build (an iOS handset), `scheduling_resume_reconnect_deferred`
    /// (RESUME-DEFER) when another member of the instance's device group held the device and the
    /// reconnect follows once it is free.
    pub fn resume_scheduling_as(
        &self,
        scope: SchedulingPauseScope,
    ) -> RuntimeClientResult<SchedulingResumeAnswer> {
        self.resume_unconditional_as(scope, false)
    }

    /// #479 PERSON fix round 1 (`runtime-client` 19; `contracts/scheduling-pause.md`, "Resume"):
    /// a person's resume of one instance that also says the page it waits on is dealt with
    /// (`ResumeScheduling.person_dealt_with`): its wait for a person ends, and its pause with it
    /// when one holds it. With `expected` it is [`Self::resume_scheduling_expected_as`]'s request,
    /// with its reading after a dropped connection; without, [`Self::resume_scheduling_as`]'s. The
    /// same receipt wait and answer. A Runtime of revision 18 or lower cannot decode the member.
    pub fn resume_scheduling_dealt_with_as(
        &self,
        scope: SchedulingPauseScope,
        expected: Option<SchedulingPauseExpectation>,
    ) -> RuntimeClientResult<SchedulingResumeAnswer> {
        match expected {
            Some(expected) => self.resume_expected_with_as(scope, expected, true),
            None => self.resume_unconditional_as(scope, true),
        }
    }

    /// [`Self::resume_scheduling_as`], its request saying `person_dealt_with` (#479 PERSON fix
    /// round 1; `false`: the request of revision 18 byte for byte).
    fn resume_unconditional_as(
        &self,
        scope: SchedulingPauseScope,
        person_dealt_with: bool,
    ) -> RuntimeClientResult<SchedulingResumeAnswer> {
        let receipt = self.execute_receipt(
            ContractLocation::ResumeScheduling.location(),
            RuntimeOperation::ResumeScheduling {
                scope: scope.clone(),
                expected: None,
                person_dealt_with,
            },
            None,
        )?;
        self.resumed_answer(
            &receipt,
            &scope,
            ContractLocation::ResumeScheduling.location(),
        )
    }

    /// #480 PG-2d: the answer of a resume of `scope` from its completed `receipt`: its
    /// `SchedulingResumed` result of that scope and its outcome; any other result is unexpected at
    /// `operation`.
    fn resumed_answer(
        &self,
        receipt: &RuntimeReceipt,
        scope: &SchedulingPauseScope,
        operation: Location,
    ) -> RuntimeClientResult<SchedulingResumeAnswer> {
        match receipt.result() {
            Some(result @ RuntimeResult::SchedulingResumed { scope: resumed, .. })
                if resumed == scope =>
            {
                Ok(SchedulingResumeAnswer {
                    result: result.clone(),
                    outcome: receipt.outcome().clone(),
                })
            }
            _ => Err(self.unexpected_result(operation)),
        }
    }

    /// Lifts only the scheduling pause the caller saw (`ResumeScheduling` with `expected`,
    /// Workflow #338 R4): the Runtime refuses any other pause with
    /// `scheduling_pause_owner_epoch_mismatch` or `scheduling_pause_revision_mismatch`. A Runtime
    /// that does not know the condition drops the connection without a receipt: only when this
    /// call wrote its own frame and that connection then ended before the receipt header
    /// (`send_or_dropped`) does the client reconnect and, in the same owner epoch, read `Status`:
    /// the scope still paused at the expected revision is `runtime_operation_unsupported`
    /// (nothing was lifted); anything else is the uncertain
    /// `runtime_scheduling_resume_unconfirmed`. Every other failure, a connection already failed
    /// before this call or a receipt that timed out included, is returned unchanged. It never
    /// falls back to an unconditional resume. #480 PG-2d: [`Self::resume_scheduling_expected_as`]
    /// returns the receipt's outcome too.
    pub fn resume_scheduling_expected(
        &self,
        scope: SchedulingPauseScope,
        expected: SchedulingPauseExpectation,
    ) -> RuntimeClientResult<RuntimeResult> {
        self.resume_scheduling_expected_as(scope, expected)
            .map(|answer| answer.result)
    }

    /// #480 PG-2d (register §1.481): [`Self::resume_scheduling_expected`], the same request, the
    /// same reading after a dropped connection and the same failures, returning the
    /// `RuntimeResult::SchedulingResumed` result with its receipt's outcome
    /// ([`SchedulingResumeAnswer`]): `scheduling_resume_without_reconnect` as the success code's
    /// cause when no reconnect ran.
    pub fn resume_scheduling_expected_as(
        &self,
        scope: SchedulingPauseScope,
        expected: SchedulingPauseExpectation,
    ) -> RuntimeClientResult<SchedulingResumeAnswer> {
        self.resume_expected_with_as(scope, expected, false)
    }

    /// [`Self::resume_scheduling_expected_as`], its request saying `person_dealt_with` (#479
    /// PERSON fix round 1; `false`: the request of revision 18 byte for byte).
    fn resume_expected_with_as(
        &self,
        scope: SchedulingPauseScope,
        expected: SchedulingPauseExpectation,
        person_dealt_with: bool,
    ) -> RuntimeClientResult<SchedulingResumeAnswer> {
        const OPERATION: Location = ContractLocation::ResumeScheduling.location();
        let receipt = match self.send_or_dropped_receipt(
            OPERATION,
            RuntimeOperation::ResumeScheduling {
                scope: scope.clone(),
                expected: Some(expected),
                person_dealt_with,
            },
        )? {
            SentReceipt::Answered(receipt) => receipt,
            SentReceipt::Dropped(error) => {
                let status = match self
                    .reconnect_in_owner_epoch(OPERATION)
                    .and_then(|()| self.status())
                {
                    Ok(status) => status,
                    Err(reconnect) => {
                        return Err(RuntimeClientError::fatal(
                            ClientCode::RuntimeSchedulingResumeUnconfirmed,
                            OPERATION,
                        )
                        .with_related(error)
                        .with_related(reconnect));
                    }
                };
                let revision = match &scope {
                    SchedulingPauseScope::Global => {
                        status.scheduling_pause().map(|pause| pause.revision)
                    }
                    SchedulingPauseScope::Instance { instance_alias } => status
                        .instances()
                        .iter()
                        .find(|instance| instance.instance_alias() == instance_alias)
                        .and_then(|instance| instance.pause())
                        .map(|pause| pause.revision),
                };
                return Err(RuntimeClientError::fatal(
                    if revision == Some(expected.revision) {
                        ClientCode::RuntimeOperationUnsupported
                    } else {
                        ClientCode::RuntimeSchedulingResumeUnconfirmed
                    },
                    OPERATION,
                )
                .with_related(error));
            }
        };
        self.resumed_answer(&receipt, &scope, OPERATION)
    }

    /// Reads what one instance can target and the resource target policy it holds now
    /// (`ResourceTargetView`, Workflow #338 R5). Read-only. A Runtime that does not know the
    /// operation drops the connection without a receipt: only when this call wrote its own frame
    /// and that connection then ended before the receipt header (`send_or_dropped`) does the
    /// client reconnect and, in the same owner epoch, report `runtime_operation_unsupported`.
    /// Every other failure is returned unchanged.
    pub fn resource_target_view(
        &self,
        instance_alias: &str,
    ) -> RuntimeClientResult<actingcommand_contract::ResourceTargetView> {
        const OPERATION: Location = ContractLocation::ResourceTargetView.location();
        match self.send_or_dropped(
            OPERATION,
            RuntimeOperation::ResourceTargetView {
                instance_alias: instance_alias.to_owned(),
            },
        )? {
            SentOutcome::Answered(result) => match *result {
                RuntimeResult::ResourceTargetView { view }
                    if view.instance_alias == instance_alias =>
                {
                    Ok(*view)
                }
                _ => Err(self.unexpected_result(OPERATION)),
            },
            SentOutcome::Dropped(error) => match self.reconnect_in_owner_epoch(OPERATION) {
                Ok(()) => Err(RuntimeClientError::fatal(
                    ClientCode::RuntimeOperationUnsupported,
                    OPERATION,
                )
                .with_related(error)),
                Err(reconnect) => Err(error.with_related(reconnect)),
            },
        }
    }

    /// Sends `operation` once, like `execute`, and tells apart the one failure an older
    /// Runtime's decoder leaves (Workflow #338 R4, R5): this call created and wrote its own frame
    /// on a connection that was not already failed, and the connection then ended before the
    /// receipt header (`runtime_receipt_header_failed` with end of stream, reset or abort, for this
    /// request). A connection already failed by an earlier call fails before anything is written
    /// and is returned unchanged, as is every other failure, a receipt timeout included.
    fn send_or_dropped(
        &self,
        operation_name: Location,
        operation: RuntimeOperation,
    ) -> RuntimeClientResult<SentOutcome> {
        match self.send_or_dropped_receipt(operation_name, operation)? {
            SentReceipt::Answered(receipt) => match receipt.result().cloned() {
                Some(result) => Ok(SentOutcome::Answered(Box::new(result))),
                None => Err(self.unexpected_result(operation_name)),
            },
            SentReceipt::Dropped(error) => Ok(SentOutcome::Dropped(error)),
        }
    }

    /// #480 PG-2d: [`Self::send_or_dropped`] that keeps the Runtime's whole receipt, its outcome
    /// included, for a caller that answers that outcome too; the connection is let go before it
    /// returns.
    fn send_or_dropped_receipt(
        &self,
        operation_name: Location,
        operation: RuntimeOperation,
    ) -> RuntimeClientResult<SentReceipt> {
        self.send_or_dropped_receipt_within(operation_name, operation, None)
    }

    /// [`Self::send_or_dropped_receipt`] whose receipt wait is `response_timeout` when given (the
    /// operation's own otherwise). PAUSE-EXPIRY: a pause with a deadline waits its drain and grace.
    fn send_or_dropped_receipt_within(
        &self,
        operation_name: Location,
        operation: RuntimeOperation,
        response_timeout: Option<Duration>,
    ) -> RuntimeClientResult<SentReceipt> {
        let mut connection = self.connection(operation_name)?;
        let request = connection.request(operation_name, operation.clone(), self.correlation)?;
        let request_id = request.request_id();
        let window_open = matches!(
            &operation,
            RuntimeOperation::OpenLiveView { request, .. } if request.window_for.is_some()
        );
        let receipt = match self.exchange_receipt(
            &mut connection,
            operation_name,
            operation,
            request,
            response_timeout,
        ) {
            Ok(receipt) => receipt,
            Err(error)
                if !connection.device_window && dropped_before_receipt(&error, request_id) =>
            {
                return Ok(SentReceipt::Dropped(error));
            }
            Err(error) => return Err(error),
        };
        if window_open && matches!(receipt.result(), Some(RuntimeResult::LiveViewOpened { .. })) {
            connection.device_window = true;
        }
        drop(connection);
        Ok(SentReceipt::Answered(Box::new(receipt)))
    }

    /// Replaces this handle's connection after a send whose receipt never arrived and checks
    /// that the same owner still answers; another epoch latches `runtime_owner_epoch_changed`.
    fn reconnect_in_owner_epoch(&self, operation: Location) -> RuntimeClientResult<()> {
        {
            let mut connection = self.connection(operation)?;
            let address = self.shared.info.socket_addr().map_err(|_| {
                RuntimeClientError::fatal(SharedCode::RuntimeInfoInvalid, operation)
            })?;
            connection.stream = connect_runtime_stream(address, connection.io_timeout, operation)?;
            connection.binding_transport = None;
            connection.terminal_error = None;
        }
        // Workflow #389 U-2: the new connection binds the same channel.
        self.handshake(operation)
    }

    /// Reconnects one physical instance and self-checks it now (`SelfCheckInstance`,
    /// Workflow #317 sc3) and returns the `RuntimeResult::InstanceSelfChecked` result verbatim.
    /// The receipt wait is `CONNECTION_PREPARATION_WAIT_MS` (#191 h2) plus the self-check
    /// claim's wait in the instance's queue, `CONNECTION_PREPARATION_CLAIM_WAIT_MS` (Workflow
    /// #369 W-3), plus the IO margin: 33 000 ms + IO. Since 0.12.200 `accept_name`, when given, is
    /// a person's word that the emulator under the instance's number is its own under this name
    /// (`runtime-client` 46): the client allows another 10 seconds for that read. Refused
    /// `emulator_name_not_accepted`, nothing is checked.
    pub fn self_check_instance(
        &self,
        instance_alias: &str,
        accept_name: Option<&str>,
    ) -> RuntimeClientResult<RuntimeResult> {
        let result = self.execute(
            ClientLocation::SelfCheckInstance.location(),
            RuntimeOperation::SelfCheckInstance {
                instance_alias: instance_alias.to_owned(),
                accept_name: accept_name.map(str::to_owned),
            },
        )?;
        match &result {
            RuntimeResult::InstanceSelfChecked {
                instance_alias: checked,
                ..
            } if checked == instance_alias => Ok(result),
            _ => Err(self.unexpected_result(ClientLocation::SelfCheckInstance.location())),
        }
    }

    /// Asks for a drill of the registered instance `instance_alias`'s stuck-recovery ladder
    /// (`DrillRecoveryLadder`, Workflow #390 DRILL-1) and returns the drill the Runtime admitted:
    /// its claim waits for the instance's key and its records follow under its
    /// `ladder_request_id`. A `plan` drill never acts on the device; a `device` drill climbs the
    /// rungs on it. The Runtime answers at admission, so the default receipt wait applies. An
    /// answer for another instance or mode is an unexpected result.
    pub fn drill_recovery_ladder(
        &self,
        instance_alias: &str,
        mode: actingcommand_contract::RecoveryDrillMode,
    ) -> RuntimeClientResult<actingcommand_contract::RecoveryLadderDrill> {
        const OPERATION: Location = ClientLocation::RuntimeRecoveryLadderDrill.location();
        match self.execute(
            OPERATION,
            RuntimeOperation::DrillRecoveryLadder {
                instance_alias: instance_alias.to_owned(),
                mode,
            },
        )? {
            RuntimeResult::RecoveryLadderDrillQueued { drill }
                if drill.instance_alias == instance_alias && drill.mode == mode =>
            {
                Ok(drill)
            }
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    /// Asks for a test of the delivery to the registered channel `to` (`AgentWakeTest`, Workflow
    /// #432 AGT-1b) and returns the queued wake; `instance_alias` only names an instance in the
    /// message. The Runtime answers at once and the worker does the rest, so the default receipt
    /// wait applies. An answer for another channel is an unexpected result.
    pub fn agent_wake_test(
        &self,
        to: &str,
        instance_alias: Option<&str>,
    ) -> RuntimeClientResult<actingcommand_contract::AgentWakeTestQueued> {
        const OPERATION: Location = ClientLocation::RuntimeAgentWakeTest.location();
        match self.execute(
            OPERATION,
            RuntimeOperation::AgentWakeTest {
                to: to.to_owned(),
                instance_alias: instance_alias.map(str::to_owned),
            },
        )? {
            RuntimeResult::AgentWakeTestQueued { queued } if queued.channel == to => Ok(queued),
            _ => Err(self.unexpected_result(OPERATION)),
        }
    }

    pub fn acquire_lease(&self, instance_alias: &str) -> RuntimeClientResult<LeaseToken> {
        #[cfg(feature = "test-observation")]
        record_active(
            ObservationStage::ClientAcquireStart,
            ObservationOperation::AcquireLease,
            ObservationThreadRole::Client,
            ObservationOutcome::Started,
            None,
            None,
            None,
        );
        let result = (|| {
            let holder = self
                .connection(ClientLocation::IssueLeaseHolder.location())?
                .ids
                .mint_holder_id()
                .map_err(|_| {
                    RuntimeClientError::fatal(
                        SharedCode::RuntimeIdentifierIssueFailed,
                        ContractLocation::AcquireLease.location(),
                    )
                })?;
            match self.execute(
                ContractLocation::AcquireLease.location(),
                RuntimeOperation::acquire_lease(instance_alias, holder),
            )? {
                RuntimeResult::LeaseGranted { token } => Ok(token),
                _ => Err(self.unexpected_result(ContractLocation::AcquireLease.location())),
            }
        })();
        #[cfg(feature = "test-observation")]
        record_active(
            ObservationStage::ClientAcquireResult,
            ObservationOperation::AcquireLease,
            ObservationThreadRole::Client,
            if result.is_ok() {
                ObservationOutcome::Success
            } else {
                ObservationOutcome::Failure
            },
            None,
            None,
            result.as_ref().ok(),
        );
        result
    }

    pub fn queue_lease(
        &self,
        instance_alias: &str,
        policy: LeaseQueuePolicy,
    ) -> RuntimeClientResult<LeaseAdmission> {
        let holder = self
            .connection(ClientLocation::IssueQueuedLeaseHolder.location())?
            .ids
            .mint_holder_id()
            .map_err(|_| {
                RuntimeClientError::fatal(
                    SharedCode::RuntimeIdentifierIssueFailed,
                    ContractLocation::QueueLease.location(),
                )
            })?;
        match self.execute(
            ContractLocation::QueueLease.location(),
            RuntimeOperation::queue_lease(instance_alias, holder, policy),
        )? {
            RuntimeResult::LeaseGranted { token } => Ok(LeaseAdmission::Granted(token)),
            RuntimeResult::LeaseQueued { status } => Ok(LeaseAdmission::Queued(status)),
            _ => Err(self.unexpected_result(ContractLocation::QueueLease.location())),
        }
    }

    pub fn poll_queued_lease(
        &self,
        queued_request_id: RequestId,
    ) -> RuntimeClientResult<LeaseAdmission> {
        match self.execute(
            ContractLocation::PollQueuedLease.location(),
            RuntimeOperation::PollQueuedLease { queued_request_id },
        )? {
            RuntimeResult::LeaseGranted { token } => Ok(LeaseAdmission::Granted(token)),
            RuntimeResult::LeasePending { status } => Ok(LeaseAdmission::Queued(status)),
            _ => Err(self.unexpected_result(ContractLocation::PollQueuedLease.location())),
        }
    }

    pub fn cancel_queued_lease(&self, queued_request_id: RequestId) -> RuntimeClientResult<()> {
        match self.execute(
            ContractLocation::CancelQueuedLease.location(),
            RuntimeOperation::CancelQueuedLease { queued_request_id },
        )? {
            RuntimeResult::LeaseQueueCancelled { request_id, .. }
                if request_id == queued_request_id =>
            {
                Ok(())
            }
            _ => Err(self.unexpected_result(ContractLocation::CancelQueuedLease.location())),
        }
    }

    pub fn renew_lease(&self, token: &LeaseToken) -> RuntimeClientResult<LeaseToken> {
        #[cfg(feature = "test-observation")]
        record_active(
            ObservationStage::ClientRenewStart,
            ObservationOperation::RenewLease,
            ObservationThreadRole::Client,
            ObservationOutcome::Started,
            None,
            None,
            Some(token),
        );
        let result = match self.execute(
            ContractLocation::RenewLease.location(),
            RuntimeOperation::RenewLease {
                token: token.clone(),
            },
        ) {
            Ok(RuntimeResult::LeaseRenewed { token }) => Ok(token),
            Ok(_) => Err(self.unexpected_result(ContractLocation::RenewLease.location())),
            Err(error) => Err(error),
        };
        #[cfg(feature = "test-observation")]
        record_active(
            ObservationStage::ClientRenewResult,
            ObservationOperation::RenewLease,
            ObservationThreadRole::Client,
            if result.is_ok() {
                ObservationOutcome::Success
            } else {
                ObservationOutcome::Failure
            },
            None,
            None,
            result.as_ref().ok().or(Some(token)),
        );
        result
    }

    pub fn release_lease(&self, token: &LeaseToken) -> RuntimeClientResult<()> {
        #[cfg(feature = "test-observation")]
        record_active(
            ObservationStage::ClientReleaseStart,
            ObservationOperation::ReleaseLease,
            ObservationThreadRole::Client,
            ObservationOutcome::Started,
            None,
            None,
            Some(token),
        );
        let result = match self.execute(
            ContractLocation::ReleaseLease.location(),
            RuntimeOperation::ReleaseLease {
                token: token.clone(),
            },
        ) {
            Ok(RuntimeResult::LeaseReleased {
                instance_id,
                lease_id,
            }) if instance_id == token.instance_id() && lease_id == token.lease_id() => Ok(()),
            Ok(_) => Err(self.unexpected_result(ContractLocation::ReleaseLease.location())),
            Err(error) => Err(error),
        };
        #[cfg(feature = "test-observation")]
        record_active(
            ObservationStage::ClientReleaseResult,
            ObservationOperation::ReleaseLease,
            ObservationThreadRole::Client,
            if result.is_ok() {
                ObservationOutcome::Success
            } else {
                ObservationOutcome::Failure
            },
            None,
            None,
            Some(token),
        );
        result
    }

    pub fn recognize_artifact(
        &self,
        request: actingcommand_contract::SavedArtifactOcrRequest,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        let receipt = self.execute_receipt(
            ContractLocation::RecognizeArtifact.location(),
            RuntimeOperation::RecognizeArtifact {
                request: Box::new(request),
            },
            None,
        )?;
        if !matches!(
            receipt.result(),
            Some(RuntimeResult::ArtifactRecognized { .. })
        ) {
            return Err(self.unexpected_result(ContractLocation::RecognizeArtifact.location()));
        }
        Ok(receipt)
    }

    pub fn observe_readonly(&self, instance_alias: &str) -> RuntimeClientResult<RuntimeFlowOutput> {
        let correlation = self.issue_correlation(ContractLocation::ObserveReadonly.location())?;
        let correlation_id = *correlation.transport();
        let receipt = self.execute_receipt_with_correlation(
            ContractLocation::ObserveReadonly.location(),
            RuntimeOperation::ObserveReadonly {
                instance_alias: instance_alias.to_string(),
            },
            correlation,
            None,
        )?;
        if !matches!(
            receipt.result(),
            Some(RuntimeResult::ReadonlyObservationCompleted { .. })
        ) {
            return Err(self.unexpected_result(ContractLocation::ObserveReadonly.location()));
        }
        self.flow_output(receipt, correlation_id)
    }

    pub fn capture_sequence(
        &self,
        instance_alias: &str,
        spec: CaptureSequenceSpec,
    ) -> RuntimeClientResult<RuntimeFlowOutput> {
        spec.validate().map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeCaptureSequenceInvalid,
                ContractLocation::CaptureSequence.location(),
            )
        })?;
        let response_timeout = {
            let connection = self.connection(ContractLocation::CaptureSequence.location())?;
            capture_sequence_response_timeout(connection.backend_open_timeout, spec)?
        };
        let correlation = self.issue_correlation(ContractLocation::CaptureSequence.location())?;
        let correlation_id = *correlation.transport();
        let receipt = self.execute_receipt_with_correlation(
            ContractLocation::CaptureSequence.location(),
            RuntimeOperation::CaptureSequence {
                instance_alias: instance_alias.to_string(),
                spec,
            },
            correlation,
            Some(response_timeout),
        )?;
        if !matches!(
            receipt.result(),
            Some(RuntimeResult::CaptureSequenceCompleted { .. })
        ) {
            return Err(self.unexpected_result(ContractLocation::CaptureSequence.location()));
        }
        self.flow_output(receipt, correlation_id)
    }

    pub fn safe_reset(&self, instance_alias: &str) -> RuntimeClientResult<RuntimeFlowOutput> {
        let connection = self.connection(ClientLocation::SafeReset.location())?;
        let correlation =
            connection.issue_correlation(ClientLocation::SafeReset.location(), self.correlation)?;
        let holder = connection.ids.mint_holder_id().map_err(|_| {
            RuntimeClientError::fatal(
                SharedCode::RuntimeIdentifierIssueFailed,
                ClientLocation::SafeReset.location(),
            )
        })?;
        let correlation_id = *correlation.transport();
        drop(connection);
        let receipt = self.execute_receipt_with_correlation(
            ClientLocation::SafeReset.location(),
            RuntimeOperation::safe_reset(instance_alias, holder),
            correlation,
            None,
        )?;
        if !matches!(
            receipt.result(),
            Some(RuntimeResult::SafeResetCompleted { .. })
        ) {
            return Err(self.unexpected_result(ClientLocation::SafeReset.location()));
        }
        self.flow_output(receipt, correlation_id)
    }

    pub fn control_application(
        &self,
        instance_alias: &str,
        action: ApplicationLifecycleAction,
    ) -> RuntimeClientResult<RuntimeFlowOutput> {
        let connection = self.connection(ClientLocation::ApplicationLifecycle.location())?;
        let correlation = connection.issue_correlation(
            ClientLocation::ApplicationLifecycle.location(),
            self.correlation,
        )?;
        let holder = connection.ids.mint_holder_id().map_err(|_| {
            RuntimeClientError::fatal(
                SharedCode::RuntimeIdentifierIssueFailed,
                ClientLocation::ApplicationLifecycle.location(),
            )
        })?;
        let correlation_id = *correlation.transport();
        drop(connection);
        let receipt = self.execute_receipt_with_correlation(
            ClientLocation::ApplicationLifecycle.location(),
            RuntimeOperation::application_lifecycle(instance_alias, holder, action),
            correlation,
            None,
        )?;
        if !matches!(
            receipt.result(),
            Some(RuntimeResult::ApplicationLifecycleCompleted {
                action: completed,
                ..
            }) if *completed == action
        ) {
            return Err(self.unexpected_result(ClientLocation::ApplicationLifecycle.location()));
        }
        self.flow_output(receipt, correlation_id)
    }

    /// Prepares and submits one contained task (`prepare_contained_task`, `submit_prepared`).
    pub fn run_contained_task(
        &self,
        instance_alias: &str,
        request: ContainedTaskRequest,
    ) -> RuntimeClientResult<RuntimeFlowOutput> {
        let prepared = self.prepare_contained_task(instance_alias, request)?;
        self.submit_prepared(prepared)
    }

    /// Fixes one contained task's request, correlation and holder identity on this connection
    /// without writing anything (Workflow #338 R2); `submit_prepared` writes it once.
    pub fn prepare_contained_task(
        &self,
        instance_alias: &str,
        request: ContainedTaskRequest,
    ) -> RuntimeClientResult<PreparedContainedTask> {
        let connection = self.connection(ContractLocation::RunContainedTask.location())?;
        let response_timeout = contained_task_response_timeout(
            connection.io_timeout,
            Duration::from_millis(request.response_deadline_ms()),
        )?;
        let correlation = connection.issue_correlation(
            ContractLocation::RunContainedTask.location(),
            self.correlation,
        )?;
        let holder = connection.ids.mint_holder_id().map_err(|_| {
            RuntimeClientError::fatal(
                SharedCode::RuntimeIdentifierIssueFailed,
                ContractLocation::RunContainedTask.location(),
            )
        })?;
        let operation = RuntimeOperation::run_contained_task(instance_alias, holder, request);
        let runtime_request = connection.request_with_correlation(
            ContractLocation::RunContainedTask.location(),
            operation,
            correlation,
        )?;
        Ok(PreparedContainedTask {
            shared: Arc::clone(&self.shared),
            selected_correlation: self.correlation_id(),
            instance_alias: instance_alias.to_owned(),
            holder: *holder.transport(),
            response_timeout,
            runtime_request,
        })
    }

    /// Writes one prepared contained task on the client handle that prepared it and waits for its
    /// receipt, with the timeout recovery and the reset after a cancelled run.
    pub fn submit_prepared(
        &self,
        prepared: PreparedContainedTask,
    ) -> RuntimeClientResult<RuntimeFlowOutput> {
        if !Arc::ptr_eq(&self.shared, &prepared.shared)
            || self.correlation_id() != prepared.selected_correlation
        {
            return Err(RuntimeClientError::fatal(
                ClientCode::RuntimeContainedTaskPreparedClientMismatch,
                ContractLocation::RunContainedTask.location(),
            ));
        }
        let PreparedContainedTask {
            instance_alias,
            response_timeout,
            runtime_request,
            ..
        } = prepared;
        let instance_alias = instance_alias.as_str();
        let correlation_id = runtime_request.correlation_id();
        let operation = runtime_request.operation().clone();
        let mut connection = self.connection(ContractLocation::RunContainedTask.location())?;
        let receipt = match self.exchange_receipt(
            &mut connection,
            ContractLocation::RunContainedTask.location(),
            operation,
            runtime_request.clone(),
            Some(response_timeout),
        ) {
            Ok(receipt) => receipt,
            Err(error)
                if error.code() == ClientCode::RuntimeContainedTaskResponseTimeout.code() =>
            {
                drop(connection);
                let recovery =
                    self.recover_contained_task_timeout(instance_alias, &runtime_request);
                return Err(contained_task_recovery_outcome(error, recovery));
            }
            Err(error) => {
                if !error.is_fatal()
                    && let Some(receipt) = error.committed_receipt()
                {
                    drop(connection);
                    let output = self.flow_output(receipt.clone(), correlation_id)?;
                    return if output.official_ocr_fields_projection.is_some() {
                        Ok(output)
                    } else {
                        Err(error)
                    };
                }
                return Err(error);
            }
        };
        match receipt.result() {
            Some(RuntimeResult::ContainedTaskCompleted { .. }) => {}
            Some(RuntimeResult::ContainedTaskCancelled { reason, .. }) => {
                drop(connection);
                let error = RuntimeClientError::fatal(
                    contained_task_cancelled_code(*reason),
                    ContractLocation::RunContainedTask.location(),
                );
                let recovery = self.safe_reset(instance_alias).map(|_| ());
                return Err(contained_task_recovery_outcome(error, recovery));
            }
            _ => return Err(self.unexpected_result(ContractLocation::RunContainedTask.location())),
        }
        drop(connection);
        self.flow_output(receipt, correlation_id)
    }

    fn recover_contained_task_timeout(
        &self,
        instance_alias: &str,
        original: &RuntimeRequest,
    ) -> RuntimeClientResult<()> {
        {
            let mut connection =
                self.connection(ClientLocation::RecoverContainedTaskTimeout.location())?;
            connection.stream.shutdown(Shutdown::Both).map_err(|_| {
                connection.latch(RuntimeClientError::fatal(
                    ClientCode::RuntimeContainedTaskCancelFailed,
                    ClientLocation::RecoverContainedTaskTimeout.location(),
                ))
            })?;
            let address = self.shared.info.socket_addr().map_err(|_| {
                connection.latch(RuntimeClientError::fatal(
                    SharedCode::RuntimeInfoInvalid,
                    ClientLocation::RecoverContainedTaskTimeout.location(),
                ))
            })?;
            let stream = connect_runtime_stream(
                address,
                connection.io_timeout,
                ClientLocation::RecoverContainedTaskTimeout.location(),
            )
            .map_err(|error| connection.latch(error))?;
            connection.stream = stream;
            connection.binding_transport = None;
            connection.terminal_error = None;
        }

        // Workflow #389 U-2: the recovery connection binds the same channel, so the run's query,
        // cancel and reset go out on it as before.
        self.handshake(ClientLocation::RecoverContainedTaskTimeout.location())
            .map_err(|error| {
                if error.code() == ClientCode::RuntimeOwnerEpochChanged.code() {
                    error
                } else {
                    RuntimeClientError::fatal(
                        ClientCode::RuntimeContainedTaskRecoveryFailed,
                        ClientLocation::RecoverContainedTaskTimeout.location(),
                    )
                    .with_related(error)
                }
            })?;
        let recovery_timeout = {
            let connection =
                self.connection(ClientLocation::RecoverContainedTaskTimeout.location())?;
            connection.io_timeout
        };
        let recovery_deadline = std::time::Instant::now()
            .checked_add(recovery_timeout)
            .ok_or_else(|| {
                RuntimeClientError::fatal(
                    ClientCode::RuntimeContainedTaskRecoveryTimeoutOverflow,
                    ClientLocation::RecoverContainedTaskTimeout.location(),
                )
            })?;
        loop {
            let status = self.contained_task_cancellation_by(
                original.request_id(),
                ClientLocation::RecoverContainedTaskTimeout.location(),
                recovery_deadline,
            )?;
            match status {
                ContainedTaskCancellationStatus::Terminal { .. } => break,
                ContainedTaskCancellationStatus::RecoveryRequired { .. } => {
                    let mut connection =
                        self.connection(ClientLocation::RecoverContainedTaskTimeout.location())?;
                    let response_timeout = connection.io_timeout;
                    let operation = original.operation().clone();
                    let receipt = self.exchange_receipt(
                        &mut connection,
                        ClientLocation::RecoverContainedTaskTimeout.location(),
                        operation,
                        original.clone(),
                        Some(response_timeout),
                    )?;
                    if !matches!(
                        receipt.result(),
                        Some(RuntimeResult::ContainedTaskCancelled { .. })
                            | Some(RuntimeResult::ContainedTaskCompleted { .. })
                    ) {
                        return Err(self.unexpected_result(
                            ClientLocation::RecoverContainedTaskTimeout.location(),
                        ));
                    }
                    break;
                }
                ContainedTaskCancellationStatus::Pending { .. } => {
                    if std::time::Instant::now() >= recovery_deadline {
                        return Err(RuntimeClientError::fatal(
                            ClientCode::RuntimeContainedTaskBusy,
                            ClientLocation::RecoverContainedTaskTimeout.location(),
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        match self.safe_reset(instance_alias) {
            Ok(_) => Ok(()),
            Err(error) => {
                let error = RuntimeClientError::fatal(
                    ClientCode::RuntimeContainedTaskRecoveryFailed,
                    ClientLocation::RecoverContainedTaskTimeout.location(),
                )
                .with_related(error);
                Err(self
                    .connection(ClientLocation::RecoverContainedTaskTimeout.location())?
                    .latch(error))
            }
        }
    }

    /// Sends `CancelContainedTask` once (Workflow #338 R2): it asks the run of `task_request_id`
    /// to stop and returns the Runtime's cancellation status. It has an effect; it is not a query.
    /// A scheduled run's refusal (`scheduled_contained_task_not_client_cancellable`) is returned
    /// unchanged.
    pub fn cancel_contained_task(
        &self,
        task_request_id: RequestId,
    ) -> RuntimeClientResult<ContainedTaskCancellationStatus> {
        self.contained_task_cancellation(
            task_request_id,
            ContractLocation::CancelContainedTask.location(),
        )
    }

    /// Stops a run another client may have submitted and lifts the touches it may still hold
    /// (Workflow #338 R2). It sends `CancelContainedTask` while the run is `Pending` until it is
    /// `Terminal` or `wait` has elapsed; a still pending run is returned with no reset. A cancel
    /// the Runtime's busy ledger did not answer in time is sent again within `wait` too. The
    /// instance is reset (`safe_reset`) only when this call saw the run pending and it ended
    /// cancelled by a client. `RecoveryRequired` is `runtime_contained_task_recovery_required`:
    /// the original request belongs to another process and cannot be resubmitted here.
    pub fn cancel_contained_task_and_reset(
        &self,
        instance_alias: &str,
        task_request_id: RequestId,
        wait: Duration,
    ) -> RuntimeClientResult<ContainedTaskCancelAndReset> {
        const OPERATION: Location = ClientLocation::CancelContainedTaskAndReset.location();
        let deadline = Instant::now().checked_add(wait).ok_or_else(|| {
            RuntimeClientError::fatal(ClientCode::RuntimeContainedTaskCancelWaitInvalid, OPERATION)
        })?;
        let mut saw_pending = false;
        loop {
            let status =
                self.contained_task_cancellation_by(task_request_id, OPERATION, deadline)?;
            match status {
                ContainedTaskCancellationStatus::Pending { .. } => {
                    saw_pending = true;
                    if Instant::now() >= deadline {
                        return Ok(ContainedTaskCancelAndReset {
                            status,
                            reset: None,
                        });
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                ContainedTaskCancellationStatus::RecoveryRequired { .. } => {
                    return Err(RuntimeClientError::fatal(
                        ClientCode::RuntimeContainedTaskRecoveryRequired,
                        OPERATION,
                    ));
                }
                ContainedTaskCancellationStatus::Terminal {
                    task_result: outcome,
                    reason,
                    ..
                } => {
                    let reset = if saw_pending
                        && outcome == TaskOutcome::Cancelled
                        && reason == Some(ContainedTaskCancellationReason::ClientRequested)
                    {
                        match self.safe_reset(instance_alias) {
                            Ok(_) => ContainedTaskResetOutcome::Done,
                            Err(error) => ContainedTaskResetOutcome::Failed(error),
                        }
                    } else {
                        ContainedTaskResetOutcome::NotNeeded
                    };
                    return Ok(ContainedTaskCancelAndReset {
                        status,
                        reset: Some(reset),
                    });
                }
            }
        }
    }

    /// Incident 12-27 (`contracts/ledger-observer.md` §9.1): [`Self::contained_task_cancellation`]
    /// for a caller that waits for the run's end until `deadline`, to reset the instance after it. An
    /// answer that a ledger read was not answered in time ends no such wait: the cancel is sent
    /// again, each time with a request id of its own. At the deadline that answer is the failure.
    fn contained_task_cancellation_by(
        &self,
        task_request_id: RequestId,
        operation: Location,
        deadline: Instant,
    ) -> RuntimeClientResult<ContainedTaskCancellationStatus> {
        loop {
            match self.contained_task_cancellation(task_request_id, operation) {
                Err(error) if ledger_read_unanswered(&error) && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                answered => return answered,
            }
        }
    }

    fn contained_task_cancellation(
        &self,
        task_request_id: RequestId,
        operation: Location,
    ) -> RuntimeClientResult<ContainedTaskCancellationStatus> {
        let RuntimeResult::ContainedTaskCancellation {
            task_request_id: cancelled_request_id,
            status,
        } = self.execute(
            ContractLocation::CancelContainedTask.location(),
            RuntimeOperation::CancelContainedTask { task_request_id },
        )?
        else {
            return Err(self.unexpected_result(ContractLocation::CancelContainedTask.location()));
        };
        if cancelled_request_id != task_request_id {
            return Err(RuntimeClientError::fatal(
                ClientCode::RuntimeContainedTaskCancellationIdentityMismatch,
                operation,
            ));
        }
        Ok(status)
    }

    pub fn input(
        &self,
        token: &LeaseToken,
        action: InputAction,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        self.input_with_frame(token, action, None)
    }

    pub fn input_with_frame(
        &self,
        token: &LeaseToken,
        action: InputAction,
        frame: Option<InputFrameReference>,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        #[cfg(feature = "test-observation")]
        record_active(
            ObservationStage::ClientInputStart,
            ObservationOperation::Input,
            ObservationThreadRole::Client,
            ObservationOutcome::Started,
            None,
            None,
            Some(token),
        );
        let result = match self.execute_receipt(
            ClientLocation::RuntimeInput.location(),
            RuntimeOperation::Input {
                frame,
                token: token.clone(),
                action,
            },
            None,
        ) {
            Ok(receipt)
                if matches!(receipt.result(), Some(RuntimeResult::InputCommitted { .. })) =>
            {
                Ok(receipt)
            }
            Ok(_) => Err(self.unexpected_result(ClientLocation::RuntimeInput.location())),
            Err(error) => Err(error),
        };
        #[cfg(feature = "test-observation")]
        record_active(
            ObservationStage::ClientInputResult,
            ObservationOperation::Input,
            ObservationThreadRole::Client,
            if result.is_ok() {
                ObservationOutcome::Success
            } else {
                ObservationOutcome::Failure
            },
            None,
            None,
            Some(token),
        );
        result
    }

    pub fn record_client_action(
        &self,
        action: ClientActionRecord,
    ) -> RuntimeClientResult<TerminalEvent> {
        self.record_client_action_receipt(action)?
            .terminal()
            .ok_or_else(|| self.unexpected_result(ContractLocation::RecordClientAction.location()))
    }

    /// Returns the complete validated receipt for the same single client-action submission.
    pub fn record_client_action_receipt(
        &self,
        action: ClientActionRecord,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        action.validate().map_err(|_| {
            RuntimeClientError::fatal(
                SharedCode::ClientActionInvalid,
                ContractLocation::RecordClientAction.location(),
            )
        })?;
        let receipt = self.execute_receipt(
            ContractLocation::RecordClientAction.location(),
            RuntimeOperation::RecordClientAction { action },
            None,
        )?;
        if !matches!(receipt.result(), Some(RuntimeResult::ClientActionRecorded)) {
            return Err(self.unexpected_result(ContractLocation::RecordClientAction.location()));
        }
        receipt.terminal().ok_or_else(|| {
            self.unexpected_result(ContractLocation::RecordClientAction.location())
        })?;
        Ok(receipt)
    }

    // Workflow #513 A3 (0.12.137, `runtime-client` 22): `start_agent_session`,
    // `resume_agent_session`, `agent_session_status` and `record_agent_response` are retired with
    // the agent dispatcher's request kinds.

    pub fn prepare_strategic_report(
        &self,
        report: &StrategicReport,
        evidence: Vec<ProjectedArtifactReference>,
    ) -> RuntimeClientResult<RuntimeStrategicPlan> {
        report.validate().map_err(|_| {
            RuntimeClientError::fatal(
                SharedCode::StrategicReportInvalid,
                ContractLocation::PrepareStrategicReport.location(),
            )
        })?;
        let report = encode_policy_document(
            RuntimePlanningDocumentKind::StrategicReport,
            report,
            ContractLocation::PrepareStrategicReport.location(),
        )?;
        let request = RuntimeStrategicReportRequest::new(report, evidence).map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::StrategicReportRequestInvalid,
                ContractLocation::PrepareStrategicReport.location(),
            )
        })?;
        match self.execute(
            ContractLocation::PrepareStrategicReport.location(),
            RuntimeOperation::PrepareStrategicReport {
                request: Box::new(request),
            },
        )? {
            RuntimeResult::StrategicPlanPrepared { plan } => {
                let (report, projection, proposal, preview) = plan.into_parts();
                let projection = self.decode_policy_document(
                    &projection,
                    RuntimePlanningDocumentKind::StrategicProjection,
                    ContractLocation::PrepareStrategicReport.location(),
                )?;
                Ok(RuntimeStrategicPlan {
                    report,
                    projection,
                    proposal,
                    preview,
                })
            }
            _ => Err(self.unexpected_result(ContractLocation::PrepareStrategicReport.location())),
        }
    }

    pub fn project_policy_input_identity(
        &self,
        as_of_ledger_position: u64,
    ) -> RuntimeClientResult<RuntimePolicyInputIdentity> {
        match self.execute(
            ContractLocation::ProjectPolicyInputIdentity.location(),
            RuntimeOperation::ProjectPolicyInputIdentity {
                as_of_ledger_position,
            },
        )? {
            RuntimeResult::PolicyInputIdentityProjected { identity } => Ok(identity),
            _ => {
                Err(self.unexpected_result(ContractLocation::ProjectPolicyInputIdentity.location()))
            }
        }
    }

    pub fn project_policy_forward(
        &self,
        facts: &EvaluationFacts,
        resources: &EvaluationResources,
        time: EvaluationTime,
        seed: u64,
        config: ForwardProjectionConfig,
    ) -> RuntimeClientResult<ForwardProjection> {
        config.validate().map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::ForwardProjectionConfigInvalid,
                ContractLocation::ProjectPolicyForward.location(),
            )
        })?;
        let request = RuntimeForwardProjectionRequest::new(
            encode_policy_document(
                RuntimePlanningDocumentKind::EvaluationFacts,
                facts,
                ContractLocation::ProjectPolicyForward.location(),
            )?,
            encode_policy_document(
                RuntimePlanningDocumentKind::EvaluationResources,
                resources,
                ContractLocation::ProjectPolicyForward.location(),
            )?,
            encode_policy_document(
                RuntimePlanningDocumentKind::EvaluationTime,
                &time,
                ContractLocation::ProjectPolicyForward.location(),
            )?,
            seed,
            encode_policy_document(
                RuntimePlanningDocumentKind::ForwardProjectionConfig,
                &config,
                ContractLocation::ProjectPolicyForward.location(),
            )?,
        )
        .map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::ForwardProjectionRequestInvalid,
                ContractLocation::ProjectPolicyForward.location(),
            )
        })?;
        let operation = RuntimeOperation::ProjectPolicyForward {
            request: Box::new(request),
        };
        match self.execute(ContractLocation::ProjectPolicyForward.location(), operation)? {
            RuntimeResult::PolicyForwardProjected { projection } => self.decode_policy_document(
                &projection,
                RuntimePlanningDocumentKind::ForwardProjection,
                ContractLocation::ProjectPolicyForward.location(),
            ),
            _ => Err(self.unexpected_result(ContractLocation::ProjectPolicyForward.location())),
        }
    }

    pub fn assess_predictive_maintenance(
        &self,
        request: PredictiveMaintenanceRequest,
    ) -> RuntimeClientResult<MaintenanceAssessment> {
        match self.execute(
            ContractLocation::AssessPredictiveMaintenance.location(),
            RuntimeOperation::AssessPredictiveMaintenance {
                query: Box::new(request.transport),
            },
        )? {
            RuntimeResult::PredictiveMaintenanceAssessed { assessment } => self
                .decode_policy_document(
                    &assessment,
                    RuntimePlanningDocumentKind::MaintenanceAssessmentV2,
                    ContractLocation::AssessPredictiveMaintenance.location(),
                ),
            _ => {
                Err(self
                    .unexpected_result(ContractLocation::AssessPredictiveMaintenance.location()))
            }
        }
    }

    pub fn compile_proposal(
        &self,
        proposal: CatalogProposal,
    ) -> RuntimeClientResult<ProposalPreview> {
        proposal.validate().map_err(|_| {
            RuntimeClientError::fatal(
                SharedCode::ProposalInvalid,
                ContractLocation::CompileProposal.location(),
            )
        })?;
        match self.execute(
            ContractLocation::CompileProposal.location(),
            RuntimeOperation::CompileProposal {
                proposal: Box::new(proposal),
            },
        )? {
            RuntimeResult::ProposalEvaluated { preview } => Ok(preview),
            _ => Err(self.unexpected_result(ContractLocation::CompileProposal.location())),
        }
    }

    pub fn promote_proposal(
        &self,
        proposal: CatalogProposal,
    ) -> RuntimeClientResult<ProposalPromotion> {
        proposal.validate().map_err(|_| {
            RuntimeClientError::fatal(
                SharedCode::ProposalInvalid,
                ContractLocation::PromoteProposal.location(),
            )
        })?;
        match self.execute(
            ContractLocation::PromoteProposal.location(),
            RuntimeOperation::PromoteProposal {
                proposal: Box::new(proposal),
            },
        )? {
            RuntimeResult::ProposalPromoted { promotion } => Ok(promotion),
            _ => Err(self.unexpected_result(ContractLocation::PromoteProposal.location())),
        }
    }

    pub fn query_events(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
    ) -> RuntimeClientResult<Vec<ProjectedEvent>> {
        let deadline = Instant::now()
            .checked_add(MAX_COMPLETE_EVENT_QUERY_DURATION)
            .ok_or_else(|| {
                RuntimeClientError::fatal(
                    ClientCode::RuntimeEventQueryTimeLimitInvalid,
                    ContractLocation::QueryRuntimeEvents.location(),
                )
            })?;
        let io_timeout = self
            .connection(ContractLocation::QueryRuntimeEvents.location())?
            .io_timeout;
        let mut events = Vec::new();
        let mut event_ids = BTreeSet::<EventId>::new();
        let mut cursor = None;
        let mut snapshot_ledger_position = None;
        let mut last_sequence = 0_u64;
        for _ in 0..MAX_COMPLETE_EVENT_QUERY_PAGES {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .ok_or_else(|| {
                    RuntimeClientError::fatal(
                        ClientCode::RuntimeEventQueryTimeLimitExceeded,
                        ContractLocation::QueryRuntimeEvents.location(),
                    )
                })?;
            if remaining.is_zero() {
                return Err(RuntimeClientError::fatal(
                    ClientCode::RuntimeEventQueryTimeLimitExceeded,
                    ContractLocation::QueryRuntimeEvents.location(),
                ));
            }
            let request =
                RuntimeEventQueryPageRequest::new(MAX_RUNTIME_EVENT_QUERY_EVENTS, cursor.clone())
                    .map_err(|_| {
                    RuntimeClientError::fatal(
                        ClientCode::RuntimeEventQueryPageRequestInvalid,
                        ContractLocation::QueryRuntimeEvents.location(),
                    )
                })?;
            let page = self.query_event_page_with_timeout(
                query.clone(),
                profile,
                request,
                Some(io_timeout.min(remaining)),
            )?;
            if Instant::now() >= deadline {
                return Err(RuntimeClientError::fatal(
                    ClientCode::RuntimeEventQueryTimeLimitExceeded,
                    ContractLocation::QueryRuntimeEvents.location(),
                ));
            }
            match snapshot_ledger_position {
                Some(expected) if expected != page.snapshot_ledger_position() => {
                    return Err(RuntimeClientError::fatal(
                        ClientCode::RuntimeEventQueryPaginationInvalid,
                        ContractLocation::QueryRuntimeEvents.location(),
                    ));
                }
                None => snapshot_ledger_position = Some(page.snapshot_ledger_position()),
                Some(_) => {}
            }
            for event in page.events() {
                if event.sequence <= last_sequence || !event_ids.insert(event.event_id) {
                    return Err(RuntimeClientError::fatal(
                        ClientCode::RuntimeEventQueryPaginationInvalid,
                        ContractLocation::QueryRuntimeEvents.location(),
                    ));
                }
                if events.len() == MAX_COMPLETE_EVENT_QUERY_EVENTS {
                    return Err(RuntimeClientError::fatal(
                        ClientCode::RuntimeEventQueryEventLimitExceeded,
                        ContractLocation::QueryRuntimeEvents.location(),
                    ));
                }
                last_sequence = event.sequence;
                events.push(event.clone());
            }
            if !page.has_more() {
                return Ok(events);
            }
            if events.len() == MAX_COMPLETE_EVENT_QUERY_EVENTS {
                return Err(RuntimeClientError::fatal(
                    ClientCode::RuntimeEventQueryEventLimitExceeded,
                    ContractLocation::QueryRuntimeEvents.location(),
                ));
            }
            let next = page.next_cursor().cloned().ok_or_else(|| {
                RuntimeClientError::fatal(
                    ClientCode::RuntimeEventQueryPaginationInvalid,
                    ContractLocation::QueryRuntimeEvents.location(),
                )
            })?;
            let previous_sequence = cursor.as_ref().map_or(0, |value| value.after_sequence());
            // #411 A51: a page the Runtime's read budget cut goes on after the position its
            // read reached, at or after its last row.
            if next.after_sequence() < last_sequence || next.after_sequence() <= previous_sequence {
                return Err(RuntimeClientError::fatal(
                    ClientCode::RuntimeEventQueryPaginationInvalid,
                    ContractLocation::QueryRuntimeEvents.location(),
                ));
            }
            cursor = Some(next);
        }
        Err(RuntimeClientError::fatal(
            ClientCode::RuntimeEventQueryPageLimitExceeded,
            ContractLocation::QueryRuntimeEvents.location(),
        ))
    }

    /// Every record `query` selects, oldest first, at one ledger snapshot, handed to `visit` page
    /// by page as each page arrives; none is kept (Workflow #411 A42). Each page is one bounded
    /// QueryEvents answer: at most `MAX_RUNTIME_EVENT_QUERY_EVENTS` records, and the Runtime cuts
    /// it to its response limit. Unlike `query_events` the read has no record count bound; it
    /// ends at its last page, or fails with `runtime_event_query_time_limit_exceeded` when
    /// `deadline` comes first. It checks the cursor, snapshot and order as `query_events` does.
    /// Answers the snapshot position the records were read at. Read-only.
    pub fn visit_events(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
        deadline: Instant,
        mut visit: impl FnMut(&ProjectedEvent),
    ) -> RuntimeClientResult<u64> {
        let operation = ContractLocation::QueryRuntimeEvents.location();
        let failure = |code: ClientCode| RuntimeClientError::fatal(code, operation);
        let io_timeout = self.connection(operation)?.io_timeout;
        let mut cursor = None;
        let mut snapshot_ledger_position = None;
        let mut last_sequence = 0_u64;
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|remaining| !remaining.is_zero())
                .ok_or_else(|| failure(ClientCode::RuntimeEventQueryTimeLimitExceeded))?;
            let request =
                RuntimeEventQueryPageRequest::new(MAX_RUNTIME_EVENT_QUERY_EVENTS, cursor.clone())
                    .map_err(|_| failure(ClientCode::RuntimeEventQueryPageRequestInvalid))?;
            let page = self.query_event_page_with_timeout(
                query.clone(),
                profile,
                request,
                Some(io_timeout.min(remaining)),
            )?;
            match snapshot_ledger_position {
                Some(expected) if expected != page.snapshot_ledger_position() => {
                    return Err(failure(ClientCode::RuntimeEventQueryPaginationInvalid));
                }
                None => snapshot_ledger_position = Some(page.snapshot_ledger_position()),
                Some(_) => {}
            }
            for event in page.events() {
                if event.sequence <= last_sequence {
                    return Err(failure(ClientCode::RuntimeEventQueryPaginationInvalid));
                }
                last_sequence = event.sequence;
                visit(event);
            }
            if !page.has_more() {
                return Ok(page.snapshot_ledger_position());
            }
            let next = page
                .next_cursor()
                .cloned()
                .ok_or_else(|| failure(ClientCode::RuntimeEventQueryPaginationInvalid))?;
            // Every next page starts later: after the page's last record, or (#411 A51) after
            // the position a read the Runtime's budget cut reached, which may hold no record.
            let previous_sequence = cursor.as_ref().map_or(0, |value| value.after_sequence());
            if next.after_sequence() < last_sequence || next.after_sequence() <= previous_sequence {
                return Err(failure(ClientCode::RuntimeEventQueryPaginationInvalid));
            }
            cursor = Some(next);
        }
    }

    /// Projects one completed scheduler/policy/contained-task run from authoritative ledger links.
    pub fn summarize_run(&self, run_id: RunId) -> RuntimeClientResult<Value> {
        let events = self.query_complete_run_events(run_id)?;
        project_run_summary(run_id, &events)
    }

    fn query_complete_run_events(&self, run_id: RunId) -> RuntimeClientResult<Vec<ProjectedEvent>> {
        let query = EventQuery {
            run_id: Some(run_id),
            ..EventQuery::default()
        };
        let mut events = Vec::new();
        let mut event_ids = BTreeSet::<EventId>::new();
        let mut cursor = None;
        let mut snapshot_ledger_position = None;
        let mut last_sequence = 0_u64;
        let mut resident_bytes = 0_usize;
        for _ in 0..MAX_RUN_SUMMARY_PAGES {
            let request =
                RuntimeEventQueryPageRequest::new(MAX_RUNTIME_EVENT_QUERY_EVENTS, cursor.clone())
                    .map_err(|_| {
                    RuntimeClientError::fatal(
                        ClientCode::RunSummaryPageRequestInvalid,
                        ClientLocation::SummarizeRun.location(),
                    )
                })?;
            let page =
                self.query_event_page(query.clone(), ProjectionProfile::Forensic, request)?;
            match snapshot_ledger_position {
                Some(expected) if expected != page.snapshot_ledger_position() => {
                    return Err(RuntimeClientError::fatal(
                        ClientCode::RunSummarySnapshotChanged,
                        ClientLocation::SummarizeRun.location(),
                    ));
                }
                None => snapshot_ledger_position = Some(page.snapshot_ledger_position()),
                Some(_) => {}
            }
            for event in page.events() {
                if event.sequence <= last_sequence || !event_ids.insert(event.event_id) {
                    return Err(RuntimeClientError::fatal(
                        ClientCode::RunSummaryPaginationInvalid,
                        ClientLocation::SummarizeRun.location(),
                    ));
                }
                if events.len() == MAX_RUN_SUMMARY_EVENTS {
                    return Err(RuntimeClientError::fatal(
                        ClientCode::RunSummaryEventLimitExceeded,
                        ClientLocation::SummarizeRun.location(),
                    ));
                }
                let event_bytes = serde_json::to_vec(event).map_err(|_| {
                    RuntimeClientError::fatal(
                        ClientCode::RunSummaryEventEncodeFailed,
                        ClientLocation::SummarizeRun.location(),
                    )
                })?;
                resident_bytes = resident_bytes
                    .checked_add(event_bytes.len())
                    .filter(|total| *total <= MAX_RUN_SUMMARY_RESIDENT_BYTES)
                    .ok_or_else(|| {
                        RuntimeClientError::fatal(
                            ClientCode::RunSummaryResidentLimitExceeded,
                            ClientLocation::SummarizeRun.location(),
                        )
                    })?;
                last_sequence = event.sequence;
                events.push(event.clone());
            }
            if !page.has_more() {
                return Ok(events);
            }
            if events.len() == MAX_RUN_SUMMARY_EVENTS {
                return Err(RuntimeClientError::fatal(
                    ClientCode::RunSummaryEventLimitExceeded,
                    ClientLocation::SummarizeRun.location(),
                ));
            }
            let next = page.next_cursor().cloned().ok_or_else(|| {
                RuntimeClientError::fatal(
                    ClientCode::RunSummaryPaginationInvalid,
                    ClientLocation::SummarizeRun.location(),
                )
            })?;
            let previous_sequence = cursor.as_ref().map_or(0, |value| value.after_sequence());
            // #411 A51: a page the Runtime's read budget cut goes on after the position its
            // read reached, at or after its last row.
            if next.after_sequence() < last_sequence || next.after_sequence() <= previous_sequence {
                return Err(RuntimeClientError::fatal(
                    ClientCode::RunSummaryPaginationInvalid,
                    ClientLocation::SummarizeRun.location(),
                ));
            }
            cursor = Some(next);
        }
        Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryPageLimitExceeded,
            ClientLocation::SummarizeRun.location(),
        ))
    }

    /// Reads the shared ledger view at the request's explicit or first-page snapshot.
    /// Start a new first page when changing the query, connection, or offline root;
    /// a cursor binds query/profile/snapshot, not the identity of another source.
    pub fn query_event_page(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
        page: RuntimeEventQueryPageRequest,
    ) -> RuntimeClientResult<RuntimeEventQueryPage> {
        self.query_event_page_with_timeout(query, profile, page, None)
    }

    /// Reads one bounded range after the Runtime has verified its entire committed material.
    /// Failed or unconfirmed reads invalidate an unfinished assembly; no automatic retry occurs.
    pub fn read_material(
        &self,
        mut request: actingcommand_contract::RuntimeMaterialReadRequest,
    ) -> RuntimeClientResult<actingcommand_contract::RuntimeMaterialReadResult> {
        request.max_reply_bytes = request.max_reply_bytes.min(
            self.connection(ContractLocation::ReadRuntimeMaterial.location())?
                .maximum_frame_bytes,
        );
        request.validate().map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::MaterialReadRequestInvalid,
                ContractLocation::ReadRuntimeMaterial.location(),
            )
        })?;
        let receipt = self.execute_receipt(
            ContractLocation::ReadRuntimeMaterial.location(),
            RuntimeOperation::ReadMaterial {
                request: Box::new(request.clone()),
            },
            None,
        )?;
        match receipt.result() {
            Some(RuntimeResult::MaterialRead { result }) if result.request == request => {
                result.validate().map_err(|_| {
                    self.unexpected_result(ContractLocation::ReadRuntimeMaterial.location())
                })?;
                Ok(result.as_ref().clone())
            }
            _ => Err(self.unexpected_result(ContractLocation::ReadRuntimeMaterial.location())),
        }
    }

    /// Reads one whole committed material through verified ranges on this connection, with the
    /// offline `read_material_complete` result semantics. Every range must verify under one
    /// source identity, and the assembled length and SHA-256 must match the selection. A Runtime
    /// that refuses ranges above 64 KiB as invalid is read at 64 KiB; nothing else is retried.
    /// The deadline and `should_continue` are cooperative: both are checked between ranges, not
    /// inside one exchange. A false `should_continue` ends the read as `material_read_cancelled`.
    pub fn read_material_complete(
        &self,
        selection: RuntimeMaterialSelection,
        max_material_bytes: usize,
        deadline: Instant,
        should_continue: &dyn Fn() -> bool,
    ) -> RuntimeMaterialCompleteResult {
        use RuntimeMaterialCompleteResult::{Failed, NotProvided, Verified};
        use actingcommand_contract::{
            MAX_RUNTIME_MATERIAL_CHUNK_BYTES, MAX_RUNTIME_MATERIAL_REPLY_BYTES,
            RuntimeErrorProjection, RuntimeMaterialReadFailure, RuntimeMaterialReadLimit,
            RuntimeMaterialReadRequest, RuntimeMaterialReadResult, RuntimeMaterialReadSource,
            RuntimeMaterialReadState as State, RuntimeReceiptState,
            validate_material_read_selection,
        };
        const OPERATION: Location = ClientLocation::ReadRuntimeMaterialComplete.location();
        const LEGACY_CHUNK_BYTES: u32 = 64 * 1024;
        let budget_exceeded = |source, code: Code| NotProvided {
            source,
            limit: RuntimeMaterialReadLimit::BudgetExceeded,
            failure: Some(RuntimeMaterialReadFailure {
                code: code.as_str().to_owned(),
                operation: OPERATION.as_str().to_owned(),
                error: RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false),
            }),
            error: None,
        };
        let client_failure = |source, state, code: Code| Failed {
            source,
            state,
            failure: None,
            error: RuntimeClientError::fatal(code, OPERATION),
        };
        let same_source = |left: &RuntimeMaterialReadSource, right: &RuntimeMaterialReadSource| {
            left.reference == right.reference
                && left.sensitivity == right.sensitivity
                && left.request_id == right.request_id
                && left.run_id == right.run_id
                && left.frame_id == right.frame_id
                && left.correlation_id == right.correlation_id
        };
        if max_material_bytes == 0
            || max_material_bytes > isize::MAX as usize
            || validate_material_read_selection(
                selection.event,
                selection.snapshot_position,
                selection.byte_count,
                &selection.sha256,
            )
            .is_err()
        {
            return client_failure(
                None,
                State::RequestDenied,
                ClientCode::MaterialReadRequestInvalid.code(),
            );
        }
        if selection.byte_count > max_material_bytes as u64 {
            return budget_exceeded(None, SharedCode::MaterialReadBudgetExceeded.code());
        }
        let mut bytes = Vec::with_capacity(selection.byte_count as usize);
        let mut request = RuntimeMaterialReadRequest {
            event: selection.event,
            artifact_id: selection.artifact_id,
            snapshot_position: selection.snapshot_position,
            byte_count: selection.byte_count,
            sha256: selection.sha256,
            expected_run_id: selection.run_id,
            expected_frame_id: selection.frame_id,
            expected_request_id: selection.request_id,
            expected_correlation_id: selection.correlation_id,
            offset: 0,
            requested_length: MAX_RUNTIME_MATERIAL_CHUNK_BYTES,
            max_reply_bytes: MAX_RUNTIME_MATERIAL_REPLY_BYTES,
        };
        let mut assembled_source: Option<RuntimeMaterialReadSource> = None;
        while request.offset < request.byte_count {
            if Instant::now() >= deadline {
                return budget_exceeded(
                    assembled_source,
                    SharedCode::MaterialReadBudgetExceeded.code(),
                );
            }
            if !should_continue() {
                return budget_exceeded(assembled_source, ClientCode::MaterialReadCancelled.code());
            }
            let (result, error) = match self.read_material(request.clone()) {
                Ok(result) => (result, None),
                Err(error) => match error.committed_receipt().and_then(|value| value.result()) {
                    Some(RuntimeResult::MaterialRead { result }) => {
                        (result.as_ref().clone(), Some(error))
                    }
                    // A Runtime from before 192 KiB ranges denies the larger range as invalid.
                    _ if request.requested_length > LEGACY_CHUNK_BYTES
                        && !error.is_fatal()
                        && error.projection().is_some_and(|value| {
                            value.code == RuntimeErrorCode::InvalidRequest
                        })
                        && error.received_receipt().is_some_and(|receipt| {
                            receipt.state() == RuntimeReceiptState::Denied
                                && receipt.result().is_none()
                        }) =>
                    {
                        request.requested_length = LEGACY_CHUNK_BYTES;
                        continue;
                    }
                    _ => {
                        let state = if error
                            .received_receipt()
                            .is_some_and(|receipt| receipt.state() == RuntimeReceiptState::Denied)
                        {
                            State::RequestDenied
                        } else {
                            State::ReadFailed
                        };
                        return Failed {
                            source: assembled_source,
                            state,
                            failure: None,
                            error,
                        };
                    }
                },
            };
            let RuntimeMaterialReadResult {
                source,
                state,
                limit,
                chunk,
                failure,
                ..
            } = result;
            match (state, source, chunk, limit) {
                (State::Verified, Some(source), Some(chunk), _) => {
                    if assembled_source
                        .as_ref()
                        .is_some_and(|first| !same_source(first, &source))
                    {
                        return client_failure(
                            Some(source),
                            State::IntegrityFailed,
                            ClientCode::MaterialReadSourceChanged.code(),
                        );
                    }
                    if chunk.actual_length == 0
                        || chunk.bytes.len() != chunk.actual_length as usize
                        || request
                            .offset
                            .checked_add(u64::from(chunk.actual_length))
                            .is_none_or(|end| end > request.byte_count)
                    {
                        return client_failure(
                            Some(source),
                            State::IntegrityFailed,
                            ClientCode::MaterialReadChunkInvalid.code(),
                        );
                    }
                    request.offset += u64::from(chunk.actual_length);
                    bytes.extend_from_slice(&chunk.bytes);
                    assembled_source = Some(source);
                }
                (State::NotProvided, source, _, Some(limit)) => {
                    return NotProvided {
                        source,
                        limit,
                        failure,
                        error,
                    };
                }
                (state, source, _, _) => {
                    return Failed {
                        source,
                        state,
                        failure,
                        error: error.unwrap_or_else(|| {
                            RuntimeClientError::fatal(
                                ClientCode::RuntimeResultUnexpected,
                                OPERATION,
                            )
                        }),
                    };
                }
            }
        }
        if Instant::now() >= deadline {
            return budget_exceeded(
                assembled_source,
                SharedCode::MaterialReadBudgetExceeded.code(),
            );
        }
        if !should_continue() {
            return budget_exceeded(assembled_source, ClientCode::MaterialReadCancelled.code());
        }
        match assembled_source {
            Some(source)
                if bytes.len() as u64 == request.byte_count
                    && canonical_sha256(&bytes) == request.sha256 =>
            {
                Verified { source, bytes }
            }
            source => client_failure(
                source,
                State::IntegrityFailed,
                ClientCode::MaterialReadAssemblyMismatch.code(),
            ),
        }
    }

    fn query_event_page_with_timeout(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
        page: RuntimeEventQueryPageRequest,
        response_timeout: Option<Duration>,
    ) -> RuntimeClientResult<RuntimeEventQueryPage> {
        match self.execute_with_timeout(
            ContractLocation::QueryRuntimeEvents.location(),
            RuntimeOperation::QueryEvents {
                query,
                profile,
                page,
            },
            response_timeout,
        )? {
            RuntimeResult::EventPage { page } => Ok(page),
            _ => Err(self.unexpected_result(ContractLocation::QueryRuntimeEvents.location())),
        }
    }

    pub fn subscribe_events(
        &self,
        request: RuntimeSubscriptionRequest,
    ) -> RuntimeClientResult<RuntimeEventBatch> {
        request.validate().map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeSubscriptionRequestInvalid,
                ContractLocation::SubscribeRuntimeEvents.location(),
            )
        })?;
        let response_timeout = self
            .connection(ContractLocation::SubscribeRuntimeEvents.location())?
            .io_timeout
            .checked_add(Duration::from_millis(request.wait_ms()))
            .ok_or_else(|| {
                RuntimeClientError::fatal(
                    ClientCode::RuntimeSubscriptionTimeoutInvalid,
                    ContractLocation::SubscribeRuntimeEvents.location(),
                )
            })?;
        match self.execute_with_timeout(
            ContractLocation::SubscribeRuntimeEvents.location(),
            RuntimeOperation::SubscribeEvents { request },
            Some(response_timeout),
        )? {
            RuntimeResult::EventBatch { batch } => Ok(batch),
            _ => Err(self.unexpected_result(ContractLocation::SubscribeRuntimeEvents.location())),
        }
    }

    pub fn register_diagnostic_signature(
        &self,
        definition: actingcommand_contract::DiagnosticSignatureDefinition,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        let receipt = self.execute_receipt(
            ContractLocation::RegisterDiagnosticSignature.location(),
            RuntimeOperation::RegisterDiagnosticSignature {
                definition: Box::new(definition),
            },
            None,
        )?;
        match receipt.result() {
            Some(RuntimeResult::SignatureRegistered { .. }) => Ok(receipt),
            _ => {
                Err(self
                    .unexpected_result(ContractLocation::RegisterDiagnosticSignature.location()))
            }
        }
    }

    pub fn match_diagnostic_signatures(
        &self,
        request: actingcommand_contract::RuntimeSignatureMatchRequest,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        let receipt = self.execute_receipt(
            ClientLocation::MatchDiagnosticSignatures.location(),
            RuntimeOperation::MatchDiagnosticSignatures {
                request: Box::new(request),
            },
            None,
        )?;
        match receipt.result() {
            Some(RuntimeResult::SignaturesMatched { .. }) => Ok(receipt),
            _ => Err(self.unexpected_result(ClientLocation::MatchDiagnosticSignatures.location())),
        }
    }

    pub fn retire_diagnostic_signature(
        &self,
        registration: actingcommand_contract::SignatureRegistrationRef,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        let receipt = self.execute_receipt(
            ContractLocation::RetireDiagnosticSignature.location(),
            RuntimeOperation::RetireDiagnosticSignature { registration },
            None,
        )?;
        match receipt.result() {
            Some(RuntimeResult::SignatureRetired { .. }) => Ok(receipt),
            _ => {
                Err(self.unexpected_result(ContractLocation::RetireDiagnosticSignature.location()))
            }
        }
    }

    pub fn begin_authoring_session(&self) -> RuntimeClientResult<RuntimeAuthoringSession> {
        let connection = self.connection(ClientLocation::BeginResourceAuthoring.location())?;
        if connection.actor != EventActor::Lab || connection.source != EventSource::Lab {
            return Err(RuntimeClientError::fatal(
                ClientCode::RuntimeAuthoringOriginInvalid,
                ClientLocation::BeginResourceAuthoring.location(),
            ));
        }
        let correlation = connection.issue_correlation(
            ClientLocation::BeginResourceAuthoring.location(),
            self.correlation,
        )?;
        drop(connection);
        Ok(RuntimeAuthoringSession {
            client: self.clone(),
            correlation,
        })
    }

    pub fn begin_debug_session(&self) -> RuntimeClientResult<RuntimeDebugSession> {
        let connection = self.connection(ClientLocation::BeginRuntimeDebug.location())?;
        if connection.actor != EventActor::Lab || connection.source != EventSource::Lab {
            return Err(RuntimeClientError::fatal(
                ClientCode::RuntimeDebugOriginInvalid,
                ClientLocation::BeginRuntimeDebug.location(),
            ));
        }
        let correlation = connection.issue_correlation(
            ClientLocation::BeginRuntimeDebug.location(),
            self.correlation,
        )?;
        drop(connection);
        Ok(RuntimeDebugSession {
            client: self.clone(),
            correlation,
        })
    }

    fn execute(
        &self,
        operation_name: Location,
        operation: RuntimeOperation,
    ) -> RuntimeClientResult<RuntimeResult> {
        self.execute_with_timeout(operation_name, operation, None)
    }

    fn execute_with_timeout(
        &self,
        operation_name: Location,
        operation: RuntimeOperation,
        response_timeout: Option<Duration>,
    ) -> RuntimeClientResult<RuntimeResult> {
        let receipt = self.execute_receipt(operation_name, operation, response_timeout)?;
        let Some(result) = receipt.result().cloned() else {
            return Err(self.unexpected_result(operation_name));
        };
        Ok(result)
    }

    fn execute_receipt(
        &self,
        operation_name: Location,
        operation: RuntimeOperation,
        response_timeout: Option<Duration>,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        let mut connection = self.connection(operation_name)?;
        let request = connection.request(operation_name, operation.clone(), self.correlation)?;
        self.exchange_receipt(
            &mut connection,
            operation_name,
            operation,
            request,
            response_timeout,
        )
    }

    fn execute_receipt_with_correlation(
        &self,
        operation_name: Location,
        operation: RuntimeOperation,
        correlation: IssuedCorrelationId,
        response_timeout: Option<Duration>,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        let mut connection = self.connection(operation_name)?;
        let request =
            connection.request_with_correlation(operation_name, operation.clone(), correlation)?;
        self.exchange_receipt(
            &mut connection,
            operation_name,
            operation,
            request,
            response_timeout,
        )
    }

    fn exchange_receipt(
        &self,
        connection: &mut RuntimeConnection,
        operation_name: Location,
        operation: RuntimeOperation,
        request: RuntimeRequest,
        response_timeout: Option<Duration>,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        let result = (|| {
            if let Some(error) = &connection.terminal_error {
                return Err(error.clone());
            }
            let response_timeout = within_deadline(
                match response_timeout {
                    Some(timeout) => timeout,
                    None => receipt_response_timeout(
                        &operation,
                        connection.io_timeout,
                        connection.backend_open_timeout,
                    )?,
                },
                connection.deadline,
            );
            let maximum_frame_bytes = connection.maximum_frame_bytes;
            let receipt_deadline = match &operation {
                RuntimeOperation::RunContainedTask { request, .. } => {
                    Some(ReceiptReadDeadline::after(
                        Duration::from_millis(request.response_deadline_ms()),
                        ClientCode::RuntimeReceiptTimeout,
                    ))
                }
                // Workflow #429 R-0c: a bound task's direct run waits for its deadline as a
                // contained task does.
                RuntimeOperation::RunInstanceTask {
                    response_deadline_ms,
                    ..
                } => Some(ReceiptReadDeadline::after(
                    Duration::from_millis(run_instance_task_deadline_ms(*response_deadline_ms)),
                    ClientCode::RuntimeReceiptTimeout,
                )),
                // Workflow #429 R-7a (§3.1, §3.2): the player hold's two requests read their
                // receipt until the formula without the IO margin, and never past the session's
                // deadline. The socket timeout comes after it, so a timeout is always
                // `runtime_receipt_timeout`, and the method settles.
                RuntimeOperation::AcquirePlayerHold { .. }
                | RuntimeOperation::ReleasePlayerHold { .. } => {
                    match player_hold_receipt_waits(&operation, connection.io_timeout) {
                        Some(waits) => Some(ReceiptReadDeadline::within(
                            waits?.deadline,
                            connection.deadline,
                            ClientCode::RuntimeReceiptTimeout,
                        )),
                        None => None,
                    }
                }
                _ => None,
            };
            if connection
                .stream
                .set_read_timeout(Some(response_timeout))
                .is_err()
            {
                return Err(connection.latch(RuntimeClientError::fatal(
                    ClientCode::RuntimeReadTimeoutFailed,
                    operation_name,
                )));
            }
            let exchange_result = exchange::<_, RuntimeReceipt>(
                &mut connection.stream,
                &request,
                maximum_frame_bytes,
                receipt_deadline,
                Some(&request),
                match &operation {
                    RuntimeOperation::ReadMaterial { request } => Some(request.max_reply_bytes),
                    _ => None,
                },
            )
            .map_err(|error| error.with_receipt_header_context(&request, &self.shared.info));
            if connection
                .stream
                .set_read_timeout(Some(connection.io_timeout))
                .is_err()
            {
                let failure = RuntimeClientError::fatal(
                    ClientCode::RuntimeReadTimeoutRestoreFailed,
                    operation_name,
                );
                let failure = match &exchange_result {
                    Err(error) if error.receipt_header_io().is_some() => {
                        failure.with_related(error.clone())
                    }
                    _ => failure,
                };
                return Err(connection.latch(failure));
            }
            let receipt = match exchange_result {
                Ok(receipt) => receipt,
                Err(error)
                    if matches!(&operation, RuntimeOperation::RunContainedTask { .. })
                        && error.code() == ClientCode::RuntimeReceiptTimeout.code() =>
                {
                    return Err(RuntimeClientError::fatal(
                        ClientCode::RuntimeContainedTaskResponseTimeout,
                        operation_name,
                    )
                    .with_related(error));
                }
                Err(error) => return Err(connection.latch(error)),
            };
            if receipt.validate().is_err() {
                #[cfg(feature = "test-observation")]
                record_active(
                    ObservationStage::ReceiptValidationResult,
                    ObservationOperation::Other,
                    ObservationThreadRole::Client,
                    ObservationOutcome::Failure,
                    Some(&request),
                    Some(&receipt),
                    None,
                );
                return Err(connection.latch(RuntimeClientError::fatal(
                    ClientCode::RuntimeReceiptInvalid,
                    operation_name,
                )));
            }
            #[cfg(feature = "test-observation")]
            record_active(
                ObservationStage::ReceiptValidationResult,
                ObservationOperation::Other,
                ObservationThreadRole::Client,
                ObservationOutcome::Success,
                Some(&request),
                Some(&receipt),
                None,
            );
            if receipt.request_id() != request.request_id()
                || receipt.correlation_id() != request.correlation_id()
                || (matches!(
                    &operation,
                    RuntimeOperation::RunContainedTask { .. }
                        | RuntimeOperation::RunInstanceTask { .. }
                ) && matches!(receipt.result(),
                        Some(RuntimeResult::ContainedTaskCompleted { task_request_id, .. }
                            | RuntimeResult::ContainedTaskCancelled { task_request_id, .. })
                            if *task_request_id != request.request_id()))
            {
                return Err(connection.latch(RuntimeClientError::fatal(
                    ClientCode::RuntimeReceiptIdentityMismatch,
                    operation_name,
                )));
            }
            // The guarded write and its refusal must both echo this Lab connection's recorded
            // channel. An untagged or differently tagged answer is not a confirmed rejection.
            if matches!(
                &operation,
                RuntimeOperation::ApplyInstanceChange {
                    expected_binding: Some(_),
                    ..
                } | RuntimeOperation::ApplyInstanceChange {
                    expected_group_binding: Some(_),
                    ..
                }
            ) && (receipt.channel()
                != Some(connection.channel.recorded(request.source()).channel)
                || receipt.via().is_some()
                || receipt.initiator().is_some())
            {
                return Err(connection.latch(RuntimeClientError::fatal(
                    ClientCode::RuntimeReceiptIdentityMismatch,
                    operation_name,
                )));
            }
            if let RuntimeOperation::ApplyInstanceChange {
                expected_group_binding: Some(_),
                dry_run,
                ..
            } = &operation
                && receipt.error_projection().is_some()
                && (receipt.result().is_some() || (*dry_run && receipt.terminal().is_some()))
            {
                return Err(connection.latch(RuntimeClientError::fatal(
                    ClientCode::RuntimeResultUnexpected,
                    operation_name,
                )));
            }
            if matches!(receipt.result(), Some(RuntimeResult::MaterialRead { .. }))
                && !matches!(&operation, RuntimeOperation::ReadMaterial { .. })
                || matches!(
                    receipt.result(),
                    Some(RuntimeResult::ContainedLabOperation { .. })
                ) && !matches!(
                    &operation,
                    RuntimeOperation::RunContainedLabOperation { .. }
                )
            {
                return Err(connection.latch(RuntimeClientError::fatal(
                    ClientCode::RuntimeResultUnexpected,
                    operation_name,
                )));
            }
            if let (
                RuntimeOperation::ReadMaterial { request: expected },
                Some(RuntimeResult::MaterialRead { result }),
            ) = (&operation, receipt.result())
                && &result.request != expected.as_ref()
            {
                return Err(connection.latch(RuntimeClientError::fatal(
                    ClientCode::MaterialReadReceiptSelectionMismatch,
                    operation_name,
                )));
            }
            if let Some(error) = receipt.error_projection() {
                if matches!(
                    &operation,
                    RuntimeOperation::RunContainedLabOperation { .. }
                ) && matches!(
                    receipt.result(),
                    Some(RuntimeResult::ContainedLabOperation { .. })
                ) && !error.fatal
                {
                    // The dedicated verifier consumes the failed operation's committed evidence.
                    return Ok(receipt);
                }
                let mut error =
                    RuntimeClientError::rejected(operation_name, error, receipt.outcome().clone());
                if matches!(
                    operation,
                    RuntimeOperation::RunContainedTask { .. }
                        | RuntimeOperation::RunInstanceTask { .. }
                        | RuntimeOperation::RequestShutdown { .. }
                ) && receipt.terminal().is_some()
                    || (matches!(operation, RuntimeOperation::ReadMaterial { .. })
                        && matches!(receipt.result(), Some(RuntimeResult::MaterialRead { .. })))
                {
                    error = error.with_committed_receipt(receipt.clone());
                } else {
                    error = error.with_received_receipt(receipt.clone());
                }
                return Err(if error.is_fatal() {
                    connection.latch(error)
                } else {
                    error
                });
            }
            if receipt.result().is_none() {
                return Err(connection.latch(RuntimeClientError::fatal(
                    ClientCode::RuntimeResultMissing,
                    operation_name,
                )));
            }
            // An older reply without the requested table cannot prove an empty registry.
            // Conversely no earlier read, including a plain Status, may receive these keys.
            if !receipt.matches_handset_bindings(&operation)
                || !receipt.matches_handset_binding_change(&operation)
            {
                return Err(connection.latch(RuntimeClientError::fatal(
                    ClientCode::RuntimeResultUnexpected,
                    operation_name,
                )));
            }
            if let Some(RuntimeResult::Status { status }) = receipt.result()
                && status.handset_bindings().is_some()
                && status.owner_epoch() != self.shared.info.owner_epoch()
            {
                return Err(connection.latch(RuntimeClientError::fatal(
                    ClientCode::RuntimeOwnerEpochChanged,
                    operation_name,
                )));
            }
            // Reject a reply for another window, takeover or action before another caller
            // sharing this connection can write.
            if let RuntimeOperation::LiveViewControl {
                view_id, action, ..
            } = &operation
                && !receipt.matches_live_view_control(*view_id, action)
            {
                return Err(connection.latch(RuntimeClientError::fatal(
                    ClientCode::RuntimeResultUnexpected,
                    operation_name,
                )));
            }
            Ok(receipt)
        })();
        #[cfg(feature = "test-observation")]
        record_active(
            ObservationStage::ClientTerminalResult,
            ObservationOperation::Other,
            ObservationThreadRole::Client,
            if result.is_ok() {
                ObservationOutcome::Success
            } else {
                ObservationOutcome::Failure
            },
            Some(&request),
            result.as_ref().ok(),
            None,
        );
        result
    }

    fn issue_correlation(&self, operation: Location) -> RuntimeClientResult<IssuedCorrelationId> {
        self.connection(operation)?
            .issue_correlation(operation, self.correlation)
    }

    fn decode_policy_document<T>(
        &self,
        document: &RuntimePlanningDocument,
        kind: RuntimePlanningDocumentKind,
        operation: Location,
    ) -> RuntimeClientResult<T>
    where
        T: DeserializeOwned,
    {
        document.decode(kind).map_err(|_| {
            let error = RuntimeClientError::fatal(
                ClientCode::RuntimePlanningDocumentDecodeFailed,
                operation,
            );
            match self.connection(operation) {
                Ok(mut connection) => connection.latch(error),
                Err(lock_error) => lock_error,
            }
        })
    }

    fn flow_output(
        &self,
        receipt: RuntimeReceipt,
        correlation_id: CorrelationId,
    ) -> RuntimeClientResult<RuntimeFlowOutput> {
        let mut events = self
            .query_events(
                EventQuery {
                    correlation_id: Some(correlation_id),
                    ..EventQuery::default()
                },
                ProjectionProfile::Forensic,
            )
            .map_err(|error| {
                RuntimeClientError::after_commit(
                    ClientCode::RuntimeProjectionFailedAfterTerminal,
                    ClientLocation::QueryRuntimeFlowProjection.location(),
                    receipt.clone(),
                    error,
                )
            })?;
        // Pagination has completed on one snapshot before the shared interaction is partitioned.
        let interaction_run = if self.correlation.is_some() {
            validate_interaction_flow_scope(&receipt, correlation_id, &events).map_err(|error| {
                RuntimeClientError::after_commit(
                    ClientCode::RuntimeProjectionFailedAfterTerminal,
                    ClientLocation::QueryRuntimeFlowProjection.location(),
                    receipt.clone(),
                    error,
                )
            })?
        } else {
            None
        };
        let mut official_ocr_fields_projection = None;
        let official_ocr_projection = resolve_official_ocr_projection(
            &self.shared.state_root,
            &receipt,
            correlation_id,
            &events,
            &mut official_ocr_fields_projection,
        )
        .map_err(|error| {
            RuntimeClientError::after_commit(
                ClientCode::RuntimeOfficialOcrProjectionFailedAfterTerminal,
                ClientLocation::ProjectRuntimeOfficialOcr.location(),
                receipt.clone(),
                error,
            )
        })?;
        if self.correlation.is_some() {
            events.retain(|event| {
                event.links.request_id() == Some(&receipt.request_id())
                    || interaction_run
                        .is_some_and(|(run_id, _)| event.links.run_id() == Some(&run_id))
            });
        }
        Ok(RuntimeFlowOutput {
            receipt,
            events,
            official_ocr_projection,
            official_ocr_fields_projection,
        })
    }

    fn unexpected_result(&self, operation: Location) -> RuntimeClientError {
        let error = RuntimeClientError::fatal(ClientCode::RuntimeResultUnexpected, operation);
        match self.connection(operation) {
            Ok(mut connection) => connection.latch(error),
            Err(lock_error) => lock_error,
        }
    }

    fn connection(
        &self,
        operation: Location,
    ) -> RuntimeClientResult<MutexGuard<'_, RuntimeConnection>> {
        self.shared.connection.lock().map_err(|_| {
            RuntimeClientError::fatal(ClientCode::RuntimeConnectionPoisoned, operation)
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OcrObservationEnvelope {
    schema_version: String,
    task_id: TaskId,
    run_id: RunId,
    frame_id: FrameId,
    frame_index: u32,
    #[serde(default)]
    frame_artifact: Option<ProjectedArtifactReference>,
    observation: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OcrComparisonEnvelope {
    schema_version: String,
    task_id: TaskId,
    run_id: RunId,
    final_frame_id: FrameId,
    report: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OcrObservationPayload {
    #[serde(default)]
    regions: BTreeMap<String, actingcommand_contract::OcrRegionEvidence>,
    #[serde(default)]
    page_id: Option<String>,
    #[serde(default)]
    personal: Option<bool>,
    #[serde(default)]
    target_id: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    confidence: Option<Value>,
    #[serde(default)]
    blocks: Option<Value>,
    #[serde(default)]
    execution: Option<OcrProviderEvidence>,
    #[serde(default)]
    targets: Option<Vec<OcrTargetObservationPayload>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OcrTargetObservationPayload {
    target_id: String,
    text: String,
    confidence: Option<Value>,
    blocks: Value,
    execution: OcrProviderEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct OcrProviderEvidence {
    invocation_id: String,
    session_id: String,
    session_generation: u64,
    requested_provider: RuntimeOfficialOcrProviderKind,
    resolved_provider: RuntimeOfficialOcrProviderKind,
    requested_cuda_ordinal: Option<u32>,
    requested_cuda_identity: Option<String>,
    resolved_cuda_ordinal: Option<u32>,
    resolved_cuda_identity: Option<String>,
    provider_implementation: String,
    provider_binary_sha256: String,
    runtime_version: String,
    model_ref: String,
    model_sha256: String,
    cpu_ep_registered: bool,
    cpu_fallback_disabled: bool,
    fallback_forbidden: bool,
    fallback_observed: Option<bool>,
    complete: bool,
}

fn receipt_ocr_run(
    receipt: &RuntimeReceipt,
    correlation_id: CorrelationId,
    events: &[ProjectedEvent],
) -> RuntimeClientResult<Option<(RunId, TaskId)>> {
    if receipt.correlation_id() != correlation_id {
        return Err(official_ocr_error(
            ClientCode::RuntimeOfficialOcrTerminalIdentityMismatch,
        ));
    }
    let (run_id, task_id) = match receipt.result() {
        Some(RuntimeResult::ContainedTaskCompleted {
            run_id,
            task_id,
            task_result: TaskOutcome::Success,
            ..
        }) => (*run_id, *task_id),
        _ if receipt.error_projection().is_some() => {
            let Some(terminal) = receipt.terminal() else {
                return Ok(None);
            };
            let matching = events
                .iter()
                .filter(|event| {
                    event.event_id == terminal.event_id
                        && event.sequence == terminal.sequence
                        && event.links.correlation_id() == Some(&correlation_id)
                })
                .collect::<Vec<_>>();
            let [event] = matching.as_slice() else {
                return Err(official_ocr_error(
                    ClientCode::RuntimeOfficialOcrTerminalIdentityMismatch,
                ));
            };
            // Only a task.failed terminal can carry OCR evidence; other rejections keep their error.
            if event.event_type != EventType::TaskFailed {
                return Ok(None);
            }
            // The validated receipt binds this exact terminal to its request. Event links are optional.
            if event
                .links
                .request_id()
                .is_some_and(|id| *id != receipt.request_id())
            {
                return Err(official_ocr_error(
                    ClientCode::RuntimeOfficialOcrTerminalIdentityMismatch,
                ));
            }
            let EventPayload::Task(TaskPayload::Semantic(payload)) = full_payload(event)? else {
                return Err(official_ocr_error(
                    ClientCode::RuntimeOfficialOcrTerminalPayloadInvalid,
                ));
            };
            if !matches!(
                payload.fact(),
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Failure,
                    ..
                }
            ) {
                return Err(official_ocr_error(
                    ClientCode::RuntimeOfficialOcrTerminalPayloadInvalid,
                ));
            }
            (
                *event.links.run_id().ok_or_else(|| {
                    official_ocr_error(ClientCode::RuntimeOfficialOcrTerminalIdentityMismatch)
                })?,
                *event.links.task_id().ok_or_else(|| {
                    official_ocr_error(ClientCode::RuntimeOfficialOcrTerminalIdentityMismatch)
                })?,
            )
        }
        _ => return Ok(None),
    };
    Ok(Some((run_id, task_id)))
}

fn validate_interaction_flow_scope(
    receipt: &RuntimeReceipt,
    correlation_id: CorrelationId,
    events: &[ProjectedEvent],
) -> RuntimeClientResult<Option<(RunId, TaskId)>> {
    let run = receipt_ocr_run(receipt, correlation_id, events)?;
    let invalid = || {
        RuntimeClientError::fatal(
            ClientCode::RuntimeFlowProjectionIdentityMismatch,
            ClientLocation::QueryRuntimeFlowProjection.location(),
        )
    };
    let terminal = receipt.terminal().ok_or_else(invalid)?;
    let mut matching = events
        .iter()
        .filter(|event| event.event_id == terminal.event_id && event.sequence == terminal.sequence);
    let event = matching.next().ok_or_else(invalid)?;
    if matching.next().is_some()
        || event
            .links
            .request_id()
            .is_some_and(|id| *id != receipt.request_id())
        || event.links.correlation_id() != Some(&correlation_id)
        || run.is_some_and(|(run_id, task_id)| {
            event.links.run_id() != Some(&run_id) || event.links.task_id() != Some(&task_id)
        })
    {
        return Err(invalid());
    }
    for event in events {
        if event.links.correlation_id() != Some(&correlation_id) {
            return Err(invalid());
        }
        if event.links.request_id().is_none() && event.links.run_id().is_none() {
            return Err(RuntimeClientError::fatal(
                ClientCode::RuntimeFlowProjectionIdentityMissing,
                ClientLocation::QueryRuntimeFlowProjection.location(),
            ));
        }
        if let Some((run_id, task_id)) = run {
            let current_request = event.links.request_id() == Some(&receipt.request_id());
            let current_run = event.links.run_id() == Some(&run_id);
            if (current_request && event.links.run_id().is_some_and(|id| *id != run_id))
                || ((current_request || current_run)
                    && event.links.task_id().is_some_and(|id| *id != task_id))
            {
                return Err(invalid());
            }
        }
    }
    Ok(run)
}

pub(crate) fn resolve_official_ocr_projection(
    state_root: &Path,
    receipt: &RuntimeReceipt,
    correlation_id: CorrelationId,
    events: &[ProjectedEvent],
    fields_projection: &mut Option<RuntimeOfficialOcrFieldsProjection>,
) -> RuntimeClientResult<Option<RuntimeOfficialOcrProjection>> {
    *fields_projection = None;
    let Some((run_id, task_id)) = receipt_ocr_run(receipt, correlation_id, events)? else {
        return Ok(None);
    };
    let (run_id, task_id) = (&run_id, &task_id);
    let marker_expected = official_ocr_marker_expected(events, run_id, task_id)?;
    let candidates = events
        .iter()
        .filter(|event| {
            matches!(
                event.event_type,
                EventType::ArtifactCreated | EventType::ArtifactVerified
            )
        })
        .flat_map(|event| {
            event
                .artifacts
                .iter()
                .map(move |reference| (event, reference))
        })
        .filter(|(_, reference)| {
            reference.kind == ArtifactKind::DiagnosticJson
                && reference.producer == ArtifactProducer::CapturePipeline
        })
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return if marker_expected {
            Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrEvidenceMissing,
            ))
        } else {
            Ok(None)
        };
    }
    if candidates.len() > MAX_COMPLETE_EVENT_QUERY_EVENTS {
        return Err(official_ocr_limit_error());
    }

    let started = Instant::now();
    let canonical_root = fs::canonicalize(state_root)
        .map_err(|_| official_ocr_error(ClientCode::RuntimeOfficialOcrStateRootUnavailable))?;
    let mut total_bytes = 0_u64;
    let mut recognized_artifacts = 0_usize;
    let mut lifecycle = BTreeMap::new();
    let mut run_tasks = BTreeMap::new();
    let mut observations = Vec::new();
    let mut raw_observations = BTreeMap::new();
    let mut provider_evidence = Vec::new();
    let mut comparison = None;

    for (event, reference) in candidates {
        check_official_ocr_duration(started)?;
        reference
            .validate()
            .map_err(|_| official_ocr_error(ClientCode::RuntimeOfficialOcrArtifactInvalid))?;
        let source_run = event.links.run_id();
        let source_task = event.links.task_id();
        if source_run != reference.run_id.as_ref()
            || event.links.correlation_id() != Some(&correlation_id)
            || event.links.frame_id() != reference.frame_id()
            || reference.correlation_id.as_ref() != Some(&correlation_id)
            || reference.retention_class != RetentionClass::DebugFull
            || !matches!(
                reference.redaction_state,
                ArtifactRedactionState::NotRequired | ArtifactRedactionState::Pending
            )
            || (event.links.request_id() == Some(&receipt.request_id())
                && source_run != Some(run_id))
        {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrArtifactIdentityMismatch,
            ));
        }
        let request_scope = match (source_run, source_task) {
            (Some(source_run), Some(source_task)) => {
                if (*source_run == *run_id && *source_task != *task_id)
                    || run_tasks
                        .insert(*source_run, *source_task)
                        .is_some_and(|previous| previous != *source_task)
                {
                    return Err(official_ocr_error(
                        ClientCode::RuntimeOfficialOcrArtifactIdentityMismatch,
                    ));
                }
                None
            }
            // A page observation can have a complete request/frame identity without a debug run.
            (None, None) if event.links.frame_id().is_some() => {
                let request_id = event
                    .links
                    .request_id()
                    .filter(|id| **id != receipt.request_id())
                    .ok_or_else(|| {
                        official_ocr_error(ClientCode::RuntimeOfficialOcrArtifactIdentityMismatch)
                    })?;
                Some(*request_id)
            }
            _ => {
                return Err(official_ocr_error(
                    ClientCode::RuntimeOfficialOcrArtifactIdentityMismatch,
                ));
            }
        };
        let entry = lifecycle.entry(reference.artifact_id).or_insert((
            reference,
            request_scope,
            None,
            None,
        ));
        if entry.0 != reference || entry.1 != request_scope {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrArtifactIdentityConflict,
            ));
        }
        let sequence = match event.event_type {
            EventType::ArtifactCreated => &mut entry.2,
            EventType::ArtifactVerified => &mut entry.3,
            _ => unreachable!("candidate event type is filtered above"),
        };
        if sequence.replace((event.sequence, event.event_id)).is_some() {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrArtifactDuplicate,
            ));
        }
    }

    let logical_artifacts = lifecycle
        .into_values()
        // Every scope's identity and duplicate lifecycle facts were checked before partitioning.
        .filter(|(reference, _, _, _)| reference.run_id.as_ref() == Some(run_id))
        .map(|(reference, _, created, verified)| {
            let (created_sequence, created_event_id) = created.ok_or_else(|| {
                official_ocr_error(ClientCode::RuntimeOfficialOcrArtifactLifecycleIncomplete)
            })?;
            let (verified_sequence, verified_event_id) = verified.ok_or_else(|| {
                official_ocr_error(ClientCode::RuntimeOfficialOcrArtifactLifecycleIncomplete)
            })?;
            if created_sequence >= verified_sequence {
                return Err(official_ocr_error(
                    ClientCode::RuntimeOfficialOcrArtifactLifecycleInvalid,
                ));
            }
            Ok((
                reference,
                created_sequence,
                created_event_id,
                verified_sequence,
                verified_event_id,
            ))
        })
        .collect::<RuntimeClientResult<Vec<_>>>()?;
    for (reference, created_sequence, created_event_id, verified_sequence, verified_event_id) in
        logical_artifacts
    {
        check_official_ocr_duration(started)?;
        let object_key = reference
            .object_key()
            .ok_or_else(|| official_ocr_error(ClientCode::RuntimeOfficialOcrArtifactPathMissing))?;
        if reference.byte_count() > MAX_OFFICIAL_OCR_ARTIFACT_BYTES {
            return Err(official_ocr_limit_error());
        }
        total_bytes = total_bytes
            .checked_add(reference.byte_count())
            .ok_or_else(official_ocr_limit_error)?;
        if total_bytes > MAX_OFFICIAL_OCR_TOTAL_BYTES {
            return Err(official_ocr_limit_error());
        }
        let path = state_root.join(object_key);
        let canonical_path = fs::canonicalize(&path)
            .map_err(|_| official_ocr_error(ClientCode::RuntimeOfficialOcrArtifactReadFailed))?;
        if !canonical_path.starts_with(&canonical_root) {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrArtifactPathInvalid,
            ));
        }
        let metadata = fs::metadata(&canonical_path)
            .map_err(|_| official_ocr_error(ClientCode::RuntimeOfficialOcrArtifactReadFailed))?;
        if !metadata.is_file() || metadata.len() != reference.byte_count() {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrArtifactLengthMismatch,
            ));
        }
        let bytes = fs::read(&canonical_path)
            .map_err(|_| official_ocr_error(ClientCode::RuntimeOfficialOcrArtifactReadFailed))?;
        if canonical_sha256(&bytes) != reference.sha256() {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrArtifactDigestMismatch,
            ));
        }
        let value = serde_json::from_slice::<Value>(&bytes)
            .map_err(|_| official_ocr_error(ClientCode::RuntimeOfficialOcrPayloadMalformed))?;
        match value.get("schema_version").and_then(Value::as_str) {
            Some(OCR_OBSERVATION_SCHEMA) => {
                recognized_artifacts = recognized_artifacts
                    .checked_add(1)
                    .ok_or_else(official_ocr_limit_error)?;
                let envelope =
                    serde_json::from_value::<OcrObservationEnvelope>(value).map_err(|_| {
                        official_ocr_error(ClientCode::RuntimeOfficialOcrPayloadMalformed)
                    })?;
                if envelope.schema_version != OCR_OBSERVATION_SCHEMA
                    || envelope.task_id != *task_id
                    || envelope.run_id != *run_id
                    || reference.frame_id() != Some(&envelope.frame_id)
                {
                    return Err(official_ocr_error(
                        ClientCode::RuntimeOfficialOcrPayloadIdentityMismatch,
                    ));
                }
                let targets =
                    parse_official_ocr_observation(envelope.frame_index, &envelope.observation)?;
                let region_payload: OcrObservationPayload =
                    serde_json::from_value(envelope.observation.clone()).map_err(|_| {
                        official_ocr_error(ClientCode::RuntimeOfficialOcrObservationMalformed)
                    })?;
                for region in region_payload.regions.values() {
                    validate_ocr_region_evidence(region)?;
                    if !events.iter().any(|event| event.links.frame_id() == Some(&envelope.frame_id)
                        && event.links.task_id() == Some(task_id) && event.links.run_id() == Some(run_id)
                        && event.links.correlation_id() == Some(&correlation_id)
                        && event.sequence < created_sequence
                        && matches!(&event.payload, ProjectionPayload::Full(payload) if matches!(payload.as_ref(), EventPayload::Task(TaskPayload::Semantic(recognition))
                            if matches!(recognition.fact(), TaskSemanticFact::RecognitionCompleted { frame_width, frame_height, matched_page, .. }
                                if *frame_width == region.frame_width && *frame_height == region.frame_height
                                    && region_payload.page_id.as_ref().is_none_or(|page| matched_page.as_ref() == Some(page))))))
                    { return Err(official_ocr_error(ClientCode::RuntimeOfficialOcrRegionFrameMismatch)); }
                }
                if let Some(frame) = &envelope.frame_artifact {
                    if frame.kind != ArtifactKind::CaptureFrame
                        || frame.frame_id != Some(envelope.frame_id)
                        || frame.run_id != Some(*run_id)
                        || frame.correlation_id != Some(correlation_id)
                    {
                        return Err(official_ocr_error(
                            ClientCode::RuntimeOfficialOcrFrameIdentityMismatch,
                        ));
                    }
                    let lifecycle = events
                        .iter()
                        .filter(|event| {
                            event
                                .artifacts
                                .iter()
                                .any(|a| a.artifact_id == frame.artifact_id)
                        })
                        .collect::<Vec<_>>();
                    if lifecycle.len() != 2
                        || lifecycle.iter().any(|event| {
                            event.links.task_id() != Some(task_id)
                                || event.links.run_id() != Some(run_id)
                                || event.links.frame_id() != Some(&envelope.frame_id)
                                || event.links.correlation_id() != Some(&correlation_id)
                                || event.artifacts != [frame.clone()]
                        })
                        || lifecycle[0].event_type != EventType::ArtifactCreated
                        || lifecycle[1].event_type != EventType::ArtifactVerified
                        || lifecycle[0].sequence >= lifecycle[1].sequence
                        || lifecycle[1].sequence >= created_sequence
                    {
                        return Err(official_ocr_error(
                            ClientCode::RuntimeOfficialOcrFrameLifecycleMismatch,
                        ));
                    }
                } else if envelope.observation.get("regions").is_some() {
                    return Err(official_ocr_error(
                        ClientCode::RuntimeOfficialOcrFrameIdentityMissing,
                    ));
                }
                if raw_observations
                    .insert(envelope.frame_index, envelope.observation)
                    .is_some()
                {
                    return Err(official_ocr_error(
                        ClientCode::RuntimeOfficialOcrObservationDuplicate,
                    ));
                }
                let mut target_ids = targets
                    .iter()
                    .map(|(_, target_id, _)| target_id.clone())
                    .collect::<Vec<_>>();
                target_ids.sort();
                provider_evidence.extend(targets);
                observations.push(RuntimeOfficialOcrObservation {
                    frame_artifact: envelope.frame_artifact,
                    frame_id: envelope.frame_id,
                    frame_index: envelope.frame_index,
                    artifact: reference.clone(),
                    artifact_created_event_id: created_event_id,
                    artifact_created_sequence: created_sequence,
                    artifact_verified_event_id: verified_event_id,
                    artifact_verified_sequence: verified_sequence,
                    target_ids,
                });
            }
            Some(OCR_COMPARISON_ENVELOPE_SCHEMA) => {
                recognized_artifacts = recognized_artifacts
                    .checked_add(1)
                    .ok_or_else(official_ocr_limit_error)?;
                let envelope =
                    serde_json::from_value::<OcrComparisonEnvelope>(value).map_err(|_| {
                        official_ocr_error(ClientCode::RuntimeOfficialOcrPayloadMalformed)
                    })?;
                if envelope.schema_version != OCR_COMPARISON_ENVELOPE_SCHEMA
                    || envelope.task_id != *task_id
                    || envelope.run_id != *run_id
                    || reference.frame_id() != Some(&envelope.final_frame_id)
                {
                    return Err(official_ocr_error(
                        ClientCode::RuntimeOfficialOcrPayloadIdentityMismatch,
                    ));
                }
                if comparison
                    .replace((
                        reference.clone(),
                        created_sequence,
                        created_event_id,
                        verified_sequence,
                        verified_event_id,
                        envelope.report,
                    ))
                    .is_some()
                {
                    return Err(official_ocr_error(
                        ClientCode::RuntimeOfficialOcrComparisonDuplicate,
                    ));
                }
            }
            _ => {}
        }
    }
    check_official_ocr_duration(started)?;
    if recognized_artifacts == 0 {
        return if marker_expected {
            Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrEvidenceMissing,
            ))
        } else {
            Ok(None)
        };
    }
    if recognized_artifacts > MAX_OFFICIAL_OCR_ARTIFACTS {
        return Err(official_ocr_limit_error());
    }
    let failed = receipt.error_projection().is_some();
    // Verified observation markers, report schema and the typed terminal establish
    // whether a failed run requires a fields report before comparison is mandatory.
    let fields_expected = (failed && marker_expected)
        || raw_observations
            .values()
            .any(|value| value.get("page_id").is_some() || value.get("personal").is_some())
        || comparison.as_ref().is_some_and(|(_, _, _, _, _, report)| {
            report.get("schema_version").and_then(Value::as_str) == Some(OCR_FIELDS_REPORT_SCHEMA)
        });
    if failed && !fields_expected {
        return Ok(None);
    }
    let (
        comparison_artifact,
        comparison_artifact_created_sequence,
        comparison_artifact_created_event_id,
        comparison_artifact_verified_sequence,
        comparison_artifact_verified_event_id,
        comparison_value,
    ) = comparison
        .ok_or_else(|| official_ocr_error(ClientCode::RuntimeOfficialOcrComparisonMissing))?;
    if observations.is_empty() {
        return Err(official_ocr_error(
            ClientCode::RuntimeOfficialOcrObservationMissing,
        ));
    }
    observations.sort_by_key(|observation| observation.frame_index);
    for (expected, observation) in observations.iter().enumerate() {
        if observation.frame_index
            != u32::try_from(expected).map_err(|_| official_ocr_limit_error())?
        {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrObservationOrderInvalid,
            ));
        }
    }
    if comparison_value
        .get("schema_version")
        .and_then(Value::as_str)
        == Some(OCR_FIELDS_REPORT_SCHEMA)
    {
        let records_report: OcrFieldsReport = serde_json::from_value(comparison_value)
            .map_err(|_| official_ocr_error(ClientCode::RuntimeOfficialOcrFieldsMalformed))?;
        let personal = records_report
            .declaration
            .fields
            .iter()
            .any(|f| f.privacy == OcrFieldPrivacy::Personal);
        let redaction = if personal {
            ArtifactRedactionState::Pending
        } else {
            ArtifactRedactionState::NotRequired
        };
        if comparison_artifact.redaction_state != redaction
            || observations
                .iter()
                .any(|o| o.artifact.redaction_state != redaction)
        {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrFieldsPrivacyMismatch,
            ));
        }
        if (records_report.failure.is_some() && !failed)
            || (failed && marker_expected && records_report.failure.is_none())
        {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrFieldsTerminalMismatch,
            ));
        }
        let records = project_ocr_fields(&records_report, &observations, &raw_observations)?;
        let regions_unresolved = records_report
            .records
            .iter()
            .flat_map(|record| &record.fields)
            .all(|field| field.reason == OcrFieldReason::RegionUnresolved);
        let provider_executions = if provider_evidence.is_empty() && (failed || regions_unresolved)
        {
            Vec::new()
        } else {
            project_official_ocr_providers(provider_evidence)?
        };
        *fields_projection = Some(RuntimeOfficialOcrFieldsProjection {
            schema_version: "actingcommand.runtime.official-ocr-fields-projection.v2",
            run_id: *run_id,
            task_id: *task_id,
            report_artifact: comparison_artifact,
            report_created_event_id: comparison_artifact_created_event_id,
            report_verified_event_id: comparison_artifact_verified_event_id,
            declaration: records_report.declaration,
            observations,
            records,
            failure: records_report.failure,
            provider_executions,
        });
        return Ok(None);
    }
    if fields_expected {
        return Err(official_ocr_error(
            ClientCode::RuntimeOfficialOcrModeMismatch,
        ));
    }
    if comparison_artifact.redaction_state != ArtifactRedactionState::NotRequired
        || observations
            .iter()
            .any(|o| o.artifact.redaction_state != ArtifactRedactionState::NotRequired)
        || raw_observations
            .values()
            .any(|v| v.get("page_id").is_some() || v.get("personal").is_some())
    {
        return Err(official_ocr_error(
            ClientCode::RuntimeOfficialOcrModeMismatch,
        ));
    }
    let (summary, report) = parse_official_ocr_comparison(&comparison_value, &observations)?;
    let provider_executions = project_official_ocr_providers(provider_evidence)?;
    Ok(Some(RuntimeOfficialOcrProjection {
        schema_version: OFFICIAL_OCR_PROJECTION_SCHEMA,
        run_id: *run_id,
        task_id: *task_id,
        comparison_artifact,
        comparison_artifact_created_event_id,
        comparison_artifact_created_sequence,
        comparison_artifact_verified_event_id,
        comparison_artifact_verified_sequence,
        observations,
        summary,
        provider_executions,
        comparison: report,
    }))
}

fn project_ocr_fields(
    report: &OcrFieldsReport,
    observations: &[RuntimeOfficialOcrObservation],
    raw: &BTreeMap<u32, Value>,
) -> RuntimeClientResult<Vec<RuntimeOfficialOcrFieldRecord>> {
    let invalid = || official_ocr_error(ClientCode::RuntimeOfficialOcrFieldsInvalid);
    report.declaration.validate().map_err(|_| invalid())?;
    let declaration = &report.declaration;
    if report.schema_version != OCR_FIELDS_REPORT_SCHEMA
        || report.frames_collected == 0
        || report.frames_collected > declaration.limits.max_frames
        || observations.len() != report.frames_collected as usize
        || report.items_collected > declaration.limits.max_items
        || report.total_observed_utf8_bytes > declaration.limits.max_total_bytes
    {
        return Err(invalid());
    }
    let mut groups = Vec::new();
    for field in &declaration.fields {
        if !groups.contains(&field.group) {
            groups.push(field.group.clone());
        }
    }
    if report.records.len() != observations.len() * groups.len() {
        return Err(invalid());
    }
    let mut output = Vec::new();
    let mut items = 0_u32;
    let mut bytes = 0_u64;
    let mut failure_required = false;
    for (index, observation) in observations.iter().enumerate() {
        let payload: OcrObservationPayload = serde_json::from_value(
            raw.get(&observation.frame_index)
                .ok_or_else(invalid)?
                .clone(),
        )
        .map_err(|_| invalid())?;
        let page = payload.page_id.ok_or_else(invalid)?;
        if payload.personal
            != Some(
                declaration
                    .fields
                    .iter()
                    .any(|f| f.privacy == OcrFieldPrivacy::Personal),
            )
        {
            return Err(invalid());
        }
        if !declaration
            .page_ids
            .iter()
            .any(|p| p == &page || page.ends_with(&format!("/{p}")))
            || payload.target_id.is_some()
            || payload.regions.keys().any(|target| {
                !declaration
                    .fields
                    .iter()
                    .any(|field| &field.target_id == target)
            })
        {
            return Err(invalid());
        }
        let targets = payload.targets.ok_or_else(invalid)?;
        items = items
            .checked_add(targets.len() as u32)
            .ok_or_else(invalid)?;
        for target in &targets {
            if !declaration
                .fields
                .iter()
                .any(|f| f.target_id == target.target_id)
                || target.text.len() > declaration.limits.max_string_bytes as usize
            {
                return Err(invalid());
            }
            bytes = bytes
                .checked_add(target.text.len() as u64)
                .ok_or_else(invalid)?;
            let blocks = target.blocks.as_array().ok_or_else(invalid)?;
            for block in blocks {
                let text = block
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                if text.len() > declaration.limits.max_string_bytes as usize {
                    return Err(invalid());
                }
                bytes = bytes.checked_add(text.len() as u64).ok_or_else(invalid)?;
            }
        }
        for (group_index, group) in groups.iter().enumerate() {
            let record = &report.records[index * groups.len() + group_index];
            let expected = declaration
                .fields
                .iter()
                .filter(|f| &f.group == group)
                .collect::<Vec<_>>();
            if record.frame_index != observation.frame_index
                || record.page_id != page
                || &record.group != group
                || record.fields.len() != expected.len()
            {
                return Err(invalid());
            }
            let mut fields = record.fields.clone();
            for (field, declared) in fields.iter_mut().zip(expected) {
                if let Some(detail) = &field.detail {
                    if field.reason != OcrFieldReason::ProviderFailed
                        || detail.len() > declaration.limits.max_string_bytes as usize
                    {
                        return Err(invalid());
                    }
                    bytes = bytes.checked_add(detail.len() as u64).ok_or_else(invalid)?;
                }
                let target = targets.iter().find(|t| t.target_id == declared.target_id);
                if field.field_id != declared.id
                    || field.target_id != declared.target_id
                    || field.redacted
                    || field.raw_text.as_deref() != target.map(|t| t.text.as_str())
                    || (field.reason == OcrFieldReason::Resolved) != field.value.is_some()
                    || field.region.as_ref() != payload.regions.get(&declared.target_id)
                {
                    return Err(invalid());
                }
                if let Some(region) = &field.region {
                    validate_ocr_region_evidence(region)?;
                    if (region.unresolved.is_some())
                        != (field.reason == OcrFieldReason::RegionUnresolved)
                        || (region.unresolved.is_some()
                            && (target.is_some()
                                || field.raw_text.is_some()
                                || field.value.is_some()))
                        || observation.frame_artifact.is_none()
                    {
                        return Err(invalid());
                    }
                } else if field.reason == OcrFieldReason::RegionUnresolved {
                    return Err(invalid());
                }
                match (&declared.value, &field.value) {
                    (
                        OcrFieldType::UnsignedInteger { min, max, format },
                        Some(OcrFieldValue::UnsignedInteger(value)),
                    ) if field
                        .normalized_text
                        .as_deref()
                        .is_some_and(|text| format.parse(text, *min, *max) == Ok(*value)) => {}
                    (
                        OcrFieldType::DictionaryEntry { .. },
                        Some(OcrFieldValue::DictionaryEntry(value)),
                    ) if !value.is_empty()
                        && value.len() <= declaration.limits.max_string_bytes as usize => {}
                    (_, None) => {}
                    _ => return Err(invalid()),
                }
                if matches!(
                    field.reason,
                    OcrFieldReason::LimitExceeded
                        | OcrFieldReason::ProviderFailed
                        | OcrFieldReason::NotCollected
                ) || (declared.required && field.reason != OcrFieldReason::Resolved)
                {
                    failure_required = true;
                }
                if !matches!(
                    field.reason,
                    OcrFieldReason::LimitExceeded
                        | OcrFieldReason::ProviderFailed
                        | OcrFieldReason::NotCollected
                ) && field.normalized_text.as_deref() != field.raw_text.as_deref().map(str::trim)
                {
                    return Err(invalid());
                }
                if let Some(extraction) = &field.extraction {
                    if !matches!(
                        field.reason,
                        OcrFieldReason::Resolved
                            | OcrFieldReason::UnknownEntry
                            | OcrFieldReason::AmbiguousEntry
                            | OcrFieldReason::LowConfidence
                    ) {
                        return Err(invalid());
                    }
                    declared
                        .text_extraction
                        .as_ref()
                        .ok_or_else(invalid)?
                        .verify(
                            field.normalized_text.as_deref().ok_or_else(invalid)?,
                            extraction,
                        )
                        .map_err(|_| invalid())?;
                }
                if declared.privacy == OcrFieldPrivacy::Personal {
                    field.raw_text = None;
                    field.normalized_text = None;
                    field.extraction = None;
                    field.value = None;
                    field.detail = None;
                    field.redacted = true;
                }
            }
            output.push(RuntimeOfficialOcrFieldRecord {
                frame_artifact: observation.frame_artifact.clone(),
                frame_id: observation.frame_id,
                frame_index: observation.frame_index,
                page_id: page.clone(),
                group: group.clone(),
                observation_artifact: observation.artifact.clone(),
                fields,
            });
        }
    }
    if items != report.items_collected
        || bytes != report.total_observed_utf8_bytes
        || failure_required != report.failure.is_some()
    {
        return Err(invalid());
    }
    Ok(output)
}

fn official_ocr_marker_expected(
    events: &[ProjectedEvent],
    run_id: &RunId,
    task_id: &TaskId,
) -> RuntimeClientResult<bool> {
    let mut expected = false;
    for event in events.iter().filter(|event| {
        matches!(
            event.event_type,
            EventType::TaskCompleted | EventType::TaskFailed
        ) && event.links.run_id() == Some(run_id)
            && event.links.task_id() == Some(task_id)
    }) {
        let EventPayload::Task(TaskPayload::Semantic(payload)) = full_payload(event)? else {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrTerminalPayloadInvalid,
            ));
        };
        if let TaskSemanticFact::TerminalCommitted {
            task_result: TaskOutcome::Success,
            scheduling_disposition: Some(disposition),
            ..
        } = payload.fact()
        {
            expected |= matches!(
                disposition.outcome_key(),
                "comparison_recorded" | "fields_recorded"
            );
        }
        if let TaskSemanticFact::TerminalCommitted {
            task_result: TaskOutcome::Failure,
            outcome: Some(outcome),
            ..
        } = payload.fact()
        {
            expected |= *outcome.code() == SharedCode::ContainedTaskOcrFieldsUnresolved.code()
                || *outcome.code() == SharedCode::OcrFieldLowConfidence.code();
        }
    }
    Ok(expected)
}

/// #479 TPL-ALLOW (ledger revision 12): whether an anchor's recorded comparison is one the
/// template allowance rule makes: a passed anchor reaches the bar of the allowance it records (its
/// threshold without one), and recorded allowance evidence names an allowance above 0 and the
/// reach that rule gives its score.
fn anchor_comparison_holds(anchor: &actingcommand_contract::OcrAnchorMatch) -> bool {
    let allowance = actingcommand_contract::TemplateAllowance::of_evidence(anchor.allowance);
    (!anchor.passed || allowance.admits(anchor.score, anchor.threshold))
        && anchor.allowance.is_none_or(|used| {
            used.allowance_milli > 0
                && used.reached == allowance.reach(anchor.score, anchor.threshold)
        })
}

fn validate_ocr_region_evidence(
    region: &actingcommand_contract::OcrRegionEvidence,
) -> RuntimeClientResult<()> {
    use actingcommand_contract::OcrRegionUnresolvedReason as Reason;
    let invalid = || official_ocr_error(ClientCode::RuntimeOfficialOcrRegionInvalid);
    let within = |rect: &actingcommand_contract::OcrRegionRect| {
        rect.x >= 0
            && rect.y >= 0
            && rect.width > 0
            && rect.height > 0
            && i64::from(rect.x) + i64::from(rect.width) <= i64::from(region.frame_width)
            && i64::from(rect.y) + i64::from(rect.height) <= i64::from(region.frame_height)
    };
    if region.frame_width == 0
        || region.frame_height == 0
        || region.width <= 0
        || region.height <= 0
        || region.width as u32 > region.frame_width
        || region.height as u32 > region.frame_height
    {
        return Err(invalid());
    }
    // Ledger revision 15: a region between two templates names its two anchors in `between`.
    if let Some(between) = &region.between {
        return validate_between_region_evidence(region, between);
    }
    match (
        &region.anchor_target_id,
        &region.anchor_match,
        region.offset,
    ) {
        (None, None, None) => {
            if region.unresolved.is_some()
                || !region.roi.as_ref().is_some_and(|roi| {
                    within(roi) && roi.width == region.width && roi.height == region.height
                })
            {
                return Err(invalid());
            }
        }
        (Some(id), Some(anchor), Some(offset)) => {
            if id.is_empty()
                || id.len() > 4096
                || !within(&anchor.rect)
                || !anchor.raw_score.is_finite()
                || !anchor.score.is_finite()
                || !(0.0..=1.0).contains(&anchor.score)
                || !anchor.threshold.is_finite()
                || !(0.0..=1.0).contains(&anchor.threshold)
                || !anchor_comparison_holds(anchor)
            {
                return Err(invalid());
            }
            if !anchor.passed {
                if region.unresolved != Some(Reason::AnchorNotMatched) || region.roi.is_some() {
                    return Err(invalid());
                }
                return Ok(());
            }
            let origin = anchor
                .rect
                .x
                .checked_add(offset.x)
                .zip(anchor.rect.y.checked_add(offset.y));
            let Some((x, y)) = origin else {
                return if region.unresolved == Some(Reason::CoordinateOverflow)
                    && region.roi.is_none()
                {
                    Ok(())
                } else {
                    Err(invalid())
                };
            };
            let roi = region.roi.as_ref().ok_or_else(invalid)?;
            if roi.x != x || roi.y != y || roi.width != region.width || roi.height != region.height
            {
                return Err(invalid());
            }
            let expected = if x.checked_add(region.width).is_none()
                || y.checked_add(region.height).is_none()
            {
                Some(Reason::CoordinateOverflow)
            } else if !within(roi) {
                Some(Reason::OutOfFrame)
            } else {
                None
            };
            if region.unresolved != expected {
                return Err(invalid());
            }
        }
        _ => return Err(invalid()),
    }
    Ok(())
}

/// Ledger revision 15: the evidence of a region between two templates. It names no single anchor;
/// each of its two anchors (distinct, named) has a box in the frame and a comparison its own rule
/// makes, its insets are at least 0 and its least width at least 1. Either anchor that did not
/// pass is `anchor_not_matched` with no region; both passed and no region is `region_too_narrow`
/// or `coordinate_overflow`; a region has the evidence's size, lies across between the left
/// anchor's left edge and the right anchor's right edge, and is `out_of_frame` exactly when it
/// leaves the frame. The exact bounds are not recomputed: in device-frame pixels the boxes are
/// rounded outward, which keeps only these relations.
fn validate_between_region_evidence(
    region: &actingcommand_contract::OcrRegionEvidence,
    between: &actingcommand_contract::OcrBetweenEvidence,
) -> RuntimeClientResult<()> {
    use actingcommand_contract::OcrRegionUnresolvedReason as Reason;
    let invalid = || official_ocr_error(ClientCode::RuntimeOfficialOcrRegionInvalid);
    let within = |rect: &actingcommand_contract::OcrRegionRect| {
        rect.x >= 0
            && rect.y >= 0
            && rect.width > 0
            && rect.height > 0
            && i64::from(rect.x) + i64::from(rect.width) <= i64::from(region.frame_width)
            && i64::from(rect.y) + i64::from(rect.height) <= i64::from(region.frame_height)
    };
    let anchor_holds = |id: &str, anchor: &actingcommand_contract::OcrAnchorMatch| {
        !id.is_empty()
            && id.len() <= 4096
            && within(&anchor.rect)
            && anchor.raw_score.is_finite()
            && anchor.score.is_finite()
            && (0.0..=1.0).contains(&anchor.score)
            && anchor.threshold.is_finite()
            && (0.0..=1.0).contains(&anchor.threshold)
            && anchor_comparison_holds(anchor)
    };
    let (left, right) = (&between.left.anchor_match, &between.right.anchor_match);
    if region.anchor_target_id.is_some()
        || region.anchor_match.is_some()
        || region.offset.is_some()
        || between.left.anchor_target_id == between.right.anchor_target_id
        || between.left.inset < 0
        || between.right.inset < 0
        || between.min_width <= 0
        || !anchor_holds(&between.left.anchor_target_id, left)
        || !anchor_holds(&between.right.anchor_target_id, right)
    {
        return Err(invalid());
    }
    if !left.passed || !right.passed {
        return if region.unresolved == Some(Reason::AnchorNotMatched) && region.roi.is_none() {
            Ok(())
        } else {
            Err(invalid())
        };
    }
    let Some(roi) = region.roi.as_ref() else {
        return if matches!(
            region.unresolved,
            Some(Reason::RegionTooNarrow | Reason::CoordinateOverflow)
        ) {
            Ok(())
        } else {
            Err(invalid())
        };
    };
    let expected = if within(roi) {
        None
    } else {
        Some(Reason::OutOfFrame)
    };
    if roi.width != region.width
        || roi.height != region.height
        || i64::from(roi.x) < i64::from(left.rect.x)
        || i64::from(roi.x) + i64::from(roi.width)
            > i64::from(right.rect.x) + i64::from(right.rect.width)
        || region.unresolved != expected
    {
        return Err(invalid());
    }
    Ok(())
}

fn parse_official_ocr_observation(
    frame_index: u32,
    value: &Value,
) -> RuntimeClientResult<Vec<(u32, String, OcrProviderEvidence)>> {
    if frame_index >= MAX_OFFICIAL_OCR_FRAMES {
        return Err(official_ocr_limit_error());
    }
    let payload = serde_json::from_value::<OcrObservationPayload>(value.clone())
        .map_err(|_| official_ocr_error(ClientCode::RuntimeOfficialOcrObservationMalformed))?;
    if payload.regions.len() > 32
        || payload
            .regions
            .keys()
            .any(|id| id.is_empty() || id.len() > 4096)
    {
        return Err(official_ocr_limit_error());
    }
    let direct_shape = payload.target_id.is_some()
        || payload.text.is_some()
        || payload.confidence.is_some()
        || payload.blocks.is_some()
        || payload.execution.is_some();
    match (direct_shape, payload.targets) {
        (true, None) => {
            let target_id = payload.target_id.ok_or_else(|| {
                official_ocr_error(ClientCode::RuntimeOfficialOcrObservationMalformed)
            })?;
            let execution = payload.execution.ok_or_else(|| {
                official_ocr_error(ClientCode::RuntimeOfficialOcrProviderEvidenceMissing)
            })?;
            validate_official_ocr_target(&target_id, &execution)?;
            Ok(vec![(frame_index, target_id, execution)])
        }
        (false, Some(targets))
            if targets.len() <= 32 && (!targets.is_empty() || payload.page_id.is_some()) =>
        {
            let mut seen = BTreeSet::new();
            targets
                .into_iter()
                .map(|target| {
                    let _ = (&target.text, &target.confidence, &target.blocks);
                    validate_official_ocr_target(&target.target_id, &target.execution)?;
                    if !seen.insert(target.target_id.clone()) {
                        return Err(official_ocr_error(
                            ClientCode::RuntimeOfficialOcrTargetDuplicate,
                        ));
                    }
                    Ok((frame_index, target.target_id, target.execution))
                })
                .collect()
        }
        _ => Err(official_ocr_error(
            ClientCode::RuntimeOfficialOcrObservationMalformed,
        )),
    }
}

/// The recognition pack's four execution bindings (Workflow #407 GPU-1 design §2.4): CPU on CPU
/// and CUDA on CUDA, fallback forbidden and none observed; DirectML on DirectML (CPU not
/// registered, fallback neither disabled nor forbidden, observed either way); DirectML on the
/// CPU after a whole-model fallback (CPU registered, fallback neither disabled nor forbidden,
/// observed). Every other combination is invalid evidence.
fn validate_official_ocr_target(
    target_id: &str,
    evidence: &OcrProviderEvidence,
) -> RuntimeClientResult<()> {
    let provider_binding_valid = matches!(
        (
            evidence.requested_provider,
            evidence.resolved_provider,
            evidence.cpu_ep_registered,
            evidence.cpu_fallback_disabled,
            evidence.fallback_forbidden,
            evidence.fallback_observed,
        ),
        (
            RuntimeOfficialOcrProviderKind::Cpu,
            RuntimeOfficialOcrProviderKind::Cpu,
            true,
            false,
            true,
            None,
        ) | (
            RuntimeOfficialOcrProviderKind::Cuda,
            RuntimeOfficialOcrProviderKind::Cuda,
            false,
            true,
            true,
            None,
        ) | (
            RuntimeOfficialOcrProviderKind::Directml,
            RuntimeOfficialOcrProviderKind::Directml,
            false,
            false,
            false,
            Some(_),
        ) | (
            RuntimeOfficialOcrProviderKind::Directml,
            RuntimeOfficialOcrProviderKind::Cpu,
            true,
            false,
            false,
            Some(true),
        )
    );
    if target_id.trim().is_empty()
        || evidence.invocation_id.trim().is_empty()
        || evidence.session_id.trim().is_empty()
        || evidence.provider_implementation.trim().is_empty()
        || evidence.runtime_version.trim().is_empty()
        || evidence.model_ref.trim().is_empty()
        || !is_sha256_hex(&evidence.provider_binary_sha256)
        || !is_sha256_hex(&evidence.model_sha256)
        || !provider_binding_valid
        || !evidence.complete
    {
        return Err(official_ocr_error(
            ClientCode::RuntimeOfficialOcrProviderEvidenceInvalid,
        ));
    }
    Ok(())
}

fn parse_official_ocr_comparison(
    value: &Value,
    observations: &[RuntimeOfficialOcrObservation],
) -> RuntimeClientResult<(RuntimeOfficialOcrSummary, RuntimeOfficialOcrComparison)> {
    let report = serde_json::from_value::<RuntimeOfficialOcrComparison>(value.clone())
        .map_err(|_| official_ocr_error(ClientCode::RuntimeOfficialOcrComparisonMalformed))?;
    let schema_valid = match report.schema_version.as_str() {
        OCR_COMPARISON_SCHEMA_V1 => {
            report.mapping_evidence.is_none() && report.classification_contract.is_none()
        }
        OCR_COMPARISON_SCHEMA_V2 => {
            report.mapping_evidence.is_some() && report.classification_contract.is_some()
        }
        _ => false,
    };
    if !schema_valid
        || report.frames_collected == 0
        || report.frames_collected > MAX_OFFICIAL_OCR_FRAMES
        || usize::try_from(report.frames_collected).ok() != Some(observations.len())
        || report.observed.len() > MAX_OFFICIAL_OCR_ITEMS
        || report.truth.len() > MAX_OFFICIAL_OCR_ITEMS
        || report.missed.len() > MAX_OFFICIAL_OCR_ITEMS
        || report.unexpected.len() > MAX_OFFICIAL_OCR_ITEMS
        || report.duplicates.len() > MAX_OFFICIAL_OCR_ITEMS
        || report.outcome_key.trim().is_empty()
        || report.truth_set_path.trim().is_empty()
    {
        return Err(official_ocr_error(
            ClientCode::RuntimeOfficialOcrComparisonInvalid,
        ));
    }
    let _ = (
        &report.target_id,
        &report.target_ids,
        report.items_collected,
        report.discarded_empty_items,
        report.total_observed_utf8_bytes,
        report.exact_match,
        report.normalization,
        report.comparison,
    );

    let mut canonical_names = Vec::with_capacity(report.observed.len());
    let mut canonical_occurrences = BTreeMap::new();
    for observed in &report.observed {
        if observed.value.trim().is_empty()
            || observed.occurrences == 0
            || usize::try_from(observed.occurrences).ok() != Some(observed.confidences.len())
            || canonical_names
                .last()
                .is_some_and(|prior| prior >= &observed.value)
        {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrComparisonInvalid,
            ));
        }
        canonical_names.push(observed.value.clone());
        canonical_occurrences.insert(observed.value.clone(), observed.occurrences);
    }
    let expected_duplicates = canonical_occurrences
        .iter()
        .filter(|(_, occurrences)| **occurrences > 1)
        .map(|(name, occurrences)| (name.clone(), *occurrences))
        .collect::<Vec<_>>();
    let duplicates = report
        .duplicates
        .iter()
        .map(|duplicate| (duplicate.value.clone(), duplicate.occurrences))
        .collect::<Vec<_>>();
    if duplicates != expected_duplicates {
        return Err(official_ocr_error(
            ClientCode::RuntimeOfficialOcrComparisonInvalid,
        ));
    }

    let mappings = report.mapping_evidence.as_deref().unwrap_or_default();
    if mappings.len() > MAX_OFFICIAL_OCR_MAPPING_FACTS {
        return Err(official_ocr_limit_error());
    }
    let mut unmatched_raw_readings = Vec::new();
    for mapping in mappings {
        if mapping.frame_index >= report.frames_collected
            || mapping.retry_index > 1
            || mapping.target_id.trim().is_empty()
            || mapping
                .canonical
                .as_ref()
                .is_some_and(|value| value.is_empty())
        {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrMappingEvidenceInvalid,
            ));
        }
        let _ = (
            mapping.confidence,
            mapping.candidate_count,
            &mapping.candidates,
        );
        if mapping.disposition == RuntimeOfficialOcrMappingDisposition::UnmatchedAfterRetry
            && mapping.canonical.is_none()
        {
            unmatched_raw_readings.push(RuntimeOfficialOcrUnmatchedReading {
                frame_index: mapping.frame_index,
                retry_index: mapping.retry_index,
                target_id: mapping.target_id.clone(),
                raw_text: mapping.raw_text.clone(),
                normalized_text: mapping.normalized_text.clone(),
                disposition: mapping.disposition,
            });
        }
    }

    let mut screen_coverage = Vec::with_capacity(observations.len());
    for observation in observations {
        screen_coverage.push(RuntimeOfficialOcrScreenCoverage {
            frame_index: observation.frame_index,
            target_ids: observation.target_ids.clone(),
        });
    }
    Ok((
        RuntimeOfficialOcrSummary {
            unique_canonical_count: canonical_names.len(),
            canonical_names,
            screen_coverage,
            duplicates: duplicates
                .into_iter()
                .map(|(name, occurrences)| RuntimeOfficialOcrDuplicate { name, occurrences })
                .collect(),
            unmatched_raw_readings,
        },
        report,
    ))
}

/// Groups the run's provider evidence by binding. Workflow #360: a run may use several models,
/// but each target keeps one binding (one model and session) for the whole run.
fn project_official_ocr_providers(
    mut records: Vec<(u32, String, OcrProviderEvidence)>,
) -> RuntimeClientResult<Vec<RuntimeOfficialOcrProviderExecution>> {
    if records.is_empty() || records.len() > MAX_OFFICIAL_OCR_ITEMS {
        return Err(official_ocr_error(
            ClientCode::RuntimeOfficialOcrProviderEvidenceMissing,
        ));
    }
    records.sort_by(|left, right| {
        (left.0, left.1.as_str(), left.2.invocation_id.as_str()).cmp(&(
            right.0,
            right.1.as_str(),
            right.2.invocation_id.as_str(),
        ))
    });
    let mut invocation_ids = BTreeSet::new();
    let mut target_groups = BTreeMap::new();
    let mut groups: Vec<(OcrProviderEvidence, Vec<RuntimeOfficialOcrProviderEvidence>)> =
        Vec::new();
    for (frame_index, target_id, record) in records {
        if !invocation_ids.insert(record.invocation_id.clone()) {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrProviderEvidenceMismatch,
            ));
        }
        let group = match groups
            .iter()
            .position(|(binding, _)| same_official_ocr_provider_binding(binding, &record))
        {
            Some(group) => {
                // Workflow #407 GPU-1 C fix 1: `fallback_observed` is per call, so the binding
                // reads it as observed when any of its calls observed it.
                if record.fallback_observed == Some(true) {
                    groups[group].0.fallback_observed = Some(true);
                }
                group
            }
            None => {
                groups.push((record.clone(), Vec::new()));
                groups.len() - 1
            }
        };
        if *target_groups.entry(target_id.clone()).or_insert(group) != group {
            return Err(official_ocr_error(
                ClientCode::RuntimeOfficialOcrProviderEvidenceMismatch,
            ));
        }
        groups[group].1.push(RuntimeOfficialOcrProviderEvidence {
            frame_index,
            target_id,
            invocation_id: record.invocation_id,
        });
    }
    Ok(groups
        .into_iter()
        .map(|(binding, evidence)| RuntimeOfficialOcrProviderExecution {
            requested_provider: binding.requested_provider,
            actual_provider: binding.resolved_provider,
            requested_cuda_ordinal: binding.requested_cuda_ordinal,
            requested_cuda_identity: binding.requested_cuda_identity,
            actual_cuda_ordinal: binding.resolved_cuda_ordinal,
            actual_cuda_identity: binding.resolved_cuda_identity,
            provider_implementation: binding.provider_implementation,
            provider_binary_sha256: binding.provider_binary_sha256,
            runtime_version: binding.runtime_version,
            model_ref: binding.model_ref,
            model_sha256: binding.model_sha256,
            cpu_ep_registered: binding.cpu_ep_registered,
            cpu_fallback_disabled: binding.cpu_fallback_disabled,
            fallback_forbidden: binding.fallback_forbidden,
            fallback_observed: binding.fallback_observed,
            strict_no_fallback: binding.fallback_forbidden && binding.fallback_observed.is_none(),
            complete: binding.complete,
            session_id: binding.session_id,
            session_generation: binding.session_generation,
            evidence,
        })
        .collect())
}

/// Workflow #360: a target keeps one provider binding for the run. Workflow #407 GPU-1 C fix 1
/// (PR #1535): the binding is what stays the same for the target (the provider and its device,
/// the session, the runtime, the model and the execution flags). `fallback_observed` is per call
/// (under DirectML it says whether a role that ran in that read had a node on the CPU, and a
/// detection read that keeps no box runs only the detector), so it is not compared here.
fn same_official_ocr_provider_binding(
    left: &OcrProviderEvidence,
    right: &OcrProviderEvidence,
) -> bool {
    left.session_id == right.session_id
        && left.session_generation == right.session_generation
        && left.requested_provider == right.requested_provider
        && left.resolved_provider == right.resolved_provider
        && left.requested_cuda_ordinal == right.requested_cuda_ordinal
        && left.requested_cuda_identity == right.requested_cuda_identity
        && left.resolved_cuda_ordinal == right.resolved_cuda_ordinal
        && left.resolved_cuda_identity == right.resolved_cuda_identity
        && left.provider_implementation == right.provider_implementation
        && left.provider_binary_sha256 == right.provider_binary_sha256
        && left.runtime_version == right.runtime_version
        && left.model_ref == right.model_ref
        && left.model_sha256 == right.model_sha256
        && left.cpu_ep_registered == right.cpu_ep_registered
        && left.cpu_fallback_disabled == right.cpu_fallback_disabled
        && left.fallback_forbidden == right.fallback_forbidden
        && left.complete == right.complete
}

pub(crate) fn canonical_sha256(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

fn check_official_ocr_duration(started: Instant) -> RuntimeClientResult<()> {
    if started.elapsed() > MAX_OFFICIAL_OCR_PROJECTION_DURATION {
        Err(official_ocr_limit_error())
    } else {
        Ok(())
    }
}

fn official_ocr_error(code: impl Into<Code>) -> RuntimeClientError {
    RuntimeClientError::fatal(code, ClientLocation::ProjectRuntimeOfficialOcr.location())
}

fn official_ocr_limit_error() -> RuntimeClientError {
    official_ocr_error(ClientCode::RuntimeOfficialOcrProjectionLimitExceeded)
}

fn encode_policy_document<T>(
    kind: RuntimePlanningDocumentKind,
    value: &T,
    operation: Location,
) -> RuntimeClientResult<RuntimePlanningDocument>
where
    T: Serialize,
{
    RuntimePlanningDocument::encode(kind, value).map_err(|_| {
        RuntimeClientError::fatal(ClientCode::RuntimePlanningDocumentEncodeFailed, operation)
    })
}

impl RuntimeProjectClient {
    pub fn connect(config: RuntimeClientConfig) -> RuntimeClientResult<Self> {
        RuntimeClient::connect(config).map(|client| Self { client })
    }

    pub fn runtime_info(&self) -> &RuntimeInfo {
        self.client.runtime_info()
    }

    pub fn status(&self) -> RuntimeClientResult<RuntimeControlPlaneStatus> {
        self.client.status()
    }

    pub fn discover_instances(&self) -> RuntimeClientResult<RuntimeInstanceDiscovery> {
        self.client.discover_instances()
    }

    pub fn snapshot(&self) -> RuntimeClientResult<ProjectLedgerSnapshot> {
        self.client
            .project_snapshot(ProjectInterfaceRequest::current())
    }

    pub fn snapshot_page(
        &self,
        limit: u16,
        cursor: Option<ProjectDecisionPageCursor>,
    ) -> RuntimeClientResult<ProjectLedgerSnapshot> {
        let page = ProjectDecisionPageRequest::new(limit, cursor).map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeProjectPageInvalid,
                ClientLocation::RuntimeProjectInterface.location(),
            )
        })?;
        let request = ProjectInterfaceRequest::current()
            .with_decision_page(page)
            .map_err(|_| {
                RuntimeClientError::fatal(
                    ClientCode::RuntimeProjectPageInvalid,
                    ClientLocation::RuntimeProjectInterface.location(),
                )
            })?;
        self.client.project_snapshot(request)
    }

    pub fn snapshot_with_versions(
        &self,
        accepted_versions: Vec<String>,
    ) -> RuntimeClientResult<ProjectLedgerSnapshot> {
        let request = ProjectInterfaceRequest::new(accepted_versions).map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeProjectVersionsInvalid,
                ClientLocation::RuntimeProjectInterface.location(),
            )
        })?;
        self.client.project_snapshot(request)
    }
}

impl RuntimeAuthoringSession {
    pub const fn correlation_id(&self) -> CorrelationId {
        *self.correlation.transport()
    }

    pub fn append(&self, event: ResourceAuthoringEvent) -> RuntimeClientResult<TerminalEvent> {
        event.validate().map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeAuthoringEventInvalid,
                ClientLocation::RecordResourceAuthoringEvent.location(),
            )
        })?;
        let expected_phase = event.phase();
        let receipt = self.client.execute_receipt_with_correlation(
            ClientLocation::RecordResourceAuthoringEvent.location(),
            RuntimeOperation::RecordAuthoringEvent { event },
            self.correlation,
            None,
        )?;
        if !matches!(
            receipt.result(),
            Some(RuntimeResult::AuthoringEventRecorded { phase }) if *phase == expected_phase
        ) {
            return Err(self
                .client
                .unexpected_result(ClientLocation::RecordResourceAuthoringEvent.location()));
        }
        receipt.terminal().ok_or_else(|| {
            self.client
                .unexpected_result(ClientLocation::RecordResourceAuthoringEvent.location())
        })
    }

    pub fn query_events(
        &self,
        profile: ProjectionProfile,
    ) -> RuntimeClientResult<Vec<ProjectedEvent>> {
        self.client.query_events(
            EventQuery {
                correlation_id: Some(self.correlation_id()),
                ..EventQuery::default()
            },
            profile,
        )
    }
}

impl RuntimeDebugSession {
    pub fn release_lab_pin(
        &self,
        target: actingcommand_contract::LabPinReleaseTarget,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        target.validate().map_err(|_| {
            RuntimeClientError::fatal(
                SharedCode::InvalidLabPinReleaseTarget,
                ContractLocation::ReleaseLabPin.location(),
            )
        })?;
        let receipt = self.client.execute_receipt_with_correlation(
            ContractLocation::ReleaseLabPin.location(),
            RuntimeOperation::ReleaseLabPin { target },
            self.correlation,
            None,
        )?;
        let Some(RuntimeResult::LabPinReleased { release }) = receipt.result() else {
            return Err(self
                .client
                .unexpected_result(ContractLocation::ReleaseLabPin.location()));
        };
        if release.identity.artifact.artifact_id != target.artifact_id || release.pin != target.pin
        {
            return Err(self
                .client
                .unexpected_result(ContractLocation::ReleaseLabPin.location()));
        }
        Ok(receipt)
    }

    pub const fn correlation_id(&self) -> CorrelationId {
        *self.correlation.transport()
    }

    pub fn debug_package(
        &self,
        request: PackageDebugRequest,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        request.validate().map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeDebugPackageInvalid,
                ContractLocation::DebugPackage.location(),
            )
        })?;
        let timeout = self
            .client
            .connection(ContractLocation::DebugPackage.location())?
            .backend_open_timeout;
        let receipt = self.client.execute_receipt_with_correlation(
            ContractLocation::DebugPackage.location(),
            RuntimeOperation::DebugPackage { request },
            self.correlation,
            Some(timeout),
        )?;
        if !matches!(
            receipt.result(),
            Some(RuntimeResult::PackageDebugCompleted { .. })
        ) {
            return Err(self
                .client
                .unexpected_result(ContractLocation::DebugPackage.location()));
        }
        Ok(receipt)
    }

    pub fn export_evidence(
        &self,
        request: RuntimeEvidenceExportRequest,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        request.validate().map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeEvidenceExportInvalid,
                ContractLocation::ExportEvidence.location(),
            )
        })?;
        let timeout = self
            .client
            .connection(ContractLocation::ExportEvidence.location())?
            .backend_open_timeout;
        let receipt = self.client.execute_receipt_with_correlation(
            ContractLocation::ExportEvidence.location(),
            RuntimeOperation::ExportEvidence { request },
            self.correlation,
            Some(timeout),
        )?;
        if !matches!(
            receipt.result(),
            Some(RuntimeResult::EvidenceExportCompleted { .. })
        ) {
            return Err(self
                .client
                .unexpected_result(ContractLocation::ExportEvidence.location()));
        }
        Ok(receipt)
    }

    pub fn observe_readonly(&self, instance_alias: &str) -> RuntimeClientResult<RuntimeReceipt> {
        let receipt = self.client.execute_receipt_with_correlation(
            ClientLocation::DebugObserveReadonly.location(),
            RuntimeOperation::ObserveReadonly {
                instance_alias: instance_alias.to_string(),
            },
            self.correlation,
            None,
        )?;
        if !matches!(
            receipt.result(),
            Some(RuntimeResult::ReadonlyObservationCompleted { .. })
        ) {
            return Err(self
                .client
                .unexpected_result(ClientLocation::DebugObserveReadonly.location()));
        }
        Ok(receipt)
    }

    pub fn capture_sequence(
        &self,
        instance_alias: &str,
        spec: CaptureSequenceSpec,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        spec.validate().map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeCaptureSequenceInvalid,
                ClientLocation::DebugCaptureSequence.location(),
            )
        })?;
        let response_timeout = {
            let connection = self
                .client
                .connection(ClientLocation::DebugCaptureSequence.location())?;
            capture_sequence_response_timeout(connection.backend_open_timeout, spec)?
        };
        let receipt = self.client.execute_receipt_with_correlation(
            ClientLocation::DebugCaptureSequence.location(),
            RuntimeOperation::CaptureSequence {
                instance_alias: instance_alias.to_string(),
                spec,
            },
            self.correlation,
            Some(response_timeout),
        )?;
        if !matches!(
            receipt.result(),
            Some(RuntimeResult::CaptureSequenceCompleted { .. })
        ) {
            return Err(self
                .client
                .unexpected_result(ClientLocation::DebugCaptureSequence.location()));
        }
        Ok(receipt)
    }

    pub fn acquire_lease(&self, instance_alias: &str) -> RuntimeClientResult<LeaseToken> {
        let connection = self
            .client
            .connection(ClientLocation::DebugAcquireLease.location())?;
        let holder = connection.ids.mint_holder_id().map_err(|_| {
            RuntimeClientError::fatal(
                SharedCode::RuntimeIdentifierIssueFailed,
                ClientLocation::DebugAcquireLease.location(),
            )
        })?;
        drop(connection);
        let receipt = self.client.execute_receipt_with_correlation(
            ClientLocation::DebugAcquireLease.location(),
            RuntimeOperation::acquire_lease(instance_alias, holder),
            self.correlation,
            None,
        )?;
        match receipt.result() {
            Some(RuntimeResult::LeaseGranted { token }) => Ok(token.clone()),
            _ => Err(self
                .client
                .unexpected_result(ClientLocation::DebugAcquireLease.location())),
        }
    }

    pub fn renew_lease(&self, token: &LeaseToken) -> RuntimeClientResult<LeaseToken> {
        let receipt = self.client.execute_receipt_with_correlation(
            ClientLocation::DebugRenewLease.location(),
            RuntimeOperation::RenewLease {
                token: token.clone(),
            },
            self.correlation,
            None,
        )?;
        match receipt.result() {
            Some(RuntimeResult::LeaseRenewed { token }) => Ok(token.clone()),
            _ => Err(self
                .client
                .unexpected_result(ClientLocation::DebugRenewLease.location())),
        }
    }

    pub fn input(
        &self,
        token: &LeaseToken,
        action: InputAction,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        self.input_with_frame(token, action, None)
    }

    pub fn input_with_frame(
        &self,
        token: &LeaseToken,
        action: InputAction,
        frame: Option<InputFrameReference>,
    ) -> RuntimeClientResult<RuntimeReceipt> {
        let receipt = self.client.execute_receipt_with_correlation(
            ClientLocation::DebugRuntimeInput.location(),
            RuntimeOperation::Input {
                frame,
                token: token.clone(),
                action,
            },
            self.correlation,
            None,
        )?;
        match receipt.result() {
            Some(RuntimeResult::InputCommitted { .. }) => Ok(receipt),
            _ => Err(self
                .client
                .unexpected_result(ClientLocation::DebugRuntimeInput.location())),
        }
    }

    pub fn release_lease(&self, token: &LeaseToken) -> RuntimeClientResult<()> {
        let receipt = self.client.execute_receipt_with_correlation(
            ClientLocation::DebugReleaseLease.location(),
            RuntimeOperation::ReleaseLease {
                token: token.clone(),
            },
            self.correlation,
            None,
        )?;
        match receipt.result() {
            Some(RuntimeResult::LeaseReleased {
                instance_id,
                lease_id,
            }) if *instance_id == token.instance_id() && *lease_id == token.lease_id() => Ok(()),
            _ => Err(self
                .client
                .unexpected_result(ClientLocation::DebugReleaseLease.location())),
        }
    }

    pub fn record_event(&self, event: RuntimeDebugEvent) -> RuntimeClientResult<TerminalEvent> {
        event.validate().map_err(|_| {
            RuntimeClientError::fatal(
                SharedCode::RuntimeDebugEventInvalid,
                ContractLocation::RecordRuntimeDebugEvent.location(),
            )
        })?;
        let expected_phase = event.phase();
        let receipt = self.client.execute_receipt_with_correlation(
            ContractLocation::RecordRuntimeDebugEvent.location(),
            RuntimeOperation::RecordDebugEvent { event },
            self.correlation,
            None,
        )?;
        if !matches!(
            receipt.result(),
            Some(RuntimeResult::DebugEventRecorded { phase }) if *phase == expected_phase
        ) {
            return Err(self
                .client
                .unexpected_result(ContractLocation::RecordRuntimeDebugEvent.location()));
        }
        receipt.terminal().ok_or_else(|| {
            self.client
                .unexpected_result(ContractLocation::RecordRuntimeDebugEvent.location())
        })
    }

    pub fn query_events(
        &self,
        profile: ProjectionProfile,
    ) -> RuntimeClientResult<Vec<ProjectedEvent>> {
        self.client.query_events(
            EventQuery {
                correlation_id: Some(self.correlation_id()),
                ..EventQuery::default()
            },
            profile,
        )
    }

    /// #411 Lab L5c: one page of the shared ledger view as [`RuntimeClient::query_event_page`]
    /// reads it, not bound to this session's correlation: the Lab's `--capture` client forms
    /// look for an input any client or task gave the instance between their captures.
    pub fn query_event_page(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
        page: RuntimeEventQueryPageRequest,
    ) -> RuntimeClientResult<RuntimeEventQueryPage> {
        self.client.query_event_page(query, profile, page)
    }
}

impl fmt::Debug for RuntimeAuthoringSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeAuthoringSession")
            .field("correlation", &"<opaque-correlation>")
            .finish()
    }
}

impl fmt::Debug for RuntimeDebugSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeDebugSession")
            .field("correlation", &"<opaque-correlation>")
            .finish()
    }
}

impl fmt::Debug for RuntimeClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeClient")
            .field("runtime_info", &"<validated-loopback-runtime>")
            .finish()
    }
}

impl RuntimeConnection {
    fn issue_correlation(
        &self,
        operation: Location,
        selected: Option<IssuedCorrelationId>,
    ) -> RuntimeClientResult<IssuedCorrelationId> {
        if let Some(error) = &self.terminal_error {
            return Err(error.clone());
        }
        match selected {
            Some(correlation) => Ok(correlation),
            None => self.ids.mint_correlation_id().map_err(|_| {
                RuntimeClientError::fatal(SharedCode::RuntimeIdentifierIssueFailed, operation)
            }),
        }
    }

    fn latch(&mut self, error: RuntimeClientError) -> RuntimeClientError {
        if self.terminal_error.is_none() {
            self.terminal_error = Some(error);
        }
        self.terminal_error
            .clone()
            .expect("terminal error was set above")
    }

    fn request(
        &self,
        operation_name: Location,
        operation: RuntimeOperation,
        selected: Option<IssuedCorrelationId>,
    ) -> RuntimeClientResult<RuntimeRequest> {
        let correlation = self.issue_correlation(operation_name, selected)?;
        self.request_with_correlation(operation_name, operation, correlation)
    }

    fn request_with_correlation(
        &self,
        operation_name: Location,
        operation: RuntimeOperation,
        correlation: IssuedCorrelationId,
    ) -> RuntimeClientResult<RuntimeRequest> {
        let request = RuntimeRequest::new(
            self.ids.mint_request_id().map_err(|_| {
                RuntimeClientError::fatal(SharedCode::RuntimeIdentifierIssueFailed, operation_name)
            })?,
            correlation,
            None,
            self.actor,
            self.source,
            unix_ms_now()?,
            operation,
        )
        .map_err(|_| {
            RuntimeClientError::fatal(ClientCode::RuntimeRequestInvalid, operation_name)
        })?;
        let request = match self.detail {
            Some(detail) => request.with_detail(detail),
            None => request,
        };
        #[cfg(feature = "test-observation")]
        record_active(
            ObservationStage::ClientRequestCreated,
            ObservationOperation::Other,
            ObservationThreadRole::Client,
            ObservationOutcome::Success,
            Some(&request),
            None,
            None,
        );
        Ok(request)
    }
}

fn project_run_summary(run_id: RunId, events: &[ProjectedEvent]) -> RuntimeClientResult<Value> {
    if events.is_empty() {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryNotFound,
            ClientLocation::SummarizeRun.location(),
        ));
    }
    let intent_event = exactly_one_run_event(events, EventType::PolicyDispatchIntent)?;
    let admitted_event = exactly_one_run_event(events, EventType::PolicyDispatchAdmitted)?;
    let lease_event = exactly_one_run_event(events, EventType::LeaseGranted)?;
    let release_event = exactly_one_run_event(events, EventType::LeaseReleased)?;
    let execution_event = exactly_one_run_event(events, EventType::PolicyExecutionRecorded)?;
    let completed_event = exactly_one_run_event(events, EventType::PolicyDispatchCompleted)?;
    let execution = match full_payload(execution_event)? {
        EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) => payload,
        _ => {
            return Err(RuntimeClientError::fatal(
                ClientCode::RunSummaryPayloadMismatch,
                ClientLocation::SummarizeRun.location(),
            ));
        }
    };
    let task_id = intent_event.links.task_id().copied().ok_or_else(|| {
        RuntimeClientError::fatal(
            ClientCode::RunSummaryIdentityMissing,
            ClientLocation::SummarizeRun.location(),
        )
    })?;
    let correlation_id = intent_event
        .links
        .correlation_id()
        .copied()
        .ok_or_else(|| {
            RuntimeClientError::fatal(
                ClientCode::RunSummaryIdentityMissing,
                ClientLocation::SummarizeRun.location(),
            )
        })?;
    if events.iter().any(|event| {
        event.links.run_id() != Some(&run_id)
            || event.links.task_id() != Some(&task_id)
            || event.links.correlation_id() != Some(&correlation_id)
    }) {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryIdentityMismatch,
            ClientLocation::SummarizeRun.location(),
        ));
    }
    let lease_id = lease_event.links.lease_id().copied().ok_or_else(|| {
        RuntimeClientError::fatal(
            ClientCode::RunSummaryIdentityMissing,
            ClientLocation::SummarizeRun.location(),
        )
    })?;
    for event in [release_event, execution_event, completed_event] {
        if event.links.lease_id() != Some(&lease_id) {
            return Err(RuntimeClientError::fatal(
                ClientCode::RunSummaryLeaseMismatch,
                ClientLocation::SummarizeRun.location(),
            ));
        }
    }
    let intent = policy_dispatch_payload(intent_event, EventType::PolicyDispatchIntent)?;
    let admitted = policy_dispatch_payload(admitted_event, EventType::PolicyDispatchAdmitted)?;
    let completed = policy_dispatch_payload(completed_event, EventType::PolicyDispatchCompleted)?;
    if intent.decision_id() != admitted.decision_id()
        || intent.decision_id() != completed.decision_id()
        || intent.decision_id() != execution.decision_id()
        || intent.admission().is_some()
        || admitted.admission().is_none()
        || completed.admission() != admitted.admission()
    {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryPolicyMismatch,
            ClientLocation::SummarizeRun.location(),
        ));
    }
    if is_policy_settlement_interrupted(execution.policy_result()) {
        if release_event.sequence <= lease_event.sequence
            || events.iter().any(|event| {
                matches!(
                    event.event_type,
                    EventType::LabRequest
                        | EventType::TaskRequested
                        | EventType::TaskCompleted
                        | EventType::TaskFailed
                        | EventType::TaskCancelled
                        | EventType::TaskEffectIntent
                        | EventType::TaskEffectCompleted
                        | EventType::InputIntent
                        | EventType::InputCommitted
                        | EventType::InputFailed
                )
            })
        {
            return Err(RuntimeClientError::fatal(
                ClientCode::RunSummarySettlementInterruptedInvalid,
                ClientLocation::SummarizeRun.location(),
            ));
        }
        return Ok(json!({
            "schema_version": "actingcommand.run-summary.v1",
            "status": SharedCode::PolicySettlementInterrupted.as_str(),
            "run_id": run_id,
            "task_id": task_id,
            "correlation_id": correlation_id,
            "decision_id": intent.decision_id(),
            "operation_id": intent.operation_id(),
            "instance_id": intent.instance_id(),
            "procedure_binding_digest": intent.procedure_binding_digest(),
            "reason_chain": {
                "id": intent.reason_chain_id(),
                "reasons": intent.reasons()
            },
            "catalog": {
                "hash": intent.catalog_hash(),
                "version": intent.catalog_version()
            },
            "admission": admitted.admission(),
            "lease": {
                "lease_id": lease_id,
                "grant_sequence": lease_event.sequence,
                "release_sequence": release_event.sequence
            },
            "outcome": {
                "kind": SharedCode::PolicySettlementInterrupted.as_str(),
                "policy": execution.policy_result(),
                "result": "original_cause_unavailable",
                "original_cause": "unavailable"
            },
            "execution_provenance": {
                "kind": "settlement_recovery",
                "device_access": false,
                "account_access": false,
                "production_input": false,
                "actual_effect_count": 0,
                "simulated_effect_count": 0
            },
            "effect": "not_performed",
            "actual_effect_count": 0,
            "simulated_effect_count": 0,
            "event_count": events.len(),
            "completed_sequence": completed_event.sequence
        }));
    }
    let (task_event_type, status, result) = run_summary_terminal(execution.policy_result());
    let task_event = exactly_one_run_event(events, task_event_type)?;
    if task_event.links.lease_id() != Some(&lease_id) {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryLeaseMismatch,
            ClientLocation::SummarizeRun.location(),
        ));
    }
    let lab_request_event = exactly_one_run_event(events, EventType::LabRequest)?;
    let lab_request_id = lab_request_event
        .links
        .request_id()
        .copied()
        .ok_or_else(|| {
            RuntimeClientError::fatal(
                ClientCode::RunSummaryIdentityMissing,
                ClientLocation::SummarizeRun.location(),
            )
        })?;
    let receipt_request_id = task_event.links.request_id().copied().ok_or_else(|| {
        RuntimeClientError::fatal(
            ClientCode::RunSummaryIdentityMissing,
            ClientLocation::SummarizeRun.location(),
        )
    })?;
    if lab_request_id != receipt_request_id {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryReceiptRequestMismatch,
            ClientLocation::SummarizeRun.location(),
        ));
    }
    validate_task_terminal(task_event, execution.policy_result())?;
    let task_timing = full_payload(task_event)?.task_timing();
    let package_label = validate_admitted_package(events, &lab_request_id)?;
    let simulated_effect_count = validate_fixture_simulation(events)?;
    let result = result.unwrap_or(if simulated_effect_count == 0 {
        "no_op"
    } else {
        "would_effect"
    });
    let mut summary = json!({
        "schema_version": "actingcommand.run-summary.v1",
        "status": status,
        "run_id": run_id,
        "task_id": task_id,
        "correlation_id": correlation_id,
        "decision_id": intent.decision_id(),
        "operation_id": intent.operation_id(),
        "instance_id": intent.instance_id(),
        "package_label": package_label,
        "procedure_binding_digest": intent.procedure_binding_digest(),
        "reason_chain": {
            "id": intent.reason_chain_id(),
            "reasons": intent.reasons()
        },
        "catalog": {
            "hash": intent.catalog_hash(),
            "version": intent.catalog_version()
        },
        "admission": admitted.admission(),
        "lease": {
            "lease_id": lease_id,
            "grant_sequence": lease_event.sequence,
            "release_sequence": release_event.sequence
        },
        "request": {
            "lab_request_id": lab_request_id,
            "receipt_request_id": receipt_request_id,
            "terminal_event_id": task_event.event_id,
            "terminal_sequence": task_event.sequence
        },
        "outcome": {
            "kind": "fixture_simulation",
            "policy": execution.policy_result(),
            "result": result
        },
        "execution_provenance": {
            "kind": "fixture_simulation",
            "device_access": false,
            "account_access": false,
            "production_input": false,
            "actual_effect_count": 0,
            "simulated_effect_count": simulated_effect_count
        },
        "effect": result,
        "actual_effect_count": 0,
        "simulated_effect_count": simulated_effect_count,
        "event_count": events.len(),
        "completed_sequence": completed_event.sequence
    });
    if let Some(timing) = task_timing {
        summary["task_timing"] = serde_json::to_value(timing).map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::RunSummaryEncodeFailed,
                ClientLocation::SummarizeRun.location(),
            )
        })?;
    }
    Ok(summary)
}

/// The terminal a fixture run's summary reads beside its execution record, with the summary's
/// `status` and `result`. Workflow #429 R-6b (register §1.314 R6B-8, question 6): a stopped
/// run's terminal is the `task.failed` every scheduled cancel writes, so its summary reads that
/// terminal as a failed run's does; its `outcome.policy` shows the `stopped` record.
fn run_summary_terminal(
    execution: &PolicyExecutionOutcome,
) -> (EventType, &'static str, Option<&'static str>) {
    match execution {
        PolicyExecutionOutcome::Succeeded { .. } => {
            (EventType::TaskCompleted, "simulated_completed", None)
        }
        PolicyExecutionOutcome::Failed { .. } | PolicyExecutionOutcome::Stopped { .. } => {
            (EventType::TaskFailed, "simulated_failed", Some("failed"))
        }
    }
}

fn validate_task_terminal(
    task_event: &ProjectedEvent,
    execution: &PolicyExecutionOutcome,
) -> RuntimeClientResult<()> {
    let EventPayload::Task(TaskPayload::Semantic(payload)) = full_payload(task_event)? else {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryPayloadMismatch,
            ClientLocation::SummarizeRun.location(),
        ));
    };
    let TaskSemanticFact::TerminalCommitted {
        task_result,
        outcome,
        ..
    } = payload.fact()
    else {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryPayloadMismatch,
            ClientLocation::SummarizeRun.location(),
        ));
    };
    let matches = match execution {
        PolicyExecutionOutcome::Succeeded { .. } => {
            *task_result == actingcommand_contract::TaskOutcome::Success && outcome.is_none()
        }
        PolicyExecutionOutcome::Failed { failure } => {
            // The policy's failure code is the terminal outcome's, as the Runtime derives it
            // (`scheduled_failure_code_str`: an unregistered relayed spelling's `raw_code`).
            *task_result == actingcommand_contract::TaskOutcome::Failure
                && outcome
                    .as_ref()
                    .map(actingcommand_contract::scheduled_failure_code_str)
                    .is_some_and(|code| {
                        code == actingcommand_contract::scheduled_failure_code_str(&failure.outcome)
                    })
        }
        // Workflow #429 R-6b: a stopped run's record names its `task.failed` terminal's code.
        PolicyExecutionOutcome::Stopped {
            outcome: stopped, ..
        } => {
            *task_result == actingcommand_contract::TaskOutcome::Failure
                && outcome
                    .as_ref()
                    .map(actingcommand_contract::scheduled_failure_code_str)
                    .is_some_and(|code| {
                        code == actingcommand_contract::scheduled_failure_code_str(stopped)
                    })
        }
    };
    if !matches {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryPolicyMismatch,
            ClientLocation::SummarizeRun.location(),
        ));
    }
    Ok(())
}

fn is_policy_settlement_interrupted(execution: &PolicyExecutionOutcome) -> bool {
    matches!(
        execution,
        PolicyExecutionOutcome::Failed { failure }
            if failure.outcome.is(SharedCode::PolicySettlementInterrupted)
                && failure.failure_identity.is_none()
                && failure.original_class == PolicyFailureClass::Severe
                && failure.effective_class == PolicyFailureClass::Severe
                && failure.disposition == PolicyFailureDisposition::PausedTask
                && failure.retry_attempt == 0
                && failure.retry_at_unix_ms.is_none()
                && !failure.reported_success
                && failure.runtime_ms == 0
    )
}

/// The `package_id` of the one package the run's request admitted (Workflow #336 PKG-S2,
/// option 丙: the summary names the package by it; no package digest is compared).
fn validate_admitted_package(
    events: &[ProjectedEvent],
    request_id: &RequestId,
) -> RuntimeClientResult<String> {
    let mut admitted_package_labels = Vec::new();
    for event in events
        .iter()
        .filter(|event| event.event_type == EventType::TaskRequested)
    {
        let EventPayload::Task(TaskPayload::Semantic(payload)) = full_payload(event)? else {
            continue;
        };
        let TaskSemanticFact::PackageAdmitted { package_label, .. } = payload.fact() else {
            continue;
        };
        if event.links.request_id() != Some(request_id) {
            return Err(RuntimeClientError::fatal(
                ClientCode::RunSummaryPackageRequestMismatch,
                ClientLocation::SummarizeRun.location(),
            ));
        }
        admitted_package_labels.push(package_label);
    }
    let [admitted_package_label] = admitted_package_labels.as_slice() else {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryPackageFactCountInvalid,
            ClientLocation::SummarizeRun.location(),
        ));
    };
    Ok(String::clone(admitted_package_label))
}

fn validate_fixture_simulation(events: &[ProjectedEvent]) -> RuntimeClientResult<usize> {
    if events
        .iter()
        .any(|event| event.origin.source() == EventSource::Device)
    {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryDeviceEventForbidden,
            ClientLocation::SummarizeRun.location(),
        ));
    }
    let simulation_origin = |event: &ProjectedEvent| {
        event.origin.source() == EventSource::Lab
            && event.origin.module() == OriginModule::Actinglab
    };
    let capture_events = events
        .iter()
        .filter(|event| {
            matches!(
                event.event_type,
                EventType::CaptureRequested
                    | EventType::CaptureCompleted
                    | EventType::CaptureFailed
            )
        })
        .collect::<Vec<_>>();
    if !capture_events
        .iter()
        .any(|event| event.event_type == EventType::CaptureCompleted)
        || capture_events.iter().any(|event| !simulation_origin(event))
    {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummarySimulationProvenanceInvalid,
            ClientLocation::SummarizeRun.location(),
        ));
    }
    let input_events = events
        .iter()
        .filter(|event| {
            matches!(
                event.event_type,
                EventType::InputIntent | EventType::InputCommitted | EventType::InputFailed
            )
        })
        .collect::<Vec<_>>();
    if input_events.iter().any(|event| !simulation_origin(event))
        || input_events
            .iter()
            .any(|event| event.event_type == EventType::InputFailed)
    {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummarySimulationProvenanceInvalid,
            ClientLocation::SummarizeRun.location(),
        ));
    }
    let input_intent_count = input_events
        .iter()
        .filter(|event| event.event_type == EventType::InputIntent)
        .count();
    let committed_inputs = input_events
        .iter()
        .filter(|event| event.event_type == EventType::InputCommitted)
        .map(|event| match full_payload(event)? {
            EventPayload::Input(InputPayload::Committed(payload))
                if payload.effect_disposition() == EffectDisposition::NotPerformed =>
            {
                Ok(())
            }
            _ => Err(RuntimeClientError::fatal(
                ClientCode::RunSummarySimulationEffectInvalid,
                ClientLocation::SummarizeRun.location(),
            )),
        })
        .collect::<RuntimeClientResult<Vec<_>>>()?
        .len();
    let simulated_effect_count = events
        .iter()
        .filter(|event| event.event_type == EventType::TaskEffectCompleted)
        .count();
    if input_intent_count != simulated_effect_count || committed_inputs != simulated_effect_count {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummarySimulationEffectInvalid,
            ClientLocation::SummarizeRun.location(),
        ));
    }
    Ok(simulated_effect_count)
}

fn exactly_one_run_event(
    events: &[ProjectedEvent],
    event_type: EventType,
) -> RuntimeClientResult<&ProjectedEvent> {
    let mut matching = events.iter().filter(|event| event.event_type == event_type);
    let event = matching.next().ok_or_else(|| {
        RuntimeClientError::fatal(
            ClientCode::RunSummaryEventCountInvalid,
            ClientLocation::SummarizeRun.location(),
        )
    })?;
    if matching.next().is_some() {
        return Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryEventCountInvalid,
            ClientLocation::SummarizeRun.location(),
        ));
    }
    Ok(event)
}

fn full_payload(event: &ProjectedEvent) -> RuntimeClientResult<&EventPayload> {
    match &event.payload {
        ProjectionPayload::Full(payload) => Ok(payload.as_ref()),
        _ => Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryProjectionIncomplete,
            ClientLocation::SummarizeRun.location(),
        )),
    }
}

fn policy_dispatch_payload(
    event: &ProjectedEvent,
    event_type: EventType,
) -> RuntimeClientResult<&actingcommand_contract::PolicyDispatchPayload> {
    let payload = full_payload(event)?;
    match (event_type, payload) {
        (
            EventType::PolicyDispatchIntent,
            EventPayload::Policy(PolicyPayload::DispatchIntent(payload)),
        )
        | (
            EventType::PolicyDispatchAdmitted,
            EventPayload::Policy(PolicyPayload::DispatchAdmitted(payload)),
        )
        | (
            EventType::PolicyDispatchCompleted,
            EventPayload::Policy(PolicyPayload::DispatchCompleted(payload)),
        ) => Ok(payload),
        _ => Err(RuntimeClientError::fatal(
            ClientCode::RunSummaryPayloadMismatch,
            ClientLocation::SummarizeRun.location(),
        )),
    }
}

fn read_runtime_info(state_root: &Path) -> RuntimeClientResult<RuntimeInfo> {
    let path = state_root.join(RUNTIME_INFO_FILE);
    let metadata = fs::metadata(&path).map_err(|_| {
        RuntimeClientError::fatal(
            ClientCode::RuntimeInfoUnavailable,
            ClientLocation::DiscoverRuntime.location(),
        )
    })?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_RUNTIME_INFO_BYTES {
        return Err(RuntimeClientError::fatal(
            SharedCode::RuntimeInfoInvalid,
            ClientLocation::DiscoverRuntime.location(),
        ));
    }
    let bytes = fs::read(path).map_err(|_| {
        RuntimeClientError::fatal(
            ClientCode::RuntimeInfoReadFailed,
            ClientLocation::DiscoverRuntime.location(),
        )
    })?;
    let info = serde_json::from_slice::<RuntimeInfo>(&bytes).map_err(|_| {
        RuntimeClientError::fatal(
            ClientCode::RuntimeInfoDecodeFailed,
            ClientLocation::DiscoverRuntime.location(),
        )
    })?;
    info.validate().map_err(|_| {
        RuntimeClientError::fatal(
            SharedCode::RuntimeInfoInvalid,
            ClientLocation::DiscoverRuntime.location(),
        )
    })?;
    Ok(info)
}

fn unix_ms_now() -> RuntimeClientResult<u64> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeClockInvalid,
                ClientLocation::CreateRequest.location(),
            )
        })?
        .as_millis();
    u64::try_from(millis).map_err(|_| {
        RuntimeClientError::fatal(
            ClientCode::RuntimeClockOverflow,
            ClientLocation::CreateRequest.location(),
        )
    })
}

/// Workflow #381 A R1′: `timeout`, cut to what remains before the session's deadline; at least
/// 1 ms, because a zero socket timeout is not a timeout.
fn within_deadline(timeout: Duration, deadline: Option<Instant>) -> Duration {
    bounded_timeout(
        timeout,
        deadline.map(|deadline| deadline.saturating_duration_since(Instant::now())),
    )
}

/// `timeout`, cut to the `remaining` time of a session deadline (none: unchanged); at least 1 ms.
pub(crate) fn bounded_timeout(timeout: Duration, remaining: Option<Duration>) -> Duration {
    match remaining {
        Some(remaining) => timeout.min(remaining).max(Duration::from_millis(1)),
        None => timeout,
    }
}

fn connect_runtime_stream(
    address: std::net::SocketAddr,
    io_timeout: Duration,
    operation: Location,
) -> RuntimeClientResult<TcpStream> {
    let stream = TcpStream::connect_timeout(&address, io_timeout)
        .map_err(|_| RuntimeClientError::fatal(ClientCode::RuntimeConnectFailed, operation))?;
    stream
        .set_read_timeout(Some(io_timeout))
        .map_err(|_| RuntimeClientError::fatal(ClientCode::RuntimeReadTimeoutFailed, operation))?;
    stream
        .set_write_timeout(Some(io_timeout))
        .map_err(|_| RuntimeClientError::fatal(ClientCode::RuntimeWriteTimeoutFailed, operation))?;
    stream
        .set_nodelay(true)
        .map_err(|_| RuntimeClientError::fatal(ClientCode::RuntimeTcpNodelayFailed, operation))?;
    Ok(stream)
}

pub(super) fn receipt_response_timeout(
    operation: &RuntimeOperation,
    io_timeout: Duration,
    backend_open_timeout: Duration,
) -> RuntimeClientResult<Duration> {
    match operation {
        RuntimeOperation::RecognizeArtifact { .. } => {
            Duration::from_millis(actingcommand_contract::SAVED_ARTIFACT_OCR_DEADLINE_MS)
                .checked_add(io_timeout)
                .ok_or_else(|| {
                    RuntimeClientError::fatal(
                        ClientCode::RuntimeReceiptTimeoutOverflow,
                        ContractLocation::RecognizeArtifact.location(),
                    )
                })
        }
        RuntimeOperation::AcquireLease { .. }
        | RuntimeOperation::ObserveReadonly { .. }
        | RuntimeOperation::ObserveContainedPage { .. } => Ok(backend_open_timeout),
        RuntimeOperation::Input { action, .. } => {
            input_response_timeout(io_timeout, backend_open_timeout, action)
        }
        // `runtime-client` 54: before an iPhone's window opens the Runtime looks at the phone.
        RuntimeOperation::OpenLiveView { request, .. } if request.ios_window => {
            Duration::from_millis(actingcommand_contract::IOS_WINDOW_OPEN_WAIT_MS)
                .checked_add(io_timeout)
                .ok_or_else(|| {
                    RuntimeClientError::fatal(
                        ClientCode::RuntimeReceiptTimeoutOverflow,
                        ContractLocation::LiveViewOpen.location(),
                    )
                })
        }
        RuntimeOperation::LiveViewControl { action, .. } => {
            use actingcommand_contract::{LiveViewControlAction as Action, LiveViewGesture};
            let gesture_time = |gesture: &LiveViewGesture| match gesture {
                LiveViewGesture::LongTap { duration_ms, .. }
                | LiveViewGesture::Swipe { duration_ms, .. } => Duration::from_millis(*duration_ms),
                LiveViewGesture::Tap { .. } | LiveViewGesture::Back {} => Duration::ZERO,
            };
            // Refresh and input may open a backend and clean it up. These waits give the
            // client no additional frame, control or view lifetime.
            let extra = match action {
                // Before its first capture a window may need an emulator identity check,
                // a retained phone session closed or an iPhone looked at, never two of them.
                // The client knows neither the binding nor which refresh will need the extra work.
                // Revision 57: control on the video makes that check as it is granted, at the
                // takeover or at the poll that finds the grant, and opens the touch then. Which kind
                // of control a poll is of the client does not know either.
                Action::Refresh { .. } | Action::TakeOverVideo {} | Action::Poll { .. } => {
                    EMULATOR_NAME_CHECK.max(backend_open_timeout)
                }
                // A press whose session is gone makes the check and the open once more.
                Action::Press { gesture, .. } => EMULATOR_NAME_CHECK
                    .max(backend_open_timeout)
                    .saturating_add(gesture_time(gesture)),
                Action::Input { gesture, .. } => gesture_time(gesture),
                Action::Release { .. } => {
                    return release_response_timeout(
                        io_timeout,
                        backend_open_timeout,
                        ContractLocation::LiveViewControl.location(),
                    );
                }
                Action::TakeOver {} | Action::Presence { .. } => {
                    return Ok(backend_open_timeout.max(io_timeout));
                }
            };
            bounded_input_wait(
                io_timeout,
                backend_open_timeout,
                extra,
                ContractLocation::LiveViewControl.location(),
            )
        }
        // Workflow #369 W-3: a safe reset and an application lifecycle command first wait up to
        // `INPUT_LIFECYCLE_CLAIM_WAIT_MS` for their turn in the instance's queue.
        RuntimeOperation::SafeReset { .. } => {
            input_response_timeout(io_timeout, backend_open_timeout, &InputAction::Reset)?
                .checked_add(Duration::from_millis(
                    actingcommand_contract::INPUT_LIFECYCLE_CLAIM_WAIT_MS,
                ))
                .ok_or_else(|| {
                    RuntimeClientError::fatal(
                        ClientCode::RuntimeReceiptTimeoutOverflow,
                        ClientLocation::SafeReset.location(),
                    )
                })
        }
        // The synchronous provider performs get-state, at most one connect and a second
        // get-state, then one write or two around the restart pause. USB handsets skip the
        // connect sequence and may resolve an activity instead. No backend opens here:
        // independent backends close before the command or a retained pair at the lease end.
        RuntimeOperation::ApplicationLifecycle { action, .. } => io_timeout
            .checked_add(Duration::from_millis(
                actingcommand_contract::INPUT_LIFECYCLE_CLAIM_WAIT_MS,
            ))
            .and_then(|wait| wait.checked_add(EMULATOR_NAME_CHECK))
            .and_then(|wait| wait.checked_add(backend_open_timeout))
            .and_then(|wait| {
                let (writes, pause_ms) = match action {
                    ApplicationLifecycleAction::Stop | ApplicationLifecycleAction::Launch => (1, 0),
                    ApplicationLifecycleAction::Restart => (2, 500),
                };
                wait.checked_add(Duration::from_millis(
                    (3 + writes) * APPLICATION_ADB_WAIT_MS + pause_ms,
                ))
            })
            .ok_or_else(|| {
                RuntimeClientError::fatal(
                    ClientCode::RuntimeReceiptTimeoutOverflow,
                    ClientLocation::ApplicationLifecycle.location(),
                )
            }),
        RuntimeOperation::ReleaseLease { .. } => release_response_timeout(
            io_timeout,
            backend_open_timeout,
            ContractLocation::ReleaseLease.location(),
        ),
        // Workflow #317 sc3: the preparation phase closes a session the instance still holds
        // and opens the backends (first frame included) before it answers; since Workflow #191 H
        // the new session stays open unless the open failed or the multi-Nemu gate closes it.
        // An instance resume reconnects through it. Both wait its backend-open bound (Workflow
        // #191 h2) plus their claim's wait in the instance's queue (Workflow #369 W-3) plus the
        // IO margin.
        RuntimeOperation::SelfCheckInstance { .. }
        | RuntimeOperation::ResumeScheduling {
            scope: SchedulingPauseScope::Instance { .. },
            ..
        } => Duration::from_millis(
            actingcommand_contract::CONNECTION_PREPARATION_WAIT_MS
                + actingcommand_contract::CONNECTION_PREPARATION_CLAIM_WAIT_MS,
        )
        .checked_add(
            if matches!(
                operation,
                RuntimeOperation::SelfCheckInstance {
                    accept_name: Some(_),
                    ..
                }
            ) {
                EMULATOR_READ_TIMEOUT
            } else {
                Duration::ZERO
            },
        )
        .and_then(|wait| wait.checked_add(io_timeout))
        .ok_or_else(|| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeReceiptTimeoutOverflow,
                ContractLocation::ConnectionPreparation.location(),
            )
        }),
        // Workflow #429 R-0c: a bound task's direct run answers after its deadline, a stop after
        // its wait; the Runtime resets the device with the run's own lease before it writes
        // either receipt (a cancelled run's, a settled stop's), so each waits that plus the
        // reset's wait (an `Input` `reset`'s, no claim wait) plus the IO margin.
        RuntimeOperation::RunInstanceTask {
            response_deadline_ms,
            ..
        } => reset_inclusive_response_timeout(
            run_instance_task_deadline_ms(*response_deadline_ms),
            io_timeout,
            backend_open_timeout,
            ClientLocation::RuntimeRunInstanceTask.location(),
        ),
        RuntimeOperation::StopInstanceRun { wait_ms, .. } => reset_inclusive_response_timeout(
            *wait_ms,
            io_timeout,
            backend_open_timeout,
            ClientLocation::RuntimeStopInstanceRun.location(),
        ),
        // #402 HS-2 (design HS-M §2.2, §8 item 10): a `ConfigureSettings` that names an
        // instance's backend keys switches its backends before it answers; HS-2b (register
        // §1.274): it waits the switch's worst case (`BACKEND_SWITCH_WAIT_MS`: the claim, the two
        // session closes, the two preparations and the commit's ledger write), plus the IO
        // margin. A receipt that does not come in time is `runtime_receipt_timeout`, an
        // unconfirmed result, never "not applied". Every other `ConfigureSettings` answers at
        // once, as before.
        RuntimeOperation::ConfigureSettings { changes, .. }
            if changes
                .iter()
                .any(|change| actingcommand_contract::is_instance_backend_key(&change.key)) =>
        {
            Duration::from_millis(actingcommand_contract::BACKEND_SWITCH_WAIT_MS)
                .checked_add(io_timeout)
                .ok_or_else(|| {
                    RuntimeClientError::fatal(
                        ClientCode::RuntimeReceiptTimeoutOverflow,
                        ClientLocation::RuntimeConfigureSettings.location(),
                    )
                })
        }
        // Workflow #429 R-7a (§3.1, §3.2): the player hold's two requests wait their whole
        // formula (the receipt-read deadline plus the IO margin).
        RuntimeOperation::AcquirePlayerHold { .. } | RuntimeOperation::ReleasePlayerHold { .. } => {
            match player_hold_receipt_waits(operation, io_timeout) {
                Some(waits) => waits.map(|waits| waits.socket),
                None => Ok(io_timeout),
            }
        }
        // Workflow #513 B1-2 fix round 1 (the coordinator's ruling 32): a change of one instance
        // waits its own bound, a dry run's or an apply's, plus the IO margin. A receipt that does
        // not come in time is `runtime_receipt_timeout`, an unconfirmed result.
        RuntimeOperation::ApplyInstanceChange { dry_run, .. } => {
            Duration::from_millis(if *dry_run {
                INSTANCE_CHANGE_DRY_RUN_WAIT_MS
            } else {
                INSTANCE_CHANGE_APPLY_WAIT_MS
            })
            .checked_add(io_timeout)
            .ok_or_else(|| {
                RuntimeClientError::fatal(
                    ClientCode::RuntimeReceiptTimeoutOverflow,
                    ClientLocation::RuntimeApplyInstanceChange.location(),
                )
            })
        }
        // Realtime S3 fix round 1 (`runtime-client` 35; the coordinator's rulings of 12-20 on S3,
        // item 3): a `RealtimeControl` waits the longest its action judges under the format's
        // bounds plus the IO margin, by the contract crate's formula the Lab reads too. A receipt
        // that does not come in time is `runtime_receipt_timeout`, a result not known.
        RuntimeOperation::RealtimeControl { action, .. } => {
            actingcommand_contract::realtime_control_receipt_wait(action, io_timeout).ok_or_else(
                || {
                    RuntimeClientError::fatal(
                        ClientCode::RuntimeReceiptTimeoutOverflow,
                        ContractLocation::RealtimeControl.location(),
                    )
                },
            )
        }
        _ => Ok(io_timeout),
    }
}

/// Workflow #513 B1-2 fix round 1 (the coordinator's ruling 32; `contracts/runtime-interface.md`,
/// "Changing one instance while the Runtime runs"): the receipt wait of an `ApplyInstanceChange`
/// before the IO margin. A dry run reads, assembles and judges the candidate; an apply also
/// discovers the one instance (a process listing of up to 60 s), waits for an evaluation in
/// progress to let the policy's lock go and writes its records.
const INSTANCE_CHANGE_DRY_RUN_WAIT_MS: u64 = 30_000;
const INSTANCE_CHANGE_APPLY_WAIT_MS: u64 = 180_000;

/// The receipt wait of a request the Runtime answers after `wait_ms` and a device reset of its
/// own (Workflow #429 R-0c: `RunInstanceTask`, `StopInstanceRun`): `wait_ms` plus the reset's
/// wait (an `Input` `reset`'s) plus the IO margin.
fn reset_inclusive_response_timeout(
    wait_ms: u64,
    io_timeout: Duration,
    backend_open_timeout: Duration,
    operation: Location,
) -> RuntimeClientResult<Duration> {
    let reset = input_response_timeout(io_timeout, backend_open_timeout, &InputAction::Reset)
        .map_err(|_| {
            RuntimeClientError::fatal(ClientCode::RuntimeReceiptTimeoutOverflow, operation)
        })?;
    Duration::from_millis(wait_ms)
        .checked_add(reset)
        .and_then(|timeout| timeout.checked_add(io_timeout))
        .ok_or_else(|| {
            RuntimeClientError::fatal(ClientCode::RuntimeReceiptTimeoutOverflow, operation)
        })
}

/// The deadline a `RunInstanceTask` runs under: the one it names, else the contained task's
/// default (`run_instance_task` always names one).
fn run_instance_task_deadline_ms(response_deadline_ms: Option<u64>) -> u64 {
    response_deadline_ms.unwrap_or(ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS)
}

/// The result of `send_or_dropped`: the Runtime's result, or the connection ending before the
/// receipt of the frame this call wrote.
enum SentOutcome {
    Answered(Box<RuntimeResult>),
    Dropped(RuntimeClientError),
}

/// #480 PG-2d: the result of `send_or_dropped_receipt`: the Runtime's receipt, or the connection
/// ending before the receipt of the frame this call wrote.
enum SentReceipt {
    Answered(Box<RuntimeReceipt>),
    Dropped(RuntimeClientError),
}

/// Where this process reports `client_channel_unsupported` (Workflow #389 U-2, model section
/// 3.5): the frontend's own line, on stderr or in the MCP warnings. The runtime client never
/// writes to stderr itself (a Runtime-domain crate does not), so each frontend installs its
/// reporter once at start.
static CHANNEL_UNSUPPORTED_REPORTER: OnceLock<fn(&Outcome)> = OnceLock::new();

/// Whether this process reported `client_channel_unsupported` already (catalog: once per client
/// process).
static CHANNEL_UNSUPPORTED_REPORTED: AtomicBool = AtomicBool::new(false);

/// Installs this process's reporter of `client_channel_unsupported` (Workflow #389 U-2); `false`
/// when one is installed already. Without a reporter the fallback stays visible through
/// [`RuntimeClient::channel_unsupported`].
pub fn set_channel_unsupported_reporter(reporter: fn(&Outcome)) -> bool {
    CHANNEL_UNSUPPORTED_REPORTER.set(reporter).is_ok()
}

/// The one report of `client_channel_unsupported`, once per process (Workflow #389 U-2, model
/// section 3.5), through the frontend's reporter.
fn report_channel_unsupported(outcome: &Outcome) {
    if let Some(reporter) = CHANNEL_UNSUPPORTED_REPORTER.get()
        && !CHANNEL_UNSUPPORTED_REPORTED.swap(true, Ordering::SeqCst)
    {
        reporter(outcome);
    }
}

/// The connection that carried `request_id` ended before its receipt header: what an older
/// Runtime's decoder leaves when it drops a frame it cannot read (a timeout is not this).
fn dropped_before_receipt(error: &RuntimeClientError, request_id: RequestId) -> bool {
    error.code() == ClientCode::RuntimeReceiptHeaderFailed.code()
        && error.projection().is_none()
        && error.receipt_header_io().is_some_and(|io| {
            matches!(
                io.kind(),
                std::io::ErrorKind::UnexpectedEof
                    | std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
            ) && io.request_id() == Some(&request_id)
        })
}

/// The receipt wait of `pause_scheduling`: an instance pause answers only once its in-flight
/// runs drained, so the wait is `drain_timeout_ms` plus the host's checkpoint grace
/// (`SCHEDULING_PAUSE_CHECKPOINT_GRACE_MS`) plus the IO margin.
pub(crate) fn pause_scheduling_response_timeout(
    drain_timeout_ms: u64,
    io_timeout: Duration,
) -> RuntimeClientResult<Duration> {
    Duration::from_millis(drain_timeout_ms)
        .checked_add(Duration::from_millis(SCHEDULING_PAUSE_CHECKPOINT_GRACE_MS))
        .and_then(|timeout| timeout.checked_add(io_timeout))
        .ok_or_else(|| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeReceiptTimeoutOverflow,
                ContractLocation::PauseScheduling.location(),
            )
        })
}

pub(crate) fn contained_task_response_timeout(
    io_timeout: Duration,
    configured_task_timeout: Duration,
) -> RuntimeClientResult<Duration> {
    configured_task_timeout
        .checked_add(io_timeout)
        .ok_or_else(|| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeContainedTaskTimeoutOverflow,
                ContractLocation::RunContainedTask.location(),
            )
        })
}

/// The client code of a contained run's cancelled receipt, by its reason: shared by
/// `submit_prepared` and, since Workflow #429 R-0c, `run_instance_task`.
const fn contained_task_cancelled_code(reason: ContainedTaskCancellationReason) -> ClientCode {
    match reason {
        ContainedTaskCancellationReason::DeadlineExceeded => {
            ClientCode::RuntimeContainedTaskResponseTimeout
        }
        // A blackout stop and a performance yield end only runs the Runtime started itself
        // (register S2, P7); a client run reads them as cancelled.
        ContainedTaskCancellationReason::ClientRequested
        | ContainedTaskCancellationReason::RecoveredAfterRestart
        | ContainedTaskCancellationReason::BlackoutStop
        | ContainedTaskCancellationReason::PerformanceYield => {
            ClientCode::RuntimeContainedTaskCancelled
        }
        ContainedTaskCancellationReason::PausedByOperator => ClientCode::RuntimeContainedTaskPaused,
    }
}

/// Incident 12-27 (`contracts/ledger-observer.md` §9.1): whether the Runtime answered a cancel that
/// its ledger did not answer a read of it in time: `failed`, `runtime_unavailable`, not fatal. A
/// Runtime that takes no more work answers that code too, but `denied`.
fn ledger_read_unanswered(error: &RuntimeClientError) -> bool {
    !error.is_fatal()
        && error
            .projection()
            .is_some_and(|projection| projection.code == RuntimeErrorCode::RuntimeUnavailable)
        && error.received_receipt().is_some_and(|receipt| {
            receipt.state() == actingcommand_contract::RuntimeReceiptState::Failed
        })
}

fn contained_task_recovery_outcome(
    primary: RuntimeClientError,
    recovery: RuntimeClientResult<()>,
) -> RuntimeClientError {
    match recovery {
        Ok(()) => primary,
        Err(recovery)
            if recovery.code() == ClientCode::RuntimeContainedTaskBusy.code()
                || recovery.projection().is_some_and(|projection| {
                    matches!(
                        projection.code,
                        RuntimeErrorCode::ContainedTaskBusy | RuntimeErrorCode::LeaseBusy
                    )
                }) =>
        {
            recovery.with_related(primary)
        }
        Err(recovery) => primary.with_related(recovery),
    }
}

/// Closing a retained backend precedes the release receipt, including for a device window.
fn release_response_timeout(
    io_timeout: Duration,
    backend_open_timeout: Duration,
    operation: Location,
) -> RuntimeClientResult<Duration> {
    backend_open_timeout.checked_add(io_timeout).ok_or_else(|| {
        RuntimeClientError::fatal(ClientCode::RuntimeReceiptTimeoutOverflow, operation)
    })
}

fn input_response_timeout(
    io_timeout: Duration,
    backend_open_timeout: Duration,
    action: &InputAction,
) -> RuntimeClientResult<Duration> {
    let duration_ms = match action {
        InputAction::LongTap { duration_ms, .. } | InputAction::Swipe { duration_ms, .. } => {
            *duration_ms
        }
        InputAction::SingleTouchDragWithVerticalBrakeV1 {
            horizontal_duration_ms,
            corner_hold_ms,
            brake_duration_ms,
            ..
        } => horizontal_duration_ms
            .checked_add(*corner_hold_ms)
            .and_then(|value| value.checked_add(*brake_duration_ms))
            .ok_or_else(|| {
                RuntimeClientError::fatal(
                    ClientCode::RuntimeInputTimeoutOverflow,
                    ClientLocation::RuntimeInput.location(),
                )
            })?,
        // Workflow #308 SEL-L3b: the drag, its pause and its brake.
        InputAction::SingleTouchDragWithPauseAndBrakeV1 {
            drag_duration_ms,
            pause_ms,
            brake_duration_ms,
            ..
        } => drag_duration_ms
            .checked_add(*pause_ms)
            .and_then(|value| value.checked_add(*brake_duration_ms))
            .ok_or_else(|| {
                RuntimeClientError::fatal(
                    ClientCode::RuntimeInputTimeoutOverflow,
                    ClientLocation::RuntimeInput.location(),
                )
            })?,
        _ => 0,
    };
    bounded_input_wait(
        io_timeout,
        backend_open_timeout,
        Duration::from_millis(duration_ms),
        ClientLocation::RuntimeInput.location(),
    )
}

fn bounded_input_wait(
    io_timeout: Duration,
    backend_open_timeout: Duration,
    extra: Duration,
    operation: Location,
) -> RuntimeClientResult<Duration> {
    // Opening and failure cleanup are sequential backend work before the receipt.
    // These are client wait allowances; they grant no extra Host execution time.
    backend_open_timeout
        .checked_mul(2)
        .and_then(|timeout| timeout.checked_add(extra))
        .and_then(|timeout| timeout.checked_add(io_timeout))
        .ok_or_else(|| {
            RuntimeClientError::fatal(ClientCode::RuntimeInputTimeoutOverflow, operation)
        })
}

fn capture_sequence_response_timeout(
    backend_open_timeout: Duration,
    spec: CaptureSequenceSpec,
) -> RuntimeClientResult<Duration> {
    let planned_wait_ms = spec.planned_wait_ms().map_err(|_| {
        RuntimeClientError::fatal(
            ClientCode::RuntimeCaptureSequenceInvalid,
            ContractLocation::CaptureSequence.location(),
        )
    })?;
    backend_open_timeout
        .checked_add(Duration::from_millis(planned_wait_ms))
        .ok_or_else(|| {
            RuntimeClientError::fatal(
                ClientCode::RuntimeCaptureSequenceTimeoutOverflow,
                ContractLocation::CaptureSequence.location(),
            )
        })
}

#[cfg(test)]
mod run_summary_package_tests {
    use super::validate_admitted_package;
    use actingcommand_contract::{
        AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventSeverity,
        EventSource, IdentifierIssuer, IssuedRequestId, OriginModule, ProjectedEvent,
        ProjectionPayload, SanitizationError, SecretField, SecretFingerprinter, Sha256Fingerprint,
        TaskPayloadDraft, TaskSemanticFact,
    };

    struct RejectSecrets;

    impl SecretFingerprinter for RejectSecrets {
        fn fingerprint(
            &self,
            _field: SecretField,
            _original: &str,
        ) -> Result<Sha256Fingerprint, SanitizationError> {
            panic!("package admission facts do not contain secrets")
        }
    }

    fn package_event(
        issuer: &IdentifierIssuer,
        request_id: IssuedRequestId,
        package_label: &str,
        sequence: u64,
    ) -> ProjectedEvent {
        let sanitized = EventDraft::new(
            issuer.mint_event_id().expect("event id"),
            sequence,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            EventLinksDraft::default().with_request_id(request_id),
            TaskPayloadDraft::semantic(
                TaskSemanticFact::PackageAdmitted {
                    package_label: package_label.to_string(),
                    task_label: "task".to_string(),
                    response_deadline_monotonic_ms: Some(60_000),
                    content_hash: None,
                    variables: None,
                },
                AuditInput::new(),
            )
            .into(),
        )
        .sanitize(&RejectSecrets)
        .expect("sanitize package admission");
        ProjectedEvent {
            views: Vec::new(),
            artifact_evictions: Vec::new(),
            schema_version: sanitized.schema_version().to_string(),
            sequence,
            event_id: *sanitized.event_id(),
            timestamp_unix_ms: sanitized.timestamp_unix_ms(),
            event_type: sanitized.event_type(),
            severity: sanitized.severity(),
            sensitivity: sanitized.sensitivity(),
            origin: sanitized.origin().clone(),
            links: sanitized.links().clone(),
            payload_schema: sanitized.payload_schema().to_string(),
            payload: ProjectionPayload::Full(Box::new(sanitized.payload().clone())),
            artifacts: Vec::new(),
        }
    }

    // Workflow #336 PKG-S2 (M-PKG v1.1 §4.3 S2-T3): the summary names the run's one admitted
    // package by its `package_id`; nothing of it is compared with a digest, so no digest can
    // make the summary fail.
    #[test]
    fn s2_t3_the_summary_names_the_one_admitted_package_by_its_label() {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let request_id = issuer.mint_request_id().expect("request id");
        let events = [package_event(&issuer, request_id, "neutral.summary", 1)];
        assert_eq!(
            validate_admitted_package(&events, request_id.transport())
                .expect("the one admitted package"),
            "neutral.summary"
        );
    }

    // S2-T3: exactly one admission is still required; none, or one package admitted twice by
    // the same request, fails closed.
    #[test]
    fn s2_t3_a_missing_or_repeated_package_admission_fails_closed() {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let request_id = issuer.mint_request_id().expect("request id");
        let repeated = [
            package_event(&issuer, request_id, "neutral.summary", 1),
            package_event(&issuer, request_id, "neutral.summary", 2),
        ];
        for events in [&[][..], &repeated[..]] {
            let error = validate_admitted_package(events, request_id.transport())
                .expect_err("no single package admission");
            assert_eq!(
                error.code().as_str(),
                "run_summary_package_fact_count_invalid"
            );
        }
    }
}

#[cfg(test)]
mod run_summary_settlement_tests {
    use super::{is_policy_settlement_interrupted, project_run_summary};
    use actingcommand_contract::codes::SharedCode;
    use actingcommand_contract::outcome::Outcome;
    use actingcommand_contract::{
        AuditInput, EffectDisposition, EventAction, EventActor, EventDraft, EventLinksDraft,
        EventOrigin, EventPayloadDraft, EventSeverity, EventSource, IdentifierIssuer,
        LeasePayloadDraft, OriginModule, PerformanceContext, PolicyActivitySample,
        PolicyAdmissionRecord, PolicyBudgetReceipt, PolicyDispatchEventData,
        PolicyExecutionEventData, PolicyExecutionOutcome, PolicyFailureClass,
        PolicyFailureDisposition, PolicyFailureRecord, PolicyPayloadDraft, PolicyReasonRecord,
        ProjectedEvent, ProjectionPayload, RunId, SanitizationError, SecretField,
        SecretFingerprinter, Sha256Fingerprint,
    };

    struct RejectSecrets;

    impl SecretFingerprinter for RejectSecrets {
        fn fingerprint(
            &self,
            _field: SecretField,
            _original: &str,
        ) -> Result<Sha256Fingerprint, SanitizationError> {
            panic!("settlement fixture does not contain secrets")
        }
    }

    fn projected(
        issuer: &IdentifierIssuer,
        sequence: u64,
        severity: EventSeverity,
        origin: EventOrigin,
        links: EventLinksDraft,
        payload: EventPayloadDraft,
    ) -> ProjectedEvent {
        let sanitized = EventDraft::new(
            issuer.mint_event_id().expect("event id"),
            sequence,
            severity,
            origin,
            links,
            payload,
        )
        .sanitize(&RejectSecrets)
        .expect("sanitize settlement fixture");
        ProjectedEvent {
            views: Vec::new(),
            artifact_evictions: Vec::new(),
            schema_version: sanitized.schema_version().to_owned(),
            sequence,
            event_id: *sanitized.event_id(),
            timestamp_unix_ms: sanitized.timestamp_unix_ms(),
            event_type: sanitized.event_type(),
            severity: sanitized.severity(),
            sensitivity: sanitized.sensitivity(),
            origin: sanitized.origin().clone(),
            links: sanitized.links().clone(),
            payload_schema: sanitized.payload_schema().to_owned(),
            payload: ProjectionPayload::Full(Box::new(sanitized.payload().clone())),
            artifacts: Vec::new(),
        }
    }

    fn settlement_fixture() -> (RunId, Vec<ProjectedEvent>) {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let instance_id = issuer.mint_instance_id().expect("instance id");
        let request_id = issuer.mint_request_id().expect("request id");
        let correlation_id = issuer.mint_correlation_id().expect("correlation id");
        let task_id = issuer.mint_task_id().expect("task id");
        let run_id = issuer.mint_run_id().expect("run id");
        let lease_id = issuer.mint_lease_id().expect("lease id");
        let dispatch = PolicyDispatchEventData {
            decision_id: "decision:settlement".to_owned(),
            task_id: "task:settlement".to_owned(),
            instance_id: "instance:settlement".to_owned(),
            operation_id: "operation:settlement".to_owned(),
            procedure_binding_digest: format!("sha256:{}", "b".repeat(64)),
            reason_chain_id: "reason:settlement".to_owned(),
            reasons: vec![PolicyReasonRecord(
                actingcommand_contract::outcome::Outcome::relayed("placement_selected"),
            )],
            catalog_hash: format!("sha256:{}", "c".repeat(64)),
            catalog_version: 1,
            input_ledger_position: 1,
            fact_snapshot_id: "snapshot:settlement".to_owned(),
            approval_fact_ids: Vec::new(),
            urgency_milli: 100,
        };
        let admission = PolicyAdmissionRecord {
            activity: PolicyActivitySample {
                profile_id: "profile:settlement".to_owned(),
                local_day: 1,
                window_id: "window:settlement".to_owned(),
                window_until_unix_ms: None,
                admitted_at_unix_ms: 1,
                seed: 7,
                interval_ms: 1_000,
                next_eligible_unix_ms: 1_001,
            },
            budget: PolicyBudgetReceipt {
                task_daily_used: Some(1),
                task_daily_limit: Some(1),
                task_window_used: Some(1),
                task_window_limit: Some(1),
                task_runtime_reserved_ms: Some(1),
                task_runtime_limit_ms: Some(1),
                activity_daily_used: Some(1),
                activity_daily_limit: Some(1),
                activity_window_used: Some(1),
                activity_window_limit: Some(1),
                activity_runtime_reserved_ms: Some(1),
                activity_runtime_limit_ms: Some(1),
            },
        };
        let failure = PolicyFailureRecord {
            outcome: Outcome::new(SharedCode::PolicySettlementInterrupted),
            failure_identity: None,
            reported_success: false,
            original_class: PolicyFailureClass::Severe,
            effective_class: PolicyFailureClass::Severe,
            consecutive_same_error: 1,
            escalation_streak: 1,
            performance_tax_exempt: false,
            retry_attempt: 0,
            disposition: PolicyFailureDisposition::PausedTask,
            retry_at_unix_ms: None,
            runtime_ms: 0,
            sensitive: false,
            perf_context: Box::new(PerformanceContext::unavailable(4)),
            condition: None,
        };
        let execution = PolicyExecutionEventData {
            decision_id: dispatch.decision_id.clone(),
            task_id: dispatch.task_id.clone(),
            instance_id: dispatch.instance_id.clone(),
            observed_at_unix_ms: 4,
            outcome: PolicyExecutionOutcome::Failed { failure },
        };
        let policy_links = EventLinksDraft::default()
            .with_instance_id(instance_id)
            .with_request_id(request_id)
            .with_correlation_id(correlation_id)
            .with_task_id(task_id)
            .with_run_id(run_id)
            .with_action_id(issuer.mint_action_id().expect("intent action"));
        let lease_links = policy_links
            .clone()
            .with_lease_id(lease_id)
            .with_action_id(issuer.mint_action_id().expect("lease action"));
        let scheduler_origin = EventOrigin::new(
            EventSource::Scheduler,
            OriginModule::Policy,
            EventActor::Scheduler,
        );
        let events = vec![
            projected(
                &issuer,
                1,
                EventSeverity::Info,
                scheduler_origin.clone(),
                policy_links.clone(),
                PolicyPayloadDraft::dispatch_intent(dispatch.clone(), AuditInput::new()).into(),
            ),
            projected(
                &issuer,
                2,
                EventSeverity::Info,
                EventOrigin::new(
                    EventSource::Scheduler,
                    OriginModule::Scheduler,
                    EventActor::Scheduler,
                ),
                lease_links.clone(),
                LeasePayloadDraft::granted(
                    EventAction::LeaseAcquire,
                    EffectDisposition::Performed,
                    AuditInput::new(),
                )
                .into(),
            ),
            projected(
                &issuer,
                3,
                EventSeverity::Info,
                scheduler_origin.clone(),
                policy_links,
                PolicyPayloadDraft::dispatch_admitted(
                    dispatch.clone(),
                    admission.clone(),
                    AuditInput::new(),
                )
                .into(),
            ),
            projected(
                &issuer,
                4,
                EventSeverity::Info,
                EventOrigin::new(
                    EventSource::Scheduler,
                    OriginModule::Scheduler,
                    EventActor::Scheduler,
                ),
                lease_links.clone(),
                LeasePayloadDraft::released(
                    EventAction::LeaseRelease,
                    EffectDisposition::Performed,
                    AuditInput::new(),
                )
                .into(),
            ),
            projected(
                &issuer,
                5,
                EventSeverity::Error,
                scheduler_origin.clone(),
                lease_links.clone(),
                PolicyPayloadDraft::execution_recorded(execution, AuditInput::new()).into(),
            ),
            projected(
                &issuer,
                6,
                EventSeverity::Info,
                scheduler_origin,
                lease_links,
                PolicyPayloadDraft::dispatch_completed(dispatch, admission, AuditInput::new())
                    .into(),
            ),
        ];
        (*run_id.transport(), events)
    }

    #[test]
    fn severe_settlement_interruption_has_a_typed_summary_without_task_replay() {
        let (run_id, events) = settlement_fixture();

        let summary = project_run_summary(run_id, &events).expect("settlement summary");

        assert_eq!(summary["status"], "policy_settlement_interrupted");
        assert_eq!(summary["outcome"]["kind"], "policy_settlement_interrupted");
        assert_eq!(summary["outcome"]["result"], "original_cause_unavailable");
        assert_eq!(summary["outcome"]["original_cause"], "unavailable");
        assert_eq!(summary["actual_effect_count"], 0);
        assert_eq!(summary["simulated_effect_count"], 0);
    }

    #[test]
    fn only_the_exact_severe_interruption_shape_enters_the_settlement_lane() {
        let failure = PolicyFailureRecord {
            outcome: Outcome::new(SharedCode::PolicySettlementInterrupted),
            failure_identity: None,
            reported_success: false,
            original_class: PolicyFailureClass::Recoverable,
            effective_class: PolicyFailureClass::Recoverable,
            consecutive_same_error: 1,
            escalation_streak: 1,
            performance_tax_exempt: false,
            retry_attempt: 0,
            disposition: PolicyFailureDisposition::Continue,
            retry_at_unix_ms: None,
            runtime_ms: 0,
            sensitive: false,
            perf_context: Box::new(PerformanceContext::unavailable(1)),
            condition: None,
        };
        assert!(!is_policy_settlement_interrupted(
            &PolicyExecutionOutcome::Failed { failure }
        ));
    }
}

// Workflow #429 R-6b1 (register §1.314 R6B-8, §1.315): the client's run summary of a fixture run
// reads a stopped run's record beside its `task.failed` terminal, as a failed run's: the terminal
// it looks for, and the terminal's code against the record's. Nothing writes the kind yet, so the
// records are built with the contract's own types.
#[cfg(test)]
mod run_summary_stopped_tests {
    use super::{run_summary_terminal, validate_task_terminal};
    use crate::codes::ClientCode;
    use actingcommand_contract::outcome::Outcome;
    use actingcommand_contract::{
        AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventSeverity,
        EventSource, EventType, IdentifierIssuer, OriginModule, PolicyExecutionOutcome,
        ProjectedEvent, ProjectionPayload, RuntimeErrorCode, SanitizationError, SecretField,
        SecretFingerprinter, Sha256Fingerprint, TaskOutcome, TaskPayloadDraft, TaskSemanticFact,
    };

    struct NoSecrets;

    impl SecretFingerprinter for NoSecrets {
        fn fingerprint(
            &self,
            _field: SecretField,
            _original: &str,
        ) -> Result<Sha256Fingerprint, SanitizationError> {
            panic!("the summary fixture holds no secret")
        }
    }

    /// A run's terminal of `task_result` with `outcome`, as a full read projects it.
    fn terminal(task_result: TaskOutcome, outcome: Option<Outcome>) -> ProjectedEvent {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let sanitized = EventDraft::new(
            issuer.mint_event_id().expect("event id"),
            7,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            EventLinksDraft::default(),
            TaskPayloadDraft::semantic(
                TaskSemanticFact::TerminalCommitted {
                    task_result,
                    final_page: None,
                    executed_steps: Some(1),
                    outcome,
                    failure_severe: false,
                    scheduling_disposition: None,
                    task_timing: None,
                    external_result: None,
                },
                AuditInput::new(),
            )
            .into(),
        )
        .sanitize(&NoSecrets)
        .expect("a terminal fixture");
        ProjectedEvent {
            views: Vec::new(),
            artifact_evictions: Vec::new(),
            schema_version: sanitized.schema_version().to_owned(),
            sequence: 7,
            event_id: *sanitized.event_id(),
            timestamp_unix_ms: sanitized.timestamp_unix_ms(),
            event_type: sanitized.event_type(),
            severity: sanitized.severity(),
            sensitivity: sanitized.sensitivity(),
            origin: sanitized.origin().clone(),
            links: sanitized.links().clone(),
            payload_schema: sanitized.payload_schema().to_owned(),
            payload: ProjectionPayload::Full(Box::new(sanitized.payload().clone())),
            artifacts: Vec::new(),
        }
    }

    #[test]
    fn r6b1_s1_the_run_summary_reads_a_stopped_record_beside_its_failed_terminal() {
        let cancelled = Outcome::new(RuntimeErrorCode::ContainedTaskCancelled);
        let stopped = PolicyExecutionOutcome::Stopped {
            outcome: cancelled.clone(),
            runtime_ms: 1_000,
        };
        assert_eq!(
            run_summary_terminal(&stopped),
            (EventType::TaskFailed, "simulated_failed", Some("failed")),
            "the summary looks for the run's task.failed terminal"
        );
        let failed = terminal(TaskOutcome::Failure, Some(cancelled));
        assert_eq!(failed.event_type, EventType::TaskFailed);
        validate_task_terminal(&failed, &stopped)
            .expect("the stopped record reads beside its task.failed terminal");

        for other in [
            terminal(TaskOutcome::Success, None),
            terminal(
                TaskOutcome::Failure,
                Some(Outcome::new(RuntimeErrorCode::CaptureFailed)),
            ),
        ] {
            let error = validate_task_terminal(&other, &stopped)
                .expect_err("another terminal does not match a stopped record");
            assert_eq!(error.code(), ClientCode::RunSummaryPolicyMismatch.code());
        }
    }
}
