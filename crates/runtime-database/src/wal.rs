// SPDX-License-Identifier: AGPL-3.0-only

//! The write-ahead log's way back into the database file (`contracts/runtime-database.md`, "The
//! write-ahead log").
//!
//! SQLite copies the log back after a commit that leaves 1 000 pages or more in it: the committing
//! connection does the work. A long read snapshot keeps the log from being copied, and the first
//! commit after it then copies everything that waited, however much that is.
//! The Ledger's writer therefore turns that off on the shared connection
//! ([`RuntimeDatabase::set_commit_checkpoint`]) while a thread of its own copies the log on a
//! connection of its own ([`WalCheckpointer`]) with SQLite's passive checkpoint, which waits for no
//! reader and no writer and makes neither wait.
//!
//! What a commit guarantees does not change: it returns once its pages are in the log, synced at
//! the connection's level, and the copy back was never part of that.

use super::*;
use rusqlite::InterruptHandle;
use std::io::{ErrorKind, Read};

/// SQLite's own default (`SQLITE_DEFAULT_WAL_AUTOCHECKPOINT`), which every connection opens with.
const COMMIT_CHECKPOINT_PAGES: i64 = 1_000;
/// The header SQLite writes before each page in the log.
const FRAME_HEADER_BYTES: u64 = 24;
/// The header at the beginning of the log's file (SQLite's file format, "WAL File Format").
const WAL_HEADER_BYTES: usize = 32;

/// Whether a commit on the shared connection copies the write-ahead log back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitCheckpoint {
    /// SQLite's default, the level of every connection at its open: the commit that leaves 1 000
    /// pages or more in the log copies what no reader holds.
    Automatic,
    /// No commit copies anything; only while a [`WalCheckpointer`] does.
    Never,
}

/// What the log held after one passive copy: its pages in frames, and how many of them, from its
/// start, are in the database file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalCopy {
    wal_frames: u64,
    copied_frames: u64,
    frame_bytes: u64,
}

impl WalCopy {
    pub const fn wal_frames(self) -> u64 {
        self.wal_frames
    }

    /// Fewer than [`Self::wal_frames`] while a reader's snapshot holds the rest.
    pub const fn copied_frames(self) -> u64 {
        self.copied_frames
    }

    /// The length of the log in use. The log's file is never cut back while a connection is open,
    /// so the file's length is its largest use so far, not this.
    pub const fn wal_bytes(self) -> u64 {
        self.wal_frames.saturating_mul(self.frame_bytes)
    }
}

/// A connection of its own that copies the write-ahead log back into the database file and does
/// nothing else ([`RuntimeDatabase::wal_checkpointer`]).
pub struct WalCheckpointer {
    connection: Connection,
    frame_bytes: u64,
}

impl WalCheckpointer {
    /// One passive checkpoint: copies what no reader's snapshot holds, syncing the log before the
    /// copy and the database file after it. It waits for nobody and blocks no commit. `None`:
    /// another connection's checkpoint is under way, and this one copied nothing.
    pub fn copy(&self, operation: Location) -> RuntimeDatabaseResult<Option<WalCopy>> {
        let (busy, wal_frames, copied_frames) = self
            .connection
            .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|error| RuntimeDatabaseError::sql(operation, &error))?;
        if busy != 0 {
            return Ok(None);
        }
        // SQLite answers -1 for a database that has no log.
        let (Ok(wal_frames), Ok(copied_frames)) =
            (u64::try_from(wal_frames), u64::try_from(copied_frames))
        else {
            return Err(failure(
                DatabaseCode::StateDatabaseJournalInvalid.code(),
                operation,
            ));
        };
        Ok(Some(WalCopy {
            wal_frames,
            copied_frames,
            frame_bytes: self.frame_bytes,
        }))
    }

    /// Interrupts a copy in progress at its next page; what it copied is copied again later.
    pub fn interrupt_handle(&self) -> InterruptHandle {
        self.connection.get_interrupt_handle()
    }
}

impl RuntimeDatabase {
    /// A second read-write connection to the same file, for [`WalCheckpointer::copy`] alone. It
    /// syncs at `FULL`, so a copy syncs both files as a commit's own copy on the shared connection
    /// does. Every failure is returned (`database_maintenance_sql_failed`,
    /// `state_database_journal_invalid`); the shared connection is not touched.
    pub fn wal_checkpointer(&self, operation: Location) -> RuntimeDatabaseResult<WalCheckpointer> {
        let sql = |error: rusqlite::Error| RuntimeDatabaseError::sql(operation, &error);
        #[cfg(any(test, feature = "test-hooks"))]
        open_count::opened();
        let connection = Connection::open_with_flags(
            &self.database_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )
        .map_err(sql)?;
        connection.busy_timeout(BUSY_TIMEOUT).map_err(sql)?;
        // Reading the journal mode reads the database's first page, which opens the log: a
        // checkpoint on a connection that has read nothing does nothing.
        let journal: String = connection
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .map_err(sql)?;
        if journal != "wal" {
            return Err(failure(
                DatabaseCode::StateDatabaseJournalInvalid.code(),
                operation,
            ));
        }
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(sql)?;
        let page_bytes: u32 = connection
            .pragma_query_value(None, "page_size", |row| row.get(0))
            .map_err(sql)?;
        Ok(WalCheckpointer {
            connection,
            frame_bytes: u64::from(page_bytes).saturating_add(FRAME_HEADER_BYTES),
        })
    }

    /// Sets whether commits on the shared connection, behind the caller's `connection()` guard,
    /// copy the log back, and reads the level back. Every failure is
    /// `state_database_config_failed` of `operation`, with `sqlite=<extended code>` or
    /// `readback=<pages>` in its detail.
    pub fn set_commit_checkpoint(
        &self,
        connection: &Connection,
        checkpoint: CommitCheckpoint,
        operation: Location,
    ) -> RuntimeDatabaseResult<()> {
        let refused = |detail: String| {
            failure(DatabaseCode::StateDatabaseConfigFailed.code(), operation).with_detail(detail)
        };
        let pages = match checkpoint {
            CommitCheckpoint::Automatic => COMMIT_CHECKPOINT_PAGES,
            CommitCheckpoint::Never => 0,
        };
        // The statement sets the level and answers it.
        let observed: i64 = connection
            .query_row(&format!("PRAGMA wal_autocheckpoint = {pages}"), [], |row| {
                row.get(0)
            })
            .map_err(|error| {
                refused(error.sqlite_error().map_or_else(
                    || "sqlite=none".to_owned(),
                    |error| format!("sqlite={}", error.extended_code),
                ))
            })?;
        if observed != pages {
            return Err(refused(format!("readback={observed}")));
        }
        Ok(())
    }

    /// The length of the log's file, 0 without one: at least the log in use
    /// ([`WalCopy::wal_bytes`]), and more once the log has started again from its beginning.
    pub fn wal_file_bytes(&self, operation: Location) -> RuntimeDatabaseResult<u64> {
        match fs::metadata(self.wal_path()) {
            Ok(metadata) => Ok(metadata.len()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(0),
            Err(error) => Err(RuntimeDatabaseError::io(
                DatabaseCode::StateDatabaseInspectFailed.code(),
                operation,
                &error,
            )),
        }
    }

    /// Since 0.12.205: a number that is another one each time the log has started again from its
    /// beginning, by which two lengths of it can be told apart that are of one stretch or of two: the
    /// first salt in the header of its file, which SQLite changes at each such start. `None`: the
    /// file is missing or has no header yet, as before the first commit.
    pub fn wal_generation(&self, operation: Location) -> RuntimeDatabaseResult<Option<u32>> {
        let mut header = [0_u8; WAL_HEADER_BYTES];
        let read =
            fs::File::open(self.wal_path()).and_then(|mut file| file.read_exact(&mut header));
        match read {
            Ok(()) => Ok(Some(u32::from_be_bytes([
                header[16], header[17], header[18], header[19],
            ]))),
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::UnexpectedEof) =>
            {
                Ok(None)
            }
            Err(error) => Err(RuntimeDatabaseError::io(
                DatabaseCode::StateDatabaseInspectFailed.code(),
                operation,
                &error,
            )),
        }
    }

    fn wal_path(&self) -> PathBuf {
        let mut path = self.database_path.clone().into_os_string();
        path.push("-wal");
        path.into()
    }
}
