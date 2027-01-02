// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R4 (`contracts/runtime-database.md`, "A new file gives its free pages back"): the
//! database of a new root can give the pages its deleted rows leave back a few at a time; one that was
//! there stays as it was made; and a database written anew has the same gift, no copy of the key and no
//! log until it is finished.

use actingcommand_contract::outcome::Location;
use actingcommand_runtime_database::{
    DATABASE_FILE, DatabaseLocation, DatabaseRebuild, INTEGRITY_KEY_FILE, RebuildSettings,
    RuntimeDatabase, RuntimeDatabaseError,
};
use rusqlite::Connection;
use std::fs;
use std::path::Path;

const OPERATION: Location = DatabaseLocation::OpenExistingDatabase.location();
const SEED: &[u8] = b"neutral-fixture-seed";
/// Where the file's first page holds the largest root page and the mode, four bytes each: both 0 in a
/// file that gives nothing back.
const LARGEST_ROOT_AT: std::ops::Range<usize> = 52..56;
const INCREMENTAL_AT: std::ops::Range<usize> = 64..68;

fn open(root: &Path) -> RuntimeDatabase {
    RuntimeDatabase::open_with_initializer(
        root,
        SEED,
        |_: &Path| Ok::<(), RuntimeDatabaseError>(()),
        |connection: &Connection| {
            connection
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS rows (id INTEGER PRIMARY KEY, data BLOB NOT NULL);",
                )
                .expect("the fixture's table");
            Ok(())
        },
    )
    .expect("a database")
}

fn number(connection: &Connection, pragma: &str) -> i64 {
    connection
        .query_row(&format!("PRAGMA {pragma}"), [], |row| row.get(0))
        .expect("the file's state")
}

fn gives_pages_back(database: &RuntimeDatabase) -> bool {
    let connection = database.connection(OPERATION).expect("the connection");
    RuntimeDatabase::gives_pages_back(&connection, OPERATION).expect("the file's mode")
}

#[test]
fn gate_a_new_roots_file_gives_its_free_pages_back_and_an_older_one_stays_as_it_was_made() {
    let directory = tempfile::tempdir().expect("a directory");
    let root = directory.path().join("new");
    let database = open(&root);
    assert!(gives_pages_back(&database));
    {
        let connection = database.connection(OPERATION).expect("the connection");
        connection
            .execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 64)
                 INSERT INTO rows (data) SELECT zeroblob(4000) FROM n;
                 DELETE FROM rows WHERE id > 1;",
            )
            .expect("rows, and the pages they leave");
        let (pages, free) = (
            number(&connection, "page_count"),
            number(&connection, "freelist_count"),
        );
        assert!(free >= 10, "{free} free of {pages}");
        // One step of the statement gives one page back.
        let mut statement = connection
            .prepare("PRAGMA incremental_vacuum(10)")
            .expect("the statement that gives ten back");
        let mut steps = statement.query([]).expect("give them back");
        while steps.next().expect("the next page").is_some() {}
        drop(steps);
        drop(statement);
        assert_eq!(number(&connection, "page_count"), pages - 10);
        assert_eq!(number(&connection, "freelist_count"), free - 10);
    }
    drop(database);
    // Opened again it is the same, as a start opens it too.
    assert!(gives_pages_back(&open(&root)));
    let started = RuntimeDatabase::open_existing_for_start(&root).expect("a start's open");
    assert!(gives_pages_back(&started));
    drop(started);

    // A root an earlier build made.
    let root = directory.path().join("older");
    fs::create_dir(&root).expect("the older root");
    fs::write(root.join(INTEGRITY_KEY_FILE), [1; 32]).expect("its key");
    Connection::open(root.join(DATABASE_FILE))
        .expect("its file")
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE rows (id INTEGER PRIMARY KEY, data BLOB NOT NULL);
             INSERT INTO rows (data) VALUES (zeroblob(4000));",
        )
        .expect("a file of an earlier build");
    let before = fs::read(root.join(DATABASE_FILE)).expect("its bytes");
    for range in [LARGEST_ROOT_AT, INCREMENTAL_AT] {
        assert_eq!(before[range], [0; 4]);
    }
    assert!(!gives_pages_back(&open(&root)));
    let started = RuntimeDatabase::open_existing_for_start(&root).expect("a start's open");
    assert!(!gives_pages_back(&started));
    drop(started);
    assert_eq!(
        fs::read(root.join(DATABASE_FILE)).expect("its bytes again"),
        before,
        "not one byte of it changed"
    );
}

#[test]
fn gate_a_file_written_anew_has_no_log_and_no_key_and_is_read_with_the_key_it_was_made_by() {
    let directory = tempfile::tempdir().expect("a directory");
    let database = open(&directory.path().join("state"));
    let folder = directory.path().join("anew");
    fs::create_dir(&folder).expect("the new file's folder");
    let settings = RebuildSettings {
        temp_dir: directory.path().to_path_buf(),
        cache_bytes: 1_048_576,
    };
    let create = || {
        let source = database.connection(OPERATION).expect("the connection");
        DatabaseRebuild::create(&source, &folder, &settings, OPERATION)
    };
    let anew = create().expect("a new file");
    anew.connection()
        .execute_batch("CREATE TABLE rows (id INTEGER PRIMARY KEY); INSERT INTO rows VALUES (7);")
        .expect("its rows");
    let names = || {
        let mut names = fs::read_dir(&folder)
            .expect("the folder")
            .map(|entry| {
                entry
                    .expect("a file")
                    .file_name()
                    .into_string()
                    .expect("its name")
            })
            .collect::<Vec<_>>();
        names.sort();
        names
    };
    assert_eq!(names(), [DATABASE_FILE], "no journal and no log");
    let Err(refused) = create() else {
        panic!("a file that is there was written over");
    };
    assert_eq!(refused.code().as_str(), "state_database_open_failed");

    let path = anew.finish(OPERATION).expect("the finished file");
    assert_eq!(path, folder.join(DATABASE_FILE));
    assert_eq!(names(), [DATABASE_FILE], "nor a copy of the key");
    let read = database
        .open_rebuilt(&folder, OPERATION)
        .expect("opened with the key of the one it was made from");
    assert_eq!(
        read.integrity_tag("fixture", &[b"fixture"]),
        database.integrity_tag("fixture", &[b"fixture"])
    );
    let connection = read.connection(OPERATION).expect("its connection");
    assert!(RuntimeDatabase::keeps_a_log(&connection, OPERATION).expect("its journal"));
    assert!(RuntimeDatabase::gives_pages_back(&connection, OPERATION).expect("its mode"));
    let id: i64 = connection
        .query_row("SELECT id FROM rows", [], |row| row.get(0))
        .expect("its row");
    assert_eq!(id, 7);
    connection
        .execute_batch("INSERT INTO rows VALUES (8)")
        .expect_err("it is only read");
}
