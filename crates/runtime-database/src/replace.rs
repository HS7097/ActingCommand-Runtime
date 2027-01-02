// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R5 (`contracts/runtime-database.md`, "A database put in the place of another one"):
//! the files of a state database moved whole from one folder to another, by whoever holds the root and
//! has closed every connection to them. Nothing here opens a file to change what is in it but
//! [`merge_log`], and nothing is ever written over but a log that holds nothing.
//!
//! A database file is moved by its name alone, so it is in the one folder or in the other at any
//! moment, and never half in one. Its log and the log's index are only ever moved while the log holds
//! nothing: a file whose log went another way would be an older state of it.

use super::*;
use std::io::ErrorKind;

/// What SQLite calls the write-ahead log of a file and the log's index, after the file's own name.
const LOG: &str = "-wal";
const LOG_INDEX: &str = "-shm";
/// The file [`admit_moves`] tries the moves with.
const PROBE_FILE: &str = "runtime-state.move-probe";

/// Which files of a database a folder has. Whatever has the name counts, also what is no file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DatabaseFilesIn {
    /// The length of the database file.
    pub database_bytes: Option<u64>,
    /// The length of its write-ahead log.
    pub log_bytes: Option<u64>,
    /// Whether the log's index is there.
    pub log_index: bool,
}

impl DatabaseFilesIn {
    /// Those of `folder`; of one that is not there, none.
    pub fn of(folder: &Path, operation: Location) -> RuntimeDatabaseResult<Self> {
        let length = |suffix: &str| {
            let path = folder.join(format!("{DATABASE_FILE}{suffix}"));
            match fs::symlink_metadata(path) {
                Ok(metadata) => Ok(Some(metadata.len())),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
                Err(error) => Err(failed(operation, &error)),
            }
        };
        Ok(Self {
            database_bytes: length("")?,
            log_bytes: length(LOG)?,
            log_index: length(LOG_INDEX)?.is_some(),
        })
    }

    /// Whether the log holds nothing: it is not there, or empty.
    pub fn log_is_empty(self) -> bool {
        self.log_bytes.unwrap_or(0) == 0
    }
}

/// It in `name=bytes` words, for a person to read; `none` for a folder without any.
impl std::fmt::Display for DatabaseFilesIn {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut words = Vec::new();
        if let Some(bytes) = self.database_bytes {
            words.push(format!("{DATABASE_FILE}={bytes}"));
        }
        if let Some(bytes) = self.log_bytes {
            words.push(format!("{DATABASE_FILE}{LOG}={bytes}"));
        }
        if self.log_index {
            words.push(format!("{DATABASE_FILE}{LOG_INDEX}"));
        }
        if words.is_empty() {
            return formatter.write_str("none");
        }
        formatter.write_str(&words.join(" "))
    }
}

fn failed(operation: Location, error: &std::io::Error) -> RuntimeDatabaseError {
    RuntimeDatabaseError::io(
        DatabaseCode::DatabaseMaintenanceIoFailed.code(),
        operation,
        error,
    )
}

/// Moves the file `name`, and waits until both folders say so where the system lets one wait for that.
fn rename(
    (from, to): (&Path, &Path),
    name: &str,
    operation: Location,
) -> RuntimeDatabaseResult<()> {
    fs::rename(from.join(name), to.join(name)).map_err(|error| failed(operation, &error))?;
    sync_state_directory(to)?;
    sync_state_directory(from)
}

/// Moves the database file of the folder `from` into the folder `to`, which may not have one: no
/// database is written over. Its log stays where it is.
pub fn move_database_file(
    from: &Path,
    to: &Path,
    operation: Location,
) -> RuntimeDatabaseResult<()> {
    if DatabaseFilesIn::of(to, operation)?.database_bytes.is_some() {
        let there = std::io::Error::from(ErrorKind::AlreadyExists);
        return Err(failed(operation, &there));
    }
    rename((from, to), DATABASE_FILE, operation)
}

/// Moves the log and the log's index of the folder `from`, where it has them, into the folder `to`, in
/// the place of those it has. A log that holds something, in either of them, is refused
/// (`maintenance_material_changed`).
pub fn move_empty_sidecars(
    from: &Path,
    to: &Path,
    operation: Location,
) -> RuntimeDatabaseResult<()> {
    let files = DatabaseFilesIn::of(from, operation)?;
    if !files.log_is_empty() || !DatabaseFilesIn::of(to, operation)?.log_is_empty() {
        return Err(failure(
            DatabaseCode::MaintenanceMaterialChanged.code(),
            operation,
        ));
    }
    for (there, suffix) in [
        (files.log_bytes.is_some(), LOG),
        (files.log_index, LOG_INDEX),
    ] {
        if there {
            rename((from, to), &format!("{DATABASE_FILE}{suffix}"), operation)?;
        }
    }
    Ok(())
}

/// Whether a file can be moved from each of `folders` to the next one, tried with an empty file that is
/// gone afterwards: they have to be on one volume, and this process may write in them. A database file
/// is moved only where this was found before.
pub fn admit_moves(folders: &[&Path], operation: Location) -> RuntimeDatabaseResult<()> {
    let Some((first, others)) = folders.split_first() else {
        return Ok(());
    };
    let mut at = first.join(PROBE_FILE);
    fs::write(&at, b"").map_err(|error| failed(operation, &error))?;
    let mut moved = Ok(());
    for folder in others {
        let next = folder.join(PROBE_FILE);
        if let Err(error) = fs::rename(&at, &next) {
            moved = Err(failed(operation, &error));
            break;
        }
        at = next;
    }
    let removed = fs::remove_file(&at).map_err(|error| failed(operation, &error));
    moved.and(removed)
}

/// Copies the write-ahead log of the state database in `root` into its file, once, and cuts the log to
/// nothing: what was committed and lay in the log alone is then in the file. Whether the log holds
/// nothing now; it is not tried again where it does.
pub fn merge_log(root: &Path, operation: Location) -> RuntimeDatabaseResult<bool> {
    let database = RuntimeDatabase::open_existing_for_start(root)?;
    let busy: i64 = database
        .connection(operation)?
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
        .map_err(|error| RuntimeDatabaseError::sql(operation, &error))?;
    drop(database);
    Ok(busy == 0 && DatabaseFilesIn::of(root, operation)?.log_is_empty())
}
