// SPDX-License-Identifier: AGPL-3.0-only

// #285 S2 (contracts/actingd-unlock-owner.md, "Through the Lab"): what the rescue row `unlock`
// answers, on the fake host of `fixture.rs` (its actingd prints the line the test sets or never
// ends; no program is spawned; every root is a temporary folder). The owner journal is a real file,
// and where the case has the lock held, a handle of the test holds it as the child would:
// - `s2_unlock_done_answers_as_before`: a completed unlock has actingd's report and the initiator
//   and nothing more;
// - `s2_an_unlock_left_running_names_the_child_and_never_says_the_lock_is_as_it_was`: a child still
//   running at its deadline is `unlock_unanswered` with its `pid` and the deadline's key; while it
//   holds the lock nobody can read whether the release stands (`released` null, `owner_lock`
//   `locked`); once the lock is free the journal's last record says it;
// - `s2_an_unlock_that_failed_after_the_release_says_so`: actingd's own failure is the answer, and an
//   unlock that reports it wrote the release is taken at its word, also while nobody can read the
//   journal;
// - `s2_an_unlock_that_wrote_nothing_answers_what_the_journal_holds`: a person unlocks again after
//   one that was left running. The second one reports that it wrote nothing, and `released` is still
//   true when the journal's last record is the first one's release, null while the first one holds
//   the lock, and false only when the last record is no release;
// - `s2_an_unlock_without_a_report_reads_the_journal`: a child that died without a report.

use super::fixture::{BuildSpec, C1, FakeHost, STALLED_PID, live_root};
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// A root, its state root and the last owner's record in the owner journal.
struct Prepared {
    _temp: TempDir,
    host: FakeHost,
    root: PathBuf,
    state_root: PathBuf,
}

fn prepared(last_disposition: &str) -> Prepared {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = live_root(temp.path(), "unlock", &BuildSpec::new(C1));
    let state_root =
        actingcommand_lab_ops::locate::configured_state_root(&root.join("actingd.config.json"))
            .expect("the configured state root");
    write_journal(&state_root, last_disposition);
    Prepared {
        _temp: temp,
        host,
        root,
        state_root,
    }
}

/// An owner journal whose last record is an active owner's with `disposition`.
fn write_journal(state_root: &Path, disposition: &str) {
    let record = json!({
        "schema_version": "actingcommand.runtime-owner.v2", "revision": 3,
        "owner_epoch": "epoch_0123456789abcdef0123456789abcdef", "pid": 4711,
        "started_at_unix_ms": 1_800_000_000_000_u64, "active": true, "active_instances": [],
        "closed_at_unix_ms": null, "resource_disposition": disposition,
    });
    fs::write(state_root.join("owner.lock"), format!("{record}\n")).expect("the owner journal");
}

/// The row `unlock` on the prepared root, as a Lab process the UI started: its line and exit code.
fn unlock(prepared: &Prepared) -> (Value, u8) {
    let config = prepared.root.join("actingd.config.json");
    let location = rescue::location_of(&prepared.root, &config, &prepared.state_root);
    let context = Context {
        host: &prepared.host,
        location: &location,
        initiator: Initiator::LabRescue,
    };
    match rescue::answer_with(&context, "unlock", &Map::new()) {
        Answered::Line(exit) => (exit.line.expect("an encoded line"), exit.code),
        other => panic!("a line, not {other:?}"),
    }
}

/// The report `actingd unlock-owner` prints for a failure at `stage`.
fn failed(code: &str, stage: &str, journal_appended: bool) -> Value {
    json!({
        "schema_version": "actingcommand.actingd.unlock-owner.v2",
        "outcome": {"schema_version": "actingcommand.outcome.v1", "code": code,
            "category": "error", "values": {"operation": stage, "stage": stage}},
        "journal_appended": journal_appended,
    })
}

/// A refusal of the row itself because actingd gave no report.
fn assert_unanswered(line: &Value, exit: u8, state_root: &Path) {
    assert_eq!(exit, 1, "{line}");
    let outcome = &line["outcome"];
    assert_eq!(outcome["code"], "install_command_refused", "{line}");
    assert_eq!(outcome["values"]["operation"], "install_unlock", "{line}");
    assert_eq!(
        outcome["values"]["install_refusal"], "unlock_unanswered",
        "{line}"
    );
    assert_eq!(
        outcome["values"]["path"],
        json!(state_root.to_string_lossy()),
        "{line}"
    );
    assert!(line["report"].is_null(), "{line}");
    assert_eq!(line["actor"], Initiator::LabRescue.as_str(), "{line}");
}

#[test]
fn s2_unlock_done_answers_as_before() {
    let prepared = prepared("in_use");
    let report = json!({
        "schema_version": "actingcommand.actingd.unlock-owner.v2",
        "outcome": {"schema_version": "actingcommand.outcome.v1", "code": "unlock_owner_completed",
            "category": "success", "values": {}},
        "owner_epoch": "epoch_0123456789abcdef0123456789abcdef",
        "previous_resource_disposition": "in_use",
        "actor": Initiator::LabRescue.as_str(),
        "revision": 4,
    });
    *prepared.host.programs.unlock.borrow_mut() = (0, report.clone());

    let (line, exit) = unlock(&prepared);

    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
    assert_eq!(line["report"], report, "{line}");
    let members = line
        .as_object()
        .expect("an object")
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    assert_eq!(
        members,
        BTreeSet::from(["actor", "outcome", "report"]),
        "nothing more"
    );
    assert_eq!(
        *prepared.host.log.borrow(),
        [format!(
            "live actingcommand-actingd.exe unlock-owner --config {} --actor {}",
            prepared.root.join("actingd.config.json").to_string_lossy(),
            Initiator::LabRescue.as_str()
        )],
        "actingd's unlock-owner once and nothing else"
    );
}

#[test]
fn s2_an_unlock_left_running_names_the_child_and_never_says_the_lock_is_as_it_was() {
    let prepared = prepared("in_use");
    prepared.host.programs.stall.replace(vec!["unlock-owner"]);
    // The child holds the lock: whether it has recorded the release cannot be read.
    let held = hold_lock(&prepared);
    let (line, exit) = unlock(&prepared);
    assert_unanswered(&line, exit, &prepared.state_root);
    let values = &line["outcome"]["values"];
    assert_eq!(values["pid"], STALLED_PID, "{line}");
    assert_eq!(
        values["config_key"], "install.child.check_config_timeout_ms",
        "{line}"
    );
    assert_eq!(line["owner_lock"], "locked", "{line}");
    assert!(
        line.get("released").is_some_and(Value::is_null),
        "not known, and said so: {line}"
    );
    drop(held);

    // The child let go of the lock with the release recorded, and still runs.
    write_journal(&prepared.state_root, "confirmed_closed");
    let (line, exit) = unlock(&prepared);
    assert_unanswered(&line, exit, &prepared.state_root);
    assert_eq!(line["owner_lock"], "unlocked", "{line}");
    assert_eq!(line["released"], true, "the release stands: {line}");
    assert_eq!(line["outcome"]["values"]["pid"], STALLED_PID, "{line}");

    // A child that has not come to the lock yet.
    write_journal(&prepared.state_root, "in_use");
    let (line, exit) = unlock(&prepared);
    assert_unanswered(&line, exit, &prepared.state_root);
    assert_eq!(line["owner_lock"], "unlocked", "{line}");
    assert_eq!(line["released"], false, "{line}");
}

/// The row's answer when actingd reports `report` on the prepared root: the failure is actingd's own,
/// its report is there whole, and `released` (a boolean or null) and `owner_lock` are as given.
fn assert_answers(prepared: &Prepared, report: Value, released: Value, owner_lock: &str) {
    *prepared.host.programs.unlock.borrow_mut() = (1, report.clone());
    let (line, exit) = unlock(prepared);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        line["outcome"]["code"], report["outcome"]["code"],
        "actingd's failure is the answer: {line}"
    );
    assert_eq!(line["report"], report, "{line}");
    assert_eq!(line.get("released"), Some(&released), "{line}");
    assert_eq!(line["owner_lock"], owner_lock, "{line}");
}

/// The lock on the prepared root's owner journal, held until it is dropped, as another process
/// holds it.
fn hold_lock(prepared: &Prepared) -> File {
    let held = File::open(prepared.state_root.join("owner.lock")).expect("the owner journal");
    held.lock().expect("the other process's lock");
    held
}

#[test]
fn s2_an_unlock_that_failed_after_the_release_says_so() {
    let prepared = prepared("confirmed_closed");
    // The release stands and its ledger record was not written.
    let wrote = || failed("ledger_io", "unlock_owner_ledger", true);
    assert_answers(&prepared, wrote(), json!(true), "unlocked");
    // Whoever has the lock by now, this unlock knows what it wrote.
    let _held = hold_lock(&prepared);
    assert_answers(&prepared, wrote(), json!(true), "locked");
}

#[test]
fn s2_an_unlock_that_wrote_nothing_answers_what_the_journal_holds() {
    let lock_taken = || failed("owner_unlock_daemon_active", "unlock_owner_file", false);

    // The first unlock, which nobody waited for to its end, released the owner.
    let prepared = prepared("confirmed_closed");
    let not_required = failed("owner_unlock_not_required", "unlock_owner_file", false);
    assert_answers(&prepared, not_required, json!(true), "unlocked");
    // It held the lock when the second one came and has let go of it since.
    assert_answers(&prepared, lock_taken(), json!(true), "unlocked");
    // It still holds the lock: the release may be there and nobody can read it.
    let held = hold_lock(&prepared);
    assert_answers(&prepared, lock_taken(), Value::Null, "locked");
    drop(held);

    // No release: the owner's own record is the last one.
    write_journal(&prepared.state_root, "in_use");
    let not_written = failed("owner_write_failed", "unlock_owner_file", false);
    assert_answers(&prepared, not_written, json!(false), "unlocked");
}

#[test]
fn s2_an_unlock_without_a_report_reads_the_journal() {
    for (disposition, released) in [("confirmed_closed", true), ("unconfirmed", false)] {
        let prepared = prepared(disposition);
        *prepared.host.programs.unlock.borrow_mut() = (3, Value::Null);
        let (line, exit) = unlock(&prepared);
        assert_unanswered(&line, exit, &prepared.state_root);
        let cause = &line["outcome"]["causes"][0];
        assert_eq!(cause["relation"], "caused_by", "{line}");
        assert_eq!(cause["code"], "foreign_other_error", "{line}");
        assert_eq!(cause["values"]["exit_code"], 3, "{line}");
        assert_eq!(line["released"], released, "{line}");
        assert_eq!(line["owner_lock"], "unlocked", "{line}");
    }
}
