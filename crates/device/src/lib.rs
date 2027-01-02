// SPDX-License-Identifier: AGPL-3.0-only

//! Device-layer primitives for the Rust ActingCommand runtime mainline.
//!
//! This crate is intentionally narrow: touch input is selected through an
//! explicit backend chain so single-backend failures are visible and bounded.

#![deny(unsafe_op_in_unsafe_fn)]

// Workflow #182: environment readers and writers share one test-only lock.
#[cfg(test)]
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

// Workflow #381 B: the device gate tests (test plan §2.1, `src/tests/gate_<item>.rs`).
#[cfg(test)]
mod tests {
    mod gate_381b;
    mod gate_398_rd1a;
    // Workflow #398 RD-2: the `adb track-devices` decoder (test row RD-2-T1).
    mod gate_398_rd2;
    mod gate_398_rd5a;
    // EMU-BIND A and C (0.12.28): a Start's failed `info` read is no observation yet, and a
    // failure carries the failing read's own text.
    mod gate_emu_bind;
    // Since 0.12.205: a launch that passed the vendor tool's own bound and came up, or never did,
    // and a Stop whose answers still carry that launch's code.
    mod gate_emu_start_timeout;
    // Workflow #511 HOSTDESK-1 (0.12.114): where a host program runs, read through a fake
    // desktop system.
    mod gate_511_hostdesk1;
    // Workflow #511 HOSTDESK-2 (0.12.114): each desktop's emulators and the Runtime's own desktop
    // in the read, the two danger states and the mismatch with the setting.
    mod gate_511_hostdesk2;
    // Workflow #511 HOSTDESK-3 (0.12.115): the placement of a host program on its desktop through
    // a fake desktop system that changes as the placement acts.
    mod gate_511_hostdesk3;
    // Workflow #511 HOSTDESK-4 (0.12.116): a host program started by plain paths, a placement on
    // the default desktop that starts nothing, and the rule of the withdrawal (fix round 2).
    mod gate_511_hostdesk4;
    // Workflow #511 HOSTDESK-HELD: a placement held only by a busy process waits for it until a
    // third of its bound (fix round 1), and acts after such a wait on two quiet listings; an
    // emulator holds it at once; within the spacing it does not wait.
    mod gate_511_hostdesk_held;
    // Workflow #501 S1: the process-tree runner through a fake system (its real trees are tested
    // in `process_tree.rs`, on the real clock).
    mod gate_501_s1;
    // Workflow #515 T3: an Android handset's application commands and foreground under its
    // Android user, and an emulator's commands as before, through a scripted adb.
    mod gate_515_t3;
    // Workflow #515 FOCUS-READ: the window focus of each display, parsed from the filtered
    // `dumpsys window displays`, and the query's status marker.
    mod gate_515_focus_read;
}

pub mod adb;
mod adb_bounds_diagnostic;
// Since 0.12.194: which process the machine's adb server is, read by the host before and after an
// external step.
mod adb_server;
mod backend_open;
pub mod capture;
pub mod codes;
// Workflow #511 HOSTDESK-1: the window station's desktops, read only; HOSTDESK-3: and the
// placement of a host program on one of them.
mod desktop;
mod device_serial;
mod device_state;
pub mod discovery;
pub mod emulator;
pub mod error;
mod frame_memory;
pub mod input;
mod link_watch;
pub mod maatouch;
pub mod minitouch;
mod mumu;
mod mumu_host;
pub mod mumu_manager;
mod nemu_diagnostic;
// Workflow #501 S1: the process-tree runner (one program in a job of its own, its deadline, its
// stop check, its collected streams or its channel); Workflow #501 S4: the host's external step
// runs its program through it.
mod process_tree;
pub mod replay;
pub mod touch;
mod vendor_stdio;
mod vendor_stdio_facts;

pub use adb::*;
pub use adb_bounds_diagnostic::*;
pub use adb_server::{
    AdbServerProcess, AdbServerSystem, SystemAdbServer, adb_server_port, use_adb_server_port,
};
pub use backend_open::*;
pub use capture::*;
pub use codes::{
    AcibApplicationStage, AcibProblem, AcibStage, AcipbLanding, AcipbProblem, DeviceLocation,
    IosApplicationProblem, IosCaptureProblem, IosFrontMismatch, IosFrontProblem, IosInputProblem,
    NemuResolutionReason, StreamCaptureCode,
};
pub use desktop::{
    DEFAULT_DESKTOP, DesktopControl, DesktopSystem, DesktopSystemError, HOST_PLACEMENT_READ_BOUND,
    HostPlacementReport, HostPlacementRequest, HostProgram, HostProgramProcesses, HostProgramRoles,
    HostWithdrawal, INTERACTIVE_WINDOW_STATION, InstanceProcess, InstanceProcessEnd,
    InstanceProcessProblem, InstanceProcessRead, InstanceProcessRoles, PlacementHazard, ProcessEnd,
    ProcessSnapshotEntry, ProcessStart, StartError, StartedProcess, SystemDesktop,
    end_instance_process, landing_desktop, place_host_program, placement_hazard,
    placement_mismatch, read_host_placement, read_instance_processes, target_desktop,
    withdraw_host_program, withdrawal_desktop,
};
pub use device_serial::{DeviceSerial, handset_label};
pub use device_state::*;
pub use discovery::*;
pub use emulator::*;
pub use error::*;
pub use frame_memory::*;
pub use input::*;
pub use link_watch::*;
pub use maatouch::*;
pub use minitouch::*;
pub use mumu::{
    MumuInstallSource, MumuInstanceImages, mumu_installation_root, mumu_instance_images,
};
pub use mumu_host::{
    end_mumu_instance_process, place_mumu_host, read_mumu_host_placement,
    read_mumu_instance_processes, withdraw_mumu_host,
};
pub use mumu_manager::{
    BoundedMumuManagerReads, DeviceProcessPresence, DiscoveredMumuInstance, EmulatorControlFailure,
    EmulatorControlOutcome, EmulatorControlResult, InstanceState, MAX_MUMU_INSTANCE_NAME_BYTES,
    MUMU_CAPABILITY_PROVIDER_ID, MUMU_MANAGER_COMMAND_TIMEOUT, MUMU_MANAGER_CONTROL_TIMEOUT,
    MUMU_MANAGER_MINIMUM_VERSION, MUMU_MANAGER_PROCESS_LIST_INTERVAL,
    MUMU_MANAGER_PROCESS_LIST_TIMEOUT, MUMU_MANAGER_STATE_WAIT_START, MUMU_MANAGER_STATE_WAIT_STOP,
    MumuApplicationState, MumuDiscoveryReport, MumuEmulatorCapabilityBackend,
    MumuInstallationDiscovery, MumuManagerReads, MumuManagerSource, MumuManagerVersion,
    ResolvedMumuManager, SystemMumuManagerReads, application_state_read_problem, control_instance,
    discover_mumu_installation, discover_mumu_instances, mumu_capability_profile, mumu_state_wait,
    parse_application_state, query_instances, query_version, read_application_state,
    read_instance_state, resolve_mumu_manager, resolve_mumu_manager_with,
};
pub use nemu_diagnostic::*;
pub use process_tree::{
    NamedProcessTree, PROCESS_TREE_CONFIRM_BOUND, ProcessTree, ProcessTreeChannel,
    ProcessTreeChannelIo, ProcessTreeChannelPipes, ProcessTreeChannelRead, ProcessTreeChannelWrite,
    ProcessTreeCleanup, ProcessTreeEnd, ProcessTreeOutput, ProcessTreeReceived, ProcessTreeRequest,
    ProcessTreeRun, ProcessTreeStart, ProcessTreeStartError, ProcessTreeStartFailure,
    ProcessTreeStartStep, ProcessTreeStdio, ProcessTreeSystem, ProcessTreeSystemError,
    StartedProcessTree, SystemProcessTree, run_process_tree,
};
pub use replay::*;
pub use touch::*;
pub use vendor_stdio::{
    VendorOutputStart, open_vendor_output_sink, take_vendor_output_warnings,
    vendor_stdio_session_diagnostic,
};
pub use vendor_stdio_facts::*;
