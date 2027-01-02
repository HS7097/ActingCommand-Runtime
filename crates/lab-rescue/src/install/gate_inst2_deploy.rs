// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #421 INST-2, test rows D-1 to D-9 of the #421 deploy design (§8, the S2 row). Every
// expected value comes from the design (§4, §7, §8 S2), its contract (contracts/install-cli.md,
// "Formal stop, start and the hold", "Guards", "Steps"), Alice's decision 74 A (the automatic
// rollback only between the new start and the resume; after a rollback whose previous-build
// checks pass, scheduling resumes and the command still reports failure) and her decision 75 as
// changed on 10-27 14:2x (the hold records what it defers; the release hands it back):
// - D-1: a stop journals S0 (owner, pauses, instructions, ledger head) and what the hold defers,
//   and holds only the instances S0 shows unpaused; `schedule_near` lists what is due and never
//   refuses (decision 75 as changed on 10-27, adapted in fix round 1);
// - D-2: a foreign pause unnamed refuses (a global pause even when acknowledged); a named one is
//   kept through the stop, the start and the release, and never resumed;
// - D-3: a start whose available memory is below the key refuses before any spawn; readiness is
//   reached on the fake clock; a start not ready at its deadline is `start_timeout`, left
//   running, and nothing is killed or started again;
// - D-4: each post-start check passes and fails (`one_way` is the later S6 watch: not
//   evaluated); fix round 1 adds a Runtime gone after readiness and a failed `StartReport`
//   read (review S2 H2), and judges `config` against the file the operation began with (H1);
// - D-5: a fail-class check after the new start passes the gate, closes the new Runtime,
//   reverses the swaps, starts the previous build, releases the hold and ends
//   `deploy_rolled_back`;
// - D-6: a new start that exits does the same; D-6b: one that a fatal terminal outcome refused
//   does too, after its one attempt;
// - D-7: a gate that fails keeps the new build, its running Runtime and the hold and ends
//   `rollback_gate_failed` (Workflow #421 6441776975, P12: the gate before the close); W1-1 fix
//   round 1 adds D-7b, a running image that would change and may not be renamed met by the gate
//   before the close (`running_image_blocks`, nothing closed), and D-7c, a gate that fails after
//   a new start that exited (`next` names `install start` beside `release-hold`);
// - D-8: a composite interrupted after each of its steps is finished by `resume`;
// - D-9: `release-hold` resumes only the instances paused with exactly its reason.
// Fix round 1 (review S2, `rd-1027\inst-deploy\review-s2.md`; work order item 6) adds:
// - F-1 (H1): a configuration edited after the adopt does not fail a composite's checks;
// - F-2 (H2): a new Runtime that dies after its readiness rolls the composite back;
// - F-3: the rollback toward a build without `StartReport` (v0.12.18 is one) checks it from its
//   status and log and finishes;
// - F-4 (H2): a composite interrupted after each step of its rollback is finished by `resume`;
// - F-5: a start whose log stops growing is `start_stalled`, reported, nothing killed;
// - F-6 (M2): the memory before a stop counts the running Runtime's working set; a start waits
//   for memory; a composite's `--ack-guard memory` does not pass the start's own guard;
// - F-7 (M3, M4): the hold pauses every instance at once, waits for a queued request to clear
//   and pauses again; a hold that cannot be taken is released and the stop ends refused;
// - F-8 (M6, decision 75's retirement): the composite's own answer carries
//   `idle_wakes_rederived` and `config_key_retired` (HOLD-WAIT: no longer `runs_not_continued`,
//   which no drain of a tool's hold has a source for; the test renamed for it).
// Fix round 2 (re-review S2, `rd-1027\inst-deploy\review-s2-fix1.md`; work order items 1-4) adds:
// - N4: a rollback resumed past its gate reverses nothing while an actingd runs under the root,
//   and goes on once it is gone;
// - N1: a close whose wait passes after `request-shutdown` names `install start` in `next`;
// - N2: a pause refused for a queued request is tried again once the queue is empty, though a
//   run holds the lease;
// - N3: a refused hold journals how the drains of the instances that paused ended (HOLD-WAIT: it
//   reports no runs cut, the drains stopping none; the test renamed for it).
// HOLD-WAIT (the coordinator's ruling HW1, HW4, T3) adds `hold_wait_t3_*`: a composite whose hold
// meets a run that outlasts its time ends refused at its pause step with nothing changed; its fix
// round 1 (X1) pins that such a pause is sent once, and adds `hold_wait_x1_*`: a pause sent again
// asks only for what is left of the step's one span of time, and none is sent once it is used up.
// Register §1.242 (INST-UNDO-EDGE, 0.12.36) adds `inst_undo_edge_*`: `install undo` of a composite
// whose start spawned meets the interface edges and the gate a rollback to the previous build
// would, and a composite's success names `next.undo` only when the edges would pass.
// The machine is the fake host of `fixture.rs` with its fake Runtime and fake clock: no device,
// no sleep; every root is a temporary folder with neutral files.

use super::fixture::{
    BuildSpec, C1, C2, FakeHost, FakeStart, code, live_root, run, tree, word, write_json,
};
use super::hold::PauseIntent;
use super::host::{Host, RunningImage};
use super::journal::S0;
use super::postcheck::{self, CheckInputs, CheckResult, EmulatorsBefore};
use super::runtime::{Drained, PauseSeen, PlanRow, PlanSeen};
use super::state::{InstallState, PackEntry};
use actingcommand_contract::SchedulingPauseReason;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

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

/// A root whose live build is `C1` (adopted), with `C2` kept, a start of `C1` logged after the
/// adopt (the previous build's own open for the rollback gate), and `config` merged into its
/// configuration.
fn prepared(base: &Path, name: &str, host: &FakeHost, config: Value) -> PathBuf {
    prepared_with(base, name, host, config, &BuildSpec::new(C2))
}

/// [`prepared`] with `target` as the kept `C2`.
fn prepared_with(
    base: &Path,
    name: &str,
    host: &FakeHost,
    config: Value,
    target: &BuildSpec,
) -> PathBuf {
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
    .expect("the previous build's start log");
    root
}

fn journal_of(root: &Path, operation_id: &str) -> Value {
    serde_json::from_slice(
        &fs::read(
            root.join("install")
                .join("operations")
                .join(format!("{operation_id}.json")),
        )
        .expect("the journal"),
    )
    .expect("journal JSON")
}

fn operation_id(answer: &super::Answer) -> String {
    text(answer, "install_operation_id")
        .unwrap_or_else(|| panic!("an operation id: {answer:?}"))
        .to_owned()
}

fn state_of(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join("install").join("state.json")).expect("state.json"))
        .expect("state JSON")
}

/// The listed files of `spec` as the root holds them now, by path.
fn holds_build(root: &Path, spec: &BuildSpec) -> bool {
    [("runtime", &spec.runtime), ("tools", &spec.tools)]
        .iter()
        .all(|(half, part)| {
            let live = tree(&root.join(half));
            part.entries()
                .iter()
                .all(|(path, bytes)| live.get(path) == Some(bytes))
        })
}

fn calls(host: &FakeHost) -> Vec<String> {
    host.runtime.calls.borrow().clone()
}

/// A composite update to `C2`: planned with `--preview` (the Runtime runs) and the
/// `--accept-ledger-one-way` of `extra`, applied with `--stop --hold <reason> --start` and `extra`.
fn composite(host: &FakeHost, root: &Path, reason: &str, extra: &[&str]) -> super::Answer {
    let mut plan_words = vec![
        "update",
        "plan",
        "--root",
        word(root),
        "--build",
        C2,
        "--preview",
    ];
    if extra.contains(&"--accept-ledger-one-way") {
        plan_words.push("--accept-ledger-one-way");
    }
    let planned = run(host, &plan_words);
    assert_done(&planned, "install_update_plan");
    let plan_id = planned.members["plan_id"]
        .as_str()
        .expect("a plan id")
        .to_owned();
    let mut words = vec![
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
    ];
    words.extend_from_slice(extra);
    run(host, &words)
}

// D-1: the stop journals S0 and what the hold defers, and holds only the unpaused instances.
#[test]
fn inst2_d_1_stop_journals_s0_and_the_deferred_work_and_holds_only_unpaused_instances() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "stop", &host, json!({}));
    host.runtime.boot(&["node.a", "node.b"]);
    host.runtime.pause_as("node.b", "operator");
    *host.runtime.instructions.borrow_mut() =
        vec![("scheduling.example_key".to_owned(), "1".to_owned())];
    *host.runtime.plan.borrow_mut() = PlanSeen {
        evaluated_at_unix_ms: Some(1_800_000_000_000),
        instances: vec![PlanRow {
            alias: "node.a".to_owned(),
            next_wake_unix_ms: Some(1_800_000_600_000),
            selected: Some(json!({"task_id": "task.a", "decision_id": "decision-1",
                "dispatch_state": "admitted"})),
            due_tasks: vec!["task.b".to_owned()],
        }],
    };
    host.runtime.drains.borrow_mut().insert(
        "node.a".to_owned(),
        Drained {
            finished: 1,
            cancelled: 0,
        },
    );

    // Adapted by fix round 1 (Alice's decision 75 of 10-27: `schedule_near` is informational):
    // the instance due now is listed by the guard and recorded as deferred, never refused, and
    // no acknowledgment is needed.
    let report = run(
        &host,
        &[
            "guards",
            "--root",
            word(&root),
            "--for",
            "stop",
            "--hold",
            "deploy-1",
            "--known-pause",
            "node.b=operator",
        ],
    );
    assert_done(&report, "install_guards_report");
    assert_eq!(report.outcome.value("count"), Some(&json!(0)), "{report:?}");
    let near = report.members["guards"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == "schedule_near"))
        .cloned()
        .expect("the schedule_near row");
    assert_eq!(near["result"], "pass", "{near}");
    assert_eq!(near["informational"], true, "{near}");
    assert_eq!(near["values"]["due"][0]["alias"], "node.a", "{near}");
    assert!(calls(&host).is_empty(), "{:?}", calls(&host));

    let stopped = run(
        &host,
        &[
            "stop",
            "--root",
            word(&root),
            "--hold",
            "deploy-1",
            "--known-pause",
            "node.b=operator",
        ],
    );
    assert_done(&stopped, "install_stop");
    assert_eq!(
        calls(&host),
        ["pause node.a deploy-1", "shutdown"],
        "only the unpaused instance is held"
    );
    assert_eq!(host.runtime.pause_of("node.a").as_deref(), Some("deploy-1"));
    assert_eq!(host.runtime.pause_of("node.b").as_deref(), Some("operator"));
    assert!(!host.runtime.running.get());

    let journal = journal_of(&root, &operation_id(&stopped));
    assert_eq!(journal["kind"], "stop");
    assert_eq!(
        journal["s0"],
        json!({
            "head": 100,
            "epoch": "epoch-1",
            "pauses": {"global": null, "instances": [
                {"alias": "node.b", "reason": "operator", "revision": 1}
            ]},
            "instructions": [{"config_key": "scheduling.example_key", "value_json": "1"}],
        })
    );
    let pause = &journal["steps"][0];
    assert_eq!(pause["kind"], "pause");
    assert_eq!(pause["state"], "done");
    assert_eq!(pause["evidence"]["held"], json!(["node.a"]));
    assert_eq!(
        pause["evidence"]["drained"],
        json!([{"alias": "node.a", "finished": 1, "cancelled": 0}])
    );
    let deferred = &pause["evidence"]["deferred"]["instances"];
    assert_eq!(deferred.as_array().map(Vec::len), Some(1), "{deferred}");
    assert_eq!(deferred[0]["alias"], "node.a");
    assert_eq!(deferred[0]["due_tasks"], json!(["task.b"]));
    assert_eq!(deferred[0]["selected"]["task_id"], "task.a");
    assert_eq!(deferred[0]["next_wake_unix_ms"], 1_800_000_600_000_u64);
    assert_eq!(journal["steps"][1]["kind"], "close");
    assert_eq!(
        journal["steps"][1]["evidence"]["terminal"],
        "runtime_stopped"
    );
    let near = journal["guards"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == "schedule_near"))
        .cloned()
        .expect("the journalled schedule_near row");
    assert_eq!(near["result"], "pass", "{near}");
    assert_eq!(near["values"]["due"][0]["alias"], "node.a", "{near}");
}

// D-2: a foreign pause unnamed refuses; a named one is kept and never resumed.
#[test]
fn inst2_d_2_foreign_pauses_refuse_unnamed_and_are_kept_when_named() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "foreign", &host, json!({}));
    host.runtime.boot(&["node.a", "node.b"]);
    host.runtime.pause_as("node.b", "operator");

    let refused = run(
        &host,
        &["stop", "--root", word(&root), "--hold", "deploy-2"],
    );
    assert_refused(&refused, "install_stop", "guard_failed");
    assert_eq!(
        refused.outcome.value("install_guards"),
        Some(&json!(["foreign_pauses"]))
    );
    assert!(calls(&host).is_empty());
    assert!(host.runtime.running.get());

    // A global pause refuses even when the guard is acknowledged.
    *host.runtime.global_pause.borrow_mut() = Some(PauseSeen {
        reason: SchedulingPauseReason::new("operator").expect("a pause reason"),
        revision: 9,
        expires_at_unix_ms: None,
        released: false,
    });
    let refused = run(
        &host,
        &[
            "stop",
            "--root",
            word(&root),
            "--hold",
            "deploy-2",
            "--known-pause",
            "node.b=operator",
            "--ack-guard",
            "foreign_pauses",
        ],
    );
    assert_refused(&refused, "install_stop", "guard_failed");
    assert!(calls(&host).is_empty());
    *host.runtime.global_pause.borrow_mut() = None;

    // Named: kept through the stop, the start and the release, never resumed.
    let stopped = run(
        &host,
        &[
            "stop",
            "--root",
            word(&root),
            "--hold",
            "deploy-2",
            "--known-pause",
            "node.b=operator",
        ],
    );
    assert_done(&stopped, "install_stop");
    let started = run(&host, &["start", "--root", word(&root)]);
    assert_done(&started, "install_start");
    let released = run(
        &host,
        &[
            "release-hold",
            "--root",
            word(&root),
            "--reason",
            "deploy-2",
        ],
    );
    assert_done(&released, "install_release_hold");
    assert_eq!(released.outcome.value("count"), Some(&json!(1)));
    assert_eq!(host.runtime.pause_of("node.a"), None);
    assert_eq!(host.runtime.pause_of("node.b").as_deref(), Some("operator"));
    assert!(
        !calls(&host).iter().any(|call| call == "resume node.b"),
        "{:?}",
        calls(&host)
    );
}

// D-3: the start's memory guard, readiness on the fake clock, and a start left running at its
// deadline.
#[test]
fn inst2_d_3_start_refuses_low_memory_reaches_readiness_and_leaves_a_timed_out_start_running() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(
        temp.path(),
        "start",
        &host,
        json!({"install": {"start": {"ready_timeout_ms": 60_000}}}),
    );

    // Memory below `install.guard.min_available_memory_mb` (2 000 MB since 0.12.205) for all of
    // `install.start.memory_wait_ms` (30 s since then): nothing is spawned.
    host.memory_mb.set(1_000);
    let asked_at = host.now_unix_ms();
    let refused = run(&host, &["start", "--root", word(&root)]);
    let waited_ms = host.now_unix_ms() - asked_at;
    assert!((30_000..60_000).contains(&waited_ms), "{waited_ms}");
    assert_refused(&refused, "install_start", "guard_failed");
    assert_eq!(
        refused.outcome.value("install_guards"),
        Some(&json!(["memory"]))
    );
    assert!(calls(&host).is_empty(), "{:?}", calls(&host));

    // Ready 3 s after the spawn, on the fake clock; a machine with 5 000 MB available, which
    // waited two minutes before every start until 0.12.204, waits for no memory.
    host.memory_mb.set(5_000);
    host.runtime
        .starts
        .borrow_mut()
        .push_back(FakeStart::Ready { after_ms: 3_000 });
    let started = run(&host, &["start", "--root", word(&root)]);
    assert_done(&started, "install_start");
    let memory = &started.members["start"]["attempts"][0]["memory"];
    assert_eq!(memory["result"], "pass", "{memory}");
    assert_eq!(memory["values"]["available_mb"], 5_000, "{memory}");
    assert_eq!(memory["values"].get("waited_ms"), None, "{memory}");
    let ready_ms = started.members["start"]["ready_ms"]
        .as_u64()
        .expect("ready_ms");
    assert!(ready_ms >= 3_000, "{ready_ms}");
    assert!(started.outcome.value("pid").is_some(), "{started:?}");
    assert!(host.runtime.running.get());

    // Not ready at `install.start.ready_timeout_ms`: `start_timeout`, left running, no second
    // attempt, nothing closed or killed.
    host.runtime.running.set(false);
    host.runtime.calls.borrow_mut().clear();
    host.runtime.starts.borrow_mut().push_back(FakeStart::Hangs);
    let timed_out = run(&host, &["start", "--root", word(&root)]);
    assert_refused(&timed_out, "install_start", "runtime_start_failed");
    assert!(
        timed_out
            .outcome
            .causes()
            .iter()
            .any(|link| link.outcome().code().as_str() == "start_timeout"),
        "{timed_out:?}"
    );
    assert_eq!(timed_out.members["start"]["left_running"], true);
    assert_eq!(calls(&host), [format!("spawn {C1}")]);
}

/// One change of D-4's inputs that makes one check fail.
type Change<'a> = Box<dyn Fn(&mut Case) + 'a>;

/// D-4's inputs, as a closure changes them.
struct Case {
    ready: Option<u64>,
    /// The owner epoch the start made ready; `None` is the running fake's own.
    started_epoch: Option<String>,
    config: Value,
    config_sha256: String,
    begun_config_sha256: String,
    added: Vec<String>,
}

// D-4: each post-start check passes, and fails.
#[test]
fn inst2_d_4_each_post_start_check_passes_and_fails() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let log = temp.path().join("actingd-1.log");
    fs::write(&log, b"").expect("a start log");
    let s0 = S0 {
        head: Some(100),
        epoch: Some("epoch-1".to_owned()),
        pauses: Some(json!({"global": null, "instances": [
            {"alias": "node.b", "reason": "operator", "revision": 1}
        ]})),
        instructions: Some(json!([{"config_key": "scheduling.example_key", "value_json": "1"}])),
    };
    let hold = PauseIntent {
        reason: SchedulingPauseReason::new("deploy-4").expect("a pause reason"),
        instances: vec!["node.a".to_owned()],
        known: BTreeMap::from([("node.b".to_owned(), "operator".to_owned())]),
        drain_timeout_ms: 1_000,
    };
    let state = InstallState {
        config_sha256: Some("sha256:committed".to_owned()),
        packs: vec![PackEntry {
            game: "neutral".to_owned(),
            repository: None,
            commit: None,
            tag: None,
            package_range: None,
        }],
        ..InstallState::default()
    };
    let key = "install.start.sample_interval_ms";
    // Fix round 1 (review S2 H1): the configuration was edited after the adopt (`state.json`
    // still holds the adopt-time hash) but not during the operation: `config` passes.
    let passing = || Case {
        ready: Some(3_000),
        started_epoch: None,
        config: json!({"instances": [{"alias": "node.a"}, {"alias": "node.b"}]}),
        config_sha256: "sha256:edited-after-adopt".to_owned(),
        begun_config_sha256: "sha256:edited-after-adopt".to_owned(),
        added: vec![key.to_owned()],
    };
    let reset = || {
        host.runtime.running.set(false);
        host.runtime.report_fails.set(false);
        host.runtime.boot(&["node.a", "node.b"]);
        host.runtime.pause_as("node.a", "deploy-4");
        host.runtime.pause_as("node.b", "operator");
        *host.runtime.instructions.borrow_mut() =
            vec![("scheduling.example_key".to_owned(), "1".to_owned())];
        *host.runtime.sources.borrow_mut() =
            BTreeMap::from([(key.to_owned(), "default".to_owned())]);
        host.runtime.report_patch.borrow_mut().insert(
            "live".to_owned(),
            json!({"standard_packs": [{"game": "neutral", "pack_count": 3}]}),
        );
    };
    let evaluate = |case: &Case| {
        let running = host.runtime.owner.borrow().epoch.clone();
        let started = case.started_epoch.clone().unwrap_or(running);
        postcheck::evaluate(
            &host,
            temp.path(),
            &CheckInputs {
                ready: case.ready,
                started_epoch: Some(started.as_str()),
                log: &log,
                root: temp.path(),
                s0: Some(&s0),
                first_epoch: false,
                hold: Some(&hold),
                config: &case.config,
                config_sha256: &case.config_sha256,
                begun_config_sha256: Some(case.begun_config_sha256.as_str()),
                state: &state,
                added_keys: &case.added,
                emulators: EmulatorsBefore::NotJudged,
            },
        )
    };
    let result = |rows: &[postcheck::CheckRow], id: &str| {
        rows.iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("the check {id}"))
            .result
    };
    let patch = |members: Value| {
        let mut report = json!({"standard_packs": [{"game": "neutral", "pack_count": 3}]});
        if let Value::Object(members) = members {
            for (member, value) in members {
                report[member] = value;
            }
        }
        host.runtime
            .report_patch
            .borrow_mut()
            .insert("live".to_owned(), report);
    };

    // Every check passes; `one_way` is the later S6 watch.
    reset();
    let rows = evaluate(&passing());
    for row in &rows {
        let expected = if row.id == "one_way" {
            CheckResult::NotEvaluated
        } else {
            CheckResult::Pass
        };
        assert_eq!(row.result, expected, "{row:?}");
    }
    let ids = rows.iter().map(|row| row.id).collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            "ready",
            "open",
            "no_seeding",
            "bindings",
            "emulators",
            "packs",
            "pauses",
            "instructions",
            "no_dispatch",
            "new_keys",
            "config",
            "indexes",
            "one_way"
        ]
    );
    assert!(postcheck::failed(&rows).is_empty());
    // Since 0.12.205: `ready` shows how long the start took where the Runtime's report says it,
    // as it says it, and has no such member where it does not (this fake's own report).
    assert_eq!(rows[0].values.get("timings"), None, "{:?}", rows[0]);
    let timings = json!({
        "stages": {"provider_ms": 900, "instances_ms": 100},
        "total_ms": 1_000,
        "selfchecks": [{"instance_alias": "node.a", "elapsed_ms": 90}],
    });
    patch(json!({"timings": timings.clone()}));
    let timed = evaluate(&passing());
    assert_eq!(timed[0].id, "ready");
    assert_eq!(timed[0].result, CheckResult::Pass, "{:?}", timed[0]);
    assert_eq!(timed[0].values["timings"], timings, "{:?}", timed[0]);
    // The edit after the adopt is reported beside `config`, never failed (review S2 H1).
    let config_row = rows
        .iter()
        .find(|row| row.id == "config")
        .expect("the config check");
    assert_eq!(
        config_row.values["committed_differs"], true,
        "{config_row:?}"
    );

    // Each one fails.
    let open = json!({"phases": {"sql_read_ms": 0, "verify_ms": 0, "material_ms": 0,
        "restore_ms": 0, "meta_ms": 0, "tail_ms": 0, "index_ms": 1_000, "import_ms": 0},
        "sum_ms": 1_000, "deadline_ms": 600_000, "slow": true});
    let cases: Vec<(&str, Change<'_>, bool)> = vec![
        ("ready", Box::new(|case: &mut Case| case.ready = None), true),
        // Fix round 1 (review S2 H2): the Runtime the start made ready is gone at check time,
        // or another owner answers: `ready` fails, never a vacuous pass.
        (
            "ready",
            Box::new(|_: &mut Case| host.runtime.running.set(false)),
            true,
        ),
        (
            "ready",
            Box::new(|case: &mut Case| case.started_epoch = Some("epoch-other".to_owned())),
            true,
        ),
        // A `StartReport` read that fails (not an older build's) fails the checks it feeds.
        (
            "no_seeding",
            Box::new(|_: &mut Case| host.runtime.report_fails.set(true)),
            true,
        ),
        (
            "packs",
            Box::new(|_: &mut Case| host.runtime.report_fails.set(true)),
            true,
        ),
        (
            "open",
            Box::new(|_: &mut Case| patch(json!({"open": open.clone()}))),
            false,
        ),
        (
            "no_seeding",
            Box::new(|_: &mut Case| patch(json!({"tagged_state": "seed"}))),
            true,
        ),
        (
            "bindings",
            Box::new(|case: &mut Case| {
                case.config = json!({"instances": [{"alias": "node.a"}, {"alias": "node.b"},
                    {"alias": "node.c"}]});
            }),
            true,
        ),
        (
            "packs",
            Box::new(|_: &mut Case| patch(json!({"standard_packs": []}))),
            true,
        ),
        (
            "pauses",
            Box::new(|_: &mut Case| {
                if let Some(instance) = host
                    .runtime
                    .instances
                    .borrow_mut()
                    .iter_mut()
                    .find(|instance| instance.alias == "node.a")
                {
                    instance.pause = None;
                }
            }),
            true,
        ),
        (
            "instructions",
            Box::new(|_: &mut Case| {
                *host.runtime.instructions.borrow_mut() = Vec::new();
            }),
            true,
        ),
        (
            "no_dispatch",
            Box::new(|_: &mut Case| {
                patch(json!({"dispatches_since_start": [
                    {"instance_alias": "node.a", "count": 1}
                ]}));
            }),
            true,
        ),
        (
            "new_keys",
            Box::new(|_: &mut Case| {
                *host.runtime.sources.borrow_mut() =
                    BTreeMap::from([(key.to_owned(), "explicit".to_owned())]);
            }),
            true,
        ),
        // Re-pinned by fix round 1 (review S2 H1): the file changed during the operation (its
        // hash now differs from the one the operation began with).
        (
            "config",
            Box::new(|case: &mut Case| case.config_sha256 = "sha256:changed".to_owned()),
            true,
        ),
        (
            "indexes",
            Box::new(|_: &mut Case| {
                let mut noted = open.clone();
                noted["slow"] = json!(false);
                noted["index_note"] = json!("ledger_index_mismatch");
                patch(json!({"open": noted}));
            }),
            false,
        ),
    ];
    for (id, change, fail_class) in cases {
        reset();
        let mut case = passing();
        change(&mut case);
        let rows = evaluate(&case);
        assert_eq!(result(&rows, id), CheckResult::Fail, "{id}: {rows:?}");
        assert_eq!(
            postcheck::failed(&rows).iter().any(|failed| failed == id),
            fail_class,
            "{id}: {rows:?}"
        );
    }
}

// D-5: a fail-class check after the new start rolls the composite back by itself.
#[test]
fn inst2_d_5_a_failed_check_rolls_back_to_the_previous_build_and_releases_the_hold() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "rollback", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    host.runtime
        .report_patch
        .borrow_mut()
        .insert(C2.to_owned(), json!({"tagged_state": "seed"}));

    let answer = composite(&host, &root, "deploy-5", &[]);
    assert_refused(&answer, "install_update_apply", "deploy_rolled_back");
    assert_eq!(text(&answer, "commit_sha"), Some(C1));
    assert_eq!(answer.members["failed_checks"], json!(["no_seeding"]));
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-5".to_owned(),
            "shutdown".to_owned(),
            format!("spawn {C2}"),
            "shutdown".to_owned(),
            format!("spawn {C1}"),
            "resume node.a".to_owned(),
        ]
    );
    assert!(
        holds_build(&root, &BuildSpec::new(C1)),
        "the swaps reversed"
    );
    assert_eq!(state_of(&root)["live"]["commit"], C1);
    assert!(host.runtime.running.get());
    assert_eq!(*host.runtime.build.borrow(), C1);
    assert_eq!(host.runtime.pause_of("node.a"), None, "the hold released");
    let journal = journal_of(&root, &operation_id(&answer));
    assert_eq!(journal["rollback"]["to"], C1);
    assert!(
        journal["rollback"]["reversed_at_unix_ms"].is_u64(),
        "{journal}"
    );
    assert_eq!(
        journal["result"]["values"]["install_refusal"],
        "deploy_rolled_back"
    );
}

// D-6: a new start that exits rolls back the same way.
#[test]
fn inst2_d_6_a_new_start_that_exits_rolls_back_the_same_way() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "exits", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    {
        let mut starts = host.runtime.starts.borrow_mut();
        starts.push_back(FakeStart::Exits { code: 3 });
        starts.push_back(FakeStart::Exits { code: 3 });
    }

    let answer = composite(&host, &root, "deploy-6", &[]);
    assert_refused(&answer, "install_update_apply", "deploy_rolled_back");
    assert_eq!(answer.members["failed_checks"], json!(["ready"]));
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-6".to_owned(),
            "shutdown".to_owned(),
            format!("spawn {C2}"),
            format!("spawn {C2}"),
            format!("spawn {C1}"),
            "resume node.a".to_owned(),
        ]
    );
    assert!(
        holds_build(&root, &BuildSpec::new(C1)),
        "the swaps reversed"
    );
    assert_eq!(state_of(&root)["live"]["commit"], C1);
    assert_eq!(*host.runtime.build.borrow(), C1);
    assert_eq!(host.runtime.pause_of("node.a"), None, "the hold released");
}

// D-6b: a new start refused with a fatal terminal outcome (a stored-state code, its category read
// from the catalog) is not tried again, though `install.start.attempts` allows a second attempt (the
// fake's next start would come ready), and the composite rolls back the same way.
#[test]
fn inst2_d_6b_a_new_start_refused_fatally_is_tried_once_and_rolls_back_the_same_way() {
    const REFUSED_BY: &str = "release_boundary_already_present";
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "refused", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    host.runtime
        .starts
        .borrow_mut()
        .push_back(FakeStart::Refused {
            spelling: REFUSED_BY,
        });

    let answer = composite(&host, &root, "deploy-6b", &[]);
    assert_refused(&answer, "install_update_apply", "deploy_rolled_back");
    assert_eq!(answer.members["failed_checks"], json!(["ready"]));
    // One spawn of the new build, then the previous one.
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-6b".to_owned(),
            "shutdown".to_owned(),
            format!("spawn {C2}"),
            format!("spawn {C1}"),
            "resume node.a".to_owned(),
        ]
    );
    assert!(
        holds_build(&root, &BuildSpec::new(C1)),
        "the swaps reversed"
    );
    assert_eq!(state_of(&root)["live"]["commit"], C1);
    assert!(host.runtime.running.get());
    assert_eq!(*host.runtime.build.borrow(), C1);
    assert_eq!(host.runtime.pause_of("node.a"), None, "the hold released");
    // The new start's record: its one attempt and the code its log ended with.
    let journal = journal_of(&root, &operation_id(&answer));
    let started = journal["steps"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .find(|step| step["kind"] == "start" && step["intent"]["rollback"] != true)
        })
        .unwrap_or_else(|| panic!("the new start: {journal}"));
    let attempts = started["evidence"]["attempts"]
        .as_array()
        .unwrap_or_else(|| panic!("the new start's attempts: {started}"));
    assert_eq!(attempts.len(), 1, "{started}");
    assert_eq!(attempts[0]["terminal"], REFUSED_BY, "{started}");
}

// D-7: a gate that fails keeps the new build and the hold: a forward fix only. Workflow #421
// 6441776975 (P12, adapted in W1-1): the gate is evaluated before the new Runtime closes, so a
// gate that fails closes nothing; the new Runtime keeps running, held, and `next` names only
// `release-hold`.
#[test]
fn inst2_d_7_a_failed_gate_keeps_the_new_build_and_the_hold() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "gate", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    host.runtime
        .report_patch
        .borrow_mut()
        .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
    // The previous build's reader refuses the records the new build wrote (from the head on).
    *host.programs.unreadable.borrow_mut() = Some((C1.to_owned(), 100));

    let answer = composite(&host, &root, "deploy-7", &[]);
    assert_refused(&answer, "install_update_apply", "rollback_gate_failed");
    assert_eq!(
        answer.outcome.value("rollback_gate_parts"),
        Some(&json!(["ledger_readability"]))
    );
    assert!(
        holds_build(&root, &BuildSpec::new(C2)),
        "the new build stays"
    );
    assert_eq!(state_of(&root)["live"]["commit"], C2);
    assert_eq!(
        host.runtime.pause_of("node.a").as_deref(),
        Some("deploy-7"),
        "the hold stays"
    );
    // The new Runtime is not closed: no `shutdown` after its spawn.
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-7".to_owned(),
            "shutdown".to_owned(),
            format!("spawn {C2}"),
        ]
    );
    assert!(host.runtime.running.get(), "the new Runtime keeps running");
    assert_eq!(*host.runtime.build.borrow(), C2);
    assert_eq!(answer.members["next"]["release_hold"][5], json!("deploy-7"));
    assert!(
        answer.members["next"].get("start").is_none(),
        "nothing to start: {answer:?}"
    );
    assert_eq!(answer.members["failed_checks"], json!(["no_seeding"]));
    assert!(answer.members["gate"].is_array(), "{answer:?}");
    // The journal: no rollback recorded and the rollback's close never begun.
    let journal = journal_of(&root, &operation_id(&answer));
    assert!(journal["rollback"].is_null(), "{journal}");
    let close = journal["steps"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .find(|step| step["kind"] == "close" && step["intent"]["rollback"] == true)
        })
        .cloned()
        .expect("the rollback's close");
    assert_eq!(close["state"], "planned", "{journal}");
    assert_eq!(
        journal["result"]["values"]["install_refusal"],
        "rollback_gate_failed"
    );
}

/// The automatic rollback's close in `journal`.
fn rollback_close(journal: &Value) -> Value {
    journal["steps"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .find(|step| step["kind"] == "close" && step["intent"]["rollback"] == true)
        })
        .cloned()
        .unwrap_or_else(|| panic!("the rollback's close: {journal}"))
}

// D-7b (W1-1 fix round 1, review rd-1028/review-w1-1.md L-2; Workflow #421 6441776975, P12): a
// running image that would change and may not be renamed, met by the gate before the close,
// fails the gate (`running_image_blocks` its cause) and closes nothing: the new Runtime keeps
// running, held, and `next` names only `release-hold`.
#[test]
fn inst2_d_7b_a_running_image_met_before_the_close_fails_the_gate_and_closes_nothing() {
    let temp = TempDir::new().expect("tempdir");
    let setup = |name: &str| {
        let host = FakeHost::new(&temp.path().join(format!("work-{name}")));
        let root = prepared(temp.path(), name, &host, json!({}));
        host.runtime.boot(&["node.a"]);
        host.runtime
            .report_patch
            .borrow_mut()
            .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
        (host, root)
    };
    // Where the failed check that journals the rollback is, from a whole run.
    let (host, root) = setup("d7b-whole");
    let whole = composite(&host, &root, "deploy-7b", &[]);
    assert_refused(&whole, "install_update_apply", "deploy_rolled_back");
    let check = journal_of(&root, &operation_id(&whole))["steps"]
        .as_array()
        .and_then(|steps| steps.iter().position(|step| step["kind"] == "post_check"))
        .expect("the failed check")
        + 1;

    // Stopped right after that check journalled the rollback, its close not begun. The
    // composite's open refuses an image that would change, so one running from then on is met
    // first by the rollback's gate, before the close.
    let (host, root) = setup("d7b");
    host.crash_after.set(Some(check));
    let stopped = composite(&host, &root, "deploy-7b", &[]);
    assert_eq!(
        code(&stopped),
        "install_operation_interrupted",
        "{stopped:?}"
    );
    let id = operation_id(&stopped);
    assert_eq!(rollback_close(&journal_of(&root, &id))["state"], "planned");
    // A program runs from the new build's `runtime\`: a file the rollback changes, and none that may
    // be renamed (since LAB-7 `actingctl.exe` is not, and since LAB-DECOUPLE, 0.12.190, the ledger
    // reader this test ran before is).
    let plain = super::files::plain(&fs::canonicalize(&root).expect("the canonical root"));
    host.processes.borrow_mut().push(RunningImage {
        pid: 7_778,
        path: format!("{plain}\\runtime\\actingctl.exe"),
        mcp_serve: false,
        parent_pid: None,
    });
    let before = calls(&host);
    assert_eq!(
        before,
        [
            "pause node.a deploy-7b".to_owned(),
            "shutdown".to_owned(),
            format!("spawn {C2}"),
        ]
    );

    let refused = run(
        &host,
        &["resume", "--root", word(&root), "--operation", &id],
    );
    assert_refused(&refused, "install_update_apply", "rollback_gate_failed");
    assert_eq!(
        refused.outcome.value("rollback_gate_parts"),
        Some(&json!(["interface_edges"])),
        "{refused:?}"
    );
    let blocked = refused
        .outcome
        .causes()
        .iter()
        .map(|link| link.outcome())
        .find(|cause| {
            cause.value("install_refusal").and_then(Value::as_str) == Some("running_image_blocks")
        })
        .unwrap_or_else(|| panic!("caused by running_image_blocks: {refused:?}"));
    assert_eq!(blocked.value("pid"), Some(&json!(7_778)), "{refused:?}");
    // Nothing closed: no `shutdown` after the new build's spawn.
    assert_eq!(calls(&host), before);
    assert!(host.runtime.running.get(), "the new Runtime keeps running");
    assert_eq!(*host.runtime.build.borrow(), C2);
    assert!(
        holds_build(&root, &BuildSpec::new(C2)),
        "the new build stays"
    );
    assert_eq!(state_of(&root)["live"]["commit"], C2);
    assert_eq!(
        host.runtime.pause_of("node.a").as_deref(),
        Some("deploy-7b"),
        "the hold stays"
    );
    assert_eq!(
        refused.members["next"]["release_hold"][5],
        json!("deploy-7b")
    );
    assert!(
        refused.members["next"].get("start").is_none(),
        "nothing to start: {refused:?}"
    );
    assert_eq!(refused.members["failed_checks"], json!(["no_seeding"]));
    let journal = journal_of(&root, &id);
    assert!(journal["rollback"].is_null(), "{journal}");
    assert_eq!(rollback_close(&journal)["state"], "planned", "{journal}");
    assert_eq!(
        journal["result"]["values"]["install_refusal"],
        "rollback_gate_failed"
    );
}

// D-7c (W1-1 fix round 1, review rd-1028/review-w1-1.md L-2; Workflow #421 6441776975, P12): a
// new start that exited and a gate that fails: no Runtime runs under the root, so `next` names
// `install start` beside `release-hold`; nothing is closed or started again.
#[test]
fn inst2_d_7c_a_failed_gate_after_a_new_start_that_exited_names_install_start() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "exited", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    {
        let mut starts = host.runtime.starts.borrow_mut();
        starts.push_back(FakeStart::Exits { code: 3 });
        starts.push_back(FakeStart::Exits { code: 3 });
    }
    // The previous build's reader refuses the records the new build wrote (from the head on).
    *host.programs.unreadable.borrow_mut() = Some((C1.to_owned(), 100));

    let answer = composite(&host, &root, "deploy-7c", &[]);
    assert_refused(&answer, "install_update_apply", "rollback_gate_failed");
    assert_eq!(
        answer.outcome.value("rollback_gate_parts"),
        Some(&json!(["ledger_readability"]))
    );
    assert_eq!(answer.members["failed_checks"], json!(["ready"]));
    // Nothing closed or started after the new build's starts.
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-7c".to_owned(),
            "shutdown".to_owned(),
            format!("spawn {C2}"),
            format!("spawn {C2}"),
        ]
    );
    assert!(!host.runtime.running.get(), "no Runtime runs");
    assert!(
        holds_build(&root, &BuildSpec::new(C2)),
        "the new build stays"
    );
    assert_eq!(state_of(&root)["live"]["commit"], C2);
    assert_eq!(
        host.runtime.pause_of("node.a").as_deref(),
        Some("deploy-7c"),
        "the hold stays"
    );
    assert_eq!(answer.members["next"]["start"][0], "install", "{answer:?}");
    assert_eq!(answer.members["next"]["start"][1], "start", "{answer:?}");
    assert_eq!(
        answer.members["next"]["release_hold"][5],
        json!("deploy-7c")
    );
    assert!(answer.members["gate"].is_array(), "{answer:?}");
    let journal = journal_of(&root, &operation_id(&answer));
    assert!(journal["rollback"].is_null(), "{journal}");
    assert_eq!(rollback_close(&journal)["state"], "planned", "{journal}");
    assert_eq!(
        journal["result"]["values"]["install_refusal"],
        "rollback_gate_failed"
    );
}

// D-8: a composite interrupted after each of its steps is finished by `resume`.
#[test]
fn inst2_d_8_resume_finishes_a_composite_interrupted_after_each_step() {
    let temp = TempDir::new().expect("tempdir");
    let config = json!({"install": {"hold_after_start": false}});
    // The uninterrupted composite: its steps.
    let host = FakeHost::new(&temp.path().join("work-0"));
    let root = prepared(temp.path(), "whole", &host, config.clone());
    host.runtime.boot(&["node.a", "node.b"]);
    host.runtime.pause_as("node.b", "operator");
    let whole = composite(
        &host,
        &root,
        "deploy-8",
        &["--known-pause", "node.b=operator"],
    );
    assert_done(&whole, "install_update_apply");
    let steps = journal_of(&root, &operation_id(&whole))["steps"]
        .as_array()
        .map(Vec::len)
        .expect("steps");
    assert!(steps >= 8, "{steps}");

    for step in 1..=steps {
        let host = FakeHost::new(&temp.path().join(format!("work-{step}")));
        let root = prepared(temp.path(), &format!("step-{step}"), &host, config.clone());
        host.runtime.boot(&["node.a", "node.b"]);
        host.runtime.pause_as("node.b", "operator");
        host.crash_after.set(Some(step));
        let stopped = composite(
            &host,
            &root,
            "deploy-8",
            &["--known-pause", "node.b=operator"],
        );
        assert_eq!(
            code(&stopped),
            "install_operation_interrupted",
            "step {step}: {stopped:?}"
        );
        let id = text(&stopped, "install_operation_id")
            .expect("the operation")
            .to_owned();
        let resumed = run(
            &host,
            &["resume", "--root", word(&root), "--operation", &id],
        );
        assert_done(&resumed, "install_resume");
        assert!(holds_build(&root, &BuildSpec::new(C2)), "step {step}");
        assert_eq!(state_of(&root)["live"]["commit"], C2, "step {step}");
        assert!(host.runtime.running.get(), "step {step}");
        assert_eq!(*host.runtime.build.borrow(), C2, "step {step}");
        assert_eq!(host.runtime.pause_of("node.a"), None, "step {step}");
        assert_eq!(
            host.runtime.pause_of("node.b").as_deref(),
            Some("operator"),
            "step {step}"
        );
        let journal = journal_of(&root, &id);
        assert!(journal["finished_at_unix_ms"].is_u64(), "step {step}");
        assert!(
            !root.join("install").join("current.json").exists(),
            "step {step}"
        );
    }
}

// D-9: `release-hold` resumes only the instances paused with exactly its reason.
#[test]
fn inst2_d_9_release_hold_resumes_only_its_own_reason() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "release", &host, json!({}));
    host.runtime.boot(&["node.a", "node.b", "node.c"]);
    host.runtime.pause_as("node.a", "deploy-9");
    host.runtime.pause_as("node.b", "operator");
    host.runtime.pause_as("node.c", "deploy-9x");

    let released = run(
        &host,
        &[
            "release-hold",
            "--root",
            word(&root),
            "--reason",
            "deploy-9",
        ],
    );
    assert_done(&released, "install_release_hold");
    assert_eq!(released.outcome.value("count"), Some(&json!(1)));
    assert_eq!(calls(&host), ["resume node.a"]);
    assert_eq!(host.runtime.pause_of("node.a"), None);
    assert_eq!(host.runtime.pause_of("node.b").as_deref(), Some("operator"));
    assert_eq!(
        host.runtime.pause_of("node.c").as_deref(),
        Some("deploy-9x")
    );
    assert_eq!(released.members["release"]["resumed"], json!(["node.a"]));
}

/// The caveats an answer carries as `note` links: each `install_caveat` token with the link's
/// values.
fn caveats(answer: &super::Answer) -> BTreeMap<String, Value> {
    answer
        .outcome
        .causes()
        .iter()
        .filter(|link| link.outcome().code().as_str() == "install_caveat_noted")
        .filter_map(|link| {
            let outcome = link.outcome();
            let token = outcome.value("install_caveat")?.as_str()?.to_owned();
            Some((
                token,
                json!({
                    "count": outcome.value("count"),
                    "config_key": outcome.value("config_key"),
                }),
            ))
        })
        .collect()
}

/// The check `id` of a post-check evidence.
fn check_row(evidence: &Value, id: &str) -> Value {
    evidence["checks"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == id))
        .cloned()
        .unwrap_or_else(|| panic!("the check {id}: {evidence}"))
}

/// The root's configuration document with `members` merged in (an edit after the adopt).
fn edit_config(root: &Path, members: Value) {
    let path = root.join("actingd.config.json");
    let mut document: Value =
        serde_json::from_slice(&fs::read(&path).expect("the configuration")).expect("JSON");
    if let Value::Object(members) = members {
        for (member, value) in members {
            document[member] = value;
        }
    }
    write_json(&path, &document);
}

/// The state of a root after a composite that rolled back to `C1`: `C1` live and running, the
/// hold released, the operation finished.
fn assert_rolled_back_to_c1(root: &Path, host: &FakeHost, id: &str, label: &str) {
    assert!(holds_build(root, &BuildSpec::new(C1)), "{label}");
    assert_eq!(state_of(root)["live"]["commit"], C1, "{label}");
    assert!(host.runtime.running.get(), "{label}");
    assert_eq!(*host.runtime.build.borrow(), C1, "{label}");
    assert_eq!(host.runtime.pause_of("node.a"), None, "{label}");
    let journal = journal_of(root, id);
    assert_eq!(journal["rollback"]["to"], C1, "{label}");
    assert!(journal["finished_at_unix_ms"].is_u64(), "{label}");
    assert!(
        !root.join("install").join("current.json").exists(),
        "{label}"
    );
}

// F-1 (review S2 H1): a configuration edited after the adopt, unchanged during the composite,
// passes `config`; the adopt-time hash in `state.json` is reported beside it.
#[test]
fn inst2_f_1_a_configuration_edited_after_the_adopt_does_not_fail_the_composite() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "edited", &host, json!({}));
    edit_config(&root, json!({"install": {"hold_after_start": true}}));
    host.runtime.boot(&["node.a"]);

    let answer = composite(&host, &root, "deploy-f1", &[]);
    assert_done(&answer, "install_update_apply");
    assert_eq!(
        answer.members["post_check"]["failed"],
        json!([]),
        "{answer:?}"
    );
    let config = check_row(&answer.members["post_check"], "config");
    assert_eq!(config["result"], "pass", "{config}");
    assert_eq!(config["values"]["committed_differs"], true, "{config}");
    assert!(holds_build(&root, &BuildSpec::new(C2)));
    assert_eq!(*host.runtime.build.borrow(), C2);
    assert_eq!(
        host.runtime.pause_of("node.a").as_deref(),
        Some("deploy-f1"),
        "held after the start"
    );
}

// F-2 (review S2 H2): the new Runtime reaches readiness and dies before the checks: `ready`
// fails and the composite rolls back; nothing passes vacuously.
#[test]
fn inst2_f_2_a_new_runtime_gone_after_readiness_rolls_the_composite_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "gone", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    host.runtime.dies_after_ready.set(true);

    let answer = composite(&host, &root, "deploy-f2", &[]);
    assert_refused(&answer, "install_update_apply", "deploy_rolled_back");
    let failed = answer.members["failed_checks"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(failed.contains(&json!("ready")), "{answer:?}");
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-f2".to_owned(),
            "shutdown".to_owned(),
            format!("spawn {C2}"),
            format!("spawn {C1}"),
            "resume node.a".to_owned(),
        ]
    );
    assert_rolled_back_to_c1(&root, &host, &operation_id(&answer), "gone");
}

// F-3: the rollback toward a build without `StartReport` (v0.12.18 is such a build) checks it
// from its status and start log, passes, releases the hold and ends `deploy_rolled_back`.
#[test]
fn inst2_f_3_a_rollback_target_without_start_report_is_checked_without_it() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "older", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    host.runtime
        .report_patch
        .borrow_mut()
        .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
    host.runtime.unsupported.borrow_mut().push(C1.to_owned());

    let answer = composite(&host, &root, "deploy-f3", &[]);
    assert_refused(&answer, "install_update_apply", "deploy_rolled_back");
    assert_eq!(answer.members["failed_checks"], json!(["no_seeding"]));
    let rollback = &answer.members["rollback"];
    assert_eq!(rollback["released"], true, "{rollback}");
    assert_eq!(rollback["post_check"]["failed"], json!([]), "{rollback}");
    assert_eq!(
        check_row(&rollback["post_check"], "no_seeding")["result"],
        "not_evaluated"
    );
    assert_eq!(
        check_row(&rollback["post_check"], "open")["values"]["source"],
        "start_log"
    );
    assert_eq!(
        check_row(&rollback["post_check"], "bindings")["result"],
        "pass"
    );
    assert_rolled_back_to_c1(&root, &host, &operation_id(&answer), "older");
}

// F-4 (review S2 H2): a composite interrupted after each step of its automatic rollback (from the
// failed check on) is finished by `resume`: the rollback goes on, never a second judgement of
// the new build, and ends `deploy_rolled_back` with the previous build running and released.
#[test]
fn inst2_f_4_resume_finishes_a_rollback_interrupted_after_each_of_its_steps() {
    let temp = TempDir::new().expect("tempdir");
    let setup = |name: &str| {
        let host = FakeHost::new(&temp.path().join(format!("work-{name}")));
        let root = prepared(temp.path(), name, &host, json!({}));
        host.runtime.boot(&["node.a"]);
        host.runtime
            .report_patch
            .borrow_mut()
            .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
        (host, root)
    };
    let (host, root) = setup("whole");
    let whole = composite(&host, &root, "deploy-f4", &[]);
    assert_refused(&whole, "install_update_apply", "deploy_rolled_back");
    let steps = journal_of(&root, &operation_id(&whole))["steps"]
        .as_array()
        .cloned()
        .expect("steps");
    let first = steps
        .iter()
        .position(|step| step["kind"] == "post_check")
        .expect("the failed check")
        + 1;
    assert!(steps.len() >= first + 5, "{steps:?}");

    for step in first..=steps.len() {
        let (host, root) = setup(&format!("rb-{step}"));
        host.crash_after.set(Some(step));
        let stopped = composite(&host, &root, "deploy-f4", &[]);
        assert_eq!(
            code(&stopped),
            "install_operation_interrupted",
            "step {step}: {stopped:?}"
        );
        let id = text(&stopped, "install_operation_id")
            .expect("the operation")
            .to_owned();
        let resumed = run(
            &host,
            &["resume", "--root", word(&root), "--operation", &id],
        );
        assert_refused(&resumed, "install_update_apply", "deploy_rolled_back");
        assert_eq!(
            resumed.members["failed_checks"],
            json!(["no_seeding"]),
            "step {step}"
        );
        assert_rolled_back_to_c1(&root, &host, &id, &format!("step {step}"));
    }
}

// F-5: a start whose log stops growing for `install.start.stall_after_ms`, or whose reads pass
// `install.start.stall_read_bytes`, is `start_stalled`: reported, nothing killed or started again.
#[test]
fn inst2_f_5_a_stalled_start_is_reported_and_nothing_is_killed() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(
        temp.path(),
        "stall",
        &host,
        json!({"install": {"start": {"sample_interval_ms": 1_000, "stall_after_ms": 60_000,
            "stall_read_bytes": 1_000_000}}}),
    );

    // The log does not grow after its first line; ready after 70 s.
    host.runtime
        .starts
        .borrow_mut()
        .push_back(FakeStart::Ready { after_ms: 70_000 });
    let started = run(&host, &["start", "--root", word(&root)]);
    assert_done(&started, "install_start");
    assert!(
        caveats(&started).contains_key("start_stalled"),
        "{started:?}"
    );
    assert_eq!(started.members["start"]["stalled"], true);
    assert_eq!(calls(&host), [format!("spawn {C1}")]);
    assert!(host.runtime.running.get());

    // Reads past the key at the first sample, ready after 2 s.
    host.runtime.running.set(false);
    host.runtime.calls.borrow_mut().clear();
    host.read_bytes.set(Some(2_000_000));
    host.runtime
        .starts
        .borrow_mut()
        .push_back(FakeStart::Ready { after_ms: 2_000 });
    let started = run(&host, &["start", "--root", word(&root)]);
    assert_done(&started, "install_start");
    assert!(
        caveats(&started).contains_key("start_stalled"),
        "{started:?}"
    );
    assert_eq!(calls(&host), [format!("spawn {C1}")]);
}

// F-6 (review S2 M2): before a stop the running Runtime's working set counts as available; a
// start attempt waits for memory within `install.start.memory_wait_ms`; a composite's
// `--ack-guard memory` acknowledges only the row before the stop, not the start's own guard.
#[test]
fn inst2_f_6_memory_counts_the_runtime_waits_at_the_start_and_its_ack_is_the_stops_only() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "memory", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    // 1 200 MB available and 4 000 MB the running Runtime releases: 5 200 against 2 000. After
    // the stop the pages come back over two more reads.
    host.memory_mb.set(1_200);
    host.working_set_mb.set(Some(4_000));
    host.memory_reads
        .borrow_mut()
        .extend([1_200, 600, 900, 5_200]);
    let answer = composite(&host, &root, "deploy-f6", &[]);
    assert_done(&answer, "install_update_apply");
    let journal = journal_of(&root, &operation_id(&answer));
    let memory = journal["guards"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == "memory"))
        .cloned()
        .expect("the memory guard");
    assert_eq!(memory["result"], "pass", "{memory}");
    assert_eq!(
        memory["values"]["runtime_working_set_mb"], 4_000,
        "{memory}"
    );
    assert_eq!(
        answer.members["start"]["attempts"][0]["memory"]["values"]["available_mb"], 5_200,
        "{answer:?}"
    );

    // Too little memory: the acknowledgment passes the row before the stop, but the start's own
    // guard waits its key and refuses; nothing is spawned and `next` names the start.
    let host = FakeHost::new(&temp.path().join("work-ack"));
    let root = prepared(temp.path(), "memory-ack", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    host.memory_mb.set(1_000);
    let answer = composite(&host, &root, "deploy-f6", &["--ack-guard", "memory"]);
    assert_refused(&answer, "install_update_apply", "guard_failed");
    assert_eq!(
        answer.outcome.value("install_guards"),
        Some(&json!(["memory"]))
    );
    assert_eq!(
        calls(&host),
        ["pause node.a deploy-f6".to_owned(), "shutdown".to_owned()]
    );
    assert_eq!(answer.members["next"]["start"][1], "start", "{answer:?}");
    assert_eq!(answer.members["next"]["release_hold"][5], "deploy-f6");
    assert!(!host.runtime.running.get());
}

// F-7 (review S2 M3, M4): the hold pauses every instance at once; a pause refused while an
// operator's request is queued is tried again once the queue cleared; a hold that cannot be
// taken within `install.stop.busy_wait_ms` is released and the stop ends refused.
#[test]
fn inst2_f_7_the_hold_pauses_together_waits_for_a_queued_request_and_releases_when_refused() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "busy", &host, json!({}));
    host.runtime.boot(&["node.a", "node.b"]);
    let until = host.now_unix_ms() + 3_000;
    host.runtime
        .queued_until
        .borrow_mut()
        .insert("node.b".to_owned(), until);
    let stopped = run(
        &host,
        &["stop", "--root", word(&root), "--hold", "deploy-f7"],
    );
    assert_done(&stopped, "install_stop");
    assert_eq!(
        *host.runtime.batches.borrow(),
        vec![vec!["node.a".to_owned(), "node.b".to_owned()]],
        "every instance paused at once"
    );
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-f7",
            "pause node.b deploy-f7 refused",
            "pause node.b deploy-f7",
            "shutdown",
        ]
    );
    assert_eq!(
        host.runtime.pause_of("node.b").as_deref(),
        Some("deploy-f7")
    );

    // The queue does not clear within the key: the instance paused is released again.
    let host = FakeHost::new(&temp.path().join("work-refused"));
    let root = prepared(
        temp.path(),
        "busy-refused",
        &host,
        json!({"install": {"stop": {"busy_wait_ms": 1_000}}}),
    );
    host.runtime.boot(&["node.a", "node.b"]);
    let until = host.now_unix_ms() + 600_000;
    host.runtime
        .queued_until
        .borrow_mut()
        .insert("node.b".to_owned(), until);
    let refused = run(
        &host,
        &["stop", "--root", word(&root), "--hold", "deploy-f7"],
    );
    assert_refused(&refused, "install_stop", "runtime_stop_failed");
    assert_eq!(text(&refused, "alias"), Some("node.b"), "{refused:?}");
    assert_eq!(refused.outcome.value("count"), Some(&json!(1)));
    assert_eq!(host.runtime.pause_of("node.a"), None, "the hold released");
    assert!(host.runtime.running.get(), "nothing closed");
    assert_eq!(refused.members["hold"]["kept"], false, "{refused:?}");
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-f7",
            "pause node.b deploy-f7 refused",
            "resume node.a",
        ]
    );
}

// F-8 (review S2 M6; decision 75's retirement): the composite's own answer, with the default
// `install.hold_after_start` (held), says the idle wakes are derived again, and that the
// configuration names the retired `install.guard.blocked_windows`, which has no effect. HOLD-WAIT
// (the coordinator's ruling HW6): before it the answer also said the runs the drain cut were not
// continued (`runs_not_continued`, the fake's drain answering two runs cancelled); a tool's hold
// now stops no run, so the drain answers its runs as finished on their own (`cancelled` 0, as a
// Runtime with HOLD-WAIT answers it) and no answer carries that caveat. Renamed for it.
#[test]
fn inst2_f_8_the_composite_reports_rederived_idle_wakes_and_a_retired_key() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(
        temp.path(),
        "caveats",
        &host,
        json!({"install": {"guard": {"blocked_windows": [
            {"kind": "daily", "from": "24:00", "to": "05:40"}
        ]}}}),
    );
    host.runtime.boot(&["node.a"]);
    host.runtime.drains.borrow_mut().insert(
        "node.a".to_owned(),
        Drained {
            finished: 2,
            cancelled: 0,
        },
    );

    let answer = composite(&host, &root, "deploy-f8", &[]);
    assert_done(&answer, "install_update_apply");
    let noted = caveats(&answer);
    assert!(!noted.contains_key("runs_not_continued"), "{noted:?}");
    assert_eq!(noted["idle_wakes_rederived"]["count"], 1, "{noted:?}");
    assert_eq!(
        noted["config_key_retired"]["config_key"], "install.guard.blocked_windows",
        "{noted:?}"
    );
    assert_eq!(answer.members["hold"]["kept"], true);
}

// N4 (re-review S2; work order item 1): a rollback resumed after a crash past its gate checks,
// as `install undo` does, that no actingd runs under the root before it reverses a file: one
// found running leaves every file and the operation as they were (unfinished, for `install
// resume`); once it is gone the resumed rollback finishes as designed.
#[test]
fn inst2_n4_a_rollback_resumed_past_its_gate_reverses_nothing_while_an_actingd_runs() {
    let temp = TempDir::new().expect("tempdir");
    let setup = |name: &str| {
        let host = FakeHost::new(&temp.path().join(format!("work-{name}")));
        let root = prepared(temp.path(), name, &host, json!({}));
        host.runtime.boot(&["node.a"]);
        host.runtime
            .report_patch
            .borrow_mut()
            .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
        (host, root)
    };
    // Where the rollback's close and reversal are, from a whole run.
    let (host, root) = setup("n4-whole");
    let whole = composite(&host, &root, "deploy-n4", &[]);
    assert_refused(&whole, "install_update_apply", "deploy_rolled_back");
    let steps = journal_of(&root, &operation_id(&whole))["steps"]
        .as_array()
        .cloned()
        .expect("steps");
    let close = steps
        .iter()
        .position(|step| step["kind"] == "close" && step["intent"]["rollback"] == true)
        .expect("the rollback's close")
        + 1;
    assert_eq!(steps[close]["kind"], "reverse_files", "{steps:?}");
    let reverse = close + 1;

    let (host, root) = setup("n4");
    host.crash_after.set(Some(close));
    let stopped = composite(&host, &root, "deploy-n4", &[]);
    assert_eq!(
        code(&stopped),
        "install_operation_interrupted",
        "{stopped:?}"
    );
    let id = text(&stopped, "install_operation_id")
        .expect("the operation")
        .to_owned();
    // The journal as a crash right after the gate's pass leaves it: the rollback recorded, the
    // reversal started with its gate passed, no file reversed yet.
    let mut journal = journal_of(&root, &id);
    journal["rollback"] = json!({"started_at_unix_ms": host.now_unix_ms(), "to": C1,
        "failed": ["no_seeding"], "reversed_at_unix_ms": null});
    journal["steps"][reverse - 1]["state"] = json!("started");
    journal["steps"][reverse - 1]["evidence"] = json!({"gate_passed": true, "rollback_gate": []});
    write_json(
        &root
            .join("install")
            .join("operations")
            .join(format!("{id}.json")),
        &journal,
    );
    // An actingd runs under the root (started by hand meanwhile).
    host.processes.borrow_mut().push(RunningImage {
        pid: 7_777,
        path: format!(
            "{}\\runtime\\actingcommand-actingd.exe",
            super::files::plain(&root)
        ),
        mcp_serve: false,
        parent_pid: None,
    });
    let before = calls(&host);

    let refused = run(
        &host,
        &["resume", "--root", word(&root), "--operation", &id],
    );
    assert_eq!(
        code(&refused),
        "install_operation_interrupted",
        "{refused:?}"
    );
    let refusals = refused
        .outcome
        .causes()
        .iter()
        .filter_map(|link| {
            Some(
                link.outcome()
                    .value("install_refusal")?
                    .as_str()?
                    .to_owned(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(refusals, ["runtime_running"], "{refused:?}");
    assert!(holds_build(&root, &BuildSpec::new(C2)), "nothing reversed");
    assert_eq!(state_of(&root)["live"]["commit"], C2);
    assert_eq!(calls(&host), before, "nothing started");
    let journal = journal_of(&root, &id);
    assert_eq!(journal["steps"][reverse - 1]["state"], "started");
    assert!(
        journal["steps"]
            .as_array()
            .expect("steps")
            .iter()
            .all(|step| step["state"] != "undone"),
        "{journal}"
    );
    assert!(journal["finished_at_unix_ms"].is_null(), "unfinished");
    assert!(root.join("install").join("current.json").exists());

    host.processes.borrow_mut().clear();
    let resumed = run(
        &host,
        &["resume", "--root", word(&root), "--operation", &id],
    );
    assert_refused(&resumed, "install_update_apply", "deploy_rolled_back");
    assert_eq!(resumed.members["failed_checks"], json!(["no_seeding"]));
    assert_rolled_back_to_c1(&root, &host, &id, "n4");
}

// N1 (re-review S2; work order item 2): a close whose wait passes after `request-shutdown` was
// sent ends `runtime_stop_failed` with the hold kept, and `next` names `install start` beside
// `release-hold` (the Runtime may still go down; nothing is killed).
#[test]
fn inst2_n1_a_close_whose_wait_passes_names_install_start() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "slow-close", &host, json!({}));
    host.runtime.boot(&["node.a"]);
    host.runtime.refuse_shutdown.set(true);

    let refused = run(
        &host,
        &["stop", "--root", word(&root), "--hold", "deploy-n1"],
    );
    assert_refused(&refused, "install_stop", "runtime_stop_failed");
    assert_eq!(calls(&host), ["pause node.a deploy-n1", "shutdown"]);
    assert_eq!(
        refused.members["next"]["start"][0], "install",
        "{refused:?}"
    );
    assert_eq!(refused.members["next"]["start"][1], "start", "{refused:?}");
    assert_eq!(
        refused.members["next"]["release_hold"][5], "deploy-n1",
        "{refused:?}"
    );
    assert_eq!(refused.members["hold"]["kept"], true, "{refused:?}");
    assert_eq!(
        host.runtime.pause_of("node.a").as_deref(),
        Some("deploy-n1"),
        "the hold kept"
    );
}

// N2 (re-review S2; work order item 3): a pause refused for an operator's queued request is
// tried again once the queue is empty, though a run still holds the instance's lease (the
// operator's run, then the routine work dispatched after it): the hold is taken well within
// `install.stop.busy_wait_ms` and the pause's own drain waits for that run.
#[test]
fn inst2_n2_a_refused_pause_is_tried_again_once_the_queue_is_empty() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "leased", &host, json!({}));
    host.runtime.boot(&["node.a", "node.b"]);
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        if instance.alias == "node.b" {
            instance.lease_active = true;
        }
    }
    let until = host.now_unix_ms() + 3_000;
    host.runtime
        .queued_until
        .borrow_mut()
        .insert("node.b".to_owned(), until);

    let stopped = run(
        &host,
        &["stop", "--root", word(&root), "--hold", "deploy-n2"],
    );
    assert_done(&stopped, "install_stop");
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-n2",
            "pause node.b deploy-n2 refused",
            "pause node.b deploy-n2",
            "shutdown",
        ]
    );
    assert_eq!(
        host.runtime.pause_of("node.b").as_deref(),
        Some("deploy-n2")
    );
}

// N3 (re-review S2; work order item 4): a hold refused after other instances paused and their
// drains ended is released and ends refused; the pause step journals how the drains ended.
// HOLD-WAIT (the coordinator's ruling HW6): before it the drains cut runs (the fake answering two
// cancelled) and the answer reported them (`runs_not_continued`), the evidence counted them
// (`runs_stopped_at_checkpoint`); a tool's hold now stops no run, so the drain answers its runs as
// finished (`cancelled` 0) and neither the caveat nor that member is written. Renamed for it.
#[test]
fn inst2_n3_a_refused_hold_journals_how_its_drains_ended() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(
        temp.path(),
        "cut-refused",
        &host,
        json!({"install": {"stop": {"busy_wait_ms": 1_000}}}),
    );
    host.runtime.boot(&["node.a", "node.b"]);
    host.runtime.drains.borrow_mut().insert(
        "node.a".to_owned(),
        Drained {
            finished: 2,
            cancelled: 0,
        },
    );
    let until = host.now_unix_ms() + 600_000;
    host.runtime
        .queued_until
        .borrow_mut()
        .insert("node.b".to_owned(), until);

    let refused = run(
        &host,
        &["stop", "--root", word(&root), "--hold", "deploy-n3"],
    );
    assert_refused(&refused, "install_stop", "runtime_stop_failed");
    assert_eq!(text(&refused, "alias"), Some("node.b"), "{refused:?}");
    assert_eq!(refused.members["hold"]["kept"], false, "{refused:?}");
    assert_eq!(host.runtime.pause_of("node.a"), None, "the hold released");
    assert!(host.runtime.running.get(), "nothing closed");
    let noted = caveats(&refused);
    assert!(!noted.contains_key("runs_not_continued"), "{noted:?}");
    let journal = journal_of(&root, &operation_id(&refused));
    assert_eq!(journal["steps"][0]["kind"], "pause");
    let evidence = &journal["steps"][0]["evidence"];
    assert_eq!(
        evidence["drained"],
        json!([{"alias": "node.a", "finished": 2, "cancelled": 0}])
    );
    assert!(
        evidence.get("runs_stopped_at_checkpoint").is_none(),
        "{evidence}"
    );
}

// HOLD-WAIT T3 (the coordinator's ruling HW1, HW4; contracts/install-cli.md, "Formal stop, start
// and the hold"): the composite update with `--stop` (the one the rescue module's `deploy` runs)
// holds node.a and node.b; a run on node.b outlasts the hold's time, so the Runtime fails the pause
// of node.b `scheduling_pause_drain_incomplete` (`count` 2, the runs still in flight) at the end of
// the drain and the grace, and lifts it, asking the runs nothing. Fix round 1 (X1): that pause used
// the step's whole time, so it is not sent again (before it, it was sent once more and the drain
// waited twice): node.b is paused once, with the whole drain, and the step ends refused
// `runtime_stop_failed` (`alias` node.b) caused by that failure; node.a's pause is handed back, no
// pause is left, nothing is closed, and no file of the live build has changed.
#[test]
fn hold_wait_t3_a_composite_whose_hold_meets_a_long_run_changes_nothing_and_says_why() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(
        temp.path(),
        "long-run",
        &host,
        json!({"install": {"stop": {"drain_timeout_ms": X1_DRAIN_MS}}}),
    );
    host.runtime.boot(&["node.a", "node.b"]);
    host.runtime
        .incomplete_pause
        .borrow_mut()
        .insert("node.b".to_owned(), 2);

    let refused = composite(&host, &root, "deploy-hw", &[]);
    assert_refused(&refused, "install_update_apply", "runtime_stop_failed");
    assert_eq!(text(&refused, "alias"), Some("node.b"), "{refused:?}");
    let in_flight = refused
        .outcome
        .causes()
        .iter()
        .map(|link| link.outcome())
        .find(|cause| cause.code().as_str() == "scheduling_pause_drain_incomplete")
        .unwrap_or_else(|| panic!("the Runtime's failure as the cause: {refused:?}"))
        .value("count")
        .cloned();
    assert_eq!(in_flight, Some(json!(2)), "{refused:?}");
    assert_eq!(refused.members["hold"]["kept"], false, "{refused:?}");
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-hw",
            "pause node.b deploy-hw incomplete",
            "resume node.a",
        ]
    );
    let asked = host
        .runtime
        .pause_drains
        .borrow()
        .iter()
        .map(|(alias, _, drain)| (alias.clone(), *drain))
        .collect::<Vec<_>>();
    assert_eq!(
        asked,
        [
            ("node.a".to_owned(), X1_DRAIN_MS),
            ("node.b".to_owned(), X1_DRAIN_MS)
        ],
        "node.b paused once, with the whole drain"
    );
    assert_eq!(
        host.runtime.pause_of("node.a"),
        None,
        "the hold handed back"
    );
    assert_eq!(host.runtime.pause_of("node.b"), None, "no pause left");
    assert!(host.runtime.running.get(), "nothing closed");
    assert!(holds_build(&root, &BuildSpec::new(C1)), "no file changed");
    assert_eq!(state_of(&root)["live"]["commit"], C1);
    assert!(!caveats(&refused).contains_key("runs_not_continued"));
    let journal = journal_of(&root, &operation_id(&refused));
    assert_eq!(journal["steps"][0]["kind"], "pause");
    assert_eq!(
        journal["steps"][0]["evidence"]["drained"],
        json!([{"alias": "node.a", "finished": 0, "cancelled": 0}])
    );
}

/// HOLD-WAIT fix round 1 (X1): the `install.stop.drain_timeout_ms` of the tests that pin the pause
/// step's one span of time.
const X1_DRAIN_MS: u64 = 60_000;

/// HOLD-WAIT fix round 1 (X1): how long an operator's request stays queued on node.b.
const X1_QUEUED_MS: u64 = 3_000;

// HOLD-WAIT fix round 1 (the coordinator's X1; contracts/install-cli.md, "Formal stop, start and
// the hold"): the pause step has one span of time, `install.stop.drain_timeout_ms` from its start,
// which every refused pause shares; the branch reads the time alone. Two stops of node.a and
// node.b:
// - node.b has an operator's request queued for 3 s, so the Runtime refuses its pause at once: the
//   step waits for the queue to clear and sends node.b's pause once more (as F-7 and N2), asking
//   only for the drain left of the step's time: less than the whole drain, ending no later than the
//   drain from the step's first pauses, asked once the queue cleared; the stop is done;
// - the same queued request on node.b while a run on node.a outlasts the hold's time (the fake
//   Runtime answering node.a's pause at the end of the drain and the grace, both pauses asked side
//   by side): the first pauses used the shared time up, so neither is sent again, though node.b's
//   queue cleared long before; the stop ends refused `runtime_stop_failed` (`alias` node.a) caused
//   by node.a's failure, with no pause left and nothing closed.
#[test]
fn hold_wait_x1_a_pause_sent_again_asks_only_what_is_left_of_the_steps_time() {
    let temp = TempDir::new().expect("tempdir");
    let config = json!({"install": {"stop": {"drain_timeout_ms": X1_DRAIN_MS}}});
    let host = FakeHost::new(&temp.path().join("work"));
    let root = prepared(temp.path(), "time-left", &host, config.clone());
    host.runtime.boot(&["node.a", "node.b"]);
    let until = host.now_unix_ms() + X1_QUEUED_MS;
    host.runtime
        .queued_until
        .borrow_mut()
        .insert("node.b".to_owned(), until);

    let stopped = run(
        &host,
        &["stop", "--root", word(&root), "--hold", "deploy-x1"],
    );
    assert_done(&stopped, "install_stop");
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-x1",
            "pause node.b deploy-x1 refused",
            "pause node.b deploy-x1",
            "shutdown",
        ]
    );
    let asked = host.runtime.pause_drains.borrow().clone();
    let [
        (first, first_at, first_drain),
        (refused, refused_at, refused_drain),
        (again, again_at, again_drain),
    ] = &asked[..]
    else {
        panic!("the first pauses and node.b's once more: {asked:?}");
    };
    assert_eq!(
        (first.as_str(), *first_drain),
        ("node.a", X1_DRAIN_MS),
        "{asked:?}"
    );
    assert_eq!(
        (refused.as_str(), *refused_drain, *refused_at),
        ("node.b", X1_DRAIN_MS, *first_at),
        "asked at once, with the whole drain: {asked:?}"
    );
    assert_eq!(again, "node.b", "{asked:?}");
    assert!(
        *again_at >= until,
        "asked once the queue cleared: {asked:?}"
    );
    assert!(
        *again_drain < X1_DRAIN_MS,
        "never the whole drain again: {asked:?}"
    );
    assert!(
        *again_at + *again_drain <= *first_at + X1_DRAIN_MS,
        "only what is left of the step's time: {asked:?}"
    );
    assert!(
        *again_drain >= actingcommand_contract::MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS,
        "{asked:?}"
    );
    assert_eq!(
        host.runtime.pause_of("node.b").as_deref(),
        Some("deploy-x1")
    );

    // A run on node.a outlasts the hold's time: the shared time is used up.
    let host = FakeHost::new(&temp.path().join("work-both"));
    let root = prepared(temp.path(), "time-up", &host, config);
    host.runtime.boot(&["node.a", "node.b"]);
    host.runtime
        .incomplete_pause
        .borrow_mut()
        .insert("node.a".to_owned(), 1);
    let until = host.now_unix_ms() + X1_QUEUED_MS;
    host.runtime
        .queued_until
        .borrow_mut()
        .insert("node.b".to_owned(), until);

    let refused = run(
        &host,
        &["stop", "--root", word(&root), "--hold", "deploy-x1"],
    );
    assert_refused(&refused, "install_stop", "runtime_stop_failed");
    assert_eq!(text(&refused, "alias"), Some("node.a"), "{refused:?}");
    assert!(
        refused
            .outcome
            .causes()
            .iter()
            .any(|link| link.outcome().code().as_str() == "scheduling_pause_drain_incomplete"),
        "node.a's failure as the cause: {refused:?}"
    );
    assert_eq!(
        calls(&host),
        [
            "pause node.a deploy-x1 incomplete",
            "pause node.b deploy-x1 refused",
        ],
        "neither pause sent again"
    );
    assert_eq!(host.runtime.pause_drains.borrow().len(), 2);
    assert_eq!(host.runtime.pause_of("node.a"), None, "no pause left");
    assert_eq!(host.runtime.pause_of("node.b"), None, "no pause left");
    assert!(host.runtime.running.get(), "nothing closed");
    assert_eq!(refused.members["hold"]["kept"], false, "{refused:?}");
}

// #421 S2-IF (v0.12.21; work order rd-1028/brief-s2-instr-fix.md). Production, 10-28 10:11: S2
// rolled a good update back because the new start's `StartReport`, and the rollback start's
// again, listed three instructions kept over a changed default as dropped. The required state
// (the work order's Fix 2; contracts/install-cli.md, the post-start checks): `instructions`
// fails only on a key the start did not restore (the report's `instructions_dropped`: dropped or
// superseded) or on S0's instructions not in effect as it recorded them; a key kept over a
// changed default (`instructions_base_changed`) passes, named in the row's `base_changed`.
// - T-1: the new start kept the instruction over a changed default: the composite is done;
// - T-2: the new start dropped it (its key gone): `instructions` fails and the composite rolls
//   back;
// - T-3: the file superseded one of two instructions, the other kept over a changed default:
//   `instructions` fails on the superseded one and the composite rolls back;
// - T-4: the rollback start, its default changed back, kept it over the default: the rollback's
//   checks pass and the hold is released.

/// The instruction S0 records, as in production (a lead kept over a default that changed).
const S2IF_KEY: &str = "idle.close_app_wake_lead_ms";
/// A second instruction (T-3).
const S2IF_OTHER: &str = "scheduling.example_key";

/// A prepared root whose running Runtime has `instructions` in effect.
fn s2if_root(base: &Path, name: &str, host: &FakeHost, instructions: &[(&str, &str)]) -> PathBuf {
    let root = prepared(base, name, host, json!({}));
    host.runtime.boot(&["node.a"]);
    *host.runtime.instructions.borrow_mut() = instructions
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    root
}

/// The composite rolled back to `C1` on `instructions` alone, and the rollback start's checks
/// passed and released the hold.
fn assert_rolled_back_on_instructions(root: &Path, host: &FakeHost, answer: &super::Answer) {
    assert_refused(answer, "install_update_apply", "deploy_rolled_back");
    assert_eq!(
        answer.members["failed_checks"],
        json!(["instructions"]),
        "{answer:?}"
    );
    let rollback = &answer.members["rollback"];
    assert_eq!(rollback["released"], true, "{rollback}");
    assert_eq!(rollback["post_check"]["failed"], json!([]), "{rollback}");
    assert_rolled_back_to_c1(root, host, &operation_id(answer), "s2if");
}

// T-1: a new start that kept the instruction over a changed default passes `instructions`, names
// it, and the composite is done (the new start of 10-28 10:11).
#[test]
fn s2if_t1_an_instruction_kept_over_a_changed_default_passes_the_check() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = s2if_root(temp.path(), "base-changed", &host, &[(S2IF_KEY, "300000")]);
    host.runtime.report_patch.borrow_mut().insert(
        C2.to_owned(),
        json!({"instructions_base_changed": [S2IF_KEY]}),
    );

    let answer = composite(&host, &root, "deploy-s2if-1", &[]);
    assert_done(&answer, "install_update_apply");
    assert_eq!(
        answer.members["post_check"]["failed"],
        json!([]),
        "{answer:?}"
    );
    let row = check_row(&answer.members["post_check"], "instructions");
    assert_eq!(row["result"], "pass", "{row}");
    assert_eq!(row["values"]["base_changed"], json!([S2IF_KEY]), "{row}");
    assert_eq!(row["values"]["dropped"], json!([]), "{row}");
    assert_eq!(
        row["values"]["actual"],
        json!([{"config_key": S2IF_KEY, "value_json": "300000"}]),
        "{row}"
    );
    assert_eq!(row["values"]["expected"], row["values"]["actual"], "{row}");
    assert!(holds_build(&root, &BuildSpec::new(C2)));
    assert_eq!(*host.runtime.build.borrow(), C2);
}

// T-2: a new start that dropped the instruction (its key gone) fails `instructions`, and the
// composite rolls back.
#[test]
fn s2if_t2_a_dropped_instruction_fails_the_check() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = s2if_root(temp.path(), "dropped", &host, &[(S2IF_KEY, "300000")]);
    host.runtime.report_patch.borrow_mut().insert(
        C2.to_owned(),
        json!({"instructions_restored": 0, "instructions_dropped": [S2IF_KEY]}),
    );

    let answer = composite(&host, &root, "deploy-s2if-2", &[]);
    let row = check_row(&answer.members["post_check"], "instructions");
    assert_eq!(row["result"], "fail", "{row}");
    assert_eq!(row["fail_class"], true, "{row}");
    assert_eq!(row["values"]["dropped"], json!([S2IF_KEY]), "{row}");
    assert_eq!(row["values"]["base_changed"], json!([]), "{row}");
    assert_rolled_back_on_instructions(&root, &host, &answer);
}

// T-3: a new start where the file superseded one instruction and kept the other over a changed
// default fails `instructions` on the superseded one; the kept one does not mask it.
#[test]
fn s2if_t3_a_superseded_instruction_fails_the_check() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = s2if_root(
        temp.path(),
        "superseded",
        &host,
        &[(S2IF_KEY, "300000"), (S2IF_OTHER, "1")],
    );
    host.runtime.report_patch.borrow_mut().insert(
        C2.to_owned(),
        json!({"instructions_restored": 1, "instructions_dropped": [S2IF_OTHER],
            "instructions_base_changed": [S2IF_KEY]}),
    );

    let answer = composite(&host, &root, "deploy-s2if-3", &[]);
    let row = check_row(&answer.members["post_check"], "instructions");
    assert_eq!(row["result"], "fail", "{row}");
    assert_eq!(row["values"]["dropped"], json!([S2IF_OTHER]), "{row}");
    assert_eq!(row["values"]["base_changed"], json!([S2IF_KEY]), "{row}");
    assert_rolled_back_on_instructions(&root, &host, &answer);
}

// T-4: the rollback start, the default changed back, kept the instruction over it: the
// rollback's `instructions` passes, names it, and the hold is released (the rollback start of
// 10-28 10:11). The new build fails `no_seeding` to roll back.
#[test]
fn s2if_t4_the_rollback_start_with_the_default_changed_back_passes_the_check() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = s2if_root(temp.path(), "changed-back", &host, &[(S2IF_KEY, "300000")]);
    {
        let mut patches = host.runtime.report_patch.borrow_mut();
        patches.insert(
            C2.to_owned(),
            json!({"tagged_state": "seed", "instructions_base_changed": [S2IF_KEY]}),
        );
        patches.insert(
            C1.to_owned(),
            json!({"instructions_base_changed": [S2IF_KEY]}),
        );
    }

    let answer = composite(&host, &root, "deploy-s2if-4", &[]);
    assert_refused(&answer, "install_update_apply", "deploy_rolled_back");
    assert_eq!(answer.members["failed_checks"], json!(["no_seeding"]));
    assert_eq!(
        check_row(&answer.members["post_check"], "instructions")["result"],
        "pass"
    );
    let rollback = &answer.members["rollback"];
    assert_eq!(rollback["released"], true, "{rollback}");
    assert_eq!(rollback["post_check"]["failed"], json!([]), "{rollback}");
    let row = check_row(&rollback["post_check"], "instructions");
    assert_eq!(row["result"], "pass", "{row}");
    assert_eq!(row["values"]["base_changed"], json!([S2IF_KEY]), "{row}");
    assert_eq!(row["values"]["dropped"], json!([]), "{row}");
    assert_rolled_back_to_c1(&root, &host, &operation_id(&answer), "changed-back");
}

// Register §1.242 (INST-UNDO-EDGE, 0.12.36; brief rd-1031/brief-inst-undo-edge.md;
// contracts/install-cli.md, "Undo and resume"): `install undo` applies the interface edges, then
// the whole rollback gate, toward the build before the operation whenever the operation started a
// Runtime of its own build; the composite's own start counts. The target raises `ledger` to
// [3, 5] over C1's [3, 4],
// so a rollback to C1 fails `previous_max_in_next`.

const ACCEPT_ONE_WAY: &[&str] = &["--accept-ledger-one-way"];

fn one_way_target() -> BuildSpec {
    let mut target = BuildSpec::new(C2);
    target.runtime.speaks["ledger"] = json!([3, 5]);
    target.tools.speaks["ledger"] = json!([3, 5]);
    target
}

/// A fake host of its own (a hold's pauses persist on the fake Runtime) and a root whose running
/// `C1` a composite can update to `target`.
fn undo_edge_root(
    temp: &TempDir,
    name: &str,
    config: Value,
    target: &BuildSpec,
) -> (FakeHost, PathBuf) {
    let host = FakeHost::new(&temp.path().join(format!("work-{name}")));
    let root = prepared_with(temp.path(), name, &host, config, target);
    host.runtime.boot(&["node.a"]);
    (host, root)
}

fn undo(host: &FakeHost, root: &Path, operation: &str) -> super::Answer {
    run(
        host,
        &["undo", "--root", word(root), "--operation", operation],
    )
}

/// The undo refused by the failed ledger edge, its values in `edges`.
fn assert_refused_by_the_ledger_edge(answer: &super::Answer) {
    assert_refused(answer, "install_undo", "interface_edge");
    assert_eq!(text(answer, "commit_sha"), Some(C1), "{answer:?}");
    assert_eq!(answer.outcome.value("count"), Some(&json!(1)), "{answer:?}");
    let expected = json!({
        "interface": "ledger",
        "check": "previous_max_in_next",
        "result": "fail",
        "parties": [
            {"party": "Rp", "source": "manifest", "range": [3, 5]},
            {"party": "R*", "source": "manifest", "range": [3, 4]},
        ],
    });
    let failed = answer.members["edges"]
        .as_array()
        .expect("the edges")
        .iter()
        .filter(|edge| edge["result"] == "fail")
        .collect::<Vec<_>>();
    assert_eq!(failed, [&expected], "{answer:?}");
}

/// The undo reversed the update: the previous build is back and no operation stays unfinished.
fn assert_undone(answer: &super::Answer, root: &Path) {
    assert_done(answer, "install_undo");
    assert!(holds_build(root, &BuildSpec::new(C1)), "{answer:?}");
    assert_eq!(state_of(root)["live"]["commit"], C1);
    assert!(!root.join("install").join("current.json").exists());
}

/// Refused by the edge with nothing below the root changed, the new build still live.
fn assert_undo_refused_unchanged(host: &FakeHost, root: &Path, operation: &str) {
    let before = tree(root);
    assert_refused_by_the_ledger_edge(&undo(host, root, operation));
    assert_eq!(tree(root), before, "nothing changed");
    assert!(holds_build(root, &one_way_target()));
    assert_eq!(state_of(root)["live"]["commit"], C2);
    assert!(journal_of(root, operation)["undo"].is_null());
}

// Test 1: a finished composite across a one-way ledger, its Runtime stopped outside the install
// commands: no Runtime started after the operation ended, and the undo is still refused.
#[test]
fn inst_undo_edge_1_a_finished_composite_across_a_one_way_ledger_refuses_and_changes_nothing() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = undo_edge_root(&temp, "finished", json!({}), &one_way_target());
    let answer = composite(&host, &root, "deploy-edge", ACCEPT_ONE_WAY);
    assert_done(&answer, "install_update_apply");
    let id = operation_id(&answer);
    assert_refused(&undo(&host, &root, &id), "install_undo", "runtime_running");

    host.runtime.running.set(false);
    assert_undo_refused_unchanged(&host, &root, &id);
}

// Test 2: the same without a ledger change: the edges pass, the whole rollback gate is evaluated
// (the coordinator's decision of 11-01 on the first report: once it has started, an undo is a
// rollback) and passes, and the update is undone.
#[test]
fn inst_undo_edge_2_without_a_ledger_change_a_finished_composite_is_undone() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = undo_edge_root(&temp, "same", json!({}), &BuildSpec::new(C2));
    let answer = composite(&host, &root, "deploy-edge", &[]);
    assert_done(&answer, "install_update_apply");
    host.runtime.running.set(false);
    host.log.borrow_mut().clear();

    assert_undone(&undo(&host, &root, &operation_id(&answer)), &root);
    for part in [" events ", "check-config"] {
        assert!(
            host.log.borrow().iter().any(|line| line.contains(part)),
            "the gate's {part}: {:?}",
            host.log.borrow()
        );
    }
}

// Test 3: an unfinished composite before its start undoes as it did. From its start on it is
// judged: a start done, and a start begun whose journal cannot say whether it spawned (the crash
// before its first progress).
#[test]
fn inst_undo_edge_3_an_unfinished_composite_is_judged_once_its_start_may_have_spawned() {
    let temp = TempDir::new().expect("tempdir");
    let interrupted = |name: &str, step: Option<usize>| {
        let (host, root) = undo_edge_root(&temp, name, json!({}), &one_way_target());
        host.crash_after.set(step);
        let answer = composite(&host, &root, "deploy-edge", ACCEPT_ONE_WAY);
        (host, root, answer)
    };
    let (_host, root, whole) = interrupted("whole", None);
    assert_done(&whole, "install_update_apply");
    let start = journal_of(&root, &operation_id(&whole))["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["kind"] == "start"))
        .and_then(|step| step["n"].as_u64())
        .and_then(|n| usize::try_from(n).ok())
        .expect("the start step");

    // Before the start.
    let (host, root, stopped) = interrupted("before", Some(start - 1));
    assert_eq!(
        code(&stopped),
        "install_operation_interrupted",
        "{stopped:?}"
    );
    assert!(!host.runtime.running.get());
    assert_undone(&undo(&host, &root, &operation_id(&stopped)), &root);

    // The start begun, no evidence journalled.
    let (host, root, stopped) = interrupted("begun", Some(start - 1));
    let id = operation_id(&stopped);
    let mut journal = journal_of(&root, &id);
    journal["steps"][start - 1]["state"] = json!("started");
    write_json(
        &root
            .join("install")
            .join("operations")
            .join(format!("{id}.json")),
        &journal,
    );
    assert_undo_refused_unchanged(&host, &root, &id);
    assert!(root.join("install").join("current.json").is_file());

    // The start done, its Runtime stopped outside the install commands.
    let (host, root, stopped) = interrupted("started", Some(start));
    let id = operation_id(&stopped);
    host.runtime.running.set(false);
    assert_undo_refused_unchanged(&host, &root, &id);
    assert!(root.join("install").join("current.json").is_file());
}

// Test 4: a failed post-start check. Across the edge the automatic rollback is refused and the
// new build stays; the undo, once that Runtime is stopped, meets the same edge. Without a ledger
// change the rollback runs, and the operation no longer holds the live build to undo.
#[test]
fn inst_undo_edge_4_after_a_failed_post_check_the_undo_meets_the_edge_the_rollback_met() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = undo_edge_root(&temp, "gate", json!({}), &one_way_target());
    host.runtime
        .report_patch
        .borrow_mut()
        .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
    let answer = composite(&host, &root, "deploy-edge", ACCEPT_ONE_WAY);
    assert_refused(&answer, "install_update_apply", "rollback_gate_failed");
    assert_eq!(
        answer.outcome.value("rollback_gate_parts"),
        Some(&json!(["interface_edges"]))
    );
    assert!(host.runtime.running.get(), "the new Runtime keeps running");
    host.runtime.running.set(false);
    assert_undo_refused_unchanged(&host, &root, &operation_id(&answer));

    let (host, root) = undo_edge_root(&temp, "rolled", json!({}), &BuildSpec::new(C2));
    host.runtime
        .report_patch
        .borrow_mut()
        .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
    let answer = composite(&host, &root, "deploy-edge", &[]);
    assert_refused(&answer, "install_update_apply", "deploy_rolled_back");
    host.runtime.running.set(false);
    let before = tree(&root);
    let refused = undo(&host, &root, &operation_id(&answer));
    assert_eq!(code(&refused), "actingctl_usage_invalid", "{refused:?}");
    assert_eq!(tree(&root), before, "nothing changed");

    // A rollback interrupted past its gate, before and after its reversal: already judged, and
    // the live tree may no longer be the new build's, so the undo finishes the reversal.
    let reverse = journal_of(&root, &operation_id(&answer))["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["kind"] == "reverse_files"))
        .and_then(|step| step["n"].as_u64())
        .and_then(|n| usize::try_from(n).ok())
        .expect("the reversal step");
    for (name, step) in [("closed", reverse - 1), ("reversed", reverse)] {
        let (host, root) = undo_edge_root(&temp, name, json!({}), &BuildSpec::new(C2));
        host.runtime
            .report_patch
            .borrow_mut()
            .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
        host.crash_after.set(Some(step));
        let stopped = composite(&host, &root, "deploy-edge", &[]);
        assert_eq!(
            code(&stopped),
            "install_operation_interrupted",
            "{name}: {stopped:?}"
        );
        assert!(!host.runtime.running.get(), "{name}");
        assert_undone(&undo(&host, &root, &operation_id(&stopped)), &root);
    }
}

// Decision 1 of 11-01: the automatic rollback refused by `ledger_readability`, the edges passing:
// once that Runtime has stopped the undo is refused the same way, nothing changed; a forward fix
// only, until the gate passes.
#[test]
fn inst_undo_edge_7_after_a_rollback_the_reader_refused_the_undo_meets_the_same_part() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = undo_edge_root(&temp, "reader", json!({}), &BuildSpec::new(C2));
    host.runtime
        .report_patch
        .borrow_mut()
        .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
    host.programs.unreadable.replace(Some((C1.to_owned(), 100)));
    let answer = composite(&host, &root, "deploy-edge", &[]);
    assert_refused(&answer, "install_update_apply", "rollback_gate_failed");
    assert_eq!(
        answer.outcome.value("rollback_gate_parts"),
        Some(&json!(["ledger_readability"]))
    );
    let id = operation_id(&answer);
    host.runtime.running.set(false);

    let before = tree(&root);
    let refused = undo(&host, &root, &id);
    assert_refused(&refused, "install_undo", "rollback_gate_failed");
    assert_eq!(
        refused.outcome.value("rollback_gate_parts"),
        Some(&json!(["ledger_readability"])),
        "{refused:?}"
    );
    assert_eq!(tree(&root), before, "nothing changed");
    assert!(holds_build(&root, &BuildSpec::new(C2)));
    assert_eq!(state_of(&root)["live"]["commit"], C2);
    assert!(journal_of(&root, &id)["undo"].is_null());

    host.programs.unreadable.replace(None);
    assert_undone(&undo(&host, &root, &id), &root);
}

// Decision 2 of 11-01: a composite's success names `next.undo` unless the edges would refuse it.
// The hold is released here: a hold kept names `release-hold` in `next` instead.
#[test]
fn inst_undo_edge_8_a_composites_next_names_undo_only_when_the_edges_would_pass() {
    let temp = TempDir::new().expect("tempdir");
    let config = json!({"install": {"hold_after_start": false}});

    let (host, root) = undo_edge_root(&temp, "names", config.clone(), &BuildSpec::new(C2));
    let answer = composite(&host, &root, "deploy-edge", &[]);
    assert_done(&answer, "install_update_apply");
    assert_eq!(answer.members["next"]["undo"][1], "undo", "{answer:?}");

    let (host, root) = undo_edge_root(&temp, "omits", config, &one_way_target());
    let answer = composite(&host, &root, "deploy-edge", ACCEPT_ONE_WAY);
    assert_done(&answer, "install_update_apply");
    assert!(answer.members.get("next").is_none(), "{answer:?}");
    host.runtime.running.set(false);
    assert_undo_refused_unchanged(&host, &root, &operation_id(&answer));
}

// A deploy that failed at its start (the brief's second failure case). A process that spawned counts, whether it exited
// (the automatic rollback then refused by the edge) or was left running at its deadline and has
// gone since; a start refused before any spawn started nothing, and the undo works as it did.
#[test]
fn inst_undo_edge_5_a_failed_start_counts_only_when_a_process_spawned() {
    let temp = TempDir::new().expect("tempdir");

    let (host, root) = undo_edge_root(&temp, "exits", json!({}), &one_way_target());
    {
        let mut starts = host.runtime.starts.borrow_mut();
        starts.push_back(FakeStart::Exits { code: 3 });
        starts.push_back(FakeStart::Exits { code: 3 });
    }
    let answer = composite(&host, &root, "deploy-edge", ACCEPT_ONE_WAY);
    assert_refused(&answer, "install_update_apply", "rollback_gate_failed");
    assert!(!host.runtime.running.get());
    assert_undo_refused_unchanged(&host, &root, &operation_id(&answer));

    let (host, root) = undo_edge_root(
        &temp,
        "hangs",
        json!({"install": {"start": {"ready_timeout_ms": 60_000}}}),
        &one_way_target(),
    );
    host.runtime.starts.borrow_mut().push_back(FakeStart::Hangs);
    let answer = composite(&host, &root, "deploy-edge", ACCEPT_ONE_WAY);
    assert_refused(&answer, "install_update_apply", "runtime_start_failed");
    assert_eq!(answer.members["start"]["left_running"], true, "{answer:?}");
    assert!(!host.runtime.running.get());
    assert_undo_refused_unchanged(&host, &root, &operation_id(&answer));

    let (host, root) = undo_edge_root(&temp, "memory", json!({}), &one_way_target());
    host.memory_mb.set(1_000);
    let answer = composite(
        &host,
        &root,
        "deploy-edge",
        &["--accept-ledger-one-way", "--ack-guard", "memory"],
    );
    assert_refused(&answer, "install_update_apply", "guard_failed");
    assert!(
        !calls(&host).iter().any(|call| call.starts_with("spawn")),
        "{:?}",
        calls(&host)
    );
    assert_undone(&undo(&host, &root, &operation_id(&answer)), &root);
}
