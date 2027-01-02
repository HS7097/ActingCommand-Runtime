// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #453, since 0.12.205 (contracts/install-cli.md, "Stopped while a file is replaced"): an
// operation that stops anywhere while the configuration or a build manifest is replaced or put back
// is found again from the program's own place, says where it stands, and is finished or taken back.
// The process ends at a point of its own renames (`files::stops`: before and after each one of these
// three files, their parts and their copies), by an unwind no error path of the installer sees; every
// command after it locates the root as `rescue::answer_here` does (`recover::location` with the path
// of a program of the root, never a location made by hand).
// - t1: an update, every point: the manifests are at their path, each whole, the one of before or the
//   new one; `op status` names the swap it stopped in and both commands; `op resume` ends with the new
//   build, `undo` with the one of before, and the next plan is not refused for what was left.
// - t2: a configuration replaced while no Runtime runs, every point, the same.
// - t3: an undo, every point, of both: the file is at its path, whole, so every row finds the root;
//   `op status` names `undo` alone, `op resume` is refused and moves nothing, `undo` ends it with one
//   copy kept of what it took back, which its answer and the step's record name, also when the file was
//   back before it ran (so does t11's).
// - t4: the stop a build before 0.12.205 leaves between its two renames (the live file is the kept
//   one): only the three rows find the root; with an actingd under it nothing is moved; then both
//   commands end it.
// - t5: a file no unfinished operation accounts for is not guessed: the answer of before, naming the
//   operation when there is one. Nor is a copy its journal names somewhere else read. A manifest
//   another hand took after its swap was done is not put back: neither command moves anything, and
//   `op status` names neither, until it is there again.
// - t6: while a command holds the writer lock `op status` says so and names nothing to run; nor does it
//   for a stop, which holds no lock: it says that it cannot be told.
// - t7: an automatic rollback, every point of its reversal: the manifests are at their path, each
//   whole; `op resume` ends it rolled back, `undo` with the build of before.
// - t8: a root started once, its update stopped in the middle and undone, starts again: the seeding
//   its second start does by design passes `no_seeding`, since the undo keeps what the close read.
// - t9: a configuration replaced while the Runtime runs (held, closed, started again), every point: the
//   file is at its path, and `op resume` ends with the new file and a Runtime on it, `undo` with the
//   one of before.
// - t10: the undo of that one once its new start is up and the Runtime runs on the new file, every
//   point: the file is at its path, every row finds the root, and `undo` ends it with the Runtime
//   running (before, a stop between its two renames was refused by the stopped rule for good).
// - t11: the stop an undo of a build before 0.12.205 leaves between its two renames, of an update, of a
//   configuration replaced while stopped, and of one replaced with a restart while its Runtime runs:
//   `undo` ends each.
// - t12: a file another process holds open without sharing its deletion: the rename over it is refused,
//   the old file stays, the copy and the part beside it, and both commands go on once it is let go; the
//   same for the rename that puts it back.
// - t13: an update stopped while the Runtime runs: `op status` names `op resume` alone, since `undo` is
//   refused `runtime_running`; once it is stopped, both.
// - t14: a root moved to another folder after such a stop: the copy is read beside the file, where the
//   root lies now.
// - t15: the automatic return to the replaced configuration, whose new start ended, every point: what is
//   half written is never the swap's part itself but a copy beside it; no Runtime runs, and both
//   `op resume` (the Runtime started on the file of before) and `undo` end it. Before, the part was
//   written at its own name: a stop in that write was refused at every `op resume` for good.
// - t16: the same four points while the Runtime runs: of the undo of a change it took, `undo` again ends
//   it; of a change it refused, `op resume`.
// The machine is the fake host of `fixture.rs`: no device, no sleep; every root is a temporary folder
// with neutral files.

use super::files::{self, stops};
use super::fixture::{
    BuildSpec, C1, C2, FakeChange, FakeHost, FakeStart, Skip, code, live_root, run, sha256_hex,
    tree, word, write_json,
};
use super::gate_external_e3::{ADD, APPLIES, Bench};
use super::host::{Host, RunningImage};
use super::lock::WriterLock;
use super::recover;
use super::state::Paths;
use crate::agent_channel::Answer as Answered;
use crate::codes::InstallLocation;
use crate::rescue::{self, Context};
use actingcommand_contract::outcome::Outcome;
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_lab_ops::locate;
use serde_json::{Value, json};
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::slice;
use tempfile::TempDir;

const CONFIG: &str = "actingd.config.json";
const RUNTIME: &str = "runtime/BUILD-MANIFEST.json";
const TOOLS: &str = "tools/BUILD-MANIFEST.json";
/// The three rows that go on from a stopped operation or say where it stands.
const ROWS: [&str; 3] = ["op status", "op resume", "undo"];
/// The two that end it.
const ENDINGS: [&str; 2] = ["op resume", "undo"];
/// The hold of the updates made while the Runtime runs.
const HOLD: &str = "neutral-update";
/// `FILE_SHARE_READ`: a handle that lets others read the file, not rename another over it.
const SHARE_READ: u32 = 1;

/// Runs `doing` in a process that ends at the point `point` of its renames; whether it got there.
fn dies_at<T>(point: usize, doing: impl FnOnce() -> T) -> bool {
    stops::at(point);
    match catch_unwind(AssertUnwindSafe(doing)) {
        Ok(_) => {
            assert!(stops::clear(), "point {point} was passed");
            false
        }
        Err(payload) if payload.is::<stops::Died>() => true,
        Err(other) => resume_unwind(other),
    }
}

/// A root whose live build is `C1`, adopted, and that keeps `C2`; no Runtime runs.
fn prepared(base: &Path, name: &str) -> (FakeHost, PathBuf) {
    let host = FakeHost::new(&base.join(format!("{name}-work")));
    let root = live_root(base, name, &BuildSpec::new(C1));
    let adopted = run(&host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    let release = base.join(format!("{name}-release"));
    BuildSpec::new(C2).write_release(&release);
    let staged = run(
        &host,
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
    (host, root)
}

/// [`prepared`] with the Runtime of `C1` running, one start of it logged (the rollback gate's open).
fn running(base: &Path, name: &str) -> (FakeHost, PathBuf) {
    let (host, root) = prepared(base, name);
    let open = json!({"schema_version": "actingcommand.outcome.v1", "code": "ledger_opened",
        "category": "info", "values": {"sql_read_ms": 0, "verify_ms": 0, "material_ms": 0,
        "restore_ms": 0, "meta_ms": 10, "tail_ms": 20, "index_ms": 900, "import_ms": 0,
        "timeout_ms": 600_000}});
    let at = host.now_unix_ms();
    fs::write(
        root.join(format!("actingd-{at}.log")),
        format!("OUTCOME actingd: {open}\n"),
    )
    .expect("the start's log");
    host.runtime.boot(&["node.a"]);
    (host, root)
}

/// The words that apply the update to `C2`, planned now: alone, or (`composite`) with the Runtime's
/// stop before it and its start after it.
fn update_words(host: &FakeHost, root: &Path, composite: bool) -> Vec<String> {
    let mut plan = vec!["update", "plan", "--root", word(root), "--build", C2];
    if composite {
        plan.push("--preview");
    }
    let planned = run(host, &plan);
    assert_eq!(code(&planned), "install_command_done", "{planned:?}");
    let plan_id = planned.members["plan_id"].as_str().expect("a plan id");
    let mut words = vec![
        "update",
        "apply",
        "--root",
        word(root),
        "--build",
        C2,
        "--plan",
        plan_id,
    ];
    if composite {
        words.extend(["--stop", "--hold", HOLD, "--start"]);
    }
    words.into_iter().map(str::to_owned).collect()
}

fn apply(host: &FakeHost, words: &[String]) -> super::Answer {
    let words = words.iter().map(String::as_str).collect::<Vec<_>>();
    run(host, &words)
}

/// A file with the same document as the root's configuration in other bytes, and the bytes of both:
/// of before, then of the file.
fn candidate(base: &Path, root: &Path) -> (PathBuf, Vec<u8>, Vec<u8>) {
    let old = fs::read(root.join(CONFIG)).expect("the configuration");
    let document: Value = serde_json::from_slice(&old).expect("JSON");
    let new = serde_json::to_vec(&document).expect("JSON");
    assert_ne!(old, new);
    let file = base.join("candidate.json");
    fs::write(&file, &new).expect("the candidate");
    (file, old, new)
}

/// The places a person runs a program of the root from: the build kept of `C1`, and the live Tools.
fn programs(root: &Path) -> [PathBuf; 2] {
    let kept = root.join("install").join("builds").join(C1);
    [kept, root.to_path_buf()].map(|base| base.join("tools").join("actinglab.exe"))
}

/// The rescue row `row` with `params`, asked of the kept build's program: its root found from there.
fn ask(host: &FakeHost, root: &Path, row: &str, params: Value) -> (Value, u8) {
    let [program, _] = programs(root);
    let location = recover::location(host, row, &program)
        .unwrap_or_else(|unlocated| panic!("{row}: no root: {unlocated:?}"));
    let context = Context {
        host,
        location: &location,
        initiator: Initiator::LabRescue,
    };
    let Value::Object(params) = params else {
        panic!("parameters are an object: {params}");
    };
    match rescue::answer_with(&context, row, &params) {
        Answered::Line(exit) => (exit.line.expect("an encoded line"), exit.code),
        other => panic!("{row}: a line, not {other:?}"),
    }
}

/// What holds after every stop: each program of the root finds it and its state root for the three
/// rows, and `op status` answers. The operation's id and that answer. A copy that was being written is
/// left half, as the stop of its write leaves it.
fn stopped(host: &FakeHost, root: &Path, label: &str) -> (String, Value) {
    for folder in [root.to_path_buf(), root.join("runtime"), root.join("tools")] {
        for entry in fs::read_dir(&folder).expect("a folder").flatten() {
            let path = entry.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "copy")
            {
                let bytes = fs::read(&path).expect("the copy");
                fs::write(&path, &bytes[..bytes.len() / 2]).expect("half of the copy");
            }
        }
    }
    for program in programs(root) {
        for row in ROWS {
            let found = recover::location(host, row, &program)
                .unwrap_or_else(|unlocated| panic!("{label}: {row}: {unlocated:?}"));
            assert_eq!(found.root, root, "{label}: {row}");
            assert_eq!(found.config, root.join(CONFIG), "{label}: {row}");
            assert_eq!(
                found.state_root,
                files::with_suffix(root, "-state"),
                "{label}: {row}"
            );
        }
    }
    let (status, exit) = ask(host, root, "op status", json!({}));
    assert_eq!(exit, 0, "{label}: {status}");
    let id = status["unfinished"]["operation_id"]
        .as_str()
        .unwrap_or_else(|| panic!("{label}: an unfinished operation: {status}"))
        .to_owned();
    (id, status)
}

/// `op status` of an operation that stopped in the swap of `file`, which is there unless `away`.
fn assert_in_the_swap(status: &Value, id: &str, file: &str, away: bool, label: &str) {
    let stopped_at = &status["stopped_at"];
    assert_eq!(stopped_at["step"]["kind"], "swap_file", "{label}: {status}");
    assert_eq!(stopped_at["step"]["target"], file, "{label}: {status}");
    assert_eq!(stopped_at["step"]["state"], "started", "{label}: {status}");
    assert_eq!(stopped_at["running"], json!(false), "{label}: {status}");
    assert_eq!(stopped_at["undo"], json!(false), "{label}: {status}");
    assert_eq!(stopped_at["ended"], json!(false), "{label}: {status}");
    let missing = if away { json!([file]) } else { json!([]) };
    assert_eq!(stopped_at["missing"], missing, "{label}: {status}");
    assert_eq!(
        status["next"],
        json!({"resume": ["op", "resume", id], "undo": ["undo", id]}),
        "{label}: {status}"
    );
}

/// `op status` of an operation whose command may still run for all that can be told: it says that, and
/// names nothing to run.
fn assert_untold(status: &Value, label: &str) {
    let stopped_at = &status["stopped_at"];
    assert_eq!(
        stopped_at.get("running"),
        Some(&Value::Null),
        "{label}: {status}"
    );
    assert!(stopped_at["note"].is_string(), "{label}: {status}");
    assert!(status.get("next").is_none(), "{label}: {status}");
}

/// A root with one change an undo takes back, the bytes of its configuration before, and those of
/// [`candidate`]'s file.
struct Changed {
    host: FakeHost,
    root: PathBuf,
    id: String,
    old: Vec<u8>,
    new: Vec<u8>,
}

/// The change `case` made: an `update` to `C2` or a `config` replaced, while no Runtime runs, each
/// ended; or a `restart`, a configuration replaced while the Runtime runs, whose command ended once its
/// new start was up: the operation is unfinished and the Runtime runs on the new file.
fn changed(base: &Path, case: &str, name: &str) -> Changed {
    let (host, root) = if case == "restart" {
        running(base, name)
    } else {
        prepared(base, name)
    };
    let (file, old, new) = candidate(base, &root);
    let id = if case == "update" {
        let applied = apply(&host, &update_words(&host, &root, false));
        assert_eq!(code(&applied), "install_command_done", "{applied:?}");
        applied.outcome.value("install_operation_id").cloned()
    } else {
        // The pause, the close, the part, the swap, the start.
        host.crash_after.set((case == "restart").then_some(5));
        let (line, exit) = ask(&host, &root, "config replace", json!({"file": word(&file)}));
        assert_eq!(exit == 0, case == "config", "{name}: {line}");
        line["outcome"]["values"]
            .get("install_operation_id")
            .cloned()
    };
    let id = id.as_ref().and_then(Value::as_str).expect("the operation");
    if case == "restart" {
        let journal = journal_of(&root, id);
        assert_eq!(journal["steps"][4]["kind"], "start", "{name}: {journal}");
        assert_eq!(journal["steps"][4]["state"], "done", "{name}: {journal}");
        assert!(journal["finished_at_unix_ms"].is_null(), "{name}");
        assert!(host.runtime.running.get(), "{name}");
    }
    if case != "update" {
        let now = fs::read(root.join(CONFIG)).expect("the configuration");
        assert_eq!(now, new, "{name}");
    }
    Changed {
        id: id.to_owned(),
        host,
        root,
        old,
        new,
    }
}

/// The copies kept of `file` as `<file>.rolledback-<ms>`, whole.
fn rolled_back(root: &Path, file: &str) -> Vec<Vec<u8>> {
    let marker = format!("{file}.rolledback-");
    tree(root)
        .into_iter()
        .filter(|(name, _)| {
            name.strip_prefix(&marker)
                .is_some_and(|ms| ms.parse::<u64>().is_ok())
        })
        .map(|(_, bytes)| bytes)
        .collect()
}

/// The step that swaps `file` in the journal of `id`.
fn swap_step(root: &Path, id: &str, file: &str) -> Value {
    let journal = journal_of(root, id);
    journal["steps"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .find(|step| step["kind"] == "swap_file" && step["target"] == file)
        })
        .cloned()
        .unwrap_or_else(|| panic!("the swap of {file}: {journal}"))
}

/// The intent of that step.
fn swap_intent(root: &Path, id: &str, file: &str) -> Value {
    swap_step(root, id, file)["intent"].clone()
}

/// Whether `kept`, the list of an undo's answer or of a step it reversed, names a copy of `file` kept
/// as `<file>.rolledback-<ms>`.
fn names_the_copy(kept: &Value, file: &str) -> bool {
    let named = format!("/{file}.rolledback-");
    kept.as_array().is_some_and(|kept| {
        kept.iter()
            .filter_map(Value::as_str)
            .any(|path| path.replace('\\', "/").contains(&named))
    })
}

/// What a stop at the point `point` of the four in which the configuration swapped by `id` is put back
/// (its part made again, then the file of before renamed over it) leaves, its copy left half by
/// [`stopped`]: a whole file at the path, the one of before only after its own rename; the part whole or
/// not there; what is half written beside it, under another name.
fn assert_put_back_stopped(root: &Path, id: &str, point: usize, label: &str) {
    let intent = swap_intent(root, id, CONFIG);
    let holds = |path: &Path, version: &str| {
        let bytes = fs::read(path).unwrap_or_else(|error| panic!("{label}: {error}"));
        intent[version] == json!(sha256_hex(&bytes))
    };
    let version = if point < 3 { "sha256" } else { "old_sha256" };
    assert!(holds(&root.join(CONFIG), version), "{label}: the file");
    let part = root.join(intent["part"].as_str().expect("the part's name"));
    let copy = files::with_suffix(&part, ".copy");
    if point == 0 {
        assert!(!part.exists(), "{label}: no part yet");
        assert!(!holds(&copy, "sha256"), "{label}: half of it, beside");
    } else {
        assert!(holds(&part, "sha256"), "{label}: the part, whole");
        assert!(!copy.exists(), "{label}: nothing half written");
    }
}

/// `op resume` of an operation whose undo began is refused, and moves nothing.
fn assert_resume_refused(host: &FakeHost, root: &Path, op: &Value, label: &str) {
    let before = tree(root);
    let (line, exit) = ask(host, root, "op resume", op.clone());
    assert_eq!(exit, 1, "{label}: {line}");
    assert_eq!(
        line["outcome"]["code"], "actingctl_usage_invalid",
        "{label}: {line}"
    );
    assert_eq!(tree(root), before, "{label}: nothing moved");
}

/// `file` held open as a process does that shares it for reading alone.
fn held(root: &Path, file: &str) -> fs::File {
    fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(root.join(file))
        .expect("hold the file open")
}

/// Whether the root's program files are those of the build `commit`, whole.
fn holds_build(root: &Path, commit: &str) -> bool {
    let spec = BuildSpec::new(commit);
    [("runtime", &spec.runtime), ("tools", &spec.tools)]
        .iter()
        .all(|(half, part)| {
            let live = tree(&root.join(half));
            part.entries()
                .iter()
                .all(|(path, bytes)| live.get(path) == Some(bytes))
        })
}

/// Both manifests are at their path, each that of `C1` or that of `C2`, whole.
fn assert_manifests_in_place(root: &Path, label: &str) {
    for (half, file) in [("runtime", RUNTIME), ("tools", TOOLS)] {
        let now = fs::read(root.join(file)).unwrap_or_else(|error| panic!("{label}: {error}"));
        let whole = [C1, C2].into_iter().any(|commit| {
            let spec = BuildSpec::new(commit);
            let part = if half == "runtime" {
                spec.runtime
            } else {
                spec.tools
            };
            part.entries()
                .iter()
                .any(|(path, bytes)| path == "BUILD-MANIFEST.json" && *bytes == now)
        });
        assert!(whole, "{label}: {file}");
    }
}

/// The operation is over: nothing unfinished and no part left beside a file, so that (while no Runtime
/// runs) the next plan is made.
fn assert_over(host: &FakeHost, root: &Path, label: &str) {
    assert!(
        !root.join("install").join("current.json").exists(),
        "{label}: unfinished"
    );
    let parts = tree(root)
        .into_keys()
        .filter(|name| !name.starts_with("install/") && name.ends_with(".part"))
        .collect::<Vec<_>>();
    assert!(parts.is_empty(), "{label}: {parts:?}");
    if !host.runtime.running.get() {
        let planned = run(
            host,
            &["update", "plan", "--root", word(root), "--build", C2],
        );
        assert_eq!(
            code(&planned),
            "install_command_done",
            "{label}: {planned:?}"
        );
    }
}

fn journal_of(root: &Path, id: &str) -> Value {
    let path = root
        .join("install")
        .join("operations")
        .join(format!("{id}.json"));
    serde_json::from_slice(&fs::read(path).expect("the journal")).expect("journal JSON")
}

/// Whether `outcome` names the unfinished operation `id` in a link.
fn names_operation(outcome: &Outcome, id: &str) -> bool {
    outcome
        .causes()
        .iter()
        .any(|link| link.outcome().value("install_operation_id") == Some(&json!(id)))
}

#[test]
fn midway_t1_an_update_stopped_at_any_rename_is_finished_or_taken_back() {
    let temp = TempDir::new().expect("tempdir");
    for (way, ending) in ENDINGS.into_iter().enumerate() {
        let mut point = 0;
        loop {
            let label = format!("{ending}, point {point}");
            let (host, root) = prepared(temp.path(), &format!("update-{way}-{point}"));
            let words = update_words(&host, &root, false);
            if !dies_at(point, || apply(&host, &words)) {
                break;
            }
            assert_manifests_in_place(&root, &label);
            let (id, status) = stopped(&host, &root, &label);
            let file = if point < 4 { TOOLS } else { RUNTIME };
            assert_in_the_swap(&status, &id, file, false, &label);

            let (line, exit) = ask(&host, &root, ending, json!({"op": id}));
            assert_eq!(exit, 0, "{label}: {line}");
            let build = if ending == "undo" { C1 } else { C2 };
            assert!(holds_build(&root, build), "{label}: {line}");
            assert_over(&host, &root, &label);
            point += 1;
        }
        // Each manifest's copy and its swap, before and after.
        assert_eq!(point, 8, "{ending}");
    }
}

#[test]
fn midway_t2_a_configuration_stopped_at_any_rename_is_finished_or_taken_back() {
    let temp = TempDir::new().expect("tempdir");
    for (way, ending) in ENDINGS.into_iter().enumerate() {
        let mut point = 0;
        loop {
            let label = format!("{ending}, point {point}");
            let (host, root) = prepared(temp.path(), &format!("config-{way}-{point}"));
            let (file, old, new) = candidate(temp.path(), &root);
            let replace = json!({"file": word(&file)});
            if !dies_at(point, || ask(&host, &root, "config replace", replace)) {
                break;
            }
            let config = root.join(CONFIG);
            let now = fs::read(&config).unwrap_or_else(|error| panic!("{label}: {error}"));
            assert_eq!(now, if point < 3 { &old[..] } else { &new[..] }, "{label}");
            let (id, status) = stopped(&host, &root, &label);
            assert_in_the_swap(&status, &id, CONFIG, false, &label);

            let (line, exit) = ask(&host, &root, ending, json!({"op": id}));
            assert_eq!(exit, 0, "{label}: {line}");
            let now = fs::read(&config).expect("the configuration");
            if ending == "undo" {
                assert_eq!(now, old, "{label}");
            } else {
                assert_eq!(now, new, "{label}");
                let ms = id
                    .strip_prefix("op-")
                    .expect("the operation's milliseconds");
                let kept = fs::read(root.join(format!("{CONFIG}.prev-{ms}")));
                assert_eq!(kept.expect("the kept copy"), old, "{label}");
            }
            assert_over(&host, &root, &label);
            point += 1;
        }
        assert_eq!(point, 4, "{ending}");
    }
}

#[test]
fn midway_t3_an_undo_stopped_at_any_rename_is_finished_by_undo() {
    let temp = TempDir::new().expect("tempdir");
    // Of an update the Runtime's manifest goes back first, then the Tools'.
    for (case, files, points) in [
        ("update", [RUNTIME, TOOLS], 8),
        ("config", [CONFIG, CONFIG], 4),
    ] {
        let mut point = 0;
        loop {
            let label = format!("{case}, point {point}");
            let made = changed(temp.path(), case, &format!("undo-{case}-{point}"));
            let (host, root, id) = (&made.host, &made.root, &made.id);
            let undo = json!({"op": id});
            if !dies_at(point, || ask(host, root, "undo", undo.clone())) {
                break;
            }
            let moved = files[point / 4];
            let [program, _] = programs(root);
            assert!(locate::locate_from(&program).is_ok(), "{label}: every row");
            assert_manifests_in_place(root, &label);
            // A copy of the new file is kept, then the old one is renamed over it.
            let now = fs::read(root.join(CONFIG)).expect("the configuration");
            let new = case == "config" && point < 3;
            assert_eq!(
                now,
                if new { &made.new[..] } else { &made.old[..] },
                "{label}"
            );
            let (unfinished, status) = stopped(host, root, &label);
            assert_eq!(&unfinished, id, "{label}");
            let stopped_at = &status["stopped_at"];
            assert_eq!(stopped_at["undo"], json!(true), "{label}: {status}");
            assert_eq!(stopped_at["step"]["target"], moved, "{label}: {status}");
            assert_eq!(stopped_at["missing"], json!([]), "{label}: {status}");
            assert_eq!(status["next"], json!({"undo": ["undo", id]}), "{label}");

            assert_resume_refused(host, root, &undo, &label);

            let (line, exit) = ask(host, root, "undo", undo);
            assert_eq!(exit, 0, "{label}: {line}");
            assert!(holds_build(root, C1), "{label}: {line}");
            let now = fs::read(root.join(CONFIG)).expect("the configuration");
            assert_eq!(now, made.old, "{label}");
            assert!(names_the_copy(&line["kept"], moved), "{label}: {line}");
            for file in files {
                assert_eq!(rolled_back(root, file).len(), 1, "{label}: {file}");
                let step = swap_step(root, id, file);
                let kept = &step["evidence"]["kept"];
                assert!(names_the_copy(kept, file), "{label}: {step}");
            }
            assert_over(host, root, &label);
            point += 1;
        }
        // Each file's copy and its return, before and after.
        assert_eq!(point, points, "{case}");
    }
}

#[test]
fn midway_t4_the_stop_of_a_build_before_is_finished_or_taken_back() {
    let temp = TempDir::new().expect("tempdir");
    for (way, ending) in ENDINGS.into_iter().enumerate() {
        for file in [CONFIG, RUNTIME] {
            let label = format!("{ending}, {file}");
            let case = if file == CONFIG { "config" } else { "update" };
            let (host, root) = prepared(temp.path(), &format!("before-{case}-{way}"));
            let (candidate, old, new) = candidate(temp.path(), &root);
            // Stopped in the swap of the file, nothing of it done yet ...
            let died = if file == CONFIG {
                let replace = json!({"file": word(&candidate)});
                dies_at(0, || ask(&host, &root, "config replace", replace))
            } else {
                let words = update_words(&host, &root, false);
                dies_at(4, || apply(&host, &words))
            };
            assert!(died, "{label}");
            let current = fs::read(root.join("install").join("current.json"));
            let current: Value =
                serde_json::from_slice(&current.expect("current.json")).expect("JSON");
            let id = current["operation_id"].as_str().expect("the operation");
            // ... then the first rename of a build before 0.12.205: the live file is the kept one.
            let intent = swap_intent(&root, id, file);
            let kept = intent["old"].as_str().expect("the kept name");
            fs::rename(root.join(file), root.join(kept)).expect("the first rename");

            let [program, _] = programs(&root);
            assert!(locate::locate_from(&program).is_err(), "{label}");
            assert!(
                recover::location(&host, "leftovers", &program).is_err(),
                "{label}: no other row"
            );
            let (unfinished, status) = stopped(&host, &root, &label);
            assert_eq!(unfinished, id, "{label}");
            assert_in_the_swap(&status, id, file, true, &label);

            // The stopped rule before anything is moved.
            host.processes.replace(vec![RunningImage {
                pid: 41,
                path: format!(
                    "{}\\runtime\\actingcommand-actingd.exe",
                    files::plain(&root)
                ),
                mcp_serve: false,
                parent_pid: None,
            }]);
            let before = tree(&root);
            let (line, exit) = ask(&host, &root, ending, json!({"op": id}));
            assert_eq!(exit, 1, "{label}: {line}");
            assert_eq!(
                line["outcome"]["values"]["install_refusal"], "runtime_running",
                "{label}: {line}"
            );
            assert_eq!(tree(&root), before, "{label}: nothing moved");
            host.processes.replace(Vec::new());

            let (line, exit) = ask(&host, &root, ending, json!({"op": id}));
            assert_eq!(exit, 0, "{label}: {line}");
            let forward = ending != "undo";
            let build = if forward && file == RUNTIME { C2 } else { C1 };
            assert!(holds_build(&root, build), "{label}: {line}");
            let now = fs::read(root.join(CONFIG)).expect("the configuration");
            let config = if forward && file == CONFIG { new } else { old };
            assert_eq!(now, config, "{label}");
            assert_over(&host, &root, &label);
        }
    }
}

#[test]
fn midway_t5_a_file_no_operation_accounts_for_is_not_guessed() {
    let temp = TempDir::new().expect("tempdir");
    let aside = |root: &Path, file: &str| {
        fs::rename(root.join(file), root.join("taken-by-hand")).expect("take the file away");
    };

    // No operation at all: the answer of every other row.
    let (host, root) = prepared(temp.path(), "none");
    aside(&root, CONFIG);
    let [program, _] = programs(&root);
    for row in ROWS {
        let unlocated = recover::location(&host, row, &program).expect_err("no state root");
        assert_eq!(unlocated.code().as_str(), "install_state_root_unresolved");
        assert!(
            !unlocated
                .causes()
                .iter()
                .any(|link| link.outcome().value("install_operation_id").is_some()),
            "{row}: {unlocated:?}"
        );
    }

    // An update replaces no configuration, and a configuration's replacement no manifest.
    let (host, root) = prepared(temp.path(), "other");
    let words = update_words(&host, &root, false);
    assert!(dies_at(4, || apply(&host, &words)));
    let (id, _) = stopped(&host, &root, "other");
    aside(&root, CONFIG);
    let [program, _] = programs(&root);
    for row in ROWS {
        let unlocated = recover::location(&host, row, &program).expect_err("no state root");
        assert_eq!(unlocated.code().as_str(), "install_state_root_unresolved");
        assert!(names_operation(&unlocated, &id), "{row}: {unlocated:?}");
    }

    let (host, root) = prepared(temp.path(), "manifest");
    let (file, _, _) = candidate(temp.path(), &root);
    let replace = json!({"file": word(&file)});
    assert!(dies_at(0, || ask(&host, &root, "config replace", replace)));
    let (id, _) = stopped(&host, &root, "manifest");
    aside(&root, RUNTIME);
    let [program, _] = programs(&root);
    for row in ROWS {
        let unlocated = recover::location(&host, row, &program).expect_err("no root");
        assert_eq!(unlocated.code().as_str(), "install_root_unresolved");
        assert!(names_operation(&unlocated, &id), "{row}: {unlocated:?}");
    }

    // A journal whose swap names its copy somewhere else: that file is there, and is not read.
    let (host, root) = prepared(temp.path(), "elsewhere");
    let (file, _, _) = candidate(temp.path(), &root);
    let replace = json!({"file": word(&file)});
    assert!(dies_at(0, || ask(&host, &root, "config replace", replace)));
    let (id, _) = stopped(&host, &root, "elsewhere");
    let elsewhere = temp.path().join("elsewhere.json");
    fs::rename(root.join(CONFIG), &elsewhere).expect("take the file away");
    let mut journal = journal_of(&root, &id);
    for step in journal["steps"].as_array_mut().expect("the steps") {
        if step["kind"] == "swap_file" {
            step["intent"]["old"] = json!(word(&elsewhere));
        }
    }
    let record = root.join("install").join("operations");
    write_json(&record.join(format!("{id}.json")), &journal);
    let [program, _] = programs(&root);
    for row in ROWS {
        let unlocated = recover::location(&host, row, &program).expect_err("no state root");
        assert_eq!(unlocated.code().as_str(), "install_state_root_unresolved");
        assert!(
            unlocated.causes().iter().any(|link| {
                link.outcome().value("install_refusal") == Some(&json!("state_invalid"))
            }),
            "{row}: {unlocated:?}"
        );
    }

    // A manifest taken after its swap was done, the operation unfinished: the root is found, and the
    // old manifest is not put back beside the new files.
    let whole = changed(temp.path(), "update", "whole");
    let steps = journal_of(&whole.root, &whole.id)["steps"].clone();
    let verify = steps
        .as_array()
        .and_then(|steps| steps.iter().position(|step| step["kind"] == "verify_tree"))
        .expect("the verification after the swaps");
    let (host, root) = prepared(temp.path(), "taken");
    let words = update_words(&host, &root, false);
    // Steps count from 1, so this is the last swap.
    host.crash_after.set(Some(verify));
    let applied = apply(&host, &words);
    assert_eq!(
        code(&applied),
        "install_operation_interrupted",
        "{applied:?}"
    );
    aside(&root, RUNTIME);
    let (id, status) = stopped(&host, &root, "taken");
    assert_eq!(
        status["stopped_at"]["missing"],
        json!([RUNTIME]),
        "{status}"
    );
    assert!(status.get("next").is_none(), "{status}");
    let op = json!({"op": id});
    for ending in ENDINGS {
        let before = tree(&root);
        let (line, exit) = ask(&host, &root, ending, op.clone());
        assert_ne!(exit, 0, "{ending}: {line}");
        assert_eq!(tree(&root), before, "{ending}: nothing moved");
    }
    fs::rename(root.join("taken-by-hand"), root.join(RUNTIME)).expect("give the file back");
    let (line, exit) = ask(&host, &root, "undo", op);
    assert_eq!(exit, 0, "{line}");
    assert!(holds_build(&root, C1), "{line}");
}

#[test]
fn midway_t6_a_status_names_nothing_to_run_while_a_command_runs() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = prepared(temp.path(), "held");
    let words = update_words(&host, &root, false);
    assert!(dies_at(0, || apply(&host, &words)));
    let paths = Paths::resolve(&root).expect("the root's paths");
    let held = WriterLock::take(&paths, 0, InstallLocation::Deploy).expect("the writer lock");
    let (status, exit) = ask(&host, &root, "op status", json!({}));
    assert_eq!(exit, 0, "{status}");
    assert_eq!(status["stopped_at"]["running"], json!(true), "{status}");
    assert!(status.get("next").is_none(), "{status}");
    drop(held);
    let (id, status) = stopped(&host, &root, "held");
    assert_in_the_swap(&status, &id, TOOLS, false, "the lock free again");

    // A stop runs without the lock, so a free one does not say that none waits for its drains.
    let (host, root) = running(temp.path(), "draining");
    host.crash_after.set(Some(1));
    let (line, exit) = ask(&host, &root, "down", json!({}));
    assert_ne!(exit, 0, "{line}");
    let (_, status) = stopped(&host, &root, "draining");
    assert_eq!(status["unfinished"]["kind"], "stop", "{status}");
    assert_untold(&status, "a stop");
}

#[test]
fn midway_t7_an_automatic_rollback_stopped_at_any_rename_is_finished() {
    let temp = TempDir::new().expect("tempdir");
    for (way, ending) in ENDINGS.into_iter().enumerate() {
        // The points of the swaps before it are t1's.
        let mut point = 8;
        loop {
            let label = format!("{ending}, point {point}");
            let (host, root) = running(temp.path(), &format!("rollback-{way}-{point}"));
            host.runtime
                .report_patch
                .borrow_mut()
                .insert(C2.to_owned(), json!({"tagged_state": "seed"}));
            let words = update_words(&host, &root, true);
            if !dies_at(point, || apply(&host, &words)) {
                break;
            }
            let [program, _] = programs(&root);
            assert!(locate::locate_from(&program).is_ok(), "{label}: every row");
            assert_manifests_in_place(&root, &label);
            let (id, status) = stopped(&host, &root, &label);
            let stopped_at = &status["stopped_at"];
            assert_eq!(
                stopped_at["step"]["kind"], "reverse_files",
                "{label}: {status}"
            );
            assert_eq!(stopped_at["missing"], json!([]), "{label}: {status}");
            assert_eq!(
                status["next"]["resume"],
                json!(["op", "resume", id]),
                "{label}"
            );

            let (line, exit) = ask(&host, &root, ending, json!({"op": id}));
            if ending == "undo" {
                assert_eq!(exit, 0, "{label}: {line}");
            } else {
                assert_eq!(exit, 1, "{label}: {line}");
                assert_eq!(
                    line["outcome"]["values"]["install_refusal"], "deploy_rolled_back",
                    "{label}: {line}"
                );
                assert!(host.runtime.running.get(), "{label}");
                assert_eq!(*host.runtime.build.borrow(), C1, "{label}");
            }
            assert!(holds_build(&root, C1), "{label}: {line}");
            assert_over(&host, &root, &label);
            point += 1;
        }
        assert_eq!(point, 16, "{ending}");
    }
}

#[test]
fn midway_t8_a_root_started_once_starts_again_after_the_undo() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = running(temp.path(), "once");
    // The Runtime that runs is the root's first; the next one of its build seeds, by design.
    host.runtime.start_fact.borrow_mut().insert(
        "live".to_owned(),
        json!({"first_start": true, "tagged_state": "seed"}),
    );
    host.runtime
        .report_patch
        .borrow_mut()
        .insert(C1.to_owned(), json!({"tagged_state": "seed"}));
    let words = update_words(&host, &root, true);
    assert!(dies_at(4, || apply(&host, &words)));
    let (id, _) = stopped(&host, &root, "once");
    let close_of = |journal: &Value| {
        journal["steps"]
            .as_array()
            .and_then(|steps| steps.iter().find(|step| step["kind"] == "close"))
            .map(|step| step["evidence"].clone())
            .unwrap_or_else(|| panic!("the close: {journal}"))
    };
    let closed = close_of(&journal_of(&root, &id));
    assert_eq!(closed["first_epoch"], json!(true), "{closed}");

    let (line, exit) = ask(&host, &root, "undo", json!({"op": id}));
    assert_eq!(exit, 0, "{line}");
    // The close's record whole, what the undo set aside for it beside it.
    let mut kept = closed;
    kept["kept"] = json!([]);
    assert_eq!(close_of(&journal_of(&root, &id)), kept);

    let (line, exit) = ask(&host, &root, "up", json!({}));
    assert_eq!(exit, 0, "{line}");
    assert!(host.runtime.running.get());
    assert_eq!(*host.runtime.build.borrow(), C1);
    assert_eq!(line["post_check"]["failed"], json!([]), "{line}");
    let seeding = line["post_check"]["checks"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == "no_seeding"))
        .unwrap_or_else(|| panic!("the row no_seeding: {line}"));
    assert_eq!(seeding["result"], "pass", "{line}");
    assert_eq!(
        seeding["values"],
        json!({"tagged_state": "seed", "first_epoch": true}),
        "{line}"
    );
}

#[test]
fn midway_t9_a_replacement_with_a_restart_stopped_at_any_rename_is_finished_or_taken_back() {
    let temp = TempDir::new().expect("tempdir");
    for (way, ending) in ENDINGS.into_iter().enumerate() {
        let mut point = 0;
        loop {
            let label = format!("{ending}, point {point}");
            let (host, root) = running(temp.path(), &format!("restart-{way}-{point}"));
            let (file, old, new) = candidate(temp.path(), &root);
            let replace = json!({"file": word(&file)});
            if !dies_at(point, || ask(&host, &root, "config replace", replace)) {
                break;
            }
            assert!(!host.runtime.running.get(), "{label}: closed for the swap");
            let config = root.join(CONFIG);
            let now = fs::read(&config).unwrap_or_else(|error| panic!("{label}: {error}"));
            assert_eq!(now, if point < 3 { &old[..] } else { &new[..] }, "{label}");
            let (id, status) = stopped(&host, &root, &label);
            assert_in_the_swap(&status, &id, CONFIG, false, &label);

            let (line, exit) = ask(&host, &root, ending, json!({"op": id}));
            assert_eq!(exit, 0, "{label}: {line}");
            let forward = ending != "undo";
            let now = fs::read(&config).expect("the configuration");
            assert_eq!(now, if forward { new } else { old }, "{label}");
            assert_eq!(host.runtime.running.get(), forward, "{label}: {line}");
            assert_over(&host, &root, &label);
            point += 1;
        }
        // The copy and the swap, before and after.
        assert_eq!(point, 4, "{ending}");
    }
}

#[test]
fn midway_t10_an_undo_under_a_running_runtime_stopped_at_any_rename_is_finished() {
    let temp = TempDir::new().expect("tempdir");
    let mut point = 0;
    loop {
        let label = format!("point {point}");
        let made = changed(temp.path(), "restart", &format!("under-{point}"));
        let (host, root, id) = (&made.host, &made.root, &made.id);
        let undo = json!({"op": id});
        if !dies_at(point, || ask(host, root, "undo", undo.clone())) {
            break;
        }
        assert!(host.runtime.running.get(), "{label}");
        let config = root.join(CONFIG);
        let now = fs::read(&config).unwrap_or_else(|error| panic!("{label}: {error}"));
        let new = point < 3;
        assert_eq!(
            now,
            if new { &made.new[..] } else { &made.old[..] },
            "{label}"
        );
        let [program, _] = programs(root);
        assert!(locate::locate_from(&program).is_ok(), "{label}: every row");
        let (unfinished, status) = stopped(host, root, &label);
        assert_eq!(&unfinished, id, "{label}");
        let stopped_at = &status["stopped_at"];
        assert_eq!(stopped_at["undo"], json!(true), "{label}: {status}");
        assert_eq!(stopped_at["step"]["target"], CONFIG, "{label}: {status}");
        assert_eq!(stopped_at["missing"], json!([]), "{label}: {status}");
        // This undo holds no lock while it runs.
        assert_untold(&status, &label);

        assert_resume_refused(host, root, &undo, &label);

        let (line, exit) = ask(host, root, "undo", undo);
        assert_eq!(exit, 0, "{label}: {line}");
        let now = fs::read(&config).expect("the configuration");
        assert_eq!(now, made.old, "{label}");
        let kept = rolled_back(root, CONFIG);
        assert_eq!(kept, slice::from_ref(&made.new), "{label}");
        assert!(host.runtime.running.get(), "{label}");
        assert_over(host, root, &label);
        point += 1;
    }
    assert_eq!(point, 4);
}

#[test]
fn midway_t11_the_stop_of_an_undo_of_a_build_before_is_finished_by_undo() {
    let temp = TempDir::new().expect("tempdir");
    for (case, file) in [("update", RUNTIME), ("config", CONFIG), ("restart", CONFIG)] {
        let made = changed(temp.path(), case, &format!("before-undo-{case}"));
        let (host, root, id) = (&made.host, &made.root, &made.id);
        let undo = json!({"op": id});
        // Stopped as it puts the file back, which is not moved yet ...
        assert!(
            dies_at(0, || ask(host, root, "undo", undo.clone())),
            "{case}"
        );
        // ... then the first rename of a build before 0.12.205: the new file is set aside.
        let ms = journal_of(root, id)["undo"]["started_at_unix_ms"].clone();
        let aside = root.join(format!("{file}.rolledback-{ms}"));
        fs::rename(root.join(file), aside).expect("the first rename");

        let [program, _] = programs(root);
        assert!(locate::locate_from(&program).is_err(), "{case}");
        let (unfinished, status) = stopped(host, root, case);
        assert_eq!(&unfinished, id, "{case}");
        let stopped_at = &status["stopped_at"];
        assert_eq!(stopped_at["undo"], json!(true), "{case}: {status}");
        assert_eq!(stopped_at["missing"], json!([file]), "{case}: {status}");
        assert_resume_refused(host, root, &undo, case);

        let (line, exit) = ask(host, root, "undo", undo);
        assert_eq!(exit, 0, "{case}: {line}");
        assert!(holds_build(root, C1), "{case}: {line}");
        let now = fs::read(root.join(CONFIG)).expect("the configuration");
        assert_eq!(now, made.old, "{case}");
        assert_eq!(rolled_back(root, file).len(), 1, "{case}");
        assert!(names_the_copy(&line["kept"], file), "{case}: {line}");
        let runs = host.runtime.running.get();
        assert_eq!(runs, case == "restart", "{case}: {line}");
        assert_over(host, root, case);
    }
}

#[test]
fn midway_t12_a_file_another_process_holds_open_stays_until_it_is_let_go() {
    let temp = TempDir::new().expect("tempdir");
    for (way, ending) in ENDINGS.into_iter().enumerate() {
        for file in [CONFIG, RUNTIME] {
            let label = format!("{ending}, {file}");
            let case = if file == CONFIG { "config" } else { "update" };
            let (host, root) = prepared(temp.path(), &format!("open-{case}-{way}"));
            let (candidate, old, new) = candidate(temp.path(), &root);
            let before = fs::read(root.join(file)).expect("the file");
            let words = update_words(&host, &root, false);
            let handle = held(&root, file);
            let refused = if file == CONFIG {
                let replace = json!({"file": word(&candidate)});
                let (line, _) = ask(&host, &root, "config replace", replace);
                line["outcome"]["code"].clone()
            } else {
                json!(code(&apply(&host, &words)))
            };
            assert_eq!(refused, "install_operation_interrupted", "{label}");

            // The old file at its path, its copy and the part beside it.
            let (id, status) = stopped(&host, &root, &label);
            assert_in_the_swap(&status, &id, file, false, &label);
            let intent = swap_intent(&root, &id, file);
            let named = |member: &str| root.join(intent[member].as_str().expect("a name"));
            assert_eq!(fs::read(root.join(file)).expect("the file"), before);
            assert_eq!(fs::read(named("old")).expect("the copy"), before);
            assert!(named("part").is_file(), "{label}");
            if ending == "op resume" {
                let (line, exit) = ask(&host, &root, ending, json!({"op": id}));
                assert_ne!(exit, 0, "{label}: {line}");
                assert_eq!(fs::read(root.join(file)).expect("the file"), before);
            }

            drop(handle);
            let (line, exit) = ask(&host, &root, ending, json!({"op": id}));
            assert_eq!(exit, 0, "{label}: {line}");
            let forward = ending != "undo";
            let build = if forward && file == RUNTIME { C2 } else { C1 };
            assert!(holds_build(&root, build), "{label}: {line}");
            let now = fs::read(root.join(CONFIG)).expect("the configuration");
            let config = if forward && file == CONFIG { new } else { old };
            assert_eq!(now, config, "{label}");
            assert_over(&host, &root, &label);
        }
    }

    // The rename that puts a file back is refused alike, and leaves the new one.
    for (case, file) in [("config", CONFIG), ("update", RUNTIME)] {
        let made = changed(temp.path(), case, &format!("open-undo-{case}"));
        let (host, root) = (&made.host, &made.root);
        let undo = json!({"op": made.id});
        let before = fs::read(root.join(file)).expect("the file");
        let handle = held(root, file);
        let (line, exit) = ask(host, root, "undo", undo.clone());
        assert_ne!(exit, 0, "{case}: {line}");
        assert_eq!(
            line["outcome"]["code"], "install_operation_interrupted",
            "{case}: {line}"
        );
        assert_eq!(fs::read(root.join(file)).expect("the file"), before);
        drop(handle);

        let (line, exit) = ask(host, root, "undo", undo);
        assert_eq!(exit, 0, "{case}: {line}");
        assert!(holds_build(root, C1), "{case}: {line}");
        let now = fs::read(root.join(CONFIG)).expect("the configuration");
        assert_eq!(now, made.old, "{case}");
        let kept = rolled_back(root, file);
        assert_eq!(kept, slice::from_ref(&before), "{case}");
        assert_over(host, root, case);
    }
}

#[test]
fn midway_t13_an_update_stopped_under_a_running_runtime_names_no_undo() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = running(temp.path(), "upgrade");
    let words = update_words(&host, &root, true);
    // Stopped once its first step is done, before the close.
    host.crash_after.set(Some(1));
    let applied = apply(&host, &words);
    assert_eq!(
        code(&applied),
        "install_operation_interrupted",
        "{applied:?}"
    );
    assert!(host.runtime.running.get());
    let (id, status) = stopped(&host, &root, "under a Runtime");
    let resume = json!(["op", "resume", id]);
    assert_eq!(status["next"], json!({"resume": resume}), "{status}");

    let before = tree(&root);
    let (line, exit) = ask(&host, &root, "undo", json!({"op": id}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        line["outcome"]["values"]["install_refusal"], "runtime_running",
        "{line}"
    );
    assert_eq!(tree(&root), before, "nothing moved");

    // Nor while the processes cannot be read, which an undo refuses too.
    host.runtime.running.set(false);
    host.probe_fails.set(true);
    let (_, status) = stopped(&host, &root, "processes unread");
    assert_eq!(status["next"], json!({"resume": resume}), "{status}");
    host.probe_fails.set(false);
    let (_, status) = stopped(&host, &root, "no Runtime");
    let both = json!({"resume": resume, "undo": ["undo", id]});
    assert_eq!(status["next"], both, "{status}");
}

#[test]
fn midway_t14_a_root_moved_since_the_stop_reads_the_copy_where_it_lies_now() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = prepared(temp.path(), "here");
    let (file, old, _) = candidate(temp.path(), &root);
    let replace = json!({"file": word(&file)});
    assert!(dies_at(0, || ask(&host, &root, "config replace", replace)));
    let (id, _) = stopped(&host, &root, "here");
    let intent = swap_intent(&root, &id, CONFIG);
    let kept = intent["old"].as_str().expect("the kept name");
    fs::rename(root.join(CONFIG), root.join(kept)).expect("the first rename of a build before");
    let moved = temp.path().join("there");
    fs::rename(&root, &moved).expect("move the root");

    let (line, exit) = ask(&host, &moved, "undo", json!({"op": id}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(fs::read(moved.join(CONFIG)).expect("the file"), old);
    assert!(!moved.join("install").join("current.json").exists());
}

#[test]
fn midway_t15_a_return_to_the_replaced_configuration_stopped_at_any_rename_is_finished() {
    let temp = TempDir::new().expect("tempdir");
    for (way, ending) in ENDINGS.into_iter().enumerate() {
        // The points of the swap before it are t9's.
        let mut point = 4;
        loop {
            let label = format!("{ending}, point {point}");
            let (host, root) = running(temp.path(), &format!("return-{way}-{point}"));
            let (file, old, new) = candidate(temp.path(), &root);
            // Both tries of the start on the new file.
            let ends = FakeStart::Exits { code: 3 };
            host.runtime.starts.borrow_mut().extend([ends, ends]);
            let replace = json!({"file": word(&file)});
            if !dies_at(point, || ask(&host, &root, "config replace", replace)) {
                break;
            }
            assert!(!host.runtime.running.get(), "{label}: no Runtime");
            let (id, status) = stopped(&host, &root, &label);
            if point < 8 {
                assert_put_back_stopped(&root, &id, point - 4, &label);
            }
            let stopped_at = &status["stopped_at"];
            assert_eq!(
                stopped_at["step"]["kind"], "reverse_files",
                "{label}: {status}"
            );
            assert_eq!(stopped_at["missing"], json!([]), "{label}: {status}");
            let resume = json!({"resume": ["op", "resume", id]});
            assert_eq!(status["next"], resume, "{label}: {status}");

            let (line, exit) = ask(&host, &root, ending, json!({"op": id}));
            let returned = ending != "undo";
            assert_eq!(exit, u8::from(returned), "{label}: {line}");
            if returned {
                assert_eq!(
                    line["outcome"]["values"]["install_refusal"], "config_rolled_back",
                    "{label}: {line}"
                );
            }
            assert_eq!(host.runtime.running.get(), returned, "{label}: {line}");
            let now = fs::read(root.join(CONFIG)).expect("the configuration");
            assert_eq!(now, old, "{label}");
            let kept = tree(&root)
                .into_iter()
                .any(|(name, bytes)| name.starts_with(CONFIG) && bytes == new);
            assert!(kept, "{label}: the new file kept aside");
            assert_over(&host, &root, &label);
            point += 1;
        }
        // The part made again, the return and the part set aside, before and after.
        assert_eq!(point, 10, "{ending}");
    }
}

#[test]
fn midway_t16_a_file_put_back_under_a_running_runtime_stopped_at_any_rename_is_finished() {
    for point in 0..4 {
        // The undo of a change the Runtime took.
        let label = format!("undo, point {point}");
        let bench = Bench::running(APPLIES, None);
        let before = bench.bytes();
        bench.added();
        let (host, root) = (&bench.host, bench.root.as_path());
        let undo = json!({"op": bench.operation()});
        assert!(
            dies_at(point, || ask(host, root, "undo", undo.clone())),
            "{label}"
        );
        let (id, status) = stopped(host, root, &label);
        assert_put_back_stopped(root, &id, point, &label);
        assert_eq!(status["next"], json!({"undo": ["undo", id]}), "{label}");

        let (line, exit) = ask(host, root, "undo", undo);
        assert_eq!(exit, 0, "{label}: {line}");
        assert_eq!(line["external_runner"]["applied"], true, "{label}: {line}");
        assert_eq!(bench.bytes(), before, "{label}");
        assert!(host.runtime.running.get(), "{label}");
        assert_over(host, root, &label);

        // A change the Runtime refused, after the four points of its swap.
        let label = format!("refused, point {point}");
        let bench = Bench::running(APPLIES, None);
        let before = bench.bytes();
        let (host, root) = (&bench.host, bench.root.as_path());
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Refused("external_runner_in_use"),
        ]);
        let add = bench.declared(json!({}));
        assert!(dies_at(4 + point, || bench.confirmed(ADD, &add)), "{label}");
        let (id, status) = stopped(host, root, &label);
        assert_put_back_stopped(root, &id, point, &label);
        let resume = json!(["op", "resume", id]);
        assert_eq!(status["next"]["resume"], resume, "{label}: {status}");

        let (line, exit) = ask(host, root, "op resume", json!({"op": id}));
        assert_eq!(exit, 1, "{label}: {line}");
        assert_eq!(
            line["outcome"]["values"]["install_refusal"], "config_refused_by_target",
            "{label}: {line}"
        );
        assert_eq!(bench.bytes(), before, "{label}");
        assert_eq!(swap_step(root, &id, CONFIG)["state"], "undone", "{label}");
        assert!(!bench.unfinished(), "{label}");
    }
}
