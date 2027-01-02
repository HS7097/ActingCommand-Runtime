// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R4 (`contracts/runtime-database.md`, "A database written anew"): a state database
//! written into a folder of its own beside the one it is made from, which nobody changes meanwhile,
//! and that database opened to be compared. The integrity key stays where it is: the new file is read
//! with the key of the one it was made from, and no copy of the key is made.
//!
//! The new file is worth nothing until its last row is in it, so it is filled without a journal and
//! without waiting for the disk, and only [`DatabaseRebuild::finish`] makes it a database that can be
//! used: in write-ahead log mode, and whole on the disk. Whoever fills it says when it is.

use super::*;

/// The page sizes SQLite has.
const PAGE_BYTES: std::ops::RangeInclusive<i64> = 512..=65_536;
/// What `PRAGMA auto_vacuum` answers for a file whose free pages can be given back a few at a time.
const INCREMENTAL: i64 = 2;

/// What a new file is filled with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebuildSettings {
    /// Where SQLite puts what it cannot sort in memory as it builds the indexes: a folder that is
    /// there.
    pub temp_dir: PathBuf,
    /// How many bytes of the new file SQLite holds in memory at most; it sorts as many at a time, but
    /// never more than 512 MiB.
    pub cache_bytes: u64,
    /// How many threads help the one that sorts, 0 to 8: what is sorted comes out the same. Each of them
    /// holds as much as one sorting does.
    pub sort_threads: u32,
}

/// A new database file being filled by the one connection it has.
pub struct DatabaseRebuild {
    connection: Connection,
    path: PathBuf,
    _temp_directory: TempDirectory,
}

impl DatabaseRebuild {
    /// Creates the file in `folder`, where none may be yet, with the page size of `source`, a
    /// connection to the database it is made from. It has no table, and its free pages can be given
    /// back a few at a time. Every failure is of `operation`.
    pub fn create(
        source: &Connection,
        folder: &Path,
        settings: &RebuildSettings,
        operation: Location,
    ) -> RuntimeDatabaseResult<Self> {
        let sql = |error: rusqlite::Error| RuntimeDatabaseError::sql(operation, &error);
        let page_bytes: i64 = source
            .pragma_query_value(None, "page_size", |row| row.get(0))
            .map_err(sql)?;
        if !PAGE_BYTES.contains(&page_bytes) {
            return Err(failure(
                DatabaseCode::StateDatabaseConfigFailed.code(),
                operation,
            ));
        }
        let path = folder.join(DATABASE_FILE);
        // A file that is there already is never written over.
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| {
                RuntimeDatabaseError::io(
                    DatabaseCode::StateDatabaseOpenFailed.code(),
                    operation,
                    &error,
                )
            })?;
        #[cfg(any(test, feature = "test-hooks"))]
        open_count::opened();
        let connection =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
                .map_err(sql)?;
        connection.busy_timeout(BUSY_TIMEOUT).map_err(sql)?;
        // The first two only take in a file without a page, so they come before everything else.
        connection
            .pragma_update(None, "page_size", page_bytes)
            .and_then(|()| connection.pragma_update(None, "auto_vacuum", "INCREMENTAL"))
            .and_then(|()| {
                connection.execute_batch("PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;")
            })
            .and_then(|()| connection.pragma_update(None, "foreign_keys", "OFF"))
            .and_then(|()| {
                // A negative number is one of KiB.
                let kib = i64::try_from(settings.cache_bytes / 1_024).unwrap_or(i64::MAX);
                connection.pragma_update(None, "cache_size", kib.saturating_neg())
            })
            .and_then(|()| {
                connection.execute_batch(&format!("PRAGMA threads = {}", settings.sort_threads))
            })
            .map_err(sql)?;
        let _temp_directory = TempDirectory::set(&connection, &settings.temp_dir, operation)?;
        Ok(Self {
            connection,
            path,
            _temp_directory,
        })
    }

    pub const fn connection(&self) -> &Connection {
        &self.connection
    }

    /// Makes the filled file one a Runtime can use: in write-ahead log mode, closed and whole on the
    /// disk. Returns its path.
    pub fn finish(self, operation: Location) -> RuntimeDatabaseResult<PathBuf> {
        let sql = |error: rusqlite::Error| RuntimeDatabaseError::sql(operation, &error);
        self.connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(sql)?;
        let journal: String = self
            .connection
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .map_err(sql)?;
        if journal != "wal" {
            return Err(failure(
                DatabaseCode::StateDatabaseJournalInvalid.code(),
                operation,
            ));
        }
        self.connection
            .close()
            .map_err(|(_, error)| RuntimeDatabaseError::sql(operation, &error))?;
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.path)
            .and_then(|file| file.sync_all())
            .map_err(|error| {
                RuntimeDatabaseError::io(
                    DatabaseCode::DatabaseMaintenanceIoFailed.code(),
                    operation,
                    &error,
                )
            })?;
        Ok(self.path)
    }
}

/// SQLite's folder for temporary files, which is the process's and not a connection's: set while a
/// file is filled and given back after it.
struct TempDirectory;

impl TempDirectory {
    fn set(
        connection: &Connection,
        folder: &Path,
        operation: Location,
    ) -> RuntimeDatabaseResult<Self> {
        let refused = || {
            failure(DatabaseCode::StateDatabaseConfigFailed.code(), operation)
                .with_detail("temp_store_directory".to_owned())
        };
        let folder = folder.to_str().ok_or_else(refused)?;
        connection
            .pragma_update(None, "temp_store_directory", folder)
            .map_err(|_| refused())?;
        Ok(Self)
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        // Where this fails nothing is lost: the folder is only where SQLite sorts.
        let _ = Connection::open_in_memory()
            .and_then(|connection| connection.pragma_update(None, "temp_store_directory", ""));
    }
}

impl RuntimeDatabase {
    /// The database [`DatabaseRebuild`] made from this one in `folder`, opened to be read, with this
    /// one's key. Nothing of it is checked here.
    pub fn open_rebuilt(
        &self,
        folder: &Path,
        operation: Location,
    ) -> RuntimeDatabaseResult<RuntimeDatabase> {
        Self::open_in(folder, self.integrity_key.clone(), operation)
    }

    /// Workflow #285 R5: the database in `folder`, opened to be read with the key of the state root
    /// `root`, which may have no database itself: it is the one a file is put in the place of, and its
    /// key stays where it is. Nothing of the file is checked here.
    pub fn open_with_key_of(
        root: &Path,
        folder: &Path,
        operation: Location,
    ) -> RuntimeDatabaseResult<RuntimeDatabase> {
        require_regular_directory(root)?;
        Self::open_in(folder, existing_integrity_key(root)?, operation)
    }

    fn open_in(
        folder: &Path,
        integrity_key: Box<[u8]>,
        operation: Location,
    ) -> RuntimeDatabaseResult<RuntimeDatabase> {
        require_regular_directory(folder)?;
        let database_path = folder.join(DATABASE_FILE);
        require_regular_file(&database_path)?;
        #[cfg(any(test, feature = "test-hooks"))]
        open_count::opened();
        let connection =
            Connection::open_with_flags(&database_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|error| RuntimeDatabaseError::sql(operation, &error))?;
        connection
            .busy_timeout(BUSY_TIMEOUT)
            .map_err(|error| RuntimeDatabaseError::sql(operation, &error))?;
        Ok(Self {
            root: folder.canonicalize().map_err(|error| {
                RuntimeDatabaseError::io(
                    SharedCode::StateRootInspectFailed.code(),
                    operation,
                    &error,
                )
            })?,
            database_path,
            connection: Mutex::new(connection),
            integrity_key,
            sync_relaxed: AtomicBool::new(false),
            connection_wait_peak_ns: AtomicU64::new(0),
            read_rows: OnceLock::new(),
        })
    }

    /// Whether the file behind `connection` is in write-ahead log mode, which every start asks for.
    pub fn keeps_a_log(
        connection: &Connection,
        operation: Location,
    ) -> RuntimeDatabaseResult<bool> {
        let journal: String = connection
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .map_err(|error| RuntimeDatabaseError::sql(operation, &error))?;
        Ok(journal == "wal")
    }

    /// Whether the free pages of the file behind `connection` can be given back a few at a time. Only
    /// as a file is created can it be made so; an older one stays as it was made.
    pub fn gives_pages_back(
        connection: &Connection,
        operation: Location,
    ) -> RuntimeDatabaseResult<bool> {
        let mode: i64 = connection
            .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
            .map_err(|error| RuntimeDatabaseError::sql(operation, &error))?;
        Ok(mode == INCREMENTAL)
    }
}
