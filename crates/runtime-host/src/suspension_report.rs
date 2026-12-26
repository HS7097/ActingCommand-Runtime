// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #336 L6 (§12.8, `contracts/policy-suspension.md`): the read-only report behind
//! `actingd suspended`: the scheduled (task, instance) pairs a failure paused, those a package
//! update lifted, and those that keep failing without accumulating (`repeating`).
//!
//! The ledger is opened read-only without referenced material and without the owner lock, so
//! a running daemon is not disturbed. Each pair is judged with the same lift rule as live
//! admission (§12.7), against the configuration the caller loaded. Error frames are read
//! read-only and compared again for display; the recorded failure identity stays the verdict.
//! Workflow #336 PKG-S3: the report reads the packages a paused pair names, read-only, to
//! measure their content hashes now (each package once per report); it still writes nothing.
//!
//! Workflow #372 K3 adds `clock_slots`: the clock-slot records of K2 (`goal_missed` planning
//! signals whose `signal_id` starts with `signal:clock_slot:`) of the 48 h before the ledger's
//! latest time (#411 A24: its maximum timestamp, not the last record's), each with the fate its
//! pair's next admitted dispatch settles. Workflow #372 K4
//! adds the expired and superseded records, settled `expired` and `collapsed`; a refused or
//! deferred record whose occurrence has an expired record settles `expired`.
//!
//! Workflow #386 SR-3 adds `packs`: the task packages the latest daemon start suspended and has
//! not lifted, from the copies of its evaluation (`goal_missed` planning signals whose
//! `signal_id` starts with `signal:pack_admission:`), with their content hash now.
//!
//! Workflow #411 B15 R7 adds `remedies`: the stopped remedy rounds (`goal_missed` planning
//! signals whose `signal_id` starts with `signal:remedy:stopped:`) still in effect or lifted
//! within 48 h of the ledger's latest event, each with its lift when one was recorded.
//!
//! Workflow #438 HELD-1 adds `held`: the held records (`goal_missed` planning signals whose
//! `signal_id` starts with `signal:task_held:held:`) still open or ended within 48 h of the
//! ledger's latest event, newest first, at most 200, each with its end when one was recorded
//! (`signal:task_held:ended:` of the same `<hex>`).

use crate::RuntimeHostConfig;
use crate::codes::{HostCode, HostLocation, SchedulingRuleHostCode};
use crate::failure_identity::{
    FailureIdentity, content_hash_prefix, failure_rows, failure_step, identifier_text,
    locate_error_frame,
};
use crate::suspension_lift::{LiftCheckTime, LiftChecks, PausedPackages, SuspensionLiftView};
use actingcommand_artifact_store::read_projected_verified;
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::outcome::{
    CauseRelation, Code, CodeStr, Location, Outcome, RemedyProblem, RemedySource,
};
use actingcommand_contract::{
    CONFIG_SUBSYSTEMS_FACT_KEY, EventPayload, EventQuery, EventSeverity, EventType,
    PolicyBudgetDimension, PolicyConditionReruns, PolicyExecutionOutcome, PolicyFailureDisposition,
    PolicyFailureRecord, PolicyPayload, PolicyPlanningSignalKind, RunId, RuntimePayload,
    TaskPauseLiftReason, TaskPayload, TaskSemanticFact, scheduled_failure_code_str,
};
use actingcommand_execution_kernel::{compare_failure_frames, failure_frame_ccoeff};
use actingcommand_ledger::{
    GlobalLedger, GlobalLedgerError, GlobalLedgerRangeRequest, GlobalLedgerSelection,
    GlobalLedgerSelectionExtras, LedgerArtifactReference, LedgerCode, PersistedEvent,
};
use actingcommand_policy::{
    CatalogSources, CompiledCatalog, FACT_REFRESH_TASK_ID, PolicyCode, compile_catalog,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::time::{Duration, Instant};

const SCHEMA_VERSION: &str = "actingcommand.actingd.suspended.v2";
/// Workflow #336 PKG-S3: a pause lifts once the content hash of a package it names changes.
const LIFTS_WHEN: &str = "content_hash_changes";
/// A pause lifted by hand: the `lifted_by` of a `lifted` row a person's lift lifted.
const MANUAL_LIFT: &str = "manual";
/// `clock_slots` reads the records of this span before the ledger's latest event (#372 K3).
const CLOCK_SLOT_WINDOW_MS: u64 = 48 * 60 * 60 * 1000;
/// `clock_slots` keeps at most this many entries, newest first; `clock_slots_total` then counts
/// them all.
const CLOCK_SLOT_LIMIT: usize = 200;
/// The `signal_id` prefix of a clock-slot record (#372 K2).
pub(crate) const CLOCK_SLOT_SIGNAL_PREFIX: &str = "signal:clock_slot:";
/// Workflow #411 B15 R7: `remedies` keeps a lifted stop while its lift is within this span of
/// the ledger's latest event; a stop in effect is kept whatever its age.
const REMEDY_LIFT_WINDOW_MS: u64 = 48 * 60 * 60 * 1000;
/// `remedies` keeps at most this many entries, newest first; `remedies_total` then counts them
/// all.
const REMEDY_LIMIT: usize = 200;
/// Workflow #438 HELD-1: `held` keeps an ended hold while its end is within this span of the
/// ledger's latest event; a hold still open is kept whatever its age.
const HELD_END_WINDOW_MS: u64 = 48 * 60 * 60 * 1000;
/// Workflow #438 HELD-1: `held` keeps at most this many entries, newest first; `held_total` then
/// counts them all.
const HELD_LIMIT: usize = 200;
/// ROUT-L RL-1c fix 1 (#411 H1): the record types the report reads by the ledger's type index.
/// The other types it reads are a run's own rows ([`RUN_TYPES`]). RL-1c fix 2 (#411 M2): no
/// `runtime.lifecycle_observed` (nothing queried it) and no `runtime.fact_recorded`: of those
/// only the newest `config.subsystems` fact is read ([`daemon_start_query`]), and the reference
/// times are the ledger's own (the latest time and the head row's). Workflow #386 SR-2b-2: the
/// pairs' value records (register L7), which `reruns` reads.
const SELECTED_TYPES: [EventType; 7] = [
    EventType::PolicyDispatchIntent,
    EventType::PolicyExecutionRecorded,
    EventType::PolicyDispatchAdmitted,
    EventType::PolicyPlanningSignalObserved,
    EventType::TaskFailed,
    EventType::RuntimeFailed,
    EventType::PolicyControlStateRecorded,
];
/// ROUT-L RL-1c fix 1 (#411 H1): a run's own rows the report reads (its step and its error
/// frame), only for the runs it shows, each between its dispatch intent and its execution record.
const RUN_TYPES: [EventType; 6] = [
    EventType::TaskEntryPreflight,
    EventType::TaskStepStarted,
    EventType::TaskStepFinished,
    EventType::ApplicationIntent,
    EventType::CaptureCompleted,
    EventType::ArtifactVerified,
];
/// The warning of a report whose ledger read ran out of its budget.
const LEDGER_READ_INCOMPLETE: &str = "ledger_read_incomplete";
/// A read without a caller's deadline (an in-process report): far enough that only
/// `max_events` bounds it. `actingd suspended` always reads under a deadline (its
/// `--deadline-ms`, else its default, RL-1c follow-up #411 L2). RL-1c follow-up (#411 L2, W1-9):
/// by the tunables rule a configuration key with this default; it stays a constant until the
/// `actingd-config` revision that adds the key (none in 0.12 wave 1).
const NO_DEADLINE: Duration = Duration::from_secs(365 * 24 * 60 * 60);
/// RL-1c follow-up (#411 review 2 L1, W1-9): the most `runtime.fact_recorded` rows the walk for
/// the newest `config.subsystems` fact reads, newest first. A start records that fact once, and
/// the Runtime records about 3.6 K fact rows a day of uptime (re-review 2 §3), so the fact of a
/// start up to about 9 days back is found; past the bound the start is unknown
/// (`daemon_start_unknown`) and the read incomplete (`ledger_read_incomplete`), and the rest of
/// the report answers. Without the fact (an offline or old root) the walk ends here instead of
/// at the ledger's first row. By the tunables rule a configuration key with this default; it
/// stays a constant until the `actingd-config` revision that adds the key (none in 0.12 wave 1).
pub const DAEMON_START_MAX_ROWS: usize = 32_768;

/// ROUT-L RL-1c fix 1 (#411 H1): how much of the ledger `actingd suspended` may read. The report
/// reads the record types it lists by the ledger's type index (`SELECTED_TYPES`) and a run's own
/// rows only for the runs it shows, each over the rows between the run's dispatch intent and its
/// execution record; it never reads the whole table. When the budget runs out the report answers
/// with what it read and the warning `ledger_read_incomplete`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuspendedReadBudget {
    /// When the read stops: the caller's deadline; `None`, none.
    pub deadline: Option<Instant>,
    /// The most ledger records the report holds, selected and run rows together.
    pub max_events: usize,
    /// RL-1c follow-up (#411 review 2 L1, W1-9): the most rows the walk for the latest daemon
    /// start's `config.subsystems` fact reads ([`DAEMON_START_MAX_ROWS`] by default).
    pub daemon_start_rows: usize,
}

impl SuspendedReadBudget {
    /// A read bounded by `deadline` alone (and the walk for the latest daemon start by
    /// [`DAEMON_START_MAX_ROWS`]).
    pub const fn until(deadline: Option<Instant>) -> Self {
        Self {
            deadline,
            max_events: usize::MAX,
            daemon_start_rows: DAEMON_START_MAX_ROWS,
        }
    }

    /// Judged by the clock the ledger's reads judge their deadline by (RL-1c fix 2).
    fn out_of_time(&self) -> bool {
        self.deadline
            .is_some_and(actingcommand_ledger::read_deadline_passed)
    }
}

/// ROUT-L RL-1c fix 2 (#411 M2): the newest `config.subsystems` fact, the latest daemon start's,
/// which the selected read gives alone (newest first through the type index).
fn daemon_start_query() -> EventQuery {
    EventQuery {
        event_type: Some(EventType::RuntimeFactRecorded),
        fact_key: Some(CONFIG_SUBSYSTEMS_FACT_KEY.to_owned()),
        ..EventQuery::default()
    }
}

/// What the run of an execution failed with: its `task.failed` terminal (its failure's spelling
/// and the record's severity), the run's failure severity, and its native detail.
type RunFailure = (
    Option<(CodeStr, EventSeverity)>,
    Option<EventSeverity>,
    Value,
);

/// What `actingd suspended` reads: the loaded configuration and when its file last changed.
pub struct SuspensionReportRequest<'a> {
    pub config_path: &'a Path,
    /// The configuration file's modification time, when the file system reports one.
    pub config_modified_unix_ms: Option<u64>,
    pub host: &'a RuntimeHostConfig,
    pub catalog: &'a CatalogSources,
}

/// ROUT-L RL-1c (#411): what `actingd suspended` reads in composer mode: the loaded
/// configuration's file, when it last changed, and what the configuration schedules, the
/// composition of [`crate::compose_configured_standard_packs`] (its catalog in place of the
/// configured one, its procedure bindings in place of `policy.procedure_manifest`).
pub struct ComposedSuspensionReportRequest<'a> {
    pub config_path: &'a Path,
    /// The configuration file's modification time, when the file system reports one.
    pub config_modified_unix_ms: Option<u64>,
    pub schedule: &'a crate::ConfiguredStandardPackSchedule,
}

/// A report that could not be produced (Workflow #378 A6a): its outcome, the code with its
/// operation, values and links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuspensionReportError {
    code: Code,
    outcome: Outcome,
}

impl SuspensionReportError {
    fn new(code: impl Into<Code>, operation: impl Into<Location>) -> Self {
        let code = code.into();
        Self {
            code,
            outcome: Outcome::new(code).operation(operation),
        }
    }

    /// The failure's code, the top of its outcome.
    pub const fn code(&self) -> Code {
        self.code
    }

    /// The failure with what its outcome says beyond its code and operation.
    fn with_outcome(mut self, values: impl FnOnce(Outcome) -> Outcome) -> Self {
        self.outcome = values(self.outcome);
        self
    }

    /// The failure's outcome, which actingd's suspended report carries.
    pub const fn outcome(&self) -> &Outcome {
        &self.outcome
    }
}

impl fmt::Display for SuspensionReportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.outcome)
    }
}

impl std::error::Error for SuspensionReportError {}

/// One recorded `policy.execution_recorded` of a pair.
struct Execution {
    sequence: u64,
    /// UNSET-2 (register §1.296, ruling L1): the sequence of its dispatch's intent, by which a
    /// pair's executions are ordered (admission order); 0 when the read holds no intent for it.
    intent_sequence: u64,
    severity: EventSeverity,
    decision_id: String,
    observed_at_unix_ms: u64,
    outcome: PolicyExecutionOutcome,
}

/// The read-only ledger reads and the artifact root its frames are read from. ROUT-L RL-1c fix 1
/// (#411 H1): the [`SELECTED_TYPES`] by the type index, and the rows of each run the report shows,
/// read on first use within the budget.
struct Snapshot<'a> {
    selection: GlobalLedgerSelection,
    state_root: &'a Path,
    artifact_root: &'a Path,
    budget: SuspendedReadBudget,
    deadline: Instant,
    /// The records held: the selection's and those of the runs read.
    held: Cell<usize>,
    /// The rows a run's own records lie in, after its dispatch intent and through its execution
    /// record, by the run's id.
    spans: BTreeMap<String, (u64, u64)>,
    /// The rows of each run read; `None` for a run the budget left unread.
    runs: RefCell<BTreeMap<String, Option<Vec<PersistedEvent>>>>,
    /// Whether the budget ran out.
    incomplete: Cell<bool>,
}

impl Snapshot<'_> {
    fn query(&self, query: EventQuery) -> Result<Vec<PersistedEvent>, SuspensionReportError> {
        let selected = query
            .event_type
            .is_some_and(|event_type| SELECTED_TYPES.contains(&event_type));
        let mut events = if selected {
            self.selection
                .query(&query)
                .map_err(|error| ledger_unavailable(self.state_root, &error))?
        } else {
            let rows = match query.run_id {
                Some(run_id) if self.run_read(Some(run_id))? => self.run_rows(run_id),
                _ => None,
            };
            let Some(rows) = rows else {
                // Only a run's own rows are read outside the selection, and only a run read.
                return Err(SuspensionReportError::new(
                    HostCode::SuspendedLedgerIncomplete,
                    HostLocation::OpenSuspensionLedger,
                )
                .with_outcome(|outcome| {
                    outcome.caused_by(Outcome::new(LedgerCode::LedgerReadBudgetExceeded.code()))
                }));
            };
            rows.into_iter()
                .filter(|event| {
                    query
                        .event_type
                        .is_none_or(|event_type| event.event_type() == event_type)
                        && query
                            .frame_id
                            .is_none_or(|frame_id| event.links().frame_id() == Some(&frame_id))
                })
                .collect()
        };
        events.sort_by_key(PersistedEvent::sequence);
        Ok(events)
    }

    /// Whether the rows of `run_id` are read, reading them on first use, once: the rows between
    /// its dispatch intent and its execution record (`GlobalLedger::open_range_within`, of that
    /// run), never past the deadline or the most records the budget holds. RL-1c follow-up (#411
    /// L1, W1-9): the range read itself stops at the deadline (its extent check and every row it
    /// reads), so a run read the deadline passes in is left unread with `ledger_read_incomplete`
    /// instead of running on until the caller ends the process.
    fn run_read(&self, run_id: Option<RunId>) -> Result<bool, SuspensionReportError> {
        let Some(run_id) = run_id else {
            return Ok(true);
        };
        let key = identifier_text(&run_id);
        if let Some(read) = self.runs.borrow().get(&key) {
            return Ok(read.is_some());
        }
        let rows = self.read_run(run_id, &key)?;
        if rows.is_none() {
            self.incomplete.set(true);
        }
        let read = rows.is_some();
        self.runs.borrow_mut().insert(key, rows);
        Ok(read)
    }

    fn read_run(
        &self,
        run_id: RunId,
        key: &str,
    ) -> Result<Option<Vec<PersistedEvent>>, SuspensionReportError> {
        let Some(&(after_sequence, through_sequence)) = self.spans.get(key) else {
            return Ok(None);
        };
        if self.budget.out_of_time() {
            return Ok(None);
        }
        let room = self.budget.max_events.saturating_sub(self.held.get());
        let request = GlobalLedgerRangeRequest {
            query: EventQuery {
                run_id: Some(run_id),
                ..EventQuery::default()
            },
            after_sequence,
            through_sequence: Some(through_sequence),
            matches: room.saturating_add(1),
            eviction_proofs: false,
        };
        let opened = match GlobalLedger::open_range_within(self.state_root, &request, self.deadline)
        {
            Ok(opened) => opened,
            Err(error) if budget_exceeded(&error) => return Ok(None),
            Err(error) => return Err(ledger_unavailable(self.state_root, &error)),
        };
        let rows = match opened {
            Some(read) => {
                let read = read.into_events();
                // RL-1c fix 2 (#411 L3): the run's rows of every type count, so a read that
                // stopped at `matches` leaves the run unread however few of its types it holds.
                if read.len() > room {
                    return Ok(None);
                }
                read.into_iter()
                    .filter(|event| RUN_TYPES.contains(&event.event_type()))
                    .collect::<Vec<_>>()
            }
            // A segment root has no range read: its run types are read whole, within the budget.
            None => {
                match GlobalLedger::open_selected_within(
                    self.state_root,
                    &RUN_TYPES,
                    &GlobalLedgerSelectionExtras::default(),
                    room,
                    self.deadline,
                ) {
                    Ok(selection) => selection
                        .events()
                        .iter()
                        .filter(|event| event.links().run_id() == Some(&run_id))
                        .cloned()
                        .collect(),
                    Err(error) if budget_exceeded(&error) => return Ok(None),
                    Err(error) => return Err(ledger_unavailable(self.state_root, &error)),
                }
            }
        };
        if rows.len() > room || self.budget.out_of_time() {
            return Ok(None);
        }
        self.held.set(self.held.get() + rows.len());
        Ok(Some(rows))
    }

    /// UNSET-2 (register §1.296, ruling L2): whether `execution`, of the run `run_id`, is a late
    /// settlement: it settles its run as interrupted, and an earlier start refused to settle that
    /// run (the run's `policy_settlement_dispatch_unsettled` record before the execution record).
    fn settled_late(
        &self,
        run_id: Option<RunId>,
        execution: &Execution,
    ) -> Result<bool, SuspensionReportError> {
        let Some(run_id) = run_id else {
            return Ok(false);
        };
        if !crate::policy_host::settled_as_interrupted(&execution.outcome) {
            return Ok(false);
        }
        Ok(self
            .query(EventQuery {
                event_type: Some(EventType::RuntimeFailed),
                run_id: Some(run_id),
                ..EventQuery::default()
            })?
            .iter()
            .any(|event| {
                event.sequence() < execution.sequence
                    && matches!(
                        event.payload(),
                        EventPayload::Runtime(RuntimePayload::Failed(record))
                            if record.outcome().is(HostCode::PolicySettlementDispatchUnsettled)
                    )
            }))
    }

    /// The rows of `run_id` read, `None` when the budget left them unread.
    fn run_rows(&self, run_id: RunId) -> Option<Vec<PersistedEvent>> {
        self.runs
            .borrow()
            .get(&identifier_text(&run_id))
            .cloned()
            .flatten()
    }

    /// The ledger's latest time (#411 A24: the maximum timestamp, not the last record's). RL-1c
    /// fix 2 (#411 M2): the ledger's own, its row read through the time index, no longer the
    /// maximum over the selected types.
    fn latest_time(&self) -> Option<u64> {
        self.selection.latest_time_unix_ms()
    }

    /// The run's `task.failed` terminal (its failure's spelling and the record's severity,
    /// which is that failure's category) and the native detail of its lifecycle failure record
    /// of that spelling (or of `fallback`, the recorded failure's code, when the run has no
    /// terminal). A failure is spelled as the policy spells it (coordinator ruling 7): its code,
    /// or for `outcome_relay_unregistered` the original spelling it keeps as `raw_code`, as the
    /// report showed it before ledger revision 3. Without a terminal, the run's failure severity
    /// is its `runtime.failed` record's: the lifecycle failure of that spelling, else the run's
    /// latest one (coordinator ruling, 2026-10-13); `None` when the run has neither.
    fn run_failure(
        &self,
        run_id: Option<RunId>,
        fallback: &CodeStr,
    ) -> Result<RunFailure, SuspensionReportError> {
        let Some(run_id) = run_id else {
            return Ok((None, None, Value::Null));
        };
        let by_run = |event_type| EventQuery {
            event_type: Some(event_type),
            run_id: Some(run_id),
            ..EventQuery::default()
        };
        let terminal = self
            .query(by_run(EventType::TaskFailed))?
            .iter()
            .find_map(|event| match event.payload() {
                EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                    TaskSemanticFact::TerminalCommitted {
                        outcome: Some(outcome),
                        ..
                    } => Some((scheduled_failure_code_str(outcome), event.severity())),
                    _ => None,
                },
                _ => None,
            });
        let code = terminal.as_ref().map_or(fallback, |(spelling, _)| spelling);
        let runtime_failures = self.query(by_run(EventType::RuntimeFailed))?;
        // Ledger revision 3: the lifecycle failure's code is the record's outcome and its
        // native detail the `raw_text` of that outcome's direct foreign link.
        let lifecycle_failures = runtime_failures
            .iter()
            .rev()
            .filter_map(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::Failed(payload))
                    if payload.lifecycle_failure().is_some()
                        && scheduled_failure_code_str(payload.outcome()) == *code =>
                {
                    Some((event, payload))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let detail = lifecycle_failures.iter().find_map(|(_, payload)| {
            payload.outcome().causes().iter().find_map(|link| {
                link.outcome()
                    .value("raw_text")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
        });
        let severity = match &terminal {
            Some((_, severity)) => Some(*severity),
            None => lifecycle_failures
                .first()
                .map(|(event, _)| event.severity())
                .or_else(|| runtime_failures.last().map(|event| event.severity())),
        };
        Ok((
            terminal,
            severity,
            detail.map_or(Value::Null, Value::String),
        ))
    }

    /// §12.4 scope and step re-derived from the run's rows, for display; `null` when the budget
    /// left the run's rows unread (RL-1c fix 1).
    fn step(&self, run_id: Option<RunId>, terminal: bool) -> Result<Value, SuspensionReportError> {
        let Some(run_id) = run_id.filter(|_| terminal) else {
            return Ok(json!({ "scope": "prepare", "operation_label": "prepare" }));
        };
        if !self.run_read(Some(run_id))? {
            return Ok(Value::Null);
        }
        let rows = failure_rows(run_id, |query| self.query(query))?;
        let chain = rows
            .iter()
            .any(|event| event.event_type() == EventType::TaskEntryPreflight);
        let (scope, operation) = failure_step(&rows, chain);
        Ok(json!({ "scope": scope, "operation_label": operation }))
    }

    fn frame(
        &self,
        run_id: Option<RunId>,
    ) -> Result<Option<LedgerArtifactReference>, SuspensionReportError> {
        match run_id {
            Some(run_id) => locate_error_frame(run_id, |query| self.query(query)),
            None => Ok(None),
        }
    }

    /// The two error frames and their recomputed comparison; the verdict is returned too.
    /// Workflow #378 A6a: why frames differ, or why they could not be compared, is the
    /// comparison's `outcome` (a code with its links), and a failed `ccoeff` its
    /// `ccoeff_failure`; v1 named them as text (`reason`, `ccoeff_error`).
    fn frames(
        &self,
        previous_run: Option<RunId>,
        current_run: Option<RunId>,
    ) -> Result<(Value, Option<&'static str>), SuspensionReportError> {
        // RL-1c fix 1: frames of a run the budget left unread are not compared.
        if !(self.run_read(previous_run)? && self.run_read(current_run)?) {
            return Ok((
                json!({
                    "previous": null,
                    "current": null,
                    "comparison": {
                        "source": "recomputed", "status": "unavailable",
                        "outcome": Outcome::new(LedgerCode::LedgerReadBudgetExceeded.code()),
                        "changed_cells_milli": null, "digest_mean_milli": null,
                        "ccoeff": null, "ccoeff_failure": null,
                    },
                }),
                None,
            ));
        }
        let previous = self.frame(previous_run)?;
        let current = self.frame(current_run)?;
        let describe = |artifact: &Option<LedgerArtifactReference>| {
            artifact.as_ref().map_or(Value::Null, |artifact| {
                json!({
                    "frame_id": artifact.frame_id().map(identifier_text),
                    "artifact_sha256": artifact.sha256(),
                })
            })
        };
        let unavailable = |why: Outcome| {
            json!({
                "source": "recomputed", "status": "unavailable", "outcome": why,
                "changed_cells_milli": null, "digest_mean_milli": null,
                "ccoeff": null, "ccoeff_failure": null,
            })
        };
        let (comparison, verdict) = match (&previous, &current) {
            (Some(previous), Some(current)) => {
                let read = |artifact: &LedgerArtifactReference| {
                    read_projected_verified(self.artifact_root, &artifact.project(true))
                };
                match (read(previous), read(current)) {
                    (Ok(previous), Ok(current)) => {
                        match compare_failure_frames(&previous, &current) {
                            Ok(compared) => {
                                let ccoeff = failure_frame_ccoeff(&previous, &current);
                                (
                                    json!({
                                        "source": "recomputed",
                                        "status": compared.verdict.as_str(),
                                        "outcome": compared.reason.map(Outcome::new),
                                        "changed_cells_milli": compared.changed_cells_milli,
                                        "digest_mean_milli": compared.digest_mean_milli,
                                        "ccoeff": ccoeff.as_ref().ok(),
                                        "ccoeff_failure": ccoeff.as_ref().err().map(compare_failure),
                                    }),
                                    Some(compared.verdict.as_str()),
                                )
                            }
                            Err(error) => (unavailable(compare_failure(&error)), None),
                        }
                    }
                    (Err(error), _) | (_, Err(error)) => (
                        unavailable(Outcome::new(HostCode::SuspendedFrameUnreadable).joined(
                            CauseRelation::CausedBy,
                            crate::RuntimeHostError::artifact_read(error).outcome(),
                        )),
                        None,
                    ),
                }
            }
            _ => (
                unavailable(Outcome::new(HostCode::SuspendedFrameMissing)),
                None,
            ),
        };
        Ok((
            json!({
                "previous": describe(&previous),
                "current": describe(&current),
                "comparison": comparison,
            }),
            verdict,
        ))
    }
}

/// Workflow #378 A6a: frames that could not be compared, as an outcome: the kernel's code with
/// the decoder's text as its `foreign_data_error` link.
fn compare_failure(error: &actingcommand_execution_kernel::FailureFrameCompareError) -> Outcome {
    Outcome::new(error.reason()).caused_by(
        Outcome::new(actingcommand_contract::codes::ContractCode::ForeignDataError)
            .raw_source(actingcommand_contract::outcome::RawSource::Other)
            .raw_text(error.message()),
    )
}

/// `actingd suspended`: the suspended, lifted and repeating pairs of the configured state
/// root, judged against the configuration in `request`.
pub fn suspension_report(
    request: &SuspensionReportRequest<'_>,
) -> Result<Value, SuspensionReportError> {
    suspension_report_within(request, SuspendedReadBudget::until(None))
}

/// ROUT-L RL-1c fix 1 (#411 H1): [`suspension_report`] whose ledger read stays within `budget`.
pub fn suspension_report_within(
    request: &SuspensionReportRequest<'_>,
    budget: SuspendedReadBudget,
) -> Result<Value, SuspensionReportError> {
    let manifest = request.host.procedure_manifest().ok_or_else(|| {
        SuspensionReportError::new(
            SharedCode::SuspendedPolicyUnconfigured,
            ContractLocation::ReadSuspensionConfig,
        )
    })?;
    let compiled = compile_catalog(request.catalog).map_err(|_| {
        SuspensionReportError::new(
            SharedCode::PolicyCatalogCompileFailed,
            ContractLocation::ReadSuspensionConfig,
        )
    })?;
    report(&ReportInputs {
        config_path: request.config_path,
        config_modified_unix_ms: request.config_modified_unix_ms,
        host: request.host,
        manifest,
        compiled: &compiled,
        budget,
        composition_warnings: &[],
    })
}

/// ROUT-L RL-1c (#411): `actingd suspended` in composer mode: the report of
/// [`suspension_report`], judged against what the configuration schedules, the composition's
/// catalog and procedure bindings. A composition refused as a whole is
/// `policy_catalog_compile_failed` (`operation` `read_suspension_config`), caused by each of its
/// problems (Workflow #515 CATALOG-LOUD fix round 1: a refusal of the composition as a whole, that
/// same code, gives its `count` and its causes to it, one layer, [`refused_by_problem`]); a game
/// whose files are refused is left out of it, so its pairs are
/// `task_not_in_catalog`. RL-1c fix 1 (#411 M1): each problem of the composition is a warning
/// `<code>:<game>:sha256:<hex>`, which says why.
pub fn composed_suspension_report(
    request: &ComposedSuspensionReportRequest<'_>,
) -> Result<Value, SuspensionReportError> {
    composed_suspension_report_within(request, SuspendedReadBudget::until(None))
}

/// ROUT-L RL-1c fix 1 (#411 H1): [`composed_suspension_report`] whose ledger read stays within
/// `budget`.
pub fn composed_suspension_report_within(
    request: &ComposedSuspensionReportRequest<'_>,
    budget: SuspendedReadBudget,
) -> Result<Value, SuspensionReportError> {
    let host = request.schedule.host();
    let manifest = host.procedure_manifest().ok_or_else(|| {
        SuspensionReportError::new(
            SharedCode::SuspendedPolicyUnconfigured,
            ContractLocation::ReadSuspensionConfig,
        )
    })?;
    let compiled = request.schedule.compiled().ok_or_else(|| {
        SuspensionReportError::new(
            SharedCode::PolicyCatalogCompileFailed,
            ContractLocation::ReadSuspensionConfig,
        )
        .with_outcome(|outcome| {
            request
                .schedule
                .problems()
                .iter()
                .fold(outcome, refused_by_problem)
        })
    })?;
    report(&ReportInputs {
        config_path: request.config_path,
        config_modified_unix_ms: request.config_modified_unix_ms,
        host,
        manifest,
        compiled,
        budget,
        composition_warnings: request.schedule.problem_warnings(),
    })
}

/// Workflow #515 CATALOG-LOUD fix round 1: `refusal` (`policy_catalog_compile_failed`, the
/// composition refused) caused by `problem`, one of the composition's problems. A composition
/// refused as a whole is that same code, so its `count` and its causes (each compiler diagnostic
/// with its numbers) are the refusal's own, one layer; any other problem is one cause.
fn refused_by_problem(refusal: Outcome, problem: &Outcome) -> Outcome {
    if !problem.is(SharedCode::PolicyCatalogCompileFailed) {
        return refusal.caused_by(problem.clone());
    }
    let refusal = match problem.value("count").and_then(Value::as_u64) {
        Some(count) => refusal.count(count),
        None => refusal,
    };
    problem.causes().iter().fold(refusal, |refusal, link| {
        refusal.caused_by(link.outcome().clone())
    })
}

/// What one report is judged against and how much of the ledger it may read.
struct ReportInputs<'a> {
    config_path: &'a Path,
    config_modified_unix_ms: Option<u64>,
    host: &'a RuntimeHostConfig,
    manifest: &'a crate::ProcedureManifest,
    compiled: &'a CompiledCatalog,
    budget: SuspendedReadBudget,
    /// RL-1c fix 1 (#411 M1): the composition's problems, first among the warnings.
    composition_warnings: &'a [String],
}

/// A ledger failure of the report: the ledger is unavailable, caused by the ledger's code.
fn ledger_unavailable(state_root: &Path, error: &GlobalLedgerError) -> SuspensionReportError {
    SuspensionReportError::new(
        HostCode::SuspendedLedgerUnavailable,
        HostLocation::OpenSuspensionLedger,
    )
    .with_outcome(|outcome| {
        outcome
            .state_root(state_root)
            .joined(CauseRelation::CausedBy, Outcome::relayed(error.code()))
    })
}

/// Whether a ledger read stopped at its budget (its deadline or its most records).
fn budget_exceeded(error: &GlobalLedgerError) -> bool {
    !error.is_fatal() && error.code() == LedgerCode::LedgerReadBudgetExceeded.as_str()
}

/// RL-1c fix 1 (#411 H1): the report when the budget ran out before the selected records were
/// read: no rows, and the warnings with `ledger_read_incomplete` last.
fn incomplete_report(inputs: &ReportInputs<'_>, mut warnings: Vec<String>) -> Value {
    warnings.push(LEDGER_READ_INCOMPLETE.to_owned());
    json!({
        "schema_version": SCHEMA_VERSION,
        "config_path": inputs.config_path.to_string_lossy(),
        "state_root": inputs.host.state_root().to_string_lossy(),
        "through_sequence": null,
        "daemon_started_at_unix_ms": null,
        "suspended": [],
        "lifted": [],
        "repeating": [],
        "warnings": warnings,
        "clock_slots": [],
        "packs": [],
        "remedies": [],
        "reruns": [],
        "held": [],
        "break_ins": [],
    })
}

/// The report of the configured state root, judged against `host`'s procedure bindings
/// (`manifest`) and the catalog `compiled`.
fn report(inputs: &ReportInputs<'_>) -> Result<Value, SuspensionReportError> {
    let ReportInputs {
        config_path,
        config_modified_unix_ms,
        host,
        manifest,
        compiled,
        budget,
        composition_warnings,
    } = *inputs;
    let procedure_refs = compiled
        .catalog()
        .tasks
        .tasks
        .iter()
        .map(|task| (task.id.clone(), task.procedure_ref.clone()))
        .collect::<BTreeMap<_, _>>();
    let state_root = host.state_root();
    if !state_root.is_dir() {
        return Err(SuspensionReportError::new(
            HostCode::SuspendedLedgerUnavailable,
            HostLocation::OpenSuspensionLedger,
        )
        .with_outcome(|outcome| outcome.state_root(state_root)));
    }
    let mut warnings = composition_warnings.to_vec();
    // RL-1c fix 1 (#411 H1): the selected types by the type index, within the budget; the whole
    // table is never read.
    let deadline = budget
        .deadline
        .unwrap_or_else(|| Instant::now() + NO_DEADLINE);
    // RL-1c fix 2 (#411 M2): with the newest `config.subsystems` fact alone and the ledger's
    // latest time, in the same read. RL-1c follow-up (#411 review 2 L1, W1-9): the walk for that
    // fact reads at most `daemon_start_rows` rows, last; when it ends there or at the deadline
    // the start is unknown and the rest of the report answers.
    let extras = GlobalLedgerSelectionExtras {
        newest: vec![daemon_start_query()],
        newest_max_rows: Some(budget.daemon_start_rows),
        latest_time: true,
    };
    let selection = match GlobalLedger::open_selected_within(
        state_root,
        &SELECTED_TYPES,
        &extras,
        budget.max_events,
        deadline,
    ) {
        Ok(selection) => selection,
        Err(error) if budget_exceeded(&error) => return Ok(incomplete_report(inputs, warnings)),
        Err(error) => return Err(ledger_unavailable(state_root, &error)),
    };
    if !selection.is_complete() {
        return Err(SuspensionReportError::new(
            HostCode::SuspendedLedgerIncomplete,
            HostLocation::OpenSuspensionLedger,
        ));
    }
    let mut snapshot = Snapshot {
        held: Cell::new(selection.events().len() + selection.newest().iter().flatten().count()),
        // RL-1c follow-up (#411 review 2 L1): a walk for the daemon start that ended at its most
        // rows or at the deadline leaves the start unknown; the read is incomplete.
        incomplete: Cell::new(!selection.newest_complete()),
        selection,
        state_root,
        artifact_root: state_root,
        budget,
        deadline,
        spans: BTreeMap::new(),
        runs: RefCell::new(BTreeMap::new()),
    };
    // Workflow #336 PKG-S3: each package is measured once for the whole report.
    let checks = LiftChecks::default();
    // Workflow #373 NAV-3a: the layers' packages are those the standard-pack registries name.
    let view = SuspensionLiftView::new(
        manifest,
        host.standard_packs_root(),
        &checks,
        LiftCheckTime::ONE_READ,
    );
    let through_sequence = snapshot.selection.head_sequence();
    let mut intents = BTreeMap::<String, Option<RunId>>::new();
    let mut intent_sequences = BTreeMap::<String, u64>::new();
    for event in snapshot.query(EventQuery {
        event_type: Some(EventType::PolicyDispatchIntent),
        ..EventQuery::default()
    })? {
        if let EventPayload::Policy(PolicyPayload::DispatchIntent(payload)) = event.payload() {
            intents.insert(
                payload.decision_id().to_owned(),
                event.links().run_id().copied(),
            );
            intent_sequences.insert(payload.decision_id().to_owned(), event.sequence());
        }
    }
    let mut pairs = BTreeMap::<(String, String), Vec<Execution>>::new();
    for event in snapshot.query(EventQuery {
        event_type: Some(EventType::PolicyExecutionRecorded),
        ..EventQuery::default()
    })? {
        if let EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) = event.payload() {
            let execution = Execution {
                sequence: event.sequence(),
                intent_sequence: intent_sequences
                    .get(payload.decision_id())
                    .copied()
                    .unwrap_or(0),
                severity: event.severity(),
                decision_id: payload.decision_id().to_owned(),
                observed_at_unix_ms: payload.observed_at_unix_ms(),
                outcome: payload.policy_result().clone(),
            };
            // UNSET-2 (register §1.296, ruling L2): a late settlement is not a failure of its
            // pair: the pair's failures in a row and its latest failure are what they would be
            // if its run did not exist.
            if snapshot.settled_late(
                intents.get(&execution.decision_id).copied().flatten(),
                &execution,
            )? {
                continue;
            }
            // Workflow #429 R-6b (register §1.314 R6B-8): a stopped run is neither a failure nor
            // a pause of its pair; the report lists the pair as its latest success or failure
            // leaves it, as the decision memory does.
            if matches!(execution.outcome, PolicyExecutionOutcome::Stopped { .. }) {
                continue;
            }
            pairs
                .entry((
                    payload.task_id().to_owned(),
                    payload.instance_id().to_owned(),
                ))
                .or_default()
                .push(execution);
        }
    }
    // UNSET-2 (register §1.296, ruling L1): a pair's executions in admission order, by their
    // dispatch intents' sequences, so a run settled after the pair's later runs is not its latest.
    for executions in pairs.values_mut() {
        executions.sort_by_key(|execution| (execution.intent_sequence, execution.sequence));
    }
    // RL-1c fix 1 (#411 H1): the runs the report may show are those of each pair's last two
    // executions; a run's own rows lie after its dispatch intent and through its execution record.
    for executions in pairs.values() {
        for execution in executions.iter().rev().take(2) {
            if let (Some(Some(run_id)), Some(&intent)) = (
                intents.get(&execution.decision_id),
                intent_sequences.get(&execution.decision_id),
            ) {
                snapshot
                    .spans
                    .insert(identifier_text(run_id), (intent, execution.sequence));
            }
        }
    }
    // RL-1c fix 2 (#411 M2): the newest `config.subsystems` fact, read alone.
    let daemon_started_at_unix_ms =
        snapshot
            .selection
            .newest()
            .iter()
            .flatten()
            .find_map(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::FactRecorded(payload))
                    if payload.record().key == CONFIG_SUBSYSTEMS_FACT_KEY =>
                {
                    Some(payload.record().observed_at_unix_ms)
                }
                _ => None,
            });
    match daemon_started_at_unix_ms {
        None => warnings.push("daemon_start_unknown".to_owned()),
        Some(started) => {
            if config_modified_unix_ms.is_some_and(|modified| modified > started) {
                warnings.push("config_newer_than_daemon_start".to_owned());
            }
        }
    }
    // A pause lifted by hand: the lifts the ledger holds, by their `signal_id`.
    let manual_lifts = manual_lifts(&snapshot)?;
    let (mut suspended, mut lifted, mut repeating) = (Vec::new(), Vec::new(), Vec::new());
    for ((task_id, instance_id), executions) in &pairs {
        let Some(latest) = executions.last() else {
            continue;
        };
        let PolicyExecutionOutcome::Failed { failure } = &latest.outcome else {
            continue;
        };
        let pair = format!("{task_id}/{instance_id}");
        // Workflow #378 A2-P: the record keeps the failure's `outcome` and its identity apart;
        // the report shows them as before, the identity, else the failure's code.
        let failure_code = scheduled_failure_code_str(&failure.outcome);
        let recorded = failure
            .failure_identity
            .clone()
            .unwrap_or_else(|| failure_code.as_str().to_owned());
        let identity = failure
            .failure_identity
            .as_deref()
            .and_then(FailureIdentity::parse);
        if identity.is_none() && recorded.contains("~v2~") {
            warnings.push(format!("error_code_unparsed:{pair}"));
        }
        let previous = executions
            .len()
            .checked_sub(2)
            .and_then(|index| executions.get(index));
        let current_run = intents.get(&latest.decision_id).copied().flatten();
        let base = identity
            .as_ref()
            .map_or_else(|| recorded.clone(), |identity| identity.base.clone());
        let (terminal, run_severity, detail) = snapshot.run_failure(current_run, &failure_code)?;
        let failure_spelling = terminal
            .as_ref()
            .map_or(base.as_str(), |(spelling, _)| spelling.as_str());
        // Workflow #490 FR-1 (`contracts/policy-suspension.md`, "Lifting (R19)"): a pair of the
        // fact refresh is never held by a pause, so its paused failure is judged as any other
        // failure: never `suspended` nor `lifted`, `repeating` when it repeats.
        if failure.disposition == PolicyFailureDisposition::PausedTask
            && task_id != FACT_REFRESH_TASK_ID
        {
            let procedure_ref = procedure_refs.get(task_id);
            if procedure_ref.is_none() {
                warnings.push(format!("task_not_in_catalog:{pair}"));
            }
            // Workflow #336 PKG-S3: what the pause recorded, from its failure identity alone.
            let paused_packages = PausedPackages::of_identity(failure.failure_identity.as_deref());
            let package =
                package_json(&view, procedure_ref, &paused_packages).map_err(|_| lift_failed())?;
            let paused = json!({
                "execution_sequence": latest.sequence,
                "observed_at_unix_ms": latest.observed_at_unix_ms,
                "decision_id": latest.decision_id,
                "run_id": current_run.as_ref().map(identifier_text),
            });
            // A pause lifted by hand: a lift recorded for this pause, by the pair and its paused
            // dispatch, as the running daemon reads it (`policy_control::pause_released_signal_id`).
            let manual = manual_lifts.get(&crate::policy_control::pause_released_signal_id(
                task_id,
                instance_id,
                &latest.decision_id,
            ));
            // Workflow #361 M6: the first interrupted settlement in a row is lifted by the
            // restart that recorded it, whatever the configuration (review P5).
            let lift = if crate::policy_control::interruption_lifted_by_restart(
                &failure_code,
                failure.consecutive_same_error,
            ) {
                Some(("restart".to_owned(), "active"))
            } else if manual.is_some() {
                // The running daemon lifts it at its next check of the pair, as a lift the daemon
                // wrote itself; no package is measured.
                Some((MANUAL_LIFT.to_owned(), "next_evaluation"))
            } else if let Some(procedure_ref) = procedure_ref {
                let verdict = view
                    .lifted(procedure_ref, &latest.decision_id, &paused_packages)
                    .map_err(|_| lift_failed())?;
                if !verdict.unmeasured.is_empty() {
                    warnings.push(format!("lift_check_hash_unmeasured:{pair}"));
                }
                // A package changed in place lifts the pause at the running daemon's next check
                // of the pair, without a restart.
                verdict.lifted.map(|lift| (lift.label(), "next_evaluation"))
            } else {
                None
            };
            if let Some((lifted_by, effective)) = lift {
                let mut row = json!({
                    "task_id": task_id,
                    "instance_id": instance_id,
                    "lifted_by": lifted_by,
                    "effective": effective,
                    "paused": paused,
                    "package": package,
                });
                // A pause lifted by hand carries the word of why, when its record reads back.
                if let Some(Some(reason)) = manual {
                    row["lift_reason"] = serde_json::to_value(reason).map_err(|_| lift_failed())?;
                }
                lifted.push(row);
                continue;
            }
            // The failed execution this suspension repeats, when it counted more than one.
            let previous = previous.filter(|previous| {
                failure.consecutive_same_error > 1
                    && matches!(previous.outcome, PolicyExecutionOutcome::Failed { .. })
            });
            let previous_run =
                previous.and_then(|previous| intents.get(&previous.decision_id).copied().flatten());
            let (frames, verdict) = snapshot.frames(previous_run, current_run)?;
            if verdict == Some("different")
                && identity.as_ref().is_some_and(FailureIdentity::accumulates)
            {
                warnings.push(format!("comparison_disagrees_with_record:{pair}"));
            }
            let step = match &identity {
                Some(_) => snapshot.step(current_run, terminal.is_some())?,
                None => Value::Null,
            };
            let previous_json = previous.map(|previous| {
                json!({
                    "execution_sequence": previous.sequence,
                    "disposition": execution_disposition(&previous.outcome),
                    "run_id": previous_run.as_ref().map(identifier_text),
                })
            });
            // Coordinator ruling 6: the severity of the run's failure terminal, which is its
            // failure's category; without a terminal, the run's `runtime.failed` record's. The
            // execution record's own severity, its failure outcome's category (Workflow #378
            // A2-P), stands in only when the run has neither.
            let severity = run_severity.unwrap_or(latest.severity);
            suspended.push(json!({
                "task_id": task_id,
                "instance_id": instance_id,
                "procedure_ref": procedure_ref,
                "failure": failure.outcome,
                "failure_identity": failure.failure_identity,
                "run_failure": Outcome::relayed(failure_spelling),
                "consecutive_same_error": failure.consecutive_same_error,
                "effective_class": wire(&failure.effective_class),
                // Workflow #469 H2 (register §1.398): why the settlement paused the pair, by the
                // function the live pause takes it from, on the same execution record.
                "pause_cause": crate::policy_control::pause_cause(failure)
                    .map(crate::codes::PauseCause::as_str),
                "severity": wire(&severity),
                "paused": paused,
                "previous": previous_json,
                "step": step,
                "detail": detail,
                "package": package,
                "frames": frames,
                "lifts_when": LIFTS_WHEN,
                "takeover": format!("actinglab run start {instance_id} <package>"),
            }));
            continue;
        }
        // Repeating: a failure that does not accumulate, after a failure with its prefix.
        let Some(identity) = identity.filter(|identity| !identity.accumulates()) else {
            continue;
        };
        let Some((previous, previous_failure)) =
            previous.and_then(|previous| match &previous.outcome {
                PolicyExecutionOutcome::Failed { failure } => Some((previous, failure)),
                PolicyExecutionOutcome::Succeeded { .. }
                | PolicyExecutionOutcome::Stopped { .. } => None,
            })
        else {
            continue;
        };
        if previous_failure
            .failure_identity
            .as_deref()
            .and_then(FailureIdentity::parse)
            .is_none_or(|previous| previous.prefix() != identity.prefix())
        {
            continue;
        }
        let previous_run = intents.get(&previous.decision_id).copied().flatten();
        repeating.push(json!({
            "task_id": task_id,
            "instance_id": instance_id,
            "failure": failure.outcome,
            "failure_identity": failure.failure_identity,
            "run_failure": Outcome::relayed(failure_spelling),
            "step": snapshot.step(current_run, terminal.is_some())?,
            "latest": {
                "execution_sequence": latest.sequence,
                "run_id": current_run.as_ref().map(identifier_text),
            },
            "previous": {
                "execution_sequence": previous.sequence,
                "run_id": previous_run.as_ref().map(identifier_text),
            },
            "detail": detail,
        }));
    }
    let (clock_slots, clock_slots_total) = clock_slots(&snapshot, compiled)?;
    let packs = packs(&snapshot, &view, &procedure_refs, daemon_started_at_unix_ms)?;
    let (remedies, remedies_total) = remedies(&snapshot)?;
    let reruns = reruns(&snapshot)?;
    let (held, held_total) = held(&snapshot)?;
    // Workflow #463 U1b: the pairs' break-ins, judged by the configuration the report loaded.
    let break_in_settings = host.break_in_settings().map_err(|failure| {
        SuspensionReportError::new(
            failure.failure_code(),
            ContractLocation::ReadSuspensionConfig,
        )
        .with_outcome(|outcome| failure.with_values(outcome))
    })?;
    let break_ins = break_ins(&snapshot, break_in_settings)?;
    // RL-1c fix 1 (#411 H1): a run the budget left unread is shown without its step and frames.
    if snapshot.incomplete.get() {
        warnings.push(LEDGER_READ_INCOMPLETE.to_owned());
    }
    let mut report = json!({
        "schema_version": SCHEMA_VERSION,
        "config_path": config_path.to_string_lossy(),
        "state_root": state_root.to_string_lossy(),
        "through_sequence": through_sequence,
        "daemon_started_at_unix_ms": daemon_started_at_unix_ms,
        "suspended": suspended,
        "lifted": lifted,
        "repeating": repeating,
        "warnings": warnings,
        "clock_slots": clock_slots,
        "packs": packs,
        "remedies": remedies,
        "reruns": reruns,
        "held": held,
        "break_ins": break_ins,
    });
    if let Some(total) = clock_slots_total {
        report["clock_slots_total"] = json!(total);
    }
    if let Some(total) = remedies_total {
        report["remedies_total"] = json!(total);
    }
    if let Some(total) = held_total {
        report["held_total"] = json!(total);
    }
    Ok(report)
}

/// Workflow #386 SR-2b-2 (`contracts/policy-suspension.md`, "After a restart"): `reruns`, each
/// rerun a condition termination owes as the pair's latest value record (register L7) holds it,
/// the state the Runtime loads: `task_id`, `instance_id`, `failure_code`, `count`,
/// `expires_at_unix_ms` and `state`. `expired` once its `policy_rerun_expired` record was written
/// (an evaluation at or past its window end, on the Runtime's clock); else `waiting` when its
/// `policy_rerun_waiting` record was written (its pacing stage held it back); else `owed`.
/// Ordered by task, then instance.
///
/// SR-2b-2 fix round 2: not the ledger's latest time. That time is the maximum over every row,
/// and the ledger stamps some rows of its own by the system clock, not the Runtime's (a start's
/// prior-epoch close facts, `retention/prior_epoch.rs`); the Runtime alone judges the expiry,
/// at each evaluation, and records it.
fn reruns(snapshot: &Snapshot<'_>) -> Result<Vec<Value>, SuspensionReportError> {
    let mut latest = BTreeMap::<(String, String), Option<PolicyConditionReruns>>::new();
    for event in snapshot.query(EventQuery {
        event_type: Some(EventType::PolicyControlStateRecorded),
        ..EventQuery::default()
    })? {
        if let EventPayload::Policy(PolicyPayload::ControlStateRecorded(payload)) = event.payload()
        {
            let state = payload.state();
            latest.insert(
                (state.task_id.clone(), state.instance_id.clone()),
                state.condition_reruns.clone(),
            );
        }
    }
    let recorded = snapshot
        .query(EventQuery {
            event_type: Some(EventType::PolicyPlanningSignalObserved),
            ..EventQuery::default()
        })?
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload))
                if payload.kind() == PolicyPlanningSignalKind::GoalMissed
                    && RERUN_STATE_SIGNAL_PREFIXES
                        .iter()
                        .any(|prefix| payload.signal_id().starts_with(prefix)) =>
            {
                Some(payload.signal_id().to_owned())
            }
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    Ok(latest
        .into_iter()
        .filter_map(|((task_id, instance_id), owed)| {
            let owed = owed?;
            let written = |kind: &str| {
                recorded.contains(&crate::policy_control::owed_rerun_signal_id(
                    kind,
                    &task_id,
                    &instance_id,
                    &owed,
                ))
            };
            let state = if written("expired") {
                "expired"
            } else if written("waiting") {
                "waiting"
            } else {
                "owed"
            };
            Some(wire(&RerunRow {
                task_id,
                instance_id,
                failure_code: owed.failure_code,
                count: owed.count,
                expires_at_unix_ms: owed.expires_at_unix_ms,
                state,
            }))
        })
        .collect())
}

/// Workflow #463 U1b (`contracts/policy-suspension.md`, "`actingd suspended`"): `break_ins`, one
/// row per pair whose latest value record (register L7) carries a break-in, ordered by task, then
/// instance: the content it counts, its settled runs of `runs_needed`, the first's settlement time
/// and the time since it (`since_first_ms`, `null` without a reference) of `ms_needed`, and
/// `in_break_in`, `false` once both are reached. `runs_needed` and `ms_needed` are the
/// configuration's the report loaded (`settings`); a value set while the Runtime runs is not seen
/// here. The report measures no package: a changed package starts a new break-in at its first
/// settled run, which the row shows from then on. Fix round 2 (review item 4): the report's now
/// is the ledger's latest event, its authenticated head row, as `remedies` and `held` take it
/// (RL-1c fix 2, #411 M2); not the ledger's latest time, the maximum over every row, which counts
/// the rows the ledger stamps by the system clock and not by the Runtime's (SR-2b-2 fix round 2,
/// `reruns`), while the first settlement is a time of the Runtime's clock.
fn break_ins(
    snapshot: &Snapshot<'_>,
    (runs_needed, ms_needed): (u32, u64),
) -> Result<Vec<Value>, SuspensionReportError> {
    let mut latest = BTreeMap::new();
    for event in snapshot.query(EventQuery {
        event_type: Some(EventType::PolicyControlStateRecorded),
        ..EventQuery::default()
    })? {
        if let EventPayload::Policy(PolicyPayload::ControlStateRecorded(payload)) = event.payload()
        {
            let state = payload.state();
            latest.insert(
                (state.task_id.clone(), state.instance_id.clone()),
                state.break_in.clone(),
            );
        }
    }
    let reference_unix_ms = snapshot.selection.head_time_unix_ms();
    Ok(latest
        .into_iter()
        .filter_map(|((task_id, instance_id), break_in)| {
            let break_in = break_in?;
            let since_first_ms = reference_unix_ms
                .map(|reference| reference.saturating_sub(break_in.first_settled_at_unix_ms));
            let in_break_in =
                break_in.runs < runs_needed || since_first_ms.is_none_or(|since| since < ms_needed);
            Some(wire(&BreakInRow {
                task_id,
                instance_id,
                content_hash_prefix: break_in.content_hash,
                runs: break_in.runs,
                runs_needed,
                first_settled_at_unix_ms: break_in.first_settled_at_unix_ms,
                since_first_ms,
                ms_needed,
                in_break_in,
            }))
        })
        .collect())
}

/// One `break_ins` row (Workflow #463 U1b).
#[derive(Serialize)]
struct BreakInRow {
    task_id: String,
    instance_id: String,
    content_hash_prefix: String,
    runs: u32,
    runs_needed: u32,
    first_settled_at_unix_ms: u64,
    since_first_ms: Option<u64>,
    ms_needed: u64,
    in_break_in: bool,
}

/// One `reruns` row (Workflow #386 SR-2b-2).
#[derive(Serialize)]
struct RerunRow {
    task_id: String,
    instance_id: String,
    failure_code: CodeStr,
    count: u32,
    expires_at_unix_ms: u64,
    state: &'static str,
}

/// The `signal_id` prefixes of an owed rerun's `policy_rerun_expired` and `policy_rerun_waiting`
/// records (Workflow #386 SR-2b-2).
const RERUN_STATE_SIGNAL_PREFIXES: [&str; 2] = [
    "signal:policy_rerun:expired:",
    "signal:policy_rerun:waiting:",
];

/// The values of a copied task package suspension or lift, read back from its outcome.
#[derive(Deserialize)]
struct PackRecord {
    package_id: String,
    #[serde(default)]
    actual_digest: Option<String>,
    #[serde(default)]
    failure_code: Option<CodeStr>,
    #[serde(default)]
    runtime_commit: Option<String>,
}

/// One `packs` row.
#[derive(Serialize)]
struct PackRow {
    package_id: String,
    failure_code: Option<CodeStr>,
    runtime_commit: Option<String>,
    paused_hash_prefix: Option<String>,
    current_hash_prefix: Option<String>,
    instances: std::collections::BTreeSet<String>,
}

/// One suspended task package as the copies of the latest daemon start's evaluation give it:
/// the latest copy's values and task (its procedure's binding locates the package now), and the
/// instances it was copied for and not lifted on.
struct PackEntry {
    record: PackRecord,
    task_id: Option<String>,
    instances: std::collections::BTreeSet<String>,
}

/// Workflow #386 SR-3 (`contracts/policy-suspension.md`, "Task package suspension"): `packs`,
/// each task package suspended since the latest daemon start (every record when the start is
/// unknown) and not lifted, by `package_id`: the refusal's code, the build, the content hash
/// prefix the suspension measured and the one measured now (`null` when not measured), and the
/// instances whose pairs it defers. A suspension is memory of one daemon process, so copies from
/// before the latest start are not read.
fn packs(
    snapshot: &Snapshot<'_>,
    view: &SuspensionLiftView<'_>,
    procedure_refs: &BTreeMap<String, String>,
    daemon_started_at_unix_ms: Option<u64>,
) -> Result<Vec<Value>, SuspensionReportError> {
    let mut entries = BTreeMap::<String, PackEntry>::new();
    for event in snapshot.query(EventQuery {
        event_type: Some(EventType::PolicyPlanningSignalObserved),
        from_timestamp_unix_ms: daemon_started_at_unix_ms,
        ..EventQuery::default()
    })? {
        let EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload)) = event.payload()
        else {
            continue;
        };
        if payload.kind() != PolicyPlanningSignalKind::GoalMissed
            || !payload
                .signal_id()
                .starts_with(crate::pack_admission::SIGNAL_PREFIX)
        {
            continue;
        }
        let outcome = payload.outcome();
        let Ok(record) =
            serde_json::from_value::<PackRecord>(Value::Object(outcome.values().clone()))
        else {
            continue;
        };
        if outcome.is(SchedulingRuleHostCode::PackAdmissionSuspended) {
            let package_id = record.package_id.clone();
            let instances = entries
                .remove(&package_id)
                .map(|entry| entry.instances)
                .unwrap_or_default();
            let mut entry = PackEntry {
                record,
                task_id: payload.task_id().map(str::to_owned),
                instances,
            };
            entry.instances.insert(payload.instance_id().to_owned());
            entries.insert(package_id, entry);
        } else if outcome.is(SchedulingRuleHostCode::PackAdmissionLifted)
            && let Some(entry) = entries.get_mut(&record.package_id)
        {
            entry.instances.remove(payload.instance_id());
            if entry.instances.is_empty() {
                entries.remove(&record.package_id);
            }
        }
    }
    let mut packs = Vec::with_capacity(entries.len());
    for (package_id, entry) in entries {
        let current_hash_prefix = match entry
            .task_id
            .as_ref()
            .and_then(|task_id| procedure_refs.get(task_id))
        {
            Some(procedure_ref) => view
                .current_main_hash(procedure_ref)
                .map_err(|_| lift_failed())?,
            None => None,
        };
        let paused_hash_prefix =
            entry.record.actual_digest.as_deref().map(|digest| {
                content_hash_prefix(digest.strip_prefix("sha256:").unwrap_or(digest))
            });
        packs.push(wire(&PackRow {
            package_id,
            failure_code: entry.record.failure_code,
            runtime_commit: entry.record.runtime_commit,
            paused_hash_prefix,
            current_hash_prefix,
            instances: entry.instances,
        }));
    }
    Ok(packs)
}

/// A pause lifted by hand (`contracts/policy-suspension.md`, "Lifting (R19)"): each lift the ledger
/// holds (`goal_missed` planning signals whose `signal_id` starts with
/// `signal:task_pause:released:`), by its `signal_id`, with its word when its outcome reads it back
/// (`None` otherwise). A record is selected by its kind and prefix, never by its outcome.
fn manual_lifts(
    snapshot: &Snapshot<'_>,
) -> Result<BTreeMap<String, Option<TaskPauseLiftReason>>, SuspensionReportError> {
    let events = snapshot.query(EventQuery {
        event_type: Some(EventType::PolicyPlanningSignalObserved),
        ..EventQuery::default()
    })?;
    let mut lifts = BTreeMap::new();
    for event in &events {
        let EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload)) = event.payload()
        else {
            continue;
        };
        if payload.kind() != PolicyPlanningSignalKind::GoalMissed
            || !payload
                .signal_id()
                .starts_with(crate::policy_control::PAUSE_RELEASED_SIGNAL_PREFIX)
        {
            continue;
        }
        let reason = payload
            .outcome()
            .value("lift_reason")
            .cloned()
            .and_then(|word| serde_json::from_value::<TaskPauseLiftReason>(word).ok());
        lifts.insert(payload.signal_id().to_owned(), reason);
    }
    Ok(lifts)
}

// A lift check that could not read its own memory (a poisoned lock).
fn lift_failed() -> SuspensionReportError {
    SuspensionReportError::new(
        HostCode::RuntimeStatePoisoned,
        HostLocation::CheckSuspensionLift,
    )
}

/// The content hashes a pair was paused on and has now (Workflow #336 PKG-S3): the main
/// package's and each recorded layer's prefix (`null` when not recorded or not measurable now).
fn package_json(
    view: &SuspensionLiftView<'_>,
    procedure_ref: Option<&String>,
    paused: &PausedPackages,
) -> crate::RuntimeHostResult<Value> {
    let current_main = match procedure_ref {
        Some(procedure_ref) => view.current_main_hash(procedure_ref)?,
        None => None,
    };
    let mut layers = Vec::with_capacity(paused.layers.len());
    for layer in &paused.layers {
        let current = view.current_layer_hash(layer)?;
        layers.push(json!({
            "kind": layer.kind(),
            "package_id": view.layer_package_id(layer),
            "paused_hash_prefix": layer.hash(),
            "current_hash_prefix": current,
            "changed": current.as_deref().is_some_and(|current| current != layer.hash()),
        }));
    }
    Ok(json!({
        "paused_hash_prefix": paused.main.as_ref().map(|main| main.hash.as_str()),
        "current_hash_prefix": current_main,
        "layers": layers,
    }))
}

fn execution_disposition(outcome: &PolicyExecutionOutcome) -> Value {
    match outcome {
        PolicyExecutionOutcome::Failed {
            failure: PolicyFailureRecord { disposition, .. },
        } => wire(disposition),
        PolicyExecutionOutcome::Succeeded { .. } | PolicyExecutionOutcome::Stopped { .. } => {
            Value::Null
        }
    }
}

/// A value's wire form, as its records serialize it.
fn wire(value: &impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// One admitted dispatch of a pair: the run that settles a clock-slot record (#372 K3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct SlotDispatch {
    pub(crate) sequence: u64,
    pub(crate) admitted_at_unix_ms: u64,
}

/// One clock-slot record as the ledger holds it (#372 K2).
pub(crate) struct SlotSignal<'a> {
    pub(crate) sequence: u64,
    pub(crate) recorded_at_unix_ms: u64,
    pub(crate) signal_id: &'a str,
    pub(crate) task_id: Option<&'a str>,
    pub(crate) instance_id: &'a str,
    /// The record's outcome: its code with its values (Workflow #378 A2-P).
    pub(crate) outcome: &'a Outcome,
}

/// A clock-slot record's values, deserialized from its typed map.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ClockSlotRecord {
    code: CodeStr,
    task_id: String,
    instance_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gate_code: Option<CodeStr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    budget_dimension: Option<PolicyBudgetDimension>,
    occurrence_unix_ms: u64,
    /// Workflow #372 K4: an expired record's grace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grace_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_start_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_end_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_eligible_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_occurrence_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_run: Option<bool>,
}

/// What became of a clock slot (model-372 §3.2, §3.3): a refused or deferred record's
/// occurrence is served in the same window, served in the next one, collapsed into the next
/// occurrence, or not known yet; an owed record's selection was served or absorbed. Workflow
/// #372 K4: an expired occurrence was skipped by its clock's `missed` rule, and a superseded
/// one collapsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SlotFate {
    SameWindow,
    NextWindow,
    Collapsed,
    Pending,
    Served,
    Absorbed,
    Expired,
}

#[derive(Serialize)]
struct ClockSlotEntry {
    #[serde(flatten)]
    record: ClockSlotRecord,
    slot_fate: SlotFate,
    slot_fate_settled: bool,
    recorded_sequence: u64,
    recorded_at_unix_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_dispatch: Option<SlotDispatch>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum ParseState {
    Unparsed,
}

/// A record whose outcome does not read back; it adds no report-level warning.
#[derive(Serialize)]
struct UnparsedClockSlot<'a> {
    parse_state: ParseState,
    signal_id: &'a str,
    code: &'a CodeStr,
}

impl ClockSlotRecord {
    /// K2's outcome read back (model-372 §4.5; Workflow #378 A2-P): the code and the outcome's
    /// values except its task and alias go into a map, the payload's task and instance join
    /// them, and the record is deserialized from it. `None` when the code is not a clock-slot
    /// code, when a value is not one the record holds or has the wrong type, or when a value its
    /// code requires is absent.
    fn parse(signal: &SlotSignal<'_>) -> Option<Self> {
        let mut map = Map::new();
        map.insert(
            "code".to_owned(),
            Value::String(signal.outcome.code().as_str().to_owned()),
        );
        for (key, value) in signal.outcome.values() {
            if key != "task_id" && key != "alias" {
                map.insert(key.clone(), value.clone());
            }
        }
        for (key, value) in [
            ("task_id", signal.task_id?),
            ("instance_id", signal.instance_id),
        ] {
            if map
                .insert(key.to_owned(), Value::String(value.to_owned()))
                .is_some()
            {
                return None;
            }
        }
        let record = serde_json::from_value::<Self>(Value::Object(map)).ok()?;
        let complete = if record.code == HostCode::ClockSlotOwed.code() {
            record.window_start_unix_ms.is_some()
        } else if record.code == HostCode::ClockSlotExpired.code() {
            record.grace_ms.is_some()
        } else if record.code == HostCode::ClockSlotSuperseded.code() {
            record.next_occurrence_unix_ms.is_some()
        } else {
            (record.code == HostCode::ClockSlotRefused.code()
                || record.code == HostCode::ClockSlotDeferred.code())
                && record.gate_code.is_some()
        };
        complete.then_some(record)
    }

    /// The pair and occurrence the record names.
    fn slot(&self) -> (&str, &str, u64) {
        (&self.task_id, &self.instance_id, self.occurrence_unix_ms)
    }

    /// The fate, and whether it is settled: by the pair's next admitted dispatch, or, without
    /// one, by the reference time reaching the next occurrence. An unsettled refused or deferred
    /// record shows the fate its own `next_eligible_unix_ms` predicts. Workflow #372 K4: an
    /// expired record, and a refused or deferred one whose occurrence has an expired record
    /// (`expired`), are settled `expired`; a superseded record is settled `collapsed`.
    fn fate(
        &self,
        next_dispatch: Option<SlotDispatch>,
        reference_unix_ms: u64,
        expired: bool,
    ) -> (SlotFate, bool) {
        let reaches_next = |time: u64| {
            self.next_occurrence_unix_ms
                .is_some_and(|next_occurrence| time >= next_occurrence)
        };
        if self.code == HostCode::ClockSlotExpired.code() || expired {
            return (SlotFate::Expired, true);
        }
        if self.code == HostCode::ClockSlotSuperseded.code() {
            return (SlotFate::Collapsed, true);
        }
        if self.code == HostCode::ClockSlotOwed.code() {
            return match next_dispatch {
                Some(dispatch) if reaches_next(dispatch.admitted_at_unix_ms) => {
                    (SlotFate::Absorbed, true)
                }
                Some(_) => (SlotFate::Served, true),
                None if reaches_next(reference_unix_ms) => (SlotFate::Absorbed, true),
                None => (SlotFate::Pending, false),
            };
        }
        // A time at or after the next occurrence collapses into it; before it, the end of the
        // activity window the record was written in separates the same window from the next.
        let classify = |time: u64| {
            if reaches_next(time) {
                SlotFate::Collapsed
            } else if self.window_end_unix_ms.is_some_and(|end| time < end) {
                SlotFate::SameWindow
            } else {
                SlotFate::NextWindow
            }
        };
        match next_dispatch {
            Some(dispatch) => (classify(dispatch.admitted_at_unix_ms), true),
            None if reaches_next(reference_unix_ms) => (SlotFate::Collapsed, true),
            None => (
                self.next_eligible_unix_ms
                    .map_or(SlotFate::Pending, classify),
                false,
            ),
        }
    }
}

/// The (task, instance, occurrence) of every expired clock-slot record a report reads
/// (Workflow #372 K4).
pub(crate) type ExpiredSlots = BTreeSet<(String, String, u64)>;

/// One `clock_slots` entry: the record with its fate, `next_dispatch` when the pair was
/// admitted after it, or an unparsed entry that carries the outcome's code. A refused or
/// deferred record whose (task, instance, occurrence) is in `expired` settles as `expired`.
pub(crate) fn clock_slot_entry(
    signal: &SlotSignal<'_>,
    next_dispatch: Option<SlotDispatch>,
    reference_unix_ms: u64,
    expired: &ExpiredSlots,
) -> Value {
    match ClockSlotRecord::parse(signal) {
        Some(record) => {
            let (task_id, instance_id, occurrence) = record.slot();
            let stopped = record.code == HostCode::ClockSlotRefused.code()
                || record.code == HostCode::ClockSlotDeferred.code();
            let lapsed = stopped
                && expired.contains(&(task_id.to_owned(), instance_id.to_owned(), occurrence));
            let (slot_fate, slot_fate_settled) =
                record.fate(next_dispatch, reference_unix_ms, lapsed);
            wire(&ClockSlotEntry {
                record,
                slot_fate,
                slot_fate_settled,
                recorded_sequence: signal.sequence,
                recorded_at_unix_ms: signal.recorded_at_unix_ms,
                next_dispatch,
            })
        }
        None => wire(&UnparsedClockSlot {
            parse_state: ParseState::Unparsed,
            signal_id: signal.signal_id,
            code: signal.outcome.code(),
        }),
    }
}

/// `clock_slots` (model-372 §4.5): the clock-slot records of the 48 h before the ledger's
/// latest time, newest first and at most 200, and how many there are when the list is cut.
/// A record's next dispatch is its pair's first admitted dispatch after it in the ledger, or
/// (Workflow #372 K5) that of the task of `catalog` that continues the record's task; the
/// reference time is the ledger's latest time. #411 A24: a record's time is its producer's, not
/// its append time, so it is not monotonic in sequence (a run's diagnostic `artifact.created`
/// carries the run's start and is appended at its end); the latest time is the maximum
/// timestamp, not the last record's. Records are selected by their kind and their `signal_id`
/// prefix, never by their outcome.
fn clock_slots(
    snapshot: &Snapshot<'_>,
    catalog: &CompiledCatalog,
) -> Result<(Vec<Value>, Option<usize>), SuspensionReportError> {
    let Some(reference_unix_ms) = snapshot.latest_time() else {
        return Ok((Vec::new(), None));
    };
    let in_window = |event_type| EventQuery {
        event_type: Some(event_type),
        from_timestamp_unix_ms: Some(reference_unix_ms.saturating_sub(CLOCK_SLOT_WINDOW_MS)),
        ..EventQuery::default()
    };
    let mut dispatches = BTreeMap::<(String, String), Vec<SlotDispatch>>::new();
    for event in snapshot.query(in_window(EventType::PolicyDispatchAdmitted))? {
        if let EventPayload::Policy(PolicyPayload::DispatchAdmitted(payload)) = event.payload()
            && let Some(admission) = payload.admission()
        {
            dispatches
                .entry((
                    payload.task_id().to_owned(),
                    payload.instance_id().to_owned(),
                ))
                .or_default()
                .push(SlotDispatch {
                    sequence: event.sequence(),
                    admitted_at_unix_ms: admission.activity.admitted_at_unix_ms,
                });
        }
    }
    let events = snapshot.query(in_window(EventType::PolicyPlanningSignalObserved))?;
    let mut signals = Vec::new();
    for event in events.iter().rev() {
        let EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload)) = event.payload()
        else {
            continue;
        };
        if payload.kind() != PolicyPlanningSignalKind::GoalMissed
            || !payload.signal_id().starts_with(CLOCK_SLOT_SIGNAL_PREFIX)
        {
            continue;
        }
        // Workflow #372 K5: a record of an id the configured catalog's task continues settles
        // against the next admission of that id or of that task.
        let next_dispatch = payload.task_id().and_then(|task_id| {
            [
                Some(task_id),
                catalog.continued_by_on(task_id, payload.instance_id()),
            ]
            .into_iter()
            .flatten()
            .filter_map(|id| {
                dispatches
                    .get(&(id.to_owned(), payload.instance_id().to_owned()))
                    .and_then(|admitted| {
                        admitted
                            .iter()
                            .find(|dispatch| dispatch.sequence > event.sequence())
                            .copied()
                    })
            })
            .min_by_key(|dispatch| dispatch.sequence)
        });
        let signal = SlotSignal {
            sequence: event.sequence(),
            recorded_at_unix_ms: event.timestamp_unix_ms(),
            signal_id: payload.signal_id(),
            task_id: payload.task_id(),
            instance_id: payload.instance_id(),
            outcome: payload.outcome(),
        };
        signals.push((signal, next_dispatch));
    }
    // Workflow #372 K4: the occurrences an expired record names settle their refused and
    // deferred records as expired.
    let expired = signals
        .iter()
        .filter_map(|(signal, _)| ClockSlotRecord::parse(signal))
        .filter(|record| record.code == HostCode::ClockSlotExpired.code())
        .map(|record| {
            let (task_id, instance_id, occurrence) = record.slot();
            (task_id.to_owned(), instance_id.to_owned(), occurrence)
        })
        .collect::<ExpiredSlots>();
    let mut entries = signals
        .iter()
        .map(|(signal, next_dispatch)| {
            clock_slot_entry(signal, *next_dispatch, reference_unix_ms, &expired)
        })
        .collect::<Vec<_>>();
    let total = entries.len();
    entries.truncate(CLOCK_SLOT_LIMIT);
    Ok((entries, (total > CLOCK_SLOT_LIMIT).then_some(total)))
}

/// Workflow #411 B15 R7: the later `signal:remedy:lifted:` record of a stop's round, where the
/// ledger holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct RemedyLift {
    sequence: u64,
    at_unix_ms: u64,
}

/// One `remedies` entry of a stop whose outcome reads back.
#[derive(Serialize)]
struct RemedyEntry<'a> {
    code: &'a CodeStr,
    remedy_problem: &'a str,
    task_id: &'a str,
    instance_id: &'a str,
    outcome_key: &'a str,
    need: &'a str,
    recorded_sequence: u64,
    recorded_at_unix_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    lifted: Option<RemedyLift>,
}

/// The text values every stop code's outcome requires (`contracts/remedies.md` section 12).
const REMEDY_STOP_TEXT: [&str; 7] = [
    "task_id",
    "instance_id",
    "decision_id",
    "outcome_key",
    "need",
    "remedy_problem",
    "remedy_inputs_digest",
];
/// The text values a stop code's outcome may hold.
const REMEDY_STOP_OPTIONAL_TEXT: [&str; 2] = ["remedy_source", "capability"];
/// The integer values `policy_remedy_exhausted` also requires.
const REMEDY_EXHAUSTED_COUNTS: [&str; 3] = ["count", "limit_count", "remedy_depth"];

/// The stop's `remedy_problem`, `outcome_key` and `need`, read back from its outcome (model-b15
/// §7.5, §11): `None` when the code is not one of the three stop codes, when a value is not one
/// the code holds or has the wrong type (`remedy_problem` and `remedy_source` are tokens of their
/// vocabularies), or when a value the code requires is absent.
fn remedy_stop(outcome: &Outcome) -> Option<(&str, &str, &str)> {
    let exhausted = outcome.is(PolicyCode::PolicyRemedyExhausted);
    if !exhausted
        && !outcome.is(PolicyCode::PolicyRemedyUnchosen)
        && !outcome.is(PolicyCode::PolicyRemedyUnavailable)
    {
        return None;
    }
    let counts: &[&str] = if exhausted {
        &REMEDY_EXHAUSTED_COUNTS
    } else {
        &[]
    };
    let values = outcome.values();
    let held = |key: &str| {
        REMEDY_STOP_TEXT.contains(&key)
            || REMEDY_STOP_OPTIONAL_TEXT.contains(&key)
            || counts.contains(&key)
    };
    let text = |key: &str| values.get(key).and_then(Value::as_str);
    if !values.keys().all(|key| held(key.as_str()))
        || REMEDY_STOP_TEXT.iter().any(|key| text(key).is_none())
        || REMEDY_STOP_OPTIONAL_TEXT
            .iter()
            .any(|key| values.get(*key).is_some_and(|value| !value.is_string()))
        || counts
            .iter()
            .any(|key| values.get(*key).and_then(Value::as_u64).is_none())
    {
        return None;
    }
    let remedy_problem = text("remedy_problem")?;
    let known_source = text("remedy_source").is_none_or(|source| {
        RemedySource::ALL
            .iter()
            .any(|known| known.as_str() == source)
    });
    (known_source
        && RemedyProblem::ALL
            .iter()
            .any(|problem| problem.as_str() == remedy_problem))
    .then_some((remedy_problem, text("outcome_key")?, text("need")?))
}

/// Workflow #411 B15 R7 (`contracts/policy-suspension.md`, `remedies`; model-b15 §7.5, §7.6): the
/// stopped remedy rounds, newest first and at most 200, and how many there are when the list is
/// cut. A stop is a `signal:remedy:stopped:<hex>` record; a later `signal:remedy:lifted:<hex>`
/// record of the same round lifts it. A stop in effect is listed whatever its age, a lifted one
/// while its lift is within 48 h of the ledger's latest event. Records are selected by their kind
/// and their `signal_id` prefix, never by their outcome; a stop whose outcome does not read back,
/// or that names no task, is an unparsed entry and adds no warning.
fn remedies(snapshot: &Snapshot<'_>) -> Result<(Vec<Value>, Option<usize>), SuspensionReportError> {
    // RL-1c fix 2 (#411 M2): the ledger's latest event, its authenticated head row.
    let Some(reference_unix_ms) = snapshot.selection.head_time_unix_ms() else {
        return Ok((Vec::new(), None));
    };
    let events = snapshot.query(EventQuery {
        event_type: Some(EventType::PolicyPlanningSignalObserved),
        ..EventQuery::default()
    })?;
    let mut stops = Vec::new();
    let mut lifts = BTreeMap::<&str, Vec<RemedyLift>>::new();
    for event in &events {
        let EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload)) = event.payload()
        else {
            continue;
        };
        if payload.kind() != PolicyPlanningSignalKind::GoalMissed {
            continue;
        }
        let Some(rest) = payload
            .signal_id()
            .strip_prefix(crate::remedy::SIGNAL_PREFIX)
        else {
            continue;
        };
        if let Some(round) = rest.strip_prefix("stopped:") {
            stops.push((event, payload, round));
        } else if let Some(round) = rest.strip_prefix("lifted:") {
            lifts.entry(round).or_default().push(RemedyLift {
                sequence: event.sequence(),
                at_unix_ms: event.timestamp_unix_ms(),
            });
        }
    }
    let oldest_lift_unix_ms = reference_unix_ms.saturating_sub(REMEDY_LIFT_WINDOW_MS);
    let mut entries = Vec::new();
    for (event, payload, round) in stops.iter().rev() {
        let lifted = lifts
            .get(round)
            .and_then(|lifts| lifts.iter().find(|lift| lift.sequence > event.sequence()))
            .copied();
        if lifted.is_some_and(|lift| lift.at_unix_ms < oldest_lift_unix_ms) {
            continue;
        }
        let outcome = payload.outcome();
        entries.push(match (payload.task_id(), remedy_stop(outcome)) {
            (Some(task_id), Some((remedy_problem, outcome_key, need))) => wire(&RemedyEntry {
                code: outcome.code(),
                remedy_problem,
                task_id,
                instance_id: payload.instance_id(),
                outcome_key,
                need,
                recorded_sequence: event.sequence(),
                recorded_at_unix_ms: event.timestamp_unix_ms(),
                lifted,
            }),
            _ => wire(&UnparsedClockSlot {
                parse_state: ParseState::Unparsed,
                signal_id: payload.signal_id(),
                code: outcome.code(),
            }),
        });
    }
    let total = entries.len();
    entries.truncate(REMEDY_LIMIT);
    Ok((entries, (total > REMEDY_LIMIT).then_some(total)))
}

/// Workflow #438 HELD-1: the end of a hold, where the ledger holds it: the `task_held_ended`
/// record of the same `<hex>`, its place, its `held_end` and, but for `restarted`, its
/// `held_for_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct HeldEndRecord {
    sequence: u64,
    at_unix_ms: u64,
    held_end: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    held_for_ms: Option<u64>,
}

/// Workflow #438 HELD-1: one `held` entry of a held record whose outcome reads back.
#[derive(Serialize)]
struct HeldEntry<'a> {
    code: &'a CodeStr,
    task_id: &'a str,
    instance_id: &'a str,
    gate_code: CodeStr,
    held_state: &'static str,
    held_since_unix_ms: u64,
    held_for_ms: u64,
    held_after_ms: u64,
    recorded_sequence: u64,
    recorded_at_unix_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    ended: Option<HeldEndRecord>,
}

/// The values a `task_held` outcome holds (`contracts/scheduling/README.md`, "Held records").
const HELD_VALUES: [&str; 7] = [
    "task_id",
    "alias",
    "gate_code",
    "held_state",
    "held_since_unix_ms",
    "held_for_ms",
    "held_after_ms",
];
/// The values a `task_held_ended` outcome holds.
const HELD_END_VALUES: [&str; 6] = [
    "task_id",
    "alias",
    "gate_code",
    "held_since_unix_ms",
    "held_end",
    "held_for_ms",
];

/// A held record's values read back: its gate code, `held_state` token and three times. `None`
/// when the code is not `task_held`, a value is not one it holds or has the wrong type, a value
/// it requires is absent, its task or alias is not the record's own, or a token is no word of its
/// vocabulary.
fn held_values(
    outcome: &Outcome,
    task_id: &str,
    instance_id: &str,
) -> Option<(CodeStr, &'static str, u64, u64, u64)> {
    let values = outcome.values();
    if !outcome.is(crate::codes::TaskHeldCode::Held)
        || !values.keys().all(|key| HELD_VALUES.contains(&key.as_str()))
    {
        return None;
    }
    let text = |key: &str| values.get(key).and_then(Value::as_str);
    let time = |key: &str| values.get(key).and_then(Value::as_u64);
    if text("task_id") != Some(task_id) || text("alias") != Some(instance_id) {
        return None;
    }
    let gate_code = values
        .get("gate_code")
        .filter(|value| value.is_string())
        .and_then(|value| serde_json::from_value::<CodeStr>(value.clone()).ok())?;
    let held_state = crate::codes::HeldState::ALL
        .iter()
        .map(|state| state.as_str())
        .find(|token| text("held_state") == Some(*token))?;
    Some((
        gate_code,
        held_state,
        time("held_since_unix_ms")?,
        time("held_for_ms")?,
        time("held_after_ms")?,
    ))
}

/// An end record's `held_end` token and `held_for_ms`, read back: `None` when the code is not
/// `task_held_ended`, a value is not one it holds or has the wrong type, or `held_end` is absent
/// or no word of its vocabulary.
fn held_end_values(outcome: &Outcome) -> Option<(&'static str, Option<u64>)> {
    let values = outcome.values();
    if !outcome.is(crate::codes::TaskHeldCode::Ended)
        || !values
            .keys()
            .all(|key| HELD_END_VALUES.contains(&key.as_str()))
    {
        return None;
    }
    let held_end = crate::codes::HeldEnd::ALL
        .iter()
        .map(|end| end.as_str())
        .find(|token| values.get("held_end").and_then(Value::as_str) == Some(*token))?;
    let held_for_ms = match values.get("held_for_ms") {
        None => None,
        Some(value) => Some(value.as_u64()?),
    };
    Some((held_end, held_for_ms))
}

/// Workflow #438 HELD-1 (`contracts/scheduling/README.md`, "Held records", "Where a person reads
/// it"; `contracts/policy-suspension.md`, `held`): the held records, newest first and at most
/// 200, and how many there are when the list is cut. A held record is a
/// `signal:task_held:held:<hex>` record; the first later `signal:task_held:ended:<hex>` record
/// of the same `<hex>` is its end. A hold still open is listed whatever its age, an ended one
/// while its end is within 48 h of the ledger's latest event. Records are selected by their kind
/// and their `signal_id` prefix, never by their outcome; a held record whose outcome does not
/// read back, or that names no task, is an unparsed entry and adds no warning.
fn held(snapshot: &Snapshot<'_>) -> Result<(Vec<Value>, Option<usize>), SuspensionReportError> {
    use crate::policy_host::held::{ENDED_SIGNAL_PREFIX, HELD_SIGNAL_PREFIX};

    let Some(reference_unix_ms) = snapshot.selection.head_time_unix_ms() else {
        return Ok((Vec::new(), None));
    };
    let events = snapshot.query(EventQuery {
        event_type: Some(EventType::PolicyPlanningSignalObserved),
        ..EventQuery::default()
    })?;
    let mut records = Vec::new();
    let mut ends = BTreeMap::<&str, Vec<(u64, u64, &Outcome)>>::new();
    for event in &events {
        let EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload)) = event.payload()
        else {
            continue;
        };
        if payload.kind() != PolicyPlanningSignalKind::GoalMissed {
            continue;
        }
        if let Some(hex) = payload.signal_id().strip_prefix(HELD_SIGNAL_PREFIX) {
            records.push((event, payload, hex));
        } else if let Some(hex) = payload.signal_id().strip_prefix(ENDED_SIGNAL_PREFIX) {
            ends.entry(hex).or_default().push((
                event.sequence(),
                event.timestamp_unix_ms(),
                payload.outcome(),
            ));
        }
    }
    let oldest_end_unix_ms = reference_unix_ms.saturating_sub(HELD_END_WINDOW_MS);
    let mut entries = Vec::new();
    for (event, payload, hex) in records.iter().rev() {
        let end = ends
            .get(hex)
            .and_then(|ends| {
                ends.iter()
                    .find(|(sequence, _, _)| *sequence > event.sequence())
            })
            .copied();
        if end.is_some_and(|(_, at_unix_ms, _)| at_unix_ms < oldest_end_unix_ms) {
            continue;
        }
        let ended = end.and_then(|(sequence, at_unix_ms, outcome)| {
            held_end_values(outcome).map(|(held_end, held_for_ms)| HeldEndRecord {
                sequence,
                at_unix_ms,
                held_end,
                held_for_ms,
            })
        });
        let outcome = payload.outcome();
        let read = payload.task_id().and_then(|task_id| {
            held_values(outcome, task_id, payload.instance_id()).map(|values| (task_id, values))
        });
        entries.push(match read {
            // An end that does not read back is shown as none: the entry is then listed open.
            Some((
                task_id,
                (gate_code, held_state, held_since_unix_ms, held_for_ms, held_after_ms),
            )) => wire(&HeldEntry {
                code: outcome.code(),
                task_id,
                instance_id: payload.instance_id(),
                gate_code,
                held_state,
                held_since_unix_ms,
                held_for_ms,
                held_after_ms,
                recorded_sequence: event.sequence(),
                recorded_at_unix_ms: event.timestamp_unix_ms(),
                ended,
            }),
            None => wire(&UnparsedClockSlot {
                parse_state: ParseState::Unparsed,
                signal_id: payload.signal_id(),
                code: outcome.code(),
            }),
        });
    }
    let total = entries.len();
    entries.truncate(HELD_LIMIT);
    Ok((entries, (total > HELD_LIMIT).then_some(total)))
}
