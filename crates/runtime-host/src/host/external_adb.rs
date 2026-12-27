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

use super::external_step::{ExternalSteps, StepDisposition};
use super::*;
use actingcommand_contract::external_adb::{
    ADB_GUARD_ADB_ENV, ADB_GUARD_DEVICE_ENV, ADB_GUARD_REFUSALS_ENV, ADB_GUARD_SERVER_PORT_ENV,
    RefusedAdbCommand,
};
use actingcommand_contract::outcome::{FileState, IoOp};
use actingcommand_device::{AdbServerProcess, AdbServerSystem};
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
    /// Another process is in its place, `process_id`, or none.
    Changed { process_id: Option<u32> },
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
        (StepDisposition::Answer(_), AdbServerEnd::Changed { process_id }) => {
            StepDisposition::AdbServerChanged { process_id }
        }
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

/// The failure of a step during which the adb server changed: `process_id` the process that listens
/// in its place, none when none does.
pub(crate) fn adb_server_changed(
    operation_label: &str,
    runner: &str,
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
            .external_runner(runner);
        match process_id {
            Some(process_id) => outcome.pid(process_id),
            None => outcome,
        }
    })
}

impl HostShared {
    /// Once the tree of a step's program ended, however it ended: reads the adb server again, then
    /// records a change of it and what the guard refused (`refusals`, its file, read and taken
    /// away), each told in the daemon's log too. What became of the server; the failure of a
    /// record is the run's.
    pub(super) fn settle_step_adb(
        &self,
        operation_label: &str,
        runner: &str,
        server: &AdbServerWatch<'_>,
        refusals: &Path,
        links: &EventLinksDraft,
    ) -> Result<AdbServerEnd, RequestFailure> {
        let end = server.end();
        if let AdbServerEnd::Changed { process_id } = end {
            self.record_external_step(
                EventSeverity::Error,
                adb_server_changed(operation_label, runner, process_id).outcome(),
                links.clone(),
            )?;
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
    /// changed.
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
            StepDisposition::AdbServerChanged { process_id } => Some(
                super::external_step::run_failure(adb_server_changed(
                    "external", runner, process_id,
                ))
                .error
                .code(),
            ),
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
