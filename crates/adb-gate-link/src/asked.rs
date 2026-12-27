// SPDX-License-Identifier: AGPL-3.0-only

//! The gate a Runtime keeps, as its host asks it (`crates/runtime-host/src/host/adb_gate.rs`): what the
//! gate goes by, how it stands, what it did and refused, and (since 0.12.198) which device each external
//! step that runs lends its program. Starting one is `keep`'s.

use crate::words::{Answer, Ask, Loan, Trouble};

/// The gate of the Runtime's own installation; the program's is `InstalledGate` and a test passes its
/// own. Another installation's gate is none of it: whatever it is asked, that is the trouble
/// (`other_installation`), and nothing is told to it.
pub trait KeptGate: Send + Sync {
    /// Asks the gate and gives its answer, or why there is none, within seconds.
    fn ask(&self, ask: Ask) -> Result<Answer, Trouble>;
    /// Has the gate go by `loan` for as long as what is given is held, or says why it does not, within
    /// seconds.
    fn lend(&self, loan: &Loan) -> Result<Box<dyn HeldLoan>, Trouble>;
}

/// A loan the gate goes by. Dropped, or gone with the Runtime's process, the gate forgets it.
pub trait HeldLoan: Send {
    /// Whether the gate it was told to is still there; at once. Another gate knows nothing of it.
    fn stands(&mut self) -> bool;
}
