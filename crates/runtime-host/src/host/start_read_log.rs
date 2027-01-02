// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R4 (since 0.12.206; `contracts/ledger-observer.md` §15,
//! `ledger_observer.start_read_log_path`): which ledger records this Runtime read, for the rehearsal of a
//! reclaim alone. Its start and its close are to read none of what a plan lets go, and
//! `ledger-maintenance reclaim-build` holds this file against the records that are gone.
//!
//! - **What counts** is every record a reader authenticated because something asked for it, from before
//!   the ledger opens on; the background check reads every record there is and does not count, and a
//!   record whose hash alone was looked at to check the one after it does not either.
//! - **The file** has one bit for each sequence, as `plan.bits` of a plan does, without a word around it.
//!   It is written whole beside its name and then put in its place: at the end of the start, before a
//!   client can find the Runtime, and again at the end of the close, with what was read in between.
//! - **Without the key** nothing is kept and nothing written. With it a file that cannot be written
//!   fails the start, and is the close's failure: a rehearsal without its log has shown nothing.

use super::*;
use actingcommand_contract::outcome::IoOp;
use actingcommand_runtime_database::RuntimeDatabase;

/// The log of one Runtime, from before its ledger opened.
pub(super) struct StartReadLog {
    database: Arc<RuntimeDatabase>,
    path: PathBuf,
}

impl StartReadLog {
    /// Keeps from here on what is read through `database`, when the configuration names a file for it.
    pub(super) fn begin(database: &Arc<RuntimeDatabase>, path: Option<&Path>) -> Option<Self> {
        let path = path?.to_path_buf();
        database.keep_read_rows();
        Some(Self {
            database: Arc::clone(database),
            path,
        })
    }

    /// Writes what was read until now.
    pub(super) fn write(&self) -> RuntimeHostResult<()> {
        let Some(read) = self.database.read_rows() else {
            return Ok(());
        };
        let failed = |io_op: IoOp| {
            move |error: std::io::Error| {
                RuntimeHostError::fatal(
                    HostCode::LedgerStartReadsWriteFailed,
                    HostLocation::WriteLedgerStartReads,
                    RuntimeErrorCode::RuntimeHalted,
                )
                .with_caused_by(Outcome::from_io_error(&error, io_op))
            }
        };
        let mut partial = self.path.clone().into_os_string();
        partial.push(".part");
        let partial = PathBuf::from(partial);
        fs::File::create(&partial)
            .and_then(|mut file| file.write_all(&read).and_then(|()| file.sync_all()))
            .map_err(failed(IoOp::Write))?;
        fs::rename(&partial, &self.path).map_err(failed(IoOp::Rename))
    }
}
