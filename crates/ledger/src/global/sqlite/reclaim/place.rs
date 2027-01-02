// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R5 (`contracts/ledger-maintenance.md`, "Putting the new database in its place" and
//! "Putting the old one back"): what a database says of itself when it is to take the place of another
//! one, and whether what the new one was given since it did may be lost with it. It only reads; the
//! files are moved by whoever asked.
//!
//! - **The key** is the one of the state root the database is to be one of: the head's row and every row
//!   of the reclaimed records are read with it, so a database of another root does not read at all.
//! - **What may be lost** is a list of what every start writes of itself and what it then only looked at.
//!   Every event type is named, and every phase of the lifecycle records, so that a new one does not
//!   compile before somebody has judged it. In doubt it may not be lost: the old database is then not put
//!   back, which loses nothing.

use super::super::reclaimed;
use super::super::{
    RECLAIMED_FORMAT_VERSION, RowReader, SqlValue, authenticated_head, decode, failure,
    read_rows_bound, rows_end_at, sql_error, stored_format, stored_record_hash, views,
};
use super::build::{stoppable, unstoppable};
use super::{LedgerReclaimPass, LedgerReclaimWatch, UNDO};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::fact::{LedgerEventMetadata, LedgerEventRead};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    EventPayload, EventSource, EventType, RunId, RuntimeLifecyclePhase, RuntimePayload,
};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, TransactionBehavior};
use serde::Serialize;
use std::sync::Arc;

/// What a ledger some of whose records were reclaimed says of itself.
const ORIGIN: &str = "SELECT generation,rule_version,plan_sha256,source_head_sequence,source_head_sha256 FROM ledger_reclaim_state WHERE singleton=1";

/// The runtime facts a start records of itself and of what it finds, by how their keys begin. Every
/// other one may hold what a person set or what a run left: a pause, a changed setting, a hold.
const FACTS_OF_A_START: [&str; 7] = [
    "config.",
    "device.",
    "backend.",
    "health.",
    "host.storage",
    "host.contained_settlement",
    "host.idle_state",
];

/// What a database says of itself, read with the key of a state root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerReclaimStanding {
    /// Where its ledger ends, as its keyed row and its last record say.
    pub head_sequence: u64,
    pub head_sha256: Option<String>,
    /// Of a ledger some of whose records were reclaimed, what it was made from; none of one that has
    /// every record.
    pub origin: Option<LedgerReclaimOrigin>,
    /// It is in write-ahead log mode, without which no Runtime starts on it.
    pub keeps_a_log: bool,
}

/// What the one row of `ledger_reclaim_state` says, and how many records the ledger says were reclaimed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerReclaimOrigin {
    pub generation: u64,
    pub rule_version: u64,
    pub plan_sha256: Option<String>,
    pub source_head_sequence: Option<u64>,
    pub source_head_sha256: Option<String>,
    /// None: a row that says which ones were cannot be trusted.
    pub reclaimed_records: Option<u64>,
}

/// What `database` says of itself, for `operation`. A database whose head does not read with its key is
/// the failure the ledger's own reads give for it.
pub(in crate::global) fn standing(
    database: &RuntimeDatabase,
    operation: LedgerLocation,
) -> GlobalLedgerResult<LedgerReclaimStanding> {
    let mut connection = database.connection(operation.location())?;
    let snapshot = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    let format = stored_format(&snapshot, operation.location())?;
    let (head_sequence, head_sha256) = authenticated_head(database, &snapshot)?;
    let ends = rows_end_at(&snapshot, head_sequence, None)?
        && (head_sequence == 0
            || Some(stored_record_hash(&snapshot, head_sequence, None, &mut 0)?) == head_sha256);
    if !ends {
        return Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        ));
    }
    let origin = if format == Some(RECLAIMED_FORMAT_VERSION) {
        Some(origin_of(database, &snapshot, (head_sequence, operation))?)
    } else {
        None
    };
    let keeps_a_log = RuntimeDatabase::keeps_a_log(&snapshot, operation.location())?;
    snapshot
        .commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
    Ok(LedgerReclaimStanding {
        head_sequence,
        head_sha256,
        origin,
        keeps_a_log,
    })
}

fn origin_of(
    database: &RuntimeDatabase,
    connection: &Connection,
    (head, operation): (u64, LedgerLocation),
) -> GlobalLedgerResult<LedgerReclaimOrigin> {
    let unreadable = || {
        failure(LedgerCode::InvalidSqliteValue.code(), operation.location())
            .with_detail("table=ledger_reclaim_state".to_owned())
    };
    let row = read_rows_bound(connection, ORIGIN, &[], None, &mut 0, false)?
        .pop()
        .ok_or_else(unreadable)?;
    let [
        SqlValue::Integer(generation),
        SqlValue::Integer(rule_version),
        plan_sha256,
        source_head_sequence,
        source_head_sha256,
    ] = <[SqlValue; 5]>::try_from(row).map_err(|_| unreadable())?
    else {
        return Err(unreadable());
    };
    let text = |value: SqlValue| match value {
        SqlValue::Null => Ok(None),
        SqlValue::Text(text) => Ok(Some(text)),
        _ => Err(unreadable()),
    };
    let source_head_sequence = match source_head_sequence {
        SqlValue::Null => None,
        SqlValue::Integer(sequence) => Some(decode(sequence)),
        _ => return Err(unreadable()),
    };
    // Each row is checked against its tag, which the key is part of. One that cannot be trusted is not
    // the end of the reading: whoever asks decides what it means.
    let reclaimed_records = reclaimed::read_bits(database, connection, head)
        .ok()
        .map(|bits| {
            bits.iter()
                .map(|byte| u64::from(byte.count_ones()))
                .sum::<u64>()
        });
    Ok(LedgerReclaimOrigin {
        generation: u64::try_from(generation).map_err(|_| unreadable())?,
        rule_version: u64::try_from(rule_version).map_err(|_| unreadable())?,
        plan_sha256: text(plan_sha256)?,
        source_head_sequence,
        source_head_sha256: text(source_head_sha256)?,
        reclaimed_records,
    })
}

/// One record that may not be lost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LedgerReclaimLoss {
    pub sequence: u64,
    pub event_type: String,
    /// Of a runtime fact its key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fact_key: Option<String>,
    /// Of a lifecycle record the word of its phase.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<RunId>,
}

/// It in `key=value` words, for a person to read.
impl std::fmt::Display for LedgerReclaimLoss {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "sequence={} type={}",
            self.sequence, self.event_type
        )?;
        if let Some(key) = &self.fact_key {
            write!(formatter, " key={key}")?;
        }
        if let Some(phase) = self.phase {
            write!(formatter, " phase={phase}")?;
        }
        if self.run_id.is_some() {
            formatter.write_str(" of_a_run=true")?;
        }
        Ok(())
    }
}

/// What a database was given after a record of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LedgerReclaimSince {
    /// All of it.
    pub records: u64,
    /// What of it may not be lost, and the first of those, as many as were asked for.
    pub not_to_be_lost: u64,
    pub first: Vec<LedgerReclaimLoss>,
}

impl LedgerReclaimSince {
    /// `ledger_reclaim_undo_refused` where a record may not be lost.
    pub fn refusal(&self) -> Option<GlobalLedgerError> {
        let first = self.first.first().map_or(0, |loss| loss.sequence);
        (self.not_to_be_lost > 0).then(|| {
            let listed = self
                .first
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>();
            GlobalLedgerError::request(LedgerCode::LedgerReclaimUndoRefused.code(), UNDO.location())
                .with_detail(format!(
                    "records_since={} not_to_be_lost={} the first: {}",
                    self.records,
                    self.not_to_be_lost,
                    listed.join("; ")
                ))
                .with_outcome(
                    Outcome::new(LedgerCode::LedgerReclaimUndoRefused)
                        .operation(UNDO)
                        .count(self.not_to_be_lost)
                        .ledger_sequence(first),
                )
        })
    }
}

/// Reads every record of `database` after the one at `after`, each authenticated and none missing, and
/// lists the first `listed` of those that may not be lost. `None`: `watch` stopped it.
pub(in crate::global) fn since(
    database: &RuntimeDatabase,
    after: u64,
    listed: usize,
    watch: &Arc<LedgerReclaimWatch>,
) -> GlobalLedgerResult<Option<LedgerReclaimSince>> {
    if watch.asks_to_stop() {
        return Ok(None);
    }
    let sql_failed = |error| sql_error(error, UNDO.location());
    let mut connection = database.connection(UNDO.location())?;
    stoppable(&connection, watch).map_err(sql_failed)?;
    let read = watch.attend(|| read_since(database, &mut connection, (after, listed), watch));
    unstoppable(&connection).map_err(sql_failed)?;
    if watch.stopped() {
        // Whatever the interrupted statement said of itself, it was stopped.
        return Ok(None);
    }
    read.map(Some)
}

fn read_since(
    database: &RuntimeDatabase,
    connection: &mut Connection,
    (after, listed): (u64, usize),
    watch: &LedgerReclaimWatch,
) -> GlobalLedgerResult<LedgerReclaimSince> {
    let snapshot = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    let (head, _) = authenticated_head(database, &snapshot)?;
    watch.begin(LedgerReclaimPass::Since, head.saturating_sub(after));
    let mut since = LedgerReclaimSince::default();
    {
        let mut reader = RowReader::new(database, &snapshot, None);
        // Nothing a Runtime needs, which the log of a start's reads is of.
        reader.noted = false;
        reader.read_chunks(
            &[],
            after,
            head,
            true,
            &mut |event: LedgerEventMetadata| -> GlobalLedgerResult<bool> {
                since.records += 1;
                watch.at(since.records);
                if !may_be_lost(&event) {
                    since.not_to_be_lost += 1;
                    if since.first.len() < listed {
                        since.first.push(loss_of(&event)?);
                    }
                }
                Ok(!watch.stopped())
            },
        )?;
    }
    snapshot
        .commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
    Ok(since)
}

fn loss_of(event: &LedgerEventMetadata) -> GlobalLedgerResult<LedgerReclaimLoss> {
    let phase = match event.payload() {
        EventPayload::Runtime(RuntimePayload::LifecycleObserved(observed)) => {
            Some(observed.phase().kind_word())
        }
        _ => None,
    };
    Ok(LedgerReclaimLoss {
        sequence: event.sequence(),
        event_type: views::key(event.event_type())?,
        fact_key: fact_key(event.payload()).map(str::to_owned),
        phase,
        run_id: event.links().run_id().copied(),
    })
}

/// The key of the runtime fact a record sets or drops.
fn fact_key(payload: &EventPayload) -> Option<&str> {
    match payload {
        EventPayload::Runtime(RuntimePayload::FactRecorded(recorded)) => {
            Some(recorded.record().key.as_str())
        }
        EventPayload::Runtime(RuntimePayload::FactInvalidated(invalidated)) => {
            Some(invalidated.invalidation().key.as_str())
        }
        _ => None,
    }
}

/// Whether `event` may be lost with the database it is in: it says how a Runtime started, ran and ended,
/// and what it looked at, of its own accord and for no run. A record that is not named here as such may
/// not, and neither may one this build cannot tell.
#[deny(clippy::wildcard_enum_match_arm)]
fn may_be_lost(event: &LedgerEventMetadata) -> bool {
    let of_no_run = event.links().run_id().is_none();
    match event.event_type() {
        // The starts and what each says of itself.
        EventType::RuntimeStarted
        | EventType::RuntimeTakeover
        | EventType::RuntimeInstanceBound
        | EventType::ProviderStartupObserved
        // The ledger's own. What a dump brought in is there beside the import, each record by itself.
        | EventType::LedgerRecovered
        | EventType::LedgerGapRecorded
        | EventType::LedgerHealthObserved
        | EventType::LedgerDumpImported
        // How the machine was.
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
        // An image of the runtime facts: each of them was recorded by itself, and is judged there.
        | EventType::RuntimeFactSnapshot => true,

        EventType::RuntimeLifecycleObserved => of_no_run && of_the_owner_epoch(event.payload()),
        EventType::RuntimeFactRecorded | EventType::RuntimeFactInvalidated => {
            fact_key(event.payload()).is_some_and(|key| {
                FACTS_OF_A_START
                    .iter()
                    .any(|begins| key.starts_with(begins))
            })
        }

        // A look at a screen that belongs to no run, with the frame it stored.
        EventType::MonitorProbeRequested
        | EventType::MonitorProbeStarted
        | EventType::MonitorProbeCompleted
        | EventType::MonitorProbeFailed
        | EventType::CaptureRequested
        | EventType::CaptureCompleted
        | EventType::CaptureFailed
        | EventType::CapturePressureChanged
        | EventType::CaptureDedupWindow
        | EventType::CapturePolicyChanged
        | EventType::CaptureSummaryCommitted
        | EventType::RecognitionRequested
        | EventType::RecognitionCompleted
        | EventType::RecognitionFailed
        | EventType::ArtifactCreated
        | EventType::ArtifactVerified
        | EventType::ArtifactStoreFailed
        | EventType::ArtifactVerificationFailed => of_no_run,

        // A lease for no run that the Runtime took itself. The ledger's own writers are the scheduler
        // and the Runtime whoever asked; one a client asked for stands after the command it came with,
        // which may not be lost.
        EventType::LeaseRequested
        | EventType::LeaseTransitionIntent
        | EventType::LeaseTransitionFailed
        | EventType::LeaseGranted
        | EventType::LeaseRenewed
        | EventType::LeaseReleased
        | EventType::LeaseExpired
        | EventType::SchedulerAdmitted
        | EventType::SchedulerQueued
        | EventType::SchedulerDenied => {
            of_no_run
                && matches!(
                    event.origin().source(),
                    EventSource::Runtime | EventSource::Scheduler
                )
        }

        // What somebody asked for, what a run did, what was settled, what the next start goes by, and
        // what became of a stored file.
        EventType::RuntimeFailed
        | EventType::SchedulerPreempted
        | EventType::LeaseTransferred
        | EventType::MonitorRecoveryAdmitted
        | EventType::MonitorRecoveryDeferred
        | EventType::TaskRequested
        | EventType::TaskStarted
        | EventType::TaskCompleted
        | EventType::TaskFailed
        | EventType::TaskCancelled
        | EventType::TaskTerminalRejected
        | EventType::TaskTerminalIntent
        | EventType::TaskTerminalCommitFailed
        | EventType::TaskStepStarted
        | EventType::TaskStepFinished
        | EventType::TaskEntryPreflight
        | EventType::TaskOperationCapped
        | EventType::TaskRecognitionStarted
        | EventType::TaskRecognitionCompleted
        | EventType::TaskGeometryObserved
        | EventType::TaskEvidenceIndexed
        | EventType::TaskSelectionEvaluated
        | EventType::TaskEffectIntent
        | EventType::TaskEffectCompleted
        | EventType::TaskEffectRefused
        | EventType::InputIntent
        | EventType::InputCommitted
        | EventType::InputCompleted
        | EventType::InputFailed
        | EventType::ApplicationIntent
        | EventType::ApplicationCompleted
        | EventType::ApplicationFailed
        | EventType::FactPublished
        | EventType::FactInvalidated
        | EventType::PolicyFactRefreshTransition
        | EventType::PolicyNotRunChanged
        | EventType::PolicyExecutionRecorded
        | EventType::PolicyPlanningSignalObserved
        | EventType::PolicyControlStateRecorded
        | EventType::PolicyActivityStateRecorded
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
        | EventType::StateMigrated
        | EventType::GovernanceIdentityDeclared
        | EventType::ApprovalDecision
        | EventType::SignatureRegistered
        | EventType::SignatureMatched
        | EventType::SignatureRetired
        | EventType::CommandReceived
        | EventType::CommandValidated
        | EventType::CommandRejected
        | EventType::UiAction
        | EventType::CliCommand
        | EventType::ClientAction
        | EventType::LabRequest
        | EventType::ArtifactExportCompleted
        | EventType::ArtifactExportFailed
        | EventType::ArtifactPinRecorded
        | EventType::ArtifactPinReleased
        | EventType::ArtifactEvictionIntent
        | EventType::ArtifactEvictionOutcome
        | EventType::ResourceAuthoringStarted
        | EventType::ResourceDraftBuilt
        | EventType::ResourceValidationCompleted
        | EventType::ResourcePromoteIntent
        | EventType::ResourcePromoted
        | EventType::ResourcePromoteFailed
        | EventType::AgentWakeObligationRecorded
        | EventType::AgentWakeRequested
        | EventType::AgentSessionStarted
        | EventType::AgentSessionResumed
        | EventType::AgentResponseRecorded
        | EventType::AgentSessionCompleted
        | EventType::AgentSessionEscalated => false,
    }
}

/// Whether a lifecycle record says how an owner epoch began, ran and ended, or what the Runtime saw of
/// its devices and stores. What it did to one (a recovery's rungs, a startup package, another backend), a
/// fence it lifted and what it told others may not be lost.
fn of_the_owner_epoch(payload: &EventPayload) -> bool {
    match payload {
        EventPayload::Runtime(RuntimePayload::LifecycleObserved(observed)) => {
            phase_of_the_owner_epoch(&observed.phase())
        }
        EventPayload::Runtime(RuntimePayload::DeviceSelfCheck(_)) => true,
        // A switched backend, the end of somebody's view, and any other payload of the type.
        _ => false,
    }
}

#[deny(clippy::wildcard_enum_match_arm)]
fn phase_of_the_owner_epoch(phase: &RuntimeLifecyclePhase) -> bool {
    use RuntimeLifecyclePhase as Phase;
    match phase {
        Phase::BackendOpenObserved
        | Phase::PriorEpochOwnerImported
        | Phase::PriorEpochScopeClosed
        | Phase::PriorEpochOwnerReleasedByExit { .. }
        | Phase::VendorStdioClose { .. }
        | Phase::AdbTargetRecovery
        | Phase::DeviceDiagnosticDetail
        | Phase::DeviceDiagnosticSummary
        | Phase::ShutdownRequested
        | Phase::ShutdownRequest { .. }
        | Phase::ResourceQuiescence { .. }
        | Phase::InstancePreparationFinished { .. }
        | Phase::FactSnapshotSetSkipped { .. }
        | Phase::StandardPackRead { .. }
        | Phase::DeviceLinkObserved { .. }
        | Phase::DeviceStateObserved { .. }
        | Phase::TaggedStateLoaded { .. }
        | Phase::TaggedStateEnabled { .. } => true,
        Phase::PolicyForwardEntered
        | Phase::PolicyForwardReturned { .. }
        | Phase::StrategicReportEntered
        | Phase::StrategicReportReturned { .. }
        | Phase::StartupPackageScheduled { .. }
        | Phase::RecoveryLadderStarted { .. }
        | Phase::RecoveryRungFinished { .. }
        | Phase::RecoveryEnvironmentReady { .. }
        | Phase::RecoveryInstanceStopped { .. }
        | Phase::RecoveryLadderFinished { .. }
        | Phase::RecoveryLadderSuppressed { .. }
        | Phase::ResourceFenceLifted { .. } => false,
    }
}
