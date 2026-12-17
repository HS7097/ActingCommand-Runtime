// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 FOCUS-READ (`contracts/application-lifecycle.md`, "The foreground gate"): the pure
//! parse of `dumpsys window displays` filtered to its display and focus lines, and the verdict of
//! the filtered query on its status marker. No process runs and no device is reached.
//!
//! - focus_read_d1: an application's window names its package and Android user, a clone's too; a
//!   word after the component is not part of the package.
//! - focus_read_d2: a record whose title has no `/` is a system window, its word as written
//!   (`NotificationShade`, `PopupWindow:<hash>`, `android`, a title of several words); one whose
//!   first word has a `/` is an application, `android/<activity>` the application `android`.
//! - focus_read_d3: `null` is no focus.
//! - focus_read_d4: two displays are two blocks, each with its own focus, in the order read; a
//!   focus line before any display and a block's second focus line are passed over; a display
//!   line of the open display stays in its block; a display without a focus line is not named.
//! - focus_read_d5: the status marker decides: a non-zero status, none and a non-integer one are
//!   errors, as is an answer the parser does not know under status 0.
//! - focus_read_d6: what the parser does not know is refused, never read as a display: a record
//!   without its user, without a title, of another shape, a display line without a number, more
//!   displays than the bound.
//!
//! The packages, activities and hashes are neutral and made up.

use crate::adb::{FOCUS_QUERY, window_focus_query_result};
use crate::{CommandOutput, parse_window_focus};
use actingcommand_contract::{DisplayFocusView, MAX_FOREGROUND_VIEW_DISPLAYS, WindowFocusKind};

const DISPLAY_0: &str = "  Display: mDisplayId=0 rootTasks=2 mInitialized=true\n";
const DISPLAY_2: &str = "  Display: mDisplayId=2 rootTasks=1 mInitialized=true\n";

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
fn display_0(record: &str) -> Result<Vec<DisplayFocusView>, String> {
    parse_window_focus(&format!("{DISPLAY_0}{}", focus_line(record)))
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
            && FOCUS_QUERY.contains("-e mDisplayId=")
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
        "a display line without a number"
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
}
