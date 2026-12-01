// SPDX-License-Identifier: AGPL-3.0-only

//! Where the emulator host program runs (Workflow #511 HOSTDESK-1, since 0.12.113;
//! `runtime-client` revision 18; `contracts/emulator-control.md`, "Where the emulator host
//! runs"): the status member `emulator_host`, one bounded read-only read of the desktops of the
//! Runtime's window station, made for the `Status` answer that carries it. The program, its
//! emulators and its services are the provider's to name; this shape names none of them.

use serde::{Deserialize, Serialize};

/// `RuntimeControlPlaneStatus.emulator_host`: one read of where the emulator host program runs.
/// Absent where the provider has no emulator host to read (no emulator bound by its vendor's
/// discovery, or a platform without desktops) and on a connection bound to `ui`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmulatorHostStatus {
    /// When the read ended, by the Runtime's clock.
    pub observed_at_unix_ms: u64,
    pub placement: EmulatorHostPlacement,
}

/// What one read found, by the strength of its evidence: `not_running`, `on_desktop` and
/// `split` are what the system answered; `unreadable` says the read could not tell, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EmulatorHostPlacement {
    /// No process of the host program runs, and no emulator or service runs on two sides.
    NotRunning,
    /// Every top-level window of the host program is on this desktop of the window station.
    OnDesktop { desktop: String },
    /// The emulators' windows are on two desktops or more, or a service of the emulators runs
    /// twice: one side per desktop that holds an emulator's window, in the order the window
    /// station lists its desktops.
    Split {
        sides: Vec<EmulatorHostSide>,
        service_duplicated: bool,
    },
    /// The read could not tell where the host program runs.
    Unreadable {
        cause: EmulatorHostUnreadable,
        /// The desktop the cause concerns (`desktop_unopenable`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        desktop: Option<String>,
        /// The system's error number, when a system call failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        os_error: Option<u32>,
    },
}

/// One desktop of a split placement and the emulators whose windows are on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmulatorHostSide {
    pub desktop: String,
    /// The emulators' instance numbers as their vendor numbers them, ascending, each once.
    pub instance_indices: Vec<u16>,
    /// The emulators on this desktop whose instance number their command line does not give.
    pub unnumbered: u32,
}

/// Why a read could not tell (`EmulatorHostPlacement::Unreadable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmulatorHostUnreadable {
    /// The Runtime's own window station could not be named.
    WindowStationUnreadable,
    /// The Runtime's window station is not the interactive one (`WinSta0`), so its desktops
    /// are not the person's.
    WindowStationNotInteractive,
    /// The processes could not be listed.
    ProcessesUnlisted,
    /// The desktops of the window station could not be listed.
    DesktopsUnlisted,
    /// A desktop the window station lists could not be opened to read its windows.
    DesktopUnopenable,
    /// A process that owns a window the read counts is not the process of the listing any more:
    /// it ended, or its id now names another process (its creation time differs), or its
    /// creation time could not be read.
    ProcessIdentityChanged,
    /// The host program runs but has no top-level window on any desktop yet.
    HostWithoutWindow,
    /// The host program's windows are on two desktops or more.
    HostOnSeveralDesktops,
    /// The read did not end within its bound.
    ReadBoundExceeded,
}
