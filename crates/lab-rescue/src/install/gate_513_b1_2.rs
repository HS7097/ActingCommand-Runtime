// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-2 (the coordinator's work order and rulings 27 to 31 on board #513, and 32 to 38
// of fix round 1; contracts/install-cli.md, "Without a restart"): the rescue module's `instance add`
// on a fake root whose Runtime manifest declares `runtime-client` [12, 21], with a fake Runtime that
// judges `ApplyInstanceChange` from the root's own files (`FakeChange`).
// - `b12_t1_the_hot_path_applies_without_a_hold_or_a_restart`: the dry run, then the apply of the
//   new file's hash, and nothing else asked (no pause, no shutdown, no start); the new entry starts
//   paused; the steps `check_config`, `dry_run`, `apply`; one journal with no hold, S0 or guards,
//   its steps `stage_file`, `swap_file`, `apply_change` done; the replaced file kept; (Workflow #453
//   P3) the answer, with `hot_only` too, names the packages the bundle does not declare;
// - `b12_t2_below_21_or_a_restart_problem_takes_the_restart_path`: a Runtime that declares 20 is
//   asked no dry run and the candidate is the one of before; a dry run refused
//   `not_single_instance`, `subsystems_changed` or `unsupported_change`, or one the Runtime does
//   not know, takes the restart path with the candidate whose entry starts paused (ruling 33): the
//   requests of before but the pause of the new instance, which the new Runtime holds at its start
//   (`pause_added` finds it paused, the post-start row `pauses` names it in `start_paused`);
// - `b12_t3_another_dry_run_refusal_refuses_and_changes_nothing`: `candidate_invalid` refuses the
//   command `config_refused_by_target` with the Runtime's refusal as its cause; the live file, the
//   journals and the Runtime as they were, the candidate kept;
// - `b12_t4_a_refused_apply_puts_the_file_back`: `unsupported_change` puts the file back (the swap
//   undone) and the restart path follows as in t2; `candidate_invalid`, `not_single_instance` and
//   `subsystems_changed` put it back and refuse the operation with no restart (ruling 34); a
//   Runtime that uses the new file already is the change applied, nothing put back;
// - `b12_t5_an_unanswered_apply_is_finished_by_op_resume`: an apply with no answer leaves the file
//   and the journal unfinished; `op resume` sends it again while the old file is in use, sends
//   nothing when the new one is, each recorded beside the first run's record (ruling 38), and with
//   no Runtime answering finishes by the stopped rule unchecked, its answer saying so and naming
//   the start and the undo (ruling 35);
// - `b12_t6_undo_puts_the_file_back_before_the_apply_and_refuses_after`: before the apply is sent
//   `undo` puts the old file back; once it is sent, `change_applied` while the Runtime runs and
//   nothing moved, and the old file back once it stopped, the operation finished or not (ruling
//   35);
// - `b12_t7_each_check_after_the_apply_fails_alone`: an instance not registered, not held, or a
//   selection of another file each fails the operation `post_check_failed` naming that check
//   alone, the file left in place;
// - `b12_t8_a_live_file_changed_since_the_candidate_refuses_config_base_changed` (ruling 34): the
//   live file changed after the candidate was composed refuses `config_base_changed` on the hot
//   path, on both ways back to the restart path and on the restart path itself, nothing held,
//   swapped or journalled by it and the file as the other hand left it;
// - `b12_t9_a_refusal_recorded_before_the_put_back_takes_no_effect` (rulings 35, 36): an apply
//   refused, the refusal on disk, the operation interrupted before the file was put back:
//   `op resume` with no Runtime puts it back and ends with the refusal, naming `instance add`
//   again; `undo` puts it back;
// - `b12_t10_a_file_another_hand_replaced_ends_the_refused_apply` (ruling 37): the refusal ends the
//   operation with the file left as the other hand wrote it, naming the files, nothing unfinished
//   and no restart;
// - `b12_t11_the_answers_of_a_change_are_classified` (ruling 38): Denied is the Runtime's refusal;
//   the client's `runtime_operation_unsupported` a dry run the Runtime does not know and, for an
//   apply, no settled answer; any other failure no settled answer.
// - `b12_t12_a_hot_only_addition_whose_reply_or_runtime_is_gone_is_settled` (since 0.12.205);
// - `b12_t13_a_hot_only_addition_started_on_since_stays_and_an_overtaken_one_ends` (since 0.12.205).
// The machine is the fake host of `fixture.rs` with its fake Runtime and fake clock: no device, no
// emulator, no sleep; every root is a temporary folder with neutral files.

use super::fixture::{
    BuildSpec, C1, FakeChange, FakeHost, OnceHook, OwnerRun, Skip, change_refused, code, live_root,
    run, sha256_hex, tree, word, write_json, write_owners,
};
use super::host::RunningImage;
use super::runtime::ChangeFailed;
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use crate::watchdog::install_state::{awaits_only_its_answer, owes_only_its_end};
use actingcommand_contract::IdentifierIssuer;
use actingcommand_contract::outcome::Outcome;
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_runtime_client::{ClientCode, HandsetBindingTerminal};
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
/// Workflow #453 P3 fix round 1: `gate_453_p3` adds to this file's roots too ([`running`], [`guarded`]).
pub(super) const APPLIES: [u64; 2] = [12, 21];
const BEFORE: [u64; 2] = [12, 20];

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
pub(super) fn running(base: &Path, name: &str, host: &FakeHost, client: [u64; 2]) -> PathBuf {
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

/// The pause the restart path of before asks of the new instance after the start.
fn added_pause() -> String {
    format!("pause {ADDED} instance.added")
}

/// Ruling 33: `restart` without the pause of the new instance (which it holds once).
fn without_added_pause(restart: &[String]) -> Vec<String> {
    assert_eq!(
        restart
            .iter()
            .filter(|call| **call == added_pause())
            .count(),
        1,
        "{restart:?}"
    );
    restart
        .iter()
        .filter(|call| **call != added_pause())
        .cloned()
        .collect()
}

/// The next start that comes ready holds the new instance with `instance.added`, as a Runtime
/// holds an entry that declares `start_paused` at its first start.
pub(super) fn holds_added_at_start(host: &FakeHost) {
    host.runtime
        .pauses_at_start
        .borrow_mut()
        .push((ADDED.to_owned(), "instance.added".to_owned()));
}

/// The step `name` of an answer.
fn step_named<'a>(line: &'a Value, name: &str) -> &'a Value {
    line["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .find(|step| step["step"] == name)
        .unwrap_or_else(|| panic!("a step {name}: {line}"))
}

/// The post-start row `pauses` a journal's step `post_check` recorded.
fn pauses_row(journal: &Value) -> Value {
    step_of(journal, "post_check")["evidence"]["checks"]
        .as_array()
        .expect("the post-start rows")
        .iter()
        .find(|row| row["id"] == "pauses")
        .cloned()
        .unwrap_or_else(|| panic!("no row pauses: {journal}"))
}

/// Ruling 33: the restart path took the candidate whose new entry starts paused, and the new
/// Runtime held the instance at its start: from the request `from` on, the requests `expected`
/// (those of before but the pause of the new instance); the step `pause_added` found it paused and
/// set nothing; the post-start row `pauses` of the restart's journal (written since `before`)
/// passed, naming it in `start_paused`; the entry starts paused and the instance is held.
fn assert_held_at_start(
    host: &FakeHost,
    root: &Path,
    line: &Value,
    before: &[(String, Value)],
    from: usize,
    expected: &[String],
) {
    let sent = normalized(&calls(host));
    assert_eq!(sent[from..], expected[..], "{line}");
    let paused = &step_named(line, "pause_added")["result"];
    assert_eq!(paused["already_paused"], json!(true), "{line}");
    assert_eq!(paused["set"], json!(false), "{line}");
    let written = new_journals(root, before);
    let restart = written
        .iter()
        .map(|(_, journal)| journal)
        .find(|journal| journal["inputs"]["hold"].is_string())
        .unwrap_or_else(|| panic!("the restart's journal: {written:?}"));
    let pauses = pauses_row(restart);
    assert_eq!(pauses["result"], "pass", "{pauses}");
    assert_eq!(pauses["values"]["start_paused"], json!([ADDED]), "{pauses}");
    assert_eq!(starting_paused(&config_of(root)), [ADDED]);
    assert_eq!(
        host.runtime.pause_of(ADDED).as_deref(),
        Some("instance.added")
    );
}

/// Another hand's change of a file: one more line end.
fn touch(path: &Path) {
    let mut bytes = fs::read(path).expect("the file");
    bytes.push(b'\n');
    fs::write(path, bytes).expect("rewrite the file");
}

/// The outcome in `outcome`, or in a link below it, that refuses with `refusal`.
fn refusal_of<'a>(outcome: &'a Value, refusal: &str) -> Option<&'a Value> {
    if outcome["values"]["install_refusal"] == refusal {
        return Some(outcome);
    }
    outcome["causes"]
        .as_array()?
        .iter()
        .find_map(|link| refusal_of(link, refusal))
}

/// The words of each request asked, its hash left out.
fn request_words(host: &FakeHost) -> Vec<String> {
    calls(host)
        .iter()
        .map(|call| {
            call.rsplit_once(' ')
                .map_or(call.as_str(), |(words, _)| words)
                .to_owned()
        })
        .collect()
}

pub(super) fn guarded(base: &Path, name: &str, client: [u64; 2]) -> (FakeHost, PathBuf) {
    let host = FakeHost::new(&base.join(format!("work-{name}")));
    let root = running(base, name, &host, client);
    for (alias, id) in [("neutral.a", ID_A), ("neutral.b", ID_B)] {
        host.runtime
            .instance_ids
            .borrow_mut()
            .insert(alias.to_owned(), id.to_owned());
    }
    (host, root)
}

fn add_only(host: &FakeHost, root: &Path) -> (Value, u8) {
    rescue_line(
        host,
        root,
        "instance add",
        json!({
            "alias":ADDED,"game":GAME,"server":SERVER,"mumu_index":2,
            "touch_backend":"neutral-touch","capture_backend":"neutral-capture","hot_only":true,
        }),
    )
}

/// Workflow #453 P3: whether `outcome` or a link below it is the caveat of a package the game's bundle
/// does not declare for the server (this fixture's bundle declares none).
fn undeclared_in(outcome: &Value) -> bool {
    outcome["values"]["install_caveat"] == "default_packages_undeclared"
        || outcome["causes"]
            .as_array()
            .is_some_and(|links| links.iter().any(undeclared_in))
}

#[test]
fn b12_t1_the_hot_path_applies_without_a_hold_or_a_restart() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = guarded(temp.path(), "guarded", APPLIES);
    host.runtime.pause_as("neutral.b", "neutral.person");
    host.runtime.pause_global_as("neutral.global");
    let old = config_of(&root);
    let before = journals(&root);
    let (line, exit) = add_only(&host, &root);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["runtime_restarted"], false);
    assert_eq!(line["added"]["start_paused"], true);
    // Workflow #453 P3: on this path too the answer says which packages the entry was given.
    let neither = json!({"startup_package": null, "recognition_package": null});
    assert_eq!(line["added"]["default_packages"], neither, "{line}");
    assert!(undeclared_in(&line["outcome"]), "{line}");
    assert_eq!(
        host.runtime.pause_of(ADDED).as_deref(),
        Some("instance.added")
    );
    assert_eq!(
        host.runtime.pause_of("neutral.b").as_deref(),
        Some("neutral.person")
    );
    assert_eq!(request_words(&host), ["dry run", "apply"]);
    let mut now = config_of(&root);
    for pointer in ["/instances", "/policy/facts/instances"] {
        now.pointer_mut(pointer)
            .and_then(Value::as_array_mut)
            .expect("list")
            .pop();
    }
    assert_eq!(now, old);
    let written = new_journals(&root, &before);
    let (id, log) = &written[0];
    assert_eq!(written.len(), 1);
    assert_eq!(line["operation_id"], *id);
    assert_eq!(log["inputs"]["instance_add"]["hot_only"], true);
    assert_eq!(
        step_kinds(log),
        [
            ("guard_instance", "done"),
            ("stage_file", "done"),
            ("swap_file", "done"),
            ("apply_change", "done")
        ]
    );
    assert!(line["apply"]["reply"]["applied"]["terminal"]["event_id"].is_string());
    assert_eq!(rescue_line(&host, &root, "undo", json!({"op":id})).1, 1);
    assert_eq!(request_words(&host), ["dry run", "apply"]);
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
    assert_eq!(line["added"]["default_packages"], neither, "{line}");
    assert!(undeclared_in(&line["outcome"]), "{line}");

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
fn b12_t2_below_21_or_a_restart_problem_takes_the_restart_path() {
    let temp = TempDir::new().expect("tempdir");
    let (unsupported, root) = guarded(temp.path(), "guarded-handset", APPLIES);
    let untouched = tree(&root);
    let (answer, exit) = rescue_line(
        &unsupported,
        &root,
        "instance add",
        json!({
            "alias":ADDED,"game":GAME,"server":SERVER,"hot_only":true,
            "handset":"android","key_salt_env":"NEUTRAL_NOT_READ",
        }),
    );
    assert_ne!(exit, 0);
    assert_eq!(top_value(&answer, "argument_problem"), "conflicting");
    assert_eq!(tree(&root), untouched);
    assert!(calls(&unsupported).is_empty());
    for (case, client) in [
        ("old", BEFORE),
        ("offline", APPLIES),
        ("dry", APPLIES),
        ("identity", APPLIES),
    ] {
        let (host, root) = guarded(temp.path(), &format!("guarded-{case}"), client);
        match case {
            "offline" => host.runtime.running.set(false),
            "dry" => host
                .runtime
                .changes
                .borrow_mut()
                .push_back(FakeChange::Refused("unsupported_change")),
            "identity" => {
                host.runtime
                    .instance_ids
                    .borrow_mut()
                    .insert("neutral.b".to_owned(), ID_A.to_owned());
            }
            _ => {}
        }
        let before = (file_hash(&root), journals(&root));
        let (answer, exit) = add_only(&host, &root);
        assert_ne!(exit, 0, "{case}: {answer}");
        assert!(answer.get("next").is_none());
        assert_eq!((file_hash(&root), journals(&root)), before);
        if case == "dry" {
            assert_eq!(request_words(&host), ["dry run"]);
            assert!(link_of(&answer["outcome"], "instance_change_refused").is_some());
        } else {
            assert!(calls(&host).is_empty());
        }
    }
    // A Runtime that declares 20: no dry run, and the candidate and requests of before.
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
    assert_eq!(
        step_named(&line, "pause_added")["result"]["set"],
        json!(true),
        "{line}"
    );
    let expected = without_added_pause(&restart);

    // A dry run refused with a problem the restart path answers, or one the Runtime does not know
    // (ruling 34): the restart path with the candidate whose entry starts paused (ruling 33).
    let answers = [
        (
            FakeChange::Refused("not_single_instance"),
            "instance_change_refused",
        ),
        (
            FakeChange::Refused("subsystems_changed"),
            "instance_change_refused",
        ),
        (
            FakeChange::Refused("unsupported_change"),
            "instance_change_refused",
        ),
        (FakeChange::Unsupported, "runtime_operation_unsupported"),
    ];
    for (index, (answer, code)) in answers.into_iter().enumerate() {
        let host = FakeHost::new(&temp.path().join(format!("work-{index}")));
        let root = running(temp.path(), &format!("refused-{index}"), &host, APPLIES);
        let before = journals(&root);
        holds_added_at_start(&host);
        host.runtime.changes.borrow_mut().push_back(answer);
        let (line, exit) = add(&host, &root);
        assert_eq!(exit, 0, "{answer:?}: {line}");
        assert_eq!(
            top_code(&line),
            "install_command_done",
            "{answer:?}: {line}"
        );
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
            "{answer:?}: {line}"
        );
        let dry_run = &line["steps"][1]["outcome"];
        assert_eq!(dry_run["code"], code, "{answer:?}: {line}");
        if let FakeChange::Refused(problem) = answer {
            assert_eq!(
                dry_run["values"]["instance_change_problem"], problem,
                "{line}"
            );
        }
        let sent = normalized(&calls(&host));
        assert!(
            sent[0].starts_with("dry run sha256:"),
            "{answer:?}: {sent:?}"
        );
        assert!(!sent.contains(&added_pause()), "{answer:?}: {sent:?}");
        assert_held_at_start(&host, &root, &line, &before, 1, &expected);
        assert!(!unfinished(&root), "{answer:?}");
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
    let (host, root) = guarded(temp.path(), "guarded-unsupported", APPLIES);
    let before = file_hash(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Refused("unsupported_change"),
    ]);
    let (answer, exit) = add_only(&host, &root);
    assert_eq!(exit, 1, "{answer}");
    assert_eq!(
        top_value(&answer, "install_refusal"),
        "config_refused_by_target"
    );
    assert!(link_of(&answer["outcome"], "instance_change_refused").is_some());
    assert!(answer.get("next").is_none());
    assert_eq!(file_hash(&root), before);
    assert_eq!(request_words(&host), ["dry run", "apply"]);
    assert!(!unfinished(&root));
    let expected = without_added_pause(&restart_calls(temp.path()));

    // `unsupported_change`, the one problem of an apply the restart path answers (ruling 34): the
    // file put back, then the restart path with the candidate whose entry starts paused (ruling
    // 33).
    let host = FakeHost::new(&temp.path().join("work-fallback"));
    let root = running(temp.path(), "fallback", &host, APPLIES);
    let before = journals(&root);
    holds_added_at_start(&host);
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
    assert_held_at_start(&host, &root, &line, &before, 2, &expected);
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
    assert_eq!(
        step_of(hot, "apply_change")["evidence"]["refused"]["values"]["instance_change_problem"],
        "unsupported_change",
        "{hot}"
    );
    assert!(written[1].1["inputs"]["hold"].is_string(), "{written:?}");
    assert!(!unfinished(&root));

    // Any other problem, those a dry run sends back to the restart path among them (ruling 34):
    // the file put back, the operation refused, no restart.
    for (index, problem) in [
        "candidate_invalid",
        "not_single_instance",
        "subsystems_changed",
    ]
    .into_iter()
    .enumerate()
    {
        let host = FakeHost::new(&temp.path().join(format!("work-failed-{index}")));
        let root = running(temp.path(), &format!("failed-{index}"), &host, APPLIES);
        let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
        let before = journals(&root);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Refused(problem),
        ]);
        let (line, exit) = add(&host, &root);
        assert_eq!(exit, 1, "{problem}: {line}");
        assert_eq!(
            top_code(&line),
            "install_command_refused",
            "{problem}: {line}"
        );
        assert_eq!(
            top_value(&line, "operation"),
            "install_config_replace",
            "{problem}: {line}"
        );
        assert_eq!(
            top_value(&line, "install_refusal"),
            "config_refused_by_target",
            "{problem}: {line}"
        );
        assert_eq!(
            step_names(&line),
            ["check_config", "dry_run"],
            "{problem}: {line}"
        );
        let refused = link_of(&line["outcome"], "instance_change_refused").expect("the refusal");
        assert_eq!(
            refused["values"]["instance_change_problem"], problem,
            "{line}"
        );
        assert_eq!(
            fs::read(root.join("actingd.config.json")).expect("the configuration"),
            old,
            "{problem}"
        );
        assert_eq!(
            parts(&root).len(),
            1,
            "the candidate kept: {:?}",
            parts(&root)
        );
        let written = new_journals(&root, &before);
        assert_eq!(written.len(), 1, "{problem}: {written:?}");
        assert_eq!(
            step_kinds(&written[0].1),
            [
                ("stage_file", "done"),
                ("swap_file", "undone"),
                ("apply_change", "done")
            ],
            "{problem}: {written:?}"
        );
        assert!(!unfinished(&root), "{problem}");
        assert_eq!(calls(&host).len(), 2, "{problem}: {:?}", calls(&host));
        assert_eq!(host.runtime.pause_of(ADDED), None, "{problem}");
    }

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
    // Neither selection is a receipt while the owner the apply was sent to answers and its ledger
    // holds no terminal of it (`b12_t12`: once one is found, or that owner is gone).
    for applied in [false, true] {
        let (host, root) = guarded(temp.path(), &format!("guarded-lost-{applied}"), APPLIES);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Lost { applied },
        ]);
        let (line, exit) = add_only(&host, &root);
        assert_ne!(exit, 0, "{line}");
        let id = &line["operation_id"];
        assert!(line["apply"]["request_id"].is_string());
        assert!(line["apply"]["correlation_id"].is_string());
        assert!(line["apply"]["reply"].is_null());
        let swapped = file_hash(&root);
        for action in ["op resume", "undo", "op resume"] {
            let (answer, exit) = rescue_line(&host, &root, action, json!({"op":id}));
            assert_ne!(exit, 0, "{answer}");
            assert_eq!(answer["next"], json!({"resume":["op","resume",id]}));
            assert_eq!(answer["apply"], line["apply"]);
            assert!(link_of(&answer["outcome"], "shutdown_wait_timeout").is_some());
            assert_eq!(file_hash(&root), swapped);
            assert!(unfinished(&root));
        }
        assert_eq!(request_words(&host), ["dry run", "apply"]);
    }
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
        // Ruling 38: the run of `op resume` recorded beside the first run's (which recorded no
        // answer).
        assert!(step["evidence"].get("sent").is_none(), "{case}: {journal}");
        assert_eq!(
            step["evidence"]["resumed"][0]["sent"],
            json!(!applied),
            "{case}: {journal}"
        );
        assert_eq!(
            step["evidence"]["verified"]["failed"],
            json!([]),
            "{case}: {journal}"
        );
        assert_eq!(resumed["post_check"], step["evidence"], "{case}: {resumed}");
        assert!(resumed.get("next").is_none(), "{case}: {resumed}");
    }

    // Ruling 35: no Runtime answers any more: the stopped rule, then the step done unchecked; the
    // next start reads the new file, whose entry starts paused. The answer says nothing was
    // checked and names the start, then the undo.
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
    let id = written[0].0.clone();
    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
    assert_eq!(exit, 0, "{resumed}");
    assert_eq!(top_code(&resumed), "install_command_done", "{resumed}");
    assert!(!unfinished(&root));
    assert_eq!(starting_paused(&config_of(&root)), [ADDED]);
    let (_, journal) = journals(&root)
        .into_iter()
        .find(|(known, _)| *known == id)
        .expect("the journal");
    let evidence = &step_of(&journal, "apply_change")["evidence"];
    assert_eq!(
        evidence["resumed"],
        json!([{"sent": false, "runtime_running": false}]),
        "{journal}"
    );
    assert!(evidence.get("verified").is_none(), "{journal}");
    assert_eq!(resumed["post_check"], *evidence, "{resumed}");
    assert_eq!(
        resumed["next"],
        json!({"up": ["up"], "undo": ["undo", id]}),
        "{resumed}"
    );
    assert_eq!(calls(&host).len(), 2, "{:?}", calls(&host));
}

#[test]
fn b12_t6_undo_puts_the_file_back_before_the_apply_and_refuses_after() {
    let temp = TempDir::new().expect("tempdir");
    for foreign in [false, true] {
        let (host, root) = guarded(temp.path(), &format!("guarded-before-{foreign}"), APPLIES);
        let old = file_hash(&root);
        host.crash_after.set(Some(3));
        let (line, exit) = add_only(&host, &root);
        assert_ne!(exit, 0, "{line}");
        let id = &line["operation_id"];
        assert_ne!(file_hash(&root), old);
        if foreign {
            touch(&root.join("actingd.config.json"));
        }
        let before = file_hash(&root);
        let (answer, exit) = rescue_line(&host, &root, "undo", json!({"op":id}));
        assert_eq!(exit == 0, !foreign, "{answer}");
        assert_eq!(file_hash(&root), if foreign { before } else { old });
        assert_eq!(unfinished(&root), foreign);
        assert_eq!(request_words(&host), ["dry run"]);
    }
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

    // The apply sent and its answer lost: refused while the Runtime runs, nothing moved.
    let host = FakeHost::new(&temp.path().join("work-after"));
    let root = running(temp.path(), "undo-after", &host, APPLIES);
    let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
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

    // Ruling 35: the Runtime stopped since: the old file back (its next start reads it).
    host.runtime.running.set(false);
    let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": written[0].0.clone()}));
    assert_eq!(exit, 0, "{undone}");
    assert_eq!(top_code(&undone), "install_command_done", "{undone}");
    assert_eq!(top_value(&undone, "operation"), "install_undo", "{undone}");
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        old
    );
    assert!(!unfinished(&root));
    assert_eq!(calls(&host).len(), 2, "{:?}", calls(&host));

    // Ruling 35: a hot add that finished, alike: refused while the Runtime runs, the old file back
    // once it stopped.
    let host = FakeHost::new(&temp.path().join("work-finished"));
    let root = running(temp.path(), "undo-finished", &host, APPLIES);
    let old = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let before = journals(&root);
    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 0, "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    let finished = tree(&root);
    let (refused, exit) = rescue_line(&host, &root, "undo", json!({"op": id.clone()}));
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "change_applied",
        "{refused}"
    );
    assert_eq!(tree(&root), finished);
    host.runtime.running.set(false);
    let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
    assert_eq!(exit, 0, "{undone}");
    assert_eq!(top_code(&undone), "install_command_done", "{undone}");
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        old
    );
    assert!(!unfinished(&root));
}

#[test]
fn b12_t7_each_check_after_the_apply_fails_alone() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = guarded(temp.path(), "guarded-before-retire", APPLIES);
    host.crash_before_retire.set(true);
    let (line, exit) = add_only(&host, &root);
    assert_ne!(exit, 0, "{line}");
    let id = &line["operation_id"];
    let resume = || rescue_line(&host, &root, "op resume", json!({"op":id}));
    host.runtime
        .instance_ids
        .borrow_mut()
        .insert("neutral.a".to_owned(), ID_B.to_owned());
    assert_ne!(resume().1, 0);
    host.runtime
        .instance_ids
        .borrow_mut()
        .insert("neutral.a".to_owned(), ID_A.to_owned());
    host.runtime.hot_selected_at.set(1);
    assert_ne!(resume().1, 0);
    host.runtime.hot_selected_at.set(3);
    assert_ne!(resume().1, 0);
    host.runtime.hot_selected_at.set(2);
    let (answer, exit) = resume();
    assert_eq!(exit, 0, "{answer}");
    assert_eq!(answer["apply"], line["apply"]);
    assert_eq!(request_words(&host), ["dry run", "apply"]);
    assert!(!unfinished(&root));
    for (i, skip) in [Skip::Registration, Skip::Hold, Skip::Selection]
        .into_iter()
        .enumerate()
    {
        let (host, root) = guarded(temp.path(), &format!("guarded-post-{i}"), APPLIES);
        host.runtime
            .changes
            .borrow_mut()
            .extend([FakeChange::Judged(Skip::Nothing), FakeChange::Judged(skip)]);
        let (line, exit) = add_only(&host, &root);
        assert_ne!(exit, 0, "{line}");
        assert!(refusal_of(&line["outcome"], "post_check_failed").is_some());
        assert_ne!(
            rescue_line(
                &host,
                &root,
                "op resume",
                json!({"op":line["operation_id"]})
            )
            .1,
            0
        );
        assert!(unfinished(&root));
        assert_eq!(request_words(&host), ["dry run", "apply"]);
    }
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

#[test]
fn b12_t8_a_live_file_changed_since_the_candidate_refuses_config_base_changed() {
    let temp = TempDir::new().expect("tempdir");
    // Each path: the Runtime's range, its answers, whether the other hand changes the live file
    // once the hot operation ended (else while check-config judges the candidate, after it was
    // composed), the steps answered, the requests asked and the journals written.
    let cases = [
        (
            "hot",
            APPLIES,
            vec![],
            false,
            vec!["check_config", "dry_run"],
            vec!["dry run"],
            0,
        ),
        (
            "back from the dry run",
            APPLIES,
            vec![FakeChange::Refused("not_single_instance")],
            false,
            vec!["check_config", "dry_run"],
            vec!["dry run"],
            0,
        ),
        (
            "back from the apply",
            APPLIES,
            vec![
                FakeChange::Judged(Skip::Nothing),
                FakeChange::Refused("unsupported_change"),
            ],
            true,
            vec!["check_config", "dry_run", "apply"],
            vec!["dry run", "apply"],
            1,
        ),
        (
            "restart",
            BEFORE,
            vec![],
            false,
            vec!["check_config"],
            vec![],
            0,
        ),
    ];
    for (index, (label, client, answers, at_retire, steps, asked, hot_journals)) in
        cases.into_iter().enumerate()
    {
        let host = FakeHost::new(&temp.path().join(format!("work-{index}")));
        let root = running(temp.path(), &format!("base-{index}"), &host, client);
        let config = root.join("actingd.config.json");
        let mut changed = fs::read(&config).expect("the configuration");
        changed.push(b'\n');
        let before = journals(&root);
        host.runtime.changes.borrow_mut().extend(answers);
        let hook: OnceHook = {
            let config = config.clone();
            Box::new(move || touch(&config))
        };
        if at_retire {
            *host.on_retire.borrow_mut() = Some(hook);
        } else {
            *host.programs.on_check_config.borrow_mut() = Some(hook);
        }
        let (line, exit) = add(&host, &root);
        assert_eq!(exit, 1, "{label}: {line}");
        assert_eq!(
            top_code(&line),
            "install_command_refused",
            "{label}: {line}"
        );
        assert_eq!(
            top_value(&line, "operation"),
            "install_instance_add",
            "{label}: {line}"
        );
        assert_eq!(
            top_value(&line, "install_refusal"),
            "config_base_changed",
            "{label}: {line}"
        );
        assert_eq!(step_names(&line), steps, "{label}: {line}");
        // The file as the other hand left it; nothing held, closed, swapped or journalled by the
        // commit; the candidate kept.
        assert_eq!(
            fs::read(config.as_path()).expect("the configuration"),
            changed,
            "{label}"
        );
        assert!(!unfinished(&root), "{label}");
        assert_eq!(request_words(&host), asked, "{label}");
        assert_eq!(new_journals(&root, &before).len(), hot_journals, "{label}");
        assert!(host.runtime.global_pause.borrow().is_none(), "{label}");
        for alias in ["neutral.a", "neutral.b", ADDED] {
            assert_eq!(host.runtime.pause_of(alias), None, "{label}: {alias}");
        }
        assert_eq!(parts(&root).len(), 1, "{label}: {:?}", parts(&root));
    }
}

#[test]
fn b12_t9_a_refusal_recorded_before_the_put_back_takes_no_effect() {
    let temp = TempDir::new().expect("tempdir");
    for (case, undo) in [("resume", false), ("undo", true)] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), &format!("recorded-{case}"), &host, APPLIES);
        let config = root.join("actingd.config.json");
        let old = fs::read(&config).expect("the configuration");
        let before = journals(&root);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::RefusedThenGone("unsupported_change"),
        ]);
        // An actingd still under the root once the Runtime refused and went away: the stopped
        // rule keeps the file from being put back, and the operation stops there.
        host.processes.borrow_mut().push(RunningImage {
            pid: 7_777,
            path: format!("{}\\runtime\\actingcommand-actingd.exe", root.display()),
            mcp_serve: false,
            parent_pid: None,
        });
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
        let id = written[0].0.clone();
        let step = step_of(&written[0].1, "apply_change");
        assert_eq!(step["state"], "started", "{case}: {step}");
        // Ruling 36: the refusal on disk before anything else.
        assert_eq!(
            step["evidence"]["refused"]["values"]["instance_change_problem"], "unsupported_change",
            "{case}: {step}"
        );
        host.processes.borrow_mut().clear();
        if undo {
            // Ruling 36: the apply took no effect: the swap put back as any swap.
            let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
            assert_eq!(exit, 0, "{undone}");
            assert_eq!(top_code(&undone), "install_command_done", "{undone}");
            assert_eq!(top_value(&undone, "operation"), "install_undo", "{undone}");
        } else {
            // Rulings 35, 36: no Runtime answers: the file put back and the operation ended with
            // the refusal; its problem the restart path answers, so `instance add` is named again.
            let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
            assert_eq!(exit, 1, "{resumed}");
            assert_eq!(top_code(&resumed), "install_command_refused", "{resumed}");
            assert_eq!(
                top_value(&resumed, "install_refusal"),
                "config_refused_by_target",
                "{resumed}"
            );
            let refused =
                link_of(&resumed["outcome"], "instance_change_refused").expect("the refusal");
            assert_eq!(
                refused["values"]["instance_change_problem"], "unsupported_change",
                "{resumed}"
            );
            let again = resumed["next"]["instance_add"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            assert_eq!(
                again[..3],
                [json!("instance"), json!("add"), json!(ADDED)],
                "{resumed}"
            );
            for (flag, value) in [
                ("--game", GAME),
                ("--server", SERVER),
                ("--mumu-index", "2"),
            ] {
                assert!(
                    again
                        .windows(2)
                        .any(|pair| pair[0] == flag && pair[1] == value),
                    "{flag}: {resumed}"
                );
            }
            let (_, journal) = journals(&root)
                .into_iter()
                .find(|(known, _)| *known == id)
                .expect("the journal");
            assert_eq!(
                step_kinds(&journal),
                [
                    ("stage_file", "done"),
                    ("swap_file", "undone"),
                    ("apply_change", "done")
                ],
                "{journal}"
            );
            assert_eq!(
                step_of(&journal, "apply_change")["evidence"]["put_back"],
                json!(true),
                "{journal}"
            );
        }
        assert_eq!(
            fs::read(config.as_path()).expect("the configuration"),
            old,
            "{case}"
        );
        assert!(!unfinished(&root), "{case}");
        // The apply never sent again, and no restart.
        assert_eq!(request_words(&host), ["dry run", "apply"], "{case}");
    }
}

#[test]
fn b12_t10_a_file_another_hand_replaced_ends_the_refused_apply() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "replaced", &host, APPLIES);
    let config = root.join("actingd.config.json");
    let old = fs::read(&config).expect("the configuration");
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::ReplacedThenRefused("unsupported_change"),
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
        refused["values"]["instance_change_problem"], "unsupported_change",
        "{line}"
    );
    // Ruling 37: the file, its kept copy and the part named.
    let named = refusal_of(&line["outcome"], "swap_not_reversed").expect("the files named");
    assert_eq!(
        named["values"]["files"].as_array().map(Vec::len),
        Some(3),
        "{line}"
    );

    // Nothing moved: the other hand's file stays, the replaced one kept; nothing unfinished, no
    // restart.
    assert_ne!(fs::read(config.as_path()).expect("the configuration"), old);
    assert_eq!(starting_paused(&config_of(&root)), [ADDED]);
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let journal = &written[0].1;
    let kept = journal["inputs"]["backup"].as_str().expect("the kept file");
    assert_eq!(fs::read(kept).expect("the kept file"), old);
    assert_eq!(
        step_kinds(journal),
        [
            ("stage_file", "done"),
            ("swap_file", "done"),
            ("apply_change", "done")
        ],
        "{journal}"
    );
    let evidence = &step_of(journal, "apply_change")["evidence"];
    assert_eq!(evidence["put_back"], json!(false), "{journal}");
    assert_eq!(
        evidence["refused"]["values"]["instance_change_problem"], "unsupported_change",
        "{journal}"
    );
    assert_eq!(
        journal["result"]["code"], "install_command_refused",
        "{journal}"
    );
    assert!(!unfinished(&root));
    assert_eq!(request_words(&host), ["dry run", "apply"]);
    assert!(host.runtime.global_pause.borrow().is_none());
}

#[test]
fn b12_t11_the_answers_of_a_change_are_classified() {
    let denied = Outcome::new(ClientCode::RuntimeRequestRejected);
    let unsupported = Outcome::new(ClientCode::RuntimeOperationUnsupported);
    let other = Outcome::new(ClientCode::RuntimeReceiptTimeout);
    for dry_run in [false, true] {
        // A Denied receipt is the Runtime's refusal, whatever its code.
        for outcome in [&denied, &unsupported] {
            assert_eq!(
                ChangeFailed::of(true, outcome.clone(), dry_run),
                ChangeFailed::Refused(outcome.clone()),
                "{dry_run}"
            );
        }
        // Any other failure settles nothing.
        assert_eq!(
            ChangeFailed::of(false, other.clone(), dry_run),
            ChangeFailed::Unknown(other.clone()),
            "{dry_run}"
        );
    }
    // Ruling 38: a connection dropped before the receipt, the same owner answering again: by a
    // dry run, a Runtime that does not know the request; by an apply, nothing settled.
    assert_eq!(
        ChangeFailed::of(false, unsupported.clone(), true),
        ChangeFailed::Unsupported(unsupported.clone())
    );
    assert_eq!(
        ChangeFailed::of(false, unsupported.clone(), false),
        ChangeFailed::Unknown(unsupported)
    );
}

/// The terminal a ledger holds of an apply: performed, or refused with `instance_not_quiet`.
pub(super) fn terminal(performed: bool) -> HandsetBindingTerminal {
    let event_id = *IdentifierIssuer::new()
        .expect("issuer")
        .mint_event_id()
        .expect("event")
        .transport();
    if performed {
        HandsetBindingTerminal::Applied {
            sequence: 12,
            event_id,
        }
    } else {
        HandsetBindingTerminal::Rejected {
            sequence: 12,
            event_id,
            cause: change_refused("instance_not_quiet"),
        }
    }
}

/// The host, its root, the hash of the file before the operation, and its id.
type StoppedAdd = (FakeHost, PathBuf, String, String);

/// `instance add --hot-only` stopped at `stop` and left there.
fn stopped_add(base: &Path, stop: &str, case: &str) -> StoppedAdd {
    let name = format!("gone-{stop}-{case}").replace(' ', "-");
    let (host, root) = guarded(base, &name, APPLIES);
    let old = file_hash(&root);
    let changes = match stop {
        "before the swap" => {
            host.crash_between_renames.set(Some(3));
            None
        }
        "before the send" => {
            host.crash_after.set(Some(3));
            None
        }
        "unanswered" => Some(FakeChange::Lost { applied: false }),
        "applied unanswered" => Some(FakeChange::Lost { applied: true }),
        // Applied and answered, and the check after it failed.
        "answered" => Some(FakeChange::Judged(Skip::Registration)),
        other => panic!("{other}"),
    };
    if let Some(change) = changes {
        host.runtime
            .changes
            .borrow_mut()
            .extend([FakeChange::Judged(Skip::Nothing), change]);
    }
    let (line, exit) = add_only(&host, &root);
    assert_ne!(exit, 0, "{name}: {line}");
    assert!(unfinished(&root), "{name}");
    assert_eq!(file_hash(&root) != old, stop != "before the swap", "{name}");
    let id = line["operation_id"]
        .as_str()
        .expect("the operation")
        .to_owned();
    (host, root, old, id)
}

/// Whether the Lab's `restart` stands aside for the operation unfinished on `root`.
fn restart_stands_aside(root: &Path) -> bool {
    crate::runtime_start::start_refusal_for_test(root, &root.join("actingd.config.json"))
        .is_some_and(|refused| {
            refused
                .causes()
                .iter()
                .any(|link| link.outcome().code().as_str() == "watchdog_installer_unfinished")
        })
}

// Goes red when a hot-only addition cannot be settled: its reply lost and its terminal in the ledger,
// under its own owner, another application paused since or not; its owner gone, under another by what
// that one uses and the file together and never by one of them, its ledger unreadable or not. When, with
// no Runtime, a recorded success is taken back, or anything else said to have taken effect, the apply
// taken or not before its reply was lost. And when the watchdog's reading of these very journals, the
// Lab's `restart` or its `up` passes any other state than they say.
#[test]
fn b12_t12_a_hot_only_addition_whose_reply_or_runtime_is_gone_is_settled() {
    let temp = TempDir::new().expect("tempdir");
    let resume = |host: &FakeHost, root: &Path, id: &str| {
        rescue_line(host, root, "op resume", json!({"op": id}))
    };

    // Its own owner answers and its ledger holds the terminal: checked as an answered one, or put
    // back as a refused one. Nothing is sent again. Another application a person paused since is no
    // part of the addition, nor of its way back, whose end stands over a stop before it was retired.
    for (performed, theirs) in [(true, false), (true, true), (false, false), (false, true)] {
        let (host, root, old, id) = stopped_add(
            temp.path(),
            "unanswered",
            &format!("found-{performed}-{theirs}"),
        );
        let swapped = file_hash(&root);
        *host.runtime.hot_terminal.borrow_mut() = Some(terminal(performed));
        if performed {
            // What the apply left in the Runtime, whose reply alone was lost.
            let journal = journals(&root).pop().expect("the journal").1;
            host.runtime.register(ADDED);
            host.runtime.pause_as(ADDED, "instance.added");
            host.runtime.instance_ids.borrow_mut().insert(
                ADDED.to_owned(),
                journal["inputs"]["instance_add"]["instance_id"]
                    .as_str()
                    .expect("the minted id")
                    .to_owned(),
            );
            *host.runtime.selection.borrow_mut() = Some(swapped.clone());
            host.runtime.hot_selected_at.set(2);
        }
        if theirs {
            host.runtime.pause_as("neutral.b", "neutral.person");
            host.crash_before_retire.set(true);
            let (line, exit) = resume(&host, &root, &id);
            assert_ne!(exit, 0, "{line}");
            assert!(unfinished(&root));
        }
        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, u8::from(!performed), "{line}");
        assert_eq!(line["applied"], performed, "{line}");
        if theirs && performed {
            assert_eq!(line["settled_by"], "answered", "{line}");
        } else {
            assert!(line.get("settled_by").is_none(), "{line}");
        }
        if !performed {
            assert_eq!(
                top_value(&line, "install_refusal"),
                "config_refused_by_target"
            );
            assert!(link_of(&line["outcome"], "instance_change_refused").is_some());
        }
        assert_eq!(file_hash(&root), if performed { swapped } else { old });
        assert!(!unfinished(&root));
        assert_eq!(request_words(&host), ["dry run", "apply"]);
    }

    // No Runtime runs. A recorded success stays, and an undo of it is refused; of any other the file
    // from before goes back, and nothing is said to have taken effect, the apply taken or not.
    for stop in [
        "before the swap",
        "before the send",
        "unanswered",
        "applied unanswered",
        "answered",
    ] {
        for command in ["op resume", "undo"] {
            let label = format!("{stop}, {command}");
            let (host, root, old, id) = stopped_add(temp.path(), stop, command);
            let installed = file_hash(&root);
            let asked = request_words(&host);
            assert_eq!(
                awaits_only_its_answer(&root, &id),
                stop.ends_with("unanswered"),
                "{label}"
            );
            assert_eq!(owes_only_its_end(&root, &id), stop == "answered", "{label}");
            assert_eq!(restart_stands_aside(&root), stop != "answered", "{label}");
            host.runtime.running.set(false);
            let (line, exit) = rescue_line(&host, &root, command, json!({"op": id}));
            if stop == "answered" {
                let (line, exit) = if command == "undo" {
                    assert_ne!(exit, 0, "{label}: {line}");
                    assert!(
                        refusal_of(&line["outcome"], "change_applied").is_some(),
                        "{label}: {line}"
                    );
                    assert!(unfinished(&root), "{label}");
                    assert!(owes_only_its_end(&root, &id), "{label}");
                    resume(&host, &root, &id)
                } else {
                    (line, exit)
                };
                assert_eq!(exit, 0, "{label}: {line}");
                assert_eq!(line["applied"], true, "{label}: {line}");
                assert_eq!(line["settled_by"], "answered", "{label}: {line}");
                assert_eq!(line["runtime_running"], false, "{label}: {line}");
                assert_eq!(line["next"], json!({"up": ["up"]}), "{label}: {line}");
                assert_eq!(line["added"]["alias"], ADDED, "{label}: {line}");
                assert_eq!(file_hash(&root), installed, "{label}");
                assert!(!unfinished(&root), "{label}");
                assert_eq!(request_words(&host), asked, "{label}");
                continue;
            }
            if command == "undo" {
                assert_eq!(exit, 0, "{label}: {line}");
                assert!(line.get("next").is_none(), "{label}: {line}");
            } else {
                assert_eq!(exit, 1, "{label}: {line}");
                assert_eq!(
                    top_value(&line, "install_refusal"),
                    "runtime_not_running",
                    "{label}: {line}"
                );
                let again = line["next"]["instance_add"]
                    .as_array()
                    .expect("the command again");
                assert_eq!(again[..3], [json!("instance"), json!("add"), json!(ADDED)]);
                assert_eq!(again.last(), Some(&json!("--hot-only")), "{label}: {line}");
            }
            assert_eq!(line["applied"], false, "{label}: {line}");
            assert_eq!(line["settled_by"], "returned", "{label}: {line}");
            assert_eq!(line["runtime_running"], false, "{label}: {line}");
            assert!(line["note"].is_string(), "{label}: {line}");
            assert_eq!(file_hash(&root), old, "{label}");
            assert!(!unfinished(&root), "{label}");
            assert_eq!(request_words(&host), asked, "{label}");
        }
    }

    // The Lab's start ends a recorded success first, names it, and starts on its file; it goes on
    // refusing beside one that owes its answer.
    for stop in ["answered", "unanswered"] {
        let (host, root, _, id) = stopped_add(temp.path(), stop, "up");
        let installed = file_hash(&root);
        host.runtime.running.set(false);
        holds_added_at_start(&host);
        let (line, exit) = rescue_line(&host, &root, "up", json!({}));
        if stop == "answered" {
            assert_eq!(exit, 0, "{line}");
            assert_eq!(top_code(&line), "install_command_done", "{line}");
            let settled = &line["settled_operation"];
            assert_eq!(settled["operation_id"], id.as_str(), "{line}");
            assert_eq!(settled["applied"], true, "{line}");
            assert_eq!(settled["settled_by"], "answered", "{line}");
        } else {
            assert_eq!(exit, 1, "{line}");
            assert_eq!(top_value(&line, "install_refusal"), "operation_unfinished");
            assert!(line.get("settled_operation").is_none(), "{line}");
        }
        assert_eq!(host.runtime.running.get(), stop == "answered", "{line}");
        assert_eq!(unfinished(&root), stop != "answered", "{line}");
        assert_eq!(file_hash(&root), installed, "{line}");
    }

    // Another owner started on the candidate, which the watchdog lets it: the addition is in
    // effect, whatever the ledger holds of the request, and when it cannot be read, which the answer
    // and the record say; and a pause a person ended since is theirs.
    for (case, found, lifted) in [
        ("performed", Some(true), false),
        ("refused", Some(false), false),
        ("none", None, true),
        ("unreadable", None, false),
    ] {
        let (host, root, _, id) = stopped_add(temp.path(), "unanswered", case);
        let swapped = file_hash(&root);
        *host.runtime.hot_terminal.borrow_mut() = found.map(terminal);
        host.runtime.hot_terminal_fails.set(case == "unreadable");
        host.runtime.starts_on(&root);
        assert_eq!(
            host.runtime.pause_of(ADDED).as_deref(),
            Some("instance.added")
        );
        if lifted {
            for instance in host.runtime.instances.borrow_mut().iter_mut() {
                instance.pause = None;
            }
        }
        let (line, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
        assert_ne!(exit, 0, "{case}: {line}");
        assert!(
            refusal_of(&line["outcome"], "change_applied").is_some(),
            "{case}: {line}"
        );
        assert!(unfinished(&root), "{case}");

        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, 0, "{case}: {line}");
        assert_eq!(line["applied"], true, "{case}: {line}");
        assert_eq!(line["settled_by"], "in_use", "{case}: {line}");
        assert_eq!(line["added"]["alias"], ADDED, "{case}: {line}");
        assert_eq!(file_hash(&root), swapped, "{case}");
        assert!(!unfinished(&root), "{case}");
        let journal = journals(&root).pop().expect("the journal").1;
        let guard = &step_of(&journal, "guard_instance")["evidence"];
        assert_eq!(guard["settled_by"], "in_use", "{case}: {journal}");
        assert_eq!(guard["ledger"].is_null(), found.is_none(), "{case}");
        for said in [&line, guard] {
            assert_eq!(
                said["lookup_failed"]["code"] == "shutdown_wait_timeout",
                case == "unreadable",
                "{case}: {said}"
            );
        }
        // Over and answered for: its undo is the removal, not the file put back.
        let (line, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
        assert_eq!(exit, 1, "{case}: {line}");
        assert_eq!(top_value(&line, "install_refusal"), "change_applied");
        assert_eq!(request_words(&host), ["dry run", "apply"], "{case}");
    }

    // Another owner on the file from before: the addition is not in effect, and the answer does not say
    // that no Runtime runs.
    let (host, root, old, id) = stopped_add(temp.path(), "before the swap", "later");
    host.runtime.starts_on(&root);
    let (line, exit) = resume(&host, &root, &id);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_value(&line, "install_refusal"), "post_check_failed");
    assert_eq!(line["applied"], false, "{line}");
    assert_eq!(line["settled_by"], "in_use", "{line}");
    assert_eq!(line["runtime_running"], true, "{line}");
    assert_eq!(file_hash(&root), old);
    assert!(!unfinished(&root));

    // The file and the selection of another owner agree, and the application it registers is another.
    let (host, root, _, id) = stopped_add(temp.path(), "unanswered", "another id");
    host.runtime.starts_on(&root);
    host.runtime
        .instance_ids
        .borrow_mut()
        .insert(ADDED.to_owned(), ID_B.to_owned());
    let (line, exit) = resume(&host, &root, &id);
    assert_ne!(exit, 0, "{line}");
    assert!(unfinished(&root));

    // One side alone settles nothing: this owner's selection is the file from before and the
    // candidate is in place.
    let (host, root, old, id) = stopped_add(temp.path(), "unanswered", "apart");
    let swapped = file_hash(&root);
    host.runtime.restart_restored();
    for command in ["op resume", "undo"] {
        let (line, exit) = rescue_line(&host, &root, command, json!({"op": id}));
        assert_ne!(exit, 0, "{line}");
        assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
        assert_eq!(file_hash(&root), swapped);
        assert!(unfinished(&root));
    }
    host.runtime.running.set(false);

    // Stopped in the middle of the return: no start is made beside it any more, and the next run
    // ends it, here under an owner started by hand on the file it put back.
    host.crash_after_undone.set(Some(3));
    let (line, exit) = resume(&host, &root, &id);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(file_hash(&root), old);
    assert!(unfinished(&root));
    assert!(!awaits_only_its_answer(&root, &id));
    host.runtime.starts_on(&root);
    let (line, exit) = resume(&host, &root, &id);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_value(&line, "install_refusal"), "post_check_failed");
    assert_eq!(file_hash(&root), old);
    assert!(!unfinished(&root));

    // Ended and not yet retired when its Runtime went away: its recorded end stands.
    for later in [true, false] {
        let (host, root) = guarded(temp.path(), &format!("retire-{later}"), APPLIES);
        host.crash_before_retire.set(true);
        let (line, exit) = add_only(&host, &root);
        assert_ne!(exit, 0, "{line}");
        let id = line["operation_id"].as_str().expect("the operation");
        let swapped = file_hash(&root);
        assert!(!awaits_only_its_answer(&root, id));
        assert!(!owes_only_its_end(&root, id));
        host.runtime.running.set(false);
        if later {
            host.runtime.starts_on(&root);
        }
        let (line, exit) = resume(&host, &root, id);
        assert_eq!(exit, 0, "{line}");
        assert_eq!(line["applied"], true, "{line}");
        assert_eq!(line["runtime_running"], later, "{line}");
        assert!(line.get("settled_by").is_none(), "{line}");
        assert_eq!(file_hash(&root), swapped);
        assert!(!unfinished(&root));
    }
}

// Goes red when, with no Runtime running, an addition another Runtime was started on since, and was ready,
// is taken back out of the file, or one that only an offline command's epoch, ended half way or not, or a
// start that failed before it was ready follows stays in it. When another change's
// configuration, or the one from before put back by hand beside a recorded success, leaves the operation
// without a command that ends it, so that no start and no release goes past it, or is moved, or is said
// not to hold the addition. When an undo that stopped half way before a Runtime was started keeps the
// operation unfinished for good. And when `op resume` of a recorded success that its own Runtime does
// not bear out names no way out.
#[test]
fn b12_t13_a_hot_only_addition_started_on_since_stays_and_an_overtaken_one_ends() {
    use OwnerRun::{Cut, Died, Failed, Offline, Stopped};
    const LATER: &str = "epoch-later";
    let temp = TempDir::new().expect("tempdir");
    let resume = |host: &FakeHost, root: &Path, id: &str| {
        rescue_line(host, root, "op resume", json!({"op": id}))
    };
    let asked = |host: &FakeHost| host.runtime.owner.borrow().epoch.clone();
    let copy_of = |root: &Path, id: &str| {
        let ms = id
            .strip_prefix("op-")
            .expect("the operation's milliseconds");
        root.join(format!("actingd.config.json.prev-{ms}"))
    };

    for stop in ["before the send", "unanswered", "applied unanswered"] {
        for run in [Stopped, Died] {
            let label = format!("{stop}, {run:?}");
            let (host, root, _, id) = stopped_add(temp.path(), stop, &format!("{run:?}"));
            let installed = file_hash(&root);
            let words = request_words(&host);
            write_owners(&root, &[(asked(&host).as_str(), Died), (LATER, run)]);
            host.runtime.running.set(false);

            let (line, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
            assert_ne!(exit, 0, "{label}: {line}");
            assert!(
                refusal_of(&line["outcome"], "change_applied").is_some(),
                "{label}: {line}"
            );
            assert!(unfinished(&root), "{label}");

            let (line, exit) = resume(&host, &root, &id);
            assert_eq!(exit, 0, "{label}: {line}");
            assert_eq!(line["applied"], true, "{label}: {line}");
            assert_eq!(line["settled_by"], "later_start", "{label}: {line}");
            assert_eq!(line["runtime_running"], false, "{label}: {line}");
            assert_eq!(line["next"], json!({"up": ["up"]}), "{label}: {line}");
            assert!(line["note"].is_string(), "{label}: {line}");
            assert_eq!(line["added"]["alias"], ADDED, "{label}: {line}");
            assert_eq!(file_hash(&root), installed, "{label}");
            assert!(!unfinished(&root), "{label}");
            assert_eq!(request_words(&host), words, "{label}");
        }
    }

    for run in [Offline, Cut, Failed] {
        let (host, root, old, id) =
            stopped_add(temp.path(), "unanswered", &format!("since {run:?}"));
        write_owners(&root, &[(asked(&host).as_str(), Died), (LATER, run)]);
        host.runtime.running.set(false);
        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, 1, "{run:?}: {line}");
        assert_eq!(line["applied"], false, "{run:?}: {line}");
        assert_eq!(line["settled_by"], "returned", "{run:?}: {line}");
        assert!(line.get("lookup_failed").is_none(), "{run:?}: {line}");
        // No start drops the pause of an application its file names: only a removal warns of one.
        assert!(
            link_of(&line["outcome"], "install_caveat_noted").is_none(),
            "{run:?}: {line}"
        );
        assert_eq!(file_hash(&root), old, "{run:?}");
        assert!(!unfinished(&root), "{run:?}");
    }

    // Another change's configuration in place, used by whoever answers or with none running: it stays,
    // and the next start takes it.
    for (case, stop, put_back, later, command) in [
        ("sent, none", "unanswered", false, false, "op resume"),
        ("sent, a later owner", "unanswered", false, true, "undo"),
        ("unsent, none", "before the send", false, false, "undo"),
        ("answered, none", "answered", false, false, "op resume"),
        ("answered, put back", "answered", true, false, "op resume"),
    ] {
        let name = case.replace(',', "");
        let (host, root, old, id) = stopped_add(temp.path(), stop, &name);
        let config = root.join("actingd.config.json");
        if put_back {
            fs::copy(copy_of(&root, &id), &config).expect("put back by hand");
            assert_eq!(file_hash(&root), old, "{case}");
        } else {
            touch(&config);
        }
        let there = file_hash(&root);
        host.runtime.running.set(false);
        if later {
            host.runtime.starts_on(&root);
        }
        let (line, exit) = rescue_line(&host, &root, command, json!({"op": id}));
        assert_eq!(exit, 1, "{case}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            "config_base_changed",
            "{case}: {line}"
        );
        assert_eq!(line["settled_by"], "superseded", "{case}: {line}");
        assert_eq!(line.get("applied"), Some(&Value::Null), "{case}: {line}");
        assert_eq!(line["runtime_running"], later, "{case}: {line}");
        assert!(line["note"].is_string(), "{case}: {line}");
        assert!(line.get("next").is_none(), "{case}: {line}");
        assert_eq!(file_hash(&root), there, "{case}");
        assert!(!unfinished(&root), "{case}");
        if !later && !put_back {
            holds_added_at_start(&host);
            let (line, exit) = rescue_line(&host, &root, "up", json!({}));
            assert_eq!(exit, 0, "{case}: {line}");
            assert!(host.runtime.running.get(), "{case}");
            assert_eq!(file_hash(&root), there, "{case}");
        }
    }

    // The start ends a recorded success so itself; and ended so and not yet retired, nothing of it is
    // left to compare.
    let (host, root, _, id) = stopped_add(temp.path(), "answered", "overtaken retire");
    touch(&root.join("actingd.config.json"));
    host.runtime.running.set(false);
    host.crash_before_retire.set(true);
    assert_ne!(resume(&host, &root, &id).1, 0);
    assert!(unfinished(&root));
    let (line, exit) = resume(&host, &root, &id);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(line["settled_by"], "superseded", "{line}");
    assert!(!unfinished(&root));
    let (host, root, _, id) = stopped_add(temp.path(), "answered", "overtaken start");
    touch(&root.join("actingd.config.json"));
    let there = file_hash(&root);
    host.runtime.running.set(false);
    holds_added_at_start(&host);
    let (line, exit) = rescue_line(&host, &root, "up", json!({}));
    assert_eq!(exit, 0, "{line}");
    let settled = &line["settled_operation"];
    assert_eq!(settled["operation_id"], id.as_str(), "{line}");
    assert_eq!(settled["settled_by"], "superseded", "{line}");
    assert!(settled["applied"].is_null(), "{line}");
    assert_eq!(file_hash(&root), there);
    assert!(!unfinished(&root));

    // An undo that stopped before it moved a file, and a Runtime started by hand on the file still there:
    // `op resume`, while that one answers or once it is gone, ends the addition as in effect.
    for answers in [true, false] {
        let case = format!("undo then answering {answers}");
        let (host, root, _, id) = stopped_add(temp.path(), "unanswered", &case);
        let installed = file_hash(&root);
        let owner = asked(&host);
        let (copy, aside) = (copy_of(&root, &id), root.join("aside"));
        fs::rename(&copy, &aside).expect("the copy from before, away");
        host.runtime.running.set(false);
        let (line, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
        assert_ne!(exit, 0, "{case}: {line}");
        let journal = journals(&root).pop().expect("the journal").1;
        assert!(journal["undo"].is_object(), "{case}: {journal}");
        assert_eq!(file_hash(&root), installed, "{case}");
        fs::rename(&aside, &copy).expect("the copy from before, back");
        if answers {
            host.runtime.starts_on(&root);
        } else {
            write_owners(&root, &[(owner.as_str(), Died), (LATER, Stopped)]);
        }
        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, 0, "{case}: {line}");
        assert_eq!(line["applied"], true, "{case}: {line}");
        assert_eq!(
            line["settled_by"],
            if answers { "in_use" } else { "later_start" },
            "{case}: {line}"
        );
        assert_eq!(file_hash(&root), installed, "{case}");
        let journal = journals(&root).pop().expect("the journal").1;
        assert!(journal["undo"].is_null(), "{case}: {journal}");
        assert!(!unfinished(&root), "{case}");
    }

    // Its own owner answers, and what it uses is not what the recorded success says: the answer names the
    // restart before the resume, and not while the answer is still owed.
    for stop in ["unanswered", "answered"] {
        let (host, root, _, id) = stopped_add(temp.path(), stop, "way out");
        let installed = file_hash(&root);
        let (line, exit) = resume(&host, &root, &id);
        assert_ne!(exit, 0, "{stop}: {line}");
        assert!(unfinished(&root), "{stop}");
        if stop == "unanswered" {
            assert!(line.get("way_out").is_none(), "{line}");
            continue;
        }
        assert_eq!(
            line["way_out"]["steps"],
            json!([["restart"], ["op", "resume", id]]),
            "{line}"
        );
        assert!(line["way_out"]["note"].is_string(), "{line}");
        host.runtime.starts_on(&root);
        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, 0, "{line}");
        assert_eq!(line["settled_by"], "in_use", "{line}");
        assert_eq!(file_hash(&root), installed);
        assert!(!unfinished(&root));
    }
}
