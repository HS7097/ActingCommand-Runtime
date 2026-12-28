// SPDX-License-Identifier: AGPL-3.0-only

//! Row 7f: starting the Runtime through the fixed entry `<root>\runtime\actingcommand-actingd.exe`
//! with a hidden window, outside the caller's job, with stdout and stderr in a log (X3).
//!
//! - A task tick (`--from-task`) uses CreateProcess with `CREATE_NO_WINDOW |
//!   CREATE_BREAKAWAY_FROM_JOB`; only when the job denies breakaway (os error 5) does it fall
//!   back to WMI. Its stdio is NUL and the watchdog log, so nothing it inherits can hold a
//!   caller (review M4).
//! - A manual run uses WMI `Win32_Process.Create` only: no handle of the caller's terminal
//!   reaches the Runtime, which is never started inside the caller's job.
//!
//! `--config` names the root's configuration (review M3). The fixed entry gets neither variable an A/B
//! installation's launcher handed a selection in: no build since 0.12.200 reads them, one placed back
//! by a rollback may. Both methods run the Runtime at normal priority (review M5).
//!
//! Workflow #389 MCP-10: `actingctl start` and `restart` start through the same manual method,
//! for a root's configuration or for a verification root's explicit one ([`Target`]).
//!
//! Workflow #378 A5: a failed start is one outcome: `entry_missing`, `log_create_failed`,
//! `spawn_failed`, `watchdog_wmi_path_unsafe`, `wmi_start_failed`, `process_probe_failed`,
//! `exited_during_startup` or `start_timeout`, with its values and the OS's or PowerShell's
//! failure as its link.
//!
//! Workflow #382 A-4 (test plan v2.2 APPS-I3): what a tick reaches beyond its own files goes
//! through [`TickSeams`]: the host's process list and boot time, the spawn of the fixed entry,
//! the started process's state, the owner's health probe and the clock. [`System`] is the
//! machine; the tick tests put a fake in its place, so a whole tick runs in memory.

use super::decide::{CLOCK_SLACK_MS, LiveOwner, OwnerLock};
use super::observe::{self, HostProbe, Installation, RUNTIME_IMAGE};
use super::powershell::{self, CREATE_NO_WINDOW};
use super::{io_failure, json_failure};
use crate::codes::ActingctlCode;
use crate::process_probe::pid_alive;
use actingcommand_adb_gate_link::{Kept, RulesFor};
use actingcommand_contract::outcome::{IoOp, Outcome};
use actingcommand_contract::{INSTALL_ROOT_ENV, INSTALL_SELECTION_ENV};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_runtime_config::adb_gate::AdbGateConfig;
use serde_json::Value;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
const ACCESS_DENIED: i32 = 5;
const POLL_INTERVAL: Duration = Duration::from_millis(500);
const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);
/// cmd metacharacters that a quoted path still cannot carry safely.
const CMD_UNSAFE: &[char] = &['&', '|', '<', '>', '^', '%', '!', '"'];

/// One start: the method it used and the answering owner, or the start's failure. Since 0.12.193 a
/// task tick that stopped waiting before the start ended gets `watchdog_start_pending` there: the
/// process runs on and a later tick sees how the start ended (`decide::open_start_end`).
pub struct Attempt {
    pub method: &'static str,
    pub result: Result<LiveOwner, Outcome>,
    /// #503 HALT-1: whether a process was spawned. A start that failed before any process
    /// existed (the fixed entry missing, the log not created, the method refused, failed or
    /// timed out) spawned none, and a tick's start counts against the budget only when it did.
    pub spawned: bool,
}

/// Workflow #382 A-4 (test plan v2.2 APPS-I3): the watchdog's seams to the machine.
pub trait TickSeams {
    /// The wall clock, in Unix milliseconds.
    fn now_unix_ms(&self) -> u64;
    /// The monotonic clock the readiness window is measured on.
    fn monotonic(&self) -> Duration;
    /// Waits one readiness poll.
    fn pause(&self, interval: Duration);
    /// P and the last boot time (`observe::host_probe`).
    fn host_probe(&self, root_plain: &Path) -> Result<HostProbe, Outcome>;
    /// Spawns the fixed entry `entry` with stdout and stderr in `log` (created as `log_file`):
    /// the method it used and the started process, or the failed start, which spawned no process.
    fn spawn(
        &self,
        target: &Target<'_>,
        entry: &Path,
        log_file: File,
        log: &Path,
        from_task: bool,
    ) -> Result<(&'static str, Box<dyn StartedProcess>), Attempt>;
    /// The health probe: the owner that holds the owner lock of `state_root` and answers, if
    /// one does.
    fn answering_owner(&self, state_root: &Path) -> Option<LiveOwner>;
    /// Workflow #434 LAB-6S2-B1: the word every probe of the tick declares
    /// (`observe::probe_config`); `None`, the CLI channel without a word as on 0.12.58, unless the
    /// seams say otherwise.
    fn initiator(&self) -> Option<Initiator> {
        None
    }
    /// Since 0.12.196 (`contracts/runtime-watchdog.md`, "The adb gate"): looks after the adb gate of
    /// the installation at `root_plain`, as the section `gate` of its configuration has it, starts it
    /// where it does not stand, and (since 0.12.197) has it judge by that section's rules. A tick calls
    /// it only while the adb server is not on adb's own port and no Runtime holds the owner lock; seams
    /// without a gate say nothing of one.
    fn keep_adb_gate(&self, _root_plain: &Path, _gate: &AdbGateConfig) -> Kept {
        Kept::default()
    }
    /// How that gate stands, asked and nothing done: what a tick calls while a Runtime holds the owner
    /// lock.
    fn look_at_adb_gate(&self, _root_plain: &Path, _server_port: u16) -> Kept {
        Kept::default()
    }
}

/// A started process, as the readiness wait sees it.
pub trait StartedProcess {
    fn state(&mut self) -> Result<StartedState, Outcome>;
}

/// Whether a started process still runs.
pub enum StartedState {
    Running,
    /// The breakaway child exited, with its exit code when it has one.
    Exited(Option<i32>),
    /// The breakaway child's state cannot be read: it no longer counts as starting.
    Unreadable(std::io::Error),
    /// The `cmd` that WMI created, named by its pid, is gone.
    Gone(u32),
}

/// The machine: the system clocks, the CIM probe, CreateProcess or WMI, and the Runtime client.
pub struct System {
    origin: Instant,
    /// Workflow #434 LAB-6S2-B1: the word its health probe declares.
    initiator: Option<Initiator>,
}

/// The machine's seams, with the monotonic clock read from here on; its health probe declares
/// no word, the CLI channel as on 0.12.58 ([`system_as`]). Workflow #434 LAB-6S2-B2: the
/// programs use it only where no probe of the Runtime is made (a status's host probe, the rescue
/// module's spawn).
pub fn system() -> System {
    system_as(None)
}

/// Workflow #434 LAB-6S2-B1: [`system`], its health probe declaring `initiator`: `Lab-看门狗` for
/// actingwatch's tick, the word of the Lab program that starts the Runtime or reads the
/// watchdog's status, `Lab-CLI` for actingctl's (since LAB-6S2-B2; none before).
pub fn system_as(initiator: Option<Initiator>) -> System {
    System {
        origin: Instant::now(),
        initiator,
    }
}

impl TickSeams for System {
    fn now_unix_ms(&self) -> u64 {
        observe::unix_ms(SystemTime::now())
    }

    fn monotonic(&self) -> Duration {
        self.origin.elapsed()
    }

    fn pause(&self, interval: Duration) {
        thread::sleep(interval);
    }

    fn host_probe(&self, root_plain: &Path) -> Result<HostProbe, Outcome> {
        observe::host_probe(root_plain)
    }

    fn spawn(
        &self,
        target: &Target<'_>,
        entry: &Path,
        log_file: File,
        log: &Path,
        from_task: bool,
    ) -> Result<(&'static str, Box<dyn StartedProcess>), Attempt> {
        if from_task {
            match spawn_breakaway(target, entry, log_file) {
                Ok(child) => Ok(spawned("breakaway", child)),
                Err(error) if error.raw_os_error() == Some(ACCESS_DENIED) => {
                    match spawn_wmi(target, entry, log) {
                        Ok(pid) => Ok(spawned("wmi", WmiCmd(pid))),
                        Err(failure) => Err(failed("wmi", failure)),
                    }
                }
                Err(error) => Err(failed(
                    "breakaway",
                    io_failure(ActingctlCode::SpawnFailed, entry, &error, IoOp::Spawn),
                )),
            }
        } else {
            drop(log_file);
            match spawn_wmi(target, entry, log) {
                Ok(pid) => Ok(spawned("wmi", WmiCmd(pid))),
                Err(failure) => Err(failed("wmi", failure)),
            }
        }
    }

    fn answering_owner(&self, state_root: &Path) -> Option<LiveOwner> {
        match observe::owner_journal(state_root) {
            Ok((OwnerLock::Locked, _)) => {
                observe::live_owner(state_root, Some(HEALTH_TIMEOUT), self.initiator).ok()
            }
            _ => None,
        }
    }

    fn initiator(&self) -> Option<Initiator> {
        self.initiator
    }

    fn keep_adb_gate(&self, root_plain: &Path, gate: &AdbGateConfig) -> Kept {
        actingcommand_adb_gate_link::keep(
            root_plain.to_owned(),
            gate.server_port,
            &gate.rules,
            RulesFor::WhoeverStands,
        )
    }

    fn look_at_adb_gate(&self, root_plain: &Path, server_port: u16) -> Kept {
        actingcommand_adb_gate_link::look(root_plain.to_owned(), server_port)
    }
}

/// A spawn's method and its started process.
fn spawned(
    method: &'static str,
    process: impl StartedProcess + 'static,
) -> (&'static str, Box<dyn StartedProcess>) {
    (method, Box::new(process))
}

/// The breakaway child (the fixed entry); its exit ends the start.
impl StartedProcess for Child {
    fn state(&mut self) -> Result<StartedState, Outcome> {
        Ok(match self.try_wait() {
            Ok(Some(status)) => StartedState::Exited(status.code()),
            Ok(None) => StartedState::Running,
            Err(error) => StartedState::Unreadable(error),
        })
    }
}

/// The `cmd` that WMI created; it lives as long as the fixed entry it runs.
struct WmiCmd(u32);

impl StartedProcess for WmiCmd {
    fn state(&mut self) -> Result<StartedState, Outcome> {
        Ok(if pid_alive(self.0)? {
            StartedState::Running
        } else {
            StartedState::Gone(self.0)
        })
    }
}

/// A start that failed before any process existed.
fn failed(method: &'static str, failure: Outcome) -> Attempt {
    Attempt {
        method,
        result: Err(failure),
        spawned: false,
    }
}

// --- Workflow #389 MCP-10 (begin): the start's inputs, shared with `actingctl start`. ---
/// What one start needs: the root (working directory, fixed entry), the config handed to the
/// fixed entry, the state root whose owner answers, and how long readiness may take.
pub struct Target<'a> {
    pub root_plain: &'a Path,
    pub config_plain: &'a Path,
    pub state_root: &'a Path,
    pub ready_timeout: Duration,
}

impl<'a> Target<'a> {
    /// The tick's target: the installation's configuration and its start window (#411 A66,
    /// `watchdog.start_window_ms`).
    pub fn of(installation: &'a Installation) -> Self {
        Self {
            root_plain: &installation.root_plain,
            config_plain: &installation.config_plain,
            state_root: &installation.state_root,
            ready_timeout: Duration::from_millis(installation.start_window_ms),
        }
    }

    pub fn entry(&self) -> PathBuf {
        self.root_plain.join("runtime").join(RUNTIME_IMAGE)
    }
}

/// The checks of a manual start that need no spawn, so `restart` refuses before it stops
/// anything: the fixed entry is a file (`entry_missing`), and no path the WMI start carries
/// holds a cmd metacharacter (`watchdog_wmi_path_unsafe`; start the Runtime formally).
pub fn preflight(target: &Target<'_>) -> Result<(), Outcome> {
    let entry = target.entry();
    if !entry.is_file() {
        return Err(Outcome::new(ActingctlCode::EntryMissing).path(&entry));
    }
    match [entry.as_path(), target.config_plain, target.root_plain]
        .into_iter()
        .find(|path| path.to_string_lossy().contains(CMD_UNSAFE))
    {
        Some(unsafe_path) => {
            Err(Outcome::new(ActingctlCode::WatchdogWmiPathUnsafe).path(unsafe_path))
        }
        None => Ok(()),
    }
}

/// A tick's start. `wait_until`, on the seams' monotonic clock, is when a task tick stops waiting
/// for it (`decide::TICK_WAIT_MS`); without one it is waited for through its whole window.
pub fn start(
    seams: &dyn TickSeams,
    installation: &Installation,
    log: &Path,
    spawn_at_unix_ms: u64,
    from_task: bool,
    wait_until: Option<Duration>,
) -> Attempt {
    start_with(
        seams,
        &Target::of(installation),
        log,
        spawn_at_unix_ms,
        from_task,
        wait_until,
    )
}
// --- Workflow #389 MCP-10 (end). ---

/// A start on the machine (`actingctl start` and `restart`). Workflow #434 LAB-6S2-B1: its
/// readiness probe declares `initiator` ([`system_as`]).
pub fn start_target(
    installation: &Target<'_>,
    log: &Path,
    spawn_at_unix_ms: u64,
    from_task: bool,
    initiator: Option<Initiator>,
) -> Attempt {
    start_with(
        &system_as(initiator),
        installation,
        log,
        spawn_at_unix_ms,
        from_task,
        None,
    )
}

fn start_with(
    seams: &dyn TickSeams,
    installation: &Target<'_>,
    log: &Path,
    spawn_at_unix_ms: u64,
    from_task: bool,
    wait_until: Option<Duration>,
) -> Attempt {
    let entry = installation.entry();
    let method = if from_task { "breakaway" } else { "wmi" };
    if !entry.is_file() {
        return failed(
            method,
            Outcome::new(ActingctlCode::EntryMissing).path(&entry),
        );
    }
    let file = match OpenOptions::new().write(true).create_new(true).open(log) {
        Ok(file) => file,
        Err(error) => {
            return failed(
                method,
                io_failure(ActingctlCode::LogCreateFailed, log, &error, IoOp::Create),
            );
        }
    };
    let (method, started) = match seams.spawn(installation, &entry, file, log, from_task) {
        Ok(started) => started,
        Err(attempt) => return attempt,
    };
    Attempt {
        method,
        result: wait_ready(
            seams,
            installation,
            started,
            log,
            spawn_at_unix_ms,
            wait_until,
        ),
        spawned: true,
    }
}

fn spawn_breakaway(installation: &Target<'_>, entry: &Path, log: File) -> std::io::Result<Child> {
    let stderr = log.try_clone()?;
    Command::new(entry)
        .arg("--config")
        .arg(installation.config_plain)
        .current_dir(installation.root_plain)
        .env_remove(INSTALL_ROOT_ENV)
        .env_remove(INSTALL_SELECTION_ENV)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(stderr)
        .creation_flags(
            CREATE_NO_WINDOW
                | CREATE_BREAKAWAY_FROM_JOB
                | CREATE_NEW_PROCESS_GROUP
                | NORMAL_PRIORITY_CLASS,
        )
        .spawn()
}

/// X3 literally: `Win32_Process.Create` with `ShowWindow = 0` and normal priority, through
/// `cmd /d /s /c` so stdout and stderr are appended to the log. A path with a cmd
/// metacharacter is `watchdog_wmi_path_unsafe`; every other failure is `wmi_start_failed`
/// (with `return_value` when `Win32_Process.Create` refused, or `pid` out of range).
fn spawn_wmi(installation: &Target<'_>, entry: &Path, log: &Path) -> Result<u32, Outcome> {
    const SCRIPT: &str = "$ErrorActionPreference = 'Stop'\n\
        $ProgressPreference = 'SilentlyContinue'\n\
        $shell = if ($env:ComSpec) { $env:ComSpec } else { Join-Path $env:SystemRoot 'System32\\cmd.exe' }\n\
        $line = '\"{0}\" /d /s /c \"\"{1}\" --config \"{2}\" 1>>\"{3}\" 2>&1\"' -f $shell, $env:AC_WD_ENTRY, $env:AC_WD_CONFIG, $env:AC_WD_LOG\n\
        $startup = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{ ShowWindow = [uint16]0; PriorityClass = [uint32]32 }\n\
        $result = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $line; CurrentDirectory = $env:AC_WD_ROOT; ProcessStartupInformation = $startup }\n\
        [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false\n\
        [Console]::Out.Write((ConvertTo-Json -InputObject ([pscustomobject]@{ return_value = [int]$result.ReturnValue; pid = [uint32]$result.ProcessId }) -Compress))\n";
    let log = observe::plain_path(log);
    let paths = [
        ("AC_WD_ENTRY", entry),
        ("AC_WD_CONFIG", installation.config_plain),
        ("AC_WD_LOG", log.as_path()),
        ("AC_WD_ROOT", installation.root_plain),
    ];
    if let Some((_, unsafe_path)) = paths
        .iter()
        .find(|(_, path)| path.to_string_lossy().contains(CMD_UNSAFE))
    {
        return Err(Outcome::new(ActingctlCode::WatchdogWmiPathUnsafe).path(unsafe_path));
    }
    let environment = paths
        .iter()
        .map(|(name, path)| (*name, path.as_os_str()))
        .collect::<Vec<_>>();
    let output = powershell::run(
        SCRIPT,
        &environment,
        Duration::from_secs(60),
        ActingctlCode::WmiStartFailed,
    )?;
    let value: Value = serde_json::from_str(output.trim()).map_err(|error| {
        Outcome::new(ActingctlCode::WmiStartFailed).caused_by(json_failure(&error))
    })?;
    match (value["return_value"].as_i64(), value["pid"].as_u64()) {
        (Some(0), Some(pid)) if pid > 0 => {
            u32::try_from(pid).map_err(|_| Outcome::new(ActingctlCode::WmiStartFailed).pid(pid))
        }
        (Some(return_value), _) => {
            Err(Outcome::new(ActingctlCode::WmiStartFailed).return_value(return_value))
        }
        (None, _) => Err(Outcome::new(ActingctlCode::WmiStartFailed)),
    }
}

/// Ready when the owner lock is held and runtime-info names an owner that started after the
/// spawn and answers. The process is never terminated here, like acsetup's own start. A start
/// that ends first is `exited_during_startup` (`log`, the child's `exit_code` or the cmd's
/// `pid`); one that does not answer in time is `start_timeout` (`log`, `timeout_ms`; the
/// process is left running). Past `wait_until` a start that is still going on is left so, too:
/// `watchdog_start_pending`, after at least one look at it.
fn wait_ready(
    seams: &dyn TickSeams,
    installation: &Target<'_>,
    mut started: Box<dyn StartedProcess>,
    log: &Path,
    spawn_at_unix_ms: u64,
    wait_until: Option<Duration>,
) -> Result<LiveOwner, Outcome> {
    let deadline = seams.monotonic().saturating_add(installation.ready_timeout);
    let exited = || Outcome::new(ActingctlCode::ExitedDuringStartup).log(log);
    loop {
        if let Some(owner) = seams.answering_owner(installation.state_root)
            && owner.started_at_unix_ms >= spawn_at_unix_ms.saturating_sub(CLOCK_SLACK_MS)
        {
            return Ok(owner);
        }
        let ended = match started.state()? {
            StartedState::Running => None,
            StartedState::Exited(Some(exit_code)) => Some(exited().exit_code(exit_code)),
            StartedState::Exited(None) => Some(exited()),
            // The child's state is unavailable: it no longer counts as starting.
            StartedState::Unreadable(error) => {
                Some(exited().caused_by(Outcome::from_io_error(&error, IoOp::Wait)))
            }
            StartedState::Gone(pid) => Some(exited().pid(pid)),
        };
        if let Some(ended) = ended {
            return Err(ended);
        }
        let now = seams.monotonic();
        if now >= deadline {
            return Err(Outcome::new(ActingctlCode::StartTimeout)
                .log(log)
                .timeout_ms(installation.ready_timeout));
        }
        if wait_until.is_some_and(|until| now >= until) {
            return Err(Outcome::new(ActingctlCode::WatchdogStartPending));
        }
        seams.pause(POLL_INTERVAL);
    }
}

/// The log's terminal outcome (Workflow #378 A6a: it was the FATAL line), else its last
/// non-empty line: developer text for the start's failure line in `watchdog.log` and on stderr,
/// never an interface value.
pub fn last_log_line(log: &Path) -> String {
    let mut tail = Vec::new();
    let read = File::open(log).and_then(|mut file| {
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(64 * 1024)))?;
        file.read_to_end(&mut tail)
    });
    if let Err(error) = read {
        return format!("log unreadable: {error}");
    }
    let tail = String::from_utf8_lossy(&tail);
    observe::terminal_outcome(&tail, None)
        .map(|outcome| outcome.to_string())
        .or_else(|| {
            tail.lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .map(|line| line.trim().to_owned())
        })
        .map_or_else(
            || "the log is empty".to_owned(),
            |line| format!("log: {line}"),
        )
}
