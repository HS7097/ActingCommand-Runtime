// SPDX-License-Identifier: AGPL-3.0-only

//! Read-only desktop primitives of the Windows window station, and the read of where a host
//! program runs that is built on them (Workflow #511 HOSTDESK-1, since 0.12.114;
//! `contracts/emulator-control.md`, "Where the emulator host runs").
//!
//! Vendor-neutral: a provider names its host program, its emulators and their services in a
//! [`HostProgramRoles`] (MuMu's are in `mumu_host.rs`, the one file that names them). Every system
//! call goes through [`DesktopSystem`], so the read is tested on a fake one: [`SystemDesktop`] makes
//! the calls on Windows and answers [`DesktopSystemError::Unsupported`] on every other platform.
//! Nothing the read calls creates, switches or closes a desktop it did not open, or starts, stops
//! or ends a process (HOSTDESK-3's placement, below, is apart); no call sends a window message, so
//! none of them waits on another process.
//!
//! Workflow #511 HOSTDESK-2 (the same release): the read gives where the host program runs, each
//! desktop's emulators (one desktop too), whether a service runs twice and the desktop the calling
//! thread runs on ([`DesktopSystem::thread_desktop_name`], the Runtime's own). Two judgements of a
//! read, both only from what it found: the danger states ([`placement_hazard`]) and why it differs
//! from where the setting wants the host program ([`placement_mismatch`]).
//!
//! Workflow #511 HOSTDESK-3 (since 0.12.115): the write primitives ([`DesktopControl`]: open or
//! create a desktop and keep it, start a process on a desktop outside this process's job with the
//! user's default environment, end a process only while its creation time is the one read, and
//! wait for its exit) and the one placement built on them ([`place_host_program`]), which acts only
//! on strong evidence: no emulator, no busy process and no service twice by the process table, and
//! a read that could tell. It starts the host program on the target desktop when it does not run
//! and the Runtime's own desktop is another; it replaces it when it runs on another desktop, back
//! to back, ending nothing but the host program the read found and that program's own helpers.
//! Everything else it leaves untouched. Like the read, every call goes through the replaceable
//! system interfaces.
//!
//! Workflow #511 HOSTDESK-4 (since 0.12.116): on 12-02 the first replacement left a host program
//! the vendor's command line could not drive; it had been started by a verbatim path (`\\?\`),
//! the vendor's own start by a plain one. So a host program's executable is named by its plain
//! path (`plain_path`, applied where the provider derives it from the installation), from which
//! its command line (`start_command_line`) and working directory follow; a replaced one's own
//! arguments are found after its program in either writing (`arguments_of`). A placement whose
//! target is the default desktop starts nothing: it only ends a host program found elsewhere, and
//! the vendor's command line brings its own up there; so a host program the Runtime starts runs
//! only on another desktop. A read-only query of the vendor's command line answered while that
//! host program took no command, so no query tells whether a host program takes commands; fix
//! round 1: nor does any memory of a placement. [`withdraw_host_program`] is one rule, made when
//! the Runtime finds a launch refused: on the strong evidence a placement needs (no emulator, no
//! busy process, no updater, no service twice, one host program, a read that could tell), a host
//! program that runs on a desktop other than the default one is ended by its id and creation time,
//! whoever started it, then its own helpers; one on the default desktop, where a person may be
//! looking at it, is never ended.
//!
//! #503 EMU-UNSTOP (since 0.12.128): the read of one emulator instance's own processes
//! ([`read_instance_processes`]) and the end of the one the vendor's stop could not stop
//! ([`end_instance_process`]). Only a process of an emulator's own image whose command line names
//! the instance and no other, whose program lies under the installation's root and that was
//! created before the instance's Stop was sent is the instance's own; exactly one, with nothing
//! in doubt, is ended, by its id and creation time. A virtual machine that names the instance is
//! only noted; the host program, its helpers, the services and every other instance's processes
//! are never read as the instance's own.
//!
//! Workflow #511 HOSTDESK-HELD (since 0.12.155): a placement that does nothing says why. One that
//! has nothing to do is `in_place`; one whose start, replacement or end was due and that the
//! process table held is `held`, with a closed word for what held it, where the host program runs
//! and the image names it listed. While only a busy process holds a due one (a run of the vendor's
//! command line, or an emulator's virtual machine on its way out), no updater runs and an attempt
//! may be made, it reads and lists again every 250 ms until the table is quiet, and then acts as
//! before. Fix round 1: that wait ends a third of the placement's bound after its beginning, so
//! the end, the start and the new host program showing keep the rest of the bound; a table found
//! quiet after a wait is acted on only when the next listing, one tick later, is quiet too; and
//! while an updater runs or within the spacing a busy process holds nothing (no wait; the
//! placement is `updater_running` or `spaced`, as without it). What makes a placement act is
//! unchanged.

use actingcommand_contract::{
    EmulatorHostMismatch, EmulatorHostPlace, EmulatorHostPlacement, EmulatorHostPlacementFailure,
    EmulatorHostPlacementHold, EmulatorHostSide, EmulatorHostTarget, EmulatorHostUnreadable,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The bound of one placement read: each step checks it before it starts, and a window
/// enumeration between two windows; past it the read is `read_bound_exceeded`.
pub const HOST_PLACEMENT_READ_BOUND: Duration = Duration::from_secs(2);

/// The interactive window station, the one whose desktops a person sees.
pub const INTERACTIVE_WINDOW_STATION: &str = "WinSta0";

/// Workflow #511 HOSTDESK-2: the interactive window station's default desktop, where a person
/// works and where the vendor's host program runs unless something moved it: the desktop of the
/// setting `foreground`.
pub const DEFAULT_DESKTOP: &str = "Default";

/// Why a call of [`DesktopSystem`] gave no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopSystemError {
    /// This platform has no window stations.
    Unsupported,
    /// The system call failed with this error number.
    Os(u32),
    /// A window enumeration stopped at the read's deadline.
    PastDeadline,
}

/// One process of a snapshot: its id, its parent's id, its image name and its creation time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSnapshotEntry {
    pub process_id: u32,
    pub parent_process_id: u32,
    pub image_name: String,
    /// When the process was created, in the system's 100 ns units since 1601; `None` when the
    /// process could not be opened to read it (it ended meanwhile, or it is not this user's).
    pub created: Option<u64>,
}

/// The system calls the placement read makes, all read-only; the program's are [`SystemDesktop`]
/// and a test passes its own.
pub trait DesktopSystem {
    /// The name of this process's window station (its self-check).
    fn window_station_name(&self) -> Result<String, DesktopSystemError>;
    /// Workflow #511 HOSTDESK-2: the name of the desktop the calling thread runs on, the
    /// Runtime's own (where a program the Runtime starts lands unless told otherwise).
    fn thread_desktop_name(&self) -> Result<String, DesktopSystemError>;
    /// The desktops of this process's window station that this process may enumerate, in the
    /// order the window station lists them.
    fn desktop_names(&self) -> Result<Vec<String>, DesktopSystemError>;
    /// The process that owns each top-level window of the desktop `desktop`, one entry per
    /// window; an enumeration still running once `time_left` has passed stops with
    /// [`DesktopSystemError::PastDeadline`].
    fn desktop_window_processes(
        &self,
        desktop: &str,
        time_left: Duration,
    ) -> Result<Vec<u32>, DesktopSystemError>;
    /// One snapshot of the processes whose image name is one of `image_names` (compared without
    /// regard to ASCII case), each with its parent and its creation time.
    fn processes_named(
        &self,
        image_names: &[&str],
    ) -> Result<Vec<ProcessSnapshotEntry>, DesktopSystemError>;
    /// The creation time of the process `process_id` names now; `None` when no process has the
    /// id or it cannot be opened.
    fn process_created(&self, process_id: u32) -> Option<u64>;
    /// The command line of the process `process_id`; `None` when it cannot be read.
    fn process_command_line(&self, process_id: u32) -> Option<String>;
    /// #503 EMU-UNSTOP: the full path of the program the process `process_id` runs; `None` when
    /// it cannot be read. A system that cannot read it keeps this `None`.
    fn process_image_path(&self, _process_id: u32) -> Option<String> {
        None
    }
    /// The clock the read's bound is measured by: a monotonic reading from an origin of the
    /// system's own.
    fn now(&self) -> Duration;
}

/// The processes of one host program, by role, and how an emulator's command line names its
/// instance.
#[derive(Debug, Clone, Copy)]
pub struct HostProgramRoles {
    /// The image names of the host program, which starts the emulators.
    pub host: &'static [&'static str],
    /// The image names of an emulator's own process, one per running emulator.
    pub emulators: &'static [&'static str],
    /// The image names of the services every emulator shares, each meant to run once.
    pub services: &'static [&'static str],
    /// The instance number an emulator's command line names.
    pub instance_index: fn(&str) -> Option<u16>,
}

/// One bounded read of where the host program of `roles` runs, through `system`, within
/// `bound`. `None` when the platform has no window stations; otherwise the placement
/// (Workflow #511 HOSTDESK-2):
/// - `host`: `not_running` when no process of the host program runs; `on_desktop` when every
///   window of the host program is on one desktop; else `unreadable` with its cause, as when any
///   step of the read fails;
/// - `emulators`: one side per desktop that holds an emulator's window, one desktop too, its
///   instance numbers ascending and how many emulators give none; empty when the read failed;
/// - `service_duplicated`: whether a service runs twice; `false` when the read failed;
/// - `runtime_desktop`: the calling thread's desktop, the Runtime's own; absent when it could not
///   be named.
///
/// A window counts only while its process is the process of the snapshot: one whose id now
/// names a process of another creation time, or none, makes the read `unreadable`
/// (`process_identity_changed`) rather than be taken for the host program's or an emulator's.
pub fn read_host_placement(
    system: &dyn DesktopSystem,
    roles: &HostProgramRoles,
    bound: Duration,
) -> Option<EmulatorHostPlacement> {
    let runtime_desktop = match system.thread_desktop_name() {
        Ok(name) => Some(name),
        Err(DesktopSystemError::Unsupported) => return None,
        Err(DesktopSystemError::Os(_) | DesktopSystemError::PastDeadline) => None,
    };
    let found = match placement(system, roles, bound) {
        Ok(found) => found,
        Err(Unread::Unsupported) => return None,
        Err(Unread::Cause {
            cause,
            desktop,
            os_error,
        }) => Found {
            host: EmulatorHostPlace::Unreadable {
                cause,
                desktop,
                os_error,
            },
            emulators: Vec::new(),
            service_duplicated: false,
        },
    };
    Some(EmulatorHostPlacement {
        host: found.host,
        emulators: found.emulators,
        service_duplicated: found.service_duplicated,
        runtime_desktop,
    })
}

/// Workflow #511 HOSTDESK-2: the desktop an emulator started now would land on, as `placement`
/// found it: the host program's while it runs on one desktop (it starts the emulators); the
/// Runtime's own while it does not run (the vendor's command line, run by the Runtime, brings the
/// host program up there). `None` when the read cannot tell.
pub fn landing_desktop(placement: &EmulatorHostPlacement) -> Option<&str> {
    match &placement.host {
        EmulatorHostPlace::OnDesktop { desktop } => Some(desktop.as_str()),
        EmulatorHostPlace::NotRunning => placement.runtime_desktop.as_deref(),
        EmulatorHostPlace::Unreadable { .. } => None,
    }
}

/// Workflow #511 HOSTDESK-2: a danger state of one read, in which an emulator started now would
/// not come up or would split the emulators over two desktops. Each is what the read found, never
/// what it could not tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlacementHazard {
    /// The emulators' windows are on two desktops or more, or a service runs twice.
    /// `service_alone`: only a service runs twice (every emulator's window on one desktop, or
    /// none), which a service hand-over shows for a moment too, so a later read must confirm it.
    Split { service_alone: bool },
    /// Every running emulator's window is on the desktop `running`, while an emulator started now
    /// would land on the desktop `landing` ([`landing_desktop`]).
    Misplaced { running: String, landing: String },
}

/// Workflow #511 HOSTDESK-2: the danger state `placement` shows, if any. A read that cannot tell
/// where a new emulator would land shows none but a split; a host program that only differs from
/// the setting shows none.
pub fn placement_hazard(placement: &EmulatorHostPlacement) -> Option<PlacementHazard> {
    if placement.emulators.len() > 1 {
        return Some(PlacementHazard::Split {
            service_alone: false,
        });
    }
    if placement.service_duplicated {
        return Some(PlacementHazard::Split {
            service_alone: true,
        });
    }
    let [running] = placement.emulators.as_slice() else {
        return None;
    };
    let landing = landing_desktop(placement)?;
    (!running.desktop.eq_ignore_ascii_case(landing)).then(|| PlacementHazard::Misplaced {
        running: running.desktop.clone(),
        landing: landing.to_owned(),
    })
}

/// Workflow #511 HOSTDESK-2: the desktop the setting `target` names, `background` being
/// `background_desktop`.
pub fn target_desktop(target: EmulatorHostTarget, background_desktop: &str) -> &str {
    match target {
        EmulatorHostTarget::Foreground => DEFAULT_DESKTOP,
        EmulatorHostTarget::Background => background_desktop,
    }
}

/// Workflow #511 HOSTDESK-2: why `placement` differs from the desktop `target_desktop` the
/// setting names: the host program on another desktop first, else an emulator's window on another
/// desktop while the host program does not run or runs on the setting's. `None` while it does
/// not differ, and while the read cannot tell where the host program runs.
pub fn placement_mismatch(
    placement: &EmulatorHostPlacement,
    target_desktop: &str,
) -> Option<EmulatorHostMismatch> {
    match &placement.host {
        EmulatorHostPlace::Unreadable { .. } => None,
        EmulatorHostPlace::OnDesktop { desktop }
            if !desktop.eq_ignore_ascii_case(target_desktop) =>
        {
            Some(EmulatorHostMismatch::HostOnOtherDesktop)
        }
        EmulatorHostPlace::OnDesktop { .. } | EmulatorHostPlace::NotRunning => placement
            .emulators
            .iter()
            .any(|side| !side.desktop.eq_ignore_ascii_case(target_desktop))
            .then_some(EmulatorHostMismatch::EmulatorsOnOtherDesktop),
    }
}

/// What [`placement`] found of the processes and their windows.
struct Found {
    host: EmulatorHostPlace,
    emulators: Vec<EmulatorHostSide>,
    service_duplicated: bool,
}

/// Why [`placement`] gave no placement of its own.
enum Unread {
    Unsupported,
    Cause {
        cause: EmulatorHostUnreadable,
        desktop: Option<String>,
        os_error: Option<u32>,
    },
}

impl Unread {
    const fn cause(cause: EmulatorHostUnreadable) -> Self {
        Self::Cause {
            cause,
            desktop: None,
            os_error: None,
        }
    }

    /// A failed call of the step whose failure is `cause`, about `desktop` when it names one.
    fn of_call(
        error: DesktopSystemError,
        cause: EmulatorHostUnreadable,
        desktop: Option<&str>,
    ) -> Self {
        match error {
            DesktopSystemError::Unsupported => Self::Unsupported,
            DesktopSystemError::Os(os_error) => Self::Cause {
                cause,
                desktop: desktop.map(str::to_owned),
                os_error: Some(os_error),
            },
            DesktopSystemError::PastDeadline => {
                Self::cause(EmulatorHostUnreadable::ReadBoundExceeded)
            }
        }
    }
}

/// The time the read that started at `started` has left of `bound`; `read_bound_exceeded` once
/// none is left.
fn time_left(
    system: &dyn DesktopSystem,
    started: Duration,
    bound: Duration,
) -> Result<Duration, Unread> {
    bound
        .checked_sub(system.now().saturating_sub(started))
        .filter(|left| !left.is_zero())
        .ok_or(Unread::cause(EmulatorHostUnreadable::ReadBoundExceeded))
}

fn named(entry: &ProcessSnapshotEntry, names: &[&str]) -> bool {
    names
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&entry.image_name))
}

/// The desktops (indices into the listed desktops) that hold a window of one of `processes`.
fn desktops_of(
    processes: &[&ProcessSnapshotEntry],
    windows_on: &BTreeMap<u32, BTreeSet<usize>>,
) -> BTreeSet<usize> {
    let mut desktops = BTreeSet::new();
    for process in processes {
        if let Some(on) = windows_on.get(&process.process_id) {
            desktops.extend(on.iter().copied());
        }
    }
    desktops
}

fn placement(
    system: &dyn DesktopSystem,
    roles: &HostProgramRoles,
    bound: Duration,
) -> Result<Found, Unread> {
    let started = system.now();
    // The self-check: only the interactive window station's desktops are the person's.
    let station = system.window_station_name().map_err(|error| {
        Unread::of_call(error, EmulatorHostUnreadable::WindowStationUnreadable, None)
    })?;
    if !station.eq_ignore_ascii_case(INTERACTIVE_WINDOW_STATION) {
        return Err(Unread::cause(
            EmulatorHostUnreadable::WindowStationNotInteractive,
        ));
    }
    time_left(system, started, bound)?;
    let names = roles
        .host
        .iter()
        .chain(roles.emulators)
        .chain(roles.services)
        .copied()
        .collect::<Vec<_>>();
    let processes = system
        .processes_named(&names)
        .map_err(|error| Unread::of_call(error, EmulatorHostUnreadable::ProcessesUnlisted, None))?;
    let hosts = processes
        .iter()
        .filter(|entry| named(entry, roles.host))
        .collect::<Vec<_>>();
    let emulators = processes
        .iter()
        .filter(|entry| named(entry, roles.emulators))
        .collect::<Vec<_>>();
    let service_duplicated = roles.services.iter().any(|service| {
        processes
            .iter()
            .filter(|entry| service.eq_ignore_ascii_case(&entry.image_name))
            .count()
            > 1
    });
    if hosts.is_empty() && emulators.is_empty() {
        return Ok(Found {
            host: EmulatorHostPlace::NotRunning,
            emulators: Vec::new(),
            service_duplicated,
        });
    }
    time_left(system, started, bound)?;
    let desktops = system
        .desktop_names()
        .map_err(|error| Unread::of_call(error, EmulatorHostUnreadable::DesktopsUnlisted, None))?;
    // The desktops each process of the host program or of an emulator has a window on.
    let watched = hosts
        .iter()
        .chain(&emulators)
        .map(|entry| entry.process_id)
        .collect::<BTreeSet<_>>();
    let mut windows_on: BTreeMap<u32, BTreeSet<usize>> = BTreeMap::new();
    for (index, desktop) in desktops.iter().enumerate() {
        let left = time_left(system, started, bound)?;
        let owners = system
            .desktop_window_processes(desktop, left)
            .map_err(|error| {
                Unread::of_call(
                    error,
                    EmulatorHostUnreadable::DesktopUnopenable,
                    Some(desktop.as_str()),
                )
            })?;
        for owner in owners {
            if watched.contains(&owner) {
                windows_on.entry(owner).or_default().insert(index);
            }
        }
    }
    time_left(system, started, bound)?;
    // A window counts only while its process is still the one of the snapshot.
    for entry in hosts.iter().chain(&emulators) {
        if windows_on.contains_key(&entry.process_id)
            && (entry.created.is_none()
                || system.process_created(entry.process_id) != entry.created)
        {
            return Err(Unread::cause(
                EmulatorHostUnreadable::ProcessIdentityChanged,
            ));
        }
    }
    // HOSTDESK-2: every desktop that holds an emulator's window is a side, one too; its command
    // lines are read only then.
    let emulator_desktops = desktops_of(&emulators, &windows_on);
    if !emulator_desktops.is_empty() {
        time_left(system, started, bound)?;
    }
    let sides = emulator_desktops
        .iter()
        .map(|&index| {
            side(
                system,
                roles,
                &desktops[index],
                index,
                &emulators,
                &windows_on,
            )
        })
        .collect();
    let host = if hosts.is_empty() {
        EmulatorHostPlace::NotRunning
    } else {
        let host_desktops = desktops_of(&hosts, &windows_on);
        let mut on = host_desktops.iter();
        match (on.next(), on.next()) {
            (Some(&index), None) => EmulatorHostPlace::OnDesktop {
                desktop: desktops[index].clone(),
            },
            (None, _) => host_unreadable(EmulatorHostUnreadable::HostWithoutWindow),
            (Some(_), Some(_)) => host_unreadable(EmulatorHostUnreadable::HostOnSeveralDesktops),
        }
    };
    Ok(Found {
        host,
        emulators: sides,
        service_duplicated,
    })
}

/// The host program's place when the read could tell everything but where it runs.
fn host_unreadable(cause: EmulatorHostUnreadable) -> EmulatorHostPlace {
    EmulatorHostPlace::Unreadable {
        cause,
        desktop: None,
        os_error: None,
    }
}

/// The side of a split placement on the desktop `desktop` (listed at `index`): the instance
/// numbers of the emulators with a window there, and how many of them give none.
fn side(
    system: &dyn DesktopSystem,
    roles: &HostProgramRoles,
    desktop: &str,
    index: usize,
    emulators: &[&ProcessSnapshotEntry],
    windows_on: &BTreeMap<u32, BTreeSet<usize>>,
) -> EmulatorHostSide {
    let mut instance_indices = BTreeSet::new();
    let mut unnumbered = 0u32;
    for emulator in emulators {
        if !windows_on
            .get(&emulator.process_id)
            .is_some_and(|on| on.contains(&index))
        {
            continue;
        }
        match system
            .process_command_line(emulator.process_id)
            .as_deref()
            .and_then(roles.instance_index)
        {
            Some(number) => {
                instance_indices.insert(number);
            }
            None => unnumbered = unnumbered.saturating_add(1),
        }
    }
    EmulatorHostSide {
        desktop: desktop.to_owned(),
        instance_indices: instance_indices.into_iter().collect(),
        unnumbered,
    }
}

/// Workflow #511 HOSTDESK-3: how long a helper process of a replaced host program is waited for
/// once it was ended, at most (its end is certain once asked; the wait only lets it go first).
/// HOSTDESK-4: and how long a host program the rule of the withdrawal ends and each of its helpers
/// is waited for, at most, so that it is gone before the vendor's command line brings up its own.
const HELPER_EXIT_WAIT: Duration = Duration::from_secs(1);
/// Workflow #511 HOSTDESK-3: how often a placement reads again while it waits for the host program
/// it started to show on the target desktop. HOSTDESK-HELD: and while it waits for a busy process
/// that alone holds it to end (fix round 1: and between the two quiet listings it acts on after
/// such a wait).
const PLACEMENT_POLL: Duration = Duration::from_millis(250);
/// Workflow #511 HOSTDESK-HELD fix round 1: a placement waits for a busy process at most until
/// `1 / BUSY_WAIT_PART` of its bound (`HostPlacementRequest::wait`) has passed since its
/// beginning: a third, so that the end, the start and the new host program showing keep the rest
/// of the bound (two thirds, less the one tick that confirms a quiet table).
const BUSY_WAIT_PART: u32 = 3;
/// Workflow #511 HOSTDESK-HELD: how many processes a held placement names, at most.
const HELD_RUNNING_MAX: usize = 32;

/// Workflow #511 HOSTDESK-3: one process to start ([`DesktopControl::start_process`]).
#[derive(Debug, Clone, Copy)]
pub struct ProcessStart<'a> {
    /// The desktop of the interactive window station it starts on.
    pub desktop: &'a str,
    pub executable: &'a Path,
    /// Its arguments, after the quoted executable on its command line; empty for none.
    pub arguments: &'a str,
    /// Its working directory.
    pub directory: &'a Path,
}

/// Workflow #511 HOSTDESK-4: the command line `start` is started with: its executable in double
/// quotes, as the start names it, then its arguments after one blank when it has any.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn start_command_line(start: &ProcessStart<'_>) -> OsString {
    let mut line = OsString::from("\"");
    line.push(start.executable.as_os_str());
    line.push("\"");
    if !start.arguments.is_empty() {
        line.push(" ");
        line.push(start.arguments);
    }
    line
}

/// Workflow #511 HOSTDESK-4: `path` in its plain form, as a person and the vendor's own tools write
/// it: a verbatim drive path (`\\?\C:\…`) as `C:\…`, a verbatim share (`\\?\UNC\server\share\…`)
/// as `\\server\share\…`, and a path that is not verbatim as it is. `None` for a verbatim path of
/// another kind (a volume or a device named by the object manager), or one without its root after
/// the prefix, which have no plain form. A canonical path is verbatim on Windows; a host program
/// started by a verbatim path did not take its vendor's commands (12-02), so none is started by
/// one.
pub(crate) fn plain_path(path: &Path) -> Option<PathBuf> {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return Some(path.to_path_buf());
    };
    let mut plain = match prefix.kind() {
        Prefix::VerbatimDisk(disk) => PathBuf::from(format!("{}:", char::from(disk))),
        Prefix::VerbatimUNC(server, share) => {
            let mut root = OsString::from(r"\\");
            root.push(server);
            root.push(r"\");
            root.push(share);
            PathBuf::from(root)
        }
        Prefix::Verbatim(_) | Prefix::DeviceNS(_) => return None,
        Prefix::UNC(..) | Prefix::Disk(_) => return Some(path.to_path_buf()),
    };
    if components.next() != Some(Component::RootDir) {
        return None;
    }
    plain.push(Component::RootDir.as_os_str());
    for component in components {
        plain.push(component.as_os_str());
    }
    Some(plain)
}

/// Workflow #511 HOSTDESK-4 fix round 2: what one withdrawal did ([`withdraw_host_program`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostWithdrawal {
    /// Nothing was ended: the read did not show the strong evidence the rule needs, the host
    /// program runs on the default desktop or none runs, or its id named another process by the
    /// time it was to be ended.
    Untouched,
    /// The host program `process_id`, which ran alone on `desktop`, was ended (or found to have
    /// exited), then its own helpers; `left` of them could not be ended (a second listing of them
    /// that failed counts one).
    Ended {
        process_id: u32,
        desktop: String,
        left: u32,
    },
    /// The host program `process_id` on `desktop` could not be ended (`os_error`, the system's
    /// error): nothing was ended; `left` counts it and its own helpers listed.
    EndFailed {
        process_id: u32,
        desktop: String,
        left: u32,
        os_error: Option<u32>,
    },
}

/// Workflow #511 HOSTDESK-3: a process [`DesktopControl::start_process`] started: its id and its
/// creation time (`None` when it could not be read).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartedProcess {
    pub process_id: u32,
    pub created: Option<u64>,
}

/// Workflow #511 HOSTDESK-3: why [`DesktopControl::start_process`] started nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartError {
    /// This platform has no window stations.
    Unsupported,
    /// This process is in a job that lets no child leave it (the system's error `os_error`): the
    /// process was not started inside it either.
    BreakawayRefused { os_error: u32 },
    /// The system call failed with this error number.
    Os(u32),
}

/// Workflow #511 HOSTDESK-3: what [`DesktopControl::end_process`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessEnd {
    /// The process was ended and exited within the wait.
    Exited,
    /// The process was ended and had not exited when the wait was over.
    StillRunning,
    /// No process of that id was created at the time given (it ended, or the id names another
    /// process): nothing was ended.
    IdentityChanged,
}

/// Workflow #511 HOSTDESK-3: the system calls a placement makes that change something; the
/// program's are [`SystemDesktop`] and a test passes its own.
pub trait DesktopControl {
    /// Whether a file is at `path`.
    fn executable_exists(&self, path: &Path) -> bool;
    /// Opens the desktop `name` of this process's window station, creating it when it does not
    /// exist, and keeps it open for the life of this process; the default desktop is neither
    /// created nor kept.
    fn open_desktop(&self, name: &str) -> Result<(), DesktopSystemError>;
    /// Whether a process started now can be started outside this process's job: `true` when this
    /// process is in no job, or its job lets a child leave it.
    fn breakaway_allowed(&self) -> Result<bool, DesktopSystemError>;
    /// Starts `start` on its desktop, outside this process's job, with the user's default
    /// environment (none of this process's own), inheriting no handle.
    fn start_process(&self, start: &ProcessStart<'_>) -> Result<StartedProcess, StartError>;
    /// Ends the process `process_id` only while it is the process created at `created`, and waits
    /// at most `wait` for its exit.
    fn end_process(
        &self,
        process_id: u32,
        created: u64,
        wait: Duration,
    ) -> Result<ProcessEnd, DesktopSystemError>;
    /// Waits `duration` (a test's clock moves instead).
    fn pause(&self, duration: Duration);
}

/// Workflow #511 HOSTDESK-3: the processes of a host program beyond the roles of the read.
#[derive(Debug, Clone, Copy)]
pub struct HostProgramProcesses {
    /// The image names of the processes whose running means an emulator is being started, runs or
    /// is being stopped, beside an emulator's own: while one runs, nothing is placed.
    pub busy: &'static [&'static str],
    /// The image names of the helper processes the host program starts: those that are the
    /// replaced host program's own children are ended once its successor was started.
    pub helpers: &'static [&'static str],
    /// The image names of the host program's updater: while one runs, nothing is placed.
    pub updaters: &'static [&'static str],
}

/// Workflow #511 HOSTDESK-3: one host program to place: its roles, its other processes and its
/// executable.
#[derive(Debug, Clone, Copy)]
pub struct HostProgram<'a> {
    pub roles: &'a HostProgramRoles,
    pub processes: &'a HostProgramProcesses,
    pub executable: &'a Path,
}

/// Workflow #511 HOSTDESK-3: one placement's request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostPlacementRequest {
    /// The desktop the host program belongs on.
    pub target_desktop: String,
    /// The bound of the whole placement: the replaced host program's exit and the new one showing
    /// on the target desktop. HOSTDESK-HELD fix round 1: a wait for a busy process ends a third of
    /// it after the placement's beginning; the bound of the whole stays.
    pub wait: Duration,
    /// Whether an attempt may be made now (`false` within the spacing since the latest one).
    pub may_attempt: bool,
}

/// Workflow #511 HOSTDESK-3: what one placement did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostPlacementReport {
    /// Workflow #511 HOSTDESK-HELD: nothing to do, whatever the process table shows: the host
    /// program already runs on the target desktop, or starting, replacing or ending it is not the
    /// Runtime's to do (it does not run and the Runtime's own desktop is the target, where the
    /// vendor's command line brings it up; the target is the default desktop and the Runtime's own
    /// desktop is another; the Runtime's own desktop, which a start and an end need, could not be
    /// named). Nothing was done.
    InPlace,
    /// Workflow #511 HOSTDESK-HELD: a start, a replacement or an end was due by where the host
    /// program runs, and the process table held it (`hold`). Nothing was done. `host_desktop` is
    /// the desktop the read found the host program on (`None`: it did not run), `running` the image
    /// names of the processes of the listing that held it, in its order, at most 32.
    Held {
        hold: EmulatorHostPlacementHold,
        host_desktop: Option<String>,
        running: Vec<String>,
    },
    /// The read could not tell: why, the desktop it concerns and the system's error. Nothing was
    /// done.
    Unread {
        cause: EmulatorHostUnreadable,
        desktop: Option<String>,
        os_error: Option<u32>,
    },
    /// A start or a replacement was due, within the spacing since the latest attempt: nothing was
    /// done.
    Spaced,
    /// A start or a replacement was due while the updater `process_id` runs: nothing was done.
    UpdaterRunning { process_id: u32 },
    /// The host program did not run; the one started, `process_id`, was seen alone on the target
    /// desktop `elapsed` after the placement began.
    Started { process_id: u32, elapsed: Duration },
    /// The host program `replaced` on another desktop was ended and `process_id` started on the
    /// target desktop with its arguments, seen there alone `elapsed` after the placement began;
    /// `helpers_ended` of the replaced one's helpers were ended, `helpers_left` could not be.
    Replaced {
        process_id: u32,
        replaced: u32,
        helpers_ended: u32,
        helpers_left: u32,
        elapsed: Duration,
    },
    /// Workflow #511 HOSTDESK-4 fix round 2: the target is the default desktop and the host
    /// program `replaced` ran on another one: it was ended, then `helpers_ended` of its own helpers
    /// (`helpers_left` could not be), `elapsed` after the placement began, and nothing was started:
    /// the vendor's command line, run next, brings the host program up on the Runtime's own
    /// desktop, which is the default one.
    Ended {
        replaced: u32,
        helpers_ended: u32,
        helpers_left: u32,
        elapsed: Duration,
    },
    /// This process's job lets no child leave it (or that could not be read, `os_error`): nothing
    /// was started inside it. `replaced`: the host program ended before the start was refused.
    BreakawayRefused {
        replaced: Option<u32>,
        os_error: Option<u32>,
    },
    /// The step `failure` failed: the system's error, the host program started (`process_id`) and
    /// the one ended (`replaced`), when there are.
    Failed {
        failure: EmulatorHostPlacementFailure,
        os_error: Option<u32>,
        process_id: Option<u32>,
        replaced: Option<u32>,
    },
}

/// Workflow #511 HOSTDESK-3: one placement of `program` on the desktop `request` names, through
/// `system` and `control`. `None` when the platform has no window stations. It reads first, and
/// acts only on strong evidence:
/// - no process of an emulator or a busy process runs (by the process table, not only the
///   windows), no service runs twice, and the read could tell (else `unread`);
/// - the host program does not run, the Runtime's own desktop is known and is not the target:
///   it is started on the target desktop without arguments;
/// - exactly one host program runs, on another desktop than the target: it is replaced, back to
///   back: ended only while its creation time is the read's, waited for, and started again at
///   once on the target desktop with its own arguments; then the helpers that are its own
///   children (by their parent and created after it) are ended, and nothing else;
/// - HOSTDESK-4 fix round 2: when the target is the default desktop nothing is started. The host
///   program that runs on another desktop is only ended, then its own helpers (`ended`), while the
///   Runtime's own desktop is the default one: the vendor's command line, run next, brings the
///   host program up there. So a host program the Runtime starts runs only on another desktop;
/// - HOSTDESK-HELD: when none of these is due (the host program already runs on the target, or
///   it is not the Runtime's to start, replace or end it) the placement is `in_place`; when one is
///   due without the strong evidence it is `held`, with what held it
///   ([`EmulatorHostPlacementHold`]), where the host program runs and the image names listed.
///
/// HOSTDESK-HELD: while a due placement is held by nothing but a busy process (no emulator's
/// process or window, no service twice, the one host program to act on told apart), no updater
/// runs and an attempt may be made, the placement waits for the busy process to end: it reads and
/// lists again every 250 ms, pausing through `control`. Fix round 1: when a third of
/// `request.wait` since its beginning has passed first, it is `held` by `busy_process`; a table
/// found quiet before that is acted on as above once the listing one tick later is quiet as well
/// (else that listing is answered as any first one), within the whole `request.wait` from the
/// beginning. An emulator's process holds it at once, with no wait.
///
/// Due work is `updater_running` while an updater runs and `spaced` while `request.may_attempt`
/// is `false`; both do nothing, and (fix round 1) a busy process that alone held it is then not
/// waited for and not told: they are answered as without it. Every attempt first checks the
/// executable, the desktop and the job, so those failures end or start nothing; a fresh listing
/// just before the end or the start makes a placement that finds an emulator or a busy process
/// `held` (`changed_meanwhile`). The started host program must then be seen alone with its windows
/// on the target desktop within `request.wait` of the placement's beginning, the wait for a busy
/// process included.
pub fn place_host_program(
    system: &dyn DesktopSystem,
    control: &dyn DesktopControl,
    program: &HostProgram<'_>,
    request: &HostPlacementRequest,
) -> Option<HostPlacementReport> {
    let started = system.now();
    let deadline = started.saturating_add(request.wait);
    // HOSTDESK-HELD fix round 1: the wait for a busy process ends here; acting keeps `deadline`.
    let busy_until = started.saturating_add(request.wait / BUSY_WAIT_PART);
    let target = request.target_desktop.as_str();
    let mut placement = read_host_placement(system, program.roles, HOST_PLACEMENT_READ_BOUND)?;
    // HOSTDESK-HELD: while only a busy process holds a due placement that may be attempted, read
    // and list again until the table is quiet or the wait is over. Fix round 1: a table found
    // quiet after such a wait is acted on only when the listing one tick later is quiet too.
    let mut waited = false;
    let mut quiet_once = false;
    let listed = loop {
        if let EmulatorHostPlace::Unreadable {
            cause,
            desktop,
            os_error,
        } = &placement.host
        {
            return Some(HostPlacementReport::Unread {
                cause: *cause,
                desktop: desktop.clone(),
                os_error: *os_error,
            });
        }
        let listed =
            match system.processes_named(&placement_names(program.roles, program.processes)) {
                Ok(listed) => listed,
                Err(DesktopSystemError::Unsupported) => return None,
                Err(error) => return Some(unlisted(error)),
            };
        let (busy_alone, quiet) = match assess(&placement, &listed, program, target) {
            Err(EmulatorHostPlacementHold::BusyProcess) => (true, false),
            Ok(Some(_)) => (false, true),
            Ok(None) | Err(_) => (false, false),
        };
        let updating = listed
            .iter()
            .any(|entry| named(entry, program.processes.updaters));
        // Fix round 1: an updater or the spacing keeps the placement from acting whether the busy
        // process ends or not: no wait, and nothing to confirm.
        if updating || !request.may_attempt {
            break listed;
        }
        if busy_alone {
            let left = busy_until.saturating_sub(system.now());
            if left.is_zero() {
                break listed;
            }
            waited = true;
            quiet_once = false;
            control.pause(PLACEMENT_POLL.min(left));
            if system.now() >= busy_until {
                return Some(held(
                    EmulatorHostPlacementHold::BusyProcess,
                    &placement,
                    &listed,
                ));
            }
        } else if quiet && waited && !quiet_once {
            // Fix round 1: quiet for the first time since the wait; one tick more, within the
            // whole bound, then read and list again.
            quiet_once = true;
            control.pause(PLACEMENT_POLL.min(deadline.saturating_sub(system.now())));
        } else {
            break listed;
        }
        placement = read_host_placement(system, program.roles, HOST_PLACEMENT_READ_BOUND)?;
    };
    // Fix round 1: a busy process that alone held a due placement is told only where nothing
    // else keeps it from acting; with an updater running or within the spacing the placement is
    // answered as without it.
    let plan = match assess(&placement, &listed, program, target) {
        Ok(Some(plan)) => Some(plan),
        Ok(None) => return Some(HostPlacementReport::InPlace),
        Err(EmulatorHostPlacementHold::BusyProcess) => None,
        Err(hold) => return Some(held(hold, &placement, &listed)),
    };
    if let Some(updater) = listed
        .iter()
        .find(|entry| named(entry, program.processes.updaters))
    {
        return Some(HostPlacementReport::UpdaterRunning {
            process_id: updater.process_id,
        });
    }
    if !request.may_attempt {
        return Some(HostPlacementReport::Spaced);
    }
    let Some(plan) = plan else {
        return Some(held(
            EmulatorHostPlacementHold::BusyProcess,
            &placement,
            &listed,
        ));
    };
    let placing = Placing {
        system,
        control,
        program,
        placement: &placement,
        target,
        started,
        deadline,
    };
    let attempt = match plan {
        PlacementPlan::Start => placing.start_anew(),
        PlacementPlan::Replace { old, created } => placing.replace(&listed, old, created),
        PlacementPlan::End { old, created } => placing.end_only(&listed, old, created),
    };
    Some(match attempt {
        Ok(report) | Err(report) => report,
    })
}

/// Every image name a placement (HOSTDESK-4 fix round 2: and the rule of the withdrawal) lists:
/// the roles', the busy processes', the helpers' and the updaters'.
fn placement_names(
    roles: &HostProgramRoles,
    processes: &HostProgramProcesses,
) -> Vec<&'static str> {
    roles
        .host
        .iter()
        .chain(roles.emulators)
        .chain(roles.services)
        .chain(processes.busy)
        .chain(processes.helpers)
        .chain(processes.updaters)
        .copied()
        .collect()
}

/// The processes could not be listed: the placement cannot tell, and does nothing.
fn unlisted(error: DesktopSystemError) -> HostPlacementReport {
    HostPlacementReport::Unread {
        cause: EmulatorHostUnreadable::ProcessesUnlisted,
        desktop: None,
        os_error: match error {
            DesktopSystemError::Os(os_error) => Some(os_error),
            DesktopSystemError::Unsupported | DesktopSystemError::PastDeadline => None,
        },
    }
}

/// A failed step's report.
const fn failed(
    failure: EmulatorHostPlacementFailure,
    os_error: Option<u32>,
    process_id: Option<u32>,
    replaced: Option<u32>,
) -> HostPlacementReport {
    HostPlacementReport::Failed {
        failure,
        os_error,
        process_id,
        replaced,
    }
}

/// The system's error number of a failed call, when it has one.
const fn os_error_of(error: DesktopSystemError) -> Option<u32> {
    match error {
        DesktopSystemError::Os(os_error) => Some(os_error),
        DesktopSystemError::Unsupported | DesktopSystemError::PastDeadline => None,
    }
}

/// What a placement found it is to do.
enum PlacementPlan<'a> {
    /// Start the host program, which does not run, on the target desktop.
    Start,
    /// Replace the host program `old`, created at `created`, by one on the target desktop.
    Replace {
        old: &'a ProcessSnapshotEntry,
        created: u64,
    },
    /// HOSTDESK-4 fix round 2: the target is the default desktop; end the host program `old`,
    /// created at `created`, which runs on another one, and start none.
    End {
        old: &'a ProcessSnapshotEntry,
        created: u64,
    },
}

/// Whether `placement` and the listing `listed` of `roles` and `processes` show the strong
/// evidence a placement acts on (HOSTDESK-4 fix round 2: and the rule of the withdrawal): no
/// process of an emulator or of the busy ones runs, no service runs twice, and the read found no
/// emulator's window.
fn quiet(
    placement: &EmulatorHostPlacement,
    listed: &[ProcessSnapshotEntry],
    roles: &HostProgramRoles,
    processes: &HostProgramProcesses,
) -> bool {
    let busy = listed
        .iter()
        .any(|entry| named(entry, roles.emulators) || named(entry, processes.busy));
    let service_twice = roles.services.iter().any(|service| {
        listed
            .iter()
            .filter(|entry| service.eq_ignore_ascii_case(&entry.image_name))
            .count()
            > 1
    });
    !(busy || service_twice || placement.service_duplicated || !placement.emulators.is_empty())
}

/// Workflow #511 HOSTDESK-HELD: what `placement` and the listing `listed` call for.
/// `Ok(None)`: nothing is the Runtime's to do, whatever the process table shows ([`due`]).
/// `Ok(Some(plan))`: a start, a replacement or an end, on strong evidence. `Err(hold)`: one was
/// due, and the first of these held it: an emulator's process or window (`emulator_running`), a
/// service twice (`service_twice`), the host program to act on not told apart (`host_ambiguous`,
/// or `changed_meanwhile` where the read and the listing disagree on whether it runs), and only
/// then a busy process (`busy_process`), which so means that nothing else held it. A placement
/// acts exactly where HOSTDESK-3 and HOSTDESK-4 acted: on what `quiet` calls strong evidence, and
/// only then.
fn assess<'a>(
    placement: &EmulatorHostPlacement,
    listed: &'a [ProcessSnapshotEntry],
    program: &HostProgram<'_>,
    target: &str,
) -> Result<Option<PlacementPlan<'a>>, EmulatorHostPlacementHold> {
    let roles = program.roles;
    let called = due(placement, listed, roles, target);
    if matches!(called, Ok(None)) {
        return Ok(None);
    }
    let emulator =
        !placement.emulators.is_empty() || listed.iter().any(|entry| named(entry, roles.emulators));
    if emulator {
        return Err(EmulatorHostPlacementHold::EmulatorRunning);
    }
    let service_twice = placement.service_duplicated
        || roles.services.iter().any(|service| {
            listed
                .iter()
                .filter(|entry| service.eq_ignore_ascii_case(&entry.image_name))
                .count()
                > 1
        });
    if service_twice {
        return Err(EmulatorHostPlacementHold::ServiceTwice);
    }
    let plan = called?;
    if listed
        .iter()
        .any(|entry| named(entry, program.processes.busy))
    {
        return Err(EmulatorHostPlacementHold::BusyProcess);
    }
    Ok(plan)
}

/// Workflow #511 HOSTDESK-HELD: what where the host program runs calls for, the process table's
/// evidence aside. `Ok(None)`: nothing is the Runtime's to do: the host program runs on the
/// target already; it does not run and the Runtime's own desktop is the target (the vendor's
/// command line brings it up there) or the target is the default desktop (HOSTDESK-4 fix round 2:
/// the Runtime starts none there); it runs elsewhere, the target is the default desktop and the
/// Runtime's own desktop is another (ending it would not bring it up there); the Runtime's own
/// desktop could not be named; or the read could not tell. `Ok(Some(plan))`: a start, a
/// replacement or an end. `Err(hold)`: one is due, but `listed` does not show the one host program
/// to act on: more than one, or one without its creation time (`host_ambiguous`); or the read and
/// the listing disagree (`changed_meanwhile`): it lists one that the read found not running, or
/// (fix round 1) none where the read found one on a desktop.
fn due<'a>(
    placement: &EmulatorHostPlacement,
    listed: &'a [ProcessSnapshotEntry],
    roles: &HostProgramRoles,
    target: &str,
) -> Result<Option<PlacementPlan<'a>>, EmulatorHostPlacementHold> {
    let hosts = listed
        .iter()
        .filter(|entry| named(entry, roles.host))
        .collect::<Vec<_>>();
    // HOSTDESK-4 fix round 2: the vendor's command line brings the host program up on the default
    // desktop; the Runtime starts none there.
    let to_default = target.eq_ignore_ascii_case(DEFAULT_DESKTOP);
    let own = placement.runtime_desktop.as_deref();
    match &placement.host {
        EmulatorHostPlace::NotRunning => {
            let Some(own) = own else {
                return Ok(None);
            };
            if own.eq_ignore_ascii_case(target) || to_default {
                return Ok(None);
            }
            if !hosts.is_empty() {
                return Err(EmulatorHostPlacementHold::ChangedMeanwhile);
            }
            Ok(Some(PlacementPlan::Start))
        }
        EmulatorHostPlace::OnDesktop { desktop } => {
            if desktop.eq_ignore_ascii_case(target) {
                return Ok(None);
            }
            // Only where the vendor's command line, run by the Runtime, brings it up there.
            if to_default && !own.is_some_and(|own| own.eq_ignore_ascii_case(target)) {
                return Ok(None);
            }
            // Fix round 1: none listed where the read found one is a change between the two.
            let old = match hosts.as_slice() {
                &[old] => old,
                [] => return Err(EmulatorHostPlacementHold::ChangedMeanwhile),
                _ => return Err(EmulatorHostPlacementHold::HostAmbiguous),
            };
            let Some(created) = old.created else {
                return Err(EmulatorHostPlacementHold::HostAmbiguous);
            };
            Ok(Some(if to_default {
                PlacementPlan::End { old, created }
            } else {
                PlacementPlan::Replace { old, created }
            }))
        }
        EmulatorHostPlace::Unreadable { .. } => Ok(None),
    }
}

/// Workflow #511 HOSTDESK-HELD: a due placement held by `hold`, as `placement` read where the host
/// program runs and `listed` lists the processes (the first 32).
fn held(
    hold: EmulatorHostPlacementHold,
    placement: &EmulatorHostPlacement,
    listed: &[ProcessSnapshotEntry],
) -> HostPlacementReport {
    HostPlacementReport::Held {
        hold,
        host_desktop: match &placement.host {
            EmulatorHostPlace::OnDesktop { desktop } => Some(desktop.clone()),
            EmulatorHostPlace::NotRunning | EmulatorHostPlace::Unreadable { .. } => None,
        },
        running: listed
            .iter()
            .take(HELD_RUNNING_MAX)
            .map(|entry| entry.image_name.clone())
            .collect(),
    }
}

/// The arguments of `command_line`, everything after its program: a program in double quotes
/// ends at the closing quote, whatever path it holds. HOSTDESK-4: a program without quotes is
/// `executable` when the line begins with it in its plain or its verbatim writing (`\\?\`,
/// `\\?\UNC\`), compared without regard to ASCII case and followed by a blank or the end (a plain
/// path may hold blanks); any other program ends at the first blank.
fn arguments_of(command_line: &str, executable: &Path) -> String {
    let line = command_line.trim_start();
    let rest = match line.strip_prefix('"') {
        Some(quoted) => quoted.find('"').map_or("", |end| &quoted[end + 1..]),
        None => executable_writings(executable)
            .iter()
            .find_map(|program| after_program(line, program))
            .unwrap_or_else(|| {
                line.find(char::is_whitespace)
                    .map_or("", |end| &line[end..])
            }),
    };
    rest.trim_start().to_owned()
}

/// Workflow #511 HOSTDESK-4: the writings of `executable` a command line may begin with: its plain
/// path and, when that is absolute, its verbatim form; none when it has no plain form or is not
/// UTF-8.
fn executable_writings(executable: &Path) -> Vec<String> {
    let Some(plain) = plain_path(executable).and_then(|path| path.to_str().map(str::to_owned))
    else {
        return Vec::new();
    };
    let verbatim = match plain.strip_prefix(r"\\") {
        Some(share) => Some(format!(r"\\?\UNC\{share}")),
        None if Path::new(&plain).is_absolute() => Some(format!(r"\\?\{plain}")),
        None => None,
    };
    let mut writings = vec![plain];
    writings.extend(verbatim);
    writings
}

/// What follows `program` in `line` when `line` begins with it (without regard to ASCII case) and
/// a blank or the end follows it.
fn after_program<'a>(line: &'a str, program: &str) -> Option<&'a str> {
    let rest = line.get(program.len()..)?;
    (line[..program.len()].eq_ignore_ascii_case(program)
        && rest.chars().next().is_none_or(char::is_whitespace))
    .then_some(rest)
}

/// Workflow #511 HOSTDESK-4 fix round 2: the desktop of the host program the rule of the
/// withdrawal may end, by what the read `placement` found: the one desktop it runs on, when that
/// is not the default desktop (where a person may be looking at it), no emulator's window shows
/// and no service runs twice. `None` otherwise: it does not run, the read could not tell where,
/// it runs on the default desktop, an emulator shows or a service runs twice.
pub fn withdrawal_desktop(placement: &EmulatorHostPlacement) -> Option<&str> {
    let EmulatorHostPlace::OnDesktop { desktop } = &placement.host else {
        return None;
    };
    (!desktop.eq_ignore_ascii_case(DEFAULT_DESKTOP)
        && placement.emulators.is_empty()
        && !placement.service_duplicated)
        .then_some(desktop.as_str())
}

/// Workflow #511 HOSTDESK-4 fix round 2: the rule of the withdrawal, made when the vendor's command
/// line refused a launch: whichever instance's, whoever started the host program, with nothing
/// remembered of any placement. Through `system` and `control`, for the host program of `roles`
/// with its other `processes`; `None` when the platform has no window stations. It reads (within
/// [`HOST_PLACEMENT_READ_BOUND`]) and lists the processes, and ends something only when all of
/// this holds: the host program runs on one desktop that is not the default one
/// ([`withdrawal_desktop`]); no process of an emulator, of the busy ones or of an updater runs and
/// no service runs twice (`quiet`); exactly one host program runs, its creation time read. Then
/// that host program is ended only while its id names the process of that creation time (one that
/// has exited by then counts as ended), waited for at most `HELPER_EXIT_WAIT`; once so ended,
/// its own helpers (its children by their parent, created after it), of the listing before its end
/// and of a second one after, each only while its id names the process listed (one gone by then
/// counts as ended) and waited for at most as long. Anything else ends nothing: `untouched`.
pub fn withdraw_host_program(
    system: &dyn DesktopSystem,
    control: &dyn DesktopControl,
    roles: &HostProgramRoles,
    processes: &HostProgramProcesses,
) -> Option<HostWithdrawal> {
    let placement = read_host_placement(system, roles, HOST_PLACEMENT_READ_BOUND)?;
    let Some(desktop) = withdrawal_desktop(&placement) else {
        return Some(HostWithdrawal::Untouched);
    };
    let listed = match system.processes_named(&placement_names(roles, processes)) {
        Ok(listed) => listed,
        Err(DesktopSystemError::Unsupported) => return None,
        Err(_) => return Some(HostWithdrawal::Untouched),
    };
    let updating = listed.iter().any(|entry| named(entry, processes.updaters));
    if updating || !quiet(&placement, &listed, roles, processes) {
        return Some(HostWithdrawal::Untouched);
    }
    let hosts = listed
        .iter()
        .filter(|entry| named(entry, roles.host))
        .collect::<Vec<_>>();
    let &[host] = hosts.as_slice() else {
        return Some(HostWithdrawal::Untouched);
    };
    let Some(created) = host.created else {
        return Some(HostWithdrawal::Untouched);
    };
    let process_id = host.process_id;
    let desktop = desktop.to_owned();
    let mut helpers = own_helpers(&listed, processes.helpers, process_id, created);
    match control.end_process(process_id, created, HELPER_EXIT_WAIT) {
        Ok(ProcessEnd::Exited | ProcessEnd::StillRunning) => {}
        Ok(ProcessEnd::IdentityChanged) => return Some(HostWithdrawal::Untouched),
        Err(error) => {
            let listed_helpers = u32::try_from(helpers.len()).unwrap_or(u32::MAX);
            return Some(HostWithdrawal::EndFailed {
                process_id,
                desktop,
                left: listed_helpers.saturating_add(1),
                os_error: os_error_of(error),
            });
        }
    }
    // A helper it started between the first listing and its end is in the second one.
    let mut left = 0u32;
    match system.processes_named(processes.helpers) {
        Ok(again) => {
            for helper in own_helpers(&again, processes.helpers, process_id, created) {
                if !helpers.contains(&helper) {
                    helpers.push(helper);
                }
            }
        }
        Err(_) => left = left.saturating_add(1),
    }
    for (helper, helper_created) in helpers {
        if control
            .end_process(helper, helper_created, HELPER_EXIT_WAIT)
            .is_err()
        {
            left = left.saturating_add(1);
        }
    }
    Some(HostWithdrawal::Ended {
        process_id,
        desktop,
        left,
    })
}

/// Workflow #511 HOSTDESK-4 fix round 2: the processes of `listed` named one of `helpers` that are
/// children of `process_id` by their parent, created at `created` or after it: each one's id and
/// creation time.
fn own_helpers(
    listed: &[ProcessSnapshotEntry],
    helpers: &[&str],
    process_id: u32,
    created: u64,
) -> Vec<(u32, u64)> {
    listed
        .iter()
        .filter(|entry| named(entry, helpers) && entry.parent_process_id == process_id)
        .filter_map(|entry| {
            entry
                .created
                .filter(|at| *at >= created)
                .map(|at| (entry.process_id, at))
        })
        .collect()
}

/// #503 EMU-UNSTOP: how long the one process [`end_instance_process`] ends is waited for, at most;
/// the caller reads the emulator's own status after it.
const INSTANCE_EXIT_WAIT: Duration = Duration::from_secs(1);
/// #503 EMU-UNSTOP: 1970-01-01 in milliseconds since 1601-01-01, the origin of a process's
/// creation time.
const UNIX_EPOCH_SINCE_1601_MS: u64 = 11_644_473_600_000;

/// #503 EMU-UNSTOP (since 0.12.128): how one emulator instance's own processes are told from every
/// other process of its vendor; a provider names them (MuMu's are in `mumu_host.rs`).
#[derive(Debug, Clone, Copy)]
pub struct InstanceProcessRoles {
    /// The image names of an emulator's own process, the one that shows its window, one per
    /// running instance: the only process of an instance that is ever ended.
    pub emulators: &'static [&'static str],
    /// The image names of an emulator's virtual machine, one per running instance: only noted,
    /// never ended.
    pub virtual_machines: &'static [&'static str],
    /// Whether an emulator's command line names the instance number given, and no other.
    pub emulator_names: fn(&str, u16) -> bool,
    /// Whether a virtual machine's command line names the instance number given, and no other.
    pub virtual_machine_names: fn(&str, u16) -> bool,
}

/// #503 EMU-UNSTOP: one process of an instance: its id and its creation time, in the system's
/// 100 ns units since 1601.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstanceProcess {
    pub process_id: u32,
    pub created: u64,
}

/// #503 EMU-UNSTOP: why a read of an instance's own processes gives no one process to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceProcessProblem {
    /// The processes could not be listed.
    ProcessesUnlisted,
    /// The installation's root has no plain form in Unicode, so no program can be told to lie
    /// under it.
    RootUnknown,
    /// The command line of a process of an emulator's image could not be read: it may be the
    /// instance's own.
    CommandLineUnreadable,
    /// A process of an emulator's image names the instance and its program lies under the root,
    /// but its creation time could not be read.
    CreatedUnreadable,
    /// No process of an emulator's image meets every condition.
    NotFound,
    /// More than one does.
    SeveralFound,
}

/// #503 EMU-UNSTOP: what one read of an instance's own processes found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceProcessRead {
    /// The emulator processes that meet every condition, in the listing's order.
    pub own: Vec<InstanceProcess>,
    /// Whether a virtual machine process names the instance (only noted).
    pub virtual_machine: bool,
    /// Why no one process is to be ended; `None` when `own` holds exactly one and nothing is in
    /// doubt.
    pub problem: Option<InstanceProcessProblem>,
}

impl InstanceProcessRead {
    /// The one process to end: the read found exactly one and nothing in doubt.
    pub fn to_end(&self) -> Option<InstanceProcess> {
        match (self.problem, self.own.as_slice()) {
            (None, [one]) => Some(*one),
            _ => None,
        }
    }
}

/// #503 EMU-UNSTOP: what one [`end_instance_process`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstanceProcessEnd {
    /// The read gave no one process to end (its `problem` says why): nothing was ended.
    Untouched(InstanceProcessRead),
    /// `process` was ended, or had exited by the time it was to be (its id named no process of
    /// its creation time any more).
    Ended {
        read: InstanceProcessRead,
        process: InstanceProcess,
    },
    /// The system did not let `process` end (`os_error`, the system's error): nothing was ended.
    EndFailed {
        read: InstanceProcessRead,
        process: InstanceProcess,
        os_error: Option<u32>,
    },
}

/// #503 EMU-UNSTOP: one read, through `system`, of the processes of the instance `instance_index`
/// of the installation at `root`, as `roles` tells them apart. A process of an emulator's image is
/// the instance's own when all of this holds: its command line could be read and names the
/// instance and no other (`roles.emulator_names`); the program it runs lies under `root` (its
/// image path, or when that cannot be read the program its command line starts with); its creation
/// time could be read and, when `stop_sent_unix_ms` is given, is before it. A virtual machine whose
/// command line names the instance is only noted. Reads only: it ends nothing. `None` on a
/// platform without a process table of its own.
pub fn read_instance_processes(
    system: &dyn DesktopSystem,
    roles: &InstanceProcessRoles,
    root: &Path,
    instance_index: u16,
    stop_sent_unix_ms: Option<u64>,
) -> Option<InstanceProcessRead> {
    let names = roles
        .emulators
        .iter()
        .chain(roles.virtual_machines)
        .copied()
        .collect::<Vec<_>>();
    let listed = match system.processes_named(&names) {
        Ok(listed) => listed,
        Err(DesktopSystemError::Unsupported) => return None,
        Err(DesktopSystemError::Os(_) | DesktopSystemError::PastDeadline) => {
            return Some(InstanceProcessRead {
                own: Vec::new(),
                virtual_machine: false,
                problem: Some(InstanceProcessProblem::ProcessesUnlisted),
            });
        }
    };
    let virtual_machine = listed
        .iter()
        .filter(|entry| named(entry, roles.virtual_machines))
        .any(|entry| {
            system
                .process_command_line(entry.process_id)
                .is_some_and(|line| (roles.virtual_machine_names)(&line, instance_index))
        });
    let Some(root) = root.to_str().map(path_key).filter(|key| !key.is_empty()) else {
        return Some(InstanceProcessRead {
            own: Vec::new(),
            virtual_machine,
            problem: Some(InstanceProcessProblem::RootUnknown),
        });
    };
    let before = stop_sent_unix_ms.map(filetime_of_unix_ms);
    let mut own = Vec::new();
    let mut command_line_unreadable = false;
    let mut created_unreadable = false;
    for entry in listed.iter().filter(|entry| named(entry, roles.emulators)) {
        let Some(line) = system.process_command_line(entry.process_id) else {
            command_line_unreadable = true;
            continue;
        };
        if !(roles.emulator_names)(&line, instance_index) {
            continue;
        }
        let program = system
            .process_image_path(entry.process_id)
            .or_else(|| program_of(&line, &entry.image_name).map(str::to_owned));
        let under_root = program.is_some_and(|program| lies_under(&path_key(&program), &root));
        if !under_root {
            continue;
        }
        match entry.created {
            None => created_unreadable = true,
            Some(created) if before.is_none_or(|before| created < before) => {
                own.push(InstanceProcess {
                    process_id: entry.process_id,
                    created,
                });
            }
            Some(_) => {}
        }
    }
    let problem = if command_line_unreadable {
        Some(InstanceProcessProblem::CommandLineUnreadable)
    } else if created_unreadable {
        Some(InstanceProcessProblem::CreatedUnreadable)
    } else {
        match own.len() {
            0 => Some(InstanceProcessProblem::NotFound),
            1 => None,
            _ => Some(InstanceProcessProblem::SeveralFound),
        }
    };
    Some(InstanceProcessRead {
        own,
        virtual_machine,
        problem,
    })
}

/// #503 EMU-UNSTOP: a fresh read ([`read_instance_processes`], the Stop sent at
/// `stop_sent_unix_ms`) and, when it found exactly one of the instance's own processes and nothing
/// in doubt, the end of that one process through `control`, only while its id names the process
/// of the read's creation time (one that has exited by then counts as ended), waited for at most
/// `INSTANCE_EXIT_WAIT`. Nothing else is ever ended. `None` on a platform without a process table
/// of its own.
pub fn end_instance_process(
    system: &dyn DesktopSystem,
    control: &dyn DesktopControl,
    roles: &InstanceProcessRoles,
    root: &Path,
    instance_index: u16,
    stop_sent_unix_ms: u64,
) -> Option<InstanceProcessEnd> {
    let read =
        read_instance_processes(system, roles, root, instance_index, Some(stop_sent_unix_ms))?;
    let Some(process) = read.to_end() else {
        return Some(InstanceProcessEnd::Untouched(read));
    };
    match control.end_process(process.process_id, process.created, INSTANCE_EXIT_WAIT) {
        Ok(ProcessEnd::Exited | ProcessEnd::StillRunning | ProcessEnd::IdentityChanged) => {
            Some(InstanceProcessEnd::Ended { read, process })
        }
        Err(DesktopSystemError::Unsupported) => None,
        Err(error) => Some(InstanceProcessEnd::EndFailed {
            read,
            process,
            os_error: os_error_of(error),
        }),
    }
}

/// #503 EMU-UNSTOP: `unix_ms`, a time in milliseconds since 1970, in the units of a process's
/// creation time: 100 ns since 1601.
const fn filetime_of_unix_ms(unix_ms: u64) -> u64 {
    unix_ms
        .saturating_add(UNIX_EPOCH_SINCE_1601_MS)
        .saturating_mul(10_000)
}

/// #503 EMU-UNSTOP: the program `command_line` starts with: in double quotes, up to the closing
/// one; without, up to the end of the first `image` it holds (without regard to ASCII case) that
/// a blank or the end follows, since a path without quotes may hold blanks, as the vendor writes
/// it. `None` when neither is found.
fn program_of<'a>(command_line: &'a str, image: &str) -> Option<&'a str> {
    let line = command_line.trim_start();
    if let Some(quoted) = line.strip_prefix('"') {
        return quoted.find('"').map(|end| &quoted[..end]);
    }
    // ASCII case only: the lowered line keeps every byte where it was.
    let lowered = line.to_ascii_lowercase();
    let image = image.to_ascii_lowercase();
    if image.is_empty() {
        return None;
    }
    let mut from = 0;
    while let Some(found) = lowered[from..].find(&image) {
        let start = from + found;
        let end = start + image.len();
        if lowered[end..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
        {
            return Some(&line[..end]);
        }
        from = start + lowered[start..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// #503 EMU-UNSTOP: `path` as two paths are compared: `/` as `\`, a verbatim prefix (`\\?\`,
/// `\\?\UNC\`) as its plain form, a run of separators after a share's leading two as one, no
/// separator at the end, ASCII letters in lower case.
fn path_key(path: &str) -> String {
    let slashed = path.replace('/', "\\");
    let plain = match slashed.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => slashed.strip_prefix(r"\\?\").unwrap_or(&slashed).to_owned(),
    };
    let (lead, rest) = match plain.strip_prefix(r"\\") {
        Some(rest) => (r"\\", rest),
        None => ("", plain.as_str()),
    };
    let mut key = String::from(lead);
    let mut after_separator = false;
    for character in rest.chars() {
        if character == '\\' {
            if !after_separator {
                key.push('\\');
            }
            after_separator = true;
        } else {
            after_separator = false;
            key.push(character.to_ascii_lowercase());
        }
    }
    while key.len() > lead.len() && key.ends_with('\\') {
        key.pop();
    }
    key
}

/// #503 EMU-UNSTOP: whether the program `program` lies under the directory `root`, both as
/// [`path_key`] writes them.
fn lies_under(program: &str, root: &str) -> bool {
    !root.is_empty()
        && program
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('\\') && rest.len() > 1)
}

/// What a placement's read after its start found of the host program it started.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// It runs alone, its windows on the target desktop.
    Placed,
    /// Another host program runs.
    Other,
    /// It ended, and no other runs.
    Exited,
    /// It runs alone, its windows not (yet) all on the target desktop, or the read could not
    /// tell.
    Elsewhere,
}

/// One placement under way: its system interfaces, its program, the read it acts on (HOSTDESK-HELD)
/// and its target, and when it began and must end on the system's clock.
struct Placing<'a> {
    system: &'a dyn DesktopSystem,
    control: &'a dyn DesktopControl,
    program: &'a HostProgram<'a>,
    placement: &'a EmulatorHostPlacement,
    target: &'a str,
    started: Duration,
    deadline: Duration,
}

impl Placing<'_> {
    /// What is left of the placement's bound.
    fn left(&self) -> Duration {
        self.deadline.saturating_sub(self.system.now())
    }

    fn elapsed(&self) -> Duration {
        self.system.now().saturating_sub(self.started)
    }

    /// The checks before anything is ended or started: the executable is there, the target
    /// desktop is open (created when it did not exist), and a process can leave this process's
    /// job. The working directory, the executable's own.
    fn prepare(&self) -> Result<&Path, HostPlacementReport> {
        let executable = self.program.executable;
        let directory = executable
            .parent()
            .filter(|_| self.control.executable_exists(executable));
        let Some(directory) = directory else {
            return Err(failed(
                EmulatorHostPlacementFailure::ExecutableMissing,
                None,
                None,
                None,
            ));
        };
        self.control.open_desktop(self.target).map_err(|error| {
            failed(
                EmulatorHostPlacementFailure::DesktopUnopenable,
                os_error_of(error),
                None,
                None,
            )
        })?;
        match self.control.breakaway_allowed() {
            Ok(true) => Ok(directory),
            Ok(false) => Err(HostPlacementReport::BreakawayRefused {
                replaced: None,
                os_error: None,
            }),
            Err(error) => Err(HostPlacementReport::BreakawayRefused {
                replaced: None,
                os_error: os_error_of(error),
            }),
        }
    }

    /// A fresh listing just before the end or the start: `Some` report when an emulator or a busy
    /// process runs, or when `with_hosts` and a host program runs (HOSTDESK-HELD: `held`,
    /// `changed_meanwhile`, naming that listing), or when the listing failed (`unread`).
    fn changed_meanwhile(&self, with_hosts: bool) -> Option<HostPlacementReport> {
        let roles = self.program.roles;
        let mut names = roles
            .emulators
            .iter()
            .chain(self.program.processes.busy)
            .copied()
            .collect::<Vec<_>>();
        if with_hosts {
            names.extend(roles.host.iter().copied());
        }
        match self.system.processes_named(&names) {
            Ok(running) if running.is_empty() => None,
            Ok(running) => Some(held(
                EmulatorHostPlacementHold::ChangedMeanwhile,
                self.placement,
                &running,
            )),
            Err(error) => Some(unlisted(error)),
        }
    }

    /// Starts the host program on the target desktop with `arguments`; `replaced` names the host
    /// program ended before it, for the report of a failure.
    fn start(
        &self,
        directory: &Path,
        arguments: &str,
        replaced: Option<u32>,
    ) -> Result<StartedProcess, HostPlacementReport> {
        let start = ProcessStart {
            desktop: self.target,
            executable: self.program.executable,
            arguments,
            directory,
        };
        self.control
            .start_process(&start)
            .map_err(|error| match error {
                StartError::BreakawayRefused { os_error } => {
                    HostPlacementReport::BreakawayRefused {
                        replaced,
                        os_error: Some(os_error),
                    }
                }
                StartError::Os(os_error) => failed(
                    EmulatorHostPlacementFailure::StartFailed,
                    Some(os_error),
                    None,
                    replaced,
                ),
                StartError::Unsupported => failed(
                    EmulatorHostPlacementFailure::StartFailed,
                    None,
                    None,
                    replaced,
                ),
            })
    }

    /// The host program does not run: started on the target desktop without arguments, as the
    /// vendor's own shortcut starts it, and seen there.
    fn start_anew(&self) -> Result<HostPlacementReport, HostPlacementReport> {
        let directory = self.prepare()?;
        if let Some(report) = self.changed_meanwhile(true) {
            return Ok(report);
        }
        let started = self.start(directory, "", None)?;
        self.verify(started, None)?;
        Ok(HostPlacementReport::Started {
            process_id: started.process_id,
            elapsed: self.elapsed(),
        })
    }

    /// The own helpers of the host program `old` (created at `created`) in `listed`: children of
    /// it by their parent, created after it.
    fn old_helpers<'a>(
        &self,
        listed: &'a [ProcessSnapshotEntry],
        old: &ProcessSnapshotEntry,
        created: u64,
    ) -> Vec<&'a ProcessSnapshotEntry> {
        listed
            .iter()
            .filter(|entry| {
                named(entry, self.program.processes.helpers)
                    && entry.parent_process_id == old.process_id
                    && entry.created.is_some_and(|at| at >= created)
            })
            .collect()
    }

    /// Ends the host program `old` only while its creation time is `created`, and waits for its
    /// exit within the bound; else the failure.
    fn end_old(&self, old: &ProcessSnapshotEntry, created: u64) -> Result<(), HostPlacementReport> {
        match self
            .control
            .end_process(old.process_id, created, self.left())
        {
            Ok(ProcessEnd::Exited) => Ok(()),
            Ok(ProcessEnd::IdentityChanged) => Err(failed(
                EmulatorHostPlacementFailure::HostIdentityChanged,
                None,
                None,
                None,
            )),
            Ok(ProcessEnd::StillRunning) => Err(failed(
                EmulatorHostPlacementFailure::ExitTimedOut,
                None,
                None,
                Some(old.process_id),
            )),
            Err(error) => Err(failed(
                EmulatorHostPlacementFailure::EndFailed,
                os_error_of(error),
                None,
                None,
            )),
        }
    }

    /// HOSTDESK-4 fix round 2: the target is the default desktop and the host program `old`
    /// (created at `created`) runs on another one: ended, then its own helpers in `listed`; nothing
    /// is started (the vendor's command line, run next, brings the host program up on the default
    /// desktop).
    fn end_only(
        &self,
        listed: &[ProcessSnapshotEntry],
        old: &ProcessSnapshotEntry,
        created: u64,
    ) -> Result<HostPlacementReport, HostPlacementReport> {
        let helpers = self.old_helpers(listed, old, created);
        if let Some(report) = self.changed_meanwhile(false) {
            return Ok(report);
        }
        self.end_old(old, created)?;
        let (helpers_ended, helpers_left) = self.end_helpers(&helpers);
        Ok(HostPlacementReport::Ended {
            replaced: old.process_id,
            helpers_ended,
            helpers_left,
            elapsed: self.elapsed(),
        })
    }

    /// The host program `old` (created at `created`) runs on another desktop: replaced back to
    /// back by one on the target desktop with its own arguments; then its own helpers in
    /// `listed` are ended.
    fn replace(
        &self,
        listed: &[ProcessSnapshotEntry],
        old: &ProcessSnapshotEntry,
        created: u64,
    ) -> Result<HostPlacementReport, HostPlacementReport> {
        let command_line = self
            .system
            .process_command_line(old.process_id)
            .ok_or_else(|| {
                failed(
                    EmulatorHostPlacementFailure::CommandLineUnreadable,
                    None,
                    None,
                    None,
                )
            })?;
        let arguments = arguments_of(&command_line, self.program.executable);
        // Its own helpers only: children of this host program by their parent, created after it.
        let helpers = self.old_helpers(listed, old, created);
        let directory = self.prepare()?;
        if let Some(report) = self.changed_meanwhile(false) {
            return Ok(report);
        }
        let replaced = Some(old.process_id);
        self.end_old(old, created)?;
        let started = self.start(directory, &arguments, replaced)?;
        let (helpers_ended, helpers_left) = self.end_helpers(&helpers);
        self.verify(started, replaced)?;
        Ok(HostPlacementReport::Replaced {
            process_id: started.process_id,
            replaced: old.process_id,
            helpers_ended,
            helpers_left,
            elapsed: self.elapsed(),
        })
    }

    /// Ends each of `helpers` while it is the process the listing found: how many were ended,
    /// and how many could not be (one that already ended is neither).
    fn end_helpers(&self, helpers: &[&ProcessSnapshotEntry]) -> (u32, u32) {
        let mut ended = 0u32;
        let mut left = 0u32;
        for helper in helpers {
            let Some(created) = helper.created else {
                left = left.saturating_add(1);
                continue;
            };
            let wait = HELPER_EXIT_WAIT.min(self.left());
            match self.control.end_process(helper.process_id, created, wait) {
                Ok(ProcessEnd::Exited | ProcessEnd::StillRunning) => {
                    ended = ended.saturating_add(1);
                }
                Ok(ProcessEnd::IdentityChanged) => {}
                Err(_) => left = left.saturating_add(1),
            }
        }
        (ended, left)
    }

    /// Waits within the bound until the host program `started` runs alone with its windows on
    /// the target desktop; else the failure the last read found.
    fn verify(
        &self,
        started: StartedProcess,
        replaced: Option<u32>,
    ) -> Result<(), HostPlacementReport> {
        let process_id = Some(started.process_id);
        loop {
            let seen = self.seen(started);
            match seen {
                Seen::Placed => return Ok(()),
                Seen::Exited => {
                    return Err(failed(
                        EmulatorHostPlacementFailure::HostExited,
                        None,
                        process_id,
                        replaced,
                    ));
                }
                Seen::Other | Seen::Elsewhere => {}
            }
            let left = self.left();
            if left.is_zero() {
                let failure = if seen == Seen::Other {
                    EmulatorHostPlacementFailure::OtherHostRunning
                } else {
                    EmulatorHostPlacementFailure::NotSeenOnTarget
                };
                return Err(failed(failure, None, process_id, replaced));
            }
            self.control.pause(PLACEMENT_POLL.min(left));
        }
    }

    /// One read after the start: where the host program runs, then which host programs run.
    fn seen(&self, started: StartedProcess) -> Seen {
        let on_target = matches!(
            read_host_placement(self.system, self.program.roles, HOST_PLACEMENT_READ_BOUND),
            Some(EmulatorHostPlacement {
                host: EmulatorHostPlace::OnDesktop { ref desktop },
                ..
            }) if desktop.eq_ignore_ascii_case(self.target)
        );
        let Ok(hosts) = self.system.processes_named(self.program.roles.host) else {
            return Seen::Elsewhere;
        };
        let ours = |entry: &ProcessSnapshotEntry| {
            entry.process_id == started.process_id
                && (started.created.is_none() || entry.created == started.created)
        };
        if hosts.iter().any(|entry| !ours(entry)) {
            Seen::Other
        } else if !hosts.iter().any(ours) {
            Seen::Exited
        } else if on_target {
            Seen::Placed
        } else {
            Seen::Elsewhere
        }
    }
}

/// The system's desktops: the Windows calls on Windows, [`DesktopSystemError::Unsupported`] on
/// every other platform.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemDesktop;

/// The program's monotonic clock, from the first reading of this process.
fn monotonic_now() -> Duration {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed()
}

#[cfg(windows)]
impl DesktopSystem for SystemDesktop {
    fn window_station_name(&self) -> Result<String, DesktopSystemError> {
        os::window_station_name()
    }

    fn thread_desktop_name(&self) -> Result<String, DesktopSystemError> {
        os::thread_desktop_name()
    }

    fn desktop_names(&self) -> Result<Vec<String>, DesktopSystemError> {
        os::desktop_names()
    }

    fn desktop_window_processes(
        &self,
        desktop: &str,
        time_left: Duration,
    ) -> Result<Vec<u32>, DesktopSystemError> {
        os::desktop_window_processes(desktop, Instant::now() + time_left)
    }

    fn processes_named(
        &self,
        image_names: &[&str],
    ) -> Result<Vec<ProcessSnapshotEntry>, DesktopSystemError> {
        os::processes_named(image_names)
    }

    fn process_created(&self, process_id: u32) -> Option<u64> {
        os::process_created(process_id)
    }

    fn process_command_line(&self, process_id: u32) -> Option<String> {
        os::process_command_line(process_id)
    }

    fn process_image_path(&self, process_id: u32) -> Option<String> {
        os::process_image_path(process_id)
    }

    fn now(&self) -> Duration {
        monotonic_now()
    }
}

#[cfg(not(windows))]
impl DesktopSystem for SystemDesktop {
    fn window_station_name(&self) -> Result<String, DesktopSystemError> {
        Err(DesktopSystemError::Unsupported)
    }

    fn thread_desktop_name(&self) -> Result<String, DesktopSystemError> {
        Err(DesktopSystemError::Unsupported)
    }

    fn desktop_names(&self) -> Result<Vec<String>, DesktopSystemError> {
        Err(DesktopSystemError::Unsupported)
    }

    fn desktop_window_processes(
        &self,
        _desktop: &str,
        _time_left: Duration,
    ) -> Result<Vec<u32>, DesktopSystemError> {
        Err(DesktopSystemError::Unsupported)
    }

    fn processes_named(
        &self,
        _image_names: &[&str],
    ) -> Result<Vec<ProcessSnapshotEntry>, DesktopSystemError> {
        Err(DesktopSystemError::Unsupported)
    }

    fn process_created(&self, _process_id: u32) -> Option<u64> {
        None
    }

    fn process_command_line(&self, _process_id: u32) -> Option<String> {
        None
    }

    fn now(&self) -> Duration {
        monotonic_now()
    }
}

/// Workflow #511 HOSTDESK-3: the Windows calls that change something.
#[cfg(windows)]
impl DesktopControl for SystemDesktop {
    fn executable_exists(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn open_desktop(&self, name: &str) -> Result<(), DesktopSystemError> {
        os::open_desktop(name)
    }

    fn breakaway_allowed(&self) -> Result<bool, DesktopSystemError> {
        os::breakaway_allowed()
    }

    fn start_process(&self, start: &ProcessStart<'_>) -> Result<StartedProcess, StartError> {
        os::start_process(start)
    }

    fn end_process(
        &self,
        process_id: u32,
        created: u64,
        wait: Duration,
    ) -> Result<ProcessEnd, DesktopSystemError> {
        os::end_process(process_id, created, wait)
    }

    fn pause(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Workflow #511 HOSTDESK-3: no window station, so nothing to change.
#[cfg(not(windows))]
impl DesktopControl for SystemDesktop {
    fn executable_exists(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn open_desktop(&self, _name: &str) -> Result<(), DesktopSystemError> {
        Err(DesktopSystemError::Unsupported)
    }

    fn breakaway_allowed(&self) -> Result<bool, DesktopSystemError> {
        Err(DesktopSystemError::Unsupported)
    }

    fn start_process(&self, _start: &ProcessStart<'_>) -> Result<StartedProcess, StartError> {
        Err(StartError::Unsupported)
    }

    fn end_process(
        &self,
        _process_id: u32,
        _created: u64,
        _wait: Duration,
    ) -> Result<ProcessEnd, DesktopSystemError> {
        Err(DesktopSystemError::Unsupported)
    }

    fn pause(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// The Windows calls: each read opens only what it reads and closes it again, and creates or
/// switches no desktop or touches a process beyond a limited query. Workflow #511 HOSTDESK-3: the
/// calls that change something are apart, at the end: they create or open a desktop and keep it,
/// start a process, and end one.
#[cfg(windows)]
mod os {
    use super::{
        DEFAULT_DESKTOP, DesktopSystemError, INTERACTIVE_WINDOW_STATION, ProcessEnd,
        ProcessSnapshotEntry, ProcessStart, StartError, StartedProcess, start_command_line,
    };
    use std::collections::BTreeMap;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::{Mutex, PoisonError};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, FILETIME,
        GENERIC_ALL, GetLastError, HANDLE, INVALID_HANDLE_VALUE, SetLastError, WAIT_OBJECT_0,
        WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Security::{TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Environment::{
        CreateEnvironmentBlock, DestroyEnvironmentBlock,
    };
    use windows_sys::Win32::System::JobObjects::{
        IsProcessInJob, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        QueryInformationJobObject,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, DESKTOP_ENUMERATE, DESKTOP_READOBJECTS, EnumDesktopWindows,
        EnumDesktopsW, GetProcessWindowStation, GetThreadDesktop, GetUserObjectInformationW,
        OpenDesktopW, UOI_NAME,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, GetCurrentProcess,
        GetCurrentThreadId, GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_INFORMATION,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE, QueryFullProcessImageNameW, STARTUPINFOW, TerminateProcess,
        WaitForSingleObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    use windows_sys::core::BOOL;

    /// The longest window station or desktop name read, in UTF-16 units.
    const NAME_UNITS: usize = 256;
    /// `PROCESSINFOCLASS::ProcessCommandLineInformation` (Windows 8.1 and later).
    const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
    /// The block a command line is read into, in 8-byte words: the longest command line Windows
    /// allows (32,767 UTF-16 units and its NUL) and the `UNICODE_STRING` before it.
    const COMMAND_LINE_WORDS: usize = (32_768 * 2 + 16) / 8;
    /// #503 EMU-UNSTOP: the longest program path read, in UTF-16 units (the extended path limit).
    const IMAGE_PATH_UNITS: usize = 32_768;

    /// `NtQueryInformationProcess(ProcessHandle, ProcessInformationClass, ProcessInformation,
    /// ProcessInformationLength, ReturnLength)`.
    type NtQueryInformationProcess =
        unsafe extern "system" fn(HANDLE, u32, *mut c_void, u32, *mut u32) -> i32;

    /// `UNICODE_STRING`: the header `ProcessCommandLineInformation` writes before its text.
    #[repr(C)]
    struct UnicodeString {
        length: u16,
        _maximum_length: u16,
        buffer: *const u16,
    }

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            // SAFETY: the wrapper holds a handle a Win32 call returned, closed exactly once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    /// A desktop this read opened, closed again when it is dropped.
    struct OpenedDesktop(*mut c_void);

    impl Drop for OpenedDesktop {
        fn drop(&mut self) {
            // SAFETY: the wrapper holds a desktop handle `OpenDesktopW` returned, closed once.
            unsafe {
                CloseDesktop(self.0);
            }
        }
    }

    /// What one window enumeration collects: each window's process and whether it stopped at
    /// its deadline.
    struct WindowOwners {
        owners: Vec<u32>,
        deadline: Instant,
        past_deadline: bool,
    }

    fn last_error() -> DesktopSystemError {
        // SAFETY: reads the calling thread's last error.
        DesktopSystemError::Os(unsafe { GetLastError() })
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn text_of(units: &[u16]) -> String {
        let end = units
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end])
    }

    /// The NUL-terminated name at `pointer`, at most [`NAME_UNITS`] units of it.
    ///
    /// # Safety
    ///
    /// `pointer` is null or points to a NUL-terminated UTF-16 string, or to at least
    /// [`NAME_UNITS`] readable units.
    unsafe fn text_at(pointer: *const u16) -> String {
        if pointer.is_null() {
            return String::new();
        }
        let mut length = 0usize;
        // SAFETY: the caller's guarantee; the scan stops at the NUL or the bound.
        while length < NAME_UNITS && unsafe { *pointer.add(length) } != 0 {
            length += 1;
        }
        // SAFETY: the `length` units before the NUL or the bound were just read.
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(pointer, length) })
    }

    pub(super) fn window_station_name() -> Result<String, DesktopSystemError> {
        // SAFETY: takes nothing; the handle is the process's own and is never closed.
        let station = unsafe { GetProcessWindowStation() };
        if station.is_null() {
            return Err(last_error());
        }
        object_name(station)
    }

    /// Workflow #511 HOSTDESK-2: the name of the calling thread's desktop.
    pub(super) fn thread_desktop_name() -> Result<String, DesktopSystemError> {
        // SAFETY: takes nothing.
        let thread = unsafe { GetCurrentThreadId() };
        // SAFETY: the calling thread's own id; the handle the system answers needs no close.
        let desktop = unsafe { GetThreadDesktop(thread) };
        if desktop.is_null() {
            return Err(last_error());
        }
        object_name(desktop)
    }

    /// The name of the window station or desktop `object`, a live handle this process holds.
    fn object_name(object: HANDLE) -> Result<String, DesktopSystemError> {
        let mut name = [0u16; NAME_UNITS];
        let mut needed = 0u32;
        // SAFETY: a live window station or desktop handle, a writable buffer of the byte length
        // given and a writable length.
        let read = unsafe {
            GetUserObjectInformationW(
                object,
                UOI_NAME,
                name.as_mut_ptr().cast::<c_void>(),
                (NAME_UNITS * size_of::<u16>()) as u32,
                &mut needed,
            )
        };
        if read == 0 {
            return Err(last_error());
        }
        Ok(text_of(&name))
    }

    /// The enumeration callback of [`desktop_names`]: one desktop's name.
    unsafe extern "system" fn push_desktop_name(name: *const u16, names: isize) -> i32 {
        // SAFETY: `names` is the `Vec<String>` `desktop_names` passes, alive and not otherwise
        // used during the enumeration; `name` is the NUL-terminated name the system passes.
        let names = unsafe { &mut *(names as *mut Vec<String>) };
        names.push(unsafe { text_at(name) });
        1
    }

    pub(super) fn desktop_names() -> Result<Vec<String>, DesktopSystemError> {
        // SAFETY: takes nothing; the handle is the process's own and is never closed.
        let station = unsafe { GetProcessWindowStation() };
        if station.is_null() {
            return Err(last_error());
        }
        let mut names: Vec<String> = Vec::new();
        // SAFETY: clears the thread's last error, so a zero answer below is read on its own.
        unsafe { SetLastError(0) };
        // SAFETY: a live window station handle; the callback reads only the name it is passed
        // and writes only `names`, which outlives the call.
        let listed =
            unsafe { EnumDesktopsW(station, Some(push_desktop_name), (&raw mut names) as isize) };
        if listed == 0 {
            let error = last_error();
            if error != DesktopSystemError::Os(0) {
                return Err(error);
            }
        }
        Ok(names)
    }

    /// The enumeration callback of [`desktop_window_processes`]: one window's process, or the
    /// end of the enumeration at its deadline.
    unsafe extern "system" fn push_window_owner(window: *mut c_void, owners: isize) -> i32 {
        // SAFETY: `owners` is the `WindowOwners` `desktop_window_processes` passes, alive and not
        // otherwise used during the enumeration.
        let owners = unsafe { &mut *(owners as *mut WindowOwners) };
        if Instant::now() >= owners.deadline {
            owners.past_deadline = true;
            return 0;
        }
        let mut process_id = 0u32;
        // SAFETY: a window the enumeration passes, and a writable id; the call sends no message.
        if unsafe { GetWindowThreadProcessId(window, &mut process_id) } != 0 {
            owners.owners.push(process_id);
        }
        1
    }

    pub(super) fn desktop_window_processes(
        desktop: &str,
        deadline: Instant,
    ) -> Result<Vec<u32>, DesktopSystemError> {
        let name = wide(desktop);
        // SAFETY: a NUL-terminated name, no flags, not inherited, read and enumerate access only.
        let handle =
            unsafe { OpenDesktopW(name.as_ptr(), 0, 0, DESKTOP_READOBJECTS | DESKTOP_ENUMERATE) };
        if handle.is_null() {
            return Err(last_error());
        }
        let opened = OpenedDesktop(handle);
        let mut owners = WindowOwners {
            owners: Vec::new(),
            deadline,
            past_deadline: false,
        };
        // SAFETY: clears the thread's last error, so a zero answer below is read on its own.
        unsafe { SetLastError(0) };
        // SAFETY: a live desktop handle with read access; the callback writes only `owners`,
        // which outlives the call.
        let listed = unsafe {
            EnumDesktopWindows(
                opened.0,
                Some(push_window_owner),
                (&raw mut owners) as isize,
            )
        };
        if owners.past_deadline {
            return Err(DesktopSystemError::PastDeadline);
        }
        if listed == 0 {
            let error = last_error();
            if error != DesktopSystemError::Os(0) {
                return Err(error);
            }
        }
        Ok(owners.owners)
    }

    pub(super) fn processes_named(
        image_names: &[&str],
    ) -> Result<Vec<ProcessSnapshotEntry>, DesktopSystemError> {
        // SAFETY: takes no pointers; a valid handle is closed by `OwnedHandle`.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(last_error());
        }
        let snapshot = OwnedHandle(snapshot);
        // SAFETY: an all-zero PROCESSENTRY32W is a valid value; its size is set before use.
        let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        // SAFETY: a live snapshot and an entry of the size it states.
        if unsafe { Process32FirstW(snapshot.0, &mut entry) } == 0 {
            return Err(last_error());
        }
        let mut found = Vec::new();
        loop {
            let image_name = text_of(&entry.szExeFile);
            if image_names
                .iter()
                .any(|wanted| wanted.eq_ignore_ascii_case(&image_name))
            {
                found.push(ProcessSnapshotEntry {
                    process_id: entry.th32ProcessID,
                    parent_process_id: entry.th32ParentProcessID,
                    image_name,
                    created: process_created(entry.th32ProcessID),
                });
            }
            // SAFETY: as above.
            if unsafe { Process32NextW(snapshot.0, &mut entry) } == 0 {
                // SAFETY: read at once after the call that failed.
                let error = unsafe { GetLastError() };
                if error == ERROR_NO_MORE_FILES {
                    return Ok(found);
                }
                return Err(DesktopSystemError::Os(error));
            }
        }
    }

    pub(super) fn process_created(process_id: u32) -> Option<u64> {
        // SAFETY: takes no pointers; a non-null handle is closed by `OwnedHandle`.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id) };
        if handle.is_null() {
            return None;
        }
        let handle = OwnedHandle(handle);
        creation_time(handle.0)
    }

    /// #503 EMU-UNSTOP: the full Win32 path of the program the process `process_id` runs, read
    /// with a limited query as host-metrics reads it; `None` when it cannot be opened or read.
    pub(super) fn process_image_path(process_id: u32) -> Option<String> {
        // SAFETY: takes no pointers; a non-null handle is closed by `OwnedHandle`.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id) };
        if handle.is_null() {
            return None;
        }
        let handle = OwnedHandle(handle);
        let mut buffer = vec![0u16; IMAGE_PATH_UNITS];
        let mut length = u32::try_from(buffer.len()).ok()?;
        // SAFETY: a live handle opened for a limited query, a buffer of `length` units and a
        // writable length.
        let read = unsafe {
            QueryFullProcessImageNameW(
                handle.0,
                PROCESS_NAME_WIN32,
                buffer.as_mut_ptr(),
                &mut length,
            )
        };
        if read == 0 {
            return None;
        }
        let length = usize::try_from(length).ok()?;
        buffer.get(..length).map(String::from_utf16_lossy)
    }

    /// The creation time of the process `handle` (a live handle with at least limited query
    /// access), in the system's 100 ns units since 1601; `None` when it cannot be read.
    fn creation_time(handle: HANDLE) -> Option<u64> {
        // SAFETY: an all-zero FILETIME is a valid value.
        let mut creation: FILETIME = unsafe { zeroed() };
        // SAFETY: as above.
        let mut exit: FILETIME = unsafe { zeroed() };
        // SAFETY: as above.
        let mut kernel: FILETIME = unsafe { zeroed() };
        // SAFETY: as above.
        let mut user: FILETIME = unsafe { zeroed() };
        // SAFETY: a live handle opened for at least a limited query and four writable FILETIMEs.
        if unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) } == 0
        {
            return None;
        }
        Some(u64::from(creation.dwLowDateTime) | (u64::from(creation.dwHighDateTime) << 32))
    }

    /// ntdll's `NtQueryInformationProcess`, found at run time as host-metrics finds it.
    fn nt_query_information_process() -> Option<NtQueryInformationProcess> {
        let library = wide("ntdll.dll");
        // SAFETY: a NUL-terminated wide name; ntdll is loaded in every process and stays loaded.
        let module = unsafe { GetModuleHandleW(library.as_ptr()) };
        if module.is_null() {
            return None;
        }
        // SAFETY: a live module handle and a NUL-terminated ANSI name.
        let address =
            unsafe { GetProcAddress(module, c"NtQueryInformationProcess".as_ptr().cast()) }?;
        // SAFETY: ntdll's `NtQueryInformationProcess` has this system-ABI signature.
        Some(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, NtQueryInformationProcess>(
                address,
            )
        })
    }

    pub(super) fn process_command_line(process_id: u32) -> Option<String> {
        let query = nt_query_information_process()?;
        // SAFETY: takes no pointers; a non-null handle is closed by `OwnedHandle`.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process_id) };
        if handle.is_null() {
            return None;
        }
        let handle = OwnedHandle(handle);
        let mut block = vec![0u64; COMMAND_LINE_WORDS];
        let bytes = block.len() * size_of::<u64>();
        let mut written = 0u32;
        // SAFETY: a live handle opened for a limited query, a writable block of `bytes` bytes and
        // a writable length.
        let status = unsafe {
            query(
                handle.0,
                PROCESS_COMMAND_LINE_INFORMATION,
                block.as_mut_ptr().cast::<c_void>(),
                u32::try_from(bytes).ok()?,
                &mut written,
            )
        };
        if status < 0 {
            return None;
        }
        // SAFETY: the call wrote a UNICODE_STRING at the start of the block, which is aligned
        // for it (8-byte words).
        let header = unsafe { block.as_ptr().cast::<UnicodeString>().read() };
        let units = usize::from(header.length) / size_of::<u16>();
        if units == 0 {
            return Some(String::new());
        }
        let start = block.as_ptr() as usize;
        let text = header.buffer as usize;
        if header.buffer.is_null()
            || text < start
            || text.saturating_add(units * size_of::<u16>()) > start + bytes
        {
            return None;
        }
        // SAFETY: the text lies inside the block, as just checked, and the block is alive.
        let text = unsafe { std::slice::from_raw_parts(header.buffer, units) };
        Some(String::from_utf16_lossy(text))
    }

    // Workflow #511 HOSTDESK-3: the calls that change something.

    /// The desktops this process created or opened to start a process on, by their name in lower
    /// case, each handle (as an address) kept open for the life of this process so that the
    /// desktop outlives a moment without processes.
    static HELD_DESKTOPS: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

    /// The user's default environment block (`CreateEnvironmentBlock` of this process's token,
    /// nothing of this process's own environment), destroyed when it is dropped.
    struct EnvironmentBlock(*mut c_void);

    impl Drop for EnvironmentBlock {
        fn drop(&mut self) {
            // SAFETY: a block `CreateEnvironmentBlock` returned, destroyed exactly once.
            unsafe {
                DestroyEnvironmentBlock(self.0);
            }
        }
    }

    fn wide_os(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    pub(super) fn open_desktop(name: &str) -> Result<(), DesktopSystemError> {
        if name.eq_ignore_ascii_case(DEFAULT_DESKTOP) {
            return Ok(());
        }
        let mut held = HELD_DESKTOPS.lock().unwrap_or_else(PoisonError::into_inner);
        let key = name.to_ascii_lowercase();
        if held.contains_key(&key) {
            return Ok(());
        }
        let wide_name = wide(name);
        // SAFETY: a NUL-terminated name, no device and no mode (both must be null), no flags,
        // default security; an existing desktop of the name is opened instead of created.
        let desktop =
            unsafe { CreateDesktopW(wide_name.as_ptr(), null(), null(), 0, GENERIC_ALL, null()) };
        if desktop.is_null() {
            return Err(last_error());
        }
        held.insert(key, desktop as usize);
        Ok(())
    }

    /// Whether this process is in a job.
    fn in_job() -> Result<bool, DesktopSystemError> {
        let mut result: BOOL = 0;
        // SAFETY: this process's pseudo handle, no job named (any job) and a writable result.
        if unsafe { IsProcessInJob(GetCurrentProcess(), null_mut(), &mut result) } == 0 {
            return Err(last_error());
        }
        Ok(result != 0)
    }

    pub(super) fn breakaway_allowed() -> Result<bool, DesktopSystemError> {
        if !in_job()? {
            return Ok(true);
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: no job handle (this process's own job), a writable structure of the size given.
        let read = unsafe {
            QueryInformationJobObject(
                null_mut(),
                JobObjectExtendedLimitInformation,
                (&raw mut limits).cast::<c_void>(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                null_mut(),
            )
        };
        if read == 0 {
            return Err(last_error());
        }
        let breakaway = JOB_OBJECT_LIMIT_BREAKAWAY_OK | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        Ok((limits.BasicLimitInformation.LimitFlags & breakaway) != 0)
    }

    /// The user's default environment, as the shell starts a program with.
    fn user_environment() -> Result<EnvironmentBlock, u32> {
        let mut token: HANDLE = null_mut();
        // SAFETY: this process's pseudo handle, query and duplicate access and a writable handle.
        let opened = unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE,
                &mut token,
            )
        };
        if opened == 0 {
            // SAFETY: read at once after the call that failed.
            return Err(unsafe { GetLastError() });
        }
        let token = OwnedHandle(token);
        let mut block: *mut c_void = null_mut();
        // SAFETY: a writable block pointer and a live token; nothing of this process's own
        // environment is inherited.
        if unsafe { CreateEnvironmentBlock(&mut block, token.0, 0) } == 0 {
            // SAFETY: read at once after the call that failed.
            return Err(unsafe { GetLastError() });
        }
        Ok(EnvironmentBlock(block))
    }

    pub(super) fn start_process(start: &ProcessStart<'_>) -> Result<StartedProcess, StartError> {
        let application = wide_os(start.executable.as_os_str());
        // Workflow #511 HOSTDESK-4: the one command line a start builds (`start_command_line`).
        let mut command_line = wide_os(&start_command_line(start));
        let directory = wide_os(start.directory.as_os_str());
        let mut desktop = wide(&format!("{INTERACTIVE_WINDOW_STATION}\\{}", start.desktop));
        let environment = user_environment().map_err(StartError::Os)?;
        // SAFETY: an all-zero STARTUPINFOW is a valid value; its size is set before use.
        let mut startup: STARTUPINFOW = unsafe { zeroed() };
        startup.cb = size_of::<STARTUPINFOW>() as u32;
        startup.lpDesktop = desktop.as_mut_ptr();
        // SAFETY: an all-zero PROCESS_INFORMATION is a valid value.
        let mut information: PROCESS_INFORMATION = unsafe { zeroed() };
        // SAFETY: NUL-terminated application, command line (writable, as the call requires),
        // directory and desktop, a live environment block of UTF-16 text, no inherited handle,
        // and a startup and an information structure that outlive the call.
        let created = unsafe {
            CreateProcessW(
                application.as_ptr(),
                command_line.as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_UNICODE_ENVIRONMENT | CREATE_BREAKAWAY_FROM_JOB,
                environment.0.cast_const(),
                directory.as_ptr(),
                &startup,
                &mut information,
            )
        };
        if created == 0 {
            // SAFETY: read at once after the call that failed.
            let error = unsafe { GetLastError() };
            if error == ERROR_ACCESS_DENIED && in_job().unwrap_or(false) {
                return Err(StartError::BreakawayRefused { os_error: error });
            }
            return Err(StartError::Os(error));
        }
        let process = OwnedHandle(information.hProcess);
        drop(OwnedHandle(information.hThread));
        Ok(StartedProcess {
            process_id: information.dwProcessId,
            created: creation_time(process.0),
        })
    }

    pub(super) fn end_process(
        process_id: u32,
        created: u64,
        wait: Duration,
    ) -> Result<ProcessEnd, DesktopSystemError> {
        // SAFETY: takes no pointers; a non-null handle is closed by `OwnedHandle`.
        let handle = unsafe {
            OpenProcess(
                PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                process_id,
            )
        };
        if handle.is_null() {
            // SAFETY: read at once after the call that failed.
            let error = unsafe { GetLastError() };
            if error == ERROR_INVALID_PARAMETER {
                // No process has the id.
                return Ok(ProcessEnd::IdentityChanged);
            }
            return Err(DesktopSystemError::Os(error));
        }
        let handle = OwnedHandle(handle);
        // The handle holds the process: the creation time read through it is the one ended.
        if creation_time(handle.0) != Some(created) {
            return Ok(ProcessEnd::IdentityChanged);
        }
        // SAFETY: a live handle opened with terminate access.
        if unsafe { TerminateProcess(handle.0, 1) } == 0 {
            let error = last_error();
            // Workflow #511 HOSTDESK-4 fix round 2: a process that has already exited (its object
            // still held by a handle) cannot be terminated; it is ended all the same.
            // SAFETY: a live handle opened with synchronize access; the wait does not block.
            if unsafe { WaitForSingleObject(handle.0, 0) } == WAIT_OBJECT_0 {
                return Ok(ProcessEnd::Exited);
            }
            return Err(error);
        }
        // Never INFINITE (u32::MAX): the wait is bounded.
        let millis = u32::try_from(wait.as_millis())
            .unwrap_or(u32::MAX)
            .min(u32::MAX - 1);
        // SAFETY: a live handle opened with synchronize access.
        match unsafe { WaitForSingleObject(handle.0, millis) } {
            WAIT_OBJECT_0 => Ok(ProcessEnd::Exited),
            WAIT_TIMEOUT => Ok(ProcessEnd::StillRunning),
            _ => Err(last_error()),
        }
    }
}
