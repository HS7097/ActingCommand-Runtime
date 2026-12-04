// SPDX-License-Identifier: AGPL-3.0-only

// #503 INST-DISK (0.12.132; contracts/install-cli.md, "The state disk before a restart"; the
// coordinator's work order after a production update that stopped the Runtime on a state disk with
// about 0.1 GB free, whose new and old starts the Runtime's own capacity admission then refused):
// every installer operation that stops the Runtime and starts it again holds the free space of the
// state root's volume to the configuration's soft line before it pauses, closes or swaps anything,
// and the plan of such an update or rollback judges the same. On the fake host of `fixture.rs`,
// whose free space each test sets (`disk_free`), and its fake Runtime:
// - t1 to t8, one per operation, the free space one byte below the default line (2 GiB): `update
//   apply --stop`, `rollback apply --stop`, the rescue module's `deploy` and `rollback` with a
//   Runtime running (refused in their plan step, and before they detach), `config replace`,
//   `config restore`, `instance add` on its restart path and `instance device` each end
//   `state_disk_low` with the state root, the bytes read and the line; no pause, close or start
//   was asked, nothing detached, and the root's and the state root's files (the journals among
//   them) are as they were;
// - t9: a free space that cannot be read is `state_disk_unreadable`, the read's failure its cause,
//   in the apply and in its plan;
// - t10: at the line exactly the composite update goes on to its end, the state disk read once by
//   the plan and once by the apply;
// - t11: `update plan --preview`, `rollback plan --preview` and the rescue module's `deploy --plan`
//   refuse as the apply does; a plan that changes nothing reads nothing, and neither a plan without
//   `--preview` nor an update without `--stop` reads the disk;
// - t12: a configured `capacity_thresholds.soft_bytes` is the line, above the default and below
//   it; `null` is the default; a member actingd would refuse is `config_unreadable` (`config_key`
//   `capacity_thresholds`) and reads no disk.
// No device, no sleep; every root is a temporary folder with neutral files.

use super::fixture::{BuildSpec, C1, C2, FakeHost, code, live_root, run, tree, word, write_json};
use super::gate_421_inst5;
use super::gate_479_inst_h;
use super::host::Host;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const GIB: u64 = 1024 * 1024 * 1024;
/// The default soft line: `capacity_thresholds` absent.
const SOFT: u64 = 2 * GIB;
/// One byte below it.
const LOW: u64 = SOFT - 1;
/// The hold's reason of the composites the tests apply.
const HOLD: &str = "deploy-disk";

/// A root whose live build is `C1` (adopted), with `C2` kept, a start of `C1` logged after the
/// adopt, and `config` merged into its configuration (`gate_inst2_deploy`'s root).
fn prepared(base: &Path, name: &str, host: &FakeHost, config: Value) -> PathBuf {
    let root = live_root(base, name, &BuildSpec::new(C1));
    if let Value::Object(members) = config {
        let path = root.join("actingd.config.json");
        let mut document: Value =
            serde_json::from_slice(&fs::read(&path).expect("the configuration")).expect("JSON");
        for (member, value) in members {
            document[member] = value;
        }
        write_json(&path, &document);
    }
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
    let open = json!({"schema_version": "actingcommand.outcome.v1", "code": "ledger_opened",
        "category": "info", "values": {"sql_read_ms": 0, "verify_ms": 0, "material_ms": 0,
        "restore_ms": 0, "meta_ms": 10, "tail_ms": 20, "index_ms": 900, "import_ms": 0,
        "timeout_ms": 600_000}});
    let at = host.now_unix_ms();
    fs::write(
        root.join(format!("actingd-{at}.log")),
        format!("OUTCOME actingd: {open}\n"),
    )
    .expect("the previous build's start log");
    root
}

/// The state root the configuration of `root` names, as the installer reads it.
fn state_of(root: &Path) -> PathBuf {
    let config: Value = serde_json::from_slice(
        &fs::read(root.join("actingd.config.json")).expect("the configuration"),
    )
    .expect("JSON");
    PathBuf::from(config["state_root"].as_str().expect("the state root"))
}

/// Sets the configuration's `capacity_thresholds` of `root` to `thresholds`.
fn set_thresholds(root: &Path, thresholds: Value) {
    let path = root.join("actingd.config.json");
    let mut document: Value =
        serde_json::from_slice(&fs::read(&path).expect("the configuration")).expect("JSON");
    document["capacity_thresholds"] = thresholds;
    write_json(&path, &document);
}

/// The `plan_id` of `<verb> plan --root <root> <flag> <commit> --preview`, the plan of the apply
/// with `--stop` (a refused plan carries it too).
fn preview_plan_id(host: &FakeHost, root: &Path, verb: &str, flag: &str, commit: &str) -> String {
    let planned = run(
        host,
        &[
            verb,
            "plan",
            "--root",
            word(root),
            flag,
            commit,
            "--preview",
        ],
    );
    planned
        .members
        .get("plan_id")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("a plan id: {planned:?}"))
        .to_owned()
}

/// `<verb> apply --root <root> <flag> <commit> --plan <plan> --stop --hold <HOLD> --start` and
/// `extra`, `target` being `[verb, flag, commit]`.
fn stop_apply(
    host: &FakeHost,
    root: &Path,
    target: [&str; 3],
    plan: &str,
    extra: &[&str],
) -> super::Answer {
    let [verb, flag, commit] = target;
    let mut words = vec![
        verb,
        "apply",
        "--root",
        word(root),
        flag,
        commit,
        "--plan",
        plan,
        "--stop",
        "--hold",
        HOLD,
        "--start",
    ];
    words.extend_from_slice(extra);
    run(host, &words)
}

/// The update to `C2` while no Runtime runs (its plan, then its apply): the live build `C2`,
/// installed by a journalled operation, so that a rollback goes back to `C1`.
fn updated(host: &FakeHost, root: &Path) {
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
    let applied = run(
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
    );
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
}

/// What a refused operation may not change: the files of the root and of its state root (the
/// writer lock and a staged candidate's part aside), the journals and `current.json` among them;
/// the fake Runtime's calls (every pause, resume, close and start) and batches of pauses; the
/// detached runs.
#[derive(Debug, PartialEq)]
struct Seen {
    files: BTreeMap<String, Vec<u8>>,
    calls: Vec<String>,
    batches: Vec<Vec<String>>,
    detached: Vec<Vec<String>>,
}

fn seen(host: &FakeHost, root: &Path) -> Seen {
    let mut files = tree(root)
        .into_iter()
        .filter(|(name, _)| !name.ends_with(".part") && !name.ends_with("writer.lock"))
        .collect::<BTreeMap<_, _>>();
    for (name, bytes) in tree(&state_of(root)) {
        if !name.ends_with(".part") {
            files.insert(format!("state/{name}"), bytes);
        }
    }
    Seen {
        files,
        calls: host.runtime.calls.borrow().clone(),
        batches: host.runtime.batches.borrow().clone(),
        detached: host.detached.borrow().clone(),
    }
}

/// The values of an answer's outcome.
fn values_of(answer: &super::Answer) -> Value {
    Value::Object(answer.outcome.values().clone())
}

fn top_code(line: &Value) -> &str {
    line["outcome"]["code"].as_str().unwrap_or_default()
}

/// The names of the steps of a rescue answer, in order.
fn step_names(line: &Value) -> Vec<&str> {
    line["steps"]
        .as_array()
        .map(|steps| {
            steps
                .iter()
                .filter_map(|step| step["step"].as_str())
                .collect()
        })
        .unwrap_or_default()
}

/// The refusal `state_disk_low` of `operation` (`code` and `values` its outcome's): the state root,
/// the bytes read and the line.
fn assert_low(code: &str, values: &Value, operation: &str, state: &Path, free: u64, line: u64) {
    assert_eq!(code, "install_command_refused", "{values}");
    assert_eq!(values["operation"], operation, "{values}");
    assert_eq!(values["install_refusal"], "state_disk_low", "{values}");
    assert_eq!(values["path"], json!(state.to_string_lossy()), "{values}");
    assert_eq!(values["free_bytes"], json!(free), "{values}");
    assert_eq!(values["limit_bytes"], json!(line), "{values}");
}

/// The refusal `state_disk_unreadable` of `operation`: the state root and the line, no bytes.
fn assert_unreadable(code: &str, values: &Value, operation: &str, state: &Path, line: u64) {
    assert_eq!(code, "install_command_refused", "{values}");
    assert_eq!(values["operation"], operation, "{values}");
    assert_eq!(
        values["install_refusal"], "state_disk_unreadable",
        "{values}"
    );
    assert_eq!(values["path"], json!(state.to_string_lossy()), "{values}");
    assert_eq!(values["limit_bytes"], json!(line), "{values}");
    assert!(values.get("free_bytes").is_none(), "{values}");
}

// t1: `update apply --stop` below the line refuses before the hold, with the plan; so does its
// `--detach`, before it detaches.
#[test]
fn instdisk_t1_update_apply_with_stop_below_the_line_refuses_before_the_hold() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "update", &host, json!({}));
    host.runtime.boot(&["node.a", "node.b"]);
    let plan = preview_plan_id(&host, &root, "update", "--build", C2);
    host.disk_free.set(Some(LOW));
    let state = state_of(&root);
    let before = seen(&host, &root);

    let refused = stop_apply(&host, &root, ["update", "--build", C2], &plan, &[]);
    assert_low(
        code(&refused),
        &values_of(&refused),
        "install_update_apply",
        &state,
        LOW,
        SOFT,
    );
    assert_eq!(
        refused.members.get("plan_id").and_then(Value::as_str),
        Some(plan.as_str()),
        "the plan comes with the refusal: {refused:?}"
    );
    assert_eq!(host.disk_reads.borrow().last(), Some(&state));
    assert_eq!(
        seen(&host, &root),
        before,
        "nothing paused, closed or swapped"
    );

    let refused = stop_apply(
        &host,
        &root,
        ["update", "--build", C2],
        &plan,
        &["--detach"],
    );
    assert_low(
        code(&refused),
        &values_of(&refused),
        "install_update_apply",
        &state,
        LOW,
        SOFT,
    );
    assert_eq!(seen(&host, &root), before, "nothing detached, no log");
}

// t2: `rollback apply --stop` below the line refuses before the gate and the hold.
#[test]
fn instdisk_t2_rollback_apply_with_stop_below_the_line_refuses_before_the_gate() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "rollback", &host, json!({}));
    updated(&host, &root);
    host.runtime.boot(&["node.a"]);
    let plan = preview_plan_id(&host, &root, "rollback", "--to", C1);
    host.disk_free.set(Some(LOW));
    let state = state_of(&root);
    let before = seen(&host, &root);

    let refused = stop_apply(&host, &root, ["rollback", "--to", C1], &plan, &[]);
    assert_low(
        code(&refused),
        &values_of(&refused),
        "install_rollback_apply",
        &state,
        LOW,
        SOFT,
    );
    assert!(
        !refused.members.contains_key("gate"),
        "refused before the gate: {refused:?}"
    );
    assert_eq!(
        seen(&host, &root),
        before,
        "nothing paused, closed or swapped"
    );
}

// t3: the rescue module's `deploy` with a Runtime running refuses in its plan step, as does its
// `--plan`, and before it detaches.
#[test]
fn instdisk_t3_deploy_with_a_runtime_refuses_in_its_plan_and_before_it_detaches() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "deploy", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    host.disk_free.set(Some(LOW));
    let state = state_of(&root);
    let before = seen(&host, &root);

    for (params, operation) in [
        (json!({"target": C2}), "install_update_plan"),
        (json!({"target": C2, "plan": true}), "install_update_plan"),
        (json!({"target": C2, "detach": true}), "install_deploy"),
    ] {
        let (line, exit) = gate_479_inst_h::rescue_line(&host, &root, "deploy", params);
        assert_eq!(exit, 1, "{line}");
        assert_low(
            top_code(&line),
            &line["outcome"]["values"],
            operation,
            &state,
            LOW,
            SOFT,
        );
        if operation == "install_update_plan" {
            assert_eq!(step_names(&line), ["stage"], "{line}");
        }
        assert_eq!(seen(&host, &root), before, "{line}");
    }
}

// t4: the rescue module's `rollback` with a Runtime running refuses in its plan step, as does its
// `--plan`, and before it detaches.
#[test]
fn instdisk_t4_rollback_row_with_a_runtime_refuses_in_its_plan_and_before_it_detaches() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "rescue-rollback", &host, json!({}));
    updated(&host, &root);
    host.runtime.boot(&["node.a"]);
    host.disk_free.set(Some(LOW));
    let state = state_of(&root);
    let before = seen(&host, &root);

    for (params, operation) in [
        (json!({}), "install_rollback_plan"),
        (json!({"plan": true}), "install_rollback_plan"),
        (json!({"detach": true}), "install_rollback_apply"),
    ] {
        let (line, exit) = gate_479_inst_h::rescue_line(&host, &root, "rollback", params);
        assert_eq!(exit, 1, "{line}");
        assert_low(
            top_code(&line),
            &line["outcome"]["values"],
            operation,
            &state,
            LOW,
            SOFT,
        );
        assert_eq!(seen(&host, &root), before, "{line}");
    }
}

/// A candidate of the configuration of `root`: its document in other bytes (compact JSON).
fn candidate_of(base: &Path, root: &Path) -> PathBuf {
    let candidate = base.join("candidate.json");
    let document: Value = serde_json::from_slice(
        &fs::read(root.join("actingd.config.json")).expect("the configuration"),
    )
    .expect("JSON");
    fs::write(&candidate, serde_json::to_vec(&document).expect("JSON")).expect("the candidate");
    candidate
}

// t5: `config replace` with a Runtime running refuses after its check-config, before the hold.
#[test]
fn instdisk_t5_config_replace_below_the_line_refuses_before_the_hold() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "replace", &host);
    let candidate = candidate_of(temp.path(), &root);
    host.disk_free.set(Some(LOW));
    let state = state_of(&root);
    let before = seen(&host, &root);

    let (line, exit) = gate_479_inst_h::rescue_line(
        &host,
        &root,
        "config replace",
        json!({"file": word(&candidate)}),
    );
    assert_eq!(exit, 1, "{line}");
    assert_low(
        top_code(&line),
        &line["outcome"]["values"],
        "install_config_replace",
        &state,
        LOW,
        SOFT,
    );
    assert_eq!(step_names(&line), ["check_config"], "{line}");
    assert_eq!(
        seen(&host, &root),
        before,
        "nothing held, closed or swapped"
    );
}

// t6: `config restore` with a Runtime running refuses before the hold.
#[test]
fn instdisk_t6_config_restore_below_the_line_refuses_before_the_hold() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "restore", &host);
    // The restart of the replace below registers no instance the configuration does not name.
    host.runtime.registers_at_start.borrow_mut().clear();
    let candidate = candidate_of(temp.path(), &root);
    let (replaced, exit) = gate_479_inst_h::rescue_line(
        &host,
        &root,
        "config replace",
        json!({"file": word(&candidate)}),
    );
    assert_eq!(exit, 0, "{replaced}");
    let backup = replaced["backup"].as_str().expect("the backup").to_owned();
    host.disk_free.set(Some(LOW));
    let state = state_of(&root);
    let before = seen(&host, &root);

    let (line, exit) =
        gate_479_inst_h::rescue_line(&host, &root, "config restore", json!({"backup": backup}));
    assert_eq!(exit, 1, "{line}");
    assert_low(
        top_code(&line),
        &line["outcome"]["values"],
        "install_config_restore",
        &state,
        LOW,
        SOFT,
    );
    assert_eq!(
        seen(&host, &root),
        before,
        "nothing held, closed or swapped"
    );
}

// t7: `instance add` on its restart path (a Runtime that does not apply an added instance)
// refuses before the hold.
#[test]
fn instdisk_t7_instance_add_on_its_restart_path_refuses_before_the_hold() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_421_inst5::running(temp.path(), "add", &host);
    host.disk_free.set(Some(LOW));
    let state = state_of(&root);
    let before = seen(&host, &root);

    let (line, exit) = gate_421_inst5::add(&host, &root, gate_421_inst5::ADDED, 2);
    assert_eq!(exit, 1, "{line}");
    assert_low(
        top_code(&line),
        &line["outcome"]["values"],
        "install_instance_add",
        &state,
        LOW,
        SOFT,
    );
    assert_eq!(step_names(&line), ["check_config"], "{line}");
    assert_eq!(
        seen(&host, &root),
        before,
        "nothing held, closed or swapped"
    );
}

// t8: `instance device` refuses before the hold; the private binding file is as it was.
#[test]
fn instdisk_t8_instance_device_below_the_line_refuses_before_the_hold() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = gate_479_inst_h::running(temp.path(), "device", &host);
    host.disk_free.set(Some(LOW));
    let state = state_of(&root);
    let before = seen(&host, &root);

    let (line, exit) = gate_479_inst_h::rescue_line(
        &host,
        &root,
        "instance device",
        gate_479_inst_h::to_handset(json!({})),
    );
    assert_eq!(exit, 1, "{line}");
    assert_low(
        top_code(&line),
        &line["outcome"]["values"],
        "install_instance_device",
        &state,
        LOW,
        SOFT,
    );
    assert_eq!(
        seen(&host, &root),
        before,
        "nothing held, closed or swapped"
    );
}

// t9: a free space that cannot be read refuses, the read's failure as the cause, in the apply and
// in its plan.
#[test]
fn instdisk_t9_a_free_space_that_cannot_be_read_refuses() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "unreadable", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    let plan = preview_plan_id(&host, &root, "update", "--build", C2);
    host.disk_free.set(None);
    let state = state_of(&root);
    let before = seen(&host, &root);

    let refused = stop_apply(&host, &root, ["update", "--build", C2], &plan, &[]);
    assert_unreadable(
        code(&refused),
        &values_of(&refused),
        "install_update_apply",
        &state,
        SOFT,
    );
    let cause = refused
        .outcome
        .causes()
        .first()
        .map(|link| link.outcome().code().as_str().to_owned());
    assert_eq!(cause.as_deref(), Some("foreign_os_error"), "{refused:?}");

    let planned = run(
        &host,
        &[
            "update",
            "plan",
            "--root",
            word(&root),
            "--build",
            C2,
            "--preview",
        ],
    );
    assert_unreadable(
        code(&planned),
        &values_of(&planned),
        "install_update_plan",
        &state,
        SOFT,
    );
    assert_eq!(
        seen(&host, &root),
        before,
        "nothing paused, closed or swapped"
    );
}

// t10: at the line exactly, the composite update goes on to its end; the plan and the apply each
// read the state root's volume once.
#[test]
fn instdisk_t10_at_the_line_the_composite_update_goes_on() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "enough", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    host.disk_free.set(Some(SOFT));
    let state = state_of(&root);

    let planned = run(
        &host,
        &[
            "update",
            "plan",
            "--root",
            word(&root),
            "--build",
            C2,
            "--preview",
        ],
    );
    assert_eq!(code(&planned), "install_command_done", "{planned:?}");
    let plan = planned
        .members
        .get("plan_id")
        .and_then(Value::as_str)
        .expect("a plan id")
        .to_owned();
    let applied = stop_apply(&host, &root, ["update", "--build", C2], &plan, &[]);
    assert_eq!(code(&applied), "install_command_done", "{applied:?}");
    assert_eq!(
        values_of(&applied)["operation"],
        "install_update_apply",
        "{applied:?}"
    );
    assert_eq!(*host.disk_reads.borrow(), [state.clone(), state]);
    let calls = host.runtime.calls.borrow().clone();
    let spawn = format!("spawn {C2}");
    assert!(calls.iter().any(|call| call == "shutdown"), "{calls:?}");
    assert!(calls.contains(&spawn), "{calls:?}");
}

// t11: the plan alone judges as its apply; a plan that changes nothing, a plan without `--preview`
// and an update without `--stop` read nothing.
#[test]
fn instdisk_t11_the_plan_alone_judges_as_its_apply() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "plan", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    host.disk_free.set(Some(LOW));
    let state = state_of(&root);
    let before = seen(&host, &root);

    for (verb, flag, commit, operation) in [
        ("update", "--build", C2, "install_update_plan"),
        ("rollback", "--to", C2, "install_rollback_plan"),
    ] {
        let planned = run(
            &host,
            &[
                verb,
                "plan",
                "--root",
                word(&root),
                flag,
                commit,
                "--preview",
            ],
        );
        assert_low(
            code(&planned),
            &values_of(&planned),
            operation,
            &state,
            LOW,
            SOFT,
        );
        assert!(
            planned.members.get("plan_id").is_some_and(Value::is_string),
            "the plan comes with the refusal: {planned:?}"
        );
    }
    let (line, exit) =
        gate_479_inst_h::rescue_line(&host, &root, "deploy", json!({"target": C2, "plan": true}));
    assert_eq!(exit, 1, "{line}");
    assert_low(
        top_code(&line),
        &line["outcome"]["values"],
        "install_update_plan",
        &state,
        LOW,
        SOFT,
    );
    assert_eq!(seen(&host, &root), before, "a plan writes nothing");

    // The live build as the target: nothing changes, so nothing stops and nothing is read.
    let reads = host.disk_reads.borrow().len();
    let planned = run(
        &host,
        &[
            "update",
            "plan",
            "--root",
            word(&root),
            "--build",
            C1,
            "--preview",
        ],
    );
    assert_eq!(code(&planned), "install_command_done", "{planned:?}");
    assert_eq!(host.disk_reads.borrow().len(), reads);

    // No Runtime: the plan without `--preview` and the apply without `--stop` stop nothing and
    // read nothing; the update goes on.
    host.runtime.running.set(false);
    updated(&host, &root);
    assert_eq!(host.disk_reads.borrow().len(), reads);
}

// t12: the configured soft line is the line; `null` is the default; a member actingd would refuse
// is `config_unreadable` and reads no disk.
#[test]
fn instdisk_t12_the_configured_line_is_the_line() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(
        temp.path(),
        "line",
        &host,
        json!({"capacity_thresholds": {"hard_bytes": GIB, "soft_bytes": 3 * GIB}}),
    );
    host.runtime.boot(&["node.a"]);
    let state = state_of(&root);
    let preview = |host: &FakeHost| {
        run(
            host,
            &[
                "update",
                "plan",
                "--root",
                word(&root),
                "--build",
                C2,
                "--preview",
            ],
        )
    };

    // 2.5 GiB free: above the default line, below the configured one.
    host.disk_free.set(Some(5 * GIB / 2));
    let refused = preview(&host);
    assert_low(
        code(&refused),
        &values_of(&refused),
        "install_update_plan",
        &state,
        5 * GIB / 2,
        3 * GIB,
    );

    // A line below the default: 1.5 GiB free passes it.
    set_thresholds(&root, json!({"hard_bytes": GIB / 4, "soft_bytes": GIB}));
    host.disk_free.set(Some(3 * GIB / 2));
    let planned = preview(&host);
    assert_eq!(code(&planned), "install_command_done", "{planned:?}");

    // `null` is the default line.
    set_thresholds(&root, Value::Null);
    let refused = preview(&host);
    assert_low(
        code(&refused),
        &values_of(&refused),
        "install_update_plan",
        &state,
        3 * GIB / 2,
        SOFT,
    );

    // Lines actingd would refuse: the configuration's refusal, and no disk read.
    for (case, thresholds) in [
        ("no hard line", json!({"soft_bytes": GIB})),
        (
            "hard not below soft",
            json!({"hard_bytes": 3 * GIB, "soft_bytes": GIB}),
        ),
        (
            "not an integer",
            json!({"hard_bytes": GIB, "soft_bytes": "3"}),
        ),
    ] {
        set_thresholds(&root, thresholds);
        let reads = host.disk_reads.borrow().len();
        let refused = preview(&host);
        assert_eq!(
            code(&refused),
            "install_command_refused",
            "{case}: {refused:?}"
        );
        let values = values_of(&refused);
        assert_eq!(values["install_refusal"], "config_unreadable", "{case}");
        assert_eq!(values["config_key"], "capacity_thresholds", "{case}");
        assert!(
            values["path"]
                .as_str()
                .is_some_and(|path| path.ends_with("actingd.config.json")),
            "{case}: {values}"
        );
        assert_eq!(host.disk_reads.borrow().len(), reads, "{case}");
    }
}
