// SPDX-License-Identifier: AGPL-3.0-only

// INSTALL-BUSY (the coordinator's ruling of 12-14, HR1 to HR4 and IH1 to IH4;
// contracts/install-cli.md, "Formal stop, start and the hold" (`release-hold`) and "Running
// images"), on the fake host of `fixture.rs`, its fake Runtime and its fake clock. A run that takes
// an instance's device as the release asks it (`FakeRuntime::device_held_at_resume`) makes the
// Runtime refuse that resume `lease_queue_expired` after its own wait.
// - `ib_hr_release_hold_asks_every_instance_and_names_the_busy_one`: `release-hold` of two
//   instances, the first refused for its busy device: the second is still asked and handed back;
//   `instances_not_idle` names the first (`hold_reason`, `aliases`, `count`, `lease_queue_expired`
//   its cause), the hold kept on it, its `release` naming `resumed` and `unreleased`;
// - `ib_hr_a_composites_release_asks_every_instance_and_names_the_busy_one`: the same at the end of
//   a composite update (`--stop --hold --start`, the hold released at its end): the update is done
//   on disk and running, the release refused the same way;
// - `ib_hr_a_resume_no_runtime_answered_is_runtime_not_running`: with no Runtime, `release-hold`
//   refuses `runtime_not_running` and asks nothing; a resume whose receipt never came back is
//   `runtime_not_running` naming its instance, the next instance still asked and handed back;
// - `ib_hr_another_refusal_of_an_answering_runtime_is_hold_release_refused`: a resume an answering
//   Runtime refused otherwise is `hold_release_refused` naming its instance, the Runtime's refusal
//   its cause; a busy instance beside it is its `related` link `instances_not_idle`; the third
//   instance is handed back;
// - `ib_ih_a_running_helper_is_renamed_aside_by_update_plan_and_apply`: the helper `acib.exe`
//   running while the plan replaces it: `update plan` does not refuse and lists it in
//   `running.renamed_helpers` (not `running.renamed`, no MCP client to reconnect); apply swaps it,
//   the old file kept aside, and notes no `mcp_clients_on_previous_build`;
// - `ib_ih_a_running_adb_gate_is_renamed_aside`: the adb gate running while the plan replaces it is one
//   of `running.renamed_helpers` and blocks nothing;
// - `ib_ih_a_composite_runs_through_with_a_helper_running`: a composite update with the helper
//   running is done, its hold released;
// - `ib_ih_the_rollback_gate_is_not_blocked_by_a_running_helper`: a composite whose new build fails
//   a check rolls back with the helper running: the gate passes, `deploy_rolled_back`;
// - `ib_ih_adb_and_any_other_running_image_still_block`: `adb.exe` and another image that would
//   change still refuse `running_image_blocks` (`update plan` and a composite's open, nothing
//   paused), the helper beside them listed as renamed aside.
// Every id is neutral; no game is named.

use super::fixture::{BuildSpec, C1, C2, FakeHost, code, live_root, run, word, write_json};
use super::host::{Host, RunningImage};
use actingcommand_contract::outcome::{CauseRelation, Outcome};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The short-lived helper, a file of `tools\`.
const HELPER: &str = "acib.exe";
/// How long (fake ms) the run that takes a device holds it from the resume asked of it: past the
/// Runtime's own wait of a resume's reconnect turn.
const HELD_MS: u64 = 60_000;

const _: () = assert!(HELD_MS > actingcommand_contract::CONNECTION_PREPARATION_CLAIM_WAIT_MS);

fn text<'a>(answer: &'a super::Answer, key: &str) -> Option<&'a str> {
    answer.outcome.value(key).and_then(Value::as_str)
}

fn assert_done(answer: &super::Answer, operation: &str) {
    assert_eq!(code(answer), "install_command_done", "{answer:?}");
    assert_eq!(text(answer, "operation"), Some(operation), "{answer:?}");
}

fn assert_refused(answer: &super::Answer, operation: &str, why: &str) {
    assert_eq!(code(answer), "install_command_refused", "{answer:?}");
    assert_eq!(text(answer, "operation"), Some(operation), "{answer:?}");
    assert_eq!(text(answer, "install_refusal"), Some(why), "{answer:?}");
}

/// The outcomes linked below `outcome` with `relation`, in order.
fn linked(outcome: &Outcome, relation: CauseRelation) -> Vec<&Outcome> {
    outcome
        .causes()
        .iter()
        .filter(|link| *link.relation() == relation)
        .map(|link| link.outcome())
        .collect()
}

/// The codes of the outcomes linked below `outcome` with `relation`, in order.
fn linked_codes(outcome: &Outcome, relation: CauseRelation) -> Vec<String> {
    linked(outcome, relation)
        .iter()
        .map(|link| link.code().as_str().to_owned())
        .collect()
}

/// Every call of the fake Runtime that starts with `prefix`.
fn calls_of(host: &FakeHost, prefix: &str) -> Vec<String> {
    host.runtime
        .calls
        .borrow()
        .iter()
        .filter(|call| call.starts_with(prefix))
        .cloned()
        .collect()
}

/// A neutral build `commit` whose `tools\` also holds the helper, with bytes of its own.
fn with_helper(commit: &str) -> BuildSpec {
    let mut build = BuildSpec::new(commit);
    build.tools.files.push((
        HELPER.to_owned(),
        format!("neutral helper {commit}").into_bytes(),
    ));
    build
}

/// A root whose live build is `live` (adopted), with `target` kept (staged from its release folder
/// as a local build), `config` merged into its configuration, and a start of the live build logged
/// after the adopt (its own open, for the rollback gate).
fn prepared(
    base: &Path,
    name: &str,
    host: &FakeHost,
    builds: (&BuildSpec, &BuildSpec),
    config: Value,
) -> PathBuf {
    let (live, target) = builds;
    let root = live_root(base, name, live);
    if let Value::Object(members) = config {
        let path = root.join("actingd.config.json");
        let mut document: Value =
            serde_json::from_slice(&fs::read(&path).expect("the configuration")).expect("JSON");
        for (member, value) in members {
            document[member] = value;
        }
        write_json(&path, &document);
    }
    assert_done(
        &run(host, &["adopt", "--root", word(&root)]),
        "install_adopt",
    );
    let release = base.join(format!("{name}-release"));
    target.write_release(&release);
    assert_done(
        &run(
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
        ),
        "install_release_stage",
    );
    let open = json!({"schema_version": "actingcommand.outcome.v1", "code": "ledger_opened",
        "category": "info", "values": {"sql_read_ms": 0, "verify_ms": 0, "material_ms": 0,
        "restore_ms": 0, "meta_ms": 10, "tail_ms": 20, "index_ms": 900, "import_ms": 0,
        "timeout_ms": 600_000}});
    let at = host.now_unix_ms();
    fs::write(
        root.join(format!("actingd-{at}.log")),
        format!("OUTCOME actingd: {open}\n"),
    )
    .expect("the live build's start log");
    root
}

fn state_of(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join("install").join("state.json")).expect("state.json"))
        .expect("state JSON")
}

/// A running image of the file `relative` (`/` separators) of `root`, as the process probe names it.
fn image(root: &Path, relative: &str, pid: u32) -> RunningImage {
    let plain = super::files::plain(&fs::canonicalize(root).expect("the canonical root"));
    RunningImage {
        pid,
        path: format!("{plain}\\{}", relative.replace('/', "\\")),
        mcp_serve: false,
        parent_pid: None,
    }
}

/// The pids of a list of running images as an answer lists them.
fn pids(list: &Value) -> Vec<u64> {
    list.as_array()
        .map(|rows| rows.iter().filter_map(|row| row["pid"].as_u64()).collect())
        .unwrap_or_default()
}

/// The `install_caveat` of every `install_caveat_noted` link of the answer's outcome.
fn caveats(answer: &super::Answer) -> Vec<String> {
    answer
        .outcome
        .causes()
        .iter()
        .map(|link| link.outcome())
        .filter(|link| link.code().as_str() == "install_caveat_noted")
        .filter_map(|link| link.value("install_caveat").and_then(Value::as_str))
        .map(str::to_owned)
        .collect()
}

/// `release-hold` of `reason` on `root`, as the installer's own face runs it.
fn release_hold(host: &FakeHost, root: &Path, reason: &str) -> super::Answer {
    run(
        host,
        &["release-hold", "--root", word(root), "--reason", reason],
    )
}

/// A composite update to `C2`: planned with `--preview` (the Runtime runs), applied with `--stop
/// --hold <reason> --start`.
fn composite(host: &FakeHost, root: &Path, reason: &str) -> super::Answer {
    let planned = run(
        host,
        &[
            "update",
            "plan",
            "--root",
            word(root),
            "--build",
            C2,
            "--preview",
        ],
    );
    assert_done(&planned, "install_update_plan");
    let plan_id = planned.members["plan_id"]
        .as_str()
        .expect("a plan id")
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
            plan_id.as_str(),
            "--stop",
            "--hold",
            reason,
            "--start",
        ],
    )
}

/// Asserts `answer` refused `instances_not_idle` of `operation` for `alias` alone, the hold
/// `reason`, caused by the Runtime's `lease_queue_expired`; the hold kept on it, its `release`
/// naming `resumed` the instances handed back.
fn assert_busy(
    answer: &super::Answer,
    operation: &str,
    reason: &str,
    alias: &str,
    resumed: &[&str],
) {
    assert_refused(answer, operation, "instances_not_idle");
    assert_eq!(answer.outcome.value("aliases"), Some(&json!([alias])));
    assert_eq!(answer.outcome.value("count"), Some(&json!(1)));
    assert_eq!(text(answer, "hold_reason"), Some(reason));
    assert_eq!(
        linked_codes(&answer.outcome, CauseRelation::CausedBy),
        ["lease_queue_expired"],
        "{answer:?}"
    );
    assert!(
        !format!("{answer:?}").contains("runtime_not_running"),
        "{answer:?}"
    );
    let hold = &answer.members["hold"];
    assert_eq!(hold["reason"], reason, "{answer:?}");
    assert_eq!(hold["kept"], json!(true), "{answer:?}");
    assert_eq!(hold["release"]["resumed"], json!(resumed), "{answer:?}");
    assert_eq!(hold["release"]["unreleased"], json!([alias]), "{answer:?}");
    assert_eq!(
        answer.members["next"]["release_hold"][5], reason,
        "{answer:?}"
    );
}

// HR1, HR2: `release-hold` of A and B, A's device taken by a run as A is asked. A is refused
// `lease_queue_expired`; B is still asked and handed back. The answer is `instances_not_idle` naming
// A, never `runtime_not_running`; the hold stays on A.
#[test]
fn ib_hr_release_hold_asks_every_instance_and_names_the_busy_one() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (live, target) = (BuildSpec::new(C1), BuildSpec::new(C2));
    let root = prepared(temp.path(), "busy", &host, (&live, &target), json!({}));
    host.runtime.boot(&["node.a", "node.b"]);
    host.runtime.pause_as("node.a", "deploy-busy");
    host.runtime.pause_as("node.b", "deploy-busy");
    host.runtime
        .device_held_at_resume
        .borrow_mut()
        .insert("node.a".to_owned(), HELD_MS);

    let released = release_hold(&host, &root, "deploy-busy");
    assert_busy(
        &released,
        "install_release_hold",
        "deploy-busy",
        "node.a",
        &["node.b"],
    );
    assert_eq!(
        calls_of(&host, "resume "),
        ["resume node.a refused", "resume node.b"]
    );
    assert_eq!(
        host.runtime.pause_of("node.a").as_deref(),
        Some("deploy-busy")
    );
    assert_eq!(host.runtime.pause_of("node.b"), None);
}

// HR1, HR2: a composite update of A and B whose hold is released at its end
// (`install.hold_after_start` false); a run takes A's device as the release asks A. The update is
// done on disk and the new build runs; the release asks B after A's refusal and hands it back, and
// the composite ends `instances_not_idle` naming A, the hold kept on it.
#[test]
fn ib_hr_a_composites_release_asks_every_instance_and_names_the_busy_one() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (live, target) = (BuildSpec::new(C1), BuildSpec::new(C2));
    let root = prepared(
        temp.path(),
        "composite-busy",
        &host,
        (&live, &target),
        json!({"install": {"hold_after_start": false}}),
    );
    host.runtime.boot(&["node.a", "node.b"]);
    host.runtime
        .device_held_at_resume
        .borrow_mut()
        .insert("node.a".to_owned(), HELD_MS);

    let answer = composite(&host, &root, "deploy-busy");
    assert_busy(
        &answer,
        "install_update_apply",
        "deploy-busy",
        "node.a",
        &["node.b"],
    );
    assert_eq!(state_of(&root)["live"]["commit"], C2);
    assert!(host.runtime.running.get());
    assert_eq!(*host.runtime.build.borrow(), C2);
    assert_eq!(
        calls_of(&host, "resume "),
        ["resume node.a refused", "resume node.b"]
    );
    assert_eq!(
        host.runtime.pause_of("node.a").as_deref(),
        Some("deploy-busy")
    );
    assert_eq!(host.runtime.pause_of("node.b"), None);
}

// HR2: no Runtime running: `release-hold` refuses `runtime_not_running` and asks nothing. A Runtime
// that answers the status but whose answer to A's resume never comes back (the connection lost
// before the receipt): `runtime_not_running` naming A, the client's failure its cause; B is still
// asked and handed back.
#[test]
fn ib_hr_a_resume_no_runtime_answered_is_runtime_not_running() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (live, target) = (BuildSpec::new(C1), BuildSpec::new(C2));
    let root = prepared(
        temp.path(),
        "unanswered",
        &host,
        (&live, &target),
        json!({}),
    );
    host.runtime.boot(&["node.a", "node.b"]);
    host.runtime.pause_as("node.a", "deploy-lost");
    host.runtime.pause_as("node.b", "deploy-lost");

    host.runtime.running.set(false);
    let refused = release_hold(&host, &root, "deploy-lost");
    assert_refused(&refused, "install_release_hold", "runtime_not_running");
    assert!(calls_of(&host, "resume ").is_empty());

    host.runtime.running.set(true);
    host.runtime
        .unanswered_resume
        .borrow_mut()
        .push("node.a".to_owned());
    let released = release_hold(&host, &root, "deploy-lost");
    assert_refused(&released, "install_release_hold", "runtime_not_running");
    assert_eq!(text(&released, "alias"), Some("node.a"), "{released:?}");
    assert_eq!(
        linked(&released.outcome, CauseRelation::CausedBy).len(),
        1,
        "{released:?}"
    );
    assert!(
        linked(&released.outcome, CauseRelation::Related).is_empty(),
        "{released:?}"
    );
    assert_eq!(
        calls_of(&host, "resume "),
        ["resume node.a unanswered", "resume node.b"]
    );
    assert_eq!(
        host.runtime.pause_of("node.a").as_deref(),
        Some("deploy-lost")
    );
    assert_eq!(host.runtime.pause_of("node.b"), None);
    let hold = &released.members["hold"];
    assert_eq!(hold["kept"], json!(true), "{released:?}");
    assert_eq!(
        hold["release"]["resumed"],
        json!(["node.b"]),
        "{released:?}"
    );
    assert_eq!(
        hold["release"]["unreleased"],
        json!(["node.a"]),
        "{released:?}"
    );
}

// HR2: `release-hold` of A, B and C. The answering Runtime refuses A's resume otherwise than for a
// busy device (its expected pause no longer the one it shows); a run takes B's device as B is
// asked; C is handed back. The answer is `hold_release_refused` naming A, the Runtime's refusal its
// cause, with B's `instances_not_idle` as its `related` link: every pause not handed back is named.
#[test]
fn ib_hr_another_refusal_of_an_answering_runtime_is_hold_release_refused() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (live, target) = (BuildSpec::new(C1), BuildSpec::new(C2));
    let root = prepared(temp.path(), "refused", &host, (&live, &target), json!({}));
    host.runtime.boot(&["node.a", "node.b", "node.c"]);
    for alias in ["node.a", "node.b", "node.c"] {
        host.runtime.pause_as(alias, "deploy-refused");
    }
    host.runtime
        .refuse_resume
        .borrow_mut()
        .push("node.a".to_owned());
    host.runtime
        .device_held_at_resume
        .borrow_mut()
        .insert("node.b".to_owned(), HELD_MS);

    let released = release_hold(&host, &root, "deploy-refused");
    assert_refused(&released, "install_release_hold", "hold_release_refused");
    assert_eq!(text(&released, "alias"), Some("node.a"), "{released:?}");
    assert_eq!(
        linked_codes(&released.outcome, CauseRelation::CausedBy),
        ["scheduling_pause_revision_mismatch"],
        "{released:?}"
    );
    let related = linked(&released.outcome, CauseRelation::Related);
    assert_eq!(related.len(), 1, "{released:?}");
    assert_eq!(
        related[0].value("install_refusal"),
        Some(&json!("instances_not_idle")),
        "{released:?}"
    );
    assert_eq!(related[0].value("aliases"), Some(&json!(["node.b"])));
    assert_eq!(
        linked_codes(related[0], CauseRelation::CausedBy),
        ["lease_queue_expired"]
    );
    assert_eq!(
        calls_of(&host, "resume "),
        [
            "resume node.a mismatched",
            "resume node.b refused",
            "resume node.c"
        ]
    );
    for alias in ["node.a", "node.b"] {
        assert_eq!(
            host.runtime.pause_of(alias).as_deref(),
            Some("deploy-refused")
        );
    }
    assert_eq!(host.runtime.pause_of("node.c"), None);
    let hold = &released.members["hold"];
    assert_eq!(hold["kept"], json!(true), "{released:?}");
    assert_eq!(
        hold["release"]["resumed"],
        json!(["node.c"]),
        "{released:?}"
    );
    assert_eq!(
        hold["release"]["unreleased"],
        json!(["node.a", "node.b"]),
        "{released:?}"
    );
}

// IH1: the helper runs while an update replaces it, the Runtime stopped. `update plan` does not
// refuse: it lists the helper in `running.renamed_helpers`, never in `running.renamed` or
// `running.blocked`, and asks no MCP client to reconnect. Apply swaps it, the running file renamed
// aside and kept, and notes no `mcp_clients_on_previous_build`.
#[test]
fn ib_ih_a_running_helper_is_renamed_aside_by_update_plan_and_apply() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (live, target) = (with_helper(C1), with_helper(C2));
    let root = prepared(temp.path(), "helper", &host, (&live, &target), json!({}));
    host.processes
        .replace(vec![image(&root, &format!("tools/{HELPER}"), 91)]);

    let planned = run(
        &host,
        &["update", "plan", "--root", word(&root), "--build", C2],
    );
    assert_done(&planned, "install_update_plan");
    let running = &planned.members["running"];
    assert_eq!(pids(&running["renamed_helpers"]), [91], "{planned:?}");
    assert_eq!(running["renamed"], json!([]), "{planned:?}");
    assert_eq!(running["blocked"], json!([]), "{planned:?}");
    assert_eq!(
        planned.members["notice"]["mcp_clients_reconnect"],
        json!(false)
    );
    let plan_id = planned.members["plan_id"]
        .as_str()
        .expect("a plan id")
        .to_owned();

    let applied = run(
        &host,
        &[
            "update",
            "apply",
            "--root",
            word(&root),
            "--build",
            C2,
            "--plan",
            plan_id.as_str(),
        ],
    );
    assert_done(&applied, "install_update_apply");
    assert_eq!(applied.members["running_renamed"], json!([]), "{applied:?}");
    assert!(
        !caveats(&applied)
            .iter()
            .any(|caveat| caveat == "mcp_clients_on_previous_build"),
        "{applied:?}"
    );
    let tools = root.join("tools");
    assert_eq!(
        fs::read(tools.join(HELPER)).expect("the helper"),
        format!("neutral helper {C2}").into_bytes()
    );
    let kept = fs::read_dir(&tools)
        .expect("tools")
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("{HELPER}.old-"))
        })
        .map(|entry| fs::read(entry.path()).expect("the kept helper"))
        .collect::<Vec<_>>();
    assert_eq!(kept, [format!("neutral helper {C1}").into_bytes()]);
}

// IH1, since 0.12.195: the adb gate runs on through an update that replaces it, and through the stop
// of the Runtime: the plan lists it with the helpers, blocks on nothing and asks no client to
// reconnect. The gate of the new build takes its place later.
#[test]
fn ib_ih_a_running_adb_gate_is_renamed_aside() {
    use actingcommand_contract::adb_child::ADB_GATE_FILE;
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let with_gate = |commit: &str| {
        let mut build = BuildSpec::new(commit);
        build.tools.files.push((
            ADB_GATE_FILE.to_owned(),
            format!("neutral gate {commit}").into_bytes(),
        ));
        build
    };
    let builds = (&with_gate(C1), &with_gate(C2));
    let root = prepared(temp.path(), "gate", &host, builds, json!({}));
    host.processes
        .replace(vec![image(&root, &format!("tools/{ADB_GATE_FILE}"), 95)]);

    let planned = run(
        &host,
        &["update", "plan", "--root", word(&root), "--build", C2],
    );
    assert_done(&planned, "install_update_plan");
    let running = &planned.members["running"];
    assert_eq!(pids(&running["renamed_helpers"]), [95], "{planned:?}");
    assert_eq!(running["blocked"], json!([]), "{planned:?}");
    assert_eq!(
        planned.members["notice"]["mcp_clients_reconnect"],
        json!(false)
    );
}

// IH1: a composite update (`--stop --hold --start`, the hold released at its end) with the helper
// running from the Runtime's run: not refused at its open, done, the helper replaced, the hold
// handed back, no MCP caveat.
#[test]
fn ib_ih_a_composite_runs_through_with_a_helper_running() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (live, target) = (with_helper(C1), with_helper(C2));
    let root = prepared(
        temp.path(),
        "composite-helper",
        &host,
        (&live, &target),
        json!({"install": {"hold_after_start": false}}),
    );
    host.runtime.boot(&["node.a"]);
    host.processes
        .replace(vec![image(&root, &format!("tools/{HELPER}"), 92)]);

    let answer = composite(&host, &root, "deploy-helper");
    assert_done(&answer, "install_update_apply");
    assert!(
        !caveats(&answer)
            .iter()
            .any(|caveat| caveat == "mcp_clients_on_previous_build"),
        "{answer:?}"
    );
    assert_eq!(state_of(&root)["live"]["commit"], C2);
    assert_eq!(
        fs::read(root.join("tools").join(HELPER)).expect("the helper"),
        format!("neutral helper {C2}").into_bytes()
    );
    assert!(host.runtime.running.get());
    assert_eq!(*host.runtime.build.borrow(), C2);
    assert_eq!(host.runtime.pause_of("node.a"), None, "the hold released");
}

// IH1 (the paths the same refusal led to): a composite whose new build fails a check rolls back
// with the helper running. The rollback's gate, judged before the close while the new Runtime may
// still run, is not blocked by it: the files are reversed, the previous build started and the hold
// released, `deploy_rolled_back`; no `running_image_blocks` anywhere.
#[test]
fn ib_ih_the_rollback_gate_is_not_blocked_by_a_running_helper() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (live, target) = (with_helper(C1), with_helper(C2));
    let root = prepared(
        temp.path(),
        "gate-helper",
        &host,
        (&live, &target),
        json!({}),
    );
    host.runtime.boot(&["node.a"]);
    host.runtime
        .report_patch
        .borrow_mut()
        .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
    host.processes
        .replace(vec![image(&root, &format!("tools/{HELPER}"), 93)]);

    let answer = composite(&host, &root, "deploy-gate");
    assert_refused(&answer, "install_update_apply", "deploy_rolled_back");
    assert_eq!(text(&answer, "commit_sha"), Some(C1));
    assert!(
        !format!("{answer:?}").contains("running_image_blocks"),
        "{answer:?}"
    );
    assert_eq!(state_of(&root)["live"]["commit"], C1);
    assert_eq!(
        fs::read(root.join("tools").join(HELPER)).expect("the helper"),
        format!("neutral helper {C1}").into_bytes()
    );
    assert!(host.runtime.running.get());
    assert_eq!(*host.runtime.build.borrow(), C1);
    assert_eq!(host.runtime.pause_of("node.a"), None, "the hold released");
}

// IH2: `adb.exe` and any other image that would change still refuse `running_image_blocks`, the
// helper running beside them listed as renamed aside: `update plan` with the Runtime stopped, and a
// composite's open with it running, which pauses nothing.
#[test]
fn ib_ih_adb_and_any_other_running_image_still_block() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let live = with_helper(C1);
    let mut target = with_helper(C2);
    for (path, bytes) in &mut target.tools.files {
        if path.as_str() == "platform-tools/adb.exe" {
            *bytes = b"neutral bridge, another revision".to_vec();
        }
    }
    let root = prepared(temp.path(), "blocks", &host, (&live, &target), json!({}));
    let helper = image(&root, &format!("tools/{HELPER}"), 94);
    let plan = |host: &FakeHost| {
        run(
            host,
            &["update", "plan", "--root", word(&root), "--build", C2],
        )
    };

    // The other image is one no list of renamable images names (LAB-DECOUPLE, 0.12.190: the ledger
    // reader, which this test ran before, is renamed aside now).
    for (relative, pid) in [
        ("tools/platform-tools/adb.exe", 61_u32),
        ("runtime/actingctl.exe", 51),
    ] {
        host.processes
            .replace(vec![helper.clone(), image(&root, relative, pid)]);
        let refused = plan(&host);
        assert_refused(&refused, "install_update_plan", "running_image_blocks");
        assert_eq!(
            refused.outcome.value("pid"),
            Some(&json!(pid)),
            "{refused:?}"
        );
        let running = &refused.members["running"];
        assert_eq!(pids(&running["blocked"]), [u64::from(pid)], "{refused:?}");
        assert_eq!(pids(&running["renamed_helpers"]), [94], "{refused:?}");
    }

    // A composite's open with the Runtime running: refused before its hold, nothing paused.
    host.runtime.boot(&["node.a"]);
    host.processes.replace(vec![
        helper,
        image(&root, "tools/platform-tools/adb.exe", 61),
    ]);
    let refused = composite(&host, &root, "deploy-blocks");
    assert_refused(&refused, "install_update_apply", "running_image_blocks");
    assert_eq!(
        refused.outcome.value("pid"),
        Some(&json!(61)),
        "{refused:?}"
    );
    assert!(host.runtime.calls.borrow().is_empty(), "nothing paused");
    assert_eq!(host.runtime.pause_of("node.a"), None);
    assert_eq!(state_of(&root)["live"]["commit"], C1);
}
