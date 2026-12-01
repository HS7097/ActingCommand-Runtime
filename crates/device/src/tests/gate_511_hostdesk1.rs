// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-1 (0.12.114): where a host program runs, read through a fake desktop
//! system: no window station, desktop or process of this machine is read. Neutral roles: one
//! host program, one emulator process per instance (its command line `-v <index>`) and two
//! services; the window station lists the desktops `Default` and `background`, in that order,
//! and the fake's clock never moves, so no read reaches its bound.

use crate::desktop::{
    DesktopSystem, DesktopSystemError, HOST_PLACEMENT_READ_BOUND, HostProgramRoles,
    ProcessSnapshotEntry, read_host_placement,
};
use actingcommand_contract::EmulatorHostUnreadable as Cause;
use actingcommand_contract::{EmulatorHostPlacement, EmulatorHostSide};
use std::collections::BTreeMap;
use std::time::Duration;

const HOST: &str = "host-program.exe";
const EMULATOR: &str = "emulator.exe";
const SERVICE_A: &str = "service-a.exe";
const SERVICE_B: &str = "service-b.exe";
const DEFAULT: &str = "Default";
const BACKGROUND: &str = "background";

/// The number after `-v` in an emulator's command line.
fn instance_index(command_line: &str) -> Option<u16> {
    let mut words = command_line.split_whitespace();
    while let Some(word) = words.next() {
        if word == "-v" {
            return words.next()?.parse().ok();
        }
    }
    None
}

const ROLES: HostProgramRoles = HostProgramRoles {
    host: &[HOST],
    emulators: &[EMULATOR],
    services: &[SERVICE_A, SERVICE_B],
    instance_index,
};

/// The system as one read sees it: the window station's name, its desktops, the processes that
/// own each desktop's windows, the snapshot, each process's creation time at the later check and
/// its command line.
struct FakeDesktops {
    station: Result<String, DesktopSystemError>,
    desktops: Vec<String>,
    windows: BTreeMap<String, Result<Vec<u32>, DesktopSystemError>>,
    processes: Vec<ProcessSnapshotEntry>,
    created_now: BTreeMap<u32, u64>,
    command_lines: BTreeMap<u32, String>,
}

impl FakeDesktops {
    /// The interactive window station with its two desktops, nothing running.
    fn new() -> Self {
        Self {
            station: Ok("WinSta0".to_owned()),
            desktops: vec![DEFAULT.to_owned(), BACKGROUND.to_owned()],
            windows: BTreeMap::new(),
            processes: Vec::new(),
            created_now: BTreeMap::new(),
            command_lines: BTreeMap::new(),
        }
    }

    /// The process `process_id` of `image_name`, created at `created`, as the snapshot and every
    /// later check see it.
    fn running(mut self, process_id: u32, image_name: &str, created: u64) -> Self {
        self.processes.push(ProcessSnapshotEntry {
            process_id,
            parent_process_id: 4,
            image_name: image_name.to_owned(),
            created: Some(created),
        });
        self.created_now.insert(process_id, created);
        self
    }

    /// A top-level window of `process_id` on `desktop`.
    fn window(mut self, desktop: &str, process_id: u32) -> Self {
        if let Ok(owners) = self
            .windows
            .entry(desktop.to_owned())
            .or_insert_with(|| Ok(Vec::new()))
        {
            owners.push(process_id);
        }
        self
    }

    fn command_line(mut self, process_id: u32, command_line: &str) -> Self {
        self.command_lines
            .insert(process_id, command_line.to_owned());
        self
    }

    /// What the id `process_id` names at the check after the windows were read: a process
    /// created at `created`, or none.
    fn created_now(mut self, process_id: u32, created: Option<u64>) -> Self {
        match created {
            Some(created) => self.created_now.insert(process_id, created),
            None => self.created_now.remove(&process_id),
        };
        self
    }

    /// `desktop` cannot be opened: the system's error `os_error`.
    fn unopenable(mut self, desktop: &str, os_error: u32) -> Self {
        self.windows
            .insert(desktop.to_owned(), Err(DesktopSystemError::Os(os_error)));
        self
    }

    fn read(&self) -> Option<EmulatorHostPlacement> {
        read_host_placement(self, &ROLES, HOST_PLACEMENT_READ_BOUND)
    }
}

impl DesktopSystem for FakeDesktops {
    fn window_station_name(&self) -> Result<String, DesktopSystemError> {
        self.station.clone()
    }

    fn desktop_names(&self) -> Result<Vec<String>, DesktopSystemError> {
        Ok(self.desktops.clone())
    }

    fn desktop_window_processes(
        &self,
        desktop: &str,
        _time_left: Duration,
    ) -> Result<Vec<u32>, DesktopSystemError> {
        self.windows
            .get(desktop)
            .cloned()
            .unwrap_or_else(|| Ok(Vec::new()))
    }

    fn processes_named(
        &self,
        image_names: &[&str],
    ) -> Result<Vec<ProcessSnapshotEntry>, DesktopSystemError> {
        Ok(self
            .processes
            .iter()
            .filter(|process| {
                image_names
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&process.image_name))
            })
            .cloned()
            .collect())
    }

    fn process_created(&self, process_id: u32) -> Option<u64> {
        self.created_now.get(&process_id).copied()
    }

    fn process_command_line(&self, process_id: u32) -> Option<String> {
        self.command_lines.get(&process_id).cloned()
    }

    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

fn side(desktop: &str, instance_indices: &[u16], unnumbered: u32) -> EmulatorHostSide {
    EmulatorHostSide {
        desktop: desktop.to_owned(),
        instance_indices: instance_indices.to_vec(),
        unnumbered,
    }
}

fn unreadable(
    cause: Cause,
    desktop: Option<&str>,
    os_error: Option<u32>,
) -> Option<EmulatorHostPlacement> {
    Some(EmulatorHostPlacement::Unreadable {
        cause,
        desktop: desktop.map(str::to_owned),
        os_error,
    })
}

// Nothing of the host program runs: `not_running`. Emulators left on one desktop and each service
// once do not change it.
#[test]
fn hostdesk1_a_host_program_that_does_not_run_reads_not_running() {
    assert_eq!(
        FakeDesktops::new().read(),
        Some(EmulatorHostPlacement::NotRunning)
    );
    let left = FakeDesktops::new()
        .running(20, EMULATOR, 2)
        .window(BACKGROUND, 20)
        .running(30, SERVICE_A, 3)
        .running(31, SERVICE_B, 3);
    assert_eq!(left.read(), Some(EmulatorHostPlacement::NotRunning));
}

// Every window of the host program on one desktop, its emulator's too, beside another program's
// window: `on_desktop` names that desktop, the default one or another.
#[test]
fn hostdesk1_a_host_program_whose_windows_are_on_one_desktop_reads_that_desktop() {
    for desktop in [DEFAULT, BACKGROUND] {
        let fake = FakeDesktops::new()
            .running(10, HOST, 1)
            .window(desktop, 10)
            .window(desktop, 10)
            .running(20, EMULATOR, 2)
            .window(desktop, 20)
            .running(30, SERVICE_A, 3)
            .running(31, SERVICE_B, 3)
            .window(DEFAULT, 99);
        assert_eq!(
            fake.read(),
            Some(EmulatorHostPlacement::OnDesktop {
                desktop: desktop.to_owned()
            }),
            "{desktop}"
        );
    }
}

// Emulators on both desktops: `split`, a side per desktop in the station's order with the
// instance numbers there, ascending, and the one whose command line gives none counted. A service
// running twice with every emulator on one desktop: `split` too, its one side and
// `service_duplicated`.
#[test]
fn hostdesk1_emulators_on_two_desktops_or_a_service_twice_read_split_with_each_sides_numbers() {
    let two_desktops = FakeDesktops::new()
        .running(10, HOST, 1)
        .window(BACKGROUND, 10)
        .running(20, EMULATOR, 2)
        .window(DEFAULT, 20)
        .command_line(20, "emulator.exe -v 0")
        .running(21, EMULATOR, 2)
        .window(BACKGROUND, 21)
        .command_line(21, "emulator.exe -v 3")
        .running(22, EMULATOR, 2)
        .window(BACKGROUND, 22)
        .command_line(22, "emulator.exe -v 1")
        .running(23, EMULATOR, 2)
        .window(BACKGROUND, 23);
    assert_eq!(
        two_desktops.read(),
        Some(EmulatorHostPlacement::Split {
            sides: vec![side(DEFAULT, &[0], 0), side(BACKGROUND, &[1, 3], 1)],
            service_duplicated: false,
        })
    );
    let service_twice = FakeDesktops::new()
        .running(10, HOST, 1)
        .window(BACKGROUND, 10)
        .running(21, EMULATOR, 2)
        .window(BACKGROUND, 21)
        .command_line(21, "emulator.exe -v 3")
        .running(30, SERVICE_A, 3)
        .running(31, SERVICE_A, 4)
        .running(32, SERVICE_B, 3);
    assert_eq!(
        service_twice.read(),
        Some(EmulatorHostPlacement::Split {
            sides: vec![side(BACKGROUND, &[3], 0)],
            service_duplicated: true,
        })
    );
}

// The host program runs without a window yet, or its windows are on both desktops: `unreadable`,
// with its cause.
#[test]
fn hostdesk1_a_host_program_without_a_window_or_on_two_desktops_reads_unreadable() {
    let starting = FakeDesktops::new().running(10, HOST, 1);
    assert_eq!(
        starting.read(),
        unreadable(Cause::HostWithoutWindow, None, None)
    );
    let both = FakeDesktops::new()
        .running(10, HOST, 1)
        .window(DEFAULT, 10)
        .running(11, HOST, 5)
        .window(BACKGROUND, 11);
    assert_eq!(
        both.read(),
        unreadable(Cause::HostOnSeveralDesktops, None, None)
    );
}

// The snapshot's host program (created at 1) ended and its id now names another process (created
// at 7) with a window on the default desktop, or no process: the window is not taken for the host
// program's, the read is `unreadable` `process_identity_changed`. An emulator's reused id that
// would have made a split does not make one either.
#[test]
fn hostdesk1_a_process_id_reused_since_the_snapshot_is_not_taken_for_the_host_program() {
    let reused = FakeDesktops::new()
        .running(10, HOST, 1)
        .window(DEFAULT, 10)
        .created_now(10, Some(7));
    assert_eq!(
        reused.read(),
        unreadable(Cause::ProcessIdentityChanged, None, None)
    );
    let ended = FakeDesktops::new()
        .running(10, HOST, 1)
        .window(DEFAULT, 10)
        .created_now(10, None);
    assert_eq!(
        ended.read(),
        unreadable(Cause::ProcessIdentityChanged, None, None)
    );
    let emulator = FakeDesktops::new()
        .running(10, HOST, 1)
        .window(BACKGROUND, 10)
        .running(20, EMULATOR, 2)
        .window(BACKGROUND, 20)
        .running(21, EMULATOR, 2)
        .window(DEFAULT, 21)
        .created_now(21, Some(9));
    assert_eq!(
        emulator.read(),
        unreadable(Cause::ProcessIdentityChanged, None, None)
    );
}

// A desktop the window station lists cannot be opened (access denied): the read cannot tell that
// no window of the host program is there, so it is `unreadable` `desktop_unopenable`, naming the
// desktop and the system's error.
#[test]
fn hostdesk1_a_desktop_that_cannot_be_opened_reads_unreadable_naming_it() {
    let fake = FakeDesktops::new()
        .running(10, HOST, 1)
        .window(DEFAULT, 10)
        .unopenable(BACKGROUND, 5);
    assert_eq!(
        fake.read(),
        unreadable(Cause::DesktopUnopenable, Some(BACKGROUND), Some(5))
    );
}

// This process's window station is a service's, not the interactive one: `unreadable`
// `window_station_not_interactive`, whatever runs. One that cannot be named is
// `window_station_unreadable` with the system's error; the interactive one's name in another
// case reads as usual.
#[test]
fn hostdesk1_a_window_station_that_is_not_the_interactive_one_reads_unreadable() {
    let running = || FakeDesktops::new().running(10, HOST, 1).window(DEFAULT, 10);
    let mut service = running();
    service.station = Ok("Service-0x0-3e7$".to_owned());
    assert_eq!(
        service.read(),
        unreadable(Cause::WindowStationNotInteractive, None, None)
    );
    let mut unnamed = running();
    unnamed.station = Err(DesktopSystemError::Os(6));
    assert_eq!(
        unnamed.read(),
        unreadable(Cause::WindowStationUnreadable, None, Some(6))
    );
    let mut lower_case = running();
    lower_case.station = Ok("winsta0".to_owned());
    assert_eq!(
        lower_case.read(),
        Some(EmulatorHostPlacement::OnDesktop {
            desktop: DEFAULT.to_owned()
        })
    );
}

// A platform without window stations gives no reading at all.
#[test]
fn hostdesk1_a_platform_without_window_stations_gives_no_reading() {
    let mut fake = FakeDesktops::new().running(10, HOST, 1).window(DEFAULT, 10);
    fake.station = Err(DesktopSystemError::Unsupported);
    assert_eq!(fake.read(), None);
}
