// SPDX-License-Identifier: AGPL-3.0-only

//! How large the state database is while the Runtime runs (`contracts/runtime-database.md`, "How
//! large the file is").
//!
//! Nothing here reads the file through. The two files' lengths are the file system's own numbers, and
//! the page counts are two fields of the database's first page: SQLite keeps the number of pages and
//! the number of free ones there. What one reading takes from the disk is that page and the schema's,
//! which a connection reads before it answers `page_count`, however large the file is.

use super::*;

/// How large the state database is, as one read snapshot found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatabaseFileUsage {
    /// The length of the database file.
    pub main_file_bytes: u64,
    /// The length of the write-ahead log's file, 0 without one. It is the log's largest use since the
    /// database was opened, never cut back while a connection is open, and not what waits in it.
    pub wal_file_bytes: u64,
    pub page_size_bytes: u64,
    /// The pages of the database, those still in the log included.
    pub page_count: u64,
    /// The pages that hold nothing and are used again before the file grows.
    pub free_page_count: u64,
}

impl DatabaseFileUsage {
    /// What the free pages take of the file.
    pub const fn free_page_bytes(self) -> u64 {
        self.free_page_count.saturating_mul(self.page_size_bytes)
    }
}

impl RuntimeDatabase {
    /// How large the database is now, on a read-only connection of its own that is closed again
    /// ([`Self::read_snapshot_connection`]): it waits for no commit and no commit waits for it.
    pub fn file_usage(&self, operation: Location) -> RuntimeDatabaseResult<DatabaseFileUsage> {
        let connection = self.read_snapshot_connection(operation)?;
        self.file_usage_on(&connection, operation)
    }

    /// [`Self::file_usage`] on a caller's own connection to the file, in one read transaction. A
    /// length that cannot be read is `state_database_inspect_failed`, a failed statement
    /// `database_maintenance_sql_failed`, both of `operation`.
    pub fn file_usage_on(
        &self,
        connection: &Connection,
        operation: Location,
    ) -> RuntimeDatabaseResult<DatabaseFileUsage> {
        let sql = |error: rusqlite::Error| RuntimeDatabaseError::sql(operation, &error);
        let main_file_bytes = fs::metadata(&self.database_path)
            .map_err(|error| {
                RuntimeDatabaseError::io(
                    DatabaseCode::StateDatabaseInspectFailed.code(),
                    operation,
                    &error,
                )
            })?
            .len();
        let wal_file_bytes = self.wal_file_bytes(operation)?;
        // One snapshot, so that the three numbers are of one commit.
        let snapshot = connection.unchecked_transaction().map_err(sql)?;
        let header = |pragma: &str| -> RuntimeDatabaseResult<u64> {
            snapshot
                .pragma_query_value(None, pragma, |row| row.get::<_, u32>(0))
                .map(u64::from)
                .map_err(sql)
        };
        let page_size_bytes = header("page_size")?;
        let page_count = header("page_count")?;
        let free_page_count = header("freelist_count")?;
        Ok(DatabaseFileUsage {
            main_file_bytes,
            wal_file_bytes,
            page_size_bytes,
            page_count,
            free_page_count,
        })
    }
}
