// SPDX-License-Identifier: AGPL-3.0-only

//! What the adb gate (`apps/adb-gate`; `contracts/runtime-config.md`, "The adb gate") and the
//! programs that keep it running share, since 0.12.196.
//!
//! - `pipe`: the control channel, a named pipe the current user alone can open, one for each port a
//!   gate stands on. Whoever holds its name is the gate of that port, so there is never a second one.
//! - `words`: what is said over it, a line of JSON each way.
//! - `start`: what a gate of an installation is started with, and its start; and which adb an
//!   installation has, by which the gate tells another one's.
//! - `keep`: whether the gate that stands is the installation's, and what is done where it is not. The
//!   watchdog's tick and the Runtime both go by it.
//!
//! **Nothing here does anything while the adb server is on adb's own port**, the default of
//! `adb_gate.server_port`: there is no gate then, none is asked for and none is started.

#![cfg(windows)]

pub mod codes;
#[cfg(test)]
mod gate_adb_gate_keep;
mod keep;
mod owner;
mod pipe;
mod start;
mod words;

pub use codes::{AdbGateCode, AdbGateTrouble};
pub use keep::{Gates, InstalledGates, Kept, keep, keep_with, look, stands_until_it_ends};
pub use pipe::{Channel, Line, Unanswered};
pub use start::{GateStart, LOG_FILE, installation_by_place, listed_adb};
pub use words::{Answer, Ask, Closed, ClosedServer, Counted, Counts, Mode, Place, Status, Trouble};
