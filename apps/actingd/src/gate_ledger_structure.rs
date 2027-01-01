// SPDX-License-Identifier: AGPL-3.0-only

// `actingd ledger-maintenance verify --structure` (`contracts/ledger-maintenance.md`, "The structure
// of the whole file"): its arguments and its report on a real closed root, and when a running check
// says how far it is.

use super::gate_ln_verify::{closed_root, config_file, verify};
use super::ledger_maintenance::{SCHEMA_VERSION, StructureLines};
use super::{ActingdError, codes::ActingdCode, report_line};
use actingcommand_contract::outcome::Detail;
use actingcommand_runtime_host::LedgerStructureProgress;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use tempfile::TempDir;

/// The report line of a refused pass, as actingd prints it.
fn refused_report(refused: ActingdError) -> Value {
    let (_, _, line) = report_line(
        SCHEMA_VERSION,
        ActingdCode::MaintenanceReceiptEncodeFailed,
        Err(refused),
        Detail::Full,
    );
    serde_json::from_str(&line).expect("the report is one JSON line")
}

/// Overwrites the state database's first bytes, which say that it is a database; an empty log beside
/// it keeps SQLite from reading that page from there.
fn overwrite_the_header(state_root: &Path) {
    let database = state_root.join("runtime-state.sqlite");
    let log = state_root.join("runtime-state.sqlite-wal");
    if log.exists() {
        std::fs::write(&log, b"").expect("empty the write-ahead log");
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open(&database)
        .expect("the state database");
    file.write_all(&[0; 16]).expect("overwrite the header");
    file.sync_all().expect("sync the state database");
}

#[test]
fn structure_a1_the_report_answers_sound_or_what_is_wrong_and_no_other_flag_goes_with_it() {
    let temp = TempDir::new().expect("tempdir");
    let state_root = temp.path().join("state");
    std::fs::create_dir(&state_root).expect("the state root");
    let path = config_file(temp.path(), &state_root, json!({}));
    let measure = |operation: &str, flags: &[&str]| {
        let mut arguments = vec![
            OsString::from("ledger-maintenance"),
            OsString::from(operation),
            OsString::from("--config"),
            path.as_os_str().to_owned(),
        ];
        arguments.extend(flags.iter().map(OsString::from));
        super::ledger_maintenance::run(arguments)
    };
    let usage = |flags: &[&str]| measure("usage", flags);
    let plan = |flags: &[&str]| measure("archive-plan", flags);
    for flags in [
        &["--after", "0"][..],
        &["--through", "1"],
        &["--after", "0", "--after", "1"],
        &["--after", "0", "--through", ""],
        &["--after", "+0", "--through", "1"],
        &["--after", "-1", "--through", "1"],
        &["--after", "0", "--through", "18446744073709551616"],
        &["--after", "0", "--through", "1", "--target", "output"],
        &["--after", "0", "--through", "1", "--full"],
    ] {
        let refused = plan(flags).expect_err("only a complete explicit range is valid");
        assert_eq!(
            refused.outcome().code().as_str(),
            "maintenance_option_invalid"
        );
    }
    for flags in [
        &["--full"][..],
        &["--structure"],
        &["--frame-query"],
        &["--backup", "backup"],
        &["--target", "root"],
        &["--artifact-root", "root"],
        &["--config", "again"],
    ] {
        let refused = usage(flags).expect_err("only --config is valid for usage");
        assert_eq!(
            refused.outcome().code().as_str(),
            "maintenance_option_invalid"
        );
    }

    // Another flag of `verify` beside it is refused before the root is touched.
    for flag in ["--full", "--frame-query"] {
        let refused = verify(&path, &["--structure", flag]).expect_err("one check at a time");
        assert_eq!(
            refused.outcome().code().as_str(),
            "maintenance_arguments_invalid"
        );
    }
    let refused = verify(&path, &["--structure", "--structure"]).expect_err("at most once");
    assert_eq!(refused.to_string(), "maintenance_option_invalid");
    assert!(
        !state_root.join("owner.lock").exists(),
        "the root is untouched"
    );

    closed_root(&state_root);
    let (outcome, developer, line) = report_line(
        SCHEMA_VERSION,
        ActingdCode::MaintenanceReceiptEncodeFailed,
        usage(&[]),
        Detail::Full,
    );
    assert_eq!(outcome.code().as_str(), "ledger_maintenance_completed");
    assert!(developer.is_none());
    let report: Value = serde_json::from_str(&line).expect("one usage report");
    assert_eq!(
        report["schema_version"],
        json!("actingcommand.ledger-maintenance.v2")
    );
    assert_eq!(report["status"], json!("usage-sqlite"));
    assert_eq!(report["activated"], json!(false));
    assert!(report["database"]["logical_bytes"].is_u64());
    assert!(report["ledger"]["canonical_record_sample"]["sample_bytes"].is_u64());
    let head = report["ledger"]["head_sequence"]
        .as_u64()
        .expect("the head");
    let (outcome, developer, planned) = report_line(
        SCHEMA_VERSION,
        ActingdCode::MaintenanceReceiptEncodeFailed,
        plan(&["--after", "0", "--through", "1"]),
        Detail::Full,
    );
    assert_eq!(outcome.code().as_str(), "ledger_maintenance_completed");
    assert!(developer.is_none());
    let planned: Value = serde_json::from_str(&planned).expect("one archive-plan report");
    let raw = planned["raw_bytes"].as_u64().expect("raw BLOB length");
    let archive = planned["archive_bytes"].as_u64().expect("ZIP length");
    assert!(raw > 0 && archive > 0);
    assert_eq!(
        planned,
        json!({
            "schema_version": SCHEMA_VERSION,
            "outcome": report["outcome"],
            "status": "archive-plan-sqlite",
            "after": 0, "through": 1, "head_sequence": head,
            "chain_anchor": "genesis", "record_count": 1,
            "raw_bytes": raw, "framed_bytes": raw + 24, "archive_bytes": archive,
            "round_trip_verified": true, "whole_ledger_verified": false,
            "backup_created": false, "activated": false,
        })
    );
    let rejected =
        refused_report(plan(&["--after", "1", "--through", "1"]).expect_err("empty range"));
    assert_eq!(rejected["outcome"]["code"], "maintenance_arguments_invalid");
    assert_eq!(rejected["activated"], false);
    assert!(rejected.get("archive_bytes").is_none());
    for private in [
        "head_sha256",
        "migration",
        "identity",
        "state_root",
        "0123456789abcdef",
        "runtime-state.sqlite",
    ] {
        assert!(!line.contains(private), "private data in usage: {private}");
    }
    let (outcome, report) = match verify(&path, &["--structure"]) {
        Ok(reported) => reported,
        Err(error) => panic!("a sound file is sound: {error}"),
    };
    assert_eq!(outcome.code().as_str(), "ledger_maintenance_completed");
    assert_eq!(
        report,
        json!({"status": "verified-structure", "activated": false})
    );

    overwrite_the_header(&state_root);
    let failed = refused_report(usage(&[]).expect_err("no estimate from an invalid database"));
    assert_eq!(failed["activated"], json!(false));
    assert!(failed.get("database").is_none() && failed.get("ledger").is_none());
    let destination = temp.path().join("backup");
    let refused = super::ledger_maintenance::run(vec![
        OsString::from("ledger-maintenance"),
        OsString::from("backup"),
        OsString::from("--config"),
        path.as_os_str().to_owned(),
        OsString::from("--backup"),
        destination.as_os_str().to_owned(),
    ])
    .expect_err("an unreadable header is not a page budget refusal");
    let report = refused_report(refused);
    assert_eq!(report["activated"], json!(false));
    assert_eq!(
        report["outcome"]["code"],
        json!("database_maintenance_sql_failed")
    );
    assert!(!destination.exists());
    let refused = verify(&path, &["--structure"]).expect_err("the file is no database");
    assert_eq!(refused.outcome().category().exit_code(), 1);
    let report = refused_report(refused);
    assert_eq!(report["outcome"]["code"], json!("state_database_corrupt"));
    assert_eq!(report["activated"], json!(false));
    assert_eq!(report["findings_complete"], json!(false));
    let findings = report["findings"].as_array().expect("what was found");
    assert_eq!(findings.len(), 1, "{report}");
}

#[test]
fn structure_a2_a_running_check_says_how_far_it_is_at_once_and_then_every_thirty_seconds() {
    let mut lines = StructureLines::default();
    let progress = |steps| LedgerStructureProgress {
        steps,
        file_pages: 9_000,
    };
    let first = lines.due(0, progress(0)).expect("a line at once");
    assert!(first.contains("elapsed_ms=0 steps=0 file_pages=9000"));
    assert_eq!(lines.due(1, progress(1_000)), None);
    assert_eq!(lines.due(29_999, progress(2_000)), None);
    let second = lines.due(30_500, progress(3_000)).expect("the next line");
    assert!(second.contains("elapsed_ms=30500 steps=3000 file_pages=9000"));
    assert_eq!(lines.due(60_499, progress(4_000)), None);
    assert!(lines.due(60_500, progress(5_000)).is_some());
}
