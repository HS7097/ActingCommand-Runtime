// SPDX-License-Identifier: AGPL-3.0-only

//! `actingctl diagnose` (Workflow #389 MCP-7; MCP-0 command table v1.1 §4.8), the CLI original
//! of MCP `ac_diagnose`, and the reads and the rendering both share. A diagnosis is a composite
//! read (#389 R5) of named steps: the read-only `actingd suspended` child; the recent failed and
//! open runs; one page of the errors view; the failed and open runs of the window grouped by
//! (policy task, failure code, final page) (`runs_grouped`); and the non-run failures grouped by
//! (event type, policy task, code) (`failures_grouped`). With an instance it diagnoses that
//! instance, as `ac_diagnose` did before; without one, every instance. Every Runtime read is a
//! QueryEvents read, which records nothing in the ledger; at most one Status per call names the
//! instance and the instances of the groups (§2.5).
//!
//! stdout is one line, the same JSON as the `ac_diagnose` result, with every list whole. Only a
//! caller that passes a budget has lists cut (`<list>_truncated`, §2.2; Workflow #434 LAB-5D:
//! `Diagnosis::within_budget`, whose order is here; MCP passes its output budget).
//!
//! `actingd suspended` reads the root's configuration file at this call (`suspension_source`): an
//! MCP server started before a deploy reads the deployed one (the train 4 review ruling on MCP-11,
//! applied to the stale `current` digest of a suspension lift reported on 10-13).
//!
//! Workflow #378 A5: the CLI line also carries `outcome` (`runtime_diagnosis_reported`, or the
//! failure alone), and the report status (`suspended_report`) carries the outcome of a report
//! that is unavailable or failed beside its data members.
//!
//! Workflow #386 SR-6b, MCP-19b (register §1.144 M19B-4; plan-mcp19 Q4, Q8): `not_run` lists the
//! deferred rows of the latest policy evaluation (due, or waiting for a gate; not the rows blocked
//! by their own trigger), at most `scheduling.not_run.diagnose_rows` per instance, each with its
//! `instance_alias`, and `not_run_total` when one was left out; one ScheduleExplanation read and
//! one RuntimeFactSnapshot read (`crate::schedule`), neither of which records anything. A read
//! that failed, or a bound that cannot be read, is a warning (the CLI line's `warnings`, MCP's
//! warnings) and marks the diagnosis incomplete, with no `not_run`.
//!
//! #422 QR-2b (brief rd-1028/brief-qr2b-diagnose.md, investigation rd-1028/qr2-investigation.md
//! §3): on v0.12.21 a diagnosis took 27 s and failed at the client's 5 s socket timeout. It
//! listed the window's runs twice (once for `runs`, once for `runs_grouped`), read every listed
//! run's status, its errors view and `failures_grouped` pages derived a run recovery nothing
//! reads, `runs` on one instance had its own 20 s budget, and any failed page failed the whole
//! diagnosis. Now the window's runs are listed once for both sections, a run the listing shows
//! succeeded or cancelled is not read, every page asks for no run recovery, every section reads
//! under the call's deadline only, and a section the deadline cut or whose read failed answers
//! `<section>_incomplete: true` (`runs`, `errors_page`, `runs_grouped`, `failures_grouped`) with
//! the warning `call_budget_exhausted` naming it (`member`) or the read's failure, while the
//! others answer; `not_run` cut so is absent with `call_budget_exhausted` (`member` `not_run`).
//!
//! Workflow #468 S5 (the coordinator's ruling of 12-20; the module `run_index`): the window's
//! runs of `runs` and `runs_grouped` are read by the Runtime's run index (`QueryRuns`, which
//! records nothing) where it covers the window, each run's brief status, policy task id and order
//! from its row; where it does not (or its first page is denied as an index that cannot answer,
//! the coordinator's ruling of 12-20 on the review), the window is listed and its runs read as
//! before, with the warning `run_index_not_covering`. The two sections answer the same either way
//! but where the two reads differ (`contracts/global-ledger-query.md`, "The Lab's readers"): a run
//! stopped in its entry phase before a later admitted run of its instance is listed only the old
//! way; a scheduled run with two dispatch intents refuses the index's page whole; and the old way
//! counts among the 10 most recent, unshown, a run whose entry check was before the window, which
//! the index does not list.
//!
//! Since 0.12.205 (`contracts/runtime-state-observation.md`, "Who is paused"): which tasks a pause
//! holds is read of the running Runtime (`ScheduleExplanation` with `with_paused_tasks`, a request
//! of its own, without candidate rows, so that a long list of those cannot take it along), and the
//! `actingd suspended` child only adds the detail: what it alone knows of each pause, and its other
//! lists. Where the child's report read its two lists of pauses, `suspended` is the report's alone:
//! the Runtime measures no package and holds on to pauses a changed one has lifted. A report that did
//! not come, or not whole, leaves the diagnosis complete and answers
//! `suspended_detail_incomplete: true` with the lists it left out (`suspended_detail_missing`); the
//! diagnosis is `incomplete` for its sections only ([`Section`], `suspended` among them) and its
//! warnings. A Runtime that does not answer the request ([`PAUSED_TASKS_REVISION`]) is not asked, and
//! one that ends the connection at it counts as not asked: the rows are then the report's, as before,
//! and without a whole report `suspended` is incomplete.
//! A diagnosis that fails before it reads the report ends the child ([`SuspensionReport::end_for`]).

// Workflow #434 LAB-5D: the caller's answer budget, by its module's path: `Budget` here is the
// call's deadline (#422 QR-2b).
use crate::budget;
use crate::child::{self, Captured, ChildFailure, EndNow};
use crate::cli_line;
use crate::codes::{ActingctlCode, ArgumentProblem};
use crate::events::{self, CursorBinding};
use crate::front::Connection;
use crate::instance_selector::{self, SelectorMiss};
use crate::overview::Warning;
use crate::packs;
use crate::run_index::{self, First, Later};
use crate::runtime_facts;
use crate::schedule::{self, NotRun};
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{
    Category, CauseRelation, Code, CodeStr, Detail, Outcome, OutcomeEnvelope, RawSource,
};
use actingcommand_contract::{
    CommandPayload, DiagnosticOutcomePayload, EventPayload, EventQuery, EventType, InstanceId,
    LedgerView, MAX_QUERY_RUNS_ROWS, MAX_RUNTIME_EVENT_QUERY_EVENTS, PolicyExecutionOutcome,
    PolicyExecutionPayload, PolicyFailureDisposition, PolicyPayload, ProjectedEvent,
    ProjectionPayload, QueryRunsPage, QueryRunsRequest, QueryRunsRow, RequestId,
    RuntimeControlPlaneStatus, RuntimeEventQueryCursor, RuntimeEventQueryPage,
    RuntimeEventQueryPageRequest, RuntimePayload, RuntimeScheduleExplanation, SchedulePausedTask,
    SchedulePausedTasks, TaskId, scheduled_failure_code_str,
};
use actingcommand_runtime_client::{
    ClientCode, ClientLocation, ContainedRunState, ContainedRunStatus, RunDispatch, RuntimeClient,
    RuntimeClientError, WindowRun,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::convert::identity;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: actinglab diagnose [<instance>] [--task <task_id>] [--since <duration> | --since-unix-ms <ms>]\nwithout <instance> every instance; the errors_page next_cursor one call prints answers cursor_invalid in any later call (page on with actinglab events --view errors)";
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// The window when no since_unix_ms is given: the last 24 h.
const DEFAULT_WINDOW_MS: u64 = DAY_MS;
/// The furthest back since_unix_ms may reach.
const MAX_WINDOW_MS: u64 = 7 * DAY_MS;
/// `runs` comes from the 10 most recent runs of the window (#422 QR-2b: of the one listing
/// `runs_grouped` shares).
const RECENT_RUNS: usize = 10;
const ERRORS_PAGE_LIMIT: u16 = 20;
/// At most this many clock-slot rows are kept (#372 K3).
const CLOCK_SLOTS: usize = 10;
/// The tail of a failed subprocess's stderr kept in the report status.
const MAX_STDERR_TAIL: usize = 2048;
/// How long the CLI reads: MCP's 25 s call budget less the second it keeps back to answer, so
/// that both sides end a long read alike. Workflow #463 S3-15a: `standard-pack status
/// --installation` bounds its one `actingd suspended` by it too.
pub const CLI_READ_BUDGET: Duration = Duration::from_secs(24);
/// ROUT-L RL-1c fix 1 (#411 H1): what `actingd suspended` keeps back from the call's deadline to
/// answer with what it read before it is ended there. RL-1c follow-up (#411 L2, W1-9): by the
/// tunables rule a configuration key with this default; it stays a constant until the
/// configuration revision that adds the key (none in 0.12 wave 1).
const SUSPENDED_ANSWER_MARGIN: Duration = Duration::from_secs(2);
/// Since 0.12.205: the `runtime-client` revision from which a Runtime answers the tasks a pause
/// holds (`ScheduleExplanation.with_paused_tasks`). An earlier one cannot decode the request and ends
/// the connection, so it is asked of no Runtime whose manifest does not declare this revision.
pub const PAUSED_TASKS_REVISION: u64 = 45;
/// Since 0.12.205: the lists of a diagnosis that the report alone gives, each by its name in the
/// answer with the report's member it comes from, in the answer's order.
const REPORT_LISTS: [(&str, &str); 8] = [
    ("packs", "packs"),
    ("remedies", "remedies"),
    ("reruns", "reruns"),
    ("lift", "lifted"),
    ("repeating", "repeating"),
    (REPORT_WARNINGS, "warnings"),
    ("clock_slots", "clock_slots"),
    ("held", "held"),
];
const REPORT_WARNINGS: &str = "report_warnings";
const ACTINGD: &str = "actingcommand-actingd.exe";
/// The run states `runs` and `runs_grouped` keep: failed, and not ended.
const FAILED_OR_OPEN: [ContainedRunState; 4] = [
    ContainedRunState::Failed,
    ContainedRunState::Admitted,
    ContainedRunState::Running,
    ContainedRunState::InterruptedUnterminated,
];
/// The record types `failures_grouped` reads (the non-run kinds of the retired watcher,
/// `watch_w2.py:55-63`): the Runtime's own failures, refused requests, and the policy's
/// executions, of which only those that paused their task count.
const FAILURE_EVENT_TYPES: [EventType; 3] = [
    EventType::RuntimeFailed,
    EventType::CommandRejected,
    EventType::PolicyExecutionRecorded,
];

/// The parameters both sides take, typed (#389 R2: each MCP argument is the CLI flag's name).
pub struct DiagnoseRequest {
    /// Alias, instance_id or ADB port; without it every instance.
    pub instance: Option<String>,
    pub task_id: Option<TaskId>,
    pub since_unix_ms: Option<u64>,
}

impl DiagnoseRequest {
    /// The window's start: since_unix_ms, else 24 h before `now_unix_ms`; at most 7 days back.
    pub fn window(&self, now_unix_ms: u64) -> Result<u64, Failure> {
        let oldest_unix_ms = now_unix_ms.saturating_sub(MAX_WINDOW_MS);
        match self.since_unix_ms {
            Some(since) if since < oldest_unix_ms => {
                Err(Failure::SinceOutOfRange { oldest_unix_ms })
            }
            Some(since) => Ok(since),
            None => Ok(now_unix_ms.saturating_sub(DEFAULT_WINDOW_MS)),
        }
    }
}

/// `task_id` as a Runtime task_id.
pub fn parse_task_id(text: &str) -> Option<TaskId> {
    serde_json::from_value::<TaskId>(json!(text)).ok()
}

/// Why a diagnosis was refused or failed.
pub enum Failure {
    /// A CLI flag is unknown, repeated, missing its value or malformed: the flag as given.
    Argument {
        argument: String,
        problem: ArgumentProblem,
    },
    SinceOutOfRange {
        oldest_unix_ms: u64,
    },
    Selector {
        miss: SelectorMiss,
        selector: String,
    },
    /// A query of the diagnosis could not be formed: the contract's refusal of it.
    QueryInvalid(Code),
    /// The next cursor of the errors page could not be formed: `cursor_encode_failed`.
    CursorEncode(Outcome),
    Clock,
    Runtime(RuntimeClientError),
    /// Since 0.12.205: the diagnosis failed as `failure` says, and its `actingd suspended` child
    /// could not be ended then, as `child` says ([`SuspensionReport::end_for`]).
    ChildNotEnded {
        failure: Box<Failure>,
        child: Outcome,
    },
}

impl Failure {
    fn argument(argument: impl AsRef<OsStr>, problem: ArgumentProblem) -> Self {
        Self::Argument {
            argument: argument.as_ref().to_string_lossy().into_owned(),
            problem,
        }
    }

    /// The failure as an outcome (Workflow #378 A5). A CLI flag failure is
    /// `actingctl_usage_invalid` with `argument` and `argument_problem` (MCP answers
    /// `arguments_invalid` for its argument failures before any read); a window start too far
    /// back is `since_out_of_range` with the oldest start allowed (`range_min`).
    pub fn outcome(&self) -> Outcome {
        match self {
            Self::Argument { argument, problem } => {
                Outcome::new(ActingctlCode::ActingctlUsageInvalid)
                    .argument(argument.as_str())
                    .argument_problem(*problem)
            }
            Self::SinceOutOfRange { oldest_unix_ms } => {
                Outcome::new(ActingctlCode::SinceOutOfRange).range_min(*oldest_unix_ms)
            }
            Self::Selector { miss, selector } => miss.outcome(selector),
            Self::QueryInvalid(cause) => {
                Outcome::new(ActingctlCode::ErrorsQueryInvalid).caused_by(Outcome::new(*cause))
            }
            Self::CursorEncode(outcome) => outcome.clone(),
            Self::Clock => Outcome::new(ActingctlCode::ClockUnavailable),
            Self::Runtime(error) => error.outcome(),
            Self::ChildNotEnded { failure, child } => failure
                .outcome()
                .link(CauseRelation::Related, child.clone()),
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

/// The `actingd suspended` child of one diagnosis, started before the Runtime reads so that it
/// runs beside them; or, when it cannot start, the outcome that says why.
pub struct SuspensionReport(Result<Started, Outcome>);

/// A child of an install root, waited for on a thread of its own.
struct Started {
    /// The program root the child was started from.
    program_root: PathBuf,
    waiting: JoinHandle<Result<Captured, ChildFailure>>,
    end_now: EndNow,
}

impl SuspensionReport {
    /// Starts `<program root>\runtime\actingcommand-actingd.exe suspended --config <config>
    /// --deadline-ms <ms>` of the install root, found from `root` (the CLI's `--root`, or the
    /// `--root` the MCP server was given). ROUT-L RL-1c fix 1 (#411 H1): the child reads the ledger
    /// until
    /// `--deadline-ms`, [`SUSPENDED_ANSWER_MARGIN`] before `deadline`, and answers with what it
    /// read; a child still running at `deadline` is ended there, never left running.
    pub fn start(root: Option<&Path>, deadline: Instant) -> Self {
        let (program_root, config) = match suspension_source(root) {
            Ok(source) => source,
            Err(outcome) => return Self(Err(outcome)),
        };
        let read_ms = deadline
            .saturating_duration_since(Instant::now())
            .saturating_sub(SUSPENDED_ANSWER_MARGIN)
            .as_millis();
        let mut command = Command::new(program_root.join("runtime").join(ACTINGD));
        command
            .arg("suspended")
            .arg("--config")
            .arg(config)
            .arg("--deadline-ms")
            .arg(read_ms.to_string());
        Self::waited_for(program_root, move |end_now| {
            child::run_captured_until(command, deadline, end_now)
        })
    }

    /// The report of a child of `program_root` that `wait` runs and waits for, on a thread of its own,
    /// until the child ends, its deadline comes or the request it is given is asked.
    pub(crate) fn waited_for(
        program_root: PathBuf,
        wait: impl FnOnce(&EndNow) -> Result<Captured, ChildFailure> + Send + 'static,
    ) -> Self {
        let end_now = EndNow::default();
        let asked = end_now.clone();
        Self(Ok(Started {
            program_root,
            waiting: thread::spawn(move || wait(&asked)),
            end_now,
        }))
    }

    /// Since 0.12.205: `failure` of a diagnosis that does not read the report. Its child is ended
    /// first, where it still runs, and reaped, so that none is left behind when the program exits or
    /// goes on; one that could not be ended is said beside the failure
    /// ([`Failure::ChildNotEnded`]).
    pub fn end_for(self, failure: Failure) -> Failure {
        let Ok(started) = self.0 else {
            return failure;
        };
        started.end_now.ask();
        let child = match started.waiting.join() {
            // Ended here, or on its own before, or never started: nothing runs on.
            Ok(Ok(_) | Err(ChildFailure::Ended | ChildFailure::Spawn(_))) => return failure,
            Ok(Err(child)) => unfinished_child(&child),
            Err(_) => Outcome::new(ActingctlCode::SuspendedReportReaderPanicked),
        };
        Failure::ChildNotEnded {
            failure: Box::new(failure),
            child,
        }
    }

    /// Since 0.12.205: whether the Runtime of the child's program root answers the tasks a pause
    /// holds: its `runtime\BUILD-MANIFEST.json` declares `runtime-client`
    /// [`PAUSED_TASKS_REVISION`] or later (`runtime_facts::runtime_client_max`; the Runtime itself
    /// carries no revision a client could read). Else why it is not asked:
    /// `runtime_operation_unsupported` of the request when the manifest declares less, none or is not
    /// there, the failure that located no root, or `install_build_manifest_unreadable` with the
    /// manifest as `path`, caused by the read's failure.
    fn answers_paused_tasks(&self) -> Result<(), Outcome> {
        let root = match &self.0 {
            Ok(started) => &started.program_root,
            Err(why) => return Err(why.clone()),
        };
        match runtime_facts::runtime_client_max(root) {
            Ok(Some(max)) if max >= PAUSED_TASKS_REVISION => Ok(()),
            Ok(_) => Err(paused_tasks_unsupported()),
            Err(cause) => Err(Outcome::new(ActingctlCode::InstallBuildManifestUnreadable)
                .path(runtime_facts::manifest_of(root))
                .caused_by(cause)),
        }
    }
}

/// A Runtime that does not answer the tasks a pause holds.
fn paused_tasks_unsupported() -> Outcome {
    Outcome::new(ClientCode::RuntimeOperationUnsupported)
        .operation(ClientLocation::RuntimeScheduleExplanation.location())
}

/// The program root and the configuration of the install root (`packs::selected_config`), or the
/// outcome that says why there is none, with the outcomes `actingctl packs` answers. The
/// configuration is `<root>\actingd.config.json`, which the child reads anew at every call and
/// whose folder is the program root.
fn suspension_source(root: Option<&Path>) -> Result<(PathBuf, PathBuf), Outcome> {
    let config = packs::selected_config(root).map_err(|error| error.outcome())?;
    // A configuration without a folder.
    let program_root = config
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| Outcome::new(ActingctlCode::InstallRootUnresolved).path(&config))?;
    Ok((program_root, config))
}

/// #422 QR-2b: the clock a diagnosis checks its deadline on. A diagnosis reads the system's
/// monotonic clock (`SystemClock`); a test's clock moves as its fake Runtime serves pages, so
/// that the deadline passes inside a chosen section without a sleep.
pub trait Clock {
    fn now(&self) -> Instant;
}

/// The system's monotonic clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// Test builds: a clock that stands still, for a gate, whose file reads no clock.
#[cfg(test)]
pub(crate) struct StandsStill(Instant);

#[cfg(test)]
impl StandsStill {
    pub(crate) fn here() -> Self {
        Self(Instant::now())
    }

    /// A deadline this clock never reaches.
    pub(crate) fn unreached(&self) -> Instant {
        self.0 + Duration::from_secs(60 * 60)
    }
}

#[cfg(test)]
impl Clock for StandsStill {
    fn now(&self) -> Instant {
        self.0
    }
}

/// #422 QR-2b: the call's deadline on the call's clock.
struct Budget<'a> {
    deadline: Instant,
    clock: &'a dyn Clock,
}

impl Budget<'_> {
    /// Whether the deadline has come: no Runtime read starts any more.
    fn spent(&self) -> bool {
        self.clock.now() >= self.deadline
    }

    /// The deadline runtime-client's paged reads check between their pages, on the system's
    /// clock: what the call's clock leaves of the budget, from now.
    fn until(&self) -> Instant {
        Instant::now() + self.deadline.saturating_duration_since(self.clock.now())
    }
}

/// #422 QR-2b: a section of the diagnosis that answers `<section>_incomplete: true` when its
/// reads did not finish: the call's deadline came first (the warning `call_budget_exhausted`
/// naming it, `member`), or a read failed (the client's failure as the warning).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// Since 0.12.205: which tasks a pause holds ([`paused_tasks`]), without the report's detail.
    Suspended,
    Runs,
    ErrorsPage,
    RunsGrouped,
    FailuresGrouped,
}

impl Section {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Suspended => "suspended",
            Self::Runs => "runs",
            Self::ErrorsPage => "errors_page",
            Self::RunsGrouped => "runs_grouped",
            Self::FailuresGrouped => "failures_grouped",
        }
    }
}

/// The member `call_budget_exhausted` names for `not_run` when the deadline came before its
/// reads (#422 QR-2b); `not_run` is then absent, as when its reads fail (MCP-19b).
const NOT_RUN: &str = "not_run";

/// #422 QR-2b: the sections whose reads did not finish, each once, and the warnings that say
/// why.
#[derive(Default)]
struct Unfinished {
    sections: Vec<Section>,
    warnings: Vec<Warning>,
}

impl Unfinished {
    /// The deadline came before `section` was read to its end: `call_budget_exhausted` naming
    /// it (`member`), once.
    fn cut(&mut self, section: Section) {
        if !self.sections.contains(&section) {
            self.sections.push(section);
            self.warnings.push(Warning::Outcome(
                Outcome::new(ActingctlCode::CallBudgetExhausted).member(section.name()),
            ));
        }
    }

    /// The run reads end before the deadline let them finish: `runs_grouped` is cut, and `runs`
    /// too while `recent_open` (its 10 runs are not all found).
    fn cut_runs(&mut self, recent_open: bool) {
        if recent_open {
            self.cut(Section::Runs);
        }
        self.cut(Section::RunsGrouped);
    }

    /// A read that `sections` need failed: each is unfinished, and the client's failure is one
    /// warning.
    fn failed(&mut self, sections: &[Section], error: RuntimeClientError) {
        for section in sections {
            if !self.sections.contains(section) {
                self.sections.push(*section);
            }
        }
        self.warnings.push(Warning::Runtime(error));
    }

    /// Workflow #468 S5: a read that `sections` need was refused here, `outcome` saying why (a
    /// later page of the run index that no longer covers the window): each is unfinished, and the
    /// refusal is one warning.
    fn refused(&mut self, sections: &[Section], outcome: Outcome) {
        for section in sections {
            if !self.sections.contains(section) {
                self.sections.push(*section);
            }
        }
        self.warnings.push(Warning::Outcome(outcome));
    }

    /// `failure` of a read that `sections` need: a Runtime failure leaves them unfinished and
    /// the diagnosis goes on; any other failure (a query the contract refuses to form) fails the
    /// diagnosis.
    fn failure(&mut self, sections: &[Section], failure: Failure) -> Result<(), Failure> {
        match failure {
            Failure::Runtime(error) => {
                self.failed(sections, error);
                Ok(())
            }
            other => Err(other),
        }
    }
}

/// One diagnosis, read with `client` until `deadline` on `clock`, of the window from
/// `since_unix_ms`. `state_root` is the state root the reads go to: the report's rows describe
/// another Runtime when `actingd suspended` read another one. Also returns the errors view query
/// the errors page's cursor continues.
///
/// #422 QR-2b: every section reads only while the deadline has not come, and a section whose
/// reads the deadline cut or that failed answers `<section>_incomplete` with its warning while
/// the others answer (`Section`); only the status read that resolves `instance` fails the whole
/// diagnosis. The bounded sections come first and the run sections last, so that the window's
/// run listing, the read whose size grows with the window, cannot leave the others unread: the
/// errors page (one page), `failures_grouped`, since 0.12.205 the tasks a pause holds
/// (`paused_tasks`, one read of the Runtime's memory), `not_run` (two reads of the Runtime's
/// memory), then the run listing, read once for both `runs` and `runs_grouped` (`window_runs`).
/// The two that read the policy's memory wait for it while the Runtime evaluates, and an answer
/// that does not come in time ends the connection for every later read: the ledger's pages are in
/// hand by then. Every QueryEvents page asks for no run recovery: no part of a diagnosis reads it.
///
/// Since 0.12.205: a diagnosis that fails ends `report`'s child before it returns
/// ([`SuspensionReport::end_for`]).
pub fn read(
    client: &RuntimeClient,
    request: &DiagnoseRequest,
    since_unix_ms: u64,
    report: SuspensionReport,
    state_root: Option<&Path>,
    deadline: Instant,
    clock: &dyn Clock,
) -> Result<(Diagnosis, EventQuery), Failure> {
    let budget = Budget { deadline, clock };
    let asked = report.answers_paused_tasks();
    let sections = match read_sections(client, request, since_unix_ms, asked, &budget) {
        Ok(sections) => sections,
        Err(failure) => return Err(report.end_for(failure)),
    };
    let Sections {
        selected,
        status,
        query,
        paused,
        page,
        failures,
        mut not_run,
        window,
        mut unfinished,
    } = sections;
    let task_id = request.task_id;
    let runs = window
        .recent
        .iter()
        .filter(|run| {
            FAILED_OR_OPEN.contains(&run.state) && task_id.is_none_or(|id| run.task_id == Some(id))
        })
        .map(|run| json!(run))
        .collect::<Vec<_>>();
    let report = report.finish(
        state_root,
        selected
            .as_ref()
            .map(|(alias, instance_id)| (alias.as_str(), json!(instance_id))),
        since_unix_ms,
    );
    let (suspended, suspended_total) = suspended_rows(paused, &report, &mut unfinished);
    // Workflow #438 HELD-1 (`contracts/scheduling/README.md`, "Held records", "Where a person
    // reads it"): a not_run row whose instance, task and start an open held record of the report
    // names is marked; the two reads are joined here and no wire shape changes.
    if let Some(not_run) = &mut not_run {
        mark_held_reported(&mut not_run.rows, &report.held);
    }
    let diagnosis = Diagnosis {
        instance: match &selected {
            Some((alias, instance_id)) => json!({"alias": alias, "instance_id": instance_id}),
            None => Value::Null,
        },
        since: since_unix_ms,
        // Since 0.12.205: by its sections alone; what the report left out is `missing_lists`.
        incomplete: !unfinished.sections.is_empty(),
        incomplete_sections: unfinished.sections,
        runs,
        // #422 QR-2b: an errors page that was not read is empty (`errors_page_incomplete`).
        errors: page
            .iter()
            .flat_map(|page| page.events().iter().map(events::brief_row))
            .collect(),
        error_sequences: page
            .iter()
            .flat_map(|page| page.events().iter().map(|event| event.sequence))
            .collect(),
        errors_more: page.as_ref().is_some_and(RuntimeEventQueryPage::has_more),
        errors_next: page.as_ref().and_then(|page| page.next_cursor().cloned()),
        snapshot: page
            .as_ref()
            .map_or(0, RuntimeEventQueryPage::snapshot_ledger_position),
        // A page with a task filter is not a page `events` can continue.
        continuable: task_id.is_none(),
        repeating: report.repeating,
        suspended,
        suspended_total,
        missing_lists: report.missing,
        packs: report.packs,
        remedies: report.remedies,
        reruns: report.reruns,
        held: report.held,
        lift: report.lift,
        report_warnings: report.warnings,
        report_status: report.status,
        report_outcome: report.outcome,
        clock_slots: report.clock_slots,
        clock_slots_total: report.clock_slots_total,
        runs_grouped: group_runs(&window.grouped, status.as_ref()),
        failures_grouped: group_failures(&failures),
        not_run,
        warnings: unfinished.warnings,
    };
    Ok((diagnosis, query))
}

/// What a diagnosis reads of the Runtime, before it takes the report.
struct Sections {
    /// The alias and the id of the diagnosed instance; `None` for every instance.
    selected: Option<(String, InstanceId)>,
    status: Option<RuntimeControlPlaneStatus>,
    /// The query the errors page's cursor continues.
    query: EventQuery,
    paused: Paused,
    page: Option<RuntimeEventQueryPage>,
    failures: Vec<FailureRecord>,
    not_run: Option<NotRun>,
    window: WindowReads,
    unfinished: Unfinished,
}

/// The Runtime reads of [`read`], in its order. `asked` says whether the Runtime answers the tasks a
/// pause holds ([`SuspensionReport::answers_paused_tasks`]).
fn read_sections(
    client: &RuntimeClient,
    request: &DiagnoseRequest,
    since_unix_ms: u64,
    asked: Result<(), Outcome>,
    budget: &Budget<'_>,
) -> Result<Sections, Failure> {
    let task_id = request.task_id;
    let mut status = None;
    let selected = match &request.instance {
        Some(selector) => {
            let read = client.status().map_err(Failure::Runtime)?;
            let instance =
                instance_selector::select(read.instances(), selector).map_err(|miss| {
                    Failure::Selector {
                        miss,
                        selector: selector.clone(),
                    }
                })?;
            let selected = (instance.instance_alias().to_owned(), instance.instance_id());
            status = Some(read);
            Some(selected)
        }
        None => None,
    };
    let instance_id = selected.as_ref().map(|(_, instance_id)| *instance_id);
    let alias = selected.as_ref().map(|(alias, _)| alias.as_str());
    let mut unfinished = Unfinished::default();
    let query = EventQuery {
        view: Some(LedgerView::Errors),
        from_timestamp_unix_ms: Some(since_unix_ms),
        instance_id,
        task_id,
        ..EventQuery::default()
    };
    let page = errors_page(client, &query, budget, &mut unfinished)?;
    let failures = failure_records(
        client,
        since_unix_ms,
        instance_id,
        alias,
        task_id,
        budget,
        &mut unfinished,
    )?;
    // After the ledger's pages, which need no lock of the policy's ([`read`]).
    let paused = paused_tasks(client, asked, alias, budget, &mut unfinished);
    // Workflow #386 SR-6b, MCP-19b (register §1.144 M19B-4): the deferred rows of the latest
    // policy evaluation, of the diagnosed instance or of every one, at most the configured bound
    // per instance; a failed read leaves only a warning. #422 QR-2b: read before the run
    // listing, which grows with the window, so that a long listing does not leave them unread.
    let not_run = if budget.spent() {
        unfinished.warnings.push(Warning::Outcome(
            Outcome::new(ActingctlCode::CallBudgetExhausted).member(NOT_RUN),
        ));
        None
    } else {
        // FACT-PREFIX: the bound's record alone (`config.parameters.scheduling`), kept by a
        // Runtime whose manifest declares it (fix round 1: the manifest of the root this program
        // runs from, found by its place alone).
        schedule::not_run(
            client.schedule_explanation(alias, true),
            runtime_facts::read_as(
                client,
                &[schedule::diagnose_rows_fact_key()],
                &runtime_facts::program_reading(),
            )
            .map(|read| read.snapshot),
            &mut unfinished.warnings,
        )
    };
    let window = window_runs(
        client,
        instance_id,
        since_unix_ms,
        task_id,
        budget,
        &mut status,
        &mut unfinished,
    )?;
    Ok(Sections {
        selected,
        status,
        query,
        paused,
        page,
        failures,
        not_run,
        window,
        unfinished,
    })
}

/// Since 0.12.205: what the running Runtime says of the tasks a pause holds ([`paused_tasks`]).
enum Paused {
    /// Its list, of the diagnosed instance or of every one.
    Listed(SchedulePausedTasks),
    /// It does not answer the request (its manifest says so, or it ended the connection at it and
    /// answers a new one), or whether it does could not be learnt, and why: only the report can say.
    NotAsked(Outcome),
    /// The deadline came first, or the read failed: [`Section::Suspended`] is unfinished.
    Unread,
}

/// Since 0.12.205 (`contracts/policy-suspension.md`, "What a client reads"): the tasks a pause holds
/// on the instance `alias`, or on every one, read of the running Runtime's memory. The request is
/// one of its own and asks for no candidate row: the answer of `not_run`'s grows with the rules and
/// the applications, and one past a frame is refused whole.
fn paused_tasks(
    client: &RuntimeClient,
    asked: Result<(), Outcome>,
    alias: Option<&str>,
    budget: &Budget<'_>,
    unfinished: &mut Unfinished,
) -> Paused {
    if let Err(why) = asked {
        return Paused::NotAsked(why);
    }
    if budget.spent() {
        unfinished.cut(Section::Suspended);
        return Paused::Unread;
    }
    match client.schedule_explanation_with_paused_tasks(alias, false) {
        Ok(RuntimeScheduleExplanation {
            paused_tasks: Some(paused),
            ..
        }) => Paused::Listed(paused),
        // runtime-client refuses an answer without the list; one all the same says nothing.
        Ok(_) => Paused::NotAsked(paused_tasks_unsupported()),
        // The manifest is newer than the Runtime that runs: it ended the connection, and the reads
        // that follow go over the new one.
        Err(error) if error.code() == ClientCode::RuntimeOperationUnsupported.code() => {
            Paused::NotAsked(error.outcome())
        }
        Err(error) => {
            unfinished.failed(&[Section::Suspended], error);
            Paused::Unread
        }
    }
}

/// Since 0.12.205: `suspended`, and how many pauses the Runtime holds when the rows are the Runtime's
/// and it listed fewer.
///
/// Where the report read its two lists of pauses ([`SuspensionRows::pauses_read`]), its rows are the
/// answer and the Runtime's list adds none. That list holds on to a pause a changed package has
/// lifted until a run of the pair succeeds or fails again, and it and the ledger are read at two
/// times, so a pause only the Runtime lists may be over. Else the rows are the Runtime's
/// ([`paused_row`]), less a pause the report lists under `lift`, and a list cut at its bound leaves
/// [`Section::Suspended`] unfinished.
///
/// Where the Runtime was not asked the rows are the report's, as before: without a whole report
/// [`Section::Suspended`] is unfinished, with the reason it was not asked as the warning.
fn suspended_rows(
    paused: Paused,
    report: &SuspensionRows,
    unfinished: &mut Unfinished,
) -> (Vec<Value>, Option<u32>) {
    let paused = match paused {
        Paused::Listed(_) if report.pauses_read => return (report.suspended.clone(), None),
        Paused::Listed(paused) => paused,
        Paused::NotAsked(why) => {
            if report.missing.is_some() {
                unfinished.refused(&[Section::Suspended], why);
            }
            return (report.suspended.clone(), None);
        }
        Paused::Unread => return (report.suspended.clone(), None),
    };
    let lifted = report
        .lift
        .iter()
        .filter_map(|row| {
            Some((
                row.get("instance_id")?.as_str()?,
                row.get("task_id")?.as_str()?,
                row.pointer("/paused/decision_id")?.as_str()?,
            ))
        })
        .collect::<BTreeSet<_>>();
    let rows = paused
        .tasks
        .iter()
        .filter(|task| {
            !lifted.contains(&(
                task.instance_alias.as_str(),
                task.task_id.as_str(),
                task.decision_id.as_str(),
            ))
        })
        .map(paused_row)
        .collect();
    if usize::try_from(paused.tasks_total).is_ok_and(|total| total > paused.tasks.len()) {
        unfinished.sections.push(Section::Suspended);
        return (rows, Some(paused.tasks_total));
    }
    (rows, None)
}

/// Since 0.12.205: a pause the Runtime holds as a row of `suspended`, each member where the report's
/// row has it (`contracts/policy-suspension.md`, "What a client reads"): `task_id`, `instance_id`
/// (the alias), `failure` with its `code` alone, `pause_cause`, `paused` with its `decision_id` and
/// `observed_at_unix_ms`, each left out where the Runtime leaves it out; and `in_catalog`, which the
/// report's row does not have.
fn paused_row(task: &SchedulePausedTask) -> Value {
    let mut row = Map::new();
    row.insert("task_id".to_owned(), json!(task.task_id));
    row.insert("instance_id".to_owned(), json!(task.instance_alias));
    if let Some(code) = &task.failure_code {
        let mut failure = Map::new();
        failure.insert("code".to_owned(), json!(code));
        row.insert("failure".to_owned(), Value::Object(failure));
    }
    if let Some(cause) = &task.pause_cause {
        row.insert("pause_cause".to_owned(), json!(cause));
    }
    let mut paused = Map::new();
    if let Some(since) = task.since_unix_ms {
        paused.insert("observed_at_unix_ms".to_owned(), json!(since));
    }
    paused.insert("decision_id".to_owned(), json!(task.decision_id));
    row.insert("paused".to_owned(), Value::Object(paused));
    row.insert("in_catalog".to_owned(), json!(task.in_catalog));
    Value::Object(row)
}

/// The first page of the errors view in the window, oldest first; `None` when it was not read
/// (#422 QR-2b: the deadline had come, or the read failed, each answered by `errors_page`
/// being incomplete). Its rows are all a diagnosis reads of it (`events::brief_row`), so it asks
/// for no run recovery; its cursor binds the query and profile, not that option, so `events`
/// continues it as its own page.
fn errors_page(
    client: &RuntimeClient,
    query: &EventQuery,
    budget: &Budget<'_>,
    unfinished: &mut Unfinished,
) -> Result<Option<RuntimeEventQueryPage>, Failure> {
    if budget.spent() {
        unfinished.cut(Section::ErrorsPage);
        return Ok(None);
    }
    let page_request = RuntimeEventQueryPageRequest::new(ERRORS_PAGE_LIMIT, None)
        .map_err(|error| Failure::QueryInvalid(error.code()))?
        .without_run_recovery();
    match client.query_event_page(query.clone(), events::PROFILE, page_request) {
        Ok(page) => Ok(Some(page)),
        Err(error) => {
            unfinished.failed(&[Section::ErrorsPage], error);
            Ok(None)
        }
    }
}

/// What a diagnosis keeps of the window's runs (#422 QR-2b): the 10 most recent runs first
/// recorded in the window, newest first, of which `runs` keeps the failed and open ones; and
/// every failed or open run of the window (of `task_id` when one is given), for `runs_grouped`.
struct WindowReads {
    recent: Vec<ContainedRunStatus>,
    grouped: Vec<GroupedRun>,
}

/// Workflow #468 S5 (the coordinator's ruling of 12-20; `run_index`): the window's runs for `runs`
/// and `runs_grouped`, on `instance_id` or on every instance. The run index's first page of the
/// window (no filter, so that the 10 most recent are among its rows) decides the way: where the
/// index covers the window the runs are its rows ([`indexed_window_runs`]); where it does not, the
/// Runtime does not know `QueryRuns`, or it denies the page as an index that cannot answer
/// (`ledger_index_mismatch`, `writer_unavailable`; the coordinator's ruling of 12-20 on the
/// review), they are listed and read as before ([`listed_window_runs`]) with the warning
/// `run_index_not_covering`. A first page the Runtime refuses otherwise or that fails,
/// `query_runs_window_too_wide` among them, leaves both sections unread with its failure as the
/// warning, as a failed listing does.
fn window_runs(
    client: &RuntimeClient,
    instance_id: Option<InstanceId>,
    since_unix_ms: u64,
    task_id: Option<TaskId>,
    budget: &Budget<'_>,
    status: &mut Option<RuntimeControlPlaneStatus>,
    unfinished: &mut Unfinished,
) -> Result<WindowReads, Failure> {
    if budget.spent() {
        unfinished.cut_runs(true);
        return Ok(WindowReads {
            recent: Vec::new(),
            grouped: Vec::new(),
        });
    }
    let asked = QueryRunsRequest {
        instance_id,
        since_unix_ms,
        until_unix_ms: None,
        cursor: None,
        limit: MAX_QUERY_RUNS_ROWS,
        states: Vec::new(),
        dispatch: None,
        task_prefix: None,
        package_prefix: None,
        with_reclaimed: false,
    };
    match run_index::first_page(client, asked.clone()) {
        Ok(First::Covered(first)) => {
            indexed_window_runs(client, &asked, first, task_id, budget, status, unfinished)
        }
        Ok(First::NotCovering(warning)) => {
            unfinished.warnings.push(Warning::Outcome(warning));
            listed_window_runs(
                client,
                instance_id,
                since_unix_ms,
                task_id,
                budget,
                status,
                unfinished,
            )
        }
        Err(error) => {
            unfinished.failed(&[Section::Runs, Section::RunsGrouped], error);
            Ok(WindowReads {
                recent: Vec::new(),
                grouped: Vec::new(),
            })
        }
    }
}

/// Workflow #468 S5: the window's runs as the run index gives them, from its page `first` on, each
/// page at `first`'s snapshot and newest first, as [`listed_window_runs`] keeps them: the first 10
/// rows are the 10 most recent (`runs` keeps their failed and open ones), and each failed or open
/// run (of `task_id`, when one is given) is grouped, its policy task id the row's and its failure
/// code read back from its terminal record only when it is a relayed spelling the catalog does not
/// register. No run's status is read: the row carries it. The groups name their instances by
/// alias: one status read before the first run grouped, when none was read for the instance.
///
/// Every read starts only before the deadline: a cut leaves `runs_grouped` incomplete, and `runs`
/// too until its 10 runs are found. A later page the index no longer covers, or that the Runtime
/// denies as an index that cannot answer, is refused (`run_index_coverage_changed`, the warning)
/// and one the Runtime refuses otherwise or that fails is its failure, each ending the run reads
/// as a cut does.
fn indexed_window_runs(
    client: &RuntimeClient,
    asked: &QueryRunsRequest,
    first: QueryRunsPage,
    task_id: Option<TaskId>,
    budget: &Budget<'_>,
    status: &mut Option<RuntimeControlPlaneStatus>,
    unfinished: &mut Unfinished,
) -> Result<WindowReads, Failure> {
    let mut reads = WindowReads {
        recent: Vec::new(),
        grouped: Vec::new(),
    };
    let mut page = first;
    // Whether the one status read for the groups' names was made (or not wanted).
    let mut named = status.is_some();
    loop {
        let more = page.next.is_some();
        let count = page.rows.len();
        for (index, row) in page.rows.iter().enumerate() {
            let run = ContainedRunStatus::from(row.status.clone());
            if reads.recent.len() < RECENT_RUNS {
                reads.recent.push(run.clone());
            }
            let grouped_wanted = FAILED_OR_OPEN.contains(&run.state)
                && task_id.is_none_or(|id| run.task_id == Some(id));
            if !grouped_wanted {
                continue;
            }
            // `runs` is complete once its 10 runs are found or no run follows this one.
            let recent_open = reads.recent.len() < RECENT_RUNS && (index + 1 < count || more);
            if !named {
                named = true;
                if budget.spent() {
                    unfinished.cut_runs(recent_open);
                    return Ok(reads);
                }
                // A failed status read leaves the groups naming instances by instance_id.
                match client.status() {
                    Ok(read) => *status = Some(read),
                    Err(error) => unfinished.failed(&[Section::RunsGrouped], error),
                }
            }
            match indexed_grouped_run(client, row, &run, budget) {
                Ok(Some(grouped)) => reads.grouped.push(grouped),
                Ok(None) => {
                    unfinished.cut_runs(recent_open);
                    return Ok(reads);
                }
                Err(failure) => {
                    let sections: &[Section] = if recent_open {
                        &[Section::Runs, Section::RunsGrouped]
                    } else {
                        &[Section::RunsGrouped]
                    };
                    unfinished.failure(sections, failure)?;
                    return Ok(reads);
                }
            }
        }
        let Some(next) = page.next else {
            return Ok(reads);
        };
        let recent_open = reads.recent.len() < RECENT_RUNS;
        if budget.spent() {
            unfinished.cut_runs(recent_open);
            return Ok(reads);
        }
        let sections: &[Section] = if recent_open {
            &[Section::Runs, Section::RunsGrouped]
        } else {
            &[Section::RunsGrouped]
        };
        page = match run_index::later_page(
            client,
            QueryRunsRequest {
                cursor: Some(next),
                ..asked.clone()
            },
        ) {
            Ok(page) => page,
            Err(Later::Runtime(error)) => {
                unfinished.failed(sections, error);
                return Ok(reads);
            }
            Err(Later::CoverageChanged(refusal)) => {
                unfinished.refused(sections, refusal);
                return Ok(reads);
            }
        };
    }
}

/// #422 QR-2b: the window's runs, on `instance_id` or on every instance, listed once for both
/// `runs` and `runs_grouped` (runtime-client `list_window_runs`) and examined newest first. A
/// run is read only when a section needs it:
/// - a run the listing shows settled (its one terminal `task.completed` or `task.cancelled`)
///   and begun in the window (its main admission there) is never read: it can be neither failed
///   nor open, so `runs_grouped` does not keep it, and it takes its place among the 10 most
///   recent from the listing (a run whose entry check began before the window's start and whose
///   admission falls in it is counted in it, `WindowRun::opened_in_window`; it is never shown);
/// - any other run is read (its brief status, at the listing's snapshot) while the 10 most
///   recent are not all found, and after that only when `runs_grouped` can keep it (its task is
///   `task_id`'s, when one is given);
/// - of a failed or open run `runs_grouped` keeps, the dispatch intent page is read only when
///   it is scheduled (`catalog_task_id`), and its terminal record only when its code is a
///   relayed spelling the catalog does not register.
///
/// The groups name their instances by alias: when no status was read for the instance and the
/// listing holds a run that is not settled, one status read follows the listing. Every read
/// starts only before the deadline; a listing the deadline cut leaves both sections unread (a
/// partial listing may miss a newer run), a later cut leaves `runs_grouped` incomplete, and
/// `runs` too until its 10 runs are found. A failed read ends the run reads as a cut does,
/// with its failure as the warning. Workflow #468 S5: the way of a window the run index does not
/// cover ([`window_runs`]).
fn listed_window_runs(
    client: &RuntimeClient,
    instance_id: Option<InstanceId>,
    since_unix_ms: u64,
    task_id: Option<TaskId>,
    budget: &Budget<'_>,
    status: &mut Option<RuntimeControlPlaneStatus>,
    unfinished: &mut Unfinished,
) -> Result<WindowReads, Failure> {
    let mut reads = WindowReads {
        recent: Vec::new(),
        grouped: Vec::new(),
    };
    if budget.spent() {
        unfinished.cut_runs(true);
        return Ok(reads);
    }
    let listing = match client.list_window_runs(instance_id, since_unix_ms, budget.until()) {
        Ok(listing) => listing,
        Err(error) => {
            unfinished.failed(&[Section::Runs, Section::RunsGrouped], error);
            return Ok(reads);
        }
    };
    if !listing.complete {
        unfinished.cut_runs(true);
        return Ok(reads);
    }
    if status.is_none() && listing.runs.iter().any(|run| run.settled.is_none()) {
        if budget.spent() {
            unfinished.cut_runs(true);
            return Ok(reads);
        }
        // A failed status read leaves the groups naming instances by instance_id.
        match client.status() {
            Ok(read) => *status = Some(read),
            Err(error) => unfinished.failed(&[Section::RunsGrouped], error),
        }
    }
    let snapshot = listing.snapshot_ledger_position;
    let mut recent_found = 0_usize;
    for (index, run) in listing.runs.iter().enumerate() {
        let recent_wanted = recent_found < RECENT_RUNS;
        if run.settled.is_some() && run.opened_in_window {
            recent_found += usize::from(recent_wanted);
            continue;
        }
        let grouped_wanted =
            run.settled.is_none() && task_id.is_none_or(|id| run.identity.task_id == id);
        if !recent_wanted && !grouped_wanted {
            continue;
        }
        // `runs` is unfinished when the run reads end before its 10 runs are found.
        if budget.spent() {
            unfinished.cut_runs(recent_wanted);
            break;
        }
        let read = match client.window_run_status(run, snapshot, budget.until()) {
            Ok(Some(read)) => read,
            Ok(None) => {
                unfinished.cut_runs(recent_wanted);
                break;
            }
            Err(error) => {
                let sections: &[Section] = if recent_wanted {
                    &[Section::Runs, Section::RunsGrouped]
                } else {
                    &[Section::RunsGrouped]
                };
                unfinished.failed(sections, error);
                break;
            }
        };
        // A run first recorded before the window is not one of its runs.
        if !read
            .first_fact_unix_ms
            .is_some_and(|first| first >= since_unix_ms)
        {
            continue;
        }
        if recent_wanted {
            recent_found += 1;
            reads.recent.push(read.status.clone());
        }
        if !grouped_wanted || !FAILED_OR_OPEN.contains(&read.status.state) {
            continue;
        }
        // `runs` is complete once its 10 runs are found or no run follows this one.
        let recent_open = recent_found < RECENT_RUNS && index + 1 < listing.runs.len();
        match grouped_run(client, run, &read.status, snapshot, budget) {
            Ok(Some(grouped)) => reads.grouped.push(grouped),
            Ok(None) => {
                unfinished.cut_runs(recent_open);
                break;
            }
            Err(failure) => {
                let sections: &[Section] = if recent_open {
                    &[Section::Runs, Section::RunsGrouped]
                } else {
                    &[Section::RunsGrouped]
                };
                unfinished.failure(sections, failure)?;
                break;
            }
        }
    }
    Ok(reads)
}

/// One failed or open run as `runs_grouped` keeps it: the policy task of a scheduled run from
/// its dispatch intent, and its failure code, a relayed spelling the catalog does not register
/// read back from its terminal record; `None` when the deadline came before one of those reads
/// or (P32 A-1) ended the dispatch intent read.
fn grouped_run(
    client: &RuntimeClient,
    run: &WindowRun,
    status: &ContainedRunStatus,
    snapshot: u64,
    budget: &Budget<'_>,
) -> Result<Option<GroupedRun>, Failure> {
    let catalog_task_id = match status.dispatch {
        RunDispatch::Scheduled => {
            if budget.spent() {
                return Ok(None);
            }
            // P32 A-1: an intent read the deadline ended leaves the run unread, as a cut does.
            let Some(catalog_task_id) = client
                .window_run_catalog_task_id(run, snapshot, budget.until())
                .map_err(Failure::Runtime)?
            else {
                return Ok(None);
            };
            catalog_task_id
        }
        _ => None,
    };
    let Some(failure_code) = group_failure_code(client, status, budget)? else {
        return Ok(None);
    };
    Ok(Some(GroupedRun {
        catalog_task_id,
        failure_code,
        final_page: status
            .terminal
            .as_ref()
            .and_then(|terminal| terminal.final_page.clone()),
        sequence: run.order_sequence,
        request_id: status.request_id,
        instance: status.instance_id,
    }))
}

/// Workflow #468 S5: one failed or open run of the run index as `runs_grouped` keeps it, as
/// [`grouped_run`] keeps a listed one: the policy task its row carries (a run dispatched by hand
/// has none), and its failure code as [`group_failure_code`] gives it; `None` when the deadline
/// came before that code's read.
fn indexed_grouped_run(
    client: &RuntimeClient,
    row: &QueryRunsRow,
    status: &ContainedRunStatus,
    budget: &Budget<'_>,
) -> Result<Option<GroupedRun>, Failure> {
    let Some(failure_code) = group_failure_code(client, status, budget)? else {
        return Ok(None);
    };
    Ok(Some(GroupedRun {
        catalog_task_id: row.catalog_task_id.clone(),
        failure_code,
        final_page: status
            .terminal
            .as_ref()
            .and_then(|terminal| terminal.final_page.clone()),
        sequence: row.order_sequence,
        request_id: status.request_id,
        instance: status.instance_id,
    }))
}

/// The failure code a failed or open run is grouped by: its terminal's code, a relayed spelling
/// the catalog does not register read back from its terminal record; none without a terminal code.
/// `None` when the deadline came before that read.
fn group_failure_code(
    client: &RuntimeClient,
    status: &ContainedRunStatus,
    budget: &Budget<'_>,
) -> Result<Option<Option<CodeStr>>, Failure> {
    let terminal = status.terminal.as_ref();
    Ok(Some(
        match terminal.and_then(|terminal| terminal.failure_code.as_ref()) {
            Some(code) if code.as_str() == ContractCode::OutcomeRelayUnregistered.as_str() => {
                if budget.spent() {
                    return Ok(None);
                }
                let sequence = terminal.map_or(0, |terminal| terminal.sequence);
                Some(relayed_failure_code(client, status.request_id, sequence)?)
            }
            Some(code) => Some(code.clone()),
            None => None,
        },
    ))
}

/// One failed or open run of `runs_grouped`.
struct GroupedRun {
    /// The policy task a scheduled run was dispatched for; a manual run has none.
    catalog_task_id: Option<String>,
    failure_code: Option<CodeStr>,
    final_page: Option<String>,
    /// Its order in the run list: its first listing fact in the window.
    sequence: u64,
    request_id: Option<RequestId>,
    instance: Option<InstanceId>,
}

/// The failure code of a failed run whose terminal relayed a spelling the catalog does not
/// register (`outcome_relay_unregistered`): that spelling, read back from the terminal record at
/// `sequence` (A3 ruling 7, `scheduled_failure_code_str`), so that distinct failures stay distinct
/// groups, as they stay distinct failure identities for the policy. The registered code when the
/// record keeps no spelling. The page's one row is all it reads, so it asks for no run recovery
/// (#422 QR-2b).
fn relayed_failure_code(
    client: &RuntimeClient,
    request_id: Option<RequestId>,
    sequence: u64,
) -> Result<CodeStr, Failure> {
    let query = EventQuery {
        from_sequence: Some(sequence),
        to_sequence: Some(sequence),
        request_id,
        ..EventQuery::default()
    };
    let page_request = RuntimeEventQueryPageRequest::new(1, None)
        .map_err(|error| Failure::QueryInvalid(error.code()))?
        .without_run_recovery();
    let page = client
        .query_event_page(query, events::PROFILE, page_request)
        .map_err(Failure::Runtime)?;
    Ok(page
        .events()
        .first()
        .and_then(|event| full_payload(event)?.outcome())
        .map_or_else(
            || CodeStr::from(ContractCode::OutcomeRelayUnregistered.code()),
            scheduled_failure_code_str,
        ))
}

/// `runs_grouped`: the runs grouped by (policy task, failure code, final page), each group
/// `{catalog_task_id?, failure_code?, final_page?, count, first_seq, last_seq,
/// latest_request_id, instances}`, the most frequent first (the most recent first among equals),
/// so that an output budget cuts the rarest first. `instances` names each run's instance by the
/// alias `status` gives it, else by its instance_id.
fn group_runs(runs: &[GroupedRun], status: Option<&RuntimeControlPlaneStatus>) -> Vec<Value> {
    struct Group {
        count: u64,
        first_seq: u64,
        last_seq: u64,
        latest_request_id: Option<RequestId>,
        instances: BTreeSet<InstanceId>,
    }
    let mut groups: BTreeMap<_, Group> = BTreeMap::new();
    for run in runs {
        let group = groups
            .entry((
                run.catalog_task_id.as_deref(),
                run.failure_code.as_ref().map(CodeStr::as_str),
                run.final_page.as_deref(),
            ))
            .or_insert(Group {
                count: 0,
                first_seq: run.sequence,
                last_seq: run.sequence,
                latest_request_id: run.request_id,
                instances: BTreeSet::new(),
            });
        group.count += 1;
        group.first_seq = group.first_seq.min(run.sequence);
        if run.sequence >= group.last_seq {
            group.last_seq = run.sequence;
            group.latest_request_id = run.request_id;
        }
        if let Some(instance_id) = run.instance {
            group.instances.insert(instance_id);
        }
    }
    let name = |instance_id: InstanceId| -> String {
        status
            .and_then(|status| {
                status
                    .instances()
                    .iter()
                    .find(|instance| instance.instance_id() == instance_id)
            })
            .map_or_else(
                || json!(instance_id).as_str().unwrap_or_default().to_owned(),
                |instance| instance.instance_alias().to_owned(),
            )
    };
    let mut rows = groups
        .into_iter()
        .map(|((catalog_task_id, failure_code, final_page), group)| {
            let mut row = Map::new();
            if let Some(catalog_task_id) = catalog_task_id {
                row.insert("catalog_task_id".to_owned(), json!(catalog_task_id));
            }
            if let Some(failure_code) = failure_code {
                row.insert("failure_code".to_owned(), json!(failure_code));
            }
            if let Some(final_page) = final_page {
                row.insert("final_page".to_owned(), json!(final_page));
            }
            row.insert("count".to_owned(), json!(group.count));
            row.insert("first_seq".to_owned(), json!(group.first_seq));
            row.insert("last_seq".to_owned(), json!(group.last_seq));
            row.insert(
                "latest_request_id".to_owned(),
                json!(group.latest_request_id),
            );
            let instances = group
                .instances
                .iter()
                .map(|instance_id| name(*instance_id))
                .collect::<BTreeSet<_>>();
            row.insert("instances".to_owned(), json!(instances));
            (group.count, group.last_seq, Value::Object(row))
        })
        .collect::<Vec<_>>();
    order_groups(&mut rows);
    rows.into_iter().map(|(_, _, row)| row).collect()
}

/// The most frequent group first and, among equals, the most recent; an output budget cuts
/// from the end.
fn order_groups(rows: &mut [(u64, u64, Value)]) {
    rows.sort_by(|left, right| right.0.cmp(&left.0).then(right.1.cmp(&left.1)));
}

/// One record of `failures_grouped`: its type, the policy task it names and its code.
struct FailureRecord {
    event_type: String,
    catalog_task_id: Option<String>,
    code: CodeStr,
    sequence: u64,
}

/// What a record of one of the three kinds says for `failures_grouped`; `None` for a policy
/// execution that did not pause its task and for any other record. Each kind's code is read by
/// its own function, from the fields ledger revision 3 gives that kind.
fn failure_record(event: &ProjectedEvent) -> Option<FailureRecord> {
    let (catalog_task_id, code) = match full_payload(event)? {
        EventPayload::Runtime(RuntimePayload::Failed(failed)) => {
            (None, runtime_failed_code(failed))
        }
        EventPayload::Command(CommandPayload::Rejected(rejected)) => {
            (None, command_rejected_code(rejected))
        }
        EventPayload::Policy(PolicyPayload::ExecutionRecorded(execution)) => {
            let (catalog_task_id, code) = paused_task(execution)?;
            (Some(catalog_task_id), code)
        }
        _ => return None,
    };
    Some(FailureRecord {
        event_type: json!(event.event_type).as_str()?.to_owned(),
        catalog_task_id,
        code,
        sequence: event.sequence,
    })
}

/// `runtime.failed`: the Runtime's own failure, coded by the record's outcome (ledger revision
/// 3); an unregistered relayed spelling is read back from it, as the policy reads a run's
/// (A3 ruling 7, `scheduled_failure_code_str`).
fn runtime_failed_code(failed: &DiagnosticOutcomePayload) -> CodeStr {
    scheduled_failure_code_str(failed.outcome())
}

/// `command.rejected`: a refused request, coded by the record's outcome as `runtime.failed` is.
fn command_rejected_code(rejected: &DiagnosticOutcomePayload) -> CodeStr {
    scheduled_failure_code_str(rejected.outcome())
}

/// `policy.execution_recorded` of a run that paused its task (disposition `paused_task`): the
/// policy task id and the failure code the policy recorded (its failure `outcome`'s code, an
/// unregistered relayed spelling read back from its `raw_code`: `scheduled_failure_code_str`).
/// `None` for any other execution.
fn paused_task(execution: &PolicyExecutionPayload) -> Option<(String, CodeStr)> {
    match execution.policy_result() {
        PolicyExecutionOutcome::Failed { failure }
            if failure.disposition == PolicyFailureDisposition::PausedTask =>
        {
            Some((
                execution.task_id().to_owned(),
                scheduled_failure_code_str(&failure.outcome),
            ))
        }
        _ => None,
    }
}

/// Whether a policy execution belongs to the diagnosed instance: by its links, or, for an
/// execution the policy recorded without run links (one it settled at a later start), by the
/// instance its record names.
fn policy_execution_on(event: &ProjectedEvent, instance_id: InstanceId, alias: &str) -> bool {
    if let Some(linked) = event.links.instance_id() {
        return *linked == instance_id;
    }
    let Some(EventPayload::Policy(PolicyPayload::ExecutionRecorded(execution))) =
        full_payload(event)
    else {
        return false;
    };
    execution.instance_id() == alias || json!(instance_id).as_str() == Some(execution.instance_id())
}

/// The records of the three kinds in the window, on `instance_id` or on every instance and of
/// `task_id` when one is given, each type read page by page until its last page. #422 QR-2b: a
/// page starts only before the deadline; a deadline that came first, or a failed page, leaves
/// `failures_grouped` incomplete with what was read.
fn failure_records(
    client: &RuntimeClient,
    since_unix_ms: u64,
    instance_id: Option<InstanceId>,
    alias: Option<&str>,
    task_id: Option<TaskId>,
    budget: &Budget<'_>,
    unfinished: &mut Unfinished,
) -> Result<Vec<FailureRecord>, Failure> {
    let mut records = Vec::new();
    for event_type in FAILURE_EVENT_TYPES {
        // A policy execution settled without run links names its instance only in its record,
        // so that type is read on every instance and kept here.
        let policy = event_type == EventType::PolicyExecutionRecorded;
        let query = EventQuery {
            event_type: Some(event_type),
            from_timestamp_unix_ms: Some(since_unix_ms),
            instance_id: instance_id.filter(|_| !policy),
            task_id,
            ..EventQuery::default()
        };
        let read = read_pages(client, query, budget, |event| {
            let on_instance = match (policy, instance_id) {
                (true, Some(instance_id)) => {
                    policy_execution_on(event, instance_id, alias.unwrap_or_default())
                }
                _ => true,
            };
            if on_instance && let Some(record) = failure_record(event) {
                records.push(record);
            }
        });
        match read {
            Ok(true) => {}
            Ok(false) => {
                unfinished.cut(Section::FailuresGrouped);
                break;
            }
            Err(failure) => {
                unfinished.failure(&[Section::FailuresGrouped], failure)?;
                break;
            }
        }
    }
    Ok(records)
}

/// Every event `query` matches, oldest first, page by page up to the ledger position of its
/// first page; false when the deadline came before the last page. The rows are all it reads,
/// so its pages ask for no run recovery (#422 QR-2b).
fn read_pages(
    client: &RuntimeClient,
    query: EventQuery,
    budget: &Budget<'_>,
    mut each: impl FnMut(&ProjectedEvent),
) -> Result<bool, Failure> {
    let mut next = query;
    loop {
        if budget.spent() {
            return Ok(false);
        }
        let page_request = RuntimeEventQueryPageRequest::new(MAX_RUNTIME_EVENT_QUERY_EVENTS, None)
            .map_err(|error| Failure::QueryInvalid(error.code()))?
            .without_run_recovery();
        let page = client
            .query_event_page(next.clone(), events::PROFILE, page_request)
            .map_err(Failure::Runtime)?;
        for event in page.events() {
            each(event);
        }
        // Where the next page starts: after the last row, or (#411 A51) after the position a
        // read the Runtime's budget cut reached, which may hold no row.
        match page.next_cursor().map(|cursor| cursor.after_sequence()) {
            Some(last) if page.has_more() => {
                next = EventQuery {
                    from_sequence: Some(last + 1),
                    to_sequence: Some(next.to_sequence.unwrap_or(page.snapshot_ledger_position())),
                    ..next
                };
            }
            _ => return Ok(true),
        }
    }
}

/// `failures_grouped`: the records grouped by (type, policy task, code), each group `{type,
/// catalog_task_id?, code, count, first_seq, last_seq}`, the most frequent first (the most
/// recent first among equals).
fn group_failures(records: &[FailureRecord]) -> Vec<Value> {
    let mut groups: BTreeMap<_, (u64, u64, u64)> = BTreeMap::new();
    for record in records {
        let (count, first, last) = groups
            .entry((
                record.event_type.as_str(),
                record.catalog_task_id.as_deref(),
                record.code.as_str(),
            ))
            .or_insert((0, record.sequence, record.sequence));
        *count += 1;
        *first = (*first).min(record.sequence);
        *last = (*last).max(record.sequence);
    }
    let mut rows = groups
        .into_iter()
        .map(
            |((event_type, catalog_task_id, code), (count, first_seq, last_seq))| {
                let mut row = Map::new();
                row.insert("type".to_owned(), json!(event_type));
                if let Some(catalog_task_id) = catalog_task_id {
                    row.insert("catalog_task_id".to_owned(), json!(catalog_task_id));
                }
                row.insert("code".to_owned(), json!(code));
                row.insert("count".to_owned(), json!(count));
                row.insert("first_seq".to_owned(), json!(first_seq));
                row.insert("last_seq".to_owned(), json!(last_seq));
                (count, last_seq, Value::Object(row))
            },
        )
        .collect::<Vec<_>>();
    order_groups(&mut rows);
    rows.into_iter().map(|(_, _, row)| row).collect()
}

fn full_payload(event: &ProjectedEvent) -> Option<&EventPayload> {
    match &event.payload {
        ProjectionPayload::Full(payload) => Some(payload.as_ref()),
        _ => None,
    }
}

/// A diagnosis's parts, each list whole; `render` keeps the first `Kept` of each.
pub struct Diagnosis {
    /// `{alias, instance_id}` of the diagnosed instance; null when every instance is.
    pub instance: Value,
    pub since: u64,
    pub incomplete: bool,
    /// #422 QR-2b: the sections whose reads did not finish, each rendered
    /// `<section>_incomplete: true` beside the diagnosis's `incomplete`.
    pub incomplete_sections: Vec<Section>,
    pub runs: Vec<Value>,
    pub errors: Vec<Value>,
    pub error_sequences: Vec<u64>,
    pub errors_more: bool,
    pub errors_next: Option<RuntimeEventQueryCursor>,
    pub snapshot: u64,
    pub continuable: bool,
    pub repeating: Vec<Value>,
    /// Since 0.12.205: the report's rows where it read its lists of pauses, else a row of each pause
    /// the running Runtime holds.
    pub suspended: Vec<Value>,
    /// Since 0.12.205: how many pauses the Runtime holds, when the rows are its own and it listed
    /// fewer (its bound).
    pub suspended_total: Option<u32>,
    /// Since 0.12.205: `None` with a whole report; else the lists of this diagnosis it left out,
    /// rendered `suspended_detail_incomplete: true` and `suspended_detail_missing`. It leaves the
    /// diagnosis complete.
    pub missing_lists: Option<Vec<&'static str>>,
    /// Workflow #386 SR-3: the report's suspended task packages that defer the instance's pairs
    /// (every one without an instance).
    pub packs: Vec<Value>,
    /// Workflow #411 B15 R7: the report's stopped remedy rounds of the instance (every one
    /// without an instance).
    pub remedies: Vec<Value>,
    /// Workflow #386 SR-2b-2: the report's owed reruns of the instance (every one without an
    /// instance).
    pub reruns: Vec<Value>,
    /// Workflow #438 HELD-1: the report's held records of the instance, still open or ended
    /// within 48 h (every one without an instance).
    pub held: Vec<Value>,
    pub lift: Vec<Value>,
    pub report_warnings: Vec<Value>,
    /// The report status's data members: `{status, …}`.
    pub report_status: Value,
    /// The outcome of a report that is unavailable or failed (Workflow #378 A5), rendered into
    /// the status as `outcome` in the frontend's detail.
    pub report_outcome: Option<Outcome>,
    /// At most 10 clock-slot rows (#372 K3), refused and superseded first, then deferred and
    /// expired, then owed (#372 K4).
    pub clock_slots: Vec<Value>,
    /// The clock-slot rows in the window, kept or not.
    pub clock_slots_total: usize,
    /// Workflow #389 MCP-7: the failed and open runs grouped, the most frequent first.
    pub runs_grouped: Vec<Value>,
    /// Workflow #389 MCP-7: the non-run failures grouped, the most frequent first.
    pub failures_grouped: Vec<Value>,
    /// Workflow #386 SR-6b, MCP-19b: the deferred rows of the latest policy evaluation, at most
    /// the configured bound per instance, and how many there are; `None` when they could not be
    /// read (`warnings` says why).
    pub not_run: Option<NotRun>,
    /// Workflow #386 SR-6b, MCP-19b: the parts that could not be read, reported beside the
    /// diagnosis, which is then incomplete.
    pub warnings: Vec<Warning>,
}

/// How many of each list a rendering keeps.
#[derive(Clone, Copy)]
pub struct Kept {
    pub runs: usize,
    pub errors: usize,
    pub repeating: usize,
    pub suspended: usize,
    pub packs: usize,
    pub remedies: usize,
    /// Workflow #386 SR-2b-2.
    pub reruns: usize,
    /// Workflow #438 HELD-1.
    pub held: usize,
    pub lift: usize,
    pub report_warnings: usize,
    pub clock_slots: usize,
    pub runs_grouped: usize,
    pub failures_grouped: usize,
    /// Workflow #386 SR-6b, MCP-19b.
    pub not_run: usize,
}

impl Kept {
    /// Workflow #434 LAB-5D (moved unchanged from MCP's `ac_diagnose`): keeps one row fewer, of
    /// the first list in the cut order that still has one; `false` when nothing is left to cut.
    fn cut_one(&mut self) -> bool {
        // Workflow #389 MCP-7 (command table §4.8): the groups go first, the fewest-count groups
        // of each list first (each list is ordered by count, the most frequent first):
        // failures_grouped, then runs_grouped. Then the clock-slot rows, from the end of their
        // list (the owed rows, then the deferred and expired ones, then the refused and
        // superseded ones, each oldest first): the full list stays in actingd suspended and
        // clock_slots_total points there (#372 K3, K4). Then the held records, from the end of
        // their list, the oldest first (Workflow #438 HELD-1: the whole list stays in actingd
        // suspended, and the records in ac_events' errors view). Then the deferred rows of the
        // latest evaluation, from the end of their list (Workflow #386 SR-6b, MCP-19b: ac_schedule
        // answers them all). Then what another tool can read again: the errors page (ac_events),
        // then the runs, oldest first (ac_get_run / ac_events). The other rows of the actingd
        // suspended report have no other MCP route, so they go last: repeating, lift, suspended,
        // the suspended task packages (Workflow #386 SR-3), the stopped remedy rounds (Workflow
        // #411 B15 R7), then the report's warnings.
        if self.failures_grouped > 0 {
            self.failures_grouped -= 1;
        } else if self.runs_grouped > 0 {
            self.runs_grouped -= 1;
        } else if self.clock_slots > 0 {
            self.clock_slots -= 1;
        } else if self.held > 0 {
            self.held -= 1;
        } else if self.not_run > 0 {
            self.not_run -= 1;
        } else if self.errors > 0 {
            self.errors -= 1;
        } else if self.runs > 0 {
            self.runs -= 1;
        } else if self.repeating > 0 {
            self.repeating -= 1;
        } else if self.lift > 0 {
            self.lift -= 1;
        } else if self.suspended > 0 {
            self.suspended -= 1;
        } else if self.packs > 0 {
            self.packs -= 1;
        } else if self.remedies > 0 {
            self.remedies -= 1;
        } else if self.reruns > 0 {
            self.reruns -= 1;
        } else if self.report_warnings > 0 {
            self.report_warnings -= 1;
        } else {
            // Nothing left to cut.
            return false;
        }
        true
    }
}

impl Diagnosis {
    /// Every list whole.
    pub fn kept_all(&self) -> Kept {
        Kept {
            runs: self.runs.len(),
            errors: self.errors.len(),
            repeating: self.repeating.len(),
            suspended: self.suspended.len(),
            packs: self.packs.len(),
            remedies: self.remedies.len(),
            reruns: self.reruns.len(),
            held: self.held.len(),
            lift: self.lift.len(),
            report_warnings: self.report_warnings.len(),
            clock_slots: self.clock_slots.len(),
            runs_grouped: self.runs_grouped.len(),
            failures_grouped: self.failures_grouped.len(),
            not_run: self
                .not_run
                .as_ref()
                .map_or(0, |not_run| not_run.rows.len()),
        }
    }

    /// The result with the first `kept` of each list and `errors_page` as the errors page;
    /// each list cut short is marked `<list>_truncated`. `envelope` renders the report status's
    /// outcome as the frontend writes outcomes (its detail).
    pub fn render(
        &self,
        kept: &Kept,
        errors_page: Value,
        envelope: &dyn Fn(&Outcome) -> Value,
    ) -> Value {
        let mut result = Map::new();
        if !self.instance.is_null() {
            result.insert("instance".to_owned(), self.instance.clone());
        }
        result.insert("window".to_owned(), json!({"since_unix_ms": self.since}));
        list_into(&mut result, "runs", &self.runs, kept.runs);
        result.insert("errors_page".to_owned(), errors_page);
        list_into(&mut result, "suspended", &self.suspended, kept.suspended);
        if let Some(total) = self.suspended_total {
            result.insert("suspended_total".to_owned(), json!(total));
        }
        list_into(&mut result, "packs", &self.packs, kept.packs);
        list_into(&mut result, "remedies", &self.remedies, kept.remedies);
        list_into(&mut result, "reruns", &self.reruns, kept.reruns);
        list_into(&mut result, "lift", &self.lift, kept.lift);
        list_into(&mut result, "repeating", &self.repeating, kept.repeating);
        list_into(
            &mut result,
            "report_warnings",
            &self.report_warnings,
            kept.report_warnings,
        );
        list_into(
            &mut result,
            "clock_slots",
            &self.clock_slots,
            kept.clock_slots,
        );
        if kept.clock_slots < self.clock_slots_total {
            result.insert(
                "clock_slots_total".to_owned(),
                json!(self.clock_slots_total),
            );
        }
        // Workflow #438 HELD-1: the instance's held records, after the clock slots.
        list_into(&mut result, "held", &self.held, kept.held);
        // Workflow #386 SR-6b, MCP-19b: absent when the rows could not be read.
        if let Some(not_run) = &self.not_run {
            list_into(&mut result, "not_run", &not_run.rows, kept.not_run);
            if kept.not_run < not_run.total {
                result.insert("not_run_total".to_owned(), json!(not_run.total));
            }
        }
        let mut report_status = self.report_status.clone();
        if let (Some(outcome), Value::Object(status)) = (&self.report_outcome, &mut report_status) {
            status.insert("outcome".to_owned(), envelope(outcome));
        }
        result.insert("suspended_report".to_owned(), report_status);
        // Since 0.12.205: what the report left out, named; never cut, and no reason for
        // `incomplete`.
        if let Some(missing) = &self.missing_lists {
            result.insert("suspended_detail_incomplete".to_owned(), json!(true));
            result.insert("suspended_detail_missing".to_owned(), json!(missing));
        }
        list_into(
            &mut result,
            "runs_grouped",
            &self.runs_grouped,
            kept.runs_grouped,
        );
        list_into(
            &mut result,
            "failures_grouped",
            &self.failures_grouped,
            kept.failures_grouped,
        );
        // #422 QR-2b: each section whose reads did not finish, named; never cut.
        for section in &self.incomplete_sections {
            result.insert(format!("{}_incomplete", section.name()), json!(true));
        }
        // Workflow #386 SR-6b, MCP-19b: a part that could not be read leaves the diagnosis
        // incomplete too.
        if self.incomplete || !self.warnings.is_empty() {
            result.insert("incomplete".to_owned(), json!(true));
        }
        Value::Object(result)
    }

    /// Workflow #434 LAB-5D (moved unchanged from MCP's `ac_diagnose`): the diagnosis rendered
    /// within `budget`. Without one, every list whole, as the CLI prints it. With one, rendered
    /// with every list whole, then cut one row at a time in the order of [`Kept::cut_one`] until
    /// the budget takes it; each list cut short is marked `<list>_truncated` ([`Self::render`]).
    /// An answer that still does not fit when nothing is left to cut is given as it is, for the
    /// caller to refuse. `errors_page` renders the errors page with its first `kept` rows, its
    /// cursor bound as the caller binds it to its connection ([`Self::errors_page`] with the
    /// caller's [`CursorBinding`]); `envelope` is [`Self::render`]'s.
    pub fn within_budget<E>(
        &self,
        budget: Option<&budget::Budget<'_>>,
        errors_page: &dyn Fn(usize) -> Result<Value, E>,
        envelope: &dyn Fn(&Outcome) -> Value,
    ) -> Result<Value, E> {
        let mut kept = self.kept_all();
        loop {
            let result = self.render(&kept, errors_page(kept.errors)?, envelope);
            if budget::fits(budget, &result) || !kept.cut_one() {
                return Ok(result);
            }
        }
    }

    /// The errors page with its first `kept` rows, oldest first. Without a task_id filter its
    /// next_cursor continues it in `events` / `ac_events` with view errors, the same instance
    /// and the same since_unix_ms, on the connection `binding` names.
    pub fn errors_page(
        &self,
        query: &EventQuery,
        binding: CursorBinding,
        kept: usize,
    ) -> Result<Value, Failure> {
        let truncated = kept < self.errors.len();
        let next = if truncated {
            match kept.checked_sub(1).map(|last| self.error_sequences[last]) {
                Some(after) => Some(
                    RuntimeEventQueryCursor::new(self.snapshot, after, query, events::PROFILE)
                        .map_err(|error| {
                            Failure::CursorEncode(
                                Outcome::new(ActingctlCode::CursorEncodeFailed)
                                    .caused_by(Outcome::new(error.code())),
                            )
                        })?,
                ),
                None => None,
            }
        } else {
            self.errors_next.clone()
        };
        let mut page = Map::new();
        page.insert(
            "events".to_owned(),
            Value::Array(self.errors[..kept].to_vec()),
        );
        page.insert("more".to_owned(), json!(truncated || self.errors_more));
        if truncated {
            page.insert("truncated".to_owned(), json!(true));
        }
        if let Some(cursor) = next.filter(|_| self.continuable) {
            let token = binding
                .encode(&cursor)
                .map_err(|error| Failure::CursorEncode(error.outcome()))?;
            page.insert("next_cursor".to_owned(), json!(token));
        }
        page.insert("snapshot_ledger_position".to_owned(), json!(self.snapshot));
        Ok(Value::Object(page))
    }
}

/// `name` with the first `kept` items, and `<name>_truncated` when items were cut.
fn list_into(result: &mut Map<String, Value>, name: &str, items: &[Value], kept: usize) {
    result.insert(name.to_owned(), Value::Array(items[..kept].to_vec()));
    if kept < items.len() {
        result.insert(format!("{name}_truncated"), json!(true));
    }
}

/// The report's rows for the diagnosed instance (every row without one), its report-level
/// warnings, and its own status: the status's data members, and the outcome of a report that is
/// unavailable or failed.
struct SuspensionRows {
    /// Since 0.12.205: `None` for a whole report; else the lists of a diagnosis it left out
    /// ([`missing_lists`]; every one of [`REPORT_LISTS`] without a report).
    missing: Option<Vec<&'static str>>,
    /// Since 0.12.205: whether the report read both lists a pause is in, `suspended` and `lifted`
    /// ([`pauses_read`]).
    pauses_read: bool,
    suspended: Vec<Value>,
    packs: Vec<Value>,
    remedies: Vec<Value>,
    reruns: Vec<Value>,
    /// Workflow #438 HELD-1.
    held: Vec<Value>,
    lift: Vec<Value>,
    repeating: Vec<Value>,
    warnings: Vec<Value>,
    status: Value,
    outcome: Option<Outcome>,
    clock_slots: Vec<Value>,
    clock_slots_total: usize,
}

impl SuspensionRows {
    /// No rows: a report that is `unavailable` (actingd suspended gave none) or `failed` (it gave
    /// a failure report, or no JSON), with the data members of `status` and its outcome.
    fn without_rows(status: Map<String, Value>, outcome: Outcome) -> Self {
        Self {
            missing: Some(REPORT_LISTS.iter().map(|(name, _)| *name).collect()),
            pauses_read: false,
            suspended: Vec::new(),
            packs: Vec::new(),
            remedies: Vec::new(),
            reruns: Vec::new(),
            held: Vec::new(),
            lift: Vec::new(),
            repeating: Vec::new(),
            warnings: Vec::new(),
            status: Value::Object(status),
            outcome: Some(outcome),
            clock_slots: Vec::new(),
            clock_slots_total: 0,
        }
    }
}

/// Whether the report's ledger read ran out of its deadline (RL-1c fix 1, #411 H1: the warning
/// `ledger_read_incomplete`).
fn read_cut(document: &Value) -> bool {
    document
        .get("warnings")
        .and_then(Value::as_array)
        .is_some_and(|warnings| {
            warnings
                .iter()
                .any(|warning| warning == "ledger_read_incomplete")
        })
}

/// Since 0.12.205: whether the report holds its list `member` and read it to its end. A list it did
/// not finish is `null` or absent, and `[]` says that it read it and there is none; but where the
/// read stopped before the records were read (`through_sequence` `null`) it read no list, though
/// each is there, empty.
fn list_read(document: &Value, member: &str) -> bool {
    let nothing_read =
        read_cut(document) && document.get("through_sequence").is_none_or(Value::is_null);
    !nothing_read && document.get(member).is_some_and(Value::is_array)
}

/// Since 0.12.205: whether the report read both lists a pause is in: the one still held
/// (`suspended`) and the one lifted (`lifted`), so that a pause in neither is none.
fn pauses_read(document: &Value) -> bool {
    list_read(document, "suspended") && list_read(document, "lifted")
}

/// Since 0.12.205: what a report `actingd suspended` printed left out. `None` for a whole one: it
/// read every list ([`list_read`]), and its ledger read did not run out of its deadline
/// ([`read_cut`]). Else the lists of a diagnosis it did not read; its warnings are not read of the
/// ledger and are named only where it does not hold them. None is named when the read only left
/// parts of rows out (a run's `step` and `frames`, or the daemon's start), or `suspended` alone,
/// whose rows are then the Runtime's.
fn missing_lists(document: &Value) -> Option<Vec<&'static str>> {
    let missing = REPORT_LISTS
        .iter()
        .filter(|(name, member)| {
            if *name == REPORT_WARNINGS {
                !document.get(*member).is_some_and(Value::is_array)
            } else {
                !list_read(document, member)
            }
        })
        .map(|(name, _)| *name)
        .collect::<Vec<_>>();
    let whole = missing.is_empty() && list_read(document, "suspended") && !read_cut(document);
    (!whole).then_some(missing)
}

/// The data members of a report status: `{status}`, and `exit_code` once the child exited.
fn report_status(status: &str, exit_code: Option<Option<i32>>) -> Map<String, Value> {
    let mut members = Map::new();
    members.insert("status".to_owned(), json!(status));
    if let Some(exit_code) = exit_code {
        members.insert("exit_code".to_owned(), json!(exit_code));
    }
    members
}

/// Whether actingd suspended printed its report (Workflow #378 A6a: suspended v2, whose
/// `outcome` is a success; v1 said `status: "ok"`).
fn report_succeeded(document: &Value) -> bool {
    document
        .get("outcome")
        .and_then(|outcome| outcome.get("category"))
        .and_then(Value::as_str)
        == Some(Category::Success.as_str())
}

/// The outcome actingd suspended's own failure report carries: its envelope (`outcome`) relayed
/// unchanged, else the code it names (`code`). A fatal one is left to the relayed `report`, as a
/// fatal link needs a fatal top and the diagnosis goes on.
fn report_outcome(document: &Value) -> Option<Outcome> {
    let relayed = match document
        .get("outcome")
        .and_then(|outcome| serde_json::from_value::<OutcomeEnvelope>(outcome.clone()).ok())
    {
        Some(envelope) => Some(envelope.into_outcome()),
        None => document
            .get("code")
            .and_then(Value::as_str)
            .map(Outcome::relayed),
    };
    relayed.filter(|outcome| outcome.category() != Category::Fatal)
}

/// The tail of actingd suspended's stderr as `foreign_other_error` evidence; `None` when it wrote
/// nothing.
fn stderr_evidence(stderr: &[u8]) -> Option<Outcome> {
    let tail = stderr_tail(stderr);
    (!tail.trim().is_empty()).then(|| {
        Outcome::new(ContractCode::ForeignOtherError)
            .raw_source(RawSource::Process)
            .raw_text(tail)
    })
}

/// `outcome` with the stderr evidence, when there is some, as a `related` link.
fn with_stderr(outcome: Outcome, stderr: &[u8]) -> Outcome {
    match stderr_evidence(stderr) {
        Some(evidence) => outcome.link(CauseRelation::Related, evidence),
        None => outcome,
    }
}

/// Whether a report row names the instance, by its alias or its instance id; every row does
/// when no instance is diagnosed.
fn of_instance(row: &Value, instance: Option<(&str, &Value)>) -> bool {
    let Some((alias, instance_id)) = instance else {
        return true;
    };
    row.get("instance_id")
        .is_some_and(|id| id.as_str() == Some(alias) || id == instance_id)
}

/// Workflow #386 SR-3: the report's `packs` rows whose suspension defers a pair of the instance
/// (its alias is among the row's `instances`), or every row when no instance is diagnosed.
pub fn pack_rows(document: &Value, instance: Option<(&str, &Value)>) -> Vec<Value> {
    document
        .get("packs")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|row| {
                    instance.is_none_or(|(alias, _)| {
                        row.get("instances")
                            .and_then(Value::as_array)
                            .is_some_and(|instances| {
                                instances.iter().any(|entry| entry.as_str() == Some(alias))
                            })
                    })
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Workflow #411 B15 R7: the report's `remedies` rows of the instance (its alias or its
/// instance id is the row's `instance_id`), or every row when no instance is diagnosed. An
/// unparsed row names no instance and is kept only without one.
pub fn remedy_rows(document: &Value, instance: Option<(&str, &Value)>) -> Vec<Value> {
    document
        .get("remedies")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|row| of_instance(row, instance))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Workflow #386 SR-2b-2: the report's `reruns` rows of the instance (its alias or its instance
/// id is the row's `instance_id`), or every row when no instance is diagnosed.
pub fn rerun_rows(document: &Value, instance: Option<(&str, &Value)>) -> Vec<Value> {
    document
        .get("reruns")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|row| of_instance(row, instance))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Workflow #438 HELD-1 (`contracts/policy-suspension.md`, `held`): the report's `held` rows of
/// the instance (its alias or its instance id is the row's `instance_id`), or every row when no
/// instance is diagnosed, in the report's order (newest first). An unparsed row names no instance
/// and is kept only without one.
pub fn held_rows(document: &Value, instance: Option<(&str, &Value)>) -> Vec<Value> {
    document
        .get("held")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|row| of_instance(row, instance))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Workflow #438 HELD-1 (`contracts/scheduling/README.md`, "Held records", "Where a person reads
/// it"): marks `held_reported: true` on each `not_run` row (`instance_alias`, `task_id`,
/// `since_unix_ms`) whose instance, task and start an open `held` row names (its `instance_id`,
/// `task_id` and `held_since_unix_ms`, and no `ended`). A row no open record names is left as the
/// Runtime answered it.
pub fn mark_held_reported(not_run: &mut [Value], held: &[Value]) {
    let open = held
        .iter()
        .filter(|row| row.get("ended").is_none() && row.get("parse_state").is_none())
        .filter_map(|row| pair_start(row, "instance_id", "held_since_unix_ms"))
        .collect::<BTreeSet<_>>();
    for row in not_run {
        let named = pair_start(row, "instance_alias", "since_unix_ms")
            .is_some_and(|start| open.contains(&start));
        if named && let Value::Object(members) = row {
            members.insert("held_reported".to_owned(), json!(true));
        }
    }
}

/// Workflow #438 HELD-1: a row's instance (member `instance`), task and start (member `since`),
/// when it names all three.
fn pair_start(row: &Value, instance: &str, since: &str) -> Option<(String, String, u64)> {
    Some((
        row.get(instance)?.as_str()?.to_owned(),
        row.get("task_id")?.as_str()?.to_owned(),
        row.get(since)?.as_u64()?,
    ))
}

/// The instance's `clock_slots` rows of the report recorded since `since_unix_ms` (#372 K3):
/// at most 10, in the order of [`clock_slot_rank`], newest first within each rank; and how many
/// there are in the window.
pub fn clock_slot_rows(
    document: &Value,
    alias: &str,
    instance_id: &Value,
    since_unix_ms: u64,
) -> (Vec<Value>, usize) {
    clock_slot_rows_of(document, Some((alias, instance_id)), since_unix_ms)
}

/// `clock_slot_rows` of one instance, or of every instance with `None` (Workflow #389 MCP-7).
fn clock_slot_rows_of(
    document: &Value,
    instance: Option<(&str, &Value)>,
    since_unix_ms: u64,
) -> (Vec<Value>, usize) {
    let mut rows = document
        .get("clock_slots")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|row| {
                    of_instance(row, instance)
                        && row
                            .get("recorded_at_unix_ms")
                            .and_then(Value::as_u64)
                            .is_some_and(|recorded| recorded >= since_unix_ms)
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let total = rows.len();
    // The report lists them newest first; the stable sort keeps that order within each rank.
    rows.sort_by_key(|row| clock_slot_rank(row));
    let kept = rows.into_iter().take(CLOCK_SLOTS).cloned().collect();
    (kept, total)
}

/// The rank of a `clock_slots` row in `ac_diagnose` (#372 K4.4): 0 for a slot lost or refused
/// at `warning` (a refused or a superseded record), 1 for another slot that was held back or
/// skipped (a deferred record, which carries a `gate_code`, or an expired one, which carries a
/// `grace_ms`), 2 for the rest: the owed records, the unparsed ones and any code the catalog
/// does not register. A row's category is its code's, read from the catalog this build embeds.
fn clock_slot_rank(row: &Value) -> u8 {
    if row.get("parse_state").is_some() || row.get("window_start_unix_ms").is_some() {
        return 2;
    }
    let category = row
        .get("code")
        .and_then(Value::as_str)
        .map(Outcome::relayed)
        .filter(|outcome| !outcome.is(ContractCode::OutcomeRelayUnregistered))
        .map(|outcome| outcome.category());
    if category == Some(Category::Warning) {
        0
    } else if row.get("gate_code").is_some() || row.get("grace_ms").is_some() {
        1
    } else {
        2
    }
}

/// Whether two paths name the same directory, as written or once resolved. Workflow #463 S3-15a
/// fix round 1: the rescue module's read of the placements compares a game root with the
/// installed one by it too (`lab-rescue` `rescue::placements_enabling`), the one copy.
pub fn same_directory(left: &Path, right: &Path) -> bool {
    left == right
        || matches!(
            (fs::canonicalize(left), fs::canonicalize(right)),
            (Ok(left), Ok(right)) if left == right
        )
}

/// Workflow #463 S3-15a (register §1.451): why one run of `actingd suspended` gave no report a
/// reader can use, as a diagnosis says it ([`SuspensionReport::document`]): the report status's
/// data members (`status` `unavailable`, or `failed` with `exit_code` and, where actingd printed
/// one, its failure document as `report`) and the outcome that says why.
pub struct ReportUnread {
    pub status: Map<String, Value>,
    pub outcome: Outcome,
}

impl SuspensionReport {
    /// Workflow #463 S3-15a (register §1.451): waits for the child (up to the deadline it was
    /// started with, ended there when it still runs) and answers its whole report as it printed
    /// it, when it printed a report that succeeded and read the state root `state_root`; else why
    /// not ([`ReportUnread`]): not started (the outcome [`Self::start`] answered), a reader that
    /// panicked (`suspended_report_reader_panicked`), a spawn or an I/O that failed
    /// (`suspended_report_spawn_failed`, `suspended_report_io_failed`, the operating system's
    /// failure as the cause), a child still running at the deadline and ended there
    /// (`suspended_report_timeout`), a report of another state root
    /// (`suspended_report_state_root_mismatch`), actingd's own failure document
    /// (`suspended_report_failed`) or no JSON (`suspended_report_unreadable`). A diagnosis reads
    /// its rows through this one function ([`Self::finish`]); `standard-pack status
    /// --installation` reads its pairs through it.
    pub fn document(self, state_root: Option<&Path>) -> Result<Value, ReportUnread> {
        let unavailable = |outcome: Outcome| ReportUnread {
            status: report_status("unavailable", None),
            outcome,
        };
        let captured = match self.0.map(|started| started.waiting.join()) {
            Err(outcome) => return Err(unavailable(outcome)),
            Ok(Err(_)) => {
                return Err(unavailable(Outcome::new(
                    ActingctlCode::SuspendedReportReaderPanicked,
                )));
            }
            Ok(Ok(Err(failure))) => return Err(unavailable(unfinished_child(&failure))),
            Ok(Ok(Ok(captured))) => captured,
        };
        let exit_code = captured.status.code();
        let document = serde_json::from_slice::<Value>(captured.stdout.trim_ascii());
        match document {
            Ok(document) if captured.status.success() && report_succeeded(&document) => {
                // The report reads the selected configuration's state root; when the reads go
                // to another state root, its rows describe another Runtime.
                let report_state_root = document
                    .get("state_root")
                    .and_then(Value::as_str)
                    .map(PathBuf::from);
                let same_root = match (report_state_root.as_deref(), state_root) {
                    (Some(report), Some(located)) => same_directory(report, located),
                    _ => false,
                };
                // actingd suspended read another state root (`other_root`) than the one the
                // Runtime reads go to (`state_root`): its rows are left out.
                if !same_root {
                    let mut outcome = Outcome::new(ActingctlCode::SuspendedReportStateRootMismatch);
                    if let Some(located) = state_root {
                        outcome = outcome.state_root(located);
                    }
                    if let Some(report) = &report_state_root {
                        outcome = outcome.other_root(report);
                    }
                    return Err(unavailable(outcome));
                }
                Ok(document)
            }
            // actingd's own failure document, as it printed it (`report`):
            // `suspended_report_failed`, caused by the outcome the document carries.
            Ok(document) => {
                let outcome = Outcome::new(ActingctlCode::SuspendedReportFailed);
                let outcome = match report_outcome(&document) {
                    Some(cause) => outcome.caused_by(cause),
                    None => outcome,
                };
                let mut status = report_status("failed", Some(exit_code));
                status.insert("report".to_owned(), document);
                Err(ReportUnread {
                    status,
                    outcome: with_stderr(outcome, &captured.stderr),
                })
            }
            // No JSON report: the decoder's refusal is the cause.
            Err(error) => Err(ReportUnread {
                status: report_status("failed", Some(exit_code)),
                outcome: with_stderr(
                    Outcome::new(ActingctlCode::SuspendedReportUnreadable).caused_by(
                        Outcome::new(ContractCode::ForeignDataError)
                            .raw_source(RawSource::Json)
                            .raw_text(error.to_string()),
                    ),
                    &captured.stderr,
                ),
            }),
        }
    }

    /// Waits for the child (up to the deadline it was started with) and keeps the rows of
    /// `instance` (alias and instance id), or every row without one. Workflow #463 S3-15a: the
    /// report, or why there is none, is [`Self::document`]'s.
    fn finish(
        self,
        state_root: Option<&Path>,
        instance: Option<(&str, Value)>,
        since_unix_ms: u64,
    ) -> SuspensionRows {
        let instance = instance
            .as_ref()
            .map(|(alias, instance_id)| (*alias, instance_id));
        let document = match self.document(state_root) {
            Ok(document) => document,
            Err(unread) => return SuspensionRows::without_rows(unread.status, unread.outcome),
        };
        let rows = |key: &str| {
            document
                .get(key)
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter(|row| of_instance(row, instance))
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        let (clock_slots, clock_slots_total) = match instance {
            Some((alias, instance_id)) => {
                clock_slot_rows(&document, alias, instance_id, since_unix_ms)
            }
            None => clock_slot_rows_of(&document, None, since_unix_ms),
        };
        SuspensionRows {
            missing: missing_lists(&document),
            pauses_read: pauses_read(&document),
            suspended: rows("suspended"),
            packs: pack_rows(&document, instance),
            remedies: remedy_rows(&document, instance),
            reruns: rerun_rows(&document, instance),
            held: held_rows(&document, instance),
            lift: rows("lifted"),
            repeating: rows("repeating"),
            warnings: document
                .get("warnings")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            status: json!({
                "status": "ok",
                "through_sequence": document.get("through_sequence"),
            }),
            outcome: None,
            clock_slots,
            clock_slots_total,
        }
    }
}

/// Why a child gave no output: the code of `failure`, caused by the operating system's own failure
/// beneath it, when there is one.
fn unfinished_child(failure: &ChildFailure) -> Outcome {
    let code = if failure.reader_panicked() {
        ActingctlCode::SuspendedReportReaderPanicked
    } else {
        match failure {
            ChildFailure::Spawn(_) => ActingctlCode::SuspendedReportSpawnFailed,
            ChildFailure::Io(_) => ActingctlCode::SuspendedReportIoFailed,
            // Still running at the end of the call budget, and ended there (RL-1c fix 1).
            ChildFailure::StillRunning { .. } | ChildFailure::Ended => {
                ActingctlCode::SuspendedReportTimeout
            }
        }
    };
    let outcome = Outcome::new(code);
    match failure.os_failure() {
        Some(cause) => outcome.caused_by(cause),
        None => outcome,
    }
}

fn stderr_tail(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let mut start = text.len().saturating_sub(MAX_STDERR_TAIL);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_owned()
}

/// Runs `diagnose`; `None` leaves every other command to the CLI, unchanged. One result line on
/// stdout (Workflow #378 A5): the diagnosis with `runtime_diagnosis_reported`, or `{outcome}`
/// with the failure (a flag failure's developer line adds the usage) and exit 1.
pub fn dispatch(arguments: &[OsString]) -> Option<cli_line::Exit> {
    dispatch_on(arguments, Connection::per_call())
}

/// Workflow #434 LAB-5G1: [`dispatch`] on the caller's `connection`.
pub fn dispatch_on(arguments: &[OsString], connection: Connection<'_>) -> Option<cli_line::Exit> {
    dispatch_within(arguments, connection, None, CursorBinding::fresh())
}

/// Workflow #434 LAB-5G1b: [`dispatch_on`] within the caller's `budget` (none: the whole
/// diagnosis, as the command line prints it; with one, [`Diagnosis::within_budget`]), its errors
/// page's cursor bound to the caller's `binding` (the command line: [`CursorBinding::fresh`]).
pub fn dispatch_within(
    arguments: &[OsString],
    connection: Connection<'_>,
    budget: Option<&budget::Budget<'_>>,
    binding: CursorBinding,
) -> Option<cli_line::Exit> {
    if arguments.first()?.to_str()? != "diagnose" {
        return None;
    }
    Some(match run(arguments, connection, budget, binding) {
        Ok(diagnosis) => cli_line::success(
            cli_line::members(diagnosis, "diagnosis"),
            &Outcome::new(ActingctlCode::RuntimeDiagnosisReported),
        ),
        Err(failure @ Failure::Argument { .. }) => {
            cli_line::failure(&failure.outcome(), Some(USAGE))
        }
        Err(failure) => cli_line::failure(&failure.outcome(), None),
    })
}

fn run(
    arguments: &[OsString],
    connection: Connection<'_>,
    budget: Option<&budget::Budget<'_>>,
    binding: CursorBinding,
) -> Result<Value, Failure> {
    let (state_root, root, request) = parse(arguments)?;
    let since_unix_ms = request.window(now_unix_ms()?)?;
    let deadline = Instant::now() + CLI_READ_BUDGET;
    let report = SuspensionReport::start(root.as_deref(), deadline);
    let (diagnosis, query) = read_over(
        connection,
        &state_root,
        &request,
        since_unix_ms,
        report,
        deadline,
        &SystemClock,
    )?;
    // Workflow #434 LAB-5G1b: the errors page's cursor bound to the caller's binding (the command
    // line's process holds one Runtime connection, `CursorBinding::fresh`: its cursor answers
    // cursor_invalid in any later call, as `actingctl events` prints it); the diagnosis whole
    // without a budget, as before, else within it.
    let detail = cli_line::detail().unwrap_or(Detail::Full);
    let mut rendered = diagnosis.within_budget(
        budget,
        &|kept: usize| diagnosis.errors_page(&query, binding, kept),
        &|outcome: &Outcome| cli_line::outcome_value(outcome, detail),
    )?;
    // Workflow #386 SR-6b, MCP-19b: what could not be read, as the line's `warnings` (D3).
    if let Value::Object(members) = &mut rendered
        && !diagnosis.warnings.is_empty()
    {
        let warnings = diagnosis
            .warnings
            .iter()
            .map(|warning| match warning {
                Warning::Outcome(outcome) => cli_line::warning(outcome),
                Warning::Runtime(error) => cli_line::warning(&error.outcome()),
            })
            .collect();
        members.insert("warnings".to_owned(), Value::Array(warnings));
    }
    Ok(rendered)
}

/// Since 0.12.205: [`read`] of the Runtime of `state_root`, reached over `connection`; one that is
/// not reached fails the diagnosis, and `report`'s child is ended as [`read`] ends it.
pub(crate) fn read_over(
    connection: Connection<'_>,
    state_root: &Path,
    request: &DiagnoseRequest,
    since_unix_ms: u64,
    report: SuspensionReport,
    deadline: Instant,
    clock: &dyn Clock,
) -> Result<(Diagnosis, EventQuery), Failure> {
    let client = match connection.reach(state_root, identity) {
        Ok(client) => client,
        Err(error) => return Err(report.end_for(Failure::Runtime(error))),
    };
    read(
        &client,
        request,
        since_unix_ms,
        report,
        Some(state_root),
        deadline,
        clock,
    )
}

/// Workflow #434 LAB-5B1: the flags `diagnose` takes, each with a value; [`parse`] refuses any
/// other as `unknown`.
pub const FLAGS: [&str; 5] = [
    "--state-root",
    "--root",
    "--instance",
    "--task-id",
    "--since-unix-ms",
];

/// `--state-root` (required), `--root` and the flags of §4.8, each at most once and with a
/// value; any other flag, a repeated one or a malformed value is `actingctl_usage_invalid` with
/// the flag (`argument`) and what is wrong with it (`argument_problem`).
fn parse(arguments: &[OsString]) -> Result<(PathBuf, Option<PathBuf>, DiagnoseRequest), Failure> {
    let mut state_root = None;
    let mut root = None;
    let mut instance = None;
    let mut task_id = None;
    let mut since = None;
    let mut rest = arguments[1..].iter();
    while let Some(flag) = rest.next() {
        // Workflow #434 LAB-5B1: the flags it takes are [`FLAGS`].
        if flag.to_str().is_some_and(|name| !FLAGS.contains(&name)) {
            return Err(Failure::argument(flag, ArgumentProblem::Unknown));
        }
        let (name, slot) = match flag.to_str() {
            Some(name @ "--state-root") => (name, &mut state_root),
            Some(name @ "--root") => (name, &mut root),
            Some(name @ "--instance") => (name, &mut instance),
            Some(name @ "--task-id") => (name, &mut task_id),
            Some(name @ "--since-unix-ms") => (name, &mut since),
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
        if slot.replace(value.to_owned()).is_some() {
            return Err(Failure::argument(name, ArgumentProblem::Repeated));
        }
    }
    let request = DiagnoseRequest {
        instance,
        task_id: task_id
            .map(|text| {
                parse_task_id(&text)
                    .ok_or_else(|| Failure::argument("--task-id", ArgumentProblem::NotRecognised))
            })
            .transpose()?,
        since_unix_ms: since
            .map(|text| {
                text.parse::<u64>()
                    .map_err(|_| Failure::argument("--since-unix-ms", ArgumentProblem::WrongType))
            })
            .transpose()?,
    };
    let state_root =
        state_root.ok_or_else(|| Failure::argument("--state-root", ArgumentProblem::Required))?;
    Ok((PathBuf::from(state_root), root.map(PathBuf::from), request))
}

/// Workflow #434 LAB-5B1 (test builds and, since Workflow #434 LW-1, the feature `test-hooks`, for
/// `core_ops::handed_refusal`): [`parse`]'s refusal of the words [`dispatch_within`]
/// is given, if any.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) fn parse_refusal(arguments: &[OsString]) -> Option<Outcome> {
    parse(arguments).err().map(|failure| failure.outcome())
}

// Workflow #429 R-6b1 (register §1.314 R6B-8, §1.315): `ac_diagnose` and `actingctl diagnose`
// list no stopped run as a failure or a pause. `failures_grouped` takes a policy execution only
// when it paused its task, and a stopped run's record carries no disposition. Nothing writes the
// kind yet, so the record is built with the contract's own types.
#[cfg(test)]
mod r6b1_tests {
    use super::{failure_record, scheduled_failure_code_str};
    use actingcommand_contract::outcome::Outcome;
    use actingcommand_contract::{
        AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventSeverity,
        EventSource, IdentifierIssuer, OriginModule, PerformanceContext, PolicyExecutionEventData,
        PolicyExecutionOutcome, PolicyFailureClass, PolicyFailureDisposition, PolicyFailureRecord,
        PolicyPayloadDraft, ProjectedEvent, ProjectionPayload, RuntimeErrorCode, SanitizationError,
        SecretField, SecretFingerprinter, Sha256Fingerprint,
    };

    const AT_MS: u64 = 1_752_147_200_000;

    struct NoSecrets;

    impl SecretFingerprinter for NoSecrets {
        fn fingerprint(
            &self,
            _field: SecretField,
            _original: &str,
        ) -> Result<Sha256Fingerprint, SanitizationError> {
            panic!("the fixture holds no secret")
        }
    }

    /// A `policy.execution_recorded` whose result is `outcome`, as a full read projects it.
    fn execution(outcome: PolicyExecutionOutcome) -> ProjectedEvent {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let sanitized = EventDraft::new(
            issuer.mint_event_id().expect("event id"),
            AT_MS,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            EventLinksDraft::default(),
            PolicyPayloadDraft::execution_recorded(
                PolicyExecutionEventData {
                    decision_id: "decision:diagnose-fixture".to_owned(),
                    task_id: "task:diagnose-fixture".to_owned(),
                    instance_id: "instance:diagnose-fixture".to_owned(),
                    observed_at_unix_ms: AT_MS,
                    outcome,
                },
                AuditInput::new(),
            )
            .into(),
        )
        .sanitize(&NoSecrets)
        .expect("an execution fixture");
        ProjectedEvent {
            views: Vec::new(),
            artifact_evictions: Vec::new(),
            schema_version: sanitized.schema_version().to_owned(),
            sequence: 1,
            event_id: *sanitized.event_id(),
            timestamp_unix_ms: sanitized.timestamp_unix_ms(),
            event_type: sanitized.event_type(),
            severity: sanitized.severity(),
            sensitivity: sanitized.sensitivity(),
            origin: sanitized.origin().clone(),
            links: sanitized.links().clone(),
            payload_schema: sanitized.payload_schema().to_owned(),
            payload: ProjectionPayload::Full(Box::new(sanitized.payload().clone())),
            artifacts: Vec::new(),
        }
    }

    #[test]
    fn r6b1_d1_diagnose_lists_no_stopped_run_as_a_failure_or_a_pause() {
        let stopped = execution(PolicyExecutionOutcome::Stopped {
            outcome: Outcome::new(RuntimeErrorCode::ContainedTaskCancelled),
            runtime_ms: 1_000,
        });
        assert!(
            failure_record(&stopped).is_none(),
            "a stopped run is no failure group and no pause"
        );

        // The same reader lists a run that paused its task.
        let paused_failure = Outcome::new(RuntimeErrorCode::CaptureFailed);
        let paused = execution(PolicyExecutionOutcome::Failed {
            failure: PolicyFailureRecord {
                outcome: paused_failure.clone(),
                failure_identity: None,
                reported_success: false,
                original_class: PolicyFailureClass::Severe,
                effective_class: PolicyFailureClass::Severe,
                consecutive_same_error: 1,
                escalation_streak: 1,
                performance_tax_exempt: false,
                retry_attempt: 0,
                disposition: PolicyFailureDisposition::PausedTask,
                retry_at_unix_ms: None,
                runtime_ms: 1_000,
                sensitive: false,
                perf_context: Box::new(PerformanceContext::unavailable(AT_MS)),
                condition: None,
            },
        });
        let record = failure_record(&paused).expect("a paused run is listed");
        assert_eq!(
            record.catalog_task_id.as_deref(),
            Some("task:diagnose-fixture")
        );
        assert_eq!(record.code, scheduled_failure_code_str(&paused_failure));
    }
}

// Workflow #372 K4 (K372 addendum of 2026-10-15, K4.4, row K4-T7, the diagnosis half): the
// instance's `clock_slots` rows of the report in the window, at most 10, refused and superseded
// rows first, then deferred and expired rows, then owed rows, newest first in each, and how many
// there are. Workflow #434 LAB-7: moved here from actingctl's MCP tests (`clock_slots`), which
// left with actingctl; the order is `clock_slot_rows`', which the Lab's diagnose row answers on
// the command line and through MCP alike. Every expected value comes from the frozen model.
#[cfg(test)]
mod k4_tests {
    use super::clock_slot_rows;
    use serde_json::{Value, json};

    const ALIAS: &str = "fixture-instance-a";
    const INSTANCE_ID: &str = "instance_0192f3a4-5b6c-7d8e-9f01-23456789abcd";
    /// 2023-11-16 00:00 UTC, the start of the diagnosis window.
    const SINCE_UNIX_MS: u64 = 1_700_092_800_000;
    const MINUTE_MS: u64 = 60_000;

    /// A row of `code` recorded `minutes` after the window start, with `members` beside.
    fn row(code: &str, index: u64, minutes: u64, members: Value) -> Value {
        let mut recorded = json!({
            "code": code,
            "task_id": format!("fixture.slot.{index:02}"),
            "instance_id": ALIAS,
            "recorded_sequence": 200_000 + minutes,
            "recorded_at_unix_ms": SINCE_UNIX_MS + minutes * MINUTE_MS,
        });
        if let (Some(fields), Value::Object(members)) = (recorded.as_object_mut(), members) {
            fields.extend(members);
        }
        recorded
    }

    /// A refused row (its gate's code beside it).
    fn refused(index: u64, minutes: u64) -> Value {
        row(
            "clock_slot_refused",
            index,
            minutes,
            json!({"gate_code": "policy_budget_exhausted", "slot_fate": "next_window"}),
        )
    }

    /// A deferred row (an operator pause, not settled yet).
    fn deferred(index: u64, minutes: u64) -> Value {
        row(
            "clock_slot_deferred",
            index,
            minutes,
            json!({"gate_code": "dispatch_paused_instance", "slot_fate": "pending"}),
        )
    }

    /// An owed row of a run that served the day before's slot.
    fn owed(index: u64, minutes: u64) -> Value {
        row(
            "clock_slot_owed",
            index,
            minutes,
            json!({
                "window_start_unix_ms": SINCE_UNIX_MS + (minutes - 7) * MINUTE_MS,
                "slot_fate": "served",
            }),
        )
    }

    /// An expired row, at its occurrence's grace of two hours.
    fn expired(index: u64, minutes: u64) -> Value {
        row(
            "clock_slot_expired",
            index,
            minutes,
            json!({"grace_ms": 7_200_000, "slot_fate": "expired"}),
        )
    }

    /// A superseded row, ten minutes after the occurrence that absorbed its own.
    fn superseded(index: u64, minutes: u64) -> Value {
        row(
            "clock_slot_superseded",
            index,
            minutes,
            json!({"slot_fate": "collapsed"}),
        )
    }

    #[test]
    fn k4_t7_clock_slot_rows_keep_refused_and_superseded_first_then_deferred_and_expired_then_owed()
    {
        // Four owed runs in the morning, then expired, refused, deferred and superseded rows
        // through the day; the report lists them newest first.
        let mut rows = (0..4)
            .map(|index| owed(index, 360 + index))
            .collect::<Vec<_>>();
        rows.extend([
            refused(4, 400),
            expired(5, 450),
            deferred(6, 500),
            expired(7, 600),
            superseded(8, 650),
            refused(9, 700),
            deferred(10, 800),
            superseded(11, 900),
        ]);
        rows.reverse();
        let document = json!({
            "schema_version": "actingcommand.actingd.suspended.v1",
            "status": "ok",
            "clock_slots": rows,
        });

        let (kept, total) = clock_slot_rows(&document, ALIAS, &json!(INSTANCE_ID), SINCE_UNIX_MS);
        assert_eq!(total, 12, "the instance's rows in the window");
        let minutes = kept
            .iter()
            .map(|row| {
                (row["recorded_at_unix_ms"]
                    .as_u64()
                    .expect("a recorded time")
                    - SINCE_UNIX_MS)
                    / MINUTE_MS
            })
            .collect::<Vec<_>>();
        assert_eq!(
            minutes,
            [900, 700, 650, 400, 800, 600, 500, 450, 363, 362],
            "refused and superseded, then deferred and expired, then owed, newest first in each"
        );
    }
}

// Workflow #469 F1 (0.12.62; register §1.387; contracts/runtime-state-observation.md,
// "Contained-run queries"), the diagnosis's half: `runs_grouped` keeps grouping by (policy task,
// failure code, final page) and by nothing the terminal's values say. Workflow #434 LAB-7: the
// test of `ac_diagnose` that held it left with actingctl; the groups are `grouped_run`'s and
// `group_runs`', which the Lab's diagnose row answers on the command line and through MCP alike.
// Two failed runs of one code whose `failure_values` differ are one group, which carries no such
// member, and a run of another code is another group. The runs are manual and their codes
// registered, so grouping them reads nothing: the scripted Runtime receives the handshake alone.
// The failed outcome is the retired test's (a vocabulary word codes mode keeps, an id and a
// duration it drops), its word changed for the second run.
#[cfg(test)]
mod f1_tests {
    use super::{Budget, Clock, group_runs, grouped_run};
    use actingcommand_contract::codes::SharedCode;
    use actingcommand_contract::outcome::Outcome;
    use actingcommand_contract::{
        IdentifierIssuer, InstanceId, RuntimeErrorCode, RuntimeReceiptState, TaskOutcome,
        TaskRunIdentity,
    };
    use actingcommand_runtime_client::test_support::{ScriptedConnection, ScriptedRuntime};
    use actingcommand_runtime_client::{
        ContainedRunEvidence, ContainedRunState, ContainedRunStatus, ContainedRunTerminal,
        RunDispatch, RunOrigin, RuntimeClient, WindowRun,
    };
    use serde_json::{Value, json};
    use std::time::{Duration, Instant};
    use tempfile::TempDir;

    const FAILURE: RuntimeErrorCode = RuntimeErrorCode::ContainedTaskDeadlineExceeded;
    const FINAL_PAGE: &str = "neutral/page_failed";

    /// A clock that stands still before the deadline: the budget is never spent.
    struct Still(Instant);

    impl Clock for Still {
        fn now(&self) -> Instant {
            self.0
        }
    }

    /// The retired test's failed outcome, with `receipt_state` as its word.
    fn failure(receipt_state: RuntimeReceiptState) -> Outcome {
        Outcome::new(FAILURE)
            .receipt_state(receipt_state)
            .lease_id("lease_00000000000000000000000000000001")
            .retry_after_ms(1_500_u64)
    }

    /// A failed manual run of `instance_id` listed at `sequence` whose terminal carries
    /// `outcome`'s code and the values codes mode keeps of it, as the run status's fold reads
    /// them (`Outcome::codes_only`): the run as the window's listing shows it, and its status.
    fn failed_run(
        issuer: &IdentifierIssuer,
        instance_id: InstanceId,
        sequence: u64,
        outcome: &Outcome,
    ) -> (WindowRun, ContainedRunStatus) {
        let identity = TaskRunIdentity {
            request_id: *issuer.mint_request_id().expect("request id").transport(),
            correlation_id: *issuer
                .mint_correlation_id()
                .expect("correlation id")
                .transport(),
            instance_id,
            task_id: *issuer.mint_task_id().expect("task id").transport(),
            run_id: *issuer.mint_run_id().expect("run id").transport(),
        };
        let status = ContainedRunStatus {
            schema_version: "actingcommand.run-status.v1",
            request_id: Some(identity.request_id),
            correlation_id: Some(identity.correlation_id),
            run_id: Some(identity.run_id),
            task_id: Some(identity.task_id),
            instance_id: Some(instance_id),
            dispatch: RunDispatch::Manual,
            origin: RunOrigin::Lab,
            package_label: Some("neutral.package".to_owned()),
            recovery_package_labels: Vec::new(),
            external: Vec::new(),
            state: ContainedRunState::Failed,
            terminal: Some(ContainedRunTerminal {
                outcome: TaskOutcome::Failure,
                outcome_key: None,
                failure_code: Some(outcome.code().clone()),
                failure_values: outcome.codes_only().values().clone(),
                final_page: Some(FINAL_PAGE.to_owned()),
                executed_steps: Some(1),
                cancellation_reason: None,
                sequence: sequence + 1,
                event_id: *issuer.mint_event_id().expect("event id").transport(),
            }),
            lease: None,
            progress: None,
            evidence: ContainedRunEvidence {
                snapshot_ledger_position: sequence + 1,
                admitted_sequence: Some(sequence),
                restarted_after_admission: false,
            },
            external_probes: Vec::new(),
        };
        let run = WindowRun {
            identity,
            order_sequence: sequence,
            settled: None,
            opened_in_window: true,
        };
        (run, status)
    }

    #[test]
    fn f1_runs_grouped_groups_by_the_code_and_not_by_the_terminal_values() {
        let issuer = IdentifierIssuer::new().expect("identifier issuer");
        let instance_id = *issuer.mint_instance_id().expect("instance id").transport();
        let other = SharedCode::ContainedTaskHomeEntryNotMatched.code();
        let runs = [
            failed_run(
                &issuer,
                instance_id,
                10,
                &failure(RuntimeReceiptState::Failed),
            ),
            failed_run(
                &issuer,
                instance_id,
                20,
                &failure(RuntimeReceiptState::Denied),
            ),
            failed_run(
                &issuer,
                instance_id,
                30,
                &Outcome::new(other).receipt_state(RuntimeReceiptState::Failed),
            ),
        ];
        // The two runs of one code carry different values beside it.
        let values = |index: usize| {
            runs[index]
                .1
                .terminal
                .as_ref()
                .map_or(Value::Null, |terminal| {
                    Value::Object(terminal.failure_values.clone())
                })
        };
        assert_eq!(values(0), json!({"receipt_state": "failed"}));
        assert_eq!(values(1), json!({"receipt_state": "denied"}));

        let root = TempDir::new().expect("tempdir");
        let runtime = ScriptedRuntime::start(root.path(), |_| vec![ScriptedConnection::new()]);
        let client = RuntimeClient::connect(crate::front::client_config(root.path()))
            .expect("connect to the scripted Runtime");
        let at = Instant::now();
        let clock = Still(at);
        let budget = Budget {
            deadline: at + Duration::from_secs(60),
            clock: &clock,
        };
        let grouped = runs
            .iter()
            .map(|(run, status)| {
                grouped_run(&client, run, status, 31, &budget)
                    .unwrap_or_else(|refused| {
                        panic!("a run not grouped: {}", refused.outcome().code().as_str())
                    })
                    .expect("a manual run of a registered code is grouped without a read")
            })
            .collect::<Vec<_>>();
        drop(client);
        let record = runtime.finish();
        assert!(record.unscripted.is_empty(), "a connection beyond the one");
        assert_eq!(
            record
                .connections
                .iter()
                .map(|connection| connection.requests.len())
                .collect::<Vec<_>>(),
            [2],
            "the handshake's Health and BindChannel, and no read"
        );

        let groups = group_runs(&grouped, None);
        assert_eq!(groups.len(), 2, "{groups:?}");
        // The most frequent group first: the two runs of one code, whatever their values.
        let same = &groups[0];
        assert_eq!(same["failure_code"], json!(FAILURE.as_str()), "{same}");
        assert_eq!(same["final_page"], json!(FINAL_PAGE), "{same}");
        assert_eq!(same["count"], json!(2), "{same}");
        assert!(same.get("failure_values").is_none(), "{same}");
        let alone = &groups[1];
        assert_eq!(alone["failure_code"], json!(other.as_str()), "{alone}");
        assert_eq!(alone["count"], json!(1), "{alone}");
        assert!(alone.get("failure_values").is_none(), "{alone}");
    }
}
