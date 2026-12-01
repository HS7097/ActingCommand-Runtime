// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-2 (0.12.114): the read gives each desktop's emulators (one desktop too)
//! and the desktop the calling thread runs on (the Runtime's own); a read is judged for the two
//! danger states, a split and a new emulator that would land beside none of the running ones, only
//! from what it found; and it differs from the setting by a mismatch, which is no danger. The fake
//! desktop system of HOSTDESK-1's gate: the window station lists `Default` and `background`.

use super::gate_511_hostdesk1::{
    BACKGROUND, DEFAULT, EMULATOR, FakeDesktops, HOST, SERVICE_A, found, on, side,
};
use crate::desktop::{
    DesktopSystemError, PlacementHazard, landing_desktop, placement_hazard, placement_mismatch,
    target_desktop,
};
use actingcommand_contract::{
    EmulatorHostMismatch, EmulatorHostPlace, EmulatorHostPlacement, EmulatorHostTarget,
    EmulatorHostUnreadable,
};

/// A host program on `host_desktop` (none when `None`) and one emulator, instance 1, on
/// `emulator_desktop`, the calling thread on `thread_desktop`.
fn one_emulator(
    host_desktop: Option<&str>,
    emulator_desktop: &str,
    thread_desktop: &str,
) -> EmulatorHostPlacement {
    let mut fake = FakeDesktops::new()
        .running(20, EMULATOR, 2)
        .window(emulator_desktop, 20)
        .command_line(20, "emulator.exe -v 1");
    if let Some(desktop) = host_desktop {
        fake = fake.running(10, HOST, 1).window(desktop, 10);
    }
    fake.thread_desktop = Ok(thread_desktop.to_owned());
    fake.read().expect("a reading")
}

fn misplaced(running: &str, landing: &str) -> Option<PlacementHazard> {
    Some(PlacementHazard::Misplaced {
        running: running.to_owned(),
        landing: landing.to_owned(),
    })
}

// The read names the desktop the calling thread runs on, and gives the emulators of a single
// desktop as that desktop's side. A thread desktop the system cannot name leaves it out and reads
// the rest as usual.
#[test]
fn hostdesk2_the_read_names_the_runtimes_own_desktop_and_a_single_desktops_emulators() {
    let read = one_emulator(Some(BACKGROUND), BACKGROUND, BACKGROUND);
    assert_eq!(read.runtime_desktop.as_deref(), Some(BACKGROUND));
    assert_eq!(read.host, on(BACKGROUND));
    assert_eq!(read.emulators, vec![side(BACKGROUND, &[1], 0)]);
    assert!(!read.service_duplicated);

    let mut unnamed = FakeDesktops::new()
        .running(10, HOST, 1)
        .window(DEFAULT, 10)
        .running(20, EMULATOR, 2)
        .window(DEFAULT, 20)
        .command_line(20, "emulator.exe -v 1");
    unnamed.thread_desktop = Err(DesktopSystemError::Os(5));
    assert_eq!(
        unnamed.read(),
        Some(EmulatorHostPlacement {
            host: on(DEFAULT),
            emulators: vec![side(DEFAULT, &[1], 0)],
            service_duplicated: false,
            runtime_desktop: None,
        })
    );
}

// The two danger states. A split: emulators' windows on two desktops, or a service running twice
// (alone, to be confirmed by a later read). A new emulator would land beside none of the running
// ones: the host program runs on another desktop than every emulator's window, or it does not run
// and the Runtime's own desktop, where the vendor's command line brings it up, is another one.
#[test]
fn hostdesk2_a_split_and_a_landing_beside_none_of_the_running_emulators_are_danger_states() {
    let two_desktops = FakeDesktops::new()
        .running(10, HOST, 1)
        .window(DEFAULT, 10)
        .running(20, EMULATOR, 2)
        .window(DEFAULT, 20)
        .running(21, EMULATOR, 2)
        .window(BACKGROUND, 21)
        .read()
        .expect("a reading");
    assert_eq!(
        placement_hazard(&two_desktops),
        Some(PlacementHazard::Split {
            service_alone: false
        })
    );
    let service_twice = FakeDesktops::new()
        .running(30, SERVICE_A, 3)
        .running(31, SERVICE_A, 4)
        .read()
        .expect("a reading");
    assert_eq!(
        service_twice,
        found(EmulatorHostPlace::NotRunning, Vec::new(), true).expect("a reading")
    );
    assert_eq!(
        placement_hazard(&service_twice),
        Some(PlacementHazard::Split {
            service_alone: true
        })
    );

    let host_elsewhere = one_emulator(Some(DEFAULT), BACKGROUND, DEFAULT);
    assert_eq!(landing_desktop(&host_elsewhere), Some(DEFAULT));
    assert_eq!(
        placement_hazard(&host_elsewhere),
        misplaced(BACKGROUND, DEFAULT)
    );
    let host_gone = one_emulator(None, BACKGROUND, DEFAULT);
    assert_eq!(host_gone.host, EmulatorHostPlace::NotRunning);
    assert_eq!(landing_desktop(&host_gone), Some(DEFAULT));
    assert_eq!(placement_hazard(&host_gone), misplaced(BACKGROUND, DEFAULT));
}

// No danger: a read that cannot tell where a new emulator would land (the host program without a
// window, or not running while the Runtime's own desktop cannot be named), every emulator beside
// the host program, and the host program on a desktop the setting does not name. The last one
// differs from the setting, which is no danger.
#[test]
fn hostdesk2_a_read_that_cannot_tell_or_a_setting_not_met_is_no_danger() {
    let without_window = FakeDesktops::new()
        .running(10, HOST, 1)
        .running(20, EMULATOR, 2)
        .window(BACKGROUND, 20)
        .read()
        .expect("a reading");
    assert!(matches!(
        without_window.host,
        EmulatorHostPlace::Unreadable {
            cause: EmulatorHostUnreadable::HostWithoutWindow,
            ..
        }
    ));
    assert_eq!(landing_desktop(&without_window), None);
    assert_eq!(placement_hazard(&without_window), None);

    let mut nameless = FakeDesktops::new()
        .running(20, EMULATOR, 2)
        .window(BACKGROUND, 20);
    nameless.thread_desktop = Err(DesktopSystemError::Os(5));
    let nameless = nameless.read().expect("a reading");
    assert_eq!(landing_desktop(&nameless), None);
    assert_eq!(placement_hazard(&nameless), None);

    for desktop in [DEFAULT, BACKGROUND] {
        let together = one_emulator(Some(desktop), desktop, DEFAULT);
        assert_eq!(placement_hazard(&together), None, "{desktop}");
    }
    let in_front = one_emulator(Some(DEFAULT), DEFAULT, DEFAULT);
    assert_eq!(
        placement_mismatch(
            &in_front,
            target_desktop(EmulatorHostTarget::Background, BACKGROUND)
        ),
        Some(EmulatorHostMismatch::HostOnOtherDesktop)
    );
    assert_eq!(placement_hazard(&in_front), None);
}

// Why a read differs from the setting: the host program on another desktop first; else an
// emulator's window on another desktop while the host program does not run or runs on the
// setting's; nothing while the read cannot tell where the host program runs, or nothing differs.
// `foreground` names the default desktop, whatever the case of the read's name.
#[test]
fn hostdesk2_a_read_differs_from_the_setting_by_its_mismatch_word() {
    let foreground = target_desktop(EmulatorHostTarget::Foreground, BACKGROUND);
    let background = target_desktop(EmulatorHostTarget::Background, BACKGROUND);
    assert_eq!((foreground, background), (DEFAULT, BACKGROUND));

    let behind = one_emulator(Some(BACKGROUND), BACKGROUND, DEFAULT);
    assert_eq!(
        placement_mismatch(&behind, foreground),
        Some(EmulatorHostMismatch::HostOnOtherDesktop)
    );
    assert_eq!(placement_mismatch(&behind, background), None);

    let left_behind = one_emulator(Some(DEFAULT), BACKGROUND, DEFAULT);
    assert_eq!(
        placement_mismatch(&left_behind, foreground),
        Some(EmulatorHostMismatch::EmulatorsOnOtherDesktop)
    );
    let gone = one_emulator(None, BACKGROUND, DEFAULT);
    assert_eq!(
        placement_mismatch(&gone, foreground),
        Some(EmulatorHostMismatch::EmulatorsOnOtherDesktop)
    );
    let nothing = FakeDesktops::new().read().expect("a reading");
    assert_eq!(placement_mismatch(&nothing, background), None);

    let mut unnamed = FakeDesktops::new().running(10, HOST, 1).window(DEFAULT, 10);
    unnamed.station = Err(DesktopSystemError::Os(6));
    let unnamed = unnamed.read().expect("a reading");
    assert_eq!(placement_mismatch(&unnamed, background), None);

    let lower_case = EmulatorHostPlacement {
        host: on("default"),
        emulators: vec![side("default", &[1], 0)],
        service_duplicated: false,
        runtime_desktop: Some(DEFAULT.to_owned()),
    };
    assert_eq!(placement_mismatch(&lower_case, foreground), None);
    assert_eq!(placement_hazard(&lower_case), None);
}
