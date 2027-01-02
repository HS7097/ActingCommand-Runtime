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
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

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

/// Since 0.12.205: how many bytes the check of each table reads is known, about, from a few pages of
/// each tree: of a file with a long table and its index, a table of one large row and a small one.
#[test]
fn gate_the_bytes_a_tables_check_reads_are_known_about_without_reading_the_tables() {
    let operation = DatabaseLocation::VerifyExistingDatabase.location();
    let directory = tempfile::tempdir().expect("a directory");
    let connection = Connection::open(directory.path().join("fixture.sqlite")).expect("a file");
    connection
        .execute_batch(
            "CREATE TABLE long (v INTEGER PRIMARY KEY, data TEXT NOT NULL);
             CREATE INDEX long_data ON long (data);
             INSERT INTO long (data) WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 40000) SELECT hex(randomblob(50)) FROM n;
             CREATE TABLE one_row (data BLOB NOT NULL);
             INSERT INTO one_row (data) VALUES (zeroblob(1048576));
             CREATE TABLE small (v INTEGER);
             CREATE TABLE dropped (data BLOB NOT NULL);
             INSERT INTO dropped (data) VALUES (zeroblob(4194304));
             DROP TABLE dropped;",
        )
        .expect("the fixture's tables");
    let number = |sql: &str| -> u64 {
        connection
            .query_row(sql, [], |row| row.get::<_, i64>(0))
            .map(|number| u64::try_from(number).expect("a count"))
            .expect("the file's state")
    };
    // The pages of a tree, counted one by one, which is what the estimate does without.
    let pages = |tree: &str, overflow: bool| {
        let kind = if overflow { "=" } else { "<>" };
        number(&format!(
            "SELECT COUNT(*) FROM dbstat WHERE name = '{tree}' AND pagetype {kind} 'overflow'"
        ))
    };
    let page_bytes = number("PRAGMA page_size");
    let exact = |table: &str, index: u64| {
        (2 * pages(table, false) + pages(table, true) + index) * page_bytes
    };
    let long = exact("long", pages("long_data", false));
    let one_row = exact("one_row", 0);
    assert!(
        long > 8 * 1_048_576 && one_row > 1_048_576,
        "{long} {one_row}"
    );

    let steps = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&steps);
    connection
        .progress_handler(
            1,
            Some(move || {
                counted.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )
        .expect("count SQLite's steps");
    let bytes = RuntimeDatabase::table_check_bytes(&connection, operation).expect("the estimate");
    // A row of `dbstat`, which is a page, takes four steps or more; the long table's two trees alone
    // are most of the file.
    let steps = steps.load(Ordering::Relaxed);
    assert!(
        steps < 2 * number("PRAGMA page_count"),
        "{steps} steps read no whole tree"
    );
    assert_eq!(
        bytes.keys().map(String::as_str).collect::<Vec<_>>(),
        ["long", "one_row", "small", SCHEMA_TABLE]
    );
    for (table, exact) in [("long", long), ("one_row", one_row)] {
        let about = bytes[table];
        assert!(
            (exact / 2..=exact * 2).contains(&about),
            "{table}: {about} for {exact}"
        );
    }
    assert!(bytes["small"] <= 4 * page_bytes, "{bytes:?}");
}

/// Since 0.12.205: the log's file says when the log has started again from its beginning, and only
/// then.
#[test]
fn gate_the_logs_generation_changes_when_the_log_starts_again_and_not_before() {
    let operation = DatabaseLocation::VerifyExistingDatabase.location();
    let root = tempfile::tempdir().expect("a root");
    fs::write(root.path().join(INTEGRITY_KEY_FILE), [1; 32]).expect("a fixture key");
    let writer = Connection::open(root.path().join(DATABASE_FILE)).expect("a file");
    writer
        .execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;")
        .expect("a file with a log");
    let database = RuntimeDatabase::open_existing(root.path(), false).expect("the database");
    let generation = || database.wal_generation(operation).expect("the log's file");
    let commit = |sql: &str| writer.execute_batch(sql).expect("a commit");
    let copy = || {
        let checkpointer = database.wal_checkpointer(operation).expect("a connection");
        let copy = checkpointer
            .copy(operation)
            .expect("a copy")
            .expect("whole");
        assert_eq!(copy.copied_frames(), copy.wal_frames(), "nobody holds it");
    };

    commit("CREATE TABLE fixture (v INTEGER);");
    let first = generation();
    assert!(first.is_some(), "the first commit wrote the header");
    commit("INSERT INTO fixture (v) VALUES (1);");
    copy();
    assert_eq!(generation(), first, "copied, it has not started again yet");
    commit("INSERT INTO fixture (v) VALUES (2);");
    let second = generation();
    assert_ne!(
        second, first,
        "the commit after a whole copy starts it again"
    );
    commit("INSERT INTO fixture (v) VALUES (3);");
    assert_eq!(generation(), second);
}
