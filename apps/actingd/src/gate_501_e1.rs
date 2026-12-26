// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #501 E1 (`contracts/runtime-interface.md`, "The external runners"; `contracts/
// runtime-config.md`, "External runners"): a file that differs from the configuration in use in its
// section `external_runners` alone, judged and applied through the daemon's own reader and backend
// table, on real files, on the hosts and the client of `gate_513_b1_1b`. The runners' programs are
// files of a few bytes under a temporary folder which nothing starts; the ids, names and paths are
// made up; no device is touched. A private binding row bound since the start, which needs no host,
// is `gate_513_b1_1a`'s last test.

use crate::gate_513_b1_1b::{
    LIVE, entry, file, file_state, instance_id, problem, start_from_file, write,
};
use actingcommand_contract::{
    CONFIG_PARAMETERS_FACT_PREFIX, CONFIG_SELECTION_FACT_KEY, CONFIG_SUBSYSTEMS_FACT_KEY,
    FactScalar, FactValue, InstanceChange, InstanceChangeKind,
};
use actingcommand_runtime_client::RuntimeClient;
use actingcommand_runtime_config::EXTERNAL_RUNNERS;
use actingcommand_runtime_host::codes::InstanceChangeProblem;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

const A: &str = "e1.a";
const B: &str = "e1.b";
const C: &str = "e1.c";
const ONE: &str = "neutral_one";
const TWO: &str = "neutral_two";

/// A runner whose program is a new file `program` under `root`, started with `args`; with its
/// digest written when `digest`.
fn runner(root: &Path, program: &str, args: &[&str], digest: bool) -> Value {
    let path = root.join(program);
    let bytes = program.as_bytes();
    fs::write(&path, bytes).expect("the program's file");
    let mut runner = json!({
        "program": path,
        "args": args,
        "max_ms": 1000,
        "device_access": "lent"
    });
    if digest {
        let sha256 = actingcommand_runtime_config::sha256_text(bytes);
        let hex = sha256.strip_prefix("sha256:").expect("a sha256 text");
        runner["sha256"] = json!(hex);
    }
    runner
}

/// `value` with the section `section`, or without it.
fn with_section(value: &Value, section: Option<Value>) -> Value {
    let mut value = value.clone();
    let members = value.as_object_mut().expect("the file is an object");
    match section {
        Some(section) => members.insert(EXTERNAL_RUNNERS.to_owned(), section),
        None => members.remove(EXTERNAL_RUNNERS),
    };
    value
}

/// The rows of the configuration fact `key` in `state`.
fn rows<'a>(
    state: &'a BTreeMap<String, FactValue>,
    key: &str,
) -> &'a [BTreeMap<String, FactScalar>] {
    match state.get(key) {
        Some(FactValue::RecordList(rows)) => rows,
        other => panic!("{key} holds rows: {other:?}"),
    }
}

/// The text of `row`'s member `member`, if it has one.
fn text<'a>(row: &'a BTreeMap<String, FactScalar>, member: &str) -> Option<&'a str> {
    match row.get(member) {
        Some(FactScalar::String(text)) => Some(text),
        _ => None,
    }
}

/// The section the configuration facts in `state` record.
fn recorded_section(state: &BTreeMap<String, FactValue>) -> Option<Value> {
    rows(state, &format!("{CONFIG_PARAMETERS_FACT_PREFIX}top_level"))
        .iter()
        .find(|row| text(row, "key") == Some(EXTERNAL_RUNNERS))
        .and_then(|row| text(row, "value"))
        .map(|value| serde_json::from_str(value).expect("the section's JSON"))
}

/// Whether the recorded subsystem row `external_runners` is on; `None` without one.
fn runners_row_on(state: &BTreeMap<String, FactValue>) -> Option<bool> {
    rows(state, CONFIG_SUBSYSTEMS_FACT_KEY)
        .iter()
        .find(|row| text(row, "name") == Some(EXTERNAL_RUNNERS))
        .map(|row| row.get("enabled") == Some(&FactScalar::Boolean(true)))
}

/// `value` written as the candidate `<file>.new-<ms>.part` under `root` and asked as a dry run.
fn dry_run(
    root: &TempDir,
    client: &RuntimeClient,
    ms: u64,
    value: &Value,
) -> Result<InstanceChange, String> {
    let part = format!("{LIVE}.new-{ms}.part");
    let sha256 = write(&root.path().join(&part), value);
    client
        .apply_instance_change(&sha256, Some(part.as_str()), true)
        .map_err(|error| problem(&error))
}

/// `value` written as the configuration file under `root` and applied.
fn apply(root: &TempDir, client: &RuntimeClient, value: &Value) -> Result<InstanceChange, String> {
    let sha256 = write(&root.path().join(LIVE), value);
    client
        .apply_instance_change(&sha256, None, false)
        .map_err(|error| problem(&error))
}

/// One change of the runners: what it is, the file's section and the members the answer names.
type Step = (&'static str, Option<Value>, Vec<String>);

// (1) From a file without the section: the first runner added, it replaced, a second added, the
// first removed, the last removed with the section, and the section named with no runner in it. Of
// each, the dry run of the candidate names the change (its kind, no instance, the runners that
// differ) and leaves the Runtime's configuration facts as they were; the apply of the file answers
// the same change, not a dry run, and records the file's section, its hash as the configuration's
// selection and the subsystem row (on while a runner's file passes, off for none, gone without the
// section). The host closed and started from the file on disk, as the daemon starts it, holds the
// same configuration facts; the next change is made on that host.
#[test]
fn e1_a1_runners_added_replaced_and_removed_are_applied_and_a_restart_holds_the_same() {
    let root = TempDir::new().expect("tempdir");
    let in_use = file(root.path(), vec![entry(A, instance_id())]);
    write(&root.path().join(LIVE), &in_use);
    let one = runner(root.path(), "one.bin", &["first"], true);
    let again = runner(root.path(), "one-again.bin", &["again"], false);
    let two = runner(root.path(), "two.bin", &[], false);
    let member = |runner: &str| format!("{EXTERNAL_RUNNERS}.{runner}");
    let steps: Vec<Step> = vec![
        (
            "the first runner added",
            Some(json!({ONE: one})),
            vec![member(ONE)],
        ),
        ("it replaced", Some(json!({ONE: again})), vec![member(ONE)]),
        (
            "a second added",
            Some(json!({ONE: again, TWO: two})),
            vec![member(TWO)],
        ),
        (
            "the first removed",
            Some(json!({TWO: two})),
            vec![member(ONE)],
        ),
        ("the last removed", None, vec![member(TWO)]),
        (
            "the section named with no runner",
            Some(json!({})),
            vec![EXTERNAL_RUNNERS.to_owned()],
        ),
    ];
    let (mut host, mut client) = start_from_file(&root);
    for (ms, (label, section, changed)) in (1..).zip(steps) {
        let applied = with_section(&in_use, section.clone());
        let before = file_state(&host);
        let judged = dry_run(&root, &client, ms, &applied)
            .unwrap_or_else(|problem| panic!("{label}, the dry run: {problem}"));
        assert!(judged.dry_run, "{label}");
        assert_eq!(judged.kind, InstanceChangeKind::ExternalRunners, "{label}");
        assert_eq!(judged.instance_alias, None, "{label}");
        assert_eq!(judged.instance_id, None, "{label}");
        assert_eq!(judged.changed_members, changed, "{label}");
        assert_eq!(file_state(&host), before, "{label}: a dry run");

        let change = apply(&root, &client, &applied)
            .unwrap_or_else(|problem| panic!("{label}, the apply: {problem}"));
        assert!(!change.dry_run, "{label}");
        assert_eq!(change.config_sha256, judged.config_sha256, "{label}");
        assert_eq!(change.kind, InstanceChangeKind::ExternalRunners, "{label}");
        assert_eq!(change.changed_members, changed, "{label}");
        let after = file_state(&host);
        assert_eq!(recorded_section(&after), section, "{label}");
        assert_eq!(
            runners_row_on(&after),
            section.as_ref().map(|section| section
                .as_object()
                .is_some_and(|runners| !runners.is_empty())),
            "{label}"
        );
        assert!(
            rows(&after, CONFIG_SELECTION_FACT_KEY)
                .iter()
                .any(|row| text(row, "config_sha256") == Some(change.config_sha256.as_str())),
            "{label}: {after:?}"
        );
        assert!(host.fatal_error().expect("runtime health").is_none());
        drop(client);
        host.close().expect("close the host");

        (host, client) = start_from_file(&root);
        assert_eq!(file_state(&host), after, "{label}: after a restart");
    }
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// (2) A runner added beside anything else is no change this request makes: beside A's entry
// changed, beside a new instance's entry and beside another top-level key, the dry run and the
// apply are `not_single_instance` naming the section, and the Runtime's configuration facts
// stay as they were. The same runner added alone is then applied.
#[test]
fn e1_a2_a_runner_changed_beside_an_instance_or_another_key_is_refused() {
    let root = TempDir::new().expect("tempdir");
    let in_use = file(
        root.path(),
        vec![entry(A, instance_id()), entry(B, instance_id())],
    );
    write(&root.path().join(LIVE), &in_use);
    let (host, client) = start_from_file(&root);
    let section = json!({ONE: runner(root.path(), "one.bin", &[], true)});
    let alone = with_section(&in_use, Some(section.clone()));
    let mut with_a_changed = alone.clone();
    with_a_changed["instances"][0]["start_paused"] = json!(true);
    let mut with_c_added = alone.clone();
    let mut added = entry(C, instance_id());
    added["start_paused"] = json!(true);
    with_c_added["instances"]
        .as_array_mut()
        .expect("the entries")
        .push(added);
    let mut with_a_key = alone.clone();
    with_a_key["frame_retention_dedup_lab"] = json!(true);
    let before = file_state(&host);
    for (ms, label, value) in [
        (11, "A changed", with_a_changed),
        (12, "C added", with_c_added),
        (13, "another top-level key", with_a_key),
    ] {
        for refused in [
            dry_run(&root, &client, ms, &value),
            apply(&root, &client, &value),
        ] {
            assert_eq!(
                refused.expect_err(label),
                InstanceChangeProblem::NotSingleInstance.as_str(),
                "{label}"
            );
        }
        let sha256 = write(&root.path().join(LIVE), &value);
        let refused = client
            .apply_instance_change(&sha256, None, false)
            .expect_err(label)
            .outcome();
        let keys = refused
            .value("keys")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        assert!(
            keys.contains(&json!(EXTERNAL_RUNNERS)),
            "{label}: {refused}"
        );
        assert_eq!(file_state(&host), before, "{label}: nothing changes");
    }
    let change = apply(&root, &client, &alone)
        .unwrap_or_else(|problem| panic!("the runner added alone: {problem}"));
    assert_eq!(change.kind, InstanceChangeKind::ExternalRunners);
    assert_eq!(recorded_section(&file_state(&host)), Some(section));
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// (3) The only runner's program is written over once the Runtime runs, so its digest is no longer
// the one the section names and a reading of the file finds no runner that passes: the subsystem row
// `external_runners` turns off. A fixture C added to the file is still applied without a restart,
// and so is its removal; the row recorded with them says what that reading found.
#[test]
fn e1_a3_an_instance_is_added_and_removed_while_a_runners_program_does_not_pass() {
    let root = TempDir::new().expect("tempdir");
    let section = json!({ONE: runner(root.path(), "one.bin", &[], true)});
    let in_use = with_section(
        &file(root.path(), vec![entry(A, instance_id())]),
        Some(section),
    );
    write(&root.path().join(LIVE), &in_use);
    let (host, client) = start_from_file(&root);
    assert_eq!(runners_row_on(&file_state(&host)), Some(true));
    fs::write(root.path().join("one.bin"), b"updated").expect("the program written over");

    let mut added = entry(C, instance_id());
    added["start_paused"] = json!(true);
    let mut with_c = in_use.clone();
    with_c["instances"]
        .as_array_mut()
        .expect("the entries")
        .push(added);
    for (label, value, kind) in [
        ("C added", &with_c, InstanceChangeKind::Add),
        ("C removed", &in_use, InstanceChangeKind::Remove),
    ] {
        let change = apply(&root, &client, value)
            .unwrap_or_else(|problem| panic!("{label} without a restart: {problem}"));
        assert_eq!(change.kind, kind, "{label}");
        assert_eq!(change.instance_alias.as_deref(), Some(C), "{label}");
        assert_eq!(runners_row_on(&file_state(&host)), Some(false), "{label}");
    }
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}
