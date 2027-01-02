// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R4 (`contracts/runtime-database.md`, "A new file gives its free pages back"): the
//! database of a new root can give the pages its deleted rows leave back a few at a time; one that was
//! there stays as it was made; and a database written anew has the same gift, no copy of the key and no
//! log until it is finished, and what of its indexes does not fit in memory is sorted in the folder its
//! caller names.

use actingcommand_contract::outcome::Location;
use actingcommand_runtime_database::{
    DATABASE_FILE, DatabaseLocation, DatabaseRebuild, INTEGRITY_KEY_FILE, RebuildSettings,
    RuntimeDatabase, RuntimeDatabaseError,
};
use rusqlite::Connection;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

const OPERATION: Location = DatabaseLocation::OpenExistingDatabase.location();
/// SQLite's folder for temporary files is the process's and not a connection's: a test that fills a new
/// file holds this, so that no other one names another folder meanwhile.
static FILLING: Mutex<()> = Mutex::new(());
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
    let _alone = FILLING.lock().unwrap_or_else(PoisonError::into_inner);
    let directory = tempfile::tempdir().expect("a directory");
    let database = open(&directory.path().join("state"));
    let folder = directory.path().join("anew");
    fs::create_dir(&folder).expect("the new file's folder");
    let settings = RebuildSettings {
        temp_dir: directory.path().to_path_buf(),
        cache_bytes: 1_048_576,
        sort_threads: 0,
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

#[test]
fn gate_what_does_not_fit_in_memory_is_sorted_in_the_folder_the_caller_names() {
    let _alone = FILLING.lock().unwrap_or_else(PoisonError::into_inner);
    let directory = tempfile::tempdir().expect("a directory");
    let database = open(&directory.path().join("state"));
    let files_in = |folder: &Path| fs::read_dir(folder).expect("the folder").count();
    // With nobody to help the one that sorts, and with two that do.
    for sort_threads in [0, 2] {
        let folder = directory.path().join(format!("anew-{sort_threads}"));
        let sorting = directory.path().join(format!("sorting-{sort_threads}"));
        for made in [&folder, &sorting] {
            fs::create_dir(made).expect("a folder of the test");
        }
        let settings = RebuildSettings {
            // In the form `reclaim-build` names the folder of the new file in.
            temp_dir: sorting.canonicalize().expect("the folder's whole path"),
            cache_bytes: 1_048_576,
            sort_threads,
        };
        let anew = {
            let source = database.connection(OPERATION).expect("the connection");
            DatabaseRebuild::create(&source, &folder, &settings, OPERATION).expect("a new file")
        };
        let connection = anew.connection();
        // Eight times as long as what it may hold, and the last word first.
        connection
            .execute_batch(
                "CREATE TABLE rows (id INTEGER PRIMARY KEY, word TEXT NOT NULL);
                 WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
                 INSERT INTO rows (id, word)
                     SELECT i, hex(zeroblob(4096)) || printf('%04d', 1000 - i) FROM n;",
            )
            .expect("its rows");
        assert_eq!(files_in(&sorting), 0, "nothing was sorted yet");
        let most = Arc::new(AtomicUsize::new(0));
        let (seen, looked_at) = (Arc::clone(&most), sorting.clone());
        let look = move || {
            let files = fs::read_dir(&looked_at).map_or(0, |files| files.count());
            seen.fetch_max(files, Ordering::SeqCst);
            false
        };
        connection
            .progress_handler(100, Some(look))
            .expect("a look at the folder while it sorts");
        connection
            .execute_batch("CREATE INDEX rows_word ON rows(word)")
            .expect("an index that does not fit in memory");
        connection
            .progress_handler(0, None::<fn() -> bool>)
            .expect("no more looks");
        assert!(
            most.load(Ordering::SeqCst) > 0,
            "nothing was sorted in the folder with {sort_threads} more threads"
        );
        assert_eq!(files_in(&sorting), 0, "SQLite takes its files away");

        anew.finish(OPERATION).expect("the finished file");
        let read = database
            .open_rebuilt(&folder, OPERATION)
            .expect("the finished file");
        let connection = read.connection(OPERATION).expect("its connection");
        let by_word = connection
            .prepare("SELECT id FROM rows INDEXED BY rows_word ORDER BY word")
            .expect("the rows by the index")
            .query_map([], |row| row.get::<_, i64>(0))
            .expect("the rows by the index")
            .collect::<Result<Vec<_>, _>>()
            .expect("the rows by the index");
        assert_eq!(by_word, (1..=1000).rev().collect::<Vec<i64>>());
    }
}
