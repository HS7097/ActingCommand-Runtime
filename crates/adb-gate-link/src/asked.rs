// SPDX-License-Identifier: AGPL-3.0-only

//! The gate a Runtime keeps, as its host asks it (`crates/runtime-host/src/host/adb_gate.rs`): what the
//! gate goes by, how it stands, and what it did and refused. Starting one is `keep`'s.

use crate::words::{Answer, Ask, Trouble};

/// The gate of the Runtime's own installation; the program's is `InstalledGate` and a test passes its
/// own. Another installation's gate is none of it: whatever it is asked, that is the trouble
/// (`other_installation`), and nothing is told to it.
pub trait KeptGate: Send + Sync {
    /// Asks the gate and gives its answer, or why there is none, within seconds.
    fn ask(&self, ask: Ask) -> Result<Answer, Trouble>;
}
