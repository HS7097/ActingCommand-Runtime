// SPDX-License-Identifier: AGPL-3.0-only

//! Typed global event contracts shared by Runtime producers and ledger adapters.
//!
//! Producers can supply semantic event data, but cannot choose field sensitivity or
//! redaction policy. The contract owns both the raw draft schema and its sanitized form.
//!
//! Raw audit fields cannot be assigned directly:
//!
//! ```compile_fail
//! use actingcommand_contract::AuditInput;
//!
//! let _ = AuditInput { account: Some("raw".to_string()) };
//! ```
//!
//! A sanitized draft cannot be mutated or deserialized:
//!
//! ```compile_fail
//! use actingcommand_contract::SanitizedEventDraft;
//!
//! fn forge(mut draft: SanitizedEventDraft) {
//!     draft.timestamp_unix_ms = 1;
//! }
//! ```
//!
//! ```compile_fail
//! use actingcommand_contract::SanitizedEventDraft;
//!
//! let _: SanitizedEventDraft = serde_json::from_str("{}").unwrap();
//! ```
//!
//! Transport IDs cannot be promoted into producer-issued identifiers:
//!
//! ```compile_fail
//! use actingcommand_contract::{
//!     AuditInput, ClientPayloadDraft, EventAction, EventActor, EventDraft, EventId,
//!     EventLinksDraft, EventOrigin, EventSeverity, EventSource, OriginModule,
//! };
//!
//! let transport: EventId = serde_json::from_str(
//!     "\"evt_11111111111111111111111111111111\"",
//! ).unwrap();
//! let _ = EventDraft::new(
//!     transport,
//!     1,
//!     EventSeverity::Info,
//!     EventOrigin::new(EventSource::Cli, OriginModule::Actingctl, EventActor::User),
//!     EventLinksDraft::default(),
//!     ClientPayloadDraft::cli_command(EventAction::RuntimeStatus, AuditInput::new()).into(),
//! );
//! ```
//!
//! Every producer link slot likewise requires an issuer-owned capability:
//!
//! ```compile_fail
//! use actingcommand_contract::{EventLinksDraft, RequestId};
//!
//! let transport: RequestId = serde_json::from_str(
//!     "\"request_11111111111111111111111111111111\"",
//! ).unwrap();
//! let _ = EventLinksDraft::default().with_request_id(transport);
//! ```
//!
//! Runtime strings, including leaked `'static` strings, cannot construct schema codes:
//!
//! ```compile_fail
//! use actingcommand_contract::EventAction;
//!
//! let leaked: &'static str = Box::leak(String::from("token-secret").into_boxed_str());
//! let _ = EventAction::new(leaked);
//! ```
//!
//! Transport IDs intentionally have no `Display` implementation:
//!
//! ```compile_fail
//! use actingcommand_contract::EventId;
//!
//! let transport: EventId = serde_json::from_str(
//!     "\"evt_11111111111111111111111111111111\"",
//! ).unwrap();
//! let _ = format!("{transport}");
//! ```
//!
//! A deserialized artifact reference is not a store-issued attachment capability:
//!
//! ```compile_fail
//! use actingcommand_contract::{ArtifactReference, EventDraft};
//!
//! fn attach(draft: EventDraft, transport: ArtifactReference) {
//!     let _ = draft.with_artifacts(vec![transport]);
//! }
//! ```
//!
//! Artifact transport metadata cannot be promoted into a trusted reference by deserialization:
//!
//! ```compile_fail
//! use actingcommand_contract::ArtifactReference;
//!
//! let _: ArtifactReference = serde_json::from_str("{}").unwrap();
//! ```
//!
//! Artifact-store authority cannot be reconstructed from transport data:
//!
//! ```compile_fail
//! use actingcommand_contract::ArtifactStoreIssuer;
//!
//! let _: ArtifactStoreIssuer = serde_json::from_str("{}").unwrap();
//! ```

mod artifact;
mod codes;
mod envelope;
mod ids;
mod payload;
mod prior_epoch;
mod retention;
mod timing;
mod views;

use crate::codes::{RuntimeContractCode, SanitizationCode};
pub use artifact::*;
pub use codes::*;
pub use envelope::*;
pub use ids::*;
pub use payload::*;
pub use prior_epoch::*;
pub use retention::*;
pub use timing::*;
pub use views::*;

use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fmt;

// Interface anchor `ledger` (contracts/component-interfaces.md): raise its revision in
// distribution/windows/component-interfaces.json when older readers can no longer read this.
// Ledger revision 3 (Workflow #378 A3): records carry `outcome`, severity is the category.
// Ledger revision 4 (Workflow #411 B train, contracts/v012-register.md §1.153): additive members
// and two task record types; the schema string and SQLite format 2 stay.
// Ledger revision 5 (Workflow 114-A, §1.236): `policy.not_run_changed`. Ledger revision 6 (#402
// HS-2b, §1.274): the closed action `device.backend_switched` and its payload. Ledger revisions 7
// to 14 (Workflow #404 FS-3; #428 S168-LB1a with #429 R-6b; #463 CH-1; #503 CYC-3; #503 FACT-R;
// #479 IOS-RUN with TPL-ALLOW; #392 RM-1; #501 L-1, the optional members of an external step):
// each is its row of the `ledger` table there, which is the list; the schema string and SQLite
// format 2 stay.
pub const GLOBAL_EVENT_SCHEMA_VERSION: &str = "actingcommand.event.v3";

/// The complete identity of an existing semantic run fact. This read-only value is neither
/// persisted nor an event-producer capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskRunIdentity {
    pub request_id: RequestId,
    pub correlation_id: CorrelationId,
    pub instance_id: InstanceId,
    pub task_id: TaskId,
    pub run_id: RunId,
}

impl TaskRunIdentity {
    pub fn from_semantic_event(payload: &EventPayload, links: &EventLinks) -> Option<Self> {
        if !matches!(payload, EventPayload::Task(TaskPayload::Semantic(_))) {
            return None;
        }
        Some(Self {
            request_id: *links.request_id()?,
            correlation_id: *links.correlation_id()?,
            instance_id: *links.instance_id()?,
            task_id: *links.task_id()?,
            run_id: *links.run_id()?,
        })
    }

    /// Request audits may omit run links, but any identity they carry must agree with the run.
    pub fn matches_links(&self, links: &EventLinks) -> bool {
        links
            .request_id()
            .is_none_or(|value| *value == self.request_id)
            && links
                .correlation_id()
                .is_none_or(|value| *value == self.correlation_id)
            && links
                .instance_id()
                .is_none_or(|value| *value == self.instance_id)
            && links.task_id().is_none_or(|value| *value == self.task_id)
            && links.run_id().is_none_or(|value| *value == self.run_id)
    }
}

/// A record's severity (ledger revision 3, model section 8.1): the category of its outcome, or
/// of its event type when it carries none; `debug` only for debug records. It is never set on
/// its own: [`EventDraft`] derives it when the record is sanitized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventSeverity {
    Debug,
    Success,
    Info,
    Warning,
    Error,
    Fatal,
}

impl EventSeverity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Success => "success",
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
            Self::Fatal => "fatal",
        }
    }

    /// The severity a record of this category has.
    pub const fn from_category(category: crate::outcome::Category) -> Self {
        match category {
            crate::outcome::Category::Success => Self::Success,
            crate::outcome::Category::Info => Self::Info,
            crate::outcome::Category::Warning => Self::Warning,
            crate::outcome::Category::Error => Self::Error,
            crate::outcome::Category::Fatal => Self::Fatal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    Public,
    Internal,
    Sensitive,
    Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventFamily {
    Provider,
    Runtime,
    Monitor,
    Performance,
    Fact,
    Approval,
    Command,
    Scheduler,
    Policy,
    Catalog,
    Lease,
    Task,
    Application,
    Input,
    Capture,
    Recognition,
    Artifact,
    ResourceAuthoring,
    Client,
    State,
    Release,
    Agent,
    Ledger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventType {
    #[serde(rename = "provider.startup_observed")]
    ProviderStartupObserved,
    #[serde(rename = "runtime.started")]
    RuntimeStarted,
    #[serde(rename = "runtime.takeover")]
    RuntimeTakeover,
    #[serde(rename = "runtime.failed")]
    RuntimeFailed,
    #[serde(rename = "runtime.lifecycle_observed")]
    RuntimeLifecycleObserved,
    #[serde(rename = "runtime.instance_bound")]
    RuntimeInstanceBound,
    #[serde(rename = "runtime.fact_recorded")]
    RuntimeFactRecorded,
    #[serde(rename = "runtime.fact_invalidated")]
    RuntimeFactInvalidated,
    #[serde(rename = "runtime.fact_snapshot")]
    RuntimeFactSnapshot,
    #[serde(rename = "monitor.probe_requested")]
    MonitorProbeRequested,
    #[serde(rename = "monitor.probe_started")]
    MonitorProbeStarted,
    #[serde(rename = "monitor.probe_completed")]
    MonitorProbeCompleted,
    #[serde(rename = "monitor.probe_failed")]
    MonitorProbeFailed,
    #[serde(rename = "monitor.recovery_admitted")]
    MonitorRecoveryAdmitted,
    #[serde(rename = "monitor.recovery_deferred")]
    MonitorRecoveryDeferred,
    #[serde(rename = "perf.pressure_started")]
    PerformancePressureStarted,
    #[serde(rename = "perf.pressure_ended")]
    PerformancePressureEnded,
    #[serde(rename = "perf.stutter_detected")]
    PerformanceStutterDetected,
    #[serde(rename = "perf.summary")]
    PerformanceSummary,
    #[serde(rename = "perf.monitor_degraded")]
    PerformanceMonitorDegraded,
    #[serde(rename = "perf.monitor_recovered")]
    PerformanceMonitorRecovered,
    #[serde(rename = "perf.balance_changed")]
    PerformanceBalanceChanged,
    /// Workflow #385 (register P1): a pacing stage transition (`perf_stage_changed`).
    #[serde(rename = "perf.pacing_changed")]
    PerformancePacingChanged,
    /// Workflow #385 (register P2): dispatch paused or resumed by its share.
    #[serde(rename = "perf.dispatch_share_changed")]
    PerformanceDispatchShareChanged,
    /// Workflow #385 (register P3): a policy run held or resumed at its pace checkpoint.
    #[serde(rename = "perf.run_hold")]
    PerformanceRunHold,
    #[serde(rename = "fact.published")]
    FactPublished,
    #[serde(rename = "fact.invalidated")]
    FactInvalidated,
    #[serde(rename = "approval.decision")]
    ApprovalDecision,
    #[serde(rename = "command.received")]
    CommandReceived,
    #[serde(rename = "command.validated")]
    CommandValidated,
    #[serde(rename = "command.rejected")]
    CommandRejected,
    #[serde(rename = "scheduler.admitted")]
    SchedulerAdmitted,
    #[serde(rename = "scheduler.queued")]
    SchedulerQueued,
    #[serde(rename = "scheduler.denied")]
    SchedulerDenied,
    #[serde(rename = "scheduler.preempted")]
    SchedulerPreempted,
    #[serde(rename = "policy.dispatch_intent")]
    PolicyDispatchIntent,
    #[serde(rename = "policy.dispatch_admitted")]
    PolicyDispatchAdmitted,
    #[serde(rename = "policy.dispatch_rejected")]
    PolicyDispatchRejected,
    #[serde(rename = "policy.dispatch_completed")]
    PolicyDispatchCompleted,
    #[serde(rename = "policy.execution_recorded")]
    PolicyExecutionRecorded,
    #[serde(rename = "policy.planning_signal_observed")]
    PolicyPlanningSignalObserved,
    /// Workflow #383 (register L7): one dispatch pair's complete decision memory.
    #[serde(rename = "policy.control_state_recorded")]
    PolicyControlStateRecorded,
    /// Workflow #383 (register L14): one (instance, activity profile)'s activity state.
    #[serde(rename = "policy.activity_state_recorded")]
    PolicyActivityStateRecorded,
    /// Workflow #384 (register D1): one fact-refresh transition.
    #[serde(rename = "policy.fact_refresh_transition")]
    PolicyFactRefreshTransition,
    /// Workflow 114-A (register §1.236, ledger revision 5): one record of an alias's change-only
    /// history of why its candidates did not run. In no view's type list.
    #[serde(rename = "policy.not_run_changed")]
    PolicyNotRunChanged,
    #[serde(rename = "catalog.transition_intent")]
    CatalogTransitionIntent,
    #[serde(rename = "catalog.activated")]
    CatalogActivated,
    #[serde(rename = "catalog.rolled_back")]
    CatalogRolledBack,
    #[serde(rename = "catalog.transition_failed")]
    CatalogTransitionFailed,
    #[serde(rename = "lease.requested")]
    LeaseRequested,
    #[serde(rename = "lease.granted")]
    LeaseGranted,
    #[serde(rename = "lease.transferred")]
    LeaseTransferred,
    #[serde(rename = "lease.renewed")]
    LeaseRenewed,
    #[serde(rename = "lease.released")]
    LeaseReleased,
    #[serde(rename = "lease.expired")]
    LeaseExpired,
    #[serde(rename = "lease.transition_intent")]
    LeaseTransitionIntent,
    #[serde(rename = "lease.transition_failed")]
    LeaseTransitionFailed,
    #[serde(rename = "task.requested")]
    TaskRequested,
    #[serde(rename = "task.started")]
    TaskStarted,
    #[serde(rename = "task.step_started")]
    TaskStepStarted,
    #[serde(rename = "task.evidence_indexed")]
    TaskEvidenceIndexed,
    #[serde(rename = "task.geometry_observed")]
    TaskGeometryObserved,
    #[serde(rename = "task.recognition_started")]
    TaskRecognitionStarted,
    #[serde(rename = "task.recognition_completed")]
    TaskRecognitionCompleted,
    #[serde(rename = "task.entry_preflight")]
    TaskEntryPreflight,
    #[serde(rename = "task.selection_evaluated")]
    TaskSelectionEvaluated,
    #[serde(rename = "task.effect_intent")]
    TaskEffectIntent,
    #[serde(rename = "task.effect_completed")]
    TaskEffectCompleted,
    /// Ledger revision 4 (Workflow #411 B18, register §1.153 LR-3; writer BT-B18): a refusal
    /// marker showed after the step's effect completed, so the effect counts as not done.
    #[serde(rename = "task.effect_refused")]
    TaskEffectRefused,
    /// Ledger revision 4 (Workflow #411 B16 part 1, register §1.153 LR-7; writer BT-KEY): an
    /// operation reached its per-run cap.
    #[serde(rename = "task.operation_capped")]
    TaskOperationCapped,
    #[serde(rename = "task.step_finished")]
    TaskStepFinished,
    #[serde(rename = "task.completed")]
    TaskCompleted,
    #[serde(rename = "task.failed")]
    TaskFailed,
    #[serde(rename = "task.cancelled")]
    TaskCancelled,
    #[serde(rename = "task.terminal_intent")]
    TaskTerminalIntent,
    #[serde(rename = "task.terminal_commit_failed")]
    TaskTerminalCommitFailed,
    #[serde(rename = "task.terminal_rejected")]
    TaskTerminalRejected,
    #[serde(rename = "application.intent")]
    ApplicationIntent,
    #[serde(rename = "application.completed")]
    ApplicationCompleted,
    #[serde(rename = "application.failed")]
    ApplicationFailed,
    #[serde(rename = "input.intent")]
    InputIntent,
    #[serde(rename = "input.committed")]
    InputCommitted,
    #[serde(rename = "input.completed")]
    InputCompleted,
    #[serde(rename = "input.failed")]
    InputFailed,
    #[serde(rename = "capture.requested")]
    CaptureRequested,
    #[serde(rename = "capture.completed")]
    CaptureCompleted,
    #[serde(rename = "capture.failed")]
    CaptureFailed,
    #[serde(rename = "capture.pressure_changed")]
    CapturePressureChanged,
    #[serde(rename = "capture.dedup_window")]
    CaptureDedupWindow,
    #[serde(rename = "capture.policy_changed")]
    CapturePolicyChanged,
    #[serde(rename = "capture.summary_committed")]
    CaptureSummaryCommitted,
    #[serde(rename = "recognition.requested")]
    RecognitionRequested,
    #[serde(rename = "recognition.completed")]
    RecognitionCompleted,
    #[serde(rename = "recognition.failed")]
    RecognitionFailed,
    #[serde(rename = "artifact.pin_recorded")]
    ArtifactPinRecorded,
    #[serde(rename = "artifact.pin_released")]
    ArtifactPinReleased,
    #[serde(rename = "artifact.eviction_intent")]
    ArtifactEvictionIntent,
    #[serde(rename = "artifact.eviction_outcome")]
    ArtifactEvictionOutcome,
    #[serde(rename = "artifact.created")]
    ArtifactCreated,
    #[serde(rename = "artifact.verified")]
    ArtifactVerified,
    #[serde(rename = "artifact.store_failed")]
    ArtifactStoreFailed,
    #[serde(rename = "artifact.verification_failed")]
    ArtifactVerificationFailed,
    #[serde(rename = "artifact.export_completed")]
    ArtifactExportCompleted,
    #[serde(rename = "artifact.export_failed")]
    ArtifactExportFailed,
    #[serde(rename = "resource.authoring_started")]
    ResourceAuthoringStarted,
    #[serde(rename = "resource.draft_built")]
    ResourceDraftBuilt,
    #[serde(rename = "resource.validation_completed")]
    ResourceValidationCompleted,
    #[serde(rename = "resource.promote_intent")]
    ResourcePromoteIntent,
    #[serde(rename = "resource.promoted")]
    ResourcePromoted,
    #[serde(rename = "resource.promote_failed")]
    ResourcePromoteFailed,
    #[serde(rename = "ui.action")]
    UiAction,
    #[serde(rename = "client.action")]
    ClientAction,
    #[serde(rename = "cli.command")]
    CliCommand,
    #[serde(rename = "lab.request")]
    LabRequest,
    #[serde(rename = "governance.identity_declared")]
    GovernanceIdentityDeclared,
    #[serde(rename = "state.migrated")]
    StateMigrated,
    #[serde(rename = "release.staged")]
    ReleaseStaged,
    #[serde(rename = "release.transition_intent")]
    ReleaseTransitionIntent,
    #[serde(rename = "release.activated")]
    ReleaseActivated,
    #[serde(rename = "release.rolled_back")]
    ReleaseRolledBack,
    #[serde(rename = "release.transition_failed")]
    ReleaseTransitionFailed,
    #[serde(rename = "agent.wake_requested")]
    AgentWakeRequested,
    #[serde(rename = "agent.session_started")]
    AgentSessionStarted,
    #[serde(rename = "agent.session_resumed")]
    AgentSessionResumed,
    #[serde(rename = "agent.response_recorded")]
    AgentResponseRecorded,
    #[serde(rename = "agent.session_completed")]
    AgentSessionCompleted,
    #[serde(rename = "agent.session_escalated")]
    AgentSessionEscalated,
    /// Workflow #383 (register L8): one wake obligation.
    #[serde(rename = "agent.wake_obligation_recorded")]
    AgentWakeObligationRecorded,
    #[serde(rename = "ledger.recovered")]
    LedgerRecovered,
    /// Workflow #383 (register L1): records the ledger knows it does not hold.
    #[serde(rename = "ledger.gap_recorded")]
    LedgerGapRecorded,
    /// Workflow #383 (register L2): a probe finding.
    #[serde(rename = "ledger.health_observed")]
    LedgerHealthObserved,
    /// Workflow #383 (register L3): a ledger dump was imported.
    #[serde(rename = "ledger.dump_imported")]
    LedgerDumpImported,
    #[serde(rename = "signature.registered")]
    SignatureRegistered,
    #[serde(rename = "signature.matched")]
    SignatureMatched,
    #[serde(rename = "signature.retired")]
    SignatureRetired,
}

impl EventType {
    /// The category of this event type in the catalog this build embeds (vocabulary
    /// `event_type`): the severity of a record that carries no outcome. The catalog is
    /// embedded at build time and the guard (G7) keeps every token's category in it, so a
    /// missing token or an unreadable catalog is a build defect: it panics, naming the token,
    /// and never reads as another category (Workflow #378 A3, acceptance CL-L3).
    pub fn category(self) -> crate::outcome::Category {
        event_type_category(self).unwrap_or_else(|| {
            panic!(
                "the embedded outcome catalog gives the event type {} no category",
                serde_json::to_value(self)
                    .map_or_else(|_| format!("{self:?}"), |token| token.to_string())
            )
        })
    }

    pub fn family(self) -> EventFamily {
        match self {
            Self::ProviderStartupObserved => EventFamily::Provider,
            Self::RuntimeStarted
            | Self::RuntimeTakeover
            | Self::RuntimeFailed
            | Self::RuntimeLifecycleObserved
            | Self::RuntimeInstanceBound
            | Self::RuntimeFactRecorded
            | Self::RuntimeFactInvalidated
            | Self::RuntimeFactSnapshot => EventFamily::Runtime,
            Self::MonitorProbeRequested
            | Self::MonitorProbeStarted
            | Self::MonitorProbeCompleted
            | Self::MonitorProbeFailed
            | Self::MonitorRecoveryAdmitted
            | Self::MonitorRecoveryDeferred => EventFamily::Monitor,
            Self::PerformancePressureStarted
            | Self::PerformancePressureEnded
            | Self::PerformanceStutterDetected
            | Self::PerformanceSummary
            | Self::PerformanceMonitorDegraded
            | Self::PerformanceMonitorRecovered
            | Self::PerformanceBalanceChanged
            | Self::PerformancePacingChanged
            | Self::PerformanceDispatchShareChanged
            | Self::PerformanceRunHold => EventFamily::Performance,
            Self::FactPublished | Self::FactInvalidated => EventFamily::Fact,
            Self::ApprovalDecision => EventFamily::Approval,
            Self::CommandReceived | Self::CommandValidated | Self::CommandRejected => {
                EventFamily::Command
            }
            Self::SchedulerAdmitted
            | Self::SchedulerQueued
            | Self::SchedulerDenied
            | Self::SchedulerPreempted => EventFamily::Scheduler,
            Self::PolicyDispatchIntent
            | Self::PolicyDispatchAdmitted
            | Self::PolicyDispatchRejected
            | Self::PolicyDispatchCompleted
            | Self::PolicyExecutionRecorded
            | Self::PolicyPlanningSignalObserved
            | Self::PolicyControlStateRecorded
            | Self::PolicyActivityStateRecorded
            | Self::PolicyFactRefreshTransition
            | Self::PolicyNotRunChanged => EventFamily::Policy,
            Self::CatalogTransitionIntent
            | Self::CatalogActivated
            | Self::CatalogRolledBack
            | Self::CatalogTransitionFailed => EventFamily::Catalog,
            Self::LeaseRequested
            | Self::LeaseGranted
            | Self::LeaseTransferred
            | Self::LeaseRenewed
            | Self::LeaseReleased
            | Self::LeaseExpired
            | Self::LeaseTransitionIntent
            | Self::LeaseTransitionFailed => EventFamily::Lease,
            Self::TaskRequested
            | Self::TaskStarted
            | Self::TaskStepStarted
            | Self::TaskEvidenceIndexed
            | Self::TaskGeometryObserved
            | Self::TaskRecognitionStarted
            | Self::TaskRecognitionCompleted
            | Self::TaskEntryPreflight
            | Self::TaskSelectionEvaluated
            | Self::TaskEffectIntent
            | Self::TaskEffectCompleted
            | Self::TaskEffectRefused
            | Self::TaskOperationCapped
            | Self::TaskStepFinished
            | Self::TaskCompleted
            | Self::TaskFailed
            | Self::TaskCancelled
            | Self::TaskTerminalIntent
            | Self::TaskTerminalCommitFailed
            | Self::TaskTerminalRejected => EventFamily::Task,
            Self::ApplicationIntent | Self::ApplicationCompleted | Self::ApplicationFailed => {
                EventFamily::Application
            }
            Self::InputIntent | Self::InputCommitted | Self::InputCompleted | Self::InputFailed => {
                EventFamily::Input
            }
            Self::CaptureRequested
            | Self::CaptureCompleted
            | Self::CaptureFailed
            | Self::CapturePressureChanged
            | Self::CaptureDedupWindow
            | Self::CapturePolicyChanged
            | Self::CaptureSummaryCommitted => EventFamily::Capture,
            Self::RecognitionRequested | Self::RecognitionCompleted | Self::RecognitionFailed => {
                EventFamily::Recognition
            }
            Self::ArtifactPinRecorded
            | Self::ArtifactPinReleased
            | Self::ArtifactEvictionIntent
            | Self::ArtifactEvictionOutcome
            | Self::ArtifactCreated
            | Self::ArtifactVerified
            | Self::ArtifactStoreFailed
            | Self::ArtifactVerificationFailed
            | Self::ArtifactExportCompleted
            | Self::ArtifactExportFailed => EventFamily::Artifact,
            Self::ResourceAuthoringStarted
            | Self::ResourceDraftBuilt
            | Self::ResourceValidationCompleted
            | Self::ResourcePromoteIntent
            | Self::ResourcePromoted
            | Self::ResourcePromoteFailed => EventFamily::ResourceAuthoring,
            Self::UiAction
            | Self::ClientAction
            | Self::CliCommand
            | Self::LabRequest
            | Self::GovernanceIdentityDeclared => EventFamily::Client,
            Self::StateMigrated => EventFamily::State,
            Self::ReleaseStaged
            | Self::ReleaseTransitionIntent
            | Self::ReleaseActivated
            | Self::ReleaseRolledBack
            | Self::ReleaseTransitionFailed => EventFamily::Release,
            Self::AgentWakeRequested
            | Self::AgentSessionStarted
            | Self::AgentSessionResumed
            | Self::AgentResponseRecorded
            | Self::AgentSessionCompleted
            | Self::AgentSessionEscalated
            | Self::AgentWakeObligationRecorded => EventFamily::Agent,
            Self::LedgerRecovered
            | Self::LedgerGapRecorded
            | Self::LedgerHealthObserved
            | Self::LedgerDumpImported
            | Self::SignatureRegistered
            | Self::SignatureMatched
            | Self::SignatureRetired => EventFamily::Ledger,
        }
    }
}

/// The category the embedded catalog gives an event type token.
fn event_type_category(event_type: EventType) -> Option<crate::outcome::Category> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static CATEGORIES: OnceLock<HashMap<String, crate::outcome::Category>> = OnceLock::new();
    let categories = CATEGORIES.get_or_init(|| {
        let catalog = crate::outcome::catalog_json()
            .unwrap_or_else(|error| panic!("the embedded outcome catalog does not parse: {error}"));
        let tokens = catalog
            .pointer("/vocabularies/event_type/tokens")
            .and_then(serde_json::Value::as_object)
            .expect("the embedded outcome catalog lists the event_type vocabulary");
        tokens
            .iter()
            .filter_map(|(token, entry)| {
                let category = entry.get("category")?.clone();
                Some((token.clone(), serde_json::from_value(category).ok()?))
            })
            .collect()
    });
    let token = serde_json::to_value(event_type).ok()?;
    categories.get(token.as_str()?).copied()
}

/// An event type is a token of the catalog vocabulary `event_type` (Workflow #378 A2-P, M378
/// section 2.1): the value `event_type` names one, for example the type of a rejected
/// performance event.
impl crate::outcome::VocabularyToken for EventType {
    const VOCABULARY: &'static str = "event_type";

    /// The type's serde spelling, as the catalog this build embeds lists it. The guard (G7)
    /// keeps the vocabulary equal to the serde spellings, so a type the catalog does not list
    /// is a build defect: it panics, naming the type, as [`EventType::category`] does.
    fn token(self) -> &'static str {
        event_type_token(self).unwrap_or_else(|| {
            panic!("the embedded outcome catalog does not list the event type {self:?}")
        })
    }
}

/// The catalog token of an event type: the catalog's own `&'static` spelling whose serde
/// reading is the type.
fn event_type_token(event_type: EventType) -> Option<&'static str> {
    use std::sync::OnceLock;
    static TOKENS: OnceLock<Vec<(EventType, &'static str)>> = OnceLock::new();
    let tokens = TOKENS.get_or_init(|| {
        let catalog = crate::outcome::catalog_json()
            .unwrap_or_else(|error| panic!("the embedded outcome catalog does not parse: {error}"));
        catalog
            .pointer("/vocabularies/event_type/tokens")
            .and_then(serde_json::Value::as_object)
            .expect("the embedded outcome catalog lists the event_type vocabulary")
            .keys()
            .filter_map(|token| {
                let event_type =
                    serde_json::from_value::<EventType>(serde_json::Value::String(token.clone()))
                        .ok()?;
                Some((event_type, token.as_str()))
            })
            .collect()
    });
    tokens
        .iter()
        .find(|(listed, _)| *listed == event_type)
        .map(|(_, token)| *token)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventSource {
    Runtime,
    Scheduler,
    Device,
    Cli,
    Ui,
    Lab,
    System,
    Adapter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventActor {
    User,
    Runtime,
    Scheduler,
    Cli,
    Ui,
    Lab,
    Agent,
    System,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<LedgerView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_timestamp_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_timestamp_unix_ms: Option<u64>,
    pub from_sequence: Option<u64>,
    pub to_sequence: Option<u64>,
    pub event_type: Option<EventType>,
    /// Workflow #389 MCP-2: matches any listed event type, OR within the set and AND with every
    /// other condition; not together with `event_type`. An empty set is no constraint and leaves
    /// the serialized query unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub event_types: Vec<EventType>,
    /// Excludes every listed event type: AND with every other condition.
    /// An empty set is no constraint and leaves the serialized query unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_event_types: Vec<EventType>,
    /// Workflow #389 MCP-2: matches only a record that names this fact key, an instance fact's
    /// or a runtime fact's (`EventPayload::names_fact_key`); AND with every other condition.
    /// Absent, it is no constraint and leaves the serialized query unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact_key: Option<String>,
    pub minimum_severity: Option<EventSeverity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_severity: Option<EventSeverity>,
    pub source: Option<EventSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_module: Option<OriginModule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic_code: Option<DiagnosticCode>,
    pub instance_id: Option<InstanceId>,
    /// Matches any listed instance: OR within the set, AND with every other condition.
    /// An empty set is no constraint and leaves the serialized query unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instance_ids: Vec<InstanceId>,
    pub request_id: Option<RequestId>,
    pub correlation_id: Option<CorrelationId>,
    pub causation_id: Option<CausationId>,
    pub task_id: Option<TaskId>,
    pub run_id: Option<RunId>,
    pub lease_id: Option<LeaseId>,
    pub frame_id: Option<FrameId>,
    pub action_id: Option<ActionId>,
    pub recognition_id: Option<RecognitionId>,
    /// Workflow #512: matches only a record of a scheduled run whose policy task id (the `task_id`
    /// of the run's `policy.dispatch_intent`, the id `list_contained_runs` compares its
    /// `task_prefix` with) starts with this text, byte for byte: a record whose `run_id` link names
    /// such a run, the records a query by that `run_id` reads. A record of no run, or of a run
    /// dispatched by hand (it has no dispatch intent), never matches. AND with every other
    /// condition. Only with an instance condition (`instance_id` or a non-empty `instance_ids`),
    /// non-empty and at most [`MAX_EVENT_QUERY_POLICY_TASK_PREFIX_BYTES`] bytes. A view page
    /// evaluates it (the ledger's page selection, online and offline); a subscription does not
    /// take it. Absent, it is no constraint and leaves the serialized query unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_task_prefix: Option<String>,
}

/// Workflow #512: the longest `EventQuery::policy_task_prefix`, in bytes: the run list's
/// `task_prefix` bound (`MAX_QUERY_RUNS_TASK_PREFIX_BYTES`), which compares with the same id.
pub const MAX_EVENT_QUERY_POLICY_TASK_PREFIX_BYTES: usize = crate::MAX_QUERY_RUNS_TASK_PREFIX_BYTES;

const MAX_EXCLUDED_EVENT_TYPES: usize = 32;
/// Workflow #389 MCP-2 (MCP-0 command table v1.1 §4.2): the most types `event_types` lists.
const MAX_SELECTED_EVENT_TYPES: usize = 32;

impl EventQuery {
    pub fn validate(&self) -> Result<(), SanitizationError> {
        if self.instance_id.is_some() && !self.instance_ids.is_empty() {
            return Err(SanitizationError::new(
                SanitizationCode::InvalidEventQueryInstanceFilter,
                "query",
            ));
        }
        let excluded: &[EventType] = &self.exclude_event_types;
        let selected: &[EventType] = &self.event_types;
        let repeats = |types: &[EventType]| {
            types
                .iter()
                .enumerate()
                .any(|(index, event_type)| types[..index].contains(event_type))
        };
        if excluded.len() > MAX_EXCLUDED_EVENT_TYPES
            || self
                .event_type
                .is_some_and(|event_type| excluded.contains(&event_type))
            || repeats(excluded)
            // Workflow #389 MCP-2: the selected set is one type's alternative, at most 32 types,
            // each once, none of them excluded.
            || (self.event_type.is_some() && !selected.is_empty())
            || selected.len() > MAX_SELECTED_EVENT_TYPES
            || repeats(selected)
            || selected
                .iter()
                .any(|event_type| excluded.contains(event_type))
        {
            return Err(SanitizationError::new(
                SanitizationCode::InvalidEventQueryEventTypeFilter,
                "query",
            ));
        }
        // Workflow #389 MCP-2: a fact key by the rule of an instance fact or of a runtime fact.
        if let Some(key) = &self.fact_key
            && crate::fact::validate_fact_key(key).is_err()
            && crate::runtime_fact::validate_runtime_fact_key(key).is_err()
        {
            return Err(SanitizationError::new(
                SanitizationCode::InvalidEventQueryFactKeyFilter,
                "query",
            ));
        }
        // Workflow #512: a policy task prefix is non-empty and within its bound.
        if self.policy_task_prefix.as_ref().is_some_and(|prefix| {
            prefix.is_empty() || prefix.len() > MAX_EVENT_QUERY_POLICY_TASK_PREFIX_BYTES
        }) {
            return Err(SanitizationError::new(
                SanitizationCode::InvalidEventQueryPolicyTaskPrefixFilter,
                "policy_task_prefix",
            ));
        }
        if self
            .from_timestamp_unix_ms
            .zip(self.to_timestamp_unix_ms)
            .is_some_and(|(from, to)| from > to)
            || self
                .minimum_severity
                .zip(self.maximum_severity)
                .is_some_and(|(minimum, maximum)| minimum > maximum)
        {
            return Err(SanitizationError::new(
                RuntimeContractCode::InvalidEventQueryBounds,
                "query",
            ));
        }
        // Workflow #512: a policy task prefix reads the runs of the instances the query names; it
        // is checked last, so a query refused here keeps every other rule (a caller that adds the
        // instance later, as the Lab resolves its selector, reads the field).
        if self.policy_task_prefix.is_some()
            && self.instance_id.is_none()
            && self.instance_ids.is_empty()
        {
            return Err(SanitizationError::new(
                SanitizationCode::InvalidEventQueryPolicyTaskPrefixFilter,
                EVENT_QUERY_POLICY_TASK_PREFIX_INSTANCE_RULE,
            ));
        }
        Ok(())
    }
}

/// Workflow #512: the field of the refusal of a policy task prefix without an instance condition
/// (`SanitizationError::field`), the last rule `EventQuery::validate` checks.
pub const EVENT_QUERY_POLICY_TASK_PREFIX_INSTANCE_RULE: &str = "policy_task_prefix_instance";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubscriptionCursor {
    pub after_sequence: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionProfile {
    Cli,
    Ui,
    Lab,
    Concise,
    Normal,
    Verbose,
    Forensic,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectedEvent {
    pub schema_version: String,
    pub sequence: u64,
    pub event_id: EventId,
    pub timestamp_unix_ms: u64,
    pub event_type: EventType,
    pub severity: EventSeverity,
    pub sensitivity: Sensitivity,
    pub origin: EventOrigin,
    pub links: EventLinks,
    pub payload_schema: String,
    pub payload: ProjectionPayload,
    pub artifacts: Vec<ProjectedArtifactReference>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifact_evictions: Vec<ArtifactEvictionObservation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<LedgerView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizationError {
    code: crate::outcome::Code,
    field: &'static str,
    /// Since 0.12.200: the recognised target a recognition record is refused for, when it is
    /// refused for one.
    refused_target: Option<Box<RefusedTarget>>,
}

/// Since 0.12.200: the recognised target `invalid_task_recognition_targets` refuses a recognition
/// record for, as the record gives it: its id (absent when no result value holds it: an empty one,
/// one too long), its region when it has one, and the frame's size, in the frame's pixels. No text
/// that was read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RefusedTarget {
    target_id: Option<String>,
    region: Option<crate::page_projection::Rect>,
    frame_width: u32,
    frame_height: u32,
}

impl SanitizationError {
    pub(crate) fn new(code: impl Into<crate::outcome::Code>, field: &'static str) -> Self {
        Self {
            code: code.into(),
            field,
            refused_target: None,
        }
    }

    /// Since 0.12.200: the refusal of a recognition record at `field` for its target `target` on a
    /// frame of `frame` size (width, height).
    fn recognition_target(
        field: &'static str,
        target: &RecognizedTarget,
        (frame_width, frame_height): (u32, u32),
    ) -> Self {
        use crate::outcome::{KeyKind, key_text_fits};
        let named = !target.target_id.is_empty() && key_text_fits(KeyKind::Id, &target.target_id);
        Self {
            refused_target: Some(Box::new(RefusedTarget {
                target_id: named.then(|| target.target_id.clone()),
                region: target.region,
                frame_width,
                frame_height,
            })),
            ..Self::new(SanitizationCode::InvalidTaskRecognitionTargets, field)
        }
    }

    /// Since 0.12.200: whether the refusal has values beside its code ([`Self::with_values`]).
    pub const fn has_values(&self) -> bool {
        self.refused_target.is_some()
    }

    /// Since 0.12.200: `outcome`, an outcome of this refusal's code, with the values the refusal has
    /// beside it: for a recognition record refused for one of its targets, that target's id
    /// (`target_id`), its region (`box_x`, `box_y`, `box_width`, `box_height`) and the frame's size
    /// (`frame_width`, `frame_height`). Unchanged for every other refusal.
    pub fn with_values(&self, outcome: crate::outcome::Outcome) -> crate::outcome::Outcome {
        let Some(refused) = self.refused_target.as_deref() else {
            return outcome;
        };
        let outcome = outcome
            .frame_width(refused.frame_width)
            .frame_height(refused.frame_height);
        let outcome = match &refused.target_id {
            Some(target_id) => outcome.target_id(target_id.as_str()),
            None => outcome,
        };
        match refused.region {
            Some(region) => outcome
                .box_x(region.x)
                .box_y(region.y)
                .box_width(region.width)
                .box_height(region.height),
            None => outcome,
        }
    }

    pub fn code(&self) -> crate::outcome::Code {
        self.code
    }

    /// The refused field or rule, e.g. `pin_release_order`.
    pub const fn field(&self) -> &'static str {
        self.field
    }

    pub fn fingerprinter_failure() -> Self {
        Self::new(SanitizationCode::FingerprinterFailed, "fingerprinter")
    }
}

impl fmt::Display for SanitizationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "event sanitization failed with {} at {}",
            self.code, self.field
        )
    }
}

impl Error for SanitizationError {}

#[cfg(test)]
#[path = "event/v2_tests.rs"]
mod tests;

// #411 B37 (A35-S1, contract key K29): a scheduling outcome mapping's `busy` member and its rules.
#[cfg(test)]
#[path = "event/gate_411_b37.rs"]
mod gate_411_b37;

// Workflow #482 K1-S2: a scheduling outcome mapping's `uncertain` member and its rules.
#[cfg(test)]
#[path = "event/gate_482_k1s2.rs"]
mod gate_482_k1s2;

// Workflow #512: the event query's `policy_task_prefix`, its rule and its serialization.
#[cfg(test)]
#[path = "event/gate_512.rs"]
mod gate_512;

// LIFECYCLE-PHASE (`runtime-client` 26): the page request member `with_lifecycle_phase`, a runtime
// lifecycle record's public phase and its open words.
#[cfg(test)]
#[path = "event/gate_rc26_lifecycle.rs"]
mod gate_rc26_lifecycle;

// Ledger revision 19: the members `color_share` and `color_compare` of a task-diagnostic target row.
#[cfg(test)]
#[path = "event/gate_color_evidence.rs"]
mod gate_color_evidence;
