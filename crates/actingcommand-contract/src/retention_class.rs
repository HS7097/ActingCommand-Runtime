// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285, the metering step (since 0.12.205): what each event type's records are to the
//! retention profiles, so that what the ledger takes can be counted by class and a profile's look-back
//! previewed. Nothing is removed by it, and no record carries its class: a count is kept by event
//! type, so a type may change its class without anything being counted again.
//!
//! A class is given by the type alone, which cannot tell a settled purchase from any other press or a
//! current setting from the one it replaced. So a type is in [`RetentionClass::NotByTier`] as soon as
//! one of its records can be what the design keeps from every profile: the state in effect and what a
//! start rebuilds it from, pauses and budgets, what a repeated request or an unsettled operation is
//! recognised by, gaps and recovery boundaries, the evidence of what was spent, and what says that a
//! preserved file may be kept or removed.
//!
//! Some types are in a profile's class by decision although a few of their records must outlast any
//! look-back. Whatever removes records one day has to hold those back one by one: the terminal of each
//! scheduled pair's latest completed run (`task.completed`; a start is refused without it), the latest
//! `fact.published` or `fact.invalidated` of each key, the newest complete set of
//! `runtime.fact_snapshot` (a start rebuilds the fact table from it), and every record of a run that is
//! not settled, whose look-back has not begun.

use crate::EventType;

/// What a record is to a retention profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RetentionClass {
    /// What was asked for and how it ended.
    Summary,
    /// How it went, step by step.
    Steps,
    /// Single frames, repeated observations and performance samples.
    Observations,
    /// A record of one of the three classes above at Warning or higher.
    KeyEvidence,
    /// No profile alone decides about these.
    NotByTier,
}

impl RetentionClass {
    /// The class of the records of `event_type` at Warning or higher, or below it: the two things a
    /// count is kept by.
    pub const fn of(event_type: EventType, warning_or_higher: bool) -> Self {
        match class_of_type(event_type) {
            Self::NotByTier => Self::NotByTier,
            _ if warning_or_higher => Self::KeyEvidence,
            class => class,
        }
    }
}

/// The class of a type's records below Warning. Every type is named: one added to [`EventType`] does
/// not compile until it has its class here, and the lint refuses an arm that would take the rest. In
/// doubt, a type belongs in [`RetentionClass::NotByTier`].
#[deny(clippy::wildcard_enum_match_arm)]
const fn class_of_type(event_type: EventType) -> RetentionClass {
    match event_type {
        EventType::TaskRequested
        | EventType::TaskStarted
        | EventType::TaskCompleted
        | EventType::TaskFailed
        | EventType::TaskCancelled
        | EventType::TaskTerminalRejected
        | EventType::CaptureSummaryCommitted
        | EventType::ProviderStartupObserved
        // What a person, a client or the Lab asked for.
        | EventType::UiAction
        | EventType::ClientAction
        | EventType::CliCommand
        | EventType::LabRequest
        | EventType::ArtifactExportCompleted
        | EventType::ArtifactExportFailed
        | EventType::ResourceAuthoringStarted
        | EventType::ResourceDraftBuilt
        | EventType::ResourceValidationCompleted
        | EventType::ResourcePromoteIntent
        | EventType::ResourcePromoted
        | EventType::ResourcePromoteFailed
        // History: nothing writes these any more and no start reads them.
        | EventType::AgentWakeRequested
        | EventType::AgentSessionStarted
        | EventType::AgentSessionResumed
        | EventType::AgentResponseRecorded
        | EventType::AgentSessionCompleted
        | EventType::AgentSessionEscalated => RetentionClass::Summary,

        EventType::TaskStepStarted
        | EventType::TaskStepFinished
        | EventType::TaskEntryPreflight
        | EventType::TaskOperationCapped
        | EventType::LeaseRequested
        | EventType::SchedulerAdmitted
        | EventType::SchedulerQueued
        | EventType::SchedulerDenied
        | EventType::SchedulerPreempted
        | EventType::MonitorRecoveryAdmitted
        | EventType::MonitorRecoveryDeferred
        | EventType::PolicyFactRefreshTransition
        | EventType::PolicyNotRunChanged
        // By decision: the readings of an instance's resources.
        | EventType::FactPublished
        | EventType::FactInvalidated => RetentionClass::Steps,

        EventType::CaptureRequested
        | EventType::CaptureCompleted
        | EventType::CaptureFailed
        | EventType::CapturePressureChanged
        | EventType::CaptureDedupWindow
        | EventType::CapturePolicyChanged
        | EventType::RecognitionRequested
        | EventType::RecognitionCompleted
        | EventType::RecognitionFailed
        | EventType::TaskRecognitionStarted
        | EventType::TaskRecognitionCompleted
        | EventType::TaskGeometryObserved
        | EventType::TaskEvidenceIndexed
        | EventType::MonitorProbeRequested
        | EventType::MonitorProbeStarted
        | EventType::PerformancePressureStarted
        | EventType::PerformancePressureEnded
        | EventType::PerformanceStutterDetected
        | EventType::PerformanceSummary
        | EventType::PerformanceMonitorDegraded
        | EventType::PerformanceMonitorRecovered
        | EventType::PerformanceBalanceChanged
        | EventType::PerformancePacingChanged
        | EventType::PerformanceDispatchShareChanged
        | EventType::PerformanceRunHold
        | EventType::ArtifactCreated
        | EventType::ArtifactStoreFailed
        | EventType::ArtifactVerificationFailed
        // By decision: the whole fact table, written again and again.
        | EventType::RuntimeFactSnapshot => RetentionClass::Observations,

        // The state in effect and what a start rebuilds it from, pauses and budgets among it: the
        // workbench facts hold the scheduling pauses and the changed settings, the lifecycle records
        // the owner epochs, the fences and the seeding's marker, a probe's end the monitor's state
        // of its alias, a planning signal the stops and lifts of a remedy.
        EventType::RuntimeStarted
        | EventType::RuntimeTakeover
        | EventType::RuntimeFailed
        | EventType::RuntimeLifecycleObserved
        | EventType::RuntimeInstanceBound
        | EventType::RuntimeFactRecorded
        | EventType::RuntimeFactInvalidated
        | EventType::MonitorProbeCompleted
        | EventType::MonitorProbeFailed
        | EventType::PolicyExecutionRecorded
        | EventType::PolicyPlanningSignalObserved
        | EventType::PolicyControlStateRecorded
        | EventType::PolicyActivityStateRecorded
        | EventType::AgentWakeObligationRecorded
        | EventType::StateMigrated
        | EventType::GovernanceIdentityDeclared
        | EventType::ApprovalDecision
        | EventType::SignatureRegistered
        | EventType::SignatureMatched
        | EventType::SignatureRetired
        // What a repeated request is recognised by, and the operations that are recorded before they
        // act, each with its results: an intent whose result were gone would read as unsettled. The
        // start also settles by the leases' ends.
        | EventType::CommandReceived
        | EventType::CommandValidated
        | EventType::CommandRejected
        | EventType::PolicyDispatchIntent
        | EventType::PolicyDispatchAdmitted
        | EventType::PolicyDispatchRejected
        | EventType::PolicyDispatchCompleted
        | EventType::CatalogTransitionIntent
        | EventType::CatalogActivated
        | EventType::CatalogRolledBack
        | EventType::CatalogTransitionFailed
        | EventType::ReleaseStaged
        | EventType::ReleaseTransitionIntent
        | EventType::ReleaseActivated
        | EventType::ReleaseRolledBack
        | EventType::ReleaseTransitionFailed
        | EventType::LeaseTransitionIntent
        | EventType::LeaseTransitionFailed
        | EventType::LeaseGranted
        | EventType::LeaseTransferred
        | EventType::LeaseRenewed
        | EventType::LeaseReleased
        | EventType::LeaseExpired
        | EventType::ApplicationIntent
        | EventType::ApplicationCompleted
        | EventType::ApplicationFailed
        // Of a run's terminal only these two: its result is the run's summary.
        | EventType::TaskTerminalIntent
        | EventType::TaskTerminalCommitFailed
        // What was spent: what was chosen, what was pressed and what came of it. The type does not
        // say which press was a purchase.
        | EventType::TaskSelectionEvaluated
        | EventType::TaskEffectIntent
        | EventType::TaskEffectCompleted
        | EventType::TaskEffectRefused
        | EventType::InputIntent
        | EventType::InputCommitted
        | EventType::InputCompleted
        | EventType::InputFailed
        // What the frame cleaner goes by: it never touches a file whose verified record it does not
        // find, and a pin keeps what it names.
        | EventType::ArtifactVerified
        | EventType::ArtifactPinRecorded
        | EventType::ArtifactPinReleased
        | EventType::ArtifactEvictionIntent
        | EventType::ArtifactEvictionOutcome
        // Gaps, imports and recoveries of the ledger itself.
        | EventType::LedgerRecovered
        | EventType::LedgerGapRecorded
        | EventType::LedgerHealthObserved
        | EventType::LedgerDumpImported => RetentionClass::NotByTier,
    }
}

#[cfg(test)]
#[path = "retention_class/gate_285_classes.rs"]
mod gate_285_classes;
