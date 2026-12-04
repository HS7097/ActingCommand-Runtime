// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #479 IOS-APP (`contracts/device-binding.md`, "An iOS handset", "The application
//! commands"): an iOS handset's application commands through `acib`, one child per command, run
//! and read by the runner its frames are taken with ([`super::run_child`]), from the same program,
//! under the same salt and through the same launcher (the registration's [`AcibCaptureSource`]).
//!
//! Workflow #479 IOS-APPSVC-RT (since 0.12.131, the coordinator's ruling): both commands take
//! CoreDevice's application service ([`ACIB_APPLICATION_WAY`]: `acib`'s `--via appservice`,
//! `apps/acib/README.md`, "The application service's way"), never the instruments server's process
//! control. On the phone the two were compared on, an application launched through the process
//! control hung some minutes later, while three launches in a row through the application service
//! did not, and its kill ended the application in each of four stops, the hung one among them.
//!
//! A launch is `acib launch --device-key <key> --key-salt-env <NAME> --bundle <bundle> --via
//! appservice --timeout-ms <deadline>`, without `--relaunch`: an application that already runs is
//! not ended first. A stop is `acib stop --device-key <key> --key-salt-env <NAME> --bundle
//! <bundle> --via appservice --signal kill --timeout-ms <deadline>`: the Runtime always names the
//! way and the signal ([`ACIB_STOP_SIGNAL`]) and never leans on `acib`'s defaults. A restart is a
//! stop, then a launch; a stop that fails, its application still running among the ways, fails the
//! restart and no launch is sent. A stop is done only when its answer says the application does
//! not run (`acib`'s verdict comes from its own looks at the instruments server's list after the
//! signals, whatever the signals were answered).
//!
//! The salt is a variable of the child's environment alone, never an argument. `acib`'s own
//! deadline ([`ACIB_APPLICATION_DEADLINE_MS`]) is below the Runtime's wait
//! ([`ACIB_APPLICATION_WAIT_MS`]), so a child left behind ends by itself. Every failure is one
//! cause ([`IosApplicationProblem`]), with `acib`'s own word of the device, the tunnel or a service
//! inside it ([`AcibProblem`]) and its stage ([`AcibApplicationStage`]) where it answered
//! them; never `acib`'s error text, its standard error, its session number or the command line. A
//! failure whose child ended (its end confirmed) fails that command alone and is not fatal:
//! nothing of it is left to close. A child whose end cannot be confirmed leaves its resources
//! unconfirmed, which fences that instance alone, as a capture's does.

use super::{
    ACIB_ANSWER_LINE_LIMIT_BYTES, ACIB_KEY_SALT_VARIABLE, ACIB_POLL, AcibCaptureSource,
    AcibCommand, ChildEnded, ChildProblem, run_child,
};
use crate::{
    AcibApplicationStage, AcibProblem, DeviceError, DeviceResult, IosApplicationFailure,
    IosApplicationProblem,
};
use actingcommand_contract::{ApplicationLifecycleAction, FencedWrite};
use serde::Deserialize;
use std::path::Path;
use std::time::Duration;

// Workflow #479 IOS-APP: the device crate's gate of this slice (exec gate map row "#479 IOS-APP").
#[cfg(test)]
mod gate_479_ios_app;

/// `acib`'s own deadline for one `launch` or `stop` (`--timeout-ms`), below the Runtime's wait: a
/// child the Runtime could not end ends by itself.
pub const ACIB_APPLICATION_DEADLINE_MS: u64 = 15_000;
/// How long the Runtime waits for one `acib launch` or `acib stop` to end with its answer.
pub const ACIB_APPLICATION_WAIT_MS: u64 = 18_000;
/// The way every launch and every stop the Runtime sends takes (`--via`): CoreDevice's application
/// service, which launches the application and signals its own processes.
pub const ACIB_APPLICATION_WAY: &str = "appservice";
/// The signal every stop the Runtime sends asks the application service to send each of the
/// application's own processes (`--signal`): `kill`, which ends a process at once.
pub const ACIB_STOP_SIGNAL: &str = "kill";

/// The bounds of one application command: `acib`'s own deadline, the Runtime's wait, the cap on
/// the answer's one line and the time between two looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ApplicationBounds {
    deadline_ms: u64,
    wait: Duration,
    line_limit: usize,
    poll: Duration,
}

impl ApplicationBounds {
    /// The Runtime's bounds: [`ACIB_APPLICATION_DEADLINE_MS`], [`ACIB_APPLICATION_WAIT_MS`], a line
    /// of [`ACIB_ANSWER_LINE_LIMIT_BYTES`] and a look every 25 ms, as a capture's.
    const fn runtime() -> Self {
        Self {
            deadline_ms: ACIB_APPLICATION_DEADLINE_MS,
            wait: Duration::from_millis(ACIB_APPLICATION_WAIT_MS),
            line_limit: ACIB_ANSWER_LINE_LIMIT_BYTES,
            poll: ACIB_POLL,
        }
    }
}

/// One `acib` command of an application command: a restart is a stop, then a launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Launch,
    Stop,
}

impl Step {
    const fn verb(self) -> &'static str {
        match self {
            Self::Launch => "launch",
            Self::Stop => "stop",
        }
    }
}

/// `action` on the application `bundle` of the iOS handset whose key is `device_key`, through the
/// `acib` of `source`, admitted by the scheduler's step witness: one child for a launch or a stop,
/// a stop's then a launch's for a restart.
pub fn control_acib_application(
    source: &AcibCaptureSource,
    _witness: &FencedWrite,
    device_key: &str,
    bundle: &str,
    action: ApplicationLifecycleAction,
) -> DeviceResult<()> {
    control_within(
        source,
        device_key,
        bundle,
        action,
        &ApplicationBounds::runtime(),
    )
}

/// [`control_acib_application`] within `bounds`.
fn control_within(
    source: &AcibCaptureSource,
    device_key: &str,
    bundle: &str,
    action: ApplicationLifecycleAction,
    bounds: &ApplicationBounds,
) -> DeviceResult<()> {
    match action {
        ApplicationLifecycleAction::Launch => {
            run_step(source, device_key, bundle, Step::Launch, bounds)
        }
        ApplicationLifecycleAction::Stop => {
            run_step(source, device_key, bundle, Step::Stop, bounds)
        }
        ApplicationLifecycleAction::Restart => {
            run_step(source, device_key, bundle, Step::Stop, bounds)?;
            run_step(source, device_key, bundle, Step::Launch, bounds)
        }
    }
}

/// One `acib` child of `step`: done, or the device error of its one cause.
fn run_step(
    source: &AcibCaptureSource,
    device_key: &str,
    bundle: &str,
    step: Step,
    bounds: &ApplicationBounds,
) -> DeviceResult<()> {
    let Some(program) = source.program().filter(|program| program.is_file()) else {
        return Err(failed(
            step,
            IosApplicationFailure::of(IosApplicationProblem::AcibMissing),
            None,
        ));
    };
    let command = command_of(source, program, device_key, bundle, step, bounds);
    let ended = run_child(
        &*source.launcher,
        &command,
        bounds.wait,
        bounds.poll,
        bounds.line_limit.saturating_add(1),
    )
    .map_err(|refused| {
        failed(
            step,
            IosApplicationFailure::of(application_cause_of(refused.problem)),
            refused.unconfirmed.map(|cleanup| *cleanup),
        )
    })?;
    read_answer(step, ended, bounds).map_err(|failure| failed(step, failure, None))
}

/// The command of `step` on the application `bundle` of the phone whose key is `device_key`: the
/// key and the bundle on the command line, the salt in the child's environment alone, the way of
/// each step and the signal of a stop always named.
fn command_of(
    source: &AcibCaptureSource,
    program: &Path,
    device_key: &str,
    bundle: &str,
    step: Step,
    bounds: &ApplicationBounds,
) -> AcibCommand {
    let way: &[&str] = match step {
        Step::Launch => &["--via", ACIB_APPLICATION_WAY],
        Step::Stop => &["--via", ACIB_APPLICATION_WAY, "--signal", ACIB_STOP_SIGNAL],
    };
    AcibCommand {
        program: program.to_path_buf(),
        arguments: [
            step.verb(),
            "--device-key",
            device_key,
            "--key-salt-env",
            ACIB_KEY_SALT_VARIABLE,
            "--bundle",
            bundle,
        ]
        .into_iter()
        .chain(way.iter().copied())
        .chain(["--timeout-ms"])
        .map(str::to_owned)
        .chain([bounds.deadline_ms.to_string()])
        .collect(),
        environment: vec![(ACIB_KEY_SALT_VARIABLE, source.key_salt.clone())],
    }
}

/// The device error of `failure` of `step`: a fixed text naming the cause and `acib`'s word, never
/// its error text, its standard error, the command line or the salt; not fatal, unless what of the
/// child could not be confirmed (`unconfirmed`) makes it so.
fn failed(
    step: Step,
    failure: IosApplicationFailure,
    unconfirmed: Option<DeviceError>,
) -> DeviceError {
    let message = match failure.acib_problem {
        Some(word) => format!(
            "acib {} failed: {} (acib: {})",
            step.verb(),
            failure.problem.as_str(),
            word.as_str()
        ),
        None => format!("acib {} failed: {}", step.verb(), failure.problem.as_str()),
    };
    let error = DeviceError::transient(message).with_ios_application_failure(failure);
    match unconfirmed {
        Some(cleanup) => error.merge_resource_cleanup(cleanup),
        None => error,
    }
}

/// The application command's cause of what the Runtime saw of a child.
const fn application_cause_of(problem: ChildProblem) -> IosApplicationProblem {
    match problem {
        ChildProblem::NotStarted => IosApplicationProblem::AcibNotStarted,
        ChildProblem::ReadersNotStarted => IosApplicationProblem::AcibReadersNotStarted,
        ChildProblem::AnswerUnreadable => IosApplicationProblem::AcibAnswerUnreadable,
        ChildProblem::ErrorsUnreadable => IosApplicationProblem::AcibErrorsUnreadable,
        ChildProblem::AnswerTooLong => IosApplicationProblem::AcibAnswerTooLong,
        ChildProblem::StateUnreadable => IosApplicationProblem::AcibStateUnreadable,
        ChildProblem::NoAnswerInTime => IosApplicationProblem::AcibNoAnswerInTime,
        ChildProblem::AnswerIncomplete => IosApplicationProblem::AcibAnswerIncomplete,
        ChildProblem::NotEnded => IosApplicationProblem::AcibNotEnded,
    }
}

/// The members of `acib launch`'s and `acib stop`'s line the Runtime reads
/// (`apps/acib/README.md`, "One application" and "The application service's way": the way's
/// line keeps these members and their meaning); every other member is left unread.
#[derive(Deserialize)]
struct AcibApplicationLine {
    problem: Option<String>,
    #[serde(rename = "stage")]
    waited_in: Option<String>,
    installed: Option<bool>,
    pid: Option<u64>,
    running: Option<bool>,
}

/// Whether the answer of `step` (`ended`) says it is done: exactly one line and its line feed; a
/// problem word is its cause; otherwise, of a child that ended with status 0, a launch that names
/// the bundle installed and its pid, or a stop that says the application does not run.
fn read_answer(
    step: Step,
    ended: ChildEnded,
    bounds: &ApplicationBounds,
) -> Result<(), IosApplicationFailure> {
    let of = IosApplicationFailure::of;
    let ChildEnded { output, success } = ended;
    let Some(end) = output
        .iter()
        .take(bounds.line_limit.saturating_add(1))
        .position(|byte| *byte == b'\n')
    else {
        return Err(of(if output.len() > bounds.line_limit {
            IosApplicationProblem::AcibAnswerTooLong
        } else {
            IosApplicationProblem::AcibAnswerIncomplete
        }));
    };
    if end.saturating_add(1) != output.len() {
        // Bytes after the line: no answer of a launch or a stop.
        return Err(of(IosApplicationProblem::AcibAnswerUnreadable));
    }
    let line = serde_json::from_slice::<AcibApplicationLine>(&output[..end])
        .map_err(|_| of(IosApplicationProblem::AcibAnswerUnreadable))?;
    if let Some(word) = line.problem.as_deref() {
        // The stage `acib` names, as the vocabulary's word; one it does not hold names none.
        let stage = line.waited_in.as_deref().and_then(|waited_in| {
            AcibApplicationStage::ALL
                .iter()
                .copied()
                .find(|known| known.as_str() == waited_in)
        });
        return Err(answered(step, word, stage)
            .unwrap_or_else(|| of(IosApplicationProblem::AcibAnswerUnreadable)));
    }
    if !success {
        // It ended otherwise than with its answer (ended by another party).
        return Err(of(IosApplicationProblem::AcibAnswerIncomplete));
    }
    match (step, line.installed, line.pid, line.running) {
        (Step::Launch, Some(true), Some(_), _) | (Step::Stop, _, _, Some(false)) => Ok(()),
        (Step::Stop, _, _, Some(true)) => {
            Err(of(IosApplicationProblem::IosApplicationStillRunning))
        }
        _ => Err(of(IosApplicationProblem::AcibAnswerUnreadable)),
    }
}

/// `acib`'s word `word` of `step` (and the stage it names) as the cause its step names: a word of
/// the application's own steps is a cause of its own, a word of the device, the tunnel or a
/// service inside it maps to that step's cause and is kept beside it. `None` for a word of none
/// of the step's answers.
fn answered(
    step: Step,
    word: &str,
    acib_stage: Option<AcibApplicationStage>,
) -> Option<IosApplicationFailure> {
    let own = match (step, word) {
        (_, "application_lookup_failed") => Some(IosApplicationProblem::IosApplicationLookupFailed),
        (Step::Launch, "not_installed") => Some(IosApplicationProblem::IosApplicationNotInstalled),
        (Step::Launch, "launch_failed") => Some(IosApplicationProblem::IosApplicationLaunchFailed),
        (Step::Stop, "bundle_path_unreadable") => {
            Some(IosApplicationProblem::IosBundlePathUnreadable)
        }
        (Step::Stop, "process_list_failed") => Some(IosApplicationProblem::IosProcessListFailed),
        (Step::Stop, "process_paths_unreadable") => {
            Some(IosApplicationProblem::IosProcessPathsUnreadable)
        }
        (Step::Stop, "application_entry_ambiguous") => {
            Some(IosApplicationProblem::IosApplicationEntryAmbiguous)
        }
        (Step::Stop, "still_running") => Some(IosApplicationProblem::IosApplicationStillRunning),
        _ => None,
    };
    if let Some(problem) = own {
        return Some(IosApplicationFailure {
            problem,
            acib_problem: None,
            acib_stage,
        });
    }
    let acib_problem = AcibProblem::ALL
        .iter()
        .copied()
        .find(|known| known.as_str() == word)?;
    Some(IosApplicationFailure {
        problem: shared_cause_of(step, acib_problem)?,
        acib_problem: Some(acib_problem),
        acib_stage,
    })
}

/// The cause `step` names of `acib`'s word `word` of the device, the tunnel or a service inside
/// it; `None` for a word only a screenshot answers. A launch asks one service inside the tunnel,
/// the application service, so its `service_*` word is that service's. A stop asks the
/// instruments server for its looks and the application service for its signals: its
/// `service_unreachable` and `service_handshake_failed` are the instruments server's (`acib` makes
/// the application service failing there each signal's failure, and the verdict still comes from
/// the looks), and its `service_not_listed` is answered for either service, which the Runtime
/// cannot tell apart; it is read as the instruments server's, the one `acib` looks for first.
/// `acib` answers `service_unreachable` also for a service a lockdown session starts, which the
/// Runtime cannot tell apart either.
const fn shared_cause_of(step: Step, word: AcibProblem) -> Option<IosApplicationProblem> {
    match word {
        AcibProblem::DeviceKeyUnknown | AcibProblem::DeviceNotListed => {
            Some(IosApplicationProblem::IosDeviceNotListed)
        }
        AcibProblem::UsbmuxdUnreachable
        | AcibProblem::UsbmuxdListFailed
        | AcibProblem::PairRecordUnreadable => {
            Some(IosApplicationProblem::IosDeviceServiceUnreachable)
        }
        AcibProblem::NotPaired => Some(IosApplicationProblem::IosNotPaired),
        AcibProblem::LockdownUnreachable
        | AcibProblem::LockdownReadFailed
        | AcibProblem::LockdownValueUnexpected
        | AcibProblem::SessionRefused
        | AcibProblem::ServiceRefused
        | AcibProblem::TunnelFailed
        | AcibProblem::RsdUnreachable
        | AcibProblem::RsdHandshakeFailed => Some(IosApplicationProblem::IosTunnelFailed),
        AcibProblem::ServiceNotListed
        | AcibProblem::ServiceUnreachable
        | AcibProblem::ServiceHandshakeFailed => Some(match step {
            Step::Launch => IosApplicationProblem::IosApplicationServiceFailed,
            Step::Stop => IosApplicationProblem::IosInstrumentsServerFailed,
        }),
        AcibProblem::DeadlinePassed => Some(IosApplicationProblem::AcibDeadlinePassed),
        AcibProblem::CommandLineInvalid
        | AcibProblem::AsyncRuntimeFailed
        | AcibProblem::KeySaltUnusable => Some(IosApplicationProblem::AcibCallRefused),
        AcibProblem::ChannelRefused
        | AcibProblem::ScreenshotFailed
        | AcibProblem::PictureHeaderTruncated
        | AcibProblem::PictureHeaderUnknown => None,
    }
}
