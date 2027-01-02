// SPDX-License-Identifier: AGPL-3.0-only

// #285 S2 (contracts/runtime-database.md, "A read of the whole file"): `recognition-regression` and
// `resource restore` check the whole database file of their `--state-root` and keep every record in
// memory, and that root is the one a Runtime recorded on. On the state root of a closed Runtime, with
// what the calling thread opened counted (`DatabaseOpenCounter`):
// - `s2_a_recognition_regression_refuses_a_large_ledger_before_it_opens_it` and
//   `s2_a_resource_restore_refuses_a_large_ledger_before_it_opens_it`: files one byte longer than the
//   limit together are refused with nothing opened, `state_database_whole_read_too_large` with both
//   sizes as the values of the command line's outcome; files as long as the limit are opened,
//   checked whole and answered as the shipped command answers them, here with what each says of a
//   run the ledger does not hold.
// What both commands answer of a run the ledger holds is `tests/runtime_input_proxy.rs`'s.

use super::*;
use crate::cli_module::own_line;
use crate::{recognition_regression, resource_restore};
use actingcommand_runtime_database::{DATABASE_FILE, DatabaseOpenCounter, DatabaseOpens};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

/// The state root of a closed Runtime that ran nothing, and a neutral package of one colour target.
/// The fields drop in order, the environment lock last.
struct Fixture {
    files: TempDir,
    state_root: PathBuf,
    package: PathBuf,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Fixture {
    fn new() -> Self {
        let guard = env_lock();
        let files = TempDir::new().expect("tempdir");
        let state_root = files.path().join("runtime");
        let host = start_authoring_runtime(&state_root);
        host.close().expect("close the Runtime");
        let package = files.path().join("neutral.zip");
        write_test_zip(
            &package,
            &[
                (
                    "control.json",
                    br#"{"game":"neutral","server":"test","package_id":"neutral.frame","entry_task_id":"task"}"#.as_slice(),
                ),
                (
                    "resources/manifest.json",
                    br#"{"entry_task_id":"task"}"#.as_slice(),
                ),
                ("resources/operations/task/task.json", br#"{}"#.as_slice()),
                (
                    "resources/recognition/neutral.test.pack.json",
                    br#"{"schema_version":"0.3","coordinate_space":{"width":16,"height":9},"targets":[{"type":"color","id":"anchor","region":{"x":0,"y":0,"width":1,"height":1},"expected":[255,0,0]}]}"#.as_slice(),
                ),
                (
                    "resources/recognition/neutral.test.pages.json",
                    br#"{"schema_version":"0.3","pages":[{"id":"neutral/home","required":["anchor"]}]}"#.as_slice(),
                ),
                (
                    "resources/navigation/neutral.test.navigation.json",
                    br#"{"schema_version":"0.3","navigation":[]}"#.as_slice(),
                ),
            ],
        );
        Self {
            files,
            state_root,
            package,
            _guard: guard,
        }
    }

    /// `path` as a word of a command line.
    fn word(path: &std::path::Path) -> String {
        path.to_str().expect("a UTF-8 path").to_owned()
    }

    /// The bytes of the state root's database and its write-ahead log.
    fn database_bytes(&self) -> u64 {
        [DATABASE_FILE.to_owned(), format!("{DATABASE_FILE}-wal")]
            .iter()
            .filter_map(|name| fs::metadata(self.state_root.join(name)).ok())
            .map(|metadata| metadata.len())
            .sum()
    }

    /// Holds `run`, the command within a limit in bytes (`None`: as shipped), to the limit: one byte
    /// over it nothing is opened, and up to it the answer is the shipped one, whose text has
    /// `not_held`, what the command says once it read a ledger without the run it was asked for.
    fn assert_limit(
        &self,
        command: &str,
        not_held: &str,
        run: impl Fn(Option<u64>) -> CliOutcome<Value>,
    ) {
        let answer = |limit_bytes: Option<u64>| {
            let counter = DatabaseOpenCounter::start();
            let error = run(limit_bytes).expect_err("the ledger does not hold the run");
            (error, counter.counts())
        };
        let bytes = self.database_bytes();
        assert!(bytes > 0, "the Runtime left a database");

        let (usual, read) = answer(None);
        assert!(usual.message.contains(not_held), "{command}: {usual}");
        assert!(
            read.whole_file_checks > 0,
            "{command} checks the whole file"
        );

        let (refused, opens) = answer(Some(bytes - 1));
        assert_eq!(opens, DatabaseOpens::default(), "{command}: {refused}");
        let exit = own_line::exit(&CliResult::err(command.to_owned(), refused, true));
        assert_eq!(exit.code, 1, "{command}");
        let line = exit.line.expect("an encoded line");
        let outcome = &line["outcome"];
        assert_eq!(
            outcome["code"], "state_database_whole_read_too_large",
            "{line}"
        );
        assert_eq!(outcome["values"]["actual_bytes"], json!(bytes), "{line}");
        assert_eq!(outcome["values"]["limit_bytes"], json!(bytes - 1), "{line}");

        assert_eq!(
            answer(Some(bytes)),
            (usual, read),
            "{command}: as long as the limit"
        );
    }
}

/// A request no run was made under.
fn unknown_request() -> String {
    let request = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_request_id()
        .expect("request id")
        .transport();
    json!(request)
        .as_str()
        .expect("a request id is text")
        .to_owned()
}

#[test]
fn s2_a_recognition_regression_refuses_a_large_ledger_before_it_opens_it() {
    let fixture = Fixture::new();
    let evidence = fixture.files.path().join("evidence.json");
    let page = json!({
        "request_id": unknown_request(),
        "steps": [{"step_index": 0, "frames": [{"ref": "1:event:artifact"}]}],
    });
    fs::write(&evidence, page.to_string()).expect("write the evidence");
    let words = [
        "--state-root".to_owned(),
        Fixture::word(&fixture.state_root),
        "--evidence".to_owned(),
        Fixture::word(&evidence),
        "--zip".to_owned(),
        Fixture::word(&fixture.package),
    ];
    let global = GlobalOptions::default();
    let flags = FlagArgs::parse(&words).expect("the command line");
    fixture.assert_limit(
        "recognition-regression",
        "names no verified capture frame of the run",
        |limit_bytes| match limit_bytes {
            None => recognition_regression::run_recognition_regression(&global, &flags),
            Some(bytes) => recognition_regression::run_within(&global, &flags, bytes),
        },
    );
}

#[test]
fn s2_a_resource_restore_refuses_a_large_ledger_before_it_opens_it() {
    let fixture = Fixture::new();
    let draft = fixture.files.path().join("draft");
    let words = [
        "--repo".to_owned(),
        Fixture::word(&draft),
        "--state-root".to_owned(),
        Fixture::word(&fixture.state_root),
        "--request-id".to_owned(),
        unknown_request(),
        "--through-sequence".to_owned(),
        "1".to_owned(),
        "--zip".to_owned(),
        Fixture::word(&fixture.package),
        "--task-id".to_owned(),
        "restored".to_owned(),
    ];
    fixture.assert_limit(
        "resource restore",
        "requested native request is absent",
        |limit_bytes| match limit_bytes {
            None => resource_restore::run_resource_restore(&words),
            Some(bytes) => resource_restore::run_within(&words, bytes),
        },
    );
    assert!(!draft.exists(), "nothing was restored");
}
