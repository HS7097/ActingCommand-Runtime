// SPDX-License-Identifier: AGPL-3.0-only

//! #285 S2 (`contracts/runtime-database.md`, "A read of the whole file"): the admission of a read of
//! the whole state database measures the main file and its write-ahead log together and opens
//! neither. The files here are no databases at all, so an open of them could only fail.

use crate::{DATABASE_FILE, DatabaseOpenCounter, DatabaseOpens, RuntimeDatabase};
use std::fs;
use tempfile::TempDir;

const MAIN_BYTES: usize = 100;
const LOG_BYTES: usize = 50;

#[test]
fn s2_a_whole_read_is_admitted_by_the_length_of_both_files_and_opens_neither() {
    let root = TempDir::new().expect("root");
    let main = root.path().join(DATABASE_FILE);
    let log = root.path().join(format!("{DATABASE_FILE}-wal"));
    fs::write(&main, [b'x'; MAIN_BYTES]).expect("the main file");
    let counter = DatabaseOpenCounter::start();

    // Without a log the main file alone counts; files as long as the limit pass.
    RuntimeDatabase::admit_whole_read(root.path(), 100).expect("as long as the limit");
    fs::write(&log, [b'x'; LOG_BYTES]).expect("the write-ahead log");
    RuntimeDatabase::admit_whole_read(root.path(), 150).expect("both as long as the limit");

    let refused =
        RuntimeDatabase::admit_whole_read(root.path(), 149).expect_err("one byte over the limit");
    assert_eq!(
        refused.code().as_str(),
        "state_database_whole_read_too_large"
    );
    assert_eq!(refused.operation().as_str(), "open_existing_database");
    assert_eq!(
        refused.detail(),
        Some("actual_bytes=150;limit_bytes=149"),
        "{refused}"
    );
    let outcome = refused.outcome_values().expect("the sizes it compared");
    assert!(outcome.is(refused.code()), "{outcome}");
    assert_eq!(
        outcome.value("actual_bytes"),
        Some(&serde_json::json!(150_u64))
    );
    assert_eq!(
        outcome.value("limit_bytes"),
        Some(&serde_json::json!(149_u64))
    );
    assert_eq!(
        outcome.value("operation"),
        Some(&serde_json::json!("open_existing_database"))
    );
    assert_eq!(counter.counts(), DatabaseOpens::default(), "nothing opened");

    // No main file is no size: the failure an open of it gives.
    fs::remove_file(&main).expect("no main file");
    let missing = RuntimeDatabase::admit_whole_read(root.path(), 150).expect_err("no main file");
    assert_eq!(missing.code().as_str(), "state_database_inspect_failed");
    assert!(missing.outcome_values().is_none());
}
