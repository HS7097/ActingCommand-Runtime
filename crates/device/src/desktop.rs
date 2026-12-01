// SPDX-License-Identifier: AGPL-3.0-only

//! Read-only desktop primitives of the Windows window station, and the read of where a host
//! program runs that is built on them (Workflow #511 HOSTDESK-1, since 0.12.114;
//! `contracts/emulator-control.md`, "Where the emulator host runs").
//!
//! Vendor-neutral: a provider names its host program, its emulators and their services in a
//! [`HostProgramRoles`] (MuMu's are in `mumu_host.rs`, the one file that names them). Every system
//! call goes through [`DesktopSystem`], so the read is tested on a fake one: [`SystemDesktop`] makes
//! the calls on Windows and answers [`DesktopSystemError::Unsupported`] on every other platform.
//! Nothing here creates, switches or closes a desktop it did not open, and nothing starts, stops or
//! ends a process; no call sends a window message, so none of them waits on another process.
//!
//! Workflow #511 HOSTDESK-2 (the same release): the read gives where the host program runs, each
//! desktop's emulators (one desktop too), whether a service runs twice and the desktop the calling
//! thread runs on ([`DesktopSystem::thread_desktop_name`], the Runtime's own). Two judgements of a
//! read, both only from what it found: the danger states ([`placement_hazard`]) and why it differs
//! from where the setting wants the host program ([`placement_mismatch`]).

use actingcommand_contract::{
    EmulatorHostMismatch, EmulatorHostPlace, EmulatorHostPlacement, EmulatorHostSide,
    EmulatorHostTarget, EmulatorHostUnreadable,
};
use std::collections::{BTreeMap, BTreeSet};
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

/// The Windows calls: each opens only what it reads and closes it again; none creates or switches
/// a desktop or touches a process beyond a limited query.
#[cfg(windows)]
mod os {
    use super::{DesktopSystemError, ProcessSnapshotEntry};
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::time::Instant;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_NO_MORE_FILES, FILETIME, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
        SetLastError,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_ENUMERATE, DESKTOP_READOBJECTS, EnumDesktopWindows, EnumDesktopsW,
        GetProcessWindowStation, GetThreadDesktop, GetUserObjectInformationW, OpenDesktopW,
        UOI_NAME,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentThreadId, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    /// The longest window station or desktop name read, in UTF-16 units.
    const NAME_UNITS: usize = 256;
    /// `PROCESSINFOCLASS::ProcessCommandLineInformation` (Windows 8.1 and later).
    const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
    /// The block a command line is read into, in 8-byte words: the longest command line Windows
    /// allows (32,767 UTF-16 units and its NUL) and the `UNICODE_STRING` before it.
    const COMMAND_LINE_WORDS: usize = (32_768 * 2 + 16) / 8;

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
        // SAFETY: an all-zero FILETIME is a valid value.
        let mut creation: FILETIME = unsafe { zeroed() };
        // SAFETY: as above.
        let mut exit: FILETIME = unsafe { zeroed() };
        // SAFETY: as above.
        let mut kernel: FILETIME = unsafe { zeroed() };
        // SAFETY: as above.
        let mut user: FILETIME = unsafe { zeroed() };
        // SAFETY: a live handle opened for a limited query and four writable FILETIMEs.
        if unsafe { GetProcessTimes(handle.0, &mut creation, &mut exit, &mut kernel, &mut user) }
            == 0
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
}
