// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 FOCUS-READ (`contracts/application-lifecycle.md`, "The foreground gate"): the pure
//! parse of `dumpsys window displays` filtered to its block headers and focus lines, the verdict of
//! the filtered query on its status marker, and the query through the device layer's own seam to a
//! scripted adb. No process runs and no device is reached.
//!
//! - focus_read_d1: an application's window names its package and Android user, a clone's too; a
//!   word after the component is not part of the package.
//! - focus_read_d2: a record whose title has no `/` is a system window, its word as written
//!   (`NotificationShade`, `PopupWindow:<hash>`, `android`, a title of several words); one whose
//!   first word has a `/` is an application, `android/<activity>` the application `android`.
//! - focus_read_d3: `null` is no focus.
//! - focus_read_d4: two displays are two blocks, each with its own focus, in the order read; a
//!   focus line before any header and a block's second focus line are passed over; a line naming
//!   the open display that is no header and a header of the open display leave it its block; a
//!   display without a focus line is not named.
//! - focus_read_d5: the status marker decides: a non-zero status, none and a non-integer one are
//!   errors, as is an answer the parser does not know under status 0; the device keeps the block
//!   headers, the focus lines and the status alone.
//! - focus_read_d6: what the parser does not know is refused, never read as a display: a record
//!   without its user, without a title, of another shape, a header without a number, more displays
//!   than the bound; fix round 1: an answer that names no display's focus (headers without focus
//!   lines, nothing but the status) fails, never an empty read.
//! - focus_read_d7 (fix round 1): only a block header opens a block: a line inside display 0's
//!   block that names display 2 opens none, so display 0's focus stays display 0's and display 2's
//!   its own.
//! - focus_read_d8 (fix round 1): the query goes to the serial as `-s <serial> shell` and the
//!   filtered query, its answer read as the parser reads it; a failed query on a handset (no
//!   connect allowed) re-checks the state once and connects nothing, its failure naming the window
//!   focus query and not the foreground's; on an emulator the one connect that brings adbd back is
//!   followed by the query once more.
//!
//! The packages, activities, hashes and serial are neutral and made up.

use crate::adb::{FOCUS_QUERY, window_focus_query_result, window_focus_with};
use crate::{CommandOutput, DeviceError, DeviceResult, parse_window_focus};
use actingcommand_contract::{DisplayFocusView, MAX_FOREGROUND_VIEW_DISPLAYS, WindowFocusKind};
use std::collections::VecDeque;

const DISPLAY_0: &str = "  Display: mDisplayId=0 rootTasks=2 mInitialized=true\n";
const DISPLAY_2: &str = "  Display: mDisplayId=2 rootTasks=1 mInitialized=true\n";
const SERIAL: &str = "neutral-serial";

fn output(stdout: &str) -> CommandOutput {
    CommandOutput {
        stdout: stdout.to_owned(),
        stderr: String::new(),
        stdout_lossy_decode: false,
        stderr_lossy_decode: false,
    }
}

fn focus_line(record: &str) -> String {
    format!("  mCurrentFocus={record}\n")
}

fn application(display_id: u32, package: &str, user: u32) -> DisplayFocusView {
    DisplayFocusView {
        display_id,
        focus: WindowFocusKind::Application,
        package: Some(package.to_owned()),
        window: None,
        user: Some(user),
    }
}

fn system_window(display_id: u32, word: &str, user: u32) -> DisplayFocusView {
    DisplayFocusView {
        display_id,
        focus: WindowFocusKind::SystemWindow,
        package: None,
        window: Some(word.to_owned()),
        user: Some(user),
    }
}

/// The one display 0 whose focus is `record`.
fn display_0(record: &str) -> DeviceResult<Vec<DisplayFocusView>> {
    parse_window_focus(&format!("{DISPLAY_0}{}", focus_line(record)))
}

/// A scripted adb behind [`window_focus_with`]: each call recorded, each answered in turn.
struct ScriptedAdb {
    answers: VecDeque<DeviceResult<CommandOutput>>,
    calls: Vec<Vec<String>>,
}

impl ScriptedAdb {
    fn answering(answers: impl IntoIterator<Item = DeviceResult<CommandOutput>>) -> Self {
        Self {
            answers: answers.into_iter().collect(),
            calls: Vec::new(),
        }
    }

    fn run(&mut self, args: &[&str]) -> DeviceResult<CommandOutput> {
        self.calls
            .push(args.iter().map(|arg| (*arg).to_owned()).collect());
        self.answers
            .pop_front()
            .unwrap_or_else(|| panic!("no scripted answer left for {args:?}"))
    }

    fn calls(&self) -> Vec<Vec<&str>> {
        self.calls
            .iter()
            .map(|args| args.iter().map(String::as_str).collect())
            .collect()
    }
}

#[test]
fn focus_read_d1_an_applications_window_names_its_package_and_user() {
    assert_eq!(
        display_0("Window{1a2b3c4 u0 com.example.app/com.example.app.MainActivity}"),
        Ok(vec![application(0, "com.example.app", 0)])
    );
    assert_eq!(
        display_0("Window{5d6e7f8 u999 com.example.app/.MainActivity}"),
        Ok(vec![application(0, "com.example.app", 999)]),
        "a clone under another Android user"
    );
    assert_eq!(
        display_0("Window{9a8b7c6 u10 com.example.dialog/com.example.dialog.AskActivity EXITING}"),
        Ok(vec![application(0, "com.example.dialog", 10)]),
        "a word after the component is not the package's"
    );
}

#[test]
fn focus_read_d2_a_title_without_a_slash_is_a_system_window_as_written() {
    for word in [
        "NotificationShade",
        "PopupWindow:4f2a1c0",
        "android",
        "Splash Screen com.example.app",
    ] {
        assert_eq!(
            display_0(&format!("Window{{3c4d5e6 u0 {word}}}")),
            Ok(vec![system_window(0, word, 0)]),
            "{word}"
        );
    }
    // A first word with a `/` is `<package>/<activity>`: an activity of the system's own package
    // is the application `android`, not a system window.
    assert_eq!(
        display_0("Window{7e8f9a0 u0 android/com.android.internal.app.ChooserActivity}"),
        Ok(vec![application(0, "android", 0)])
    );
}

#[test]
fn focus_read_d3_null_is_no_focus() {
    assert_eq!(
        display_0("null"),
        Ok(vec![DisplayFocusView {
            display_id: 0,
            focus: WindowFocusKind::NoFocus,
            package: None,
            window: None,
            user: None,
        }])
    );
}

#[test]
fn focus_read_d4_each_display_is_a_block_with_its_own_focus_in_the_order_read() {
    let dumpsys = [
        focus_line("Window{0000001 u0 before.any/.Display}"),
        DISPLAY_0.to_owned(),
        "    mDisplayId=0 mDisplayInfo=same display\n".to_owned(),
        DISPLAY_0.to_owned(),
        focus_line("Window{1111111 u0 com.example.app/.MainActivity}"),
        focus_line("Window{2222222 u0 com.example.later/.Ignored}"),
        DISPLAY_2.to_owned(),
        focus_line("Window{3333333 u0 NotificationShade}"),
        "  Display: mDisplayId=7 rootTasks=0 mInitialized=true\n".to_owned(),
    ]
    .concat();
    assert_eq!(
        parse_window_focus(&dumpsys),
        Ok(vec![
            application(0, "com.example.app", 0),
            system_window(2, "NotificationShade", 0),
        ])
    );
    // The filtered query's answer reads the same, before its status line.
    assert_eq!(
        window_focus_query_result(&output(&format!("{dumpsys}ac_dumpsys_rc=0\n")))
            .expect("status 0 reads the displays"),
        [
            application(0, "com.example.app", 0),
            system_window(2, "NotificationShade", 0),
        ]
    );
}

#[test]
fn focus_read_d5_the_status_marker_decides_and_the_query_is_filtered_on_the_device() {
    assert!(
        FOCUS_QUERY.starts_with("{ dumpsys window displays; echo ac_dumpsys_rc=$?; } | grep ")
            && FOCUS_QUERY.contains("-e 'Display: mDisplayId='")
            && !FOCUS_QUERY.contains("-e mDisplayId=")
            && FOCUS_QUERY.contains("-e mCurrentFocus=")
            && FOCUS_QUERY.contains("-e ac_dumpsys_rc="),
        "{FOCUS_QUERY}"
    );
    let shown = format!(
        "{DISPLAY_0}{}",
        focus_line("Window{1111111 u0 com.example.app/.MainActivity}")
    );
    assert_eq!(
        window_focus_query_result(&output(&format!("{shown}ac_dumpsys_rc=0\n")))
            .expect("status 0 reads the displays"),
        [application(0, "com.example.app", 0)]
    );
    for answer in [
        format!("{shown}ac_dumpsys_rc=1\n"),
        format!("{shown}ac_dumpsys_rc=255\n"),
        shown.clone(),
        format!("{shown}ac_dumpsys_rc=x\n"),
        format!(
            "{DISPLAY_0}  mCurrentFocus=Window{{1111111 com.example.app/.A}}\nac_dumpsys_rc=0\n"
        ),
    ] {
        assert!(
            window_focus_query_result(&output(&answer)).is_err(),
            "{answer:?} is a failed read"
        );
    }
}

#[test]
fn focus_read_d6_what_the_parser_does_not_know_is_refused_never_a_display() {
    for record in [
        "Window{1111111 com.example.app/.MainActivity}",
        "Window{1111111 u0 }",
        "Window{1111111 uX NotificationShade}",
        "Window{1111111 u0 com.example.app/.MainActivity",
        "ActivityRecord{1111111 u0 com.example.app/.MainActivity}",
        "",
    ] {
        assert!(display_0(record).is_err(), "{record:?}");
    }
    assert!(
        display_0(&format!("Window{{1111111 u0 {}}}", "w".repeat(257))).is_err(),
        "a word past the answer's bound"
    );
    assert!(
        parse_window_focus(&format!(
            "  Display: mDisplayId= rootTasks=0\n{}",
            focus_line("null")
        ))
        .is_err(),
        "a header without a number"
    );
    let many = (0..=MAX_FOREGROUND_VIEW_DISPLAYS)
        .map(|display| format!("  Display: mDisplayId={display}\n{}", focus_line("null")))
        .collect::<String>();
    assert!(
        parse_window_focus(&many).is_err(),
        "more displays than the bound"
    );
    let bound = (0..MAX_FOREGROUND_VIEW_DISPLAYS)
        .map(|display| format!("  Display: mDisplayId={display}\n{}", focus_line("null")))
        .collect::<String>();
    assert_eq!(
        parse_window_focus(&bound).map(|displays| displays.len()),
        Ok(MAX_FOREGROUND_VIEW_DISPLAYS)
    );
    // Fix round 1: an answer that names no display's focus is a failed read, never no display:
    // nothing, headers without a focus line, a focus line before any header.
    for answer in [
        String::new(),
        DISPLAY_0.to_owned(),
        format!("{DISPLAY_0}{DISPLAY_2}"),
        focus_line("null"),
    ] {
        assert!(parse_window_focus(&answer).is_err(), "{answer:?}");
        assert!(
            window_focus_query_result(&output(&format!("{answer}ac_dumpsys_rc=0\n"))).is_err(),
            "{answer:?} under status 0"
        );
    }
}

#[test]
fn focus_read_d7_only_a_block_header_opens_a_block() {
    // A line inside display 0's block names display 2 without being its header: under the former
    // reading it opened display 2's block, display 0's focus went to display 2 and display 2's own
    // focus was passed over.
    let dumpsys = [
        DISPLAY_0.to_owned(),
        "    mDisplayId=2 mDisplayInfo=another display\n".to_owned(),
        focus_line("Window{1111111 u0 com.example.app/.MainActivity}"),
        DISPLAY_2.to_owned(),
        focus_line("Window{3333333 u0 NotificationShade}"),
    ]
    .concat();
    let read = [
        application(0, "com.example.app", 0),
        system_window(2, "NotificationShade", 0),
    ];
    assert_eq!(parse_window_focus(&dumpsys).expect("two displays"), read);
    assert_eq!(
        window_focus_query_result(&output(&format!("{dumpsys}ac_dumpsys_rc=0\n")))
            .expect("status 0 reads the displays"),
        read
    );
}

/// The arguments of the filtered focus query sent to [`SERIAL`].
fn query_args() -> Vec<&'static str> {
    vec!["-s", SERIAL, "shell", FOCUS_QUERY]
}

/// The arguments of a get-state of [`SERIAL`].
fn get_state_args() -> Vec<&'static str> {
    vec!["-s", SERIAL, "get-state"]
}

/// A query that failed without reaching the device.
fn failed_query() -> DeviceResult<CommandOutput> {
    Err(DeviceError::fatal(
        "synthetic window focus query: adb device offline",
    ))
}

#[test]
fn focus_read_d8_the_query_goes_to_the_serial_and_a_handset_is_never_connected() {
    let shown = format!(
        "{DISPLAY_0}{}ac_dumpsys_rc=0\n",
        focus_line("Window{1111111 u0 com.example.app/.MainActivity}")
    );
    let read = [application(0, "com.example.app", 0)];

    // The one query, its arguments pinned and its answer read as the parser reads it, whether a
    // connect would be allowed or not.
    for connect_allowed in [false, true] {
        let mut adb = ScriptedAdb::answering([Ok(output(&shown))]);
        assert_eq!(
            window_focus_with(SERIAL, connect_allowed, &mut |args| adb.run(args))
                .expect("the displays"),
            read,
            "{connect_allowed}"
        );
        assert_eq!(adb.calls(), [query_args()], "{connect_allowed}");
    }

    // A handset (no connect allowed): the failed query re-checks the state once and connects
    // nothing; the failure names the window focus query, not the foreground's.
    let mut adb = ScriptedAdb::answering([failed_query(), Ok(output("offline\n"))]);
    let error = window_focus_with(SERIAL, false, &mut |args| adb.run(args))
        .expect_err("the handset's adbd does not answer");
    assert_eq!(adb.calls(), [query_args(), get_state_args()]);
    assert!(
        error.message().contains("window focus query failed first")
            && !error.message().contains("foreground query"),
        "{}",
        error.message()
    );

    // An emulator (one connect allowed): get-state, the connect, get-state, and the query once
    // more after the connect brought adbd back.
    let mut adb = ScriptedAdb::answering([
        failed_query(),
        Ok(output("offline\n")),
        Ok(output("connected to neutral-serial\n")),
        Ok(output("device\n")),
        Ok(output(&shown)),
    ]);
    assert_eq!(
        window_focus_with(SERIAL, true, &mut |args| adb.run(args))
            .expect("the displays after the connect"),
        read
    );
    assert_eq!(
        adb.calls(),
        [
            query_args(),
            get_state_args(),
            vec!["connect", SERIAL],
            get_state_args(),
            query_args(),
        ]
    );
}
