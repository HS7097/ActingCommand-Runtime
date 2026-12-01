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
//! itself is still run by that path), and the vendor's command line as the placement's check that
//! the host program it started takes commands (one `info -v all`).

use crate::desktop::{
    HOST_PLACEMENT_READ_BOUND, HostCommandCheck, HostPlacementReport, HostPlacementRequest,
    HostProgram, HostProgramProcesses, HostProgramRoles, SystemDesktop, place_host_program,
    plain_path, read_host_placement,
};
use crate::discovery::{DeviceDiscoveryProcess, mumu_instance_id};
use crate::mumu_manager::answers_instance_listing;
use actingcommand_contract::EmulatorHostPlacement;
use std::path::{Path, PathBuf};
use std::time::Duration;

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

/// HOSTDESK-4: the vendor's command line of one installation, by the path it is run by.
struct MumuCommands<'a> {
    mumu_manager_path: &'a Path,
}

impl HostCommandCheck for MumuCommands<'_> {
    /// One `info -v all` within `bound`, at most the command line's own bound for one command.
    fn takes_commands(&self, bound: Duration) -> bool {
        answers_instance_listing(self.mumu_manager_path, bound)
    }
}

/// HOSTDESK-3: one placement of MuMu's host program as `request` asks (`place_host_program`),
/// for the installation whose vendor command line is `mumu_manager_path`. `None` on a platform
/// without window stations, or when the path names no installation root (HOSTDESK-4: or one
/// without a plain form). HOSTDESK-4: that command line confirms a host program the placement
/// started.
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
    let commands = MumuCommands { mumu_manager_path };
    place_host_program(&SystemDesktop, &SystemDesktop, &program, &commands, request)
}
