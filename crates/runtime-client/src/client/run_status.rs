// SPDX-License-Identifier: AGPL-3.0-only

//! Generic contained-run status (Workflow #338 R1): a client projection of one manual or
//! scheduled contained run read from its ledger events. It is read-only and never persisted.

use super::*;
use crate::codes::ClientCode;
// P32 B-1 (since 0.12.27): the run status types and the fold of a run's facts are the
// contract's (`actingcommand_contract::run_summary`), so this read and the Runtime's run
// summary (B-2) fold the same facts with one function. The types keep their paths here.
pub use actingcommand_contract::{
    ContainedRunEvidence, ContainedRunLease, ContainedRunProgress, ContainedRunState,
    ContainedRunTerminal, RunDispatch, RunOrigin,
};
use actingcommand_contract::{
    ContainedTaskLeaseTerminal, ExternalProbeSummary, ExternalRunnerTag, InstanceId, LeaseId,
    QueryRunsRow, RUN_LISTING_EVENT_TYPES, RunBriefStatus, RunFact, RunFactAnomaly, RunFold,
    RunLeaseTerminals, RunListingFacts, RunReads, TaskRunIdentity,
};

const RUN_STATUS_SCHEMA: &str = "actingcommand.run-status.v1";
const RUN_STATUS_OPERATION: Location = ClientLocation::ContainedRunStatus.location();
const RECENT_RUNS_OPERATION: Location = ClientLocation::RecentRuns.location();
const MAX_RECENT_RUNS: usize = 10;
/// The most runs one page of a run list holds (Workflow #389 MCP-3).
const MAX_RUN_LIST: usize = 100;
// The facts a run is listed by (Workflow #391 item 3) are the contract's
// `RUN_LISTING_EVENT_TYPES`: its main admission, its entry facts and its terminal. Listing by
// them reads none of the instance's other events. A run records one main admission and one
// terminal, but its entry gate's navigation and its shared interrupts record several entry
// facts (Workflow #373 NAV-5, NAV-6), so a busy window holds more entry facts than one read
// keeps (Workflow #411 A6): the listing keeps none of them.
/// #422 IDLE-OV (H1): the listing facts a run records one of each, its main admission and its
/// terminal. `latest_runs` lists these over its whole window and the entry facts, which a busy
/// window holds thousands of, only from its newest runs on.
const RUN_ADMISSION_AND_TERMINAL_TYPES: [EventType; 4] = [
    EventType::TaskRequested,
    EventType::TaskCompleted,
    EventType::TaskFailed,
    EventType::TaskCancelled,
];
/// P32 A-2 (#422 6468995196; design rd-1028/design-p32.md §2 A-2): what a run listing asks its
/// pages for and how it finds the run of one listing fact.
#[derive(Clone, Copy)]
struct ListingProjection {
    profile: ProjectionProfile,
    identity: fn(&ProjectedEvent) -> RuntimeClientResult<Option<TaskRunIdentity>>,
}

/// P32 A-2: a listing reads a fact's type, sequence, time and links, never its payload, so its
/// pages carry none (`Concise`): the Runtime clones, measures and sends no payload and the
/// client parses none, for the thousands of entry facts a busy window holds (v0.12.24: the
/// listing of one busy instance's day did not finish within the 24 s of `ac_runs` and
/// `ac_diagnose`). The run of a fact is read from its links (`listing_fact_identity`). The
/// profile is the request's existing member, which every Runtime answers.
const RUN_LISTING_PROJECTION: ListingProjection = ListingProjection {
    profile: ProjectionProfile::Concise,
    identity: listing_fact_identity,
};

/// The most pages one listing type is read in (Workflow #411 A6), each of up to 256 records:
/// the listing keeps no record, so it ends at its deadline or at its last page, never at a
/// record count.
const MAX_RUN_LISTING_PAGES: usize = 1_024;
/// The most runs one listing holds (Workflow #411 A6): before it, each listing type was read
/// into at most `MAX_RUN_SUMMARY_EVENTS` records, so every listing that fitted then fits.
const MAX_LISTED_RUNS: usize = RUN_LISTING_EVENT_TYPES.len() * MAX_RUN_SUMMARY_EVENTS;
/// The record types a run's own status reads (Workflow #411 A6), by its request and when a run
/// id is reversed to its request: the request's origin (`request_origin`), the run lease's own
/// release or expiry (`contained_run_lease_terminal`) and the run's semantic facts except its
/// per-frame and per-action ones (evidence, recognition, selection, effect), which the
/// projection never folds and which a long run records thousands of. The facts kept are the
/// ones the projection folds (main admission, entry facts, steps, terminal) and every one that
/// can be a run's first fact, whose sequence and time classify an interruption and filter a
/// window: a run without an entry check starts with its main admission, a run with one with
/// the geometry observation of its first frame (recorded before that frame's evidence), and a
/// run that ends before its first frame with its terminal intent.
const RUN_STATUS_EVENT_TYPES: [EventType; 17] = [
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

/// Selects one contained run by the request that submitted it or by its run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunKey {
    RequestId(RequestId),
    RunId(RunId),
}

/// Both modes read the same bounded run facts; `Brief` returns no step progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatusMode {
    Full,
    Brief,
}

/// `actingcommand.run-status.v1`: one contained run as its ledger events show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ContainedRunStatus {
    pub schema_version: &'static str,
    pub request_id: Option<RequestId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub correlation_id: Option<CorrelationId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<RunId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<TaskId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<InstanceId>,
    pub dispatch: RunDispatch,
    pub origin: RunOrigin,
    /// Workflow #336 PKG-S2 (option 丙): the admitted package's `package_id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_label: Option<String>,
    /// The `package_id` of each prerequisite or recovery package the run admitted, in order.
    pub recovery_package_labels: Vec<String>,
    /// Ledger revision 14 (Workflow #501 L-1, LD3): the tags of the run's external steps, sorted
    /// and without repeats, as the contract's fold collects them; absent for a native run, so its
    /// status keeps its bytes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub external: Vec<ExternalRunnerTag>,
    pub state: ContainedRunState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<ContainedRunTerminal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lease: Option<ContainedRunLease>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<ContainedRunProgress>,
    pub evidence: ContainedRunEvidence,
    /// Ledger revision 14 (Workflow #501 L-1, the coordinator's addition of 12-14): the full read
    /// only, what the information probe of each external step kept, in the order the steps
    /// started, as each step's effect recorded it, or the run's failed or cancelled terminal for
    /// the step the run ended in whose program did not exit on its own; absent for a native run,
    /// a run whose probes were off and the brief read, so their status keeps its bytes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub external_probes: Vec<ExternalStepProbe>,
}

/// Ledger revision 14 (Workflow #501 L-1): one external step's probe summary, as its
/// `task.effect_completed` recorded it (`external_result.probe`), or, for the step the run ended
/// in, the run's failed or cancelled terminal, beside the step's index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ExternalStepProbe {
    pub step_index: u32,
    pub probe: ExternalProbeSummary,
}

/// The most recent runs of one instance, newest first, all read at one ledger snapshot.
/// `incomplete` is set when the time budget ended the read before every run was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecentContainedRuns {
    pub runs: Vec<ContainedRunStatus>,
    pub incomplete: bool,
    pub snapshot_ledger_position: u64,
}

/// What a run list keeps (Workflow #389 MCP-3, `actingctl runs` / `ac_runs`); an unset member
/// keeps every run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunListFilter {
    /// Runs on this instance only.
    pub instance_id: Option<InstanceId>,
    /// Scheduled runs whose policy task id (`catalog_task_id`) starts with this text; a manual
    /// run has none and never matches.
    pub task_prefix: Option<String>,
    pub dispatch: Option<RunDispatch>,
    /// Runs in one of these states; empty keeps every state.
    pub states: Vec<ContainedRunState>,
}

/// Where a page of a run list starts: the snapshot its first page was read at and, on a later
/// page, the order sequence of the last run the page before it examined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunListPosition {
    pub snapshot_ledger_position: u64,
    pub before_sequence: u64,
}

/// One run of a run list: its brief run status, the policy task id of a scheduled run, its order
/// and its two times.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedContainedRun {
    pub status: ContainedRunStatus,
    /// The policy task a scheduled run was dispatched for: the `task_id` of its
    /// `policy.dispatch_intent`, named `catalog_task_id` where it stands beside the run's own
    /// task_id (`SchedulingOutcomeIdentity`). An opaque string from the resource side. Absent
    /// for a manual run.
    pub catalog_task_id: Option<String>,
    /// What the list orders by, newest first: the sequence of the run's first listing fact in
    /// the window (its main admission, or its entry check when it has one).
    pub order_sequence: u64,
    /// When the run recorded its first fact.
    pub first_fact_unix_ms: u64,
    /// When the run recorded its terminal, once it has one.
    pub terminal_unix_ms: Option<u64>,
}

/// One page of a run list, newest first, read at one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainedRunPage {
    pub runs: Vec<ListedContainedRun>,
    /// Where the next page starts; absent once every listed run was examined.
    pub next: Option<RunListPosition>,
    /// The deadline ended the page before it held `limit` runs and before every listed run was
    /// examined; `next` continues after the last run it examined.
    pub incomplete: bool,
    pub snapshot_ledger_position: u64,
}

struct StatusPages {
    events: Vec<ProjectedEvent>,
    snapshot: u64,
    complete: bool,
}

/// How one listing query ended (Workflow #411 A6): the snapshot it was read at, and whether it
/// reached its last page before its deadline.
struct ListingPages {
    snapshot: u64,
    complete: bool,
}

/// One run a listing found: its identity and (P32 B-1: the contract's `RunListingFacts`, the
/// fold the Runtime's run summary folds them with) its first listing fact in the window,
/// whether the window holds its main admission, and the terminal facts the window holds of it
/// (#422 QR-2b).
#[derive(Debug, Clone, Copy)]
struct ListedRun {
    identity: TaskRunIdentity,
    facts: RunListingFacts,
}

impl ListedRun {
    fn first(identity: TaskRunIdentity, event: &ProjectedEvent) -> Self {
        Self {
            identity,
            facts: RunListingFacts::first(event.sequence, event.event_type),
        }
    }

    /// The sequence of its first listing fact in the window: what the listing orders by.
    const fn sequence(&self) -> u64 {
        self.facts.order_sequence()
    }
}

/// #422 QR-2b: one run of a window's run listing (`list_window_runs`), as the listing alone
/// shows it, before any read of the run's own facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRun {
    pub identity: TaskRunIdentity,
    /// The sequence of its first listing fact in the window: what the listing orders by.
    pub order_sequence: u64,
    /// `Succeeded` or `Cancelled` when the window holds the run's one terminal and it is
    /// `task.completed` or `task.cancelled`: its status read would answer that state, so a
    /// reader that only needs to know that it is neither failed nor open need not read it. A
    /// settled run loses the identity checks of its own read (the listing checks its identity
    /// against its other listing facts only). `None` for a failed run, an open one, or one with
    /// more than one terminal (its status read refuses it).
    pub settled: Option<ContainedRunState>,
    /// Whether the window holds the run's main admission (`task.requested`), not only its
    /// entry facts or its terminal. A run listed without its admission began before the window
    /// (an entry fact can be an interrupt it handled mid-run), or ended before its admission
    /// (its entry check failed, or it ended before its first frame); only its status read
    /// tells which. A run with its admission in the window began in it, as its status read
    /// would find, except that a run with an entry check records its first frame's geometry
    /// (its first fact) and its entry check's facts before its admission, so a run whose entry
    /// check began before the window's start and whose admission falls in the window is
    /// counted in it.
    pub opened_in_window: bool,
}

/// #422 QR-2b: the runs of one window, each once, newest first by their first listing fact in
/// the window, all read at one snapshot. `complete` is false when the deadline ended a listing
/// read before its last page; a partial listing may hold an older run and miss a newer one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowRunListing {
    pub runs: Vec<WindowRun>,
    pub snapshot_ledger_position: u64,
    pub complete: bool,
}

/// #422 QR-2b: one listed run's brief status, read at its listing's snapshot, and when the run
/// recorded its first fact (a run first recorded before the window is not one of its runs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowRunStatus {
    pub status: ContainedRunStatus,
    pub first_fact_unix_ms: Option<u64>,
}

/// Workflow #467 RPT-2: one run named by its request or its run id: its brief status and the two
/// times a run list's row carries, without a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedRunStatus {
    pub status: ContainedRunStatus,
    /// When the run recorded its first fact; absent when the ledger holds no run of that id.
    pub first_fact_unix_ms: Option<u64>,
    /// When the run recorded its terminal, once it has one.
    pub terminal_unix_ms: Option<u64>,
}

/// The runs of one window, each once, oldest first by their first listing fact there, all read
/// at `snapshot`. `complete` is false when the deadline ended a read before its last page.
struct RunListing {
    runs: Vec<ListedRun>,
    snapshot: u64,
    complete: bool,
}

/// A run listing while its listing queries are folded into it (Workflow #411 A6; #422 IDLE-OV
/// H1): its runs, each once with its first listing fact read so far, at the snapshot of its
/// first query.
struct RunListingFold {
    runs: Vec<ListedRun>,
    listed: BTreeMap<RequestId, usize>,
    runs_seen: BTreeSet<RunId>,
    snapshot: Option<u64>,
    complete: bool,
    projection: ListingProjection,
}

impl RunListingFold {
    fn at(snapshot: Option<u64>, projection: ListingProjection) -> Self {
        Self {
            runs: Vec::new(),
            listed: BTreeMap::new(),
            runs_seen: BTreeSet::new(),
            snapshot,
            complete: true,
            projection,
        }
    }

    /// The first listing fact read so far of the `nth` newest run by that fact (1: the
    /// newest); `None` when fewer runs are listed.
    fn nth_newest_first_sequence(&self, nth: usize) -> Option<u64> {
        let mut sequences = self
            .runs
            .iter()
            .map(ListedRun::sequence)
            .collect::<Vec<_>>();
        sequences.sort_unstable();
        sequences
            .len()
            .checked_sub(nth)
            .and_then(|index| sequences.get(index).copied())
    }

    /// One listing fact: a run it names the first time is listed, a later fact of a listed
    /// run can only move its first listing fact earlier.
    fn fold(&mut self, event: &ProjectedEvent) -> RuntimeClientResult<()> {
        let Some(identity) = (self.projection.identity)(event)? else {
            return Ok(());
        };
        match self.listed.get(&identity.request_id) {
            Some(index) => {
                let run = &mut self.runs[*index];
                if run.identity != identity {
                    return Err(status_error(ClientCode::RunStatusIdentityMismatch));
                }
                run.facts.fold(event.sequence, event.event_type);
            }
            None => {
                if !self.runs_seen.insert(identity.run_id) {
                    return Err(status_error(ClientCode::RunStatusIdentityAmbiguous));
                }
                if self.runs.len() == MAX_LISTED_RUNS {
                    return Err(RuntimeClientError::fatal(
                        ClientCode::RunStatusResidentLimitExceeded,
                        RECENT_RUNS_OPERATION,
                    ));
                }
                self.listed.insert(identity.request_id, self.runs.len());
                self.runs.push(ListedRun::first(identity, event));
            }
        }
        Ok(())
    }

    /// The listing, oldest first by each run's first listing fact.
    fn finish(mut self) -> RunListing {
        self.runs.sort_by_key(ListedRun::sequence);
        RunListing {
            runs: self.runs,
            snapshot: self.snapshot.unwrap_or(0),
            complete: self.complete,
        }
    }
}

struct ReadRunStatus {
    status: ContainedRunStatus,
    first_fact_timestamp_unix_ms: Option<u64>,
    terminal_timestamp_unix_ms: Option<u64>,
}

impl RuntimeClient {
    /// Projects one contained run, manual or scheduled, from its ledger events (Workflow #338
    /// R1). A run with a fact before a later Runtime start or takeover without a terminal is
    /// `interrupted_unterminated`; RUN-LEASE-END: so is a run without a terminal whose lease was
    /// released or expired. Read-only.
    pub fn contained_run_status(
        &self,
        key: RunKey,
        mode: RunStatusMode,
    ) -> RuntimeClientResult<ContainedRunStatus> {
        self.read_contained_run_status(key, mode, None, None)?
            .map(|read| read.status)
            .ok_or_else(|| status_error(ClientCode::RunStatusReadIncomplete))
    }

    /// Workflow #467 RPT-2: the run `key` names as `list_contained_runs` reads each run it lists,
    /// its brief status and its two times, read by that id alone and never by a window; a run the
    /// ledger does not hold is `not_found`. `None` when `deadline`, checked between pages, ended
    /// the read. Read-only.
    pub fn named_run_status(
        &self,
        key: RunKey,
        deadline: Instant,
    ) -> RuntimeClientResult<Option<NamedRunStatus>> {
        Ok(self
            .read_contained_run_status(key, RunStatusMode::Brief, None, Some(deadline))?
            .map(|read| NamedRunStatus {
                status: read.status,
                first_fact_unix_ms: read.first_fact_timestamp_unix_ms,
                terminal_unix_ms: read.terminal_timestamp_unix_ms,
            }))
    }

    /// The newest `limit` (1-10) contained runs first recorded on `instance` since
    /// `since_unix_ms`, newest first, each in brief mode (Workflow #411 A42; #422 IDLE-OV).
    /// The window is listed forward, by run, on the instance, each listing query a first page
    /// that normally starts at the window's first record (LN-WS R3):
    /// - its main admissions and terminals over the whole window, a few facts per run;
    /// - then its entry facts (H1), which a busy instance records thousands of a day, only from
    ///   the first listing fact of the `limit`-th newest run found (for the overview, the
    ///   newest), or from the window's start when fewer were found. Runs on one instance do not
    ///   overlap: a run records its facts under its lease, the scheduler holds one lease per
    ///   instance, and an entry fact is recorded only before the run's end phase. So every
    ///   entry fact of a newer run, also of one still in its entry phase, lies after that fact.
    ///   The one fact recorded after a lease ended is a terminal the sweep's expiry found
    ///   (#411 A64); a run without a main admission that ends so is listed at that terminal.
    ///
    /// An instance without a run in the window so normally costs one page per listing type,
    /// however many records of other types the window holds; a busy one its admissions and
    /// terminals and the entry facts of its newest runs, not those of the whole window. A first
    /// page whose window lookup the Runtime's read budget cut (the budget was spent waiting for
    /// the shared connection) starts at the query's first sequence instead (sequence 1 without
    /// `from_sequence`) and pages through the history before the window on the type's index,
    /// its rows still filtered to the window. Its runs are then read newest first. An instance
    /// without a run since `since_unix_ms` answers no run, complete. A listing `deadline` ended
    /// is `incomplete` with no run (it may miss a newer run), never "no run"; `deadline` is
    /// checked between reads, and reaching it ends the read `incomplete`. Read-only.
    pub fn latest_runs(
        &self,
        instance: InstanceId,
        since_unix_ms: u64,
        limit: usize,
        deadline: Instant,
    ) -> RuntimeClientResult<RecentContainedRuns> {
        if limit == 0 || limit > MAX_RECENT_RUNS {
            return Err(RuntimeClientError::fatal(
                ClientCode::RecentRunsLimitInvalid,
                RECENT_RUNS_OPERATION,
            ));
        }
        let window = EventQuery {
            instance_id: Some(instance),
            from_timestamp_unix_ms: Some(since_unix_ms),
            ..EventQuery::default()
        };
        let mut fold = RunListingFold::at(None, RUN_LISTING_PROJECTION);
        self.fold_run_listing(
            &mut fold,
            &RUN_ADMISSION_AND_TERMINAL_TYPES,
            &window,
            Some(deadline),
        )?;
        // H1: the entry facts from the `limit`-th newest run found on; a run they list besides
        // came after it. An incomplete fold reads no further.
        let entries = EventQuery {
            from_sequence: fold.nth_newest_first_sequence(limit),
            ..window
        };
        self.fold_run_listing(
            &mut fold,
            &[EventType::TaskEntryPreflight],
            &entries,
            Some(deadline),
        )?;
        let listing = fold.finish();
        let mut latest = RecentContainedRuns {
            runs: Vec::with_capacity(limit),
            incomplete: !listing.complete,
            snapshot_ledger_position: listing.snapshot,
        };
        // A partial listing may hold an older run and miss a newer one.
        if latest.incomplete {
            return Ok(latest);
        }
        for listed in listing.runs.iter().rev() {
            if Instant::now() >= deadline {
                latest.incomplete = true;
                return Ok(latest);
            }
            let Some(status) = self.read_contained_run_status(
                RunKey::RequestId(listed.identity.request_id),
                RunStatusMode::Brief,
                Some(listing.snapshot),
                Some(deadline),
            )?
            else {
                latest.incomplete = true;
                return Ok(latest);
            };
            // A later fact inside the window does not make an older run recent.
            if status
                .first_fact_timestamp_unix_ms
                .is_some_and(|first| first >= since_unix_ms)
            {
                latest.runs.push(status.status);
                if latest.runs.len() == limit {
                    return Ok(latest);
                }
            }
        }
        Ok(latest)
    }

    /// One page of the contained runs first recorded from `since_unix_ms` to `until_unix_ms`
    /// (Workflow #389 MCP-3, `actingctl runs` / `ac_runs`). The runs of the window are listed by
    /// run (Workflow #391 item 3), and examined newest first by their order sequence: each
    /// is read in brief mode and kept when `filter` keeps it, until `limit` (1-100) are kept.
    /// A scheduled run also gets its policy task id, from its dispatch intent; `task_prefix`
    /// matches that id, so a run without one is not kept and not read. `from` continues an
    /// earlier page at that page's snapshot. `deadline` is checked between runs; reaching it ends
    /// the page `incomplete`. Read-only.
    pub fn list_contained_runs(
        &self,
        since_unix_ms: u64,
        until_unix_ms: Option<u64>,
        filter: &RunListFilter,
        from: Option<RunListPosition>,
        limit: usize,
        deadline: Instant,
    ) -> RuntimeClientResult<ContainedRunPage> {
        if limit == 0 || limit > MAX_RUN_LIST {
            return Err(RuntimeClientError::fatal(
                ClientCode::RecentRunsLimitInvalid,
                RECENT_RUNS_OPERATION,
            ));
        }
        let listing = self.list_runs(
            &EventQuery {
                instance_id: filter.instance_id,
                from_timestamp_unix_ms: Some(since_unix_ms),
                to_timestamp_unix_ms: until_unix_ms,
                ..EventQuery::default()
            },
            from.map(|position| position.snapshot_ledger_position),
            Some(deadline),
            RUN_LISTING_PROJECTION,
        )?;
        let before = from.map_or(u64::MAX, |position| position.before_sequence);
        let mut page = ContainedRunPage {
            runs: Vec::new(),
            next: None,
            incomplete: false,
            snapshot_ledger_position: listing.snapshot,
        };
        let position = |before_sequence| RunListPosition {
            snapshot_ledger_position: listing.snapshot,
            before_sequence,
        };
        // A partial listing may miss a run between two it holds: no run is examined, and the
        // next page starts where this one did.
        if !listing.complete {
            page.incomplete = true;
            page.next = Some(position(before));
            return Ok(page);
        }
        let mut examined = before;
        for listed in listing
            .runs
            .iter()
            .rev()
            .filter(|listed| listed.sequence() < before)
        {
            if page.runs.len() == limit {
                page.next = Some(position(examined));
                break;
            }
            if Instant::now() >= deadline {
                page.incomplete = true;
                page.next = Some(position(examined));
                break;
            }
            let identity = listed.identity;
            // Workflow #389 MCP-3 ruling: task_prefix matches the policy task id, which only a
            // scheduled run has. A run without one, or whose one does not start with the
            // prefix, is not read. P32 A-1: an intent read the deadline ended examined nothing.
            let mut catalog_task_id = None;
            if let Some(prefix) = &filter.task_prefix {
                match self.dispatched_catalog_task_id(identity, listing.snapshot, Some(deadline))? {
                    None => {
                        page.incomplete = true;
                        page.next = Some(position(examined));
                        break;
                    }
                    Some(Some(found)) if found.starts_with(prefix.as_str()) => {
                        catalog_task_id = Some(found);
                    }
                    Some(_) => {
                        examined = listed.sequence();
                        continue;
                    }
                }
            }
            let Some(read) = self.read_contained_run_status(
                RunKey::RequestId(identity.request_id),
                RunStatusMode::Brief,
                Some(listing.snapshot),
                Some(deadline),
            )?
            else {
                page.incomplete = true;
                page.next = Some(position(examined));
                break;
            };
            // Where the next page starts when this run's dispatch intent read is cut.
            let unexamined = examined;
            examined = listed.sequence();
            // A run first recorded before the window is not one of its runs.
            let Some(first_fact_unix_ms) = read
                .first_fact_timestamp_unix_ms
                .filter(|first| *first >= since_unix_ms)
            else {
                continue;
            };
            if filter
                .dispatch
                .is_some_and(|dispatch| read.status.dispatch != dispatch)
                || (!filter.states.is_empty() && !filter.states.contains(&read.status.state))
            {
                continue;
            }
            // Only a scheduled run carries a policy task id; a manual one never matches a
            // task_prefix. P32 A-1: an intent read the deadline ended leaves the run unexamined.
            let catalog_task_id = match (read.status.dispatch, catalog_task_id) {
                (RunDispatch::Scheduled, Some(found)) => Some(found),
                (RunDispatch::Scheduled, None) => match self.dispatched_catalog_task_id(
                    identity,
                    listing.snapshot,
                    Some(deadline),
                )? {
                    Some(found) => found,
                    None => {
                        page.incomplete = true;
                        page.next = Some(position(unexamined));
                        break;
                    }
                },
                _ if filter.task_prefix.is_some() => continue,
                _ => None,
            };
            page.runs.push(ListedContainedRun {
                status: read.status,
                catalog_task_id,
                order_sequence: listed.sequence(),
                first_fact_unix_ms,
                terminal_unix_ms: read.terminal_timestamp_unix_ms,
            });
        }
        Ok(page)
    }

    /// #422 QR-2b: the contained runs with a listing fact since `since_unix_ms`, on `instance`
    /// or on every instance, listed once as `list_contained_runs` lists them (each listing
    /// type one query, its pages without run recovery, all at one snapshot), newest first, and
    /// none of them read. Each run says what the listing alone shows of it (`WindowRun`): a
    /// reader reads with `window_run_status` and `window_run_catalog_task_id`, at the listing's
    /// snapshot, only the runs it needs, so one listing serves every part of a reader that
    /// needs the window's runs. `deadline` is checked between pages; reaching it ends the
    /// listing `complete: false`. Read-only.
    pub fn list_window_runs(
        &self,
        instance: Option<InstanceId>,
        since_unix_ms: u64,
        deadline: Instant,
    ) -> RuntimeClientResult<WindowRunListing> {
        self.window_run_listing(instance, since_unix_ms, deadline, RUN_LISTING_PROJECTION)
    }

    /// P32 A-2, tests only: `list_window_runs` as it read before A-2, its pages asked for
    /// `Forensic` and each fact's run found from its payload (`run_fact_identity`), for the
    /// gate that holds both listings equal.
    #[cfg(test)]
    pub(crate) fn list_window_runs_from_payloads(
        &self,
        instance: Option<InstanceId>,
        since_unix_ms: u64,
        deadline: Instant,
    ) -> RuntimeClientResult<WindowRunListing> {
        self.window_run_listing(
            instance,
            since_unix_ms,
            deadline,
            ListingProjection {
                profile: ProjectionProfile::Forensic,
                identity: run_fact_identity,
            },
        )
    }

    fn window_run_listing(
        &self,
        instance: Option<InstanceId>,
        since_unix_ms: u64,
        deadline: Instant,
        projection: ListingProjection,
    ) -> RuntimeClientResult<WindowRunListing> {
        let listing = self.list_runs(
            &EventQuery {
                instance_id: instance,
                from_timestamp_unix_ms: Some(since_unix_ms),
                ..EventQuery::default()
            },
            None,
            Some(deadline),
            projection,
        )?;
        Ok(WindowRunListing {
            runs: listing
                .runs
                .iter()
                .rev()
                .map(|run| WindowRun {
                    identity: run.identity,
                    order_sequence: run.sequence(),
                    settled: run.facts.settled(),
                    opened_in_window: run.facts.opened(),
                })
                .collect(),
            snapshot_ledger_position: listing.snapshot,
            complete: listing.complete,
        })
    }

    /// #422 QR-2b: the brief status of one run of a `list_window_runs` listing, read at that
    /// listing's `snapshot` as `list_contained_runs` reads it; `None` when `deadline`, checked
    /// between pages, ended the read (P32 A-1: also one of its Runtime restart or lease reads).
    /// Read-only.
    pub fn window_run_status(
        &self,
        run: &WindowRun,
        snapshot: u64,
        deadline: Instant,
    ) -> RuntimeClientResult<Option<WindowRunStatus>> {
        Ok(self
            .read_contained_run_status(
                RunKey::RequestId(run.identity.request_id),
                RunStatusMode::Brief,
                Some(snapshot),
                Some(deadline),
            )?
            .map(|read| WindowRunStatus {
                status: read.status,
                first_fact_unix_ms: read.first_fact_timestamp_unix_ms,
            }))
    }

    /// #422 QR-2b: the policy task id of one run of a `list_window_runs` listing (the `task_id`
    /// of its `policy.dispatch_intent`, as `list_contained_runs` reads it for a scheduled run),
    /// read at the listing's `snapshot`: `Some(None)` for a run dispatched by hand. P32 A-1:
    /// a page the Runtime's read budget cut goes on to its next page; `None` when `deadline`,
    /// checked between pages, ended the read first, as `window_run_status` answers then.
    /// Read-only.
    pub fn window_run_catalog_task_id(
        &self,
        run: &WindowRun,
        snapshot: u64,
        deadline: Instant,
    ) -> RuntimeClientResult<Option<Option<String>>> {
        self.dispatched_catalog_task_id(run.identity, snapshot, Some(deadline))
    }

    /// The runs `window` holds a listing fact of (Workflow #391 item 3), one query per listing
    /// fact type, all at `snapshot` or else at the first query's; each run once, under the
    /// identity checks of a run's own read. A later fact inside the window does not list an
    /// older run first: the order is by each run's first listing fact in the window. Each
    /// page's facts are folded into the runs as the page arrives and none is kept (Workflow
    /// #411 A6), so however many listing facts the window holds, the listing holds its runs
    /// only, at most `MAX_LISTED_RUNS` of them.
    fn list_runs(
        &self,
        window: &EventQuery,
        snapshot: Option<u64>,
        deadline: Option<Instant>,
        projection: ListingProjection,
    ) -> RuntimeClientResult<RunListing> {
        let mut fold = RunListingFold::at(snapshot, projection);
        self.fold_run_listing(&mut fold, &RUN_LISTING_EVENT_TYPES, window, deadline)?;
        Ok(fold.finish())
    }

    /// Folds the listing facts of `event_types` in `window` into `fold`, one query per type at
    /// the fold's snapshot (or else the first query's, which the fold keeps). A query its
    /// deadline ended leaves the fold incomplete and reads no further type; an incomplete fold
    /// reads nothing.
    fn fold_run_listing(
        &self,
        fold: &mut RunListingFold,
        event_types: &[EventType],
        window: &EventQuery,
        deadline: Option<Instant>,
    ) -> RuntimeClientResult<()> {
        for event_type in event_types {
            if !fold.complete {
                break;
            }
            let profile = fold.projection.profile;
            let read = self.visit_listing_pages(
                EventQuery {
                    event_type: Some(*event_type),
                    ..window.clone()
                },
                profile,
                fold.snapshot,
                deadline,
                |event| fold.fold(event),
            )?;
            fold.snapshot = Some(read.snapshot);
            fold.complete = read.complete;
        }
        Ok(())
    }

    /// Every page of one listing query on one snapshot (Workflow #411 A6), with the cursor,
    /// snapshot and order checks of `read_status_pages`, each asked for `profile` (P32 A-2:
    /// `Concise`, no payload). Each record is handed to
    /// `visit` as its page arrives and is not kept, so the read is bounded by its deadline
    /// (reaching it ends the read with `complete: false`) and by `MAX_RUN_LISTING_PAGES`, not by
    /// a record count.
    fn visit_listing_pages(
        &self,
        query: EventQuery,
        profile: ProjectionProfile,
        snapshot: Option<u64>,
        deadline: Option<Instant>,
        mut visit: impl FnMut(&ProjectedEvent) -> RuntimeClientResult<()>,
    ) -> RuntimeClientResult<ListingPages> {
        let invalid = |code| RuntimeClientError::fatal(code, RECENT_RUNS_OPERATION);
        let mut event_ids = BTreeSet::<EventId>::new();
        let mut cursor = None;
        let mut position = snapshot;
        let mut last_sequence = 0_u64;
        for _ in 0..MAX_RUN_LISTING_PAGES {
            // #422 QR-2: the listing reads no run recovery, so its pages ask for none.
            let mut request =
                RuntimeEventQueryPageRequest::new(MAX_RUNTIME_EVENT_QUERY_EVENTS, cursor.clone())
                    .map_err(|_| invalid(ClientCode::RunStatusPageRequestInvalid))?
                    .without_run_recovery();
            if cursor.is_none()
                && let Some(snapshot) = snapshot
            {
                request = request
                    .at_snapshot(snapshot)
                    .map_err(|_| invalid(ClientCode::RunStatusPageRequestInvalid))?;
            }
            let page = self.query_event_page(query.clone(), profile, request)?;
            let page_position = page.snapshot_ledger_position();
            if position.is_some_and(|expected| expected != page_position) {
                return Err(invalid(ClientCode::RunStatusSnapshotChanged));
            }
            position = Some(page_position);
            for event in page.events() {
                if event.sequence <= last_sequence || !event_ids.insert(event.event_id) {
                    return Err(invalid(ClientCode::RunStatusPaginationInvalid));
                }
                last_sequence = event.sequence;
                visit(event)?;
            }
            if !page.has_more() {
                return Ok(ListingPages {
                    snapshot: page_position,
                    complete: true,
                });
            }
            let next = page
                .next_cursor()
                .cloned()
                .ok_or_else(|| invalid(ClientCode::RunStatusPaginationInvalid))?;
            let previous_sequence = cursor.as_ref().map_or(0, |value| value.after_sequence());
            // #411 A51: a page the Runtime's read budget cut goes on after the position its
            // read reached, at or after its last row.
            if next.after_sequence() < last_sequence || next.after_sequence() <= previous_sequence {
                return Err(invalid(ClientCode::RunStatusPaginationInvalid));
            }
            cursor = Some(next);
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Ok(ListingPages {
                    snapshot: page_position,
                    complete: false,
                });
            }
        }
        Err(invalid(ClientCode::RunStatusPageLimitExceeded))
    }

    /// The policy task id of the run `identity` names (Workflow #389 MCP-3 ruling): the `task_id`
    /// of its one `policy.dispatch_intent`. The intent is linked to the run and its task but
    /// recorded under the admission request, not the run's own request, so it is read with one
    /// bounded query by run at `snapshot`. A run dispatched by hand has none (`Some(None)`).
    /// The id is an opaque string from the resource side and is never parsed. `None` when
    /// `deadline` ended the read (P32 A-1, `first_status_events`).
    fn dispatched_catalog_task_id(
        &self,
        identity: TaskRunIdentity,
        snapshot: u64,
        deadline: Option<Instant>,
    ) -> RuntimeClientResult<Option<Option<String>>> {
        let query = EventQuery {
            run_id: Some(identity.run_id),
            event_type: Some(EventType::PolicyDispatchIntent),
            ..EventQuery::default()
        };
        let Some(intents) = self.first_status_events(query, 2, snapshot, deadline)? else {
            return Ok(None);
        };
        let intent = match intents.as_slice() {
            [] => return Ok(Some(None)),
            [intent] => intent,
            _ => return Err(status_error(ClientCode::RunStatusIdentityAmbiguous)),
        };
        if intent.links.task_id() != Some(&identity.task_id) {
            return Err(status_error(ClientCode::RunStatusIdentityMismatch));
        }
        match full_payload(intent)? {
            EventPayload::Policy(PolicyPayload::DispatchIntent(payload)) => {
                Ok(Some(Some(payload.task_id().to_owned())))
            }
            _ => Err(status_error(ClientCode::RunStatusIdentityMissing)),
        }
    }

    /// `None` only when `deadline` ended a paged read before its last page (P32 A-1: also a
    /// Runtime restart read or a lease read). Both reads, by run and by request, read
    /// `RUN_STATUS_EVENT_TYPES` only (Workflow #411 A6).
    fn read_contained_run_status(
        &self,
        key: RunKey,
        mode: RunStatusMode,
        snapshot: Option<u64>,
        deadline: Option<Instant>,
    ) -> RuntimeClientResult<Option<ReadRunStatus>> {
        let (request_id, snapshot) = match key {
            RunKey::RequestId(request_id) => (request_id, snapshot),
            RunKey::RunId(run_id) => {
                let read = self.read_status_pages(
                    EventQuery {
                        run_id: Some(run_id),
                        event_types: RUN_STATUS_EVENT_TYPES.to_vec(),
                        ..EventQuery::default()
                    },
                    snapshot,
                    deadline,
                    RUN_STATUS_OPERATION,
                )?;
                if !read.complete {
                    return Ok(None);
                }
                let mut request_ids = Vec::new();
                for event in &read.events {
                    if let Some(identity) = run_fact_identity(event)? {
                        let request_id = identity.request_id;
                        if !request_ids.contains(&request_id) {
                            request_ids.push(request_id);
                        }
                    }
                }
                match request_ids.as_slice() {
                    [] => {
                        return Ok(Some(ReadRunStatus {
                            status: ContainedRunStatus::not_found(
                                None,
                                Some(run_id),
                                read.snapshot,
                            ),
                            first_fact_timestamp_unix_ms: None,
                            terminal_timestamp_unix_ms: None,
                        }));
                    }
                    [request_id] => (*request_id, Some(read.snapshot)),
                    _ => return Err(status_error(ClientCode::RunStatusIdentityAmbiguous)),
                }
            }
        };
        let query = EventQuery {
            request_id: Some(request_id),
            event_types: RUN_STATUS_EVENT_TYPES.to_vec(),
            ..EventQuery::default()
        };
        let read = self.read_status_pages(query, snapshot, deadline, RUN_STATUS_OPERATION)?;
        if !read.complete {
            return Ok(None);
        }
        let snapshot = read.snapshot;
        let events = read.events;
        if events.is_empty() {
            return Ok(Some(ReadRunStatus {
                status: ContainedRunStatus::not_found(Some(request_id), None, snapshot),
                first_fact_timestamp_unix_ms: None,
                terminal_timestamp_unix_ms: None,
            }));
        }

        // P32 B-1: the facts are folded by the contract's `RunFold`, the fold the Runtime's run
        // summary (B-2) folds them with. They come in sequence order, so the fold's anomaly
        // after each fact is the first one the facts so far hold: the read refuses at the same
        // fact, with the same code, as when it checked each fact itself (its origin, then its
        // payload, then its identity, then what it records).
        let mut fold = RunFold::new();
        for event in &events {
            let (semantic, unreadable) = match full_payload(event) {
                Ok(EventPayload::Task(TaskPayload::Semantic(payload))) => {
                    (Some(payload.fact()), None)
                }
                Ok(_) => (None, None),
                Err(error) => (None, Some(error)),
            };
            fold.fold(RunFact {
                sequence: event.sequence,
                event_id: event.event_id,
                timestamp_unix_ms: event.timestamp_unix_ms,
                event_type: event.event_type,
                source: event.origin.source(),
                links: &event.links,
                semantic,
            });
            if let Some(anomaly) = fold.anomaly_found() {
                return Err(status_error(anomaly_code(anomaly)));
            }
            if let Some(error) = unreadable {
                return Err(error);
            }
        }

        // Every record's links agree with each other and with the run's first semantic fact.
        let links = fold
            .links()
            .map_err(|anomaly| status_error(anomaly_code(anomaly)))?;
        if fold
            .identity()
            .is_some_and(|identity| identity.request_id != request_id)
        {
            return Err(status_error(ClientCode::RunStatusIdentityMismatch));
        }
        if let RunKey::RunId(expected) = key
            && links.run_id != Some(expected)
        {
            return Err(status_error(ClientCode::RunStatusIdentityMismatch));
        }
        let first_fact = fold.first_fact();
        let admitted_sequence = fold.admitted_sequence();
        // P32 A-1: a restart or lease read the deadline ended leaves the run unread, never
        // "no restart" or "no lease terminal".
        let restarted_after_first_fact = match first_fact {
            Some((sequence, _)) => {
                let Some(restarted) = self.runtime_restarted_since(sequence, snapshot, deadline)?
                else {
                    return Ok(None);
                };
                restarted
            }
            None => false,
        };
        let restarted_after_admission = match admitted_sequence {
            Some(sequence) if restarted_after_first_fact => {
                let Some(restarted) = self.runtime_restarted_since(sequence, snapshot, deadline)?
                else {
                    return Ok(None);
                };
                restarted
            }
            Some(_) => false,
            None => false,
        };
        let lease_terminal = match fold
            .lease_id()
            .map_err(|anomaly| status_error(anomaly_code(anomaly)))?
        {
            Some(lease_id) => {
                let Some(terminal) = self.contained_run_lease_terminal(
                    lease_id,
                    fold.lease_terminals(),
                    snapshot,
                    deadline,
                )?
                else {
                    return Ok(None);
                };
                terminal
            }
            None => None,
        };
        let brief = fold
            .brief(
                request_id,
                snapshot,
                RunReads {
                    restarted_after_first_fact,
                    restarted_after_admission,
                    lease_terminal,
                },
            )
            .map_err(|anomaly| status_error(anomaly_code(anomaly)))?;
        // Ledger revision 14 (Workflow #501 L-1): only the full read of a run with an external
        // step reads its external steps' effects; a native run and the brief read read nothing
        // more.
        let external_probes = if mode == RunStatusMode::Full && !brief.external.is_empty() {
            let Some(probes) = self.external_probes(&events, snapshot, deadline)? else {
                return Ok(None);
            };
            probes
        } else {
            Vec::new()
        };
        Ok(Some(ReadRunStatus {
            status: ContainedRunStatus {
                schema_version: RUN_STATUS_SCHEMA,
                request_id: Some(brief.request_id),
                correlation_id: brief.correlation_id,
                run_id: brief.run_id,
                task_id: brief.task_id,
                instance_id: brief.instance_id,
                dispatch: brief.dispatch,
                origin: brief.origin,
                package_label: brief.package_label,
                recovery_package_labels: brief.recovery_package_labels,
                external: brief.external,
                state: brief.state,
                terminal: brief.terminal,
                lease: brief.lease,
                progress: if mode == RunStatusMode::Full {
                    fold.progress().cloned()
                } else {
                    None
                },
                evidence: brief.evidence,
                external_probes,
            },
            first_fact_timestamp_unix_ms: first_fact.map(|(_, timestamp)| timestamp),
            terminal_timestamp_unix_ms: fold.terminal().map(|(_, timestamp)| timestamp),
        }))
    }

    /// Ledger revision 14 (Workflow #501 L-1, the coordinator's addition of 12-14): the probe
    /// summary of each external step of a run, in the order the steps started. Each start among
    /// `events` (the run's status records) that carries a tag is followed by its action id to the
    /// step's one `task.effect_completed` (one targeted read a step, at `snapshot`), whose
    /// program's result lists its `probe` when it has one. The external step the run ended in,
    /// started last and never finished, whose program did not exit on its own, has no effect:
    /// its probe is the one the run's failed or cancelled terminal, among `events` too, recorded
    /// in its program's result. `None` when `deadline` ended a read.
    fn external_probes(
        &self,
        events: &[ProjectedEvent],
        snapshot: u64,
        deadline: Option<Instant>,
    ) -> RuntimeClientResult<Option<Vec<ExternalStepProbe>>> {
        let mut probes = Vec::new();
        // The step the run is in: its index, and whether it is an external step whose effect
        // gave no probe; `None` once it finished.
        let mut current: Option<(u32, bool)> = None;
        for event in events {
            let EventPayload::Task(TaskPayload::Semantic(payload)) = full_payload(event)? else {
                continue;
            };
            let (step_index, action_id) = match payload.fact() {
                TaskSemanticFact::StepStarted {
                    step_index,
                    external,
                    ..
                } => {
                    current = Some((*step_index, external.is_some()));
                    match (external, event.links.action_id()) {
                        (Some(_), Some(action_id)) => (*step_index, *action_id),
                        _ => continue,
                    }
                }
                TaskSemanticFact::StepFinished { step_index, .. } => {
                    if current.is_some_and(|(index, _)| index == *step_index) {
                        current = None;
                    }
                    continue;
                }
                TaskSemanticFact::TerminalCommitted {
                    external_result: Some(result),
                    ..
                } => {
                    if let Some((step_index, true)) = current
                        && let Some(probe) = result.probe
                    {
                        probes.push(ExternalStepProbe { step_index, probe });
                    }
                    continue;
                }
                _ => continue,
            };
            let query = EventQuery {
                action_id: Some(action_id),
                event_type: Some(EventType::TaskEffectCompleted),
                ..EventQuery::default()
            };
            let Some(effects) = self.first_status_events(query, 1, snapshot, deadline)? else {
                return Ok(None);
            };
            for effect in &effects {
                if let EventPayload::Task(TaskPayload::Semantic(payload)) = full_payload(effect)?
                    && let TaskSemanticFact::EffectCompleted {
                        external_result: Some(result),
                        ..
                    } = payload.fact()
                    && let Some(probe) = result.probe
                {
                    probes.push(ExternalStepProbe { step_index, probe });
                    current = Some((step_index, false));
                }
            }
        }
        Ok(Some(probes))
    }

    /// Any Runtime start or takeover at or after `sequence`, at `snapshot`. Neither event links
    /// a request and the event origin carries no epoch, so each is one targeted query. `None`
    /// when `deadline` ended a read (P32 A-1, `first_status_events`).
    fn runtime_restarted_since(
        &self,
        sequence: u64,
        snapshot: u64,
        deadline: Option<Instant>,
    ) -> RuntimeClientResult<Option<bool>> {
        for event_type in [EventType::RuntimeStarted, EventType::RuntimeTakeover] {
            let query = EventQuery {
                event_type: Some(event_type),
                from_sequence: Some(sequence),
                ..EventQuery::default()
            };
            match self.first_status_events(query, 1, snapshot, deadline)? {
                None => return Ok(None),
                Some(found) if !found.is_empty() => return Ok(Some(true)),
                Some(_) => {}
            }
        }
        Ok(Some(false))
    }

    /// The run lease's terminal: the request's own release when it has one (`request_terminals`,
    /// the release or expiry records the run's own facts hold of its one lease), else the
    /// lease's release or expiry (an expiry or a connection cleanup does not link the request),
    /// folded as the contract's `RunLeaseTerminals` (P32 B-1). `Some(None)` when it has none;
    /// `None` when `deadline` ended a read (P32 A-1, `first_status_events`).
    fn contained_run_lease_terminal(
        &self,
        lease_id: LeaseId,
        request_terminals: RunLeaseTerminals,
        snapshot: u64,
        deadline: Option<Instant>,
    ) -> RuntimeClientResult<Option<Option<ContainedTaskLeaseTerminal>>> {
        let mut terminals = request_terminals;
        if terminals.is_empty() {
            for event_type in [EventType::LeaseReleased, EventType::LeaseExpired] {
                let query = EventQuery {
                    lease_id: Some(lease_id),
                    event_type: Some(event_type),
                    ..EventQuery::default()
                };
                let Some(found) = self.first_status_events(query, 2, snapshot, deadline)? else {
                    return Ok(None);
                };
                for event in &found {
                    terminals.fold(event.sequence, event.event_type);
                }
            }
        }
        terminals
            .terminal()
            .map(Some)
            .map_err(|anomaly| status_error(anomaly_code(anomaly)))
    }

    /// The first `limit` records `query` selects at `snapshot`, without run recovery (#422
    /// QR-2: its rows are all it reads).
    ///
    /// P32 A-1 (#422 6468995196; design rd-1028/design-p32.md §1.5): a page the Runtime's read
    /// budget cut (#411 A51: `has_more`, its cursor past the position its read reached) may hold
    /// fewer than `limit` records, none among them, while later records match: it is not "no
    /// more". The read goes on after the page's cursor, with the cursor, snapshot and order
    /// checks of `read_status_pages`, until it holds `limit` records or a page has no more.
    /// Before, the first page was the answer, so a cut page read as no Runtime restart, no
    /// lease terminal or no dispatch intent. `deadline` is checked between pages, as
    /// `read_status_pages` checks it: reaching it with more to read answers `None`, which each
    /// caller reports as its read's incomplete answer, never as "none".
    fn first_status_events(
        &self,
        query: EventQuery,
        limit: u16,
        snapshot: u64,
        deadline: Option<Instant>,
    ) -> RuntimeClientResult<Option<Vec<ProjectedEvent>>> {
        let wanted = usize::from(limit);
        let mut events = Vec::with_capacity(wanted);
        let mut event_ids = BTreeSet::<EventId>::new();
        let mut cursor = None;
        let mut last_sequence = 0_u64;
        for _ in 0..MAX_RUN_SUMMARY_PAGES {
            let mut request = RuntimeEventQueryPageRequest::new(limit, cursor.clone())
                .map(RuntimeEventQueryPageRequest::without_run_recovery)
                .map_err(|_| status_error(ClientCode::RunStatusPageRequestInvalid))?;
            if cursor.is_none() {
                request = request
                    .at_snapshot(snapshot)
                    .map_err(|_| status_error(ClientCode::RunStatusPageRequestInvalid))?;
            }
            let page =
                self.query_event_page(query.clone(), ProjectionProfile::Forensic, request)?;
            if page.snapshot_ledger_position() != snapshot {
                return Err(status_error(ClientCode::RunStatusSnapshotChanged));
            }
            for event in page.events() {
                if event.sequence <= last_sequence || !event_ids.insert(event.event_id) {
                    return Err(status_error(ClientCode::RunStatusPaginationInvalid));
                }
                last_sequence = event.sequence;
                events.push(event.clone());
                if events.len() == wanted {
                    return Ok(Some(events));
                }
            }
            if !page.has_more() {
                return Ok(Some(events));
            }
            let next = page
                .next_cursor()
                .cloned()
                .ok_or_else(|| status_error(ClientCode::RunStatusPaginationInvalid))?;
            let previous_sequence = cursor.as_ref().map_or(0, |value| value.after_sequence());
            // #411 A51: a page the Runtime's read budget cut goes on after the position its
            // read reached, at or after its last row.
            if next.after_sequence() < last_sequence || next.after_sequence() <= previous_sequence {
                return Err(status_error(ClientCode::RunStatusPaginationInvalid));
            }
            cursor = Some(next);
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Ok(None);
            }
        }
        Err(status_error(ClientCode::RunStatusPageLimitExceeded))
    }

    /// Every page of one Forensic query on one snapshot, with `summarize_run`'s cursor, snapshot
    /// and limit checks. A `deadline` is checked between pages; reaching it ends the read with
    /// `complete: false`.
    fn read_status_pages(
        &self,
        query: EventQuery,
        snapshot: Option<u64>,
        deadline: Option<Instant>,
        operation: Location,
    ) -> RuntimeClientResult<StatusPages> {
        let invalid = |code| RuntimeClientError::fatal(code, operation);
        let mut events = Vec::new();
        let mut event_ids = BTreeSet::<EventId>::new();
        let mut cursor = None;
        let mut position = snapshot;
        let mut last_sequence = 0_u64;
        let mut resident_bytes = 0_usize;
        for _ in 0..MAX_RUN_SUMMARY_PAGES {
            // #422 QR-2: a run's status reads its rows only, so its pages ask for no run
            // recovery.
            let mut request =
                RuntimeEventQueryPageRequest::new(MAX_RUNTIME_EVENT_QUERY_EVENTS, cursor.clone())
                    .map_err(|_| invalid(ClientCode::RunStatusPageRequestInvalid))?
                    .without_run_recovery();
            if cursor.is_none()
                && let Some(snapshot) = snapshot
            {
                request = request
                    .at_snapshot(snapshot)
                    .map_err(|_| invalid(ClientCode::RunStatusPageRequestInvalid))?;
            }
            let page =
                self.query_event_page(query.clone(), ProjectionProfile::Forensic, request)?;
            let page_position = page.snapshot_ledger_position();
            if position.is_some_and(|expected| expected != page_position) {
                return Err(invalid(ClientCode::RunStatusSnapshotChanged));
            }
            position = Some(page_position);
            for event in page.events() {
                if event.sequence <= last_sequence || !event_ids.insert(event.event_id) {
                    return Err(invalid(ClientCode::RunStatusPaginationInvalid));
                }
                if events.len() == MAX_RUN_SUMMARY_EVENTS {
                    return Err(invalid(ClientCode::RunStatusEventLimitExceeded));
                }
                let event_bytes = serde_json::to_vec(event)
                    .map_err(|_| invalid(ClientCode::RunStatusEventEncodeFailed))?;
                resident_bytes = resident_bytes
                    .checked_add(event_bytes.len())
                    .filter(|total| *total <= MAX_RUN_SUMMARY_RESIDENT_BYTES)
                    .ok_or_else(|| invalid(ClientCode::RunStatusResidentLimitExceeded))?;
                last_sequence = event.sequence;
                events.push(event.clone());
            }
            if !page.has_more() {
                return Ok(StatusPages {
                    events,
                    snapshot: page_position,
                    complete: true,
                });
            }
            if events.len() == MAX_RUN_SUMMARY_EVENTS {
                return Err(invalid(ClientCode::RunStatusEventLimitExceeded));
            }
            let next = page
                .next_cursor()
                .cloned()
                .ok_or_else(|| invalid(ClientCode::RunStatusPaginationInvalid))?;
            let previous_sequence = cursor.as_ref().map_or(0, |value| value.after_sequence());
            // #411 A51: a page the Runtime's read budget cut goes on after the position its
            // read reached, at or after its last row.
            if next.after_sequence() < last_sequence || next.after_sequence() <= previous_sequence {
                return Err(invalid(ClientCode::RunStatusPaginationInvalid));
            }
            cursor = Some(next);
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Ok(StatusPages {
                    events,
                    snapshot: page_position,
                    complete: false,
                });
            }
        }
        Err(invalid(ClientCode::RunStatusPageLimitExceeded))
    }
}

impl ContainedRunStatus {
    fn not_found(request_id: Option<RequestId>, run_id: Option<RunId>, snapshot: u64) -> Self {
        Self {
            schema_version: RUN_STATUS_SCHEMA,
            request_id,
            correlation_id: None,
            run_id,
            task_id: None,
            instance_id: None,
            dispatch: RunDispatch::Unknown,
            origin: RunOrigin::Unknown,
            package_label: None,
            recovery_package_labels: Vec::new(),
            external: Vec::new(),
            state: ContainedRunState::NotFound,
            terminal: None,
            lease: None,
            progress: None,
            evidence: ContainedRunEvidence {
                snapshot_ledger_position: snapshot,
                admitted_sequence: None,
                restarted_after_admission: false,
            },
            external_probes: Vec::new(),
        }
    }
}

/// Workflow #468 S5: a `QueryRuns` row's status as this client's brief read answers it. Both are
/// the contract's `RunFold::brief` of the run's facts at one snapshot; the brief read adds only its
/// schema, and no step progress and no probe summary.
impl From<RunBriefStatus> for ContainedRunStatus {
    fn from(brief: RunBriefStatus) -> Self {
        Self {
            schema_version: RUN_STATUS_SCHEMA,
            request_id: Some(brief.request_id),
            correlation_id: brief.correlation_id,
            run_id: brief.run_id,
            task_id: brief.task_id,
            instance_id: brief.instance_id,
            dispatch: brief.dispatch,
            origin: brief.origin,
            package_label: brief.package_label,
            recovery_package_labels: brief.recovery_package_labels,
            external: brief.external,
            state: brief.state,
            terminal: brief.terminal,
            lease: brief.lease,
            progress: None,
            evidence: brief.evidence,
            external_probes: Vec::new(),
        }
    }
}

/// Workflow #468 S5: a `QueryRuns` row as a page of `list_contained_runs` holds its run: its brief
/// status, its policy task id, its order sequence and its two times.
impl From<QueryRunsRow> for ListedContainedRun {
    fn from(row: QueryRunsRow) -> Self {
        Self {
            status: row.status.into(),
            catalog_task_id: row.catalog_task_id,
            order_sequence: row.order_sequence,
            first_fact_unix_ms: row.first_fact_unix_ms,
            terminal_unix_ms: row.terminal_unix_ms,
        }
    }
}

fn status_error(code: impl Into<Code>) -> RuntimeClientError {
    RuntimeClientError::fatal(code, RUN_STATUS_OPERATION)
}

/// P32 B-1: the run status read's code of a fold anomaly, of the same name.
const fn anomaly_code(anomaly: RunFactAnomaly) -> ClientCode {
    match anomaly {
        RunFactAnomaly::IdentityMissing => ClientCode::RunStatusIdentityMissing,
        RunFactAnomaly::IdentityMismatch => ClientCode::RunStatusIdentityMismatch,
        RunFactAnomaly::OriginInconsistent => ClientCode::RunStatusOriginInconsistent,
        RunFactAnomaly::PackageFactCountInvalid => ClientCode::RunStatusPackageFactCountInvalid,
        RunFactAnomaly::TerminalStateInconsistent => ClientCode::RunStatusTerminalStateInconsistent,
        RunFactAnomaly::LeaseTerminalInconsistent => ClientCode::RunStatusLeaseTerminalInconsistent,
    }
}

fn run_fact_identity(event: &ProjectedEvent) -> RuntimeClientResult<Option<TaskRunIdentity>> {
    let payload = full_payload(event)?;
    if !matches!(payload, EventPayload::Task(TaskPayload::Semantic(_))) {
        return Ok(None);
    }
    TaskRunIdentity::from_semantic_event(payload, &event.links)
        .map(Some)
        .ok_or_else(|| status_error(ClientCode::RunStatusIdentityMissing))
}

/// P32 A-2 (#422 6468995196): the run of one listing fact, read from its links alone (a listing
/// page carries no payload). Every semantic fact of a contained run links the run's instance
/// and its whole identity (request, correlation, task, run). The Runtime's own records of the
/// listing types that are no semantic fact (a Lab debug run's, an evidence export's and a
/// package debug run's `task.requested` and terminals, `task_event_links`) link no instance:
/// they belong to no listed run, as `run_fact_identity` finds from their payload. A fact on an
/// instance without the rest of the identity fails with `run_status_identity_missing`, as a
/// semantic fact without it fails there.
fn listing_fact_identity(event: &ProjectedEvent) -> RuntimeClientResult<Option<TaskRunIdentity>> {
    let links = &event.links;
    let Some(instance_id) = links.instance_id() else {
        return Ok(None);
    };
    match (
        links.request_id(),
        links.correlation_id(),
        links.task_id(),
        links.run_id(),
    ) {
        (Some(request_id), Some(correlation_id), Some(task_id), Some(run_id)) => {
            Ok(Some(TaskRunIdentity {
                request_id: *request_id,
                correlation_id: *correlation_id,
                instance_id: *instance_id,
                task_id: *task_id,
                run_id: *run_id,
            }))
        }
        _ => Err(status_error(ClientCode::RunStatusIdentityMissing)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Workflow #336 PKG-S2 (M-PKG v1.1 §4.3 S2-T3): run status names the run's packages by
    // `package_id` and carries no package digest.
    #[test]
    fn s2_t3_run_status_names_its_packages_by_label_without_a_digest() {
        let mut status = ContainedRunStatus::not_found(None, None, 1);
        status.package_label = Some("neutral.main".to_owned());
        status.recovery_package_labels =
            vec!["neutral.outer".to_owned(), "neutral.inner".to_owned()];
        let value = serde_json::to_value(&status).expect("run status JSON");
        assert_eq!(value["package_label"], "neutral.main");
        assert_eq!(
            value["recovery_package_labels"],
            serde_json::json!(["neutral.outer", "neutral.inner"])
        );
        for member in [
            "package_ref",
            "recovery_packages",
            "package_sha256",
            "package_digest",
        ] {
            assert!(value.get(member).is_none(), "{member}");
        }
    }
}
