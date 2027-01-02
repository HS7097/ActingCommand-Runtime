// SPDX-License-Identifier: AGPL-3.0-only

// `actingd ledger-maintenance reclaim-plan` (Workflow #285 R1; `contracts/ledger-maintenance.md`, "What
// a reclaim would let go"): its two arguments and no other, its report on a real closed root, and when
// a running plan says how far it is.

use super::gate_ln_verify::{closed_root, config_file};
use super::ledger_maintenance::{ReclaimLines, SCHEMA_VERSION};
use super::{ActingdError, Reported, codes::ActingdCode, report_line};
use actingcommand_contract::outcome::Detail;
use actingcommand_runtime_host::{LedgerReclaimPass, LedgerReclaimProgress};
use serde_json::{Value, json};
use std::ffi::{OsStr, OsString};
use tempfile::TempDir;

fn reclaim_plan(options: &[&OsStr]) -> Result<Reported, ActingdError> {
    let arguments = ["ledger-maintenance", "reclaim-plan"]
        .iter()
        .map(OsString::from)
        .chain(options.iter().map(|option| (*option).to_owned()))
        .collect();
    super::ledger_maintenance::run(arguments)
}

/// The report line of a pass, as actingd prints it.
fn report(answer: Result<Reported, ActingdError>) -> Value {
    let (_, _, line) = report_line(
        SCHEMA_VERSION,
        ActingdCode::MaintenanceReceiptEncodeFailed,
        answer,
        Detail::Full,
    );
    serde_json::from_str(&line).expect("the report is one JSON line")
}

#[test]
fn r1_a1_the_command_takes_its_two_files_and_nothing_else() {
    let temp = TempDir::new().expect("tempdir");
    let state_root = temp.path().join("state");
    std::fs::create_dir(&state_root).expect("the state root");
    let config = config_file(temp.path(), &state_root, json!({}));
    let out = temp.path().join("plan");
    let request = temp.path().join("request.json");
    let asked = json!({
        "schema": "actingcommand.ledger-reclaim-plan-request.v1",
        "out_dir": out,
        "profile": "developer",
        "no_frames_in": ["artifacts", "kept"],
    });
    std::fs::write(&request, asked.to_string()).expect("the request file");

    let (config, request) = (config.as_os_str(), request.as_os_str());
    let word = OsStr::new;
    let whole = [word("--config"), config, word("--request"), request];
    for options in [
        vec![word("--config"), config],
        vec![word("--request"), request, word("--request"), request],
        vec![word("--config"), config, word("--request"), word("")],
        vec![word("--config"), config, word("--request"), word("--full")],
        vec![word("--config"), config, word("--target"), request],
        [&whole[..], &[word("--delete")]].concat(),
        [&whole[..], &[word("--after"), word("0")]].concat(),
    ] {
        let refused = reclaim_plan(&options).expect_err("only its two files, each once");
        assert_eq!(
            refused.outcome().code().as_str(),
            "maintenance_option_invalid",
            "{options:?}"
        );
    }
    assert!(
        !state_root.join("owner.lock").exists() && !out.exists(),
        "no refusal touched the root or made the folder"
    );

    closed_root(&state_root);
    let planned = report(reclaim_plan(&whole));
    assert_eq!(planned["outcome"]["code"], "ledger_maintenance_completed");
    assert_eq!(planned["status"], "reclaim-plan-sqlite");
    assert_eq!(planned["activated"], false);
    assert_eq!(planned["remove"], json!({"records": 0, "bytes": 0}));
    assert!(planned["total"]["records"].as_u64() > Some(0), "{planned}");
    assert!(planned.get("copied_at_unix_ms").is_none());
    let stored: Value =
        serde_json::from_slice(&std::fs::read(out.join("plan.json")).expect("plan.json"))
            .expect("plan.json is JSON");
    assert_eq!(stored["plan_sha256"], planned["plan_sha256"]);

    // The folder holds a plan now: the report of a refusal names the member and says that nothing was
    // put into effect.
    let refused = report(reclaim_plan(&whole));
    assert_eq!(refused["outcome"]["code"], "maintenance_arguments_invalid");
    assert_eq!(refused["outcome"]["values"]["field"], "/out_dir");
    assert_eq!(refused["activated"], false);
    assert!(refused.get("plan_sha256").is_none());
}

#[test]
fn r1_a2_a_running_plan_says_how_far_it_is_by_the_requests_interval() {
    let mut lines = ReclaimLines::every(5_000);
    let progress = |pass, sequence| LedgerReclaimProgress {
        pass,
        sequence,
        head_sequence: 9_000,
    };
    let first = lines
        .due(0, progress(LedgerReclaimPass::Runs, 0))
        .expect("a line at once");
    assert!(first.contains("elapsed_ms=0 pass=runs sequence=0 head_sequence=9000"));
    assert_eq!(
        lines.due(4_999, progress(LedgerReclaimPass::Named, 3)),
        None
    );
    let second = lines
        .due(5_500, progress(LedgerReclaimPass::Records, 70))
        .expect("the next line");
    assert!(second.contains("elapsed_ms=5500 pass=records sequence=70 head_sequence=9000"));
    assert_eq!(
        lines.due(10_499, progress(LedgerReclaimPass::Records, 80)),
        None
    );
    assert!(
        lines
            .due(10_500, progress(LedgerReclaimPass::Records, 90))
            .is_some()
    );
}
