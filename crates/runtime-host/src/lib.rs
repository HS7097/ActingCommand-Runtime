// SPDX-License-Identifier: AGPL-3.0-only

//! Resident Runtime ownership, local IPC, lease-gated DeviceProxy, and lifecycle control.
//!
//! The UI and other clients do not own this process. They communicate through the typed
//! loopback API, and upstream/device implementations stay behind the backend-provider boundary.

#![forbid(unsafe_code)]

// Workflow #513 A3 (0.12.137): the agent dispatcher (`agent_dispatcher.rs`) is retired; the
// ledger's `agent.*` records it wrote stay readable as history.
// Workflow #432 AGT-1a: the message to a registered channel and its body, pure; AGT-2 adds the
// rules and the guards of the automatic wakes.
#[allow(
    dead_code,
    reason = "the worker reads what it needs; the refusals' and the bound's other fields serve the tests"
)]
mod agent_wake;
// UPD-1: the instance fact `health.application.update_required` and the gate it holds.
mod application_update;
mod approval;
mod catalog_plan;
pub mod codes;
// Workflow #429 R-7a2: the host's side of the one order of the control gates (R-7a §2.6).
mod control_gates;
mod display_calibration;
// Workflow #392 DA-4b-D (Alice's ruling 69): the declared safe areas, read from their directory.
mod display_safe_area;
mod emulator_control;
// Workflow #490 ENTRY-A: the scheduling gate of an instance a run's entry failure blocked.
mod entry_block;
mod error;
mod events;
mod fact_refresh;
// Workflow #384 D2-S5: the fact refresh's transition recorder.
mod fact_refresh_transitions;
mod fact_store;
mod failure_identity;
// #503 PACE: a pair whose scheduled runs keep failing waits between its dispatches.
mod failure_pacing;
// Workflow #455 RR3: what an instance's stored records still need, computed before each
// evaluation, pure.
mod goal_needs;
// Workflow #455 RR4b-1: the goal page in pages, its rows and its cut, pure.
mod goal_page;
// Workflow #455 RR4b-2 with RR4b-L: the goal page's parts `needs`, `items` and `lines`, pure.
mod goal_page_needs;
// Workflow #455 RR2: the instance fact `session.goal_records`, a records entry's stored records,
// read and composed, pure.
mod goal_records;
// Workflow #463 V3: what the goal page's two requests decide, pure.
mod goals;
mod host;
// IDLE-1 (Alice's ruling 41): the idle planner, pure.
mod idle_action;
mod ipc;
mod ledger_maintenance;
// MAINT-HOLD: the instance fact `health.application.maintenance` and the deferral it gives.
mod maintenance;
mod monitor;
pub use ledger_maintenance::{
    LedgerArchivePlanReceipt, LedgerMaintenanceFailure, LedgerMaintenanceOperation,
    LedgerMaintenanceReceipt, LedgerMaintenanceRequest, LedgerMaintenanceRestoredMaterial,
    LedgerUsageReceipt,
    reclaim::build::{
        LEDGER_RECLAIM_BUILD_FILE, LEDGER_RECLAIM_BUILD_SCHEMA, LEDGER_RECLAIM_WRITTEN_FILE,
        LEDGER_RECLAIM_WRITTEN_SCHEMA, LedgerReclaimBuildReceipt, LedgerReclaimBuildRecord,
        LedgerReclaimBuildRequest, LedgerReclaimBuildSource, LedgerReclaimRoot,
    },
    reclaim::place::{
        LedgerReclaimPlaceReceipt, LedgerReclaimSwapRequest, LedgerReclaimUndoRequest,
    },
    reclaim::restore::{LedgerReclaimRestoreReceipt, LedgerReclaimRestoreRequest},
    reclaim::{LedgerReclaimPlanReceipt, LedgerReclaimPlanRequest},
    structure::LedgerStructureReceipt,
};
// The reclaim commands of `ledger-maintenance`: how far they are, what of a plan goes now, how a
// comparison came out, and a record that keeps a swap from being undone.
pub use actingcommand_ledger::{
    LedgerReclaimComparison, LedgerReclaimJudged, LedgerReclaimLoss, LedgerReclaimPass,
    LedgerReclaimProgress, LedgerReclaimStartLine,
};
// `ledger-maintenance verify --structure`: how far the check is, and what it found.
pub use actingcommand_runtime_database::{
    StructureDamage as LedgerStructureDamage, StructureProgress as LedgerStructureProgress,
};
mod owner;
pub use owner::PriorOwnerReleasedByExit;
mod owner_unlock;
pub use owner_unlock::{OwnerUnlockFailure, OwnerUnlockReceipt};
mod pack_admission;
pub use pack_admission::pack_admission_notes;
// Workflow #429 R-8: a task package switched on or off for one instance (`session.pack.schedule`).
mod pack_schedule;
mod performance;
mod performance_control;
// #479 PERSON: the instance fact `health.application.person_required` and the hold it gives.
mod person_required;
mod planning;
mod policy_control;
mod policy_host;
// #455 P2: the reading of a pool read from rows of a list, computed before each evaluation.
mod pool_list_rows;
mod procedure_manifest;
mod project_interface;
mod proposal;
mod provider;
mod provider_startup;
// Workflow #384 D2-S2.
mod recognition_binding;
mod recovery_read;
mod recovery_timing;
// Workflow #411 B15 R4: the host's side of declared remedies.
mod remedy;
// Workflow #411 B15 R6: the write rule of an instance's remedy choices.
mod remedy_choices;
// Workflow #411 B15 R7: what `actingd check-config` notes about declared remedies.
pub use remedy::{
    RemedyChoiceList, RemedyDeclarationNote, RemedyDeclarationNotes, remedy_declaration_notes,
    remedy_declaration_notes_compiled,
};
// Workflow #384 D2-S3.
mod resource_adjustment;
// Workflow #522 BOOK-B2: what a run's end books on its instance's resource book.
mod resource_booking;
// Workflow #522 BOOK-B4b-4b: whether a key's row may stand for the runs before it.
mod book_covering;
// Workflow #522 BOOK-B4b-1: which packages' bookings a real reading has matched, in memory only.
mod book_proof;
// Workflow #429 R-12: the routine summary's health statistics of this owner epoch (memory only).
mod routine_summary;
// SCH-M ED-2: the instance store record `health.run_duration` (the run-duration samples).
mod run_duration;
// Workflow #386 SR-6b, MCP-19a: the latest evaluation's not-run explanation, memory only.
mod schedule_explanation;
// Workflow #453 S12: `actingd claim-state-root`, the hand-over of a state root to an installation.
mod state_root_claim;
// Workflow #453 S11: the state root's record of the installation that claimed it.
mod state_root_installation;
pub use state_root_installation::{
    HandedIdentity, HandedRecord, STATE_ROOT_INSTALLATION_FACT_KEY, StateRootHandOver,
    StateRootInstallation, check_state_root_installation, installation_root_at,
    installation_root_of_config,
};
// Workflow #285 (since 0.12.205): what a retention profile would mean for what is stored, pure.
#[allow(
    dead_code,
    reason = "the read face that answers it is a later slice; until then its tests are its callers"
)]
mod storage_preview;
mod strategy;
mod suspension_lift;
// Since 0.12.205 judged against the generation the Runtime uses
// (`host::standard_pack_schedule_in_use`) and read within its deadline (`suspension_report::reads`).
mod suspension_report;
// Workflow #422 LN-4: whether a start loads the tagged state or seeds it once.
mod tagged_state;
mod time;
// Workflow #406 T12: the landing history of single-region presses (memory only).
mod touch_history;

#[cfg(feature = "test-observation")]
#[doc(hidden)]
pub mod test_observation;

pub use strategy::StrategicPlanPreparation;
pub use time::{RuntimeClock, RuntimeClockSample, SystemRuntimeClock};

pub use actingcommand_scheduler::SchedulerConfig;
// Workflow #383 AO-1: actingd's side of the ledger's write path (`contracts/ledger-observer.md`
// §9.2 step 4).
pub use actingcommand_ledger::LedgerFailureSink;
pub use catalog_plan::{
    CatalogApprovalPlan, CatalogTransitionPlan, CatalogTransitionPlanKind, CatalogTransitionRequest,
};
pub use codes::{HostCode, HostLocation};
pub use emulator_control::admit_emulator_capabilities;
pub use error::*;
pub use fact_refresh_transitions::FactRefreshTransition;
pub use host::*;
pub use performance::{PerformanceMonitorConfig, PipelinePerformanceSignal};
// Workflow #385 P-m: how the GPU's engines make one utilisation (`PerformanceMonitorConfig`).
pub use actingcommand_host_metrics::GpuAggregate;
pub use performance_control::{
    InstanceArbitrationRank, PerformanceControlConfig, PerformanceControlDirective,
    PerformanceControlObservation, PerformanceControlWorkload,
};
pub use planning::MaintenanceLedgerQuery;
pub use policy_control::PolicyExecutionInput;
pub use policy_host::{
    CatalogGeneration, CatalogPreview, CatalogPreviewPhases, CatalogPreviewRequest,
    ClockSlotPreviewCost, PolicyAdmissionContext, PolicyCadence, PolicyCycle, PolicyCycleStretches,
    PolicyDispatchAdmission, PolicyEvaluationCost, PolicyEvaluationExecution,
    PolicyEvaluationMeasurement, PolicyRecomputeDirective, PolicyRecomputeKind,
    PolicyRecomputeReason, PolicyRunContext, PolicyTrigger, SetupCall, SetupCallTimes,
    preview_policy_catalog_transition,
};
pub use procedure_manifest::{ProcedureBinding, ProcedureManifest};
pub use provider::*;
pub use provider_startup::ProviderStartup;
pub use recognition_binding::{
    missing_fact_readers, recognition_binding_ignored, recognition_binding_invalid,
    recognition_binding_key_conflict, recognition_binding_qualification,
};
pub use suspension_report::{
    ComposedSuspensionReportRequest, SuspendedReadBudget, SuspensionReportError,
    SuspensionReportRequest, composed_suspension_report, composed_suspension_report_within,
    suspension_report, suspension_report_within,
};

#[cfg(test)]
mod tests;
