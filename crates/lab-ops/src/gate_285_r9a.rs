// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R9a (`contracts/ledger-observer.md` §11.12): what the Lab's rows that show a run ask of
//! the reclaiming of its records, and what they put in the run's answer, on the runtime client's scripted
//! Runtime.
//!
//! - (a) The request is `ReclaimedRuns` of the runs it is given, once, and only what the Runtime says of a
//!   run goes into that run's answer: one it says nothing of stays as it was. No run, no request. A
//!   Runtime whose manifest declares `runtime-client` up to 57 is not asked; one that declares 58, none at
//!   all or what cannot be read is.
//! - (b) A read that fails leaves its code in each run's answer, never nothing. A Runtime of which nothing
//!   is known and that ends the connection at the request does not know it, and nothing is said of any
//!   run; one whose manifest declares 58 knows it, so the same end is a failed read.
//!
//! What the rows themselves answer on a real Runtime is the host's gate of the same name.

use crate::codes::ActingctlCode;
use crate::front;
use crate::reclaimed::{self, MEMBER, Reclaimed};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    IdentifierIssuer, ReclaimState, ReclaimedClass, ReclaimedRecords, ReclaimedRun,
    ReclaimedRunsView, RunId, RunReclaimed, RuntimeErrorCode, RuntimeErrorProjection,
    RuntimeOperation, RuntimeReceiptState, RuntimeResult,
};
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use actingcommand_runtime_client::{ClientCode, RuntimeClient};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

fn two_runs() -> [RunId; 2] {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    [(); 2].map(|()| *ids.mint_run_id().expect("a run id").transport())
}

/// What the scripted Runtime says of a run.
fn done() -> RunReclaimed {
    RunReclaimed {
        classes: vec![ReclaimedRecords {
            class: ReclaimedClass::Steps,
            state: ReclaimState::Done,
            records: 12,
            at_unix_ms: 1_700_000_000_000,
        }],
        unread_code: None,
    }
}

/// The run's answer before anything is put into it.
fn answer() -> Value {
    json!({"state": "succeeded"})
}

/// The program root `name` under `temp`, its Runtime's build manifest `manifest` when it has one.
fn program_root(temp: &TempDir, name: &str, manifest: Option<String>) -> PathBuf {
    let root = temp.path().join(name);
    fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
    if let Some(manifest) = manifest {
        fs::write(root.join("runtime").join("BUILD-MANIFEST.json"), manifest).expect("a manifest");
    }
    root
}

/// A build manifest that declares `runtime-client` up to `max`.
fn declaring(max: u64) -> String {
    json!({"interfaces": {
        "schema_version": "actingcommand.component-interfaces.v1",
        "speaks": {"runtime-client": [18, max]}
    }})
    .to_string()
}

/// What is read of `runs` behind the program root `root` of a Runtime that runs `script`, and the runs
/// of each `ReclaimedRuns` it received.
pub(crate) fn read_on(
    script: Vec<ScriptedConnection>,
    runs: &[RunId],
    root: Result<PathBuf, Outcome>,
) -> (Reclaimed, Vec<Vec<RunId>>) {
    let state = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(state.path(), move |_| script);
    let client = RuntimeClient::connect(front::client_config(state.path()))
        .expect("connect to the scripted Runtime");
    let read = reclaimed::read_from(&client, runs.iter().copied(), root);
    drop(client);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{:?}", record.unscripted);
    let asked = record
        .connections
        .iter()
        .flat_map(|connection| &connection.requests)
        .filter_map(|request| match request.operation() {
            RuntimeOperation::ReclaimedRuns { runs } => Some(runs.clone()),
            _ => None,
        })
        .collect();
    (read, asked)
}

#[test]
fn r9a_lab_a_what_the_runtime_says_of_a_run_goes_into_its_answer_alone() {
    let temp = TempDir::new().expect("tempdir");
    let root = |name: &str, manifest: Option<String>| program_root(&temp, name, manifest);
    let runs = two_runs();
    let view = ReclaimedRunsView {
        runs: vec![ReclaimedRun {
            run_id: runs[1],
            reclaimed: done(),
        }],
    };
    for (case, root, asks) in [
        ("57", Ok(root("up-to-57", Some(declaring(57)))), false),
        ("58", Ok(root("up-to-58", Some(declaring(58)))), true),
        ("no manifest", Ok(root("bare", None)), true),
        ("no JSON", Ok(root("no-json", Some("{".to_owned()))), true),
        (
            "no root",
            Err(Outcome::new(ActingctlCode::InstallRootUnresolved)),
            true,
        ),
    ] {
        let connection = if asks {
            let view = view.clone();
            ScriptedConnection::new().request(move |request| {
                ScriptedAnswer::completed(request, RuntimeResult::ReclaimedRunsRead { view })
            })
        } else {
            ScriptedConnection::new()
        };
        let (read, asked) = read_on(vec![connection], &runs, root);
        if !asks {
            assert!(asked.is_empty(), "{case}");
            assert_eq!(read, Reclaimed::default(), "{case}");
            continue;
        }
        assert_eq!(asked, [runs.to_vec()], "{case}");
        let mut without = answer();
        read.insert(&mut without, Some(runs[0]));
        assert_eq!(without, answer(), "{case}: nothing was said of it");
        read.insert(&mut without, None);
        assert_eq!(without, answer(), "{case}: an answer of no run");
        let mut with = answer();
        read.insert(&mut with, Some(runs[1]));
        let steps = json!({
            "class": "steps",
            "state": "done",
            "records": 12,
            "at_unix_ms": 1_700_000_000_000_u64,
        });
        assert_eq!(
            with,
            json!({"state": "succeeded", MEMBER: {"classes": [steps]}}),
            "{case}"
        );
    }

    let up_to_58 = Ok(temp.path().join("up-to-58"));
    let (read, asked) = read_on(vec![ScriptedConnection::new()], &[], up_to_58);
    assert!(asked.is_empty(), "no run, no request");
    assert_eq!(read, Reclaimed::default());
}

#[test]
fn r9a_lab_b_a_read_that_fails_is_said_and_an_older_runtime_says_nothing() {
    let no_root = || Err(Outcome::new(ActingctlCode::InstallRootUnresolved));
    let runs = two_runs();
    let failure = RuntimeErrorProjection::new(RuntimeErrorCode::RuntimeUnavailable, false)
        .receipt_outcome(None, None);
    let unread = RunReclaimed::unread(failure.code().clone());
    let failing = ScriptedConnection::new().request(move |request| {
        ScriptedAnswer::failed(request, RuntimeReceiptState::Failed, failure)
    });
    let (read, asked) = read_on(vec![failing], &runs, no_root());
    assert_eq!(asked, [runs.to_vec()]);
    for run in runs {
        assert_eq!(read.of(Some(run)), Some(&unread));
        let mut said = answer();
        read.insert(&mut said, Some(run));
        assert_eq!(said[MEMBER]["classes"], json!([]), "{said}");
        assert!(said[MEMBER]["unread_code"].is_string(), "{said}");
    }

    // The connection ends at the request, and the next one reaches the same Runtime.
    let ended = || {
        vec![
            ScriptedConnection::new().request(|_| ScriptedAnswer::Close),
            ScriptedConnection::new(),
        ]
    };
    let (read, asked) = read_on(ended(), &runs, no_root());
    assert_eq!(asked, [runs.to_vec()], "asked once");
    assert_eq!(read, Reclaimed::default(), "it does not know the request");

    let temp = TempDir::new().expect("tempdir");
    let root = program_root(&temp, "up-to-58", Some(declaring(58)));
    let (read, asked) = read_on(ended(), &runs, Ok(root));
    assert_eq!(asked, [runs.to_vec()], "asked once");
    let lost = RunReclaimed::unread(ClientCode::RuntimeOperationUnsupported.code().into());
    for run in runs {
        assert_eq!(read.of(Some(run)), Some(&lost), "it knows the request");
    }
}
