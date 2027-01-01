// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.200 (`contracts/runtime-database.md`, "One table at a time"): the file's tables are
//! checked one by one. The schema's own table comes first; damage in a table's rows is found with
//! that table alone, and damage in the list of the free pages with the schema's table alone.

use actingcommand_runtime_database::{
    DATABASE_FILE, DatabaseCode, DatabaseLocation, INTEGRITY_KEY_FILE, RuntimeDatabase,
    SCHEMA_TABLE,
};
use rusqlite::Connection;
use std::fs;
use std::path::Path;

const SOUND: &str = "it's sound";
const DAMAGED: &str = "damaged";
/// Where the file's first page holds the number of its free pages, four bytes, the highest first.
const FREE_PAGES_AT: std::ops::Range<usize> = 36..40;

/// The tables of the file that do not check, each with `state_database_corrupt`.
fn corrupt(path: &Path) -> Vec<String> {
    let operation = DatabaseLocation::VerifyExistingDatabase.location();
    let connection = Connection::open(path).expect("the file");
    let tables = RuntimeDatabase::tables(&connection, operation).expect("its tables");
    assert_eq!(tables, [SCHEMA_TABLE, SOUND, DAMAGED]);
    tables
        .into_iter()
        .filter(
            |table| match RuntimeDatabase::quick_check_table(&connection, table, operation) {
                Ok(()) => false,
                Err(error) => {
                    assert_eq!(error.code(), DatabaseCode::StateDatabaseCorrupt.code());
                    true
                }
            },
        )
        .collect()
}

#[test]
fn gate_a_table_check_finds_its_own_damage_and_the_schema_tables_that_of_the_free_pages() {
    let directory = tempfile::tempdir().expect("a directory");
    let path = directory.path().join("fixture.sqlite");
    Connection::open(&path)
        .expect("a file")
        .execute_batch(
            "CREATE TABLE \"it's sound\" (v INTEGER NOT NULL);
             INSERT INTO \"it's sound\" (v) VALUES (1);
             CREATE TABLE damaged (v INTEGER);
             INSERT INTO damaged (v) VALUES (NULL);
             CREATE TABLE dropped (data BLOB NOT NULL);
             INSERT INTO dropped (data) VALUES (zeroblob(65536));
             DROP TABLE dropped;",
        )
        .expect("a file with free pages");
    assert!(corrupt(&path).is_empty(), "sound as written");

    // The physical part of offline usage measures the free pages of this same small file.
    // An absent log is different from an empty one, and an unsafe entry is neither.
    for (wal, expected) in [("absent", None), ("empty", Some(0)), ("directory", None)] {
        let root = tempfile::tempdir().expect("an isolated copy");
        let main = root.path().join(DATABASE_FILE);
        let log = root.path().join(format!("{DATABASE_FILE}-wal"));
        let bytes = fs::copy(&path, &main).expect("the fixture's main file");
        fs::write(root.path().join(INTEGRITY_KEY_FILE), [1; 32]).expect("a fixture key");
        if wal == "empty" {
            fs::write(&log, []).expect("an empty WAL");
        } else if wal == "directory" {
            fs::create_dir(&log).expect("an unsafe WAL entry");
        }
        let result = RuntimeDatabase::open_existing_for_usage(root.path());
        if wal == "directory" {
            let error = result.err().expect("an unsafe WAL cannot be measured");
            assert_eq!(error.code(), DatabaseCode::MaintenancePathUnsafe.code());
        } else {
            let (_, usage) = result.expect("a file with free pages");
            assert_eq!(usage.wal_file_bytes, expected);
            assert_eq!(usage.main_file_bytes, bytes);
            assert_eq!(usage.logical_bytes, bytes);
            assert!(usage.freelist_count > 0);
            assert!(usage.non_freelist_bytes < usage.logical_bytes);
        }
    }

    // A NULL in a column its table now declares NOT NULL.
    Connection::open(&path)
        .expect("the file")
        .execute_batch(
            "PRAGMA writable_schema = ON;
             UPDATE sqlite_schema SET sql = 'CREATE TABLE damaged (v INTEGER NOT NULL)' WHERE name = 'damaged';
             PRAGMA writable_schema = OFF;",
        )
        .expect("damage the table");
    assert_eq!(corrupt(&path), [DAMAGED]);

    // One free page more than the list holds.
    let mut bytes = fs::read(&path).expect("the file's bytes");
    let free = <[u8; 4]>::try_from(&bytes[FREE_PAGES_AT]).expect("four bytes");
    let free = u32::from_be_bytes(free);
    assert!(free > 0, "the dropped table left free pages");
    bytes[FREE_PAGES_AT].copy_from_slice(&(free + 1).to_be_bytes());
    fs::write(&path, bytes).expect("damage the list");
    assert_eq!(corrupt(&path), [SCHEMA_TABLE, DAMAGED]);
}
