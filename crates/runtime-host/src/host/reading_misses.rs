// SPDX-License-Identifier: AGPL-3.0-only

//! MARK-LOUD (the coordinator's ruling of 12-13; `contracts/resource-readings.md`, "A reading the
//! run left unresolved"): a run that succeeds while a reading it declares gave none still
//! succeeds, and the host says so in the ledger and in the daemon's log whenever that reading's
//! state changed since the last successful run that judged it.
//!
//! - The run object notes each reading the run judged, in the order it first judged each
//!   ([`RunReadings`]): a mark (`ResourceReadings`), an adjustment's amount
//!   (`ResourceAdjustments`) and a list (`ListReading`). A reading judged more than once in one
//!   run (a page passed again) counts as read when any judgement read it, else as not read with
//!   the problem of its last miss. A reading the run did not judge (its page not reached, its key
//!   not requested) is not noted. A list that does not declare `on_unresolved: warn` fails its
//!   run at its miss, so only a list that warns reaches a success unread.
//! - Once the run's success terminal is committed, before its lease ends, the host compares them
//!   with what it holds of the readings of the instance's package that were not read
//!   ([`ReadingMisses`], memory only: a start holds none). A reading not read now that it does not
//!   hold as not read (read last, or nothing held since the start), or held with another problem,
//!   makes the run's one Warning `runtime.failed` (`contained_task_resource_reading_unresolved`:
//!   the first such reading on top, every reading the run did not read in `reading_misses`); a
//!   reading read now that it holds as not read makes the run's one info `runtime.failed`
//!   (`contained_task_resource_reading_recovered`, each such reading with the problem of its last
//!   miss). Each record is under the run's links and handed to the daemon's log.
//! - A run that fails or is cancelled notes nothing in the memory and writes nothing: its
//!   readings go with its run object. The run's receipt, terminal and facts are as before.
//!
//! The memory is a leaf lock: it is released before either record is appended, so it is never
//! held under the fact write gate or any other lock of the host.

use super::*;
use actingcommand_contract::outcome::Record;
use actingcommand_execution_kernel::{ExecutionKernelCode, ResourceReadingProblem};

/// MARK-LOUD: which declaration a reading of a run is; a reading's id is unique within its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ReadingKind {
    /// A mark of `resource_readings`, by its `id`.
    Mark,
    /// An adjustment's amount, by the adjustment's `id`.
    Adjustment,
    /// A list: a `read_list` step's, by its operation's id, or a field list's, by its `id`.
    List,
}

/// One reading a run judged: its id and key as its warning names them, and the problem of its
/// last miss, none once it was read.
#[derive(Debug, Clone)]
struct RunReading {
    kind: ReadingKind,
    reading_id: String,
    fact_key: String,
    problem: Option<ResourceReadingProblem>,
}

/// MARK-LOUD: the readings one run judged, in the order it first judged each.
#[derive(Debug, Default)]
pub(super) struct RunReadings(Vec<RunReading>);

impl RunReadings {
    /// The run read the reading `reading_id` of `kind`, of the key `fact_key`.
    pub(super) fn read(&mut self, kind: ReadingKind, reading_id: &str, fact_key: &str) {
        self.judged(kind, reading_id, fact_key, None);
    }

    /// The run judged the reading `reading_id` of `kind`, of the key `fact_key`, and it gave no
    /// reading, for `problem`.
    pub(super) fn missed(
        &mut self,
        kind: ReadingKind,
        reading_id: &str,
        fact_key: &str,
        problem: ResourceReadingProblem,
    ) {
        self.judged(kind, reading_id, fact_key, Some(problem));
    }

    fn judged(
        &mut self,
        kind: ReadingKind,
        reading_id: &str,
        fact_key: &str,
        problem: Option<ResourceReadingProblem>,
    ) {
        match self
            .0
            .iter_mut()
            .find(|reading| reading.kind == kind && reading.reading_id == reading_id)
        {
            // Once read, a reading stays read in its run; a later miss replaces an earlier one.
            Some(reading) => {
                if reading.problem.is_some() {
                    reading.problem = problem;
                }
            }
            None => self.0.push(RunReading {
                kind,
                reading_id: reading_id.to_owned(),
                fact_key: fact_key.to_owned(),
                problem,
            }),
        }
    }
}

/// The key of one reading in the host's memory: the instance's alias, the package's id, and the
/// reading's kind and id.
type ReadingKey = (String, String, ReadingKind, String);

/// MARK-LOUD: per instance and package, the readings that the last successful run that judged
/// them did not read, each with the problem it gave. Memory only: a start holds none. A leaf lock.
#[derive(Debug, Default)]
pub(super) struct ReadingMisses(BTreeMap<ReadingKey, ResourceReadingProblem>);

/// One reading a record names: its id, its key and a problem.
#[derive(Debug, Clone)]
struct NamedReading {
    reading_id: String,
    fact_key: String,
    problem: ResourceReadingProblem,
}

impl NamedReading {
    /// The reading as one record of `reading_misses`.
    fn record(&self) -> Record {
        Record::new()
            .reading_id(self.reading_id.as_str())
            .fact_key(self.fact_key.as_str())
            .reading_problem(self.problem)
    }
}

/// What one successful run's readings changed of [`ReadingMisses`].
#[derive(Debug, Default)]
struct ReadingChanges {
    /// The readings the run did not read and the memory did not hold so, or held with another
    /// problem, in the run's order.
    newly: Vec<NamedReading>,
    /// Every reading the run did not read, in the run's order.
    unresolved: Vec<NamedReading>,
    /// The readings the run read that the memory held as not read, each with that problem.
    recovered: Vec<NamedReading>,
}

impl ReadingMisses {
    /// Notes the readings of one successful run of the package `package_id` on the instance
    /// `instance_alias` and answers what they changed.
    fn note(
        &mut self,
        instance_alias: &str,
        package_id: &str,
        readings: &RunReadings,
    ) -> ReadingChanges {
        let mut changes = ReadingChanges::default();
        for reading in &readings.0 {
            let key = (
                instance_alias.to_owned(),
                package_id.to_owned(),
                reading.kind,
                reading.reading_id.clone(),
            );
            let named = |problem| NamedReading {
                reading_id: reading.reading_id.clone(),
                fact_key: reading.fact_key.clone(),
                problem,
            };
            match reading.problem {
                Some(problem) => {
                    if self.0.insert(key, problem) != Some(problem) {
                        changes.newly.push(named(problem));
                    }
                    changes.unresolved.push(named(problem));
                }
                None => {
                    if let Some(before) = self.0.remove(&key) {
                        changes.recovered.push(named(before));
                    }
                }
            }
        }
        changes
    }
}

impl HostShared {
    /// MARK-LOUD: after the success terminal of the run of request `request_id`, of the package
    /// `package_id` on the instance `instance_alias`, what its `readings` changed of the readings
    /// the host holds as not read: one Warning `runtime.failed`
    /// (`contained_task_resource_reading_unresolved`) when a reading the run did not read is newly
    /// so, or with another problem, and one info `runtime.failed`
    /// (`contained_task_resource_reading_recovered`) when a reading held as not read was read;
    /// each under the run's `links` and handed to the daemon's log. A record the ledger refused is
    /// that refusal, which stops the Runtime as any refused record does (the memory holds the
    /// run's readings already); a broken lock of the memory is the Runtime's failure too.
    pub(super) fn record_run_readings(
        &self,
        instance_alias: &str,
        package_id: &str,
        request_id: RequestId,
        readings: &RunReadings,
        links: &EventLinksDraft,
    ) -> Result<(), RequestFailure> {
        if readings.0.is_empty() {
            return Ok(());
        }
        let changes = lock(&self.reading_misses, ContractLocation::RunContainedTask)
            .map_err(RequestFailure::poison_without_terminal)?
            .note(instance_alias, package_id, readings);
        let request = crate::failure_identity::identifier_text(&request_id);
        let described = |outcome: Outcome, first: &NamedReading, named: &[NamedReading]| {
            outcome
                .operation(ContractLocation::RunContainedTask)
                .reading_id(first.reading_id.as_str())
                .fact_key(first.fact_key.as_str())
                .reading_problem(first.problem)
                .reading_misses(named.iter().map(NamedReading::record))
                .instance_id(instance_alias)
                .package_id(package_id)
                .request_id(request.as_str())
        };
        if let Some(first) = changes.newly.first() {
            self.record_reading_change(
                EventSeverity::Warning,
                links.clone(),
                described(
                    Outcome::new(ExecutionKernelCode::ContainedTaskResourceReadingUnresolved),
                    first,
                    &changes.unresolved,
                ),
            )?;
        }
        if let Some(first) = changes.recovered.first() {
            self.record_reading_change(
                EventSeverity::Info,
                links.clone(),
                described(
                    Outcome::new(HostCode::ContainedTaskResourceReadingRecovered),
                    first,
                    &changes.recovered,
                ),
            )?;
        }
        Ok(())
    }

    /// MARK-LOUD: one record of [`Self::record_run_readings`], as a breach's warning is written
    /// (`HostShared::warn_run_breach`): a `runtime.failed` record of `severity` under `links`,
    /// then the same outcome in the daemon's log.
    fn record_reading_change(
        &self,
        severity: EventSeverity,
        links: EventLinksDraft,
        outcome: Outcome,
    ) -> Result<(), RequestFailure> {
        let operation: Location = ContractLocation::RunContainedTask.into();
        self.append_event(
            severity,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new(
                    "contained_task",
                    operation,
                    "runtime_host",
                    operation.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        self.fatal.report_warning(&outcome);
        Ok(())
    }
}
