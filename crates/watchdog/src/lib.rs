// SPDX-License-Identifier: AGPL-3.0-only

//! The Runtime watchdog (Workflow #374) of a single-location root (from v0.12.1, Workflow #390
//! WD-1; the A/B installation it began with is refused since 0.12.200): `actingctl watchdog` and,
//! from Workflow #434 LAB-4, `<root>\tools\actingwatch.exe`, which runs the task's tick in its own process.
//! `run-once` is one supervision tick, run every minute by Task Scheduler through
//! `<root>\tools\actingwatch.exe`; it starts the Runtime only when it is gone without a formal
//! close. `status` computes the same decision read-only and adds attention outcomes, the task's
//! among them. `install` and `uninstall` register and remove that task.
//! Contract: `contracts/runtime-watchdog.md`. Nothing here touches the ledger.
//!
//! Workflow #378 A5 (model v2.2 §7.5, §7.6): every subcommand, and the usage exit, prints one
//! stdout line, the report `actingcommand.watchdog.report.v2`: `{schema_version, outcome,
//! attention, …data}`. The top outcome is the decision (`run-once`, `status`) or the result of
//! `install` and `uninstall`; `attention` lists status's attention outcomes (empty for the other
//! subcommands) and never changes the exit. The process exits by the top's category: 0
//! success, info or warning; 1 error (usage included); 2 fatal.
//!
//! Workflow #434 LAB-4 (`contracts/lab-two-entries.md` §7, §8.1; register §1.287, "Slice
//! LAB-4"): this crate is `apps/actingctl/src/watchdog/` moved unchanged, with the installer's
//! `install\current.json` that row 7a″ reads ([`install_state`]). actingctl (until LAB-7) and
//! actingwatch both run it through [`dispatch`]; its texts still say `actingctl`, as
//! `crates/lab-ops`' do. It reads actingctl's codes and result line from `crates/lab-ops`, so
//! `lab-ops` cannot link it: the overview's `watchdog` block stays the seam
//! `overview::set_watchdog_block` (LAB-1), to which each program hands [`overview_block`].

#![cfg(windows)]
#![forbid(unsafe_code)]

// Workflow #389 MCP-10: `decide`, `observe` and `start` are public, because `actingctl start`
// and `restart` (`crate::runtime_start` of actingctl) and `actingctl install` reuse the manual
// start, the owner observation and `hold_run_lock`.
pub mod decide;
// Test-only: Workflow #381 A, test plan A-2 G3a-G3d and H-1 G2.
#[cfg(test)]
mod gate_381a;
// Test-only: Workflow #382 A-4, test plan v2.2 APPS-G12 (a whole tick on the APPS-I3 seams).
#[cfg(test)]
mod gate_382_a4;
// Test-only: Workflow #434 LAB-6S2-B1, the probe binds `lab` with its caller's word.
#[cfg(test)]
mod gate_434_lab6s2b1;
// Test-only: #503 HALT-1, the watchdog tries again (the process probe's second way, a failed
// probe's line on every tick).
#[cfg(test)]
mod gate_503_halt1;
// Test-only: since 0.12.193, a start that outlives the tick that made it, the gap that tick leaves
// and what a run-out budget says.
#[cfg(test)]
mod gate_open_start;
// Test-only: since 0.12.205, the one unfinished change a tick starts a Runtime beside, and every
// state near it, where it stands aside (Workflow #513).
#[cfg(test)]
mod gate_513_unsettled;
// Test-only: since 0.12.196, the adb gate a tick looks after once the adb server is on a port of its
// own, and nothing of it before.
#[cfg(test)]
mod gate_adb_gate_tick;
// Test-only: who asked for the shutdown a formal close followed (`status`'s `last_shutdown`).
#[cfg(test)]
mod gate_sd_watch;
// Test-only: Workflow #390 WD-1, the watchdog of a single-location root.
#[cfg(test)]
mod gate_wd1;
// Test-only: WD-MT (Workflow #421, INV-1119), a candidate log's time read from the file.
#[cfg(test)]
mod gate_wd_mt;
// Test-only: the provider without instances (`gate_wd1`), mounted as actingctl mounts it
// (Workflow #434 LAB-6S4a: the held Runtime start it also held, which `gate_381a` read, went with
// the held start).
#[cfg(test)]
#[allow(dead_code)]
#[path = "../../../tests/support/no_instance_runtime.rs"]
mod no_instance_runtime;
// Workflow #434 LAB-4: `install\current.json`, the installer's one unfinished operation (row 7a″),
// moved from actingctl's `install::state`, which writes it through these types.
pub mod install_state;
pub mod log;
pub mod observe;
// Workflow #421 INST-1: `actingctl install` runs the same hidden CIM query for its process probe.
pub mod powershell;
pub mod start;
pub mod state;
pub mod task;

use actingcommand_adb_gate_link::Kept;
use actingcommand_contract::adb_child::DEFAULT_ADB_SERVER_PORT;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{
    Category, CauseRelation, Code, Detail, IoOp, Outcome, RawSource,
};
// Workflow #434 LAB-4: actingctl's modules this code reads, from `crates/lab-ops` (LAB-1), bound
// at the root so that every `crate::<module>` path of the moved files names them unchanged.
use actingcommand_lab_ops::codes::{self, ActingctlCode, ArgumentProblem};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_lab_ops::{cli_line, packs, process_probe};
use decide::{Decision, Journal, Observed, OwnerLock, OwnerRecord, Stage, StartProbes};
use log::Level;
use observe::{Installation, WriterProbe};
use serde_json::{Map, Value, json};
use start::TickSeams;
use state::{Loaded, Recorded, StartRecord, WatchdogState};
use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, ExitStatus};
use std::time::{Duration, Instant, SystemTime};

pub(crate) const USAGE: &str = "usage: actingwatch [status|install|uninstall] (without a word: one tick of the watchdog's task)";
/// The report's schema (model §7.5).
pub(crate) const REPORT_SCHEMA: &str = "actingcommand.watchdog.report.v2";
const RUN_LOCK: &str = "run.lock";
/// Since 0.12.205: the member of a tick's report, and the field of its start's line, that names the
/// installer's operation still to be settled (`Tick::unsettled`).
const UNSETTLED: &str = "unsettled_operation";

/// Where the watchdog's developer lines `<LEVEL> actingctl: <outcome>[ <text>]` go: the outcome
/// and the developer English beside it. Workflow #434 LAB-4 fix 1: the program that runs a
/// subcommand names it in every call of [`dispatch`] and [`dispatch_exit`], and there is no
/// default, so this crate prints nothing on stderr of its own. actingctl prints them on stderr,
/// as before; actingwatch's task tick appends them to `watchdog.log`, where the launcher put the
/// tick's stderr before LAB-4, and its `status`, `install` and `uninstall` print them on stderr.
pub type DeveloperSink<'a> = &'a dyn Fn(&Outcome, Option<&str>);

/// #411 A66: how long a waiter for the watchdog's run lock waits: the start window of the
/// installation at `root` and `RUN_LOCK_MARGIN_MS` for the tick's probes. A root that no longer
/// resolves to an installation (an `uninstall` of a broken root) waits the defaults file's
/// window, the one a configuration that does not name the key gets.
fn run_lock_wait(root: &Path) -> Duration {
    let start_window_ms = observe::Installation::resolve(root)
        .map(|installation| installation.start_window_ms)
        .or_else(|_| actingcommand_runtime_config::watchdog::start_window_ms(&Value::Null))
        .unwrap_or_else(|_| {
            u64::try_from(actingcommand_runtime_config::watchdog::START_WINDOW_MAX_MS)
                .unwrap_or(u64::MAX)
        });
    Duration::from_millis(start_window_ms.saturating_add(decide::RUN_LOCK_MARGIN_MS))
}

/// `code` for `path`, caused by the error the OS raised for `op` (`foreign_os_error`).
pub fn io_failure(
    code: ActingctlCode,
    path: impl AsRef<Path>,
    error: &io::Error,
    op: IoOp,
) -> Outcome {
    Outcome::new(code)
        .path(path)
        .caused_by(Outcome::from_io_error(error, op))
}

/// A JSON parser's refusal: `foreign_data_error` with `raw_source` json and its message.
pub fn json_failure(error: &serde_json::Error) -> Outcome {
    Outcome::new(ContractCode::ForeignDataError)
        .raw_source(RawSource::Json)
        .raw_text(error.to_string())
}

/// A child process that failed: what it printed as the raw text of `foreign_other_error`
/// (`raw_source` process), with its exit code when it exited.
pub fn process_failure(status: ExitStatus, printed: &[u8]) -> Outcome {
    let failure = Outcome::new(ContractCode::ForeignOtherError).raw_source(RawSource::Process);
    let failure = match status.code() {
        Some(exit_code) => failure.exit_code(exit_code),
        None => failure,
    };
    failure.raw_text(printed)
}

/// An outcome inside a report member (a journal, a live owner, the task): its envelope in the
/// process's detail, which `dispatch` checked before anything ran.
fn envelope(outcome: &Outcome) -> Value {
    cli_line::outcome_value(outcome, cli_line::detail().unwrap_or(Detail::Full))
}

/// One report (`actingcommand.watchdog.report.v2`): the top outcome, status's attention
/// outcomes and the data members.
struct Report {
    outcome: Outcome,
    attention: Vec<Outcome>,
    data: Map<String, Value>,
    /// Workflow #434 LAB-4 fix 1: the developer lines (without developer text) the subcommand
    /// writes before its report line: a log line it could not append, and under the task a
    /// misconfiguration the log does not hold. [`print`] hands them to the caller's sink first,
    /// in this order, where they went to stderr at once before.
    developer_before: Vec<Outcome>,
}

impl Report {
    fn new(outcome: Outcome) -> Self {
        Self {
            outcome,
            attention: Vec::new(),
            data: Map::new(),
            developer_before: Vec::new(),
        }
    }

    fn with(mut self, member: &str, value: Value) -> Self {
        self.insert(member, value);
        self
    }

    fn insert(&mut self, member: &str, value: Value) {
        debug_assert!(
            !matches!(member, "schema_version" | "outcome" | "attention"),
            "a data member may not take a name of the report's own"
        );
        self.data.insert(member.to_owned(), value);
    }

    /// The exit code by the top outcome's category (model §7.6); attention never changes it.
    fn exit_code(&self) -> u8 {
        cli_line::exit_code(self.outcome.category(), false)
    }

    /// The stdout line: `schema_version`, `outcome`, `attention`, then the data members.
    fn line(&self, detail: Detail) -> Result<Value, serde_json::Error> {
        let mut line = Map::new();
        line.insert("schema_version".to_owned(), Value::from(REPORT_SCHEMA));
        line.insert(
            "outcome".to_owned(),
            serde_json::to_value(self.outcome.envelope(detail))?,
        );
        line.insert(
            "attention".to_owned(),
            Value::Array(
                self.attention
                    .iter()
                    .map(|outcome| cli_line::outcome_value(outcome, detail))
                    .collect(),
            ),
        );
        line.extend(self.data.clone());
        Ok(Value::Object(line))
    }
}

enum Subcommand {
    Status,
    RunOnce { from_task: bool },
    Install,
    Uninstall,
}

/// Runs `watchdog …` when the first argument names it; `None` leaves every other command to
/// the CLI, unchanged. Its developer lines go to `developer` (Workflow #434 LAB-4 fix 1). Its
/// probe of the Runtime declared no word until Workflow #434 LAB-6S2-B2 (actingctl's, the CLI
/// channel as on 0.12.58); since then it declares `initiator`, the caller's word (actingctl's
/// `Lab-CLI`).
pub fn dispatch(
    arguments: &[OsString],
    developer: DeveloperSink<'_>,
    initiator: Initiator,
) -> Option<ExitCode> {
    dispatch_exit(arguments, developer, Some(initiator)).map(ExitCode::from)
}

/// [`dispatch`], with the process's exit code as a number (Workflow #434 LAB-4: actingwatch
/// exits with it). Workflow #434 LAB-6S2-B1: every probe of the Runtime the subcommand makes
/// declares `initiator` (actingwatch's `Lab-看门狗`; `observe::probe_config`).
pub fn dispatch_exit(
    arguments: &[OsString],
    developer: DeveloperSink<'_>,
    initiator: Option<Initiator>,
) -> Option<u8> {
    if arguments.first()?.to_str()? != "watchdog" {
        return None;
    }
    let detail = match cli_line::detail() {
        Ok(detail) => detail,
        Err(invalid) => {
            return Some(print(
                &Report::new(invalid),
                Detail::Full,
                false,
                None,
                developer,
            ));
        }
    };
    let (subcommand, root) = match parse(&arguments[1..]) {
        Ok(parsed) => parsed,
        Err(usage) => {
            return Some(print(
                &Report::new(usage),
                detail,
                false,
                Some(USAGE),
                developer,
            ));
        }
    };
    // Under the task, stderr goes into watchdog.log: the developer line is for a person only.
    let quiet = matches!(subcommand, Subcommand::RunOnce { from_task: true });
    let report = match subcommand {
        Subcommand::Status => status(&root, initiator, TaskRead::Asked),
        Subcommand::RunOnce { from_task } => run_once(&root, from_task, initiator),
        Subcommand::Install => install(&root),
        Subcommand::Uninstall => uninstall(&root),
    };
    Some(print(&report, detail, quiet, None, developer))
}

/// Workflow #434 LAB-3: what the Lab's rescue module asks of the watchdog for `root`, the root of
/// the program that runs it (`contracts/lab-two-entries.md` §7: `alive`, `watchdog install` and
/// `watchdog uninstall` use this crate).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// `status`, read-only: the decision, whether the Runtime is alive among it.
    Status,
    /// Since 0.12.205: `status` without the scheduled task, which is not asked about at all: no
    /// `task` section and none of the task's attention outcomes. For a caller that only waits for
    /// the Runtime to be alive, such as a deployment; one query of the task may take a minute.
    Alive,
    /// `install`: registers or refreshes the task.
    Install,
    /// `uninstall`: removes the task.
    Uninstall,
}

/// Workflow #434 LAB-3: one report for a program that prints it itself: the top outcome, the
/// report line `actingctl watchdog <word>` prints (in `detail`; `None` when it does not encode)
/// and the developer lines it writes before it, which the caller hands to its own sink.
pub struct Answered {
    pub outcome: Outcome,
    pub line: Option<Value>,
    pub developer_before: Vec<Outcome>,
}

/// Workflow #434 LAB-3: `asked` of the installation at `root`, as `actingctl watchdog` runs it,
/// with nothing printed. Workflow #434 LAB-6S2-B1: the status's probe of the Runtime declares
/// `initiator`, the rescue module's word.
pub fn answer(asked: Asked, root: &Path, detail: Detail, initiator: Option<Initiator>) -> Answered {
    let report = match asked {
        Asked::Status => status(root, initiator, TaskRead::Asked),
        Asked::Alive => status(root, initiator, TaskRead::LeftOut),
        Asked::Install => install(root),
        Asked::Uninstall => uninstall(root),
    };
    Answered {
        line: report.line(detail).ok(),
        outcome: report.outcome,
        developer_before: report.developer_before,
    }
}

/// Hands the developer lines the subcommand wrote before its report to `developer`, prints the
/// report's one stdout line, then, unless `quiet`, the developer line of a warning, error or
/// fatal top (`text` is developer English, such as the usage); returns the exit code. A stdout
/// that refuses the line leaves the developer line `actingctl_output_failed`, exit 1.
fn print(
    report: &Report,
    detail: Detail,
    quiet: bool,
    text: Option<&str>,
    developer: DeveloperSink<'_>,
) -> u8 {
    for before in &report.developer_before {
        developer(before, None);
    }
    let written = report
        .line(detail)
        .map_err(io::Error::from)
        .and_then(|line| write_line(&line));
    if let Err(error) = written {
        return output_failed(&error, developer);
    }
    if !quiet && report.outcome.category() > Category::Info {
        developer(&report.outcome, text);
    }
    report.exit_code()
}

fn write_line(line: &Value) -> io::Result<()> {
    let stdout = io::stdout();
    let mut writer = stdout.lock();
    serde_json::to_writer(&mut writer, line).map_err(io::Error::from)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// Exit 1, as `ExitCode::FAILURE`.
fn output_failed(error: &dyn fmt::Display, developer: DeveloperSink<'_>) -> u8 {
    developer(
        &Outcome::new(ActingctlCode::ActingctlOutputFailed),
        Some(&error.to_string()),
    );
    1
}

/// The subcommand and `--root`. A flag the subcommand does not take, a flag given twice and a
/// stray word are refused by name (Workflow #382 A1-FLAG); any other usage error unnamed.
fn parse(arguments: &[OsString]) -> Result<(Subcommand, PathBuf), Outcome> {
    let usage = || Outcome::new(ActingctlCode::ActingctlUsageInvalid);
    let mut subcommand = match arguments.first().and_then(|word| word.to_str()) {
        Some("status") => Subcommand::Status,
        Some("run-once") => Subcommand::RunOnce { from_task: false },
        Some("install") => Subcommand::Install,
        Some("uninstall") => Subcommand::Uninstall,
        _ => return Err(usage()),
    };
    let mut root = None;
    let mut index = 1;
    while index < arguments.len() {
        let word = arguments[index].to_str().ok_or_else(usage)?;
        let repeated = || cli_line::usage_invalid(Some(word), ArgumentProblem::Repeated);
        match (word, &mut subcommand) {
            ("--root", _) => {
                if root.is_some() {
                    return Err(repeated());
                }
                index += 1;
                root = Some(PathBuf::from(arguments.get(index).ok_or_else(usage)?));
            }
            ("--from-task", Subcommand::RunOnce { from_task }) => {
                if *from_task {
                    return Err(repeated());
                }
                *from_task = true;
            }
            _ => {
                return Err(cli_line::usage_invalid(
                    Some(word),
                    ArgumentProblem::Unknown,
                ));
            }
        }
        index += 1;
    }
    Ok((subcommand, root.ok_or_else(usage)?))
}

fn now_unix_ms() -> u64 {
    observe::unix_ms(SystemTime::now())
}

/// What one tick observed, for the decision and the report.
struct Tick {
    installation: Installation,
    lock: OwnerLock,
    journal: Journal,
    live: Option<Result<decide::LiveOwner, Outcome>>,
    terminal: Option<decide::Terminal>,
    earlier_terminal: Option<decide::Terminal>,
    runtime_info: Option<Value>,
    writer: Option<&'static str>,
    processes: Option<Vec<decide::RuntimeProcess>>,
    /// Since 0.12.205: the installer's unfinished operation a start goes on beside, its files all in
    /// place and only its answer or its end owed (`install_state::awaits_only_its_answer`,
    /// `install_state::owes_only_its_end`).
    unsettled: Option<String>,
    /// Since 0.12.196: how the adb gate stands; `None` while the adb server is on adb's own port, where
    /// there is no gate.
    adb_gate: Option<Kept>,
}

impl Tick {
    /// Workflow #434 LAB-6S2-B1: the probe of a locked owner declares `initiator`.
    fn observe(
        root: &Path,
        watchdog_dir: &Path,
        initiator: Option<Initiator>,
    ) -> Result<Self, Outcome> {
        let installation = Installation::resolve(root)?;
        // F matters only for an unlocked journal with a record: a terminal outcome newer than
        // it, of this root.
        let observed = observe::observe_owner(
            &installation.state_root,
            &log_directories(&installation.root, watchdog_dir),
            Some(installation.root.as_path()),
            installation.start_window_ms,
        )?;
        let live = (observed.lock == OwnerLock::Locked)
            .then(|| observe::live_owner(&installation.state_root, None, initiator));
        Ok(Self {
            runtime_info: observe::runtime_info(&installation.state_root),
            installation,
            lock: observed.lock,
            journal: observed.journal,
            live,
            terminal: observed.terminal,
            earlier_terminal: observed.earlier_terminal,
            writer: None,
            processes: None,
            unsettled: None,
            adb_gate: None,
        })
    }

    fn observed(&self) -> Observed {
        Observed {
            lock: self.lock,
            live: self.live.clone(),
            journal: self.journal.clone(),
            terminal: self.terminal.clone(),
            earlier_terminal: self.earlier_terminal.clone(),
            start_window_ms: self.installation.start_window_ms,
        }
    }

    fn record(&self) -> Option<&OwnerRecord> {
        match &self.journal {
            Journal::Record { record, .. } => Some(record),
            _ => None,
        }
    }

    /// Rows 7a-7b. A free writer lock stays held shared in the returned guard (review L4).
    fn probe_start(
        &mut self,
        seams: &dyn TickSeams,
    ) -> Result<(StartProbes, Option<File>), Decision> {
        let guard =
            match observe::writer_lock(&self.installation.root).map_err(Decision::Misconfigured)? {
                WriterProbe::Busy => {
                    self.writer = Some("busy");
                    return Ok((
                        StartProbes {
                            writer_busy: true,
                            selection_changed: false,
                            processes: Vec::new(),
                            boot_unix_ms: None,
                        },
                        None,
                    ));
                }
                WriterProbe::Free(guard) => {
                    self.writer = Some("free");
                    guard
                }
            };
        if !self
            .installation
            .selection_unchanged()
            .map_err(Decision::Misconfigured)?
        {
            return Ok((
                StartProbes {
                    writer_busy: false,
                    selection_changed: true,
                    processes: Vec::new(),
                    boot_unix_ms: None,
                },
                guard,
            ));
        }
        // Row 7a″ (Workflow #421 INST-1): an unfinished installer operation; the OS released its
        // writer lock when the installer ended, so only `install\current.json` tells. Since 0.12.205
        // one that owes only its Runtime's answer, or, its success recorded, only its end, is started
        // beside, and the report names it.
        let root = &self.installation.root;
        match crate::install_state::unfinished_operation(root) {
            None => {}
            Some(Some(operation_id))
                if crate::install_state::awaits_only_its_answer(root, &operation_id)
                    || crate::install_state::owes_only_its_end(root, &operation_id) =>
            {
                self.unsettled = Some(operation_id);
            }
            Some(operation_id) => return Err(Decision::InstallerUnfinished { operation_id }),
        }
        let probe = seams
            .host_probe(&self.installation.root_plain)
            .map_err(Decision::StartFailed)?;
        self.processes = Some(probe.processes.clone());
        Ok((
            StartProbes {
                writer_busy: false,
                selection_changed: false,
                processes: probe.processes,
                boot_unix_ms: probe.boot_unix_ms,
            },
            guard,
        ))
    }
}

/// Where Runtime logs are searched: the root, `<root>\watchdog` and the console's log directory.
fn log_directories(root: &Path, watchdog_dir: &Path) -> Vec<PathBuf> {
    let mut directories = vec![root.to_path_buf(), watchdog_dir.to_path_buf()];
    directories.extend(observe::console_log_directory());
    directories
}

fn watchdog_dir(root: &Path) -> Result<(PathBuf, PathBuf), Outcome> {
    let root = fs::canonicalize(root).map_err(|error| {
        io_failure(
            ActingctlCode::WatchdogRootUnavailable,
            root,
            &error,
            IoOp::Canonicalize,
        )
    })?;
    let directory = root.join("watchdog");
    Ok((root, directory))
}

fn watchdog_log(directory: &Path) -> Value {
    Value::from(
        observe::plain_path(&directory.join(log::LOG_FILE))
            .display()
            .to_string(),
    )
}

/// Workflow #389 MCP-9a (MCP-0 command table v1.1 §4.10): the `watchdog` block of `actingctl
/// overview` and `ac_overview`, read as [`status`] reads it (read-only; it writes nothing): the
/// decision, the attention outcomes, each written as `envelope` writes an outcome, the watchdog's
/// starts of the last 24 h and its last tick; since 0.12.205 how long the query of the scheduled
/// task took too (`task_query_ms`). A member the report does not hold is left out.
/// Workflow #434 LAB-6S2-B1: its probe of the Runtime declares `initiator`, the word of the
/// program whose overview it is (`lab_ops::overview::WatchdogBlock`).
pub fn overview_block(
    root: &Path,
    initiator: Option<Initiator>,
    envelope: &dyn Fn(&Outcome) -> Value,
) -> Value {
    block_of(&status(root, initiator, TaskRead::Asked), envelope)
}

/// [`overview_block`] of the status `report`.
fn block_of(report: &Report, envelope: &dyn Fn(&Outcome) -> Value) -> Value {
    let mut block = Map::new();
    block.insert("decision".to_owned(), envelope(&report.outcome));
    block.insert(
        "attention".to_owned(),
        Value::Array(report.attention.iter().map(envelope).collect()),
    );
    for (member, from) in [
        ("starts_24h", "watchdog_starts_24h"),
        ("last_tick", "last_tick_unix_ms"),
    ] {
        if let Some(value) = report.data.get(from).filter(|value| !value.is_null()) {
            block.insert(member.to_owned(), value.clone());
        }
    }
    if let Some(took_ms) = report.data.get("task").and_then(|task| task.get(QUERY_MS)) {
        block.insert("task_query_ms".to_owned(), took_ms.clone());
    }
    Value::Object(block)
}

/// Since 0.12.205: whether a status asks Task Scheduler about the watchdog's task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskRead {
    Asked,
    LeftOut,
}

/// The member of `status`'s `task` section that says how long its query took.
const QUERY_MS: &str = "query_ms";

/// `status`: read-only. It writes nothing and takes no lock but the momentary writer-lock
/// probe, and only when a start would be considered. Its top is the decision; its attention
/// outcomes (warnings, and the failures that kept something unread) leave the exit alone.
/// Workflow #434 LAB-6S2-B1: its probe of a locked owner declares `initiator`. Since 0.12.205
/// `task_read` says whether the scheduled task is asked about; left out, the report has no `task`.
fn status(root: &Path, initiator: Option<Initiator>, task_read: TaskRead) -> Report {
    let now = now_unix_ms();
    let (root, directory) = match watchdog_dir(root) {
        Ok(paths) => paths,
        Err(failure) => return misconfigured_report(None, failure, false, false),
    };
    let plain_root = observe::plain_path(&root).display().to_string();
    let (mut state, loaded) = match state::load(&directory, &plain_root) {
        Ok(loaded) => loaded,
        Err(failure) => return misconfigured_report(Some(&directory), failure, false, false),
    };
    let mut tick = match Tick::observe(&root, &directory, initiator) {
        Ok(tick) => tick,
        Err(failure) => return misconfigured_report(Some(&directory), failure, false, false),
    };
    let decision = match decide::decide_observed(&tick.observed(), &state) {
        Stage::Decided(decision) => decision,
        Stage::ConsiderStart => match tick.probe_start(&start::system()) {
            Ok((probes, guard)) => {
                drop(guard);
                if let Some(until) = decide::grace_of_tick(&state, now, probes.boot_unix_ms) {
                    state.grace_until_unix_ms = Some(until);
                }
                decide::decide_start(&probes, &state, now, true)
            }
            Err(decision) => decision,
        },
    };
    if let Decision::Alive {
        owner,
        started_by_watchdog: false,
    } = &decision
    {
        state.formal_start_at_unix_ms = Some(owner.started_at_unix_ms);
    }
    let mut attention = Vec::new();
    // Since 0.12.196: the adb gate, asked and nothing done, while there is to be one.
    let adb_server_port = tick.installation.adb_gate.server_port;
    if adb_server_port != DEFAULT_ADB_SERVER_PORT {
        let seen = actingcommand_adb_gate_link::look(
            tick.installation.root_plain.clone(),
            adb_server_port,
        );
        attention.extend(seen.said.iter().cloned());
        tick.adb_gate = Some(seen);
    }
    // An owner lock that nothing answering holds for 10 minutes (an error-report dialog, a
    // start that never publishes runtime-info) needs attention like row 7b'; run-once stays 0.
    if matches!(decision, Decision::OwnerLockHeld { .. })
        && state
            .last_decision
            .as_ref()
            .is_some_and(|last| last.is(ActingctlCode::WatchdogOwnerLockHeld))
        && let Some(since) = state.decision_since_unix_ms
        && now.saturating_sub(since) >= decide::PROCESS_WITHOUT_OWNER_MS
    {
        attention.push(
            Outcome::new(ActingctlCode::WatchdogOwnerLockUnanswered)
                .elapsed_ms(now.saturating_sub(since)),
        );
    }
    // Review M2 (ii): a close no log covers may hide a FATAL of an unlogged start.
    let mut close_evidence = None;
    if let (Decision::FormalClose { owner_epoch }, Some(record)) = (&decision, tick.record()) {
        let evidence = match record.closed_at_unix_ms {
            Some(closed_at) => observe::close_logged(
                &log_directories(&root, &directory),
                record.started_at_unix_ms,
                closed_at,
            ),
            None => Ok(false),
        };
        close_evidence = Some(match evidence {
            Ok(true) => "logged",
            Ok(false) => {
                attention.push(
                    Outcome::new(ActingctlCode::WatchdogFormalCloseUnlogged)
                        .owner_epoch(owner_epoch.clone()),
                );
                "unlogged"
            }
            Err(failure) => {
                attention.push(Decision::Misconfigured(failure).outcome());
                "unreadable"
            }
        });
    }
    let last_shutdown = last_shutdown(
        &decision,
        tick.record(),
        tick.terminal.as_ref(),
        &mut attention,
    );
    if !matches!(decision, Decision::Alive { .. })
        && let Some(last) = state.last_start()
        && !last.start_result.is(ActingctlCode::WatchdogStartedRuntime)
        && !last.start_result.is(ActingctlCode::WatchdogStartPending)
    {
        attention.push(
            Outcome::new(ActingctlCode::WatchdogLastStartFailed)
                .at_unix_ms(last.at_unix_ms)
                .caused_by(last.start_result.outcome()),
        );
    }
    // Workflow #421 INST-1: an unfinished installer operation needs attention whatever decided.
    if !matches!(decision, Decision::InstallerUnfinished { .. })
        && let Some(operation_id) = crate::install_state::unfinished_operation(&root)
    {
        attention.push(Decision::InstallerUnfinished { operation_id }.outcome());
    }
    let starts_24h = decide::starts_in_day(&state, now);
    if starts_24h >= decide::REPEATED_RESTARTS {
        attention.push(Outcome::new(ActingctlCode::WatchdogRestartsRepeated).count(starts_24h));
    }
    let task_section = (task_read == TaskRead::Asked)
        .then(|| task_report(&tick.installation.root_plain, &mut attention));
    let mut report = report(&tick, &decision, &state, &directory);
    report.attention = attention;
    report.insert("close_evidence", json!(close_evidence));
    if let Some(last_shutdown) = last_shutdown {
        report.insert("last_shutdown", last_shutdown);
    }
    report.insert("watchdog_starts_24h", json!(starts_24h));
    if let Some(task_section) = task_section {
        report.insert("task", task_section);
    }
    match loaded {
        Loaded::Fresh => report.insert("state", json!("absent")),
        Loaded::Existing => report.insert("state", json!("present")),
        Loaded::OtherSchema(schema) => {
            report.insert("state", json!("other_schema"));
            report.insert("state_schema", json!(schema));
        }
    }
    report
}

/// `status`'s `last_shutdown` (`contracts/runtime-watchdog.md`, "Exit codes"): with a formal
/// close only, who asked for the shutdown and when, from the last `runtime_shutdown_accepted`
/// line of the closed owner's own log, the one F read the terminal outcome from (never an earlier
/// owner's log, the one row 6′ looks back to included). `completed_at_unix_ms` is the closed
/// record's `closed_at_unix_ms`, when it has one. Without F's log or without the line there is no
/// member. A line whose value is missing or holds no word of its vocabulary is no member and the
/// attention `watchdog_shutdown_line_unrecognised` (`log`, `name`); a log that cannot be read
/// again is no member and the attention `watchdog_misconfigured`, as for the close evidence.
fn last_shutdown(
    decision: &Decision,
    record: Option<&OwnerRecord>,
    terminal: Option<&decide::Terminal>,
    attention: &mut Vec<Outcome>,
) -> Option<Value> {
    let (Decision::FormalClose { .. }, Some(terminal)) = (decision, terminal) else {
        return None;
    };
    let request = match observe::shutdown_accepted(Path::new(&terminal.log)) {
        Ok(observe::ShutdownLine::Read(request)) => request,
        Ok(observe::ShutdownLine::Absent) => return None,
        Ok(observe::ShutdownLine::Unrecognised { name }) => {
            attention.push(
                Outcome::new(ActingctlCode::WatchdogShutdownLineUnrecognised)
                    .log(&terminal.log)
                    .name(name),
            );
            return None;
        }
        Err(failure) => {
            attention.push(Decision::Misconfigured(failure).outcome());
            return None;
        }
    };
    let mut member = json!({
        "requested_at_unix_ms": request.requested_at_unix_ms,
        "request_id": request.request_id,
        "source": request.source,
        "actor": request.actor,
    });
    for (name, word) in [("channel", request.channel), ("via", request.via)] {
        if let Some(word) = word {
            member[name] = json!(word);
        }
    }
    if let Some(completed_at) = record.and_then(|record| record.closed_at_unix_ms) {
        member["completed_at_unix_ms"] = json!(completed_at);
    }
    Some(member)
}

/// `run-once`: one supervision tick (`contracts/runtime-watchdog.md`, "Decision"). Workflow #434
/// LAB-6S2-B1: its probes declare `initiator` (`start::system_as`).
fn run_once(root: &Path, from_task: bool, initiator: Option<Initiator>) -> Report {
    run_once_with(&start::system_as(initiator), root, from_task)
}

/// Test-only (Workflow #421 INST-1, IT-10): the decision of one task tick on `seams`. Workflow
/// #434 LAB-4: actingctl's install gates and actingwatch's `actingwatch_tick_in_process` read it
/// through the feature `test-hooks`; it prints nothing, so it takes no developer sink.
#[cfg(any(test, feature = "test-hooks"))]
pub fn tick_for_test(seams: &dyn TickSeams, root: &Path) -> Outcome {
    run_once_with(seams, root, true).outcome
}

/// One tick on `seams` (Workflow #382 A-4, test plan v2.2 APPS-I3).
fn run_once_with(seams: &dyn TickSeams, root: &Path, from_task: bool) -> Report {
    let now = seams.now_unix_ms();
    // Since 0.12.193: Task Scheduler ends a tick at its time limit, so what a task tick waits for a
    // start is counted from here. A manual run has no such limit.
    let wait_until = from_task.then(|| {
        seams
            .monotonic()
            .saturating_add(Duration::from_millis(decide::TICK_WAIT_MS))
    });
    let (root, directory) = match watchdog_dir(root) {
        Ok(paths) => paths,
        Err(failure) => return misconfigured_report(None, failure, true, from_task),
    };
    // Review M6: the directory is created on demand; `install` is not a precondition.
    if let Err(error) = fs::create_dir_all(&directory) {
        let failure = io_failure(
            ActingctlCode::WatchdogDirectoryUnavailable,
            &directory,
            &error,
            IoOp::CreateDir,
        );
        return misconfigured_report(None, failure, true, from_task);
    }
    let lock_path = directory.join(RUN_LOCK);
    let lock_failed = |error: &io::Error, op: IoOp| {
        io_failure(ActingctlCode::WatchdogRunLockFailed, &lock_path, error, op)
    };
    let run_lock = match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
    {
        Ok(file) => file,
        Err(error) => {
            let failure = lock_failed(&error, IoOp::Open);
            return misconfigured_report(Some(&directory), failure, true, from_task);
        }
    };
    match run_lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            return Report::new(Decision::RunInProgress.outcome());
        }
        Err(std::fs::TryLockError::Error(error)) => {
            let failure = lock_failed(&error, IoOp::Lock);
            return misconfigured_report(Some(&directory), failure, true, from_task);
        }
    }
    let plain_root = observe::plain_path(&root).display().to_string();
    let mut state = match state::load(&directory, &plain_root) {
        // Another schema version (the version 1 included) is set aside; the budget restarts.
        Ok((state, Loaded::OtherSchema(schema))) => {
            if let Err(failure) = state::set_aside(&directory, now).and_then(|aside| {
                log::append(
                    &directory,
                    now,
                    Level::Warn,
                    ActingctlCode::WatchdogStateReset,
                    &[
                        ("schema_version", schema.clone()),
                        ("set_aside", aside.display().to_string()),
                    ],
                )
            }) {
                return misconfigured_report(Some(&directory), failure, true, from_task);
            }
            state
        }
        Ok((state, _)) => state,
        Err(failure) => return misconfigured_report(Some(&directory), failure, true, from_task),
    };
    let previous = state.last_decision.clone();
    state.root = plain_root;
    state.last_tick_unix_ms = Some(now);
    let (decision, tick, logged) = tick_once(
        seams, &root, &directory, &mut state, now, from_task, wait_until,
    );
    if let Err(failure) = record_decision(&directory, &mut state, &decision, previous, logged, now)
    {
        return misconfigured_report(Some(&directory), failure, true, from_task);
    }
    if from_task {
        state.last_task_tick_end_unix_ms = Some(seams.now_unix_ms());
    }
    if let Err(failure) = state::save(&directory, &state) {
        return misconfigured_report(Some(&directory), failure, true, from_task);
    }
    drop(run_lock);
    match &tick {
        Some(tick) => report(tick, &decision, &state, &directory),
        None => Report::new(decision.outcome()).with("log", watchdog_log(&directory)),
    }
}

/// The decision of one tick, the start included. The bool says whether the start already
/// wrote its log line. Before anything else is started, and whatever was decided, the tick records
/// how the start an earlier tick left open ended, when it can tell ([`settle_open_start`]).
fn tick_once(
    seams: &dyn TickSeams,
    root: &Path,
    directory: &Path,
    state: &mut WatchdogState,
    now: u64,
    from_task: bool,
    wait_until: Option<Duration>,
) -> (Decision, Option<Tick>, bool) {
    let mut tick = match Tick::observe(root, directory, seams.initiator()) {
        Ok(tick) => tick,
        Err(failure) => return (Decision::Misconfigured(failure), None, false),
    };
    let gate_logged = keep_adb_gate(seams, &mut tick, directory, state);
    let supervised = supervise(seams, tick, directory, state, now, from_task, wait_until);
    match gate_logged {
        Ok(()) => supervised,
        // The Runtime was looked after all the same; what is said here is the log that took no line.
        Err(failure) => (Decision::Misconfigured(failure), supervised.1, false),
    }
}

/// Since 0.12.196 (`contracts/runtime-watchdog.md`, "The adb gate"): before the Runtime, the adb gate,
/// while the configuration gives the adb server a port of its own; on adb's own port nothing at all.
///
/// A gate that is started ends the adb server on adb's own port, and the configuration read here may
/// be one no Runtime uses yet: written while one runs, it takes effect at that one's next start. So
/// while a process holds the owner lock, as this tick observed it, the gate is asked and none is
/// started or told anything: that Runtime keeps the gate itself, by the port it started with and
/// (since 0.12.197) the rules in effect, which an instruction may have changed. Without one the file's
/// rules are all there is, and the gate that stands is told them.
///
/// A gate that was started and whatever keeps it from standing is a line of the log, the latter at
/// every tick for as long as it lasts, and each adb server the gate ended last is one line, once. It
/// changes nothing of the tick's decision and counts against no budget: the Runtime is started without
/// a gate too.
fn keep_adb_gate(
    seams: &dyn TickSeams,
    tick: &mut Tick,
    directory: &Path,
    state: &mut WatchdogState,
) -> Result<(), Outcome> {
    let installation = &tick.installation;
    let (root_plain, gate) = (&installation.root_plain, &installation.adb_gate);
    if gate.server_port == DEFAULT_ADB_SERVER_PORT {
        return Ok(());
    }
    let kept = if tick.live.is_some() {
        seams.look_at_adb_gate(root_plain, gate.server_port)
    } else {
        seams.keep_adb_gate(root_plain, gate)
    };
    let logged = log_adb_gate(seams, &kept, directory, state);
    tick.adb_gate = Some(kept);
    logged
}

/// The lines of the log `kept` gives ([`keep_adb_gate`]).
fn log_adb_gate(
    seams: &dyn TickSeams,
    kept: &Kept,
    directory: &Path,
    state: &mut WatchdogState,
) -> Result<(), Outcome> {
    let ended = kept
        .status
        .as_ref()
        .and_then(|status| status.closed.last.as_ref())
        .map(|server| server.at_ms);
    if ended.is_some()
        && ended != state.adb_server_closed_at_unix_ms
        && let Some(closed) = kept.closed()
    {
        log::append_outcome(directory, seams.now_unix_ms(), Level::Warn, &closed)?;
        state.adb_server_closed_at_unix_ms = ended;
    }
    kept.said.iter().try_for_each(|said| {
        let level = if said.category() > Category::Info {
            Level::Warn
        } else {
            Level::Info
        };
        log::append_outcome(directory, seams.now_unix_ms(), level, said)
    })
}

/// The Runtime's part of one tick ([`tick_once`]): the decision, the start included.
fn supervise(
    seams: &dyn TickSeams,
    mut tick: Tick,
    directory: &Path,
    state: &mut WatchdogState,
    now: u64,
    from_task: bool,
    wait_until: Option<Duration>,
) -> (Decision, Option<Tick>, bool) {
    let decision = match decide::decide_observed(&tick.observed(), state) {
        Stage::Decided(decision) => decision,
        Stage::ConsiderStart => {
            let (probes, guard) = match tick.probe_start(seams) {
                Ok(probes) => probes,
                Err(decision) => return (decision, Some(tick), false),
            };
            state.process_present_since_unix_ms = if probes.processes.is_empty() {
                None
            } else {
                Some(state.process_present_since_unix_ms.unwrap_or(now))
            };
            // The gap grace: a task tick after a logon, reboot or resume.
            if from_task && let Some(until) = decide::grace_of_tick(state, now, probes.boot_unix_ms)
            {
                state.grace_until_unix_ms = Some(until);
            }
            let decision = match decide::decide_start(&probes, state, now, from_task) {
                // Workflow #378 A6a (model section 7.5): the terminal outcomes of the window's
                // starts decide between a run-out budget and `panic_unrecovered`.
                Decision::BudgetExhausted { since_unix_ms, .. } => {
                    state.exhausted_since_unix_ms = Some(since_unix_ms);
                    // The starts that ran the budget out: those of the window that ended when it
                    // ran out, also on the ticks of a sticky exhaustion.
                    decide::budget_decision(
                        since_unix_ms,
                        &observe::start_terminals(state, since_unix_ms),
                    )
                }
                decision => decision,
            };
            if decision == Decision::Start {
                let started = match settle_open_start(&tick, directory, state, &decision, now) {
                    Ok(()) => {
                        start_runtime(seams, &tick, directory, state, now, from_task, wait_until)
                    }
                    Err(failure) => Err(failure),
                };
                drop(guard);
                return match started {
                    Ok(decision) => (decision, Some(tick), true),
                    Err(failure) => (Decision::Misconfigured(failure), Some(tick), false),
                };
            }
            drop(guard);
            decision
        }
    };
    if let Err(failure) = settle_open_start(&tick, directory, state, &decision, now) {
        return (Decision::Misconfigured(failure), Some(tick), false);
    }
    if !matches!(decision, Decision::RuntimeProcessPresent { .. })
        && !matches!(decision, Decision::RuntimeProcessWithoutOwner { .. })
    {
        state.process_present_since_unix_ms = None;
    }
    if let Decision::Alive {
        owner,
        started_by_watchdog,
    } = &decision
    {
        if *started_by_watchdog {
            // An open start that came up late is named by its epoch from now on.
            for start in state.starts.iter_mut().filter(|start| {
                start.owner_epoch.is_none()
                    && decide::started_by_watchdog(
                        owner,
                        std::slice::from_ref(&**start),
                        tick.installation.start_window_ms,
                    )
            }) {
                start.owner_epoch = Some(owner.owner_epoch.clone());
                start.actingd_pid = Some(owner.pid);
            }
        } else {
            // A formal start clears the budget and sticky exhaustion (re-evaluated every tick).
            state.formal_start_at_unix_ms = Some(owner.started_at_unix_ms);
            state.exhausted_since_unix_ms = None;
        }
    }
    (decision, Some(tick), false)
}

/// Row 7f: the start record is saved before the spawn, so a crash mid-start still counts. Its
/// result replaces `watchdog_start_pending`: `watchdog_started_runtime` or the start's failure,
/// each with its values (state.json v2). #503 HALT-1: the tick keeps the record only when the
/// start spawned a process; a start that failed before any process existed writes its line and
/// leaves the state as the tick found it, so nothing of it counts against the budget (row 7e).
/// Since 0.12.193 a start still going on at `wait_until` keeps its open record and writes the line
/// `watchdog_start_pending`; a later tick writes how it ended ([`settle_open_start`]).
fn start_runtime(
    seams: &dyn TickSeams,
    tick: &Tick,
    directory: &Path,
    state: &mut WatchdogState,
    now: u64,
    from_task: bool,
    wait_until: Option<Duration>,
) -> Result<Decision, Outcome> {
    let installation = &tick.installation;
    let start_log = directory.join(format!("actingd-{now}.log"));
    let log_plain = observe::plain_path(&start_log).display().to_string();
    let mut with_start = state.clone();
    with_start.push_start(StartRecord {
        at_unix_ms: now,
        method: if from_task { "breakaway" } else { "wmi" }.to_owned(),
        log: log_plain.clone(),
        // A single-location root has no generation (Workflow #390 WD-1): the record's stays null.
        ..StartRecord::default()
    });
    state::save(directory, &with_start)?;
    let attempt = start::start(seams, installation, &start_log, now, from_task, wait_until);
    let finished = seams.now_unix_ms();
    let took_ms = finished.saturating_sub(now).to_string();
    // The record saved above; were it gone, the state is not what this tick wrote.
    let record = with_start
        .starts
        .last_mut()
        .filter(|record| record.at_unix_ms == now)
        .ok_or_else(|| {
            Outcome::new(ActingctlCode::WatchdogStateUnwritable)
                .path(directory.join(state::STATE_FILE))
        })?;
    record.method = attempt.method.to_owned();
    let previous = tick.record();
    let previous_epoch = previous.map_or_else(String::new, |record| record.owner_epoch.clone());
    let previous_pid = previous.map_or_else(String::new, |record| record.pid.to_string());
    let (level, code, decision, end) = match attempt.result {
        Ok(owner) => {
            record.actingd_pid = Some(owner.pid);
            record.owner_epoch = Some(owner.owner_epoch.clone());
            let decision = Decision::Started {
                method: attempt.method.to_owned(),
                owner,
                log: log_plain,
            };
            record.start_result = Recorded::of(&decision.outcome());
            (
                Level::Warn,
                ActingctlCode::WatchdogStartedRuntime,
                decision,
                vec![("ready_ms", took_ms)],
            )
        }
        Err(open) if open.is(ActingctlCode::WatchdogStartPending) => (
            Level::Info,
            ActingctlCode::WatchdogStartPending,
            Decision::StartPending,
            vec![
                ("log", log_plain),
                ("waited_ms", took_ms),
                ("last_line", start::last_log_line(&start_log)),
            ],
        ),
        Err(failure) => {
            record.start_result = Recorded::of(&failure);
            (
                Level::Error,
                ActingctlCode::WatchdogStartFailed,
                Decision::StartFailed(failure),
                vec![("last_line", start::last_log_line(&start_log))],
            )
        }
    };
    // #503 HALT-1: a start whose method failed or timed out spawned no process and leaves no
    // record; whether a daemon came of it is what the next tick's P answers.
    if attempt.spawned {
        *state = with_start;
    }
    let outcome = decision.outcome();
    let mut fields = vec![("method", attempt.method.to_owned())];
    fields.extend(log::outcome_fields(&outcome));
    fields.push(("previous_epoch", previous_epoch));
    fields.push(("previous_pid", previous_pid));
    fields.extend(
        tick.unsettled
            .iter()
            .map(|operation_id| (UNSETTLED, operation_id.clone())),
    );
    fields.extend(end);
    log::append(directory, finished, level, code, &fields)?;
    Ok(decision)
}

/// Since 0.12.193: records how the start an earlier tick left open ended, when this tick's
/// `decision` tells it (`decide::open_start_end`): its result in its record, as the tick that made
/// it would have, and its line in `watchdog.log`, `watchdog_started_runtime` or
/// `watchdog_start_failed`, with `start_at_unix_ms`, the start it is about. That tick stopped
/// waiting before the start ended, or was itself ended in the middle of it (its record then still
/// names the method it tried first), and wrote neither.
fn settle_open_start(
    tick: &Tick,
    directory: &Path,
    state: &mut WatchdogState,
    decision: &Decision,
    now: u64,
) -> Result<(), Outcome> {
    let window_ms = tick.installation.start_window_ms;
    let Some(end) = decide::open_start_end(decision, state, now, window_ms) else {
        return Ok(());
    };
    // The open start is the last record (`WatchdogState::open_start`).
    let Some(record) = state.starts.last_mut() else {
        return Ok(());
    };
    let (level, code, ended, text) = match end {
        Ok(owner) => {
            record.actingd_pid = Some(owner.pid);
            record.owner_epoch = Some(owner.owner_epoch.clone());
            let started = Decision::Started {
                method: record.method.clone(),
                owner,
                log: record.log.clone(),
            }
            .outcome();
            record.start_result = Recorded::of(&started);
            // When it answered is known only to the tick: at the latest now.
            let within_ms = now.saturating_sub(record.at_unix_ms).to_string();
            (
                Level::Warn,
                ActingctlCode::WatchdogStartedRuntime,
                started,
                ("ready_within_ms", within_ms),
            )
        }
        Err(failure) => {
            record.start_result = Recorded::of(&failure);
            (
                Level::Error,
                ActingctlCode::WatchdogStartFailed,
                Decision::StartFailed(failure).outcome(),
                ("last_line", start::last_log_line(Path::new(&record.log))),
            )
        }
    };
    let mut fields = Vec::new();
    // The record of a start an A/B installation's watchdog left open names its generation.
    if let Some(generation) = record.generation {
        fields.push(("generation", generation.to_string()));
    }
    fields.push(("method", record.method.clone()));
    fields.extend(log::outcome_fields(&ended));
    fields.push(("start_at_unix_ms", record.at_unix_ms.to_string()));
    fields.push(text);
    log::append(directory, now, level, code, &fields)
}

/// Log on change: one line when the decision's code or values differ from the last tick's. #503
/// HALT-1 (ruling B2): a tick whose process probe failed (`watchdog_start_failed` that no start
/// wrote, row 7f) writes its line every time, as every attempt does; until 0.12.87 the repeats of
/// one failure were left out, and 73 ticks in a row wrote nothing.
fn record_decision(
    directory: &Path,
    state: &mut WatchdogState,
    decision: &Decision,
    previous: Option<Recorded>,
    logged: bool,
    now: u64,
) -> Result<(), Outcome> {
    let outcome = decision.outcome();
    let current = Recorded::of(&outcome);
    let probe_failed = matches!(decision, Decision::StartFailed(_));
    if previous.as_ref() == Some(&current) && !logged && !probe_failed {
        return Ok(());
    }
    state.last_decision = Some(current);
    state.decision_since_unix_ms = Some(now);
    if logged {
        return Ok(());
    }
    let after_start = previous
        .as_ref()
        .is_some_and(|previous| previous.is(ActingctlCode::WatchdogStartedRuntime));
    let (level, code, text): (Level, Code, Vec<(&str, String)>) = match decision {
        Decision::RunInProgress
        | Decision::Start
        | Decision::Started { .. }
        | Decision::StartPending => return Ok(()),
        Decision::StartFailed(_) => (
            Level::Error,
            ActingctlCode::WatchdogStartFailed.code(),
            Vec::new(),
        ),
        Decision::Misconfigured(_) => (
            Level::Error,
            ActingctlCode::WatchdogMisconfigured.code(),
            Vec::new(),
        ),
        Decision::Alive {
            started_by_watchdog: false,
            ..
        } => (
            Level::Info,
            ActingctlCode::WatchdogFormalStartObserved.code(),
            Vec::new(),
        ),
        Decision::Alive { .. } if after_start => return Ok(()),
        Decision::Alive { .. } => (
            Level::Info,
            ActingctlCode::WatchdogAlive.code(),
            vec![("started_by_watchdog", "true".to_owned())],
        ),
        Decision::OwnerLockHeld { .. } => (
            Level::Info,
            ActingctlCode::WatchdogOwnerLockHeld.code(),
            Vec::new(),
        ),
        Decision::NeverStarted => (
            Level::Info,
            ActingctlCode::WatchdogNeverStarted.code(),
            Vec::new(),
        ),
        Decision::OwnerRetainedUnconfirmed { .. } => (
            Level::Error,
            ActingctlCode::WatchdogOwnerRetainedUnconfirmed.code(),
            vec![(
                "next",
                "start formally; startup releases a retained owner whose process has exited"
                    .to_owned(),
            )],
        ),
        Decision::FatalHold(terminal) => (
            Level::Error,
            ActingctlCode::WatchdogFatalHold.code(),
            vec![("terminal", terminal.outcome.code().as_str().to_owned())],
        ),
        Decision::FormalClose { .. } => (
            Level::Info,
            ActingctlCode::WatchdogFormalClose.code(),
            Vec::new(),
        ),
        Decision::InstallerBusy => (
            Level::Info,
            ActingctlCode::WatchdogInstallerBusy.code(),
            Vec::new(),
        ),
        Decision::SelectionChanged => (
            Level::Info,
            ActingctlCode::WatchdogSelectionChanged.code(),
            Vec::new(),
        ),
        Decision::InstallerUnfinished { .. } => (
            Level::Warn,
            ActingctlCode::WatchdogInstallerUnfinished.code(),
            Vec::new(),
        ),
        Decision::RuntimeProcessPresent { processes } => (
            Level::Info,
            ActingctlCode::WatchdogRuntimeProcessPresent.code(),
            vec![("pids", pids(processes))],
        ),
        Decision::RuntimeProcessWithoutOwner { processes } => (
            Level::Error,
            ActingctlCode::WatchdogRuntimeProcessWithoutOwner.code(),
            vec![("pids", pids(processes))],
        ),
        Decision::BudgetExhausted { since_unix_ms, .. } => (
            Level::Error,
            ActingctlCode::WatchdogBudgetExhausted.code(),
            exhausted_text(state, *since_unix_ms),
        ),
        // Workflow #378 A6a: every start in the window ended in `runtime_restart_required`.
        Decision::PanicUnrecovered { since_unix_ms, .. } => (
            Level::Error,
            ContractCode::PanicUnrecovered.code(),
            exhausted_text(state, *since_unix_ms),
        ),
        Decision::Grace { .. } => (Level::Info, ActingctlCode::WatchdogGrace.code(), Vec::new()),
    };
    let mut fields = log::outcome_fields(&outcome);
    fields.extend(text);
    log::append(directory, now, level, code, &fields)
}

/// The developer text of a run-out budget's line: how many starts ran it out (until 0.12.193 every
/// start the state kept, older ones too), when each was made, its result and the terminal outcome
/// its own log ends in, and what ends the hold. The line is written once, so it says all of it.
fn exhausted_text(state: &WatchdogState, since_unix_ms: u64) -> Vec<(&'static str, String)> {
    let starts = decide::budget_starts(state, since_unix_ms);
    let ended = starts
        .iter()
        .zip(observe::start_terminals(state, since_unix_ms))
        .map(|(start, terminal)| {
            format!(
                "{} {} ({})",
                log::rfc3339_utc(start.at_unix_ms),
                start.start_result.code,
                terminal.map_or_else(
                    || "no terminal outcome".to_owned(),
                    |terminal| terminal.code().to_string()
                )
            )
        })
        .collect::<Vec<_>>();
    vec![
        ("starts", starts.len().to_string()),
        ("ended", ended.join("; ")),
        (
            "next",
            "the watchdog starts nothing more, however long it waits, until someone starts the \
             Runtime (the Lab's up or restart, a logon script); read these starts' own logs, \
             watchdog\\actingd-<ms>.log, first"
                .to_owned(),
        ),
    ]
}

fn pids(processes: &[decide::RuntimeProcess]) -> String {
    processes
        .iter()
        .map(|process| process.pid.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn processes_json(processes: &[decide::RuntimeProcess]) -> Value {
    Value::Array(
        processes
            .iter()
            .map(|process| json!({ "pid": process.pid, "path": process.path }))
            .collect(),
    )
}

/// The report of a tick: the decision on top and what the tick observed as data.
fn report(tick: &Tick, decision: &Decision, state: &WatchdogState, directory: &Path) -> Report {
    let installation = &tick.installation;
    let journal = match &tick.journal {
        Journal::Record {
            record,
            modified_unix_ms,
        } => json!({
            "schema_version": record.schema_version,
            "owner_epoch": record.owner_epoch,
            "pid": record.pid,
            "started_at_unix_ms": record.started_at_unix_ms,
            "active": record.active,
            "closed_at_unix_ms": record.closed_at_unix_ms,
            "resource_disposition": record.resource_disposition,
            "modified_unix_ms": modified_unix_ms,
        }),
        Journal::Unrecognised { failure } => json!({ "unrecognised": envelope(failure) }),
        Journal::Absent => Value::Null,
    };
    let live_owner = match &tick.live {
        Some(Ok(owner)) => json!({
            "pid": owner.pid,
            "owner_epoch": owner.owner_epoch,
            "started_at_unix_ms": owner.started_at_unix_ms,
            "started_by_watchdog": decide::started_by_watchdog(
                owner,
                &state.starts,
                tick.installation.start_window_ms,
            ),
        }),
        Some(Err(failure)) => json!({ "error": envelope(failure) }),
        None => Value::Null,
    };
    // A fatal hold names its log and terminal outcome: the newest, or (R5b) an earlier
    // owner's (Workflow #378 A6a: it was the FATAL line).
    let terminal = match decision {
        Decision::FatalHold(terminal) => Some(terminal),
        _ => tick.terminal.as_ref(),
    };
    let now = now_unix_ms();
    let data = json!({
        "root": installation.root_plain.display().to_string(),
        // Workflow #390 WD-1: `layout`, and the config the fixed entry gets. Since 0.12.200
        // `layout`, `generation` and `slot` are fixed: every installation is a single-location
        // root, which has no generation and no slot.
        "layout": "single",
        "config": installation.config_plain.display().to_string(),
        "generation": Value::Null,
        "slot": Value::Null,
        "state_root": installation.state_root.display().to_string(),
        "owner_lock": tick.lock.as_str(),
        "journal": journal,
        "runtime_info": tick.runtime_info,
        "live_owner": live_owner,
        "terminal": terminal.map(|terminal| json!({
            "log": terminal.log,
            "outcome": envelope(&terminal.outcome),
        })),
        "writer_lock": tick.writer,
        "processes": tick.processes.as_deref().map(processes_json),
        "budget": {
            "starts_30min": decide::starts_in_budget(state, now),
            "limit": decide::BUDGET_STARTS,
            "exhausted_since_unix_ms": state.exhausted_since_unix_ms,
        },
        "last_start": state.last_start(),
        "formal_start_at_unix_ms": state.formal_start_at_unix_ms,
        "grace_until_unix_ms": state.grace_until_unix_ms,
        "last_tick_unix_ms": state.last_tick_unix_ms,
        "decision_since_unix_ms": state.decision_since_unix_ms,
    });
    let mut report = Report::new(decision.outcome());
    report.data = cli_line::members(data, "data");
    report.insert("log", watchdog_log(directory));
    if let Some(operation_id) = &tick.unsettled {
        report.insert(
            UNSETTLED,
            json!({
                "operation_id": operation_id,
                "next": {"resume": ["op", "resume", operation_id]},
            }),
        );
    }
    if let Some(gate) = &tick.adb_gate {
        let said = gate.said.iter().map(envelope).collect::<Vec<_>>();
        report.insert(
            "adb_gate",
            json!({
                "server_port": installation.adb_gate.server_port,
                "status": gate.status,
                "said": said,
            }),
        );
    }
    report
}

/// A misconfiguration found before the state could be read or written: the decision
/// `watchdog_misconfigured` with the failure as its link. `run-once` writes the line unless the
/// log's last line already names the same failure; `status` writes nothing.
fn misconfigured_report(
    directory: Option<&Path>,
    failure: Outcome,
    write: bool,
    quiet: bool,
) -> Report {
    let failure_code = decide::registered_code(&failure);
    let outcome = Decision::Misconfigured(failure).outcome();
    // Under the task (`quiet`) stderr also lands in watchdog.log: it repeats nothing the log
    // already holds.
    let mut in_log = false;
    // Workflow #434 LAB-4 fix 1: the developer lines go to the caller's sink, before the report.
    let mut developer_before = Vec::new();
    let log = match directory {
        Some(directory) => {
            if write {
                if failure_code.is_some_and(|failure_code| {
                    log::last_line_matches(
                        directory,
                        ActingctlCode::WatchdogMisconfigured.code(),
                        failure_code,
                    )
                }) {
                    in_log = true;
                } else {
                    match log::append(
                        directory,
                        now_unix_ms(),
                        Level::Error,
                        ActingctlCode::WatchdogMisconfigured,
                        &log::outcome_fields(&outcome),
                    ) {
                        Ok(()) => in_log = true,
                        Err(error) => developer_before.push(error),
                    }
                }
            }
            watchdog_log(directory)
        }
        None => Value::Null,
    };
    if quiet && !in_log {
        developer_before.push(outcome.clone());
    }
    let mut report = Report::new(outcome).with("log", log);
    report.developer_before = developer_before;
    report
}

/// `status`'s task section (read-only, through Task Scheduler). A missing task is
/// the attention `watchdog_task_missing`; a disabled or different definition is
/// `watchdog_task_mismatch` with the `names` of what differs; a query that failed is
/// `watchdog_misconfigured` with the failure, which the section also carries as `error`. Since
/// 0.12.205 the section says how long the query took (`query_ms`), whichever way it ended.
fn task_report(root_plain: &Path, attention: &mut Vec<Outcome>) -> Value {
    timed_task_section(root_plain, attention, |name| {
        task::query(name).map(|(registration, _)| registration)
    })
}

/// [`task_report`] with `query` as the query of the named task.
fn timed_task_section(
    root_plain: &Path,
    attention: &mut Vec<Outcome>,
    query: impl FnOnce(&str) -> Result<task::Registration, Outcome>,
) -> Value {
    let name = task::task_name(root_plain);
    let asked_at = Instant::now();
    let queried = query(&name);
    let query_ms = u64::try_from(asked_at.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut section = task_section(root_plain, &name, queried, attention);
    section[QUERY_MS] = json!(query_ms);
    section
}

/// [`task_report`]'s section and attention outcomes for what the query of the task `name`
/// answered.
fn task_section(
    root_plain: &Path,
    name: &str,
    queried: Result<task::Registration, Outcome>,
    attention: &mut Vec<Outcome>,
) -> Value {
    let registration = match queried {
        Ok(registration) => registration,
        Err(failure) => {
            let section = json!({ "task_name": name, "error": envelope(&failure) });
            attention.push(Decision::Misconfigured(failure).outcome());
            return section;
        }
    };
    match registration {
        task::Registration::Absent => {
            attention.push(Outcome::new(ActingctlCode::WatchdogTaskMissing).name(name));
            json!({ "task_name": name, "registered": false })
        }
        task::Registration::Present(definition, run) => {
            let mismatches = task::mismatches(&definition, root_plain);
            if !mismatches.is_empty() {
                attention.push(
                    Outcome::new(ActingctlCode::WatchdogTaskMismatch)
                        .name(name)
                        .names(mismatches.iter().copied()),
                );
            }
            json!({
                "task_name": name,
                "registered": true,
                "command": definition.command,
                "interval": definition.interval,
                "logon_type": definition.logon_type,
                "run_level": definition.run_level.clone().unwrap_or_else(|| task::RUN_LEVEL.to_owned()),
                "enabled": definition.enabled,
                "mismatches": mismatches,
                "status": run.state,
                "last_run_time": run.last_run_time,
                "last_result": run.last_result,
                "next_run_time": run.next_run_time,
            })
        }
    }
}

/// `install`: registers or refreshes the task (`schtasks /Create /XML /F`), then checks what
/// Task Scheduler holds. Its top is `watchdog_installed` (`name`) or the failure.
fn install(root: &Path) -> Report {
    let now = now_unix_ms();
    let installation = match Installation::resolve(root) {
        Ok(installation) => installation,
        Err(failure) => return install_failed(None, failure),
    };
    let root_plain = installation.root_plain.clone();
    let launcher = task::launcher(&root_plain);
    // Workflow #434 LAB-7: the Runtime's fixed entry is the daemon the watchdog starts (row 7f),
    // no longer `runtime\actingctl.exe`, which LAB-7 deleted.
    let entry = root_plain.join("runtime").join(observe::RUNTIME_IMAGE);
    for program in [&entry, &launcher] {
        // Deploy the Runtime and Tools that carry the watchdog first.
        if !program.is_file() {
            let failure = Outcome::new(ActingctlCode::WatchdogLauncherMissing).path(program);
            return install_failed(None, failure);
        }
    }
    match observe::writer_lock(&installation.root) {
        Ok(WriterProbe::Free(guard)) => drop(guard),
        // acsetup holds install\writer.lock: install the watchdog after it finishes.
        Ok(WriterProbe::Busy) => return install_failed(None, Decision::InstallerBusy.outcome()),
        Err(failure) => return install_failed(None, failure),
    }
    let directory = installation.root.join("watchdog");
    if let Err(error) = fs::create_dir_all(&directory) {
        let failure = io_failure(
            ActingctlCode::WatchdogDirectoryUnavailable,
            &directory,
            &error,
            IoOp::CreateDir,
        );
        return install_failed(None, failure);
    }
    // A tick in flight would write state.json behind this rewrite: wait for it, briefly.
    let run_lock = match hold_run_lock(&directory, Duration::from_secs(30)) {
        Ok(run_lock) => run_lock,
        Err(failure) => return install_failed(Some(&directory), failure),
    };
    let installed = install_task(&directory, &root_plain, now);
    drop(run_lock);
    match installed {
        Ok(report) => report,
        Err(failure) => install_failed(Some(&directory), failure),
    }
}

/// `install` under the run lock: a fresh or kept state, the definition, its registration and
/// the check of what Task Scheduler holds.
fn install_task(directory: &Path, root_plain: &Path, now: u64) -> Result<Report, Outcome> {
    let plain = root_plain.display().to_string();
    let mut state = match state::load(directory, &plain) {
        Ok((state, Loaded::Existing | Loaded::Fresh)) => state,
        Ok((state, Loaded::OtherSchema(schema))) => {
            let aside = state::set_aside(directory, now)?;
            log::append(
                directory,
                now,
                Level::Warn,
                ActingctlCode::WatchdogStateReset,
                &[
                    ("schema_version", schema),
                    ("set_aside", aside.display().to_string()),
                ],
            )?;
            state
        }
        // An unreadable state is moved aside: install is an operator's fresh start.
        Err(unreadable) => {
            let from = directory.join(state::STATE_FILE);
            let to = directory.join(format!("{}.unreadable-{now}", state::STATE_FILE));
            state::move_aside(&from, &to)?;
            log::append(
                directory,
                now,
                Level::Warn,
                ActingctlCode::WatchdogStateReset,
                &[
                    ("failure_code", unreadable.code().to_string()),
                    ("set_aside", to.display().to_string()),
                ],
            )?;
            WatchdogState::fresh(&plain)
        }
    };
    // Review L5: the first task tick after an install opens no gap grace.
    state.last_task_tick_end_unix_ms = Some(now);
    state::save(directory, &state)?;
    let user = task::current_user_sid()?;
    let name = task::task_name(root_plain);
    let xml = directory.join(task::TASK_XML);
    let start_boundary = format!("{}Z", &log::rfc3339_utc(now)[..19]);
    fs::write(
        &xml,
        task::utf16le_with_bom(&task::definition_xml(root_plain, &user, &start_boundary)),
    )
    .map_err(|error| {
        io_failure(
            ActingctlCode::WatchdogTaskRegisterFailed,
            &xml,
            &error,
            IoOp::Write,
        )
        .name(&name)
    })?;
    task::register(&name, &observe::plain_path(&xml))?;
    let definition = match task::query(&name)?.0 {
        task::Registration::Present(definition, _) => definition,
        // Task Scheduler holds no task of that name after schtasks /Create.
        task::Registration::Absent => {
            return Err(Outcome::new(ActingctlCode::WatchdogTaskMismatch).name(&name));
        }
    };
    let mismatches = task::mismatches(&definition, root_plain);
    if !mismatches.is_empty() {
        return Err(Outcome::new(ActingctlCode::WatchdogTaskMismatch)
            .name(&name)
            .names(mismatches));
    }
    log::append(
        directory,
        now_unix_ms(),
        Level::Info,
        ActingctlCode::WatchdogInstalled,
        &[("task", name.clone()), ("user", user.clone())],
    )?;
    let data = json!({
        "task_name": name,
        "command": definition.command,
        "interval": definition.interval,
        "logon_type": definition.logon_type,
        "run_level": definition.run_level.clone().unwrap_or_else(|| task::RUN_LEVEL.to_owned()),
        "enabled": definition.enabled,
        "user": user,
        "xml": observe::plain_path(&xml).display().to_string(),
        "log": watchdog_log(directory),
    });
    let mut report = Report::new(Outcome::new(ActingctlCode::WatchdogInstalled).name(&name));
    report.data = cli_line::members(data, "data");
    Ok(report)
}

/// A failed install: the failure on top, or, when it is an info decision (the installer holds
/// its writer lock, a tick holds the run lock), `watchdog_install_refused` caused by it, so the
/// refusal exits 1. Once the watchdog directory exists the failure is also logged.
fn install_failed(directory: Option<&Path>, failure: Outcome) -> Report {
    let outcome = if failure.category() < Category::Error {
        Outcome::new(ActingctlCode::WatchdogInstallRefused).caused_by(failure)
    } else {
        failure
    };
    // Workflow #434 LAB-4 fix 1: the developer line goes to the caller's sink, before the report.
    let mut developer_before = Vec::new();
    let log = match directory {
        Some(directory) => {
            if let Err(error) =
                log::append_outcome(directory, now_unix_ms(), Level::Error, &outcome)
            {
                developer_before.push(error);
            }
            watchdog_log(directory)
        }
        None => Value::Null,
    };
    let mut report = Report::new(outcome).with("log", log);
    report.developer_before = developer_before;
    report
}

/// `uninstall`: `schtasks /Delete /F`. Every file under `<root>\watchdog\` stays. The root
/// need not be a working installation any more. Its top is `watchdog_uninstalled` (`name`), with
/// a `schtasks /End` that did not run as a `secondary` link; otherwise the failure.
fn uninstall(root: &Path) -> Report {
    let resolved = fs::canonicalize(root).or_else(|_| std::path::absolute(root));
    let root_plain = match resolved {
        Ok(path) => observe::plain_path(&path),
        Err(error) => {
            return Report::new(io_failure(
                ActingctlCode::WatchdogRootUnavailable,
                root,
                &error,
                IoOp::Absolute,
            ));
        }
    };
    let name = task::task_name(&root_plain);
    let (registration, other_tasks) = match task::query(&name) {
        Ok(found) => found,
        Err(failure) => return Report::new(failure),
    };
    let was_registered = matches!(registration, task::Registration::Present(..));
    let mut ended = None;
    let mut end_failure = None;
    if was_registered {
        // A tick in flight is ended first; a start it already issued keeps running.
        match task::end(&name) {
            Ok(exit_status) => ended = exit_status,
            Err(failure) => end_failure = Some(failure),
        }
        if let Err(failure) = task::delete(&name) {
            return Report::new(failure);
        }
    }
    let directory = root_plain.join("watchdog");
    // The task is gone; a tick that still holds run.lock is waited for, up to its own limit: the
    // start window and the tick's probes (#411 A66).
    let tick_in_progress = if directory.is_dir() {
        match hold_run_lock(&directory, run_lock_wait(root)) {
            Ok(_) => false,
            Err(failure) if failure.is(ActingctlCode::WatchdogRunInProgress) => true,
            Err(failure) => return Report::new(failure),
        }
    } else {
        false
    };
    if was_registered
        && directory.is_dir()
        && let Err(failure) = log::append(
            &directory,
            now_unix_ms(),
            Level::Info,
            ActingctlCode::WatchdogUninstalled,
            &[("task", name.clone())],
        )
    {
        return Report::new(failure);
    }
    let outcome = Outcome::new(ActingctlCode::WatchdogUninstalled).name(&name);
    let outcome = match end_failure {
        Some(failure) => outcome.link(CauseRelation::Secondary, failure),
        None => outcome,
    };
    Report::new(outcome)
        .with("task_name", json!(name))
        .with("registered", json!(false))
        .with("was_registered", json!(was_registered))
        .with("end", json!(ended))
        .with("tick_in_progress", json!(tick_in_progress))
        .with("other_watchdog_tasks", json!(other_tasks))
}

/// `<root>\watchdog\run.lock`, held exclusively, retried until `wait` has passed. A tick that
/// still holds it then is `watchdog_run_in_progress` (info: `path`, `timeout_ms`); a lock that
/// cannot be opened or taken is `watchdog_run_lock_failed` (`path`).
pub fn hold_run_lock(directory: &Path, wait: Duration) -> Result<File, Outcome> {
    let path = directory.join(RUN_LOCK);
    let failed = |error: &io::Error, op: IoOp| {
        io_failure(ActingctlCode::WatchdogRunLockFailed, &path, error, op)
    };
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|error| failed(&error, IoOp::Open))?;
    let deadline = std::time::Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(500));
            }
            // Run the command again once the tick has ended.
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(Outcome::new(ActingctlCode::WatchdogRunInProgress)
                    .path(&path)
                    .timeout_ms(wait));
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(failed(&error, IoOp::Lock)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A single-location root whose zero-instance config names `<root>\state`.
    fn installation(base: &Path) -> Installation {
        let root = base.join("install");
        let runtime = root.join("runtime");
        for directory in [&runtime, &root.join("state")] {
            fs::create_dir_all(directory).expect("create fixture directory");
        }
        fs::write(runtime.join("BUILD-MANIFEST.json"), b"{}").expect("write the build manifest");
        let config = serde_json::to_vec(&json!({
            "schema_version": "actingcommand.actingd.config.v1",
            "state_root": root.join("state"),
            "bind_host": "127.0.0.1",
            "bind_port": 0,
            "secret_fingerprint_salt": "watchdog-report-test-salt",
            "instances": []
        }))
        .expect("config JSON");
        fs::write(root.join("actingd.config.json"), &config).expect("write config");
        Installation::resolve(&root).expect("the fixture installation")
    }

    /// Workflow #378 A5 (model v2.2 §7.5; design item 1): the report of a status of a live owner
    /// is `actingcommand.watchdog.report.v2`: the decision's envelope as `outcome`, the
    /// attention list of envelopes, the data members (the live owner with
    /// `started_by_watchdog`), and no `decision`, `code`, `exit_code` or `detail` member. The
    /// task section itself comes from Task Scheduler and is not built here.
    #[test]
    fn report_v2_of_a_live_owner_has_its_schema_outcome_and_attention() {
        let base = tempfile::tempdir().expect("tempdir");
        let owner = decide::LiveOwner {
            pid: 4242,
            owner_epoch: "epoch_live".to_owned(),
            started_at_unix_ms: 1_800_000_000_000,
        };
        let tick = Tick {
            installation: installation(base.path()),
            lock: OwnerLock::Locked,
            journal: Journal::Absent,
            live: Some(Ok(owner.clone())),
            terminal: None,
            earlier_terminal: None,
            runtime_info: None,
            writer: None,
            processes: None,
            unsettled: None,
            adb_gate: None,
        };
        let decision = Decision::Alive {
            owner,
            started_by_watchdog: false,
        };
        let state = WatchdogState::fresh("R");
        let directory = base.path().join("install").join("watchdog");
        let mut report = report(&tick, &decision, &state, &directory);
        report.attention.push(
            Outcome::new(ActingctlCode::WatchdogTaskMissing)
                .name("ActingCommand Runtime watchdog 000000000000"),
        );
        assert_eq!(report.exit_code(), 0);
        let line = report.line(Detail::Full).expect("the report line");

        assert_eq!(line["schema_version"], "actingcommand.watchdog.report.v2");
        assert_eq!(
            line["outcome"]["schema_version"],
            "actingcommand.outcome.v1"
        );
        assert_eq!(line["outcome"]["code"], "watchdog_alive");
        assert_eq!(line["outcome"]["category"], "info");
        assert_eq!(line["outcome"]["values"]["owner_epoch"], "epoch_live");
        assert_eq!(line["outcome"]["values"]["pid"], 4242);
        let attention = line["attention"].as_array().expect("the attention list");
        assert_eq!(attention.len(), 1);
        assert_eq!(attention[0]["code"], "watchdog_task_missing");
        assert_eq!(attention[0]["category"], "warning");
        for removed in ["decision", "code", "exit_code", "detail"] {
            assert!(line.get(removed).is_none(), "{removed}: {line}");
        }
        assert_eq!(line["live_owner"]["owner_epoch"], "epoch_live");
        assert_eq!(line["live_owner"]["started_by_watchdog"], false);
        assert_eq!(line["owner_lock"], "locked");
        // Since 0.12.200 the three members the A/B layout filled stay, with the values every
        // single-location root has given.
        assert_eq!(line["layout"], "single");
        assert_eq!(line.get("generation"), Some(&Value::Null));
        assert_eq!(line.get("slot"), Some(&Value::Null));
    }

    /// Since 0.12.205: the `task` section says how long its query took whichever way it ended (a
    /// failure, no task, a task), and the overview's block repeats the time; without a section
    /// the block has no such member.
    #[test]
    fn the_task_section_and_the_overviews_block_say_how_long_the_query_took() {
        let root = Path::new(r"C:\ActingCommand");
        let xml = task::definition_xml(root, "S-1-5-21-1", "2026-10-07T06:50:13Z");
        let answers = [
            Err(Outcome::new(ActingctlCode::WatchdogTaskQueryFailed)),
            Ok(task::Registration::Absent),
            Ok(task::Registration::Present(
                task::parse_definition(&xml),
                task::RunState::default(),
            )),
        ];
        let plain = |outcome: &Outcome| json!(outcome.code().as_str());
        for (answer, said) in answers.into_iter().zip([
            json!(["watchdog_misconfigured"]),
            json!(["watchdog_task_missing"]),
            json!([]),
        ]) {
            let mut report = Report::new(Outcome::new(ActingctlCode::WatchdogNeverStarted));
            assert_eq!(block_of(&report, &plain).get("task_query_ms"), None);
            let mut attention = Vec::new();
            let section = timed_task_section(root, &mut attention, |name| {
                assert_eq!(name, task::task_name(root));
                answer
            });
            assert!(section["query_ms"].is_u64(), "{section}");
            assert_eq!(section["task_name"], task::task_name(root).as_str());
            let took_ms = section["query_ms"].clone();
            report.attention = attention;
            report.insert("task", section);
            let block = block_of(&report, &plain);
            assert_eq!(block["task_query_ms"], took_ms, "{block}");
            assert_eq!(block["attention"], said, "{block}");
        }
    }

    /// Since 0.12.205: a caller that only asks whether the Runtime is alive gets the status's own
    /// decision and nothing of the scheduled task: no `task` section, no attention outcome of it.
    #[test]
    fn an_alive_answer_asks_nothing_of_the_scheduled_task() {
        let base = tempfile::tempdir().expect("tempdir");
        let root = installation(base.path()).root_plain;
        let answered = answer(Asked::Alive, &root, Detail::Full, None);
        assert!(
            answered.outcome.is(ActingctlCode::WatchdogNeverStarted),
            "{}",
            answered.outcome
        );
        let line = answered.line.expect("the report line");
        assert_eq!(line["outcome"]["code"], "watchdog_never_started");
        assert_eq!(line.get("task"), None, "{line}");
        assert_eq!(line["attention"], json!([]), "{line}");
        // The rest of the status is there.
        assert_eq!(line["state"], "absent", "{line}");
        assert_eq!(line["watchdog_starts_24h"], 0, "{line}");
    }
}
