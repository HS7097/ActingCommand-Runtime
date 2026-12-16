// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 T3 (`contracts/device-binding.md`, "The application commands of an Android
//! handset"): an Android handset's application commands carry the Android user its package is
//! installed for, and an emulator's stay the commands of before, byte for byte. Every command goes
//! through the device layer's own seam to a scripted adb that records it and answers it; no process
//! runs and no device is reached.
//!
//! - t3_handset_launch: the launcher activity is resolved for the user, then started under it,
//!   for user 0 and for a clone's user; a configured launch component is started without a
//!   resolve.
//! - t3_unresolved: a resolve that answers no launcher activity of the package fails at its stage
//!   and starts nothing.
//! - t3_am_start_output: an `Error:` line of `am start` fails whatever its exit status; the
//!   `Warning:` of a task brought to the front is a success.
//! - t3_stop_and_restart: a handset's stop names its user; an emulator's launch, stop and restart
//!   send the commands of before and nothing else.
//! - t3_foreground: the foreground's Android user is read from the activity record, for the
//!   owner and for a clone of the same package.
//!
//! The package, activities, serial and answers are neutral and made up.

use crate::adb::{AdbCall, control_application_with, launch_for_user_with};
use crate::{
    CommandOutput, DeviceError, DeviceResult, ForegroundActivity, HandsetApplication,
    launch_component_of, parse_foreground_activity, parse_foreground_package,
};
use actingcommand_contract::ApplicationLifecycleAction;
use std::collections::VecDeque;
use std::time::Duration;

const SERIAL: &str = "neutral-serial";
const PACKAGE: &str = "com.example.app";
const COMPONENT: &str = "com.example.app/.MainActivity";

/// `cmd package resolve-activity --brief` of a package with one launcher activity.
const RESOLVED: &str = "priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=false\ncom.example.app/.MainActivity\n";
/// `am start` that started the activity.
const STARTED: &str = "Starting: Intent { act=android.intent.action.MAIN cat=[android.intent.category.LAUNCHER] flg=0x10200000 cmp=com.example.app/.MainActivity }\n";

/// A scripted adb: each call is recorded with its kind and arguments, and answers the next
/// scripted answer.
struct ScriptedAdb {
    answers: VecDeque<DeviceResult<CommandOutput>>,
    calls: Vec<(AdbCall, Vec<String>)>,
}

impl ScriptedAdb {
    fn answering(answers: impl IntoIterator<Item = DeviceResult<CommandOutput>>) -> Self {
        Self {
            answers: answers.into_iter().collect(),
            calls: Vec::new(),
        }
    }

    fn run(&mut self, call: AdbCall, args: &[&str]) -> DeviceResult<CommandOutput> {
        self.calls
            .push((call, args.iter().map(|arg| (*arg).to_owned()).collect()));
        self.answers
            .pop_front()
            .unwrap_or_else(|| panic!("no scripted answer left for {args:?}"))
    }

    fn calls(&self) -> Vec<(AdbCall, Vec<&str>)> {
        self.calls
            .iter()
            .map(|(call, args)| (*call, args.iter().map(String::as_str).collect()))
            .collect()
    }
}

fn output(stdout: &str, stderr: &str) -> DeviceResult<CommandOutput> {
    Ok(CommandOutput {
        stdout: stdout.to_owned(),
        stderr: stderr.to_owned(),
        stdout_lossy_decode: false,
        stderr_lossy_decode: false,
    })
}

fn handset(user: u32, launch_component: Option<&str>) -> HandsetApplication {
    HandsetApplication {
        user,
        launch_component: launch_component.map(str::to_owned),
    }
}

/// The resolve a handset's launch of `PACKAGE` sends for `user`.
fn resolve_args(user: &str) -> Vec<&str> {
    vec![
        "-s",
        SERIAL,
        "shell",
        "cmd",
        "package",
        "resolve-activity",
        "--brief",
        "--user",
        user,
        "-a",
        "android.intent.action.MAIN",
        "-c",
        "android.intent.category.LAUNCHER",
        PACKAGE,
    ]
}

/// The `am start` a handset's launch sends for `user` and `component`.
fn start_args<'a>(user: &'a str, component: &'a str) -> Vec<&'a str> {
    vec![
        "-s",
        SERIAL,
        "shell",
        "am",
        "start",
        "--user",
        user,
        "-a",
        "android.intent.action.MAIN",
        "-c",
        "android.intent.category.LAUNCHER",
        "-f",
        "0x10200000",
        "-n",
        component,
    ]
}

/// The diagnostic stage of a failure.
fn stage(error: &DeviceError) -> &'static str {
    error
        .diagnostic()
        .expect("a diagnostic stage")
        .stage()
        .as_str()
}

/// A handset's launch resolves the launcher activity under its user (read-only), then starts it
/// under that user with the launcher's intent; for the phone's owner (`0`) and for a clone's user
/// (`999`), each argument pinned. A configured launch component is started as it is, with no
/// resolve.
#[test]
fn t3_handset_launch_resolves_under_its_user_then_starts_the_launcher_intent() {
    for user in ["0", "999"] {
        let mut adb = ScriptedAdb::answering([output(RESOLVED, ""), output(STARTED, "")]);
        let application = handset(user.parse().expect("a user"), None);
        let started = launch_for_user_with(SERIAL, PACKAGE, &application, &mut |call, args| {
            adb.run(call, args)
        })
        .expect("the launch succeeds");
        assert_eq!(started.stdout, STARTED, "user {user}");
        assert_eq!(
            adb.calls(),
            [
                (AdbCall::Read, resolve_args(user)),
                (AdbCall::Write, start_args(user, COMPONENT)),
            ],
            "user {user}"
        );
    }

    const CONFIGURED: &str = "com.example.app/com.example.app.EntryActivity";
    let mut adb = ScriptedAdb::answering([output(STARTED, "")]);
    let application = handset(999, Some(CONFIGURED));
    launch_for_user_with(SERIAL, PACKAGE, &application, &mut |call, args| {
        adb.run(call, args)
    })
    .expect("the launch succeeds");
    assert_eq!(
        adb.calls(),
        [(AdbCall::Write, start_args("999", CONFIGURED))]
    );
}

/// A resolve whose answer is no launcher activity of the package (`No activity found`: not
/// installed for that user, or no launcher activity; or the chooser of several, another package's
/// activity, an activity with a `$` the device's shell would expand) fails at stage
/// `adb_launch_activity_resolve`, the answer in its text, and nothing is started.
#[test]
fn t3_unresolved_launcher_activity_fails_at_its_stage_and_starts_nothing() {
    for answer in [
        "No activity found\n",
        "priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=false\nandroid/com.android.internal.app.ResolverActivity\n",
        "",
        "priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=true\ncom.example.app/.Main$Inner\n",
    ] {
        let mut adb = ScriptedAdb::answering([output(answer, "")]);
        let application = handset(999, None);
        let error = launch_for_user_with(SERIAL, PACKAGE, &application, &mut |call, args| {
            adb.run(call, args)
        })
        .expect_err("nothing resolved");
        assert_eq!(stage(&error), "adb_launch_activity_resolve", "{answer:?}");
        assert!(
            error.message().contains("launcher activity not resolved"),
            "{answer:?}: {}",
            error.message()
        );
        assert_eq!(
            adb.calls(),
            [(AdbCall::Read, resolve_args("999"))],
            "{answer:?}"
        );
    }
}

/// `am start` reports a failure on its output, whatever its exit status: an `Error:` line, on its
/// standard output or its standard error, fails at stage `adb_launch_activity_start`. A task
/// brought to the front is a `Warning:` line, and a success.
#[test]
fn t3_am_start_error_output_fails_and_a_task_brought_to_front_succeeds() {
    for (stdout, stderr) in [
        (
            STARTED,
            "Error type 3\nError: Activity class {com.example.app/com.example.app.MainActivity} does not exist.\n",
        ),
        (
            "Starting: Intent { act=android.intent.action.MAIN cat=[android.intent.category.LAUNCHER] flg=0x10200000 cmp=com.example.app/.MainActivity }\nError: Activity not started, unable to resolve Intent { act=android.intent.action.MAIN cat=[android.intent.category.LAUNCHER] flg=0x10200000 cmp=com.example.app/.MainActivity }\n",
            "",
        ),
    ] {
        let mut adb = ScriptedAdb::answering([output(stdout, stderr)]);
        let application = handset(0, Some(COMPONENT));
        let error = launch_for_user_with(SERIAL, PACKAGE, &application, &mut |call, args| {
            adb.run(call, args)
        })
        .expect_err("am start reported an error");
        assert_eq!(stage(&error), "adb_launch_activity_start", "{stdout:?}");
    }

    const BROUGHT_TO_FRONT: &str = "Starting: Intent { act=android.intent.action.MAIN cat=[android.intent.category.LAUNCHER] flg=0x10200000 cmp=com.example.app/.MainActivity }\nWarning: Activity not started, its current task has been brought to the front\n";
    let mut adb = ScriptedAdb::answering([output(BROUGHT_TO_FRONT, "")]);
    let application = handset(0, Some(COMPONENT));
    let started = launch_for_user_with(SERIAL, PACKAGE, &application, &mut |call, args| {
        adb.run(call, args)
    })
    .expect("a task brought to the front is a success");
    assert_eq!(started.stdout, BROUGHT_TO_FRONT);
}

/// A handset's stop is `am force-stop --user <user> <package>`; its restart is that stop, the
/// pause of half a second, then its launch. An emulator's launch, stop and restart send exactly
/// the commands of before (`monkey`, `am force-stop` without a user) and nothing else.
#[test]
fn t3_a_handset_stop_names_its_user_and_an_emulator_sends_the_commands_of_before() {
    let stop = |user: &'static str| {
        vec![
            "-s",
            SERIAL,
            "shell",
            "am",
            "force-stop",
            "--user",
            user,
            PACKAGE,
        ]
    };
    let mut adb = ScriptedAdb::answering([output("", "")]);
    let mut pauses = Vec::new();
    let application = handset(999, None);
    control_application_with(
        SERIAL,
        PACKAGE,
        Some(&application),
        ApplicationLifecycleAction::Stop,
        &mut |wait| pauses.push(wait),
        &mut |call, args| adb.run(call, args),
    )
    .expect("the stop succeeds");
    assert_eq!(adb.calls(), [(AdbCall::Write, stop("999"))]);
    assert!(pauses.is_empty());

    let mut adb =
        ScriptedAdb::answering([output("", ""), output(RESOLVED, ""), output(STARTED, "")]);
    let application = handset(0, None);
    control_application_with(
        SERIAL,
        PACKAGE,
        Some(&application),
        ApplicationLifecycleAction::Restart,
        &mut |wait| pauses.push(wait),
        &mut |call, args| adb.run(call, args),
    )
    .expect("the restart succeeds");
    assert_eq!(
        adb.calls(),
        [
            (AdbCall::Write, stop("0")),
            (AdbCall::Read, resolve_args("0")),
            (AdbCall::Write, start_args("0", COMPONENT)),
        ]
    );
    assert_eq!(pauses, [Duration::from_millis(500)]);

    // An emulator (no handset application): the commands of before, byte for byte.
    let emulator_stop = vec!["-s", SERIAL, "shell", "am", "force-stop", PACKAGE];
    let emulator_launch = vec![
        "-s",
        SERIAL,
        "shell",
        "monkey",
        "-p",
        PACKAGE,
        "-c",
        "android.intent.category.LAUNCHER",
        "1",
    ];
    for (action, expected, expected_pauses) in [
        (
            ApplicationLifecycleAction::Launch,
            vec![(AdbCall::Write, emulator_launch.clone())],
            0,
        ),
        (
            ApplicationLifecycleAction::Stop,
            vec![(AdbCall::Write, emulator_stop.clone())],
            0,
        ),
        (
            ApplicationLifecycleAction::Restart,
            vec![
                (AdbCall::Write, emulator_stop.clone()),
                (AdbCall::Write, emulator_launch.clone()),
            ],
            1,
        ),
    ] {
        let mut adb = ScriptedAdb::answering([output("", ""), output("", "")]);
        let mut pauses = Vec::new();
        control_application_with(
            SERIAL,
            PACKAGE,
            None,
            action,
            &mut |wait| pauses.push(wait),
            &mut |call, args| adb.run(call, args),
        )
        .expect("the emulator's command succeeds");
        assert_eq!(adb.calls(), expected, "{action:?}");
        assert_eq!(pauses.len(), expected_pauses, "{action:?}");
    }
}

/// The foreground's Android user is the `u<user>` of the resumed activity's record: the phone's
/// owner (`u0`) and a clone of the same package (`u999`) read as the same package under two
/// users, so a clone in front is not the owner's application. The package alone reads as before.
#[test]
fn t3_foreground_reads_the_android_user_of_the_resumed_activity() {
    const OWNER: &str = "  topResumedActivity=ActivityRecord{4c1d07 u0 com.example.app/.MainActivity t42}\nac_dumpsys_rc=0\n";
    const CLONE: &str = "  topResumedActivity=ActivityRecord{9a2b11 u999 com.example.app/.MainActivity t57}\n    mResumedActivity: ActivityRecord{9a2b11 u999 com.example.app/.MainActivity t57}\nac_dumpsys_rc=0\n";
    const OTHER_USER_FIRST: &str = "    mResumedActivity: ActivityRecord{4c1d07 u0 com.example.app/.MainActivity t42}\n  topResumedActivity=ActivityRecord{9a2b11 u999 com.example.app/.MainActivity t57}\nac_dumpsys_rc=0\n";
    let owner = ForegroundActivity {
        user: 0,
        package: PACKAGE.to_owned(),
    };
    let clone = ForegroundActivity {
        user: 999,
        package: PACKAGE.to_owned(),
    };
    assert_eq!(parse_foreground_activity(OWNER), Some(owner.clone()));
    assert_eq!(parse_foreground_activity(CLONE), Some(clone.clone()));
    // `topResumedActivity` is read first, whatever line comes before it.
    assert_eq!(
        parse_foreground_activity(OTHER_USER_FIRST),
        Some(clone.clone())
    );
    assert_ne!(
        owner, clone,
        "a clone in front is not the owner's application"
    );
    for dumpsys in [OWNER, CLONE, OTHER_USER_FIRST] {
        assert_eq!(parse_foreground_package(dumpsys).as_deref(), Some(PACKAGE));
    }
    assert_eq!(parse_foreground_activity("ac_dumpsys_rc=0\n"), None);
}

/// A launch component names the entry's own package and an activity, nothing else the device's
/// shell would read (a `$` it would expand as a variable among them).
#[test]
fn t3_a_launch_component_names_its_package_and_an_activity_only() {
    for component in [
        COMPONENT,
        "com.example.app/com.example.app.MainActivity",
        "com.example.app/.Main_Activity2",
    ] {
        assert!(launch_component_of(component, PACKAGE), "{component}");
    }
    for component in [
        "com.example.other/.MainActivity",
        "com.example.app",
        "com.example.app/",
        "com.example.app/.",
        "com.example.app/.Main;reboot",
        "com.example.app/.Main Activity",
        "com.example.app/.Main$Inner",
        "com.example.app/.Main$HOME",
        "/.MainActivity",
    ] {
        assert!(!launch_component_of(component, PACKAGE), "{component}");
    }
}
