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
//! look-back. Whatever removes records one day has to hold these back one by one, whatever their
//! severity:
//!
//! - `task.completed` of scheduled runs: the terminal of each pair's latest completed run, and for a
//!   task that declares a remedy those of all successful runs among the pair's latest 64 admitted ones
//!   (`REMEDY_JOURNAL_MAX_RUNS`). A start reads them and is refused without one of them, also when the
//!   task came to declare its remedy only after those runs.
//! - `task.completed`, `task.cancelled` and `task.failed` of direct runs: all since the start that last
//!   settled such runs (the Runtime's fact `host.contained_settlement`). The next start takes a run
//!   whose terminal is gone for one that was cut, and records a cancellation that never was.
//! - `perf.summary`: the first of each start. It is the first record that names the new owner, so the
//!   ledger reads from it where the owner before it ended; where a sealed end then reads otherwise, the
//!   start is refused. Also those the next start's open reads on its way back to the owners it needs:
//!   the start finds the same owners without them, but it reads them.
//! - `capture.completed`: the last of each pair's latest failed run. The pair's next failure is compared
//!   with the frame it names; without it the two count as the same problem.
//! - `capture.completed` of a frame that belongs to no run: for as long as the frame is stored.
//!   Without it the frame counts as still being captured, and the frame cleaner never takes it.
//! - `fact.published` and `fact.invalidated`: the last publication of each key, whatever follows it, and
//!   its last invalidation, without which a start is refused (the later of the two alone can be the
//!   invalidation of an older reading, written after the reading that holds); and a `fact.published`
//!   for as long as a frame or file it names is stored: the frame cleaner keeps the frame of a resource
//!   reading longer than an ordinary one because of it. Beside a key whose latest record is the
//!   invalidation a trigger led to, also the one publication a start looks at there, mostly another
//!   key's: the start loads the same without it, but it reads it.
//! - `runtime.fact_snapshot`: the newest complete set; a start rebuilds the fact table from it.
//! - `fact.invalidated`, and any other record an entry of the State projection names
//!   (`projection_entries`): the entry is checked against the record it was written from.
//! - Every record the Lab wrote (origin source `lab`), whatever its type: a frame and a run are known
//!   as the Lab's by one in their request or correlation, and are then kept at any age.
//! - `task.entry_preflight`: the first of a run that has neither a main admission (`task.requested`) nor
//!   a terminal. A dispatched run a restart cut in its entry left no other trace that lists it: without
//!   it a client is told that there was no such run.
//! - Every record of a run that is not settled, whose look-back has not begun.
//! - Every record of a run that did not finish what it began: a press whose step has no end, a dispatch
//!   or an intent that is still open, or a run that was cut after it began a step. What was done in it
//!   is told nowhere else. `task.step_started` and `task.step_finished` say so themselves, so a run is
//!   judged before any of its records is removed. (A run whose Runtime ended somebody else's program
//!   itself is none of them: the terminal it then wrote says what became of it.)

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
        // What a person asked for and what the Lab's tools did. The records of the Lab's, a client's
        // and the command line's requests are read again: they are in the last group.
        | EventType::UiAction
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
        // No Runtime writes it yet and no start reads it. The change that writes it has to put the
        // latest record of each of its keys (`not_run/<alias>/<task>`, `not_run_stream/<alias>`) on
        // the list at the head of this file.
        | EventType::PolicyNotRunChanged
        // By decision. Not only the readings of an instance's resources: a priority offset a person
        // set is a fact too and has no expiry, so the latest of each key is always held back (the
        // list at the head of this file).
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
        // Read by the frame cleaner, which knows a run as the Lab's by it and then keeps the run's
        // diagnostic files at any age: the `command.received` written with it names the Runtime as
        // its source.
        | EventType::LabRequest
        // Read by its own request when that comes again, which is recorded once more without it; and
        // by the frame cleaner, as the confirmation that a frame or a run was looked at.
        | EventType::ClientAction
        // Read by a safe reset that comes again: by it or by `lab.request` the reset knows its own
        // first attempt, and is refused as another's request without either.
        | EventType::CliCommand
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
