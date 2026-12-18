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
//! - **Candidates.** The admissions' and terminals' rows of the window at or before the snapshot,
//!   on the request's instance or on every instance; a dispatch intent's row never chooses a run,
//!   nor does its instance. Then, on each instance (the request's, else every instance the index
//!   names), its entry facts from the first row of its newest run so chosen on (from the window's
//!   start without one), as `latest_runs` reads them (#422 IDLE-OV H1): they add a run in its
//!   entry phase and a run whose entry facts are in the window and whose admission is after it.
//!   That read rests on runs on one instance not overlapping, and so does this one. With a prefix,
//!   a run's own rows of the index drop it unread when they show it cannot match.
//! - **Rows.** The first record a candidate was met by bounds its order from above; a run is read
//!   once its bound is the highest left: its records by its request (the run status read's types)
//!   folded, its listing facts in the window giving its order (the first one's sequence),
//!   `settled` and `opened_in_window`, its Runtime restarts and its lease's terminal read as the
//!   run status read reads them. A run first recorded before the window, and one the filters do
//!   not keep, is examined and gives no row. A scheduled run's policy task id is the id of its one
//!   dispatch intent whose task link is the run's (none otherwise); `task_prefix` keeps only the
//!   runs with such an id that starts with it, `package_prefix` the runs whose main package starts
//!   with it, both byte for byte.
//! - **Pages.** Newest first by order sequence, below the cursor's; `next` is the order sequence
//!   of the last run examined. The coverage, the candidates and the page's first examined run read
//!   past the read budget, so every page goes past its cursor; once the budget is spent the page
//!   ends there with `next`: fewer rows, never an error.

use super::run_facts::{self, IndexedKey};
use super::{
    HistorySelection, LedgerEventMetadata, LedgerEventRead, PolicyTaskRuns, ReadWork,
    dispatched_task_id, id_from_text, read_history_rows, time_start, views,
};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::codes::RuntimeContractCode;
use actingcommand_contract::outcome::Location;
use actingcommand_contract::{
    ContainedTaskLeaseTerminal, EventPayload, EventQuery, EventType, LeaseId, QueryRunsCoverage,
    QueryRunsCoverageState, QueryRunsCursor, QueryRunsPage, QueryRunsRequest, QueryRunsRow,
    RUN_LISTING_EVENT_TYPES, RunDispatch, RunFact, RunFactAnomaly, RunFold, RunLeaseTerminals,
    RunListingFacts, RunReads, TaskPayload, TaskRunIdentity,
};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// The operation of every failure of a `QueryRuns` page.
const OPERATION: Location = LedgerLocation::QueryLedgerRuns.location();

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

/// One run a page may examine.
struct Candidate {
    /// The run's canonical text, as the index names it.
    run: String,
    /// Its instance's canonical text.
    instance: String,
    /// The first record of it the selection met (an admission's or a terminal's row in the
    /// window, or an entry fact): at or after its order sequence.
    bound: u64,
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
    Read(Option<QueryRunsRow>),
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
    let candidates = reader.candidates(window.max(from))?;

    // Runs ordered at or after the cursor were examined on an earlier page. Of the candidates met
    // there, only each instance's first can be ordered before it: runs on one instance do not
    // overlap.
    let mut heap = BinaryHeap::new();
    let mut straddling: BTreeMap<&str, (u64, usize)> = BTreeMap::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if !reader.may_match(candidate)? {
            continue;
        }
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
                        readings[index] = Reading::Read(read.row);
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
                    page.rows.push(row);
                }
            }
        }
    }
    checked(page)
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
/// records that are no one run's status.
fn inconsistent(anomaly: RunFactAnomaly, sequence: u64) -> GlobalLedgerError {
    GlobalLedgerError::request(LedgerCode::LedgerRunInconsistent.code(), OPERATION).with_detail(
        format!("anomaly={} sequence={sequence}", anomaly_word(anomaly)),
    )
}

/// `ledger_index_mismatch` of `query_ledger_runs`, not fatal: the record at `sequence` is not the
/// one the index's row names (the index is the scrub's to check and the fill's to reset).
fn unmatched(sequence: u64) -> GlobalLedgerError {
    GlobalLedgerError::request(LedgerCode::LedgerIndexMismatch.code(), OPERATION)
        .with_detail(format!("table=ledger_run_facts sequence={sequence}"))
}

/// The word of a fold's anomaly, as the run status read's code ends (`run_status_<word>`).
const fn anomaly_word(anomaly: RunFactAnomaly) -> &'static str {
    match anomaly {
        RunFactAnomaly::IdentityMissing => "identity_missing",
        RunFactAnomaly::IdentityMismatch => "identity_mismatch",
        RunFactAnomaly::OriginInconsistent => "origin_inconsistent",
        RunFactAnomaly::PackageFactCountInvalid => "package_fact_count_invalid",
        RunFactAnomaly::TerminalStateInconsistent => "terminal_state_inconsistent",
        RunFactAnomaly::LeaseTerminalInconsistent => "lease_terminal_inconsistent",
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

    /// The page's candidates, each run once, from the index's rows at or after `low` (the
    /// window's first record or the extent's start, the later) through the snapshot, then the
    /// entry facts of each instance from its newest run on.
    fn candidates(&self, low: u64) -> GlobalLedgerResult<Vec<Candidate>> {
        let instance = self
            .request
            .instance_id
            .as_ref()
            .map(views::key)
            .transpose()?;
        let mut candidates = Vec::new();
        let mut runs: BTreeSet<String> = BTreeSet::new();
        for fact in
            run_facts::window_facts(self.connection, instance.as_deref(), (low, self.snapshot))?
        {
            if !self.in_window(fact.timestamp_unix_ms) || runs.contains(&fact.run_id) {
                continue;
            }
            // An admission's and a terminal's rows always name the instance.
            let Some(fact_instance) = fact.instance_id else {
                continue;
            };
            runs.insert(fact.run_id.clone());
            candidates.push(Candidate {
                run: fact.run_id,
                instance: fact_instance,
                bound: fact.sequence,
                identity: None,
            });
        }
        // H1: on each instance, a run with no such row in the window is newer than its newest
        // run with one, whose first such row its entry facts follow.
        let mut newest: BTreeMap<String, u64> = BTreeMap::new();
        for candidate in &candidates {
            let bound = newest
                .entry(candidate.instance.clone())
                .or_insert(candidate.bound);
            *bound = (*bound).max(candidate.bound);
        }
        let instances = match instance {
            Some(instance) => vec![instance],
            None => run_facts::known_instances(self.connection)?,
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
                    identity: Some(identity),
                });
            }
        }
        Ok(candidates)
    }

    /// The entry facts of `instance` (its canonical text) in the window from `start` through the
    /// snapshot, ascending, each with its run's identity; one without it is the run status read's
    /// `identity_missing`.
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
        let mut found = Vec::new();
        self.visit(&query, start.saturating_sub(1), |event| {
            match TaskRunIdentity::from_semantic_event(event.payload(), event.links()) {
                Some(identity) => {
                    found.push((event.sequence(), identity));
                    Ok(())
                }
                None => Err(inconsistent(
                    RunFactAnomaly::IdentityMissing,
                    event.sequence(),
                )),
            }
        })?;
        Ok(found)
    }

    /// Whether the run's own rows of the index (inside the extent, at or before the snapshot)
    /// leave it a match for the request's prefixes. A dispatch intent's id that does not start
    /// with the task prefix leaves none (the run has no such id, or two intents); without a row,
    /// a run the index covers whole (the extent starts at 1) has no intent, or no main
    /// admission; else its own records decide.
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
        self.visit(&query, 0, |event| {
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
            Ok(())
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
            self.catalog_task_id(&identity)?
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
        let links = event.links();
        RUN_LISTING_EVENT_TYPES.contains(&event.event_type())
            && links.run_id() == Some(&identity.run_id)
            && links.instance_id().is_some_and(|instance| {
                self.request
                    .instance_id
                    .is_none_or(|wanted| *instance == wanted)
            })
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

    /// The policy task id of the scheduled run `identity` names: the `task_id` of its one
    /// `policy.dispatch_intent` at or before the snapshot whose task link is the run's; none with
    /// no intent, two, or one of another task. When the index covers the whole ledger (the extent
    /// starts at 1) its rows name the run's intents and the one is read by its sequence; otherwise
    /// they are read by the run's link, as the run list reads them.
    fn catalog_task_id(&self, identity: &TaskRunIdentity) -> GlobalLedgerResult<Option<String>> {
        let intents = if self.from == 1 {
            let run = views::key(identity.run_id)?;
            let sequences = run_facts::run_keys(self.connection, &run, (1, self.snapshot))?
                .into_iter()
                .filter_map(|(sequence, key)| {
                    matches!(key, IndexedKey::Dispatch(_)).then_some(sequence)
                })
                .collect::<Vec<_>>();
            let [sequence] = sequences.as_slice() else {
                return Ok(None);
            };
            let intent = self.record_at(*sequence)?.filter(|record| {
                record.event_type() == EventType::PolicyDispatchIntent
                    && record.links().run_id() == Some(&identity.run_id)
            });
            let Some(intent) = intent else {
                return Err(unmatched(*sequence));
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
        let [intent] = intents.as_slice() else {
            return Ok(None);
        };
        if intent.links().task_id() != Some(&identity.task_id) {
            return Ok(None);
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

    /// Hands `visit` every record `query` selects after `after` through the snapshot, in ledger
    /// order, each read and authenticated on its own, in statements of `page_rows` rows.
    fn visit(
        &self,
        query: &EventQuery,
        after: u64,
        mut visit: impl FnMut(&LedgerEventMetadata) -> GlobalLedgerResult<()>,
    ) -> GlobalLedgerResult<()> {
        let selection = HistorySelection::of(query);
        let mut cursor = after;
        while cursor < self.snapshot {
            let page = read_history_rows(
                self.database,
                self.connection,
                (&selection, None),
                (cursor, self.snapshot),
                self.page_rows,
            )?;
            let full = page.len() >= self.page_rows;
            for event in &page {
                if selection.selects(event) {
                    visit(event)?;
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
