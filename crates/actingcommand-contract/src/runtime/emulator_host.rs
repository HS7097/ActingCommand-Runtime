// SPDX-License-Identifier: AGPL-3.0-only

//! Where the emulator host program runs (Workflow #511 HOSTDESK-1 and HOSTDESK-2, since 0.12.114;
//! `runtime-client` revision 18; `contracts/emulator-control.md`, "Where the emulator host
//! runs"): the status member `emulator_host`, one bounded read-only read of the desktops of the
//! Runtime's window station, made for the `Status` answer that carries it, beside the setting of
//! the desktop the host program's next start belongs on. The program, its emulators and its
//! services are the provider's to name; this shape names none of them.

use serde::{Deserialize, Serialize};

/// `RuntimeControlPlaneStatus.emulator_host`: one read of where the emulator host program runs,
/// the setting of where its next start belongs, and why the two differ. Absent where the provider
/// has no emulator host to read (no emulator bound by its vendor's discovery, or a platform
/// without desktops) and on a connection bound to `ui`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmulatorHostStatus {
    /// When the read ended, by the Runtime's clock.
    pub observed_at_unix_ms: u64,
    /// What the read found.
    pub placement: EmulatorHostPlacement,
    /// `emulator_host.next_start` in effect: the desktop the host program's next start belongs on.
    pub next_start: EmulatorHostTarget,
    /// `emulator_host.background_desktop` in effect: the desktop `background` names.
    pub background_desktop: String,
    /// Why what the read found differs from `next_start`; absent while it does not, or while the
    /// read cannot tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mismatch: Option<EmulatorHostMismatch>,
}

/// One read of where the emulator host program and its emulators run (HOSTDESK-2: the shape of
/// revision 18, changed in place before its first release).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmulatorHostPlacement {
    /// Where the host program runs.
    pub host: EmulatorHostPlace,
    /// One side per desktop that holds an emulator's window, in the order the window station
    /// lists its desktops, one side too. Empty while no emulator has a window, and when the read
    /// ended before the windows (`host` is then `unreadable` and says why).
    #[serde(default)]
    pub emulators: Vec<EmulatorHostSide>,
    /// Whether a service the emulators share runs twice.
    #[serde(default)]
    pub service_duplicated: bool,
    /// The desktop the Runtime itself runs on; absent when it could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_desktop: Option<String>,
}

/// Where the host program runs, by the strength of the evidence: `not_running` and `on_desktop`
/// are what the system answered; `unreadable` says the read could not tell, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EmulatorHostPlace {
    /// No process of the host program runs.
    NotRunning,
    /// Every top-level window of the host program is on this desktop of the window station.
    OnDesktop { desktop: String },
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

/// One desktop that holds an emulator's window, and the emulators whose windows are on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmulatorHostSide {
    pub desktop: String,
    /// The emulators' instance numbers as their vendor numbers them, ascending, each once.
    pub instance_indices: Vec<u16>,
    /// The emulators on this desktop whose instance number their command line does not give.
    pub unnumbered: u32,
}

/// Why a read could not tell where the host program runs (`EmulatorHostPlace::Unreadable`; the
/// vocabulary `host_placement_unreadable`, the value `placement_unreadable`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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

impl EmulatorHostUnreadable {
    /// The cause's word.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WindowStationUnreadable => "window_station_unreadable",
            Self::WindowStationNotInteractive => "window_station_not_interactive",
            Self::ProcessesUnlisted => "processes_unlisted",
            Self::DesktopsUnlisted => "desktops_unlisted",
            Self::DesktopUnopenable => "desktop_unopenable",
            Self::ProcessIdentityChanged => "process_identity_changed",
            Self::HostWithoutWindow => "host_without_window",
            Self::HostOnSeveralDesktops => "host_on_several_desktops",
            Self::ReadBoundExceeded => "read_bound_exceeded",
        }
    }
}

impl crate::outcome::VocabularyToken for EmulatorHostUnreadable {
    const VOCABULARY: &'static str = "host_placement_unreadable";

    fn token(self) -> &'static str {
        self.as_str()
    }
}

/// `emulator_host.next_start`: the desktop the host program's next start belongs on (Workflow
/// #511 HOSTDESK-2). Nothing moves a running host program by it; a start the Runtime makes of the
/// host program reads it then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmulatorHostTarget {
    /// The window station's default desktop, where the person works (the vendor's own way).
    #[default]
    Foreground,
    /// The desktop `emulator_host.background_desktop` names.
    Background,
}

impl EmulatorHostTarget {
    /// The setting's word.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Foreground => "foreground",
            Self::Background => "background",
        }
    }

    /// The setting of the word `token`; `None` for any other word.
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "foreground" => Some(Self::Foreground),
            "background" => Some(Self::Background),
            _ => None,
        }
    }
}

/// Why where the host program runs differs from the setting (`EmulatorHostStatus::mismatch`).
/// Neither holds an emulator start: a mismatch is a preference not met, not a danger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmulatorHostMismatch {
    /// The host program runs on another desktop than the one the setting names.
    HostOnOtherDesktop,
    /// The host program does not run or runs on the setting's desktop, while an emulator's window
    /// is on another desktop.
    EmulatorsOnOtherDesktop,
}
