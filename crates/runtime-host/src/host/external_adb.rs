// SPDX-License-Identifier: AGPL-3.0-only

//! The adb of an external step (since 0.12.194; `contracts/linear-steps.md`, "External steps", "The
//! adb guard"; the owner's ruling of 12-27: an external program does not touch adb): the host's
//! half of it.
//!
//! - **What a program is handed** ([`handed_device`], [`without_own_adb`], [`guard_environment`]):
//!   the adb guard of the installed Tools wherever the Runtime hands an adb (the placeholder
//!   `{adb_path}`, and an argument that is the instance's own adb, the configuration's fixed ones
//!   included), and the variables the guard reads: the instance's own adb, the one device lent, the
//!   adb server's port and the file for what it refused. A `proxy` program reaches no device and
//!   gets none of them.
//! - **No guard, no step** ([`ExternalSteps::adb_guard`]): the guard is checked before any layer of
//!   a run whose package has an external step, and again at the step.
//! - **What the guard refused** ([`read_refusals`]) is counted from its file in the runner's
//!   working directory once the program's tree ended, one warning `external_adb_command_refused`
//!   for each command and class; it fails nothing.
//! - **The adb server** ([`AdbServerWatch`]) is read right before the program starts and right after
//!   its tree ended, however it ended. Another process, or none, in its place is
//!   `external_adb_server_changed`: recorded, told in the daemon's log, and the end of a step that
//!   ended by an answer of its own ([`settled_disposition`]); a step that ended by a stop or a
//!   fence of its run keeps that end. Nothing here starts or ends a server.
//! - **A server that cannot be told** (`external_adb_server_unknown`, the daemon's log alone) is
//!   said at the start of a Runtime that names a runner ([`HostShared::check_adb_server_on_start`]),
//!   and each time a step is refused for it or fails by it.
//! - **Held for a person**: a scheduled run that a step ended by either (the server changed,
//!   [`super::external_step::holding_failure`]; it could not be told, [`adb_server_untold`]) pauses
//!   its task at this first failure, and so does one that no guard was ready for
//!   ([`adb_guard_unready`]), which is a line of the daemon's log too. Another run could drop every
//!   connection again, or meet the same server or the same installation; none is the task's
//!   device's fault, so no rerun and no restart of it helps.

use super::external_step::{ExternalSteps, StepDisposition};
use super::*;
use actingcommand_contract::external_adb::{
    ADB_GUARD_ADB_ENV, ADB_GUARD_DEVICE_ENV, ADB_GUARD_REFUSALS_ENV, ADB_GUARD_SERVER_PORT_ENV,
    RefusedAdbCommand,
};
use actingcommand_contract::outcome::{FileState, IoOp};
use actingcommand_device::{AdbServerProcess, AdbServerSystem, SystemAdbServer, adb_server_port};
use actingcommand_execution_kernel::{ExternalRunStage, ExternalRunnerDevice, ExternalStepAnswer};
use std::io::BufRead;

/// The most bytes of the guard's file read: far more than a program that is refused over and over
/// for its whole run leaves.
const MAX_REFUSAL_BYTES: u64 = 16 * 1024 * 1024;

/// A path as other programs take it: a drive's path without the `\\?\` a canonical one begins with.
fn plain_path(path: &str) -> &str {
    path.strip_prefix(r"\\?\")
        .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
        .unwrap_or(path)
}

impl ExternalSteps {
    /// The adb guard of the installed Tools, checked now; else its state (`missing` for a Runtime
    /// that runs from no install root).
    pub(super) fn adb_guard(&self) -> Result<String, FileState> {
        let install_root = self.install_root().ok_or(FileState::Missing)?;
        let guard = actingcommand_runtime_config::adb_guard(install_root)?;
        guard
            .to_str()
            .map(|path| plain_path(path).to_owned())
            .ok_or(FileState::Unreadable)
    }
}

/// The instance's device as an external program is handed it: `own` with the guard for its adb.
pub(crate) fn handed_device(own: &ExternalRunnerDevice, guard: &str) -> ExternalRunnerDevice {
    ExternalRunnerDevice {
        adb_path: guard.to_owned(),
        address: own.address.clone(),
    }
}

/// `argument` with the guard for the instance's own adb `own_adb`, where the argument is that path
/// or ends with it after a `=`; every other argument as it is. The configuration's fixed arguments
/// may name the adb, and the program is handed them by the Runtime all the same.
pub(crate) fn without_own_adb(argument: String, own_adb: &str, guard: &str) -> String {
    let own_adb = plain_path(own_adb);
    if !Path::new(own_adb).is_absolute() {
        return argument;
    }
    // Both keep a text's length in bytes.
    let spelled = |text: &str| text.replace('/', "\\").to_ascii_lowercase();
    let compared = spelled(&argument);
    let Some(before) = compared.strip_suffix(&spelled(own_adb)) else {
        return argument;
    };
    let before = before.strip_suffix(r"\\?\").unwrap_or(before);
    if !before.is_empty() && !before.ends_with('=') {
        return argument;
    }
    format!("{}{guard}", &argument[..before.len()])
}

/// The variables a `lent` program starts with, which the guard reads: `own` the instance's own adb
/// and its device, the port of the adb server the Runtime's own commands use, and the file the
/// guard leaves its refusals in.
pub(crate) fn guard_environment(
    own: &ExternalRunnerDevice,
    server_port: u16,
    refusals: &str,
) -> Vec<(String, String)> {
    [
        (ADB_GUARD_ADB_ENV, own.adb_path.clone()),
        (ADB_GUARD_DEVICE_ENV, own.address.clone()),
        (ADB_GUARD_SERVER_PORT_ENV, server_port.to_string()),
        (ADB_GUARD_REFUSALS_ENV, refusals.to_owned()),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .collect()
}

/// How often the guard refused each command, by class, from its file; none for no file. A line that
/// is none of the guard's (the folder is the program's too) counts for nothing.
pub(crate) fn read_refusals(file: &Path) -> std::io::Result<BTreeMap<RefusedAdbCommand, u64>> {
    let mut refused = BTreeMap::new();
    let opened = match fs::File::open(file) {
        Ok(opened) => opened,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(refused),
        Err(error) => return Err(error),
    };
    let lines = std::io::BufReader::new(std::io::Read::take(opened, MAX_REFUSAL_BYTES));
    for line in lines.split(b'\n') {
        let line = line?;
        if let Some(command) = std::str::from_utf8(&line)
            .ok()
            .and_then(RefusedAdbCommand::of_line)
        {
            *refused.entry(command).or_insert(0) += 1;
        }
    }
    Ok(refused)
}

/// Where the host reads the machine's adb server: what reads it and the port it listens on, which
/// the adb guard is handed too.
#[derive(Clone)]
pub(super) struct AdbServerSource {
    system: Arc<dyn AdbServerSystem + Send + Sync>,
    port: u16,
}

impl AdbServerSource {
    pub(super) fn new(system: Arc<dyn AdbServerSystem + Send + Sync>, port: u16) -> Self {
        Self { system, port }
    }

    /// The system's own read, on the port the Runtime's own adb commands use.
    pub(super) fn of_this_machine() -> Self {
        Self::new(Arc::new(SystemAdbServer), adb_server_port())
    }

    pub(super) const fn port(&self) -> u16 {
        self.port
    }

    /// The server as it is now, to be read again once a step's program ended.
    pub(super) fn watch(&self) -> Result<AdbServerWatch<'_>, u32> {
        AdbServerWatch::begin(self.system.as_ref(), self.port)
    }
}

/// The machine's adb server as it was right before an external program started.
pub(crate) struct AdbServerWatch<'a> {
    system: &'a dyn AdbServerSystem,
    port: u16,
    before: Option<AdbServerProcess>,
}

/// What became of the adb server while an external program ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdbServerEnd {
    /// It is the same process (or none was there before either).
    Same,
    /// Another process is in the place of `replaced`: `process_id`, or none.
    Changed {
        replaced: u32,
        process_id: Option<u32>,
    },
    /// The system did not say which process it is, with this error.
    Unread { os_error: u32 },
}

impl<'a> AdbServerWatch<'a> {
    /// The server that listens on `port` now; the system's error when it does not say.
    pub(crate) fn begin(system: &'a dyn AdbServerSystem, port: u16) -> Result<Self, u32> {
        Ok(Self {
            system,
            port,
            before: system.listening(port)?,
        })
    }

    /// Whether a server was there to watch.
    pub(crate) const fn found(&self) -> bool {
        self.before.is_some()
    }

    /// Reads the server again.
    pub(crate) fn end(&self) -> AdbServerEnd {
        let Some(before) = self.before else {
            return AdbServerEnd::Same;
        };
        match self.system.listening(self.port) {
            Ok(Some(now)) if before.is_same(&now) => AdbServerEnd::Same,
            Ok(now) => AdbServerEnd::Changed {
                replaced: before.process_id,
                process_id: now.map(|process| process.process_id),
            },
            Err(os_error) => AdbServerEnd::Unread { os_error },
        }
    }
}

/// What the host does with a step that ended as `own` says once `server` was read: a step that
/// ended by an answer fails by the server's change, or by the read of the server that failed;
/// a stop, a fence, a refused lend or a gate of the run stays its end.
pub(crate) fn settled_disposition(own: StepDisposition, server: AdbServerEnd) -> StepDisposition {
    match (own, server) {
        (
            StepDisposition::Answer(_),
            AdbServerEnd::Changed {
                replaced,
                process_id,
            },
        ) => StepDisposition::AdbServerChanged {
            replaced,
            process_id,
        },
        (StepDisposition::Answer(_), AdbServerEnd::Unread { os_error }) => {
            StepDisposition::Answer(ExternalStepAnswer::WaitFailed {
                stage: ExternalRunStage::AdbServer,
                os_error: Some(os_error),
                io_kind: None,
            })
        }
        (own, _) => own,
    }
}

/// Whether `outcome`, a run's failure, is an external step that ended for want of the adb server's
/// process: it was not found, or the system did not say it, before the program started
/// (`external_run_spawn_failed`) or after it ended (`external_run_wait_failed`), each at the stage
/// `adb_server`.
pub(crate) fn adb_server_untold(outcome: &Outcome) -> bool {
    ended_at(outcome, ExternalRunStage::AdbServer)
}

/// Whether `outcome`, a run's failure, is one for want of a ready adb guard
/// (`external_run_spawn_failed` at the stage `adb_guard`), before any layer of the run or at the
/// step's recheck: the installed Tools are at fault, not the device.
pub(crate) fn adb_guard_unready(outcome: &Outcome) -> bool {
    ended_at(outcome, ExternalRunStage::AdbGuard)
}

/// Whether `outcome` names `stage` as where its external step ended.
fn ended_at(outcome: &Outcome, stage: ExternalRunStage) -> bool {
    outcome
        .value("external_run_stage")
        .and_then(serde_json::Value::as_str)
        == Some(stage.as_str())
}

/// The failure of a step during which the adb server changed: `replaced` the process it was before,
/// `process_id` the one that listens in its place, none when none does. The two tell a person
/// whether it was this step or somebody else's restart of the server.
pub(crate) fn adb_server_changed(
    operation_label: &str,
    runner: &str,
    replaced: u32,
    process_id: Option<u32>,
) -> RuntimeHostError {
    RuntimeHostError::request(
        HostCode::ExternalAdbServerChanged,
        HostLocation::RunExternalStep,
        RuntimeErrorCode::BackendOperationFailed,
    )
    .with_outcome_values(|outcome| {
        let outcome = outcome
            .pack_operation_id(operation_label)
            .external_runner(runner)
            .replaced_pid(replaced);
        match process_id {
            Some(process_id) => outcome.pid(process_id),
            None => outcome,
        }
    })
}

impl HostShared {
    /// Reads the machine's adb server once at the start of a Runtime whose configuration names an
    /// external runner: one that is not found, or that the system does not name, is one warning in
    /// the daemon's log. Nothing is refused for it: each step reads the server anew. Only a failure
    /// the Runtime does not survive (the configuration's lock) is the error.
    pub(super) fn check_adb_server_on_start(&self) -> RuntimeHostResult<()> {
        let runners = match self.external_runners_in_effect() {
            Ok(runners) => runners,
            Err(error) if error.is_fatal() => return Err(error),
            // A section that does not read refuses each run that reads it, which says so.
            Err(_) => return Ok(()),
        };
        if runners.runners().is_empty() {
            return Ok(());
        }
        match self.external_steps.adb_server().watch() {
            Ok(watch) if watch.found() => {}
            untold => self.warn_adb_server_untold(untold.err(), None),
        }
        Ok(())
    }

    /// One warning in the daemon's log that the machine's adb server is not known: `os_error` the
    /// system's, none when nothing listens on the port; `step` the operation and the runner of the
    /// step it refused or failed, none at the start. The ledger holds that step's own failure.
    pub(super) fn warn_adb_server_untold(&self, os_error: Option<u32>, step: Option<(&str, &str)>) {
        let mut outcome = Outcome::new(HostCode::ExternalAdbServerUnknown)
            .adb_port(self.external_steps.adb_server().port());
        if let Some((operation_label, runner)) = step {
            outcome = outcome
                .pack_operation_id(operation_label)
                .external_runner(runner);
        }
        if let Some(os_error) = os_error {
            outcome = outcome.os_error(os_error);
        }
        self.fatal.report_warning(&outcome);
    }

    /// Once the tree of a step's program ended, however it ended: reads the adb server again, then
    /// records a change of it and what the guard refused (`refusals`, its file, read and taken
    /// away), each told in the daemon's log too, as is a server the system does not name now. What
    /// became of the server; the failure of a record is the run's.
    pub(super) fn settle_step_adb(
        &self,
        operation_label: &str,
        runner: &str,
        server: &AdbServerWatch<'_>,
        refusals: &Path,
        links: &EventLinksDraft,
    ) -> Result<AdbServerEnd, RequestFailure> {
        let end = server.end();
        match end {
            AdbServerEnd::Same => {}
            AdbServerEnd::Changed {
                replaced,
                process_id,
            } => self.record_external_step(
                EventSeverity::Error,
                adb_server_changed(operation_label, runner, replaced, process_id).outcome(),
                links.clone(),
            )?,
            AdbServerEnd::Unread { os_error } => {
                self.warn_adb_server_untold(Some(os_error), Some((operation_label, runner)));
            }
        }
        let refused = match read_refusals(refusals) {
            Ok(refused) => refused,
            // What was refused cannot be told: said in the daemon's log, and the step goes on, as a
            // refusal fails nothing.
            Err(error) => {
                self.fatal
                    .report_warning(&Outcome::from_io_error(&error, IoOp::Read).path(refusals));
                BTreeMap::new()
            }
        };
        for (command, count) in refused {
            self.warn_external_step(
                Outcome::new(HostCode::ExternalAdbCommandRefused)
                    .pack_operation_id(operation_label)
                    .external_runner(runner)
                    .subcommand(command.word)
                    .adb_refusal(command.refusal)
                    .count(count),
                links.clone(),
            )?;
        }
        match fs::remove_file(refusals) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => self
                .fatal
                .report_warning(&Outcome::from_io_error(&error, IoOp::Remove).path(refusals)),
        }
        Ok(end)
    }
}

/// Test builds: the host's settling of a step's adb with the refusals and the server a test gives.
#[cfg(test)]
impl RuntimeHost {
    /// Settles a step of `runner` that ended as `own` says, as [`HostShared::settle_step_adb`] and
    /// the step's end do: the disposition, and the code the run then fails with when the server
    /// changed, which holds a scheduled run's task.
    pub(crate) fn settle_step_adb_for_test(
        &self,
        runner: &str,
        own: StepDisposition,
        server: &AdbServerWatch<'_>,
        refusals: &Path,
    ) -> RuntimeHostResult<(StepDisposition, Option<&'static str>)> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::LendInstanceForTest)?;
        let end = shared
            .settle_step_adb(
                "external",
                runner,
                server,
                refusals,
                &EventLinksDraft::default(),
            )
            .map_err(|failure| *failure.error)?;
        let settled = settled_disposition(own, end);
        let failed = match settled {
            StepDisposition::AdbServerChanged {
                replaced,
                process_id,
            } => Some(adb_server_changed("external", runner, replaced, process_id).code()),
            _ => None,
        };
        Ok((settled, failed))
    }

    /// The adb guard as a run's question and a step's recheck read it.
    pub(crate) fn adb_guard_for_test(&self) -> RuntimeHostResult<Result<String, FileState>> {
        Ok(self
            .shared_ref(crate::codes::test_spellings::TestLocation::LendInstanceForTest)?
            .external_steps
            .adb_guard())
    }
}
