// SPDX-License-Identifier: AGPL-3.0-only

use crate::approval::ApprovalProjection;
use crate::catalog_plan::{CatalogTransitionPlan, CatalogTransitionRequest};
use crate::codes::{HostCode, HostLocation};
use crate::events::RuntimeEvents;
use crate::fact_store::{
    InstanceFactStore, POLICY_INSTANCE_AVAILABLE_KEY, POLICY_INSTANCE_CAPABILITIES_KEY,
    POLICY_INSTANCE_OPERATION_FIELD, POLICY_INSTANCE_PREFERRED_TASKS_KEY,
    POLICY_INSTANCE_TASK_FIELD,
};
use crate::ipc::DEFAULT_RUNTIME_MAX_FRAME_BYTES;
use crate::monitor::{DueMonitorProbe, MonitorRegistry, MonitorUpdate};
use crate::owner::{OwnerGuard, OwnerStartup};
use crate::performance::{
    PerformanceMonitor, PerformanceSemanticEvent, PerformanceTick, PipelineEventObservation,
};
use crate::performance_control::{PerformanceBalanceController, PerformanceDispatchGate};
use crate::policy_host::{
    CompletedPolicyRunIdentity, FactRefreshContext, LoadedCatalog, PolicyEvaluationContext,
    PolicyExecutionPreparation, PolicyHost, PolicyOutcomeKeySnapshot,
};
use crate::proposal::prepare_proposal;
use crate::state_root_installation;
use crate::strategy::{StrategicPlanPreparation, build_strategy_proposal};
use crate::tagged_state::TaggedStart;
use crate::time::{RuntimeClock, RuntimeClockSample, SystemRuntimeClock, unix_ms_now};
use crate::{
    CatalogGeneration, FatalState, MaintenanceLedgerQuery, PerformanceControlConfig,
    PerformanceControlDirective, PerformanceMonitorConfig, PipelinePerformanceSignal,
    PolicyAdmissionContext, PolicyCadence, PolicyCycle, PolicyDispatchAdmission,
    PolicyExecutionInput, PolicyRunContext, PolicyTrigger, ProcedureManifest,
    RuntimeDaemonReporter, RuntimeHostError, RuntimeHostResult,
};
use actingcommand_artifact_store::{
    ArtifactEventSink, ArtifactStore, ArtifactStoreError, ArtifactStoreResult,
    ArtifactWriteContext, ArtifactWriteRequest, CapturePipeline, CapturePipelineConfig,
    CapturePipelineCounts, CapturePipelineSummary, EvidenceExportDocuments, EvidenceExportIdentity,
    EvidenceExportRequest, EvidenceExporter, EvidenceJsonDocument, EvidencePackage,
    FrameStoreFrameInput, PackageVerification, PersistedFrameEvidence, PinnedFrameEvidence,
    PreparedArtifact, RecognitionState, build_capture_pipeline_summary, capture_summary_record,
    read_projected_verified,
};
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::outcome::{Code, Location, Outcome};
use actingcommand_contract::{
    ActionId, ApplicationLifecycleAction, ApplicationPayload, ApplicationPayloadDraft,
    ApprovalDecisionRecord, ApprovalPayload, ApprovalPayloadDraft, ArtifactIssuePolicy,
    ArtifactKind, ArtifactLinksDraft, ArtifactProducer, ArtifactRedactionState, ArtifactReference,
    AuditInput, AuthoritativeSchedulingOutcome, CapturePayload, CapturePayloadDraft,
    CaptureSequence, CaptureSequenceSpec, CatalogPayloadDraft, CatalogPromotionAuthorization,
    CatalogProposal, CatalogTransitionEventData, ClientActionRecord, ClientPayload,
    ClientPayloadDraft, CommandPayloadDraft, ContainedTaskCancellationReason,
    ContainedTaskCancellationStatus, ContainedTaskLeaseTerminal, ContainedTaskRecoveryBinding,
    ContainedTaskRequest, CorrelationId, DiagnosticCode, DiagnosticDetailDraft,
    EFFECTIVE_CONFIGURATION_SCHEMA, EffectDisposition, EffectiveCaptureSelection,
    EffectiveConfigurationFacts, EffectiveConfigurationRecord, EffectiveInputSelection,
    EffectiveMumuInstallation, EventAction, EventActor, EventDraft, EventId, EventLinksDraft,
    EventPayload, EventQuery, EventSeverity, EventSource, EventType, FactContent, FactPayloadDraft,
    FactRecord, FactScalar, FactScope, FactValue as ContractFactValue, FencedWrite, FrameId,
    InputAction, InputExecutionPlanEvent, InputExecutionPlanRecord, InputPayload,
    InputPayloadDraft, InstanceBindingSource, InstanceFactContext, InstanceFactSnapshot,
    InstanceId, IssuedActionId, IssuedFrameId, IssuedMonitorProbe, IssuedReadOnlyCaptureCapability,
    IssuedRecognitionId, IssuedRunId, IssuedTaskId, LeaseId, LeasePayloadDraft, LeaseQueuePolicy,
    LeaseToken, MAX_EFFECTIVE_CONFIGURATION_BYTES, MAX_RUNTIME_FACTS, MonitorPayloadDraft,
    MonitorRecoveryCoordinationReason, ObservedMicroseconds, OriginModule,
    OwnerResourceDisposition, PackageDebugLayout, PackageDebugRequest, PackageDebugSummary,
    PerformanceContext, PinnedFrameReason, PolicyDispatchEventData, PolicyExecutionEventData,
    PolicyExecutionOutcome, PolicyFailureClass, PolicyPayload, PolicyPayloadDraft,
    PolicyPlanningSignalEventData, ProjectDecisionPageRequest, ProjectInterfaceRequest,
    ProjectedArtifactReference, ProjectionPayload, ProposalClass, ProposalPromotion,
    RUNTIME_INFO_FILE, ReadonlyObservation, RecognitionPayloadDraft, RecognitionVerdict,
    ReleasePayload, ReleasePayloadDraft, ReleaseTransitionKind, RequestId, ResourceAuthoringEvent,
    ResourceAuthoringPayloadDraft, ResourceAuthoringPhase, ResourceQuiescence, RetentionClass,
    RunId, RuntimeCaptureBackend, RuntimeConfigManifest, RuntimeContractError,
    RuntimeControlPlaneStatus, RuntimeDebugEvent, RuntimeDebugOperation, RuntimeDebugPhase,
    RuntimeErrorCode, RuntimeErrorProjection, RuntimeEventBatch, RuntimeEventQueryPageRequest,
    RuntimeEvidenceExportRequest, RuntimeEvidenceExportSummary, RuntimeEvidenceScreenshotCounts,
    RuntimeFactInvalidation, RuntimeFactInvalidationReason, RuntimeFactRecord, RuntimeFactScope,
    RuntimeFactSnapshot, RuntimeForwardProjectionRequest, RuntimeInfo, RuntimeInstanceStatus,
    RuntimeLifecyclePhase, RuntimeMaintenanceQuery, RuntimeMonitorPolicy, RuntimeOperation,
    RuntimePayload, RuntimePayloadDraft, RuntimePlanningDocument, RuntimePlanningDocumentKind,
    RuntimePolicyInputIdentity, RuntimeReceipt, RuntimeReceiptState, RuntimeReleaseSet,
    RuntimeRequest, RuntimeResult, RuntimeStrategicPlanResult, RuntimeSubscriptionRequest,
    SchedulerPayloadDraft, SchedulingDisposition, SchedulingEffectEvidence,
    SchedulingOutcomeDeclaration, SchedulingOutcomeIdentity, SchedulingOutcomeProjection,
    StartupPackageDisposition, TaskEntryRecognitionPhase, TaskEntryTargetDisposition, TaskId,
    TaskOutcome, TaskPayload, TaskPayloadDraft, TaskSemanticFact, TaskTimingBoundary,
    TaskTimingObservationState, TaskTimingResult, TerminalEvent, TimingObservationIssue,
    ValidatedRuntimeRequest,
};
use actingcommand_device::{CaptureBackendName, DeviceCloseAuthority, Frame, SegmentedSwipeEvent};
use actingcommand_execution_kernel::ExecutionKernelError;
use actingcommand_execution_kernel::{
    ContainedTaskEvaluationTiming, ContainedTaskOutcome, ContainedTaskRunError,
    ContainedTaskRuntime, ContainedTaskRuntimeErrorClass, ContainedTaskTimingContext,
    ContainedTaskTrace, DiscoveredInstanceBinding, ExecutionBackendProvenance,
    ExecutionBackendProvider, ExecutionKernel, PostAdmissionOcrObservation, PreparedContainedTask,
    PreparedInputAction, RecognitionVisionProvider, ResolvedAdbEndpoint, ResolvedInstanceEndpoint,
    StabilityComparisonResult, StabilityTerminalReason, StabilityTerminationDeclaration,
    decide_monitor, page_anchor_matches,
};
use actingcommand_execution_kernel::{InputFrameContext, ObservedFrame};
use actingcommand_ledger::critical::{
    CatalogTransitionTarget, CriticalActionReport, CriticalEventPlan, CriticalExecutionError,
    CriticalOperation, DefiniteEffectDisposition, EventAppender, LeaseTransitionTarget,
    ReleaseTransitionTarget, execute_critical,
};
use actingcommand_ledger::{GlobalLedger, PersistedEvent, project_subscription_event};
use actingcommand_pack_containment::{
    Containment, InstanceId as ContainmentInstanceId, PackageLayout,
};
use actingcommand_policy::{
    CatalogSources, DecisionReason, DecisionReasonChain, DispatchIntent, EvaluationFacts,
    EvaluationResources, EvaluationTime, FactValue as PolicyFactValue, ForwardProjection,
    ForwardProjectionConfig, InstanceSnapshot, MaintenanceAssessment, MaintenanceTrendPolicy,
    ObservedOutcome, StrategicBand, StrategicEvidencePointer, StrategicProjection, StrategicReport,
    project_forward_with_readings, project_strategic_report,
};
use actingcommand_runtime_state::{ReleaseArtifactSources, RuntimeStateStore};
use actingcommand_scheduler::facts::{RuntimeFactChange, RuntimeFactError, RuntimeFactStore};
use actingcommand_scheduler::{
    CancelledQueuedLease, ClaimGate, ClaimKind, ClaimRequest, ConnectionId, LeasePreparation,
    LeaseReleaseReason, LeaseTransferReason, PreparedLeaseTransfer, QueueAdmissionDecision,
    QueueLeaseRequest, QueuePoll, QueuedLease, SchedulerConfig, SchedulerError, SeedScheduler,
    TransferPreparation,
};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, TryLockError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const DEFAULT_RUNTIME_IO_TIMEOUT: Duration = Duration::from_secs(5);
const LEASE_SWEEP_INTERVAL: Duration = Duration::from_millis(50);
const ACCEPT_IDLE_INTERVAL: Duration = Duration::from_millis(20);
const MAX_REQUEST_CACHE_ENTRIES: usize = 4096;
const MAX_TRUSTED_POLICY_DISPATCHES: usize = 16_384;
const MAX_AUTHORITATIVE_POLICY_OUTCOMES: usize = 16_384;
const POLICY_CONNECTION_VALUE: u64 = u64::MAX;
const RESOURCE_CLOSE_CONNECTION_VALUE: u64 = u64::MAX - 1;
/// Synthesized connection of the host's own startup-package scheduling thread (#316-B3).
const STARTUP_PACKAGE_CONNECTION_VALUE: u64 = u64::MAX - 2;
/// Fixed connection of the dedicated preparation lease (Workflow #317 sc3).
const CONNECTION_PREPARATION_CONNECTION_VALUE: u64 = u64::MAX - 3;

// Since 0.12.197: the watch of the adb gate the Runtime keeps, which tells it its rules and records what
// it did and refused.
mod adb_gate;
// Workflow #432 AGT-1b: the worker of the Runtime's messages to registered channels.
mod agent_wake;
// Workflow #432 AGT-2: the records the tap's tests commit.
#[cfg(test)]
pub(crate) use agent_wake::WakeRecordForTest;
// UPD-1: the host's writes of `health.application.update_required`.
mod application_update;
mod backend_open;
// #402 HS-2 (register §1.270): an instance's backend switch, and the start's restore of the
// switched backends into the registry.
mod backend_switch;
// Workflow #386 SR-4a3: complete silence at the host's own entries, read from the blackouts.
mod blackout_silence;
// #428 SCHED-C1d (register §1.299 SC1-11): the capped episodes kept across a start as the tagged
// program fact `host.capped_episodes`.
mod capped_episodes;
#[cfg(test)]
pub(crate) use capped_episodes::CAPPED_EPISODES_STORE_REFUSED_FOR_TEST;
// Workflow #531: what captures measured of their own parts, summed up: one record a run, and at most
// one a minute for each purpose of the captures of no run.
mod capture_timing;
#[cfg(test)]
pub(crate) use capture_timing::CaptureTimings;
// Workflow #411 B41: the resting pages and package entries the chain handover reads.
mod chain_handover;
pub(crate) use chain_handover::chain_entry_holds_page;
mod client_events;
mod contained_task;
mod device_diagnostic;
mod display_calibration;
// Workflow #437 MAPP-1b: the host's half of a device group: its members, its holder, the waits
// of its members and the refusals of device-level actions.
mod device_group;
// Workflow #513: the applications of one phone changed while the Runtime runs, when the device is free
// for it and what the members keep.
mod device_membership;
#[cfg(test)]
pub(crate) use device_membership::MembershipPoint;
// Workflow #398 RD-2: the wired device link of the handsets, its wait and restore.
mod device_link;
// Workflow #398 RD-5b: the device state of the handsets, its holds and the start gate.
mod device_state;
// Workflow #369 S6c: the configured emulator start at daemon start, one claim per instance.
mod emulator_autostart;
pub use emulator_autostart::EmulatorAutostartReports;
// Workflow #511 HOSTDESK-2: where the emulator host program runs, at a decision to start an
// emulator: a danger state holds an automatic start and refuses a person's.
mod emulator_host;
// FGBG-1 (`runtime-client` [18, 25]): the latest read of where the emulator host program runs,
// kept in memory, and the move the setting asks for while it is not met, shown in the status.
mod emulator_host_move;
mod emulator_instance;
// Since 0.12.200: whether the emulator under an instance's number is still the instance's, by its name.
mod emulator_name;
// #503 MEM-R (register §1.561): below the start gate's reserve, the Runtime stops an emulator that
// runs nothing, one at a time, and says so.
mod emulator_relief;
// Since 0.12.205: a status that denies Android for a launch error while the start finished: ADB decides.
mod emulator_status;
// emu-watch (Alice's ruling 35): the Runtime polls its emulators and starts a configured one it
// finds stopped, within a bound.
mod emulator_watch;
mod evidence_export;
mod facts;
// Workflow #285 R5: `reclaim-undo` tells the facts a Runtime publishes of its own instances by these.
pub(crate) use facts::POLICY_INSTANCE_FACT_DETECTORS;
// IDLE-1 (Alice's ruling 41): the idle action of an instance with no task soon, and its wake.
mod idle;
// #479 APP-SYS: the one read of the application a game's table declares for an instance's system.
#[cfg(test)]
pub(crate) use idle::{DeclaredApplicationMiss, declared_application_id};
// Workflow #526 rest here: what a test has a move of a device meet on the way.
#[cfg(test)]
pub(crate) use idle::MoveMeetsForTest;
// ISO-M (#419): the failure scope core, the closed Global list and `contain_failure`.
pub(crate) mod failure_scope;
mod failure_settlement;
// What the host does with the application in front, beside the reads of `switch.rs`, `idle.rs` and
// `foreground_view.rs` (until 0.12.185 the foreground gate of every input).
mod foreground;
mod frame_retention;
mod governance;
mod host_claims;
mod input;
mod installation;
// Workflow #503 SD-1 (register §1.525): the one order of what refuses a shutdown request and the
// settling window's bound and retry, which its gate reads.
#[cfg(test)]
pub(crate) use installation::{
    SHUTDOWN_SETTLING_LIMIT_MS, SHUTDOWN_SETTLING_RETRY_AFTER_MS, SHUTDOWN_SETTLING_WINDOW_MS,
    ShutdownBusy, shutdown_busy,
};
// Workflow #429 R-0b: what each instance does now (`RuntimeInstanceStatus.activity`, memory only).
mod instance_activity;
// Workflow #513 B1-1b: the apply of an `ApplyInstanceChange` that adds one instance.
mod instance_add;
#[cfg(test)]
pub(crate) use instance_add::ApplyStep;
#[cfg(test)]
pub(crate) use instance_table::InstanceStateSummary;
// Workflow #513 B1-1a: `ApplyInstanceChange`, the dry run of a change of one instance's entry.
mod instance_change;
pub use instance_change::{
    AddedInstance, AppliedConfiguration, AppliedGroupBinding, DeferredInstanceRegistration,
    DiscoveredPlace, InstanceChangeRefusal, InstanceReassembler, ReassembledCandidate,
};
mod instance_discovery;
// Workflow #513 B1-4: the apply of an `ApplyInstanceChange` that changes one instance's entry.
mod instance_edit;
// Workflow #513 hot slice 6: the apply of an `ApplyInstanceChange` by whose files one handset alone is
// bound anew.
mod instance_rebind;
// Workflow #513 B1-3a: the apply of an `ApplyInstanceChange` that removes one instance.
mod instance_remove;
// Workflow #513 (since 0.12.201): what the change of an entry does beside when it moves its instance
// between an emulator and a phone.
mod instance_swap;
// Workflow #501 E1: the apply of an `ApplyInstanceChange` that changes the external runners alone.
mod runner_change;
// Workflow #389 MCP-4: the instance fact read (register W2).
mod instance_fact_read;
// Workflow #513 B1-0: the instance table, what the configuration gives each registered instance,
// admitted once per instance at the start.
mod instance_table;
mod lab_operation;
// #411 A35-S5: a recovery ladder that holds instead of climbing is visible in the status.
mod ladder_busy_hold;
mod lease;
mod lifecycle;
// The console's live view, S6 (`contracts/live-view.md`, "The managed stream"): when a stream of a
// device is opened for its live views alone, closed and tried again.
mod display_stream;
#[cfg(test)]
pub(crate) use display_stream::DisplayStreamForTest;
// The window of an iPhone, which has no video: what is asked of the phone before it opens and before
// each action of its controller.
mod ios_window;
// A window's control is bound to its own connection and one scheduler claim.
mod live_control;
mod live_input;
// The pictures of a press made on a window's live video: two frames of the video stored as evidence, by
// a thread of their own.
mod live_picture;
#[cfg(test)]
pub(crate) use live_picture::{BoundPicture, PressFrame, PressPictureSettings};

// A press on a window's video: the frames the window showed, which of them is too old to press on,
// and where a frame's pixel is on the device.
mod live_press;
#[cfg(test)]
pub(crate) use live_press::{LateCause, PressFrames, TooLate, VideoRefusal};
// Its control: the device's screen read before the first press, and each press on its way to the device.
mod live_video;
// The console's live view, S2 (`contracts/live-view.md`): the table of views, their writers and
// the four requests of a view.
mod live_view;
// The console's live view, S5 (`contracts/live-view.md`, "The two records of a view"): the record of
// a view's open and the one of its end.
mod live_view_record;
mod material_read;
// #407 PERF-READ: the performance status's memory parts and vision times, from their owners.
mod memory_status;
mod monitor_control;
mod nemu_input;
// MAINT-HOLD: the host's writes of `health.application.maintenance` and the application's stop.
mod maintenance_hold;
// Workflow #373 NAV-5: the entry gate's full-match routing.
mod navigation;
mod observation;
mod online_observation;
mod package_debug;
// Workflow #429 R-8: `EditPackSchedule` and `PackScheduleView`.
mod pack_schedule;
// Workflow #463 V3: `GoalView` and `EditGoal`.
mod goals;
// Workflow #455 RR4b-1: `GoalPageView`, the goal page in pages.
mod goal_page_view;
mod performance;
// #479 PERSON: the host's writes and reads of `health.application.person_required`.
mod person_required;
mod planning;
mod policy_catalog;
mod policy_dispatch;
// ISO-PE (#419): which failed policy evaluations are skipped rather than returned.
#[cfg(test)]
pub(crate) use policy_dispatch::skips_policy_evaluation;
// Workflow #427-A: the scheduled policy runs on the instance workers, one lane per instance.
mod policy_lanes;
#[cfg(any(test, feature = "test-hooks"))]
pub use policy_lanes::PolicyLaneHook;
pub use policy_lanes::{PolicyLanePoint, PolicyRunCompletion, PolicyRunSettled, PolicyRunSink};
mod policy_outcome;
// Workflow #383 AO-7: the host's business notifications that wake the policy driver.
mod policy_wake;
// POOL-VIEW (`runtime-client` 23): `PoolView`, an application's pools read now; its names' copy
// is the tests' too.
pub(crate) mod pool_view;
// Workflow #515 FOCUS-READ (`runtime-client` 31): `ForegroundView`, what is in front of an
// instance's device now, read through adb without recording or changing anything.
mod foreground_view;
mod ppocr_diagnostic;
mod prerequisite;
mod read_events;
// MARK-LOUD: a reading a successful run left unresolved, in the ledger and the daemon's log when
// its state changed (memory only).
mod reading_misses;
// Realtime S2 (`runtime-client` 33): `RealtimeControl`, a takeover's realtime state: the hold
// check, the declaration read from the game root and the runtime fact `host.realtime_holds`.
// Realtime S3: what a realtime takeover judges and presses after a press, on a resume and a step.
mod realtime;
#[cfg(test)]
pub(crate) use realtime::{HandOverMoment, reference_problem};
// Workflow #455 RR3: the needs computed from each instance's stored records before an evaluation
// and at an admission, under the fact write gate.
mod record_needs;
// Workflow #411 A22: a direct run refuses a recovery binding that no path of it can use.
mod recovery_binding;
#[cfg(test)]
pub(crate) use recovery_binding::{
    UnusedRecoveryBinding, recovery_binding_unused_error, recovery_binding_use,
};
mod recovery_ladder;
pub use recovery_ladder::recovery_ladder_device_bounds;
// The line of the requests' times: one line of the daemon's log a minute, by request kind, and the
// locks the reads wait for behind a policy cycle, timed.
mod request_timing;
#[cfg(test)]
pub(crate) use request_timing::{RequestTimingLines, set_at_read_lock_for_test};
mod requests;
// Workflow #522 BOOK-B1: an instance's resource book `session.book`, its one write and its test
// entries; no writer outside tests until the booking slice.
mod resource_book;
mod resource_close;
// Workflow #403: an unconfirmed close of one instance's resources fences only that instance.
mod resource_fence;
mod resource_targets;
// Workflow #429 R-12: the routine summary, counted as each policy run and direct run settles
// (memory only).
mod routine_summary;
// SCH-M ED-2: the run-duration samples at settlement and the expected duration E in the
// evaluation's task states.
mod run_duration;
mod runtime_config;
// #402 HS-1: the backends each kind of device has, which the configuration's check reads.
pub use runtime_config::backend_kind_rules;
// Workflow #392 DA-V: an instance's template allowance and variants, read in one place.
use runtime_config::InstanceTemplates;
mod runtime_facts;
mod saved_artifact_ocr;
// Workflow #489 AVAIL-1: an instance its device self-check made unavailable is probed again.
mod unavailable_probe;
// Workflow #490 ENTRY-A: the instances a scheduled run's failure at its entry blocked.
mod entry_blocks;
// #503 PACE: the pairs whose scheduled runs keep failing.
mod failure_pairs;
use material_read::MaterialReadContext;
#[cfg(test)]
pub(crate) use unavailable_probe::UnavailableForTest;
// Workflow #386 SR-6b, MCP-19a: the latest evaluation's not-run explanation (register §1.143).
mod schedule_explanation_read;
// Workflow #421 INST-2 (#421 deploy design §4): the Runtime's report of its own start.
mod scheduling_pause;
// Workflow #285 R5: `reclaim-undo` tells the book a start ended from one written for anything else.
pub(crate) use resource_book::RESTART_SNAPSHOT_BEGINS;
// Workflow #285 R5: `reclaim-undo` holds the pauses a start recorded again against the old ledger's.
pub(crate) use scheduling_pause::{PAUSE_ROW_RESTORED_FROM, SCHEDULING_PAUSE_FACT_KEY};
// PAUSE-EXPIRY: a tool's instance hold with a deadline, lifted by the lease sweep once it comes.
mod pause_expiry;
// Workflow #453 S2: an entry that declares `start_paused` is held at the first start that sees it,
// once (`host.start_pause_applied`).
mod start_pause;
pub use start_pause::start_pause_tag_note;
#[cfg(test)]
pub(crate) use start_pause::{START_PAUSE_APPLIED_REFUSED_FOR_TEST, START_PAUSE_OFF_FOR_TEST};
mod start_report_read;
// #411 A48: a self-check reads the emulator status first and recognizes a running emulator again.
mod selfcheck_emulator;
mod signatures;
// Workflow #373 NAV-6: the standard-pack root reader and the shared interrupt pages of a run.
mod standard_pack;
pub(crate) use standard_pack::read_registries;
pub use standard_pack::{StandardPackGameReport, StandardPacksReport, inspect_standard_packs};
// ROUT-L RL-1b: the scheduler workbench, which composes the standard packs' schedule rules.
mod standard_pack_schedule;
pub use standard_pack_schedule::{
    ConfiguredStandardPackSchedule, RootGoalTables, RootGoals, RootUnread, StandardPackGoalRoot,
    StandardPackGoalRoots, StandardPackSchedulePreview, compose_configured_standard_packs,
    preview_standard_pack_schedule, standard_pack_schedule_in_use,
};
#[cfg(test)]
pub(crate) use standard_pack_schedule::{
    DECLARATION_METADATA_FAILS_FOR_TEST, DECLARATIONS_READ_FOR_TEST,
    REFUSALS_NAME_UNCOMPOSED_FOR_TEST,
};
// Workflow #526 standby: an idle instance's standby package, judged as it is named and before each
// run of it.
mod standby;
// Workflow #285 R4: which ledger records this Runtime read, for the rehearsal of a reclaim.
mod start_read_log;
mod startup_package;
mod state_control;
// #285 S12: how much the Runtime stores, how long the disk lasts and the two lines it warns at.
mod storage_watch;
// Workflow #429 R-6: `StopInstanceRun`, a client's direct run stopped and reset by the Runtime.
mod stop_instance_run;
// Workflow #501 S4: the host's half of an external step: its device lent to a runner's program
// through the process tree runner and the line protocol's handshake.
pub(crate) mod external_step;
// Since 0.12.194: the adb of an external step: the guard its program is handed in place of adb,
// what the guard refused, and the adb server watched over the step.
pub(crate) mod external_adb;
// Workflow #437 MAPP-2a: the parts of the switch before a member's run on a device group of
// several, and their one entry (no caller in the Runtime yet).
mod switch;
pub use switch::ApplicationSwitch;
#[cfg(test)]
pub(crate) use switch::OwnFront;
mod task_diagnostic;
// A pause lifted by hand (`runtime-client` 36): `LiftTaskPause` records a person's lift of a pair's
// pause once and lifts it; a start lifts again the pauses it restores whose lift is recorded.
mod task_lift;
// Workflow #285 (`runtime-client` 56): what a person marked to be left where it is, kept as the fact
// `host.ledger_holds`, and what of it the frame cleaner asks before each removal.
mod ledger_holds;
// PAUSE-LOUD: a pair a settlement holds paused is written once as a planning signal and told, and
// a start tells the pauses it restores whose record is missing.
mod task_pause;
#[cfg(test)]
pub(crate) use task_pause::SETTLE_UNTOLD_FOR_TEST;
mod task_timing;
// The owner's direction of 12-25 (0.12.186): what a run on its way to the home page does on a
// screen no page is recognised on, by its game root's `unknown_screen`.
mod unknown_screen;
// Workflow #434 LAB-6S3: the UI list on the `ui` channel, the gate's decision there.
pub(crate) mod ui_gate;

use crate::recovery_timing::{
    StartStage, StartStages, StartupRecoveryTiming, duration_ms, elapsed_ms, timed,
};
#[cfg(test)]
pub(crate) use contained_task::{
    AROUND_CANCEL_LEASE_READ, AnsweredForTest, ContainedTaskCheckpointIdentity,
    ContainedTaskCheckpointPoint, ContainedTaskCheckpointTestControl, RunObjectForTest,
    list_record_over_observation_bytes, require_contained_task_sampling_run_seed,
    resource_reading_bundle_hash, set_list_observation_bytes_for_test,
};
// Workflow #285 R1: the reclaim plan reads how far back the next start settles direct runs.
pub(crate) use contained_task::CONTAINED_SETTLEMENT_FACT_KEY;
use contained_task::{
    ContainedRunControl, RuntimeArtifactEventSink, RuntimeContainedTask, task_outcome_event_type,
    task_outcome_severity,
};
#[cfg(test)]
use contained_task::{ContainedTaskCheckpointTestHook, ContainedTaskTerminalDraft};
use input::RuntimeInputContext;
#[cfg(test)]
use lease::{LeaseExpiryTestCheckpoint, lease_token_identity_match_count};
use lease::{
    QueueTerminalStore, QueuedRequestContext, RuntimeLeaseAcquisition, instance_not_running,
};
use lifecycle::{
    append_instance_binding_events, append_runtime_start_event, instance_bound_payload,
    record_failure,
};
use monitor_control::monitor_probe_loop;
use observation::CompletedReadonlyObservation;
// Since 0.12.205, tests: what the performance loop hands from tick to tick for the seal of its facts.
#[cfg(test)]
pub(crate) use performance::RuntimeFactSealPace;
use performance::{CapacityUse, performance_monitor_loop, performance_probe_loop};
use planning::planning_request_failure;
use policy_dispatch::{SchedulingPauseTable, TrustedPolicyDispatchStore};
#[cfg(test)]
pub(crate) use policy_outcome::insert_authoritative_policy_outcome;
#[cfg(test)]
use policy_outcome::{PolicyOutcomeCacheUpdate, validate_policy_run_admission_request};
// #419 LN-WS-F, tests: the bounded reads with their forms, and the hooks around the tick's
// settlement reads, a live settlement's completion read and a proposal's read. Incident 12-27: and
// around an evaluation's confirmation of a completed run and an admission's two reads.
#[cfg(test)]
pub(crate) use planning::{AROUND_VERIFIED_READ, verified_reference_sequences};
#[cfg(test)]
pub(crate) use policy_dispatch::{
    AROUND_ADMISSION_POSITION_READ, AROUND_APPROVAL_READ, AROUND_COMPLETED_RUN_READ,
};
#[cfg(test)]
pub(crate) use policy_outcome::{
    AROUND_COMPLETION_READ, AROUND_SETTLEMENT_READS, AROUND_START_SETTLEMENT,
    AROUND_UNSETTLED_RECORD_READ, SettlementRead, policy_dispatch_intent, policy_dispatch_intents,
};
use policy_outcome::{
    completed_run_matches_outcome, reconcile_policy_dispatches,
    recover_authoritative_policy_outcomes, validate_completed_run_admission_request,
};
use read_events::close_ledger;
// #419 SUB-LAG-1, tests: the hook right after an event subscription registered.
#[cfg(test)]
pub(crate) use read_events::AFTER_SUBSCRIBE_FOR_TEST;
// ISO-START-1 (#419), tests: what the next start adds to its settlement-fact step.
#[cfg(test)]
pub(crate) use runtime_facts::{START_SETTLEMENT_FACTS_FOR_TEST, StartSettlementFactsForTest};
// Workflow #383 AO-7.
pub(crate) use policy_wake::PolicyWakeSignal;
pub use policy_wake::{PolicyWakes, policy_trigger_for_event, policy_trigger_for_family};
use recovery_ladder::with_recovery_ladder_staging;
use requests::{
    ActionFailure, ConnectionFailureContext, ConnectionFailureStage, RequestFailure,
    TaskFailureEvidence, client_fact_conflict, connection_boundary, critical_execution_error,
    critical_plan_error, diagnostic_for_projection, policy_admission_fatal,
    policy_admission_request, policy_contract_error, policy_id_error, protocol_error,
    receipt_error, terminal,
};
use state_control::reconcile_runtime_state;

/// Workflow #434 LAB-6S4a (0.12.63): the stages of the installer's transition and the held start
/// (`install_drain`, `install_held`, `install_release`) went with them; the records that name
/// them stay readable, since the ledger keeps the stage as its location's spelling.
#[derive(Clone, Copy)]
pub enum RuntimeLifecycleFailureStage {
    PolicyInitialization,
    PolicyMonitor,
    PolicyForward,
    StrategicReport,
    SessionClose,
    /// A step of a physical instance's connection preparation phase (Workflow #317 sc3).
    ConnectionPreparation,
    OperationCleanup,
    ConnectionCleanup,
    ShutdownJoin,
    InfoFileRemoval,
    RetainedReference,
    HostClose,
    PolicyDriver,
    PolicyControl,
    PolicyBootstrap,
}

pub enum RuntimeLifecycleFailure<'a> {
    Host(&'a RuntimeHostError),
    PolicyAdmission {
        error: &'a RuntimeHostError,
        decision_id: &'a str,
    },
    Client {
        code: Code,
        operation: Location,
        fatal: bool,
        runtime_code: Option<RuntimeErrorCode>,
        message: &'a str,
    },
    /// actingd's own failure; its code may be a runtime host code that actingd holds as a
    /// spelling (`ErrorCode::Host`) until A2c and A2d type the codes the host relays.
    Process {
        code: &'static str,
    },
}

/// Runtime-owned policy inputs supplied by trusted host integrations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyInputSnapshot {
    facts: EvaluationFacts,
    resources: EvaluationResources,
}

impl PolicyInputSnapshot {
    pub fn new(facts: EvaluationFacts, resources: EvaluationResources) -> Self {
        Self { facts, resources }
    }

    pub fn facts(&self) -> &EvaluationFacts {
        &self.facts
    }

    pub fn resources(&self) -> &EvaluationResources {
        &self.resources
    }

    /// The configured static identities (Workflow #313 item 4), in configuration order. The
    /// policy input authority check compares the registered alias set with these; the
    /// evaluation's instance set is read from the instance fact store, never from the
    /// configured `instances` snapshot.
    pub(crate) fn instance_identities(&self) -> impl Iterator<Item = PolicyInstanceIdentity<'_>> {
        self.facts
            .instances
            .iter()
            .map(|instance| PolicyInstanceIdentity {
                instance_id: &instance.instance_id,
                host_id: &instance.host_id,
                server_id: &instance.server_id,
                game_id: &instance.game_id,
            })
    }

    /// The configured seed values (`available`, `capability_operation_ids`,
    /// `preferred_task_ids`) per instance, read once when the instance fact store is seeded.
    pub(crate) fn instance_seeds(&self) -> impl Iterator<Item = &InstanceSnapshot> {
        self.facts.instances.iter()
    }
}

/// The configured static identity of one policy instance: the alias and the host, server and
/// game it is bound to. Availability, capabilities and preferred tasks are not identity; the
/// instance fact store owns them and the configuration only seeds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PolicyInstanceIdentity<'a> {
    pub(crate) instance_id: &'a str,
    pub(crate) host_id: &'a str,
    pub(crate) server_id: &'a str,
    pub(crate) game_id: &'a str,
}

#[cfg(test)]
fn policy_crash_test_barrier(point: &str) {
    if std::env::var("ACTINGCOMMAND_POLICY_CRASH_POINT").as_deref() != Ok(point) {
        return;
    }
    let marker =
        std::env::var_os("ACTINGCOMMAND_POLICY_CRASH_MARKER").expect("policy crash marker path");
    fs::write(marker, point.as_bytes()).expect("policy crash marker");
    loop {
        thread::sleep(Duration::from_secs(60));
    }
}

#[cfg(test)]
fn fail_policy_execution_append_for_test() -> RuntimeHostResult<()> {
    if std::env::var("ACTINGCOMMAND_POLICY_CRASH_POINT").as_deref()
        != Ok("fail_policy_execution_append")
    {
        return Ok(());
    }
    let marker =
        std::env::var_os("ACTINGCOMMAND_POLICY_CRASH_MARKER").expect("policy crash marker path");
    fs::write(marker, b"fail_policy_execution_append").expect("policy append failure marker");
    Err(ledger_error(
        crate::codes::test_spellings::TestLocation::AppendPolicyExecution,
    ))
}

#[derive(Clone)]
pub struct RuntimeHostConfig {
    state_root: PathBuf,
    /// Workflow #453 S11 (`contracts/state-root-installation.md`): the installation root the
    /// Runtime runs from; `None` for a Runtime not started from one, which reads, mints and
    /// records nothing of the state root's installation.
    installation_root: Option<PathBuf>,
    /// Since 0.12.194 (`contracts/linear-steps.md`, "The adb guard"): the install root whose
    /// `tools\` holds the adb guard; `None` for a Runtime not started from one, which runs no
    /// external step.
    adb_guard_root: Option<PathBuf>,
    bind_address: SocketAddr,
    scheduler: SchedulerConfig,
    policy_cadence: PolicyCadence,
    maximum_frame_bytes: usize,
    io_timeout: Duration,
    performance_monitor: Option<PerformanceMonitorConfig>,
    /// The configuration file's thresholds, which a start's first capacity check reads. Workflow
    /// #513: with actingd's manifest the pair in effect afterwards is the configuration's.
    capacity_thresholds: actingcommand_contract::CapacityThresholds,
    /// Workflow #513 A1, tests only: see [`RuntimeHostConfig::with_frame_cleaner_held_for_test`].
    #[cfg(any(test, feature = "test-hooks"))]
    frame_cleaner_held_for_test: bool,
    /// Since 0.12.194, tests only: see [`RuntimeHostConfig::with_adb_server_for_test`].
    #[cfg(any(test, feature = "test-hooks"))]
    adb_server_for_test: Option<external_adb::AdbServerSource>,
    /// #503 PERF-GATE-T, tests only: see `RuntimeHostConfig::with_performance_ticks_held_for_test`.
    #[cfg(test)]
    performance_ticks_held_for_test: bool,
    /// Workflow #375 R5c: whether the error windows and the Lab output lose their interior
    /// near-duplicates (`frame_retention_dedup_error`, `frame_retention_dedup_lab`), as the
    /// configuration file says. Workflow #513: each pass of the cleaner reads the configuration in
    /// effect when it carries them, so these hold only where it does not.
    frame_retention_dedup_error: bool,
    frame_retention_dedup_lab: bool,
    /// Workflow #385 P-c: the controller's clock jump and heavy-dispatch limits; actingd sets
    /// them from `performance.pacing.clock_jump_ms` and `.heavy_dispatch_limit.*`, a host
    /// started without actingd keeps the controller's own values. Workflow #429 R-2: every
    /// evaluation reads the heavy-dispatch limits and `max_concurrent_runs` from the
    /// configuration in effect when it carries them, so these hold only where it does not.
    performance_control: PerformanceControlConfig,
    secret_fingerprint_salt: Vec<u8>,
    clock: Arc<dyn RuntimeClock>,
    policy_inputs: Option<PolicyInputSnapshot>,
    procedure_manifest: Option<ProcedureManifest>,
    /// Workflow #369 E3 (#670 rulings): the procedures the policy driver runs as contained
    /// scheduled runs (`admit_scheduled_policy_dispatch`); the others' dispatches are client
    /// runs whose outcome is reported later.
    scheduled_procedures: BTreeSet<String>,
    config_manifest: Option<RuntimeConfigManifest>,
    /// Workflow #387 D1b: the configuration layers this start read, recorded as
    /// `config.selection` with the manifest.
    config_selection: Option<actingcommand_contract::ConfigSelection>,
    /// Per instance alias: the contained task the host schedules by itself after a successful
    /// emulator `start` / `restart` (slice #316-B3). Same locator semantics as
    /// `actingctl task-run --package`.
    startup_packages: BTreeMap<String, ContainedTaskRequest>,
    /// Workflow #369 S6c: the aliases whose stopped emulator the daemon starts at its start, in
    /// configuration order (actingd's `start_emulator`, S6a). Empty by default: nothing starts.
    emulator_autostart: Vec<String>,
    /// Workflow #513 B1-0: every entry's alias in the order of the configuration file, each
    /// instance's place in it (`instance_table.rs`). Empty by default (module documentation of
    /// `instance_table.rs`: the configured emulator starts first, then by alias).
    instance_order: Vec<String>,
    /// Workflow #513 B1-1a (`instance_change.rs`): the daemon's reader of its own configuration
    /// file, which an `ApplyInstanceChange` calls; `None` (a host started without the daemon)
    /// refuses every such request `unsupported_change`.
    instance_reassembler: Option<Arc<dyn InstanceReassembler>>,
    /// Workflow #437 MAPP-1 (`contracts/device-group.md`, "Derived, never stored"): the member →
    /// device key map actingd derives at assembly; an instance it does not name keys its own id
    /// (a group of one). Memory only: the scheduler and the evaluator take it at the start.
    device_keys: BTreeMap<InstanceId, InstanceId>,
    /// Workflow #437 MAPP-1b (`contracts/device-group.md`, "One queue, one worker, one lease per
    /// device"): the `device_group` each entry that names one names, by alias; the worker of a
    /// device group of several is named after it. Memory only.
    device_group_names: BTreeMap<String, String>,
    /// Workflow #453 S2 (`contracts/scheduling-pause.md`, "Pauses held at a first start"): the
    /// instance ids of the entries that declare `start_paused` (actingd reads them at assembly).
    /// Empty by default: a start holds nothing and neither reads nor writes
    /// `host.start_pause_applied`.
    start_paused: BTreeSet<InstanceId>,
    /// Per instance alias: the default resource package the daemon admitted from its
    /// configuration (slice #324-r1). Reported by instance status only; never opened here.
    resource_packages: BTreeMap<String, actingcommand_contract::InstanceResourcePackage>,
    /// Per instance alias: the stuck-recovery ladder settings (slice #316-B4); an instance
    /// without an entry uses the defaults (enabled, 600 s cool-down).
    stuck_recovery: BTreeMap<String, actingcommand_contract::InstanceStuckRecovery>,
    /// Workflow #384 D2-S2 (D2 model §3.2): per instance alias, the location of the recognition
    /// maintenance package bound by `instances[].recognition_package` that the start kept. The
    /// scheduler runs it to read the instance's facts (D2-S4); the start never prepares it.
    recognition_packages: BTreeMap<String, PathBuf>,
    /// Workflow #373 NAV-6: `standard_packs.root`, the directory of the installed standard
    /// packages' game roots; `None` reads no root. A startup key, never changed while running.
    /// Workflow #373 NAV-3a: its registries are where every prerequisite package and every
    /// return-home package is found (M-373 §4.3).
    standard_packs_root: Option<PathBuf>,
    /// ROUT-L RL-1b: the scheduler workbench composes the rules (no configured catalog).
    standard_pack_schedule: bool,
    /// Workflow #383 AO-1 (`contracts/ledger-observer.md` §9.2 step 4): where the ledger reports
    /// a retried write and its fatal stop; actingd's sink writes its lines and ends the process.
    /// Without one the ledger's writer ends at the stop and every later write fails.
    ledger_failure_sink: Option<Arc<dyn actingcommand_ledger::LedgerFailureSink>>,
    /// Workflow #383 AO-1: the commit the Runtime was built from, for the dump's header.
    runtime_commit: Option<String>,
    /// #411 A51: where the host hands outcomes for the daemon's log at once: the first fatal
    /// condition it latches, and a background step a ledger read skipped.
    daemon_reporter: Option<Arc<dyn RuntimeDaemonReporter>>,
    /// Since 0.12.197: the adb gate the Runtime keeps, which the host tells its rules and whose
    /// doings it records; none while the adb server is on adb's own port.
    adb_gate: Option<Arc<dyn actingcommand_adb_gate_link::KeptGate>>,
    /// #411 A51: how long a caller waits for one ledger writer reply, when not the ledger's
    /// default; only a test sets it.
    ledger_reply_timeout: Option<Duration>,
    /// Workflow #485 START-1 (register §1.489): when the process began, which `actingd` names, so
    /// that `actingd start_stages` counts its first stage (`daemon_ms`) from there; without it the
    /// stages count from the host's start and `daemon_ms` is `-`.
    process_started_at: Option<Instant>,
    /// Workflow #369 E3 (#670 safety net), test only: the run whose settlement the start
    /// refuses as the ledger would.
    #[cfg(test)]
    settlement_refusal_for_test: Option<actingcommand_contract::RunId>,
    /// Workflow #369 S6c, test only: the connectivity status an autostart claim reads instead of
    /// the operating system's.
    #[cfg(test)]
    network_connectivity_for_test: Option<NetworkConnectivityForTest>,
    /// #503 MEM, test only: the commit an automatic start's gate reads instead of the operating
    /// system's; without it a test build consults no gate (see
    /// [`RuntimeHostConfig::with_commit_sample_for_test`]).
    #[cfg(test)]
    commit_sample_for_test: Option<CommitSampleForTest>,
    /// #503 MEM-5, test only: the physical memory an automatic start's gate reads instead of the
    /// operating system's; without it a test build reads none and is held for none (see
    /// [`RuntimeHostConfig::with_physical_memory_for_test`]).
    #[cfg(test)]
    physical_memory_for_test: Option<PhysicalMemoryForTest>,
    /// EMU-BIND fix 1 (0.12.28), test only: a Start's ADB baseline wait in place of its 30 s.
    #[cfg(test)]
    adb_baseline_wait_for_test: Option<Duration>,
    /// Workflow #468 S4b, test only: the bound of a `QueryRuns` page's window in place of the
    /// contract's `MAX_QUERY_RUNS_WINDOW_INDEX_ROWS`.
    #[cfg(test)]
    query_runs_window_rows_for_test: Option<u64>,
    /// #285 S2, test only: the most `ledger-maintenance verify --full` reads whole, in place of
    /// `WHOLE_READ_LIMIT_BYTES`.
    #[cfg(test)]
    full_verify_limit_bytes_for_test: Option<u64>,
    /// #480 PG-1, test only: how long after its start an instance pause's drain and grace
    /// deadlines both come, in place of the request's drain timeout and the grace after it.
    #[cfg(test)]
    scheduling_pause_deadlines_for_test: Option<Duration>,
    /// #480 PG-2c fix round 1, test only: how long a standing pause waits before it tries a
    /// refused session close or a failed check again, in place of its 10 s.
    #[cfg(test)]
    scheduling_pause_retry_for_test: Option<Duration>,
    /// Workflow #386 SR-3, test only: holds the task package admission after start until the
    /// test releases it.
    #[cfg(test)]
    pack_admission_hold_for_test: Option<Arc<crate::pack_admission::PackAdmissionHold>>,
    /// #411 A65, test only: the ledger writer's read budget in place of
    /// `ledger_observer.read_budget_ms` (whose configured value is at least 1 ms), and the
    /// writer's clock it is measured on in place of the process's monotonic clock.
    #[cfg(test)]
    ledger_read_budget_for_test: Option<(Duration, actingcommand_ledger::LedgerMonotonicClock)>,
    /// LN-9 (#422), test only: the clock the ledger's scrub is paced on in place of the process's
    /// monotonic clock.
    #[cfg(test)]
    ledger_scrub_clock_for_test: Option<Arc<dyn actingcommand_ledger::LedgerScrubClock>>,
    /// Test only: the clock the background copy of the ledger's write-ahead log is paced on in
    /// place of the process's monotonic clock.
    #[cfg(test)]
    ledger_wal_clock_for_test: Option<Arc<dyn actingcommand_ledger::LedgerScrubClock>>,
    /// #411 A65, test only: the start fails right after it appended its start event and the
    /// `runtime.instance_bound` events.
    #[cfg(test)]
    fail_after_start_event_for_test: bool,
    /// #411 A65 (Codex's counterexample on #420), test only: the start settles the direct runs
    /// of earlier epochs but records no `host.contained_settlement`, as a build before A65 did,
    /// so its ledger is an old one without the anchor.
    #[cfg(test)]
    contained_settlement_unrecorded_for_test: bool,
    /// #405 IDLE-1P (review M-2), test only: the start neither restores nor records
    /// `host.idle_state`, as a build before IDLE-1P did; its idle planner starts empty.
    #[cfg(test)]
    idle_state_unkept_for_test: bool,
    /// Workflow #432 AGT-1b, test only: see [`RuntimeHostConfig::with_agent_forward_for_test`].
    #[cfg(test)]
    agent_forward_for_test: Option<Arc<dyn actingcommand_agent_forward::AgentForward>>,
    /// #411 A67-R, test only: the memory sample every capture frame store reads in place of the
    /// host's physical memory.
    #[cfg(test)]
    capture_memory_sample_for_test: Option<actingcommand_artifact_store::MemorySample>,
    /// #407 PERF-READ, test only: the process memory sampler the status read uses in place of
    /// the Runtime's own counters.
    #[cfg(test)]
    process_memory_for_test: Option<memory_status::ProcessMemorySampler>,
    /// Workflow #437 MAPP-1c, test only: see
    /// [`RuntimeHostConfig::with_takeover_cooldown_for_test`].
    #[cfg(test)]
    takeover_instances_for_test: Vec<InstanceId>,
    /// Workflow #453 S11, test only: see
    /// [`RuntimeHostConfig::with_state_root_record_after_check_for_test`].
    #[cfg(test)]
    state_root_record_after_check_for_test: Option<Vec<u8>>,
    /// Workflow #453 S11 fix round 1, test only: see
    /// [`RuntimeHostConfig::with_identity_before_placement_for_test`].
    #[cfg(test)]
    identity_before_placement_for_test: Option<Vec<u8>>,
    /// Workflow #453 S11 fix round 1, test only: see
    /// [`RuntimeHostConfig::with_start_failure_after_claim_for_test`].
    #[cfg(test)]
    fail_after_claim_for_test: bool,
    /// Workflow #453 S11 fix round 2, test only: see
    /// [`RuntimeHostConfig::with_hard_link_failure_for_test`].
    #[cfg(test)]
    hard_link_fails_for_test: bool,
}

/// Workflow #369 S6c, test only: a scripted connectivity read.
#[cfg(test)]
pub(crate) type NetworkConnectivityForTest =
    Arc<dyn Fn() -> actingcommand_host_metrics::NetworkConnectivity + Send + Sync>;

/// #503 MEM, test only: one read of the host's commit, as `sample_commit` answers it.
#[cfg(test)]
pub(crate) type CommitReadForTest =
    Result<actingcommand_host_metrics::CommitSample, actingcommand_contract::outcome::Code>;

/// #503 MEM, test only: a scripted commit read.
#[cfg(test)]
pub(crate) type CommitSampleForTest = Arc<dyn Fn() -> CommitReadForTest + Send + Sync>;

/// #503 MEM-5, test only: one read of the host's physical memory, as `sample_physical_memory`
/// answers it.
#[cfg(test)]
pub(crate) type PhysicalMemoryReadForTest =
    Result<actingcommand_host_metrics::PhysicalMemorySample, actingcommand_contract::outcome::Code>;

/// #503 MEM-5, test only: a scripted read of the physical memory.
#[cfg(test)]
pub(crate) type PhysicalMemoryForTest = Arc<dyn Fn() -> PhysicalMemoryReadForTest + Send + Sync>;

impl RuntimeHostConfig {
    pub fn new(state_root: impl Into<PathBuf>, secret_fingerprint_salt: impl AsRef<[u8]>) -> Self {
        Self {
            state_root: state_root.into(),
            installation_root: None,
            adb_guard_root: None,
            bind_address: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            scheduler: SchedulerConfig::default(),
            policy_cadence: PolicyCadence::default(),
            maximum_frame_bytes: DEFAULT_RUNTIME_MAX_FRAME_BYTES,
            io_timeout: DEFAULT_RUNTIME_IO_TIMEOUT,
            performance_monitor: None,
            capacity_thresholds: actingcommand_contract::CapacityThresholds::default(),
            #[cfg(any(test, feature = "test-hooks"))]
            frame_cleaner_held_for_test: false,
            #[cfg(any(test, feature = "test-hooks"))]
            adb_server_for_test: None,
            #[cfg(test)]
            performance_ticks_held_for_test: false,
            frame_retention_dedup_error: true,
            frame_retention_dedup_lab: false,
            performance_control: PerformanceControlConfig::default(),
            secret_fingerprint_salt: secret_fingerprint_salt.as_ref().to_vec(),
            clock: Arc::new(SystemRuntimeClock::new()),
            policy_inputs: None,
            procedure_manifest: None,
            // Workflow #384 D2-S4: a fact refresh dispatch is always a contained scheduled run.
            scheduled_procedures: BTreeSet::from([
                actingcommand_policy::FACT_REFRESH_PROCEDURE_REF.to_owned(),
            ]),
            config_manifest: None,
            config_selection: None,
            startup_packages: BTreeMap::new(),
            emulator_autostart: Vec::new(),
            instance_order: Vec::new(),
            instance_reassembler: None,
            device_keys: BTreeMap::new(),
            device_group_names: BTreeMap::new(),
            start_paused: BTreeSet::new(),
            resource_packages: BTreeMap::new(),
            stuck_recovery: BTreeMap::new(),
            recognition_packages: BTreeMap::new(),
            standard_packs_root: None,
            standard_pack_schedule: false,
            ledger_failure_sink: None,
            runtime_commit: None,
            daemon_reporter: None,
            adb_gate: None,
            ledger_reply_timeout: None,
            process_started_at: None,
            #[cfg(test)]
            settlement_refusal_for_test: None,
            #[cfg(test)]
            network_connectivity_for_test: None,
            #[cfg(test)]
            commit_sample_for_test: None,
            #[cfg(test)]
            physical_memory_for_test: None,
            #[cfg(test)]
            adb_baseline_wait_for_test: None,
            #[cfg(test)]
            query_runs_window_rows_for_test: None,
            #[cfg(test)]
            full_verify_limit_bytes_for_test: None,
            #[cfg(test)]
            scheduling_pause_deadlines_for_test: None,
            #[cfg(test)]
            scheduling_pause_retry_for_test: None,
            #[cfg(test)]
            pack_admission_hold_for_test: None,
            #[cfg(test)]
            ledger_read_budget_for_test: None,
            #[cfg(test)]
            ledger_scrub_clock_for_test: None,
            #[cfg(test)]
            ledger_wal_clock_for_test: None,
            #[cfg(test)]
            fail_after_start_event_for_test: false,
            #[cfg(test)]
            contained_settlement_unrecorded_for_test: false,
            #[cfg(test)]
            idle_state_unkept_for_test: false,
            #[cfg(test)]
            agent_forward_for_test: None,
            #[cfg(test)]
            capture_memory_sample_for_test: None,
            #[cfg(test)]
            process_memory_for_test: None,
            #[cfg(test)]
            takeover_instances_for_test: Vec::new(),
            #[cfg(test)]
            state_root_record_after_check_for_test: None,
            #[cfg(test)]
            identity_before_placement_for_test: None,
            #[cfg(test)]
            fail_after_claim_for_test: false,
            #[cfg(test)]
            hard_link_fails_for_test: false,
        }
    }

    /// Workflow #453 S11, test only: the start writes `bytes` as the state root's installation
    /// record right after its check read none, so the claim under the owner lock reads a record
    /// the check did not (two starts racing).
    #[cfg(test)]
    pub(crate) fn with_state_root_record_after_check_for_test(mut self, bytes: Vec<u8>) -> Self {
        self.state_root_record_after_check_for_test = Some(bytes);
        self
    }

    /// Workflow #453 S11 fix round 1, test only: when the claim mints the installation's
    /// identity, `bytes` are written as the identity file between the mint and its placement, as
    /// another configuration of the same installation starting for the first time at the same
    /// moment would place its own.
    #[cfg(test)]
    pub(crate) fn with_identity_before_placement_for_test(mut self, bytes: Vec<u8>) -> Self {
        self.identity_before_placement_for_test = Some(bytes);
        self
    }

    /// Workflow #453 S11 fix round 1, test only: the start fails right after its claim, before
    /// the ledger is opened and so before the fact, as a start that then stops at a ledger
    /// migration requirement does.
    #[cfg(test)]
    pub(crate) fn with_start_failure_after_claim_for_test(mut self) -> Self {
        self.fail_after_claim_for_test = true;
        self
    }

    /// Workflow #453 S11 fix round 2, test only: every hard link of the start's claim fails with
    /// "unsupported", as on a file system without hard links (FAT32, exFAT), so the identity and
    /// the record are placed by the fallback, an exclusive create of the file itself.
    #[cfg(test)]
    pub(crate) fn with_hard_link_failure_for_test(mut self) -> Self {
        self.hard_link_fails_for_test = true;
        self
    }

    /// Workflow #437 MAPP-1c, test only: the start gives the devices of `instances` the takeover
    /// cooldown (the scheduler's `takeover_cooldown_ms` from the Runtime clock's monotonic start),
    /// as it does for the instances an owner journal of an unclean end lists; nothing else of a
    /// takeover happens.
    #[cfg(test)]
    pub(crate) fn with_takeover_cooldown_for_test(
        mut self,
        instances: impl IntoIterator<Item = InstanceId>,
    ) -> Self {
        self.takeover_instances_for_test.extend(instances);
        self
    }

    /// #407 PERF-READ, test only: the performance status read samples the process's memory with
    /// `sampler` in place of the Runtime's own counters.
    #[cfg(test)]
    pub(crate) fn with_process_memory_for_test(
        mut self,
        sampler: memory_status::ProcessMemorySampler,
    ) -> Self {
        self.process_memory_for_test = Some(sampler);
        self
    }

    /// #411 A67-R, test only: every capture frame store reads `sample` in place of the host's
    /// physical memory.
    #[cfg(test)]
    pub(crate) fn with_capture_memory_sample_for_test(
        mut self,
        sample: actingcommand_artifact_store::MemorySample,
    ) -> Self {
        self.capture_memory_sample_for_test = Some(sample);
        self
    }

    /// #411 A65, test only: every read on the ledger writer gets `budget` in place of
    /// `ledger_observer.read_budget_ms`, measured on `clock` (the writer's clock, which the
    /// close bound and the stall watch read too).
    #[cfg(test)]
    pub(crate) fn with_ledger_read_budget_for_test(
        mut self,
        budget: Duration,
        clock: actingcommand_ledger::LedgerMonotonicClock,
    ) -> Self {
        self.ledger_read_budget_for_test = Some((budget, clock));
        self
    }

    /// LN-9 (#422), test only: the ledger's scrub is paced on `clock`.
    #[cfg(test)]
    pub(crate) fn with_ledger_scrub_clock_for_test(
        mut self,
        clock: Arc<dyn actingcommand_ledger::LedgerScrubClock>,
    ) -> Self {
        self.ledger_scrub_clock_for_test = Some(clock);
        self
    }

    /// Test only: the background copy of the ledger's write-ahead log is paced on `clock`.
    #[cfg(test)]
    pub(crate) fn with_ledger_wal_clock_for_test(
        mut self,
        clock: Arc<dyn actingcommand_ledger::LedgerScrubClock>,
    ) -> Self {
        self.ledger_wal_clock_for_test = Some(clock);
        self
    }

    /// #411 A65, test only: the start fails right after it appended its start event.
    #[cfg(test)]
    pub(crate) fn with_start_failure_after_start_event_for_test(mut self) -> Self {
        self.fail_after_start_event_for_test = true;
        self
    }

    /// #411 A65 (Codex's counterexample on #420), test only: the start records no
    /// `host.contained_settlement`, as a build before A65 did.
    #[cfg(test)]
    pub(crate) fn with_contained_settlement_unrecorded_for_test(mut self) -> Self {
        self.contained_settlement_unrecorded_for_test = true;
        self
    }

    /// #405 IDLE-1P (review M-2), test only: the start neither restores nor records
    /// `host.idle_state`, as a build before IDLE-1P did (a rollback's older build).
    #[cfg(test)]
    pub(crate) fn with_idle_state_unkept_for_test(mut self) -> Self {
        self.idle_state_unkept_for_test = true;
        self
    }

    /// Workflow #432 AGT-1b, test only: the messages go through `forward`, and no worker thread
    /// starts: the test runs each iteration itself (`agent_wake_step_for_test`).
    #[cfg(test)]
    pub(crate) fn with_agent_forward_for_test(
        mut self,
        forward: Arc<dyn actingcommand_agent_forward::AgentForward>,
    ) -> Self {
        self.agent_forward_for_test = Some(forward);
        self
    }

    /// Workflow #386 SR-3, test only: the task package admission after start waits for `hold`.
    #[cfg(test)]
    pub(crate) fn with_pack_admission_hold_for_test(
        mut self,
        hold: Arc<crate::pack_admission::PackAdmissionHold>,
    ) -> Self {
        self.pack_admission_hold_for_test = Some(hold);
        self
    }

    /// Workflow #369 S6c, test only: autostart claims read `read` instead of the operating
    /// system's connectivity status.
    #[cfg(test)]
    pub(crate) fn with_network_connectivity_for_test(
        mut self,
        read: NetworkConnectivityForTest,
    ) -> Self {
        self.network_connectivity_for_test = Some(read);
        self
    }

    /// #503 MEM, test only: an automatic start's gate reads `read` instead of the host's commit,
    /// and the gate (the commit reserve and the spacing) is consulted at all. A test build without
    /// it consults no gate and stamps no Start, so every test written before the gate starts its
    /// emulators as it did and reads nothing of the host's memory (register §1.556).
    #[cfg(test)]
    pub(crate) fn with_commit_sample_for_test(mut self, read: CommitSampleForTest) -> Self {
        self.commit_sample_for_test = Some(read);
        self
    }

    /// #503 MEM-5, test only: with the commit seam above, an automatic start's gate also asks the
    /// host's physical memory, which it reads from `read`. A test build without it reads no physical
    /// memory and holds no start for it, so every test written before starts its emulators as it
    /// did, whatever memory the machine it runs on has left.
    #[cfg(test)]
    pub(crate) fn with_physical_memory_for_test(mut self, read: PhysicalMemoryForTest) -> Self {
        self.physical_memory_for_test = Some(read);
        self
    }

    /// EMU-BIND fix 1 (0.12.28), test only: a Start's ADB baseline wait lasts `wait` instead of
    /// 30 s, so a test reaches its `emulator_control_adb_not_ready` without waiting it out.
    #[cfg(test)]
    pub(crate) fn with_adb_baseline_wait_for_test(mut self, wait: Duration) -> Self {
        self.adb_baseline_wait_for_test = Some(wait);
        self
    }

    /// Workflow #468 S4b, test only: a `QueryRuns` page's window holds at most `rows` rows of the
    /// run index instead of the contract's `MAX_QUERY_RUNS_WINDOW_INDEX_ROWS`, so a test reaches
    /// `query_runs_window_too_wide` on a few runs.
    #[cfg(test)]
    pub(crate) fn with_query_runs_window_rows_for_test(mut self, rows: u64) -> Self {
        self.query_runs_window_rows_for_test = Some(rows);
        self
    }

    /// #285 S2, test only: `ledger-maintenance verify --full` refuses a formal root whose database
    /// files are longer than `bytes` together instead of `WHOLE_READ_LIMIT_BYTES`, so a test
    /// reaches the refusal without a file of that size.
    #[cfg(test)]
    pub(crate) fn with_full_verify_limit_bytes_for_test(mut self, bytes: u64) -> Self {
        self.full_verify_limit_bytes_for_test = Some(bytes);
        self
    }

    /// #480 PG-1, test only: an instance pause's drain and grace deadlines both come `after` the
    /// pause began, instead of its drain timeout and the 30 s grace after it, so a test reaches a
    /// hand-back past its grace without waiting it out.
    #[cfg(test)]
    pub(crate) fn with_scheduling_pause_deadlines_for_test(mut self, after: Duration) -> Self {
        self.scheduling_pause_deadlines_for_test = Some(after);
        self
    }

    /// #480 PG-2c fix round 1, test only: a standing pause tries a refused session close or a
    /// failed check again `interval` after it, instead of 10 s after it.
    #[cfg(test)]
    pub(crate) fn with_scheduling_pause_retry_for_test(mut self, interval: Duration) -> Self {
        self.scheduling_pause_retry_for_test = Some(interval);
        self
    }

    /// Workflow #369 E3 (#670 safety net), test only: the start refuses `run_id`'s settlement
    /// as the ledger would.
    #[cfg(test)]
    pub(crate) fn with_policy_settlement_refusal_for_test(
        mut self,
        run_id: actingcommand_contract::RunId,
    ) -> Self {
        self.settlement_refusal_for_test = Some(run_id);
        self
    }

    pub fn with_bind_address(mut self, bind_address: SocketAddr) -> Self {
        self.bind_address = bind_address;
        self
    }

    pub fn with_scheduler(mut self, scheduler: SchedulerConfig) -> Self {
        self.scheduler = scheduler;
        self
    }

    pub fn with_policy_cadence(mut self, policy_cadence: PolicyCadence) -> Self {
        self.policy_cadence = policy_cadence;
        self
    }

    pub fn with_io_timeout(mut self, io_timeout: Duration) -> Self {
        self.io_timeout = io_timeout;
        self
    }

    pub fn with_maximum_frame_bytes(mut self, maximum_frame_bytes: usize) -> Self {
        self.maximum_frame_bytes = maximum_frame_bytes;
        self
    }

    pub fn with_performance_monitor(
        mut self,
        performance_monitor: PerformanceMonitorConfig,
    ) -> Self {
        self.performance_monitor = Some(performance_monitor);
        self
    }

    /// Workflow #385 P-c: the performance controller's configuration in effect, from the
    /// `performance` section.
    pub fn with_performance_control(
        mut self,
        performance_control: PerformanceControlConfig,
    ) -> Self {
        self.performance_control = performance_control;
        self
    }

    pub fn with_capacity_thresholds(
        mut self,
        thresholds: actingcommand_contract::CapacityThresholds,
    ) -> Self {
        self.capacity_thresholds = thresholds;
        self
    }

    /// Workflow #513 A1, tests: the frame cleaner does not run, and a host without a performance
    /// monitor starts no performance loop for it, so a test keeps its frames and runs its own
    /// ticks. The Runtime itself always runs the cleaner; the configuration has no switch for it.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn with_frame_cleaner_held_for_test(mut self) -> Self {
        self.frame_cleaner_held_for_test = true;
        self
    }

    /// Since 0.12.194, tests: the host reads the machine's adb server through `system` on `port`, and
    /// hands the adb guard that port, in place of the system's own read on the port of this
    /// process's adb commands. No adb command of the host's goes elsewhere for it.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn with_adb_server_for_test(
        mut self,
        system: Arc<dyn actingcommand_device::AdbServerSystem + Send + Sync>,
        port: u16,
    ) -> Self {
        self.adb_server_for_test = Some(external_adb::AdbServerSource::new(system, port));
        self
    }

    /// Since 0.12.194: where the host reads the machine's adb server.
    fn adb_server(&self) -> external_adb::AdbServerSource {
        #[cfg(any(test, feature = "test-hooks"))]
        if let Some(source) = &self.adb_server_for_test {
            return source.clone();
        }
        external_adb::AdbServerSource::of_this_machine()
    }

    /// Workflow #513 A1: whether the frame cleaner runs: always, but in a test that holds it.
    #[cfg(any(test, feature = "test-hooks"))]
    const fn frame_cleaner_runs(&self) -> bool {
        !self.frame_cleaner_held_for_test
    }

    /// Workflow #513 A1: whether the frame cleaner runs: always.
    #[cfg(not(any(test, feature = "test-hooks")))]
    const fn frame_cleaner_runs(&self) -> bool {
        true
    }

    /// #503 PERF-GATE-T, tests: the host starts no performance loop, so no tick of the wall clock
    /// reads the monitor; the test takes each tick itself at the time it names
    /// (`RuntimeHost::sample_performance_for_test`). The Runtime itself always runs its loop.
    #[cfg(test)]
    pub(crate) fn with_performance_ticks_held_for_test(mut self) -> Self {
        self.performance_ticks_held_for_test = true;
        self
    }

    /// Workflow #375 R5c: the dedup switches of the frame classes; ordinary frames are always
    /// deduplicated and have no switch.
    pub fn with_frame_retention_dedup(mut self, error_windows: bool, lab_output: bool) -> Self {
        self.frame_retention_dedup_error = error_windows;
        self.frame_retention_dedup_lab = lab_output;
        self
    }

    /// Overrides the Runtime-owned clock, primarily for deterministic boundary tests.
    pub fn with_runtime_clock(mut self, clock: Arc<dyn RuntimeClock>) -> Self {
        self.clock = clock;
        self
    }

    /// Installs the trusted policy snapshot used by Runtime-owned evaluation.
    pub fn with_policy_inputs(mut self, policy_inputs: PolicyInputSnapshot) -> Self {
        self.policy_inputs = Some(policy_inputs);
        self
    }

    /// Installs the Runtime-owned manifest that binds procedure aliases to package content.
    pub fn with_procedure_manifest(mut self, procedure_manifest: ProcedureManifest) -> Self {
        self.procedure_manifest = Some(procedure_manifest);
        self
    }

    /// Workflow #369 E3 (#670 rulings): the procedure refs whose dispatches the policy driver
    /// admits as contained scheduled runs. A restart closes such a dispatch whose run was cut
    /// before its first task event; a client run's dispatch keeps waiting for its outcome. A
    /// dispatch is matched by its task's procedure ref in its pinned catalog, which a package
    /// rebind does not change.
    pub fn with_scheduled_procedures(
        mut self,
        procedure_refs: impl IntoIterator<Item = String>,
    ) -> Self {
        // Workflow #384 D2-S4: with the fact refresh's procedure, always a scheduled run.
        self.scheduled_procedures = procedure_refs
            .into_iter()
            .chain([actingcommand_policy::FACT_REFRESH_PROCEDURE_REF.to_owned()])
            .collect();
        self
    }

    /// Installs the in-memory runtime configuration manifest the host records as the two
    /// `config.*` runtime facts once per startup. A host without one records nothing.
    pub fn with_config_manifest(mut self, config_manifest: RuntimeConfigManifest) -> Self {
        self.config_manifest = Some(config_manifest);
        self
    }

    /// Workflow #384 D2-S2: adds one subsystem row to the installed configuration manifest; a
    /// host without a manifest records none.
    pub fn with_config_subsystem(
        mut self,
        subsystem: actingcommand_contract::ConfigSubsystem,
    ) -> Self {
        if let Some(manifest) = self.config_manifest.as_mut() {
            manifest.subsystems.push(subsystem);
        }
        self
    }

    /// The policy inputs the host evaluates from, when a policy is configured.
    pub const fn policy_inputs(&self) -> Option<&PolicyInputSnapshot> {
        self.policy_inputs.as_ref()
    }

    /// Installs the configuration layers this start read (Workflow #387 D1b): the host records
    /// them as `config.selection` together with the manifest.
    pub fn with_config_selection(
        mut self,
        config_selection: actingcommand_contract::ConfigSelection,
    ) -> Self {
        self.config_selection = Some(config_selection);
        self
    }

    /// Installs the startup packages, keyed by instance alias (slice #316-B3). An alias that
    /// is not a registered physical instance fails startup with
    /// `startup_package_instance_unknown`; the package itself is admitted (hash-checked) only
    /// when it runs, exactly like `task-run`.
    pub fn with_startup_packages(
        mut self,
        startup_packages: BTreeMap<String, ContainedTaskRequest>,
    ) -> Self {
        self.startup_packages = startup_packages;
        self
    }

    /// The configured startup packages, keyed by instance alias.
    pub const fn startup_packages(&self) -> &BTreeMap<String, ContainedTaskRequest> {
        &self.startup_packages
    }

    /// Workflow #369 S6c: the instances whose stopped emulator the daemon starts at its start,
    /// by alias in configuration order (`RuntimeHost::enqueue_emulator_autostart`). An alias that
    /// is not a registered instance fails startup with `emulator_autostart_instance_unknown`, a
    /// fixture instance with `emulator_autostart_requires_physical_instance`. Workflow #429 R-3
    /// (register §1.272): every automatic emulator start reads `instance.<instance id>.
    /// start_emulator` in effect at each decision; this list is what the key is for an instance
    /// whose configuration does not carry it (a host started without actingd's manifest), and its
    /// order comes first in the start turn.
    pub fn with_emulator_autostart(mut self, emulator_autostart: Vec<String>) -> Self {
        self.emulator_autostart = emulator_autostart;
        self
    }

    /// Workflow #513 B1-0: every entry's alias in the order of the configuration file, as actingd
    /// read them at assembly; each registered instance's record in the instance table carries its
    /// place in it, and what the host keeps in configuration order (the configured emulator
    /// starts) is ordered by it. Never stored.
    pub fn with_instance_order(mut self, instance_order: Vec<String>) -> Self {
        self.instance_order = instance_order;
        self
    }

    /// Workflow #513 B1-1a (`instance_change.rs`): installs the daemon's reader of its own
    /// configuration file, which reads a candidate file as the start read its file and compares
    /// it with the configuration in use; the host does not know the file's format. Without one
    /// every `ApplyInstanceChange` is refused `unsupported_change`.
    pub fn with_instance_reassembler(mut self, reassembler: Arc<dyn InstanceReassembler>) -> Self {
        self.instance_reassembler = Some(reassembler);
        self
    }

    /// Workflow #437 MAPP-1 (`contracts/device-group.md`, "Derived, never stored"): installs the
    /// member → device key map actingd derived at assembly. The start hands it to the scheduler,
    /// whose state, queue and lease are then one per device and whose takeover cooldown covers a
    /// listed member's whole group; a member it does not name keys its own id, as every instance
    /// did before MAPP-1. Never stored.
    pub fn with_device_keys(mut self, device_keys: BTreeMap<InstanceId, InstanceId>) -> Self {
        self.device_keys = device_keys;
        self
    }

    /// Workflow #437 MAPP-1b (`contracts/device-group.md`, "One queue, one worker, one lease per
    /// device"): installs the `device_group` each entry that names one names, by alias, as
    /// actingd read them at assembly. The one worker of a device group of several is the thread
    /// `actingd-device-<device_group>`; an instance alone on its device keeps
    /// `actingd-instance-<alias>`, whether or not it names a group. Never stored.
    pub fn with_device_group_names(mut self, device_group_names: BTreeMap<String, String>) -> Self {
        self.device_group_names = device_group_names;
        self
    }

    /// Workflow #453 S2 (`contracts/scheduling-pause.md`, "Pauses held at a first start"):
    /// installs the instance ids of the entries that declare `start_paused` `true`, as actingd
    /// read them at assembly. At every start each of them that `host.start_pause_applied` does not
    /// name yet is held with the pause `instance.added` before any instance is prepared; one a
    /// pause of another reason holds is held so when that pause is released (fix 1).
    pub fn with_start_paused(mut self, start_paused: BTreeSet<InstanceId>) -> Self {
        self.start_paused = start_paused;
        self
    }

    /// Workflow #453 S2: the instance ids of the entries that declare `start_paused` `true`.
    pub fn start_paused(&self) -> &BTreeSet<InstanceId> {
        &self.start_paused
    }

    /// Installs the admitted default resource packages, keyed by instance alias (slice
    /// #324-r1); instance status reports them.
    pub fn with_resource_packages(
        mut self,
        resource_packages: BTreeMap<String, actingcommand_contract::InstanceResourcePackage>,
    ) -> Self {
        self.resource_packages = resource_packages;
        self
    }

    /// Workflow #384 D2-S2: installs the recognition maintenance package locations the start
    /// kept, keyed by instance alias. Nothing is opened here.
    pub fn with_recognition_packages(
        mut self,
        recognition_packages: BTreeMap<String, PathBuf>,
    ) -> Self {
        self.recognition_packages = recognition_packages;
        self
    }

    /// The kept recognition maintenance package locations, keyed by instance alias.
    pub const fn recognition_packages(&self) -> &BTreeMap<String, PathBuf> {
        &self.recognition_packages
    }

    /// Installs the stuck-recovery ladder settings, keyed by instance alias (slice #316-B4).
    /// An alias that is not a registered instance fails startup with
    /// `stuck_recovery_instance_unknown`.
    pub fn with_stuck_recovery(
        mut self,
        stuck_recovery: BTreeMap<String, actingcommand_contract::InstanceStuckRecovery>,
    ) -> Self {
        self.stuck_recovery = stuck_recovery;
        self
    }

    /// The configured stuck-recovery ladder settings, keyed by instance alias.
    pub const fn stuck_recovery(
        &self,
    ) -> &BTreeMap<String, actingcommand_contract::InstanceStuckRecovery> {
        &self.stuck_recovery
    }

    /// Workflow #373 NAV-6: sets `standard_packs.root`, the directory that holds one root per
    /// game (`<root>/<game>/`). Read at startup and in each run's preparation.
    pub fn with_standard_packs_root(mut self, root: Option<PathBuf>) -> Self {
        self.standard_packs_root = root;
        self
    }

    /// ROUT-L RL-1b (frozen model v1.0 §3.3): the scheduler workbench composes the schedule
    /// rules from the standard packs of the games in use, instead of a configured catalog.
    pub fn with_standard_pack_schedule(mut self, enabled: bool) -> Self {
        self.standard_pack_schedule = enabled;
        self
    }

    /// ROUT-L RL-1b: whether the scheduler workbench composes the rules.
    pub const fn standard_pack_schedule(&self) -> bool {
        self.standard_pack_schedule
    }

    /// Workflow #383 AO-1 (`contracts/ledger-observer.md` §9.1, §9.2 step 4): where the ledger
    /// reports a retried write (`ledger_write_retried`) and the stop after its dump
    /// (`ledger_write_failed`, `ledger_dump_failed`; `ledger_writer_stuck`, no fatal one, §8.2).
    pub fn with_ledger_failure_sink(
        mut self,
        sink: Arc<dyn actingcommand_ledger::LedgerFailureSink>,
    ) -> Self {
        self.ledger_failure_sink = Some(sink);
        self
    }

    /// Workflow #383 AO-1: the commit the Runtime was built from, named by the dump's header.
    pub fn with_runtime_commit(mut self, commit: impl Into<String>) -> Self {
        self.runtime_commit = Some(commit.into());
        self
    }

    /// Workflow #485 START-1 (register §1.489): the instant the process began, from which the
    /// start's stages are counted (`actingd start_stages`, its member `daemon_ms` the time until
    /// the host's start).
    pub fn with_process_started_at(mut self, started_at: Instant) -> Self {
        self.process_started_at = Some(started_at);
        self
    }

    /// Workflow #453 S11 (`contracts/state-root-installation.md`): the installation root the
    /// Runtime runs from. A start checks the state root's installation record before it writes
    /// anything and claims an unrecorded state root under the owner lock; `unlock-owner` and a
    /// ledger maintenance pass that takes the owner check and never claim.
    pub fn with_installation_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.installation_root = Some(root.into());
        self
    }

    /// Since 0.12.194 (`contracts/linear-steps.md`, "External steps", "The adb guard"): the install
    /// root whose Tools hold the adb guard. Without one the Runtime has no guard to hand an
    /// external program, and a package with an external step is refused. It is where the guard is
    /// looked for, no switch: with one named, every external step has the guard or does not run.
    pub fn with_adb_guard_root(mut self, install_root: impl Into<PathBuf>) -> Self {
        self.adb_guard_root = Some(install_root.into());
        self
    }

    /// #411 A51: where the host hands the first fatal condition it latches, at the moment it
    /// latches, and each background step a ledger read skipped, for the daemon's log.
    pub fn with_daemon_reporter(mut self, reporter: Arc<dyn RuntimeDaemonReporter>) -> Self {
        self.daemon_reporter = Some(reporter);
        self
    }

    /// Since 0.12.197 (`contracts/runtime-config.md`, "What the Runtime records of the gate"): the adb
    /// gate the Runtime keeps, watched once [`RuntimeHost::start_adb_gate_watch`] is called.
    pub fn with_adb_gate(mut self, gate: Arc<dyn actingcommand_adb_gate_link::KeptGate>) -> Self {
        self.adb_gate = Some(gate);
        self
    }

    /// #411 A51, tests: how long a caller waits for one ledger writer reply.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn with_ledger_reply_timeout(mut self, timeout: Duration) -> Self {
        self.ledger_reply_timeout = Some(timeout);
        self
    }

    /// The configured `standard_packs.root`.
    pub fn standard_packs_root(&self) -> Option<&Path> {
        self.standard_packs_root.as_deref()
    }

    /// Workflow #463 U1b: `scheduling.suspension.break_in_runs` and
    /// `scheduling.suspension.break_in_ms` as this configuration's manifest gives them (the
    /// defaults file's without one), which `actingd suspended` judges a pair's break-in by.
    pub(crate) fn break_in_settings(
        &self,
    ) -> Result<(u32, u64), actingcommand_runtime_config::ConfigFailure> {
        match &self.config_manifest {
            Some(manifest) => {
                actingcommand_runtime_config::EffectiveConfig::from_manifest(manifest)?
            }
            None => actingcommand_runtime_config::EffectiveConfig::default(),
        }
        .break_in()
    }

    /// The installed procedure bindings, if any.
    pub const fn procedure_manifest(&self) -> Option<&ProcedureManifest> {
        self.procedure_manifest.as_ref()
    }

    pub fn state_root(&self) -> &Path {
        &self.state_root
    }

    /// Workflow #453 S11: the installation root the Runtime runs from, if any.
    pub fn installation_root(&self) -> Option<&Path> {
        self.installation_root.as_deref()
    }

    pub const fn bind_address(&self) -> SocketAddr {
        self.bind_address
    }

    pub const fn io_timeout(&self) -> Duration {
        self.io_timeout
    }

    pub const fn maximum_frame_bytes(&self) -> usize {
        self.maximum_frame_bytes
    }

    /// The effective values below are what the host applies; the configuration manifest
    /// (Workflow #318) reads them back here instead of repeating the library defaults.
    pub const fn scheduler(&self) -> SchedulerConfig {
        self.scheduler
    }

    pub const fn policy_cadence(&self) -> &PolicyCadence {
        &self.policy_cadence
    }

    /// `None` when no performance monitor configuration was installed.
    pub const fn performance_monitor(&self) -> Option<&PerformanceMonitorConfig> {
        self.performance_monitor.as_ref()
    }

    pub const fn performance_control(&self) -> &PerformanceControlConfig {
        &self.performance_control
    }

    pub const fn capacity_thresholds(&self) -> actingcommand_contract::CapacityThresholds {
        self.capacity_thresholds
    }

    pub const fn frame_retention_dedup_error(&self) -> bool {
        self.frame_retention_dedup_error
    }

    pub const fn frame_retention_dedup_lab(&self) -> bool {
        self.frame_retention_dedup_lab
    }

    pub fn validate(&self) -> RuntimeHostResult<()> {
        self.scheduler.validate().map_err(|error| {
            RuntimeHostError::scheduler(HostLocation::ValidateRuntimeConfig, &error)
        })?;
        self.policy_cadence.validate()?;
        self.capacity_thresholds.validate().map_err(|_| {
            RuntimeHostError::fatal(
                SharedCode::InvalidCapacityThresholds,
                HostLocation::ValidateRuntimeConfig,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        if let Some(performance_monitor) = &self.performance_monitor {
            performance_monitor.validate()?;
        }
        self.performance_control.validate()?;
        if let Some(config_manifest) = &self.config_manifest {
            config_manifest.validate().map_err(|error| {
                RuntimeHostError::fatal(
                    HostCode::InvalidRuntimeConfigManifest,
                    HostLocation::ValidateRuntimeConfig,
                    RuntimeErrorCode::RuntimeHalted,
                )
                .with_native_detail(error.code().as_str().to_owned())
            })?;
        }
        for (alias, request) in &self.startup_packages {
            if actingcommand_contract::validate_instance_alias(alias).is_err()
                || request.validate().is_err()
            {
                return Err(RuntimeHostError::fatal(
                    HostCode::InvalidStartupPackage,
                    HostLocation::ValidateRuntimeConfig,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
        }
        for (alias, settings) in &self.stuck_recovery {
            if actingcommand_contract::validate_instance_alias(alias).is_err()
                || settings.validate().is_err()
            {
                return Err(RuntimeHostError::fatal(
                    HostCode::InvalidStuckRecovery,
                    HostLocation::ValidateRuntimeConfig,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
        }
        if self.state_root.as_os_str().is_empty()
            || !self.bind_address.ip().is_loopback()
            || self.io_timeout.is_zero()
            || self.maximum_frame_bytes == 0
            || self.maximum_frame_bytes > DEFAULT_RUNTIME_MAX_FRAME_BYTES
            || self.secret_fingerprint_salt.is_empty()
        {
            return Err(RuntimeHostError::fatal(
                HostCode::InvalidRuntimeHostConfig,
                HostLocation::ValidateRuntimeConfig,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        Ok(())
    }
}

impl std::fmt::Debug for RuntimeHostConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RuntimeHostConfig")
            .field("state_root", &"<redacted>")
            .field(
                "installation_root",
                &self.installation_root.as_ref().map(|_| "<redacted>"),
            )
            .field("adb_guard_root", &self.adb_guard_root.is_some())
            .field("bind_address", &self.bind_address)
            .field("scheduler", &self.scheduler)
            .field("policy_cadence", &self.policy_cadence)
            .field("maximum_frame_bytes", &self.maximum_frame_bytes)
            .field("io_timeout", &self.io_timeout)
            .field("performance_monitor", &self.performance_monitor)
            .field("capacity_thresholds", &self.capacity_thresholds)
            .field(
                "frame_retention_dedup_error",
                &self.frame_retention_dedup_error,
            )
            .field("frame_retention_dedup_lab", &self.frame_retention_dedup_lab)
            .field("performance_control", &self.performance_control)
            .field("secret_fingerprint_salt", &"<redacted>")
            .field("clock", &"<runtime-owned>")
            .field(
                "policy_inputs",
                &self.policy_inputs.as_ref().map(|_| "<runtime-owned>"),
            )
            .field(
                "procedure_manifest",
                &self.procedure_manifest.as_ref().map(|_| "<runtime-owned>"),
            )
            .field("config_manifest", &self.config_manifest)
            .field("config_selection", &self.config_selection)
            .field(
                "startup_packages",
                &self.startup_packages.keys().collect::<Vec<_>>(),
            )
            .field("emulator_autostart", &self.emulator_autostart)
            .field("instance_reassembler", &self.instance_reassembler.is_some())
            .field(
                "resource_packages",
                &self.resource_packages.keys().collect::<Vec<_>>(),
            )
            .field("stuck_recovery", &self.stuck_recovery)
            .field("standard_packs_root", &self.standard_packs_root)
            .field("standard_pack_schedule", &self.standard_pack_schedule)
            .field("ledger_failure_sink", &self.ledger_failure_sink.is_some())
            .field("runtime_commit", &self.runtime_commit)
            .field("process_started_at", &self.process_started_at)
            .finish()
    }
}

/// Handle for a resident Runtime process that remains alive independently of UI clients.
pub struct RuntimeHost {
    info: RuntimeInfo,
    info_path: PathBuf,
    owner_released_by_exit: Option<crate::PriorOwnerReleasedByExit>,
    /// Workflow #378 A6a (model section 7.4, N1): `ledger_opened` with the open's phases.
    ledger_opened: Outcome,
    /// P0-LO: `ledger_open_slow` when the open's measured time exceeded its warning line.
    ledger_open_slow: Option<Outcome>,
    /// Workflow #453 S11: `state_root_claimed` when this start recorded its installation in the
    /// state root.
    state_root_claimed: Option<Outcome>,
    /// Workflow #361 B1: one outcome per scheduling pause this start restored or dropped
    /// (Workflow #378 A6a: was one line each).
    scheduling_pause_restore: Vec<Outcome>,
    /// Workflow #513 B1-3a: one `monitor_record_dropped` per alias whose monitor records this
    /// start dropped, the alias not configured.
    monitor_registry_restore: Vec<Outcome>,
    /// Workflow #369 S6c: the report lines of the configured emulator starts; valid after close.
    emulator_autostart_reports: EmulatorAutostartReports,
    shared: Option<Arc<HostShared>>,
    accept_thread: Option<JoinHandle<RuntimeHostResult<()>>>,
    sweep_thread: Option<JoinHandle<RuntimeHostResult<()>>>,
    monitor_thread: Option<JoinHandle<RuntimeHostResult<()>>>,
    performance_thread: Option<JoinHandle<RuntimeHostResult<()>>>,
    /// Workflow #385 P-m: the host timer probe of the shadow measurement (PERF §3.2).
    performance_probe_thread: Option<JoinHandle<RuntimeHostResult<()>>>,
    /// Workflow #386 SR-3: the task package admission after start.
    pack_admission_thread: Option<JoinHandle<RuntimeHostResult<()>>>,
    /// Workflow #285 R4: the log of the ledger records read, when the configuration names a file.
    start_read_log: Option<start_read_log::StartReadLog>,
    /// Workflow #381 R6: the timing this start printed as `actingd startup_recovery`.
    #[cfg(test)]
    startup_recovery: StartupRecoveryTiming,
    /// Workflow #485 START-1: the stages this start printed as `actingd start_stages`.
    #[cfg(test)]
    start_stages: crate::recovery_timing::StartStageTimes,
}

impl RuntimeHost {
    pub fn maintain_ledger(
        config: RuntimeHostConfig,
        request: crate::LedgerMaintenanceRequest,
    ) -> Result<crate::LedgerMaintenanceReceipt, crate::LedgerMaintenanceFailure> {
        // #422 LN-7c V: `verify --frame-query` (opt-in) checks the frame cleaner's statements as
        // this host would run them; without it `verify` reads no key and no extra clock sample.
        let frame_query = match request.operation {
            crate::LedgerMaintenanceOperation::Verify if request.frame_query => {
                Some(frame_query_check(&config)?)
            }
            _ => None,
        };
        // #422 LN-VERIFY: `verify` without `--full` authenticates the newest records of a formal
        // root, as many as this host's start would (`ledger_observer.open_verify_tail_records`).
        let bounded_tail = match request.operation {
            crate::LedgerMaintenanceOperation::Verify if !request.full && !request.frame_query => {
                let section = ledger_observer_section(&config)?;
                Some(usize::try_from(section.open_verify_tail_records).unwrap_or(usize::MAX))
            }
            _ => None,
        };
        // #285 S2: a formal root longer than this is refused before `--full` reads it.
        let full_limit_bytes = actingcommand_runtime_database::WHOLE_READ_LIMIT_BYTES;
        #[cfg(test)]
        let full_limit_bytes = config
            .full_verify_limit_bytes_for_test
            .unwrap_or(full_limit_bytes);
        crate::ledger_maintenance::run(
            &config.state_root,
            config.installation_root.as_deref(),
            &config.secret_fingerprint_salt,
            config.clock,
            request,
            crate::ledger_maintenance::VerifyReads {
                frame_query,
                bounded_tail,
                full_limit_bytes,
            },
        )
    }

    /// Offline `actingd ledger-maintenance usage`: the stopped formal database's page charge
    /// and a bounded sample, with no State digest, material inventory or history verification.
    pub fn ledger_usage(
        config: RuntimeHostConfig,
    ) -> Result<crate::LedgerUsageReceipt, crate::LedgerMaintenanceFailure> {
        crate::ledger_maintenance::usage(
            &config.state_root,
            config.installation_root.as_deref(),
            &config.secret_fingerprint_salt,
            config.clock,
        )
    }

    /// Offline `actingd ledger-maintenance archive-plan`: measure one explicitly named segment
    /// of a stopped formal ledger. Only its verified in-memory round trip is reported.
    pub fn ledger_archive_plan(
        config: RuntimeHostConfig,
        after: u64,
        through: u64,
    ) -> Result<crate::LedgerArchivePlanReceipt, crate::LedgerMaintenanceFailure> {
        crate::ledger_maintenance::archive_plan(
            &config.state_root,
            config.installation_root.as_deref(),
            &config.secret_fingerprint_salt,
            config.clock,
            after,
            through,
        )
    }

    /// Offline `actingd ledger-maintenance verify --structure`: `request` is `verify` without another
    /// flag. `look` is asked before the check begins and while it runs, and stops it with `true`;
    /// see `contracts/ledger-maintenance.md`, "The structure of the whole file".
    pub fn verify_ledger_structure(
        config: RuntimeHostConfig,
        request: &crate::LedgerMaintenanceRequest,
        look: impl FnMut(crate::LedgerStructureProgress) -> bool + Send + 'static,
    ) -> Result<crate::LedgerStructureReceipt, crate::LedgerMaintenanceFailure> {
        crate::ledger_maintenance::structure::run(
            &config.state_root,
            config.installation_root.as_deref(),
            &config.secret_fingerprint_salt,
            config.clock,
            request,
            look,
        )
    }

    /// Offline `actingd ledger-maintenance reclaim-plan` (Workflow #285 R1): which records of a stopped
    /// root, or of a marked copy of one, a reclaim would let go; nothing is deleted. `look` is asked
    /// before it begins and while it runs, and stops it with `true`; see
    /// `contracts/ledger-maintenance.md`, "What a reclaim would let go".
    pub fn ledger_reclaim_plan(
        config: RuntimeHostConfig,
        request: &crate::LedgerReclaimPlanRequest,
        look: impl FnMut(crate::LedgerReclaimProgress) -> bool + Send + 'static,
    ) -> Result<crate::LedgerReclaimPlanReceipt, crate::LedgerMaintenanceFailure> {
        crate::ledger_maintenance::reclaim::run(
            &config.state_root,
            config.installation_root.as_deref(),
            &config.secret_fingerprint_salt,
            config.clock,
            request,
            look,
        )
    }

    /// Offline `actingd ledger-maintenance reclaim-build` (Workflow #285 R4): writes a new database
    /// beside a stopped root, or a marked copy of one, without the records of an approved plan, and
    /// compares the two; with the request's `compare` it only compares them again. The root is only
    /// read, and the new database is put nowhere. `look` is asked while it runs, and stops it with
    /// `true`; `judged` is told, before anything is written, what of the plan goes now, and `compared`
    /// how the comparison came out, while the check of the new file's structure may still run; see
    /// `contracts/ledger-maintenance.md`, "A database without the reclaimed records".
    pub fn ledger_reclaim_build(
        config: RuntimeHostConfig,
        request: &crate::LedgerReclaimBuildRequest,
        look: impl FnMut(crate::LedgerReclaimProgress) -> bool + Send + 'static,
        judged: impl FnOnce(&crate::LedgerReclaimJudged),
        compared: impl FnOnce(&crate::LedgerReclaimComparison),
    ) -> Result<crate::LedgerReclaimBuildReceipt, crate::LedgerMaintenanceFailure> {
        crate::ledger_maintenance::reclaim::build::run(
            &config.state_root,
            config.installation_root.as_deref(),
            &config.secret_fingerprint_salt,
            config.clock,
            request,
            (look, judged, compared),
        )
    }

    /// Offline `actingd ledger-maintenance reclaim-swap` (Workflow #285 R5): puts a database
    /// `reclaim-build` wrote, and only one that passed it, in the place of a stopped root's own, which it
    /// moves whole into a folder of its own. `look` is asked while it runs, and stops it with `true` as
    /// long as no file was moved; see `contracts/ledger-maintenance.md`, "Putting the new database in its
    /// place".
    pub fn ledger_reclaim_swap(
        config: RuntimeHostConfig,
        request: &crate::LedgerReclaimSwapRequest,
        look: impl FnMut(crate::LedgerReclaimProgress) -> bool + Send + 'static,
    ) -> Result<crate::LedgerReclaimPlaceReceipt, crate::LedgerMaintenanceFailure> {
        crate::ledger_maintenance::reclaim::place::swap(
            &config.state_root,
            config.installation_root.as_deref(),
            &config.secret_fingerprint_salt,
            config.clock,
            request,
            look,
        )
    }

    /// Offline `actingd ledger-maintenance reclaim-undo` (Workflow #285 R5): puts the old database back,
    /// where the new one was given nothing since that may not be lost
    /// (`LedgerMaintenanceFailure::records_not_to_be_lost` otherwise). `look` as of the swap; see
    /// `contracts/ledger-maintenance.md`, "Putting the old one back".
    pub fn ledger_reclaim_undo(
        config: RuntimeHostConfig,
        request: &crate::LedgerReclaimUndoRequest,
        look: impl FnMut(crate::LedgerReclaimProgress) -> bool + Send + 'static,
    ) -> Result<crate::LedgerReclaimPlaceReceipt, crate::LedgerMaintenanceFailure> {
        crate::ledger_maintenance::reclaim::place::undo(
            &config.state_root,
            config.installation_root.as_deref(),
            &config.secret_fingerprint_salt,
            config.clock,
            request,
            look,
        )
    }

    /// Offline `actingd ledger-maintenance reclaim-restore` (Workflow #285 R5): writes reclaimed records
    /// back into a stopped root's ledger from the database it was made from, which is only read. `look`
    /// is asked while it runs, and the first `true` stops it after what was written whole; see
    /// `contracts/ledger-maintenance.md`, "Writing reclaimed records back".
    pub fn ledger_reclaim_restore(
        config: RuntimeHostConfig,
        request: &crate::LedgerReclaimRestoreRequest,
        look: impl FnMut(crate::LedgerReclaimProgress) -> bool + Send + 'static,
    ) -> Result<crate::LedgerReclaimRestoreReceipt, crate::LedgerMaintenanceFailure> {
        crate::ledger_maintenance::reclaim::restore::run(
            &config.state_root,
            config.installation_root.as_deref(),
            &config.secret_fingerprint_salt,
            config.clock,
            request,
            look,
        )
    }

    /// Offline `actingd unlock-owner`; see `contracts/actingd-unlock-owner.md`.
    pub fn unlock_owner(
        config: RuntimeHostConfig,
        actor: actingcommand_contract::OwnerUnlockActor,
        confirmed: bool,
    ) -> Result<crate::OwnerUnlockReceipt, crate::OwnerUnlockFailure> {
        // #285 S2: the record of the unlock is written within the deadline of a start's ledger open.
        let limits = ledger_observer_section(&config).map(|section| ledger_open_limits(&section));
        crate::owner_unlock::run(
            &config.state_root,
            config.installation_root.as_deref(),
            &config.secret_fingerprint_salt,
            config.clock,
            actor,
            confirmed,
            limits,
        )
    }

    /// Workflow #453 S12: offline `actingd claim-state-root`, the hand-over of the configuration's
    /// state root to the installation the command runs from; see
    /// `contracts/state-root-installation.md`, "Handing a state root over". It reads no salt and
    /// never opens the ledger.
    pub fn claim_state_root(
        config: RuntimeHostConfig,
        new_identity: bool,
    ) -> RuntimeHostResult<crate::StateRootHandOver> {
        crate::state_root_claim::run(&crate::state_root_claim::ClaimStateRoot {
            state_root: &config.state_root,
            installation_root: config.installation_root.as_deref(),
            clock: config.clock.as_ref(),
            build_commit: config.runtime_commit.as_deref(),
            new_identity,
            #[cfg(test)]
            crash_after: None,
            #[cfg(test)]
            hard_link_fails: config.hard_link_fails_for_test,
        })
    }

    /// Workflow #453 S12, test only: [`Self::claim_state_root`] stopped right after the hand-over's
    /// step `step`, as a process that died there leaves the two files; the command's owner epoch is
    /// closed as after any failure of the command.
    #[cfg(test)]
    pub(crate) fn claim_state_root_stopped_for_test(
        config: RuntimeHostConfig,
        new_identity: bool,
        step: crate::state_root_installation::HandOverStep,
    ) -> RuntimeHostResult<crate::StateRootHandOver> {
        crate::state_root_claim::run(&crate::state_root_claim::ClaimStateRoot {
            state_root: &config.state_root,
            installation_root: config.installation_root.as_deref(),
            clock: config.clock.as_ref(),
            build_commit: config.runtime_commit.as_deref(),
            new_identity,
            crash_after: Some(step),
            hard_link_fails: config.hard_link_fails_for_test,
        })
    }

    pub fn start(
        config: RuntimeHostConfig,
        provider: Arc<dyn ExecutionBackendProvider>,
    ) -> RuntimeHostResult<Self> {
        Self::start_with_provider(config, |_| Ok(provider))
    }

    /// Workflow #485 START-1 (register §1.489): the start, then the stdout line `actingd
    /// start_stages key=value …` with the time of each of its stages, whether it reached
    /// readiness or not (`crate::recovery_timing::StartStage`).
    pub fn start_with_provider(
        config: RuntimeHostConfig,
        assemble: impl FnOnce(
            &mut crate::ProviderStartup<'_>,
        ) -> RuntimeHostResult<Arc<dyn ExecutionBackendProvider>>,
    ) -> RuntimeHostResult<Self> {
        let process_started_at = config.process_started_at;
        let mut stages = StartStages::since(process_started_at.unwrap_or_else(Instant::now));
        if process_started_at.is_some() {
            stages.end(StartStage::Daemon);
        }
        let started = Self::start_staged(config, assemble, &mut stages);
        println!("actingd start_stages {}", stages.times());
        started
    }

    fn start_staged(
        config: RuntimeHostConfig,
        assemble: impl FnOnce(
            &mut crate::ProviderStartup<'_>,
        ) -> RuntimeHostResult<Arc<dyn ExecutionBackendProvider>>,
        stages: &mut StartStages,
    ) -> RuntimeHostResult<Self> {
        config.validate()?;
        let lifecycle_admission = installation::LifecycleAdmission::starting();
        // Workflow #453 S11 (`contracts/state-root-installation.md`): beside the format refusal,
        // before anything is written (the state root's folder included) and so before the owner
        // journal, a Runtime started from an installation root reads the state root's
        // installation record: another installation's record, a record while this installation
        // has no identity, or a file it cannot read refuses the start with nothing written. A
        // Runtime not started from one reads nothing here.
        if let Some(installation_root) = &config.installation_root {
            state_root_installation::check(
                installation_root,
                &config.state_root,
                HostLocation::CheckStateRootInstallation,
            )?;
            #[cfg(test)]
            if let Some(bytes) = &config.state_root_record_after_check_for_test {
                fs::write(
                    config
                        .state_root
                        .join(state_root_installation::STATE_ROOT_INSTALLATION_FILE),
                    bytes,
                )
                .expect("the test's record between the two reads");
            }
        }
        fs::create_dir_all(&config.state_root).map_err(|_| {
            RuntimeHostError::fatal(
                SharedCode::StateRootCreateFailed,
                HostLocation::StartRuntimeHost,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        // Workflow #378 A3 (acceptance CL-M1): a format-1 ledger is refused before the owner
        // journal is written or the writer lock is taken; the check reads only the database's
        // format and creates nothing.
        actingcommand_ledger::refuse_unsupported_ledger_format(&config.state_root).map_err(
            |error| {
                RuntimeHostError::relayed_fatal(
                    error.code(),
                    error.operation(),
                    RuntimeErrorCode::LedgerFailure,
                )
            },
        )?;
        let events =
            RuntimeEvents::new(&config.secret_fingerprint_salt, Arc::clone(&config.clock))?;
        let clock_origin = config.clock.sample()?;
        // Test plan E-3 (EXEC-I3): the instant of that reading, from which the contained-task
        // kernel's instants are counted on the Runtime clock.
        let clock_origin_instant = Instant::now();
        let started_at_unix_ms = clock_origin.unix_ms;
        let OwnerStartup {
            guard: mut owner,
            owner_epoch,
            takeover_instances,
            takeover,
            journal,
            released_by_exit,
        } = OwnerGuard::acquire(&config.state_root, events.issuer(), started_at_unix_ms)?;
        // Workflow #453 S11: the claim, under the owner lock. The record is read again: one of
        // another installation (two starts raced) refuses here, and the owner epoch this start
        // opened is closed as any failed start's is; an unrecorded state root gets this
        // installation's record, its identity minted and placed first when it has none, each
        // read back from the disk. The fact and the daemon line follow once the ledger is open.
        let state_root_claim = match &config.installation_root {
            Some(installation_root) => Some(state_root_installation::claim(
                &state_root_installation::ClaimRequest {
                    installation_root,
                    state_root: &config.state_root,
                    owner_epoch,
                    at_unix_ms: config.clock.sample()?.unix_ms,
                    build_commit: config.runtime_commit.as_deref(),
                    #[cfg(test)]
                    identity_before_placement: config.identity_before_placement_for_test.as_deref(),
                    #[cfg(test)]
                    hard_link_fails: config.hard_link_fails_for_test,
                },
            )?),
            None => None,
        };
        #[cfg(test)]
        if config.fail_after_claim_for_test {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::StartFailedAfterClaimForTest,
                crate::codes::test_spellings::TestLocation::FailStartAfterClaimForTest,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        stages.end(StartStage::Owner);
        // Workflow #361 B1: the owner before this one, named by a restored pause.
        let previous_owner_epoch = journal.last().map(|record| record.owner_epoch);
        let mut fresh_storage = true;
        for material in [
            "runtime-state.sqlite",
            "runtime-state.key",
            "ledger",
            "release-blobs",
            "artifacts",
        ] {
            if config.state_root.join(material).try_exists().map_err(|_| {
                RuntimeHostError::fatal(
                    SharedCode::StateRootInspectFailed,
                    HostLocation::SelectRuntimeStorage,
                    RuntimeErrorCode::LedgerFailure,
                )
            })? {
                fresh_storage = false;
            }
        }
        // Workflow #437 MAPP-1c, test only: the instances a test starts in their device's
        // takeover cooldown, as an owner journal of an unclean end lists them.
        #[cfg(test)]
        let takeover_instances = {
            let mut takeover_instances = takeover_instances;
            takeover_instances.extend(config.takeover_instances_for_test.iter().copied());
            takeover_instances
        };
        // Workflow #437 MAPP-1 (`contracts/device-group.md`, "Derived, never stored"): the member
        // → device key map of this start's configuration; a listed member's whole group gets the
        // takeover cooldown.
        let scheduler = SeedScheduler::new_for_devices(
            owner_epoch,
            config.scheduler,
            config.device_keys.clone(),
            takeover_instances,
            0,
        )
        .map_err(|error| RuntimeHostError::scheduler(HostLocation::StartRuntimeHost, &error))?;
        let ledger_owner = format!("actingd-{}-{started_at_unix_ms}", std::process::id());
        // LN-8 (#422, LEAN-L §3.2 step 1): the existing storage opens without the whole-file
        // `quick_check(1)`; `ledger-maintenance verify --full` keeps it.
        let database = Arc::new(if fresh_storage {
            RuntimeStateStore::open_database(&config.state_root, &config.secret_fingerprint_salt)
                .map_err(|error| RuntimeHostError::state(&error))?
        } else {
            actingcommand_runtime_database::RuntimeDatabase::open_existing_for_start(
                &config.state_root,
            )
            .map_err(|error| {
                RuntimeHostError::fatal(
                    error.code(),
                    error.operation(),
                    RuntimeErrorCode::LedgerFailure,
                )
                .with_native_detail(format!("{error:?}"))
            })?
        });
        let state = Arc::new(
            RuntimeStateStore::from_database(Arc::clone(&database))
                .map_err(|error| RuntimeHostError::state(&error))?,
        );
        let artifacts =
            Arc::new(ArtifactStore::open(&config.state_root).map_err(RuntimeHostError::artifact)?);
        // Workflow #383 AO-1, P0-LO: the `ledger_observer` section in effect, read once; the
        // open's deadline and its warning line come from it, the writer's failure plan below too.
        let observer = ledger_observer_section(&config)?;
        // Workflow #285 R4: nothing of the ledger was read before this.
        let start_read_log =
            start_read_log::StartReadLog::begin(&database, observer.start_read_log_path.as_deref());
        // At startup these limits bound only acquire, a fresh root's material listing and
        // the writer open's deadline, plus the deadlines FrameRetention and prior-epoch
        // recovery each take afresh; they never bound the length of the history. P0-LO: their
        // deadline is `ledger_observer.open_timeout_ms`; the other limits keep their defaults.
        let limits = ledger_open_limits(&observer);
        let maintenance = actingcommand_ledger::LedgerMaintenance::acquire(
            &config.state_root,
            fresh_storage,
            limits,
            limits.deadline().map_err(|error| {
                RuntimeHostError::fatal(
                    error.code(),
                    error.operation(),
                    RuntimeErrorCode::LedgerFailure,
                )
                .with_native_detail(format!("{error:?}"))
            })?,
        )
        .map_err(|error| {
            RuntimeHostError::relayed_fatal(
                error.code(),
                error.operation(),
                RuntimeErrorCode::LedgerFailure,
            )
            .with_native_detail(format!("{error:?}"))
        })?;
        if fresh_storage {
            maintenance.initialize_empty(&database).map_err(|error| {
                RuntimeHostError::relayed_fatal(
                    error.code(),
                    error.operation(),
                    RuntimeErrorCode::LedgerFailure,
                )
                .with_native_detail(format!("{error:?}"))
            })?;
        }
        if !maintenance.formal_ready(&database).map_err(|error| {
            RuntimeHostError::relayed_fatal(
                error.code(),
                error.operation(),
                RuntimeErrorCode::LedgerFailure,
            )
            .with_native_detail(format!("{error:?}"))
        })? {
            return Err(RuntimeHostError::fatal(
                SharedCode::LedgerMigrationRequired,
                HostLocation::SelectRuntimeStorage,
                RuntimeErrorCode::LedgerFailure,
            ));
        }
        stages.end(StartStage::Storage);
        // Workflow #375 H1: the open's phases, also when the open fails (never a Ledger event).
        // Workflow #378 A6a (model section 7.4, N1): they are the values of `ledger_opened`,
        // which actingd writes as its daemon line; a failed open carries them as a `note` link
        // `ledger_open_measured` of its failure. Nothing is printed from here. Workflow #375
        // R5a: the open reads no artifact material, so the material values are 0.
        let mut timing = actingcommand_ledger::LedgerOpenTiming::default();
        // Workflow #383 AO-1 (`contracts/ledger-observer.md` §9, §12 step 2): the writer reads
        // back and retries a failed write by `ledger_observer.*`, dumps and stops when it gives
        // up, and the open imports a dump an earlier run left before any new record.
        let plan = ledger_failure_plan(&config, &observer, owner_epoch, started_at_unix_ms)?;
        let opened = maintenance.open_writer_timed(
            Arc::clone(&database),
            ledger_owner,
            Some(plan),
            &mut timing,
        );
        // P0-LO: the open's values report the configured deadline.
        let timeout_ms = observer.open_timeout_ms;
        let ledger = opened.map_err(|error| {
            let failure = RuntimeHostError::relayed_fatal(
                error.code(),
                error.operation(),
                RuntimeErrorCode::LedgerFailure,
            )
            .with_native_detail(format!("{error:?}"));
            // Since 0.12.195 (`contracts/ledger-observer.md` §9.4): with the values the ledger
            // attached, which name the dump it refused and why.
            let failure = match error.outcome_values() {
                Some(values) => failure.with_outcome_values(|_| values.clone()),
                None => failure,
            };
            failure.with_note(ledger_open_outcome(
                HostCode::LedgerOpenMeasured,
                &timing,
                timeout_ms,
            ))
        })?;
        stages.end(StartStage::LedgerOpen);
        // Incident 12-27 (`contracts/ledger-observer.md` §9.1): from the open until this start
        // returns, every read of the ledger's writer waits for a busy writer, however long, as the
        // start's writes do: nearly every read that fails here fails the start, and the start after
        // it reads more. The probe still ends a writer that is stuck, and with it the start. One
        // read keeps the limit, whose failure the start takes for an answer
        // (`hold_unsettled_dispatches`).
        let start_waiver = ledger.waive_reply_limit();
        // #422 LN-7c O: the open read every owner record of the history, not those of the two
        // latest owner epochs: it could not tell that it had reached a retained owner's first
        // record (`owner_in_no_start_epoch`), or a dump an earlier run left was present
        // (`dump_present`). The lines the read said as it went (`ledger_failure_plan`) came first.
        if let Some(full) = timing.owner_read_full {
            println!(
                "actingd ledger_open owner_read=full reason={}",
                full.as_str()
            );
        }
        // Workflow #468 S1 (ledger-observer.md §11.9): the open reset the run index's extent, or
        // its step failed. One line of its own: the start report's `index_note` holds one note,
        // the frame index's, so this is no `note` link of `ledger_opened`.
        if let Some(reset) = timing.run_facts {
            println!("actingd ledger_open {}", reset.line());
        }
        let ledger_opened = ledger_open_outcome(HostCode::LedgerOpened, &timing, timeout_ms);
        let ledger_open_slow =
            ledger_open_slow_outcome(&timing, timeout_ms, observer.open_warn_ratio_milli);
        // #411 A51 (R4): the first latched fatal goes to the daemon's log at once.
        let fatal = FatalState::reporting_to(config.daemon_reporter.clone());
        let recovery = limits
            .deadline()
            .map_err(|error| {
                RuntimeHostError::fatal(
                    error.code(),
                    error.operation(),
                    RuntimeErrorCode::LedgerFailure,
                )
                .with_native_detail(format!("{error:?}"))
            })
            .and_then(|deadline| {
                frame_retention::FrameRetention::recover(&ledger, &artifacts, deadline)
            });
        if let Err(mut original) = recovery {
            let ledger_closed = close_ledger(ledger, &fatal).map_err(|error| {
                RuntimeHostError::relayed_fatal(
                    error.code(),
                    error.operation(),
                    RuntimeErrorCode::LedgerFailure,
                )
                .with_native_detail(format!("{error:?}"))
            });
            let owner_closed = config
                .clock
                .sample()
                .and_then(|now| owner.close(now.unix_ms));
            for result in [ledger_closed, owner_closed] {
                if let Err(secondary) = result {
                    original = original
                        .into_fatal()
                        .with_related_failure("retention_startup_cleanup", &secondary);
                }
            }
            return Err(original);
        }
        stages.end(StartStage::FrameRetention);
        // Workflow #383 AO-7: the capacity monitor's records raise wakes too.
        let policy_wakes = Arc::new(PolicyWakeSignal::default());
        let performance = (|| {
            PerformanceMonitor::preflight_capacity(
                crate::performance::CapacityPreflightConfig {
                    performance: config.performance_monitor.clone(),
                    thresholds: config.capacity_thresholds,
                    policy_wakes: Arc::clone(&policy_wakes),
                },
                crate::performance::CapacityRoots::new(
                    owner_epoch,
                    &config.state_root,
                    artifacts.root(),
                )?,
                &ledger,
                &events,
                &artifacts,
                Arc::clone(&config.clock),
            )
        })();
        let performance = match performance {
            Ok(performance) => performance,
            Err(mut original) => {
                let ledger_closed = close_ledger(ledger, &fatal).map_err(|error| {
                    RuntimeHostError::relayed_fatal(
                        error.code(),
                        error.operation(),
                        RuntimeErrorCode::LedgerFailure,
                    )
                    .with_native_detail(format!("{error:?}"))
                });
                let owner_closed = config
                    .clock
                    .sample()
                    .and_then(|now| owner.close(now.unix_ms));
                for result in [ledger_closed, owner_closed] {
                    if let Err(secondary) = result {
                        original = original
                            .into_fatal()
                            .with_related_failure("capacity_startup_cleanup", &secondary);
                    }
                }
                return Err(original);
            }
        };
        stages.end(StartStage::Capacity);
        let prior_epoch_recovery = limits
            .deadline()
            .map_err(|error| {
                RuntimeHostError::fatal(
                    error.code(),
                    error.operation(),
                    RuntimeErrorCode::LedgerFailure,
                )
            })
            .and_then(|deadline| {
                ledger
                    .reconcile_prior_epoch_closes(owner_epoch, journal, deadline)
                    .map_err(|error| {
                        RuntimeHostError::relayed_fatal(
                            error.code(),
                            error.operation(),
                            RuntimeErrorCode::LedgerFailure,
                        )
                        .with_native_detail(format!("{error:?}"))
                    })
            });
        if let Err(mut original) = prior_epoch_recovery {
            let ledger_closed = close_ledger(ledger, &fatal).map_err(|error| {
                RuntimeHostError::relayed_fatal(
                    error.code(),
                    error.operation(),
                    RuntimeErrorCode::LedgerFailure,
                )
                .with_native_detail(format!("{error:?}"))
            });
            let owner_closed = config
                .clock
                .sample()
                .and_then(|now| owner.close(now.unix_ms));
            for result in [ledger_closed, owner_closed] {
                if let Err(secondary) = result {
                    original = original
                        .into_fatal()
                        .with_related_failure("prior_epoch_startup_cleanup", &secondary);
                }
            }
            return Err(original);
        }
        stages.end(StartStage::PriorEpochs);
        let listener = TcpListener::bind(config.bind_address).map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::RuntimeBindFailed,
                HostLocation::StartRuntimeHost,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        listener.set_nonblocking(true).map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::RuntimeListenerConfigFailed,
                HostLocation::StartRuntimeHost,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let local_address = listener.local_addr().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::RuntimeListenerAddressFailed,
                HostLocation::StartRuntimeHost,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        // Workflow #381 R6: the recovery timing, the writer's peak window and the shared
        // connection's wait window start here.
        let mut startup_recovery = StartupRecoveryTiming::default();
        ledger.take_writer_peak();
        database.take_connection_wait_peak();
        // Workflow #513 A1: the frame cleaner always runs (only a test holds it).
        let frame_cleaner_runs = config.frame_cleaner_runs();
        let prepared = (|| {
            let facts = timed(&mut startup_recovery.fact_store_ms, || {
                InstanceFactStore::recover(&ledger, Arc::clone(&state))
            })?;
            let performance_interval = performance
                .sample_interval()
                .or_else(|| frame_cleaner_runs.then_some(Duration::from_secs(2)));
            // #503 PERF-GATE-T, tests: a host whose test takes every tick itself starts no loop.
            #[cfg(test)]
            let performance_interval =
                performance_interval.filter(|_| !config.performance_ticks_held_for_test);
            let performance_control =
                PerformanceBalanceController::new(config.performance_control.clone())?;
            let info = RuntimeInfo::new(
                std::process::id(),
                local_address.ip().to_string(),
                local_address.port(),
                owner_epoch,
                started_at_unix_ms,
            )
            .map_err(|_| {
                RuntimeHostError::fatal(
                    SharedCode::RuntimeInfoInvalid,
                    HostLocation::StartRuntimeHost,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
            let info_path = config.state_root.join(RUNTIME_INFO_FILE);
            Ok::<_, RuntimeHostError>((
                facts,
                performance,
                performance_interval,
                performance_control,
                info,
                info_path,
            ))
        })();
        let (facts, performance, performance_interval, performance_control, info, info_path) =
            match prepared {
                Ok(prepared) => prepared,
                Err(original) => {
                    startup_recovery.writer = ledger.take_writer_peak();
                    startup_recovery.connection_longest_wait_ms =
                        Some(duration_ms(database.take_connection_wait_peak()));
                    println!("actingd startup_recovery {startup_recovery}");
                    // The aborted start is this summary's boundary: confirm it here so a
                    // failed commit reaches the caller instead of the ledger's own drop.
                    if let Err(error) = device_diagnostic::append_device_diagnostic_record(
                        &ledger,
                        &events,
                        owner_epoch,
                        actingcommand_contract::DeviceDiagnosticBudgetRecord::new(
                            owner_epoch,
                            actingcommand_contract::DeviceDiagnosticMode::Shadow,
                        ),
                    )
                    .and_then(|()| {
                        device_diagnostic::confirm_deferred_appends(
                            &ledger,
                            ledger.reply_timeout(),
                            HostLocation::AppendDeviceDiagnosticBudget,
                        )
                    }) {
                        return Err(device_diagnostic::summary_incomplete(
                            Some(original),
                            &error,
                        ));
                    }
                    return Err(original);
                }
            };
        let (runtime_facts, runtime_facts_dirty) = runtime_facts::recover_runtime_fact_store(
            &ledger,
            &events,
            owner_epoch,
            takeover,
            config.clock.sample()?.unix_ms,
            ledger.history_page_events(),
        )?;
        stages.end(StartStage::Facts);
        // Workflow #384 D2-S4 (D2 model §3.1, §3.2): L, the instant the instance facts finished
        // loading, and the marks of the recognition maintenance packages the start kept.
        let instance_facts_loaded_at_unix_ms = config.clock.sample()?.unix_ms;
        let fact_refresh_bindings =
            crate::fact_refresh::read_bindings(&config.recognition_packages);
        // Workflow #390 DISC-1: read the `startup_discovery` section while `config` is whole;
        // `HostShared` below moves some of its fields, and the provider startup uses this.
        let startup_discovery = startup_discovery_config(&config);
        // Since 0.12.194: read while `config` is whole too.
        let adb_server = config.adb_server();
        // Workflow #432 AGT-1b (design section 2): built with the shared state, before the start's
        // settlement writes records. AGT-T1: the real forwarder starts nothing when it is built.
        let agent_forward: Arc<dyn actingcommand_agent_forward::AgentForward> = Arc::new(
            actingcommand_agent_forward::RealForward::new(config.state_root.clone()),
        );
        #[cfg(test)]
        let agent_forward_held = config.agent_forward_for_test.is_some();
        #[cfg(test)]
        let agent_forward = config
            .agent_forward_for_test
            .clone()
            .unwrap_or(agent_forward);
        let agent_wake_shared = agent_wake::AgentWakeShared::new(
            config.config_manifest.as_ref(),
            &config.state_root,
            agent_forward,
        );
        #[cfg(test)]
        agent_wake_shared
            .worker_held_for_test
            .store(agent_forward_held, Ordering::Release);
        let shared = Arc::new(HostShared {
            owner_epoch,
            has_installation_claim: state_root_claim.is_some(),
            shutdown_target: info.shutdown_target(),
            lifecycle_admission: Mutex::new(lifecycle_admission),
            lifecycle_settled: Condvar::new(),
            scheduler: Arc::new(Mutex::new(scheduler)),
            policy: OnceLock::new(),
            performance: Mutex::new(performance),
            performance_control: Mutex::new(performance_control),
            frame_retention: Mutex::new(frame_cleaner_runs.then(|| {
                frame_retention::FrameRetention::new(
                    started_at_unix_ms,
                    actingcommand_ledger::FrameRetentionSwitches {
                        dedup_error: config.frame_retention_dedup_error,
                        dedup_lab: config.frame_retention_dedup_lab,
                    },
                )
            })),
            ledger_holds: ledger_holds::LedgerHoldsAtWork::default(),
            frame_store_floor: Arc::default(),
            frame_store_residency: Arc::default(),
            #[cfg(not(test))]
            process_memory: memory_status::live_process_memory(),
            #[cfg(test)]
            process_memory: config
                .process_memory_for_test
                .clone()
                .unwrap_or_else(memory_status::live_process_memory),
            #[cfg(test)]
            capture_memory_sample_for_test: config.capture_memory_sample_for_test,
            governance_write_gate: Mutex::new(()),
            connection_channels: Mutex::new(BTreeMap::new()),
            request_timings: request_timing::RequestTimings::new(),
            capture_timings: Mutex::new(capture_timing::CaptureTimingWindow::default()),
            fact_write_gate: Mutex::new(()),
            backend_selfcheck_availability_gate: Mutex::new(()),
            signature_write_gate: Mutex::new(()),
            // Workflow #513 A1: `shadow` is the one device diagnostic mode; no key chooses it.
            device_diagnostics: Mutex::new(device_diagnostic::DeviceDiagnosticBudget::new(
                owner_epoch,
                actingcommand_contract::DeviceDiagnosticMode::Shadow,
            )),
            detection_write_gate: Mutex::new(()),
            state_write_gate: Mutex::new(()),
            proposal_write_gate: Mutex::new(()),
            facts: Mutex::new(facts),
            runtime_facts: Mutex::new(runtime_facts),
            runtime_facts_dirty: AtomicBool::new(runtime_facts_dirty),
            maximum_frame_bytes: config.maximum_frame_bytes,
            policy_inputs: Mutex::new(config.policy_inputs),
            authoritative_policy_outcomes: Mutex::new(BTreeMap::new()),
            procedure_manifest: Mutex::new(config.procedure_manifest),
            verified_materials: Mutex::new(material_read::VerifiedMaterialCache::default()),
            approval_records: Mutex::new(crate::approval::ApprovalRecordsAt::default()),
            owner: Mutex::new(owner),
            ledger,
            artifacts,
            state,
            events,
            policy_wakes,
            #[cfg(any(test, feature = "test-hooks"))]
            event_subscriptions_for_test: AtomicU64::new(0),
            execution: OnceLock::new(),
            registered_instances: Mutex::new(BTreeMap::new()),
            monitor_registry: OnceLock::new(),
            queued_requests: Mutex::new(BTreeMap::new()),
            queue_terminals: Mutex::new(QueueTerminalStore::default()),
            #[cfg(test)]
            queue_operation_test_hook: Mutex::new(None),
            #[cfg(test)]
            policy_outcome_transition_test_hook: Mutex::new(None),
            #[cfg(test)]
            scheduled_policy_checkpoint_test_hook: Mutex::new(None),
            #[cfg(test)]
            contained_task_checkpoint_test_hook: Mutex::new(None),
            #[cfg(test)]
            lease_expiry_scan_test_gate: Mutex::new(()),
            #[cfg(test)]
            lease_expiry_test_checkpoints: Mutex::new(Vec::new()),
            #[cfg(test)]
            failure_outcomes_for_test: Mutex::new(BTreeMap::new()),
            #[cfg(test)]
            failure_details_for_test: Mutex::new(BTreeMap::new()),
            #[cfg(test)]
            run_parameters_for_test: Mutex::new(Vec::new()),
            trusted_policy_dispatches: Mutex::new(TrustedPolicyDispatchStore::default()),
            policy_dispatch_clocks: Mutex::new(BTreeMap::new()),
            policy_outcome_gate: Mutex::new(()),
            admission_guards: Mutex::new(BTreeMap::new()),
            queue_order_locks: Mutex::new(BTreeMap::new()),
            debug_runs: Mutex::new(BTreeMap::new()),
            observe_marks: Mutex::new(observation::ObserveMarks::default()),
            touch_history: Mutex::new(crate::touch_history::TouchHistory::default()),
            display_safe_area: Mutex::new(crate::display_safe_area::SafeAreaDeclarations::new(
                config.state_root.clone(),
            )),
            contained_runs: Mutex::new(BTreeMap::new()),
            stopped_runs: stop_instance_run::StoppedRuns::default(),
            external_steps: external_step::ExternalSteps::new(
                config.state_root.join("private"),
                config.adb_guard_root.clone(),
                adb_server,
            ),
            instance_activities: instance_activity::InstanceActivities::default(),
            routine_summary: routine_summary::RoutineSummaryShared::new(started_at_unix_ms),
            scheduling_pause: Mutex::new(SchedulingPauseTable::default()),
            scheduling_pause_persist_gate: Mutex::new(()),
            pause_expiry_attempts: Mutex::new(BTreeMap::new()),
            realtime_observers: Mutex::new(BTreeMap::new()),
            realtime_run_outs: Mutex::new(BTreeMap::new()),
            instance_table: Mutex::new(instance_table::InstanceTable::default()),
            instance_reassembler: config.instance_reassembler.clone(),
            instance_registry: OnceLock::new(),
            instance_change_gate: Mutex::new(()),
            instance_change_admissions: Mutex::new(Vec::new()),
            runner_change_gate: Mutex::new(()),
            #[cfg(test)]
            runner_change_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            instance_change_stop_for_test: Mutex::new(None),
            #[cfg(test)]
            removal_door_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            removal_instance_fault_for_test: AtomicBool::new(false),
            #[cfg(test)]
            queue_grant_hold_for_test: AtomicBool::new(false),
            #[cfg(test)]
            observation_guard_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            pause_persist_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            membership_hooks_for_test: Mutex::new(BTreeMap::new()),
            emulator_autostart_turn: Mutex::new(emulator_autostart::AutostartTurn::default()),
            emulator_autostart_reports: EmulatorAutostartReports::default(),
            emulator_host_placement: Mutex::new(emulator_host::PlacementAttempts::default()),
            emulator_host_kept: Mutex::new(None),
            emulator_watch: Mutex::new(emulator_watch::EmulatorWatch::default()),
            adb_gate: adb_gate::AdbGateWatch::new(config.adb_gate.clone()),
            #[cfg(test)]
            emulator_watch_polled: Condvar::new(),
            idle: Mutex::new(crate::idle_action::IdlePlanner::default()),
            agent_wake: agent_wake_shared,
            storage_watch: storage_watch::StorageWatch::default(),
            #[cfg(test)]
            idle_action_ended: Condvar::new(),
            #[cfg(test)]
            idle_action_finished_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            idle_rest_on_key_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            standby_identities_for_test: Mutex::default(),
            #[cfg(test)]
            network_connectivity_for_test: config.network_connectivity_for_test.clone(),
            #[cfg(test)]
            commit_sample_for_test: config.commit_sample_for_test.clone(),
            #[cfg(test)]
            physical_memory_for_test: config.physical_memory_for_test.clone(),
            #[cfg(test)]
            adb_baseline_wait_for_test: config.adb_baseline_wait_for_test,
            #[cfg(test)]
            query_runs_window_rows_for_test: config.query_runs_window_rows_for_test,
            #[cfg(test)]
            scheduling_pause_deadlines_for_test: config.scheduling_pause_deadlines_for_test,
            #[cfg(test)]
            scheduling_pause_retry_for_test: config.scheduling_pause_retry_for_test,
            #[cfg(test)]
            configured_start_driven_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            pause_release_lease_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            pause_release_lease_meetings_for_test: AtomicU64::new(0),
            #[cfg(test)]
            pause_guard_taken_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            pause_check_failed_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            pause_check_failures_for_test: AtomicU64::new(0),
            #[cfg(test)]
            pause_expiry_failures_for_test: AtomicU64::new(0),
            #[cfg(test)]
            displacement_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            midway_expiry_lift_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            unquiet_resume_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            hand_back_close_refusals_for_test: Mutex::new(VecDeque::new()),
            #[cfg(test)]
            hand_back_question_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            resume_lifting_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            pause_request_guard_taken_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            held_pause_record_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            autostart_claim_request_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            autostart_last_read_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            autostart_claim_granted_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            recognition_admission_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            rung_step_check_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            renewal_refusal_for_test: Arc::new(Mutex::new(None)),
            #[cfg(test)]
            aimed_press_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            contained_settlement_unrecorded_for_test: config
                .contained_settlement_unrecorded_for_test,
            #[cfg(test)]
            contained_settlement_reads_for_test: Mutex::new(
                contained_task::ContainedSettlementReads::default(),
            ),
            #[cfg(test)]
            idle_state_unkept_for_test: config.idle_state_unkept_for_test,
            host_claim_work: Mutex::new(BTreeMap::new()),
            instance_workers: Mutex::new(host_claims::InstanceWorkers::default()),
            policy_runs_in_flight: Mutex::new(policy_lanes::PolicyRunsInFlight::default()),
            #[cfg(any(test, feature = "test-hooks"))]
            policy_lane_hook_for_test: Mutex::new(None),
            #[cfg(any(test, feature = "test-hooks"))]
            policy_sample_hook_for_test: Mutex::new(None),
            #[cfg(any(test, feature = "test-hooks"))]
            policy_snapshot_changes_for_test: AtomicU64::new(0),
            #[cfg(test)]
            policy_inputs_read_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            policy_projection_not_ready_for_test: AtomicU64::new(0),
            policy_evaluation_skips: Mutex::new(policy_dispatch::PolicyEvaluationSkips::default()),
            #[cfg(any(test, feature = "test-hooks"))]
            pause_lane_wait_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            worker_panic_for_test: AtomicBool::new(false),
            #[cfg(test)]
            refuse_ladder_claims_for_test: AtomicBool::new(false),
            #[cfg(test)]
            ladder_claims_refused_for_test: AtomicU64::new(0),
            #[cfg(test)]
            frame_extent_fault_for_test: AtomicBool::new(false),
            #[cfg(test)]
            calibration_candidates: AtomicU64::new(0),
            #[cfg(test)]
            calibration_tick: Mutex::new(None),
            #[cfg(test)]
            action_seed_reuse_for_test: AtomicU64::new(0),
            #[cfg(test)]
            run_object_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            step_reopen_for_test: AtomicU64::new(0),
            #[cfg(test)]
            finalizing_open_step_for_test: AtomicBool::new(false),
            #[cfg(test)]
            breach_warning_refusal_for_test: AtomicBool::new(false),
            #[cfg(test)]
            record_write_failure_for_test: Mutex::new(None),
            #[cfg(test)]
            route_refusal_for_test: AtomicBool::new(false),
            #[cfg(test)]
            linear_detail_refusal_for_test: AtomicBool::new(false),
            #[cfg(test)]
            realtime_record_refusal_for_test: AtomicBool::new(false),
            #[cfg(test)]
            realtime_row_refusal_for_test: AtomicBool::new(false),
            #[cfg(test)]
            hand_over_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            touch_responses_for_test: Mutex::new(std::collections::VecDeque::new()),
            #[cfg(test)]
            run_failure_detail_sync_failure_for_test: AtomicBool::new(false),
            #[cfg(test)]
            held_package_windows_for_test: Mutex::new(None),
            #[cfg(test)]
            ppocr_seal_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            fence_failure_for_test: AtomicBool::new(false),
            #[cfg(test)]
            config_persist_failure_for_test: AtomicBool::new(false),
            #[cfg(test)]
            switch_entries_for_test: AtomicU64::new(0),
            #[cfg(test)]
            member_close_failure_for_test: AtomicBool::new(false),
            #[cfg(test)]
            switch_off_for_test: AtomicBool::new(false),
            #[cfg(test)]
            switch_renewal_refusal_for_test: AtomicBool::new(false),
            #[cfg(test)]
            run_failure_after_switch_for_test: AtomicBool::new(false),
            #[cfg(test)]
            granted_token_release_for_test: AtomicBool::new(false),
            #[cfg(test)]
            switch_steps_failure_for_test: AtomicBool::new(false),
            #[cfg(test)]
            direct_run_terminal_release_off_for_test: AtomicBool::new(false),
            start_pause_unapplied: Mutex::new(BTreeSet::new()),
            switch_cooldowns: Mutex::new(BTreeMap::new()),
            switch_failing: Mutex::new(BTreeMap::new()),
            device_fronts: Mutex::new(BTreeMap::new()),
            recovery_ladders: Mutex::new(BTreeMap::new()),
            ladder_busy_holds: Mutex::new(BTreeMap::new()),
            resource_fences: Mutex::new(BTreeMap::new()),
            unavailable_instances: Mutex::new(BTreeMap::new()),
            entry_blocks: Mutex::new(entry_blocks::EntryBlocks::default()),
            person_waits: Mutex::new(BTreeMap::new()),
            failure_pairs: Mutex::new(crate::failure_pacing::FailurePairs::default()),
            reading_misses: Mutex::new(reading_misses::ReadingMisses::default()),
            session_deaths: Mutex::new(BTreeSet::new()),
            device_links: Mutex::new(device_link::DeviceLinks::default()),
            device_states: Mutex::new(device_state::DeviceStates::default()),
            runtime_config: Mutex::new(actingcommand_runtime_config::EffectiveConfig::default()),
            config_override_gate: Mutex::new(()),
            recovery_ladder_config: Mutex::new(None),
            stability_counter: Mutex::new(recovery_ladder::StabilityCounter::default()),
            unclassified_codes: Mutex::new(BTreeSet::new()),
            blackout_silence: Mutex::new(blackout_silence::BlackoutSilence::default()),
            catalog_read_facts: Mutex::new(Arc::default()),
            #[cfg(test)]
            performance_hold_for_test: AtomicBool::new(false),
            #[cfg(test)]
            mapp1c_off_for_test: AtomicBool::new(false),
            #[cfg(test)]
            mapp1d_off_for_test: AtomicBool::new(false),
            #[cfg(test)]
            device_hold_failure_for_test: AtomicBool::new(false),
            #[cfg(test)]
            performance_suspended_for_test: Mutex::new(BTreeSet::new()),
            #[cfg(test)]
            ladder_after_release_for_test: Mutex::new(BTreeSet::new()),
            start_preparations_held: Mutex::new(BTreeMap::new()),
            expired_lease_closes: Mutex::new(BTreeMap::new()),
            #[cfg(test)]
            close_isolates_off_for_test: AtomicBool::new(false),
            #[cfg(test)]
            refused_close_record_failure_for_test: AtomicBool::new(false),
            #[cfg(test)]
            unreadable_goal_edit_for_test: AtomicBool::new(false),
            #[cfg(test)]
            goal_record_roots_for_test: Mutex::new(None),
            #[cfg(test)]
            resource_close_hook_for_test: Mutex::new(None),
            #[cfg(test)]
            ladder_hand_offs_withheld_for_test: AtomicU64::new(0),
            #[cfg(test)]
            monitor_loop_held_for_test: AtomicBool::new(false),
            fact_refresh_bindings: Mutex::new(Arc::new(fact_refresh_bindings)),
            #[cfg(test)]
            fact_refresh_hooks_for_test: Mutex::new(
                standard_pack_schedule::FactRefreshHooksForTest::default(),
            ),
            instance_facts_loaded_at_unix_ms,
            book_use: resource_book::BookUse::default(),
            start_facts: Mutex::new(start_report_read::StartFacts::new(
                started_at_unix_ms,
                &timing,
                timeout_ms,
                ledger_open_slow.is_some(),
            )),
            fact_refresh_recorder: Mutex::new(
                crate::fact_refresh_transitions::FactRefreshRecorder::default(),
            ),
            settled_holds: Mutex::new(actingcommand_execution_kernel::SettledHolds::default()),
            standard_packs: standard_pack::StandardPackRoots::new(
                config.standard_packs_root,
                config.standard_pack_schedule.then(|| {
                    standard_pack_schedule::StandardPackWorkbench::new(
                        config.config_manifest.as_ref(),
                    )
                }),
            ),
            scheduled_resolutions: Mutex::new(BTreeMap::new()),
            lift_checks: crate::suspension_lift::LiftChecks::default(),
            pack_admission: crate::pack_admission::PackAdmission::new(
                config.runtime_commit.clone(),
            ),
            #[cfg(test)]
            pack_admission_hold_for_test: config.pack_admission_hold_for_test.clone(),
            #[cfg(test)]
            scheduling_terminal_append_failures: AtomicU64::new(0),
            #[cfg(test)]
            contained_task_stability_persistence_failures: AtomicU64::new(0),
            #[cfg(test)]
            contained_task_ocr_failure_persistence_failures: AtomicU64::new(0),
            #[cfg(test)]
            policy_outcome_projection_failures: AtomicU64::new(0),
            #[cfg(test)]
            policy_outcome_projection_position_override: AtomicU64::new(0),
            #[cfg(test)]
            policy_condition_for_test: Mutex::new(None),
            #[cfg(test)]
            fail_policy_execution_append_once_for_test: AtomicBool::new(false),
            #[cfg(test)]
            fail_policy_run_budget_end_once_for_test: AtomicBool::new(false),
            #[cfg(test)]
            break_in_failure_for_test: Mutex::new(None),
            #[cfg(test)]
            pacing_factor_pins_for_test: Mutex::new(BTreeMap::new()),
            #[cfg(test)]
            pacing_stage_pins_for_test: Mutex::new(BTreeMap::new()),
            next_connection_id: AtomicU64::new(1),
            clock: Arc::clone(&config.clock),
            clock_origin_monotonic_ms: clock_origin.monotonic_ms,
            clock_origin_instant,
            fatal,
            pause_carry_ons: Mutex::new(Vec::new()),
            own_handle: OnceLock::new(),
            live_views: live_view::LiveViews::default(),
            live_pictures: Arc::default(),
            live_controls: Mutex::default(),
        });
        // #480 PG-2c: the handle a standing pause's request gives the thread that carries its
        // stages on; weak, so that the host's close still owns the last reference.
        let _ = shared.own_handle.set(Arc::downgrade(&shared));
        let mut host = Self {
            info,
            info_path,
            owner_released_by_exit: released_by_exit,
            ledger_opened,
            ledger_open_slow,
            state_root_claimed: state_root_claim
                .as_ref()
                .filter(|claim| claim.placed)
                .map(|_| Outcome::new(HostCode::StateRootClaimed).path(&config.state_root)),
            scheduling_pause_restore: Vec::new(),
            monitor_registry_restore: Vec::new(),
            emulator_autostart_reports: shared.emulator_autostart_reports(),
            shared: Some(Arc::clone(&shared)),
            accept_thread: None,
            sweep_thread: None,
            monitor_thread: None,
            performance_thread: None,
            performance_probe_thread: None,
            pack_admission_thread: None,
            start_read_log,
            #[cfg(test)]
            startup_recovery: StartupRecoveryTiming::default(),
            #[cfg(test)]
            start_stages: crate::recovery_timing::StartStageTimes::default(),
        };
        let prepared = (|| {
            // #411 A34: from here on an Artifact admission re-samples a stale capacity fact.
            lock(&shared.performance, HostLocation::StartRuntimeHost)?
                .install_capacity_resampler(HostShared::capacity_resampler(&shared))?;
            shared.synchronize_fact_store()?;
            shared.invalidate_install_transition_facts()?;
            // Workflow #453 S11: the fact follows the record. The claim this start placed is
            // mirrored once into the ledger as the tagged runtime fact
            // `host.state_root_installation` (its time and who claimed); a record of this
            // installation that an earlier start placed is mirrored from the record, once, when
            // the fact store holds no such fact (that start failed between the record and the
            // fact). Neither repeats the daemon line. Workflow #453 S12 (ruling 5): the start
            // compares the record's claim (its time and owner epoch) with the latest such fact and
            // records the claim whenever they differ, so after a hand-over by `actingd
            // claim-state-root` (the ledger still holding the old claim's fact) the next start
            // records the new claim once, with the old claim's time, and a restart nothing more.
            if let Some(claim) = &state_root_claim {
                let stored = lock(
                    &shared.runtime_facts,
                    HostLocation::RecordStateRootInstallation,
                )?
                .get(
                    &RuntimeFactScope::Runtime,
                    state_root_installation::STATE_ROOT_INSTALLATION_FACT_KEY,
                )
                .cloned();
                if let Some(record) =
                    state_root_installation::fact_for_start(claim, stored.as_ref())
                {
                    shared.record_runtime_fact(record)?;
                }
            }
            if let Some(released) = released_by_exit {
                shared.append_lifecycle_observed(released.phase(), EventLinksDraft::default())?;
            }
            let accept_shared = Arc::clone(&shared);
            let maximum_frame_bytes = config.maximum_frame_bytes;
            let io_timeout = config.io_timeout;
            #[cfg(feature = "test-observation")]
            let accept_observation_owner = crate::test_observation::current_observation_owner();
            host.accept_thread = Some(
                thread::Builder::new()
                    .name("actingcommand-runtime-ipc".to_string())
                    .spawn(move || {
                        #[cfg(feature = "test-observation")]
                        let _observation_owner = crate::test_observation::enter_observation_owner(
                            accept_observation_owner,
                        );
                        accept_loop(listener, accept_shared, maximum_frame_bytes, io_timeout)
                    })
                    .map_err(|_| {
                        RuntimeHostError::fatal(
                            HostCode::RuntimeAcceptSpawnFailed,
                            HostLocation::StartRuntimeHost,
                            RuntimeErrorCode::RuntimeHalted,
                        )
                    })?,
            );
            shared.check_install_preparation()?;
            stages.end(StartStage::Shared);
            let preparation_boundary = || shared.check_install_preparation();
            let mut provider_startup = crate::ProviderStartup {
                ledger: &shared.ledger,
                events: &shared.events,
                owner_epoch,
                links: shared.events.system_links()?,
                preparation_boundary: &preparation_boundary,
                clock: &shared.clock,
                startup_discovery: startup_discovery?,
                instance_registry: None,
            };
            let provider = assemble(&mut provider_startup)?;
            // Workflow #513 B1-1b: the backend table's registration of one instance while the
            // Runtime runs, when the provider offered one; none leaves every apply refused.
            if let Some(registry) = provider_startup.instance_registry.take() {
                installation::set_prepared(&shared.instance_registry, registry)?;
            }
            installation::set_prepared(
                &shared.execution,
                ExecutionKernel::new(Arc::clone(&provider)),
            )?;
            shared.check_install_preparation()?;
            // Workflow #390 九处-1: the start's discovery ended inside `assemble`.
            let discovered_at_unix_ms = shared.clock.sample()?.unix_ms;
            let mut registered_instances =
                initial_registered_instances(provider.as_ref(), discovered_at_unix_ms)?;
            // #503 NOISE-A (register §1.552): from here on the process sampler counts the
            // processes the registered instances run as owned. No rebinding changes an
            // instance's installation, so a start hands them over once.
            let resolved = provider
                .instance_aliases()
                .iter()
                .filter_map(|alias| provider.resolve(alias))
                .collect::<Vec<_>>();
            lock(&shared.performance, HostLocation::StartRuntimeHost)?
                .hand_over_owned_images(crate::performance::owned_process_images(&resolved));
            drop(provider);
            // Since 0.12.200 (`emulator_name.rs`): the emulator each entry's number names now against the
            // one it was last bound to, before this start records its own bindings.
            let name_warnings =
                shared.compare_emulator_names_on_start(&mut registered_instances)?;
            stages.end(StartStage::Provider);
            let startup_packages = startup_package::resolve_startup_packages(
                &config.startup_packages,
                &registered_instances,
            )?;
            let emulator_autostart = emulator_autostart::resolve_emulator_autostart(
                &config.emulator_autostart,
                &registered_instances,
            )?;
            let stuck_recovery = recovery_ladder::resolve_stuck_recovery(
                &config.stuck_recovery,
                &registered_instances,
            )?;
            // Workflow #513 B1-0 (`instance_table.rs`): what the configuration gives each
            // registered instance, from which the start takes each one's record when it admits it.
            let instance_settings = instance_table::StartInstanceSettings {
                file_positions: instance_table::file_positions(
                    &config.instance_order,
                    &config.emulator_autostart,
                    &registered_instances,
                ),
                startup_packages,
                emulator_autostart,
                stuck_recovery,
                resource_packages: &config.resource_packages,
                device_keys: &config.device_keys,
                device_group_names: &config.device_group_names,
                start_paused: &config.start_paused,
            };
            // Workflow #422 LN-4 (`contracts/ledger-observer.md` §11.5, §11.6): the seeding's
            // marker decides whether the monitor registry and the policy host's decision memory
            // load from their tagged records or are seeded once (Workflow #513 A3 retired the
            // agent dispatcher, the third).
            let tagged_start = TaggedStart::read(&shared.ledger)?;
            // Workflow #421 INST-2: whether this start loads or seeds, for `StartReport`.
            shared.note_start_tagged_state(tagged_start == TaggedStart::Seed)?;
            // Workflow #422 LN-4: a root's first start has no earlier epoch to seed and writes
            // no marker; read before this start's own start record.
            let earlier_start = crate::tagged_state::earlier_start(&shared.ledger)?;
            stages.end(StartStage::Resolve);
            // Workflow #381 R6: each recovery step is timed, and the line is printed whether
            // the recovery succeeds or fails.
            let recovery_started = Instant::now();
            let recovered = (|| {
                let monitor_registry = timed(&mut startup_recovery.monitor_registry_ms, || {
                    let aliases = registered_instances
                        .values()
                        .map(|instance| instance.instance_alias.clone());
                    match tagged_start {
                        TaggedStart::Load { .. } => MonitorRegistry::load(
                            &config.state_root,
                            aliases,
                            owner_epoch,
                            &shared.ledger,
                            &shared.events,
                        ),
                        TaggedStart::Seed => MonitorRegistry::open(
                            &config.state_root,
                            aliases,
                            owner_epoch,
                            &shared.ledger,
                            &shared.events,
                        ),
                    }
                })?;
                let mut policy = timed(&mut startup_recovery.policy_host_ms, || {
                    PolicyHost::open(
                        &config.state_root,
                        Arc::clone(&shared.state),
                        &shared.ledger,
                        config.policy_cadence.clone(),
                        &shared.events,
                        tagged_start,
                    )
                })?;
                // Workflow #427-B: every evaluation applies the configured limit of concurrent
                // policy runs; Workflow #429 R-2: the configuration's value in effect when it
                // carries the key, this one otherwise.
                policy.set_max_concurrent_runs(config.performance_control.max_concurrent_runs());
                // Workflow #503 FACT-R fix round 1 (review F1): the facts the active catalog's
                // conditions read, before any publication of this start can plan a reclamation;
                // every catalog transition replaces them.
                *lock(&shared.catalog_read_facts, HostLocation::LoadActiveCatalog)? = Arc::new(
                    policy
                        .active_loaded()
                        .map(|active| crate::fact_store::CatalogReadFacts::of(active.compiled()))
                        .unwrap_or_default(),
                );
                // ROUT-L RL-1b (model §3.4): in composer mode the procedures of the active
                // composed generation are scheduled runs too, so a run a stop cut is told apart
                // as the configured ones are.
                let scheduled_procedures = if config.standard_pack_schedule {
                    let mut procedures = config.scheduled_procedures.clone();
                    if let Some(active) = policy.active_loaded()
                        && active.generation().catalog_id()
                            == actingcommand_policy::STANDARD_PACKS_CATALOG_ID
                    {
                        procedures.extend(
                            active
                                .compiled()
                                .catalog()
                                .tasks
                                .tasks
                                .iter()
                                .map(|task| task.procedure_ref.clone()),
                        );
                    }
                    procedures
                } else {
                    config.scheduled_procedures.clone()
                };
                let unsettled_dispatches =
                    timed(&mut startup_recovery.policy_dispatches_ms, || {
                        #[cfg(test)]
                        let _around = around_read_for_test(&AROUND_START_SETTLEMENT);
                        // Workflow #369 E3 (#670 review H-1): a cut run gets its missing release
                        // before the reconciliation settles it; a run whose lease already ended
                        // gets none and is settled from that end.
                        let ended_without_release = shared.recover_unreleased_policy_runs(
                            &policy,
                            &registered_instances,
                            &scheduled_procedures,
                        )?;
                        let mut settlement = policy_outcome::StartSettlement {
                            unsettled: Vec::new(),
                            settled_late: Vec::new(),
                            #[cfg(test)]
                            refuse_run_for_test: config.settlement_refusal_for_test,
                        };
                        // Workflow #386 SR-2b-1: a run settled from its terminal here decides
                        // its `condition` as the live settlement would.
                        let rerun_rule =
                            startup_rerun_condition_rule(config.config_manifest.as_ref())?;
                        reconcile_policy_dispatches(
                            &mut policy,
                            &shared.ledger,
                            &shared.events,
                            &ended_without_release,
                            &mut settlement,
                            &rerun_rule,
                        )?;
                        // UNSET-2 (register §1.296): a dispatch an earlier start refused and this
                        // start settled is recorded once, with who closed it and why.
                        shared.record_late_settlements(&settlement.settled_late)?;
                        // #670 final review (Fail Loud): a scheduled dispatch still open here is
                        // recorded, never left silently.
                        shared.record_open_scheduled_dispatches(&policy, &scheduled_procedures)?;
                        Ok::<_, RuntimeHostError>(settlement.unsettled)
                    })?;
                let authoritative_policy_outcomes =
                    timed(&mut startup_recovery.policy_outcomes_ms, || {
                        recover_authoritative_policy_outcomes(&policy, &shared.ledger)
                    })?;
                // Workflow #442 REM-1 (register §1.326): in composer mode the procedure bindings of
                // the active composed generation, put in place as the scheduler workbench's first
                // check puts them, so the remedy table below is built from the composed packages;
                // that check then does not adopt the generation again.
                shared.adopt_standard_pack_generation_on_start(&policy)?;
                // Workflow #411 B15 R4 (model-b15 §7.8, §9.1): the remedy table, the outcome keys
                // of the latest runs of tasks that declare a remedy and the remedy signals, once
                // the dispatches are settled.
                let remedy_manifest = lock(
                    &shared.procedure_manifest,
                    HostLocation::ReadProcedureManifest,
                )?
                .clone();
                let remedy_instances = lock(&shared.policy_inputs, HostLocation::ReadPolicyInputs)?
                    .as_ref()
                    .map(|inputs| inputs.facts().instances.clone())
                    .unwrap_or_default();
                policy_outcome::recover_remedy_state(
                    &mut policy,
                    &shared.ledger,
                    remedy_manifest.as_ref(),
                    &remedy_instances,
                    shared.clock.sample()?.unix_ms,
                )?;
                let policy_dispatch_clocks = policy
                    .recovered_dispatch_clocks()?
                    .into_iter()
                    .map(|(decision_id, admitted_at_unix_ms)| {
                        (
                            decision_id,
                            PolicyDispatchClock::recovered(admitted_at_unix_ms),
                        )
                    })
                    .collect::<BTreeMap<_, _>>();
                timed(&mut startup_recovery.approvals_ms, || {
                    ApprovalProjection::recover(&shared.ledger, Arc::clone(&shared.state))
                })?;
                timed(&mut startup_recovery.runtime_state_ms, || {
                    reconcile_runtime_state(&shared.state, &shared.ledger, &shared.events)
                })?;
                // Workflow #513 A3: the agent dispatcher's step is retired; a ledger's `agent.*`
                // records, a session that never ended among them, are history no start reads.
                Ok::<_, RuntimeHostError>((
                    monitor_registry,
                    policy,
                    authoritative_policy_outcomes,
                    policy_dispatch_clocks,
                    unsettled_dispatches,
                ))
            })();
            if recovered.is_ok() {
                startup_recovery.recovery_ms = Some(elapsed_ms(recovery_started));
            }
            startup_recovery.writer = shared.ledger.take_writer_peak();
            startup_recovery.connection_longest_wait_ms =
                Some(duration_ms(database.take_connection_wait_peak()));
            println!("actingd startup_recovery {startup_recovery}");
            #[cfg(test)]
            {
                host.startup_recovery = startup_recovery;
            }
            let (
                mut monitor_registry,
                mut policy,
                authoritative_policy_outcomes,
                policy_dispatch_clocks,
                unsettled_dispatches,
            ) = recovered?;
            shared.note_start_recovery(startup_recovery.recovery_ms)?;
            stages.end(StartStage::Recovery);

            shared.check_install_preparation()?;
            let started = append_runtime_start_event(
                &shared.ledger,
                &shared.events,
                &config.state_root,
                takeover,
                actingcommand_contract::DeviceDiagnosticMode::Shadow,
            )?;
            append_instance_binding_events(&shared.ledger, &shared.events, &registered_instances)?;
            shared.record_start_name_warnings(name_warnings)?;
            stages.end(StartStage::StartEvent);
            #[cfg(test)]
            let _around = around_read_for_test(&AROUND_START_CONFIGURE);
            if tagged_start == TaggedStart::Seed {
                seed_tagged_state(&shared, &mut policy, &mut monitor_registry, earlier_start)?;
            }
            #[cfg(test)]
            if config.fail_after_start_event_for_test {
                return Err(RuntimeHostError::fatal(
                    crate::codes::test_spellings::TestCode::StartFailedAfterStartEventForTest,
                    crate::codes::test_spellings::TestLocation::FailStartAfterStartEventForTest,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
            installation::set_prepared(&shared.policy, Mutex::new(policy))?;
            // Workflow #513 B1-3a: each alias whose monitor the load dropped, the alias not
            // configured, as a daemon line (as the restore's dropped pauses are); the coordinator's
            // ruling 84: each such monitor cleared on record, so the next start drops nothing.
            monitor_registry.clear_dropped(&shared.ledger, &shared.events)?;
            host.monitor_registry_restore = monitor_registry.dropped_outcomes();
            installation::set_prepared(&shared.monitor_registry, Mutex::new(monitor_registry))?;
            // Workflow #513 B1-0 (`instance_table.rs`): each registered instance admitted once, in
            // id order, its record into the instance table and its registration into the
            // registered set, where the start set the separate maps before; nothing is recorded.
            for instance in registered_instances.into_values() {
                let record = instance_settings.record_of(&instance);
                shared.admit_instance_on_start(instance, record)?;
            }
            shared.end_instance_admission_on_start()?;
            *lock(
                &shared.authoritative_policy_outcomes,
                HostLocation::PreparePolicyOutcomes,
            )? = authoritative_policy_outcomes;
            *lock(
                &shared.policy_dispatch_clocks,
                HostLocation::PreparePolicyClocks,
            )? = policy_dispatch_clocks;
            shared.seed_policy_instance_facts()?;
            // UPD-1 (design §3.3): `health.application.update_required` false for each configured
            // instance without a record.
            shared.seed_application_update_facts()?;
            // MAINT-HOLD: `health.application.maintenance` 0 for each configured instance without
            // a record; a count a run left is kept.
            shared.seed_maintenance_facts()?;
            // Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, rulings 7 and 11): every
            // row in force of each resource book the store holds ends (`restart`), its instance's
            // device attached or not; a failure of a book's write is a warning and never stops the
            // start.
            shared.end_resource_books_on_start()?;
            // #479 PERSON fix round 1: the instances that wait for a person, as the store holds
            // their fact, before any gate reads them (nothing is seeded: a restart keeps the wait).
            shared.load_person_waits()?;
            // Workflow #387 D1b: the configuration facts, and the instruction values restored
            // before any instance is prepared.
            if let Some(config_manifest) = &config.config_manifest {
                shared.start_runtime_config(config_manifest, config.config_selection.as_ref())?;
                // Workflow #513: the capacity thresholds in effect, an instruction value included,
                // as soon as they are restored; the start's first capacity check
                // (`preflight_capacity`) read the file's.
                shared.refresh_capacity_thresholds(None)?;
                // Workflow #454 (register §1.348): `config.start`, what this start found, with the
                // configuration facts: the installer reads it before a stop, so that the next
                // start's designed seeding (LN-4) passes its check `no_seeding`.
                shared.record_config_start(
                    owner_epoch,
                    !earlier_start,
                    tagged_start == TaggedStart::Seed,
                )?;
            }
            // #402 HS-2 (design HS-M §3.8): the backends in effect, a restored instruction's
            // included, written into the registry before any instance is prepared; no session
            // exists yet, so no device is touched.
            shared.apply_restored_backends()?;
            // Workflow #389 MCP-9a (register A5): the active policy catalog generation, re-observed
            // as every `config.` fact is.
            shared.record_config_catalog()?;
            // Workflow #387 D1c: the `recovery_ladder` section in effect (the defaults file's
            // for a host started without a manifest), read and checked before any instance is
            // prepared.
            shared.refresh_ladder_config()?;
            // Workflow #386 SR-4a3: the active catalog's `maintenance` events, before any instance
            // is prepared (a failed daemon-start preparation's ladder reads its blackouts).
            shared.refresh_blackout_catalog(true)?;
            // LN-9 (#422): the scrub's rate in effect, an instruction value included.
            shared.refresh_ledger_scrub_rate()?;
            // Workflow #407 PF-1: the stream chunk in effect, an instruction value included.
            shared.refresh_stream_admit_chunk()?;
            // The console's live view, S6 (since 0.12.190): the entries of
            // `live_view.display_stream.instances` in effect that do nothing, a daemon line each.
            shared.warn_unusable_displays()?;
            // Workflow #373 NAV-6 (M-373 §7): every standard-pack game root, read and recorded;
            // a broken one never stops the start.
            shared.register_standard_packs_on_start()?;
            // ISO-START-1 (#419; register §1.301): a pair whose settlement facts the store
            // refuses is that pair's alone: recorded and skipped, never the start's end; one
            // refused for another reason than a stale record holds its instance below.
            let skipped_settlement_facts = shared.record_policy_settlement_facts_on_start()?;
            // Workflow #386 SR-2b-1 (fix round 1, review L3): the `policy_rerun_exhausted`
            // records the start's reconciliation queued, recorded here so a stop before the first
            // evaluation cannot lose them. Those runs are settled already, so a failure here is
            // fatal, as at the live settlement.
            let rerun_signals = lock(shared.policy()?, HostLocation::RecordPolicyPlanningSignal)?
                .take_rerun_signals();
            for signal in rerun_signals {
                shared
                    .record_policy_planning_signal(signal)
                    .map_err(RuntimeHostError::into_fatal)?;
            }
            // PAUSE-LOUD (`contracts/policy-suspension.md`, "Telling a pause"): the pauses the
            // start's reconciliation settled, written and told; then each pair the restored
            // decision memory holds paused whose record the planning-signal projection lacks (a
            // pause settled before this build, or one a stop cut off before its record), told
            // once. Fatal for the same reason as above.
            shared
                .record_pause_signals()
                .map_err(RuntimeHostError::into_fatal)?;
            // A pause lifted by hand (`contracts/policy-suspension.md`, "Lifting (R19)"): each
            // pause the restored decision memory holds whose lift is recorded is lifted again,
            // before the pauses are told, so a lifted pause is neither held nor told.
            shared.restore_lifted_pauses_on_start()?;
            shared
                .tell_held_pauses_on_start()
                .map_err(RuntimeHostError::into_fatal)?;
            stages.end(StartStage::Configure);
            // The scheduler reconciliation above precedes direct-run settlement; both
            // complete before background execution or root admission (#351 / #352).
            // #405 N-2: the start anchors the idle record is bound to.
            let start_anchors = shared.settle_previous_epoch_contained_runs()?;
            stages.end(StartStage::Settlement);
            shared.check_install_preparation()?;
            host.scheduling_pause_restore =
                shared.restore_scheduling_pauses(previous_owner_epoch)?;
            shared.note_start_pauses(&host.scheduling_pause_restore)?;
            // IDLE-1P (#405): the instances the idle action closed and their wakes, as the pauses
            // are restored and before any instance is prepared; after an earlier start that kept
            // none, or whose record a start other than the last one that completed its settlement
            // wrote (review M-2: an older build ran in between; #405 N-2: the record is bound to
            // that start's anchor, not to the latest owner), every instance with an idle action
            // counts as closed, never as open.
            shared.restore_idle_state(previous_owner_epoch, start_anchors)?;
            // #428 SCHED-C1d (register §1.299 SC1-11): the capped episodes of `host.capped_episodes`
            // the start keeps by the anchor rule, before the first evaluation; a value it drops is
            // a warning and never stops the start.
            shared.restore_capped_episodes(start_anchors)?;
            // Workflow #432 AGT-1b: the rows of `host.agent_wake`; one left in `sending` is
            // `unknown` and is never sent again. A record this build cannot read never stops a
            // start.
            shared.restore_agent_wake()?;
            // Since 0.12.205: with a rule that names `runtime_started`, this start is a candidate itself
            // after a crash or with another build; nothing without one.
            shared.offer_start_wake(&started, takeover, config.runtime_commit.as_deref())?;
            // Workflow #369 E3 (coordinator ruling on #670, safety net): each dispatch the start
            // could not settle is recorded and its instance paused, after the persisted pauses
            // are restored and before any instance is prepared. Incident 12-27: it waives the reply
            // limit itself, but for one read: a run's earlier record not read in time holds the
            // instance and says why (UNSET-1), which is no failed start.
            drop(start_waiver);
            shared.hold_unsettled_dispatches(&unsettled_dispatches)?;
            let _start_waiver = shared.ledger.waive_reply_limit();
            // ISO-START-1 (#419; register §1.301): each instance whose pair's settlement facts the
            // start refused for another reason than a stale record is held as those are.
            shared.hold_skipped_settlement_fact_instances(&skipped_settlement_facts)?;
            // Workflow #453 S2 (`contracts/scheduling-pause.md`, "Pauses held at a first start"):
            // each entry that declares `start_paused` and that `host.start_pause_applied` does not
            // name yet is held with `instance.added`, its pause recorded before its applied row,
            // after the restore (an installer-held start's too) and before any instance is
            // prepared; one a pause of another reason holds keeps that pause and is not applied
            // (fix 1: the release of that pause holds it). Nothing without the member.
            shared.hold_start_paused_instances()?;
            stages.end(StartStage::Restore);
            // Workflow #369 W-2: the instance workers exist before the daemon-start preparation,
            // so a failed preparation's ladder already has one.
            host_claims::spawn_instance_workers(&shared)?;
            shared.prepare_physical_instances_on_start()?;
            // Since 0.12.194 (`contracts/linear-steps.md`, "The adb guard"): with an external runner
            // configured, an adb server that cannot be told is said now, after the instances'
            // preparation, whose adb commands start one where there is none.
            shared.check_adb_server_on_start()?;
            // #411 A67-R: a preparation whose frame store opened on the floor is in the daemon's
            // log and the ledger before the start goes on.
            shared.record_frame_store_floor_entries()?;
            // FOREIGN-WRITE fix round 1: the vendor output's warnings so far (the start's own sink
            // that did not open, a preparation's), likewise.
            shared.record_vendor_output_warnings()?;
            // #422 QR-1: a ledger without its reader pool is said as a warning.
            shared.report_ledger_reader_pool_fallback();
            shared.check_install_preparation()?;
            stages.end(StartStage::Instances);
            // W2-B (0.12.26; review W1-6 M1): each startup package the restored idle record keeps
            // as queued behind a pause (the Runtime stop dropped its claim) is queued again, after
            // the daemon-start preparation, behind the restored pause.
            shared.requeue_startup_packages_on_start()?;
            // Workflow #398 RD-2 (model-398 §4.1): the device-link watch of the bound handsets,
            // after their daemon-start preparation; none without a bound handset.
            device_link::start(&shared)?;
            // Workflow #398 RD-5b (model-398 §7.2): the device-state sampling of the bound
            // handsets; none without a bound handset.
            device_state::start(&shared)?;
            lock(
                &shared.performance,
                HostLocation::SampleCapacityBeforeBusiness,
            )?
            .sample_and_record_capacity(&shared.ledger, &shared.events)?;
            // Since 0.12.198: a start that finds the disk capacity gate closed says so once.
            shared.record_capacity_gate()?;
            let sweep_shared = Arc::clone(&shared);
            host.sweep_thread = Some(
                thread::Builder::new()
                    .name("actingcommand-runtime-sweeper".to_string())
                    .spawn(move || lease_sweep_loop(sweep_shared))
                    .map_err(|_| {
                        RuntimeHostError::fatal(
                            HostCode::RuntimeSweeperSpawnFailed,
                            HostLocation::StartRuntimeHost,
                            RuntimeErrorCode::RuntimeHalted,
                        )
                    })?,
            );
            let monitor_shared = Arc::clone(&shared);
            host.monitor_thread = Some(
                thread::Builder::new()
                    .name("actingcommand-runtime-monitor".to_string())
                    .spawn(move || monitor_probe_loop(monitor_shared))
                    .map_err(|_| {
                        RuntimeHostError::fatal(
                            HostCode::RuntimeMonitorSpawnFailed,
                            HostLocation::StartRuntimeHost,
                            RuntimeErrorCode::RuntimeHalted,
                        )
                    })?,
            );
            if let Some(interval) = performance_interval {
                let performance_shared = Arc::clone(&shared);
                host.performance_thread = Some(
                    thread::Builder::new()
                        .name("actingcommand-runtime-performance".to_string())
                        .spawn(move || performance_monitor_loop(performance_shared, interval))
                        .map_err(|_| {
                            RuntimeHostError::fatal(
                                HostCode::RuntimePerformanceSpawnFailed,
                                HostLocation::StartRuntimeHost,
                                RuntimeErrorCode::RuntimeHalted,
                            )
                        })?,
                );
            }
            // Workflow #385 P-m (PERF §3.2): the host timer probe, beside an enabled monitor.
            // A probe that cannot start leaves its signal unknown and the status read
            // carries `perf_probe_unavailable`; the Runtime starts all the same.
            if let Some(probe) = shared.timer_probe_settings()? {
                let probe_shared = Arc::clone(&shared);
                match thread::Builder::new()
                    .name("actingcommand-runtime-performance-probe".to_string())
                    .spawn(move || performance_probe_loop(probe_shared, probe))
                {
                    Ok(handle) => host.performance_probe_thread = Some(handle),
                    Err(error) => shared.performance_probe_unavailable(
                        crate::codes::ProbeKind::Timer,
                        Outcome::from_io_error(
                            &error,
                            actingcommand_contract::outcome::IoOp::Spawn,
                        ),
                    )?,
                }
            }
            // Workflow #386 SR-3 (scheduling model §2.4 item 2): the task package admission
            // runs in the background, outside the start.
            let admission_shared = Arc::clone(&shared);
            host.pack_admission_thread = Some(
                thread::Builder::new()
                    .name("actingcommand-runtime-pack-admission".to_string())
                    .spawn(move || pack_admission_check(admission_shared))
                    .map_err(|_| {
                        RuntimeHostError::fatal(
                            HostCode::RuntimePackAdmissionSpawnFailed,
                            HostLocation::StartRuntimeHost,
                            RuntimeErrorCode::RuntimeHalted,
                        )
                    })?,
            );
            // Workflow #432 AGT-1b: the worker, only with an `agent_wake` section. A thread that
            // cannot start turns the feature off and says so; it never stops the start.
            agent_wake::start(&shared)?;
            // Workflow #421 INST-2: the start is ready from here on, for `StartReport`.
            shared.note_start_ready(shared.clock.sample()?.unix_ms)?;
            shared.finish_install_preparation()?;
            // Workflow #374 (since 0.12.205): the stages so far, for the first client that finds
            // the Runtime below; the last stage ends with what it finds it by.
            shared.note_start_stages(stages.times())?;
            // Workflow #285 R4: what the start read, before a client's request reads anything.
            if let Some(log) = &host.start_read_log {
                log.write()?;
            }
            publish_runtime_info(&host.info_path, &host.info)?;
            stages.end(StartStage::Publish);
            shared.note_start_stages(stages.times())?;
            Ok::<_, RuntimeHostError>(())
        })();
        if let Err(mut original) = prepared {
            if let Err(recording) = shared.fail_install_preparation() {
                original = original
                    .into_fatal()
                    .with_related_failure("install_failure_recording", &recording);
            }
            drop(shared);
            if let Err(cleanup) = host.close() {
                original = original
                    .into_fatal()
                    .with_related_failure("startup_cleanup", &cleanup);
            }
            return Err(original);
        }
        #[cfg(test)]
        {
            host.start_stages = stages.times();
        }
        Ok(host)
    }

    pub const fn runtime_info(&self) -> &RuntimeInfo {
        &self.info
    }

    /// The previous owner this start released because its process had exited, if any.
    pub const fn owner_released_by_exit(&self) -> Option<crate::PriorOwnerReleasedByExit> {
        self.owner_released_by_exit
    }

    /// Workflow #382 H-5 G15 (seam I5): seals the runtime facts into a snapshot set now, as the
    /// performance loop does once per `ledger_observer.fact_snapshot_interval_ms`; whether the store
    /// had changed.
    #[cfg(test)]
    pub(crate) fn append_runtime_fact_snapshot_for_test(&self) -> RuntimeHostResult<bool> {
        self.shared_ref(
            crate::codes::test_spellings::TestLocation::AppendRuntimeFactSnapshotForTest,
        )?
        .append_runtime_fact_snapshot_if_dirty()
    }

    /// #411 A51, tests: latches `error` in the Runtime's fatal state, as a request or a loop
    /// whose failure the Runtime does not survive does.
    #[cfg(test)]
    pub(crate) fn latch_fatal_for_test(&self, error: RuntimeHostError) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::MarkRuntimeFatalForTest)?
            .fatal
            .mark(error)
    }

    /// #71 FLK-07, tests: a handle to the Runtime's fatal state, which a test client keeps so a
    /// receipt it cannot read names the latched condition and the shutdown flag.
    #[cfg(test)]
    pub(crate) fn fatal_state_for_test(&self) -> RuntimeHostResult<FatalState> {
        Ok(self
            .shared_ref(crate::codes::test_spellings::TestLocation::ReadFatalStateForTest)?
            .fatal
            .clone())
    }

    /// Workflow #382 H-5 G15 (seam I5): what the last runtime-fact recovery on this thread (the
    /// one inside `RuntimeHost::start`) read after its snapshot set: the first sequence it read
    /// from and the number of runtime-fact events it read; taking it clears it.
    #[cfg(test)]
    pub(crate) fn take_last_runtime_fact_replay_for_test() -> Option<(u64, usize)> {
        runtime_facts::take_last_runtime_fact_replay()
    }

    /// #422 LN-8c: the start's runtime-fact recovery on `ledger` without a takeover, its record
    /// events read in pages of `page_events` events: the records of the store it rebuilds.
    #[cfg(test)]
    pub(crate) fn recover_runtime_facts_for_test(
        ledger: &GlobalLedger,
        events: &RuntimeEvents,
        owner_epoch: actingcommand_contract::OwnerEpoch,
        page_events: usize,
    ) -> RuntimeHostResult<Vec<RuntimeFactRecord>> {
        let (store, _) = runtime_facts::recover_runtime_fact_store(
            ledger,
            events,
            owner_epoch,
            false,
            0,
            page_events,
        )?;
        Ok(store.records().cloned().collect())
    }

    /// Workflow #381 R6: the recovery timing this start printed.
    #[cfg(test)]
    pub(crate) const fn startup_recovery_for_test(&self) -> StartupRecoveryTiming {
        self.startup_recovery
    }

    /// Workflow #485 START-1: the stages this start printed as `actingd start_stages`.
    #[cfg(test)]
    pub(crate) const fn start_stages_for_test(&self) -> crate::recovery_timing::StartStageTimes {
        self.start_stages
    }

    /// Workflow #485 START-1: what this start's settlement of the direct runs of earlier epochs
    /// read, as `actingd contained_settlement` printed it (all zero when it did not run).
    #[cfg(test)]
    pub(crate) fn contained_settlement_reads_for_test(
        &self,
    ) -> RuntimeHostResult<contained_task::ContainedSettlementReads> {
        let shared = self.shared_ref(HostLocation::StartRuntimeHost)?;
        Ok(*lock(
            &shared.contained_settlement_reads_for_test,
            HostLocation::StartRuntimeHost,
        )?)
    }

    /// Workflow #361 B1: one outcome per scheduling pause this start restored
    /// (`scheduling_pause_restored`, with `alias` for an instance's pause and its `at_unix_ms`)
    /// or dropped (`scheduling_pause_dropped`, `alias`: its instance is not registered).
    /// Workflow #378 A6a: actingd writes each as a daemon line.
    pub fn scheduling_pause_restore(&self) -> &[Outcome] {
        &self.scheduling_pause_restore
    }

    /// Workflow #513 B1-3a: one `monitor_record_dropped` (`alias`) per alias whose monitor
    /// records this start's load dropped, its instance not registered, in alias order; actingd
    /// writes each as a daemon line, after the pauses'.
    pub fn monitor_registry_restore(&self) -> &[Outcome] {
        &self.monitor_registry_restore
    }

    /// Workflow #378 A6a (model section 7.4, N1): `ledger_opened` (info) with the phases of
    /// this start's ledger open, which actingd writes as its daemon line.
    pub fn ledger_opened(&self) -> &Outcome {
        &self.ledger_opened
    }

    /// P0-LO: `ledger_open_slow` (warning) when this start's ledger open took longer than
    /// `ledger_observer.open_warn_ratio_milli` thousandths of its deadline; actingd writes it as
    /// a daemon line right after `ledger_opened`.
    pub fn ledger_open_slow(&self) -> Option<&Outcome> {
        self.ledger_open_slow.as_ref()
    }

    /// Workflow #453 S11 (`contracts/state-root-installation.md`): `state_root_claimed` (info,
    /// `path` the state root) when this start recorded in the state root the installation it
    /// runs from, which actingd writes as a daemon line; `None` for every other start.
    pub fn state_root_claimed(&self) -> Option<&Outcome> {
        self.state_root_claimed.as_ref()
    }

    /// Workflow #369 S6c (model-369-queue H-5): enqueues one autostart claim per configured
    /// instance whose emulator is stopped (its endpoint is pending), in configuration order;
    /// actingd calls it once, after policy initialization and before `runtime_ready`. It does
    /// not block: each claim waits for the network, its turn and its Start on its instance's
    /// worker. Returns how many claims were enqueued; only a failure the Runtime does not
    /// survive is the error.
    pub fn enqueue_emulator_autostart(&self) -> RuntimeHostResult<usize> {
        self.shared_ref(HostLocation::EnqueueEmulatorAutostart)?
            .enqueue_emulator_autostart()
    }

    /// Workflow #369 S6c: the report lines of the configured emulator starts, which actingd
    /// writes as daemon lines; the handle stays valid after the host closed.
    pub fn emulator_autostart_reports(&self) -> EmulatorAutostartReports {
        self.emulator_autostart_reports.clone()
    }

    /// emu-watch (Alice's ruling 35; R2, R3, R4): starts the emulator watch, which polls the
    /// emulator status of every discovery-bound instance every
    /// `emulator_control.watch_interval_ms` while `emulator_control.watch_enabled`, records each
    /// change, and starts a configured instance's stopped emulator again within
    /// `emulator_control.restart_attempts` per `emulator_control.restart_window_ms`, paused or
    /// not. actingd calls it once, right after `enqueue_emulator_autostart`; a second call does
    /// nothing. It does not block; the watch ends with the host. Only a failure the Runtime does
    /// not survive is the error (`runtime_monitor_spawn_failed`).
    pub fn start_emulator_watch(&self) -> RuntimeHostResult<()> {
        let shared = self.shared.as_ref().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeHostClosed,
                crate::codes::EmulatorWatchLocation::Watch,
                RuntimeErrorCode::RuntimeUnavailable,
            )
        })?;
        emulator_watch::start(shared)
    }

    /// Since 0.12.197: starts the watch of the adb gate the Runtime keeps
    /// ([`RuntimeHostConfig::with_adb_gate`]), which tells the gate the rules in effect and records
    /// what it did and refused; without one nothing is started. actingd calls it once, first of all
    /// when the host has started: the values of instructions are in effect by then, and until then the
    /// gate goes by the configuration file's. A second call does nothing. It does not block; the watch
    /// ends with the host. Only a failure the Runtime does not survive is the error.
    pub fn start_adb_gate_watch(&self) -> RuntimeHostResult<()> {
        let shared = self.shared.as_ref().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeHostClosed,
                HostLocation::RecordAdbGate,
                RuntimeErrorCode::RuntimeUnavailable,
            )
        })?;
        adb_gate::start(shared)
    }

    /// emu-watch, test only: the number of finished polls once it reaches `polls`, waiting at
    /// most `wait`; `None` when it did not in time.
    #[cfg(test)]
    pub(crate) fn await_emulator_watch_polls_for_test(
        &self,
        polls: u64,
        wait: Duration,
    ) -> Option<u64> {
        self.shared
            .as_deref()?
            .await_emulator_watch_polls(polls, wait)
    }

    /// The daemon checks fatal_error first, then returns through its owned close path.
    pub fn is_shutdown_requested(&self) -> RuntimeHostResult<bool> {
        Ok(self
            .shared_ref(HostLocation::ReadRuntimeShutdown)?
            .fatal
            .is_shutdown_requested())
    }

    /// Workflow #383 AO-7: the host's business notifications for the daemon's policy monitor.
    /// Opening them is the monitor's starting point; the wakes raised before are dropped.
    pub fn open_policy_wakes(&self) -> RuntimeHostResult<PolicyWakes> {
        Ok(self
            .shared_ref(HostLocation::OpenPolicyWakes)?
            .open_policy_wakes())
    }

    /// Workflow #383 AO7-c, test builds and the `test-hooks` feature only: the event
    /// subscriptions (`SubscribeEvents`) this host has served.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn event_subscriptions_for_test(&self) -> u64 {
        self.shared
            .as_ref()
            .expect("test Runtime host is open")
            .event_subscriptions_for_test
            .load(Ordering::Acquire)
    }

    /// Keeps a whole policy cycle inside the same admission boundary as IPC and native probes.
    /// Workflow #503 SD-1: `None` while a shutdown request's settling window is open, as while the
    /// host stops: no new cycle begins inside the window.
    pub fn begin_policy_work(&self) -> RuntimeHostResult<Option<RuntimePolicyWork<'_>>> {
        Ok(self
            .shared_ref(HostLocation::BeginPolicyWork)?
            .begin_unsettled_work(installation::UnsettledWork::PolicyCycle)?
            .map(|guard| RuntimePolicyWork { _guard: guard }))
    }

    /// Workflow #503 SD-1, test only: whether the frame cleaner's round gives way now
    /// (`HostShared::retention_gives_way`, the stop its round reads).
    #[cfg(test)]
    pub(crate) fn retention_gives_way_for_test(&self) -> bool {
        self.shared
            .as_deref()
            .is_some_and(|shared| shared.retention_gives_way())
    }

    /// Keeps a pending policy trigger while installation has closed root admission.
    /// `None` means actual shutdown; a temporary drain is not a daemon close request.
    /// Workflow #503 SD-1: a trigger that arrives while a settling window is open waits here and
    /// runs once the window has ended by itself.
    pub fn wait_policy_work(&self) -> RuntimeHostResult<Option<RuntimePolicyWork<'_>>> {
        loop {
            if let Some(error) = self.fatal_error()? {
                return Err(error);
            }
            if self.is_shutdown_requested()? {
                return Ok(None);
            }
            if let Some(work) = self.begin_policy_work()? {
                return Ok(Some(work));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn fatal_error(&self) -> RuntimeHostResult<Option<RuntimeHostError>> {
        let shared = self.shared_ref(HostLocation::ReadRuntimeHealth)?;
        // LN-9 (#422, LEAN-L §6.3): what the ledger's background scrub found is the failure a
        // full verification gives for the same damage, with its code and operation; it stops the
        // Runtime as a Global failure (ISO-M), as the same damage stopped a start before LN-8.
        if let Some(finding) = shared.ledger.scrub_finding() {
            shared.fatal.mark(
                RuntimeHostError::relayed_fatal(
                    finding.code(),
                    finding.operation(),
                    RuntimeErrorCode::LedgerFailure,
                )
                .with_native_detail(format!("{finding:?}")),
            )?;
        }
        // #422 LN-7c R (ledger-observer.md §11.7): what the scrub found wrong with the derived
        // frame index is non-fatal: one daemon line, once, and nothing is latched.
        if let Some(finding) = shared.ledger.scrub_frame_refs_finding() {
            shared.fatal.report_ledger_index_finding(&finding);
        }
        // Workflow #468 S2a (ledger-observer.md §11.9): the run index's background fill and the
        // writer's stalled batches: lines of their own and non-fatal findings; nothing is latched.
        shared.report_ledger_run_facts();
        // Workflow #285 M1 (ledger-observer.md §11.10): counts the usage tally could not write or
        // does not have, a line each; nothing is latched.
        shared.report_ledger_usage_tally();
        // Since 0.12.193 (ledger-observer.md §15): the whole-file checks that gave their snapshot
        // back and the edges of the write-ahead log's background copy; since 0.12.196 how far the
        // scrub stood at the open, its rounds and a missing one; nothing is latched.
        shared.report_ledger_storage();
        // #422 QR-1 fix 1 (review L-6): a reader of the ledger's pool that ended, and the writer
        // reading the pages once no reader is left, are warnings, said once; nothing is latched.
        shared.report_ledger_reader_pool_findings();
        // The line of the requests' times, once a minute (`request_timing.rs`).
        shared.report_request_timing();
        if let Err(error) = shared.ledger.check_writer_health() {
            shared.fatal.mark(RuntimeHostError::relayed_fatal(
                error.code(),
                error.operation(),
                RuntimeErrorCode::LedgerFailure,
            ))?;
        }
        shared.fatal.current()
    }

    pub fn active_policy_catalog(&self) -> RuntimeHostResult<Option<CatalogGeneration>> {
        self.shared_ref(HostLocation::ReadActivePolicyCatalog)?
            .active_policy_catalog()
    }

    pub fn activate_policy_catalog(
        &self,
        sources: &CatalogSources,
    ) -> RuntimeHostResult<CatalogGeneration> {
        self.work_ref(HostLocation::ActivatePolicyCatalog)?
            .activate_policy_catalog(sources)
    }

    /// Workflow #361 C2, A: the transition the configured catalog asks for (with its optional
    /// `replace` request) and the approvals the driver records for it. Stages the generation
    /// and records nothing in the ledger.
    pub fn plan_policy_catalog_transition(
        &self,
        sources: &CatalogSources,
        request: Option<&CatalogTransitionRequest>,
        approval_ids: &[String],
    ) -> RuntimeHostResult<CatalogTransitionPlan> {
        self.work_ref(HostLocation::PlanPolicyCatalogTransition)?
            .plan_policy_catalog_transition(sources, request, approval_ids)
    }

    /// ROUT-L RL-1b (frozen model v1.0 §3.4): the request of a scheduled run of a composed
    /// procedure (`package.<package_id>`): its package as the game's registry places it now,
    /// with the longest response deadline. `None` for a procedure the scheduler workbench did not
    /// compose (a configured binding or the fact refresh's).
    pub fn standard_pack_request(
        &self,
        procedure_ref: &str,
    ) -> RuntimeHostResult<Option<ContainedTaskRequest>> {
        self.work_ref(HostLocation::StandardPackRead)?
            .standard_pack_request(procedure_ref)
    }

    /// Workflow #513 B1-0: the provenance of the registered instance `instance_alias` as the
    /// registered set holds it now (one short read of it); `None` for an alias it does not hold.
    /// actingd's policy loop reads a scheduled run's instance here at each dispatch.
    pub fn instance_provenance(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<ExecutionBackendProvenance>> {
        let shared = self.shared_ref(HostLocation::AdmitPolicyDispatch)?;
        Ok(lock(
            &shared.registered_instances,
            HostLocation::ReadPolicyInstanceRegistry,
        )?
        .values()
        .find(|instance| instance.instance_alias == instance_alias)
        .map(RegisteredInstance::provenance))
    }

    /// Workflow #463 V2 fix round 2 (register §1.382; `contracts/package-variables.md`, "What
    /// the next slice reads"): what the scheduler workbench keeps of each game root it read, from
    /// one check to the next, read from memory and never from a file: the root's parsed
    /// `goals.json` or why it is not applied, the judgement of its variables over the whole root
    /// (per name its packages, its declaration, whether it applies, and the word and detail of
    /// the cause), and the variable table a dispatch reads. `None` without a composed standard
    /// pack.
    pub fn standard_pack_goal_roots(&self) -> RuntimeHostResult<Option<StandardPackGoalRoots>> {
        self.shared_ref(HostLocation::StandardPackRead)?
            .standard_pack_goal_roots()
    }

    /// Workflow #361 C2: records a planned transition; the first catalog write of startup.
    pub fn apply_policy_catalog_transition(
        &self,
        plan: &CatalogTransitionPlan,
    ) -> RuntimeHostResult<CatalogGeneration> {
        self.work_ref(HostLocation::ApplyPolicyCatalogTransition)?
            .apply_policy_catalog_transition(plan)
    }

    /// Records one approval the configuration holds, in process (Workflow #389 U-2, model
    /// section 3.2): actingd's start-up transcription, after the catalog transition. The record
    /// keeps the provenance (Governance, User, Ui) every approval record has; a refused
    /// transition is returned, a failed write stops the Runtime as an approval request's does.
    pub fn transcribe_configured_approval(
        &self,
        decision: &ApprovalDecisionRecord,
    ) -> RuntimeHostResult<()> {
        self.work_ref(HostLocation::RecordConfiguredApproval)?
            .transcribe_configured_approval(decision)
    }

    /// The latest decision of each approval id from the complete ledger-verified approval
    /// projection; an id absent from the map has never been decided (Workflow #191 D2).
    pub fn latest_approval_decisions(
        &self,
        approval_ids: &[String],
    ) -> RuntimeHostResult<BTreeMap<String, ApprovalDecisionRecord>> {
        self.work_ref(HostLocation::ReadLatestApprovalDecisions)?
            .latest_approval_decisions(approval_ids)
    }

    /// Active catalog approvals superseded by `generation` (Workflow #330 H2); appends nothing.
    pub fn superseded_catalog_approvals(
        &self,
        generation: &CatalogGeneration,
    ) -> RuntimeHostResult<Vec<ApprovalDecisionRecord>> {
        self.work_ref(HostLocation::ReadSupersededCatalogApprovals)?
            .superseded_catalog_approvals(generation)
    }

    /// Workflow #387 D1b: the stuck-recovery settings the ladder reads for one instance now.
    #[cfg(test)]
    pub(crate) fn stuck_recovery_for_test(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<actingcommand_contract::InstanceStuckRecovery> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::ReadStuckRecoveryForTest)?;
        let ladder = shared.ladder_config()?;
        shared.instance_stuck_recovery(instance_id, &ladder)
    }

    /// Workflow #513 B1-0: the instance state summary (`instance_table.rs`), which two starts of
    /// one state root with one configuration leave alike.
    #[cfg(test)]
    pub(crate) fn instance_state_summary_for_test(
        &self,
    ) -> RuntimeHostResult<instance_table::InstanceStateSummary> {
        self.shared_ref(
            crate::codes::test_spellings::TestLocation::ReadInstanceStateSummaryForTest,
        )?
        .instance_state_summary()
    }

    /// Workflow #429 R-1: how many blackout entries of its own the instance `alias` has in the
    /// blackout input every policy cycle reads now.
    #[cfg(test)]
    pub(crate) fn own_blackout_entries_for_test(&self, alias: &str) -> RuntimeHostResult<usize> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::ReadStuckRecoveryForTest)?;
        Ok(shared
            .blackout_context(&[alias], HostLocation::EvaluatePolicyCycle)?
            .instances
            .get(alias)
            .map_or(0, Vec::len))
    }

    /// Workflow #429 R-4 (rollback test): records `rows` as the `host.config_overrides` fact, as
    /// a later Runtime recorded them, so the next start restores them by its own key table. The
    /// configuration in effect of this host does not change.
    #[cfg(test)]
    pub(crate) fn record_config_overrides_for_test(
        &self,
        rows: Vec<BTreeMap<String, actingcommand_contract::FactScalar>>,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::RecordConfigOverridesForTest)?
            .record_config_overrides_for_test(rows)
    }

    /// #407 PERF-READ, test only: a capture frame store opened with the configuration every
    /// capture frame store of the host has, so it joins the host's residency registry while it
    /// lives.
    #[cfg(test)]
    pub(crate) fn open_capture_frame_store_for_test(
        &self,
        root: &std::path::Path,
    ) -> RuntimeHostResult<actingcommand_artifact_store::FrameStore> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::InstanceClaimsForTest)?;
        actingcommand_artifact_store::FrameStore::new(
            root.to_path_buf(),
            shared.capture_frame_store_config(),
        )
        .map_err(RuntimeHostError::artifact)
    }

    /// #407 PERF-READ, test only: what the owners hold now, read from them directly: the
    /// capture queue's memory bytes and records, the instance facts active and the Runtime's
    /// own facts.
    #[cfg(test)]
    pub(crate) fn memory_owner_readings_for_test(
        &self,
    ) -> RuntimeHostResult<(
        actingcommand_contract::LedgerCaptureMemoryStatus,
        actingcommand_contract::FactStoresMemoryStatus,
    )> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::InstanceClaimsForTest)?;
        let capture = shared.ledger.capture_status();
        let facts = actingcommand_contract::FactStoresMemoryStatus {
            instance_facts: lock(&shared.facts, HostLocation::ReadPerformanceStatus)?.active_count()
                as u64,
            runtime_facts: lock(&shared.runtime_facts, HostLocation::ReadPerformanceStatus)?.len()
                as u64,
        };
        Ok((
            actingcommand_contract::LedgerCaptureMemoryStatus {
                bytes: capture.memory_bytes,
                entries: capture.memory_records,
            },
            facts,
        ))
    }

    /// #407 PERF-READ, test only: tracks a run as running with its main package measured at
    /// `bytes` (see `HostShared::track_running_package_for_test`).
    #[cfg(test)]
    pub(crate) fn track_running_package_for_test(
        &self,
        request_id: RequestId,
        instance_id: InstanceId,
        bytes: u64,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InstanceClaimsForTest)?
            .track_running_package_for_test(request_id, instance_id, bytes)
    }

    /// #407 PERF-READ, test only: ends what `track_running_package_for_test` tracked.
    #[cfg(test)]
    pub(crate) fn untrack_running_package_for_test(
        &self,
        request_id: RequestId,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InstanceClaimsForTest)?
            .untrack_running_package_for_test(request_id)
    }

    /// Workflow #387 D1c (§3.7): holds every instance back from performance release, or lets
    /// it go, as performance control's suspension would.
    #[cfg(test)]
    pub(crate) fn hold_performance_for_test(&self, held: bool) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::ReadStuckRecoveryForTest)?
            .performance_hold_for_test
            .store(held, Ordering::Release);
        Ok(())
    }

    /// Workflow #437 G1: `instance_alias`'s performance-control directive asks for suspension
    /// (`suspended`), or no longer does, as performance control's suspension of that one instance
    /// would; with `ladder_after_release`, its ladder claims start after performance release, as a
    /// ladder whose trigger item says `after_performance_release` does. Nothing is pumped.
    #[cfg(test)]
    pub(crate) fn suspend_member_performance_for_test(
        &self,
        instance_alias: &str,
        suspended: bool,
        ladder_after_release: bool,
    ) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::ReadStuckRecoveryForTest;
        let shared = self.shared_ref(location)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let mut suspended_members = lock(&shared.performance_suspended_for_test, location)?;
        let mut ladders = lock(&shared.ladder_after_release_for_test, location)?;
        if suspended {
            suspended_members.insert(instance_id);
        } else {
            suspended_members.remove(&instance_id);
        }
        if ladder_after_release {
            ladders.insert(instance_id);
        } else {
            ladders.remove(&instance_id);
        }
        Ok(())
    }

    /// Workflow #437 G1: fences `instance_alias` (#403) as an unconfirmed close of its own capture
    /// does (`settle_unconfirmed_resources`, its capture backend's failure left unconfirmed): one
    /// fence record, its policy availability withheld, and its fence holds the device of a device
    /// group of several for it.
    #[cfg(test)]
    pub(crate) fn fence_instance_unconfirmed_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::FenceInstanceForTest;
        let shared = self.shared_ref(location)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let mut failure = RuntimeHostError::instance_fault(
            actingcommand_contract::codes::SharedCode::CaptureBackendOperationFailed.code(),
            location,
            RuntimeErrorCode::CaptureFailed,
            instance_id,
        );
        failure.lifecycle.resource_quiescence = Some(ResourceQuiescence::Unconfirmed);
        match shared.settle_unconfirmed_resources(
            &failure,
            Some(instance_id),
            shared.events.system_links()?,
        )? {
            resource_fence::UnconfirmedResources::Fenced(_) => Ok(()),
            resource_fence::UnconfirmedResources::Confirmed
            | resource_fence::UnconfirmedResources::Retained => Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::TestInstanceMissing,
                location,
                RuntimeErrorCode::RuntimeHalted,
            )),
        }
    }

    /// Workflow #437 G1: what keeps `instance_alias` from its device because of another member,
    /// as a policy admission reads it now (`admission_device_group_hold`, the reason
    /// `device_group_waiting` its dispatch is refused with): the wait's word and the member named.
    #[cfg(test)]
    pub(crate) fn device_group_wait_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<(actingcommand_policy::DeviceGroupWait, String)>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::InstanceClaimsForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let now_unix_ms = shared.runtime_clock_sample()?.unix_ms;
        Ok(shared
            .admission_device_group_hold(instance_id, now_unix_ms)?
            .map(|hold| (hold.wait, hold.alias)))
    }

    /// Workflow #437 G1 fix round 1: the start's preparation of `instance_alias` now, as the daemon
    /// start makes it (`prepare_physical_instance_on_start`); the code its self-check failed with,
    /// if any.
    #[cfg(test)]
    pub(crate) fn prepare_on_start_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<String>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::FenceInstanceForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared
            .prepare_physical_instance_on_start(instance_alias, instance_id)
            .map(|(selfcheck, _)| selfcheck.failure_code)
    }

    /// Workflow #437 G1 fix rounds 1 and 2: one run of the lease sweep's step that queues the
    /// start preparation of each member whose start preparation the device's hold refused, once
    /// the hold has ended (`queue_members_after_device_hold`).
    #[cfg(test)]
    pub(crate) fn queue_members_after_device_hold_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::ExpireDueLeasesForTest)?
            .queue_members_after_device_hold()
    }

    /// Workflow #437 G1: the next read of whether a member's device is held for another member's
    /// unconfirmed close fails as a poisoned lock does, a failure of the Runtime's own.
    #[cfg(test)]
    pub(crate) fn fail_next_device_hold_read_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::FenceInstanceForTest)?
            .device_hold_failure_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Workflow #386 SR-4a3: the due monitor probes a blackout skipped so far.
    #[cfg(test)]
    pub(crate) fn monitor_probes_silenced_for_test(&self) -> RuntimeHostResult<u64> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InstanceClaimsForTest)?
            .monitor_probes_silenced_for_test()
    }

    /// Workflow #361 B1: the held scheduling pauses, global and per instance alias.
    #[cfg(test)]
    pub(crate) fn scheduling_pauses_for_test(
        &self,
    ) -> RuntimeHostResult<(
        Option<actingcommand_contract::SchedulingPauseState>,
        BTreeMap<String, actingcommand_contract::InstancePauseState>,
    )> {
        let table = lock(
            &self
                .shared_ref(
                    crate::codes::test_spellings::TestLocation::ReadSchedulingPausesForTest,
                )?
                .scheduling_pause,
            crate::codes::test_spellings::TestLocation::ReadSchedulingPausesForTest,
        )?
        .clone();
        Ok((table.global_state(), table.instance_states()))
    }

    /// WATCH-P (0.12.32): moves the held pause of `instance_alias` to `stage`, its revision kept,
    /// as a pause request does while it drains and hands the device back. `false` when the
    /// instance holds no pause.
    #[cfg(test)]
    pub(crate) fn set_instance_pause_stage_for_test(
        &self,
        instance_alias: &str,
        stage: actingcommand_contract::InstancePauseStage,
    ) -> RuntimeHostResult<bool> {
        Ok(lock(
            &self
                .shared_ref(
                    crate::codes::test_spellings::TestLocation::ReadSchedulingPausesForTest,
                )?
                .scheduling_pause,
            crate::codes::test_spellings::TestLocation::ReadSchedulingPausesForTest,
        )?
        .set_instance_stage_for_test(instance_alias, stage))
    }

    /// Workflow #437 MAPP-1d: lifts the instance pause of `instance_alias` from the pause table,
    /// as an instance resume lifts it, without the resume's reconnect claim; nothing is recorded
    /// and nothing is pumped.
    #[cfg(test)]
    pub(crate) fn lift_instance_pause_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::LiftInstancePauseForTest;
        lock(&self.shared_ref(location)?.scheduling_pause, location)?
            .lift_instance(instance_alias)
            .map(|_| ())
    }

    #[cfg(test)]
    pub(crate) fn activate_policy_catalog_with_expected_for_test(
        &self,
        sources: &CatalogSources,
        expected: CatalogGeneration,
    ) -> RuntimeHostResult<(
        RuntimeHostResult<CatalogGeneration>,
        Option<actingcommand_runtime_state::StateDocument>,
    )> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::ActivatePolicyCatalogWithExpectedForTest,
        )?;
        let catalog = lock(
            shared.policy()?,
            crate::codes::test_spellings::TestLocation::StagePolicyCatalogForCasTest,
        )?
        .stage(sources)?;
        let result = shared.switch_policy_catalog(
            catalog,
            Some(expected),
            EventAction::CatalogActivate,
            CatalogTransitionTarget::Activated,
            None,
        );
        let document = shared
            .state
            .read_json_document(actingcommand_runtime_state::CATALOG_ACTIVE_STATE_KEY)
            .map_err(|error| RuntimeHostError::state(&error))?;
        Ok((result, document))
    }

    pub fn rollback_policy_catalog(
        &self,
        catalog_hash: &str,
    ) -> RuntimeHostResult<CatalogGeneration> {
        self.work_ref(HostLocation::RollbackPolicyCatalog)?
            .rollback_policy_catalog(catalog_hash)
    }

    pub fn stage_release_set(
        &self,
        manifest: RuntimeReleaseSet,
        sources: &ReleaseArtifactSources,
    ) -> RuntimeHostResult<RuntimeReleaseSet> {
        self.work_ref(HostLocation::StageReleaseSet)?
            .stage_release_set(manifest, sources)
    }

    pub fn active_release_set(&self) -> RuntimeHostResult<Option<RuntimeReleaseSet>> {
        self.shared_ref(HostLocation::ReadActiveReleaseSet)?
            .active_release_set()
    }

    pub fn activate_release_set(&self, release_id: &str) -> RuntimeHostResult<RuntimeReleaseSet> {
        self.work_ref(HostLocation::ActivateReleaseSet)?
            .switch_release_set(ReleaseTransitionKind::Activate, release_id)
    }

    pub fn rollback_release_set(&self, release_id: &str) -> RuntimeHostResult<RuntimeReleaseSet> {
        self.work_ref(HostLocation::RollbackReleaseSet)?
            .switch_release_set(ReleaseTransitionKind::Rollback, release_id)
    }

    #[cfg(test)]
    pub(crate) fn store_test_report(
        &self,
        bytes: &[u8],
    ) -> RuntimeHostResult<ProjectedArtifactReference> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::StoreTestReport)?
            .store_test_report(bytes)
    }

    pub fn prepare_strategic_report(
        &self,
        report: &StrategicReport,
        evidence: &[ProjectedArtifactReference],
    ) -> RuntimeHostResult<StrategicPlanPreparation> {
        self.work_ref(ContractLocation::PrepareStrategicReport)?
            .prepare_strategic_report(report, evidence)
    }

    /// Evaluates one policy cycle from Runtime-owned facts, resources, time, and seed.
    pub fn evaluate_policy_cycle(&self, trigger: PolicyTrigger) -> RuntimeHostResult<PolicyCycle> {
        self.work_ref(HostLocation::EvaluatePolicyCycle)?
            .evaluate_policy_cycle(trigger)
    }

    #[cfg(test)]
    pub(crate) fn evaluate_policy_cycle_with_test_inputs(
        &self,
        facts: &EvaluationFacts,
        resources: &EvaluationResources,
        time: EvaluationTime,
        seed: u64,
        trigger: PolicyTrigger,
    ) -> RuntimeHostResult<PolicyCycle> {
        self.work_ref(crate::codes::HostLocation::EvaluatePolicyCycle)?
            .evaluate_policy_cycle_with_test_inputs(facts, resources, time, seed, trigger)
    }

    /// #503 CYC-2, test only: the catalog store's memo keeps `generations` compiled generations
    /// from now on (`standard_packs.cached_generations` plus the active one in production).
    #[cfg(test)]
    pub(crate) fn set_catalog_memo_capacity_for_test(
        &self,
        generations: usize,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::EvaluatePolicyCycle)?;
        lock(shared.policy()?, HostLocation::EvaluatePolicyCycle)?
            .set_catalog_memo_capacity_for_test(generations)
    }

    /// #503 CYC-2, test only: each window end the remedy journal keeps, by its run's decision,
    /// beside the one read from the run's catalog generation now.
    #[cfg(test)]
    pub(crate) fn remedy_window_ends_for_test(&self) -> RuntimeHostResult<Vec<(String, u64, u64)>> {
        let shared = self.shared_ref(HostLocation::EvaluatePolicyCycle)?;
        lock(shared.policy()?, HostLocation::EvaluatePolicyCycle)?.remedy_window_ends_for_test()
    }

    /// #503 CYC-3, test only: each run of the remedy journal by its decision, with the window end
    /// the journal gives it and the one the run's catalog generation gives now.
    #[cfg(test)]
    pub(crate) fn remedy_journal_window_ends_for_test(
        &self,
    ) -> RuntimeHostResult<Vec<(String, u64, u64)>> {
        let shared = self.shared_ref(HostLocation::EvaluatePolicyCycle)?;
        lock(shared.policy()?, HostLocation::EvaluatePolicyCycle)?
            .remedy_journal_window_ends_for_test()
    }

    /// #503 CYC-2, test only: raises the policy driver's wake for a committed record of
    /// `event_type`, as every append point of the host does after its commit.
    #[cfg(test)]
    pub(crate) fn raise_policy_wake_for_test(
        &self,
        event_type: EventType,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::EvaluatePolicyCycle)?
            .policy_wakes
            .raise(event_type);
        Ok(())
    }

    /// Workflow #384 D2-S5, test only: puts the fact refresh's transition recorder in the state
    /// `recorder` holds.
    #[cfg(test)]
    pub(crate) fn replace_fact_refresh_recorder_for_test(
        &self,
        recorder: crate::fact_refresh_transitions::FactRefreshRecorder,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::HostLocation::RecordFactRefreshTransitions)?
            .replace_fact_refresh_recorder_for_test(recorder)
    }

    /// Workflow #469 H1, test only: withdraws `instance_alias`'s policy availability through the
    /// backend self-check gate's own publisher (`backend_selfcheck:<cause>`), at the host clock.
    #[cfg(test)]
    pub(crate) fn publish_backend_selfcheck_unavailable_for_test(
        &self,
        instance_alias: &str,
        cause: &str,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::HostLocation::ReadPolicyInstanceAvailability)?
            .publish_backend_selfcheck_unavailable(instance_alias, cause)
    }

    /// Workflow #469 H1, test only: withdraws `instance_alias`'s policy availability through the
    /// device link's own publisher (`device_link:<state>`), at the host clock.
    #[cfg(test)]
    pub(crate) fn publish_device_link_unavailable_for_test(
        &self,
        instance_alias: &str,
        state: actingcommand_contract::DeviceLinkState,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::HostLocation::ReadPolicyInstanceAvailability)?
            .publish_device_link_unavailable(instance_alias, state.as_str())
    }

    /// Workflow #469 H1, test only: withdraws `instance_alias`'s policy availability through the
    /// device state's own publisher (`device_state:<hold>`), at the host clock.
    #[cfg(test)]
    pub(crate) fn publish_device_state_unavailable_for_test(
        &self,
        instance_alias: &str,
        hold: crate::codes::DeviceHold,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::HostLocation::ReadPolicyInstanceAvailability)?
            .publish_device_state_unavailable(instance_alias, hold.as_str())
    }

    /// ROUT-L RL-1b, test only (acceptance A4): how many times the scheduler workbench opened
    /// `game`'s `schedule.json`.
    #[cfg(test)]
    pub(crate) fn standard_pack_schedule_reads_for_test(
        &self,
        game: &str,
    ) -> RuntimeHostResult<u64> {
        self.shared_ref(HostLocation::StandardPackRead)?
            .standard_pack_schedule_reads(game)
    }

    /// Workflow #515 CATALOG-LOUD, test only: the scheduler workbench's daemon lines that a
    /// recorded refusal as a whole is over, in order.
    #[cfg(test)]
    pub(crate) fn standard_pack_composed_again_for_test(&self) -> RuntimeHostResult<Vec<String>> {
        self.shared_ref(HostLocation::StandardPackRead)?
            .standard_pack_composed_again()
    }

    /// Workflow #515 CATALOG-LOUD fix round 1, test only: the monotonic time of the scheduler
    /// workbench's last check (`None` before the first).
    #[cfg(test)]
    pub(crate) fn standard_pack_checked_at_for_test(&self) -> RuntimeHostResult<Option<u64>> {
        self.shared_ref(HostLocation::StandardPackRead)?
            .standard_pack_checked_at()
    }

    /// #503 PLACE-R, test only: the recognition maintenance package the host holds bound to
    /// `instance_alias`, with its marks as last read; `None` when none is bound.
    #[cfg(test)]
    pub(crate) fn fact_refresh_binding_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<crate::fact_refresh::FactRefreshBinding>> {
        Ok(self
            .shared_ref(HostLocation::StandardPackRead)?
            .fact_refresh_bindings(HostLocation::StandardPackRead)?
            .get(instance_alias)
            .cloned())
    }

    /// #503 REFRESH-MISS, test only: what the scheduler workbench's check notes in the policy host
    /// when it finds a game in use's package files changed
    /// (`PolicyHost::note_package_files_changed`), without a game root on disk.
    #[cfg(test)]
    pub(crate) fn note_package_files_changed_for_test(&self) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::StandardPackRead)?;
        lock(shared.policy()?, HostLocation::StandardPackRead)?.note_package_files_changed();
        Ok(())
    }

    /// ROUT-L RL-1b, test only (acceptance A3): what the catalog memory holds, and a handle that
    /// upgrades only while the active generation's compiled catalog is still in memory.
    #[cfg(test)]
    pub(crate) fn policy_catalog_memory_for_test(
        &self,
    ) -> RuntimeHostResult<(
        crate::policy_host::CatalogResidency,
        Option<std::sync::Weak<actingcommand_policy::CompiledCatalog>>,
    )> {
        let shared = self.shared_ref(HostLocation::StandardPackRead)?;
        let policy = lock(shared.policy()?, HostLocation::StandardPackRead)?;
        Ok((
            policy.residency()?,
            policy
                .active_loaded()
                .map(|loaded| Arc::downgrade(loaded.compiled_handle())),
        ))
    }

    /// #455 RR4b-2 fix round 1, test only: what the policy host keeps of the last evaluated
    /// cycle's lines in effect on `instance_id` and the tasks it pressed below them, as the goal
    /// page's part `lines` reads it.
    #[cfg(test)]
    pub(crate) fn policy_kept_lines_for_test(
        &self,
        instance_id: &str,
    ) -> RuntimeHostResult<crate::goal_page_needs::KeptLines> {
        let shared = self.shared_ref(HostLocation::GoalPageView)?;
        let policy = lock(shared.policy()?, HostLocation::GoalPageView)?;
        Ok(policy.kept_goal_lines(instance_id))
    }

    #[cfg(test)]
    pub(crate) fn replace_procedure_manifest_for_test(
        &self,
        procedure_manifest: ProcedureManifest,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(
            crate::codes::test_spellings::TestLocation::ReplaceProcedureManifestForTest,
        )?
        .replace_procedure_manifest_for_test(procedure_manifest)
    }

    /// Runs a bounded future dry-run through the same pure policy evaluator used for admission.
    pub fn project_policy_forward(
        &self,
        facts: &EvaluationFacts,
        resources: &EvaluationResources,
        time: EvaluationTime,
        seed: u64,
        config: ForwardProjectionConfig,
    ) -> RuntimeHostResult<ForwardProjection> {
        self.work_ref(ContractLocation::ProjectPolicyForward)?
            .project_policy_forward(facts, resources, time, seed, config)
    }

    /// Assesses ledger-pinned trends and publishes an idempotent recheck planning signal when due.
    pub fn assess_and_publish_predictive_maintenance(
        &self,
        query: &MaintenanceLedgerQuery,
    ) -> RuntimeHostResult<MaintenanceAssessment> {
        self.work_ref(ContractLocation::AssessPredictiveMaintenance)?
            .assess_and_publish_predictive_maintenance(query)
    }

    /// Validates and durably publishes one Runtime-owned fact into the GlobalLedger.
    pub fn publish_fact(&self, record: FactRecord) -> RuntimeHostResult<EventId> {
        self.work_ref(ContractLocation::PublishFact)?
            .publish_fact(record)
    }

    /// Returns an immutable ledger-pinned fact projection for one instance context.
    pub fn instance_fact_snapshot(
        &self,
        context: InstanceFactContext,
    ) -> RuntimeHostResult<InstanceFactSnapshot> {
        self.shared_ref(HostLocation::ReadInstanceFactSnapshot)?
            .instance_fact_snapshot(context)
    }

    /// Returns the sealed image of the Runtime's own fact store at the ledger's latest sequence.
    pub fn runtime_fact_snapshot(&self) -> RuntimeHostResult<RuntimeFactSnapshot> {
        self.shared_ref(HostLocation::ReadRuntimeFactSnapshot)?
            .runtime_fact_snapshot()
    }

    pub fn admit_policy_dispatch(
        &self,
        intent: &DispatchIntent,
        reason_chain: &DecisionReasonChain,
        context: &PolicyAdmissionContext,
    ) -> RuntimeHostResult<PolicyDispatchAdmission> {
        match self.work_ref(HostLocation::AdmitPolicyDispatch) {
            Ok(work) => work.admit_policy_dispatch(intent, reason_chain, context, None),
            Err(error) => self
                .shared_ref(HostLocation::RecordPolicyAdmissionFailure)?
                .record_policy_admission_result(intent, Err(error), None),
        }
    }

    /// Workflow #384 D2-S4 (D2 model §3.4): the contained-task request of a fact refresh intent:
    /// the recognition maintenance package the start kept for the intent's instance, by its
    /// location; `None` for any other intent. The scheduler requests a fact refresh only on an
    /// instance whose package the start kept, so one without is `policy_task_missing`.
    pub fn fact_refresh_request(
        &self,
        intent: &DispatchIntent,
    ) -> RuntimeHostResult<Option<ContainedTaskRequest>> {
        if intent.task_id != actingcommand_policy::FACT_REFRESH_TASK_ID {
            return Ok(None);
        }
        let shared = self.shared_ref(HostLocation::AdmitPolicyDispatch)?;
        let path = shared
            .fact_refresh_bindings(HostLocation::AdmitPolicyDispatch)?
            .get(&intent.instance_id)
            .map(|binding| binding.path.clone())
            .ok_or_else(|| {
                RuntimeHostError::request(
                    HostCode::PolicyTaskMissing,
                    HostLocation::AdmitPolicyDispatch,
                    RuntimeErrorCode::InvalidRequest,
                )
            })?;
        // The binding names a location only, and the request names the package by its path
        // (M-PKG §4.5, PKG-S4).
        ContainedTaskRequest::new(path.display().to_string())
            .map(Some)
            .map_err(|_| {
                RuntimeHostError::request(
                    HostCode::PolicyTaskRequestInvalid,
                    HostLocation::AdmitPolicyDispatch,
                    RuntimeErrorCode::InvalidRequest,
                )
            })
    }

    /// Admits a contained policy run using its bounded request budget for the lease.
    pub fn admit_scheduled_policy_dispatch(
        &self,
        intent: &DispatchIntent,
        reason_chain: &DecisionReasonChain,
        context: &PolicyAdmissionContext,
        task_request: &ContainedTaskRequest,
    ) -> RuntimeHostResult<PolicyDispatchAdmission> {
        match self.work_ref(HostLocation::AdmitPolicyDispatch) {
            Ok(work) => {
                work.admit_policy_dispatch(intent, reason_chain, context, Some(task_request))
            }
            Err(error) => self
                .shared_ref(HostLocation::RecordPolicyAdmissionFailure)?
                .record_policy_admission_result(intent, Err(error), None),
        }
    }

    pub fn pinned_policy_catalog(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<Option<CatalogGeneration>> {
        self.shared_ref(HostLocation::ReadPinnedPolicyCatalog)?
            .pinned_policy_catalog(decision_id)
    }

    #[cfg(test)]
    pub(crate) fn complete_policy_dispatch(&self, decision_id: &str) -> RuntimeHostResult<()> {
        self.work_ref(crate::codes::HostLocation::CompletePolicyDispatch)?
            .record_policy_dispatch_outcome(decision_id, &PolicyExecutionInput::Succeeded, None)
            .map(|_| ())
    }

    #[cfg(test)]
    pub(crate) fn record_policy_dispatch_outcome(
        &self,
        decision_id: &str,
        input: &PolicyExecutionInput,
    ) -> RuntimeHostResult<PolicyExecutionEventData> {
        self.work_ref(crate::codes::HostLocation::RecordPolicyDispatchOutcome)?
            .record_policy_dispatch_outcome(decision_id, input, None)
    }

    #[cfg(test)]
    pub(crate) fn complete_scheduled_policy_success_without_terminal_for_test(
        &self,
        context: &PolicyRunContext,
    ) -> RuntimeHostResult<PolicyExecutionEventData> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::CompleteScheduledPolicySuccessWithoutTerminalForTest)?;
        shared.ensure_scheduled_policy_lease_released(context)?;
        shared.record_policy_dispatch_outcome(
            context.decision_id(),
            &PolicyExecutionInput::Succeeded,
            Some(context),
        )
    }

    #[cfg(test)]
    pub(crate) fn complete_policy_success_with_partial_links_for_test(
        &self,
        context: &PolicyRunContext,
    ) -> RuntimeHostResult<PolicyExecutionEventData> {
        let shared = self.shared_ref(crate::codes::test_spellings::TestLocation::CompletePolicySuccessWithPartialLinksForTest)?;
        shared.ensure_scheduled_policy_lease_released(context)?;
        shared.record_policy_dispatch_outcome(
            context.decision_id(),
            &PolicyExecutionInput::Succeeded,
            None,
        )
    }

    #[cfg(test)]
    pub(crate) fn complete_scheduled_policy_failure_without_terminal_for_test(
        &self,
        context: &PolicyRunContext,
    ) -> RuntimeHostResult<PolicyExecutionEventData> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::CompleteScheduledPolicyFailureWithoutTerminalForTest)?;
        shared.ensure_scheduled_policy_lease_released(context)?;
        shared.record_policy_dispatch_outcome_with_cache_update(
            context.decision_id(),
            &PolicyExecutionInput::Failed {
                outcome: actingcommand_contract::outcome::Outcome::new(
                    RuntimeErrorCode::RuntimeUnavailable,
                ),
                failure_identity: None,
                class: PolicyFailureClass::Recoverable,
            },
            Some(context),
            PolicyOutcomeCacheUpdate::Clear(context),
        )
    }

    #[cfg(test)]
    pub(crate) fn validate_policy_admission_request_for_test(
        &self,
        context: &PolicyRunContext,
        admission_request_id: RequestId,
        through_sequence: u64,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::ValidatePolicyAdmissionRequestForTest,
        )?;
        validate_policy_run_admission_request(
            &shared.ledger,
            context.lease_token().instance_id(),
            admission_request_id,
            context.correlation_id(),
            context.task_id(),
            context.run_id(),
            context.decision_id(),
            context.catalog_task_id(),
            context.instance_alias(),
            through_sequence,
        )
    }

    #[cfg(test)]
    pub(crate) fn policy_outcome_key_snapshot_for_test(
        &self,
    ) -> RuntimeHostResult<PolicyOutcomeKeySnapshot> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::PolicyOutcomeKeySnapshotForTest,
        )?;
        let _gate = lock(
            &shared.policy_outcome_gate,
            crate::codes::test_spellings::TestLocation::PolicyOutcomeKeySnapshotForTest,
        )?;
        lock(
            shared.policy()?,
            crate::codes::test_spellings::TestLocation::PolicyOutcomeKeySnapshotForTest,
        )?
        .outcome_key_snapshot()
    }

    /// LATENCY-B, test only: how often this host read outcome keys out of a catalog.
    #[cfg(test)]
    pub(crate) fn policy_outcome_key_walks_for_test(&self) -> RuntimeHostResult<u64> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::PolicyOutcomeKeySnapshotForTest,
        )?;
        lock(
            shared.policy()?,
            crate::codes::test_spellings::TestLocation::PolicyOutcomeKeySnapshotForTest,
        )?
        .outcome_key_walks_for_test()
    }

    #[cfg(test)]
    pub(crate) fn pause_policy_outcome_transition_for_test(
        &self,
    ) -> RuntimeHostResult<PolicyOutcomeTransitionTestControl> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::InstallPolicyOutcomeTransitionTestHook,
        )?;
        let completion_committed = Arc::new(Barrier::new(2));
        let resume = Arc::new(Barrier::new(2));
        let mut slot = lock(
            &shared.policy_outcome_transition_test_hook,
            crate::codes::test_spellings::TestLocation::InstallPolicyOutcomeTransitionTestHook,
        )?;
        if slot.is_some() {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::PolicyOutcomeTransitionTestHookAlreadyInstalled,
                crate::codes::test_spellings::TestLocation::InstallPolicyOutcomeTransitionTestHook,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        *slot = Some(PolicyOutcomeTransitionTestHook {
            completion_committed: Arc::clone(&completion_committed),
            resume: Arc::clone(&resume),
        });
        Ok(PolicyOutcomeTransitionTestControl {
            completion_committed,
            resume,
        })
    }

    #[cfg(test)]
    pub(crate) fn count_scheduled_policy_checkpoint_for_test(
        &self,
        identity: ScheduledPolicyCheckpointIdentity,
    ) -> RuntimeHostResult<ScheduledPolicyCheckpointTestControl> {
        let consumed = Arc::new(AtomicU64::new(0));
        self.install_scheduled_policy_checkpoint_for_test(
            identity,
            ScheduledPolicyCheckpointTestAction::Count(Arc::clone(&consumed)),
        )?;
        Ok(ScheduledPolicyCheckpointTestControl { consumed })
    }

    #[cfg(test)]
    pub(crate) fn exit_at_scheduled_policy_checkpoint_for_test(
        &self,
        context: &PolicyRunContext,
        marker: PathBuf,
    ) -> RuntimeHostResult<()> {
        self.install_scheduled_policy_checkpoint_for_test(
            ScheduledPolicyCheckpointIdentity::for_context(context),
            ScheduledPolicyCheckpointTestAction::Exit { marker },
        )
    }

    #[cfg(test)]
    fn install_scheduled_policy_checkpoint_for_test(
        &self,
        identity: ScheduledPolicyCheckpointIdentity,
        action: ScheduledPolicyCheckpointTestAction,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::InstallScheduledPolicyCheckpointTestHook,
        )?;
        let mut slot = lock(
            &shared.scheduled_policy_checkpoint_test_hook,
            crate::codes::test_spellings::TestLocation::InstallScheduledPolicyCheckpointTestHook,
        )?;
        if slot.is_some() {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::ScheduledPolicyCheckpointTestHookAlreadyInstalled,
                crate::codes::test_spellings::TestLocation::InstallScheduledPolicyCheckpointTestHook,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        *slot = Some(ScheduledPolicyCheckpointTestHook {
            identity,
            execution_thread: thread::current().id(),
            action,
        });
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn run_at_contained_task_checkpoint_for_test<F>(
        &self,
        request_id: RequestId,
        instance_id: InstanceId,
        lease_id: Option<LeaseId>,
        action: F,
    ) -> RuntimeHostResult<ContainedTaskCheckpointTestControl>
    where
        F: FnOnce(ContainedTaskCheckpointIdentity) + Send + 'static,
    {
        self.install_contained_task_checkpoint_for_test(
            ContainedTaskCheckpointPoint::PackageAdmitted,
            Some(request_id),
            instance_id,
            lease_id,
            action,
        )
    }

    /// #419 DIAG-RUN: runs `action` at `point` of the run of `request_id`, on whatever lease it
    /// takes.
    #[cfg(test)]
    pub(crate) fn run_at_request_checkpoint_for_test<F>(
        &self,
        point: ContainedTaskCheckpointPoint,
        request_id: RequestId,
        instance_id: InstanceId,
        action: F,
    ) -> RuntimeHostResult<ContainedTaskCheckpointTestControl>
    where
        F: FnOnce(ContainedTaskCheckpointIdentity) + Send + 'static,
    {
        self.install_contained_task_checkpoint_for_test(
            point,
            Some(request_id),
            instance_id,
            None,
            action,
        )
    }

    /// Workflow #369 E3 (#670 final review): runs `action` at `point` of the run on `lease_id`,
    /// whatever its request (a scheduled run mints its own task request).
    #[cfg(test)]
    pub(crate) fn run_at_leased_checkpoint_for_test<F>(
        &self,
        point: ContainedTaskCheckpointPoint,
        instance_id: InstanceId,
        lease_id: LeaseId,
        action: F,
    ) -> RuntimeHostResult<ContainedTaskCheckpointTestControl>
    where
        F: FnOnce(ContainedTaskCheckpointIdentity) + Send + 'static,
    {
        self.install_contained_task_checkpoint_for_test(
            point,
            None,
            instance_id,
            Some(lease_id),
            action,
        )
    }

    #[cfg(test)]
    fn install_contained_task_checkpoint_for_test<F>(
        &self,
        point: ContainedTaskCheckpointPoint,
        request_id: Option<RequestId>,
        instance_id: InstanceId,
        lease_id: Option<LeaseId>,
        action: F,
    ) -> RuntimeHostResult<ContainedTaskCheckpointTestControl>
    where
        F: FnOnce(ContainedTaskCheckpointIdentity) + Send + 'static,
    {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::InstallContainedTaskCheckpointTestHook,
        )?;
        let consumed = Arc::new(AtomicU64::new(0));
        let observed = Arc::new(Mutex::new(None));
        let mut slot = lock(
            &shared.contained_task_checkpoint_test_hook,
            crate::codes::test_spellings::TestLocation::InstallContainedTaskCheckpointTestHook,
        )?;
        if slot.is_some() {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::ContainedTaskCheckpointTestHookAlreadyInstalled,
                crate::codes::test_spellings::TestLocation::InstallContainedTaskCheckpointTestHook,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        *slot = Some(ContainedTaskCheckpointTestHook {
            point,
            request_id,
            instance_id,
            lease_id,
            execution_thread: thread::current().id(),
            action: Box::new(action),
            consumed: Arc::clone(&consumed),
            observed: Arc::clone(&observed),
        });
        Ok(ContainedTaskCheckpointTestControl { consumed, observed })
    }

    /// Executes one admitted policy run through the contained-task boundary without reacquiring
    /// its scheduler lease.
    pub fn run_scheduled_contained_task(
        &self,
        context: &PolicyRunContext,
        request: &ContainedTaskRequest,
    ) -> RuntimeHostResult<RuntimeReceipt> {
        // Workflow #427-A: the body is shared with a run on an instance worker
        // (`policy_lanes.rs`), unchanged.
        self.work_ref(HostLocation::RunScheduledContainedTask)?
            .run_scheduled_policy_task(context, request)
    }

    /// Validates a same-run contained-task receipt and records the policy execution outcome.
    pub fn complete_scheduled_policy_run(
        &self,
        context: &PolicyRunContext,
        receipt: &RuntimeReceipt,
    ) -> RuntimeHostResult<(
        PolicyExecutionEventData,
        Option<SchedulingOutcomeProjection>,
    )> {
        self.work_ref(HostLocation::CompleteScheduledPolicyRun)?
            .complete_scheduled_policy_run_recorded(context, receipt)
    }

    /// Workflow #427-A (plan r2 points 1, 2): hands the admitted scheduled run `context`, with its
    /// `request`, to its instance's worker and registers it as in flight until its settlement;
    /// the worker runs and settles it exactly as [`Self::run_scheduled_contained_task`] and
    /// [`Self::complete_scheduled_policy_run`] do, then reports its end to `sink`. `Ok` once the
    /// worker has it. A hand-off no worker takes is settled as not performed, its lease and
    /// registration released, and its refusal returned: non-fatal while the host stops, otherwise
    /// through the instance's failure containment.
    pub fn hand_off_scheduled_policy_run(
        &self,
        context: Box<PolicyRunContext>,
        request: ContainedTaskRequest,
        sink: Arc<dyn PolicyRunSink>,
    ) -> RuntimeHostResult<()> {
        self.work_ref(HostLocation::HandOffScheduledPolicyRun)?
            .hand_off_scheduled_policy_run(context, request, sink)
    }

    /// Workflow #427-A (plan r2 point 6): `scheduling.parallel.enabled` in effect, which actingd
    /// reads at the start of every policy round.
    pub fn scheduling_parallel_enabled(&self) -> RuntimeHostResult<bool> {
        self.shared_ref(crate::codes::ConfigHostLocation::ReadRuntimeConfig)?
            .scheduling_parallel_enabled()
    }

    /// Workflow #427-A, test builds and the `test-hooks` feature: runs `hook` at every
    /// [`PolicyLanePoint`] of a handed-off run, on the worker's thread, until it is replaced.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_policy_lane_hook_for_test(
        &self,
        hook: Option<PolicyLaneHook>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ReadPolicyRunsInFlight)?;
        *lock(
            &shared.policy_lane_hook_for_test,
            HostLocation::ReadPolicyRunsInFlight,
        )? = hook;
        Ok(())
    }

    /// Workflow #427-A, test builds and the `test-hooks` feature: runs `hook` once in the next
    /// policy evaluation, after it sampled the outcome keys and before it validates them (C1).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn run_between_policy_sample_and_validation_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::EvaluatePolicyCycle)?;
        *lock(
            &shared.policy_sample_hook_for_test,
            HostLocation::EvaluatePolicyCycle,
        )? = Some(hook);
        Ok(())
    }

    /// ISO-PE (#419), test builds: runs `hook` once in the next policy evaluation, after it
    /// started and before it takes the gates under which it reads its inputs (where another
    /// thread's settlement may write an input observed after the evaluation started).
    #[cfg(test)]
    pub(crate) fn run_before_policy_inputs_read_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::EvaluatePolicyCycle)?;
        *lock(
            &shared.policy_inputs_read_hook_for_test,
            HostLocation::EvaluatePolicyCycle,
        )? = Some(hook);
        Ok(())
    }

    /// ISO-PE fix 1 (review M1), test builds: the next `count` policy evaluations find an
    /// outcome projection not ready yet (`outcome_projection_not_ready`), as when a settled run's
    /// outcome is not projected yet, after they started and before they take their gates.
    #[cfg(test)]
    pub(crate) fn hold_policy_outcome_projection_for_test(
        &self,
        count: u64,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::EvaluatePolicyCycle)?
            .policy_projection_not_ready_for_test
            .store(count, Ordering::Release);
        Ok(())
    }

    /// Workflow #427-A, test builds and the `test-hooks` feature: the next `count` policy
    /// evaluations find their sampled outcome keys changed at their validation, as when another
    /// instance's run settled in between (C1).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn change_policy_outcome_snapshots_for_test(&self, count: u64) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::EvaluatePolicyCycle)?
            .policy_snapshot_changes_for_test
            .store(count, Ordering::Release);
        Ok(())
    }

    /// Workflow #427-A fix 1, test builds and the `test-hooks` feature: runs `hook` once, the
    /// first time a scheduling pause's release waits for a policy run an instance worker holds
    /// (`release_paused_instance`), on the pause's thread.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn run_when_pause_waits_for_lane_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ReadPolicyRunsInFlight)?;
        *lock(
            &shared.pause_lane_wait_hook_for_test,
            HostLocation::ReadPolicyRunsInFlight,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-1, test builds: runs `hook` once, on the claim's worker, after a configured
    /// emulator start's Start was driven (the instance's admission guard is free again) and
    /// before the claim ends its key.
    #[cfg(test)]
    pub(crate) fn run_after_configured_start_drive_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::RunEmulatorAutostart)?;
        *lock(
            &shared.configured_start_driven_hook_for_test,
            HostLocation::RunEmulatorAutostart,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-1, test builds: runs `hook` once, on the pause's thread, the first time an
    /// instance pause's hand-back (`release_paused_instance`) finds its instance's key held,
    /// once it has let the instance's admission guard go.
    #[cfg(test)]
    pub(crate) fn run_when_pause_release_meets_a_lease_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ReleasePausedInstance)?;
        *lock(
            &shared.pause_release_lease_hook_for_test,
            HostLocation::ReleasePausedInstance,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-1 fix round 1, test builds: how many checks of instance pauses' hand-backs
    /// (`release_paused_instance`) have found their instance's key held so far.
    #[cfg(test)]
    pub(crate) fn pause_release_lease_meetings_for_test(&self) -> RuntimeHostResult<u64> {
        Ok(self
            .shared_ref(HostLocation::ReleasePausedInstance)?
            .pause_release_lease_meetings_for_test
            .load(Ordering::Acquire))
    }

    /// #480 PG-2c, test builds: how many threads that carry a standing pause's stages on are
    /// still running.
    #[cfg(test)]
    pub(crate) fn pause_carry_ons_running_for_test(&self) -> RuntimeHostResult<usize> {
        Ok(lock(
            &self
                .shared_ref(HostLocation::ReleasePausedInstance)?
                .pause_carry_ons,
            HostLocation::ReleasePausedInstance,
        )?
        .iter()
        .filter(|thread| !thread.is_finished())
        .count())
    }

    /// #480 PG-2c fix round 1, test builds: runs `hook` once, on the continuation's thread, the
    /// first time a standing pause's continuation finds its instance's admission guard taken.
    #[cfg(test)]
    pub(crate) fn run_when_pause_continuation_meets_a_taken_guard_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ReleasePausedInstance)?;
        *lock(
            &shared.pause_guard_taken_hook_for_test,
            HostLocation::ReleasePausedInstance,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-2c fix round 1, test builds: runs `hook` once, on the pause's thread, after the
    /// next failed check of a standing pause noted `check_failed`.
    #[cfg(test)]
    pub(crate) fn run_after_pause_check_failed_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ReleasePausedInstance)?;
        *lock(
            &shared.pause_check_failed_hook_for_test,
            HostLocation::ReleasePausedInstance,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-2c fix round 1, test builds: the next `count` checks of pauses' hand-backs fail as
    /// a failure of the Runtime that is not fatal and concerns only the operation does.
    #[cfg(test)]
    pub(crate) fn fail_next_pause_checks_for_test(&self, count: u64) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::ReleasePausedInstance)?
            .pause_check_failures_for_test
            .store(count, Ordering::Release);
        Ok(())
    }

    /// #480 PG-2c fix round 1, test builds: runs `hook` once, on the resume's thread, when a
    /// person's resume of a pause not yet `released` has read its stage and has not yet taken the
    /// persist gate.
    #[cfg(test)]
    pub(crate) fn run_before_unquiet_resume_gate_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ReleasePausedInstance)?;
        *lock(
            &shared.unquiet_resume_hook_for_test,
            HostLocation::ReleasePausedInstance,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-2c fix round 1, test builds: the next close leases of pauses' hand-backs meet
    /// `refusals`, one each, in the scheduler's place, as its preparation refuses them.
    #[cfg(test)]
    pub(crate) fn refuse_hand_back_closes_for_test(
        &self,
        refusals: Vec<SchedulerError>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ReleasePausedInstance)?;
        lock(
            &shared.hand_back_close_refusals_for_test,
            HostLocation::ReleasePausedInstance,
        )?
        .extend(refusals);
        Ok(())
    }

    /// #480 PG-2c fix round 1, test builds: what the last check of the pause `instance_alias`
    /// holds found in its way, as kept in memory with the pause.
    #[cfg(test)]
    pub(crate) fn pause_in_the_way_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Vec<actingcommand_contract::PauseObstacle>> {
        let shared = self.shared_ref(HostLocation::ReleasePausedInstance)?;
        let table = lock(
            &shared.scheduling_pause,
            HostLocation::ReleasePausedInstance,
        )?;
        Ok(table.noted_in_the_way(instance_alias))
    }

    /// #480 PG-2c fix round 1, test builds: how many contained runs of `instance_alias` are in
    /// the run table now.
    #[cfg(test)]
    pub(crate) fn contained_runs_on_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<usize> {
        let shared = self.shared_ref(HostLocation::ReleasePausedInstance)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let runs = lock(&shared.contained_runs, HostLocation::ReleasePausedInstance)?;
        Ok(runs
            .values()
            .filter(|control| control.instance_id == instance_id)
            .count())
    }

    /// #480 PG-2c fix round 1, test builds: whether the execution kernel holds a device session (or
    /// other resources) of `instance_alias` now.
    #[cfg(test)]
    pub(crate) fn holds_device_session_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<bool> {
        let shared = self.shared_ref(HostLocation::ReleasePausedInstance)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared
            .execution()?
            .has_owned_resources(instance_id)
            .map_err(|error| {
                RuntimeHostError::execution(HostLocation::InspectRetainedSession, &error)
            })
    }

    /// #480 PG-2c fix round 2 (item 5), test builds: runs `hook` once, on the pause's thread, when
    /// a `stand` pause's hand-back, the admission guard in hand and nothing left in the way, is
    /// about to ask under the pause table's lock whether it may close the session
    /// (`begin_hand_back_close`), after its loop's top check.
    #[cfg(test)]
    pub(crate) fn run_before_hand_back_close_question_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ReleasePausedInstance)?;
        *lock(
            &shared.hand_back_question_hook_for_test,
            HostLocation::ReleasePausedInstance,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-2c fix round 2 (item 5), test builds: runs `hook` once, on the resume's thread, when
    /// a person's resume of a pause not yet `released` has marked that it lifts it without a
    /// reconnect (`HandBack::Lifting`) and has not yet lifted it.
    #[cfg(test)]
    pub(crate) fn run_after_resume_marks_lifting_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ReleasePausedInstance)?;
        *lock(
            &shared.resume_lifting_hook_for_test,
            HostLocation::ReleasePausedInstance,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-2c fix round 2 (item 4), test builds: runs `hook` once, on the request's thread,
    /// when a `stand` pause's request first finds its instance's admission guard taken
    /// (PAUSE-EXPIRY fix round 1: or a `quiet_or_lift` one's, whose wait watches its pause too).
    #[cfg(test)]
    pub(crate) fn run_when_pause_request_meets_a_taken_guard_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ReleasePausedInstance)?;
        *lock(
            &shared.pause_request_guard_taken_hook_for_test,
            HostLocation::ReleasePausedInstance,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-2d fix round 1, test builds: runs `hook` once, on the request's thread, when an
    /// instance pause's stages ended standing or kept at a shutdown and the request has not yet
    /// taken the persist gate to record that moment.
    #[cfg(test)]
    pub(crate) fn run_before_held_pause_record_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::PauseInstanceScheduling)?;
        *lock(
            &shared.held_pause_record_hook_for_test,
            HostLocation::PauseInstanceScheduling,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-1 fix round 1, test builds: runs `hook` once, on the requesting thread, just before
    /// the next autostart claim (the daemon start's, the watch's, an idle wake's) is requested,
    /// after its requester decided to ask for it.
    #[cfg(test)]
    pub(crate) fn run_before_autostart_claim_request_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::EnqueueEmulatorAutostart)?;
        *lock(
            &shared.autostart_claim_request_hook_for_test,
            HostLocation::EnqueueEmulatorAutostart,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-1 fix round 1, test builds: runs `hook` once, on the claim's worker, after an
    /// automatic start's claim made its last status read and just before it asks
    /// `automatic_start_hold` once more (before its Start or its recognition).
    #[cfg(test)]
    pub(crate) fn run_after_autostart_last_read_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::RunEmulatorAutostart)?;
        *lock(
            &shared.autostart_last_read_hook_for_test,
            HostLocation::RunEmulatorAutostart,
        )? = Some(hook);
        Ok(())
    }

    /// #503 MEM, test builds: when the latest emulator Start of any kind returned, on the Runtime's
    /// monotonic clock, as the automatic starts' spacing counts from it; `None` before the first
    /// (and always on a host started without the commit seam, which stamps nothing).
    #[cfg(test)]
    pub(crate) fn emulator_start_returned_for_test(&self) -> RuntimeHostResult<Option<u64>> {
        self.shared_ref(HostLocation::RunEmulatorAutostart)?
            .emulator_start_returned_ms()
    }

    /// #480 PG-1 fix round 2, test builds: runs `hook` once, on the claim's worker, when the next
    /// autostart claim (the daemon start's, the watch's, an idle wake's) has been granted and
    /// holds its key, before its first check.
    #[cfg(test)]
    pub(crate) fn run_when_autostart_claim_granted_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::RunEmulatorAutostart)?;
        *lock(
            &shared.autostart_claim_granted_hook_for_test,
            HostLocation::RunEmulatorAutostart,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-1 fix round 3, test builds: runs `hook` once, on the claim's worker, just before
    /// the watch's next recognition preparation (`prepare_recognized_instance`) takes the
    /// instance's admission guard, after the claim's last ask of the hold and its renewal.
    #[cfg(test)]
    pub(crate) fn run_before_recognition_admission_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::RunEmulatorAutostart)?;
        *lock(
            &shared.recognition_admission_hook_for_test,
            HostLocation::RunEmulatorAutostart,
        )? = Some(hook);
        Ok(())
    }

    /// #480 PG-2b, test builds: runs `hook` once, on the ladder's worker (the ladder holding its
    /// key), just before the next holding check a rung makes before a step that acts on the game:
    /// the application rung's first stop (fix round 1: on a member of a device group of several
    /// the stop of the other members), a rung's startup package run, or (fix round 1) the settle
    /// gate's rerun of the return-home package.
    #[cfg(test)]
    pub(crate) fn run_before_ladder_step_check_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::GateRecoveryPause)?;
        *lock(
            &shared.rung_step_check_hook_for_test,
            HostLocation::GateRecoveryPause,
        )? = Some(hook);
        Ok(())
    }

    /// LADDER-RENEW, test builds: where a test sets the refusal the next renewal of a Runtime-held
    /// lease meets in the scheduler's place. A handle of its own, so that a fake device can set it
    /// between two steps of a climb.
    #[cfg(test)]
    pub(crate) fn renewal_refusal_for_test(
        &self,
    ) -> RuntimeHostResult<Arc<Mutex<Option<SchedulerError>>>> {
        let shared = self.shared_ref(HostLocation::RenewHeldLease)?;
        Ok(Arc::clone(&shared.renewal_refusal_for_test))
    }

    /// Workflow #427-A fix 1, test builds: whether a policy dispatch could go to the instance
    /// `instance_alias` names now (the admission's occupancy: no holder, no eligible waiting
    /// claim, no registered policy run and no takeover cooldown).
    #[cfg(test)]
    pub(crate) fn policy_instance_free_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<bool> {
        let shared = self.shared_ref(HostLocation::ReadPolicyRunsInFlight)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let now_unix_ms = shared.runtime_clock_sample()?.unix_ms;
        Ok(shared
            .instance_occupancy(instance_id, now_unix_ms)?
            .is_none())
    }

    /// RESUME-DEFER fix round 1, test builds: the routine gate of the instance `instance_alias`
    /// names, read now as its routine claims are judged by it (`routine_gate`).
    #[cfg(test)]
    pub(crate) fn routine_gate_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<ClaimGate> {
        let shared = self.shared_ref(HostLocation::ReadRoutineGate)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.routine_gate(instance_id)
    }

    /// Workflow #427-A, test builds and the `test-hooks` feature: requests the host's stop as
    /// its close does first, without closing it, so that a test orders a handed-off run's worker
    /// after the request.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn request_shutdown_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::ReadRuntimeShutdown)?
            .fatal
            .request_shutdown();
        Ok(())
    }

    /// Workflow #427-A, test builds and the `test-hooks` feature: whether a policy run is
    /// registered on the instance `instance_alias` names (in flight or abandoned), and whether a
    /// worker still holds it.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn policy_run_in_flight_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<(bool, bool)> {
        let shared = self.shared_ref(HostLocation::ReadPolicyRunsInFlight)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        Ok((
            shared.policy_run_registered(instance_id)?,
            shared.policy_run_working(instance_id)?,
        ))
    }

    pub fn record_policy_planning_signal(
        &self,
        signal: PolicyPlanningSignalEventData,
    ) -> RuntimeHostResult<()> {
        if matches!(
            signal.kind,
            actingcommand_contract::PolicyPlanningSignalKind::DetectionReserved
                | actingcommand_contract::PolicyPlanningSignalKind::DetectionQuotaExhausted
        ) {
            return Err(RuntimeHostError::request(
                HostCode::PolicyDetectionSignalRuntimeOwned,
                HostLocation::RecordPolicyPlanningSignal,
                RuntimeErrorCode::InvalidRequest,
            ));
        }
        self.work_ref(HostLocation::RecordPolicyPlanningSignal)?
            .record_policy_planning_signal(signal)
    }

    pub fn record_pipeline_performance(
        &self,
        signal: PipelinePerformanceSignal,
    ) -> RuntimeHostResult<()> {
        self.work_ref(HostLocation::RecordPipelinePerformance)?
            .record_pipeline_performance(signal)
    }

    pub fn performance_control_directive(
        &self,
        instance_id: &str,
    ) -> RuntimeHostResult<PerformanceControlDirective> {
        self.shared_ref(HostLocation::ReadPerformanceControlDirective)?
            .performance_control_directive(instance_id)
    }

    #[cfg(test)]
    pub(crate) fn process_request_for_test(
        &self,
        request: &RuntimeRequest,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<RuntimeReceipt> {
        self.shared
            .as_ref()
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    crate::codes::HostCode::RuntimeHostClosed,
                    crate::codes::test_spellings::TestLocation::ProcessTestRequest,
                    RuntimeErrorCode::RuntimeUnavailable,
                )
            })?
            .process_request(request, connection_id)
    }

    /// Workflow #455 G-R2a (the coordinator's ruling of 11-14 on #1702): `request` handled from
    /// the door on with no channel, which no client request has (the door tags each with its
    /// connection's), so a test can show what a handler does with a request that names none.
    #[cfg(test)]
    pub(crate) fn process_request_without_channel_for_test(
        &self,
        request: &RuntimeRequest,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<RuntimeReceipt> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::ProcessTestRequest)?
            .process_request_at_door(
                request,
                None,
                connection_id,
                None,
                MaterialReadContext::for_request(request, DEFAULT_RUNTIME_MAX_FRAME_BYTES)?,
            )
    }

    /// Workflow #369 S5: the outcome of a refused request; ledger revision 3 carries the
    /// refusal's facts as its values (they were the native detail's `key=value` tokens).
    #[cfg(test)]
    pub(crate) fn failure_outcome_for_test(
        &self,
        request_id: RequestId,
    ) -> RuntimeHostResult<Option<actingcommand_contract::outcome::Outcome>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::ReadFailureDetailForTest)?;
        Ok(lock(
            &shared.failure_outcomes_for_test,
            crate::codes::test_spellings::TestLocation::ReadFailureDetailForTest,
        )?
        .get(&request_id)
        .cloned())
    }

    /// Workflow #463 V2 fix round 1: the parameters each contained run of this host overlaid its
    /// snapshots with, in the order the runs reached their execution.
    #[cfg(test)]
    pub(crate) fn run_parameters_for_test(
        &self,
    ) -> RuntimeHostResult<Vec<actingcommand_execution_kernel::RunParameters>> {
        let shared = self.shared_ref(HostLocation::EvaluatePolicyCycle)?;
        Ok(shared
            .run_parameters_for_test
            .lock()
            .expect("the run parameters of the gate tests")
            .clone())
    }

    /// Workflow #428 S168-4: the native detail of a refused request, when it had one.
    #[cfg(test)]
    pub(crate) fn failure_detail_for_test(
        &self,
        request_id: RequestId,
    ) -> RuntimeHostResult<Option<String>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::ReadFailureDetailForTest)?;
        Ok(lock(
            &shared.failure_details_for_test,
            crate::codes::test_spellings::TestLocation::ReadFailureDetailForTest,
        )?
        .get(&request_id)
        .cloned()
        .flatten())
    }

    #[cfg(test)]
    pub(crate) fn pause_queue_operation_after_snapshot_for_test(
        &self,
        operation: QueueOperationTestKind,
        request_id: RequestId,
    ) -> RuntimeHostResult<QueueOperationTestControl> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::InstallQueueOperationTestHook,
        )?;
        let snapshot_reached = Arc::new(Barrier::new(2));
        let resume = Arc::new(Barrier::new(2));
        let mut slot = lock(
            &shared.queue_operation_test_hook,
            crate::codes::test_spellings::TestLocation::InstallQueueOperationTestHook,
        )?;
        if slot.is_some() {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::QueueOperationTestHookAlreadyInstalled,
                crate::codes::test_spellings::TestLocation::InstallQueueOperationTestHook,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        *slot = Some(QueueOperationTestHook {
            operation,
            request_id,
            snapshot_reached: Arc::clone(&snapshot_reached),
            resume: Arc::clone(&resume),
        });
        Ok(QueueOperationTestControl {
            snapshot_reached,
            resume,
        })
    }

    #[cfg(test)]
    pub(crate) fn expire_all_queued_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::ExpireAllQueuedForTest)?
            .expire_all_queued_runtime()
    }

    /// Workflow #369 S4: the end of a granted (non-scheduled) policy dispatch's lease, as its
    /// agent ends it: an explicit release under the dispatch's request links, so no run-linked
    /// settlement reads it; the key returns to the instance's queue.
    #[cfg(test)]
    pub(crate) fn release_policy_dispatch_lease_for_test(
        &self,
        context: &PolicyRunContext,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::ReleasePolicyDispatchLeaseForTest,
        )?;
        let request = context
            .request()
            .validate()
            .map_err(|_| runtime_identifier_error())?;
        let release_request_id = *shared
            .events
            .issuer()
            .mint_request_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let connection_id = ConnectionId::new(POLICY_CONNECTION_VALUE).map_err(|error| {
            RuntimeHostError::scheduler(crate::codes::HostLocation::BuildPolicyConnection, &error)
        })?;
        shared
            .release_lease(
                &request,
                release_request_id,
                context.lease_token(),
                connection_id,
                None,
            )
            .map(|_| ())
            .map_err(|failure| *failure.error)
    }

    /// Workflow #369 S1: one sweep tick (queue expiry, lapsed leases, backstop pump).
    #[cfg(test)]
    pub(crate) fn expire_due_leases_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::ExpireDueLeasesForTest)?
            .expire_due_leases()
    }

    /// Workflow #461: the end of the client connection `connection_id` once its stream is gone, as
    /// the connection's thread runs it (`requests::end_connection`): its queued claims and leases
    /// are cleaned up as a disconnect's, a failure is recorded and a fatal one latched and
    /// returned.
    #[cfg(test)]
    pub(crate) fn end_connection_for_test(
        &self,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EndConnectionForTest)?;
        requests::end_connection(shared, connection_id, None)
    }

    /// Workflow #475, test builds: runs `hook` once in the next close of an instance's resources
    /// that finds a session to close, before that close asks its write authority
    /// (`begin_resource_close`), as a device call that outlasts a lease lets it lapse there.
    #[cfg(test)]
    pub(crate) fn run_before_next_resource_close_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let location =
            crate::codes::test_spellings::TestLocation::RunBeforeNextResourceCloseForTest;
        *lock(
            &self.shared_ref(location)?.resource_close_hook_for_test,
            location,
        )? = Some(hook);
        Ok(())
    }

    /// Workflow #475, test builds: whether the owner is retained as unconfirmed
    /// (`OwnerGuard::retain_unconfirmed`), which only the Runtime's own fatal paths do.
    #[cfg(test)]
    pub(crate) fn owner_retained_unconfirmed_for_test(&self) -> RuntimeHostResult<bool> {
        let location = crate::codes::test_spellings::TestLocation::OwnerRetainedUnconfirmedForTest;
        let disposition =
            lock(&self.shared_ref(location)?.owner, location)?.retained_resource_disposition()?;
        Ok(disposition == Some(actingcommand_contract::OwnerResourceDisposition::Unconfirmed))
    }

    /// Workflow #475 fix round 1, test builds: how many failed runs' hand-overs of their key to
    /// their ladder (`hand_off_to_ladder`) withheld the key because the lease owed the close its
    /// lapsed lease refused, since the host started.
    #[cfg(test)]
    pub(crate) fn ladder_hand_offs_withheld_for_test(&self) -> RuntimeHostResult<u64> {
        let location = crate::codes::test_spellings::TestLocation::LadderHandOffsWithheldForTest;
        Ok(self
            .shared_ref(location)?
            .ladder_hand_offs_withheld_for_test
            .load(Ordering::Acquire))
    }

    /// Workflow #458 fix round 1: whether the resident lease sweep's thread still runs.
    #[cfg(test)]
    pub(crate) fn sweep_thread_runs_for_test(&self) -> bool {
        self.sweep_thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }

    /// #411 A64: holds the lease sweep's expiry scan (`expire_due_leases`) until the returned
    /// guard drops, so that a run's own lease end, not the sweep, meets the run's lapsed lease.
    #[cfg(test)]
    pub(crate) fn hold_lease_expiry_scan_for_test(&self) -> RuntimeHostResult<MutexGuard<'_, ()>> {
        let shared = self
            .shared_ref(crate::codes::test_spellings::TestLocation::SerializeTestLeaseExpiryScan)?;
        lock(
            &shared.lease_expiry_scan_test_gate,
            crate::codes::test_spellings::TestLocation::SerializeTestLeaseExpiryScan,
        )
    }

    /// Workflow #398 RD-2: one event of the running device-link watch, handed in as its reader
    /// hands it (the fake provider's watch reports nothing by itself).
    #[cfg(test)]
    pub(crate) fn device_link_event_for_test(
        &self,
        event: actingcommand_execution_kernel::DeviceLinkWatchEvent,
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::DeviceLinkEventForTest)?;
        shared.device_link_event(shared.device_link_generation()?, event)
    }

    /// Workflow #398 RD-2: one tick of the device links' timers at the host clock, as the lease
    /// sweep runs it.
    #[cfg(test)]
    pub(crate) fn device_link_tick_for_test(&self) -> RuntimeHostResult<()> {
        let shared = self.shared.as_ref().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeHostClosed,
                crate::codes::test_spellings::TestLocation::DeviceLinkTickForTest,
                RuntimeErrorCode::RuntimeUnavailable,
            )
        })?;
        device_link::tick(shared)
    }

    /// #411 A38: one tick of the fences' periodic self-checks at the host clock, as the lease
    /// sweep runs it.
    #[cfg(test)]
    pub(crate) fn fence_recheck_tick_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::FenceRecheckTickForTest)?
            .recheck_resource_fences()
    }

    /// Workflow #489 AVAIL-1: one tick of the unavailable instances' probes at the host clock, as
    /// the lease sweep runs it.
    #[cfg(test)]
    pub(crate) fn unavailable_probe_tick_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::UnavailableProbeTickForTest)?
            .probe_unavailable_instances()
    }

    /// Workflow #489 AVAIL-1 fix round 1: `instance_alias` as the unavailable instances hold it
    /// (`None` while it is not one), which no status answers in this release.
    #[cfg(test)]
    pub(crate) fn unavailable_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<UnavailableForTest>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::UnavailableForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.unavailable_for_test(instance_id)
    }

    /// Workflow #489 AVAIL-1: opens `instance_alias`'s recovery cool-down window until
    /// `until_unix_ms`, as a ladder that got the key would.
    #[cfg(test)]
    pub(crate) fn open_recovery_cooldown_for_test(
        &self,
        instance_alias: &str,
        until_unix_ms: u64,
    ) -> RuntimeHostResult<()> {
        let shared = self
            .shared_ref(crate::codes::test_spellings::TestLocation::OpenRecoveryCooldownForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.open_cooldown_window_for_test(instance_id, until_unix_ms)
    }

    /// #503 LADDER-HOLD fix round 2: the end of `instance_alias`'s recovery cool-down window in
    /// force (`0` while none was opened), as an admission reads it.
    #[cfg(test)]
    pub(crate) fn recovery_cooldown_until_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<u64> {
        let shared = self
            .shared_ref(crate::codes::test_spellings::TestLocation::OpenRecoveryCooldownForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.cooldown_window_until(instance_id)
    }

    /// FG-LOST fix round 1 (the review's S3): direction ①'s window of the trigger item `item` for
    /// `instance_alias`, as the counter holds it in memory: when each failure it holds counted,
    /// oldest first, and how many bursts of that item and instance are registered and not
    /// admitted yet.
    #[cfg(test)]
    pub(crate) fn stability_window_for_test(
        &self,
        instance_alias: &str,
        item: &str,
    ) -> RuntimeHostResult<(Vec<u64>, usize)> {
        let location = HostLocation::RecoveryStabilityAdmission;
        let shared = self.shared_ref(location)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        Ok(lock(&shared.stability_counter, location)?.window_for_test(instance_id, item))
    }

    /// Workflow #490 ENTRY-A: the next settlement of a scheduled run settles it as a run that failed
    /// at its entry (its input's failure identity must not accumulate), as the live settlement does
    /// for such a run.
    #[cfg(test)]
    pub(crate) fn settle_next_policy_run_at_entry_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::SettleAtEntryForTest)?
            .settle_next_for_test(entry_blocks::SettleForTest::AtEntry)
    }

    /// Workflow #490 ENTRY-A2: the next settlement of a scheduled run settles it as a run whose
    /// main package started (its entry worked), as the live settlement does for such a run.
    #[cfg(test)]
    pub(crate) fn settle_next_policy_run_past_its_entry_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::SettlePastEntryForTest)?
            .settle_next_for_test(entry_blocks::SettleForTest::PastEntry)
    }

    /// Workflow #490 ENTRY-A: a recovery of `instance_alias` ended its entry block, as a ladder's
    /// `recovered` end does, whichever rung recovered it.
    #[cfg(test)]
    pub(crate) fn recover_instance_for_test(&self, instance_alias: &str) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::RecoverInstanceForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.end_entry_block(instance_id)
    }

    /// Workflow #490 ENTRY-A fix round 3: the climbs of `instance_alias`'s stretch, if one runs,
    /// and when the latest ended (ruling 3).
    #[cfg(test)]
    pub(crate) fn entry_climbs_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<(u32, u64)>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryBlockForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.entry_climbs_for_test(instance_id)
    }

    /// Workflow #490 ENTRY-A fix rounds 2 and 3: a scheduled run was let in on `instance_alias`
    /// (its main package started after its entry check), as its settlement tells the entry blocks.
    #[cfg(test)]
    pub(crate) fn let_run_in_for_test(&self, instance_alias: &str) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::LetRunInForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.note_entry_let_in_for_test(instance_id)
    }

    /// Workflow #490 ENTRY-A fix round 2 (ruling 2): whether `instance_alias`'s entry block, if it
    /// has one, climbs from the application restart.
    #[cfg(test)]
    pub(crate) fn entry_block_restarts_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<bool>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryBlockForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.entry_block_restarts_for_test(instance_id)
    }

    /// Workflow #490 ENTRY-A fix round 2 (ruling 6): `instance_alias`'s stretch of blocks, if one
    /// runs: when it began and whether a person was told.
    #[cfg(test)]
    pub(crate) fn entry_stretch_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<(u64, bool)>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryBlockForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.entry_stretch_for_test(instance_id)
    }

    /// #479 PERSON fix round 1: `instance_alias`'s stretch as a block's own recovery that met a
    /// page for a person leaves it (one climb ended now, a person told, no climb again).
    #[cfg(test)]
    pub(crate) fn seed_person_stopped_stretch_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryBlockForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.seed_person_stopped_stretch_for_test(instance_id)
    }

    /// #479 PERSON fix round 1: how a block of `instance_alias` set now would climb: `None` at
    /// once, else held until the time named.
    #[cfg(test)]
    pub(crate) fn entry_climb_paced_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryBlockForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.entry_climb_paced_for_test(instance_id)
    }

    /// Workflow #490 ENTRY-A fix round 2 (ruling 7): while `refuse`, the queue refuses every
    /// ladder claim as a full queue does; returns the refusals so far.
    #[cfg(test)]
    pub(crate) fn refuse_ladder_claims_for_test(&self, refuse: bool) -> RuntimeHostResult<u64> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryBlockTickForTest)?;
        shared
            .refuse_ladder_claims_for_test
            .store(refuse, Ordering::Release);
        Ok(shared
            .ladder_claims_refused_for_test
            .load(Ordering::Acquire))
    }

    /// Workflow #490 ENTRY-A fix round 2 (ruling 7): the ladder claims refused so far while a test
    /// refused them.
    #[cfg(test)]
    pub(crate) fn ladder_claims_refused_for_test(&self) -> RuntimeHostResult<u64> {
        Ok(self
            .shared_ref(crate::codes::test_spellings::TestLocation::EntryBlockTickForTest)?
            .ladder_claims_refused_for_test
            .load(Ordering::Acquire))
    }

    /// Workflow #490 ENTRY-A fix round 4 (rulings 2 and 3): the pair of `task_id` on
    /// `instance_alias`, if its latest scheduled run failed at its entry: its failures at the entry
    /// in a row and against it, when it may be dispatched again, and whether it is set aside.
    #[cfg(test)]
    pub(crate) fn entry_pair_for_test(
        &self,
        instance_alias: &str,
        task_id: &str,
    ) -> RuntimeHostResult<Option<entry_blocks::EntryPairForTest>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryPairForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.entry_pair_for_test(instance_id, task_id)
    }

    /// Workflow #490 ENTRY-A fix round 6 (rulings 3 and 4): the pair of `task_id` on
    /// `instance_alias` seeded as `in_a_row` failures at the entry in a row in an unknown window,
    /// the latest observed at `latest_unix_ms` (fix round 7; `0`: the Runtime clock's time now),
    /// waiting until `until_unix_ms`, and with `set_aside` set aside for a day (`(in_a_row,
    /// latest_unix_ms, until_unix_ms, set_aside)`).
    #[cfg(test)]
    pub(crate) fn seed_entry_pair_for_test(
        &self,
        instance_alias: &str,
        task_id: &str,
        seeded: (u32, u64, u64, bool),
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryPairForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.seed_entry_pair_for_test(instance_id, task_id, seeded)
    }

    /// SETASIDE-KEEP: every pair of `instance_alias` whose latest scheduled run failed at its entry
    /// is released, as a catalogue that binds its task anew or a changed package of its game
    /// releases it: its wait (fix round 1: but for the cool-down window its latest failure met the
    /// ladder in) and its being set aside end, its evidence stays, and it is set aside again only
    /// by a failure after the instance let another scheduled run in since.
    #[cfg(test)]
    pub(crate) fn release_entry_pairs_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryPairForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.release_entry_pairs_for_test(instance_id)
    }

    /// #503 PACE: the pair of `task_id` on `instance_alias`, if its latest scheduled runs failed:
    /// its failures in a row, those against it, the time before which it is not dispatched there
    /// and whether it is set aside.
    #[cfg(test)]
    pub(crate) fn failure_pair_for_test(
        &self,
        instance_alias: &str,
        task_id: &str,
    ) -> RuntimeHostResult<Option<failure_pairs::FailurePairForTest>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::FailurePairForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.failure_pair_for_test(instance_id, task_id)
    }

    /// #503 PACE: the pair of `task_id` on `instance_alias` seeded as `in_a_row` failures in a row
    /// in the window ending at `window_end`, the latest settled at `latest_unix_ms`, waiting until
    /// `until_unix_ms`, and with `set_aside` set aside
    /// (`(in_a_row, latest_unix_ms, until_unix_ms, window_end, set_aside)`).
    #[cfg(test)]
    pub(crate) fn seed_failure_pair_for_test(
        &self,
        instance_alias: &str,
        task_id: &str,
        seeded: (u32, u64, u64, u64, bool),
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::FailurePairForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.seed_failure_pair_for_test(instance_id, task_id, seeded)
    }

    /// Workflow #490 ENTRY-A fix round 8 (ruling 1): `instance_alias`'s entry block counts
    /// `task_id` among the tasks whose failures set or renewed it, as a failure at the entry of
    /// that task settled while the block stands does; `false` when the instance is not blocked.
    #[cfg(test)]
    pub(crate) fn seed_entry_setter_for_test(
        &self,
        instance_alias: &str,
        task_id: &str,
    ) -> RuntimeHostResult<bool> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryPairForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.seed_entry_setter_for_test(instance_id, task_id)
    }

    /// Workflow #490 ENTRY-A: `instance_alias`'s entry block, if it has one: the gate the
    /// evaluation reads, whether a person was told, and when its held recovery is due.
    #[cfg(test)]
    pub(crate) fn entry_block_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<entry_blocks::EntryBlockForTest>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryBlockForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.entry_block_for_test(instance_id)
    }

    /// #503 LADDER-HOLD: when the recovery the cool-down suppressed that `instance_alias` keeps is
    /// due at the earliest, if it keeps one.
    #[cfg(test)]
    pub(crate) fn cooled_recovery_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::EntryBlockForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.kept_cooled_recovery(instance_id)
    }

    /// #503 LADDER-HOLD fix round 1, test only: every pair whose scheduled runs keep failing starts
    /// from nothing, as a catalogue that holds none of their tasks drops them (SETASIDE-KEEP).
    #[cfg(test)]
    pub(crate) fn clear_failure_pairs_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::FailurePairForTest)?
            .change_failure_pairs(&|_: InstanceId, _: &str| crate::failure_pacing::PairChange::Gone)
    }

    /// #503 LADDER-HOLD: the end of the cool-down window the latest failure of `task_id`'s pair on
    /// `instance_alias` met the ladder in (`0`: none), if the pair is kept.
    #[cfg(test)]
    pub(crate) fn failure_pair_ladder_hold_for_test(
        &self,
        instance_alias: &str,
        task_id: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::FailurePairForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.failure_pair_ladder_hold_for_test(instance_id, task_id)
    }

    /// Workflow #490 ENTRY-A: one tick of the entry-blocked instances' held recoveries at the host
    /// clock, as the lease sweep runs it.
    #[cfg(test)]
    pub(crate) fn entry_block_tick_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::EntryBlockTickForTest)?
            .take_up_entry_recoveries()
    }

    /// Workflow #489 AVAIL-1: the idle action holds `instance_alias`'s emulator stopped (its
    /// `stop_emulator` done, no wake planned), as a start restores an instance it closed.
    #[cfg(test)]
    pub(crate) fn hold_emulator_stopped_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<()> {
        let shared = self
            .shared_ref(crate::codes::test_spellings::TestLocation::HoldEmulatorStoppedForTest)?;
        lock(&shared.idle, crate::codes::IdleLocation::Check)?.restore(
            instance_alias,
            crate::idle_action::KeptIdle {
                action: actingcommand_runtime_config::IdleAction::StopEmulator,
                wake_at_unix_ms: None,
                woken: false,
                always_on: false,
            },
        );
        Ok(())
    }

    /// Workflow #398 RD-5b: one sample of every handset's device state at once, as the sampler
    /// runs it when a sample is due.
    #[cfg(test)]
    pub(crate) fn device_state_sample_for_test(&self) -> RuntimeHostResult<()> {
        let shared = self.shared.as_ref().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeHostClosed,
                crate::codes::test_spellings::TestLocation::DeviceStateSampleForTest,
                RuntimeErrorCode::RuntimeUnavailable,
            )
        })?;
        device_state::sample(shared, true)
    }

    /// Workflow #369 S1: the instance's admission guard, for a test thread to hold.
    #[cfg(test)]
    pub(crate) fn instance_admission_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Arc<Mutex<()>>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::InstanceAdmissionForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared
            .instance_guard(instance_id)
            .map_err(|failure| *failure.error)
    }

    /// Workflow #369 S1: replaces a registered instance's ADB endpoint (for example with a
    /// pending discovery binding) and returns the previous one.
    #[cfg(test)]
    pub(crate) fn replace_instance_endpoint_for_test(
        &self,
        instance_alias: &str,
        endpoint: Option<ResolvedInstanceEndpoint>,
    ) -> RuntimeHostResult<Option<ResolvedInstanceEndpoint>> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::ReplaceInstanceEndpointForTest,
        )?;
        let mut registry = lock(
            &shared.registered_instances,
            crate::codes::test_spellings::TestLocation::ReplaceTestInstanceEndpoint,
        )?;
        let instance = registry
            .values_mut()
            .find(|instance| instance.instance_alias == instance_alias)
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    crate::codes::test_spellings::TestCode::TestInstanceMissing,
                    crate::codes::test_spellings::TestLocation::ReplaceInstanceEndpointForTest,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        Ok(std::mem::replace(&mut instance.adb_endpoint, endpoint))
    }

    /// Workflow #369 S1: a Runtime-internal claim of `kind` on `instance_alias`.
    #[cfg(test)]
    pub(crate) fn request_host_claim_for_test(
        &self,
        instance_alias: &str,
        kind: ClaimKind,
    ) -> RuntimeHostResult<HostClaimForTest> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::RequestHostClaimForTest)?;
        let (actor, source) = scheduled_request_transport_origin(
            shared
                .resolve_instance(instance_alias)
                .map_err(|failure| *failure.error)?
                .provenance(),
        );
        let issuer = shared.events.issuer();
        let holder_id = *issuer
            .mint_holder_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let request = RuntimeRequest::new(
            issuer
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?,
            issuer
                .mint_correlation_id()
                .map_err(|_| runtime_identifier_error())?,
            None,
            actor,
            source,
            unix_ms_now()?,
            RuntimeOperation::AcquireLease {
                instance_alias: instance_alias.to_owned(),
                holder_id,
            },
        )
        .map_err(|_| runtime_identifier_error())?;
        let connection_id = ConnectionId::new(u64::MAX - 64).map_err(|error| {
            RuntimeHostError::scheduler(
                crate::codes::test_spellings::TestLocation::BuildTestClaimConnection,
                &error,
            )
        })?;
        let admission = shared
            .request_host_claim(
                lease::HostClaim {
                    request: &request,
                    instance_alias,
                    holder_id,
                    connection_id,
                    kind,
                    priority: actingcommand_contract::LeasePriority::Normal,
                    lease_ttl_ms: 60_000,
                },
                None,
            )
            .map_err(|failure| *failure.error)?;
        let (granted, queued, grant) = match admission {
            lease::HostClaimAdmission::Granted(token) => (Some(token), None, None),
            lease::HostClaimAdmission::Queued { status, grant } => {
                (None, Some(status), Some(grant))
            }
        };
        Ok(HostClaimForTest {
            request,
            connection_id,
            granted,
            queued,
            grant,
        })
    }

    /// Workflow #369 S3a: a startup package run under a held claim's token, with no lease of
    /// its own; returns the claim and the run's result.
    #[cfg(test)]
    pub(crate) fn run_package_on_held_claim_for_test(
        &self,
        instance_alias: &str,
        request: ContainedTaskRequest,
    ) -> RuntimeHostResult<(HostClaimForTest, Result<RuntimeResult, RuntimeHostError>)> {
        self.run_host_package_for_test(
            instance_alias,
            request,
            startup_package::HostPackageRun::StartupPackage,
        )
    }

    /// Workflow #526 standby: [`Self::run_package_on_held_claim_for_test`] of a run of the
    /// instance's standby package, not judged.
    #[cfg(test)]
    pub(crate) fn run_standby_package_on_held_claim_for_test(
        &self,
        instance_alias: &str,
        request: ContainedTaskRequest,
    ) -> RuntimeHostResult<(HostClaimForTest, Result<RuntimeResult, RuntimeHostError>)> {
        self.run_host_package_for_test(
            instance_alias,
            request,
            startup_package::HostPackageRun::IdleStandby,
        )
    }

    #[cfg(test)]
    fn run_host_package_for_test(
        &self,
        instance_alias: &str,
        request: ContainedTaskRequest,
        run: startup_package::HostPackageRun,
    ) -> RuntimeHostResult<(HostClaimForTest, Result<RuntimeResult, RuntimeHostError>)> {
        let claim = self.request_host_claim_for_test(instance_alias, ClaimKind::StartupPackage)?;
        let token = claim.granted.clone().ok_or_else(|| {
            RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::TestClaimNotGranted,
                crate::codes::test_spellings::TestLocation::RunPackageOnHeldClaimForTest,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let shared = self
            .shared_ref(crate::codes::test_spellings::TestLocation::RunPackageOnHeldClaimForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let pending = startup_package::PendingStartupPackage {
            instance_id,
            instance_alias: instance_alias.to_owned(),
            request,
            causation_id: shared
                .events
                .issuer()
                .mint_causation_id()
                .map_err(|_| runtime_identifier_error())?,
            control_request_id: claim.request.request_id(),
            run,
            recovery_rung: false,
            configured_return_home: None,
            standby: None,
        };
        let result = shared
            .prepare_package_run(&pending, token.holder_id())
            .and_then(|run| {
                shared.run_prepared_package(
                    run,
                    contained_task::HeldPackageLease {
                        token,
                        connection_id: claim.connection_id,
                    },
                )
            })
            .map(|success| success.result)
            .map_err(|failure| *failure.error);
        Ok((claim, result))
    }

    /// A startup package's claim without the emulator control (Workflow #369 S6b): its
    /// scheduling intent is recorded and the claim queued (`schedule_startup_package`, the path
    /// of a start that hands it no key); on a free instance it is granted at once.
    #[cfg(test)]
    pub(crate) fn schedule_startup_package_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<StartupPackageDisposition> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::ScheduleStartupPackageForTest,
        )?;
        let resolved = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?;
        let instance_id = resolved.instance_id();
        let links = shared.events.system_links()?.with_instance_id(
            shared
                .events
                .issuer()
                .issue_registered_instance(instance_id),
        );
        let control_request_id = *shared
            .events
            .issuer()
            .mint_request_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let pending = shared
            .prepare_startup_package(&resolved, links, control_request_id)
            .map_err(|failure| *failure.error)?;
        shared
            .schedule_startup_package(pending)
            .map_err(|failure| *failure.error)
    }

    /// RESUME-DEFER fix round 1 (the review's S4), tests: cancels the queued startup claims of
    /// `instance_alias` as a stop or a failed preparation does (`cancel_queued_startup_claims`).
    #[cfg(test)]
    pub(crate) fn cancel_queued_startup_claims_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::ScheduleStartupPackageForTest,
        )?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared
            .cancel_queued_startup_claims(instance_id)
            .map_err(|failure| *failure.error)
    }

    /// Workflow #463 U1, fix round 2 (rule 5): runs the startup package of `instance_alias` on
    /// the test's thread, on the key `token` that `request` (the lease's `AcquireLease`) holds on
    /// `connection_id`, as a granted startup claim runs it (`run_package_on_key`, its scheduling
    /// intent recorded first): the run's failure code when it failed.
    #[cfg(test)]
    pub(crate) fn run_startup_package_on_key_for_test(
        &self,
        instance_alias: &str,
        request: RuntimeRequest,
        token: LeaseToken,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<Result<(), &'static str>> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::ScheduleStartupPackageForTest,
        )?;
        let resolved = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?;
        let links = shared.events.system_links()?.with_instance_id(
            shared
                .events
                .issuer()
                .issue_registered_instance(resolved.instance_id()),
        );
        let control_request_id = *shared
            .events
            .issuer()
            .mint_request_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let pending = shared
            .prepare_startup_package(&resolved, links, control_request_id)
            .map_err(|failure| *failure.error)?
            .expect("the instance's startup package");
        let mut key = host_claims::HostKey {
            request,
            token,
            connection_id,
            own_front: None,
        };
        Ok(shared
            .run_package_on_key(&pending, &mut key, None)?
            .map(drop))
    }

    /// Workflow #369 W-2: the next payload any instance worker takes panics at its start.
    #[cfg(test)]
    pub(crate) fn inject_instance_worker_panic_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(
            crate::codes::test_spellings::TestLocation::InjectInstanceWorkerPanicForTest,
        )?
        .worker_panic_for_test
        .store(true, Ordering::Release);
        Ok(())
    }

    /// Workflow #387 D1c-G: the next contained task frame whose geometry is retained reads a
    /// zero width (`contained_task_geometry_frame_extent_invalid`). The frame copy of the capture
    /// pipeline refuses a frame with a zero side before that point, so only this hook reaches it.
    #[cfg(test)]
    pub(crate) fn inject_frame_extent_fault_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(
            crate::codes::test_spellings::TestLocation::InjectTestTaskGeometryFrameExtentFault,
        )?
        .frame_extent_fault_for_test
        .store(true, Ordering::Release);
        Ok(())
    }

    /// The `ask`-th action seed runs ask for from now on (from 1) counts as handed out already in
    /// its run, as a kernel that asked for that step's seed a second time would find it. No
    /// kernel path asks twice, so only this hook reaches the check that refuses it.
    #[cfg(test)]
    pub(crate) fn inject_action_seed_reuse_for_test(&self, ask: u64) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InjectTestActionSeedReuse)?
            .action_seed_reuse_for_test
            .store(ask, Ordering::Release);
        Ok(())
    }

    /// RUN-SCOPE (0.12.149), tests: runs `hook` once on the run object of the next contained run of
    /// the instance `instance_alias`, after its diagnostic began and its first configuration record
    /// was written, before its kernel's first request; the hook sends that run's requests as a
    /// kernel would ([`RunObjectForTest`]).
    #[cfg(test)]
    pub(crate) fn before_run_kernel_for_test<F>(
        &self,
        instance_alias: &str,
        hook: F,
    ) -> RuntimeHostResult<()>
    where
        F: FnOnce(&mut RunObjectForTest<'_, '_>) + Send + 'static,
    {
        *lock(
            &self
                .shared_ref(crate::codes::test_spellings::TestLocation::InjectTestRunBreach)?
                .run_object_hook_for_test,
            crate::codes::test_spellings::TestLocation::InjectTestRunBreach,
        )? = Some((instance_alias.to_owned(), Box::new(hook)));
        Ok(())
    }

    /// RUN-SCOPE (0.12.149), tests: the `start`-th step any run starts from now on (from 1) finds
    /// its step open already, as a kernel that started that step a second time would leave it.
    /// No kernel path does, so only this hook reaches the check that refuses it.
    #[cfg(test)]
    pub(crate) fn reopen_step_for_test(&self, start: u64) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InjectTestRunBreach)?
            .step_reopen_for_test
            .store(start, Ordering::Release);
        Ok(())
    }

    /// RUN-SCOPE (0.12.149), tests: the next `Finalizing` a run sends finds one step of the run
    /// still open, as a kernel that finalized before it finished that step would leave it.
    #[cfg(test)]
    pub(crate) fn open_step_at_finalizing_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InjectTestRunBreach)?
            .finalizing_open_step_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// RUN-SCOPE fix round 1 (U3), tests only: the ledger refuses the next breach warning a run
    /// writes, as it refuses a record it cannot write
    /// (`run_breach_warning_injected_refusal`, fatal).
    #[cfg(test)]
    pub(crate) fn refuse_next_breach_warning_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InjectTestRunBreach)?
            .breach_warning_refusal_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// REC-CONTENT (the coordinator's ruling of 12-10, test 7), tests only: the ledger's write of
    /// the next record of `event_type` fails after its draft passed the content check, as a
    /// writer that gave up on it would (`run_record_write_injected_failure`, fatal, a
    /// `ledger_failure`); nothing of it is written.
    #[cfg(test)]
    pub(crate) fn fail_next_record_write_for_test(
        &self,
        event_type: EventType,
    ) -> RuntimeHostResult<()> {
        *lock(
            &self
                .shared_ref(crate::codes::test_spellings::TestLocation::InjectTestRunBreach)?
                .record_write_failure_for_test,
            crate::codes::test_spellings::TestLocation::InjectTestRunBreach,
        )? = Some(event_type);
        Ok(())
    }

    /// REC-CONTENT (test 5), tests only: the next route a run's navigation plans is recorded from
    /// an empty page, which the ledger's content check refuses (`invalid_task_semantic_label`). No
    /// navigation plans a route from no page, so only this hook reaches that refusal there.
    #[cfg(test)]
    pub(crate) fn refuse_next_planned_route_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InjectTestRunBreach)?
            .route_refusal_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// REC-CONTENT (test 6), tests only: the next linear failure detail a run records ends with a
    /// control character, which the ledger's content check refuses in a native detail
    /// (`invalid_lifecycle_native_detail`). A detail the Runtime makes is cleaned where it is made
    /// since NATIVE-DETAIL, so a screen's text in it has it refused no more; the detail is a value
    /// read back, which with an empty detail is what is left to take that path.
    #[cfg(test)]
    pub(crate) fn refuse_next_linear_detail_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InjectTestRunBreach)?
            .linear_detail_refusal_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Since 0.12.181, tests only: the backend's span of each next committed input, in order, in
    /// place of the kernel's measurement of it, as a backend that answered in that time: the
    /// input's `input.committed` and a contained run's step take it
    /// (`HostShared::committed_touch_response`). An input past the list keeps the measurement.
    #[cfg(test)]
    pub(crate) fn script_touch_responses_for_test(
        &self,
        spans: impl IntoIterator<Item = u64>,
    ) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::ScriptTouchResponsesForTest;
        lock(
            &self.shared_ref(location)?.touch_responses_for_test,
            location,
        )?
        .extend(spans);
        Ok(())
    }

    /// REC-CONTENT (the coordinator's revision of 12-10, W2), tests only: the fact store's
    /// synchronization after the next run's linear failure detail was written fails with the
    /// content check's own code and operation (`invalid_lifecycle_native_detail` at
    /// `sanitize_runtime_event`, fatal), as a refusal of an invalidation the synchronization
    /// drafts would answer, after that record is in the ledger.
    #[cfg(test)]
    pub(crate) fn fail_next_run_failure_detail_sync_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InjectTestRunBreach)?
            .run_failure_detail_sync_failure_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// LEASE-GONE (the coordinator's ruling of 12-10, test 3), tests only: asks the run executing
    /// on `instance_id` to stop at its next checkpoint, as its client's cancel (`pause` false) or
    /// an instance pause's drain (`pause` true) asks it; `false` when no run executes there.
    #[cfg(test)]
    pub(crate) fn stop_executing_run_for_test(
        &self,
        instance_id: InstanceId,
        pause: bool,
    ) -> RuntimeHostResult<bool> {
        self.shared_ref(HostLocation::ReadActiveContainedRun)?
            .stop_executing_run_for_test(instance_id, pause)
    }

    /// RUN-SCOPE fix round 1 (U1), tests only: from now on each host package run (a startup
    /// package's, a ladder rung's, a rest's) issues two identifiers for the test, one as it begins
    /// and one just before it executes, and keeps them
    /// ([`Self::held_package_identifier_windows_for_test`]); every identifier the run issued in
    /// between lies between the two.
    #[cfg(test)]
    pub(crate) fn watch_held_package_identifiers_for_test(&self) -> RuntimeHostResult<()> {
        *lock(
            &self
                .shared_ref(crate::codes::test_spellings::TestLocation::InjectTestRunBreach)?
                .held_package_windows_for_test,
            crate::codes::test_spellings::TestLocation::InjectTestRunBreach,
        )? = Some(Vec::new());
        Ok(())
    }

    /// RUN-SCOPE fix round 1 (U1), tests only: the two identifiers of each host package run since
    /// [`Self::watch_held_package_identifiers_for_test`], in the order the runs began.
    #[cfg(test)]
    pub(crate) fn held_package_identifier_windows_for_test(
        &self,
    ) -> RuntimeHostResult<Vec<(ActionId, ActionId)>> {
        Ok(lock(
            &self
                .shared_ref(crate::codes::test_spellings::TestLocation::InjectTestRunBreach)?
                .held_package_windows_for_test,
            crate::codes::test_spellings::TestLocation::InjectTestRunBreach,
        )?
        .clone()
        .unwrap_or_default())
    }

    /// #411 A36c: runs `action` once, after the next PP-OCR diagnostic stream has written its
    /// report and before its seal reads the staged bytes back. Nothing else runs between the two,
    /// so only this hook reaches that point.
    #[cfg(test)]
    pub(crate) fn before_next_ppocr_seal_for_test<F>(&self, action: F) -> RuntimeHostResult<()>
    where
        F: FnOnce() + Send + 'static,
    {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::InstallPpocrSealTestHook)?;
        *lock(
            &shared.ppocr_seal_hook_for_test,
            crate::codes::test_spellings::TestLocation::InstallPpocrSealTestHook,
        )? = Some(Box::new(action));
        Ok(())
    }

    /// Workflow #429 R-0b: every activity `instance_alias` has registered now, in the order they
    /// began, each with whether it took the instance's key itself; the status shows one of them.
    #[cfg(test)]
    pub(crate) fn instance_activities_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Vec<(actingcommand_contract::InstanceActivityKind, bool)>> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::InstanceActivitiesForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.instance_activities.registered_for_test(instance_id)
    }

    /// Workflow #369: the instance's holder kind and its waiting claims' kinds, in grant order.
    /// Read under the instance's queue-order lock, as `holds_key` reads a key: a lease
    /// transition changes the scheduler before its outcome record is durable (a release's
    /// `lease.released` is appended after the scheduler let the lease go) and holds that lock
    /// until the record is written, so a reader outside it can see a holder-less instance whose
    /// release is not in the ledger yet.
    #[cfg(test)]
    pub(crate) fn instance_claims_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<(Option<ClaimKind>, Vec<ClaimKind>)> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::InstanceClaimsForTest)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let order_lock = shared
            .queue_order_lock(instance_id)
            .map_err(|failure| *failure.error)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let scheduler = lock(
            &shared.scheduler,
            crate::codes::test_spellings::TestLocation::ReadInstanceClaimsForTest,
        )?;
        let queued = scheduler
            .queued_on(instance_id)
            .map_err(|error| {
                RuntimeHostError::scheduler(
                    crate::codes::test_spellings::TestLocation::ReadInstanceClaimsForTest,
                    &error,
                )
            })?
            .iter()
            .map(QueuedLease::kind)
            .collect();
        Ok((
            scheduler
                .active_lease(instance_id)
                .map(|lease| lease.kind()),
            queued,
        ))
    }

    /// LADDER-RENEW, test builds: when the lease the instance `instance_alias` names is held under
    /// ends, on the Runtime's monotonic clock; `None` for a free instance.
    #[cfg(test)]
    pub(crate) fn active_lease_end_for_test(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        let shared = self.shared_ref(HostLocation::ReadHostKey)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        Ok(lock(&shared.scheduler, HostLocation::ReadHostKey)?
            .active_lease(instance_id)
            .map(|lease| lease.token().expires_at_monotonic_ms()))
    }

    /// Workflow #369 S1: a renewal of a Runtime-held lease (Q-5).
    #[cfg(test)]
    pub(crate) fn renew_host_claim_for_test(
        &self,
        claim: &HostClaimForTest,
        token: &LeaseToken,
        lease_ttl_ms: u64,
    ) -> RuntimeHostResult<LeaseToken> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::RenewHostClaimForTest)?;
        let validated = claim
            .request
            .validate()
            .map_err(|_| runtime_identifier_error())?;
        shared
            .renew_held_lease(&validated, token, claim.connection_id, lease_ttl_ms)
            .map_err(|failure| *failure.error)
    }

    /// Workflow #369 S1: the end of a held claim with no transfer reason.
    #[cfg(test)]
    pub(crate) fn release_host_claim_for_test(
        &self,
        claim: &HostClaimForTest,
        token: &LeaseToken,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::ReleaseHostClaimForTest)?
            .cleanup_token(
                token,
                claim.connection_id,
                LeaseReleaseReason::ConnectionPrepared,
            )
    }

    /// Workflow #369 S1: a scheduled run's failure cleanup with run links on the claim's lease
    /// (C2); returns the run's task and run ids.
    #[cfg(test)]
    pub(crate) fn fail_scheduled_host_claim_for_test(
        &self,
        claim: &HostClaimForTest,
        token: &LeaseToken,
    ) -> RuntimeHostResult<(
        actingcommand_contract::TaskId,
        actingcommand_contract::RunId,
    )> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::FailScheduledHostClaimForTest,
        )?;
        let validated = claim
            .request
            .validate()
            .map_err(|_| runtime_identifier_error())?;
        let task_id = shared
            .events
            .issuer()
            .mint_task_id()
            .map_err(|_| runtime_identifier_error())?;
        let run_id = shared
            .events
            .issuer()
            .mint_run_id()
            .map_err(|_| runtime_identifier_error())?;
        let ids = (*task_id.transport(), *run_id.transport());
        shared.cleanup_scheduled_failure_with_run_links(
            &validated,
            token,
            claim.connection_id,
            RuntimeRunLinks::new(task_id, run_id),
            None,
        )?;
        Ok(ids)
    }

    #[cfg(test)]
    pub(crate) fn expire_lease_once_for_test(
        &self,
        token: &LeaseToken,
    ) -> RuntimeHostResult<TerminalEvent> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest)?;
        let _scan = lock(
            &shared.lease_expiry_scan_test_gate,
            crate::codes::test_spellings::TestLocation::SerializeTestLeaseExpiryScan,
        )?;
        if let Some(terminal) = shared.replay_lease_expiry_checkpoint_for_test(token)? {
            return Ok(terminal);
        }
        if shared
            .durable_lease_expiry_terminal_for_test(token)?
            .is_some()
        {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::TestLeaseExpiryCheckpointMissing,
                crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }

        let now = shared.monotonic_ms()?;
        let connection_id = {
            let scheduler = lock(
                &shared.scheduler,
                crate::codes::test_spellings::TestLocation::ScanTestLeaseExpiry,
            )?;
            let mut candidates = scheduler
                .active_tokens()
                .into_iter()
                .filter(|active| lease_token_identity_match_count(active, token) >= 4);
            let active = candidates.next().ok_or_else(|| {
                RuntimeHostError::fatal(
                    crate::codes::test_spellings::TestCode::TestLeaseExpiryTokenMissing,
                    crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
            if candidates.next().is_some() {
                return Err(RuntimeHostError::fatal(
                    crate::codes::test_spellings::TestCode::TestLeaseExpiryTokenCandidateNotUnique,
                    crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
            if active != *token {
                return Err(RuntimeHostError::fatal(
                    crate::codes::test_spellings::TestCode::TestLeaseExpiryTokenIdentityMismatch,
                    crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
            if !scheduler
                .due_tokens(now)
                .into_iter()
                .any(|due| due == *token)
            {
                return Err(RuntimeHostError::fatal(
                    crate::codes::test_spellings::TestCode::TestLeaseExpiryTokenNotDue,
                    crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
            scheduler.connection_for_token(token).map_err(|error| {
                RuntimeHostError::scheduler(
                    crate::codes::test_spellings::TestLocation::ReadTestLeaseExpiryConnection,
                    &error,
                )
            })?
        };

        // This existing owner returns only after token cleanup, any queued transfer, persisted
        // scheduler state, and the durable lease terminal have all completed.
        shared.cleanup_token(token, connection_id, LeaseReleaseReason::Expired)?;
        shared.record_completed_lease_expiry_for_test(token)
    }

    #[cfg(test)]
    pub(crate) fn performance_context_for_test(
        &self,
        instance_id: &str,
        observed_at_unix_ms: u64,
    ) -> RuntimeHostResult<PerformanceContext> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::ReadTestPerformanceContext)?
            .performance_context(instance_id, observed_at_unix_ms)
    }

    #[cfg(test)]
    pub(crate) fn replace_capacity_sampler_for_test(
        &self,
        sampler: Box<dyn actingcommand_host_metrics::HostSampler>,
    ) -> RuntimeHostResult<()> {
        let shared = self
            .shared_ref(crate::codes::test_spellings::TestLocation::ReplaceTestCapacitySampler)?;
        let mut performance = lock(
            &shared.performance,
            crate::codes::test_spellings::TestLocation::ReplaceTestCapacitySampler,
        )?;
        performance.replace_capacity_sampler_for_test(sampler);
        performance.sample_and_record_capacity(&shared.ledger, &shared.events)
    }

    #[cfg(test)]
    pub(crate) fn capacity_sampler_for_test(
        &self,
    ) -> RuntimeHostResult<Box<dyn Fn() -> RuntimeHostResult<()> + Send>> {
        let owner = Arc::downgrade(self.shared.as_ref().ok_or_else(|| {
            RuntimeHostError::fatal(
                crate::codes::HostCode::RuntimeHostClosed,
                crate::codes::test_spellings::TestLocation::SampleTestCapacity,
                RuntimeErrorCode::RuntimeUnavailable,
            )
        })?);
        Ok(Box::new(move || {
            let shared = owner.upgrade().ok_or_else(|| {
                RuntimeHostError::fatal(
                    crate::codes::HostCode::RuntimeHostClosed,
                    crate::codes::test_spellings::TestLocation::SampleTestCapacity,
                    RuntimeErrorCode::RuntimeUnavailable,
                )
            })?;
            lock(
                &shared.performance,
                crate::codes::test_spellings::TestLocation::SampleTestCapacity,
            )?
            .sample_and_record_capacity(&shared.ledger, &shared.events)
        }))
    }

    #[cfg(test)]
    pub(crate) fn observe_performance_control_for_test(
        &self,
        observation: crate::PerformanceControlObservation,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::ObserveTestPerformanceControl)?
            .reconcile_performance_control(observation)
    }

    /// #503 PERF-GATE, test only: the controller's step of one performance tick at
    /// `observed_at_unix_ms`, as the monitor's tick takes it from what the monitor read there:
    /// `observation` (a fresh system sample or a fresh score), else `pipeline`.
    #[cfg(test)]
    pub(crate) fn performance_tick_for_test(
        &self,
        observed_at_unix_ms: u64,
        observation: Option<crate::PerformanceControlObservation>,
        pipeline: crate::performance::PipelineActivity,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::PerformanceTickForTest)?
            .reconcile_tick_control(observed_at_unix_ms, observation, Some(pipeline))
    }

    /// Workflow #386 SR-2a, test only: the next live policy settlement records `condition`, as
    /// SR-2b's writer will.
    #[cfg(test)]
    pub(crate) fn settle_next_policy_run_by_condition_for_test(
        &self,
        condition: actingcommand_contract::PolicyConditionSettlement,
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::SetPolicyConditionForTest)?;
        *lock(
            &shared.policy_condition_for_test,
            crate::codes::test_spellings::TestLocation::SetPolicyConditionForTest,
        )? = Some(condition);
        Ok(())
    }

    /// Workflow #386 SR-2b-1, test only: the next live policy settlement of this host fails at
    /// its execution append with `ledger_failure` (fatal), after the run's terminal and lease
    /// release: the run is left for the next start's reconciliation, as a daemon that died there
    /// leaves it.
    #[cfg(test)]
    pub(crate) fn fail_next_policy_execution_append_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::AppendPolicyExecution)?
            .fail_policy_execution_append_once_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Workflow #463 U1, fix round 3 (item 4), test only: the next scheduled run of this host
    /// cannot read where its admitted runtime budget ends (the read fails as a dispatch without a
    /// clock fails it), taken once.
    #[cfg(test)]
    pub(crate) fn fail_next_policy_run_budget_end_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::FailPolicyRunBudgetEndForTest)?
            .fail_policy_run_budget_end_once_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Workflow #463 U1b fix round 3, test only: the next scheduled run of this host cannot
    /// establish its break-in, taken once: `ContentUnmeasured`, its preparation's measurement of
    /// the package's content fails as the containment's refusal without a code does;
    /// `RecordUnread`, its read of the pair's break-in fails as a dispatch the decision memory
    /// does not hold fails it.
    #[cfg(test)]
    pub(crate) fn fail_next_break_in_read_for_test(
        &self,
        problem: crate::codes::BreakInProblem,
    ) -> RuntimeHostResult<()> {
        *self
            .shared_ref(crate::codes::test_spellings::TestLocation::FailBreakInReadForTest)?
            .break_in_failure_for_test
            .lock()
            .expect("the break-in failure of the gate tests") = Some(problem);
        Ok(())
    }

    /// Workflow #429 R-2, test only: what the shadow measurement's next evaluation reads from the
    /// `performance` section in effect, an instruction value included (the read of every
    /// performance tick).
    #[cfg(test)]
    pub(crate) fn performance_measurement_for_test(
        &self,
    ) -> RuntimeHostResult<actingcommand_runtime_config::performance::PerformanceMeasurement> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::ReadTestPerformanceContext)?
            .performance_measurement()
    }

    /// #385 P-k, test only: every step of `instance_alias`'s contained runs is handed
    /// `factor_milli` (and no extra round) from now on; only the step's read of the pacing in
    /// effect (`effective_pacing`) answers it.
    #[cfg(test)]
    pub(crate) fn pin_pacing_factor_for_test(
        &self,
        instance_alias: &str,
        factor_milli: u32,
    ) -> RuntimeHostResult<()> {
        self.pin_step_pacing_for_test(instance_alias, factor_milli, 0)
    }

    /// #385 P-k2, test only: every step of `instance_alias`'s contained runs is handed
    /// `factor_milli` and `extra_wait_rounds` from now on, as [`Self::pin_pacing_factor_for_test`]
    /// hands a factor.
    #[cfg(test)]
    pub(crate) fn pin_step_pacing_for_test(
        &self,
        instance_alias: &str,
        factor_milli: u32,
        extra_wait_rounds: u32,
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::PinPacingFactorForTest)?;
        lock(
            &shared.pacing_factor_pins_for_test,
            crate::codes::test_spellings::TestLocation::PinPacingFactorForTest,
        )?
        .insert(
            instance_alias.to_owned(),
            crate::performance::EffectivePacing {
                factor_milli,
                extra_wait_rounds,
            },
        );
        Ok(())
    }

    /// Workflow #386 SR-2b-2, test only: the policy evaluation reads `stage` as the pacing stage
    /// in effect for `instance_alias` from now on; only that read (`effective_pacing_stage`)
    /// answers it.
    #[cfg(test)]
    pub(crate) fn pin_pacing_stage_for_test(
        &self,
        instance_alias: &str,
        stage: actingcommand_contract::PerformancePacingStage,
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::PinPacingFactorForTest)?;
        lock(
            &shared.pacing_stage_pins_for_test,
            crate::codes::test_spellings::TestLocation::PinPacingFactorForTest,
        )?
        .insert(instance_alias.to_owned(), stage);
        Ok(())
    }

    /// Workflow #386 SR-2a, test only: records a `runtime.lifecycle_observed` phase, as a later
    /// writer (SR-4a's ladder suppression) will.
    #[cfg(test)]
    pub(crate) fn append_lifecycle_observed_for_test(
        &self,
        phase: RuntimeLifecyclePhase,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::AppendTestLifecycleObserved)?
            .append_lifecycle_observed(phase, EventLinksDraft::default())
            .map(|_| ())
    }

    #[cfg(test)]
    pub(crate) fn append_approval_event_for_test(
        &self,
        source: EventSource,
        actor: EventActor,
        decision: ApprovalDecisionRecord,
    ) -> RuntimeHostResult<()> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::AppendTestApprovalEvent)?;
        shared.append_event_raw(
            EventSeverity::Info,
            source,
            OriginModule::Governance,
            actor,
            shared.events.system_links()?,
            ApprovalPayloadDraft::decision(decision, AuditInput::new()),
        )?;
        Ok(())
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn append_contained_task_terminal_for_test(
        &self,
        request: &RuntimeRequest,
        token: &LeaseToken,
        task_id: IssuedTaskId,
        run_id: IssuedRunId,
        outcome: TaskOutcome,
        intent_already_recorded: bool,
        final_page: Option<String>,
        executed_steps: u32,
        failure_code: Option<&'static str>,
    ) -> Result<TerminalEvent, (RuntimeReceiptState, RuntimeErrorCode, Option<TerminalEvent>)> {
        let shared = self.shared.as_ref().expect("test Runtime host is open");
        let validated = request.validate().expect("test Runtime request is valid");
        shared
            .append_contained_task_terminal(
                &validated,
                token,
                ContainedTaskTerminalDraft {
                    task_id,
                    run_id,
                    outcome,
                    intent_already_recorded,
                    final_page,
                    executed_steps: Some(executed_steps),
                    own_executed_steps: None,
                    failure: failure_code.map(actingcommand_contract::outcome::Outcome::relayed),
                    failure_severe: false,
                    scheduling_outcome: None,
                    selected_scheduling_outcome: None,
                    designated_effect_caps: Vec::new(),
                    capture_summary: None,
                    task_timing: None,
                    resource_readings: None,
                    update_clear_alias: None,
                    external_result: None,
                },
            )
            .map(|event| terminal(&event))
            .map_err(|failure| {
                (
                    failure.state,
                    failure.error.projection().code,
                    failure.terminal,
                )
            })
    }

    #[cfg(test)]
    pub(crate) fn append_contained_task_semantic_for_test(
        &self,
        request: &RuntimeRequest,
        token: &LeaseToken,
        task_id: IssuedTaskId,
        run_id: IssuedRunId,
        fact: TaskSemanticFact,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(
            crate::codes::test_spellings::TestLocation::AppendTestContainedTaskSemantic,
        )?;
        let validated = request.validate().expect("test Runtime request is valid");
        let links = shared
            .events
            .request_links(
                &validated,
                Some(token.instance_id()),
                Some(token.lease_id()),
                None,
            )
            .with_task_id(task_id)
            .with_run_id(run_id);
        shared.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            TaskPayloadDraft::semantic(fact, AuditInput::new()),
        )?;
        Ok(())
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn append_mapped_contained_task_terminal_for_test(
        &self,
        request: &RuntimeRequest,
        token: &LeaseToken,
        task_id: IssuedTaskId,
        run_id: IssuedRunId,
        final_page: Option<String>,
        game: String,
        declaration: SchedulingOutcomeDeclaration,
        selected_scheduling_outcome: Option<String>,
    ) -> Result<
        TerminalEvent,
        (
            String,
            RuntimeReceiptState,
            RuntimeErrorCode,
            Option<TerminalEvent>,
        ),
    > {
        let shared = self.shared.as_ref().expect("test Runtime host is open");
        let validated = request.validate().expect("test Runtime request is valid");
        shared
            .append_contained_task_terminal(
                &validated,
                token,
                ContainedTaskTerminalDraft {
                    task_id,
                    run_id,
                    outcome: TaskOutcome::Success,
                    intent_already_recorded: false,
                    final_page,
                    executed_steps: Some(0),
                    own_executed_steps: None,
                    failure: None,
                    failure_severe: false,
                    scheduling_outcome: Some((game, declaration)),
                    selected_scheduling_outcome,
                    designated_effect_caps: Vec::new(),
                    capture_summary: None,
                    task_timing: None,
                    resource_readings: None,
                    update_clear_alias: None,
                    external_result: None,
                },
            )
            .map(|event| terminal(&event))
            .map_err(|failure| {
                (
                    failure.error.code().to_owned(),
                    failure.state,
                    failure.error.projection().code,
                    failure.terminal,
                )
            })
    }

    #[cfg(test)]
    pub(crate) fn fail_next_scheduling_terminal_append_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(
            crate::codes::test_spellings::TestLocation::InjectTestSchedulingTerminalAppendFailure,
        )?
        .scheduling_terminal_append_failures
        .store(1, Ordering::Release);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn fail_next_contained_task_stability_persistence_for_test(
        &self,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InjectTestContainedTaskStabilityPersistenceFailure)?
            .contained_task_stability_persistence_failures
            .store(1, Ordering::Release);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn fail_next_contained_task_stability_event_append_for_test(
        &self,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InjectTestContainedTaskStabilityEventAppendFailure)?
            .contained_task_stability_persistence_failures
            .store(2, Ordering::Release);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn fail_next_contained_task_ocr_failure_persistence_for_test(
        &self,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::InjectTestContainedTaskOcrFailurePersistence)?
            .contained_task_ocr_failure_persistence_failures
            .store(1, Ordering::Release);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn fail_next_policy_outcome_projection_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(
            crate::codes::test_spellings::TestLocation::InjectTestPolicyOutcomeProjectionFailure,
        )?
        .policy_outcome_projection_failures
        .store(1, Ordering::Release);
        Ok(())
    }

    /// LAT-A, test only: how many completed runs this host's projections read from the ledger to
    /// confirm them since it opened, by the host's own count (`projection_outcome_reads` of a
    /// cycle's measurement is what it grew by in the cycle's projection).
    #[cfg(test)]
    pub(crate) fn completed_run_reads_for_test(&self) -> RuntimeHostResult<u64> {
        let shared = self.shared_ref(HostLocation::ProjectPolicySchedulingOutcomes)?;
        Ok(lock(
            shared.policy()?,
            HostLocation::ProjectPolicySchedulingOutcomes,
        )?
        .confirmed_run_reads()
        .runs)
    }

    /// LAT-A, test only: puts `outcome` in memory as the outcome of its own (task, instance)
    /// pair, whatever the ledger holds, and gives the one it replaces.
    #[cfg(test)]
    pub(crate) fn replace_policy_outcome_in_memory_for_test(
        &self,
        outcome: AuthoritativeSchedulingOutcome,
    ) -> RuntimeHostResult<Option<AuthoritativeSchedulingOutcome>> {
        let shared = self.shared_ref(HostLocation::UpdatePolicySchedulingOutcome)?;
        let pair = (
            outcome.identity().catalog_task_id().to_owned(),
            outcome.identity().instance_alias().to_owned(),
        );
        Ok(lock(
            &shared.authoritative_policy_outcomes,
            HostLocation::UpdatePolicySchedulingOutcome,
        )?
        .insert(pair, outcome))
    }

    /// LAT-A, test only: holds the completed run of the dispatch `decision_id` in memory as
    /// admitted for `request_id`, whatever its admission record names, and gives the request it
    /// was held with; `None` without that run.
    #[cfg(test)]
    pub(crate) fn replace_completed_run_request_in_memory_for_test(
        &self,
        decision_id: &str,
        request_id: RequestId,
    ) -> RuntimeHostResult<Option<RequestId>> {
        let shared = self.shared_ref(HostLocation::ReadPolicyOutcomeKeys)?;
        Ok(lock(shared.policy()?, HostLocation::ReadPolicyOutcomeKeys)?
            .replace_completed_run_request_for_test(decision_id, request_id))
    }

    #[cfg(test)]
    pub(crate) fn query_persisted_events_for_test(
        &self,
        query: EventQuery,
    ) -> RuntimeHostResult<Vec<PersistedEvent>> {
        // LN-5 (#422, LEAN-L §3.3): the selection is read from the store page by page at the
        // head, as every other whole-history read of the host; one command per page.
        crate::recovery_read::read_through_head(
            &self
                .shared_ref(crate::codes::test_spellings::TestLocation::QueryTestPersistedEvents)?
                .ledger,
            &query,
        )
        .map_err(|_| {
            ledger_error(crate::codes::test_spellings::TestLocation::QueryTestPersistedEvents)
        })
    }

    /// Incident 12-27, test only: whether the ledger writer's thread has ended, so that every
    /// command sent to it from now on is refused at once.
    #[cfg(test)]
    pub(crate) fn ledger_writer_ended_for_test(&self) -> RuntimeHostResult<bool> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::QueryTestPersistedEvents)?;
        Ok(shared.ledger.check_writer_health().is_err())
    }

    /// Workflow #411 B15 R4, test only: the remedy table in effect.
    #[cfg(test)]
    pub(crate) fn remedy_table_for_test(
        &self,
    ) -> RuntimeHostResult<Option<crate::remedy::BuiltTable>> {
        let shared = self.shared_ref(HostLocation::EvaluatePolicyCycle)?;
        Ok(lock(shared.policy()?, HostLocation::EvaluatePolicyCycle)?.remedy_table_for_test())
    }

    /// REMEDY-FILES, test only: how many remedy tables were built and how many times the interval
    /// had their packages' files compared.
    #[cfg(test)]
    pub(crate) fn remedy_table_counts_for_test(
        &self,
    ) -> RuntimeHostResult<crate::remedy::TableCounts> {
        let shared = self.shared_ref(HostLocation::EvaluatePolicyCycle)?;
        Ok(lock(shared.policy()?, HostLocation::EvaluatePolicyCycle)?
            .remedy_table_counts_for_test())
    }

    /// REMEDY-FILES, test only: how long each later comparison of the remedy table's packages'
    /// files may take; `None`: what it may in the product.
    #[cfg(test)]
    pub(crate) fn set_remedy_comparison_budget_for_test(
        &self,
        budget: Option<Duration>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::EvaluatePolicyCycle)?;
        lock(shared.policy()?, HostLocation::EvaluatePolicyCycle)?
            .set_remedy_comparison_budget_for_test(budget);
        Ok(())
    }

    /// Workflow #422 LN-4, test only: the decision memory the policy host holds, as value
    /// records; the same rebuilt by today's replay of every dispatch event; and the size of the
    /// dispatch journal.
    #[cfg(test)]
    pub(crate) fn decision_memory_for_test(
        &self,
    ) -> RuntimeHostResult<(ValueRecordsForTest, ValueRecordsForTest, usize)> {
        let shared = self.shared_ref(HostLocation::RecoverPolicyControl)?;
        let policy = lock(shared.policy()?, HostLocation::RecoverPolicyControl)?;
        let (held, journal) = policy.decision_memory_for_test()?;
        let replayed = policy.replayed_decision_memory_for_test(&shared.ledger)?;
        Ok((held, replayed, journal))
    }

    /// Workflow #386 SR-2b-2, test only: the task runtime snapshots the policy evaluation at
    /// `as_of_unix_ms` projects from the dispatch journal at the ledger's head.
    #[cfg(test)]
    pub(crate) fn policy_task_snapshots_for_test(
        &self,
        as_of_unix_ms: u64,
    ) -> RuntimeHostResult<Vec<actingcommand_policy::TaskRuntimeSnapshot>> {
        let shared = self.shared_ref(HostLocation::ProjectPolicyTaskState)?;
        let position = shared.ledger.latest_sequence().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::PolicyExecutionOutcomeMissing,
                HostLocation::ProjectPolicyTaskState,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let policy = lock(shared.policy()?, HostLocation::ProjectPolicyTaskState)?;
        policy.task_runtime_snapshots(&shared.ledger, position, Some(as_of_unix_ms))
    }

    /// Workflow #422 LN-4, test only: the policy host's dispatch journal, and today's
    /// whole-history journal kept by the journal's rule.
    #[cfg(test)]
    pub(crate) fn dispatch_journal_for_test(
        &self,
    ) -> RuntimeHostResult<(
        crate::policy_host::DispatchJournalForTest,
        crate::policy_host::DispatchJournalForTest,
    )> {
        let shared = self.shared_ref(HostLocation::RecoverPolicyDispatches)?;
        let policy = lock(shared.policy()?, HostLocation::RecoverPolicyDispatches)?;
        let replayed = policy.replayed_dispatch_journal_for_test(&shared.ledger)?;
        Ok((policy.dispatch_journal_for_test(), replayed))
    }

    /// SCH-M ED-2, test only: one run-duration sample of `package_id` on the instance `alias`,
    /// written as a settlement writes it, the run's terminal at `terminal_unix_ms`.
    #[cfg(test)]
    pub(crate) fn add_run_duration_sample_for_test(
        &self,
        alias: &str,
        package_id: &str,
        duration_ms: u64,
        terminal_unix_ms: u64,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::RunDurationLocation::RecordSample)?
            .add_run_duration_sample_for_test(alias, package_id, duration_ms, terminal_unix_ms)
    }

    /// SCH-M ED-2, test only: the rows of the instance `alias`'s `health.run_duration` record as
    /// the store holds it now.
    #[cfg(test)]
    pub(crate) fn run_durations_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<crate::run_duration::RunDurations> {
        self.shared_ref(crate::codes::RunDurationLocation::RecordSample)?
            .run_durations_for_test(alias)
    }

    /// UPD-1, test only: records `required` as the instance `alias`'s
    /// `health.application.update_required`, as the end of a run that met the update dialog
    /// (true) or a store update package's success (false) writes it. UPD-1 fix round 2: a true
    /// and a false each come from a source of their own (`application_update:test`,
    /// `application_update:test:cleared`), as two runs' writes do: the store refuses one source
    /// that names two values (`fact_source_snapshot_identity_conflict`, fatal), so a test that
    /// sets the fact true, false and true again records three ordinary replacements.
    #[cfg(test)]
    pub(crate) fn record_application_update_for_test(
        &self,
        alias: &str,
        required: bool,
    ) -> RuntimeHostResult<()> {
        let source = if required {
            "application_update:test"
        } else {
            "application_update:test:cleared"
        };
        self.shared_ref(HostLocation::SeedPolicyInstanceFacts)?
            .record_application_update(alias, required, source.to_owned())
    }

    /// UPD-1, test only: the instance `alias`'s `health.application.update_required` as the
    /// store holds it now (`None` without a record) and its `source_snapshot_id`.
    #[cfg(test)]
    pub(crate) fn application_update_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<(bool, String)>> {
        let active = self
            .shared_ref(HostLocation::SeedPolicyInstanceFacts)?
            .active_fact_revision(
                &FactScope::Instance {
                    instance_id: alias.to_owned(),
                },
                crate::application_update::APPLICATION_UPDATE_FACT_KEY,
            )?;
        Ok(active.and_then(|(record, _, _)| match record.content {
            FactContent::Inline {
                value: ContractFactValue::Boolean(value),
            } => Some((value, record.source_snapshot_id)),
            _ => None,
        }))
    }

    /// #479 PERSON, test only: records `page_id` as the instance `alias`'s
    /// `health.application.person_required` (the empty text: no wait) from `source`, as the end of
    /// a run that met such a page writes it. Each value is to come from a source of its own, as two
    /// runs' writes do (the store refuses one source that names two values).
    #[cfg(test)]
    pub(crate) fn record_person_required_for_test(
        &self,
        alias: &str,
        page_id: &str,
        source: &str,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::SeedPolicyInstanceFacts)?
            .record_person_required(alias, page_id, source.to_owned())
    }

    /// #479 PERSON, test only: the instance `alias`'s wait for a person as the store holds it now
    /// (`None` when its fact names no page), and the `source_snapshot_id` of its active record
    /// (`None` without one).
    #[cfg(test)]
    pub(crate) fn person_required_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<(Option<crate::person_required::PersonWait>, Option<String>)> {
        let shared = self.shared_ref(HostLocation::SeedPolicyInstanceFacts)?;
        let wait = shared.person_required_wait(alias)?;
        let source = shared
            .active_fact_revision(
                &FactScope::Instance {
                    instance_id: alias.to_owned(),
                },
                crate::person_required::PERSON_REQUIRED_FACT_KEY,
            )?
            .map(|(record, _, _)| record.source_snapshot_id);
        Ok((wait, source))
    }

    /// MAINT-HOLD, test only: the instance `alias`'s `health.application.maintenance` one higher,
    /// observed now on the Runtime clock, from `source`, as the end of a run that met a
    /// maintenance page writes it. Each write is to come from a source of its own, as two runs'
    /// writes do.
    #[cfg(test)]
    pub(crate) fn record_maintenance_for_test(
        &self,
        alias: &str,
        source: &str,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::SeedPolicyInstanceFacts)?
            .record_maintenance(alias, source.to_owned())
    }

    /// MAINT-HOLD, test only: the count the instance `alias`'s `health.application.maintenance`
    /// holds now (0 without a record), its record's observation and its `source_snapshot_id`
    /// (`None` without one).
    #[cfg(test)]
    pub(crate) fn maintenance_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<(u32, Option<u64>, Option<String>)> {
        let shared = self.shared_ref(HostLocation::SeedPolicyInstanceFacts)?;
        let (count, observed_at_unix_ms) = shared.maintenance_count(alias)?;
        let source = shared
            .active_fact_revision(
                &FactScope::Instance {
                    instance_id: alias.to_owned(),
                },
                crate::maintenance::MAINTENANCE_FACT_KEY,
            )?
            .map(|(record, _, _)| record.source_snapshot_id);
        Ok((count, observed_at_unix_ms, source))
    }

    /// SCH-M ED-2, test only: a scheduled run's preparation admitted `package_id` at `path`, as
    /// the first preparation of a package since the start records it. Workflow #392: with a place
    /// no game names (an empty game), which no `DisplayRuleView` reads.
    #[cfg(test)]
    pub(crate) fn learn_package_for_test(
        &self,
        path: &str,
        package_id: &str,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::RunDurationLocation::Project)?
            .pack_admission
            .learn_prepared(
                path,
                package_id,
                crate::pack_admission::AdmittedPlace {
                    game: String::new(),
                    resolution: (1, 1),
                },
            )
    }

    /// Workflow #422 LN-4, test only: the monitor registry's state, and the same rebuilt by
    /// today's replay of every Runtime record.
    #[cfg(test)]
    pub(crate) fn monitor_state_for_test(
        &self,
    ) -> RuntimeHostResult<(
        crate::monitor::MonitorStateForTest,
        crate::monitor::MonitorStateForTest,
    )> {
        let shared = self.shared_ref(HostLocation::OpenMonitorRegistry)?;
        let registry = lock(
            shared.monitor_registry()?,
            HostLocation::OpenMonitorRegistry,
        )?;
        let replayed = MonitorRegistry::replayed_for_test(
            registry.aliases_for_test(),
            shared.owner_epoch,
            &shared.ledger,
        )?;
        Ok((registry.state_for_test(), replayed.state_for_test()))
    }

    /// Workflow #406 T12, test only: the landing points `instance_alias` keeps for the box
    /// `region`, oldest use first.
    #[cfg(test)]
    pub(crate) fn touch_history_points_for_test(
        &self,
        instance_alias: &str,
        region: &actingcommand_contract::InputSamplingRegion,
    ) -> RuntimeHostResult<Vec<(i32, i32)>> {
        let shared = self.shared_ref(HostLocation::DeriveContainedTaskActionSeed)?;
        Ok(lock(
            &shared.touch_history,
            HostLocation::DeriveContainedTaskActionSeed,
        )?
        .points(instance_alias, region))
    }

    #[cfg(test)]
    pub(crate) fn override_next_policy_outcome_projection_position_for_test(
        &self,
        ledger_position: u64,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(
            crate::codes::test_spellings::TestLocation::InjectTestPolicyOutcomeProjectionPosition,
        )?
        .policy_outcome_projection_position_override
        .store(ledger_position, Ordering::Release);
        Ok(())
    }

    pub fn close(mut self) -> RuntimeHostResult<()> {
        self.shutdown()
    }

    pub fn record_lifecycle_failure(
        &self,
        stage: RuntimeLifecycleFailureStage,
        failure: RuntimeLifecycleFailure<'_>,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::RecordRuntimeLifecycleFailure)?
            .append_lifecycle_failure(stage, failure, EventLinksDraft::default(), None)
    }

    fn shared_ref(&self, operation: impl Into<Location>) -> RuntimeHostResult<&HostShared> {
        let operation: Location = operation.into();
        self.shared.as_deref().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeHostClosed,
                operation,
                RuntimeErrorCode::RuntimeUnavailable,
            )
        })
    }

    fn work_ref(&self, operation: impl Into<Location>) -> RuntimeHostResult<HostWork<'_>> {
        let operation: Location = operation.into();
        let shared = self.shared_ref(operation)?;
        let guard = shared.begin_work()?.ok_or_else(|| {
            RuntimeHostError::request(
                HostCode::RuntimeStopping,
                operation,
                RuntimeErrorCode::RuntimeUnavailable,
            )
        })?;
        Ok(HostWork {
            shared,
            _guard: guard,
        })
    }

    fn shutdown(&mut self) -> RuntimeHostResult<()> {
        let Some(shared) = self.shared.take() else {
            return Ok(());
        };
        shared.fatal.request_shutdown();
        let mut failure = match shared.fatal.current() {
            Ok(failure) => failure,
            Err(error) => Some(error),
        };
        // Workflow #383 AO-1: after a ledger failure the shutdown records nothing more; there is
        // no latch (`contracts/ledger-observer.md` §9.5).
        if !failure
            .as_ref()
            .is_some_and(|error| error.projection().code == RuntimeErrorCode::LedgerFailure)
        {
            record_failure(
                &mut failure,
                shared
                    .append_lifecycle_observed(
                        RuntimeLifecyclePhase::ShutdownRequested,
                        EventLinksDraft::default(),
                    )
                    .map(|_| ())
                    .map_err(|error| {
                        error.with_failure_stage(HostLocation::RuntimeLifecycleShutdownRequested)
                    }),
            );
        }
        // The console's live view, S2: before the connections end, so every open view ends
        // `runtime_stopping` (not `connection_closed`); its writers are joined, and (S6) the
        // streams managed for the views begin to close, beside every end below. Each end is handed
        // to the ledger's queue (S5), which the ledger's close writes out; nothing here waits for
        // the ledger or can fail.
        shared.stop_live_views();
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            join_runtime_thread(self.accept_thread.take(), HostLocation::JoinRuntimeAccept),
        );
        // #480 PG-2c: the threads that carry standing pauses on end with the shutdown request
        // (each keeps its pause), after the connections, which could still start one.
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            shared.join_pause_carry_ons(),
        );
        // The pictures of presses on a window's live video: after the connections, which alone make
        // presses, what waits is stored and the thread joined.
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            shared.stop_press_pictures(),
        );
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            join_runtime_thread(self.sweep_thread.take(), HostLocation::JoinRuntimeSweeper),
        );
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            join_runtime_thread(self.monitor_thread.take(), HostLocation::JoinRuntimeMonitor),
        );
        // Workflow #432 AGT-1b: the worker ends with the shutdown request and is joined: a send
        // under way stops through `SendLimits::stopped` and its deadline.
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            agent_wake::stop(&shared),
        );
        // Workflow #398 RD-2: the device-link watch stops (its process ends) and its reader is
        // joined, after the sweep that restarts it.
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            device_link::stop_watch(&shared),
        );
        // Workflow #398 RD-5b: the device-state sampler ends with the shutdown request and is
        // joined.
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            device_state::stop(&shared),
        );
        // emu-watch: the emulator watch ends with the shutdown request and is joined, before the
        // queues are cancelled, so no restart is requested after them.
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            emulator_watch::stop(&shared),
        );
        // Since 0.12.197: the watch of the adb gate ends with the shutdown request and is joined; a
        // question to a gate that does not answer ends within seconds.
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            adb_gate::stop(&shared),
        );
        // Workflow #369 W-2: pumping stopped with the shutdown request; the queues are
        // cancelled (`lease.queue_disconnected`), then the instance workers are signalled and
        // joined, before the host's own close.
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            shared.cancel_all_queues_for_shutdown(),
        );
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            shared.join_instance_workers(),
        );
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            join_runtime_thread(
                self.performance_thread.take(),
                HostLocation::JoinRuntimePerformance,
            ),
        );
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            join_runtime_thread(
                self.performance_probe_thread.take(),
                HostLocation::JoinRuntimePerformanceProbe,
            ),
        );
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            join_runtime_thread(
                self.pack_admission_thread.take(),
                HostLocation::JoinRuntimePackAdmission,
            ),
        );
        // Workflow #513 B1-1b: the admissions of the games applied instances brought end with
        // the shutdown request and are joined.
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            shared.join_instance_change_admissions(),
        );
        // The console's live view, S6: the streams managed for the views, which began to close
        // above, are closed, and what is left of them is tried a last time. It records nothing and
        // cannot fail.
        shared.finish_display_stop();
        if let Err(error) = fs::remove_file(&self.info_path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            shared.record_lifecycle_result(
                RuntimeLifecycleFailureStage::InfoFileRemoval,
                &mut failure,
                Err(RuntimeHostError::fatal(
                    HostCode::RuntimeInfoRemoveFailed,
                    HostLocation::CloseRuntimeHost,
                    RuntimeErrorCode::RuntimeHalted,
                )
                .with_native_detail(error.to_string())),
            );
        }
        match Arc::try_unwrap(shared) {
            Ok(shared) => device_diagnostic::record_host_close_result(&mut failure, shared.close()),
            Err(shared) => {
                shared.record_lifecycle_result(
                    RuntimeLifecycleFailureStage::RetainedReference,
                    &mut failure,
                    Err(RuntimeHostError::fatal(
                        HostCode::RuntimeReferenceLeaked,
                        HostLocation::CloseRuntimeHost,
                        RuntimeErrorCode::RuntimeHalted,
                    )),
                );
                shared.finish_device_diagnostics(&mut failure);
            }
        }
        // Workflow #285 R4: after the ledger's writer closed, the last that reads.
        if let Some(log) = self.start_read_log.take() {
            record_failure(&mut failure, log.write());
        }
        failure.map_or(Ok(()), Err)
    }
}

impl Drop for RuntimeHost {
    fn drop(&mut self) {
        if self.shared.is_none() || thread::panicking() {
            return;
        }
        if let Err(error) = self.shutdown() {
            panic!("{error}");
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct RegisteredInstance {
    instance_alias: String,
    instance_id: InstanceId,
    /// The registration pin shared by windows and requests. A change that gives the instance
    /// another registration seals the old pin under queue order before publishing the new one
    /// (`HostShared::seal_registrations`).
    window_registration: Arc<OnceLock<()>>,
    audit_endpoint: String,
    provenance: ExecutionBackendProvenance,
    /// Mirrors the registry: emulator control (re)binds a discovery-bound instance and
    /// refreshes this copy together with `audit_endpoint` under the registry lock.
    adb_endpoint: Option<ResolvedInstanceEndpoint>,
    /// Workflow #390 九处-1: the emulator's running state as the Runtime last read it, under the
    /// registry lock: at the start's discovery (a discovery-bound instance only), at each
    /// confirmed start or stop and state read after a failed control, and at each on-demand
    /// discovery; `Unknown` without a reading.
    emulator_state: actingcommand_contract::EmulatorRunningState,
    /// Since 0.12.200 (`emulator_name.rs`): another emulator than the instance's is under its number,
    /// so the instance is held; its endpoint's binding keeps the name its own emulator is to have.
    other_emulator: Option<emulator_name::OtherEmulator>,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QueueOperationTestKind {
    Poll,
    Cancel,
}

#[cfg(test)]
struct QueueOperationTestHook {
    operation: QueueOperationTestKind,
    request_id: RequestId,
    snapshot_reached: Arc<Barrier>,
    resume: Arc<Barrier>,
}

#[cfg(test)]
struct PolicyOutcomeTransitionTestHook {
    completion_committed: Arc<Barrier>,
    resume: Arc<Barrier>,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScheduledPolicyCheckpointIdentity {
    run_id: RunId,
    task_id: TaskId,
    correlation_id: CorrelationId,
    lease_id: LeaseId,
}

#[cfg(test)]
impl ScheduledPolicyCheckpointIdentity {
    pub(crate) fn for_context(context: &PolicyRunContext) -> Self {
        Self {
            run_id: context.run_id(),
            task_id: context.task_id(),
            correlation_id: context.correlation_id(),
            lease_id: context.lease_token().lease_id(),
        }
    }

    pub(crate) fn with_run_id(mut self, run_id: RunId) -> Self {
        self.run_id = run_id;
        self
    }

    pub(crate) fn with_task_id(mut self, task_id: TaskId) -> Self {
        self.task_id = task_id;
        self
    }

    pub(crate) fn with_correlation_id(mut self, correlation_id: CorrelationId) -> Self {
        self.correlation_id = correlation_id;
        self
    }

    pub(crate) fn with_lease_id(mut self, lease_id: LeaseId) -> Self {
        self.lease_id = lease_id;
        self
    }
}

#[cfg(test)]
enum ScheduledPolicyCheckpointTestAction {
    Count(Arc<AtomicU64>),
    Exit { marker: PathBuf },
}

#[cfg(test)]
struct ScheduledPolicyCheckpointTestHook {
    identity: ScheduledPolicyCheckpointIdentity,
    execution_thread: std::thread::ThreadId,
    action: ScheduledPolicyCheckpointTestAction,
}

#[cfg(test)]
pub(crate) struct ScheduledPolicyCheckpointTestControl {
    consumed: Arc<AtomicU64>,
}

#[cfg(test)]
impl ScheduledPolicyCheckpointTestControl {
    pub(crate) fn consumed(&self) -> u64 {
        self.consumed.load(Ordering::Acquire)
    }
}

#[cfg(test)]
pub(crate) struct PolicyOutcomeTransitionTestControl {
    completion_committed: Arc<Barrier>,
    resume: Arc<Barrier>,
}

#[cfg(test)]
impl PolicyOutcomeTransitionTestControl {
    pub(crate) fn wait_until_completion_committed(&self) {
        self.completion_committed.wait();
    }

    pub(crate) fn resume(self) {
        self.resume.wait();
    }
}

#[cfg(test)]
pub(crate) struct QueueOperationTestControl {
    snapshot_reached: Arc<Barrier>,
    resume: Arc<Barrier>,
}

/// Workflow #369 S1: a test's Runtime-internal claim.
#[cfg(test)]
pub(crate) struct HostClaimForTest {
    pub(crate) request: RuntimeRequest,
    pub(crate) connection_id: ConnectionId,
    pub(crate) granted: Option<LeaseToken>,
    pub(crate) queued: Option<QueuedLease>,
    grant: Option<Arc<lease::ClaimGrantSlot>>,
}

#[cfg(test)]
impl std::fmt::Debug for HostClaimForTest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HostClaimForTest")
            .field("granted", &self.granted.is_some())
            .field("queued", &self.queued.is_some())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
impl HostClaimForTest {
    /// The token a queued claim was granted, waiting at most `timeout`.
    pub(crate) fn wait_for_grant(
        &self,
        timeout: Duration,
    ) -> RuntimeHostResult<Option<LeaseToken>> {
        match &self.grant {
            Some(grant) => grant.wait(timeout),
            None => Ok(self.granted.clone()),
        }
    }
}

#[cfg(test)]
impl QueueOperationTestControl {
    pub(crate) fn wait_until_paused(&self) {
        self.snapshot_reached.wait();
    }

    pub(crate) fn resume(self) {
        self.resume.wait();
    }
}

impl RegisteredInstance {
    const fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    fn audit_endpoint(&self) -> &str {
        &self.audit_endpoint
    }

    const fn provenance(&self) -> ExecutionBackendProvenance {
        self.provenance
    }

    /// The bound HOST:PORT target, absent while a discovery binding is pending.
    fn bound_adb_endpoint(&self) -> Option<&ResolvedAdbEndpoint> {
        self.adb_endpoint
            .as_ref()
            .and_then(ResolvedInstanceEndpoint::bound)
    }

    fn endpoint_pending(&self) -> bool {
        self.adb_endpoint
            .as_ref()
            .is_some_and(ResolvedInstanceEndpoint::is_pending)
    }

    /// Since 0.12.200 (`contracts/provider-startup.md`, "An entry the discovery does not
    /// resolve" and "The emulator under a number"): why this instance has no emulator to act on: the
    /// start's discovery resolved none for its entry, or another emulator than its own is under its
    /// number; `None` for every other instance.
    fn unresolved_emulator(&self) -> Option<&Outcome> {
        self.entry_unresolved().or_else(|| {
            self.other_emulator
                .as_ref()
                .map(emulator_name::OtherEmulator::refusal)
        })
    }

    /// Since 0.12.200: why the start's discovery resolved no emulator for this instance's entry, which
    /// leaves no number to read; `None` for every other instance.
    fn entry_unresolved(&self) -> Option<&Outcome> {
        self.adb_endpoint
            .as_ref()
            .and_then(ResolvedInstanceEndpoint::unresolved)
    }

    /// Whether nothing acts on this instance without a person asking: the start does not prepare
    /// it and the idle planner plans nothing for it. A handset of a device system that lacks
    /// something scheduling needs ([`Self::device_system_not_schedulable`]), and (since 0.12.200)
    /// an instance whose emulator the start did not resolve.
    fn inert(&self) -> bool {
        self.device_system_not_schedulable().is_some() || self.unresolved_emulator().is_some()
    }

    /// Workflow #317 sc3: whether the Runtime prepares and self-checks this instance's device
    /// connection and gates its policy availability on that self-check: a physical instance
    /// with a device endpoint (bound or pending), as the device registry assembles every
    /// physical instance. A fixture simulation, and a provider that resolves physical
    /// provenance without any endpoint, have no device connection to check and are exempt.
    fn device_self_checked(&self) -> bool {
        self.provenance == ExecutionBackendProvenance::PhysicalDevice && self.adb_endpoint.is_some()
    }

    /// Workflow #479 F-3a: the device system of this instance when it is a handset, bound or not;
    /// `None` for an emulator and a fixture.
    fn handset_system(&self) -> Option<actingcommand_contract::DeviceSystem> {
        self.bound_adb_endpoint()
            .and_then(ResolvedAdbEndpoint::handset)
            .map(actingcommand_execution_kernel::HandsetEndpoint::system)
    }

    /// Workflow #479 F-2 fix round 1 (`contracts/device-binding.md`, "An iOS handset"): the
    /// device system of this instance when it is a handset of a system this build has no input
    /// backend for (an iOS handset, bound or not); `None` for every other instance. Such an
    /// instance is inert: no party acts on it without a person asking (the start's preparation,
    /// the idle planner), and the host refuses every operation of it a person asks for that has
    /// no backend at the front of its admission (`lease::device_system_refusal`). Workflow #479
    /// F-3a: the predicate is split into the input's (this one) and the capture's
    /// (`lease::DeviceOperation::has_backend_on`): an iOS handset has a read-only capture.
    /// Workflow #479 IOS-RUN (the coordinator's ruling 5): such a handset is inert while its system
    /// lacks any one of the things scheduling needs (`lease::SchedulingNeeds`: an input, a run's
    /// capture and a preparation; until 0.12.196 a foreground gate too); an iOS handset has them all
    /// since IOS-RUN, so it is scheduled like any instance.
    fn device_system_not_schedulable(&self) -> Option<actingcommand_contract::DeviceSystem> {
        self.handset_system()
            .filter(|system| !lease::SchedulingNeeds::of(*system).all_met())
    }

    /// Workflow #429 R-3 (register §1.272): whether an automatic emulator start may start this
    /// instance's emulator once its `start_emulator` is on: a physical instance bound by discovery
    /// (pending or bound), whose emulator the provider starts by its binding key. A fixture, a
    /// handset and an instance bound by its port are not. Since 0.12.200 one whose emulator the
    /// start did not resolve is one too, so its entry's `start_emulator` stays the valid setting it
    /// is; nothing starts its emulator all the same: the daemon start starts pending instances, the
    /// watch reads instances with a discovery binding and the idle planner leaves it out
    /// ([`Self::inert`]).
    fn emulator_start_candidate(&self) -> bool {
        self.provenance == ExecutionBackendProvenance::PhysicalDevice
            && self.adb_endpoint.as_ref().is_some_and(|endpoint| {
                endpoint.discovered_binding().is_some() || endpoint.unresolved().is_some()
            })
    }
}

/// Reads the provider's registered set as it is. Alias validity and uniqueness are the
/// registry's own admission rules (`ExecutionBackendRegistry::from_assembly`); nothing is
/// re-validated here. Workflow #390 九处-1: a discovery-bound instance's emulator is as the
/// start's discovery, which ended at `discovered_at_unix_ms`, read it: `on` when it was bound
/// to the reported port, `off` when it was bound pending (stopped); every other instance has no
/// reading.
fn initial_registered_instances(
    provider: &dyn ExecutionBackendProvider,
    discovered_at_unix_ms: u64,
) -> RuntimeHostResult<BTreeMap<InstanceId, RegisteredInstance>> {
    let mut instances = BTreeMap::new();
    for instance_alias in provider.instance_aliases() {
        let resolved = provider.resolve(&instance_alias).ok_or_else(|| {
            RuntimeHostError::fatal(
                SharedCode::ExecutionBackendRegistryIncomplete,
                HostLocation::InitializeRuntimeInstanceRegistry,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let registration = registered_instance_of(instance_alias, &resolved, discovered_at_unix_ms);
        if instances
            .insert(registration.instance_id, registration)
            .is_some()
        {
            return Err(RuntimeHostError::fatal(
                HostCode::DuplicateRuntimeInstanceId,
                HostLocation::InitializeRuntimeInstanceRegistry,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
    }
    Ok(instances)
}

/// The start's registration of one instance the provider resolves as `resolved` (Workflow #513
/// B1-1b: the start's step for one instance, which an instance added while the Runtime runs takes
/// too). A discovery-bound instance's emulator is as the discovery that ended at
/// `discovered_at_unix_ms` read it; every other instance has no reading.
fn registered_instance_of(
    instance_alias: String,
    resolved: &crate::ResolvedExecutionInstance,
    discovered_at_unix_ms: u64,
) -> RegisteredInstance {
    let emulator_state = match resolved.adb_endpoint() {
        Some(endpoint) if endpoint.discovered_binding().is_some() => {
            actingcommand_contract::EmulatorRunningState::observed(
                !endpoint.is_pending(),
                discovered_at_unix_ms,
            )
        }
        _ => actingcommand_contract::EmulatorRunningState::Unknown,
    };
    RegisteredInstance {
        instance_alias,
        instance_id: resolved.instance_id(),
        window_registration: Arc::default(),
        audit_endpoint: resolved.audit_endpoint().to_string(),
        provenance: resolved.provenance(),
        adb_endpoint: resolved.adb_endpoint().cloned(),
        emulator_state,
        other_emulator: None,
    }
}

/// A scoped Runtime-owned policy admission; dropping it does not stop or close the host.
pub struct RuntimePolicyWork<'a> {
    _guard: installation::LifecycleWork<'a>,
}

struct HostWork<'a> {
    shared: &'a HostShared,
    _guard: installation::LifecycleWork<'a>,
}

impl std::ops::Deref for HostWork<'_> {
    type Target = HostShared;

    fn deref(&self) -> &Self::Target {
        self.shared
    }
}

/// #411 A36c, test only: what runs between a PP-OCR diagnostic stream's writes and its seal.
#[cfg(test)]
type PpocrSealTestHook = Box<dyn FnOnce() + Send>;

/// Workflow #522 C3: give the test clock the run's deadline during a calibration sweep.
#[cfg(test)]
type CalibrationDeadlineHook = Box<dyn FnOnce(u64) + Send>;

struct HostShared {
    owner_epoch: actingcommand_contract::OwnerEpoch,
    /// This start checked and claimed the installation's state root. A fact retained from
    /// a previous installed start is not evidence about a standalone process.
    has_installation_claim: bool,
    shutdown_target: actingcommand_contract::RuntimeShutdownTarget,
    // One owner serializes root admission, drain, held startup and exact-owner shutdown.
    lifecycle_admission: Mutex<installation::LifecycleAdmission>,
    // Paired with `lifecycle_admission`: signalled when the last lifecycle work in flight ends,
    // for a shutdown request that lets it end before it is decided (`settle_for_shutdown`).
    lifecycle_settled: Condvar,
    scheduler: Arc<Mutex<SeedScheduler>>,
    // Lock order (Workflow #191 L1): policy_outcome_gate -> policy -> fact_write_gate -> facts.
    // A policy admission takes `policy` after `policy_outcome_gate` and holds it without a
    // break across the intent append, the lease acquisition and the outcome append, until it
    // has applied both events (Workflow #191 U5-F1).
    policy: OnceLock<Mutex<PolicyHost>>,
    performance: Mutex<PerformanceMonitor>,
    performance_control: Mutex<PerformanceBalanceController>,
    /// The frame cleaner; `None` only in a test that holds it (Workflow #513 A1).
    frame_retention: Mutex<Option<frame_retention::FrameRetention>>,
    /// Workflow #285: the lock the writes of the ledger holds take one after another, before the facts'
    /// own, and how many files the holds keep.
    ledger_holds: ledger_holds::LedgerHoldsAtWork,
    /// #411 A67-R: the floor watch of every capture frame store's budget; the start's
    /// preparation and the sweep record the warnings of the budgets that entered the floor
    /// (`record_frame_store_floor_entries`).
    frame_store_floor: Arc<actingcommand_artifact_store::BudgetFloorWatch>,
    /// #407 PERF-READ: the registry every capture frame store the host opens joins for its life
    /// (`capture_frame_store_config`); the performance status reads its sum.
    frame_store_residency: Arc<actingcommand_artifact_store::FrameStoreResidency>,
    /// #407 PERF-READ: the process's own memory counters, sampled at each performance status
    /// read.
    process_memory: memory_status::ProcessMemorySampler,
    /// #411 A67-R, test only: see [`RuntimeHostConfig::with_capture_memory_sample_for_test`].
    #[cfg(test)]
    capture_memory_sample_for_test: Option<actingcommand_artifact_store::MemorySample>,
    // Client facts and approval authority are projected and appended as one ordered transition.
    governance_write_gate: Mutex<()>,
    // Workflow #389 U-2 (model section 3.2): the channel (and `via`) each open connection bound,
    // in memory only; an entry leaves when its connection closes. It is not part of any status
    // read. The identity card's set above stays until U-6 retires the card.
    connection_channels: Mutex<BTreeMap<ConnectionId, actingcommand_contract::ChannelBinding>>,
    // What the clients' requests took since the last line of their times, by kind (memory only; its
    // lock is a leaf, taken once a request's handling has let go of every other).
    request_timings: request_timing::RequestTimings,
    // Workflow #531: what the captures of no run measured of their own parts since the last
    // summaries of them (memory only; a leaf lock).
    capture_timings: Mutex<capture_timing::CaptureTimingWindow>,
    // Ledger append and fact projection commit are one ordered Runtime-owned transition.
    // Lock order (Workflow #191 L1): policy_outcome_gate -> policy -> fact_write_gate -> facts.
    fact_write_gate: Mutex<()>,
    // A backend self-check write and the policy availability it implies are one ordered step
    // (Workflow #317 sc2); taken before, never inside, `fact_write_gate`.
    backend_selfcheck_availability_gate: Mutex<()>,
    // Serialize explicit catalog transitions; the catalog itself is rebuilt by Ledger.
    signature_write_gate: Mutex<()>,
    device_diagnostics: Mutex<device_diagnostic::DeviceDiagnosticBudget>,
    // Detection quota preview, ledger append, and replay-state commit are one ordered transition.
    detection_write_gate: Mutex<()>,
    // State and release pointer changes are serialized with their ledger facts.
    state_write_gate: Mutex<()>,
    // Proposal recompilation, approval checks, and catalog activation form one ordered gate.
    proposal_write_gate: Mutex<()>,
    // Lock order (Workflow #191 L1): policy_outcome_gate -> policy -> fact_write_gate -> facts.
    facts: Mutex<InstanceFactStore>,
    // The Runtime's own facts: ledger-first, memory-only, sealed periodically while dirty.
    runtime_facts: Mutex<RuntimeFactStore>,
    runtime_facts_dirty: AtomicBool,
    // The IPC frame bound a `RuntimeFactSnapshot` read reply must fit (Workflow #308 5d-1).
    maximum_frame_bytes: usize,
    policy_inputs: Mutex<Option<PolicyInputSnapshot>>,
    // A bounded cache of exact GlobalLedger projections; it never computes or owns outcomes.
    authoritative_policy_outcomes:
        Mutex<BTreeMap<(String, String), AuthoritativeSchedulingOutcome>>,
    procedure_manifest: Mutex<Option<ProcedureManifest>>,
    // Whole verified material objects, so chunked reads verify each object once.
    verified_materials: Mutex<material_read::VerifiedMaterialCache>,
    // Workflow #317 read face: the approval projection last built for a read position (item H).
    approval_records: Mutex<crate::approval::ApprovalRecordsAt>,
    ledger: GlobalLedger,
    artifacts: Arc<ArtifactStore>,
    state: Arc<RuntimeStateStore>,
    owner: Mutex<OwnerGuard>,
    events: RuntimeEvents,
    /// Workflow #383 AO-7: the policy driver's wakes raised at the append points and not yet
    /// taken by the daemon's policy monitor.
    policy_wakes: Arc<PolicyWakeSignal>,
    /// Workflow #383 AO7-c, tests only: the event subscriptions (`SubscribeEvents`) served.
    #[cfg(any(test, feature = "test-hooks"))]
    event_subscriptions_for_test: AtomicU64,
    execution: OnceLock<ExecutionKernel>,
    registered_instances: Mutex<BTreeMap<InstanceId, RegisteredInstance>>,
    monitor_registry: OnceLock<Mutex<MonitorRegistry>>,
    queued_requests: Mutex<BTreeMap<RequestId, QueuedRequestContext>>,
    queue_terminals: Mutex<QueueTerminalStore>,
    #[cfg(test)]
    queue_operation_test_hook: Mutex<Option<QueueOperationTestHook>>,
    #[cfg(test)]
    policy_outcome_transition_test_hook: Mutex<Option<PolicyOutcomeTransitionTestHook>>,
    #[cfg(test)]
    scheduled_policy_checkpoint_test_hook: Mutex<Option<ScheduledPolicyCheckpointTestHook>>,
    #[cfg(test)]
    contained_task_checkpoint_test_hook: Mutex<Option<ContainedTaskCheckpointTestHook>>,
    #[cfg(test)]
    lease_expiry_scan_test_gate: Mutex<()>,
    #[cfg(test)]
    lease_expiry_test_checkpoints: Mutex<Vec<LeaseExpiryTestCheckpoint>>,
    /// Workflow #369 S5: the outcome of each refused request, by request id; its values are the
    /// refusal's facts, which no receipt carries (ledger revision 3).
    #[cfg(test)]
    failure_outcomes_for_test: Mutex<BTreeMap<RequestId, actingcommand_contract::outcome::Outcome>>,
    /// Workflow #428 S168-4: the native detail of each refused request, by request id, which
    /// neither its receipt nor a direct run's records carry (a stage-2 refusal's
    /// `<id>:<fact store code>`).
    #[cfg(test)]
    failure_details_for_test: Mutex<BTreeMap<RequestId, Option<String>>>,
    /// Workflow #463 V2 fix round 1, test only: the parameters each contained run's snapshots are
    /// overlaid with, in the order the runs reached their execution.
    #[cfg(test)]
    run_parameters_for_test: Mutex<Vec<actingcommand_execution_kernel::RunParameters>>,
    trusted_policy_dispatches: Mutex<TrustedPolicyDispatchStore>,
    policy_dispatch_clocks: Mutex<BTreeMap<String, PolicyDispatchClock>>,
    // Outcome preparation and completion form one idempotent Runtime-owned transition.
    // Lock order (Workflow #191 L1): policy_outcome_gate -> policy -> fact_write_gate -> facts.
    policy_outcome_gate: Mutex<()>,
    admission_guards: Mutex<BTreeMap<InstanceId, Arc<Mutex<()>>>>,
    // Workflow #369 Q-6: per instance, the short lock that makes an enqueue (scheduler insert,
    // `lease.requested` + `scheduler.queued`, context registration) and a transfer (prepare and
    // perform) one step each. Lock order: admission guard -> queue order -> scheduler. It is
    // never held across device work.
    queue_order_locks: Mutex<BTreeMap<InstanceId, Arc<Mutex<()>>>>,
    debug_runs: Mutex<BTreeMap<CorrelationId, DebugRunContext>>,
    /// Workflow #375 R5c: the latest observe frame per instance and origin.
    observe_marks: Mutex<observation::ObserveMarks>,
    /// Workflow #406 T12 (plan Q16): per instance and per box, where single-region presses
    /// landed and when (memory only; empty after a restart). A leaf lock: nothing else is taken
    /// while it is held.
    touch_history: Mutex<crate::touch_history::TouchHistory>,
    /// Workflow #392 DA-4b-D (Alice's ruling 69): the declared safe areas as last read from
    /// their directory (memory only). A leaf lock: nothing else is taken while it is held.
    display_safe_area: Mutex<crate::display_safe_area::SafeAreaDeclarations>,
    contained_runs: Mutex<BTreeMap<RequestId, Arc<ContainedRunControl>>>,
    // Workflow #429 R-6 (register §1.302): each instance's latest stopped run (memory only).
    stopped_runs: stop_instance_run::StoppedRuns,
    // Workflow #501 S4: where each external runner's working directory is, and the instances whose
    // device a run lends to an external runner now (memory only; a leaf lock).
    external_steps: external_step::ExternalSteps,
    // Workflow #429 R-0b (register §1.238): what each instance does now, as the status shows it
    // (memory only; never read from the ledger). A leaf lock.
    instance_activities: instance_activity::InstanceActivities,
    // Workflow #429 R-12 (register §1.264): the routine summary's health statistics of this
    // owner epoch (memory only; never read from or written to the ledger). A leaf lock.
    routine_summary: routine_summary::RoutineSummaryShared,
    // Workflow #191 ps1: the operator's scheduling pauses (since Workflow #361 B1 persisted as
    // `host.scheduling_pause`; PAUSE-EXPIRY: only a tool's instance hold given a deadline ends by
    // itself).
    scheduling_pause: Mutex<SchedulingPauseTable>,
    /// Workflow #361 B1: orders each pause, resume and restore with the record of the pauses
    /// it leads to.
    scheduling_pause_persist_gate: Mutex<()>,
    /// PAUSE-EXPIRY (`pause_expiry.rs`): the attempts of the lifts of the instance pauses whose
    /// deadline has come, memory only. A leaf lock.
    pause_expiry_attempts: Mutex<pause_expiry::PauseExpiryAttempts>,
    /// Realtime S3 (`realtime.rs`): the package a realtime declaration of an application judges
    /// by, loaded for the row it was declared under, by alias; a cache in memory only, never state
    /// (dropped with its row, loaded again when wanted). A leaf lock: a request takes its entry out
    /// for its time and puts it back.
    realtime_observers: Mutex<BTreeMap<String, realtime::RealtimeObserver>>,
    /// Since 0.12.196 (`realtime/run_out.rs`): what the Runtime saw and pressed so far of each battle
    /// handed over that runs out, by the alias of its paused application, memory only. A leaf lock.
    realtime_run_outs: Mutex<realtime::RunOutWatches>,
    // Workflow #513 B1-0 (`instance_table.rs`): what the configuration gives each registered
    // instance (slice #316-B3: its startup package; #369 S6c: whether the daemon starts its
    // emulator, in configuration order; #316-B4: its stuck-recovery settings; #324-r1: its
    // resource package; #437 MAPP-1b: its device key and group name; #453 S2: its `start_paused`;
    // and its place in the configuration file), admitted once per instance at the start. A leaf
    // lock: nothing else is taken while it is held, and it is held only to copy out of it.
    instance_table: Mutex<instance_table::InstanceTable>,
    // Workflow #513 B1-1a (`instance_change.rs`): the daemon's reader of its own configuration
    // file, called under no lock of the host's.
    instance_reassembler: Option<Arc<dyn InstanceReassembler>>,
    // Workflow #513 B1-1b (`instance_add.rs`): the backend table's registration of one instance
    // while the Runtime runs, set once at the start when the provider offered one.
    instance_registry: OnceLock<Arc<dyn crate::InstanceRegistry>>,
    // Workflow #513 B1-1b: one `ApplyInstanceChange` at a time, a dry run or an apply; taken
    // before any other lock of the host and held through the whole request.
    instance_change_gate: Mutex<()>,
    // Workflow #513 B1-1b: the background task package admission of each game an
    // applied instance brought, after the scheduler workbench's next check; the shutdown joins
    // them.
    instance_change_admissions: Mutex<Vec<JoinHandle<RuntimeHostResult<()>>>>,
    // Workflow #501 E1 (`runner_change.rs`): orders a run's note of the external runners its package
    // names with a change of them: held by such a change from its look at the runs until the
    // configuration over the file is in effect, and by a run only while it notes them. A run takes
    // it holding no other lock.
    runner_change_gate: Mutex<()>,
    // Workflow #501 E1, test only: the hook the next change of the external runners runs once after
    // its look at the runs, before its first record, holding that gate.
    #[cfg(test)]
    runner_change_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    // Workflow #513 B1-1b, test only: the step after which the next apply stops, as a Runtime
    // that ends there.
    #[cfg(test)]
    instance_change_stop_for_test: Mutex<Option<instance_add::ApplyStep>>,
    // Workflow #513 B1-3a, test only: the hook the next removal runs once right after its door
    // closed, still holding the instance's admission guard and the configuration's gate.
    #[cfg(test)]
    removal_door_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    // Workflow #513 B1-3a fix round 2, test only: the next removal meets a failure naming its
    // instance right after its door (the coordinator's ruling 82); the hook the next keyless
    // observation runs once right before it waits for its instance's admission guard, and the
    // hook the next instance pause runs once right before it waits for the pause persist gate
    // (ruling 86).
    #[cfg(test)]
    removal_instance_fault_for_test: AtomicBool,
    // Workflow #513 B1-3a, test only: while set the queue's grant (`pump`) grants nothing. A test
    // that queues a claim bare (`queue_bare_claim_for_test`: an entry with no context, which no
    // request of the product makes) sets it under the device's queue-order lock with the entry,
    // so that the sweep's pump, which reads the context of the entry it grants, never chooses it.
    #[cfg(test)]
    queue_grant_hold_for_test: AtomicBool,
    #[cfg(test)]
    observation_guard_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(test)]
    pause_persist_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    // Workflow #513, test only: the hook each point a removal meets another thread at runs once.
    #[cfg(test)]
    membership_hooks_for_test: Mutex<device_membership::MembershipHooks>,
    // Workflow #369 S6c: the start turn of the configured emulator starts' claims, and their
    // report lines.
    emulator_autostart_turn: Mutex<emulator_autostart::AutostartTurn>,
    emulator_autostart_reports: EmulatorAutostartReports,
    // Workflow #511 HOSTDESK-3: when the latest placement of the emulator host program was
    // attempted; held through a placement, so placements run one at a time (taken under no other
    // lock but an instance's admission guard, and it takes none but the leaf locks of a record).
    emulator_host_placement: Mutex<emulator_host::PlacementAttempts>,
    // FGBG-1: the latest read of where the emulator host program runs that a poll of the emulator
    // watch or a `Status` answer read for itself made, in memory only (a leaf lock); `None` before
    // the first, and after a read that found no emulator host.
    emulator_host_kept: Mutex<Option<emulator_host_move::KeptHostRead>>,
    // emu-watch: the emulator watch's thread, its restarts in the window and its streaks (a leaf
    // lock), and, test only, the signal of each finished poll.
    emulator_watch: Mutex<emulator_watch::EmulatorWatch>,
    // Since 0.12.197: the adb gate the Runtime keeps, its watch's thread and what that remembers (leaf
    // locks).
    adb_gate: adb_gate::AdbGateWatch,
    #[cfg(test)]
    emulator_watch_polled: Condvar,
    // IDLE-1: every instance's idle state (memory only). Taken by the idle check across its
    // instances, and alone by an action's worker and by the emulator watch.
    idle: Mutex<crate::idle_action::IdlePlanner>,
    // Workflow #432 AGT-1b: the bounded queue, the worker's memory and the forwarder.
    agent_wake: agent_wake::AgentWakeShared,
    // #285 S12: when the storage watch read last and the frame cleaner's last sum (leaf locks); what
    // it keeps is its runtime fact.
    storage_watch: storage_watch::StorageWatch,
    // IDLE-1, test only: notified when an idle action's worker ends.
    #[cfg(test)]
    idle_action_ended: Condvar,
    /// #484 IDLE-W2 fix round 1, test only: the hook an idle action carried out runs once after
    /// the planner learned its end and before its claim releases the key.
    #[cfg(test)]
    idle_action_finished_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Workflow #526 A2, test only: the hook a rest runs once on its key, before it is checked
    /// there again.
    #[cfg(test)]
    idle_rest_on_key_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Workflow #526 standby, tests: the game and the server the policy names, by alias, for a host
    /// started without policy inputs.
    #[cfg(test)]
    standby_identities_for_test: Mutex<BTreeMap<String, (String, String)>>,
    #[cfg(test)]
    network_connectivity_for_test: Option<NetworkConnectivityForTest>,
    /// #503 MEM, test only: see [`RuntimeHostConfig::with_commit_sample_for_test`].
    #[cfg(test)]
    commit_sample_for_test: Option<CommitSampleForTest>,
    /// #503 MEM-5, test only: see [`RuntimeHostConfig::with_physical_memory_for_test`].
    #[cfg(test)]
    physical_memory_for_test: Option<PhysicalMemoryForTest>,
    /// EMU-BIND fix 1 (0.12.28), test only: see
    /// [`RuntimeHostConfig::with_adb_baseline_wait_for_test`].
    #[cfg(test)]
    adb_baseline_wait_for_test: Option<Duration>,
    /// Workflow #468 S4b, test only: see
    /// [`RuntimeHostConfig::with_query_runs_window_rows_for_test`].
    #[cfg(test)]
    query_runs_window_rows_for_test: Option<u64>,
    /// #480 PG-1, test only: see [`RuntimeHostConfig::with_scheduling_pause_deadlines_for_test`].
    #[cfg(test)]
    scheduling_pause_deadlines_for_test: Option<Duration>,
    /// #480 PG-1, test only: the hook a configured emulator start runs once after its Start was
    /// driven and before its claim ends its key.
    #[cfg(test)]
    configured_start_driven_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-1, test only: the hook an instance pause's hand-back runs once when it finds its
    /// instance's key held.
    #[cfg(test)]
    pause_release_lease_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-1 fix round 1, test only: how many checks of instance pauses' hand-backs found
    /// their instance's key held.
    #[cfg(test)]
    pause_release_lease_meetings_for_test: AtomicU64,
    /// #480 PG-2c fix round 1, test only: see
    /// [`RuntimeHostConfig::with_scheduling_pause_retry_for_test`].
    #[cfg(test)]
    scheduling_pause_retry_for_test: Option<Duration>,
    /// #480 PG-2c fix round 1, test only: the hook a standing pause's continuation runs once when
    /// it finds its instance's admission guard taken.
    #[cfg(test)]
    pause_guard_taken_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-2c fix round 1, test only: the hook a standing pause runs once after a check of its
    /// failed and its `check_failed` was noted.
    #[cfg(test)]
    pause_check_failed_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-2c fix round 1, test only: how many of the next checks of pauses' hand-backs fail
    /// as a failure that is not fatal does.
    #[cfg(test)]
    pause_check_failures_for_test: AtomicU64,
    /// PAUSE-EXPIRY, test only: how many of the next lifts of due pauses at the sweep's ticks fail
    /// as a failure that is not fatal does.
    #[cfg(test)]
    pause_expiry_failures_for_test: AtomicU64,
    /// PAUSE-EXPIRY fix round 2, test only: the hook a person's pause that displaces a hold runs
    /// once between its copy of the table and the lock that changes the table itself.
    #[cfg(test)]
    displacement_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// PAUSE-EXPIRY fix round 2, test only: the hook the lift at a deadline of a pause not yet
    /// `released` runs once between its first look at the table and the lock that lifts it.
    #[cfg(test)]
    midway_expiry_lift_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-2c fix round 1, test only: the hook a person's resume of a pause not yet `released`
    /// runs once between its read of the stage and its persist gate.
    #[cfg(test)]
    unquiet_resume_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-2c fix round 1, test only: the refusals the next close leases of pauses'
    /// hand-backs meet in the scheduler's place, one each, in order.
    #[cfg(test)]
    hand_back_close_refusals_for_test: Mutex<VecDeque<SchedulerError>>,
    /// #480 PG-2c fix round 2, test only: the hook a `stand` pause's hand-back runs once just
    /// before it asks whether it may close the session.
    #[cfg(test)]
    hand_back_question_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-2c fix round 2, test only: the hook a person's resume runs once after it marked its
    /// lift without a reconnect and before the lift.
    #[cfg(test)]
    resume_lifting_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-2c fix round 2, test only: the hook a `stand` pause's request runs once when it
    /// first finds its instance's admission guard taken.
    #[cfg(test)]
    pause_request_guard_taken_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-2d fix round 1, test only: the hook an instance pause's request runs once when its
    /// stages ended standing or kept at a shutdown, before it takes the persist gate to record it.
    #[cfg(test)]
    held_pause_record_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-1 fix round 1, test only: the hook an autostart claim runs once just before it is
    /// requested.
    #[cfg(test)]
    autostart_claim_request_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-1 fix round 1, test only: the hook an automatic start's claim runs once after its
    /// last status read, just before it asks the hold once more.
    #[cfg(test)]
    autostart_last_read_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-1 fix round 2, test only: the hook an autostart claim runs once when it was
    /// granted and holds its key, before its first check.
    #[cfg(test)]
    autostart_claim_granted_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-1 fix round 3, test only: the hook the watch's recognition runs once just before
    /// its preparation takes the instance's admission guard.
    #[cfg(test)]
    recognition_admission_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #480 PG-2b, test only: the hook a ladder's rung runs once just before its next holding
    /// check before its application stop, its startup package run or (fix round 1) the settle
    /// gate's rerun.
    #[cfg(test)]
    rung_step_check_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// LADDER-RENEW, test only: the refusal the next renewal of a Runtime-held lease meets in the
    /// scheduler's place.
    #[cfg(test)]
    renewal_refusal_for_test: Arc<Mutex<Option<SchedulerError>>>,
    /// Since 0.12.206, test only: the hook the next press on a window's live video runs once when it
    /// was aimed, before anything of it is bound, written or sent (`HostShared::send_window_press`).
    #[cfg(test)]
    aimed_press_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// #411 A65 (Codex's counterexample on #420), test only: see
    /// [`RuntimeHostConfig::with_contained_settlement_unrecorded_for_test`].
    #[cfg(test)]
    contained_settlement_unrecorded_for_test: bool,
    /// Workflow #485 START-1, test only: what this start's settlement of the direct runs of
    /// earlier epochs read (`actingd contained_settlement`).
    #[cfg(test)]
    contained_settlement_reads_for_test: Mutex<contained_task::ContainedSettlementReads>,
    /// #405 IDLE-1P (review M-2), test only: see
    /// [`RuntimeHostConfig::with_idle_state_unkept_for_test`].
    #[cfg(test)]
    idle_state_unkept_for_test: bool,
    // Workflow #369 W-2: what each queued or handed-off host claim runs once granted, by the
    // claim's request id (like `queued_requests`, with no state of its own), and the
    // per-instance workers that run it.
    host_claim_work: Mutex<BTreeMap<RequestId, host_claims::HostClaimWork>>,
    instance_workers: Mutex<host_claims::InstanceWorkers>,
    // Workflow #427-A: the scheduled runs handed to the instance workers and not yet settled, by
    // instance: the one source of their occupancy, the reconciliation's skip and the pause's
    // and the drain's wait (`policy_lanes.rs`). A leaf lock: nothing is locked while it is held.
    policy_runs_in_flight: Mutex<policy_lanes::PolicyRunsInFlight>,
    // Workflow #427-A, test builds and the `test-hooks` feature: the lanes' hook, and the hook
    // and the forced snapshot changes between a policy evaluation's sample and its validation.
    #[cfg(any(test, feature = "test-hooks"))]
    policy_lane_hook_for_test: Mutex<Option<policy_lanes::PolicyLaneHook>>,
    #[cfg(any(test, feature = "test-hooks"))]
    policy_sample_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(any(test, feature = "test-hooks"))]
    policy_snapshot_changes_for_test: AtomicU64,
    // ISO-PE (#419), test builds: the hook a policy evaluation runs once after it starts and
    // before it takes the gates under which it reads its inputs.
    #[cfg(test)]
    policy_inputs_read_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    // ISO-PE fix 1 (review M1), test builds: while this count lasts, a policy evaluation finds
    // an outcome projection not ready yet, at the point of that hook.
    #[cfg(test)]
    policy_projection_not_ready_for_test: AtomicU64,
    // ISO-PE (#419): the policy evaluations in a row that did not evaluate (skipped, or, fix 1,
    // waiting for an outcome projection), and whether this run of them was escalated to a
    // person. A leaf lock.
    policy_evaluation_skips: Mutex<policy_dispatch::PolicyEvaluationSkips>,
    // Workflow #427-A fix 1, test builds and the `test-hooks` feature: the hook a scheduling
    // pause's release runs once when it waits for a policy run an instance worker holds.
    #[cfg(any(test, feature = "test-hooks"))]
    pause_lane_wait_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(test)]
    worker_panic_for_test: AtomicBool,
    // Workflow #490 ENTRY-A fix round 2, test only: while set, the queue refuses every ladder
    // claim as a full queue does, and the refusals are counted.
    #[cfg(test)]
    refuse_ladder_claims_for_test: AtomicBool,
    #[cfg(test)]
    ladder_claims_refused_for_test: AtomicU64,
    // Workflow #387 D1c-G, test only: the next task frame's geometry reads a zero width.
    #[cfg(test)]
    frame_extent_fault_for_test: AtomicBool,
    #[cfg(test)]
    calibration_candidates: AtomicU64,
    #[cfg(test)]
    calibration_tick: Mutex<Option<CalibrationDeadlineHook>>,
    // Test only: how many action seeds runs ask for from now on before the one that counts as
    // handed out already in its run (that one included); 0, none.
    #[cfg(test)]
    action_seed_reuse_for_test: AtomicU64,
    // RUN-SCOPE (0.12.149), test only: the hook the next contained run of the instance named runs
    // on its run object before its kernel's first request.
    #[cfg(test)]
    run_object_hook_for_test: Mutex<Option<(String, contained_task::RunObjectHookForTest)>>,
    // RUN-SCOPE, test only: how many steps runs start from now on before the one that finds its
    // step open already (that one included); 0, none.
    #[cfg(test)]
    step_reopen_for_test: AtomicU64,
    // RUN-SCOPE, test only: the next `Finalizing` finds one step of its run still open.
    #[cfg(test)]
    finalizing_open_step_for_test: AtomicBool,
    // RUN-SCOPE fix round 1 (U3), test only: the ledger refuses the next breach warning.
    #[cfg(test)]
    breach_warning_refusal_for_test: AtomicBool,
    // REC-CONTENT (test 7), test only: the ledger's write of the next record of this type fails.
    #[cfg(test)]
    record_write_failure_for_test: Mutex<Option<EventType>>,
    // REC-CONTENT (test 5), test only: the next planned route of a run's navigation names an empty
    // page, which the ledger's content check refuses.
    #[cfg(test)]
    route_refusal_for_test: AtomicBool,
    // REC-CONTENT (test 6), test only: the next linear failure detail a run records carries a
    // control character (a value read back, which no constructor cleaned), which the ledger's
    // content check refuses.
    #[cfg(test)]
    linear_detail_refusal_for_test: AtomicBool,
    // Since 0.12.195, test only: the artifact store refuses the next terminal record of a
    // `RealtimeControl` for want of room, which leaves the Runtime running
    // (`HostShared::persist_realtime_record`).
    #[cfg(test)]
    realtime_record_refusal_for_test: AtomicBool,
    // Since 0.12.196, test only: the fact store refuses the next change of `host.realtime_holds`,
    // which leaves the Runtime running (`HostShared::write_realtime_holds_under_gate`).
    #[cfg(test)]
    realtime_row_refusal_for_test: AtomicBool,
    // Since 0.12.197, test only: the hook the next hand-over of a realtime takeover runs once at the
    // moment it names, on its request's thread (`HostShared::hand_over_realtime`).
    #[cfg(test)]
    hand_over_hook_for_test: Mutex<Option<realtime::HandOverHook>>,
    // Since 0.12.181, test only: the backend's span of each next committed input, in order, in
    // place of the kernel's measurement (`HostShared::committed_touch_response`).
    #[cfg(test)]
    touch_responses_for_test: Mutex<std::collections::VecDeque<u64>>,
    // REC-CONTENT (revision W2), test only: the fact store's synchronization after the next run's
    // linear failure detail was written fails as a refusal of the content check would answer.
    #[cfg(test)]
    run_failure_detail_sync_failure_for_test: AtomicBool,
    // RUN-SCOPE fix round 1 (U1), test only: while `Some`, each host package run keeps the two
    // identifiers it issued for the test as it began and just before it executed.
    #[cfg(test)]
    held_package_windows_for_test: Mutex<Option<Vec<(ActionId, ActionId)>>>,
    // #411 A36c, test only: runs once between the writes of the next PP-OCR diagnostic stream
    // and its seal.
    #[cfg(test)]
    ppocr_seal_hook_for_test: Mutex<Option<PpocrSealTestHook>>,
    // ISO-M (#419) R0.7, test only: the next fence of a contained failure fails as its ledger
    // record would.
    #[cfg(test)]
    fence_failure_for_test: AtomicBool,
    // #402 HS-2, test only: the ledger refuses the next record of `host.config_overrides`, as a
    // refusal that is not the Runtime's fatal (`host_config_overrides_persist_failed`).
    #[cfg(test)]
    config_persist_failure_for_test: AtomicBool,
    // Workflow #437 MAPP-2a, test only: how many times the switch's entry was reached.
    #[cfg(test)]
    switch_entries_for_test: AtomicU64,
    // Workflow #437 MAPP-2a, test only: the next close of the session a member's stop used fails
    // after the stop, as a paired session's close can; the fake device keeps nothing open there.
    #[cfg(test)]
    member_close_failure_for_test: AtomicBool,
    // Workflow #437 MAPP-2b, test only: nothing of MAPP-2b applies while set, as before the slice.
    #[cfg(test)]
    switch_off_for_test: AtomicBool,
    // Workflow #437 MAPP-2d, test only: the next renewal after a switch is asked with a token the
    // scheduler does not hold, so it is refused.
    #[cfg(test)]
    switch_renewal_refusal_for_test: AtomicBool,
    // Workflow #437 MAPP-2d, test only: the next member's run fails right after its switch.
    #[cfg(test)]
    run_failure_after_switch_for_test: AtomicBool,
    // Workflow #437 MAPP-2d fix round 1, test only: the next release of a policy run's failed
    // settlement takes the granted token, as a build without `HostShared::run_token` there would.
    #[cfg(test)]
    granted_token_release_for_test: AtomicBool,
    // Workflow #437 ORD-1c fix round 1, test only: the next switch's steps end with a
    // Runtime-level failure (`Err`) after they ran.
    #[cfg(test)]
    switch_steps_failure_for_test: AtomicBool,
    // Workflow #457, test only: while set, a direct run that returns from its terminal step with
    // a failure keeps its lease, as before the fix (`execute_contained_task_with_lease`).
    #[cfg(test)]
    direct_run_terminal_release_off_for_test: AtomicBool,
    // Workflow #453 S2 fix 1: the entries of `start_paused` this start found held by a pause of
    // another reason, so their member is not applied yet; the release of that pause holds them
    // with `instance.added` instead (`start_pause.rs`). Memory only; empty without the member.
    start_pause_unapplied: Mutex<BTreeSet<InstanceId>>,
    // Workflow #437 MAPP-2b (`contracts/device-group.md`, "The member's switch cooldown"): each
    // member of a device group of several whose switch failed, with the Runtime-clock (monotonic)
    // instant its switch cooldown ends. Memory only, never stored: a restart drops it.
    switch_cooldowns: Mutex<BTreeMap<InstanceId, u64>>,
    // SWITCH-ALERT (`contracts/device-group.md`, "A switch that keeps failing"): each instance
    // whose switches before a run keep failing, with its series (`switch.rs`). Memory only, never
    // stored: a restart drops it. A leaf lock.
    switch_failing: Mutex<BTreeMap<InstanceId, switch::SwitchFailing>>,
    // Workflow #437 ORD-1c (`contracts/device-group.md`, "The member in front"): the member the
    // host holds in front of each device of several, by device key, as the switch's own steps
    // left it (`switch.rs`: `HostShared::note_front` the one writer of a member). Memory only, never
    // stored: a start begins with none. A wrong entry is only a preference of the order within one
    // device. Workflow #526 rest quiet: or that the Runtime left it down (`forget_front`), so the
    // idle check tells that from a front that is not known (no entry).
    device_fronts: Mutex<BTreeMap<InstanceId, switch::DeviceFront>>,
    // Slice #316-B4: the per-instance ladder window (each instance's stuck-recovery settings are
    // in the instance table).
    recovery_ladders: Mutex<BTreeMap<InstanceId, recovery_ladder::RecoveryLadderWindow>>,
    // #411 A35-S5: the ladders whose busy hold waits, by instance, as the status shows them
    // (memory only). A leaf lock.
    ladder_busy_holds: Mutex<BTreeMap<InstanceId, ladder_busy_hold::LadderBusyHoldState>>,
    // Workflow #403: the instances an unconfirmed close of their own resources fenced (memory
    // only; a restart prepares and self-checks every instance again). A leaf lock.
    resource_fences: Mutex<BTreeMap<InstanceId, resource_fence::ResourceFence>>,
    // Workflow #489 AVAIL-1: the instances the backend self-check gate holds unavailable after a
    // failed device self-check, with their probes, their attention and a recovery the ladder's
    // cool-down held back (memory only; a restart starts it again at the gate's next decision).
    // A leaf lock.
    unavailable_instances: Mutex<BTreeMap<InstanceId, unavailable_probe::UnavailableInstance>>,
    // Workflow #490 ENTRY-A: the instances a scheduled run's failure at its entry blocked, with
    // a recovery the ladder's cool-down held back for them and the marks a run's settlement
    // compares (memory only; a restart starts with no block). A leaf lock.
    entry_blocks: Mutex<entry_blocks::EntryBlocks>,
    // #479 PERSON fix round 1: the instances whose `health.application.person_required` names a
    // page, with since when, kept beside the fact by its only writer (`record_person_required`,
    // under the fact write gate) and loaded from the store at the start, so the gates that hold a
    // waiting instance (the routine gate, the ladder's, the automatic start's) read it without the
    // fact write gate. A leaf lock: nothing else is taken while it is held.
    person_waits: Mutex<BTreeMap<InstanceId, u64>>,
    // #503 PACE: the pairs (instance, catalog task) whose scheduled runs keep failing, with the
    // scheduled runs that succeeded on each instance (memory only; a restart starts with none). A
    // leaf lock.
    failure_pairs: Mutex<crate::failure_pacing::FailurePairs>,
    // MARK-LOUD (`contracts/resource-readings.md`, "A reading the run left unresolved"): per
    // instance and package, the readings the last successful run that judged them did not read,
    // with the problem each gave (memory only; a restart starts with none). A leaf lock: nothing
    // else is taken while it is held, and no record is appended under it.
    reading_misses: Mutex<reading_misses::ReadingMisses>,
    // ISO-2b (#419 R1): the instances whose device session died at a capture and has not
    // finished a capture since (memory only; `HostShared::session_died_again`). A leaf lock.
    session_deaths: Mutex<BTreeSet<InstanceId>>,
    // Workflow #398 RD-2: the handsets' device links and their watch (model-398 §4). A leaf
    // lock: nothing else is taken while it is held.
    device_links: Mutex<device_link::DeviceLinks>,
    // Workflow #398 RD-5b: the handsets' device-state holds and their sampler (model-398 §7). A
    // leaf lock: nothing else is taken while it is held.
    device_states: Mutex<device_state::DeviceStates>,
    // Workflow #387 D1b: the configuration in effect (the file layer of the manifest and the
    // instruction values), and the gate that orders each change and the start's restore with
    // the records it leads to.
    runtime_config: Mutex<actingcommand_runtime_config::EffectiveConfig>,
    config_override_gate: Mutex<()>,
    // Workflow #387 D1c: the `recovery_ladder` section in effect, read once per change of the
    // configuration (a ladder takes it as its snapshot); direction ①'s per-instance windows, a
    // leaf lock the append path takes under `fact_write_gate`; the codes the ladder met that the
    // catalog does not list, each recorded once per process.
    recovery_ladder_config: Mutex<Option<Arc<actingcommand_runtime_config::LadderConfig>>>,
    stability_counter: Mutex<recovery_ladder::StabilityCounter>,
    unclassified_codes: Mutex<BTreeSet<String>>,
    // Workflow #386 SR-4a3: the active catalog's `maintenance` events the host's own entries read
    // their blackouts from (a leaf lock).
    blackout_silence: Mutex<blackout_silence::BlackoutSilence>,
    // Workflow #503 FACT-R fix round 1 (`contracts/instance-fact-store.md`, "Expiry reclamations"):
    // the facts the conditions of the active catalog read, which no reclamation takes; set at the
    // start and by every catalog transition under `policy`, read by a publication that plans a
    // reclamation under `fact_write_gate` (a leaf lock; empty without an active catalog).
    catalog_read_facts: Mutex<Arc<crate::fact_store::CatalogReadFacts>>,
    // Workflow #387 D1c, test only: holds every instance back from performance release (§3.7),
    // the stand-in for performance control's suspension.
    #[cfg(test)]
    performance_hold_for_test: AtomicBool,
    // Workflow #437 MAPP-1c, test only: nothing of MAPP-1c applies while set (a member's keyless
    // session closes as MAPP-1b closed it; the queue-order lock is the member's), as before the
    // slice.
    #[cfg(test)]
    mapp1c_off_for_test: AtomicBool,
    // Workflow #437 MAPP-1d, test only: nothing of MAPP-1d applies while set (a member's monitor
    // probe is made whoever holds the device and keeps its session; a lapsed run lease of a member
    // hands the device on with the member's session open; every claim of a device's queue is
    // judged by the gate of the member asked for; the queue's grant names the member whose queue
    // was pumped in its candidate's performance check, ladder judgement and `lease.granted`), as
    // before the slice.
    #[cfg(test)]
    mapp1d_off_for_test: AtomicBool,
    // Workflow #437 G1, test only: the next read of whether a member's device is held for another
    // member's unconfirmed close (`device_held_for`) fails as a poisoned lock does, a failure of
    // the Runtime's own.
    #[cfg(test)]
    device_hold_failure_for_test: AtomicBool,
    // Workflow #437 G1, test only: the members whose performance-control directive asks for
    // suspension (`performance_control_withholds`), the stand-in for performance control's
    // suspension of one member.
    #[cfg(test)]
    performance_suspended_for_test: Mutex<BTreeSet<InstanceId>>,
    // Workflow #437 G1, test only: the members whose ladder claims start after performance
    // release, as a ladder whose trigger item says `after_performance_release` does
    // (`ladder_claim_awaits_release`).
    #[cfg(test)]
    ladder_after_release_for_test: Mutex<BTreeSet<InstanceId>>,
    // Workflow #437 G1 fix rounds 1 and 2: the members of a device group of several whose start
    // preparation the device's hold for another member's unconfirmed close refused, until a
    // preparation of each is granted its key or lease (`queue_members_after_device_hold`, the
    // lease sweep's step, queues that preparation on a self-check claim once the hold has ended,
    // and the member's worker makes it). A leaf lock. Memory only: a restart prepares every
    // member.
    start_preparations_held: Mutex<BTreeMap<InstanceId, resource_close::HeldStartPreparation>>,
    // Workflow #458: the leases whose close at their expiry met the lapsed lease and fenced the
    // instance, until the lease's end closes the session (`close_expired_lease_session_guarded`).
    // A leaf lock. Memory only: a restart opens no session it would owe. Workflow #475: by lease,
    // the instances whose session it owes: its own, or another member of its device group whose
    // session a switch closed under the key (`fence_expired_close_of`).
    expired_lease_closes: Mutex<BTreeMap<LeaseId, BTreeSet<InstanceId>>>,
    // Workflows #456, #458, #461 and #475, test only: nothing of the slices applies while set (a
    // refused close at a lease's expiry, at a holder's own end, in a failed input's clean-up, under
    // a held key or after a capture failure ends the Runtime), as before them.
    #[cfg(test)]
    close_isolates_off_for_test: AtomicBool,
    // Workflows #456 and #458, test only: while set, the record of a refused close that would
    // fence its instance cannot be appended (the ledger's failure, the Runtime's own).
    #[cfg(test)]
    refused_close_record_failure_for_test: AtomicBool,
    // #503 GOAL-1, test only: while set, the record an `EditGoal` that sets a target composes does
    // not read back (`HostShared::unreadable_edit_for_test`).
    #[cfg(test)]
    unreadable_goal_edit_for_test: AtomicBool,
    // Workflow #455 RR3, test only: while set, what the needs computed from stored records read of
    // each game root instead of the scheduler workbench's memory (`goal_record_roots`).
    #[cfg(test)]
    goal_record_roots_for_test: Mutex<Option<crate::goal_needs::RecordRoots>>,
    // Workflow #475, test only: the hook the next close of an instance's resources that finds a
    // session to close runs once, before it asks its write authority (`retire_instance_resources`).
    #[cfg(test)]
    resource_close_hook_for_test: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    // Workflow #475 fix round 1, test only: how many failed runs' hand-overs of their key to their
    // ladder withheld the key because the lease owed the close its lapsed lease refused
    // (`hand_off_to_ladder`).
    #[cfg(test)]
    ladder_hand_offs_withheld_for_test: AtomicU64,
    // Workflow #437 MAPP-1d, test only: while set the resident monitor loop takes no probe, and a
    // test runs each round itself (`RuntimeHost::run_due_monitor_probe_for_test`).
    #[cfg(test)]
    monitor_loop_held_for_test: AtomicBool,
    // Workflow #384 D2-S4: by instance alias, the recognition maintenance package the start kept
    // and the keys its marks write, read at startup; #503 PLACE-R (register §1.569): read again by
    // the scheduler workbench's check that finds the files of a game in use's packages changed
    // (`HostShared::fact_refresh_bindings`). A leaf lock, held only to take the map or, by its two
    // writers (that reread and, Workflow #513 B1-1b, an apply's insert of an added instance's
    // binding), to change it within one hold.
    fact_refresh_bindings: Mutex<Arc<crate::fact_refresh::FactRefreshBindings>>,
    // Workflow #513 B1-1b, test only: the steps a test runs inside the two writers of that map.
    #[cfg(test)]
    fact_refresh_hooks_for_test: Mutex<standard_pack_schedule::FactRefreshHooksForTest>,
    // Workflow #384 D2-S4: L (D2 model §3.1), when this start finished loading the instance
    // facts.
    instance_facts_loaded_at_unix_ms: u64,
    // Workflow #522 BOOK-B2: since when resource books are in use on this host (memory only).
    book_use: resource_book::BookUse,
    // Workflow #421 INST-2 (#421 deploy design §4): what this start noted about itself and the
    // dispatches admitted since, answered by `StartReport` (memory only).
    start_facts: Mutex<start_report_read::StartFacts>,
    // Workflow #384 D2-S5 (D2 model §5.1 MP-3): the fact refresh's transition recorder of this
    // owner epoch (memory only; no decision reads it).
    fact_refresh_recorder: Mutex<crate::fact_refresh_transitions::FactRefreshRecorder>,
    // ACT-1 (Workflow #407, register §1.250): the operations that fell back from the settled path,
    // across runs (memory only).
    settled_holds: Mutex<actingcommand_execution_kernel::SettledHolds>,
    // Workflow #373 NAV-6: the standard-pack root and the registry each game root held when it
    // was last read (memory only).
    standard_packs: standard_pack::StandardPackRoots,
    // Workflow #336 L6: what each scheduled run's preparation resolved, by decision id, until
    // its execution record is written (memory only).
    scheduled_resolutions: Mutex<BTreeMap<String, failure_settlement::ScheduledResolution>>,
    // Workflow #336 PKG-S3: the suspension lift checks' measurements and baselines (memory
    // only).
    lift_checks: crate::suspension_lift::LiftChecks,
    // Workflow #386 SR-3: the task package suspensions of this process (memory only).
    pack_admission: crate::pack_admission::PackAdmission,
    // Workflow #386 SR-3, test only: the hold of the task package admission after start.
    #[cfg(test)]
    pack_admission_hold_for_test: Option<Arc<crate::pack_admission::PackAdmissionHold>>,
    #[cfg(test)]
    scheduling_terminal_append_failures: AtomicU64,
    #[cfg(test)]
    contained_task_stability_persistence_failures: AtomicU64,
    #[cfg(test)]
    contained_task_ocr_failure_persistence_failures: AtomicU64,
    #[cfg(test)]
    policy_outcome_projection_failures: AtomicU64,
    #[cfg(test)]
    policy_outcome_projection_position_override: AtomicU64,
    // Workflow #386 SR-2a, test only: the condition the next live policy settlement records,
    // the stand-in for SR-2b's writer.
    #[cfg(test)]
    policy_condition_for_test: Mutex<Option<actingcommand_contract::PolicyConditionSettlement>>,
    // Workflow #386 SR-2b-1, test only: the next live policy settlement's execution append fails
    // with `ledger_failure`, in this host only, as `ACTINGCOMMAND_POLICY_CRASH_POINT`'s
    // `fail_policy_execution_append` does in a child process.
    #[cfg(test)]
    fail_policy_execution_append_once_for_test: AtomicBool,
    // Workflow #463 U1, fix round 3 (item 4), test only: the next read of a scheduled run's
    // runtime budget end (`policy_run_budget_end_ms`) fails, taken once.
    #[cfg(test)]
    fail_policy_run_budget_end_once_for_test: AtomicBool,
    // Workflow #463 U1b fix round 3, test only: the next read of a scheduled run's break-in with
    // this problem fails (the content's measurement or the pair's break-in), taken once.
    #[cfg(test)]
    break_in_failure_for_test: Mutex<Option<crate::codes::BreakInProblem>>,
    // #385 P-k, test only: the pacing factor and extra rounds an instance's contained runs are
    // handed, by alias, in place of the shadow measurement's.
    #[cfg(test)]
    pacing_factor_pins_for_test: Mutex<BTreeMap<String, crate::performance::EffectivePacing>>,
    // Workflow #386 SR-2b-2, test only: the pacing stage in effect an instance's owed reruns are
    // gated by, by alias, in place of the shadow measurement's.
    #[cfg(test)]
    pacing_stage_pins_for_test:
        Mutex<BTreeMap<String, actingcommand_contract::PerformancePacingStage>>,
    next_connection_id: AtomicU64,
    clock: Arc<dyn RuntimeClock>,
    clock_origin_monotonic_ms: u64,
    /// Test plan E-3 (EXEC-I3): the instant at which the clock read `clock_origin_monotonic_ms`.
    clock_origin_instant: Instant,
    fatal: FatalState,
    /// #480 PG-2c (`contracts/scheduling-pause.md`, "Two modes"): the threads that carry the rest
    /// of a standing pause's stages on after its request answered; each ends at `released`, at a
    /// person's resume or at the shutdown, which joins them after the connections.
    pause_carry_ons: Mutex<Vec<JoinHandle<RuntimeHostResult<()>>>>,
    /// #480 PG-2c: this host's own handle, given to those threads (weak, set once at the start).
    own_handle: OnceLock<std::sync::Weak<HostShared>>,
    /// The console's live view, S2 (`live_view.rs`): the views, open and ended, their writer
    /// threads and (S6, `display_stream.rs`) the streams managed for them (memory only; the
    /// modules say which lock is taken under which).
    live_views: live_view::LiveViews,
    /// The pictures of presses on a window's live video that wait to be stored, and their thread
    /// (`live_picture.rs`; memory only). Its lock is a leaf.
    live_pictures: Arc<live_picture::LivePictures>,
    /// One window intent per device, including those waiting in the scheduler. A leaf lock.
    live_controls: Mutex<BTreeMap<InstanceId, Arc<live_control::Control>>>,
}

#[derive(Debug, Clone, Copy)]
struct RuntimeRunLinks {
    task_id: IssuedTaskId,
    run_id: IssuedRunId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PolicyDispatchClock {
    admitted_at_unix_ms: u64,
    started_at_monotonic_ms: Option<u64>,
    /// #385 P-k (PERF v1.4.2 §5.3, Tk-10): the wall time the run's budget clock did not count,
    /// when its execution had a factor segment above 1000; the run is settled on its budget time.
    paced_reduction: Option<Duration>,
    /// Workflow #437 MAPP-2b (`contracts/device-group.md`, "The switch before a run"): the time the
    /// switch before the run took, which the run's own time leaves out; 0 when no switch ran (an
    /// instance alone on its device never switches). Held only until the settlement subtracts it;
    /// no sample of it is kept.
    switch_ms: u64,
}

impl PolicyDispatchClock {
    const fn live(admitted_at_unix_ms: u64, started_at_monotonic_ms: u64) -> Self {
        Self {
            admitted_at_unix_ms,
            started_at_monotonic_ms: Some(started_at_monotonic_ms),
            paced_reduction: None,
            switch_ms: 0,
        }
    }

    const fn recovered(admitted_at_unix_ms: u64) -> Self {
        Self {
            admitted_at_unix_ms,
            started_at_monotonic_ms: None,
            paced_reduction: None,
            switch_ms: 0,
        }
    }
}

#[derive(Clone)]
struct CompletedEvidenceExport {
    request_output_path: String,
    task_outcome: TaskOutcome,
    response_terminal: TerminalEvent,
    summary: RuntimeEvidenceExportSummary,
}

#[derive(Clone)]
struct DebugRunContext {
    package: EvidencePackage,
    package_summary: PackageDebugSummary,
    run_id: IssuedRunId,
    task_id: IssuedTaskId,
    terminal_outcome: Option<TaskOutcome>,
    completed_export: Option<CompletedEvidenceExport>,
}

struct OperationSuccess {
    state: RuntimeReceiptState,
    terminal: Option<TerminalEvent>,
    result: RuntimeResult,
    /// The host's failure behind a result that records one (a material read, a contained Lab
    /// operation), as its receipt outcome: it tops the receipt (Workflow #378 A4, coordinator
    /// ruling A-M2). Workflow #429 R-6: a stop's failed reset, which is the cause below the stop's
    /// success code instead. `None` for every other result.
    failure_outcome: Option<actingcommand_contract::outcome::Outcome>,
}

impl HostShared {
    /// Workflow #386 SR-2a, test only: takes the condition a test set for the next live policy
    /// settlement.
    #[cfg(test)]
    fn take_policy_condition_for_test(
        &self,
    ) -> RuntimeHostResult<Option<actingcommand_contract::PolicyConditionSettlement>> {
        Ok(lock(
            &self.policy_condition_for_test,
            crate::codes::test_spellings::TestLocation::TakePolicyConditionForTest,
        )?
        .take())
    }

    /// Workflow #386 SR-2b-1, test only: the injected failure of this host's next policy
    /// execution append (`fail_next_policy_execution_append_for_test`), taken once.
    #[cfg(test)]
    fn take_policy_execution_append_failure_for_test(&self) -> RuntimeHostResult<()> {
        if self
            .fail_policy_execution_append_once_for_test
            .swap(false, Ordering::AcqRel)
        {
            return Err(ledger_error(
                crate::codes::test_spellings::TestLocation::AppendPolicyExecution,
            ));
        }
        Ok(())
    }

    #[cfg(test)]
    fn consume_scheduled_policy_checkpoint_for_test(
        &self,
        context: Option<&PolicyRunContext>,
    ) -> RuntimeHostResult<()> {
        let Some(context) = context else {
            return Ok(());
        };
        let identity = ScheduledPolicyCheckpointIdentity::for_context(context);
        let hook = {
            let mut slot = lock(
                &self.scheduled_policy_checkpoint_test_hook,
                crate::codes::test_spellings::TestLocation::ConsumeScheduledPolicyCheckpointTestHook,
            )?;
            slot.as_ref()
                .is_some_and(|hook| {
                    hook.identity == identity && hook.execution_thread == thread::current().id()
                })
                .then(|| slot.take())
                .flatten()
        };
        let Some(hook) = hook else {
            return Ok(());
        };
        match hook.action {
            ScheduledPolicyCheckpointTestAction::Count(consumed) => {
                consumed.fetch_add(1, Ordering::AcqRel);
                Ok(())
            }
            ScheduledPolicyCheckpointTestAction::Exit { marker } => {
                fs::write(
                    marker,
                    b"after-durable-lease-release-before-policy-execution-recorded",
                )
                .map_err(|_| {
                    RuntimeHostError::fatal(
                        crate::codes::test_spellings::TestCode::ScheduledPolicyCheckpointMarkerWriteFailed,
                        crate::codes::test_spellings::TestLocation::ConsumeScheduledPolicyCheckpointTestHook,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                })?;
                std::process::exit(87);
            }
        }
    }

    fn close(self) -> RuntimeHostResult<()> {
        let mut failure = None;
        let tokens = match lock(&self.scheduler, HostLocation::ListRuntimeLeases) {
            Ok(scheduler) => scheduler.active_tokens(),
            Err(error) => {
                self.record_lifecycle_result(
                    RuntimeLifecycleFailureStage::HostClose,
                    &mut failure,
                    Err(error),
                );
                Vec::new()
            }
        };
        for token in tokens {
            let connection_id =
                lock(&self.scheduler, HostLocation::ReadLeaseConnection).and_then(|scheduler| {
                    scheduler.connection_for_token(&token).map_err(|error| {
                        RuntimeHostError::scheduler(HostLocation::ReadLeaseConnection, &error)
                    })
                });
            match connection_id {
                Ok(connection_id) => self.record_lifecycle_result(
                    RuntimeLifecycleFailureStage::ConnectionCleanup,
                    &mut failure,
                    self.cleanup_token(&token, connection_id, LeaseReleaseReason::HostShutdown),
                ),
                Err(error) => self.record_lifecycle_result(
                    RuntimeLifecycleFailureStage::ConnectionCleanup,
                    &mut failure,
                    Err(error),
                ),
            }
        }
        if let Some(execution) = self.execution.get() {
            match execution.owned_instance_ids() {
                Ok(instances) => {
                    for instance_id in instances {
                        let result = (|| {
                            // Cached Unconfirmed outcomes are reduced below without another close attempt.
                            if !self
                                .execution()?
                                .has_session(instance_id)
                                .map_err(|error| {
                                    RuntimeHostError::execution(
                                        HostLocation::InspectRetainedSession,
                                        &error,
                                    )
                                })?
                            {
                                return Ok(());
                            }
                            let instance_guard = self
                                .instance_guard(instance_id)
                                .map_err(|failure| *failure.error)?;
                            let admission =
                                lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
                            // Workflow #403: shutdown is under way, so an unconfirmed close
                            // retains the owner as before (`settle_unconfirmed_resources`);
                            // only an instance fenced earlier reports its fence.
                            match self.close_retained_instance_while_guarded(
                                instance_id,
                                EventLinksDraft::default(),
                                false,
                                LeaseReleaseReason::HostShutdown,
                                &admission,
                            )? {
                                Ok(()) => Ok(()),
                                Err(error) => Err(self.retained_close_failure(
                                    HostLocation::CloseExecutionSession,
                                    instance_id,
                                    &error,
                                )?),
                            }
                        })();
                        self.record_lifecycle_result(
                            RuntimeLifecycleFailureStage::SessionClose,
                            &mut failure,
                            result,
                        );
                    }
                }
                Err(error) => self.record_lifecycle_result(
                    RuntimeLifecycleFailureStage::SessionClose,
                    &mut failure,
                    Err(RuntimeHostError::execution(
                        HostLocation::ListRetainedSessions,
                        &error,
                    )),
                ),
            }
            if let Err(mut error) = execution.close_after_resource_retirement() {
                let aggregate_error =
                    RuntimeHostError::execution(HostLocation::CloseExecutionKernel, &error);
                let unconfirmed =
                    error.resource_quiescence() == Some(ResourceQuiescence::Unconfirmed);
                let closed_sessions = error.take_closed_sessions();
                if closed_sessions.is_empty() {
                    self.record_lifecycle_result(
                        RuntimeLifecycleFailureStage::SessionClose,
                        &mut failure,
                        Err(RuntimeHostError::execution(
                            HostLocation::CloseExecutionKernel,
                            &error,
                        )),
                    );
                } else {
                    for (instance_id, session_error) in closed_sessions {
                        let mut session_error = RuntimeHostError::execution(
                            HostLocation::CloseExecutionKernel,
                            &session_error,
                        );
                        session_error.lifecycle.instance_id = Some(instance_id);
                        self.record_lifecycle_result(
                            RuntimeLifecycleFailureStage::SessionClose,
                            &mut failure,
                            Err(session_error),
                        );
                    }
                    // Keep the kernel reduction after the original per-session errors.
                    record_failure(
                        &mut failure,
                        Err(RuntimeHostError::execution(
                            HostLocation::CloseExecutionKernel,
                            &error,
                        )
                        .with_failure_stage(RuntimeLifecycleFailureStage::SessionClose.location())),
                    );
                }
                if unconfirmed {
                    self.record_lifecycle_result(
                        RuntimeLifecycleFailureStage::SessionClose,
                        &mut failure,
                        lock(&self.owner, HostLocation::RetainUnconfirmedOwner)
                            .and_then(|mut owner| owner.retain_unconfirmed()),
                    );
                    self.record_lifecycle_result(
                        RuntimeLifecycleFailureStage::HostClose,
                        &mut failure,
                        self.fatal.mark(aggregate_error),
                    );
                }
            }
        }
        match self.fatal.current() {
            Ok(Some(error)) => self.record_lifecycle_result(
                RuntimeLifecycleFailureStage::HostClose,
                &mut failure,
                Err(error),
            ),
            Ok(None) => {}
            Err(error) => {
                self.record_lifecycle_result(
                    RuntimeLifecycleFailureStage::HostClose,
                    &mut failure,
                    Err(error),
                );
            }
        }
        self.finish_device_diagnostics(&mut failure);
        // Every deferred append is confirmed before the ledger writer is shut down.
        record_failure(
            &mut failure,
            self.confirm_deferred_appends(
                self.ledger.reply_timeout(),
                HostLocation::ConfirmDeferredAppends,
            ),
        );
        let HostShared {
            owner,
            ledger,
            fatal,
            ..
        } = self;
        if let Err(error) = close_ledger(ledger, &fatal) {
            // #411 A51 (R4): a close that waited its bound for the writer names what the writer
            // was doing (`ledger_close_timeout`, its `stage` and `elapsed_ms`).
            // A writer failure carrying a late scrub finding can itself be fatal. Keep it
            // above the generic ledger error in that case, never a fatal link under an error.
            let closed = match error.outcome_values() {
                Some(cause)
                    if cause.category() == actingcommand_contract::outcome::Category::Fatal =>
                {
                    ledger_error(HostLocation::CloseGlobalLedger).with_outcome_values(|close| {
                        close.joined(
                            actingcommand_contract::outcome::CauseRelation::CausedBy,
                            cause.clone(),
                        )
                    })
                }
                Some(cause) => {
                    ledger_error(HostLocation::CloseGlobalLedger).with_caused_by(cause.clone())
                }
                None => ledger_error(HostLocation::CloseGlobalLedger),
            };
            record_failure(&mut failure, Err(closed));
        }
        match owner.into_inner() {
            Ok(mut owner) => {
                record_failure(&mut failure, unix_ms_now().and_then(|now| owner.close(now)))
            }
            Err(_) => record_failure(
                &mut failure,
                Err(lock_poison_error(HostLocation::CloseOwnerFile)),
            ),
        }
        failure.map_or(Ok(()), Err)
    }

    fn monotonic_ms(&self) -> RuntimeHostResult<u64> {
        Ok(self.runtime_clock_sample()?.monotonic_ms)
    }

    /// Test plan E-3 (EXEC-I3, test plan §3.10): the monotonic instant of the contained-task
    /// kernel's timers, on the Runtime clock.
    fn kernel_instant(&self) -> RuntimeHostResult<Instant> {
        self.clock
            .monotonic_instant(self.clock_origin_instant, self.clock_origin_monotonic_ms)
    }

    /// Test plan E-3: a wait of the contained-task kernel, on the Runtime clock.
    fn kernel_pause(&self, duration: Duration) {
        self.clock.pause(duration);
    }

    fn runtime_clock_sample(&self) -> RuntimeHostResult<RuntimeClockSample> {
        let sample = self.clock.sample()?;
        let monotonic_ms = sample
            .monotonic_ms
            .checked_sub(self.clock_origin_monotonic_ms)
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::MonotonicClockRegressed,
                    HostLocation::ReadRuntimeClock,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        Ok(RuntimeClockSample {
            unix_ms: sample.unix_ms,
            monotonic_ms,
        })
    }
}

fn accept_loop(
    listener: TcpListener,
    shared: Arc<HostShared>,
    maximum_frame_bytes: usize,
    io_timeout: Duration,
) -> RuntimeHostResult<()> {
    let mut connections = Vec::new();
    let mut failure = None;
    while !shared.fatal.is_shutdown_requested() {
        reap_finished_connections(&mut connections, &shared, &mut failure);
        if shared.fatal.is_shutdown_requested() {
            break;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let connection_serial = shared.next_connection_id.fetch_add(1, Ordering::Relaxed);
                let connection_id = match ConnectionId::new(connection_serial) {
                    Ok(connection_id) => connection_id,
                    Err(error) => {
                        let error = RuntimeHostError::scheduler(
                            HostLocation::AcceptRuntimeConnection,
                            &error,
                        );
                        record_failure(&mut failure, shared.fatal.mark(error.clone()));
                        record_failure(&mut failure, Err(error));
                        break;
                    }
                };
                let connection_shared = Arc::clone(&shared);
                #[cfg(feature = "test-observation")]
                let connection_observation_owner =
                    crate::test_observation::current_observation_owner();
                let thread = thread::Builder::new()
                    .name("actingcommand-runtime-client".to_string())
                    .spawn(move || {
                        #[cfg(feature = "test-observation")]
                        let _observation_owner = crate::test_observation::enter_observation_owner(
                            connection_observation_owner,
                        );
                        connection_boundary(
                            stream,
                            connection_shared,
                            connection_id,
                            maximum_frame_bytes,
                            io_timeout,
                        )
                    });
                let thread = match thread {
                    Ok(thread) => thread,
                    Err(_) => {
                        let error = RuntimeHostError::fatal(
                            HostCode::RuntimeConnectionSpawnFailed,
                            HostLocation::AcceptRuntimeConnection,
                            RuntimeErrorCode::RuntimeHalted,
                        );
                        record_failure(&mut failure, shared.fatal.mark(error.clone()));
                        record_failure(&mut failure, Err(error));
                        break;
                    }
                };
                connections.push(thread);
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(ACCEPT_IDLE_INTERVAL);
            }
            Err(_) => {
                let error = RuntimeHostError::fatal(
                    HostCode::RuntimeAcceptFailed,
                    HostLocation::AcceptRuntimeConnection,
                    RuntimeErrorCode::RuntimeHalted,
                );
                record_failure(&mut failure, shared.fatal.mark(error.clone()));
                record_failure(&mut failure, Err(error));
                break;
            }
        }
    }
    for connection in connections {
        let result = match connection.join() {
            Ok(result) => result,
            Err(_) => {
                shared.record_lifecycle_result(
                    RuntimeLifecycleFailureStage::ShutdownJoin,
                    &mut failure,
                    Err(RuntimeHostError::fatal(
                        HostCode::RuntimeConnectionPanicked,
                        HostLocation::JoinRuntimeConnection,
                        RuntimeErrorCode::RuntimeHalted,
                    )),
                );
                return failure.map_or(Ok(()), Err);
            }
        };
        shared.record_lifecycle_result(
            RuntimeLifecycleFailureStage::ShutdownJoin,
            &mut failure,
            result,
        );
    }
    failure.map_or(Ok(()), Err)
}

fn reap_finished_connections(
    connections: &mut Vec<JoinHandle<RuntimeHostResult<()>>>,
    shared: &HostShared,
    failure: &mut Option<RuntimeHostError>,
) {
    let mut index = 0;
    while index < connections.len() {
        if !connections[index].is_finished() {
            index += 1;
            continue;
        }
        let connection = connections.swap_remove(index);
        let result = connection.join().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::RuntimeConnectionPanicked,
                HostLocation::JoinRuntimeConnection,
                RuntimeErrorCode::RuntimeHalted,
            )
        });
        let result = result.and_then(|result| result);
        if let Err(error) = &result
            && error.is_fatal()
        {
            shared.record_lifecycle_result(
                RuntimeLifecycleFailureStage::ShutdownJoin,
                failure,
                shared.fatal.mark(error.clone()),
            );
        }
        shared.record_lifecycle_result(RuntimeLifecycleFailureStage::ShutdownJoin, failure, result);
    }
}

/// Workflow #386 SR-3 (scheduling model §2.4 item 2): the task package admission after start.
/// It admits each package the procedure bindings locate once with this Runtime's kernel and
/// suspends a package refused with a suspend code; it only suspends. A shutdown stops it between
/// two packages. ROUT-L RL-1c (#411): in composer mode the bindings are the composition's, which
/// the scheduler workbench installs at its first check, so the admission waits for that check
/// (or a stop) and then admits them.
fn pack_admission_check(shared: Arc<HostShared>) -> RuntimeHostResult<()> {
    #[cfg(test)]
    if let Some(hold) = &shared.pack_admission_hold_for_test
        && !hold.await_release(|| shared.fatal.is_shutdown_requested())
    {
        return Ok(());
    }
    let result = shared
        .await_first_standard_pack_check()
        .and_then(|checked| {
            if checked {
                shared.check_pack_admission()
            } else {
                Ok(())
            }
        });
    if let Err(error) = &result {
        shared.fatal.mark(error.clone())?;
    }
    #[cfg(test)]
    if let Some(hold) = &shared.pack_admission_hold_for_test {
        hold.finished();
    }
    result
}

fn lease_sweep_loop(shared: Arc<HostShared>) -> RuntimeHostResult<()> {
    while !shared.fatal.is_shutdown_requested() {
        thread::sleep(LEASE_SWEEP_INTERVAL);
        if shared.fatal.is_shutdown_requested() {
            break;
        }
        // Workflow #458 fix rounds 1 and 2: every step of the tick stops the Runtime loudly on any
        // error it returns, whatever its severity, before the thread ends: the fatal mark refuses
        // a failure that is not fatal, and the sweep's thread used to end then with nothing
        // latched (no lease lapsed, no fence was handed on, the health read normal).
        let work = match shared.begin_continuation() {
            Ok(work) => work,
            Err(error) => {
                shared.fatal.mark(error.clone().into_fatal())?;
                return Err(error);
            }
        };
        let Some(_work) = work else {
            continue;
        };
        // Workflow #434 LAB-6S4a (0.12.63): the install drain's cancellation of the waiting
        // entries (Workflow #369 §5.2) went with the install transition; a stop cancels them at
        // the close (`cancel_all_queues_for_shutdown`).
        // Workflow #403: every new resource fence goes to a recovery ladder or a person before
        // the sweep's pump grants anything.
        if let Err(error) = shared.hand_resource_fences_to_ladders() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // #411 A38: a fence that waits for a person queues its periodic self-check when it is
        // due, on the host clock.
        if let Err(error) = shared.recheck_resource_fences() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // Workflow #489 AVAIL-1: an instance its device self-check made unavailable queues its
        // probe when one is due and its key is free (a recovery its ladder's cool-down held back
        // at the cool-down's end), and is brought to a person's attention once it lasted.
        if let Err(error) = shared.probe_unavailable_instances() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // Workflow #490 ENTRY-A: an entry-blocked instance's recovery its ladder's cool-down held
        // back is taken up when the cool-down ends.
        if let Err(error) = shared.take_up_entry_recoveries() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // SWITCH-ALERT (0.12.147): an instance whose switches before a run keep failing is brought
        // to a person's attention once its series lasted.
        if let Err(error) = shared.tell_failing_switches() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // PAUSE-EXPIRY (`pause_expiry.rs`): an instance pause whose deadline the Runtime's clock
        // has reached is lifted (one not yet `released` here, a `released` one on a claim of the
        // Runtime's own whose worker reconnects the instance). One instance's failure is contained
        // in the step, said and tried again after a rest; only a failure of the whole comes here.
        // Since 0.12.197 that claim first looks at the battle of a realtime takeover whose deadline
        // came (`realtime/at_deadline.rs`), before any other pause of its device ends.
        if let Err(error) = shared.expire_scheduling_pauses() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // A realtime takeover handed over (`realtime/run_out.rs`): the battles that run out under the
        // Runtime's own pause are looked at when their next look is due, on a claim of the Runtime's
        // own. One application's failure is contained in the step and said.
        if let Err(error) = shared.look_at_run_outs() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // Workflow #386 SR-4a3: the blackouts of every instance as the tick starts: direction ①
        // counts nothing made inside one, and the ladder claims that wait for a covered instance
        // are dropped before the sweep's pump could grant them.
        if let Err(error) = shared.sweep_blackout_silence() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // Workflow #387 D1c (§3.4): the bursts direction ① registered since the last tick are
        // admitted here, outside every write lock, before the sweep's pump grants anything.
        if let Err(error) = shared.admit_stability_bursts() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        if let Err(error) = shared.expire_due_leases() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // Workflow #437 G1 fix rounds 1 and 2: a member whose start preparation the device's hold
        // for another member's unconfirmed close refused has that preparation queued on a
        // self-check claim once the hold has ended, on a free device; its worker makes it, so the
        // sweep waits for no device step.
        if let Err(error) = shared.queue_members_after_device_hold() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // #411 A67-R: a capture frame store's budget that entered the floor since the last tick
        // (at an open or a frame's refresh) is recorded once.
        if let Err(error) = shared.record_frame_store_floor_entries() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // FOREIGN-WRITE fix round 1: the vendor output's warnings the device layer gave since the
        // last tick are recorded once each.
        if let Err(error) = shared.record_vendor_output_warnings() {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // Workflow #398 RD-2: the device links' timers (the settle wait, the restore retries and
        // the watch's restarts), on the host clock.
        if let Err(error) = device_link::tick(&shared) {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
        // IDLE-1: the idle check between policy cycles, so a planned wake comes on time. A
        // failure of one instance is contained to it; only the Runtime's own is returned.
        if let Err(error) = shared.check_idle_instances(true) {
            shared.fatal.mark(error.clone().into_fatal())?;
            return Err(error);
        }
    }
    Ok(())
}

fn artifact_store_error(operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::ArtifactStoreFailure,
        operation,
        RuntimeErrorCode::RuntimeHalted,
    )
}

fn publish_runtime_info(path: &Path, info: &RuntimeInfo) -> RuntimeHostResult<()> {
    let parent = path.parent().ok_or_else(|| {
        RuntimeHostError::fatal(
            HostCode::RuntimeInfoParentMissing,
            HostLocation::PublishRuntimeInfo,
            RuntimeErrorCode::RuntimeHalted,
        )
    })?;
    let temporary = parent.join(format!("{RUNTIME_INFO_FILE}.tmp-{}", std::process::id()));
    remove_temporary_runtime_info(&temporary)?;
    let encoded = serde_json::to_vec_pretty(info).map_err(|_| {
        RuntimeHostError::fatal(
            HostCode::RuntimeInfoEncodeFailed,
            HostLocation::PublishRuntimeInfo,
            RuntimeErrorCode::RuntimeHalted,
        )
    })?;
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::RuntimeInfoCreateFailed,
                HostLocation::PublishRuntimeInfo,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
    let write_result = file
        .write_all(&encoded)
        .and_then(|()| file.sync_all())
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::RuntimeInfoWriteFailed,
                HostLocation::PublishRuntimeInfo,
                RuntimeErrorCode::RuntimeHalted,
            )
        });
    drop(file);
    if let Err(error) = write_result {
        remove_temporary_runtime_info(&temporary)?;
        return Err(error);
    }
    if let Err(error) = fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        remove_temporary_runtime_info(&temporary)?;
        return Err(RuntimeHostError::fatal(
            HostCode::RuntimeInfoReplaceFailed,
            HostLocation::PublishRuntimeInfo,
            RuntimeErrorCode::RuntimeHalted,
        ));
    }
    if fs::rename(&temporary, path).is_err() {
        remove_temporary_runtime_info(&temporary)?;
        return Err(RuntimeHostError::fatal(
            HostCode::RuntimeInfoPublishFailed,
            HostLocation::PublishRuntimeInfo,
            RuntimeErrorCode::RuntimeHalted,
        ));
    }
    Ok(())
}

fn remove_temporary_runtime_info(path: &Path) -> RuntimeHostResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(RuntimeHostError::fatal(
            HostCode::RuntimeInfoTempRemoveFailed,
            HostLocation::PublishRuntimeInfo,
            RuntimeErrorCode::RuntimeHalted,
        )),
    }
}

fn runtime_identifier_error() -> RuntimeHostError {
    RuntimeHostError::fatal(
        SharedCode::RuntimeIdentifierIssueFailed,
        ContractLocation::RunContainedTask,
        RuntimeErrorCode::RuntimeHalted,
    )
}

const fn terminal_from_projected(event: &actingcommand_contract::ProjectedEvent) -> TerminalEvent {
    TerminalEvent {
        sequence: event.sequence,
        event_id: event.event_id,
    }
}

fn ledger_error(operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::fatal(
        RuntimeErrorCode::LedgerFailure,
        operation,
        RuntimeErrorCode::LedgerFailure,
    )
}

/// Workflow #422 LN-4, tests: the decision memory as its value records, by index key.
#[cfg(test)]
type ValueRecordsForTest = BTreeMap<String, crate::policy_control::PolicyValueRecord>;

/// Workflow #422 LN-4 (LEAN-L model §3.6; `contracts/ledger-observer.md` §11.6, §12 step 8): on
/// a start without the marker, the value records the index does not name yet, then the marker
/// with the seeding's report (`ledger_tagged_state_seeded`, the keys seeded). The decision
/// memory's records were written by the start's reconciliation, which found none recorded; any
/// left are written here. The monitor registry's are written here (Workflow #513 A3 retired the
/// agent dispatcher, whose live wake obligations were seeded here too). Later starts load and
/// never replay. A root's first start (`earlier_start` false: the ledger holds no
/// `runtime.started` or `runtime.takeover` before it) has no earlier epoch to seed and writes no
/// marker; the root's next start seeds what that epoch recorded.
fn seed_tagged_state(
    shared: &HostShared,
    policy: &mut PolicyHost,
    monitor_registry: &mut MonitorRegistry,
    earlier_start: bool,
) -> RuntimeHostResult<()> {
    shared.record_policy_values(policy)?;
    let through = shared
        .ledger
        .latest_sequence()
        .map_err(|_| ledger_error(HostLocation::RecoverPolicyControl))?;
    policy.mark_values_seeded(through)?;
    let seeded =
        policy.recorded_value_count() + monitor_registry.seed(&shared.ledger, &shared.events)?;
    if !earlier_start {
        return Ok(());
    }
    shared.append_lifecycle_observed(
        RuntimeLifecyclePhase::TaggedStateEnabled {
            outcome: Some(
                Outcome::new(actingcommand_ledger::LedgerCode::LedgerTaggedStateSeeded.code())
                    .count(seeded),
            ),
        },
        shared.events.system_links()?,
    )?;
    Ok(())
}

/// #411 A65 (R2): [`ledger_error`] of `operation` with the ledger's own failure as its outcome's
/// `caused_by` link: the ledger's code with the values the ledger attached and its operation
/// (`ledger_read_budget_exceeded` of `query_event_page`, for example). Incident 12-27
/// (`contracts/ledger-observer.md` §9.5): no append of the Runtime reaches it with
/// `writer_response_timeout` any more: an append waits until it is written, and fails only when the
/// writer gave up, was found stalled or ended, which stops the Runtime as before. Nor does a read
/// the running Runtime cannot go on without (`SettlementRead::Fatal` online, after a commit): it
/// waits as an append does (`GlobalLedger::waive_reply_limit_on_this_thread`).
fn ledger_error_caused_by(
    operation: impl Into<Location>,
    error: &actingcommand_ledger::GlobalLedgerError,
) -> RuntimeHostError {
    ledger_error(operation).with_caused_by(ledger_cause(error))
}

/// #411 A65 (R2): the ledger's own failure as an outcome's `caused_by` link: the ledger's code
/// with the values the ledger attached and its operation.
pub(crate) fn ledger_cause(error: &actingcommand_ledger::GlobalLedgerError) -> Outcome {
    let cause = error
        .outcome_values()
        .cloned()
        .unwrap_or_else(|| Outcome::relayed(error.code()));
    match Location::relayed(error.operation()) {
        Some(location) if cause.value("operation").is_none() => cause.operation(location),
        _ => cause,
    }
}

/// #411 A51 (R3): the ledger codes of a read the writer did not answer in time
/// (`writer_response_timeout`) or stopped at its work budget (`ledger_read_budget_exceeded`).
/// Neither is a ledger failure: the Runtime goes on, and the read's caller reads again at its
/// next tick or request.
const UNANSWERED_LEDGER_READS: [actingcommand_ledger::LedgerCode; 2] = [
    actingcommand_ledger::LedgerCode::WriterResponseTimeout,
    actingcommand_ledger::LedgerCode::LedgerReadBudgetExceeded,
];

/// #411 A51 (R3): a failed ledger read of `operation`. A read the writer did not answer in
/// time, or stopped at its budget, is relayed as a request error (`runtime_unavailable`), as
/// the frame cleaner relays one (Workflow #383 AO-1, `contracts/ledger-observer.md` §9.5); any
/// other read failure stays the fatal `ledger_failure` of `operation`.
pub(crate) fn ledger_read_error(
    error: &actingcommand_ledger::GlobalLedgerError,
    operation: impl Into<Location>,
) -> RuntimeHostError {
    if !error.is_fatal()
        && UNANSWERED_LEDGER_READS
            .iter()
            .any(|code| code.as_str() == error.code())
    {
        let operation: Location = operation.into();
        RuntimeHostError::relayed_request(
            error.code(),
            operation.as_str(),
            RuntimeErrorCode::RuntimeUnavailable,
        )
    } else {
        ledger_error(operation)
    }
}

/// #411 A51 (R3): [`ledger_read_error`] as a request's failure: only a fatal one poisons the
/// Runtime; the request is answered `failed` with the read's code otherwise.
fn ledger_read_failure(
    error: &actingcommand_ledger::GlobalLedgerError,
    operation: impl Into<Location>,
) -> RequestFailure {
    request_failure(ledger_read_error(error, operation))
}

/// #411 A51 (R3): a request's failure of `error`: only a fatal one poisons the Runtime.
fn request_failure(error: RuntimeHostError) -> RequestFailure {
    if error.is_fatal() {
        RequestFailure::poison_without_terminal(error)
    } else {
        RequestFailure::request(error, RuntimeReceiptState::Failed, None)
    }
}

/// #411 A51 (R3): whether `error` relays a ledger read the writer did not answer in time, or
/// stopped at its budget ([`ledger_read_error`]); the background step that read it runs again
/// at its next tick.
fn unanswered_ledger_read(error: &RuntimeHostError) -> bool {
    !error.is_fatal()
        && UNANSWERED_LEDGER_READS
            .iter()
            .any(|code| code.as_str() == error.code())
}

/// #419 LN-WS-F (R1): a failed ledger read of `operation` on a Runtime path that fails only its own
/// unit of work (a request, or one step of a tick) when the writer does not answer the read: a
/// read the writer did not answer in time, or stopped at its budget, is relayed as a request error
/// with the ledger's code ([`ledger_read_error`]); any other read failure stays the fatal failure
/// `fatal` gives, with the ledger's own failure as its `caused_by` link (#411 A65).
pub(crate) fn tolerant_ledger_read_error(
    error: &actingcommand_ledger::GlobalLedgerError,
    operation: impl Into<Location>,
    fatal: impl FnOnce() -> RuntimeHostError,
) -> RuntimeHostError {
    let read = ledger_read_error(error, operation);
    if read.is_fatal() {
        fatal().with_caused_by(ledger_cause(error))
    } else {
        read
    }
}

/// #419 LN-WS-F (R1): a request's failure of `error` from a Runtime read that fails only the
/// request when the writer does not answer it ([`unanswered_ledger_read`]): such a read is
/// answered `failed` with the ledger's code; any other failure poisons the Runtime, as before.
fn unanswered_or_poison(error: RuntimeHostError) -> RequestFailure {
    if unanswered_ledger_read(&error) {
        RequestFailure::request(error, RuntimeReceiptState::Failed, None)
    } else {
        RequestFailure::poison_without_terminal(error)
    }
}

/// #419 LN-WS-F, tests: a hook a test installs on its thread around one Runtime read: called right
/// before the read, and what it returns is dropped once the read has returned (a test arms the
/// writer's read hold in it, so the read waits out its reply limit, and the hold is released
/// before anything else is sent to the writer).
#[cfg(test)]
pub(crate) type AroundReadForTest =
    std::cell::RefCell<Option<Box<dyn FnOnce() -> Box<dyn std::any::Any>>>>;

/// #419 LN-WS-F, tests: runs the hook installed in `hook` on this thread, once; what it returns
/// lives until the caller drops it.
#[cfg(test)]
pub(crate) fn around_read_for_test(
    hook: &'static std::thread::LocalKey<AroundReadForTest>,
) -> Option<Box<dyn std::any::Any>> {
    hook.with(|around| around.borrow_mut().take())
        .map(|around| around())
}

#[cfg(test)]
thread_local! {
    /// Incident 12-27, tests: the hook in the next start on this thread right after its recovery and
    /// its start records, before it configures itself (`RuntimeHost::start_with_provider`).
    pub(crate) static AROUND_START_CONFIGURE: AroundReadForTest =
        const { std::cell::RefCell::new(None) };
}

/// Workflow #378 A6a (model section 7.4, N1): `code` (`ledger_opened` or, as a note link of a
/// failed open, `ledger_open_measured`) with the phases of a ledger open and its deadline. LN-8
/// (#422): the writer open's phases are `meta_ms`, `tail_ms`, `index_ms` and `import_ms`, and
/// `event_count` the records its tail authenticated; `sql_read_ms`, `verify_ms` and `restore_ms`
/// are the phases of `ledger-maintenance verify --full`'s complete read, 0 for the writer open.
/// #422 LN-VERIFY: `verify` without flags has the writer open's `meta_ms` and `tail_ms`.
pub(crate) fn ledger_open_outcome(
    code: HostCode,
    timing: &actingcommand_ledger::LedgerOpenTiming,
    timeout_ms: u64,
) -> Outcome {
    let outcome = Outcome::new(code)
        .event_count(timing.events)
        .artifact_count(timing.artifacts)
        .artifact_bytes(timing.artifact_bytes)
        .worker_count(timing.workers)
        .sql_read_ms(timing.sql_read_ms)
        .verify_ms(timing.verify_ms)
        .material_ms(timing.material_ms)
        .restore_ms(timing.restore_ms)
        .meta_ms(timing.meta_ms)
        .tail_ms(timing.tail_ms)
        .index_ms(timing.index_ms)
        .import_ms(timing.import_ms)
        .timeout_ms(timeout_ms);
    // #422 LN-7c R (ledger-observer.md §11.7): the open's one warning about the derived frame
    // index, as a `note` link; the index never fails the open.
    match timing.frame_refs {
        Some(note) => outcome.link(
            actingcommand_contract::outcome::CauseRelation::Note,
            note.outcome(),
        ),
        None => outcome,
    }
}

/// The measured time of a ledger open: the sum of every phase it reports.
pub(crate) fn ledger_open_elapsed_ms(timing: &actingcommand_ledger::LedgerOpenTiming) -> u64 {
    [
        timing.sql_read_ms,
        timing.verify_ms,
        timing.material_ms,
        timing.restore_ms,
        timing.meta_ms,
        timing.tail_ms,
        timing.index_ms,
        timing.import_ms,
    ]
    .into_iter()
    .fold(0, u64::saturating_add)
}

/// P0-LO: `ledger_open_slow` (warning) when the open's measured time, the sum of the phases
/// [`actingcommand_ledger::LedgerOpenTiming`] reports, exceeds `timeout_ms` × `ratio_milli` /
/// 1000; `None` otherwise.
pub(crate) fn ledger_open_slow_outcome(
    timing: &actingcommand_ledger::LedgerOpenTiming,
    timeout_ms: u64,
    ratio_milli: u64,
) -> Option<Outcome> {
    let elapsed_ms = ledger_open_elapsed_ms(timing);
    let warn_ms = timeout_ms.saturating_mul(ratio_milli) / 1000;
    (elapsed_ms > warn_ms).then(|| {
        Outcome::new(HostCode::LedgerOpenSlow)
            .elapsed_ms(elapsed_ms)
            .timeout_ms(timeout_ms)
            .event_count(timing.events)
    })
}

/// P0-LO: the maintenance limits of the start's ledger open, whose deadline is
/// `ledger_observer.open_timeout_ms` (in whole seconds, rounded up, as the limits count it); the
/// other limits keep their defaults. #285 S2: and of `unlock-owner`'s, which opens as a start does.
fn ledger_open_limits(
    section: &actingcommand_runtime_config::LedgerObserverConfig,
) -> actingcommand_runtime_database::MaintenanceLimits {
    actingcommand_runtime_database::MaintenanceLimits {
        timeout_seconds: section.open_timeout_ms.div_ceil(1000),
        ..actingcommand_runtime_database::MaintenanceLimits::default()
    }
}

/// Workflow #390 DISC-1: the `startup_discovery` section the provider startup reads once (the
/// defaults file's for a host started without actingd's manifest), before any instruction value
/// is restored.
fn startup_discovery_config(
    config: &RuntimeHostConfig,
) -> RuntimeHostResult<actingcommand_runtime_config::StartupDiscoveryConfig> {
    let refused = |failure: actingcommand_runtime_config::ConfigFailure| {
        RuntimeHostError::fatal(
            failure.failure_code(),
            crate::codes::ConfigHostLocation::ReadRuntimeConfig,
            RuntimeErrorCode::RuntimeHalted,
        )
        .with_outcome_values(|outcome| failure.with_values(outcome))
    };
    match &config.config_manifest {
        Some(manifest) => actingcommand_runtime_config::EffectiveConfig::from_manifest(manifest)
            .map_err(refused)?,
        None => actingcommand_runtime_config::EffectiveConfig::default(),
    }
    .startup_discovery()
    .map_err(refused)
}

/// Workflow #386 SR-2b-1: the `scheduling.rerun` values the start's reconciliation decides the
/// `condition` of a run settled from its terminal by: actingd's manifest (the defaults file's
/// values for a host started without one). The start restores the values set while the Runtime
/// ran only after its policy recovery (`start_runtime_config`), so this reconciliation reads the
/// manifest's.
fn startup_rerun_condition_rule(
    config_manifest: Option<&RuntimeConfigManifest>,
) -> RuntimeHostResult<crate::policy_control::ConditionRule> {
    let refused = |failure: actingcommand_runtime_config::ConfigFailure| {
        RuntimeHostError::fatal(
            failure.failure_code(),
            crate::codes::ConfigHostLocation::ReadRuntimeConfig,
            RuntimeErrorCode::RuntimeHalted,
        )
        .with_outcome_values(|outcome| failure.with_values(outcome))
    };
    let scheduling = match config_manifest {
        Some(manifest) => actingcommand_runtime_config::EffectiveConfig::from_manifest(manifest)
            .map_err(refused)?,
        None => actingcommand_runtime_config::EffectiveConfig::default(),
    }
    .scheduling()
    .map_err(refused)?;
    Ok(crate::policy_control::ConditionRule::from_config(
        &scheduling.rerun,
    ))
}

/// Workflow #383 AO-1 (`contracts/ledger-observer.md` §15): the `ledger_observer` section in
/// effect (the defaults file's values for a host started without actingd's manifest), read and
/// checked whole once at start, before the ledger opens.
fn ledger_observer_section(
    config: &RuntimeHostConfig,
) -> RuntimeHostResult<actingcommand_runtime_config::LedgerObserverConfig> {
    let refused = |failure: actingcommand_runtime_config::ConfigFailure| {
        RuntimeHostError::fatal(
            failure.failure_code(),
            crate::codes::ConfigHostLocation::RecordRuntimeConfig,
            RuntimeErrorCode::RuntimeHalted,
        )
        .with_outcome_values(|outcome| failure.with_values(outcome))
    };
    let effective = match &config.config_manifest {
        Some(manifest) => actingcommand_runtime_config::EffectiveConfig::from_manifest(manifest)
            .map_err(refused)?,
        None => actingcommand_runtime_config::EffectiveConfig::default(),
    };
    effective.ledger_observer().map_err(refused)
}

/// #422 LN-7c V (`rd-1026/ln7c/final-query.md` §7 row V): what `ledger-maintenance verify
/// --frame-query` runs the frame cleaner's statements with, as this host would: its dedup switches,
/// `frame_retention_evidence_max_age_days`, `ledger_observer.frame_query_chunk_frames` and
/// `ledger_observer.read_check_vm_steps` in effect (the defaults file's values without actingd's
/// manifest), at its clock's time.
fn frame_query_check(
    config: &RuntimeHostConfig,
) -> RuntimeHostResult<actingcommand_ledger::FrameQueryCheckSettings> {
    let refused = |failure: actingcommand_runtime_config::ConfigFailure| {
        RuntimeHostError::fatal(
            failure.failure_code(),
            crate::codes::ConfigHostLocation::ReadRuntimeConfig,
            RuntimeErrorCode::RuntimeHalted,
        )
        .with_outcome_values(|outcome| failure.with_values(outcome))
    };
    let effective = match &config.config_manifest {
        Some(manifest) => actingcommand_runtime_config::EffectiveConfig::from_manifest(manifest)
            .map_err(refused)?,
        None => actingcommand_runtime_config::EffectiveConfig::default(),
    };
    let section = effective.ledger_observer().map_err(refused)?;
    Ok(actingcommand_ledger::FrameQueryCheckSettings {
        now_unix_ms: config.clock.sample()?.unix_ms,
        switches: actingcommand_ledger::FrameRetentionSwitches {
            dedup_error: config.frame_retention_dedup_error,
            dedup_lab: config.frame_retention_dedup_lab,
        },
        evidence_max_age_days: effective
            .frame_retention_evidence_max_age_days()
            .map_err(refused)?,
        chunk_frames: usize::try_from(section.frame_query_chunk_frames).unwrap_or(usize::MAX),
        check_vm_steps: u32::try_from(section.read_check_vm_steps).unwrap_or(u32::MAX),
    })
}

/// Since 0.12.205 (`contracts/ledger-observer.md` §15): what the ledger's background check of a table
/// may use, from `ledger_observer.scrub_table_check_*` in effect.
pub(crate) fn table_check_limits(
    section: &actingcommand_runtime_config::LedgerObserverConfig,
) -> actingcommand_ledger::LedgerTableCheckLimits {
    actingcommand_ledger::LedgerTableCheckLimits {
        bytes_per_second: section.scrub_table_check_bytes_per_second,
        burst_bytes: section.scrub_table_check_burst_bytes,
        memory_yield_milli: section.scrub_table_check_memory_yield_milli,
        memory_yield_min_bytes: section.scrub_table_check_memory_yield_min_bytes,
        memory_yield_max_bytes: section.scrub_table_check_memory_yield_max_bytes,
        memory_resume_milli: section.scrub_table_check_memory_resume_milli,
    }
}

/// Workflow #383 AO-1 (`contracts/ledger-observer.md` §9.3): where a dump goes that the state root does
/// not take, `%LOCALAPPDATA%\ActingCommand\ledger-dumps`; none without the variable. Workflow #285 R1:
/// the reclaim plan looks there too.
pub(crate) fn ledger_dump_fallback_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|local| {
        PathBuf::from(local)
            .join("ActingCommand")
            .join("ledger-dumps")
    })
}

/// Workflow #383 AO-1 (`contracts/ledger-observer.md` §9.1-§9.3, §15): the writer's failure
/// plan from the `ledger_observer` section in effect: its write policy, its dump file in the
/// state root and in `%LOCALAPPDATA%\ActingCommand\ledger-dumps` when the variable is set, and
/// the sink that stops the Runtime. Workflow #285: `failure_plan` of `tools/ledger-stress` hands
/// its writer the same values; change it with this one (its gate `same_plan` compares the two).
fn ledger_failure_plan(
    config: &RuntimeHostConfig,
    section: &actingcommand_runtime_config::LedgerObserverConfig,
    owner_epoch: actingcommand_contract::OwnerEpoch,
    started_at_unix_ms: u64,
) -> RuntimeHostResult<actingcommand_ledger::LedgerFailurePlan> {
    let policy = actingcommand_ledger::LedgerWritePolicy::new(
        section.write_attempts,
        section.write_retry_backoff_ms.clone(),
        section.flush_attempt_stall_ms,
        section.health_probe_interval_ms,
        section.dump_max_bytes,
    )
    .map_err(|error| {
        RuntimeHostError::relayed_fatal(
            error.code(),
            error.operation(),
            RuntimeErrorCode::LedgerFailure,
        )
    })?;
    let state_root = config.state_root.canonicalize().map_err(|_| {
        RuntimeHostError::fatal(
            SharedCode::StateRootInspectFailed,
            HostLocation::SelectRuntimeStorage,
            RuntimeErrorCode::LedgerFailure,
        )
    })?;
    let fallback_dir = ledger_dump_fallback_dir();
    let mut plan = actingcommand_ledger::LedgerFailurePlan::new(
        policy,
        &state_root,
        fallback_dir.as_deref(),
        owner_epoch,
        started_at_unix_ms,
    );
    if let Some(commit) = &config.runtime_commit {
        plan = plan.with_runtime_commit(commit.clone());
    }
    if let Some(sink) = &config.ledger_failure_sink {
        plan = plan.with_sink(Arc::clone(sink));
    }
    // #422 LN-7c O: an open that reads every owner record of the history, which no deadline
    // holds, says so in the daemon's log as it starts and again as it goes on.
    plan = plan.with_owner_read_report(Arc::new(
        |read: &actingcommand_ledger::LedgerOwnerReadLine| {
            println!("actingd ledger_open {}", read.line());
        },
    ));
    // #411 A51: a read on the writer stops at its budget, and the close waits at most its bound
    // (`ledger_observer.read_budget_ms`, `close_timeout_ms`); both on the plan's clock.
    plan = plan
        .with_read_budget(Duration::from_millis(section.read_budget_ms))
        .with_close_timeout(Duration::from_millis(section.close_timeout_ms))
        // LN-5 (#422, LEAN-L §3.7): the rows of one page of a history read; a value the ledger
        // does not take is refused when it opens (`invalid_ledger_config`).
        .with_history_page_rows(usize::try_from(section.history_page_rows).unwrap_or(usize::MAX))
        // LN-8 (#422, LEAN-L §3.2 step 2): the newest records the open authenticates.
        .with_open_verify_tail_records(
            usize::try_from(section.open_verify_tail_records).unwrap_or(usize::MAX),
        )
        // #422 LN-WS (R1, R2): how often a request's read looks at its budget inside a statement,
        // and the span of a view page's history statement; a value the ledger does not take is
        // refused when it opens (`invalid_ledger_config`).
        .with_read_check_vm_steps(u32::try_from(section.read_check_vm_steps).unwrap_or(u32::MAX))
        .with_history_scan_rows(usize::try_from(section.history_scan_rows).unwrap_or(usize::MAX));
    #[cfg(test)]
    if let Some((budget, clock)) = &config.ledger_read_budget_for_test {
        plan = plan.with_read_budget(*budget).with_clock(Arc::clone(clock));
    }
    // LN-9 (#422, LEAN-L §6, Alice's ruling 57): the paced background scrub of the whole chain;
    // a value the ledger does not take is refused when it opens (`invalid_ledger_config`).
    // Since 0.12.193 (the production stop of 2026-12-27): its whole-file check has an interval of
    // its own, and the writer's log is copied back in the background, never by a commit.
    let refused = |error: actingcommand_ledger::GlobalLedgerError| {
        RuntimeHostError::relayed_fatal(
            error.code(),
            error.operation(),
            RuntimeErrorCode::LedgerFailure,
        )
    };
    let wal = actingcommand_ledger::LedgerWalPolicy::new(
        section.wal_checkpoint_interval_ms,
        section.wal_limit_bytes,
        section.wal_over_limit_ms,
    )
    // Since 0.12.200: the log's limit while the whole-file check reads a table.
    .and_then(|wal| wal.with_check_limit_bytes(section.scrub_whole_file_check_wal_limit_bytes))
    .map_err(refused)?
    // Since 0.12.205: over how long its growth is measured, for the estimate before each table; 0,
    // the default, is neither.
    .with_growth_window_ms(section.scrub_table_check_estimate_window_ms);
    #[cfg(test)]
    let wal = match &config.ledger_wal_clock_for_test {
        Some(clock) => wal.with_clock(Arc::clone(clock)),
        None => wal,
    };
    let scrub = actingcommand_ledger::LedgerScrubPolicy::new(
        section.scrub_rows_per_second,
        usize::try_from(section.scrub_chunk_rows).unwrap_or(usize::MAX),
        section.scrub_pass_interval_ms,
    )
    .and_then(|scrub| {
        scrub.with_whole_file_check_interval_ms(section.scrub_whole_file_check_interval_ms)
    })
    // Since 0.12.205: what the check of a table may use, and after how many deferrals of one table
    // in a row that is said.
    .and_then(|scrub| scrub.with_table_check_limits(table_check_limits(section)))
    .and_then(|scrub| scrub.with_deferrals_warn(section.scrub_table_check_deferrals_warn))
    .map_err(refused)?
    .with_wal_checkpoint(wal)
    // Since 0.12.196: the scrub goes on over a restart where it stood, and says a round that is
    // missing for too long.
    .with_progress(
        actingcommand_ledger::LedgerScrubProgressPolicy::new(
            section.scrub_progress_interval_ms,
            section.scrub_overdue_days,
        )
        .map_err(refused)?,
    );
    #[cfg(test)]
    let scrub = match &config.ledger_scrub_clock_for_test {
        Some(clock) => scrub.with_clock(Arc::clone(clock)),
        None => scrub,
    };
    plan = plan.with_scrub(scrub);
    // #422 LN-TUNE: how long a caller waits for one writer reply
    // (`ledger_observer.writer_reply_timeout_ms`); a test may wait less.
    plan = plan.with_reply_timeout(Duration::from_millis(section.writer_reply_timeout_ms));
    if let Some(timeout) = config.ledger_reply_timeout {
        plan = plan.with_reply_timeout(timeout);
    }
    // Workflow #383 AO-2 (`contracts/ledger-observer.md` §7, §8, §11, §15): the capture queue's
    // budget, tiers and batches and the index's keys; the writer checks them when it opens.
    Ok(
        plan.with_capture_policy(actingcommand_ledger::LedgerCapturePolicy {
            buffer_bytes: section.buffer_bytes,
            buffer_records: section.buffer_records,
            ratios: actingcommand_ledger::WatermarkRatios {
                tier1: section.tiers.tier1_ratio,
                tier2: section.tiers.tier2_ratio,
                tier3: section.tiers.tier3_ratio,
                hysteresis: section.tiers.hysteresis_ratio,
            },
            spill_batch_bytes: section.spill_batch_bytes,
            flush_batch_records: section.flush_batch_records,
            flush_batch_records_busy: section.flush_batch_records_busy,
            request_index_records: section.request_index_records,
            workbench_patterns: section.tag_workbench_patterns.clone(),
        }),
    )
}

fn lock_poison_error(operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::RuntimeStatePoisoned,
        operation,
        RuntimeErrorCode::RuntimeHalted,
    )
}

fn lock<'a, T>(
    mutex: &'a Mutex<T>,
    operation: impl Into<Location>,
) -> RuntimeHostResult<MutexGuard<'a, T>> {
    let operation: Location = operation.into();
    mutex.lock().map_err(|_| lock_poison_error(operation))
}

fn audit_endpoint(endpoint: &str) -> AuditInput {
    if endpoint.is_empty() {
        AuditInput::new()
    } else {
        AuditInput::new().with_device_endpoint(endpoint)
    }
}

const fn scheduled_request_transport_origin(
    provenance: ExecutionBackendProvenance,
) -> (EventActor, EventSource) {
    match provenance {
        ExecutionBackendProvenance::PhysicalDevice => (EventActor::Agent, EventSource::Adapter),
        ExecutionBackendProvenance::FixtureSimulation => (EventActor::Lab, EventSource::Lab),
    }
}

fn audit_path(path: &Path) -> AuditInput {
    AuditInput::new().with_machine_path(path.to_string_lossy())
}

fn join_runtime_thread(
    thread: Option<JoinHandle<RuntimeHostResult<()>>>,
    operation: impl Into<Location>,
) -> RuntimeHostResult<()> {
    let operation: Location = operation.into();
    let Some(thread) = thread else {
        return Ok(());
    };
    thread.join().map_err(|_| {
        RuntimeHostError::fatal(
            HostCode::RuntimeThreadPanicked,
            operation,
            RuntimeErrorCode::RuntimeHalted,
        )
    })?
}
