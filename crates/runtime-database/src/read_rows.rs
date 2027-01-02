// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R4 (`contracts/ledger-observer.md` §15, `start_read_log_path`): which of the ledger's
//! rows were read through this database, one bit for each sequence, for a rehearsal that has to show
//! that a Runtime reads none of the records that are to go. Nothing is kept until somebody asks for
//! it, and then only in memory: who asked writes it out.

use super::*;
use std::sync::PoisonError;

/// The bit of sequence `n` is bit `(n - 1) % 8`, the lowest first, of byte `(n - 1) / 8`, as the bits of
/// a reclaim plan are.
pub(crate) type ReadRows = Mutex<Vec<u8>>;

impl RuntimeDatabase {
    /// From here on the rows read through this database are kept; asked again, it goes on.
    pub fn keep_read_rows(&self) {
        let _ = self.read_rows.get_or_init(ReadRows::default);
    }

    /// The row at `sequence` was read by a reader that needs it; nothing when nobody asked for it.
    pub fn note_read_row(&self, sequence: u64) {
        let Some(read_rows) = self.read_rows.get() else {
            return;
        };
        let Some(at) = sequence.checked_sub(1) else {
            return;
        };
        let Ok(byte) = usize::try_from(at / 8) else {
            return;
        };
        let mut bits = read_rows.lock().unwrap_or_else(PoisonError::into_inner);
        if bits.len() <= byte {
            bits.resize(byte + 1, 0);
        }
        bits[byte] |= 1 << (at % 8);
    }

    /// The rows read since [`Self::keep_read_rows`]; `None` when nobody asked for it.
    pub fn read_rows(&self) -> Option<Vec<u8>> {
        let read_rows = self.read_rows.get()?;
        Some(
            read_rows
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        )
    }
}
