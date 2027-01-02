// SPDX-License-Identifier: AGPL-3.0-only

//! What `actingctl install` reads from the machine, behind one seam (Workflow #421 INST-1): the
//! clock, the running installer and its interface declaration, a work folder, the processes
//! under a root, the programs of a build it runs (check-config, ledger verification, the ledger
//! reader) each within its deadline, the folders start logs lie in, and the test hooks after
//! each journalled step, between the two renames of a swap and before `current.json` is
//! retired. Production is [`SystemHost`]; the tests (`gate_inst1_*`) use fakes with a temporary
//! root.

use super::manifest::{self, Speaks};
use super::runtime::{RuntimeLink, SystemRuntime};
use crate::codes::ActingctlCode;
use crate::watchdog::observe;
use actingcommand_contract::codes::{ContractCode, ContractLocation};
use actingcommand_contract::outcome::{IoOp, Location, Outcome, RawSource};
use actingcommand_lab_ops::devices::{self, AcibCall, AcibRun, AdbRun};
use actingcommand_lab_ops::initiator::Initiator;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The interface declaration this build carries in its manifests (the same file).
const OWN_DECLARATION: &str =
    include_str!("../../../../distribution/windows/component-interfaces.json");
/// The process probe's deadline (the watchdog's).
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

/// The running installer, as an operation's journal names it (`installer {commit, path}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Installer {
    /// The commit its own build manifest names; `None` when the program runs outside a build
    /// (a development build).
    pub(crate) commit: Option<String>,
    pub(crate) path: String,
}

/// A process whose image lies under the root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RunningImage {
    pub(crate) pid: u32,
    pub(crate) path: String,
    /// Whether it serves MCP (`serves_mcp`): its command line holds `mcp-serve`, or (Workflow
    /// #434 LAB-5G6) its image is the Lab's MCP server.
    pub(crate) mcp_serve: bool,
    /// #411 P49 (MCP-ENTRY review L9): the pid of the process that started it, as the operating
    /// system recorded it; the plan reads it to tell an MCP entry's child from a server a client
    /// started itself.
    #[serde(skip)]
    pub(crate) parent_pid: Option<u32>,
}

impl RunningImage {
    /// LAB-DECOUPLE fix 1: whether its image is an `actingcommand-actingd.exe`, by its file name: the
    /// root's Runtime, or a short-lived child a Lab command runs from the same file.
    pub(crate) fn is_daemon(&self) -> bool {
        self.path
            .to_ascii_lowercase()
            .ends_with(&format!("\\{}", super::programs::DAEMON))
    }
}

/// LAB-DECOUPLE fix 1: a running image that keeps an install waiting, as the plan's `running.blocked`
/// and a step's `beside` name it. An `actingcommand-actingd.exe` that is not the root's Runtime (the
/// child of a `check-config`, a `record draft`, a `diagnose`) also says who started it: the parent's
/// process id, and its image when that process runs under the root. Any other image is named as before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Blocked {
    #[serde(flatten)]
    pub(crate) image: RunningImage,
    #[serde(rename = "parent_pid", skip_serializing_if = "Option::is_none")]
    started_by_pid: Option<u32>,
    #[serde(rename = "parent_path", skip_serializing_if = "Option::is_none")]
    started_by_path: Option<String>,
}

impl Blocked {
    /// A running image that would change and may not be renamed.
    pub(crate) fn image(image: RunningImage) -> Self {
        Self {
            image,
            started_by_pid: None,
            started_by_path: None,
        }
    }

    /// An actingd that is not the root's Runtime, its parent looked up among `images`, the processes
    /// under the root.
    pub(crate) fn daemon(image: RunningImage, images: &[RunningImage]) -> Self {
        let started_by_pid = image.parent_pid;
        let started_by_path = images
            .iter()
            .find(|other| Some(other.pid) == started_by_pid)
            .map(|parent| parent.path.clone());
        Self {
            image,
            started_by_pid,
            started_by_path,
        }
    }

    /// Whether a Lab program running under the root started it (`actinglab.exe` or
    /// `actinglab-mcp.exe`, also once an update renamed its file aside): never a Runtime somebody is
    /// starting by hand.
    pub(crate) fn started_by_lab(&self) -> bool {
        self.started_by_path
            .as_deref()
            .and_then(|path| path.rsplit('\\').next())
            .is_some_and(|name| name.to_ascii_lowercase().starts_with("actinglab"))
    }
}

/// A program that ran to its end: its exit code and what it printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ran {
    pub(crate) exit_code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

/// A program that did not run to its end.
#[derive(Debug)]
pub(crate) enum NotRan {
    /// It could not be run or waited for: the OS's failure.
    Failed(Outcome),
    /// Still running at its deadline (INST-1b-F fix round 1, review S1 F4). It was left running,
    /// never killed (the stall rule); `pid` is its process id.
    StillRunning { pid: u32 },
}

/// Workflow #453 S10 fix 1 (review): a program run by [`Host::run_program_ending`] that did not
/// run to its end.
#[derive(Debug)]
pub(crate) enum NotFinished {
    /// It could not be run or waited for: the OS's failure.
    Failed(Outcome),
    /// It was still running at its deadline and was ended there and reaped; what it printed is
    /// not read.
    Ended,
}

pub(crate) trait Host {
    /// The wall clock, in Unix milliseconds: operation ids and the `<ms>` of kept names.
    fn now_unix_ms(&self) -> u64;
    /// The running installer.
    fn installer(&self) -> Installer;
    /// The running installer's interface declaration (party I).
    fn installer_speaks(&self) -> Option<Speaks>;
    /// Where `release verify` extracts the zips (a new folder under it per call).
    fn work_dir(&self) -> PathBuf;
    /// The processes whose image lies under `root`.
    fn processes_under(&self, root: &Path) -> Result<Vec<RunningImage>, Outcome>;
    /// Workflow #434 LAB-3 fix 1: the process id of the running installer itself, whose image a
    /// plan renames aside as it renames `actingctl.exe` (the Lab's rescue module runs from
    /// `<root>\tools\actinglab.exe`); `None` when there is none to match (a test's).
    fn own_pid(&self) -> Option<u32>;
    /// Runs `program` with `arguments` to its end, at most `timeout_ms` milliseconds, and
    /// captures what it printed. A program still running then is left running (never killed)
    /// and answers [`NotRan::StillRunning`]; one that did not run, the OS's failure.
    fn run_program(
        &self,
        program: &Path,
        arguments: &[OsString],
        timeout_ms: u64,
    ) -> Result<Ran, NotRan>;
    /// Workflow #453 S10 fix 1 (review): [`Self::run_program`] for a read-only child that is
    /// ended at its deadline instead of left running: killed, reaped and no longer read
    /// ([`NotFinished::Ended`]; the shared child helper's `run_captured_ending`). Only the rescue
    /// rows `emulators`, `vision manifest` and `vision check` (Workflow #453 S7) and `vision place`
    /// (Workflow #453 S9: the same read-only `actingd vision check`, before its operation and as
    /// its post-check) run a program this way, each a read-only one; every other child keeps the
    /// stall rule.
    fn run_program_ending(
        &self,
        program: &Path,
        arguments: &[OsString],
        timeout_ms: u64,
    ) -> Result<Ran, NotFinished>;
    /// The folders an actingd start of `root` writes its log to.
    fn log_dirs(&self, root: &Path) -> Vec<PathBuf>;
    /// Called after each journalled step of `operation_id` is recorded done. Production never
    /// fails here; a test returns the failure of a crash at that point, and the operation stops
    /// there exactly as if the process had died (the journal and `current.json` stay).
    fn after_step(&self, _operation_id: &str, _step: usize) -> Result<(), Outcome> {
        Ok(())
    }
    /// Called between the two renames of the swap step `step` of `operation_id` (the live file
    /// renamed aside, or, since 0.12.205, of a file that stays in its place, its copy kept; the part
    /// not yet in its place). Production never fails here; a test returns the failure of a crash at
    /// that point.
    fn between_renames(&self, _operation_id: &str, _step: usize) -> Result<(), Outcome> {
        Ok(())
    }
    /// Called when the end of `operation_id` is recorded in its journal and `current.json` is
    /// not yet retired. Production never fails here; a test returns the failure of a crash at
    /// that point.
    fn before_retire(&self, _operation_id: &str) -> Result<(), Outcome> {
        Ok(())
    }
    /// Workflow #463 S3-18 fix round 1: called after `install undo` records the step `step` of
    /// `operation_id` undone. Production never fails here; a test returns the failure of a crash
    /// at that point, and the undo stops there as if the process had died (the journal, its undo
    /// record and `current.json` stay). Workflow #513 B1-H2 fix round 1: also after a refused
    /// apply of `instance add` records a swap it put back undone (`instance_change`), where a
    /// crash leaves the apply's step started for `op resume`.
    fn after_undone(&self, _operation_id: &str, _step: usize) -> Result<(), Outcome> {
        Ok(())
    }
    /// Workflow #421 INST-2: the root's Runtime.
    fn runtime(&self) -> &dyn RuntimeLink;
    /// Waits `ms` milliseconds between two polls (readiness, progress). Production sleeps; a
    /// test moves its clock.
    fn pause_ms(&self, ms: u64);
    /// The available physical memory in MB (guard `memory`, the watchdog's hidden CIM query).
    fn available_memory_mb(&self) -> Result<u64, Outcome>;
    /// The bytes the `actingcommand-actingd.exe` under `root` has read so far (a start's
    /// progress sample); `None` when none runs or the count cannot be read.
    fn runtime_read_bytes(&self, root: &Path) -> Option<u64>;
    /// INST-2 fix round 1 (review S2 M2): the working set, in MB, of the
    /// `actingcommand-actingd.exe` under `root`, which a stop releases; `None` when none runs or
    /// it cannot be read.
    fn runtime_working_set_mb(&self, root: &Path) -> Option<u64>;
    /// #503 INST-DISK: the bytes free to this process on the volume that holds `path` (the state
    /// root), read once by the Runtime's own capacity sampler ([`free_on_volume`]); the read's
    /// failure otherwise.
    fn state_disk_free(&self, path: &Path) -> Result<u64, Outcome>;
    /// Runs the running installer again with `arguments`, detached (`--detach`): through the
    /// watchdog's manual-run method (WMI `Win32_Process.Create`, hidden, no handle of the
    /// caller), in `directory`, its output appended to `log`; its process id.
    fn detach(&self, arguments: &[String], directory: &Path, log: &Path) -> Result<u32, Outcome>;
    /// Workflow #434 LAB-3: the watchdog's answer for the installation at `root` (`status`,
    /// `install`, `uninstall`), as `actingctl watchdog` gives it: the rescue module's `alive`,
    /// `watchdog install` and `watchdog uninstall`.
    fn watchdog(&self, asked: crate::watchdog::Asked, root: &Path) -> crate::watchdog::Answered;
    /// Workflow #434 LAB-3: the rescue module run again with `arguments` (its words without
    /// `--detach`), detached as [`Self::detach`] runs the installer, with each variable of
    /// `environment` set to its value: the initiator word in `ACTINGCOMMAND_INITIATOR` when it is
    /// not the default `Lab-CLI` (contracts/lab-two-entries.md §4.2: the detached process records
    /// the same word) and, Workflow #434 LAB-6S0, for `Lab-MCP` the marker beside it
    /// (`crate::rescue`, `detached_environment`). The program is `actinglab.exe` beside the running
    /// one's file: the CLI's own, or the one beside the Lab's MCP server.
    fn detach_rescue(
        &self,
        arguments: &[String],
        environment: &[(&str, &str)],
        directory: &Path,
        log: &Path,
    ) -> Result<u32, Outcome>;
    /// Workflow #479 INST-H: one run of the install root's `acib` (`acib devices` under the salts
    /// of `call`), which a bind of an iOS handset by its key lists the phones with, as `devices
    /// bind` runs it (`devices::run_acib`). A test answers it.
    fn run_acib(&self, program: &Path, call: &AcibCall) -> AcibRun {
        devices::run_acib(program, call)
    }
    /// Workflow #479 INST-H: one `adb devices -l` of the install root's adb (`devices::run_adb`),
    /// which a bind by key reads to tell a key of the other device system. A test answers it. Since
    /// 0.12.195 on the adb server of `server_port` (the configuration's `adb_gate.server_port`).
    fn run_adb(&self, program: &Path, server_port: u16) -> AdbRun {
        devices::run_adb(program, server_port)
    }
    /// Since 0.12.195: [`Self::run_program`] of the adb at `program`, on the adb server of
    /// `server_port`: started as every adb child is (`actingcommand_contract::adb_child`).
    fn run_adb_program(
        &self,
        program: &Path,
        arguments: &[OsString],
        server_port: u16,
        timeout_ms: u64,
    ) -> Result<Ran, NotRan>;
    /// Since 0.12.195: the one process a connection to 127.0.0.1:`port` reaches now, if any (guard
    /// `adb`: which process the adb server on a port of its own is), by the system's own table. A
    /// program that listens on the same number at another address is not it.
    fn listening_process(&self, port: u16) -> Result<Option<Listener>, Outcome>;
}

/// Since 0.12.196: the process that listens on a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listener {
    pub(crate) pid: u32,
    /// The full path of the file it runs; `None` when the system does not say it (another user's
    /// process).
    pub(crate) program: Option<String>,
}

/// The machine. Workflow #434 LAB-6S2-B1: its Runtime and its watchdog's probe declare the word
/// of the program that runs the command ([`SystemHost::of`]).
pub(crate) struct SystemHost {
    runtime: SystemRuntime,
}

impl SystemHost {
    /// The machine, its Runtime reached with `initiator`: the rescue module's word, or
    /// `actingctl install`'s (`Lab-CLI` since Workflow #434 LAB-6S2-B2; none before, the CLI
    /// channel as on 0.12.58).
    pub(crate) const fn of(initiator: Option<Initiator>) -> Self {
        Self {
            runtime: SystemRuntime::of(initiator),
        }
    }
}

impl Host for SystemHost {
    fn now_unix_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
            })
    }

    fn installer(&self) -> Installer {
        let executable = std::env::current_exe().ok();
        let commit = executable
            .as_deref()
            .and_then(Path::parent)
            .and_then(|directory| manifest::read_manifest(directory).ok())
            .map(|manifest| manifest.commit_sha);
        Installer {
            commit,
            path: executable.map_or_else(String::new, |path| path.display().to_string()),
        }
    }

    fn installer_speaks(&self) -> Option<Speaks> {
        let value: Value = serde_json::from_str(OWN_DECLARATION).ok()?;
        manifest::parse_declaration(&value)
    }

    fn work_dir(&self) -> PathBuf {
        std::env::temp_dir()
    }

    /// The hidden CIM query the watchdog runs, over every process with an image path; the root
    /// travels in an environment variable, never in the script.
    fn processes_under(&self, root: &Path) -> Result<Vec<RunningImage>, Outcome> {
        const SCRIPT: &str = "$ErrorActionPreference = 'Stop'\n\
            $ProgressPreference = 'SilentlyContinue'\n\
            $found = @(Get-CimInstance -ClassName Win32_Process | Where-Object { $_.ExecutablePath } | ForEach-Object { [pscustomobject]@{ pid = [uint32]$_.ProcessId; path = $_.ExecutablePath; mcp = ([string]$_.CommandLine).Contains('mcp-serve'); parent = [uint32]$_.ParentProcessId } })\n\
            [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false\n\
            [Console]::Out.Write((ConvertTo-Json -InputObject $found -Compress -Depth 3))\n";
        let output = crate::watchdog::powershell::run(
            SCRIPT,
            &[],
            PROBE_TIMEOUT,
            ActingctlCode::ProcessProbeFailed,
        )?;
        parse_processes(&output, root)
    }

    fn own_pid(&self) -> Option<u32> {
        Some(std::process::id())
    }

    fn run_program(
        &self,
        program: &Path,
        arguments: &[OsString],
        timeout_ms: u64,
    ) -> Result<Ran, NotRan> {
        run_to_its_end(Command::new(program), program, arguments, timeout_ms)
    }

    fn run_adb_program(
        &self,
        program: &Path,
        arguments: &[OsString],
        server_port: u16,
        timeout_ms: u64,
    ) -> Result<Ran, NotRan> {
        let command = actingcommand_contract::adb_child::adb_command(program, server_port);
        run_to_its_end(command, program, arguments, timeout_ms)
    }

    fn listening_process(&self, port: u16) -> Result<Option<Listener>, Outcome> {
        use actingcommand_host_metrics::{LoopbackListener, loopback_listener, process_image};
        let failed = || Outcome::new(ActingctlCode::ProcessProbeFailed);
        match loopback_listener(port) {
            Ok(LoopbackListener::Process(pid)) => Ok(Some(Listener {
                pid,
                program: process_image(pid).map(|image| image.path),
            })),
            Ok(LoopbackListener::Nobody) => Ok(None),
            // Nobody can say which of them a client reaches.
            Ok(LoopbackListener::Several) => Err(failed()),
            Err(os_error) => Err(failed().caused_by(Outcome::from_io_error(
                &std::io::Error::from_raw_os_error(i32::try_from(os_error).unwrap_or(i32::MAX)),
                IoOp::Inspect,
            ))),
        }
    }

    fn run_program_ending(
        &self,
        program: &Path,
        arguments: &[OsString],
        timeout_ms: u64,
    ) -> Result<Ran, NotFinished> {
        let mut command = Command::new(program);
        command.args(arguments);
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        // A child still running at the deadline is ended there and reaped, and its pipes are no
        // longer read (`child::run_captured_ending`). A reader thread that panicked leaves no OS
        // failure: the program could not be run.
        let captured =
            crate::child::run_captured_ending(command, deadline).map_err(
                |failure| match failure {
                    crate::child::ChildFailure::Ended => NotFinished::Ended,
                    failure => NotFinished::Failed(
                        failure
                            .os_failure()
                            .map(|cause| cause.path(program))
                            .unwrap_or_else(|| {
                                Outcome::new(ActingctlCode::SpawnFailed).path(program)
                            }),
                    ),
                },
            )?;
        Ok(Ran {
            exit_code: captured.status.code(),
            stdout: captured.stdout,
            stderr: captured.stderr,
        })
    }

    fn log_dirs(&self, root: &Path) -> Vec<PathBuf> {
        let mut directories = vec![root.to_path_buf(), root.join("watchdog")];
        directories.extend(observe::console_log_directory());
        directories
    }

    fn runtime(&self) -> &dyn RuntimeLink {
        &self.runtime
    }

    fn pause_ms(&self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn available_memory_mb(&self) -> Result<u64, Outcome> {
        const SCRIPT: &str = "$ErrorActionPreference = 'Stop'\n\
            $ProgressPreference = 'SilentlyContinue'\n\
            $free = [uint64](Get-CimInstance -ClassName Win32_OperatingSystem).FreePhysicalMemory\n\
            [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false\n\
            [Console]::Out.Write((ConvertTo-Json -InputObject ([pscustomobject]@{ free_kb = $free }) -Compress))\n";
        let output = crate::watchdog::powershell::run(
            SCRIPT,
            &[],
            PROBE_TIMEOUT,
            ActingctlCode::ProcessProbeFailed,
        )?;
        let value: Value = serde_json::from_str(output.trim()).map_err(|error| {
            Outcome::new(ActingctlCode::ProcessProbeFailed)
                .caused_by(super::files::json_failure(&error))
        })?;
        value["free_kb"]
            .as_u64()
            .map(|kb| kb / 1024)
            .ok_or_else(|| Outcome::new(ActingctlCode::ProcessProbeFailed))
    }

    fn runtime_read_bytes(&self, root: &Path) -> Option<u64> {
        actingd_counter(root, "read")
    }

    fn runtime_working_set_mb(&self, root: &Path) -> Option<u64> {
        actingd_counter(root, "ws").map(|bytes| bytes / (1024 * 1024))
    }

    fn state_disk_free(&self, path: &Path) -> Result<u64, Outcome> {
        free_on_volume(path)
    }

    fn detach(&self, arguments: &[String], directory: &Path, log: &Path) -> Result<u32, Outcome> {
        detach_with_wmi(&running_program()?, arguments, &[], directory, log)
    }

    fn watchdog(&self, asked: crate::watchdog::Asked, root: &Path) -> crate::watchdog::Answered {
        crate::watchdog::answer(
            asked,
            root,
            crate::cli_line::detail().unwrap_or(actingcommand_contract::outcome::Detail::Full),
            self.runtime.initiator(),
        )
    }

    fn detach_rescue(
        &self,
        arguments: &[String],
        environment: &[(&str, &str)],
        directory: &Path,
        log: &Path,
    ) -> Result<u32, Outcome> {
        let program = running_program()?
            .with_file_name(format!("{LAB_PROGRAM}{}", std::env::consts::EXE_SUFFIX));
        // The start itself cannot tell: the shell it creates would answer a pid, write "not found"
        // into the log and run nothing. So a program that is not there is refused here, before
        // anything starts, and the caller is never told "detached" of a run that cannot begin.
        if !program.is_file() {
            let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
            return Err(super::files::os_failure(&program, &missing, IoOp::Open));
        }
        detach_with_wmi(&program, arguments, environment, directory, log)
    }
}

/// Runs `command`, a start of `program`, with `arguments` to its end within `timeout_ms`, and
/// captures what it printed ([`Host::run_program`]).
fn run_to_its_end(
    mut command: Command,
    program: &Path,
    arguments: &[OsString],
    timeout_ms: u64,
) -> Result<Ran, NotRan> {
    command.args(arguments);
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    // A child still running at the deadline keeps running (`child` never kills one). A reader
    // thread that panicked leaves no OS failure: the program could not be run.
    let captured =
        crate::child::run_captured(command, deadline).map_err(|failure| match failure {
            crate::child::ChildFailure::StillRunning { pid } => NotRan::StillRunning { pid },
            failure => NotRan::Failed(
                failure
                    .os_failure()
                    .map(|cause| cause.path(program))
                    .unwrap_or_else(|| Outcome::new(ActingctlCode::SpawnFailed).path(program)),
            ),
        })?;
    Ok(Ran {
        exit_code: captured.status.code(),
        stdout: captured.stdout,
        stderr: captured.stderr,
    })
}

/// Workflow #434 LAB-6S0: the program a detached run of the rescue module starts, beside the
/// running program's file. In `actinglab.exe` it is the running program; in the Lab's MCP server,
/// which serves the module in its own process, it is the `actinglab.exe` beside the server, the
/// program its `serve` children run.
const LAB_PROGRAM: &str = "actinglab";

/// The running program's file; one the OS cannot name is the failure to open it.
fn running_program() -> Result<PathBuf, Outcome> {
    std::env::current_exe()
        .map_err(|error| super::files::os_failure(Path::new("actinglab.exe"), &error, IoOp::Open))
}

/// #503 INST-DISK: the free space of the volume that holds `path`, read by the Runtime's own
/// capacity sampler (`actingcommand_host_metrics::sample_capacity`,
/// `contracts/capacity-admission.md`): the nearest existing ancestor of `path` resolved to its
/// actual volume, through junctions and other reparse points, then the bytes available to this
/// process on that volume, quotas included. A read that fails is [`capacity_failure`].
fn free_on_volume(path: &Path) -> Result<u64, Outcome> {
    let target = actingcommand_host_metrics::CapacityTarget {
        path: path.to_path_buf(),
    };
    let sampled = actingcommand_host_metrics::sample_capacity(std::slice::from_ref(&target));
    match sampled.into_iter().next() {
        Some(sample) => sample.available_bytes.map_err(|failure| {
            capacity_failure(failure.operation, failure.raw_os_error, &failure.detail)
        }),
        // The sampler answers one sample per target; none would be no read at all.
        None => Err(capacity_failure(
            ContractLocation::SampleCapacity.location(),
            None,
            "no capacity sample",
        )),
    }
}

/// #503 INST-DISK: a capacity read that failed, as the Runtime's capacity record keeps it:
/// `foreign_os_error` with the sampler's step as `operation`, the OS error number when it gave one,
/// and its text.
fn capacity_failure(operation: Location, os_error: Option<i32>, detail: &str) -> Outcome {
    let outcome = Outcome::new(ContractCode::ForeignOsError)
        .raw_source(RawSource::Os)
        .operation(operation);
    let outcome = match os_error {
        Some(number) => outcome.os_error(number),
        None => outcome,
    };
    outcome.raw_text(detail)
}

/// One counter (`read`: the bytes read so far, `ws`: the working set in bytes) of the
/// `actingcommand-actingd.exe` under `root`, by the watchdog's hidden CIM query; `None` when none
/// runs or the query fails.
fn actingd_counter(root: &Path, member: &str) -> Option<u64> {
    const SCRIPT: &str = "$ErrorActionPreference = 'Stop'\n\
            $ProgressPreference = 'SilentlyContinue'\n\
            $found = @(Get-CimInstance -ClassName Win32_Process -Filter \"Name='actingcommand-actingd.exe'\" | Where-Object { $_.ExecutablePath } | ForEach-Object { [pscustomobject]@{ pid = [uint32]$_.ProcessId; path = $_.ExecutablePath; read = [uint64]$_.ReadTransferCount; ws = [uint64]$_.WorkingSetSize } })\n\
            [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false\n\
            [Console]::Out.Write((ConvertTo-Json -InputObject $found -Compress -Depth 3))\n";
    let output = crate::watchdog::powershell::run(
        SCRIPT,
        &[],
        PROBE_TIMEOUT,
        ActingctlCode::ProcessProbeFailed,
    )
    .ok()?;
    let value: Value = serde_json::from_str(output.trim()).ok()?;
    let rows = match value {
        Value::Array(rows) => rows,
        Value::Null => Vec::new(),
        row => vec![row],
    };
    let prefix = format!(
        "{}\\",
        super::files::plain(root)
            .trim_end_matches('\\')
            .to_lowercase()
    );
    rows.iter()
        .filter(|row| {
            row["path"]
                .as_str()
                .is_some_and(|path| path.to_lowercase().starts_with(&prefix))
        })
        .find_map(|row| row[member].as_u64())
}

/// `--detach`: `program` (the running installer, or for the rescue module `actinglab.exe` beside
/// it) with `arguments`, through WMI `Win32_Process.Create` (hidden, no handle of the caller), in
/// `directory`, its output appended to `log`. Workflow #434 LAB-3: a process WMI creates does not
/// take the caller's environment, so each variable of `environment` (the rescue module's
/// initiator word, when it is not the default, and since Workflow #434 LAB-6S0 the marker beside
/// `Lab-MCP`) is set for the program by the command line itself
/// (`set "ACTINGCOMMAND_INITIATOR=<word>"&& `); each is a constant of the closed list, never a
/// caller's text, and is held to the same unsafe characters as the words.
fn detach_with_wmi(
    program: &Path,
    arguments: &[String],
    environment: &[(&str, &str)],
    directory: &Path,
    log: &Path,
) -> Result<u32, Outcome> {
    const SCRIPT: &str = "$ErrorActionPreference = 'Stop'\n\
            $ProgressPreference = 'SilentlyContinue'\n\
            $startup = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{ ShowWindow = [uint16]0; PriorityClass = [uint32]32 }\n\
            $result = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $env:AC_INSTALL_LINE; CurrentDirectory = $env:AC_INSTALL_DIR; ProcessStartupInformation = $startup }\n\
            [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false\n\
            [Console]::Out.Write((ConvertTo-Json -InputObject ([pscustomobject]@{ return_value = [int]$result.ReturnValue; pid = [uint32]$result.ProcessId }) -Compress))\n";
    let program = super::files::plain(program);
    let log_text = super::files::plain(log);
    let words = std::iter::once(program.as_str())
        .chain(arguments.iter().map(String::as_str))
        .chain(std::iter::once(log_text.as_str()))
        .chain(
            environment
                .iter()
                .flat_map(|&(variable, value)| [variable, value]),
        );
    for word in words {
        if word.contains(CMD_UNSAFE) {
            return Err(Outcome::new(ActingctlCode::WatchdogWmiPathUnsafe).path(word));
        }
    }
    let shell = std::env::var("ComSpec").unwrap_or_else(|_| {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
        format!(r"{root}\System32\cmd.exe")
    });
    let quoted = arguments
        .iter()
        .map(|word| format!("\"{word}\""))
        .collect::<Vec<_>>()
        .join(" ");
    let declared = environment
        .iter()
        .map(|(variable, value)| format!("set \"{variable}={value}\"&& "))
        .collect::<String>();
    let line =
        format!("\"{shell}\" /d /s /c \"{declared}\"{program}\" {quoted} 1>>\"{log_text}\" 2>&1\"");
    let line = std::ffi::OsString::from(line);
    let directory = directory.as_os_str();
    let output = crate::watchdog::powershell::run(
        SCRIPT,
        &[
            ("AC_INSTALL_LINE", line.as_os_str()),
            ("AC_INSTALL_DIR", directory),
        ],
        PROBE_TIMEOUT,
        ActingctlCode::WmiStartFailed,
    )?;
    let value: Value = serde_json::from_str(output.trim()).map_err(|error| {
        Outcome::new(ActingctlCode::WmiStartFailed).caused_by(super::files::json_failure(&error))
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

/// cmd metacharacters that a quoted word of a detached command line cannot carry safely (the
/// watchdog's set).
const CMD_UNSAFE: &[char] = &['&', '|', '<', '>', '^', '%', '!', '"'];

/// The probe's rows whose image lies under `root` (case-insensitive, by the root's plain
/// spelling); a row without a pid is the probe's failure.
pub(crate) fn parse_processes(output: &str, root: &Path) -> Result<Vec<RunningImage>, Outcome> {
    let failed = || Outcome::new(ActingctlCode::ProcessProbeFailed);
    let value: Value = if output.trim().is_empty() {
        Value::Array(Vec::new())
    } else {
        serde_json::from_str(output.trim())
            .map_err(|error| failed().caused_by(super::files::json_failure(&error)))?
    };
    let rows = match value {
        Value::Array(rows) => rows,
        Value::Null => Vec::new(),
        row => vec![row],
    };
    let prefix = format!(
        "{}\\",
        super::files::plain(root)
            .trim_end_matches('\\')
            .to_lowercase()
    );
    let mut images = Vec::new();
    for row in rows {
        let pid = row["pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
            .ok_or_else(failed)?;
        let Some(path) = row["path"].as_str() else {
            continue;
        };
        if path.to_lowercase().starts_with(&prefix) {
            images.push(RunningImage {
                pid,
                path: path.to_owned(),
                mcp_serve: serves_mcp(row["mcp"].as_bool().unwrap_or(false), path),
                parent_pid: row["parent"]
                    .as_u64()
                    .and_then(|parent| u32::try_from(parent).ok()),
            });
        }
    }
    Ok(images)
}

/// Workflow #434 LAB-5G6 (the coordinator's ruling of 2026-11-12 on board #434): the image name of
/// the Lab's MCP server, which serves MCP whatever its command line.
const MCP_SERVER_IMAGE: &str = "actinglab-mcp.exe";

/// Whether the process whose image is `path` serves MCP: its command line holds `mcp-serve`
/// (`command_line_serves`, as the probe reads it: `actingctl.exe mcp-serve`), or, Workflow #434
/// LAB-5G6, its image is the Lab's MCP server `actinglab-mcp.exe`, by its file name, also while it
/// runs on a file an update renamed aside (`actinglab-mcp.exe.old-<ms>`).
fn serves_mcp(command_line_serves: bool, path: &str) -> bool {
    let name = Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    command_line_serves
        || name
            .strip_prefix(MCP_SERVER_IMAGE)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}
