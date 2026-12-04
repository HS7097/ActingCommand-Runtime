// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-2 (the coordinator's work order and rulings 27 to 31 on board #513;
// contracts/install-cli.md, "Without a restart"): the rescue module's `instance add` on a fake root
// whose Runtime manifest declares `runtime-client` [12, 21], with a fake Runtime that judges
// `ApplyInstanceChange` from the root's own files (`FakeChange`).
// - `b12_t1_the_hot_path_applies_without_a_hold_or_a_restart`: the dry run, then the apply of the
//   new file's hash, and nothing else asked (no pause, no shutdown, no start); the new entry starts
//   paused; the steps `check_config`, `dry_run`, `apply`; one journal with no hold, S0 or guards,
//   its steps `stage_file`, `swap_file`, `apply_change` done; the replaced file kept;
// - `b12_t2_below_21_or_a_restart_problem_takes_the_restart_path_unchanged`: a Runtime that declares
//   20 is asked no dry run and the candidate is the one of before; a dry run refused
//   `not_single_instance`, `subsystems_changed` or `unsupported_change` is followed by the very
//   requests of the restart path of before, one by one;
// - `b12_t3_another_dry_run_refusal_refuses_and_changes_nothing`: `candidate_invalid` refuses the
//   command `config_refused_by_target` with the Runtime's refusal as its cause; the live file, the
//   journals and the Runtime as they were, the candidate kept;
// - `b12_t4_a_refused_apply_puts_the_file_back`: a refusal the restart path answers puts the file
//   back (the swap undone) and the restart of before follows; another fails the operation with the
//   file put back; a Runtime that uses the new file already is the change applied, nothing put back;
// - `b12_t5_an_unanswered_apply_is_finished_by_op_resume`: an apply with no answer leaves the file
//   and the journal unfinished; `op resume` sends it again while the old file is in use, sends
//   nothing when the new one is, and with no Runtime answering finishes by the stopped rule;
// - `b12_t6_undo_puts_the_file_back_before_the_apply_and_refuses_after`: before the apply is sent
//   `undo` puts the old file back; once it is sent, `change_applied` and nothing moved;
// - `b12_t7_each_check_after_the_apply_fails_alone`: an instance not registered, not held, or a
//   selection of another file each fails the operation `post_check_failed` naming that check
//   alone, the file left in place.
// The machine is the fake host of `fixture.rs` with its fake Runtime and fake clock: no device, no
// emulator, no sleep; every root is a temporary folder with neutral files.

use super::fixture::{
    BuildSpec, C1, FakeChange, FakeHost, Skip, code, live_root, run, sha256_hex, tree, word,
    write_json,
};
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The initiator the tests run the module as: a Lab process the UI started (§4.1).
const WORD: Initiator = Initiator::LabRescue;
const GAME: &str = "neutral-game";
const SERVER: &str = "neutral-server";
const HOST_ID: &str = "neutral.host";
/// The alias the tests add.
const ADDED: &str = "neutral.added";
const ID_A: &str = "instance_0000000000000000000000000000000a";
const ID_B: &str = "instance_0000000000000000000000000000000b";
/// The application id the game root declares for [`SERVER`] (`applications.json`).
const DECLARED: &str = "neutral.application";
/// The `runtime-client` range of a Runtime that applies an added instance, and of one before it.
const APPLIES: [u64; 2] = [12, 21];
const BEFORE: [u64; 2] = [12, 20];
/// The problems of a refused change the restart path answers (ruling 27).
const RESTART_PROBLEMS: [&str; 3] = [
    "not_single_instance",
    "subsystems_changed",
    "unsupported_change",
];

fn entry(alias: &str, instance_id: &str, index: u16) -> Value {
    json!({
        "alias": alias,
        "instance_id": instance_id,
        "instance_index": index,
        "touch_backend": "neutral-touch",
        "capture_backend": "neutral-capture",
    })
}

fn row(alias: &str) -> Value {
    json!({
        "instance_id": alias,
        "server_id": SERVER,
        "game_id": GAME,
        "host_id": HOST_ID,
        "available": true,
        "capability_operation_ids": ["operation.neutral"],
        "preferred_task_ids": [],
    })
}

/// The hash of the root's configuration file, as a request names it.
fn file_hash(root: &Path) -> String {
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    format!("sha256:{}", sha256_hex(&bytes))
}

/// A root whose live build is C1 declaring `runtime-client` `client`, adopted, whose configuration
/// has the emulator instances `neutral.a` (index 0) and `neutral.b` (index 1) in both places, and
/// whose standard-pack root holds the game root of [`GAME`] with one pack of [`SERVER`] and the
/// application [`DECLARED`] for it, as `gate_453_s3` makes it. The Runtime runs `neutral.a` and
/// `neutral.b`, its next start registers [`ADDED`], it reads the root's files for
/// `ApplyInstanceChange` and it uses the live file (`config.selection`).
fn running(base: &Path, name: &str, host: &FakeHost, client: [u64; 2]) -> PathBuf {
    let mut build = BuildSpec::new(C1);
    for half in [&mut build.runtime, &mut build.tools] {
        half.speaks["runtime-client"] = json!(client);
    }
    let root = live_root(base, name, &build);
    let packs = base.join(format!("{name}-packs"));
    let config_path = root.join("actingd.config.json");
    let mut config: Value =
        serde_json::from_slice(&fs::read(&config_path).expect("the configuration")).expect("JSON");
    config["standard_packs"] = json!({"root": packs});
    config["instances"] = json!([entry("neutral.a", ID_A, 0), entry("neutral.b", ID_B, 1)]);
    config["policy"] = json!({
        "facts": {
            "ledger_position": 0,
            "fact_snapshot_id": "neutral",
            "facts": [],
            "outcomes": [],
            "tasks": [],
            "instances": [row("neutral.a"), row("neutral.b")],
        },
        "resources": {
            "pools": [],
            "hosts": [{
                "host_id": HOST_ID,
                "cpu_available_milli": 1000,
                "gpu_available_milli": 1000,
                "io_available_milli": 1000,
            }],
        },
    });
    write_json(&config_path, &config);
    let adopted = run(host, &["adopt", "--root", word(&root)]);
    assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
    let game_root = packs.join(GAME);
    fs::create_dir_all(&game_root).expect("the game root");
    write_json(
        &game_root.join("bundle.json"),
        &json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": GAME,
            "packs": [{
                "package_id": "neutral.pack",
                "server": SERVER,
                "entry_task_id": "neutral.entry",
                "path": "packs/neutral.pack",
                "file_count": 1,
                "byte_count": 2,
            }],
        }),
    );
    write_json(
        &game_root.join("applications.json"),
        &json!({
            "schema_version": "actingcommand.applications.v1",
            "game": GAME,
            "servers": {SERVER: {"application_id": DECLARED}},
        }),
    );
    host.runtime.boot(&["neutral.a", "neutral.b"]);
    host.runtime
        .registers_at_start
        .borrow_mut()
        .push(ADDED.to_owned());
    *host.runtime.change_root.borrow_mut() = Some(root.clone());
    *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
    root
}

/// The rescue module's location of `root`: its configuration and the state root it names.
fn location(root: &Path) -> actingcommand_lab_ops::locate::Location {
    let config = root.join("actingd.config.json");
    let state_root = actingcommand_lab_ops::locate::configured_state_root(&config)
        .expect("the configured state root");
    rescue::location_of(root, &config, &state_root)
}

/// The rescue row `name` with `params` on `root`, as [`WORD`]; its one line and exit code.
fn rescue_line(host: &FakeHost, root: &Path, name: &str, params: Value) -> (Value, u8) {
    let location = location(root);
    let context = Context {
        host,
        location: &location,
        initiator: WORD,
    };
    let params = match params {
        Value::Object(params) => params,
        _ => Map::new(),
    };
    match rescue::answer_with(&context, name, &params) {
        Answered::Line(exit) => (exit.line.expect("an encoded line"), exit.code),
        other => panic!("{name}: a line, not {other:?}"),
    }
}

/// `instance add` of [`ADDED`] for [`GAME`] on [`SERVER`] at the emulator index 2.
fn add(host: &FakeHost, root: &Path) -> (Value, u8) {
    rescue_line(
        host,
        root,
        "instance add",
        json!({
            "alias": ADDED,
            "game": GAME,
            "server": SERVER,
            "mumu_index": 2,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
        }),
    )
}

fn top_code(line: &Value) -> &str {
    line["outcome"]["code"].as_str().unwrap_or_default()
}

fn top_value<'a>(line: &'a Value, key: &str) -> &'a Value {
    &line["outcome"]["values"][key]
}

/// The outcome of `code` in `outcome` or in a link below it.
fn link_of<'a>(outcome: &'a Value, code: &str) -> Option<&'a Value> {
    if outcome["code"] == code {
        return Some(outcome);
    }
    outcome["causes"]
        .as_array()?
        .iter()
        .find_map(|link| link_of(link, code))
}

/// Every journal of the root, by operation id.
fn journals(root: &Path) -> Vec<(String, Value)> {
    let directory = root.join("install").join("operations");
    let Ok(entries) = fs::read_dir(&directory) else {
        return Vec::new();
    };
    let mut found = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".json")?.to_owned();
            id.starts_with("op-").then(|| {
                let journal = serde_json::from_slice(&fs::read(entry.path()).expect("a journal"))
                    .expect("journal JSON");
                (id, journal)
            })
        })
        .collect::<Vec<_>>();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// The journals written since `before`.
fn new_journals(root: &Path, before: &[(String, Value)]) -> Vec<(String, Value)> {
    journals(root)
        .into_iter()
        .filter(|(id, _)| !before.iter().any(|(known, _)| known == id))
        .collect()
}

/// Each step of a journal: its kind and its state, in order.
fn step_kinds(journal: &Value) -> Vec<(&str, &str)> {
    journal["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .map(|step| {
            (
                step["kind"].as_str().unwrap_or_default(),
                step["state"].as_str().unwrap_or_default(),
            )
        })
        .collect()
}

/// The step of `kind` of a journal.
fn step_of<'a>(journal: &'a Value, kind: &str) -> &'a Value {
    journal["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .find(|step| step["kind"] == kind)
        .unwrap_or_else(|| panic!("a step {kind}: {journal}"))
}

/// What the fake Runtime was asked, in order.
fn calls(host: &FakeHost) -> Vec<String> {
    host.runtime.calls.borrow().clone()
}

/// The calls with the milliseconds of the module's hold reason left out, so that two roots'
/// requests compare word for word.
fn normalized(calls: &[String]) -> Vec<String> {
    calls
        .iter()
        .map(|call| {
            call.split(' ')
                .map(|word| {
                    if word.starts_with("lab-instance-") {
                        "lab-instance-<ms>"
                    } else {
                        word
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// The configuration file's document.
fn config_of(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join("actingd.config.json")).expect("the configuration"))
        .expect("JSON")
}

/// The member of the list at `pointer` of `config` whose `member` is `value`.
fn member_of<'a>(config: &'a Value, pointer: &str, member: &str, value: &str) -> Option<&'a Value> {
    config
        .pointer(pointer)
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find(|item| item[member] == value))
}

/// The names of an entry's members, in the file's order.
fn members_of(entry: &Value) -> Vec<&str> {
    entry
        .as_object()
        .map(|members| members.keys().map(String::as_str).collect())
        .unwrap_or_default()
}

/// The aliases of the entries of `config` that carry the member `start_paused`.
fn starting_paused(config: &Value) -> Vec<String> {
    config["instances"]
        .as_array()
        .expect("the instances")
        .iter()
        .filter(|entry| entry.get("start_paused").is_some())
        .filter_map(|entry| entry["alias"].as_str().map(str::to_owned))
        .collect()
}

/// The names of the steps of an answer, in order.
fn step_names(line: &Value) -> Vec<&str> {
    line["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .filter_map(|step| step["step"].as_str())
        .collect()
}

/// The candidates and other parts beside the live file.
fn parts(root: &Path) -> Vec<String> {
    tree(root)
        .into_keys()
        .filter(|name| !name.contains('/') && name.contains(".part"))
        .collect()
}

/// Whether an operation is unfinished on the root.
fn unfinished(root: &Path) -> bool {
    root.join("install").join("current.json").exists()
}

/// The normalized requests of the restart path of before: `instance add` on a root whose Runtime
/// declares 20, in a host and root of their own below `base`.
fn restart_calls(base: &Path) -> Vec<String> {
    let host = FakeHost::new(&base.join("work-restart"));
    let root = running(base, "restart", &host, BEFORE);
    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 0, "{line}");
    normalized(&calls(&host))
}

#[test]
fn b12_t1_the_hot_path_applies_without_a_hold_or_a_restart() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "hot", &host, APPLIES);
    let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let before = journals(&root);

    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert_eq!(
        top_value(&line, "operation"),
        "install_instance_add",
        "{line}"
    );
    assert_eq!(top_value(&line, "alias"), ADDED, "{line}");
    assert_eq!(line["runtime_running"], json!(true), "{line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "apply"],
        "{line}"
    );

    // The dry run, then the apply of the new file's hash; nothing paused, closed or started.
    let new = file_hash(&root);
    assert_eq!(
        calls(&host),
        [format!("dry run {new}"), format!("apply {new}")]
    );
    assert_eq!(
        host.runtime.pause_of(ADDED).as_deref(),
        Some("instance.added")
    );
    for alias in ["neutral.a", "neutral.b"] {
        assert_eq!(host.runtime.pause_of(alias), None, "{alias}");
    }
    assert!(host.runtime.global_pause.borrow().is_none());

    // The new entry starts paused, the member last; no other entry has it.
    let config = config_of(&root);
    let added = member_of(&config, "/instances", "alias", ADDED).expect("the instance's entry");
    assert_eq!(members_of(added).last(), Some(&"start_paused"), "{added}");
    assert_eq!(added["start_paused"], json!(true), "{added}");
    assert_eq!(starting_paused(&config), [ADDED]);
    assert_eq!(line["added"]["start_paused"], json!(true), "{line}");

    // The replaced file kept byte for byte, no part left.
    let backup = line["backup"].as_str().expect("the kept file's path");
    assert_eq!(fs::read(backup).expect("the kept file"), old);
    assert!(parts(&root).is_empty(), "{:?}", parts(&root));

    // One journal: no hold, S0 or guards; staged, swapped and applied, each done.
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let journal = &written[0].1;
    assert_eq!(journal["kind"], "config_replace", "{journal}");
    assert!(journal["inputs"]["hold"].is_null(), "{journal}");
    assert!(journal["s0"].is_null(), "{journal}");
    assert_eq!(journal["guards"], json!([]), "{journal}");
    assert_eq!(
        step_kinds(journal),
        [
            ("stage_file", "done"),
            ("swap_file", "done"),
            ("apply_change", "done")
        ],
        "{journal}"
    );
    assert_eq!(
        journal["inputs"]["instance_add"]["start_paused"],
        json!(true),
        "{journal}"
    );
    let applied = step_of(journal, "apply_change");
    assert_eq!(
        applied["intent"]["config_sha256"],
        new.as_str(),
        "{applied}"
    );
    assert_eq!(applied["intent"]["alias"], ADDED, "{applied}");
    assert_eq!(applied["evidence"]["sent"], json!(true), "{applied}");
    assert_eq!(
        applied["evidence"]["verified"]["failed"],
        json!([]),
        "{applied}"
    );
    assert!(!unfinished(&root));
}

#[test]
fn b12_t2_below_21_or_a_restart_problem_takes_the_restart_path_unchanged() {
    let temp = TempDir::new().expect("tempdir");
    // A Runtime that declares 20: no dry run, and the candidate of before.
    let host = FakeHost::new(&temp.path().join("work-before"));
    let root = running(temp.path(), "before", &host, BEFORE);
    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "swap", "pause_added", "alive", "release"],
        "{line}"
    );
    let restart = normalized(&calls(&host));
    assert!(
        restart
            .iter()
            .all(|call| !call.starts_with("dry run") && !call.starts_with("apply")),
        "{restart:?}"
    );
    assert!(restart.iter().any(|call| call == "shutdown"), "{restart:?}");
    assert!(starting_paused(&config_of(&root)).is_empty());
    assert!(line["added"].get("start_paused").is_none(), "{line}");

    // A dry run refused with a problem the restart path answers: then the same requests.
    for (index, problem) in RESTART_PROBLEMS.iter().enumerate() {
        let host = FakeHost::new(&temp.path().join(format!("work-{index}")));
        let root = running(temp.path(), &format!("refused-{index}"), &host, APPLIES);
        host.runtime
            .changes
            .borrow_mut()
            .push_back(FakeChange::Refused(*problem));
        let (line, exit) = add(&host, &root);
        assert_eq!(exit, 0, "{problem}: {line}");
        assert_eq!(top_code(&line), "install_command_done", "{problem}: {line}");
        assert_eq!(
            step_names(&line),
            [
                "check_config",
                "dry_run",
                "swap",
                "pause_added",
                "alive",
                "release"
            ],
            "{problem}: {line}"
        );
        let dry_run = &line["steps"][1]["outcome"];
        assert_eq!(
            dry_run["code"], "instance_change_refused",
            "{problem}: {line}"
        );
        assert_eq!(
            dry_run["values"]["instance_change_problem"], *problem,
            "{problem}: {line}"
        );
        let sent = normalized(&calls(&host));
        assert!(
            sent[0].starts_with("dry run sha256:"),
            "{problem}: {sent:?}"
        );
        assert_eq!(sent[1..], restart[..], "{problem}");
        assert_eq!(starting_paused(&config_of(&root)), [ADDED], "{problem}");
        assert_eq!(
            host.runtime.pause_of(ADDED).as_deref(),
            Some("instance.added"),
            "{problem}"
        );
    }
}

#[test]
fn b12_t3_another_dry_run_refusal_refuses_and_changes_nothing() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "refused", &host, APPLIES);
    let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let before = journals(&root);
    host.runtime
        .changes
        .borrow_mut()
        .push_back(FakeChange::Refused("candidate_invalid"));

    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_code(&line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(&line, "operation"),
        "install_instance_add",
        "{line}"
    );
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    let refused = link_of(&line["outcome"], "instance_change_refused").expect("the refusal");
    assert_eq!(
        refused["values"]["instance_change_problem"], "candidate_invalid",
        "{line}"
    );

    // The live file, the journals and the Runtime as they were; the candidate kept.
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        old
    );
    assert!(new_journals(&root, &before).is_empty());
    assert!(!unfinished(&root));
    let sent = calls(&host);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].starts_with("dry run "), "{sent:?}");
    assert_eq!(parts(&root).len(), 1, "{:?}", parts(&root));
    assert_eq!(host.runtime.pause_of(ADDED), None);
}

#[test]
fn b12_t4_a_refused_apply_puts_the_file_back() {
    let temp = TempDir::new().expect("tempdir");
    let restart = restart_calls(temp.path());

    // A problem the restart path answers: the file put back, then the restart of before.
    let host = FakeHost::new(&temp.path().join("work-fallback"));
    let root = running(temp.path(), "fallback", &host, APPLIES);
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Refused("unsupported_change"),
    ]);
    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        step_names(&line),
        [
            "check_config",
            "dry_run",
            "apply",
            "swap",
            "pause_added",
            "alive",
            "release"
        ],
        "{line}"
    );
    assert_eq!(
        line["steps"][2]["outcome"]["values"]["install_refusal"], "config_refused_by_target",
        "{line}"
    );
    let sent = normalized(&calls(&host));
    assert!(
        sent[0].starts_with("dry run ") && sent[1].starts_with("apply "),
        "{sent:?}"
    );
    assert_eq!(sent[2..], restart[..]);
    assert_eq!(starting_paused(&config_of(&root)), [ADDED]);
    let written = new_journals(&root, &before);
    let hot = &written[0].1;
    assert_eq!(
        step_kinds(hot),
        [
            ("stage_file", "done"),
            ("swap_file", "undone"),
            ("apply_change", "done")
        ],
        "{hot}"
    );
    assert_eq!(
        step_of(hot, "swap_file")["evidence"]["put_back"],
        json!(true),
        "{hot}"
    );
    assert_eq!(
        step_of(hot, "apply_change")["evidence"]["put_back"],
        json!(true),
        "{hot}"
    );
    assert_eq!(hot["result"]["code"], "install_command_refused", "{hot}");
    assert!(written[1].1["inputs"]["hold"].is_string(), "{written:?}");
    assert!(!unfinished(&root));

    // Another problem: the file put back, the operation failed.
    let host = FakeHost::new(&temp.path().join("work-failed"));
    let root = running(temp.path(), "failed", &host, APPLIES);
    let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Refused("candidate_invalid"),
    ]);
    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_code(&line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(&line, "operation"),
        "install_config_replace",
        "{line}"
    );
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    let refused = link_of(&line["outcome"], "instance_change_refused").expect("the refusal");
    assert_eq!(
        refused["values"]["instance_change_problem"], "candidate_invalid",
        "{line}"
    );
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        old
    );
    assert_eq!(
        parts(&root).len(),
        1,
        "the candidate kept: {:?}",
        parts(&root)
    );
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(
        step_kinds(&written[0].1),
        [
            ("stage_file", "done"),
            ("swap_file", "undone"),
            ("apply_change", "done")
        ],
        "{written:?}"
    );
    assert!(!unfinished(&root));
    assert_eq!(calls(&host).len(), 2, "{:?}", calls(&host));
    assert_eq!(host.runtime.pause_of(ADDED), None);

    // The Runtime uses the new file already (it came up on it): the change applied, kept.
    let host = FakeHost::new(&temp.path().join("work-in-use"));
    let root = running(temp.path(), "in-use", &host, APPLIES);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::AppliedThenRefused("unsupported_change"),
    ]);
    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "apply"],
        "{line}"
    );
    assert_eq!(starting_paused(&config_of(&root)), [ADDED]);
    let evidence = &line["steps"][2]["result"]["evidence"];
    assert_eq!(
        evidence["refused"]["code"], "instance_change_refused",
        "{line}"
    );
    assert!(evidence.get("put_back").is_none(), "{line}");
    assert_eq!(evidence["verified"]["failed"], json!([]), "{line}");
    assert!(!unfinished(&root));
}

#[test]
fn b12_t5_an_unanswered_apply_is_finished_by_op_resume() {
    let temp = TempDir::new().expect("tempdir");
    // The old file in use: the apply is sent again; the new one: nothing is sent.
    for (case, applied) in [("old", false), ("new", true)] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), &format!("lost-{case}"), &host, APPLIES);
        let before = journals(&root);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Lost { applied },
        ]);
        let (line, exit) = add(&host, &root);
        assert_ne!(exit, 0, "{case}: {line}");
        assert_eq!(
            top_code(&line),
            "install_operation_interrupted",
            "{case}: {line}"
        );
        assert!(unfinished(&root), "{case}");
        assert_eq!(starting_paused(&config_of(&root)), [ADDED], "{case}");
        let written = new_journals(&root, &before);
        assert_eq!(written.len(), 1, "{case}: {written:?}");
        assert_eq!(
            step_of(&written[0].1, "apply_change")["state"],
            "started",
            "{case}"
        );

        let (resumed, exit) = rescue_line(
            &host,
            &root,
            "op resume",
            json!({"op": written[0].0.clone()}),
        );
        assert_eq!(exit, 0, "{case}: {resumed}");
        assert_eq!(
            top_code(&resumed),
            "install_command_done",
            "{case}: {resumed}"
        );
        assert!(!unfinished(&root), "{case}");
        let applies = calls(&host)
            .iter()
            .filter(|call| call.starts_with("apply "))
            .count();
        assert_eq!(applies, if applied { 1 } else { 2 }, "{case}");
        assert_eq!(
            host.runtime.pause_of(ADDED).as_deref(),
            Some("instance.added"),
            "{case}"
        );
        let (_, journal) = journals(&root)
            .into_iter()
            .find(|(id, _)| *id == written[0].0)
            .expect("the journal");
        let step = step_of(&journal, "apply_change");
        assert_eq!(step["state"], "done", "{case}: {journal}");
        assert_eq!(
            step["evidence"]["sent"],
            json!(!applied),
            "{case}: {journal}"
        );
        assert_eq!(
            step["evidence"]["verified"]["failed"],
            json!([]),
            "{case}: {journal}"
        );
    }

    // No Runtime answers any more: the stopped rule, then the step done; the next start reads
    // the new file, whose entry starts paused.
    let host = FakeHost::new(&temp.path().join("work-stopped"));
    let root = running(temp.path(), "lost-stopped", &host, APPLIES);
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Lost { applied: false },
    ]);
    let (line, exit) = add(&host, &root);
    assert_ne!(exit, 0, "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    host.runtime.running.set(false);
    let (resumed, exit) = rescue_line(
        &host,
        &root,
        "op resume",
        json!({"op": written[0].0.clone()}),
    );
    assert_eq!(exit, 0, "{resumed}");
    assert_eq!(top_code(&resumed), "install_command_done", "{resumed}");
    assert!(!unfinished(&root));
    assert_eq!(starting_paused(&config_of(&root)), [ADDED]);
    let (_, journal) = journals(&root)
        .into_iter()
        .find(|(id, _)| *id == written[0].0)
        .expect("the journal");
    assert_eq!(
        step_of(&journal, "apply_change")["evidence"]["runtime_running"],
        json!(false),
        "{journal}"
    );
}

#[test]
fn b12_t6_undo_puts_the_file_back_before_the_apply_and_refuses_after() {
    let temp = TempDir::new().expect("tempdir");
    // Stopped after the swap, the apply not sent: the old file back.
    let host = FakeHost::new(&temp.path().join("work-before"));
    let root = running(temp.path(), "undo-before", &host, APPLIES);
    let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let before = journals(&root);
    host.crash_after.set(Some(2));
    let (line, exit) = add(&host, &root);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(
        step_of(&written[0].1, "apply_change")["state"],
        "planned",
        "{written:?}"
    );
    assert_eq!(starting_paused(&config_of(&root)), [ADDED]);
    let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": written[0].0.clone()}));
    assert_eq!(exit, 0, "{undone}");
    assert_eq!(top_code(&undone), "install_command_done", "{undone}");
    assert_eq!(top_value(&undone, "operation"), "install_undo", "{undone}");
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        old
    );
    assert!(!unfinished(&root));
    let sent = calls(&host);
    assert_eq!(sent.len(), 1, "only the dry run: {sent:?}");

    // The apply sent and its answer lost: refused, nothing moved.
    let host = FakeHost::new(&temp.path().join("work-after"));
    let root = running(temp.path(), "undo-after", &host, APPLIES);
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Lost { applied: false },
    ]);
    let (line, exit) = add(&host, &root);
    assert_ne!(exit, 0, "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let halfway = tree(&root);
    let (refused, exit) = rescue_line(&host, &root, "undo", json!({"op": written[0].0.clone()}));
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_code(&refused), "install_command_refused", "{refused}");
    assert_eq!(
        top_value(&refused, "operation"),
        "install_undo",
        "{refused}"
    );
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "change_applied",
        "{refused}"
    );
    assert_eq!(top_value(&refused, "alias"), ADDED, "{refused}");
    assert_eq!(
        top_value(&refused, "install_operation_id"),
        written[0].0.as_str(),
        "{refused}"
    );
    assert_eq!(tree(&root), halfway);
    assert!(unfinished(&root));
}

#[test]
fn b12_t7_each_check_after_the_apply_fails_alone() {
    let temp = TempDir::new().expect("tempdir");
    for (index, (skip, check)) in [
        (Skip::Registration, "bindings"),
        (Skip::Hold, "pauses"),
        (Skip::Selection, "config"),
    ]
    .into_iter()
    .enumerate()
    {
        let host = FakeHost::new(&temp.path().join(format!("work-{index}")));
        let root = running(temp.path(), &format!("check-{index}"), &host, APPLIES);
        let before = journals(&root);
        host.runtime
            .changes
            .borrow_mut()
            .extend([FakeChange::Judged(Skip::Nothing), FakeChange::Judged(skip)]);
        let (line, exit) = add(&host, &root);
        assert_eq!(exit, 1, "{check}: {line}");
        assert_eq!(
            top_code(&line),
            "install_command_refused",
            "{check}: {line}"
        );
        assert_eq!(
            top_value(&line, "install_refusal"),
            "post_check_failed",
            "{check}: {line}"
        );
        assert_eq!(top_value(&line, "alias"), ADDED, "{check}: {line}");
        assert_eq!(top_value(&line, "count"), &json!(1), "{check}: {line}");
        assert_eq!(line["failed_checks"], json!([check]), "{check}: {line}");
        // The Runtime applied it: the file stays.
        assert_eq!(starting_paused(&config_of(&root)), [ADDED], "{check}");
        assert!(!unfinished(&root), "{check}");
        assert_eq!(calls(&host).len(), 2, "{check}: {:?}", calls(&host));
        let written = new_journals(&root, &before);
        assert_eq!(written.len(), 1, "{check}: {written:?}");
        let step = step_of(&written[0].1, "apply_change");
        assert_eq!(step["state"], "done", "{check}: {step}");
        assert_eq!(
            step["evidence"]["verified"]["failed"],
            json!([check]),
            "{check}: {step}"
        );
    }
}
