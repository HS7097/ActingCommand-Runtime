// SPDX-License-Identifier: AGPL-3.0-only

//! Where the emulator host program runs (Workflow #511 HOSTDESK-1 and HOSTDESK-2, since 0.12.114;
//! `runtime-client` revision 18; `contracts/emulator-control.md`, "Where the emulator host
//! runs"): the status member `emulator_host`, one bounded read-only read of the desktops of the
//! Runtime's window station, made for the `Status` answer that carries it, beside the setting of
//! the desktop the host program's next start belongs on. The program, its emulators and its
//! services are the provider's to name; this shape names none of them.
//!
//! FGBG-1 (`runtime-client` [18, 25]): the Runtime keeps its latest read in memory and answers a
//! connection bound to `ui` (or `via` the UI) with it; the other bound connections are read for.
//! Revision 25's member `pending_move` is answered only to a `Status` that asks it
//! (`RuntimeOperation::Status.with_pending_move`), on any channel; every other answer carries
//! revision 18's shape alone. A reader pinned to an earlier contract refuses a whole status that
//! carries a word or a member it does not know, so no enum or structure of revision 18's shape
//! below gains a word or a member until `min` has risen past the revision that adds it.

use serde::{Deserialize, Serialize};

/// `RuntimeControlPlaneStatus.emulator_host`: one read of where the emulator host program runs,
/// the setting of where its next start belongs, and why the two differ. Absent where the provider
/// has no emulator host to read (no emulator bound by its vendor's discovery, or a platform
/// without desktops), on a connection bound to no channel, and on a connection bound to `ui` (or
/// `via` the UI) until the Runtime has made a read.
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
    /// FGBG-1 (`runtime-client` 25): the move of the host program the setting asks for, while the
    /// read finds it on another desktop (`mismatch` `host_on_other_desktop`); only in the answer
    /// to a `Status` that asked it (`with_pending_move`), and absent there otherwise and while the
    /// read cannot tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_move: Option<EmulatorHostPendingMove>,
}

/// FGBG-1 (`runtime-client` 25): `EmulatorHostStatus::pending_move`, what a move of the host
/// program to the setting's desktop waits for. It only shows: nothing holds, stops or places for
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmulatorHostPendingMove {
    /// The setting the move is for (`emulator_host.next_start` in effect).
    pub to: EmulatorHostTarget,
    /// The applications whose emulator's window the read found, by alias, each with what holds
    /// it now.
    pub running: Vec<EmulatorHostRunning>,
    /// The emulator windows the read found that are no application's emulator: an instance
    /// number no application is bound to by its vendor's discovery, or none at all.
    pub unmanaged: u32,
    /// How far the move is. This slice answers `waiting` alone; the vocabulary grows with the
    /// slice that moves the host program.
    pub phase: EmulatorHostMovePhase,
}

/// FGBG-1: one application whose emulator the read found running, and what holds it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmulatorHostRunning {
    pub alias: String,
    pub held_by: EmulatorHostHeldBy,
}

/// FGBG-1: what holds an application whose emulator runs, the first of these that applies, in
/// this order (a closed vocabulary; `contracts/emulator-control.md`, "Where the emulator host
/// runs", gives each word's sources).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmulatorHostHeldBy {
    /// A person's or an agent's pause: the application's own `stand` pause, the global pause, or
    /// a person's wait.
    Person,
    /// A tool's hold: the application's own `quiet_or_lift` pause.
    Tool,
    /// An operator's, the Lab's or a client's claim that holds or waits for the key, which ends
    /// when its holder lets go.
    Operator,
    /// `instance.<instance id>.start_emulator` is off in effect.
    NotAutostarted,
    /// Work of the Runtime's own, or a run, that holds or waits for the key and ends by itself.
    Run,
    /// Nothing: the Runtime could stop the emulator itself.
    #[serde(rename = "none")]
    Free,
}

impl EmulatorHostHeldBy {
    /// The word.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Tool => "tool",
            Self::Operator => "operator",
            Self::NotAutostarted => "not_autostarted",
            Self::Run => "run",
            Self::Free => "none",
        }
    }
}

/// FGBG-1: how far a pending move is (`EmulatorHostPendingMove::phase`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmulatorHostMovePhase {
    /// Nothing is done for the move yet: it only shows.
    Waiting,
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
/// #511 HOSTDESK-2). Workflow #511 HOSTDESK-3: a decision to start an emulator places the host
/// program there when it may (started there when it does not run, replaced back to back while no
/// emulator runs), and never holds the start for it.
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

/// Workflow #511 HOSTDESK-3: the step at which the Runtime's placement of the emulator host
/// program on the setting's desktop failed (the vocabulary `host_placement_failure`, the value
/// `placement_failure` of `emulator_host_placement_failed`). Every failure leaves the emulator
/// start that asked for the placement to go on as before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EmulatorHostPlacementFailure {
    /// The host program's executable is not at its place in the vendor's installation: nothing
    /// was ended or started.
    ExecutableMissing,
    /// The target desktop could not be opened or created: nothing was ended or started.
    DesktopUnopenable,
    /// The command line of the host program to replace could not be read: nothing was ended.
    CommandLineUnreadable,
    /// The process id of the host program to replace names no process created when the read found
    /// it (it ended, or the id names another process): nothing was ended.
    HostIdentityChanged,
    /// The host program to replace could not be ended: nothing was started.
    EndFailed,
    /// The host program to replace was ended but did not exit within the bound: nothing was
    /// started.
    ExitTimedOut,
    /// The new host program could not be started.
    StartFailed,
    /// The host program the Runtime started ended before it was seen on the target desktop.
    HostExited,
    /// Another host program than the one the Runtime started runs beside it, or instead of it.
    OtherHostRunning,
    /// Within the bound, the host program the Runtime started was not seen with its windows on
    /// the target desktop.
    NotSeenOnTarget,
    /// Workflow #511 HOSTDESK-4 (since 0.12.116; fix round 2): the vendor's command line refused a
    /// Start's launch, and the rule of the withdrawal found the host program alone on a desktop
    /// other than the default one with nothing running beside it: it was ended (by its id and
    /// creation time, whoever started it) with its own helpers, and the launch was dispatched once
    /// more, so that the vendor's command line brings the host program up its own way; or the
    /// system did not let it end, and nothing more was dispatched.
    NotTakingCommands,
}

impl EmulatorHostPlacementFailure {
    /// The failure's word.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ExecutableMissing => "executable_missing",
            Self::DesktopUnopenable => "desktop_unopenable",
            Self::CommandLineUnreadable => "command_line_unreadable",
            Self::HostIdentityChanged => "host_identity_changed",
            Self::EndFailed => "end_failed",
            Self::ExitTimedOut => "exit_timed_out",
            Self::StartFailed => "start_failed",
            Self::HostExited => "host_exited",
            Self::OtherHostRunning => "other_host_running",
            Self::NotSeenOnTarget => "not_seen_on_target",
            Self::NotTakingCommands => "not_taking_commands",
        }
    }
}

impl crate::outcome::VocabularyToken for EmulatorHostPlacementFailure {
    const VOCABULARY: &'static str = "host_placement_failure";

    fn token(self) -> &'static str {
        self.as_str()
    }
}

/// Workflow #511 HOSTDESK-HELD: what held a placement of the emulator host program that was due
/// (the vocabulary `host_placement_hold`, the value `placement_hold` of
/// `emulator_host_placement_held`). Where the host program runs called for a start, a replacement
/// or an end, and the process table did not give the strong evidence one acts on, so nothing was
/// done. Every hold leaves the emulator start that asked for the placement to go on as before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EmulatorHostPlacementHold {
    /// An emulator's process runs, or an emulator's window shows: held at once, with no wait.
    EmulatorRunning,
    /// Only a busy process ran (a virtual machine of an emulator or a run of the vendor's command
    /// line), and still did when a third of the placement's bound had passed since it began: the
    /// placement waited for it until then (fix round 1). While an updater runs or within the
    /// spacing a busy process holds nothing: the placement does not wait and is answered as
    /// without it.
    BusyProcess,
    /// A service the emulators share runs twice.
    ServiceTwice,
    /// The host program to replace or end cannot be told apart: more than one runs, or the
    /// creation time of the one that runs could not be read.
    HostAmbiguous,
    /// The processes changed under the placement: the listing found a host program the read did
    /// not, or (fix round 1) none where the read found one, or a fresh listing just before
    /// anything was ended or started found an emulator, a busy process or, before a start, a host
    /// program.
    ChangedMeanwhile,
}

impl EmulatorHostPlacementHold {
    /// The hold's word.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmulatorRunning => "emulator_running",
            Self::BusyProcess => "busy_process",
            Self::ServiceTwice => "service_twice",
            Self::HostAmbiguous => "host_ambiguous",
            Self::ChangedMeanwhile => "changed_meanwhile",
        }
    }
}

impl crate::outcome::VocabularyToken for EmulatorHostPlacementHold {
    const VOCABULARY: &'static str = "host_placement_hold";

    fn token(self) -> &'static str {
        self.as_str()
    }
}
