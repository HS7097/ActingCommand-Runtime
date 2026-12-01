// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 IOS-APP (contracts/device-binding.md, "An iOS handset", "The application
// commands"; the coordinator's work order rd-1123/brief-479-ios-app.md, its tests of the three
// commands): `acib` is scripted as a child behind the launcher, as the capture's gate scripts it;
// the scripted child's time is its own (`pause` adds to `elapsed`), so no clock is read here. Each
// command's success, and its failures: the application still running after a stop, no `acib`,
// and a child that does not answer in time. The key is a neutral fake; no identifier of a phone
// exists anywhere here.

use super::*;
use crate::{
    AcibKeySalt, AcibLauncher, AcibProcess, DeviceErrorSeverity, DeviceResourceCloseOutcome,
    DeviceResourceClosePhase, DeviceResourceKind, DeviceResourceQuiescence,
};
use std::collections::VecDeque;
use std::io::{self, Cursor, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const KEY: &str = "sha256:4790a9a10000000000000000000000000000000000000000000000000000a9a1";
const SALT: &str = "neutral-installation-secret-ios-app";
const BUNDLE: &str = "com.example.neutral";

/// One scripted `acib`: what it prints, whether it ends by itself (`Some(success)`) or hangs
/// (`None`), and whether its end can be confirmed.
struct Script {
    output: Vec<u8>,
    status: Option<bool>,
    end_confirmed: bool,
}

impl Script {
    fn answering(line: &str, success: bool) -> Self {
        Self {
            output: format!("{line}\n").into_bytes(),
            status: Some(success),
            end_confirmed: true,
        }
    }

    fn hanging(end_confirmed: bool) -> Self {
        Self {
            output: Vec::new(),
            status: None,
            end_confirmed,
        }
    }
}

/// What a scripted launch saw of its command.
struct Launched {
    arguments: Vec<String>,
    environment: Vec<(&'static str, String)>,
    debug: String,
}

#[derive(Default)]
struct ScriptedLauncher {
    scripts: Mutex<VecDeque<Script>>,
    launched: Mutex<Vec<Launched>>,
    ends: AtomicUsize,
}

impl ScriptedLauncher {
    fn with(scripts: Vec<Script>) -> Arc<Self> {
        Arc::new(Self {
            scripts: Mutex::new(scripts.into()),
            ..Self::default()
        })
    }

    /// The arguments of every child started, in order.
    fn arguments(&self) -> Vec<Vec<String>> {
        self.launched
            .lock()
            .expect("launches")
            .iter()
            .map(|launched| launched.arguments.clone())
            .collect()
    }
}

/// The scripted launcher behind an `Arc`, as the source holds its launcher.
struct Shared(Arc<ScriptedLauncher>);

impl AcibLauncher for Shared {
    fn launch(&self, command: &AcibCommand) -> io::Result<Box<dyn AcibProcess>> {
        self.0.launched.lock().expect("launches").push(Launched {
            arguments: command.arguments.clone(),
            environment: command
                .environment
                .iter()
                .map(|(name, salt)| (*name, salt.expose().to_owned()))
                .collect(),
            debug: format!("{command:?}"),
        });
        let script = self
            .0
            .scripts
            .lock()
            .expect("scripts")
            .pop_front()
            .expect("a script for every launch");
        Ok(Box::new(Scripted {
            script,
            ended_by_runtime: false,
            waited: Duration::ZERO,
            launcher: Arc::clone(&self.0),
        }))
    }
}

struct Scripted {
    script: Script,
    ended_by_runtime: bool,
    waited: Duration,
    launcher: Arc<ScriptedLauncher>,
}

impl AcibProcess for Scripted {
    fn output(&mut self) -> Option<Box<dyn Read + Send>> {
        let output = std::mem::take(&mut self.script.output);
        Some(Box::new(Cursor::new(output)))
    }

    fn errors(&mut self) -> Option<Box<dyn Read + Send>> {
        Some(Box::new(Cursor::new(b"NEUTRAL-STDERR-IOS-APP".to_vec())))
    }

    fn ended(&mut self) -> io::Result<Option<bool>> {
        Ok(if self.ended_by_runtime {
            Some(false)
        } else {
            self.script.status
        })
    }

    fn elapsed(&self) -> Duration {
        self.waited
    }

    fn pause(&mut self, span: Duration) -> io::Result<()> {
        self.waited += span;
        Ok(())
    }

    fn end(&mut self) -> DeviceResult<DeviceResourceCloseOutcome> {
        self.launcher.ends.fetch_add(1, Ordering::AcqRel);
        if self.script.end_confirmed {
            self.ended_by_runtime = true;
            return Ok(DeviceResourceCloseOutcome::confirmed(1));
        }
        Err(
            DeviceError::fatal("scripted acib child did not exit").with_resource_close_cause(
                DeviceResourceKind::ExternalChild,
                DeviceResourceClosePhase::Deadline,
                "acib",
                None,
                None,
                DeviceResourceQuiescence::Unconfirmed,
                1,
            ),
        )
    }
}

/// The source of the scripted `acib`: an existing file as the program (this test executable),
/// the neutral salt.
fn source(launcher: &Arc<ScriptedLauncher>) -> AcibCaptureSource {
    source_at(Some(std::env::current_exe().expect("the test executable")))
        .with_launcher(Arc::new(Shared(Arc::clone(launcher))))
}

fn source_at(program: Option<PathBuf>) -> AcibCaptureSource {
    AcibCaptureSource::new(program, AcibKeySalt::new(SALT))
}

/// `action` within the Runtime's bounds.
fn control(source: &AcibCaptureSource, action: ApplicationLifecycleAction) -> DeviceResult<()> {
    control_within(source, KEY, BUNDLE, action, &ApplicationBounds::runtime())
}

fn launched(pid: u32) -> Script {
    Script::answering(
        &format!(
            "{{\"command\":\"launch\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"relaunch\":false,\"installed\":true,\"pid\":{pid},\"stage_ms\":{{\"usbmuxd\":12}}}}"
        ),
        true,
    )
}

fn stopped() -> Script {
    Script::answering(
        &format!(
            "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"archived\",\"installed\":true,\"was_running\":true,\"signalled\":[412],\"remaining\":[],\"running\":false,\"extension_pids\":[],\"located\":181}}"
        ),
        true,
    )
}

fn still_running() -> Script {
    Script::answering(
        &format!(
            "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"archived\",\"installed\":true,\"was_running\":true,\"signalled\":[412],\"remaining\":[412],\"running\":true,\"extension_pids\":[],\"located\":181,\"problem\":\"still_running\"}}"
        ),
        false,
    )
}

#[track_caller]
fn cause(error: &DeviceError) -> IosApplicationFailure {
    error
        .ios_application_failure()
        .unwrap_or_else(|| panic!("an iOS application cause: {error:?}"))
}

/// The arguments the Runtime gives `acib` for `verb`, the way of a stop always named.
fn expected(verb: &str) -> Vec<String> {
    let way: &[&str] = if verb == "stop" {
        &["--via", "archived"]
    } else {
        &[]
    };
    [
        verb,
        "--device-key",
        KEY,
        "--key-salt-env",
        ACIB_KEY_SALT_VARIABLE,
        "--bundle",
        BUNDLE,
    ]
    .into_iter()
    .chain(way.iter().copied())
    .chain(["--timeout-ms", "15000"])
    .map(str::to_owned)
    .collect()
}

/// Each command's success: a launch is one `acib launch`, a stop one `acib stop --via archived`
/// answered with the application not running, a restart a stop then a launch; the key names the
/// phone, the salt is in the child's environment alone and in no argument or `Debug`.
#[test]
fn ios_app_t1_launch_stop_and_restart_each_succeed_through_their_children() {
    let acib = ScriptedLauncher::with(vec![launched(2357), stopped(), stopped(), launched(2410)]);
    let source = source(&acib);
    for action in [
        ApplicationLifecycleAction::Launch,
        ApplicationLifecycleAction::Stop,
        ApplicationLifecycleAction::Restart,
    ] {
        control(&source, action).unwrap_or_else(|error| panic!("{action:?}: {error:?}"));
    }
    assert_eq!(
        acib.arguments(),
        [
            expected("launch"),
            expected("stop"),
            expected("stop"),
            expected("launch")
        ]
    );
    for launch in acib.launched.lock().expect("launches").iter() {
        assert!(
            launch
                .arguments
                .iter()
                .all(|argument| !argument.contains(SALT))
        );
        assert_eq!(
            launch.environment,
            [(ACIB_KEY_SALT_VARIABLE, SALT.to_owned())],
            "the salt in the child's environment alone"
        );
        assert!(!launch.debug.contains(SALT), "{}", launch.debug);
    }
    assert_eq!(acib.ends.load(Ordering::Acquire), 0, "no child was ended");
}

/// The failure "still running after the stop": a stop `acib` answers `still_running`, and a stop
/// whose answer says the application runs, each fail with `ios_application_still_running`, not
/// fatal and nothing unconfirmed; a restart whose stop leaves the application running sends no
/// launch.
#[test]
fn ios_app_t2_a_stop_that_leaves_the_application_running_fails_and_a_restart_launches_nothing() {
    let says_running = Script::answering(
        &format!(
            "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"archived\",\"installed\":true,\"was_running\":true,\"signalled\":[412],\"remaining\":[530],\"running\":true,\"extension_pids\":[],\"located\":181}}"
        ),
        true,
    );
    let acib = ScriptedLauncher::with(vec![still_running(), says_running, still_running()]);
    let source = source(&acib);
    for action in [
        ApplicationLifecycleAction::Stop,
        ApplicationLifecycleAction::Stop,
        ApplicationLifecycleAction::Restart,
    ] {
        let error = control(&source, action).expect_err("still running");
        assert_eq!(
            cause(&error).problem,
            IosApplicationProblem::IosApplicationStillRunning,
            "{action:?}"
        );
        assert_eq!(cause(&error).acib_problem, None);
        assert_eq!(
            error.severity(),
            DeviceErrorSeverity::Transient,
            "{error:?}"
        );
        assert_ne!(
            error.resource_quiescence(),
            Some(DeviceResourceQuiescence::Unconfirmed)
        );
    }
    assert_eq!(
        acib.arguments(),
        [expected("stop"), expected("stop"), expected("stop")],
        "the restart's launch was never sent"
    );
}

/// The failure "no `acib`": with no program, or a program that is no file, each command answers
/// `acib_missing` and starts nothing.
#[test]
fn ios_app_t3_without_acib_each_command_answers_acib_missing_and_starts_nothing() {
    let acib = ScriptedLauncher::with(Vec::new());
    let absent = std::env::temp_dir()
        .join("neutral-no-acib-here")
        .join("acib.exe");
    for program in [None, Some(absent)] {
        let source = source_at(program).with_launcher(Arc::new(Shared(Arc::clone(&acib))));
        for action in [
            ApplicationLifecycleAction::Launch,
            ApplicationLifecycleAction::Stop,
            ApplicationLifecycleAction::Restart,
        ] {
            let error = control(&source, action).expect_err("no acib");
            assert_eq!(
                cause(&error).problem,
                IosApplicationProblem::AcibMissing,
                "{action:?}"
            );
            assert_eq!(
                error.severity(),
                DeviceErrorSeverity::Transient,
                "{error:?}"
            );
        }
    }
    assert!(acib.arguments().is_empty(), "nothing was started");
}

/// The failure "out of time": `acib`'s own deadline is below the Runtime's wait and is the one on
/// its command line; a child that does not answer within the wait is ended, its end confirmed,
/// with `acib_no_answer_in_time` for each command (a restart's stop ends the restart); `acib`'s
/// own `deadline_passed` keeps its word and its stage; a child whose end cannot be confirmed is
/// `acib_not_ended`, its resources unconfirmed (which fences its instance in the host).
#[test]
fn ios_app_t4_a_child_out_of_time_is_ended_and_one_that_cannot_be_ended_is_unconfirmed() {
    let acib = ScriptedLauncher::with(vec![
        Script::hanging(true),
        Script::hanging(true),
        Script::hanging(true),
    ]);
    let hanging = source(&acib);
    for action in [
        ApplicationLifecycleAction::Launch,
        ApplicationLifecycleAction::Stop,
        ApplicationLifecycleAction::Restart,
    ] {
        let error = control(&hanging, action).expect_err("past the wait");
        assert_eq!(
            cause(&error).problem,
            IosApplicationProblem::AcibNoAnswerInTime,
            "{action:?}"
        );
        assert_ne!(
            error.resource_quiescence(),
            Some(DeviceResourceQuiescence::Unconfirmed),
            "{action:?}"
        );
    }
    assert_eq!(
        acib.arguments(),
        [expected("launch"), expected("stop"), expected("stop")],
        "the restart's launch was never sent"
    );
    assert_eq!(acib.ends.load(Ordering::Acquire), 3, "each child was ended");
    let own_deadline_ms = acib.arguments()[0]
        .last()
        .and_then(|ms| ms.parse::<u64>().ok())
        .expect("the deadline on acib's command line");
    assert!(
        Duration::from_millis(own_deadline_ms) < ApplicationBounds::runtime().wait,
        "acib's own deadline is below the Runtime's wait"
    );

    let deadline = Script::answering(
        "{\"command\":\"stop\",\"device\":3,\"bundle\":\"com.example.neutral\",\"via\":\"archived\",\"problem\":\"deadline_passed\",\"stage\":\"looks_after_kills\",\"stage_ms\":{\"usbmuxd\":12}}",
        false,
    );
    let acib = ScriptedLauncher::with(vec![deadline, Script::hanging(false)]);
    let source = source(&acib);
    let error = control(&source, ApplicationLifecycleAction::Stop).expect_err("acib's deadline");
    assert_eq!(
        cause(&error),
        IosApplicationFailure {
            problem: IosApplicationProblem::AcibDeadlinePassed,
            acib_problem: Some(AcibProblem::DeadlinePassed),
            acib_stage: Some(AcibApplicationStage::LooksAfterKills),
        }
    );
    let error = control(&source, ApplicationLifecycleAction::Launch).expect_err("not ended");
    assert_eq!(cause(&error).problem, IosApplicationProblem::AcibNotEnded);
    assert_eq!(
        error.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );
    assert_eq!(
        error.severity(),
        DeviceErrorSeverity::Fatal,
        "an unconfirmed child is fatal: {error:?}"
    );
}
