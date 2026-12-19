// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #468 S4a (`contracts/global-ledger-query.md`, "QueryRuns by the run index"): one
//! `QueryRuns` page, read in the caller's read transaction at its snapshot. The run index
//! (`run_facts`) chooses the runs a page examines; every row comes from the run's own records,
//! folded by the contract's `RunFold` as runtime-client's run status read folds them, with its
//! Runtime restart and lease reads, never from the index's rows.
//!
//! - **Coverage**, read in the same transaction (`run_facts::read_coverage`). No table, an extent
//!   missing, malformed or not fitting the head, or one that ends before the snapshot is
//!   `unavailable`, with no row. When the extent starts at or before the window's first record
//!   (`time_start`, the first record at or after `since_unix_ms`) it is `complete`; otherwise
//!   `partial`, and the page lists only the runs whose first listing fact in the window is at or
//!   after the extent's start. Only the index's rows inside the extent are read.
//! - **Candidates**, each run once, from the index's rows of the window at or before the snapshot,
//!   on the request's instance (with the dispatch intents' rows of no instance) or on every
//!   instance. First the admissions' and terminals' rows: a run is met by its first one. Then, on
//!   each instance (the request's, else every instance the link rows name, so that each is read
//!   as when it is asked for), its entry facts from the row of its newest run met by its admission
//!   on (from the window's start without one), as `latest_runs` reads them (#422 IDLE-OV H1): they
//!   add a run in its entry phase and a run whose entry facts are in the window and whose
//!   admission is after it. They are read by the instance link index, so an instance costs its own
//!   records from there on and one without any one seek. Then each run a dispatch intent's row
//!   names and nothing met yet is met by its first entry fact in the window, read by the run's
//!   link: a run stopped in its entry phase before a later run of its instance. An intent's row
//!   only adds runs: neither it nor its instance drops one. These rest on runs on one instance not
//!   overlapping while they run: a run by hand waits for its instance's one lease as a scheduled
//!   run does (runtime-host's `run_contained_task`, a `DirectTaskRun` claim). A terminal may be
//!   written long after (the lease sweep's, once a later run started), so a run met by its
//!   terminal never moves its instance's newest run. With a prefix, a run's own rows of the index
//!   drop it unread when they show it cannot match.
//! - **Rows.** The first record a candidate was met by bounds its order from above; a run is read
//!   once its bound is the highest left: its records by its request (the run status read's types)
//!   folded, its listing facts in the window giving its order (the first one's sequence),
//!   `settled` and `opened_in_window`, its Runtime restarts and its lease's terminal read as the
//!   run status read reads them. A run first recorded before the window, and one the filters do
//!   not keep, is examined and gives no row. A scheduled run's policy task id is the id of its one
//!   dispatch intent at or before the snapshot; two intents, or one whose task link is another
//!   task's, refuse the page (`ledger_run_inconsistent`, as runtime-client's run list refuses it);
//!   a scheduled run with no intent and a run by hand have none. `task_prefix` keeps only the runs
//!   with such an id that starts with it, `package_prefix` the runs whose main package starts with
//!   it, both byte for byte.
//! - **Pages.** Newest first by order sequence, below the cursor's; `next` is the order sequence
//!   of the last run examined. Of the runs met at or after the cursor (examined on an earlier
//!   page), one met by its admission or an entry fact can be ordered before it only as its
//!   instance's first, runs on one instance not overlapping while they run; one met by its
//!   terminal only by an entry fact before the cursor, which its link reads. The coverage, the
//!   candidates and the page's first examined run read past the read budget, so every page goes
//!   past its cursor; once the budget is spent the page ends there with `next`: fewer rows, never
//!   an error.

use super::run_facts::{self, IndexedKey, IndexedKind};
use super::{
    EVENT_COLUMNS, HistorySelection, LedgerEventMetadata, LedgerEventRead, PolicyTaskRuns,
    ReadWork, dispatched_task_id, encode, id_from_text, read_history_rows, read_rows_bound,
    read_statement_records, time_start, views,
};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::codes::RuntimeContractCode;
use actingcommand_contract::outcome::Location;
use actingcommand_contract::{
    ContainedTaskLeaseTerminal, EventPayload, EventQuery, EventType, LeaseId, QueryRunsCoverage,
    QueryRunsCoverageState, QueryRunsCursor, QueryRunsPage, QueryRunsRequest, QueryRunsRow,
    RUN_LISTING_EVENT_TYPES, RunDispatch, RunFact, RunFactAnomaly, RunFold, RunId,
    RunLeaseTerminals, RunListingFacts, RunReads, TaskPayload, TaskRunIdentity,
};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::Connection;
use rusqlite::types::Value as SqlValue;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// The operation of every failure of a `QueryRuns` page.
const OPERATION: Location = LedgerLocation::QueryLedgerRuns.location();

/// Workflow #468 S4a fix round 2: every instance the link rows name, ascending, one seek of the
/// instance link index (`ledger_links_instance`) each; no row of it is read past its key. It
/// names an instance that has records in the window and no row of the run index too (a new
/// instance's first run, by hand, in its entry phase).
const LINKED_INSTANCES: &str = "WITH RECURSIVE linked(instance_id) AS (SELECT MIN(instance_id) FROM ledger_links WHERE instance_id IS NOT NULL UNION ALL SELECT (SELECT MIN(l.instance_id) FROM ledger_links l WHERE l.instance_id>linked.instance_id) FROM linked WHERE linked.instance_id IS NOT NULL) SELECT instance_id FROM linked WHERE instance_id IS NOT NULL";

/// Workflow #468 S4a fix round 2: the statement of a page of one instance's entry facts with
/// `after < sequence <= through`, in ledger order. The instance link index drives it with that
/// range and orders and limits it there, so it walks that instance's own records from `after` on
/// and no other instance's; each one's type is read from its event row. Its values: the
/// instance's canonical text, `after`, `through`, the entry fact's type and the page's rows.
fn instance_entry_statement() -> String {
    let columns = EVENT_COLUMNS
        .split(',')
        .map(|column| format!("e.{column}"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "SELECT {columns} FROM ledger_events e JOIN ledger_links l INDEXED BY ledger_links_instance ON l.sequence=e.sequence WHERE l.instance_id=?1 AND l.sequence>?2 AND l.sequence<=?3 AND +e.event_type=?4 ORDER BY l.sequence LIMIT ?5"
    )
}

/// Tests (Workflow #468 S4a fix round 2): the statements `QueryRuns` reads the link rows with,
/// for the plan check: the instances they name, and a page of an instance's entry facts.
#[cfg(test)]
pub(super) fn link_statements() -> [String; 2] {
    [LINKED_INSTANCES.to_owned(), instance_entry_statement()]
}

/// The canonical texts of the instances the link rows name, ascending (`LINKED_INSTANCES`).
fn linked_instances(connection: &Connection) -> GlobalLedgerResult<Vec<String>> {
    read_rows_bound(connection, LINKED_INSTANCES, &[], None, &mut 0, false)?
        .into_iter()
        .map(|row| match row.as_slice() {
            [SqlValue::Text(instance)] => Ok(instance.clone()),
            _ => Err(
                GlobalLedgerError::request(LedgerCode::LedgerIndexMismatch.code(), OPERATION)
                    .with_detail("table=ledger_links row=instance".to_owned()),
            ),
        })
        .collect()
}

/// The record types a run's own read folds, as runtime-client's run status read reads them by
/// the run's request: the request's origin, the run's semantic facts but its per-frame and
/// per-action ones, and its lease's release or expiry.
pub(super) const RUN_RECORD_TYPES: [EventType; 17] = [
    EventType::CliCommand,
    EventType::UiAction,
    EventType::LabRequest,
    EventType::CommandReceived,
    EventType::TaskRequested,
    EventType::TaskStarted,
    EventType::TaskGeometryObserved,
    EventType::TaskEntryPreflight,
    EventType::TaskStepStarted,
    EventType::TaskStepFinished,
    EventType::TaskTerminalIntent,
    EventType::TaskCompleted,
    EventType::TaskFailed,
    EventType::TaskCancelled,
    EventType::TaskTerminalRejected,
    EventType::LeaseReleased,
    EventType::LeaseExpired,
];

/// What a page met a candidate by first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Met {
    /// Its main admission's row of the index, a record of its run while it runs.
    Admission,
    /// Its terminal's row of the index, which may be written long after its run stopped (the
    /// lease sweep's, once a later run of its instance started).
    Terminal,
    /// One of its entry facts, a record of its run while it runs.
    Entry,
}

/// One run a page may examine.
struct Candidate {
    /// The run's canonical text, as the index names it.
    run: String,
    /// Its instance's canonical text.
    instance: String,
    /// The first record of it the selection met (an admission's or a terminal's row in the
    /// window, or an entry fact): at or after its order sequence.
    bound: u64,
    met: Met,
    /// Its identity, known when an entry fact met it; a run its row of the index met reads it
    /// from the record at `bound`.
    identity: Option<TaskRunIdentity>,
}

/// A candidate read: its order sequence, and its row when the filters keep it.
struct Examined {
    order: u64,
    row: Option<QueryRunsRow>,
}

/// Where a candidate is in a page's walk.
enum Reading {
    /// Not read: its bound is its place.
    Unread,
    /// Read: its order sequence is its place, and this its row, if any.
    Read(Option<Box<QueryRunsRow>>),
}

/// Why a run's records are no one run's status, as the refusal of a page names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inconsistency {
    /// The contract's run fold's anomaly.
    Fold(RunFactAnomaly),
    /// A scheduled run has two dispatch intents, or more, at or before the snapshot.
    IntentCount,
    /// A scheduled run's one dispatch intent links another task than the run's.
    IntentTask,
}

impl From<RunFactAnomaly> for Inconsistency {
    fn from(anomaly: RunFactAnomaly) -> Self {
        Self::Fold(anomaly)
    }
}

/// One `QueryRuns` page in the caller's read transaction on `connection`, at `head` for a first
/// page and at its cursor's snapshot for a later one (a snapshot past `head` is refused,
/// `invalid_query_runs` naming the cursor). `read.0` bounds the read (see the module's
/// documentation); the caller lets the statement in progress run past it until here the page's
/// first run is examined. `read.1` is the rows of one statement.
pub(super) fn read_runs(
    database: &RuntimeDatabase,
    connection: &Connection,
    request: &QueryRunsRequest,
    head: u64,
    (work, page_rows): (&ReadWork, usize),
) -> GlobalLedgerResult<QueryRunsPage> {
    let (snapshot, before) = match request.cursor {
        Some(cursor) => (cursor.snapshot_ledger_position, cursor.before_sequence),
        None => (head, u64::MAX),
    };
    if snapshot > head {
        return Err(invalid("cursor"));
    }
    let mut page = QueryRunsPage {
        rows: Vec::new(),
        snapshot_ledger_position: snapshot,
        next: None,
        coverage: QueryRunsCoverage {
            state: QueryRunsCoverageState::Unavailable,
            from_sequence: None,
        },
    };
    let Some((from, through)) = run_facts::read_coverage(connection)? else {
        return checked(page);
    };
    if through < snapshot {
        return checked(page);
    }
    // The window's first record at the snapshot; none: the window holds no record.
    let window = time_start(connection, request.since_unix_ms)?.filter(|first| *first <= snapshot);
    page.coverage = QueryRunsCoverage {
        state: if window.is_none_or(|first| from <= first) {
            QueryRunsCoverageState::Complete
        } else {
            QueryRunsCoverageState::Partial
        },
        from_sequence: Some(from),
    };
    let Some(window) = window else {
        return checked(page);
    };
    let reader = RunReader {
        database,
        connection,
        request,
        snapshot,
        from,
        page_rows: page_rows.max(1),
    };
    let low = window.max(from);
    let mut candidates = Vec::new();
    for candidate in reader.candidates(low)? {
        if !reader.may_match(&candidate)? {
            continue;
        }
        // A run met by its terminal at or after the cursor is ordered before it only by an entry
        // fact before it (no row of the index names it there): its terminal may be the lease
        // sweep's, written once later runs of its instance had started.
        if candidate.met == Met::Terminal && candidate.bound >= before {
            candidates.extend(reader.met_by_entry(
                &candidate.run,
                (low.saturating_sub(1), before.saturating_sub(1)),
            )?);
            continue;
        }
        candidates.push(candidate);
    }

    // Runs ordered at or after the cursor were examined on an earlier page. Of the candidates met
    // there by their admission or an entry fact, only each instance's first can be ordered before
    // it: runs on one instance do not overlap while they run.
    let mut heap = BinaryHeap::new();
    let mut straddling: BTreeMap<&str, (u64, usize)> = BTreeMap::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if candidate.bound < before {
            heap.push((candidate.bound, index));
            continue;
        }
        let first = straddling
            .entry(candidate.instance.as_str())
            .or_insert((candidate.bound, index));
        if candidate.bound < first.0 {
            *first = (candidate.bound, index);
        }
    }
    heap.extend(straddling.into_values());

    let mut readings = candidates
        .iter()
        .map(|_| Reading::Unread)
        .collect::<Vec<_>>();
    let mut examined: Option<u64> = None;
    while let Some((key, index)) = heap.pop() {
        let full = page.rows.len() == usize::from(request.limit);
        match std::mem::replace(&mut readings[index], Reading::Unread) {
            Reading::Unread => {
                // Every page examines a run; after its first, a spent budget ends it.
                if full || (examined.is_some() && work.spent_now()) {
                    return checked(continued(page, examined));
                }
                match reader.examine(&candidates[index]) {
                    Ok(Some(read)) => {
                        readings[index] = Reading::Read(read.row.map(Box::new));
                        heap.push((read.order, index));
                    }
                    // No listing fact of it in the window: not one of its runs.
                    Ok(None) => {}
                    Err(error) if examined.is_some() && work.interrupted(&error) => {
                        return checked(continued(page, examined));
                    }
                    Err(error) => return Err(error),
                }
            }
            Reading::Read(row) => {
                if key >= before {
                    continue;
                }
                // Partial: every run left is ordered before the index's start.
                if key < from {
                    break;
                }
                if full {
                    return checked(continued(page, examined));
                }
                examined = Some(key);
                work.exempt(false);
                if let Some(row) = row {
                    page.rows.push(*row);
                }
            }
        }
    }
    checked(page)
}

/// Workflow #468 S4b: refuses a page of `request` at `head` (its cursor's snapshot for a later
/// page) whose window holds more than `max_window_rows` rows of the run index: the rows
/// [`read_runs`] reads to choose its runs, from the window's first record (or the extent's start,
/// when later) through the snapshot, on the request's instance with the dispatch intents' rows of
/// no instance or on every instance, counted in the caller's read transaction before any is read
/// into memory. The refusal is `query_runs_window_too_wide` of `query_ledger_runs`, not fatal,
/// `rows=` and `limit=` in its detail. A page `read_runs` answers with no row (a cursor past the
/// head, which it refuses, an index that cannot answer, a window without a record) counts none.
pub(super) fn check_window_rows(
    connection: &Connection,
    request: &QueryRunsRequest,
    head: u64,
    max_window_rows: u64,
) -> GlobalLedgerResult<()> {
    let snapshot = request
        .cursor
        .map_or(head, |cursor| cursor.snapshot_ledger_position);
    if snapshot > head {
        return Ok(());
    }
    let Some((from, through)) = run_facts::read_coverage(connection)? else {
        return Ok(());
    };
    if through < snapshot {
        return Ok(());
    }
    let Some(window) =
        time_start(connection, request.since_unix_ms)?.filter(|first| *first <= snapshot)
    else {
        return Ok(());
    };
    let instance = request.instance_id.as_ref().map(views::key).transpose()?;
    let rows = run_facts::count_window_facts(
        connection,
        instance.as_deref(),
        (window.max(from), snapshot),
    )?;
    if rows > max_window_rows {
        return Err(GlobalLedgerError::request(
            RuntimeContractCode::QueryRunsWindowTooWide.code(),
            OPERATION,
        )
        .with_detail(format!("rows={rows} limit={max_window_rows}")));
    }
    Ok(())
}

/// `page` with `next` after `examined`, the last run it examined.
fn continued(mut page: QueryRunsPage, examined: Option<u64>) -> QueryRunsPage {
    page.next = examined.map(|before_sequence| QueryRunsCursor {
        snapshot_ledger_position: page.snapshot_ledger_position,
        before_sequence,
    });
    page
}

/// `page` once the contract's check holds; its refusal names the member.
fn checked(page: QueryRunsPage) -> GlobalLedgerResult<QueryRunsPage> {
    page.validate()
        .map_err(|refused| invalid(refused.member()))?;
    Ok(page)
}

/// `invalid_query_runs` of `query_ledger_runs`, not fatal, naming `member`.
fn invalid(member: &str) -> GlobalLedgerError {
    GlobalLedgerError::request(RuntimeContractCode::InvalidQueryRuns.code(), OPERATION)
        .with_detail(format!("member={member}"))
}

/// `ledger_run_inconsistent` of `query_ledger_runs`, not fatal: the run met at `sequence` has
/// records that are no one run's status (`found`).
fn inconsistent(found: impl Into<Inconsistency>, sequence: u64) -> GlobalLedgerError {
    GlobalLedgerError::request(LedgerCode::LedgerRunInconsistent.code(), OPERATION).with_detail(
        format!(
            "anomaly={} sequence={sequence}",
            inconsistency_word(found.into())
        ),
    )
}

/// `ledger_index_mismatch` of `query_ledger_runs`, not fatal: the record at `sequence` is not the
/// one the index's row names (the index is the scrub's to check and the fill's to reset).
fn unmatched(sequence: u64) -> GlobalLedgerError {
    GlobalLedgerError::request(LedgerCode::LedgerIndexMismatch.code(), OPERATION)
        .with_detail(format!("table=ledger_run_facts sequence={sequence}"))
}

/// The word of an inconsistency. A fold's anomaly's is how the run status read's code ends
/// (`run_status_<word>`). A scheduled run's dispatch intents have words of their own, in the same
/// form: runtime-client's run list refuses two intents as `run_status_identity_ambiguous` and an
/// intent of another task as `run_status_identity_mismatch`, which is also a fold's anomaly.
const fn inconsistency_word(found: Inconsistency) -> &'static str {
    match found {
        Inconsistency::Fold(RunFactAnomaly::IdentityMissing) => "identity_missing",
        Inconsistency::Fold(RunFactAnomaly::IdentityMismatch) => "identity_mismatch",
        Inconsistency::Fold(RunFactAnomaly::OriginInconsistent) => "origin_inconsistent",
        Inconsistency::Fold(RunFactAnomaly::PackageFactCountInvalid) => {
            "package_fact_count_invalid"
        }
        Inconsistency::Fold(RunFactAnomaly::TerminalStateInconsistent) => {
            "terminal_state_inconsistent"
        }
        Inconsistency::Fold(RunFactAnomaly::LeaseTerminalInconsistent) => {
            "lease_terminal_inconsistent"
        }
        Inconsistency::IntentCount => "dispatch_intent_count_invalid",
        Inconsistency::IntentTask => "dispatch_intent_task_mismatch",
    }
}

/// Whether `value` starts with `prefix`, byte for byte, or no prefix is asked for.
fn keeps(prefix: Option<&str>, value: Option<&str>) -> bool {
    match (prefix, value) {
        (None, _) => true,
        (Some(prefix), Some(value)) => value.starts_with(prefix),
        (Some(_), None) => false,
    }
}

/// What a page reads with.
struct RunReader<'a> {
    database: &'a RuntimeDatabase,
    connection: &'a Connection,
    request: &'a QueryRunsRequest,
    snapshot: u64,
    /// The first sequence the run index covers.
    from: u64,
    /// The rows of one statement (`ledger_observer.history_page_rows`).
    page_rows: usize,
}

impl RunReader<'_> {
    /// Whether a record's time is in the request's window (`until_unix_ms` excluded).
    fn in_window(&self, timestamp_unix_ms: u64) -> bool {
        timestamp_unix_ms >= self.request.since_unix_ms
            && self
                .request
                .until_unix_ms
                .is_none_or(|until| timestamp_unix_ms < until)
    }

    /// Whether `event` links an instance, the request's when it names one.
    fn placed(&self, event: &LedgerEventMetadata) -> bool {
        event.links().instance_id().is_some_and(|instance| {
            self.request
                .instance_id
                .is_none_or(|wanted| *instance == wanted)
        })
    }

    /// The page's candidates, each run once, from the index's rows at or after `low` (the
    /// window's first record or the extent's start, the later) through the snapshot, then the
    /// entry facts of each instance from its newest admitted run on, then the runs the dispatch
    /// intents' rows name by their first entry fact.
    fn candidates(&self, low: u64) -> GlobalLedgerResult<Vec<Candidate>> {
        let instance = self
            .request
            .instance_id
            .as_ref()
            .map(views::key)
            .transpose()?;
        let mut candidates = Vec::new();
        let mut runs: BTreeSet<String> = BTreeSet::new();
        let mut intents = Vec::new();
        for fact in
            run_facts::window_facts(self.connection, instance.as_deref(), (low, self.snapshot))?
        {
            if !self.in_window(fact.timestamp_unix_ms) {
                continue;
            }
            let met = match fact.kind {
                // Read once the other rows and the entry facts met their runs.
                IndexedKind::Dispatch => {
                    intents.push(fact.run_id);
                    continue;
                }
                IndexedKind::Admitted => Met::Admission,
                IndexedKind::Terminal => Met::Terminal,
            };
            // An admission's and a terminal's rows always name the instance.
            let Some(fact_instance) = fact.instance_id else {
                continue;
            };
            if !runs.insert(fact.run_id.clone()) {
                continue;
            }
            candidates.push(Candidate {
                run: fact.run_id,
                instance: fact_instance,
                bound: fact.sequence,
                met,
                identity: None,
            });
        }
        // H1: on each instance, a run with no such row in the window is newer than its newest
        // run met by its admission, whose admission its entry facts follow. A run met by its
        // terminal does not move it: that terminal may follow later runs' entry facts.
        let mut newest: BTreeMap<String, u64> = BTreeMap::new();
        for candidate in &candidates {
            if candidate.met != Met::Admission {
                continue;
            }
            let bound = newest
                .entry(candidate.instance.clone())
                .or_insert(candidate.bound);
            *bound = (*bound).max(candidate.bound);
        }
        // Fix round 2: without an instance asked, every instance the link rows name, not only those
        // the index names, so each is read as when it is asked for: an instance whose window holds
        // no row of the index (a new one's first run, by hand, in its entry phase) is listed either
        // way. One without records from its start on costs one seek.
        let instances = match instance {
            Some(instance) => vec![instance],
            None => linked_instances(self.connection)?,
        };
        for instance in instances {
            let start = newest.get(&instance).copied().unwrap_or(low).max(low);
            for (sequence, identity) in self.entry_facts(&instance, start)? {
                let run = views::key(identity.run_id)?;
                if !runs.insert(run.clone()) {
                    continue;
                }
                candidates.push(Candidate {
                    run,
                    instance: instance.clone(),
                    bound: sequence,
                    met: Met::Entry,
                    identity: Some(identity),
                });
            }
        }
        // A run a dispatch intent's row names and nothing met yet (one stopped in its entry
        // phase before a later run of its instance): met by its first entry fact in the window,
        // which decides its instance. Without one it is no run of the window.
        for run in intents {
            if !runs.insert(run.clone()) {
                continue;
            }
            candidates.extend(self.met_by_entry(&run, (low.saturating_sub(1), self.snapshot))?);
        }
        Ok(candidates)
    }

    /// The entry facts of `instance` (its canonical text) in the window from `start` through the
    /// snapshot, ascending, each with its run's identity; one without it is the run status read's
    /// `identity_missing`. Fix round 2: read by the instance link index in statements of
    /// `page_rows` rows (`instance_entry_statement`), so an instance costs its own records from
    /// `start` on, whatever the other instances recorded.
    fn entry_facts(
        &self,
        instance: &str,
        start: u64,
    ) -> GlobalLedgerResult<Vec<(u64, TaskRunIdentity)>> {
        let query = EventQuery {
            instance_id: Some(id_from_text(instance)?),
            event_type: Some(EventType::TaskEntryPreflight),
            from_timestamp_unix_ms: Some(self.request.since_unix_ms),
            to_timestamp_unix_ms: self.request.until_unix_ms,
            ..EventQuery::default()
        };
        let selection = HistorySelection::of(&query);
        let sql = instance_entry_statement();
        let entry_type = SqlValue::Text(views::key(EventType::TaskEntryPreflight)?);
        let rows = SqlValue::Integer(i64::try_from(self.page_rows).unwrap_or(i64::MAX));
        let mut found = Vec::new();
        let mut after = start.saturating_sub(1);
        while after < self.snapshot {
            let page = read_statement_records(
                self.database,
                self.connection,
                &sql,
                &[
                    SqlValue::Text(instance.to_owned()),
                    SqlValue::Integer(encode(after)),
                    SqlValue::Integer(encode(self.snapshot)),
                    entry_type.clone(),
                    rows.clone(),
                ],
            )?;
            for event in &page {
                if !selection.selects(event) {
                    continue;
                }
                let Some(identity) =
                    TaskRunIdentity::from_semantic_event(event.payload(), event.links())
                else {
                    return Err(inconsistent(
                        RunFactAnomaly::IdentityMissing,
                        event.sequence(),
                    ));
                };
                found.push((event.sequence(), identity));
            }
            match page.last() {
                Some(last) if page.len() >= self.page_rows => after = last.sequence(),
                _ => break,
            }
        }
        Ok(found)
    }

    /// `run` (its canonical text) as the candidate its first entry fact in the window with
    /// `after < sequence <= through` meets, on an instance (the request's, when it names one),
    /// read by the run's link; `None` without one. One without its run's identity is the run
    /// status read's `identity_missing`.
    fn met_by_entry(
        &self,
        run: &str,
        (after, through): (u64, u64),
    ) -> GlobalLedgerResult<Option<Candidate>> {
        let run_id: RunId = id_from_text(run)?;
        let query = EventQuery {
            run_id: Some(run_id),
            event_type: Some(EventType::TaskEntryPreflight),
            from_timestamp_unix_ms: Some(self.request.since_unix_ms),
            to_timestamp_unix_ms: self.request.until_unix_ms,
            ..EventQuery::default()
        };
        let mut found = None;
        self.visit(&query, (after, through), |event| {
            if !self.placed(event) {
                return Ok(true);
            }
            let Some(identity) =
                TaskRunIdentity::from_semantic_event(event.payload(), event.links())
            else {
                return Err(inconsistent(
                    RunFactAnomaly::IdentityMissing,
                    event.sequence(),
                ));
            };
            found = Some(Candidate {
                run: run.to_owned(),
                instance: views::key(identity.instance_id)?,
                bound: event.sequence(),
                met: Met::Entry,
                identity: Some(identity),
            });
            Ok(false)
        })?;
        Ok(found)
    }

    /// Whether the run's own rows of the index (inside the extent, at or before the snapshot)
    /// leave it a match for the request's prefixes. A run none of whose dispatch intents' ids
    /// starts with the task prefix has no such id (two intents refuse the page once it is read);
    /// without a row, a run the index covers whole (the extent starts at 1) has no intent, or no
    /// main admission; else its own records decide.
    fn may_match(&self, candidate: &Candidate) -> GlobalLedgerResult<bool> {
        let request = self.request;
        if request.task_prefix.is_none() && request.package_prefix.is_none() {
            return Ok(true);
        }
        let whole = self.from == 1;
        let mut tasks = Vec::new();
        let mut packages = Vec::new();
        for (_, key) in
            run_facts::run_keys(self.connection, &candidate.run, (self.from, self.snapshot))?
        {
            match key {
                IndexedKey::Dispatch(task) => tasks.push(task),
                IndexedKey::Admitted(package) => packages.push(package),
            }
        }
        let indexed = |prefix: Option<&str>, keys: &[String]| match prefix {
            None => true,
            Some(_) if keys.is_empty() => !whole,
            Some(_) => keys.iter().any(|key| keeps(prefix, Some(key.as_str()))),
        };
        Ok(indexed(request.task_prefix.as_deref(), tasks.as_slice())
            && indexed(request.package_prefix.as_deref(), packages.as_slice()))
    }

    /// Reads `candidate`: its order and its row, or `None` when the window holds no listing fact
    /// of it.
    fn examine(&self, candidate: &Candidate) -> GlobalLedgerResult<Option<Examined>> {
        let identity = match candidate.identity {
            Some(identity) => identity,
            None => self.indexed_identity(candidate)?,
        };
        let request = self.request;
        // The run's records by its request, folded; its listing facts in the window apart.
        let mut fold = RunFold::new();
        let mut listing: Option<RunListingFacts> = None;
        let query = EventQuery {
            request_id: Some(identity.request_id),
            event_types: RUN_RECORD_TYPES.to_vec(),
            ..EventQuery::default()
        };
        self.visit(&query, (0, self.snapshot), |event| {
            let semantic = match event.payload() {
                EventPayload::Task(TaskPayload::Semantic(payload)) => Some(payload.fact()),
                _ => None,
            };
            fold.fold(RunFact {
                sequence: event.sequence(),
                event_id: *event.event_id(),
                timestamp_unix_ms: event.timestamp_unix_ms(),
                event_type: event.event_type(),
                source: event.origin().source(),
                links: event.links(),
                semantic,
            });
            if self.lists(event, &identity) {
                listing = Some(match listing {
                    Some(mut facts) => {
                        facts.fold(event.sequence(), event.event_type());
                        facts
                    }
                    None => RunListingFacts::first(event.sequence(), event.event_type()),
                });
            }
            Ok(true)
        })?;
        let Some(listing) = listing else {
            return Ok(None);
        };
        let order = listing.order_sequence();
        let at = candidate.bound;
        if let Some(anomaly) = fold.anomaly_found() {
            return Err(inconsistent(anomaly, at));
        }
        fold.links().map_err(|anomaly| inconsistent(anomaly, at))?;
        // What the run's own reads add, as the run status read reads them.
        let first_fact = fold.first_fact();
        let restarted_after_first_fact = match first_fact {
            Some((sequence, _)) => self.restarted_since(sequence)?,
            None => false,
        };
        let restarted_after_admission = match fold.admitted_sequence() {
            Some(sequence) if restarted_after_first_fact => self.restarted_since(sequence)?,
            _ => false,
        };
        let lease_terminal = match fold
            .lease_id()
            .map_err(|anomaly| inconsistent(anomaly, at))?
        {
            Some(lease) => self.lease_terminal(lease, fold.lease_terminals(), at)?,
            None => None,
        };
        let status = fold
            .brief(
                identity.request_id,
                self.snapshot,
                RunReads {
                    restarted_after_first_fact,
                    restarted_after_admission,
                    lease_terminal,
                },
            )
            .map_err(|anomaly| inconsistent(anomaly, at))?;
        let skipped = Ok(Some(Examined { order, row: None }));
        // A run first recorded before the window is not one of its runs.
        let Some((_, first_fact_unix_ms)) =
            first_fact.filter(|(_, recorded)| *recorded >= request.since_unix_ms)
        else {
            return skipped;
        };
        if request
            .dispatch
            .is_some_and(|dispatch| status.dispatch != dispatch)
            || (!request.states.is_empty() && !request.states.contains(&status.state))
            || !keeps(
                request.package_prefix.as_deref(),
                status.package_label.as_deref(),
            )
        {
            return skipped;
        }
        // Only a scheduled run carries a policy task id.
        let catalog_task_id = if status.dispatch == RunDispatch::Scheduled {
            self.catalog_task_id(&identity, at)?
        } else {
            None
        };
        if !keeps(request.task_prefix.as_deref(), catalog_task_id.as_deref()) {
            return skipped;
        }
        Ok(Some(Examined {
            order,
            row: Some(QueryRunsRow {
                terminal_unix_ms: fold.terminal().map(|(_, recorded)| recorded),
                status,
                catalog_task_id,
                order_sequence: order,
                first_fact_unix_ms,
                settled: listing.settled(),
                opened_in_window: listing.opened(),
            }),
        }))
    }

    /// Whether `event`, one of the run `identity` names' records, is one of its listing facts in
    /// the window: of a listing type, of the run, on an instance (the request's, when it names
    /// one), at or before the snapshot and in the window's time.
    fn lists(&self, event: &LedgerEventMetadata, identity: &TaskRunIdentity) -> bool {
        RUN_LISTING_EVENT_TYPES.contains(&event.event_type())
            && event.links().run_id() == Some(&identity.run_id)
            && self.placed(event)
            && event.sequence() <= self.snapshot
            && self.in_window(event.timestamp_unix_ms())
    }

    /// The identity of a run its row of the index met: the record at the row's sequence, which
    /// must be a semantic fact of that run.
    fn indexed_identity(&self, candidate: &Candidate) -> GlobalLedgerResult<TaskRunIdentity> {
        let identity = self.record_at(candidate.bound)?.and_then(|record| {
            TaskRunIdentity::from_semantic_event(record.payload(), record.links())
        });
        let Some(identity) = identity else {
            return Err(unmatched(candidate.bound));
        };
        if views::key(identity.run_id)? != candidate.run {
            return Err(unmatched(candidate.bound));
        }
        Ok(identity)
    }

    /// The record at `sequence`, authenticated; `None` past the snapshot's records.
    fn record_at(&self, sequence: u64) -> GlobalLedgerResult<Option<LedgerEventMetadata>> {
        let query = EventQuery::default();
        Ok(read_history_rows(
            self.database,
            self.connection,
            (&HistorySelection::of(&query), None),
            (sequence.saturating_sub(1), sequence),
            1,
        )?
        .pop())
    }

    /// The policy task id of the scheduled run `identity` names, met at `at`: the `task_id` of
    /// its one `policy.dispatch_intent` at or before the snapshot, none without one. Two intents,
    /// or one whose task link is not the run's, refuse the page (`ledger_run_inconsistent`). When
    /// the index covers the whole ledger (the extent starts at 1) its rows name the run's intents
    /// and the one is read by its sequence; otherwise they are read by the run's link, as the run
    /// list reads them.
    fn catalog_task_id(
        &self,
        identity: &TaskRunIdentity,
        at: u64,
    ) -> GlobalLedgerResult<Option<String>> {
        let intents = if self.from == 1 {
            let run = views::key(identity.run_id)?;
            let sequences = run_facts::run_keys(self.connection, &run, (1, self.snapshot))?
                .into_iter()
                .filter_map(|(sequence, key)| {
                    matches!(key, IndexedKey::Dispatch(_)).then_some(sequence)
                })
                .collect::<Vec<_>>();
            let sequence = match sequences.as_slice() {
                [] => return Ok(None),
                [sequence] => *sequence,
                _ => return Err(inconsistent(Inconsistency::IntentCount, at)),
            };
            let intent = self.record_at(sequence)?.filter(|record| {
                record.event_type() == EventType::PolicyDispatchIntent
                    && record.links().run_id() == Some(&identity.run_id)
            });
            let Some(intent) = intent else {
                return Err(unmatched(sequence));
            };
            vec![intent]
        } else {
            let query = PolicyTaskRuns::intent_query(identity.run_id);
            let selection = HistorySelection::of(&query);
            read_history_rows(
                self.database,
                self.connection,
                (&selection, None),
                (0, self.snapshot),
                2,
            )?
            .into_iter()
            .filter(|event| selection.selects(event))
            .collect::<Vec<_>>()
        };
        let intent = match intents.as_slice() {
            [] => return Ok(None),
            [intent] => intent,
            _ => return Err(inconsistent(Inconsistency::IntentCount, at)),
        };
        if intent.links().task_id() != Some(&identity.task_id) {
            return Err(inconsistent(Inconsistency::IntentTask, at));
        }
        Ok(dispatched_task_id(intent).map(str::to_owned))
    }

    /// Any Runtime start or takeover at or after `sequence`, at or before the snapshot: one
    /// statement of each type, by the type's index.
    fn restarted_since(&self, sequence: u64) -> GlobalLedgerResult<bool> {
        for event_type in [EventType::RuntimeStarted, EventType::RuntimeTakeover] {
            let query = EventQuery {
                event_type: Some(event_type),
                ..EventQuery::default()
            };
            let selection = HistorySelection::of(&query);
            let found = read_history_rows(
                self.database,
                self.connection,
                (&selection, None),
                (sequence.saturating_sub(1), self.snapshot),
                1,
            )?;
            if found.iter().any(|event| selection.selects(event)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The run lease's terminal: the run's own release or expiry records when it has one
    /// (`own`), else the lease's (an expiry does not link the request), at most two of each type;
    /// two are the run met at `at`'s anomaly.
    fn lease_terminal(
        &self,
        lease: LeaseId,
        own: RunLeaseTerminals,
        at: u64,
    ) -> GlobalLedgerResult<Option<ContainedTaskLeaseTerminal>> {
        let mut terminals = own;
        if terminals.is_empty() {
            for event_type in [EventType::LeaseReleased, EventType::LeaseExpired] {
                let query = EventQuery {
                    lease_id: Some(lease),
                    event_type: Some(event_type),
                    ..EventQuery::default()
                };
                let selection = HistorySelection::of(&query);
                for event in read_history_rows(
                    self.database,
                    self.connection,
                    (&selection, None),
                    (0, self.snapshot),
                    2,
                )? {
                    if selection.selects(&event) {
                        terminals.fold(event.sequence(), event.event_type());
                    }
                }
            }
        }
        terminals
            .terminal()
            .map_err(|anomaly| inconsistent(anomaly, at))
    }

    /// Hands `visit` every record `query` selects with `after < sequence <= through` (never past
    /// the snapshot), in ledger order, each read and authenticated on its own, in statements of
    /// `page_rows` rows, until `visit` answers `false`.
    fn visit(
        &self,
        query: &EventQuery,
        (after, through): (u64, u64),
        mut visit: impl FnMut(&LedgerEventMetadata) -> GlobalLedgerResult<bool>,
    ) -> GlobalLedgerResult<()> {
        let selection = HistorySelection::of(query);
        let through = through.min(self.snapshot);
        let mut cursor = after;
        while cursor < through {
            let page = read_history_rows(
                self.database,
                self.connection,
                (&selection, None),
                (cursor, through),
                self.page_rows,
            )?;
            let full = page.len() >= self.page_rows;
            for event in &page {
                if selection.selects(event) && !visit(event)? {
                    return Ok(());
                }
            }
            match page.last() {
                Some(last) if full => cursor = last.sequence(),
                _ => break,
            }
        }
        Ok(())
    }
}
