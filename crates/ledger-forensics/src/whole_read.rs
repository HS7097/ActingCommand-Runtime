// SPDX-License-Identifier: AGPL-3.0-only

//! #285 S2 (`contracts/runtime-database.md`, "A read of the whole file"): how much of a ledger the
//! commands that read it whole may read. `open`, `chain`, `tail`, `repairs`, `frames`, `signatures`
//! and `export` without `--performance` have SQLite check the whole state database file and then
//! keep every record in memory, with no limit of their own: on a large ledger one of them takes the
//! machine's memory and disk from the Runtime beside it. Over the limit they are refused before they
//! open anything, unless the person asks for the whole ledger by name.

use super::*;
use actingcommand_ledger::WHOLE_READ_LIMIT_BYTES;

/// How much of a ledger a command that reads it whole may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WholeLedgerRead {
    /// Refused before anything is read when the state database's files are longer than this many
    /// bytes together.
    UpTo(u64),
    /// Read however long it is: the person asked for it (`--whole-ledger`).
    Any,
}

impl Default for WholeLedgerRead {
    fn default() -> Self {
        Self::UpTo(WHOLE_READ_LIMIT_BYTES)
    }
}

impl WholeLedgerRead {
    /// Whether `state_root`'s ledger may be read whole. It looks at the files' lengths and opens
    /// nothing.
    pub(crate) fn admit(self, state_root: &Path) -> ForensicResult<()> {
        let Self::UpTo(limit_bytes) = self else {
            return Ok(());
        };
        GlobalLedger::admit_whole_read(state_root, limit_bytes).map_err(|error| {
            let sizes = error
                .outcome_values()
                .and_then(|_| error.detail().map(str::to_owned));
            let mut refused = map_ledger_error(error);
            if let Some(sizes) = sizes {
                refused.detail = format!(
                    "{sizes}; this command checks the whole database file and keeps every record \
                     in memory; events, views, facts and export --performance read a bounded part, \
                     and --whole-ledger reads the whole ledger all the same, taking the memory and \
                     the disk from a Runtime running on the same machine"
                );
            }
            refused
        })
    }
}
