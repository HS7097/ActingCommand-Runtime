// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-4 (0.12.116; fix round 2): on HOSTDESK-3's fake desktop system. The host
//! program is started by plain paths whatever form the installation's path has, and a replaced
//! one's arguments are found in either writing of its program; a placement on the default desktop
//! starts nothing and only ends a host program found elsewhere. The rule of the withdrawal ends a
//! host program only on strong evidence and only off the default desktop, whoever started it, by
//! its id and creation time, then its own helpers of the listings before and after its end. Paths
//! are of no machine.

use super::gate_511_hostdesk1::{BACKGROUND, DEFAULT, EMULATOR, HOST, SERVICE_A};
use super::gate_511_hostdesk3::{BUSY, FIRST_STARTED, Fake, HELPER, Start, UPDATER};
use crate::desktop::{HostPlacementReport, HostWithdrawal, ProcessStart, start_command_line};
use crate::mumu_host::mumu_host_executable;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long after its start the fake's host program shows its window (HOSTDESK-3's fake).
const SHOWN_AFTER: Duration = Duration::from_secs(2);

/// The text of `path`, for a look for the verbatim prefix.
fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The command line the placement's one start of `start` was made with.
fn command_line_of(start: &Start) -> String {
    let (desktop, executable, arguments, directory) = start;
    start_command_line(&ProcessStart {
        desktop,
        executable,
        arguments,
        directory,
    })
    .to_string_lossy()
    .into_owned()
}

/// The started host program's executable, directory and command line carry no verbatim prefix.
fn assert_plain(start: &Start, root: &str) {
    let (_, executable, _, directory) = start;
    let line = command_line_of(start);
    for written in [text(executable), text(directory), line.clone()] {
        assert!(!written.contains(r"\\?\"), "{written}");
    }
    assert!(executable.starts_with(root), "{executable:?}");
    assert!(directory.starts_with(root), "{directory:?}");
    assert!(line.starts_with(&format!("\"{root}")), "{line}");
}

/// The host program (process 10, created at 100) alone on `background` with its own helper
/// (process 11, created after it).
fn on_background() -> Fake {
    Fake::new()
        .host_on(Some(BACKGROUND))
        .running(11, HELPER, 10, 101, None)
}

/// The rule's answer for the host program 10 ended on `background` with nothing left.
fn ended_on_background() -> Option<HostWithdrawal> {
    Some(HostWithdrawal::Ended {
        process_id: 10,
        desktop: BACKGROUND.to_owned(),
        left: 0,
    })
}

// An installation found by a canonical, so verbatim, path (a drive's `\\?\X:\` or a share's
// `\\?\UNC\`) gives the host program's executable by its plain path, under the plain root; started
// from it, its executable, working directory and command line carry no `\\?\`, a replacement's too
// (with the replaced one's arguments). A verbatim root that has no plain form gives no executable,
// so nothing is started by it.
#[test]
fn hostdesk4_a_host_program_is_started_by_plain_paths_from_a_verbatim_installation() {
    let drive = mumu_host_executable(Path::new(r"\\?\X:\Vendor\Emu\tools\cli.exe"))
        .expect("a drive's plain path");
    assert!(!text(&drive).contains(r"\\?\"), "{drive:?}");
    assert_eq!(
        drive.parent().and_then(Path::parent),
        Some(Path::new(r"X:\Vendor\Emu"))
    );
    let share = mumu_host_executable(Path::new(r"\\?\UNC\server\share\Emu\tools\cli.exe"))
        .expect("a share's plain path");
    assert!(!text(&share).contains(r"\\?\"), "{share:?}");
    assert_eq!(
        share.parent().and_then(Path::parent),
        Some(Path::new(r"\\server\share\Emu"))
    );
    assert_eq!(
        mumu_host_executable(Path::new(r"\\?\Volume{0123}\Emu\tools\cli.exe")),
        None
    );

    let started = Fake::new();
    assert_eq!(
        started.place_from(&drive, BACKGROUND, true),
        Some(HostPlacementReport::Started {
            process_id: FIRST_STARTED,
            elapsed: SHOWN_AFTER,
        })
    );
    let starts = started.started();
    let [start] = &starts[..] else {
        panic!("one start: {starts:?}");
    };
    assert_eq!(start.1, drive);
    assert_plain(start, r"X:\Vendor\Emu");

    let replaced = Fake::new().host_on(Some(DEFAULT)).command_line(
        10,
        r#""\\?\UNC\server\share\Emu\nx\host-program.exe" --quiet"#,
    );
    assert!(matches!(
        replaced.place_from(&share, BACKGROUND, true),
        Some(HostPlacementReport::Replaced { replaced: 10, .. })
    ));
    let starts = replaced.started();
    let [start] = &starts[..] else {
        panic!("one start: {starts:?}");
    };
    assert_eq!(start.2, "--quiet");
    assert_plain(start, r"\\server\share\Emu");
}

// The host program to replace has its own arguments after its program in either writing: in
// quotes with the verbatim prefix (as 0.12.115 started it), without quotes by the plain path that
// holds a blank and two blanks before its arguments (as the vendor's command line starts it), and
// without quotes by the verbatim path in another case. Each is started again with exactly them.
#[test]
fn hostdesk4_a_replaced_host_programs_arguments_are_found_in_either_writing() {
    let executable = PathBuf::from(r"X:\Vendor Files\Emu\host\host-program.exe");
    let lines = [
        r#""\\?\X:\Vendor Files\Emu\host\host-program.exe" --quiet --tray"#,
        r"X:\Vendor Files\Emu\host\host-program.exe  --quiet --tray",
        r"\\?\x:\vendor files\emu\HOST\HOST-PROGRAM.EXE --quiet --tray",
    ];
    for (case, line) in lines.iter().enumerate() {
        let fake = Fake::new().host_on(Some(DEFAULT)).command_line(10, line);
        assert!(
            matches!(
                fake.place_from(&executable, BACKGROUND, true),
                Some(HostPlacementReport::Replaced { replaced: 10, .. })
            ),
            "case {case}"
        );
        let started = fake.started();
        let [(_, _, arguments, _)] = &started[..] else {
            panic!("case {case}: one start: {started:?}");
        };
        assert_eq!(arguments, "--quiet --tray", "case {case}");
    }
}

// Fix round 1: the rule of the withdrawal, on strong evidence (the host program alone on
// `background`, no emulator, busy process or updater, a service running once), ends the host
// program by its id and creation time, whoever started it, then of the helpers only its own
// children created after it: the one listed before its end and the one born just before its end,
// which only the listing after it finds; not one under its id but older than it, nor another
// program's. The service stays, nothing is started.
#[test]
fn hostdesk4_the_rule_ends_a_host_program_off_the_default_desktop_with_its_own_helpers_of_both_listings()
 {
    let fake = on_background()
        .running(12, HELPER, 10, 50, None)
        .running(13, HELPER, 77, 102, None)
        .running(30, SERVICE_A, 4, 90, None)
        .change(|world| world.born_at_end = vec![(14, 10, 103)]);
    assert_eq!(fake.withdraw(), ended_on_background());
    assert_eq!(fake.ended(), vec![10, 11, 14]);
    assert!(fake.running_ids(&[HOST]).is_empty());
    assert_eq!(fake.running_ids(&[HELPER, SERVICE_A]), vec![12, 13, 30]);
    assert!(fake.started().is_empty());
}

// Without the strong evidence, or on `Default`, the rule ends nothing: an emulator's process runs
// (without a window yet), the busy vendor tool runs, an updater runs, a service runs twice, two
// host programs run (both on `background`), the host program runs on `Default` (where a person may
// be looking at it), the desktop it runs on cannot be read (no window yet), or none runs.
#[test]
fn hostdesk4_the_rule_ends_nothing_without_strong_evidence_or_on_the_default_desktop() {
    let cases = [
        on_background().running(20, EMULATOR, 10, 200, None),
        on_background().running(21, BUSY, 4, 200, None),
        on_background().running(22, UPDATER, 10, 200, None),
        on_background()
            .running(30, SERVICE_A, 4, 90, None)
            .running(31, SERVICE_A, 4, 91, None),
        on_background().running(40, HOST, 4, 400, Some(BACKGROUND)),
        Fake::new()
            .host_on(Some(DEFAULT))
            .running(11, HELPER, 10, 101, None),
        Fake::new().host_on(None).running(11, HELPER, 10, 101, None),
        Fake::new(),
    ];
    for (case, fake) in cases.iter().enumerate() {
        assert_eq!(
            fake.withdraw(),
            Some(HostWithdrawal::Untouched),
            "case {case}"
        );
        assert!(fake.untouched(), "case {case}");
    }
}

// By its id and creation time only: when the id names a process of another creation time by the
// time it is to be ended, nothing is ended, its helper included. One found exited by then counts as
// ended, and its own helper is ended after it. One the system does not let end leaves everything
// running and is counted with its listed helper, with the system's error.
#[test]
fn hostdesk4_the_rule_ends_by_identity_and_counts_an_exited_host_program_as_ended() {
    let reused = on_background().change(|world| world.reused_at_end = Some(10));
    assert_eq!(reused.withdraw(), Some(HostWithdrawal::Untouched));
    assert!(reused.ended().is_empty());
    assert_eq!(reused.running_ids(&[HOST, HELPER]), vec![10, 11]);

    let exited = on_background().change(|world| world.exited_at_end = Some(10));
    assert_eq!(exited.withdraw(), ended_on_background());
    assert_eq!(exited.ended(), vec![11]);
    assert!(exited.running_ids(&[HOST, HELPER]).is_empty());

    let refused = on_background().change(|world| world.end_fails = Some(10));
    assert_eq!(
        refused.withdraw(),
        Some(HostWithdrawal::EndFailed {
            process_id: 10,
            desktop: BACKGROUND.to_owned(),
            left: 2,
            os_error: Some(5),
        })
    );
    assert!(refused.ended().is_empty());
    assert_eq!(refused.running_ids(&[HOST, HELPER]), vec![10, 11]);
}

// Fix round 1: a placement whose target is `Default` starts nothing. The host program on
// `background` is ended with its own helper (not another program's), the Runtime's own desktop
// being `Default`, where the vendor's command line brings its own up; nothing is started. One that
// does not run is left to the vendor's command line (HOSTDESK-HELD: in place, nothing to do).
#[test]
fn hostdesk4_a_placement_on_the_default_desktop_only_ends_a_host_program_elsewhere() {
    let fake = on_background().running(12, HELPER, 77, 102, None);
    assert_eq!(
        fake.place(DEFAULT, true),
        Some(HostPlacementReport::Ended {
            replaced: 10,
            helpers_ended: 1,
            helpers_left: 0,
            elapsed: Duration::ZERO,
        })
    );
    assert_eq!(fake.ended(), vec![10, 11]);
    assert!(fake.started().is_empty());
    assert!(fake.running_ids(&[HOST]).is_empty());
    assert_eq!(fake.running_ids(&[HELPER]), vec![12]);

    let none = Fake::new();
    assert_eq!(
        none.place(DEFAULT, true),
        Some(HostPlacementReport::InPlace)
    );
    assert!(none.untouched());
}
