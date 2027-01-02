// SPDX-License-Identifier: AGPL-3.0-only

//! What the adb gate (`apps/adb-gate`; `contracts/runtime-config.md`, "The adb gate") and the
//! programs that keep it running share, since 0.12.196.
//!
//! - `pipe`: the control channel, a named pipe the current user alone can open, one for each port a
//!   gate stands on. Whoever holds its name is the gate of that port, so there is never a second one.
//! - `words`: what is said over it, a line of JSON each way; `asked`: a gate as the Runtime's host asks
//!   the one it keeps. These two and the codes are on every platform, since the host is.
//! - `start`: what a gate of an installation is started with, and its start; and which adb an
//!   installation has, by which the gate tells another one's. `wmi`: the start where the job of whoever
//!   starts it lets no process leave it.
//! - `keep`: whether the gate that stands is the installation's, and what is done where it is not. The
//!   watchdog's tick and the Runtime both go by it.
//!
//! **Nothing here does anything while the adb server is on adb's own port**, the default of
//! `adb_gate.server_port`: there is no gate then, none is asked for and none is started.

mod asked;
pub mod codes;
#[cfg(all(test, windows))]
mod gate_adb_gate_keep;
#[cfg(windows)]
mod keep;
#[cfg(windows)]
mod owner;
#[cfg(windows)]
mod pipe;
#[cfg(windows)]
mod start;
#[cfg(windows)]
mod wmi;
mod words;

pub use actingcommand_runtime_config::adb_gate::{AllowedProgram, Mode, Rules, is_adb};
pub use asked::{DeviceQueries, HeldLoan, KeptGate};
pub use codes::{AdbGateCode, AdbGateRefusal, AdbGateTrouble};
#[cfg(windows)]
pub use keep::{
    Gates, InstalledGate, InstalledGates, Kept, RulesFor, keep, keep_with, look,
    stands_until_it_ends,
};
#[cfg(windows)]
pub use pipe::{Channel, Line, Unanswered};
#[cfg(windows)]
pub use start::{GateStart, LOG_FILE, installation_by_place, listed_adb};
pub use words::{
    Answer, Ask, AskedDevice, Closed, ClosedProgram, ClosedServer, Counted, Counts,
    DeviceOwnership, LeftServer, Loan, News, Place, ProtectedServer, Refused, Status, Trouble,
};
