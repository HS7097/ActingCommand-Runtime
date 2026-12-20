// SPDX-License-Identifier: AGPL-3.0-only

// DEPLOY-READ (0.12.182; the coordinator's ruling of 12-20; contracts/install-cli.md, "Update and
// rollback": the result's `verified`, and Status): two whole-tree reads that decided nothing are
// gone. On the fake host of `fixture.rs` and temporary roots with neutral builds:
// - t1: a live file damaged right after `verify_tree` (the host's step hook): the update ends done
//   and its `verified` is the count the step journalled (`files_verified`), every listed file,
//   though the tree no longer verifies: the end did not verify it again;
// - t2: an update stopped right after `verify_tree`, a live file damaged meanwhile, then resumed:
//   its `verified` is the count the step journalled, and the resume hashes no file;
// - t3: the same with the step's evidence as a build before 0.12.182 left it (no count):
//   `verified` counts the entries of the two live manifests, and the resume hashes no file;
// - t4: and with the live Runtime manifest unreadable too: `verified` is 0 and the update's answer
//   notes `live_build_invalid` naming that manifest, its read's failure as the cause;
// - t5: `install status` (the rescue module's `op status`) with a live file damaged: the rollback
//   window's row is given as the manifests say, and the call hashes no file.
// The files hashed are counted by `files::hashed`, in test builds only. No device, no sleep.

use super::files::hashed;
use super::fixture::{BuildSpec, C1, C2, FakeHost, code, live_root, run, word, write_json};
use actingcommand_contract::outcome::{CauseRelation, Outcome};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// A root whose live build is `C1` (adopted) and that keeps `C2` (staged from its release folder
/// as a local build).
fn prepared(base: &Path, name: &str, host: &FakeHost) -> PathBuf {
    let root = live_root(base, name, &BuildSpec::new(C1));
    let adopted = run(host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    let release = base.join(format!("{name}-release"));
    BuildSpec::new(C2).write_release(&release);
    let staged = run(
        host,
        &[
            "release",
            "stage",
            "--root",
            word(&root),
            "--dir",
            word(&release),
            "--local-build",
        ],
    );
    assert_eq!(code(&staged), "install_command_done", "{staged:?}");
    root
}

/// `update plan` then `update apply` to `C2`, no Runtime running.
fn update(host: &FakeHost, root: &Path) -> super::Answer {
    let planned = run(
        host,
        &["update", "plan", "--root", word(root), "--build", C2],
    );
    let plan = planned
        .members
        .get("plan_id")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("a plan id: {planned:?}"))
        .to_owned();
    run(
        host,
        &[
            "update",
            "apply",
            "--root",
            word(root),
            "--build",
            C2,
            "--plan",
            plan.as_str(),
        ],
    )
}

/// `install resume` of the operation `id`.
fn resume(host: &FakeHost, root: &Path, id: &str) -> super::Answer {
    run(host, &["resume", "--root", word(root), "--operation", id])
}

fn journal_path(root: &Path, operation_id: &str) -> PathBuf {
    root.join("install")
        .join("operations")
        .join(format!("{operation_id}.json"))
}

fn journal_of(root: &Path, operation_id: &str) -> Value {
    serde_json::from_slice(&fs::read(journal_path(root, operation_id)).expect("the journal"))
        .expect("journal JSON")
}

fn operation_id(answer: &super::Answer) -> String {
    answer
        .outcome
        .value("install_operation_id")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("an operation id: {answer:?}"))
        .to_owned()
}

/// The step `verify_tree` of `journal`.
fn verify_tree(journal: &Value) -> Value {
    journal["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["kind"] == "verify_tree"))
        .cloned()
        .unwrap_or_else(|| panic!("no verify_tree: {journal}"))
}

/// The number of the step `verify_tree` of an update from `C1` to `C2` on a root [`prepared`]
/// makes: that of the same update on a twin root.
fn verify_tree_number(base: &Path) -> usize {
    let host = FakeHost::new(&base.join("work-twin"));
    let root = prepared(base, "twin", &host);
    let applied = update(&host, &root);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    verify_tree(&journal_of(&root, &operation_id(&applied)))["n"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .expect("the step's number")
}

/// How many files the two manifests of `C2` list.
fn listed() -> usize {
    let target = BuildSpec::new(C2);
    target.runtime.files.len() + target.tools.files.len()
}

/// The live file a test damages: listed by both builds' Runtime manifests, replaced by the update.
fn damaged(root: &Path) -> PathBuf {
    root.join("runtime").join("actingctl.exe")
}

/// Writes other bytes over the live file [`damaged`] names.
fn damage(root: &Path) {
    fs::write(damaged(root), b"damaged after verify_tree").expect("damage a live file");
}

/// An update to `C2` on `root` stopped right after its step `n` (`verify_tree`, done): its id.
fn stopped_after(host: &FakeHost, root: &Path, n: usize) -> String {
    host.crash_after.set(Some(n));
    let stopped = update(host, root);
    assert_eq!(
        code(&stopped),
        "install_operation_interrupted",
        "{stopped:?}"
    );
    let id = operation_id(&stopped);
    assert_eq!(verify_tree(&journal_of(root, &id))["state"], "done");
    id
}

/// The update's own answer within the answer of `install resume`: its `related` link, done.
fn ended(resumed: &super::Answer) -> &Outcome {
    assert_eq!(code(resumed), "install_command_done", "{resumed:?}");
    let ended = resumed
        .outcome
        .causes()
        .first()
        .map(|link| link.outcome())
        .unwrap_or_else(|| panic!("the update's own answer: {resumed:?}"));
    assert_eq!(ended.code().as_str(), "install_command_done", "{resumed:?}");
    assert_eq!(
        ended.value("operation").and_then(Value::as_str),
        Some("install_update_apply"),
        "{resumed:?}"
    );
    ended
}

/// The `note` links of `outcome` that are `live_build_invalid`.
fn unread_notes(outcome: &Outcome) -> Vec<&Outcome> {
    outcome
        .causes()
        .iter()
        .filter(|link| *link.relation() == CauseRelation::Note)
        .map(|link| link.outcome())
        .filter(|note| {
            note.value("install_refusal").and_then(Value::as_str) == Some("live_build_invalid")
        })
        .collect()
}

// t1: a live file damaged right after `verify_tree`: `verified` is the count the step journalled.
#[test]
fn deploy_read_t1_a_file_damaged_after_verify_tree_leaves_the_count_it_journalled() {
    let temp = TempDir::new().expect("tempdir");
    let n = verify_tree_number(temp.path());
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "damaged", &host);
    let file = damaged(&root);
    *host.on_step.borrow_mut() = Some(Box::new(move |step| {
        if step == n {
            fs::write(&file, b"damaged after verify_tree").expect("damage a live file");
        }
    }));

    let applied = update(&host, &root);
    host.on_step.borrow_mut().take();
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    assert_eq!(applied.members["verified"], json!(listed()), "{applied:?}");
    assert!(unread_notes(&applied.outcome).is_empty(), "{applied:?}");
    let journal = journal_of(&root, &operation_id(&applied));
    assert_eq!(
        verify_tree(&journal)["evidence"],
        json!({"files_verified": listed()}),
        "{journal}"
    );
    // The damage stands and the tree does not verify: nothing after the step hashed it again.
    assert_eq!(
        fs::read(damaged(&root)).expect("the damaged file"),
        b"damaged after verify_tree"
    );
    assert!(super::manifest::verify_build(&root).is_err());
}

// t2: an update stopped after `verify_tree` and resumed answers the count the step journalled.
#[test]
fn deploy_read_t2_a_resumed_update_answers_the_count_its_verify_tree_journalled() {
    let temp = TempDir::new().expect("tempdir");
    let n = verify_tree_number(temp.path());
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "resumed", &host);
    let id = stopped_after(&host, &root, n);
    let recorded = verify_tree(&journal_of(&root, &id))["evidence"]["files_verified"].clone();
    assert_eq!(recorded, json!(listed()));
    damage(&root);

    hashed::take();
    let resumed = resume(&host, &root, &id);
    assert_eq!(hashed::take(), 0, "the resume hashed files: {resumed:?}");
    let ended = ended(&resumed);
    assert_eq!(resumed.members["verified"], recorded, "{resumed:?}");
    assert!(unread_notes(ended).is_empty(), "{resumed:?}");
}

// t3: a journal whose `verify_tree` journalled no count (a build before 0.12.182): `verified`
// counts the live manifests' entries, and no file is hashed.
#[test]
fn deploy_read_t3_a_journal_without_the_count_counts_the_live_manifests_hashing_no_file() {
    let temp = TempDir::new().expect("tempdir");
    let n = verify_tree_number(temp.path());
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "earlier", &host);
    let id = stopped_after(&host, &root, n);
    let mut journal = journal_of(&root, &id);
    journal["steps"][n - 1]["evidence"] = Value::Null;
    write_json(&journal_path(&root, &id), &journal);

    hashed::take();
    let resumed = resume(&host, &root, &id);
    assert_eq!(hashed::take(), 0, "the resume hashed files: {resumed:?}");
    let ended = ended(&resumed);
    assert_eq!(resumed.members["verified"], json!(listed()), "{resumed:?}");
    assert!(unread_notes(ended).is_empty(), "{resumed:?}");
}

// t4: no count journalled and the live Runtime manifest unreadable: `verified` is 0, and noted.
#[test]
fn deploy_read_t4_live_manifests_that_cannot_be_read_answer_zero_and_note_why() {
    let temp = TempDir::new().expect("tempdir");
    let n = verify_tree_number(temp.path());
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "unread", &host);
    let id = stopped_after(&host, &root, n);
    let mut journal = journal_of(&root, &id);
    journal["steps"][n - 1]["evidence"] = Value::Null;
    write_json(&journal_path(&root, &id), &journal);
    let manifest = root.join("runtime").join("BUILD-MANIFEST.json");
    fs::write(&manifest, b"not a manifest").expect("spoil the live Runtime manifest");

    let resumed = resume(&host, &root, &id);
    let ended = ended(&resumed);
    assert_eq!(resumed.members["verified"], json!(0), "{resumed:?}");
    let notes = unread_notes(ended);
    assert_eq!(notes.len(), 1, "{resumed:?}");
    let note = notes[0];
    assert_eq!(note.code().as_str(), "install_command_refused", "{note:?}");
    assert_eq!(
        note.value("operation").and_then(Value::as_str),
        Some("install_update_apply"),
        "{note:?}"
    );
    let named = Path::new("runtime").join("BUILD-MANIFEST.json");
    assert!(
        note.value("path")
            .and_then(Value::as_str)
            .is_some_and(|path| Path::new(path).ends_with(&named)),
        "{note:?}"
    );
    assert_eq!(
        note.causes()
            .first()
            .map(|link| link.outcome().code().as_str()),
        Some("foreign_data_error"),
        "{note:?}"
    );
}

// t5: `install status` with a live file damaged: the rollback window as the manifests say, and no
// file hashed.
#[test]
fn deploy_read_t5_status_gives_the_rollback_window_from_the_manifests_alone() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "status", &host);
    let window = json!([{"commit": C2, "ledger_edge_passes": true}]);
    let before = run(&host, &["status", "--root", word(&root)]);
    assert_eq!(code(&before), "install_command_done", "{before:?}");
    assert_eq!(before.members["rollback_window"], window, "{before:?}");
    damage(&root);

    hashed::take();
    let status = run(&host, &["status", "--root", word(&root)]);
    assert_eq!(hashed::take(), 0, "the status hashed files: {status:?}");
    assert_eq!(code(&status), "install_command_done", "{status:?}");
    assert_eq!(status.members["rollback_window"], window, "{status:?}");
    // The live tree is damaged indeed: a verification would refuse it.
    assert!(super::manifest::verify_build(&root).is_err());
}
