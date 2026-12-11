// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #511 HOSTDESK-3 (0.12.115): the placement of a host program on its desktop
//! (`place_host_program`) through a fake desktop system whose processes and windows change as the
//! placement ends and starts them, on a clock that moves only while the placement waits. Neutral
//! names as in HOSTDESK-1 (one host program, emulators, two services) and a busy process, a helper
//! and an updater; the window station lists `Default` and `background`, the calling thread runs on
//! `Default`. Nothing of this machine is read, started or ended. Workflow #511 HOSTDESK-4: every
//! start is the host program's, and the fake serves HOSTDESK-4's tests of the rule of the
//! withdrawal (a process found exited or not ended at its end, a helper born just before it).
//! Workflow #511 HOSTDESK-HELD: a process may exit by itself at a time on the fake's clock, and a
//! placement that does nothing says whether it had nothing to do or what held it.

use super::gate_511_hostdesk1::{BACKGROUND, DEFAULT, EMULATOR, HOST, SERVICE_A, SERVICE_B};
use crate::desktop::{
    DesktopControl, DesktopSystem, DesktopSystemError, HostPlacementReport, HostPlacementRequest,
    HostProgram, HostProgramProcesses, HostProgramRoles, HostWithdrawal, ProcessEnd,
    ProcessSnapshotEntry, ProcessStart, StartError, StartedProcess, place_host_program,
    withdraw_host_program,
};
use actingcommand_contract::{
    EmulatorHostPlacementFailure, EmulatorHostPlacementHold, EmulatorHostUnreadable,
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) const BUSY: &str = "vendor-tool.exe";
pub(super) const HELPER: &str = "helper.exe";
pub(super) const UPDATER: &str = "updater.exe";
/// The executable, relative: no path of a machine.
const EXECUTABLE: &str = "vendor/host/host-program.exe";
/// The placement's bound.
pub(super) const WAIT: Duration = Duration::from_secs(10);
/// The first process id and creation time the fake gives a process it starts.
pub(super) const FIRST_STARTED: u32 = 1_000;

fn no_index(_command_line: &str) -> Option<u16> {
    None
}

const ROLES: HostProgramRoles = HostProgramRoles {
    host: &[HOST],
    emulators: &[EMULATOR],
    services: &[SERVICE_A, SERVICE_B],
    instance_index: no_index,
};

const PROCESSES: HostProgramProcesses = HostProgramProcesses {
    busy: &[BUSY],
    helpers: &[HELPER],
    updaters: &[UPDATER],
};

/// One process the fake runs: its snapshot entry, the desktop of its window and from when on the
/// clock it shows there, and its command line. HOSTDESK-HELD: and when on the clock it exits by
/// itself (`None`: never).
pub(super) struct Running {
    entry: ProcessSnapshotEntry,
    window: Option<(String, Duration)>,
    command_line: Option<String>,
    exits_at: Option<Duration>,
}

/// One start the placement asked for: desktop, executable, arguments and directory.
pub(super) type Start = (String, PathBuf, String, PathBuf);

/// The system as the placement changes it, and what it was asked to do.
pub(super) struct World {
    now: Duration,
    processes: Vec<Running>,
    next_started: u32,
    /// How long after its start a started process's window shows on its desktop; `None`: never.
    pub(super) window_after: Option<Duration>,
    executable_present: bool,
    breakaway_allowed: bool,
    /// The id whose process the end finds of another creation time (its id reused meanwhile).
    pub(super) reused_at_end: Option<u32>,
    /// HOSTDESK-4: the id whose process the end finds exited already (gone, ended all the same).
    pub(super) exited_at_end: Option<u32>,
    /// HOSTDESK-4: the id whose process the end cannot end (the system's error 5).
    pub(super) end_fails: Option<u32>,
    /// HOSTDESK-4: helpers (id, parent, creation time) born just before the first process ends.
    pub(super) born_at_end: Vec<(u32, u32, u64)>,
    /// HOSTDESK-HELD fix round 1: processes (when on the clock, id, image name) that start by
    /// themselves, without a window, once the clock reaches that time.
    starting: Vec<(Duration, u32, String)>,
    opened: Vec<String>,
    started: Vec<Start>,
    ended: Vec<u32>,
}

impl World {
    /// The process `process_id` of `image_name`, child of `parent`, created at `created`, its
    /// window on `window` from now on.
    pub(super) fn add(
        &mut self,
        process_id: u32,
        image_name: &str,
        parent: u32,
        created: u64,
        window: Option<&str>,
    ) {
        let now = self.now;
        self.processes.push(Running {
            entry: ProcessSnapshotEntry {
                process_id,
                parent_process_id: parent,
                image_name: image_name.to_owned(),
                created: Some(created),
            },
            window: window.map(|desktop| (desktop.to_owned(), now)),
            command_line: None,
            exits_at: None,
        });
    }
}

pub(super) struct Fake(RefCell<World>);

impl Fake {
    /// Nothing running, an executable in place, a job that lets a child leave it, and a started
    /// process's window showing after 2 s.
    pub(super) fn new() -> Self {
        Self(RefCell::new(World {
            now: Duration::ZERO,
            processes: Vec::new(),
            next_started: FIRST_STARTED,
            window_after: Some(Duration::from_secs(2)),
            executable_present: true,
            breakaway_allowed: true,
            reused_at_end: None,
            exited_at_end: None,
            end_fails: None,
            born_at_end: Vec::new(),
            starting: Vec::new(),
            opened: Vec::new(),
            started: Vec::new(),
            ended: Vec::new(),
        }))
    }

    /// The process `process_id` of `image_name`, child of `parent`, created at `created`, its
    /// window on `window` from the start.
    pub(super) fn running(
        self,
        process_id: u32,
        image_name: &str,
        parent: u32,
        created: u64,
        window: Option<&str>,
    ) -> Self {
        self.0
            .borrow_mut()
            .add(process_id, image_name, parent, created, window);
        self
    }

    /// The host program, process 10 created at 100, its window on `desktop` (none: no window).
    pub(super) fn host_on(self, desktop: Option<&str>) -> Self {
        self.running(10, HOST, 4, 100, desktop)
            .command_line(10, &format!("\"{EXECUTABLE}\" --quiet --tray"))
    }

    /// HOSTDESK-4: the command line of the process `process_id` is `line`.
    pub(super) fn command_line(self, process_id: u32, line: &str) -> Self {
        self.change(|world| {
            for process in &mut world.processes {
                if process.entry.process_id == process_id {
                    process.command_line = Some(line.to_owned());
                }
            }
        })
    }

    pub(super) fn change(self, change: impl FnOnce(&mut World)) -> Self {
        change(&mut self.0.borrow_mut());
        self
    }

    /// HOSTDESK-HELD: the process `process_id` exits by itself once the clock reaches `at`.
    pub(super) fn exits_at(self, process_id: u32, at: Duration) -> Self {
        self.change(|world| {
            for process in &mut world.processes {
                if process.entry.process_id == process_id {
                    process.exits_at = Some(at);
                }
            }
        })
    }

    /// HOSTDESK-HELD fix round 1: the process `process_id` of `image_name` (a child of process 4,
    /// created at 300, without a window) starts by itself once the clock reaches `at`.
    pub(super) fn starts_at(self, at: Duration, process_id: u32, image_name: &str) -> Self {
        self.change(|world| {
            world.starting.push((at, process_id, image_name.to_owned()));
        })
    }

    pub(super) fn place(&self, target: &str, may_attempt: bool) -> Option<HostPlacementReport> {
        self.place_from(Path::new(EXECUTABLE), target, may_attempt)
    }

    /// HOSTDESK-4: a placement of the host program whose executable is `executable`.
    pub(super) fn place_from(
        &self,
        executable: &Path,
        target: &str,
        may_attempt: bool,
    ) -> Option<HostPlacementReport> {
        let program = HostProgram {
            roles: &ROLES,
            processes: &PROCESSES,
            executable,
        };
        let request = HostPlacementRequest {
            target_desktop: target.to_owned(),
            wait: WAIT,
            may_attempt,
        };
        place_host_program(self, self, &program, &request)
    }

    /// HOSTDESK-4 fix round 2: the rule of the withdrawal, made now.
    pub(super) fn withdraw(&self) -> Option<HostWithdrawal> {
        withdraw_host_program(self, self, &ROLES, &PROCESSES)
    }

    pub(super) fn ended(&self) -> Vec<u32> {
        self.0.borrow().ended.clone()
    }

    pub(super) fn started(&self) -> Vec<Start> {
        self.0.borrow().started.clone()
    }

    fn opened(&self) -> Vec<String> {
        self.0.borrow().opened.clone()
    }

    /// HOSTDESK-4: the ids of the running processes of `image_names`, in the order they started.
    pub(super) fn running_ids(&self, image_names: &[&str]) -> Vec<u32> {
        self.processes_named(image_names)
            .expect("the fake lists")
            .iter()
            .map(|entry| entry.process_id)
            .collect()
    }

    /// Where the fake's clock stands.
    pub(super) fn clock(&self) -> Duration {
        self.0.borrow().now
    }

    /// Nothing was opened, started or ended.
    pub(super) fn untouched(&self) -> bool {
        self.opened().is_empty() && self.started().is_empty() && self.ended().is_empty()
    }
}

impl DesktopSystem for Fake {
    fn window_station_name(&self) -> Result<String, DesktopSystemError> {
        Ok("WinSta0".to_owned())
    }

    fn thread_desktop_name(&self) -> Result<String, DesktopSystemError> {
        Ok(DEFAULT.to_owned())
    }

    fn desktop_names(&self) -> Result<Vec<String>, DesktopSystemError> {
        Ok(vec![DEFAULT.to_owned(), BACKGROUND.to_owned()])
    }

    fn desktop_window_processes(
        &self,
        desktop: &str,
        _time_left: Duration,
    ) -> Result<Vec<u32>, DesktopSystemError> {
        let world = self.0.borrow();
        Ok(world
            .processes
            .iter()
            .filter(|process| {
                process
                    .window
                    .as_ref()
                    .is_some_and(|(on, from)| on == desktop && *from <= world.now)
            })
            .map(|process| process.entry.process_id)
            .collect())
    }

    fn processes_named(
        &self,
        image_names: &[&str],
    ) -> Result<Vec<ProcessSnapshotEntry>, DesktopSystemError> {
        Ok(self
            .0
            .borrow()
            .processes
            .iter()
            .filter(|process| {
                image_names
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&process.entry.image_name))
            })
            .map(|process| process.entry.clone())
            .collect())
    }

    fn process_created(&self, process_id: u32) -> Option<u64> {
        self.0
            .borrow()
            .processes
            .iter()
            .find(|process| process.entry.process_id == process_id)
            .and_then(|process| process.entry.created)
    }

    fn process_command_line(&self, process_id: u32) -> Option<String> {
        self.0
            .borrow()
            .processes
            .iter()
            .find(|process| process.entry.process_id == process_id)
            .and_then(|process| process.command_line.clone())
    }

    fn now(&self) -> Duration {
        self.0.borrow().now
    }
}

impl DesktopControl for Fake {
    fn executable_exists(&self, _path: &Path) -> bool {
        self.0.borrow().executable_present
    }

    fn open_desktop(&self, name: &str) -> Result<(), DesktopSystemError> {
        self.0.borrow_mut().opened.push(name.to_owned());
        Ok(())
    }

    fn breakaway_allowed(&self) -> Result<bool, DesktopSystemError> {
        Ok(self.0.borrow().breakaway_allowed)
    }

    /// A start is always the host program's (HOSTDESK-4: whatever the executable's file name, as
    /// the provider's executable is a vendor's name).
    fn start_process(&self, start: &ProcessStart<'_>) -> Result<StartedProcess, StartError> {
        let mut world = self.0.borrow_mut();
        let process_id = world.next_started;
        world.next_started += 1;
        let image_name = HOST.to_owned();
        let window = world
            .window_after
            .map(|after| (start.desktop.to_owned(), world.now + after));
        world.processes.push(Running {
            entry: ProcessSnapshotEntry {
                process_id,
                parent_process_id: 4,
                image_name,
                created: Some(u64::from(process_id)),
            },
            window,
            command_line: None,
            exits_at: None,
        });
        world.started.push((
            start.desktop.to_owned(),
            start.executable.to_path_buf(),
            start.arguments.to_owned(),
            start.directory.to_path_buf(),
        ));
        Ok(StartedProcess {
            process_id,
            created: Some(u64::from(process_id)),
        })
    }

    fn end_process(
        &self,
        process_id: u32,
        created: u64,
        _wait: Duration,
    ) -> Result<ProcessEnd, DesktopSystemError> {
        let mut world = self.0.borrow_mut();
        for (helper, parent, born) in std::mem::take(&mut world.born_at_end) {
            world.add(helper, HELPER, parent, born, None);
        }
        if world.end_fails == Some(process_id) {
            return Err(DesktopSystemError::Os(5));
        }
        let reused = world.reused_at_end == Some(process_id);
        let Some(index) = world
            .processes
            .iter()
            .position(|process| process.entry.process_id == process_id)
        else {
            return Ok(ProcessEnd::IdentityChanged);
        };
        if reused {
            world.processes[index].entry.created = Some(created + 7);
        }
        if world.processes[index].entry.created != Some(created) {
            return Ok(ProcessEnd::IdentityChanged);
        }
        world.processes.remove(index);
        // HOSTDESK-4: one that had exited already is gone, ended by no one.
        if world.exited_at_end != Some(process_id) {
            world.ended.push(process_id);
        }
        Ok(ProcessEnd::Exited)
    }

    /// HOSTDESK-HELD: a process whose exit time the clock reached is gone. Fix round 1: one whose
    /// start time it reached runs, after those already running.
    fn pause(&self, duration: Duration) {
        let mut world = self.0.borrow_mut();
        world.now += duration;
        let now = world.now;
        world
            .processes
            .retain(|process| process.exits_at.is_none_or(|at| at > now));
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut world.starting)
            .into_iter()
            .partition(|(at, _, _)| *at <= now);
        world.starting = later;
        for (_, process_id, image_name) in due {
            world.add(process_id, &image_name, 4, 300, None);
        }
    }
}

fn executable() -> PathBuf {
    PathBuf::from(EXECUTABLE)
}

fn directory() -> PathBuf {
    executable()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

// The host program runs on `Default` and belongs on `background`, no emulator runs: it is
// replaced back to back. Ended (its creation time the read's), then started at once on
// `background` with its own arguments in its own directory, and seen there alone 2 s later. Of the
// three helper processes only the one that is its own child (by its parent, created after it) is
// ended: not one whose parent id names it but that is older than it (the id named another process
// then), and not another program's. A service running once holds nothing and is left running.
#[test]
fn hostdesk3_a_host_program_on_another_desktop_is_replaced_and_only_its_own_helpers_end() {
    let fake = Fake::new()
        .host_on(Some(DEFAULT))
        .running(11, HELPER, 10, 101, None)
        .running(12, HELPER, 10, 50, None)
        .running(13, HELPER, 77, 102, None)
        .running(30, SERVICE_A, 4, 90, None);
    assert_eq!(
        fake.place(BACKGROUND, true),
        Some(HostPlacementReport::Replaced {
            process_id: FIRST_STARTED,
            replaced: 10,
            helpers_ended: 1,
            helpers_left: 0,
            elapsed: Duration::from_secs(2),
        })
    );
    assert_eq!(fake.ended(), vec![10, 11]);
    assert_eq!(
        fake.started(),
        vec![(
            BACKGROUND.to_owned(),
            executable(),
            "--quiet --tray".to_owned(),
            directory()
        )]
    );
    assert_eq!(fake.opened(), vec![BACKGROUND.to_owned()]);
    let left = fake
        .processes_named(&[HELPER, SERVICE_A])
        .expect("the fake lists")
        .iter()
        .map(|entry| entry.process_id)
        .collect::<Vec<_>>();
    assert_eq!(left, vec![12, 13, 30]);
}

// Strong evidence only: while an emulator's process runs, even without a window yet, or the busy
// vendor tool, or a service twice, nothing is opened, ended or started, whether the host program
// runs on another desktop or does not run. HOSTDESK-HELD: each placement is held, by its word,
// naming where the host program runs and the processes listed; the busy tool, which never exits
// here, is waited for until a third of the bound has passed (fix round 1), the others hold it at
// once.
#[test]
fn hostdesk3_while_an_emulator_or_a_busy_process_runs_the_host_program_is_untouched() {
    let held = |hold, host_desktop: Option<&str>, running: &[&str]| {
        Some(HostPlacementReport::Held {
            hold,
            host_desktop: host_desktop.map(str::to_owned),
            running: running.iter().map(|name| (*name).to_owned()).collect(),
        })
    };
    let cases = [
        (
            Fake::new()
                .host_on(Some(DEFAULT))
                .running(20, EMULATOR, 10, 200, None),
            held(
                EmulatorHostPlacementHold::EmulatorRunning,
                Some(DEFAULT),
                &[HOST, EMULATOR],
            ),
            Duration::ZERO,
        ),
        (
            Fake::new()
                .host_on(Some(DEFAULT))
                .running(21, BUSY, 4, 200, None),
            held(
                EmulatorHostPlacementHold::BusyProcess,
                Some(DEFAULT),
                &[HOST, BUSY],
            ),
            WAIT / 3,
        ),
        (
            Fake::new().running(20, EMULATOR, 4, 200, None),
            held(
                EmulatorHostPlacementHold::EmulatorRunning,
                None,
                &[EMULATOR],
            ),
            Duration::ZERO,
        ),
        (
            Fake::new()
                .host_on(Some(DEFAULT))
                .running(30, SERVICE_A, 4, 90, None)
                .running(31, SERVICE_A, 4, 91, None),
            held(
                EmulatorHostPlacementHold::ServiceTwice,
                Some(DEFAULT),
                &[HOST, SERVICE_A, SERVICE_A],
            ),
            Duration::ZERO,
        ),
    ];
    for (case, (fake, report, waited)) in cases.iter().enumerate() {
        assert_eq!(fake.place(BACKGROUND, true), *report, "case {case}");
        assert_eq!(fake.clock(), *waited, "case {case}");
        assert!(fake.untouched(), "case {case}");
    }
}

// A read that cannot tell moves nothing: the host program runs without a window yet.
#[test]
fn hostdesk3_a_read_that_cannot_tell_moves_nothing() {
    let fake = Fake::new().host_on(None);
    assert_eq!(
        fake.place(BACKGROUND, true),
        Some(HostPlacementReport::Unread {
            cause: EmulatorHostUnreadable::HostWithoutWindow,
            desktop: None,
            os_error: None,
        })
    );
    assert!(fake.untouched());
}

// The host program's id names a process of another creation time when it is to be ended (its id
// reused since the read): nothing is ended, its helper included, and nothing is started.
#[test]
fn hostdesk3_a_host_program_whose_creation_time_changed_is_not_ended() {
    let fake = Fake::new()
        .host_on(Some(DEFAULT))
        .running(11, HELPER, 10, 101, None)
        .change(|world| world.reused_at_end = Some(10));
    assert_eq!(
        fake.place(BACKGROUND, true),
        Some(HostPlacementReport::Failed {
            failure: EmulatorHostPlacementFailure::HostIdentityChanged,
            os_error: None,
            process_id: None,
            replaced: None,
        })
    );
    assert!(fake.ended().is_empty());
    assert!(fake.started().is_empty());
}

// An updater runs under the host program: it is not replaced, and the report names the updater.
#[test]
fn hostdesk3_an_updater_running_keeps_the_host_program_where_it_is() {
    let fake = Fake::new()
        .host_on(Some(DEFAULT))
        .running(15, UPDATER, 10, 150, None);
    assert_eq!(
        fake.place(BACKGROUND, true),
        Some(HostPlacementReport::UpdaterRunning { process_id: 15 })
    );
    assert!(fake.untouched());
}

// The host program does not run and the Runtime's desktop (`Default`) is not the target: started
// on `background` without arguments and seen there 1 s later. It does not run and the target is
// the Runtime's own desktop, or it already runs on the target: untouched (HOSTDESK-HELD: in place,
// nothing to do).
#[test]
fn hostdesk3_a_host_program_that_does_not_run_is_started_on_the_target() {
    let fake = Fake::new().change(|world| world.window_after = Some(Duration::from_secs(1)));
    assert_eq!(
        fake.place(BACKGROUND, true),
        Some(HostPlacementReport::Started {
            process_id: FIRST_STARTED,
            elapsed: Duration::from_secs(1),
        })
    );
    assert_eq!(
        fake.started(),
        vec![(
            BACKGROUND.to_owned(),
            executable(),
            String::new(),
            directory()
        )]
    );
    assert!(fake.ended().is_empty());

    let own = Fake::new();
    assert_eq!(own.place(DEFAULT, true), Some(HostPlacementReport::InPlace));
    assert!(own.untouched());
    let placed = Fake::new().host_on(Some(BACKGROUND));
    assert_eq!(
        placed.place(BACKGROUND, true),
        Some(HostPlacementReport::InPlace)
    );
    assert!(placed.untouched());
}

// Within the spacing a due replacement does nothing and says so; a job that lets no child leave
// it refuses before anything is ended; a missing executable fails before anything is opened.
#[test]
fn hostdesk3_spacing_a_refused_breakaway_and_a_missing_executable_end_nothing() {
    let spaced = Fake::new().host_on(Some(DEFAULT));
    assert_eq!(
        spaced.place(BACKGROUND, false),
        Some(HostPlacementReport::Spaced)
    );
    assert!(spaced.untouched());

    let jailed = Fake::new()
        .host_on(Some(DEFAULT))
        .change(|world| world.breakaway_allowed = false);
    assert_eq!(
        jailed.place(BACKGROUND, true),
        Some(HostPlacementReport::BreakawayRefused {
            replaced: None,
            os_error: None,
        })
    );
    assert!(jailed.ended().is_empty());
    assert!(jailed.started().is_empty());

    let missing = Fake::new()
        .host_on(Some(DEFAULT))
        .change(|world| world.executable_present = false);
    assert_eq!(
        missing.place(BACKGROUND, true),
        Some(HostPlacementReport::Failed {
            failure: EmulatorHostPlacementFailure::ExecutableMissing,
            os_error: None,
            process_id: None,
            replaced: None,
        })
    );
    assert!(missing.untouched());
}

// A started host program whose window never shows on the target is a failure once the bound has
// passed on the fake's clock, naming it; it is left running and nothing else is ended.
#[test]
fn hostdesk3_a_started_host_program_not_seen_in_time_fails_and_is_left_as_it_is() {
    let fake = Fake::new().change(|world| world.window_after = None);
    assert_eq!(
        fake.place(BACKGROUND, true),
        Some(HostPlacementReport::Failed {
            failure: EmulatorHostPlacementFailure::NotSeenOnTarget,
            os_error: None,
            process_id: Some(FIRST_STARTED),
            replaced: None,
        })
    );
    assert_eq!(fake.clock(), WAIT);
    assert!(fake.ended().is_empty());
    assert_eq!(fake.started().len(), 1);
}
