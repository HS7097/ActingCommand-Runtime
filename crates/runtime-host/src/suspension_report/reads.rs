// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.205 (`contracts/policy-suspension.md`, "`actingd suspended`"): what the report reads
//! of the state root, and from where, so that the time it takes follows the number of dispatch pairs
//! and the last two days' activity, not the ledger's length:
//!
//! - **Each pair's latest state** from the value record the derived index names for it
//!   (`decision_memory/<instance>/<task>` of `ledger_index`, `contracts/ledger-observer.md`): its
//!   owed rerun, its break-in and the sequences of its latest dispatches. The latest execution is
//!   read at those sequences and by its run's link index; the one before it, which the report shows
//!   only for a failure that repeats, by the run index, which may lag the ledger and then tells
//!   nothing. Executions recorded after the latest value record (a crash between the two, or a
//!   ledger without value records) are read by their type, as a start applies them.
//! - **The planning signals** of the range the report says (`signals_since`): since the latest daemon
//!   start, and the 48 h before the ledger's latest event, newest first.
//! - **A single signal** of any age (a pause lifted by hand, what became of an owed rerun) by its id
//!   in the State projection the Runtime writes with the record.
//! - **A shown run's own rows** by its link index.
//!
//! Every read ends at the report's deadline with what it had read (`LedgerReportReader`), and what
//! it did not read is told apart from what is not there ([`Found`]).

use super::{SuspendedReadBudget, SuspensionReportError, ledger_unavailable};
use crate::codes::HostCode;
use crate::failure_identity::{FAILURE_ROW_TYPES, verified_capture_frame};
use actingcommand_contract::{
    EventPayload, EventSeverity, EventType, PolicyControlStateRecord, PolicyExecutionOutcome,
    PolicyJournalDispatchRecord, PolicyPayload, PolicyPlanningSignalEventData,
    PolicyPlanningSignalKind, RunId, RuntimePayload,
};
use actingcommand_ledger::{
    GlobalLedgerError, LedgerArtifactReference, LedgerIndexRole, LedgerReportEnd, LedgerReportLink,
    LedgerReportOrder, LedgerReportReader, LedgerReportWalk, PersistedEvent,
};
use actingcommand_runtime_database::RuntimeDatabase;
use actingcommand_runtime_state::RuntimeStateStore;
use std::cell::Cell;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

/// The planning signals the report reads whole reach back this far before the ledger's latest event,
/// and to the latest daemon start when that is earlier (#372 K3's span of `clock_slots`).
pub(super) const SIGNAL_WINDOW_MS: u64 = 48 * 60 * 60 * 1000;
/// The keys of the pairs' value records in the derived index.
const DECISION_MEMORY: &str = "decision_memory/";
/// The key of the latest daemon start's record in the derived index.
const LAST_START: &str = "last_start";
/// The records one page of a walk by type reads.
const PAGE_ROWS: usize = 256;
/// The dispatches of a task, of every instance, one look back reads at a time, and how many times at
/// most it does: by the tunables rule configuration keys with these defaults; they stay constants
/// until the `actingd-config` revision that adds them. A pair whose run before the latest lies
/// further back is not told (`ledger_read_incomplete`).
const LOOK_BACK_ROWS: usize = 64;
const LOOK_BACK_PAGES: usize = 16;

/// A dispatch pair: its task and its instance.
pub(super) type Pair = (String, String);

/// What one read found.
pub(super) enum Found<T> {
    Read(T),
    /// The ledger holds no such record.
    Absent,
    /// It was not read: the deadline passed, or the index that would tell does not reach it.
    Unread,
}

/// One recorded `policy.execution_recorded` of a pair, with its dispatch.
#[derive(Debug, Clone)]
pub(super) struct Execution {
    pub(super) sequence: u64,
    /// UNSET-2 (register §1.296, ruling L1): the sequence of its dispatch's intent, by which a
    /// pair's executions are ordered (admission order); 0 when the ledger holds no intent for it.
    pub(super) intent_sequence: u64,
    /// The run its dispatch's intent names.
    pub(super) run_id: Option<RunId>,
    pub(super) severity: EventSeverity,
    pub(super) decision_id: String,
    pub(super) observed_at_unix_ms: u64,
    pub(super) outcome: PolicyExecutionOutcome,
}

impl Execution {
    /// The execution record `event` of the dispatch whose intent is at `intent_sequence`, with its
    /// pair; `None` for another record.
    fn of(
        event: &PersistedEvent,
        intent_sequence: u64,
        run_id: Option<RunId>,
    ) -> Option<(Pair, Self)> {
        let EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) = event.payload()
        else {
            return None;
        };
        Some((
            (
                payload.task_id().to_owned(),
                payload.instance_id().to_owned(),
            ),
            Self {
                sequence: event.sequence(),
                intent_sequence,
                run_id,
                severity: event.severity(),
                decision_id: payload.decision_id().to_owned(),
                observed_at_unix_ms: payload.observed_at_unix_ms(),
                outcome: payload.policy_result().clone(),
            },
        ))
    }
}

/// The pairs' latest value records (register L7), newest first, and whether every one was read.
pub(super) struct Controls {
    pub(super) rows: Vec<(u64, PolicyControlStateRecord)>,
    pub(super) whole: bool,
}

/// Where the execution before a pair's latest is.
enum Before {
    /// It is known: that one, or there is none the report would show.
    Known(Option<Box<Execution>>),
    /// By the run index, before the latest one's intent.
    LookBack,
}

/// A pair's latest execution that is its success or its failure: a late settlement and a stopped run
/// leave the pair as it was.
pub(super) struct PairLatest {
    pub(super) pair: Pair,
    pub(super) latest: Execution,
    before: Before,
}

/// The pairs whose latest execution was read, whether that is every pair, and whether it is every
/// pair but for some that are not paused and may repeat (`repeats_whole` false).
pub(super) struct Pairs {
    pub(super) rows: Vec<PairLatest>,
    pub(super) whole: bool,
    pub(super) repeats_whole: bool,
}

/// The `goal_missed` planning signals of the report's range that it lists, in ledger order, and
/// whether the whole range was read: a read the deadline cut holds its newest ones.
pub(super) struct Signals {
    pub(super) events: Vec<PersistedEvent>,
    pub(super) whole: bool,
}

/// The admitted dispatches after a record, in ledger order, and the sequence down to which they were
/// read; `None` when all were.
pub(super) struct Admissions {
    pub(super) events: Vec<PersistedEvent>,
    pub(super) read_down_to: Option<u64>,
}

/// The reads of one report (see the module's documentation).
pub(super) struct Reads<'a> {
    ledger: LedgerReportReader,
    state: RuntimeStateStore,
    state_root: &'a Path,
    /// The latest daemon start's record: its sequence and its time.
    start: Option<(u64, u64)>,
    /// Whether anything the report shows was left unread.
    left_out: Cell<bool>,
    /// Whether the latest execution of a pair that is not paused was left unread ([`Pairs`]).
    repeat_left_out: Cell<bool>,
}

type Read<T> = Result<T, SuspensionReportError>;

impl<'a> Reads<'a> {
    /// Opens the state root's database read-only and pins its ledger's head, with the index rows the
    /// report reads; `None` when the deadline passed first.
    pub(super) fn open(
        state_root: &'a Path,
        budget: SuspendedReadBudget,
        deadline: Instant,
    ) -> Read<Option<Self>> {
        let database = RuntimeDatabase::open_existing_unchecked(state_root)
            .map(Arc::new)
            .map_err(|error| ledger_unavailable(state_root, error.code().as_str()))?;
        let unavailable = |error: GlobalLedgerError| ledger_unavailable(state_root, error.code());
        let Some(ledger) = LedgerReportReader::open(
            Arc::clone(&database),
            &[
                (LedgerIndexRole::State, DECISION_MEMORY),
                (LedgerIndexRole::Lifecycle, LAST_START),
            ],
            deadline,
            budget.check_vm_steps,
        )
        .map_err(unavailable)?
        else {
            return Ok(None);
        };
        let started = ledger
            .index_records(LedgerIndexRole::Lifecycle, LAST_START)
            .map_err(unavailable)?;
        if started.end == LedgerReportEnd::DeadlinePassed {
            return Ok(None);
        }
        let start = started
            .rows
            .first()
            .map(|row| (row.event.sequence(), row.event.timestamp_unix_ms()));
        Ok(Some(Self {
            ledger,
            state: RuntimeStateStore::reading_rows(database),
            state_root,
            start,
            left_out: Cell::new(false),
            repeat_left_out: Cell::new(false),
        }))
    }

    pub(super) fn head_sequence(&self) -> u64 {
        self.ledger.head_sequence()
    }

    /// The time of the ledger's latest event, its authenticated head row (RL-1c fix 2, #411 M2).
    pub(super) fn head_time_unix_ms(&self) -> Option<u64> {
        self.ledger.head_time_unix_ms()
    }

    /// The ledger's latest time (#411 A24): its maximum timestamp, not the last record's.
    pub(super) fn latest_time_unix_ms(&self) -> Option<u64> {
        self.ledger.latest_time_unix_ms()
    }

    /// The latest daemon start's record: its sequence and its time.
    pub(super) const fn start(&self) -> Option<(u64, u64)> {
        self.start
    }

    /// The time the report's range of planning signals reaches back to; `None` for an empty ledger.
    pub(super) fn signals_since_unix_ms(&self) -> Option<u64> {
        self.head_time_unix_ms()
            .map(|head| head.saturating_sub(SIGNAL_WINDOW_MS))
    }

    pub(super) fn deadline_passed(&self) -> bool {
        self.ledger.deadline_passed()
    }

    /// Something the report shows was left unread.
    pub(super) fn leave_out(&self) {
        self.left_out.set(true);
    }

    pub(super) fn left_out(&self) -> bool {
        self.left_out.get()
    }

    fn unavailable(&self, error: &GlobalLedgerError) -> SuspensionReportError {
        ledger_unavailable(self.state_root, error.code())
    }

    /// The pairs' latest value records.
    pub(super) fn controls(&self) -> Read<Controls> {
        let read = self
            .ledger
            .index_records(LedgerIndexRole::State, DECISION_MEMORY)
            .map_err(|error| self.unavailable(&error))?;
        Ok(Controls {
            whole: read.end == LedgerReportEnd::Whole,
            rows: read
                .rows
                .into_iter()
                .filter_map(|row| match row.event.payload() {
                    EventPayload::Policy(PolicyPayload::ControlStateRecorded(payload)) => {
                        Some((row.event.sequence(), payload.state().clone()))
                    }
                    _ => None,
                })
                .collect(),
        })
    }

    /// Every record of `event_type` after the record `after`, newest first; `None` when the deadline
    /// passed first.
    fn newest_after(&self, event_type: EventType, after: u64) -> Read<Option<Vec<PersistedEvent>>> {
        let mut events = Vec::new();
        let end = self
            .ledger
            .walk(
                &LedgerReportWalk {
                    event_type,
                    after,
                    through: self.head_sequence(),
                    order: LedgerReportOrder::NewestFirst,
                    page_rows: PAGE_ROWS,
                },
                &mut |page| {
                    events.extend(page);
                    true
                },
            )
            .map_err(|error| self.unavailable(&error))?;
        Ok((end == LedgerReportEnd::Whole).then_some(events))
    }

    /// The pairs' latest executions: each pair of `controls` by its value record, newest first, with
    /// the executions recorded after the latest value record, and before them the pairs only those
    /// name.
    pub(super) fn pairs(&self, controls: &Controls) -> Read<Pairs> {
        let through = controls.rows.first().map_or(0, |(sequence, _)| *sequence);
        // An execution after the value records that was not read may be any pair's latest.
        let Some(mut tail) = self.executions_after(through)? else {
            return Ok(Pairs {
                rows: Vec::new(),
                whole: false,
                repeats_whole: false,
            });
        };
        let named = controls
            .rows
            .iter()
            .flat_map(|(_, state)| latest_dispatches(state))
            .map(|dispatch| dispatch.intent_sequence)
            .collect::<Vec<_>>();
        let read = self
            .ledger
            .at(&named)
            .map_err(|error| self.unavailable(&error))?;
        let intents = read
            .rows
            .into_iter()
            .map(|event| (event.sequence(), event))
            .collect::<BTreeMap<_, _>>();
        let mut rows = Vec::new();
        let mut whole = controls.whole;
        for (_, state) in &controls.rows {
            let pair = (state.task_id.clone(), state.instance_id.clone());
            let recorded = tail.remove(&pair).unwrap_or_default();
            match self.latest_of(&pair, &latest_dispatches(state), recorded, &intents)? {
                Found::Read(latest) => rows.push(latest),
                Found::Absent => {}
                Found::Unread => whole = false,
            }
        }
        // A pair without a value record: its executions are all among those read.
        let mut unrecorded = tail
            .into_iter()
            .filter_map(|(pair, executions)| {
                let mut executions = executions.into_iter();
                let latest = executions.next()?;
                Some(PairLatest {
                    pair,
                    latest,
                    before: Before::Known(executions.next().map(Box::new)),
                })
            })
            .collect::<Vec<_>>();
        unrecorded.append(&mut rows);
        Ok(Pairs {
            rows: unrecorded,
            whole,
            repeats_whole: whole && !self.repeat_left_out.get(),
        })
    }

    /// The executions recorded after the record `after` that count for their pairs, each pair's in
    /// admission order, newest first; `None` when they were not all read.
    fn executions_after(&self, after: u64) -> Read<Option<BTreeMap<Pair, Vec<Execution>>>> {
        let Some(recorded) = self.newest_after(EventType::PolicyExecutionRecorded, after)? else {
            return Ok(None);
        };
        let mut intents = BTreeMap::new();
        if !recorded.is_empty() {
            let Some(read) = self.newest_after(EventType::PolicyDispatchIntent, after)? else {
                return Ok(None);
            };
            for event in &read {
                if let Some(decision_id) = intent_decision(event) {
                    intents.insert(
                        decision_id.to_owned(),
                        (event.sequence(), event.links().run_id().copied()),
                    );
                }
            }
        }
        let mut pairs = BTreeMap::<Pair, Vec<Execution>>::new();
        for event in &recorded {
            let (intent_sequence, run_id) = match self.intent_of(event, &intents)? {
                Found::Read(intent) => intent,
                Found::Absent => (0, None),
                Found::Unread => return Ok(None),
            };
            let Some((pair, execution)) = Execution::of(event, intent_sequence, run_id) else {
                continue;
            };
            match self.counts(&execution)? {
                Found::Read(()) => pairs.entry(pair).or_default().push(execution),
                Found::Absent => {}
                Found::Unread => return Ok(None),
            }
        }
        // UNSET-2 (register §1.296, ruling L1): in admission order, by their dispatch intents'
        // sequences, so a run settled after the pair's later runs is not its latest.
        for executions in pairs.values_mut() {
            executions
                .sort_by_key(|execution| Reverse((execution.intent_sequence, execution.sequence)));
        }
        Ok(Some(pairs))
    }

    /// The intent of the execution record `event` and its run: one of `read`, or by the run's links
    /// one recorded before them.
    fn intent_of(
        &self,
        event: &PersistedEvent,
        read: &BTreeMap<String, (u64, Option<RunId>)>,
    ) -> Read<Found<(u64, Option<RunId>)>> {
        let EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) = event.payload()
        else {
            return Ok(Found::Absent);
        };
        if let Some(intent) = read.get(payload.decision_id()) {
            return Ok(Found::Read(*intent));
        }
        let Some(run_id) = event.links().run_id().copied() else {
            return Ok(Found::Absent);
        };
        let Some(linked) = self.run_records(
            run_id,
            &[EventType::PolicyDispatchIntent],
            (0, event.sequence()),
        )?
        else {
            return Ok(Found::Unread);
        };
        Ok(linked
            .iter()
            .find(|intent| intent_decision(intent) == Some(payload.decision_id()))
            .map_or(Found::Absent, |intent| {
                Found::Read((intent.sequence(), Some(run_id)))
            }))
    }

    fn run_records(
        &self,
        run_id: RunId,
        event_types: &[EventType],
        range: (u64, u64),
    ) -> Read<Option<Vec<PersistedEvent>>> {
        self.ledger
            .linked_records(LedgerReportLink::Run(run_id), event_types, range)
            .map_err(|error| self.unavailable(&error))
    }

    /// Whether `execution` counts for its pair (`Absent`: it does not). Workflow #429 R-6b (register
    /// §1.314 R6B-8): a stopped run is neither a failure nor a pause of its pair. UNSET-2 (register
    /// §1.296, ruling L2): neither is a late settlement, one that settles its run as interrupted
    /// after an earlier start refused to settle that run (the run's
    /// `policy_settlement_dispatch_unsettled` record before the execution record): the pair is what
    /// it would be if its run did not exist.
    fn counts(&self, execution: &Execution) -> Read<Found<()>> {
        if matches!(execution.outcome, PolicyExecutionOutcome::Stopped { .. }) {
            return Ok(Found::Absent);
        }
        let Some(run_id) = execution.run_id else {
            return Ok(Found::Read(()));
        };
        if !crate::policy_host::settled_as_interrupted(&execution.outcome) {
            return Ok(Found::Read(()));
        }
        let Some(failures) = self.run_records(
            run_id,
            &[EventType::RuntimeFailed],
            (execution.intent_sequence, execution.sequence),
        )?
        else {
            return Ok(Found::Unread);
        };
        let late = failures.iter().any(|event| {
            matches!(
                event.payload(),
                EventPayload::Runtime(RuntimePayload::Failed(record))
                    if record.outcome().is(HostCode::PolicySettlementDispatchUnsettled)
            )
        });
        Ok(if late { Found::Absent } else { Found::Read(()) })
    }

    /// The latest execution that counts of `pair`: among `recorded` (newest first) and the
    /// dispatches its value record names (`named`, their intents among `intents`), or, when each of
    /// those was stopped or settled late, the one before them.
    fn latest_of(
        &self,
        pair: &Pair,
        named: &[PolicyJournalDispatchRecord],
        recorded: Vec<Execution>,
        intents: &BTreeMap<u64, PersistedEvent>,
    ) -> Read<Found<PairLatest>> {
        let found = |latest: Execution, failures: Option<u64>| {
            Found::Read(PairLatest {
                pair: pair.clone(),
                before: if earlier_failure(&latest, failures) {
                    Before::LookBack
                } else {
                    Before::Known(None)
                },
                latest,
            })
        };
        // One newer than every dispatch named is the latest.
        let recorded = recorded.into_iter().next();
        for dispatch in named {
            if recorded
                .as_ref()
                .is_some_and(|recorded| recorded.intent_sequence >= dispatch.intent_sequence)
            {
                break;
            }
            let Some(intent) = intents.get(&dispatch.intent_sequence) else {
                return Ok(Found::Unread);
            };
            match self.execution_of(intent, dispatch.completed_sequence)? {
                Found::Read(execution) => match self.counts(&execution)? {
                    Found::Read(()) => return Ok(found(execution, dispatch.failures)),
                    Found::Absent => {}
                    Found::Unread => return Ok(Found::Unread),
                },
                Found::Absent => {}
                Found::Unread => return Ok(Found::Unread),
            }
        }
        if let Some(recorded) = recorded {
            return Ok(found(recorded, None));
        }
        // No dispatch named counts: the latest that does is before the completed one.
        let Some(newest) = named
            .iter()
            .find(|dispatch| dispatch.completed_sequence.is_some())
        else {
            return Ok(Found::Absent);
        };
        Ok(match self.look_back(pair, newest.intent_sequence)? {
            Found::Read(latest) => found(latest, None),
            Found::Absent => Found::Absent,
            // No failed run in a row ends at the completed dispatch: what lies before it is a
            // success, a run a maintenance page ended, which is not counted and pauses nothing, or
            // none. So the pair is not paused, whatever was not read; whether it repeats is not told.
            Found::Unread if newest.failures == Some(0) => {
                self.repeat_left_out.set(true);
                Found::Absent
            }
            Found::Unread => Found::Unread,
        })
    }

    /// The execution of the dispatch whose intent is `intent`, by its run's links; a dispatch that
    /// `completed` and whose execution record names no run by the decision it names, among the
    /// executions before its completion.
    fn execution_of(
        &self,
        intent: &PersistedEvent,
        completed: Option<u64>,
    ) -> Read<Found<Execution>> {
        let Some(decision_id) = intent_decision(intent) else {
            return Ok(Found::Absent);
        };
        let run_id = intent.links().run_id().copied();
        let range = (
            intent.sequence(),
            completed.unwrap_or_else(|| self.head_sequence()),
        );
        let mut record = None;
        if let Some(run_id) = run_id {
            match self
                .ledger
                .newest_run_record(run_id, EventType::PolicyExecutionRecorded, range)
                .map_err(|error| self.unavailable(&error))?
            {
                None => return Ok(Found::Unread),
                Some(linked) => {
                    record = linked.filter(|event| execution_decision(event) == Some(decision_id));
                }
            }
        }
        if record.is_none() && completed.is_some() {
            let end = self
                .ledger
                .walk(
                    &LedgerReportWalk {
                        event_type: EventType::PolicyExecutionRecorded,
                        after: range.0,
                        through: range.1,
                        order: LedgerReportOrder::NewestFirst,
                        page_rows: PAGE_ROWS,
                    },
                    &mut |page| {
                        record = page
                            .into_iter()
                            .find(|event| execution_decision(event) == Some(decision_id));
                        record.is_none()
                    },
                )
                .map_err(|error| self.unavailable(&error))?;
            if end == LedgerReportEnd::DeadlinePassed {
                return Ok(Found::Unread);
            }
        }
        Ok(record
            .and_then(|event| Execution::of(&event, intent.sequence(), run_id))
            .map_or(Found::Absent, |(_, execution)| Found::Read(execution)))
    }

    /// The latest execution of `pair` that counts among the dispatches before the one whose intent
    /// is at `before`: its task's dispatches by the run index, newest first. An index that lags the
    /// ledger and ends before `before` tells none of them (`Unread`): the pair's latest may be one
    /// it lacks, and an earlier one in its place could show a pause as lifted that is not.
    fn look_back(&self, pair: &Pair, before: u64) -> Read<Found<Execution>> {
        let (task_id, instance_id) = pair;
        let mut before = before;
        for _ in 0..LOOK_BACK_PAGES {
            let Some(dispatches) = self
                .ledger
                .task_dispatches(task_id, before, LOOK_BACK_ROWS)
                .map_err(|error| self.unavailable(&error))?
            else {
                return Ok(Found::Unread);
            };
            let read = self
                .ledger
                .at(&dispatches.sequences)
                .map_err(|error| self.unavailable(&error))?;
            if read.end == LedgerReportEnd::DeadlinePassed {
                return Ok(Found::Unread);
            }
            let mut intents = read.rows;
            intents.sort_by_key(|event| Reverse(event.sequence()));
            for intent in &intents {
                let own = matches!(
                    intent.payload(),
                    EventPayload::Policy(PolicyPayload::DispatchIntent(payload))
                        if payload.instance_id() == instance_id
                );
                if !own {
                    continue;
                }
                match self.execution_of(intent, None)? {
                    Found::Read(execution) => match self.counts(&execution)? {
                        Found::Read(()) => return Ok(Found::Read(execution)),
                        Found::Absent => {}
                        Found::Unread => return Ok(Found::Unread),
                    },
                    Found::Absent => {}
                    Found::Unread => return Ok(Found::Unread),
                }
            }
            if !dispatches.whole {
                return Ok(Found::Unread);
            }
            match dispatches.sequences.last() {
                Some(oldest) if dispatches.sequences.len() >= LOOK_BACK_ROWS => before = *oldest,
                _ => return Ok(Found::Absent),
            }
        }
        Ok(Found::Unread)
    }

    /// The execution of `pair` before its latest one; `Absent` when there is none the report would
    /// show (the one before is no failure).
    pub(super) fn before(&self, pair: &PairLatest) -> Read<Found<Execution>> {
        match &pair.before {
            Before::Known(Some(execution)) => Ok(Found::Read(execution.as_ref().clone())),
            Before::Known(None) => Ok(Found::Absent),
            Before::LookBack => self.look_back(&pair.pair, pair.latest.intent_sequence),
        }
    }

    /// The `goal_missed` planning signals of the report's range whose `signal_id` `listed` takes,
    /// read newest first: those since the latest daemon start, and those within
    /// [`SIGNAL_WINDOW_MS`] of the ledger's latest event.
    pub(super) fn signals(&self, listed: impl Fn(&str) -> bool) -> Read<Signals> {
        let Some(since_unix_ms) = self.signals_since_unix_ms() else {
            return Ok(Signals {
                events: Vec::new(),
                whole: true,
            });
        };
        let started = self.start.map_or(u64::MAX, |(sequence, _)| sequence);
        let mut events = Vec::new();
        let end = self
            .ledger
            .walk(
                &LedgerReportWalk {
                    event_type: EventType::PolicyPlanningSignalObserved,
                    after: 0,
                    through: self.head_sequence(),
                    order: LedgerReportOrder::NewestFirst,
                    page_rows: PAGE_ROWS,
                },
                // A record's time is its producer's and not monotonic in sequence (#411 A24), so
                // the walk ends at a page that holds no record of the range.
                &mut |page| {
                    let mut in_range = false;
                    for event in page {
                        if event.sequence() < started && event.timestamp_unix_ms() < since_unix_ms {
                            continue;
                        }
                        in_range = true;
                        let taken = matches!(
                            event.payload(),
                            EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload))
                                if payload.kind() == PolicyPlanningSignalKind::GoalMissed
                                    && listed(payload.signal_id())
                        );
                        if taken {
                            events.push(event);
                        }
                    }
                    in_range
                },
            )
            .map_err(|error| self.unavailable(&error))?;
        events.reverse();
        Ok(Signals {
            events,
            whole: end == LedgerReportEnd::Whole,
        })
    }

    /// The admitted dispatches after the record `after`, read newest first.
    pub(super) fn admissions_after(&self, after: u64) -> Read<Admissions> {
        let mut events = Vec::new();
        let end = self
            .ledger
            .walk(
                &LedgerReportWalk {
                    event_type: EventType::PolicyDispatchAdmitted,
                    after,
                    through: self.head_sequence(),
                    order: LedgerReportOrder::NewestFirst,
                    page_rows: PAGE_ROWS,
                },
                &mut |page| {
                    events.extend(page);
                    true
                },
            )
            .map_err(|error| self.unavailable(&error))?;
        events.reverse();
        let read_down_to = (end == LedgerReportEnd::DeadlinePassed)
            .then(|| events.first().map_or(u64::MAX, PersistedEvent::sequence));
        Ok(Admissions {
            events,
            read_down_to,
        })
    }

    /// The `goal_missed` planning signal of the id `signal_id`, of whatever age, by the State
    /// projection's key.
    pub(super) fn signal(&self, signal_id: &str) -> Read<Found<PolicyPlanningSignalEventData>> {
        if self.deadline_passed() {
            return Ok(Found::Unread);
        }
        let read = self
            .state
            .load_planning_signal(signal_id)
            .map_err(|error| ledger_unavailable(self.state_root, error.code()))?;
        Ok(read
            .map(|(_, signal)| signal)
            .filter(|signal| signal.kind == PolicyPlanningSignalKind::GoalMissed)
            .map_or(Found::Absent, Found::Read))
    }

    /// The rows of `execution`'s run that tell its failure and its step, in ledger order (none
    /// without a run); `None` when the deadline left them unread.
    pub(super) fn run_rows(&self, execution: &Execution) -> Read<Option<Vec<PersistedEvent>>> {
        let Some(run_id) = execution.run_id else {
            return Ok(Some(Vec::new()));
        };
        let mut event_types = FAILURE_ROW_TYPES.to_vec();
        event_types.extend([EventType::TaskFailed, EventType::RuntimeFailed]);
        self.run_records(
            run_id,
            &event_types,
            (execution.intent_sequence, self.head_sequence()),
        )
    }

    /// §12.5: the error frame of `execution`'s run: the capture frame artifact verified for the
    /// frame of its latest `capture.completed`; `Absent` when the run has none.
    pub(super) fn error_frame(
        &self,
        execution: &Execution,
    ) -> Read<Found<LedgerArtifactReference>> {
        let Some(run_id) = execution.run_id else {
            return Ok(Found::Absent);
        };
        let range = (execution.intent_sequence, execution.sequence);
        let Some(captured) = self
            .ledger
            .newest_run_record(run_id, EventType::CaptureCompleted, range)
            .map_err(|error| self.unavailable(&error))?
        else {
            return Ok(Found::Unread);
        };
        let Some(frame_id) = captured.and_then(|event| event.links().frame_id().copied()) else {
            return Ok(Found::Absent);
        };
        let Some(mut verified) = self
            .ledger
            .linked_records(
                LedgerReportLink::Frame(frame_id),
                &[EventType::ArtifactVerified],
                range,
            )
            .map_err(|error| self.unavailable(&error))?
        else {
            return Ok(Found::Unread);
        };
        verified.retain(|event| event.links().run_id() == Some(&run_id));
        Ok(verified_capture_frame(&verified).map_or(Found::Absent, Found::Read))
    }
}

/// The dispatches of a value record the report looks at, in admission order, newest first: the open
/// ones, the latest completed one and, behind a stopped one, the latest that settled. A task of the
/// remedy journal names more completed ones, which are older.
fn latest_dispatches(state: &PolicyControlStateRecord) -> Vec<PolicyJournalDispatchRecord> {
    let mut dispatches = state.dispatches.clone();
    dispatches.sort_by_key(|dispatch| Reverse(dispatch.intent_sequence));
    let mut completed = 0;
    dispatches.retain(|dispatch| {
        if dispatch.completed_sequence.is_some() {
            completed += 1;
        }
        dispatch.completed_sequence.is_none() || completed <= 2
    });
    dispatches
}

/// Whether a failure the report would show may lie before `latest`, which ends `failures` failed
/// runs of its pair in a row (`None`: not known). A run a maintenance page ended that its settlement
/// settled by a condition is not counted in them, so before a run of that same end the count says
/// nothing; before any other failure such a run is none it repeats.
fn earlier_failure(latest: &Execution, failures: Option<u64>) -> bool {
    match &latest.outcome {
        PolicyExecutionOutcome::Failed { failure } => {
            failures.is_none_or(|failures| failures > 1)
                || crate::policy_control::maintenance_end(&failure.outcome)
        }
        PolicyExecutionOutcome::Succeeded { .. } | PolicyExecutionOutcome::Stopped { .. } => false,
    }
}

/// The decision a dispatch intent names.
fn intent_decision(event: &PersistedEvent) -> Option<&str> {
    match event.payload() {
        EventPayload::Policy(PolicyPayload::DispatchIntent(payload)) => Some(payload.decision_id()),
        _ => None,
    }
}

/// The decision an execution record names.
fn execution_decision(event: &PersistedEvent) -> Option<&str> {
    match event.payload() {
        EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) => {
            Some(payload.decision_id())
        }
        _ => None,
    }
}
