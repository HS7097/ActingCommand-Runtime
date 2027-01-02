// SPDX-License-Identifier: AGPL-3.0-only

//! The gate a Runtime keeps, as its host asks it (`crates/runtime-host/src/host/adb_gate.rs`): what the
//! gate goes by, how it stands, what it did and refused, and (since 0.12.198) which device each external
//! step that runs lends its program. Starting one is `keep`'s.

use crate::words::{Answer, Ask, AskedDevice, DeviceOwnership, Loan, Trouble};
use std::time::Instant;

/// The gate of the Runtime's own installation; the program's is `InstalledGate` and a test passes its
/// own. Another installation's gate is none of it: whatever it is asked, that is the trouble
/// (`other_installation`), and nothing is told to it.
pub trait KeptGate: Send + Sync {
    /// Asks the gate and gives its answer, or why there is none, within seconds.
    fn ask(&self, ask: Ask) -> Result<Answer, Trouble>;
    /// Has the gate go by `loan` for as long as what is given is held, or says why it does not, within
    /// seconds.
    fn lend(&self, loan: &Loan) -> Result<Box<dyn HeldLoan>, Trouble>;
    /// A dedicated line on which this gate asks the Runtime about one target at a time.
    fn device_queries(&self) -> Result<Box<dyn DeviceQueries>, Trouble>;
}

/// The Runtime's end of the device line. An error ends it; a new gate requires a new line too.
pub trait DeviceQueries: Send {
    /// The next target, or none if the line was idle until `until`.
    fn next(&mut self, until: Instant) -> Result<Option<AskedDevice>, Trouble>;
    /// Answers just the question `next` gave, without echoing its target.
    fn answer(&mut self, ownership: DeviceOwnership) -> Result<(), Trouble>;
}

/// A loan the gate goes by. Dropped, or gone with the Runtime's process, the gate forgets it.
pub trait HeldLoan: Send {
    /// Whether the gate it was told to is still there; at once. Another gate knows nothing of it.
    fn stands(&mut self) -> bool;
}
