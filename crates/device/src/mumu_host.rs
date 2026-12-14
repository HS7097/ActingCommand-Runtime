// SPDX-License-Identifier: AGPL-3.0-only

//! MuMu's names for the placement read (Workflow #511 HOSTDESK-1, since 0.12.114): the one file
//! that names the processes of MuMu's host program, of an emulator and of the two hypervisor
//! services. The read itself is vendor-neutral (`desktop.rs`); the Runtime host only sees where
//! "the emulator host program" runs, through the execution backend provider.
//!
//! Workflow #511 HOSTDESK-3 (since 0.12.115): and for the placement, which starts or replaces
//! the host program on a desktop (`desktop.rs`, `place_host_program`): where its executable is in
//! the installation, the processes whose running holds a placement (an emulator's virtual machine
//! and the vendor's command line), the helpers the host program starts and its updater.
//!
//! Workflow #511 HOSTDESK-4 (since 0.12.116): the host program's executable by its plain path
//! (discovery's path of the vendor's command line is canonical, so verbatim; the command line
//! itself is still run by that path), and, fix round 2, the rule of the withdrawal of the host
//! program, with its own helpers, when a launch was refused.
//!
//! #503 EMU-UNSTOP (since 0.12.128): the processes of one instance (`contracts/emulator-control.md`,
//! "Restart"). As the coordinator's read of the production host's process list on 2026-12-03
//! found them, a running instance is two processes of its own: its emulator process
//! (`MuMuNxDevice.exe`, under the installation root's `nx_device\<version>\shell`, a child of the
//! host program, its command line `<program> --vm MuMuPlayer-<version>-<index>` with the program
//! unquoted; the one ended by hand on 12-01 had `MuMuNxDevice.exe -v <index>`), and its virtual
//! machine (`MuMuVMMHeadless.exe`, in the vendor's hypervisor directory, not under the root, a
//! child of the hypervisor service, its command line `"<program>" --comment
//! MuMuPlayer-<version>-<index> --startvm <id> --vrde config`). Only the emulator process is ever
//! ended; the virtual machine is only noted. The host program, its helpers and the services are
//! no instance's.

use crate::desktop::{
    DesktopControl, DesktopSystem, HOST_PLACEMENT_READ_BOUND, HostPlacementReport,
    HostPlacementRequest, HostProgram, HostProgramProcesses, HostProgramRoles, HostWithdrawal,
    InstanceProcessEnd, InstanceProcessRead, InstanceProcessRoles, SystemDesktop,
    end_instance_process, place_host_program, plain_path, read_host_placement,
    read_instance_processes, withdraw_host_program,
};
use crate::discovery::{DeviceDiscoveryProcess, mumu_instance_id};
use actingcommand_contract::EmulatorHostPlacement;
use std::path::{Path, PathBuf};

/// The host program under `nx_main`: it starts every emulator, so an emulator's windows land on
/// the desktop it runs on.
const HOST_PROGRAM: &str = "MuMuNxMain.exe";
/// The installation's directory that holds the host program, beside the vendor's command line.
const HOST_PROGRAM_DIRECTORY: &str = "nx_main";
/// An emulator's own process, one per running instance; its command line names the instance
/// (`-v <index>`).
const EMULATOR: &str = "MuMuNxDevice.exe";
/// The two hypervisor services, started on demand; their clients on another desktop get a
/// second copy of them.
const SERVICES: [&str; 2] = ["MuMuNxSVC.exe", "MuMuVMMSVC.exe"];
/// HOSTDESK-3: an emulator's virtual machine, and the vendor's command line, which may be starting
/// or stopping one: while either runs, the host program is not placed.
const BUSY: [&str; 2] = ["MuMuVMMHeadless.exe", "MuMuManager.exe"];
/// HOSTDESK-3: the helper processes the host program starts, ended after the host program that
/// started them was replaced.
const HELPERS: [&str; 3] = [
    "MuMuNxService.exe",
    "CefViewWing.exe",
    "crashpad_handler.exe",
];
/// HOSTDESK-3: the host program's updater: while it runs, the host program is not placed.
const UPDATERS: [&str; 1] = ["MuMuNxUpdater.exe"];

/// MuMu's processes by role, for [`read_host_placement`].
const MUMU_HOST_ROLES: HostProgramRoles = HostProgramRoles {
    host: &[HOST_PROGRAM],
    emulators: &[EMULATOR],
    services: &SERVICES,
    instance_index: emulator_instance_index,
};

/// HOSTDESK-3: MuMu's other processes, for [`place_host_program`].
const MUMU_HOST_PROCESSES: HostProgramProcesses = HostProgramProcesses {
    busy: &BUSY,
    helpers: &HELPERS,
    updaters: &UPDATERS,
};

/// The MuMu index an emulator's command line names, as instance discovery reads it.
fn emulator_instance_index(command_line: &str) -> Option<u16> {
    mumu_instance_id(&DeviceDiscoveryProcess {
        process_id: 0,
        name: EMULATOR.to_owned(),
        executable_path: None,
        command_line: Some(command_line.to_owned()),
    })
    .ok()
}

/// One bounded read of where MuMu's host program runs (`HOST_PLACEMENT_READ_BOUND`); `None` on a
/// platform without window stations. Read-only: it starts, stops and ends nothing and creates no
/// desktop.
pub fn read_mumu_host_placement() -> Option<EmulatorHostPlacement> {
    read_host_placement(&SystemDesktop, &MUMU_HOST_ROLES, HOST_PLACEMENT_READ_BOUND)
}

/// HOSTDESK-3: the host program's executable of the installation whose vendor command line is
/// `mumu_manager_path`: under the installation root (the command line's directory's parent), in
/// `nx_main`. `None` when the path has no such parent. HOSTDESK-4: the root by its plain path
/// (`plain_path`), so the executable, the command line and the working directory of the host
/// program carry no `\\?\` or `\\?\UNC\` of the canonical path the vendor's command line was found
/// by; `None` also when the root has no plain form.
pub(crate) fn mumu_host_executable(mumu_manager_path: &Path) -> Option<PathBuf> {
    let root = plain_path(mumu_manager_path.parent()?.parent()?)?;
    Some(root.join(HOST_PROGRAM_DIRECTORY).join(HOST_PROGRAM))
}

/// HOSTDESK-3: one placement of MuMu's host program as `request` asks (`place_host_program`),
/// for the installation whose vendor command line is `mumu_manager_path`. `None` on a platform
/// without window stations, or when the path names no installation root (HOSTDESK-4: or one
/// without a plain form).
pub fn place_mumu_host(
    mumu_manager_path: &Path,
    request: &HostPlacementRequest,
) -> Option<HostPlacementReport> {
    let executable = mumu_host_executable(mumu_manager_path)?;
    let program = HostProgram {
        roles: &MUMU_HOST_ROLES,
        processes: &MUMU_HOST_PROCESSES,
        executable: &executable,
    };
    place_host_program(&SystemDesktop, &SystemDesktop, &program, request)
}

/// HOSTDESK-4 fix round 2: the rule of the withdrawal of MuMu's host program and its own helpers
/// (`withdraw_host_program`), whoever started it. `None` on a platform without window stations.
pub fn withdraw_mumu_host() -> Option<HostWithdrawal> {
    withdraw_host_program(
        &SystemDesktop,
        &SystemDesktop,
        &MUMU_HOST_ROLES,
        &MUMU_HOST_PROCESSES,
    )
}

/// #503 EMU-UNSTOP: an instance's virtual machine, run by the hypervisor service from the vendor's
/// hypervisor directory (not under the installation root); its command line names the instance
/// in `--comment MuMuPlayer-<version>-<index>`. Only noted, never ended.
const VIRTUAL_MACHINE: &str = "MuMuVMMHeadless.exe";
/// #503 EMU-UNSTOP: the vendor's name of an instance's virtual machine, `<prefix><version>-<index>`.
const PLAYER_PREFIX: &str = "MuMuPlayer-";

/// #503 EMU-UNSTOP: MuMu's processes of one instance, for [`read_instance_processes`] and
/// [`end_instance_process`].
const MUMU_INSTANCE_ROLES: InstanceProcessRoles = InstanceProcessRoles {
    emulators: &[EMULATOR],
    virtual_machines: &[VIRTUAL_MACHINE],
    emulator_names: emulator_names_instance,
    virtual_machine_names: virtual_machine_names_instance,
};

/// #503 EMU-UNSTOP: whether an emulator process's command line names the instance `index` and no
/// other, in either of its two shapes: `-v <index>`, or `--vm MuMuPlayer-<version>-<index>`; the
/// number is compared whole, so `-v 8` is not `-v 80` and `MuMuPlayer-12.0-0` not
/// `MuMuPlayer-12.0-10`.
fn emulator_names_instance(command_line: &str, index: u16) -> bool {
    names_only(command_line, &["-v"], &["--vm"], index)
}

/// #503 EMU-UNSTOP: whether a virtual machine's command line names the instance `index` and no
/// other, by `--comment MuMuPlayer-<version>-<index>`.
fn virtual_machine_names_instance(command_line: &str, index: u16) -> bool {
    names_only(command_line, &[], &["--comment"], index)
}

/// Whether `command_line` names the instance `index` and no other: the token after one of
/// `numbered` read as a whole number, the token after one of `player` as
/// `MuMuPlayer-<version>-<number>`. No such option names none; a value of neither form, or of
/// another number, is doubt, and doubt names none.
fn names_only(command_line: &str, numbered: &[&str], player: &[&str], index: u16) -> bool {
    let mut tokens = command_line.split_whitespace();
    let mut named = false;
    while let Some(token) = tokens.next() {
        let number = if numbered
            .iter()
            .any(|option| token.eq_ignore_ascii_case(option))
        {
            tokens
                .next()
                .and_then(|value| whole_number(value.trim_matches('"')))
        } else if player
            .iter()
            .any(|option| token.eq_ignore_ascii_case(option))
        {
            tokens
                .next()
                .and_then(|value| player_number(value.trim_matches('"')))
        } else {
            continue;
        };
        if number != Some(index) {
            return false;
        }
        named = true;
    }
    named
}

/// A whole number of ASCII digits, as an instance number.
fn whole_number(text: &str) -> Option<u16> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The instance number in the vendor's name of a virtual machine, `MuMuPlayer-<version>-<number>`:
/// the whole number after its last `-`, a version before it.
fn player_number(text: &str) -> Option<u16> {
    let prefix = text.get(..PLAYER_PREFIX.len())?;
    if !prefix.eq_ignore_ascii_case(PLAYER_PREFIX) {
        return None;
    }
    let (version, number) = text.get(PLAYER_PREFIX.len()..)?.rsplit_once('-')?;
    if version.is_empty() {
        return None;
    }
    whole_number(number)
}

/// #503 EMU-UNSTOP: the installation root of the vendor command line at `mumu_manager_path` (the
/// directory above the one that holds it), by its plain path; empty when it has none, which the
/// read reports as `root_unknown`.
fn installation_root(mumu_manager_path: &Path) -> PathBuf {
    mumu_manager_path
        .parent()
        .and_then(Path::parent)
        .and_then(plain_path)
        .unwrap_or_default()
}

/// #503 EMU-UNSTOP: one read, through `system`, of the processes of the MuMu instance
/// `instance_index` of the installation whose vendor command line is `mumu_manager_path`
/// ([`read_instance_processes`]); `stop_sent_unix_ms` when its Stop was sent. Reads only. `None`
/// on a platform without a process table of its own.
pub fn read_mumu_instance_processes(
    system: &dyn DesktopSystem,
    mumu_manager_path: &Path,
    instance_index: u16,
    stop_sent_unix_ms: Option<u64>,
) -> Option<InstanceProcessRead> {
    read_instance_processes(
        system,
        &MUMU_INSTANCE_ROLES,
        &installation_root(mumu_manager_path),
        instance_index,
        stop_sent_unix_ms,
    )
}

/// #503 EMU-UNSTOP: the end, through `system` and `control`, of the one emulator process of the
/// MuMu instance `instance_index` of the installation whose vendor command line is
/// `mumu_manager_path`, whose Stop was sent at `stop_sent_unix_ms` ([`end_instance_process`]).
/// `None` on a platform without a process table of its own.
pub fn end_mumu_instance_process(
    system: &dyn DesktopSystem,
    control: &dyn DesktopControl,
    mumu_manager_path: &Path,
    instance_index: u16,
    stop_sent_unix_ms: u64,
) -> Option<InstanceProcessEnd> {
    end_instance_process(
        system,
        control,
        &MUMU_INSTANCE_ROLES,
        &installation_root(mumu_manager_path),
        instance_index,
        stop_sent_unix_ms,
    )
}
