// SPDX-License-Identifier: AGPL-3.0-only

//! P32 B-1 (#422 6473873443; design rd-1028/design-p32.md §2 B, §3 B-1; since 0.12.27): the
//! request and the result of `QueryRuns`, one row per run with its brief status as
//! [`crate::RunFold`] folds it, read at one ledger snapshot. Workflow #468 S4a: the ledger answers
//! it (`GlobalLedger::query_runs`) from its run index, which chooses the runs, and each run's own
//! records, which give its row, in one read transaction; the coverage says how far the index
//! reaches, by sequence.
//!
//! Workflow #468 S4b (`runtime-client` 32): the operation `RuntimeOperation::QueryRuns` carries
//! the request and `RuntimeResult::RunsQueried` the page; the Runtime answers it with the ledger's
//! page as it is, its coverage included, and refuses whole a page whose window holds more rows of
//! the run index than [`MAX_QUERY_RUNS_WINDOW_INDEX_ROWS`] (`query_runs_window_too_wide`). Both
//! validate on their own; a refusal names the member it refuses ([`QueryRunsInvalid::member`])
//! under one code, `invalid_query_runs`.

use super::{RunReclaimed, RuntimeContractError};
use crate::codes::RuntimeContractCode;
use crate::outcome::Code;
use crate::{ContainedRunState, InstanceId, RunBriefStatus, RunDispatch};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;

/// The most rows one `QueryRuns` page answers (the run list's limit, Workflow #389 MCP-3).
pub const MAX_QUERY_RUNS_ROWS: u16 = 100;
/// The longest `task_prefix`, in bytes.
pub const MAX_QUERY_RUNS_TASK_PREFIX_BYTES: usize = 256;
/// Workflow #468 S4a: the longest `package_prefix`, in bytes, as `task_prefix`'s.
pub const MAX_QUERY_RUNS_PACKAGE_PREFIX_BYTES: usize = MAX_QUERY_RUNS_TASK_PREFIX_BYTES;
/// Workflow #468 S4b: the most rows of the run index one `QueryRuns` page may hold in memory: the
/// rows from the window's first record (or the index's start, when later) through the page's
/// snapshot, on the request's instance with the dispatch intents of no instance, or on every
/// instance. Past it the Runtime refuses the page whole, `query_runs_window_too_wide`, and reads no
/// row. Three rows a run (its dispatch intent, its main admission and its terminal) for the
/// 81 920 runs runtime-client's run list holds before it refuses its listing
/// (`run_status_resident_limit_exceeded`): as many runs as that list holds fit, counting the runs
/// recorded after `until_unix_ms` up to the snapshot too. Workflow #468 S4c (the coordinator's
/// ruling of 12-20): a page with `task_prefix` or `package_prefix` on an index that starts at 1 is
/// refused only when the rows of the index whose key starts with the prefix are past it too; it
/// reads by whichever of the two holds fewer rows.
pub const MAX_QUERY_RUNS_WINDOW_INDEX_ROWS: u64 = 245_760;

/// A `QueryRuns` request or result the contract refuses, and the member it refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryRunsInvalid {
    member: &'static str,
}

impl QueryRunsInvalid {
    const fn at(member: &'static str) -> Self {
        Self { member }
    }

    /// The member refused, by its name in the request or result (`rows.order_sequence` for a
    /// member of a row).
    pub const fn member(self) -> &'static str {
        self.member
    }

    pub const fn code(self) -> Code {
        RuntimeContractCode::InvalidQueryRuns.code()
    }
}

impl fmt::Display for QueryRunsInvalid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} refused at {}", self.code(), self.member)
    }
}

impl Error for QueryRunsInvalid {}

impl From<QueryRunsInvalid> for RuntimeContractError {
    fn from(invalid: QueryRunsInvalid) -> Self {
        Self::new(invalid.code())
    }
}

/// Where a page of runs starts: the snapshot the listing's first page was read at, and the
/// order sequence of the last run the page before it examined (the next page holds runs
/// ordered before it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryRunsCursor {
    pub snapshot_ledger_position: u64,
    pub before_sequence: u64,
}

impl QueryRunsCursor {
    fn validate(&self, member: &'static str) -> Result<(), QueryRunsInvalid> {
        if self.snapshot_ledger_position == 0
            || self.before_sequence == 0
            || self.before_sequence > self.snapshot_ledger_position
        {
            return Err(QueryRunsInvalid::at(member));
        }
        Ok(())
    }
}

/// `QueryRuns`: the runs first recorded from `since_unix_ms` to `until_unix_ms`, on
/// `instance_id` or on every instance, newest first by each run's first listing fact in the
/// window, kept by `states`, `dispatch`, `task_prefix` and `package_prefix` (an unset filter
/// keeps every run; `task_prefix` keeps the scheduled runs whose policy task id starts with it,
/// Workflow #468 S4a: `package_prefix` the runs whose main package, `package_label`, starts with
/// it, both byte for byte), at most `limit` of them; `cursor` continues an earlier page at that
/// page's snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryRunsRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<InstanceId>,
    pub since_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<QueryRunsCursor>,
    pub limit: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<ContainedRunState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<RunDispatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_prefix: Option<String>,
    /// Workflow #285 (since 0.12.206; `runtime-client` 58): each row also says what was reclaimed of its
    /// run's records ([`QueryRunsRow::reclaimed`]). Absent (false), the request serializes, and the page
    /// answers, byte for byte as before. A Runtime of 57 or lower cannot decode a request that names it:
    /// a client sends it only to a Runtime whose manifest declares `runtime-client` 58 or later.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub with_reclaimed: bool,
}

impl QueryRunsRequest {
    /// Refuses, by the member: a `limit` of 0 or above [`MAX_QUERY_RUNS_ROWS`]; an
    /// `until_unix_ms` before `since_unix_ms`; a `cursor` at snapshot 0, before sequence 0 or
    /// before a sequence past its snapshot; a state twice or `not_found` among `states` (a
    /// listed run has facts); an empty `task_prefix` or one longer than
    /// [`MAX_QUERY_RUNS_TASK_PREFIX_BYTES`]; an empty `package_prefix` or one longer than
    /// [`MAX_QUERY_RUNS_PACKAGE_PREFIX_BYTES`].
    pub fn validate(&self) -> Result<(), QueryRunsInvalid> {
        if self.limit == 0 || self.limit > MAX_QUERY_RUNS_ROWS {
            return Err(QueryRunsInvalid::at("limit"));
        }
        if self
            .until_unix_ms
            .is_some_and(|until| until < self.since_unix_ms)
        {
            return Err(QueryRunsInvalid::at("until_unix_ms"));
        }
        if let Some(cursor) = &self.cursor {
            cursor.validate("cursor")?;
        }
        let mut states = BTreeSet::new();
        for state in &self.states {
            if *state == ContainedRunState::NotFound || !states.insert(state_rank(*state)) {
                return Err(QueryRunsInvalid::at("states"));
            }
        }
        if self.task_prefix.as_ref().is_some_and(|prefix| {
            prefix.is_empty() || prefix.len() > MAX_QUERY_RUNS_TASK_PREFIX_BYTES
        }) {
            return Err(QueryRunsInvalid::at("task_prefix"));
        }
        if self.package_prefix.as_ref().is_some_and(|prefix| {
            prefix.is_empty() || prefix.len() > MAX_QUERY_RUNS_PACKAGE_PREFIX_BYTES
        }) {
            return Err(QueryRunsInvalid::at("package_prefix"));
        }
        Ok(())
    }
}

/// Workflow #468 S4a: how far the ledger's run index answers a page, by sequence (times are the
/// wall clock and do not order the records).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryRunsCoverageState {
    /// The index covers the window from its first record through the page's snapshot: every run
    /// of the window is listed but the few a ledger allows and rarely holds that
    /// `contracts/global-ledger-query.md` ("QueryRuns by the run index") names, where the page
    /// differs from runtime-client's run list.
    Complete,
    /// The index starts after the window's first record, at `from_sequence`: the page lists the
    /// runs whose first listing fact in the window is at or after it, and its reader lists those
    /// before it from the ledger.
    Partial,
    /// The index is missing, untrusted or does not reach the page's snapshot: the page holds no
    /// row, and its reader reads the ledger.
    Unavailable,
}

/// The coverage a page was answered under: `from_sequence`, the first sequence the run index
/// covers, under `complete` and `partial` (every row's order sequence is at or after it), none
/// under `unavailable`; the page never pretends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryRunsCoverage {
    pub state: QueryRunsCoverageState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_sequence: Option<u64>,
}

/// One run of a `QueryRuns` page: its brief status at the page's snapshot, the policy task id
/// of a scheduled run, its order and its two times, and what its listing facts in the window
/// alone show (`settled`, `opened_in_window`, as runtime-client's `WindowRun`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryRunsRow {
    pub status: RunBriefStatus,
    /// The `task_id` of a scheduled run's `policy.dispatch_intent`: an opaque string from the
    /// resource side. Absent for a manual run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_task_id: Option<String>,
    /// The sequence of the run's first listing fact in the window: what the page orders by.
    pub order_sequence: u64,
    /// When the run recorded its first fact.
    pub first_fact_unix_ms: u64,
    /// When the run recorded its terminal, once it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal_unix_ms: Option<u64>,
    /// `succeeded` or `cancelled` when the window holds the run's one terminal and it is
    /// `task.completed` or `task.cancelled`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled: Option<ContainedRunState>,
    /// Whether the window holds the run's main admission (`task.requested`).
    pub opened_in_window: bool,
    /// Workflow #285 (since 0.12.206; `runtime-client` 58): what was reclaimed of the run's records, only
    /// on a page asked `with_reclaimed`, and only of a run the ledger says something of: a row of such a
    /// page without it is of a run nothing was reclaimed of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaimed: Option<RunReclaimed>,
}

/// The answer of `QueryRuns`: its rows newest first, the snapshot they were read at, where the
/// next page starts (absent once every run of the window was examined) and the coverage they
/// were answered under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryRunsPage {
    pub rows: Vec<QueryRunsRow>,
    pub snapshot_ledger_position: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<QueryRunsCursor>,
    pub coverage: QueryRunsCoverage,
}

impl QueryRunsPage {
    /// Refuses, by the member: a snapshot of 0; more than [`MAX_QUERY_RUNS_ROWS`] rows; a
    /// coverage `unavailable` with a row or a `from_sequence`, or `complete` or `partial`
    /// without one or with 0; rows not newest first by order sequence, or one ordered at 0,
    /// before the coverage's `from_sequence` or past the snapshot; a run twice; a row read at
    /// another snapshot; a row whose state is `not_found`; a terminal time without a terminal or
    /// a terminal without its time (the two times are not compared: they are the wall clock);
    /// `settled` other than `succeeded` or `cancelled`, or other than the row's state; a policy
    /// task id on a run not dispatched by the scheduler, or an empty one; a `reclaimed` that says
    /// nothing, or a class twice; a `next` at another snapshot, past its last row, or invalid as a
    /// cursor.
    pub fn validate(&self) -> Result<(), QueryRunsInvalid> {
        let snapshot = self.snapshot_ledger_position;
        if snapshot == 0 {
            return Err(QueryRunsInvalid::at("snapshot_ledger_position"));
        }
        if self.rows.len() > usize::from(MAX_QUERY_RUNS_ROWS) {
            return Err(QueryRunsInvalid::at("rows"));
        }
        let from = match (self.coverage.state, self.coverage.from_sequence) {
            (QueryRunsCoverageState::Unavailable, None) if self.rows.is_empty() => 1,
            (QueryRunsCoverageState::Complete | QueryRunsCoverageState::Partial, Some(from))
                if from != 0 =>
            {
                from
            }
            _ => return Err(QueryRunsInvalid::at("coverage")),
        };
        let mut requests = BTreeSet::new();
        let mut before = u64::MAX;
        for row in &self.rows {
            if row.order_sequence == 0
                || row.order_sequence < from
                || row.order_sequence > snapshot
                || row.order_sequence >= before
            {
                return Err(QueryRunsInvalid::at("rows.order_sequence"));
            }
            before = row.order_sequence;
            if !requests.insert(row.status.request_id) {
                return Err(QueryRunsInvalid::at("rows.status.request_id"));
            }
            if row.status.evidence.snapshot_ledger_position != snapshot {
                return Err(QueryRunsInvalid::at("rows.status.evidence"));
            }
            if row.status.state == ContainedRunState::NotFound {
                return Err(QueryRunsInvalid::at("rows.status.state"));
            }
            // Only the pairing: record times are the wall clock, and a step back of the clock
            // may stamp the terminal before the first fact.
            match (&row.status.terminal, row.terminal_unix_ms) {
                (Some(_), Some(_)) | (None, None) => {}
                _ => return Err(QueryRunsInvalid::at("rows.terminal_unix_ms")),
            }
            if let Some(settled) = row.settled
                && (!matches!(
                    settled,
                    ContainedRunState::Succeeded | ContainedRunState::Cancelled
                ) || settled != row.status.state)
            {
                return Err(QueryRunsInvalid::at("rows.settled"));
            }
            if let Some(task) = &row.catalog_task_id
                && (task.is_empty() || row.status.dispatch != RunDispatch::Scheduled)
            {
                return Err(QueryRunsInvalid::at("rows.catalog_task_id"));
            }
            if row
                .reclaimed
                .as_ref()
                .is_some_and(|reclaimed| !reclaimed.is_well_formed())
            {
                return Err(QueryRunsInvalid::at("rows.reclaimed"));
            }
        }
        // The next page holds runs ordered before its cursor: at or before the last row, never
        // a row again.
        if let Some(next) = &self.next {
            next.validate("next")?;
            if next.snapshot_ledger_position != snapshot || next.before_sequence > before {
                return Err(QueryRunsInvalid::at("next"));
            }
        }
        Ok(())
    }
}

/// One number per state, for a set of states.
const fn state_rank(state: ContainedRunState) -> u8 {
    match state {
        ContainedRunState::NotFound => 0,
        ContainedRunState::Admitted => 1,
        ContainedRunState::Running => 2,
        ContainedRunState::Succeeded => 3,
        ContainedRunState::Failed => 4,
        ContainedRunState::Cancelled => 5,
        ContainedRunState::InterruptedUnterminated => 6,
    }
}
