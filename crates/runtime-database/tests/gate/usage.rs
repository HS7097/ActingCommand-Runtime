// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.205 (`contracts/runtime-database.md`, "How large the file is"): how large the database
//! is, read while it is in use. SQLite's own counter of the pages a connection read says what one
//! reading costs: a handful, the same for a file of ten rows and for one of thousands of pages, with
//! its free pages too.

use actingcommand_contract::outcome::Location;
use actingcommand_runtime_database::{
    DATABASE_FILE, DatabaseFileUsage, DatabaseLocation, RuntimeDatabase, RuntimeDatabaseError,
};
use rusqlite::{Connection, ffi};
use std::fs;
use std::path::Path;

const OPERATION: Location = DatabaseLocation::ReadBackupPageCount.location();
/// What one reading may take from the files: the first page, and what the schema needs.
const MOST_PAGES_READ: i32 = 4;

/// The pages `connection` has read from the files since it was opened (its page cache's misses).
fn pages_read(connection: &Connection) -> i32 {
    let (mut current, mut highest) = (0, 0);
    // SAFETY: the connection is borrowed for the whole call, which only reads its counters.
    let answer = unsafe {
        ffi::sqlite3_db_status(
            connection.handle(),
            ffi::SQLITE_DBSTATUS_CACHE_MISS,
            &mut current,
            &mut highest,
            0,
        )
    };
    assert_eq!(answer, ffi::SQLITE_OK);
    current
}

/// The database's size, read on a fresh connection that read no more than [`MOST_PAGES_READ`] for it.
fn measured(database: &RuntimeDatabase) -> DatabaseFileUsage {
    let connection = database
        .read_snapshot_connection(OPERATION)
        .expect("a read-only connection");
    let usage = database
        .file_usage_on(&connection, OPERATION)
        .expect("the database's size");
    let read = pages_read(&connection);
    assert!(
        (1..=MOST_PAGES_READ).contains(&read),
        "{read} pages read of {usage:?}"
    );
    assert_eq!(
        database.file_usage(OPERATION).expect("the same again"),
        usage,
        "the reading on a connection of its own"
    );
    usage
}

fn execute(database: &RuntimeDatabase, sql: &str) {
    database
        .connection(OPERATION)
        .expect("the shared connection")
        .execute_batch(sql)
        .expect("the fixture's rows");
}

fn length(root: &Path, file: &str) -> u64 {
    fs::metadata(root.join(file))
        .expect("the file's length")
        .len()
}

#[test]
fn gate_the_databases_size_is_read_from_its_first_page_however_large_it_is() {
    let directory = tempfile::tempdir().expect("a directory");
    let root = directory.path().join("state");
    let database = RuntimeDatabase::open_with_initializer(
        &root,
        b"neutral-fixture-seed",
        |_: &Path| Ok::<(), RuntimeDatabaseError>(()),
        |connection: &Connection| {
            connection
                .execute_batch("CREATE TABLE rows (id INTEGER PRIMARY KEY, data BLOB NOT NULL);")
                .expect("the fixture's table");
            Ok(())
        },
    )
    .expect("a database");

    execute(
        &database,
        "INSERT INTO rows (data) VALUES (zeroblob(4000)), (zeroblob(4000));",
    );
    let small = measured(&database);
    assert!(small.page_count < 16, "{small:?}");
    assert_eq!(small.free_page_count, 0);

    execute(
        &database,
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 4000)
         INSERT INTO rows (data) SELECT zeroblob(4000) FROM n;",
    );
    let large = measured(&database);
    assert!(large.page_count > 4_000, "{large:?}");
    assert_eq!(large.free_page_count, 0);
    assert_eq!(large.main_file_bytes, length(&root, DATABASE_FILE));
    assert_eq!(
        large.wal_file_bytes,
        length(&root, &format!("{DATABASE_FILE}-wal"))
    );

    // The pages the deleted rows leave stay in the file, and are its free ones.
    execute(&database, "DELETE FROM rows WHERE id > 2;");
    let emptied = measured(&database);
    assert_eq!(emptied.page_count, large.page_count);
    assert!(emptied.free_page_count > 3_900, "{emptied:?}");
    assert_eq!(
        emptied.free_page_bytes(),
        emptied.free_page_count * emptied.page_size_bytes
    );
}
