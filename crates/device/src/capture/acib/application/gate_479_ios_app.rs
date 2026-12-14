// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 IOS-APP (contracts/device-binding.md, "An iOS handset", "The application
// commands"; the coordinator's work order rd-1123/brief-479-ios-app.md, its tests of the three
// commands): `acib` is scripted as a child behind the launcher, as the capture's gate scripts it;
// the scripted child's time is its own (`pause` adds to `elapsed`), so no clock is read here. Each
// command's success, and its failures: the application still running after a stop, no `acib`,
// and a child that does not answer in time. The key is a neutral fake; no identifier of a phone
// exists anywhere here.
//
// Workflow #479 IOS-APPSVC-RT (0.12.131; the coordinator's work order
// rd-1123/brief-479-rt-appsvc.md): both commands take the application service's way, a launch
// `--via appservice` and a stop `--via appservice --signal kill`; the scripted answers are the
// lines `acib` prints on that way (`apps/acib/src/answer.rs`, `bridge.rs`, `main.rs`), the two of
// a phone verbatim but for a neutral bundle. Added: a stop of an application that does not run or
// is not installed (5), and each word the way answers mapped to its cause (6).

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

/// `acib launch --via appservice`'s line on a phone, verbatim but for the bundle.
const PHONE_LAUNCHED: &str = r#"{"command":"launch","device":9,"bundle":"com.example.app","via":"appservice","relaunch":false,"installed":true,"pid":21563,"stage_ms":{"usbmuxd":2,"application_lookup":42,"proxy_tunnel":46,"discovery_handshake":18,"service_connection":0,"launch_request":148}}"#;
/// `acib stop --via appservice --signal kill`'s line on a phone, verbatim but for the bundle.
const PHONE_STOPPED: &str = r#"{"command":"stop","device":9,"bundle":"com.example.app","via":"appservice","signal":"kill","installed":true,"was_running":true,"signalled":[21563],"replies":[{"pid":21563,"reply":"answered"}],"remaining":[],"running":false,"extension_pids":[],"located":176,"reached":{"kill_requests":true,"look_connection":true,"looks_after_kills":true},"stage_ms":{"usbmuxd":2,"application_lookup":34,"proxy_tunnel":44,"discovery_handshake":18,"service_connection":1,"server_first_message":39,"process_list":183,"kill_requests":127,"look_connection":62,"looks_after_kills":257}}"#;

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

/// The phone's launch line, its status 0.
fn launched() -> Script {
    Script::answering(PHONE_LAUNCHED, true)
}

/// The phone's stop line, its status 0.
fn stopped() -> Script {
    Script::answering(PHONE_STOPPED, true)
}

/// `acib stop --via appservice --signal kill`'s line when its last look still lists the process
/// it signalled (status 1).
fn still_running() -> Script {
    Script::answering(
        &format!(
            "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"appservice\",\"signal\":\"kill\",\"installed\":true,\"was_running\":true,\"signalled\":[412],\"replies\":[{{\"pid\":412,\"reply\":\"answered\"}}],\"remaining\":[412],\"running\":true,\"extension_pids\":[],\"located\":181,\"application_located\":\"directly_inside\",\"reached\":{{\"kill_requests\":true,\"look_connection\":true,\"looks_after_kills\":true}},\"problem\":\"still_running\",\"stage_ms\":{{\"usbmuxd\":2,\"application_lookup\":34,\"proxy_tunnel\":44,\"discovery_handshake\":18,\"service_connection\":1,\"server_first_message\":39,\"process_list\":183,\"kill_requests\":127,\"look_connection\":62,\"looks_after_kills\":14903}}}}"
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

/// The arguments the Runtime gives `acib` for `verb`, word for word: the way of each command and
/// the signal of a stop always named.
fn expected(verb: &str) -> Vec<String> {
    let way: &[&str] = if verb == "stop" {
        &["--via", "appservice", "--signal", "kill"]
    } else {
        &["--via", "appservice"]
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

/// Each command's success: a launch is one `acib launch --via appservice`, a stop one `acib stop
/// --via appservice --signal kill` (Workflow #479 IOS-APPSVC-RT: word for word, the phone's two
/// lines read as done), a restart a stop then a launch; the key names the phone, the salt is in
/// the child's environment alone and in no argument or `Debug`.
#[test]
fn ios_app_t1_launch_stop_and_restart_each_succeed_through_their_children() {
    let acib = ScriptedLauncher::with(vec![launched(), stopped(), stopped(), launched()]);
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
/// whose answer says the application runs (a process the last look lists that was not signalled),
/// each fail with `ios_application_still_running`, not fatal and nothing unconfirmed; a restart
/// whose stop leaves the application running sends no launch.
#[test]
fn ios_app_t2_a_stop_that_leaves_the_application_running_fails_and_a_restart_launches_nothing() {
    let says_running = Script::answering(
        &format!(
            "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"appservice\",\"signal\":\"kill\",\"installed\":true,\"was_running\":true,\"signalled\":[412],\"replies\":[{{\"pid\":412,\"reply\":\"answered\"}}],\"remaining\":[530],\"running\":true,\"extension_pids\":[],\"located\":181,\"application_located\":\"directly_inside\",\"reached\":{{\"kill_requests\":true,\"look_connection\":true,\"looks_after_kills\":true}},\"stage_ms\":{{\"usbmuxd\":2,\"application_lookup\":34,\"proxy_tunnel\":44,\"discovery_handshake\":18,\"service_connection\":1,\"server_first_message\":39,\"process_list\":183,\"kill_requests\":127,\"look_connection\":62,\"looks_after_kills\":257}}}}"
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
        r#"{"command":"stop","device":3,"via":"appservice","problem":"deadline_passed","stage":"looks_after_kills","stage_ms":{"usbmuxd":2,"application_lookup":34,"proxy_tunnel":44,"discovery_handshake":18,"service_connection":1,"server_first_message":39,"process_list":183,"kill_requests":127,"look_connection":62}}"#,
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

/// Workflow #479 IOS-APPSVC-RT: a stop of an application that does not run is done, as `acib`
/// answers it (status 0, nothing signalled, `running` false: at its first look, and of a bundle the
/// lookup does not hold before any look); a restart whose stop so answers sends its launch.
#[test]
fn ios_app_t5_a_stop_of_an_application_that_does_not_run_is_done_and_a_restart_launches() {
    let not_running = format!(
        "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"appservice\",\"signal\":\"kill\",\"installed\":true,\"was_running\":false,\"signalled\":[],\"remaining\":[],\"running\":false,\"extension_pids\":[530],\"located\":180,\"stage_ms\":{{\"usbmuxd\":2,\"application_lookup\":34,\"proxy_tunnel\":44,\"discovery_handshake\":18,\"service_connection\":1,\"server_first_message\":39,\"process_list\":183}}}}"
    );
    let not_installed = format!(
        "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"appservice\",\"signal\":\"kill\",\"installed\":false,\"was_running\":false,\"signalled\":[],\"remaining\":[],\"running\":false,\"extension_pids\":[],\"stage_ms\":{{\"usbmuxd\":2,\"application_lookup\":34}}}}"
    );
    let acib = ScriptedLauncher::with(vec![
        Script::answering(&not_running, true),
        Script::answering(&not_installed, true),
        Script::answering(&not_running, true),
        launched(),
    ]);
    let source = source(&acib);
    for action in [
        ApplicationLifecycleAction::Stop,
        ApplicationLifecycleAction::Stop,
        ApplicationLifecycleAction::Restart,
    ] {
        control(&source, action).unwrap_or_else(|error| panic!("{action:?}: {error:?}"));
    }
    assert_eq!(
        acib.arguments(),
        [
            expected("stop"),
            expected("stop"),
            expected("stop"),
            expected("launch")
        ],
        "the restart launched after its stop"
    );
    assert_eq!(acib.ends.load(Ordering::Acquire), 0, "no child was ended");
}

/// Workflow #479 IOS-APPSVC-RT: each word `acib` answers on the application service's way, as it
/// prints it (a refusal's line, or the command's line with its problem; status 1), is its one
/// cause, `acib`'s word of the device, the tunnel or a service kept beside it and the stage beside
/// its `deadline_passed`. A launch's `service_*` words are the application service's (the one
/// service it asks), a stop's the instruments server's (its looks); a stop whose signals failed
/// and whose last look still lists the application is still running. Each failure is transient,
/// nothing unconfirmed, and its message names no text of `acib`'s.
#[test]
fn ios_app_t6_each_word_of_the_application_services_way_is_its_cause() {
    use crate::AcibProblem as Word;
    use crate::IosApplicationProblem as Cause;
    use actingcommand_contract::ApplicationLifecycleAction::{Launch, Stop};
    let launch_line = |rest: &str| {
        format!(
            "{{\"command\":\"launch\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"appservice\",\"relaunch\":false,{rest}}}"
        )
    };
    let stop_line = |rest: &str| {
        format!(
            "{{\"command\":\"stop\",\"device\":3,\"bundle\":\"{BUNDLE}\",\"via\":\"appservice\",\"signal\":\"kill\",{rest}}}"
        )
    };
    let refused = |command: &str, rest: &str| {
        format!("{{\"command\":\"{command}\",\"via\":\"appservice\",{rest}}}")
    };
    let lookup_ms = "\"stage_ms\":{\"usbmuxd\":2,\"application_lookup\":34}";
    let looked_ms = "\"stage_ms\":{\"usbmuxd\":2,\"application_lookup\":34,\"proxy_tunnel\":44,\"discovery_handshake\":18,\"service_connection\":1,\"server_first_message\":39,\"process_list\":183}";
    let signalled_ms = "\"stage_ms\":{\"usbmuxd\":2,\"application_lookup\":34,\"proxy_tunnel\":44,\"discovery_handshake\":18,\"service_connection\":1,\"server_first_message\":39,\"process_list\":183,\"kill_requests\":127,\"look_connection\":62}";
    let failure = |problem, acib_problem, acib_stage| IosApplicationFailure {
        problem,
        acib_problem,
        acib_stage,
    };
    let cases: Vec<(ApplicationLifecycleAction, String, IosApplicationFailure)> = vec![
        // `acib` refused the call itself; a command line it does not take names no command.
        (
            Launch,
            "{\"problem\":\"command_line_invalid\"}".to_owned(),
            failure(Cause::AcibCallRefused, Some(Word::CommandLineInvalid), None),
        ),
        (
            Stop,
            refused("stop", "\"problem\":\"key_salt_unusable\""),
            failure(Cause::AcibCallRefused, Some(Word::KeySaltUnusable), None),
        ),
        (
            Launch,
            refused(
                "launch",
                "\"problem\":\"async_runtime_failed\",\"error\":\"neutral error\"",
            ),
            failure(Cause::AcibCallRefused, Some(Word::AsyncRuntimeFailed), None),
        ),
        // The device.
        (
            Launch,
            refused("launch", "\"problem\":\"device_key_unknown\""),
            failure(Cause::IosDeviceNotListed, Some(Word::DeviceKeyUnknown), None),
        ),
        (
            Stop,
            refused(
                "stop",
                "\"problem\":\"usbmuxd_unreachable\",\"error\":\"neutral error\"",
            ),
            failure(
                Cause::IosDeviceServiceUnreachable,
                Some(Word::UsbmuxdUnreachable),
                None,
            ),
        ),
        (
            Launch,
            "{\"command\":\"launch\",\"device\":3,\"via\":\"appservice\",\"problem\":\"not_paired\"}"
                .to_owned(),
            failure(Cause::IosNotPaired, Some(Word::NotPaired), None),
        ),
        // The lockdown sessions and the tunnel.
        (
            Launch,
            "{\"command\":\"launch\",\"device\":3,\"via\":\"appservice\",\"problem\":\"session_refused\",\"error\":\"neutral error\"}"
                .to_owned(),
            failure(Cause::IosTunnelFailed, Some(Word::SessionRefused), None),
        ),
        (
            Stop,
            "{\"command\":\"stop\",\"device\":3,\"via\":\"appservice\",\"problem\":\"tunnel_failed\",\"error\":\"neutral error\"}"
                .to_owned(),
            failure(Cause::IosTunnelFailed, Some(Word::TunnelFailed), None),
        ),
        (
            Launch,
            "{\"command\":\"launch\",\"device\":3,\"via\":\"appservice\",\"problem\":\"rsd_handshake_failed\",\"error\":\"neutral error\"}"
                .to_owned(),
            failure(Cause::IosTunnelFailed, Some(Word::RsdHandshakeFailed), None),
        ),
        // A launch's service inside the tunnel: the application service.
        (
            Launch,
            "{\"command\":\"launch\",\"device\":3,\"via\":\"appservice\",\"problem\":\"service_not_listed\"}"
                .to_owned(),
            failure(
                Cause::IosApplicationServiceFailed,
                Some(Word::ServiceNotListed),
                None,
            ),
        ),
        (
            Launch,
            "{\"command\":\"launch\",\"device\":3,\"via\":\"appservice\",\"problem\":\"service_unreachable\",\"error\":\"neutral error\"}"
                .to_owned(),
            failure(
                Cause::IosApplicationServiceFailed,
                Some(Word::ServiceUnreachable),
                None,
            ),
        ),
        (
            Launch,
            launch_line(
                "\"installed\":true,\"problem\":\"service_handshake_failed\",\"error_kind\":\"xpc_failed\",\"stage_ms\":{\"usbmuxd\":2,\"application_lookup\":42,\"proxy_tunnel\":46,\"discovery_handshake\":18}",
            ),
            failure(
                Cause::IosApplicationServiceFailed,
                Some(Word::ServiceHandshakeFailed),
                None,
            ),
        ),
        // A stop's services inside the tunnel: the instruments server, for its looks.
        (
            Stop,
            "{\"command\":\"stop\",\"device\":3,\"via\":\"appservice\",\"problem\":\"service_not_listed\"}"
                .to_owned(),
            failure(
                Cause::IosInstrumentsServerFailed,
                Some(Word::ServiceNotListed),
                None,
            ),
        ),
        (
            Stop,
            "{\"command\":\"stop\",\"device\":3,\"via\":\"appservice\",\"problem\":\"service_unreachable\",\"error\":\"neutral error\"}"
                .to_owned(),
            failure(
                Cause::IosInstrumentsServerFailed,
                Some(Word::ServiceUnreachable),
                None,
            ),
        ),
        (
            Stop,
            stop_line(
                "\"installed\":true,\"problem\":\"service_handshake_failed\",\"error_kind\":\"connection_failed\",\"stage_ms\":{\"usbmuxd\":2,\"application_lookup\":34,\"proxy_tunnel\":44,\"discovery_handshake\":18,\"service_connection\":1}",
            ),
            failure(
                Cause::IosInstrumentsServerFailed,
                Some(Word::ServiceHandshakeFailed),
                None,
            ),
        ),
        (
            Stop,
            stop_line(&format!(
                "\"installed\":true,\"was_running\":true,\"signalled\":[412],\"replies\":[{{\"pid\":412,\"reply\":\"answered\"}}],\"reached\":{{\"kill_requests\":true,\"look_connection\":true,\"looks_after_kills\":false}},\"problem\":\"service_unreachable\",\"error_kind\":\"connection_failed\",{signalled_ms}"
            )),
            failure(
                Cause::IosInstrumentsServerFailed,
                Some(Word::ServiceUnreachable),
                None,
            ),
        ),
        // The application's own steps.
        (
            Launch,
            launch_line(&format!(
                "\"problem\":\"application_lookup_failed\",\"error_kind\":\"connection_failed\",{lookup_ms}"
            )),
            failure(Cause::IosApplicationLookupFailed, None, None),
        ),
        (
            Stop,
            stop_line(&format!(
                "\"problem\":\"application_lookup_failed\",\"error_kind\":\"other\",{lookup_ms}"
            )),
            failure(Cause::IosApplicationLookupFailed, None, None),
        ),
        (
            Launch,
            launch_line(&format!(
                "\"installed\":false,\"problem\":\"not_installed\",{lookup_ms}"
            )),
            failure(Cause::IosApplicationNotInstalled, None, None),
        ),
        (
            Launch,
            launch_line(
                "\"installed\":true,\"problem\":\"launch_failed\",\"error_kind\":\"device_refused\",\"stage_ms\":{\"usbmuxd\":2,\"application_lookup\":42,\"proxy_tunnel\":46,\"discovery_handshake\":18,\"service_connection\":0,\"launch_request\":148}",
            ),
            failure(Cause::IosApplicationLaunchFailed, None, None),
        ),
        (
            Stop,
            stop_line(&format!(
                "\"installed\":true,\"problem\":\"bundle_path_unreadable\",{lookup_ms}"
            )),
            failure(Cause::IosBundlePathUnreadable, None, None),
        ),
        (
            Stop,
            stop_line(&format!(
                "\"installed\":true,\"problem\":\"process_list_failed\",\"error_kind\":\"answer_unreadable\",{looked_ms}"
            )),
            failure(Cause::IosProcessListFailed, None, None),
        ),
        (
            Stop,
            stop_line(&format!(
                "\"installed\":true,\"problem\":\"process_paths_unreadable\",{looked_ms}"
            )),
            failure(Cause::IosProcessPathsUnreadable, None, None),
        ),
        (
            Stop,
            stop_line(&format!(
                "\"installed\":true,\"problem\":\"application_entry_ambiguous\",{looked_ms}"
            )),
            failure(Cause::IosApplicationEntryAmbiguous, None, None),
        ),
        // The application service not reached for the signals: the looks still list the process.
        (
            Stop,
            stop_line(&format!(
                "\"installed\":true,\"was_running\":true,\"signalled\":[412],\"signal_errors\":[{{\"pid\":412,\"error_kind\":\"xpc_failed\"}}],\"remaining\":[412],\"running\":true,\"extension_pids\":[],\"located\":181,\"application_located\":\"directly_inside\",\"reached\":{{\"kill_requests\":true,\"look_connection\":true,\"looks_after_kills\":true}},\"problem\":\"still_running\",{signalled_ms}"
            )),
            failure(Cause::IosApplicationStillRunning, None, None),
        ),
        // `acib`'s own deadline, with the stage it was waiting in.
        (
            Launch,
            "{\"command\":\"launch\",\"device\":3,\"via\":\"appservice\",\"problem\":\"deadline_passed\",\"stage\":\"launch_request\",\"stage_ms\":{\"usbmuxd\":2,\"application_lookup\":42,\"proxy_tunnel\":46,\"discovery_handshake\":18,\"service_connection\":0}}"
                .to_owned(),
            failure(
                Cause::AcibDeadlinePassed,
                Some(Word::DeadlinePassed),
                Some(AcibApplicationStage::LaunchRequest),
            ),
        ),
        (
            Stop,
            "{\"command\":\"stop\",\"device\":3,\"via\":\"appservice\",\"problem\":\"deadline_passed\",\"stage\":\"kill_requests\",\"stage_ms\":{\"usbmuxd\":2,\"application_lookup\":34,\"proxy_tunnel\":44,\"discovery_handshake\":18,\"service_connection\":1,\"server_first_message\":39,\"process_list\":183}}"
                .to_owned(),
            failure(
                Cause::AcibDeadlinePassed,
                Some(Word::DeadlinePassed),
                Some(AcibApplicationStage::KillRequests),
            ),
        ),
    ];
    let acib = ScriptedLauncher::with(
        cases
            .iter()
            .map(|(_, line, _)| Script::answering(line, false))
            .collect(),
    );
    let source = source(&acib);
    for (action, line, wanted) in &cases {
        let error = control(&source, *action).expect_err(line);
        assert_eq!(cause(&error), *wanted, "{line}");
        assert_eq!(
            error.severity(),
            DeviceErrorSeverity::Transient,
            "{error:?}"
        );
        assert_ne!(
            error.resource_quiescence(),
            Some(DeviceResourceQuiescence::Unconfirmed),
            "{line}"
        );
        let message = format!("{error:?}");
        assert!(!message.contains("neutral error"), "{message}");
        assert!(!message.contains("NEUTRAL-STDERR-IOS-APP"), "{message}");
    }
    let verbs: Vec<String> = acib
        .arguments()
        .iter()
        .map(|arguments| arguments[0].clone())
        .collect();
    let wanted: Vec<&str> = cases
        .iter()
        .map(|(action, _, _)| match action {
            Launch => "launch",
            _ => "stop",
        })
        .collect();
    assert_eq!(verbs, wanted, "one child per command");
}
