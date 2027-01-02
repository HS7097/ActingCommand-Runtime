// SPDX-License-Identifier: AGPL-3.0-only

// #285 S2 (contracts/runtime-database.md, "A read of the whole file"): `open`, `chain`, `tail`,
// `repairs`, `frames`, `signatures` and `export` without `--performance` check the whole database
// file and keep every record in memory. Files longer than the limit together are refused with
// `state_database_whole_read_too_large` before anything is opened, which the count of what the
// calling thread opened shows (`DatabaseOpenCounter`); `--whole-ledger` reads them all the same. Up
// to the limit each prints byte for byte what it prints with the flag. `events`, `views`, `facts`
// and `export --performance` read a bounded part: they know no limit and refuse the flag.

use crate::fixture::{OpenRoot, at, latest_sequence};
use actingcommand_ledger_forensics::WholeLedgerRead;
use actingcommand_runtime_database::{DATABASE_FILE, DatabaseOpenCounter, DatabaseOpens};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::path::Path;
use tempfile::TempDir;

// A neutral, obviously fake ADB port.
const PORT: u16 = 40_001;
const TOO_LARGE: &str = "state_database_whole_read_too_large";
const FLAG: &str = "--whole-ledger";

// What one command answered: its failure's code and text, what it printed and what it opened.
struct Answer {
    code: Option<String>,
    text: String,
    output: Vec<u8>,
    opens: DatabaseOpens,
}

// One in-process command on `root`: as the program runs it, or within `limit_bytes`.
fn answer(root: &Path, command: &[&str], limit_bytes: Option<u64>) -> Answer {
    let mut args = vec![OsString::from("--state-root"), root.as_os_str().to_owned()];
    args.extend(command.iter().copied().map(OsString::from));
    let mut output = Vec::new();
    let counter = DatabaseOpenCounter::start();
    let result = match limit_bytes {
        None => actingledger::run(args, &mut output),
        Some(bytes) => actingledger::run_within(args, &mut output, WholeLedgerRead::UpTo(bytes)),
    };
    let opens = counter.counts();
    let failure = result.err();
    Answer {
        code: failure.as_ref().map(|error| error.code().to_owned()),
        text: failure.map(|error| error.to_string()).unwrap_or_default(),
        output,
        opens,
    }
}

fn with_flag<'a>(command: &[&'a str]) -> Vec<&'a str> {
    command.iter().copied().chain([FLAG]).collect()
}

// A closed formal root with one bound instance.
fn bound_root() -> TempDir {
    let directory = tempfile::tempdir().expect("root directory");
    let writer = OpenRoot::create(directory.path());
    writer.bind(at(1), writer.instance(), "node.a", PORT);
    writer.close();
    directory
}

// The bytes of the root's state database and its write-ahead log.
fn database_bytes(root: &Path) -> u64 {
    [DATABASE_FILE.to_owned(), format!("{DATABASE_FILE}-wal")]
        .iter()
        .filter_map(|name| fs::metadata(root.join(name)).ok())
        .map(|metadata| metadata.len())
        .sum()
}

// Refused for its length: nothing printed, nothing opened, and the text names the way through and
// what it costs a Runtime beside it.
fn assert_refused(answer: &Answer, bytes: u64, limit_bytes: u64, command: &[&str]) {
    assert_eq!(
        answer.code.as_deref(),
        Some(TOO_LARGE),
        "{command:?}: {}",
        answer.text
    );
    assert_eq!(answer.opens, DatabaseOpens::default(), "{command:?}");
    assert!(answer.output.is_empty(), "{command:?}");
    for part in [
        format!("actual_bytes={bytes};limit_bytes={limit_bytes}"),
        FLAG.to_owned(),
        "from a Runtime running on the same machine".to_owned(),
    ] {
        assert!(
            answer.text.contains(&part),
            "{command:?}: {part} in {}",
            answer.text
        );
    }
}

#[test]
fn s2_a_command_that_reads_the_whole_ledger_refuses_a_large_one_before_it_opens_it() {
    let directory = bound_root();
    let root = directory.path();
    let root_word = root.to_str().expect("a UTF-8 path");
    let latest = latest_sequence(root).to_string();
    for command in [
        vec!["open"],
        vec!["chain", "--req", "request_fixture"],
        vec!["tail"],
        vec!["repairs"],
        vec!["export"],
        vec!["export", "--stability"],
        vec!["export", "--task-evidence"],
        vec!["frames"],
        vec![
            "signatures",
            "--catalog-state-root",
            root_word,
            "--through",
            latest.as_str(),
            "--catalog-through",
            latest.as_str(),
        ],
    ] {
        let flagged = with_flag(&command);
        let bytes = database_bytes(root);
        let usual = answer(root, &command, None);
        assert_ne!(usual.code.as_deref(), Some(TOO_LARGE), "{command:?}");
        assert_ne!(
            usual.code.as_deref(),
            Some("invalid_arguments"),
            "{command:?}: {}",
            usual.text
        );
        assert!(
            usual.opens.whole_file_checks > 0,
            "{command:?} checks the whole file"
        );
        let refused = answer(root, &command, Some(bytes - 1));
        assert_refused(&refused, bytes, bytes - 1, &command);
        for (case, other) in [
            ("as long as the limit", answer(root, &command, Some(bytes))),
            ("asked for", answer(root, &flagged, None)),
            (
                "asked for over the limit",
                answer(root, &flagged, Some(bytes - 1)),
            ),
        ] {
            assert_eq!(other.code, usual.code, "{command:?}, {case}");
            assert_eq!(other.text, usual.text, "{command:?}, {case}");
            assert!(other.output == usual.output, "{command:?}, {case}");
            assert_eq!(other.opens, usual.opens, "{command:?}, {case}");
        }
        // The flag is given once at most.
        let twice = answer(root, &with_flag(&flagged), None);
        assert_eq!(
            twice.code.as_deref(),
            Some("invalid_arguments"),
            "{command:?}"
        );
    }
}

// `signatures` reads two ledgers: the second one's length is looked at before the first is read.
#[test]
fn s2_a_signature_replay_measures_both_ledgers_before_it_reads_either() {
    let (input, catalog) = (bound_root(), bound_root());
    let input_bytes = database_bytes(input.path());
    let catalog_bytes = database_bytes(catalog.path()).max(input_bytes) + 4_096;
    OpenOptions::new()
        .write(true)
        .open(catalog.path().join(DATABASE_FILE))
        .expect("open the catalog's file")
        .set_len(catalog_bytes)
        .expect("lengthen the catalog's file");
    let command = [
        "signatures",
        "--catalog-state-root",
        catalog.path().to_str().expect("a UTF-8 path"),
        "--through",
        "1",
        "--catalog-through",
        "1",
    ];
    let refused = answer(input.path(), &command, Some(input_bytes));
    assert_refused(&refused, catalog_bytes, input_bytes, &command);
}

#[test]
fn s2_a_bounded_command_knows_no_limit_and_refuses_the_flag() {
    let directory = bound_root();
    let root = directory.path();
    let port = PORT.to_string();
    for command in [
        vec!["events"],
        vec!["views", "--instance-port", port.as_str()],
        vec!["facts", "--at", "1"],
        vec!["export", "--performance"],
    ] {
        let usual = answer(root, &command, None);
        assert_ne!(
            usual.code.as_deref(),
            Some("invalid_arguments"),
            "{command:?}: {}",
            usual.text
        );
        assert_eq!(usual.opens.whole_file_checks, 0, "{command:?}");
        let limited = answer(root, &command, Some(1));
        assert_eq!(limited.code, usual.code, "{command:?}: {}", limited.text);
        assert!(limited.output == usual.output, "{command:?}");
        let flagged = answer(root, &with_flag(&command), None);
        assert_eq!(
            flagged.code.as_deref(),
            Some("invalid_arguments"),
            "{command:?}"
        );
        assert_eq!(flagged.opens, DatabaseOpens::default(), "{command:?}");
    }
}
