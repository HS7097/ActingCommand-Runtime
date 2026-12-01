// SPDX-License-Identifier: AGPL-3.0-only

//! MuMu's names for the placement read (Workflow #511 HOSTDESK-1, since 0.12.113): the one file
//! that names the processes of MuMu's host program, of an emulator and of the two hypervisor
//! services. The read itself is vendor-neutral (`desktop.rs`); the Runtime host only sees where
//! "the emulator host program" runs, through the execution backend provider.

use crate::desktop::{
    HOST_PLACEMENT_READ_BOUND, HostProgramRoles, SystemDesktop, read_host_placement,
};
use crate::discovery::{DeviceDiscoveryProcess, mumu_instance_id};
use actingcommand_contract::EmulatorHostPlacement;

/// The host program under `nx_main`: it starts every emulator, so an emulator's windows land on
/// the desktop it runs on.
const HOST_PROGRAM: &str = "MuMuNxMain.exe";
/// An emulator's own process, one per running instance; its command line names the instance
/// (`-v <index>`).
const EMULATOR: &str = "MuMuNxDevice.exe";
/// The two hypervisor services, started on demand; their clients on another desktop get a
/// second copy of them.
const SERVICES: [&str; 2] = ["MuMuNxSVC.exe", "MuMuVMMSVC.exe"];

/// MuMu's processes by role, for [`read_host_placement`].
const MUMU_HOST_ROLES: HostProgramRoles = HostProgramRoles {
    host: &[HOST_PROGRAM],
    emulators: &[EMULATOR],
    services: &SERVICES,
    instance_index: emulator_instance_index,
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
