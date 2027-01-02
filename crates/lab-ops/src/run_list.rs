// SPDX-License-Identifier: AGPL-3.0-only

//! `actingctl runs` (Workflow #389 MCP-3; MCP-0 command table v1.1 §4.3), the CLI original of
//! MCP `ac_runs`: the contained runs first recorded in a window, newest first, read run by run
//! (runtime-client `list_contained_runs`, on the listing of MCP-391c). Both sides parse their
//! arguments into one `RunsRequest`, read it with `read` and answer with `RunsAnswer::render`.
//! stdout is one line, the same JSON as the ac_runs result, with the warnings as a top-level
//! `warnings` member when there are any (D3) and the outcome `run_list_reported` (Workflow #378
//! A5). Only a caller that passes a budget has rows cut (`truncated`, §2.2; Workflow #434
//! LAB-5D: `RunsAnswer::within_budget`; MCP passes its output budget). At most one status read per
//! call names the instance and the rows' aliases (§2.5); the run reads are event queries, which
//! record nothing.
//!
//! Workflow #468 S5 (the coordinator's ruling of 12-20; the module `run_index`): a question asks
//! the Runtime's run index first (`QueryRuns`, which records nothing either); where the index
//! covers the window the page is the index's and its cursor `r2`, else the whole question is read
//! run by run as before, its cursor `r1`, with the warning `run_index_not_covering`. `package`
//! keeps the runs whose main package starts with it, byte for byte: the request's
//! `package_prefix` on the index, the rows' own main package on the old way. Either way a page
//! reads on until it holds `limit` rows (the coordinator's ruling of 12-20 on the review, the
//! first): one with fewer has read the window through or is `incomplete`, and only a caller's
//! budget cuts it further (`truncated`).
//!
//! Workflow #285 R9a (since 0.12.206): a row of a run some of whose records were reclaimed says so, in
//! `reclaimed` (the module `reclaimed`); every other row is as before, byte for byte.

use crate::budget::{self, Budget};
use crate::cli_line;
use crate::codes::{ActingctlCode, ArgumentProblem};
use crate::diagnose::{Clock, SystemClock};
use crate::front::Connection;
use crate::instance_selector::{self, SelectorMiss};
use crate::run_index::{self, First, Later};
use crate::{reclaimed, run_show};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    InstanceId, MAX_QUERY_RUNS_PACKAGE_PREFIX_BYTES, MAX_QUERY_RUNS_ROWS,
    MAX_QUERY_RUNS_TASK_PREFIX_BYTES, QueryRunsCursor, QueryRunsPage, QueryRunsRequest,
    RuntimeControlPlaneStatus,
};
use actingcommand_runtime_client::{
    ContainedRunPage, ContainedRunState, ListedContainedRun, RunDispatch, RunListFilter,
    RunListPosition, RuntimeClient, RuntimeClientError,
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::convert::identity;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: actinglab runs [<instance>] [--since <duration> | --since-unix-ms <ms>] [--until-unix-ms <ms>] [--task-prefix <text>] [--package <prefix>] [--dispatch manual|scheduled] [--state open|succeeded|failed|cancelled|interrupted_unterminated] [--limit <1-100>] [--cursor <next_cursor>]";
pub const DEFAULT_LIMIT: u64 = 20;
pub const MAX_LIMIT: u64 = 100;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// The window when no since_unix_ms is given: the last 24 h.
const DEFAULT_WINDOW_MS: u64 = DAY_MS;
/// The furthest back since_unix_ms may reach, as for ac_diagnose.
const MAX_WINDOW_MS: u64 = 7 * DAY_MS;
/// How long the CLI reads one page: MCP's 25 s call budget less the second it keeps back to
/// answer, so that both sides end a long read alike.
const CLI_READ_BUDGET: Duration = Duration::from_secs(24);
/// The hex digits of the filters' SHA-256 a cursor carries.
const CURSOR_FINGERPRINT_DIGITS: usize = 16;

/// Workflow #468 S5: the way a question is read, which its cursor names as its first part
/// (`<way>.<snapshot>.<before>.<since>.<until or ->.<filters>`), so that every page of one question
/// is read the one way its first page was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// `r1`: run by run from the window's listing facts (`list_contained_runs`), as before.
    Listing,
    /// `r2`: by the Runtime's run index (`QueryRuns`).
    Index,
}

impl Way {
    const fn version(self) -> &'static str {
        match self {
            Self::Listing => "r1",
            Self::Index => "r2",
        }
    }

    fn of_version(text: &str) -> Option<Self> {
        [Self::Listing, Self::Index]
            .into_iter()
            .find(|way| way.version() == text)
    }
}

/// `--state` / `state`: `open` is admitted or running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateFilter {
    Open,
    Succeeded,
    Failed,
    Cancelled,
    InterruptedUnterminated,
}

impl StateFilter {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "open" => Some(Self::Open),
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            "interrupted_unterminated" => Some(Self::InterruptedUnterminated),
            _ => None,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::InterruptedUnterminated => "interrupted_unterminated",
        }
    }

    fn states(self) -> Vec<ContainedRunState> {
        match self {
            Self::Open => vec![ContainedRunState::Admitted, ContainedRunState::Running],
            Self::Succeeded => vec![ContainedRunState::Succeeded],
            Self::Failed => vec![ContainedRunState::Failed],
            Self::Cancelled => vec![ContainedRunState::Cancelled],
            Self::InterruptedUnterminated => vec![ContainedRunState::InterruptedUnterminated],
        }
    }
}

/// `--dispatch` / `dispatch`: `manual` or `scheduled`.
pub fn parse_dispatch(text: &str) -> Option<RunDispatch> {
    match text {
        "manual" => Some(RunDispatch::Manual),
        "scheduled" => Some(RunDispatch::Scheduled),
        _ => None,
    }
}

const fn dispatch_name(dispatch: RunDispatch) -> &'static str {
    match dispatch {
        RunDispatch::Manual => "manual",
        RunDispatch::Scheduled => "scheduled",
        RunDispatch::Unknown => "unknown",
    }
}

/// The arguments both sides take, typed (R2: each MCP argument is the CLI flag's name).
pub struct RunsRequest {
    pub instance: Option<String>,
    pub since_unix_ms: Option<u64>,
    pub until_unix_ms: Option<u64>,
    pub task_prefix: Option<String>,
    /// Workflow #468 S5: the runs whose main package (`package_label`) starts with it.
    pub package_prefix: Option<String>,
    pub dispatch: Option<RunDispatch>,
    pub state: Option<StateFilter>,
    pub limit: u64,
    pub cursor: Option<String>,
}

/// Why a run list was refused or failed.
pub enum Failure {
    /// A flag or argument is unknown, repeated, missing its value, malformed, out of its range
    /// (`range`) or at odds with another: the CLI flag as given, or the MCP argument's name.
    Argument {
        argument: String,
        problem: ArgumentProblem,
        range: Option<(u64, u64)>,
    },
    SinceOutOfRange {
        oldest_unix_ms: u64,
    },
    CursorInvalid,
    Selector {
        miss: SelectorMiss,
        selector: String,
    },
    Clock,
    Runtime(RuntimeClientError),
    /// Workflow #468 S5: an `r2` cursor's page, which the run index no longer covers:
    /// `run_index_coverage_changed`.
    IndexCoverageChanged(Outcome),
}

impl Failure {
    fn argument(argument: impl AsRef<OsStr>, problem: ArgumentProblem) -> Self {
        Self::Argument {
            argument: argument.as_ref().to_string_lossy().into_owned(),
            problem,
            range: None,
        }
    }

    /// Workflow #468 S5: a later page of the run index that was not answered.
    fn later(later: Later) -> Self {
        match later {
            Later::Runtime(error) => Self::Runtime(error),
            Later::CoverageChanged(outcome) => Self::IndexCoverageChanged(outcome),
        }
    }

    /// The failure as an outcome (Workflow #378 A5). An argument failure is the CLI's
    /// `actingctl_usage_invalid` with `argument`, `argument_problem` and, for a range,
    /// `range_min` and `range_max`; MCP answers `arguments_invalid` with the same values. A
    /// window start too far back is `since_out_of_range` with the oldest start allowed
    /// (`range_min`).
    pub fn outcome(&self) -> Outcome {
        match self {
            Self::Argument {
                argument,
                problem,
                range,
            } => {
                let outcome = Outcome::new(ActingctlCode::ActingctlUsageInvalid)
                    .argument(argument.as_str())
                    .argument_problem(*problem);
                match range {
                    Some((minimum, maximum)) => outcome.range_min(*minimum).range_max(*maximum),
                    None => outcome,
                }
            }
            Self::SinceOutOfRange { oldest_unix_ms } => {
                Outcome::new(ActingctlCode::SinceOutOfRange).range_min(*oldest_unix_ms)
            }
            Self::CursorInvalid => Outcome::new(ActingctlCode::CursorInvalid),
            Self::Selector { miss, selector } => miss.outcome(selector),
            Self::Clock => Outcome::new(ActingctlCode::ClockUnavailable),
            Self::Runtime(error) => error.outcome(),
            Self::IndexCoverageChanged(outcome) => outcome.clone(),
        }
    }
}

/// Now, in Unix milliseconds.
pub fn now_unix_ms() -> Result<u64, Failure> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .ok_or(Failure::Clock)
}

/// A position in one run list: the way its question is read, where the next page starts, the
/// window it lists and the fingerprint of its filters. It stays valid across processes and Runtime
/// restarts.
struct Cursor {
    way: Way,
    position: RunListPosition,
    since_unix_ms: u64,
    until_unix_ms: Option<u64>,
    fingerprint: String,
}

impl Cursor {
    fn encode(&self) -> String {
        format!(
            "{}.{}.{}.{}.{}.{}",
            self.way.version(),
            self.position.snapshot_ledger_position,
            self.position.before_sequence,
            self.since_unix_ms,
            self.until_unix_ms
                .map_or_else(|| "-".to_owned(), |until| until.to_string()),
            self.fingerprint
        )
    }

    fn decode(text: &str) -> Result<Self, Failure> {
        let parts = text.split('.').collect::<Vec<_>>();
        let [version, snapshot, before, since, until, fingerprint] = parts.as_slice() else {
            return Err(Failure::CursorInvalid);
        };
        let number = |part: &str| part.parse::<u64>().map_err(|_| Failure::CursorInvalid);
        let way = Way::of_version(version).ok_or(Failure::CursorInvalid)?;
        if fingerprint.len() != CURSOR_FINGERPRINT_DIGITS
            || !fingerprint
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            return Err(Failure::CursorInvalid);
        }
        let position = RunListPosition {
            snapshot_ledger_position: number(snapshot)?,
            before_sequence: number(before)?,
        };
        // Workflow #468 S5: the run index's cursor is at a snapshot, before a sequence at or before
        // it (`QueryRunsCursor`); an `r2` cursor that is not is none of this Lab's.
        if way == Way::Index && index_cursor(position).is_none() {
            return Err(Failure::CursorInvalid);
        }
        Ok(Self {
            way,
            position,
            since_unix_ms: number(since)?,
            until_unix_ms: match *until {
                "-" => None,
                until => Some(number(until)?),
            },
            fingerprint: (*fingerprint).to_owned(),
        })
    }
}

/// Workflow #468 S5: `position` as the run index's cursor; `None` for one the index cannot take (a
/// snapshot or a sequence of 0, a sequence past the snapshot).
fn index_cursor(position: RunListPosition) -> Option<QueryRunsCursor> {
    (position.snapshot_ledger_position != 0
        && position.before_sequence != 0
        && position.before_sequence <= position.snapshot_ledger_position)
        .then_some(QueryRunsCursor {
            snapshot_ledger_position: position.snapshot_ledger_position,
            before_sequence: position.before_sequence,
        })
}

/// Workflow #468 S5: the run index's `cursor` as a run list position.
const fn listed_position(cursor: QueryRunsCursor) -> RunListPosition {
    RunListPosition {
        snapshot_ledger_position: cursor.snapshot_ledger_position,
        before_sequence: cursor.before_sequence,
    }
}

/// The filters and the window of a run list, as a cursor carries them. Workflow #468 S5: `package`
/// after them, when it is given, so that a run list without it keeps its fingerprint.
fn fingerprint(
    instance_id: Option<InstanceId>,
    request: &RunsRequest,
    since_unix_ms: u64,
    until_unix_ms: Option<u64>,
) -> String {
    let mut canonical = json!([
        instance_id,
        request.task_prefix,
        request.dispatch.map(dispatch_name),
        request.state.map(StateFilter::as_str),
        since_unix_ms,
        until_unix_ms,
    ]);
    if let (Some(package), Value::Array(parts)) = (&request.package_prefix, &mut canonical) {
        parts.push(json!(package));
    }
    let canonical = canonical.to_string();
    Sha256::digest(canonical.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()[..CURSOR_FINGERPRINT_DIGITS]
        .to_owned()
}

/// One page of a run list, before rendering: its rows with their order sequences.
pub struct RunsAnswer {
    rows: Vec<(Value, u64)>,
    since_unix_ms: u64,
    until_unix_ms: Option<u64>,
    /// Where this page started: the next page of a page cut to nothing starts there again.
    from: RunListPosition,
    next: Option<RunListPosition>,
    incomplete: bool,
    snapshot: u64,
    fingerprint: String,
    /// Workflow #468 S5: the way the page was read, which its cursor names.
    way: Way,
    /// Workflow #468 S5: `run_index_not_covering` when the question was read the old way because
    /// the run index does not answer it, with the index's coverage or its failure; without values
    /// on a later page (an `r1` cursor) of such a question kept by `package`.
    not_covering: Option<Outcome>,
}

impl RunsAnswer {
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// The result with the first `kept` rows. With fewer rows than the page holds it is
    /// `truncated`, and next_cursor continues after the last row kept.
    pub fn render(&self, kept: usize) -> Value {
        let kept = kept.min(self.rows.len());
        let truncated = kept < self.rows.len();
        let next = if truncated {
            Some(RunListPosition {
                snapshot_ledger_position: self.snapshot,
                before_sequence: kept
                    .checked_sub(1)
                    .map_or(self.from.before_sequence, |last| self.rows[last].1),
            })
        } else {
            self.next
        };
        let mut window = Map::new();
        window.insert("since_unix_ms".to_owned(), json!(self.since_unix_ms));
        if let Some(until) = self.until_unix_ms {
            window.insert("until_unix_ms".to_owned(), json!(until));
        }
        let mut result = Map::new();
        result.insert(
            "runs".to_owned(),
            Value::Array(
                self.rows[..kept]
                    .iter()
                    .map(|(row, _)| row.clone())
                    .collect(),
            ),
        );
        result.insert("window".to_owned(), Value::Object(window));
        // Workflow #468 S5: the run index is asked only at or before its snapshot. A page of the
        // index cut to nothing whose newest row is the snapshot's own record has no such place
        // above that row, and gives no cursor (`truncated` still says it was cut).
        if let Some(position) =
            next.filter(|position| self.way == Way::Listing || index_cursor(*position).is_some())
        {
            let cursor = Cursor {
                way: self.way,
                position,
                since_unix_ms: self.since_unix_ms,
                until_unix_ms: self.until_unix_ms,
                fingerprint: self.fingerprint.clone(),
            };
            result.insert("next_cursor".to_owned(), json!(cursor.encode()));
        }
        if truncated {
            result.insert("truncated".to_owned(), json!(true));
        }
        if self.incomplete {
            result.insert("incomplete".to_owned(), json!(true));
        }
        result.insert("snapshot_ledger_position".to_owned(), json!(self.snapshot));
        Value::Object(result)
    }

    /// Workflow #434 LAB-5D (moved unchanged from MCP's `ac_runs`): the result within `budget`:
    /// every row without one, the result the CLI prints; with one, rows cut from the last until
    /// the budget takes it ([`Self::render`]: `truncated`, next_cursor after the last row kept).
    /// A result that does not fit even without rows is given as it is, for the caller to refuse.
    pub fn within_budget(&self, budget: Option<&Budget<'_>>) -> Value {
        let mut kept = self.row_count();
        loop {
            let result = self.render(kept);
            if kept == 0 || budget::fits(budget, &result) {
                return result;
            }
            kept -= 1;
        }
    }

    /// A page of `rows`, each with its order sequence, the newest first, of a window from
    /// `since_unix_ms` at the snapshot `snapshot`, the Runtime's next page starting at `next`:
    /// the made-up answers of Workflow #434 LAB-5D's named tests.
    #[cfg(test)]
    pub(crate) fn of_rows(
        rows: Vec<(Value, u64)>,
        since_unix_ms: u64,
        snapshot: u64,
        next: Option<RunListPosition>,
    ) -> Self {
        Self {
            rows,
            since_unix_ms,
            until_unix_ms: None,
            from: RunListPosition {
                snapshot_ledger_position: snapshot,
                before_sequence: u64::MAX,
            },
            next,
            incomplete: false,
            snapshot,
            fingerprint: "0123456789abcdef".to_owned(),
            way: Way::Listing,
            not_covering: None,
        }
    }

    /// `call_budget_exhausted` when the read budget ended the page before every listed run of
    /// it was read (next_cursor continues after the last one read). Each side renders it as its
    /// warning `{outcome}` (Workflow #378 A5, D3). Workflow #468 S5: before it,
    /// `run_index_not_covering` when the page was read the old way because the run index does not
    /// answer its question (on its first page, with the coverage the index gave or the failure
    /// that sent it there as `caused_by`), or kept by `package` on that way: on a later page of
    /// such a question it comes again without values, since that page too was read run by run and
    /// kept by the Lab, and it says nothing of the index's coverage now.
    pub fn warnings(&self) -> Vec<Outcome> {
        let mut warnings = Vec::new();
        if let Some(not_covering) = &self.not_covering {
            warnings.push(not_covering.clone());
        }
        if self.incomplete {
            warnings.push(Outcome::new(ActingctlCode::CallBudgetExhausted));
        }
        warnings
    }
}

/// Workflow #468 S5: the way one page goes, chosen before it is read.
enum Read {
    /// By the run index, from this page on.
    Index(QueryRunsPage),
    /// Run by run, with the warning the first page gave.
    Listing(Option<Outcome>),
}

/// The coordinator's ruling of 12-20 on the review (the first): a page's deadline on the clock the
/// Lab checks it on between the Runtime's pages of one page (the system's monotonic clock, a
/// test's own in tests; `diagnose::Clock`). runtime-client's reads check it on the system's clock.
struct Deadline<'a> {
    at: Instant,
    clock: &'a dyn Clock,
}

impl Deadline<'_> {
    /// Whether the deadline has come: no further page of the Runtime is asked for.
    fn reached(&self) -> bool {
        self.clock.now() >= self.at
    }
}

/// One page of the run list `request` asks for, read by `client` before `deadline`. Workflow #468
/// S5 (the coordinator's ruling of 12-20, `run_index`): a question without a cursor asks the run
/// index first; where the index covers its window the page is the index's (cursor `r2`), else it is
/// read run by run as before (cursor `r1`) with `run_index_not_covering`, and `package` keeps the
/// rows whose main package starts with it. A cursor goes on the way that gave it: `r1` run by run,
/// `r2` by the index, refused `run_index_coverage_changed` where the index no longer covers the
/// window. A refusal of the index's page, `query_runs_window_too_wide` among them, is the answer.
pub fn read(
    client: &RuntimeClient,
    request: &RunsRequest,
    now_unix_ms: u64,
    deadline: Instant,
) -> Result<RunsAnswer, Failure> {
    read_with_clock(client, request, now_unix_ms, deadline, &SystemClock)
}

/// [`read`], its deadline checked between the Runtime's pages of the page on `clock` (the
/// coordinator's ruling of 12-20 on the review, the first: a test reaches it between two chosen
/// pages without a sleep).
pub fn read_with_clock(
    client: &RuntimeClient,
    request: &RunsRequest,
    now_unix_ms: u64,
    deadline: Instant,
    clock: &dyn Clock,
) -> Result<RunsAnswer, Failure> {
    let time = Deadline {
        at: deadline,
        clock,
    };
    let resumed = request.cursor.as_deref().map(Cursor::decode).transpose()?;
    // A cursor carries its window: since and until may be left out when it is sent back.
    let since_unix_ms = request
        .since_unix_ms
        .or_else(|| resumed.as_ref().map(|cursor| cursor.since_unix_ms))
        .unwrap_or_else(|| now_unix_ms.saturating_sub(DEFAULT_WINDOW_MS));
    let until_unix_ms = request
        .until_unix_ms
        .or_else(|| resumed.as_ref().and_then(|cursor| cursor.until_unix_ms));
    let oldest_unix_ms = now_unix_ms.saturating_sub(MAX_WINDOW_MS);
    if since_unix_ms < oldest_unix_ms {
        return Err(Failure::SinceOutOfRange { oldest_unix_ms });
    }
    // The window's end before its start.
    if until_unix_ms.is_some_and(|until| until < since_unix_ms) {
        return Err(Failure::argument(
            "until_unix_ms",
            ArgumentProblem::Conflicting,
        ));
    }
    let limit = usize::try_from(request.limit).map_err(|_| Failure::Argument {
        argument: "limit".to_owned(),
        problem: ArgumentProblem::OutOfRange,
        range: Some((1, MAX_LIMIT)),
    })?;
    let mut status = None;
    let instance_id = match &request.instance {
        Some(selector) => {
            let read = client.status().map_err(Failure::Runtime)?;
            let instance_id = instance_selector::select(read.instances(), selector)
                .map_err(|miss| Failure::Selector {
                    miss,
                    selector: selector.clone(),
                })?
                .instance_id();
            status = Some(read);
            Some(instance_id)
        }
        None => None,
    };
    let fingerprint = fingerprint(instance_id, request, since_unix_ms, until_unix_ms);
    if resumed
        .as_ref()
        .is_some_and(|cursor| cursor.fingerprint != fingerprint)
    {
        return Err(Failure::CursorInvalid);
    }
    let filter = RunListFilter {
        instance_id,
        task_prefix: request.task_prefix.clone(),
        dispatch: request.dispatch,
        states: request.state.map_or_else(Vec::new, StateFilter::states),
    };
    // Workflow #468 S5: the same question asked of the run index.
    let asked = QueryRunsRequest {
        instance_id,
        since_unix_ms,
        until_unix_ms,
        cursor: None,
        limit: u16::try_from(limit).unwrap_or(MAX_QUERY_RUNS_ROWS),
        states: filter.states.clone(),
        dispatch: request.dispatch,
        task_prefix: request.task_prefix.clone(),
        package_prefix: request.package_prefix.clone(),
        // Workflow #285 R9a: asked once the page is whole, of either way's rows alike.
        with_reclaimed: false,
    };
    let reading = match &resumed {
        None => match run_index::first_page(client, asked.clone()).map_err(Failure::Runtime)? {
            First::Covered(page) => Read::Index(page),
            First::NotCovering(warning) => Read::Listing(Some(warning)),
        },
        Some(cursor) => match (cursor.way, index_cursor(cursor.position)) {
            (Way::Listing, _) => Read::Listing(None),
            (Way::Index, Some(position)) => Read::Index(
                run_index::later_page(
                    client,
                    QueryRunsRequest {
                        cursor: Some(position),
                        ..asked.clone()
                    },
                )
                .map_err(Failure::later)?,
            ),
            // `Cursor::decode` takes no `r2` cursor the index cannot take.
            (Way::Index, None) => return Err(Failure::CursorInvalid),
        },
    };
    let (page, way, not_covering) = match reading {
        Read::Index(first) => (
            indexed_page(client, &asked, first, limit, &time)?,
            Way::Index,
            None,
        ),
        Read::Listing(not_covering) => {
            let from = resumed.as_ref().map(|cursor| cursor.position);
            let list = |from: Option<RunListPosition>| {
                client
                    .list_contained_runs(
                        since_unix_ms,
                        until_unix_ms,
                        &filter,
                        from,
                        limit,
                        deadline,
                    )
                    .map_err(Failure::Runtime)
            };
            match &request.package_prefix {
                // Workflow #468 S5: the old way keeps `package` here, by each row's main package,
                // reading on until the page is full (the coordinator's ruling of 12-20 on the
                // review, the first); every page of such a question says that it was read
                // without the index.
                Some(prefix) => (
                    kept_by_package(list, from, prefix, limit, &time)?,
                    Way::Listing,
                    not_covering.or_else(|| Some(run_index::not_covering(None, None))),
                ),
                None => (list(from)?, Way::Listing, not_covering),
            }
        }
    };
    // The rows name their instance by alias: one status read, and only when a row needs it.
    if status.is_none() && !page.runs.is_empty() {
        status = Some(client.status().map_err(Failure::Runtime)?);
    }
    // Workflow #285 R9a: what was reclaimed of the runs that ended, beside their rows.
    let ended = page
        .runs
        .iter()
        .filter(|run| !run_show::may_change(&run.status))
        .filter_map(|run| run.status.run_id);
    let reclaimed = reclaimed::read(client, ended);
    let rows = page
        .runs
        .iter()
        .map(|run| {
            let mut row = row(run, status.as_ref());
            reclaimed.insert(&mut row, run.status.run_id);
            (row, run.order_sequence)
        })
        .collect();
    // Where this page started. Workflow #468 S5: the index's first page from just above its newest
    // row, the place a cursor of the index can name that lists that row first.
    let before_sequence = match (&resumed, way) {
        (Some(cursor), _) => cursor.position.before_sequence,
        (None, Way::Index) => page
            .runs
            .first()
            .map_or(u64::MAX, |run| run.order_sequence.saturating_add(1)),
        (None, Way::Listing) => u64::MAX,
    };
    Ok(RunsAnswer {
        rows,
        since_unix_ms,
        until_unix_ms,
        from: RunListPosition {
            snapshot_ledger_position: page.snapshot_ledger_position,
            before_sequence,
        },
        next: page.next,
        incomplete: page.incomplete,
        snapshot: page.snapshot_ledger_position,
        fingerprint,
        way,
        not_covering,
    })
}

/// Workflow #468 S5: one page of the run list read by the run index from `first` on, at `first`'s
/// snapshot: its rows, then the index's next pages, each asked for the rows still wanted, until
/// the page holds `limit` rows or the window's runs are all examined; `time`, checked between the
/// index's pages, ends it `incomplete` with `next` where the index would go on. A later page the
/// index no longer covers, or that the Runtime denies as an index that cannot answer, is refused
/// (`run_index_coverage_changed`), the first page of `runs` too when it asks on; any other refusal
/// of the Runtime is the answer.
fn indexed_page(
    client: &RuntimeClient,
    asked: &QueryRunsRequest,
    first: QueryRunsPage,
    limit: usize,
    time: &Deadline<'_>,
) -> Result<ContainedRunPage, Failure> {
    let snapshot = first.snapshot_ledger_position;
    let mut runs = Vec::new();
    let mut page = first;
    loop {
        let QueryRunsPage { rows, next, .. } = page;
        runs.extend(rows.into_iter().map(ListedContainedRun::from));
        let Some(cursor) = next.filter(|_| runs.len() < limit) else {
            return Ok(ContainedRunPage {
                runs,
                next: next.map(listed_position),
                incomplete: false,
                snapshot_ledger_position: snapshot,
            });
        };
        if time.reached() {
            return Ok(ContainedRunPage {
                runs,
                next: Some(listed_position(cursor)),
                incomplete: true,
                snapshot_ledger_position: snapshot,
            });
        }
        let wanted = u16::try_from(limit - runs.len()).unwrap_or(MAX_QUERY_RUNS_ROWS);
        page = run_index::later_page(
            client,
            QueryRunsRequest {
                cursor: Some(cursor),
                limit: wanted,
                ..asked.clone()
            },
        )
        .map_err(Failure::later)?;
    }
}

/// The coordinator's ruling of 12-20 on the review (the first): one page of the old way kept by
/// `package` (`prefix`), read as [`indexed_page`] reads the index's. `list` reads one page of the
/// run list from a position, at the first one's snapshot, each asked for `limit` runs however few
/// are still wanted (so that a rare package does not cost a page a run); its runs whose main
/// package starts with `prefix` are kept, and the next page is read from where it ended, until
/// `limit` rows are kept, the window is read through (no `next`) or the run list's own read was
/// cut by the deadline (`incomplete`, its `next` where it stopped). `time`, checked between the
/// pages, ends it `incomplete` with `next` where the last page ended. A page that keeps more than
/// `limit` rows is cut at its `limit`-th, `next` just after that row (`before_sequence` its order
/// sequence: the run list lists the runs ordered below it), so no row is lost or given twice.
fn kept_by_package(
    list: impl Fn(Option<RunListPosition>) -> Result<ContainedRunPage, Failure>,
    from: Option<RunListPosition>,
    prefix: &str,
    limit: usize,
    time: &Deadline<'_>,
) -> Result<ContainedRunPage, Failure> {
    let mut runs = Vec::new();
    let mut page = list(from)?;
    loop {
        let ContainedRunPage {
            runs: read,
            next,
            incomplete,
            snapshot_ledger_position: snapshot,
        } = page;
        runs.extend(read.into_iter().filter(|run| {
            run.status
                .package_label
                .as_deref()
                .is_some_and(|label| label.starts_with(prefix))
        }));
        if runs.len() >= limit {
            let next = if runs.len() > limit {
                runs.truncate(limit);
                runs.last().map(|run| RunListPosition {
                    snapshot_ledger_position: snapshot,
                    before_sequence: run.order_sequence,
                })
            } else {
                next
            };
            return Ok(ContainedRunPage {
                runs,
                next,
                incomplete: false,
                snapshot_ledger_position: snapshot,
            });
        }
        let Some(at) = next.filter(|_| !incomplete) else {
            return Ok(ContainedRunPage {
                runs,
                next,
                incomplete,
                snapshot_ledger_position: snapshot,
            });
        };
        if time.reached() {
            return Ok(ContainedRunPage {
                runs,
                next: Some(at),
                incomplete: true,
                snapshot_ledger_position: snapshot,
            });
        }
        page = list(Some(at))?;
    }
}

/// One row of §4.3: the run's identity, the policy task id of a scheduled run, its alias when its
/// instance is still configured, its dispatch, origin and state, when it was first recorded and
/// when it ended, and its terminal. Workflow #469 F1 (since 0.12.62): beside the terminal's
/// `failure_code`, its `failure_values` as the run status carries them (the values codes mode
/// keeps of the terminal outcome, by key), absent when there are none. Ledger revision 14
/// (Workflow #501 L-1): after `origin`, `external`, the tags of the run's external steps, absent
/// for a native run.
pub(crate) fn row(run: &ListedContainedRun, status: Option<&RuntimeControlPlaneStatus>) -> Value {
    let run_status = &run.status;
    let alias = run_status.instance_id.and_then(|instance_id| {
        status?
            .instances()
            .iter()
            .find(|instance| instance.instance_id() == instance_id)
            .map(|instance| instance.instance_alias())
    });
    let mut row = Map::new();
    row.insert("request_id".to_owned(), json!(run_status.request_id));
    if let Some(run_id) = run_status.run_id {
        row.insert("run_id".to_owned(), json!(run_id));
    }
    if let Some(task_id) = run_status.task_id {
        row.insert("task_id".to_owned(), json!(task_id));
    }
    // Workflow #389 MCP-3 ruling: the policy task id of a scheduled run, as its dispatch intent
    // gives it; a manual run has none.
    if let Some(catalog_task_id) = &run.catalog_task_id {
        row.insert("catalog_task_id".to_owned(), json!(catalog_task_id));
    }
    if let Some(alias) = alias {
        row.insert("alias".to_owned(), json!(alias));
    }
    if let Some(instance_id) = run_status.instance_id {
        row.insert("instance_id".to_owned(), json!(instance_id));
    }
    row.insert("dispatch".to_owned(), json!(run_status.dispatch));
    row.insert("origin".to_owned(), json!(run_status.origin));
    // Ledger revision 14 (Workflow #501 L-1, LD3): the tags of the run's external steps, sorted
    // and without repeats; a native run has none and its row keeps its bytes.
    if !run_status.external.is_empty() {
        row.insert("external".to_owned(), json!(run_status.external));
    }
    row.insert("state".to_owned(), json!(run_status.state));
    row.insert(
        "admitted_at_unix_ms".to_owned(),
        json!(run.first_fact_unix_ms),
    );
    if let Some(ended) = run.terminal_unix_ms {
        row.insert("ended_at_unix_ms".to_owned(), json!(ended));
        row.insert(
            "duration_ms".to_owned(),
            json!(ended.saturating_sub(run.first_fact_unix_ms)),
        );
    }
    if let Some(terminal) = &run_status.terminal {
        row.insert("task_result".to_owned(), json!(terminal.outcome));
        if let Some(code) = &terminal.failure_code {
            row.insert("failure_code".to_owned(), json!(code));
        }
        if !terminal.failure_values.is_empty() {
            row.insert(
                "failure_values".to_owned(),
                Value::Object(terminal.failure_values.clone()),
            );
        }
        if let Some(page) = &terminal.final_page {
            row.insert("final_page".to_owned(), json!(page));
        }
        if let Some(steps) = terminal.executed_steps {
            row.insert("executed_steps".to_owned(), json!(steps));
        }
    }
    Value::Object(row)
}

/// Runs `runs`; `None` leaves every other command to the CLI, unchanged. One result line on
/// stdout (Workflow #378 A5): the run list with `run_list_reported`, or `{outcome}` with the
/// failure (an argument failure's developer line adds the usage) and exit 1.
pub fn dispatch(arguments: &[OsString]) -> Option<cli_line::Exit> {
    dispatch_on(arguments, Connection::per_call())
}

/// Workflow #434 LAB-5G1: [`dispatch`] on the caller's `connection`.
pub fn dispatch_on(arguments: &[OsString], connection: Connection<'_>) -> Option<cli_line::Exit> {
    dispatch_within(arguments, connection, None)
}

/// Workflow #434 LAB-5G1b: [`dispatch_on`] within the caller's `budget`: none, every row, as the
/// command line prints it; with one, [`RunsAnswer::within_budget`]. Its cursor carries its own
/// position and query fingerprint and binds to no session, whatever the caller's.
pub fn dispatch_within(
    arguments: &[OsString],
    connection: Connection<'_>,
    budget: Option<&Budget<'_>>,
) -> Option<cli_line::Exit> {
    if arguments.first()?.to_str()? != "runs" {
        return None;
    }
    Some(match run(arguments, connection, budget) {
        Ok(result) => cli_line::success(result, &Outcome::new(ActingctlCode::RunListReported)),
        Err(failure @ Failure::Argument { .. }) => {
            cli_line::failure(&failure.outcome(), Some(USAGE))
        }
        Err(failure) => cli_line::failure(&failure.outcome(), None),
    })
}

fn run(
    arguments: &[OsString],
    connection: Connection<'_>,
    budget: Option<&Budget<'_>>,
) -> Result<Map<String, Value>, Failure> {
    let (state_root, request) = parse(arguments)?;
    let now_unix_ms = now_unix_ms()?;
    let deadline = Instant::now() + CLI_READ_BUDGET;
    let client = connection
        .reach(state_root, identity)
        .map_err(Failure::Runtime)?;
    let answer = read(&client, &request, now_unix_ms, deadline)?;
    // Workflow #434 LAB-5G1b: every row without a budget, as before; with one, cut to it.
    let mut result = cli_line::members(answer.within_budget(budget), "runs");
    let warnings = answer.warnings();
    if !warnings.is_empty() {
        result.insert(
            "warnings".to_owned(),
            Value::Array(warnings.iter().map(cli_line::warning).collect()),
        );
    }
    Ok(result)
}

/// Workflow #434 LAB-5B1: the flags `runs` takes, each with a value; [`parse`] refuses any other
/// as `unknown`. Workflow #468 S5: `--package`.
pub const FLAGS: [&str; 10] = [
    "--state-root",
    "--instance",
    "--since-unix-ms",
    "--until-unix-ms",
    "--task-prefix",
    "--package",
    "--dispatch",
    "--state",
    "--limit",
    "--cursor",
];

/// `--state-root` and the flags of §4.3, each at most once and with a value; any other flag, a
/// repeated one or a malformed value is `actingctl_usage_invalid` with the flag (`argument`) and
/// what is wrong with it (`argument_problem`). Workflow #468 S5: `--task-prefix` and `--package`
/// take 1 to 256 bytes, as the run index does; a longer one is `out_of_range` with that range.
fn parse(arguments: &[OsString]) -> Result<(PathBuf, RunsRequest), Failure> {
    let mut state_root = None;
    let mut instance = None;
    let mut since = None;
    let mut until = None;
    let mut task_prefix = None;
    let mut package = None;
    let mut dispatch = None;
    let mut state = None;
    let mut limit = None;
    let mut cursor = None;
    let mut rest = arguments[1..].iter();
    while let Some(flag) = rest.next() {
        // Workflow #434 LAB-5B1: the flags it takes are [`FLAGS`].
        if flag.to_str().is_some_and(|name| !FLAGS.contains(&name)) {
            return Err(Failure::argument(flag, ArgumentProblem::Unknown));
        }
        let (name, slot) = match flag.to_str() {
            Some(name @ "--state-root") => (name, &mut state_root),
            Some(name @ "--instance") => (name, &mut instance),
            Some(name @ "--since-unix-ms") => (name, &mut since),
            Some(name @ "--until-unix-ms") => (name, &mut until),
            Some(name @ "--task-prefix") => (name, &mut task_prefix),
            Some(name @ "--package") => (name, &mut package),
            Some(name @ "--dispatch") => (name, &mut dispatch),
            Some(name @ "--state") => (name, &mut state),
            Some(name @ "--limit") => (name, &mut limit),
            Some(name @ "--cursor") => (name, &mut cursor),
            Some(_) => return Err(Failure::argument(flag, ArgumentProblem::Unknown)),
            None => return Err(Failure::argument(flag, ArgumentProblem::NotUtf8)),
        };
        let value = rest
            .next()
            .ok_or_else(|| Failure::argument(name, ArgumentProblem::ValueMissing))?
            .to_str()
            .ok_or_else(|| Failure::argument(name, ArgumentProblem::NotUtf8))?;
        if value.trim().is_empty() {
            return Err(Failure::argument(name, ArgumentProblem::ValueMissing));
        }
        if slot.replace((name, value.to_owned())).is_some() {
            return Err(Failure::argument(name, ArgumentProblem::Repeated));
        }
    }
    let number = |given: Option<(&str, String)>| {
        given
            .map(|(name, text)| {
                text.parse::<u64>()
                    .map_err(|_| Failure::argument(name, ArgumentProblem::WrongType))
            })
            .transpose()
    };
    let limit = match number(limit)? {
        None => DEFAULT_LIMIT,
        Some(limit) if (1..=MAX_LIMIT).contains(&limit) => limit,
        Some(_) => {
            return Err(Failure::Argument {
                argument: "--limit".to_owned(),
                problem: ArgumentProblem::OutOfRange,
                range: Some((1, MAX_LIMIT)),
            });
        }
    };
    // Workflow #468 S5: a prefix the run index takes, of at most `longest` bytes.
    let prefix = |given: Option<(&str, String)>, longest: usize| {
        given
            .map(|(name, text)| {
                if text.len() > longest {
                    return Err(Failure::Argument {
                        argument: name.to_owned(),
                        problem: ArgumentProblem::OutOfRange,
                        range: Some((1, u64::try_from(longest).unwrap_or(u64::MAX))),
                    });
                }
                Ok(text)
            })
            .transpose()
    };
    let request = RunsRequest {
        instance: instance.map(|(_, text)| text),
        since_unix_ms: number(since)?,
        until_unix_ms: number(until)?,
        task_prefix: prefix(task_prefix, MAX_QUERY_RUNS_TASK_PREFIX_BYTES)?,
        package_prefix: prefix(package, MAX_QUERY_RUNS_PACKAGE_PREFIX_BYTES)?,
        dispatch: dispatch
            .map(|(name, text)| {
                parse_dispatch(&text)
                    .ok_or_else(|| Failure::argument(name, ArgumentProblem::NotRecognised))
            })
            .transpose()?,
        state: state
            .map(|(name, text)| {
                StateFilter::parse(&text)
                    .ok_or_else(|| Failure::argument(name, ArgumentProblem::NotRecognised))
            })
            .transpose()?,
        limit,
        cursor: cursor.map(|(_, text)| text),
    };
    let (_, state_root) =
        state_root.ok_or_else(|| Failure::argument("--state-root", ArgumentProblem::Required))?;
    Ok((PathBuf::from(state_root), request))
}

/// Workflow #434 LAB-5B1 (test builds and, since Workflow #434 LW-1, the feature `test-hooks`, for
/// `core_ops::handed_refusal`): [`parse`]'s refusal of the words [`dispatch_within`]
/// is given, if any.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn parse_refusal(arguments: &[OsString]) -> Option<Outcome> {
    parse(arguments).err().map(|failure| failure.outcome())
}

// Workflow #469 F1 (0.12.62; register §1.387; contracts/runtime-state-observation.md,
// "Contained-run queries"), the run list's half: a row of `runs` copies its terminal's
// `failure_values` (what codes mode keeps of the terminal outcome's values, as the run status
// carries them) beside its `failure_code`, and has no such member when there are none. Workflow
// #434 LAB-7: the test of `ac_runs` that held it left with actingctl; the row is `row`'s, which
// the Lab's `runs` row answers on the command line and through MCP alike. The failed outcome is
// the retired test's: a vocabulary word codes mode keeps (`receipt_state`), an id (`lease_id`)
// and a duration (`retry_after_ms`) it drops.
#[cfg(test)]
mod f1_tests {
    use super::row;
    use actingcommand_contract::codes::SharedCode;
    use actingcommand_contract::outcome::Outcome;
    use actingcommand_contract::{
        IdentifierIssuer, RuntimeErrorCode, RuntimeReceiptState, TaskOutcome,
    };
    use actingcommand_runtime_client::{
        ContainedRunEvidence, ContainedRunState, ContainedRunStatus, ContainedRunTerminal,
        ListedContainedRun, RunDispatch, RunOrigin,
    };
    use serde_json::json;

    const FAILURE: RuntimeErrorCode = RuntimeErrorCode::ContainedTaskDeadlineExceeded;
    const FINAL_PAGE: &str = "neutral/page_failed";
    /// When the run recorded its first fact (the retired test's ledger start, 2100-01-01 plus
    /// 4 000 000 s) and its terminal, a second later.
    const ADMITTED_UNIX_MS: u64 = 4_102_444_800_000 + 4_000_000_000;
    const ENDED_UNIX_MS: u64 = ADMITTED_UNIX_MS + 1_000;

    /// The retired test's failed outcome.
    fn failure() -> Outcome {
        Outcome::new(FAILURE)
            .receipt_state(RuntimeReceiptState::Failed)
            .lease_id("lease_00000000000000000000000000000001")
            .retry_after_ms(1_500_u64)
    }

    /// A manual run in `state` whose terminal is `task_result` with `outcome`, as a run list
    /// holds it: the terminal's code and the values codes mode keeps of `outcome`, as the run
    /// status's fold reads them (`Outcome::codes_only`).
    fn listed(
        state: ContainedRunState,
        task_result: TaskOutcome,
        outcome: Option<&Outcome>,
    ) -> ListedContainedRun {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let status = ContainedRunStatus {
            schema_version: "actingcommand.run-status.v1",
            request_id: Some(*issuer.mint_request_id().expect("request id").transport()),
            correlation_id: Some(
                *issuer
                    .mint_correlation_id()
                    .expect("correlation id")
                    .transport(),
            ),
            run_id: Some(*issuer.mint_run_id().expect("run id").transport()),
            task_id: Some(*issuer.mint_task_id().expect("task id").transport()),
            instance_id: Some(*issuer.mint_instance_id().expect("instance id").transport()),
            dispatch: RunDispatch::Manual,
            origin: RunOrigin::Lab,
            package_label: Some("neutral.package".to_owned()),
            recovery_package_labels: Vec::new(),
            external: Vec::new(),
            state,
            terminal: Some(ContainedRunTerminal {
                outcome: task_result,
                outcome_key: None,
                failure_code: outcome.map(|outcome| outcome.code().clone()),
                failure_values: outcome
                    .map(|outcome| outcome.codes_only().values().clone())
                    .unwrap_or_default(),
                final_page: Some(FINAL_PAGE.to_owned()),
                executed_steps: Some(1),
                cancellation_reason: None,
                sequence: 2,
                event_id: *issuer.mint_event_id().expect("event id").transport(),
            }),
            lease: None,
            progress: None,
            evidence: ContainedRunEvidence {
                snapshot_ledger_position: 2,
                admitted_sequence: Some(1),
                restarted_after_admission: false,
            },
            external_probes: Vec::new(),
        };
        ListedContainedRun {
            status,
            catalog_task_id: None,
            order_sequence: 1,
            first_fact_unix_ms: ADMITTED_UNIX_MS,
            terminal_unix_ms: Some(ENDED_UNIX_MS),
        }
    }

    #[test]
    fn f1_a_runs_row_copies_the_terminal_values_beside_the_failure_code_and_has_none_without_them()
    {
        let failure = failure();
        let failed = row(
            &listed(
                ContainedRunState::Failed,
                TaskOutcome::Failure,
                Some(&failure),
            ),
            None,
        );
        assert_eq!(failed["task_result"], json!("failure"), "{failed}");
        assert_eq!(failed["failure_code"], json!(FAILURE.as_str()), "{failed}");
        // The word alone, without the id or the duration.
        assert_eq!(
            failed["failure_values"],
            json!({"receipt_state": "failed"}),
            "{failed}"
        );

        // No value codes mode keeps: no member, whether the row has a code or not.
        let not_kept = Outcome::new(SharedCode::ContainedTaskHomeEntryNotMatched.code())
            .request_id("request_00000000000000000000000000000001")
            .host_halted(false);
        for (case, state, task_result, outcome) in [
            (
                "succeeded, no outcome",
                ContainedRunState::Succeeded,
                TaskOutcome::Success,
                None,
            ),
            (
                "failed, only values codes mode drops",
                ContainedRunState::Failed,
                TaskOutcome::Failure,
                Some(&not_kept),
            ),
        ] {
            let answered = row(&listed(state, task_result, outcome), None);
            assert_eq!(
                answered.get("failure_code").is_some(),
                outcome.is_some(),
                "{case}: {answered}"
            );
            assert!(
                answered.get("failure_values").is_none(),
                "{case}: {answered}"
            );
        }
    }
}
