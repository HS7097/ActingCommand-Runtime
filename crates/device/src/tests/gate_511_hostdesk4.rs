// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-4 (0.12.116): on HOSTDESK-3's fake desktop system, which is also the
//! vendor's command line the placement asks. The host program is started by plain paths whatever
//! form the installation's path has, a replaced one's arguments are found in either writing of its
//! program, a host program the placement started that takes no commands is withdrawn with its own
//! helpers and nothing else, and one that takes them is placed as before. Paths are of no machine.

use super::gate_511_hostdesk1::{BACKGROUND, DEFAULT, HOST, SERVICE_A};
use super::gate_511_hostdesk3::{FIRST_STARTED, Fake, HELPER, Start, WAIT, World};
use crate::desktop::{HostPlacementReport, ProcessStart, start_command_line};
use crate::mumu_host::mumu_host_executable;
use actingcommand_contract::EmulatorHostPlacementFailure;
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

// A host program the placement started, seen alone on the target 2 s after the start, that the
// vendor's command line does not answer through (asked once, with the 8 s left of the bound) is
// withdrawn: ended by its id and creation time, then of the helpers only its own child created
// after it (not one under its id but older, nor another program's), and nothing else; the report
// names it, `left` 0. After a replacement the replaced one and its own helper were ended before,
// and no host program is left running either way, so the vendor's command line brings its own up.
// Seen only when nothing is left of the bound, it is withdrawn without an ask.
#[test]
fn hostdesk4_a_started_host_program_that_takes_no_commands_is_withdrawn_with_its_own_helpers() {
    let own_helpers = |world: &mut World| {
        world.add(1_001, HELPER, FIRST_STARTED, 1_001, None);
        world.add(1_002, HELPER, FIRST_STARTED, 999, None);
        world.add(1_003, HELPER, 77, 1_003, None);
    };
    let started = Fake::new()
        .running(30, SERVICE_A, 4, 90, None)
        .change(|world| {
            world.answers = false;
            world.on_ask = Some(Box::new(own_helpers));
        });
    assert_eq!(
        started.place(BACKGROUND, true),
        Some(HostPlacementReport::NotTakingCommands {
            process_id: FIRST_STARTED,
            replaced: None,
            left: 0,
            os_error: None,
        })
    );
    assert_eq!(started.asked(), vec![WAIT - SHOWN_AFTER]);
    assert_eq!(started.ended(), vec![FIRST_STARTED, 1_001]);
    assert!(started.running_ids(&[HOST]).is_empty());
    assert_eq!(
        started.running_ids(&[HELPER, SERVICE_A]),
        vec![30, 1_002, 1_003]
    );

    let replaced = Fake::new()
        .host_on(Some(DEFAULT))
        .running(11, HELPER, 10, 101, None)
        .change(|world| {
            world.answers = false;
            world.on_ask = Some(Box::new(own_helpers));
        });
    assert_eq!(
        replaced.place(BACKGROUND, true),
        Some(HostPlacementReport::NotTakingCommands {
            process_id: FIRST_STARTED,
            replaced: Some(10),
            left: 0,
            os_error: None,
        })
    );
    assert_eq!(replaced.ended(), vec![10, 11, FIRST_STARTED, 1_001]);
    assert!(replaced.running_ids(&[HOST]).is_empty());

    let late = Fake::new().change(|world| world.window_after = Some(WAIT));
    assert_eq!(
        late.place(BACKGROUND, true),
        Some(HostPlacementReport::NotTakingCommands {
            process_id: FIRST_STARTED,
            replaced: None,
            left: 0,
            os_error: None,
        })
    );
    assert!(late.asked().is_empty());
    assert_eq!(late.ended(), vec![FIRST_STARTED]);
}

// A check that fails never ends a host program someone else started: the one started exited
// while it was asked and another program's host program (with its helper) runs instead, or the
// started one's id names a process of another creation time when it is to be ended; nothing is
// ended, not even a helper under the started one's id, and the report names the one the placement
// started. A host program already on the target is no placement: the vendor's command line is not
// asked and nothing is touched.
#[test]
fn hostdesk4_a_host_program_someone_else_started_is_not_ended_when_the_check_fails() {
    let instead = Fake::new().change(|world| {
        world.answers = false;
        world.on_ask = Some(Box::new(|world: &mut World| {
            world.exit(FIRST_STARTED);
            world.add(50, HOST, 4, 5_000, Some(BACKGROUND));
            world.add(51, HELPER, 50, 5_001, None);
            world.add(1_001, HELPER, FIRST_STARTED, 1_001, None);
        }));
    });
    assert_eq!(
        instead.place(BACKGROUND, true),
        Some(HostPlacementReport::NotTakingCommands {
            process_id: FIRST_STARTED,
            replaced: None,
            left: 0,
            os_error: None,
        })
    );
    assert!(instead.ended().is_empty());
    assert_eq!(instead.running_ids(&[HOST, HELPER]), vec![50, 51, 1_001]);

    let reused = Fake::new().change(|world| {
        world.answers = false;
        world.reused_at_end = Some(FIRST_STARTED);
    });
    assert_eq!(
        reused.place(BACKGROUND, true),
        Some(HostPlacementReport::NotTakingCommands {
            process_id: FIRST_STARTED,
            replaced: None,
            left: 0,
            os_error: None,
        })
    );
    assert!(reused.ended().is_empty());
    assert_eq!(reused.running_ids(&[HOST]), vec![FIRST_STARTED]);

    let theirs = Fake::new()
        .host_on(Some(BACKGROUND))
        .change(|world| world.answers = false);
    assert_eq!(
        theirs.place(BACKGROUND, true),
        Some(HostPlacementReport::Untouched)
    );
    assert!(theirs.asked().is_empty());
    assert!(theirs.untouched());
}

// A host program that takes the vendor's commands is placed exactly as before: started or
// replaced, the same report, asked once with what is left of the bound, nothing more ended. A
// placement that starts nothing (within the spacing) or whose start is not seen asks nothing; the
// one not seen is left as before.
#[test]
fn hostdesk4_a_host_program_that_takes_commands_is_placed_as_before_and_only_a_placement_asks() {
    let started = Fake::new();
    assert_eq!(
        started.place(BACKGROUND, true),
        Some(HostPlacementReport::Started {
            process_id: FIRST_STARTED,
            elapsed: SHOWN_AFTER,
        })
    );
    assert_eq!(started.asked(), vec![WAIT - SHOWN_AFTER]);
    assert!(started.ended().is_empty());

    let replaced = Fake::new()
        .host_on(Some(DEFAULT))
        .running(11, HELPER, 10, 101, None);
    assert_eq!(
        replaced.place(BACKGROUND, true),
        Some(HostPlacementReport::Replaced {
            process_id: FIRST_STARTED,
            replaced: 10,
            helpers_ended: 1,
            helpers_left: 0,
            elapsed: SHOWN_AFTER,
        })
    );
    assert_eq!(replaced.asked(), vec![WAIT - SHOWN_AFTER]);
    assert_eq!(replaced.ended(), vec![10, 11]);
    assert_eq!(replaced.running_ids(&[HOST]), vec![FIRST_STARTED]);

    let spaced = Fake::new()
        .host_on(Some(DEFAULT))
        .change(|world| world.answers = false);
    assert_eq!(
        spaced.place(BACKGROUND, false),
        Some(HostPlacementReport::Spaced)
    );
    assert!(spaced.asked().is_empty());

    let unseen = Fake::new().change(|world| {
        world.answers = false;
        world.window_after = None;
    });
    assert_eq!(
        unseen.place(BACKGROUND, true),
        Some(HostPlacementReport::Failed {
            failure: EmulatorHostPlacementFailure::NotSeenOnTarget,
            os_error: None,
            process_id: Some(FIRST_STARTED),
            replaced: None,
        })
    );
    assert!(unseen.asked().is_empty());
    assert!(unseen.ended().is_empty());
}
