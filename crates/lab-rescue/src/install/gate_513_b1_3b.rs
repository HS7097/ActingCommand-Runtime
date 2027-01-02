// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-3b (the coordinator's work order and rulings 88 to 98 on board #513;
// contracts/install-cli.md, "Removing an instance"): the rescue module's `instance remove` on a fake
// root whose Runtime manifest declares `runtime-client` [12, 21], with a fake Runtime that judges
// `ApplyInstanceChange` from the root's own files (`FakeChange`; the one registered instance the
// file has no entry of is the instance removed). The Runtime runs `neutral.a` and `neutral.b`; the
// tests remove `neutral.a`.
// - `b13b_t1_the_removal_holds_its_target_alone_and_applies`: the dry run, the pause of the target
//   alone with `instance.removing`, the apply of the new file's hash, and nothing else asked; the
//   steps `check_config`, `dry_run`, `pause`, `apply`; the three checks pass; the other instance
//   and the global scope are not paused; the file loses the entry and its row alone; one journal
//   (pause, stage, swap, apply) whose hold is gone with the instance;
// - `b13b_t2_a_dry_run_refused_unsupported_change_is_refused`,
//   `b13b_t3_a_dry_run_refused_not_single_instance_is_refused`,
//   `b13b_t4_a_dry_run_refused_subsystems_changed_is_refused` (ruling 88): refused
//   `config_refused_by_target` with the Runtime's refusal as its cause, the live file as it was,
//   nothing paused or journalled, `next` naming `config replace` of the candidate;
// - `b13b_t5_a_runtime_that_cannot_be_asked_is_refused` (ruling 88): a Runtime that does not know
//   the request alike; one that declares 20 is not asked (`interface_edge`, the edge in `edges`);
//   none running is `runtime_not_running`; each naming `config replace` of the candidate;
// - `b13b_t6_an_apply_refused_not_quiet_puts_the_file_back_and_releases_its_own_pause` (ruling 91):
//   the file put back, the operation's own pause handed back, another instance's pause of another
//   party kept, the refusal its end;
// - `b13b_t7_an_apply_with_no_answer_leaves_the_file_and_the_pause` (ruling 92): the file new, the
//   target still held, the journal unfinished, `next` naming `op resume`;
// - `b13b_t8_op_resume_with_the_new_file_in_use_checks_and_ends`,
//   `b13b_t9_op_resume_with_the_old_file_holds_the_target_and_applies`,
//   `b13b_t10_op_resume_with_no_runtime_ends_by_what_the_journal_holds` (ruling 94);
// - `b13b_t11_undo_before_the_apply_puts_the_file_back_and_releases_the_pause`,
//   `b13b_t12_undo_after_the_apply_is_refused_while_the_runtime_runs`,
//   `b13b_t13_undo_after_the_apply_is_refused_with_no_runtime` (ruling 95; fix round 1, ruling
//   105: the refusal names `op resume` of an unfinished operation, `instance add` of an ended one);
// - `b13b_t14_a_live_file_changed_since_the_candidate_refuses_and_releases_the_pause` (ruling 90);
// - `b13b_t15_an_alias_the_configuration_has_not_is_refused`;
// - `b13b_t16_a_target_paused_by_another_party_keeps_that_pause` (ruling 98): done, no row of the
//   operation left; refused, the other party's pause not released.
// Fix round 1 (the coordinator's rulings 100 to 105):
// - `b13b_t17_an_undo_with_no_runtime_keeps_the_pause_for_release_hold` (ruling 100): the undo with
//   no Runtime puts the file back and keeps the pause step whole; a Runtime started again holds the
//   target, `release-hold` hands it back, and a new removal is not refused;
// - `b13b_t18_a_way_out_is_named_only_for_the_live_file_it_was_composed_from` (ruling 101);
// - `b13b_t19_the_held_pauses_fact_is_read_whole_or_reported_unread` (ruling 102): a row, no row,
//   an empty table, the fact absent, and shapes that do not read;
// - `b13b_t20_a_pause_op_resume_set_again_is_handed_back_by_release_hold` (ruling 103);
// - `b13b_t21_undo_is_refused_once_the_runtime_runs_on_the_new_file` (rulings 104 and 105).
// - `b13b_t22_a_hot_only_removal_whose_reply_or_runtime_is_gone_is_settled` (since 0.12.205).
// The machine is the fake host of `fixture.rs` with its fake Runtime and fake clock: no device, no
// emulator, no sleep; every root is a temporary folder with neutral files.

use super::fixture::{
    BuildSpec, C1, FakeChange, FakeHost, OnceHook, OwnerRun, Skip, code, live_root, run,
    sha256_hex, tree, word, write_json, write_owners,
};
use super::host::RunningImage;
use super::runtime::config_seen;
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use crate::watchdog::install_state::{awaits_only_its_answer, owes_only_its_end};
use actingcommand_contract::{
    FactScalar, FactValue, OriginModule, RuntimeFactRecord, RuntimeFactScope,
};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The initiator the tests run the module as.
const WORD: Initiator = Initiator::LabRescue;
const GAME: &str = "neutral-game";
const SERVER: &str = "neutral-server";
const HOST_ID: &str = "neutral.host";
/// The instance the tests remove, and the other one (PAUSE-EXPIRY fix round 2: `gate_pause_expiry`
/// removes it too; Workflow #513 B1-4: `gate_513_b1_4` changes it, with this file's helpers).
pub(super) const TARGET: &str = "neutral.a";
pub(super) const OTHER: &str = "neutral.b";
pub(super) const ID_A: &str = "instance_0000000000000000000000000000000a";
pub(super) const ID_B: &str = "instance_0000000000000000000000000000000b";
/// The removal's pause reason, and another party's.
const REMOVING: &str = "instance.removing";
pub(super) const PERSON: &str = "neutral.person";
/// The `runtime-client` range of a Runtime that applies a change, and of one before it.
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
pub(super) fn file_hash(root: &Path) -> String {
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    format!("sha256:{}", sha256_hex(&bytes))
}

/// A root whose live build is C1 declaring `runtime-client` `client`, adopted, whose configuration
/// has the emulator instances [`TARGET`] (index 0) and [`OTHER`] (index 1) in both places. The
/// Runtime runs both, knows their ids, reads the root's files for `ApplyInstanceChange` and uses
/// the live file (`config.selection`).
pub(super) fn running(base: &Path, name: &str, host: &FakeHost, client: [u64; 2]) -> PathBuf {
    let mut build = BuildSpec::new(C1);
    for half in [&mut build.runtime, &mut build.tools] {
        half.speaks["runtime-client"] = json!(client);
    }
    let root = live_root(base, name, &build);
    let config_path = root.join("actingd.config.json");
    let mut config: Value =
        serde_json::from_slice(&fs::read(&config_path).expect("the configuration")).expect("JSON");
    config["instances"] = json!([entry(TARGET, ID_A, 0), entry(OTHER, ID_B, 1)]);
    config["policy"] = json!({
        "facts": {
            "ledger_position": 0,
            "fact_snapshot_id": "neutral",
            "facts": [],
            "outcomes": [],
            "tasks": [],
            "instances": [row(TARGET), row(OTHER)],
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
    host.runtime.boot(&[TARGET, OTHER]);
    for (alias, id) in [(TARGET, ID_A), (OTHER, ID_B)] {
        host.runtime
            .instance_ids
            .borrow_mut()
            .insert(alias.to_owned(), id.to_owned());
    }
    *host.runtime.change_root.borrow_mut() = Some(root.clone());
    *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
    root
}

/// The rescue row `name` with `params` on `root`, as [`WORD`]; its one line and exit code.
pub(super) fn rescue_line(host: &FakeHost, root: &Path, name: &str, params: Value) -> (Value, u8) {
    let config = root.join("actingd.config.json");
    let state_root = actingcommand_lab_ops::locate::configured_state_root(&config)
        .expect("the configured state root");
    let location = rescue::location_of(root, &config, &state_root);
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

/// `instance remove` of `alias`.
fn remove_alias(host: &FakeHost, root: &Path, alias: &str) -> (Value, u8) {
    rescue_line(host, root, "instance remove", json!({"alias": alias}))
}

/// `instance remove` of [`TARGET`].
pub(super) fn remove(host: &FakeHost, root: &Path) -> (Value, u8) {
    remove_alias(host, root, TARGET)
}

pub(super) fn top_code(line: &Value) -> &str {
    line["outcome"]["code"].as_str().unwrap_or_default()
}

pub(super) fn top_value<'a>(line: &'a Value, key: &str) -> &'a Value {
    &line["outcome"]["values"][key]
}

/// The outcome of `code` in `outcome` or in a link below it.
pub(super) fn link_of<'a>(outcome: &'a Value, code: &str) -> Option<&'a Value> {
    if outcome["code"] == code {
        return Some(outcome);
    }
    outcome["causes"]
        .as_array()?
        .iter()
        .find_map(|link| link_of(link, code))
}

/// Every journal of the root, by operation id.
pub(super) fn journals(root: &Path) -> Vec<(String, Value)> {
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
pub(super) fn new_journals(root: &Path, before: &[(String, Value)]) -> Vec<(String, Value)> {
    journals(root)
        .into_iter()
        .filter(|(id, _)| !before.iter().any(|(known, _)| known == id))
        .collect()
}

/// The journal `id` of the root as it is now.
pub(super) fn journal_of(root: &Path, id: &str) -> Value {
    journals(root)
        .into_iter()
        .find(|(known, _)| known == id)
        .map(|(_, journal)| journal)
        .unwrap_or_else(|| panic!("the journal {id}"))
}

/// Each step of a journal: its kind and its state, in order.
pub(super) fn step_kinds(journal: &Value) -> Vec<(&str, &str)> {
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
pub(super) fn step_of<'a>(journal: &'a Value, kind: &str) -> &'a Value {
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

/// The words of each request asked, its hash left out.
pub(super) fn request_words(host: &FakeHost) -> Vec<String> {
    calls(host)
        .iter()
        .map(|call| {
            call.rsplit_once(" sha256:")
                .map_or(call.as_str(), |(words, _)| words)
                .to_owned()
        })
        .collect()
}

/// The configuration file's document.
pub(super) fn config_of(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join("actingd.config.json")).expect("the configuration"))
        .expect("JSON")
}

/// `config` without the entry and the row of `alias`.
fn without(config: &Value, alias: &str) -> Value {
    let mut expected = config.clone();
    for (pointer, member) in [
        ("/instances", "alias"),
        ("/policy/facts/instances", "instance_id"),
    ] {
        if let Some(Value::Array(items)) = expected.pointer_mut(pointer) {
            items.retain(|item| item[member] != alias);
        }
    }
    expected
}

/// The names of the steps of an answer, in order.
pub(super) fn step_names(line: &Value) -> Vec<&str> {
    line["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .filter_map(|step| step["step"].as_str())
        .collect()
}

/// The step `name` of an answer.
pub(super) fn step_named<'a>(line: &'a Value, name: &str) -> &'a Value {
    line["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .find(|step| step["step"] == name)
        .unwrap_or_else(|| panic!("a step {name}: {line}"))
}

/// Whether an operation is unfinished on the root.
pub(super) fn unfinished(root: &Path) -> bool {
    root.join("install").join("current.json").exists()
}

/// Whether the fake Runtime registers `alias`.
fn registered(host: &FakeHost, alias: &str) -> bool {
    host.runtime
        .instances
        .borrow()
        .iter()
        .any(|instance| instance.alias == alias)
}

/// Whether any instance the fake Runtime registers shows the removal's pause.
fn any_removing(host: &FakeHost) -> bool {
    host.runtime.instances.borrow().iter().any(|instance| {
        instance
            .pause
            .as_ref()
            .is_some_and(|pause| pause.reason.as_str() == REMOVING)
    })
}

/// Another hand's change of a file: one more line end.
fn touch(path: &Path) {
    let mut bytes = fs::read(path).expect("the file");
    bytes.push(b'\n');
    fs::write(path, bytes).expect("rewrite the file");
}

/// Ruling 88: a refusal before anything is held or swapped, `next` naming `config replace` of the
/// candidate: a file beside the live one, the configuration without [`TARGET`].
fn assert_way_out(line: &Value, root: &Path, old: &Value) {
    let form = line["next"]["config_replace"]
        .as_array()
        .unwrap_or_else(|| panic!("next names config replace: {line}"));
    assert_eq!(form.len(), 3, "{line}");
    assert_eq!(form[..2], [json!("config"), json!("replace")], "{line}");
    let file = PathBuf::from(form[2].as_str().expect("the candidate's path"));
    assert_eq!(
        fs::canonicalize(file.parent().expect("its folder")).expect("the folder"),
        fs::canonicalize(root).expect("the root"),
        "{line}"
    );
    let candidate: Value =
        serde_json::from_slice(&fs::read(&file).expect("the candidate")).expect("its JSON");
    assert_eq!(candidate, without(old, TARGET), "{line}");
}

/// Ruling 88: a dry run refused with `problem` refuses the command and changes nothing.
fn assert_dry_run_refused(problem: &'static str) {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "refused", &host, APPLIES);
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let old = config_of(&root);
    let before = journals(&root);
    host.runtime
        .changes
        .borrow_mut()
        .push_back(FakeChange::Refused(problem));
    let (line, exit) = remove(&host, &root);
    assert_eq!(exit, 1, "{problem}: {line}");
    assert_eq!(top_code(&line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(&line, "operation"),
        "install_instance_remove",
        "{line}"
    );
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    let refused = link_of(&line["outcome"], "instance_change_refused").expect("the refusal");
    assert_eq!(
        refused["values"]["instance_change_problem"], problem,
        "{line}"
    );
    assert_eq!(step_names(&line), ["check_config", "dry_run"], "{line}");
    assert_way_out(&line, &root, &old);
    // The live file, the journals and the Runtime as they were; nothing paused.
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        bytes
    );
    assert!(new_journals(&root, &before).is_empty());
    assert!(!unfinished(&root));
    assert_eq!(request_words(&host), ["dry run"], "{problem}");
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert!(registered(&host, TARGET));
}

fn remove_only(host: &FakeHost, root: &Path) -> (Value, u8) {
    rescue_line(
        host,
        root,
        "instance remove",
        json!({"alias":TARGET,"hot_only":true}),
    )
}

#[test]
fn b13b_t1_the_removal_holds_its_target_alone_and_applies() {
    let temp = TempDir::new().expect("tempdir");
    // #513, 89ff94f5: remove.rs::removed_and_restarted drops the target's
    // override too. Neither a surviving target row nor a peer edit is that delta.
    for case in ["only", "target", "retained", "peer"] {
        let host = FakeHost::new(&temp.path().join(format!("work-overrides-{case}")));
        let root = running(temp.path(), &format!("overrides-{case}"), &host, APPLIES);
        let key = |id: &str| {
            actingcommand_runtime_config::instance_key(
                id,
                actingcommand_runtime_config::STUCK_RECOVERY_COOLDOWN_SECS,
            )
        };
        let target = key(ID_A);
        let peer = key(ID_B);
        let retained = (peer.clone(), "60".to_owned());
        host.runtime
            .instructions
            .borrow_mut()
            .push((target.clone(), "120".to_owned()));
        if case != "only" {
            host.runtime
                .instructions
                .borrow_mut()
                .push(retained.clone());
        }
        host.runtime.hot_overrides_at.set(Some(8));
        if case != "retained" {
            host.runtime.drops_at_apply.borrow_mut().push(target);
        }
        if case == "peer" {
            host.runtime.drops_at_apply.borrow_mut().push(peer.clone());
            host.runtime
                .sets_at_apply
                .borrow_mut()
                .push((peer, "90".to_owned()));
        }
        let (line, exit) = remove_only(&host, &root);
        if matches!(case, "only" | "target") {
            assert_eq!(exit, 0, "{line}");
            if case == "only" {
                assert!(host.runtime.instructions.borrow().is_empty());
            } else {
                assert_eq!(host.runtime.instructions.borrow().as_slice(), [retained]);
            }
            assert_eq!(host.runtime.hot_overrides_at.get(), Some(9));
            assert!(!unfinished(&root));
        } else {
            assert_ne!(exit, 0, "{line}");
            let id = &line["operation_id"];
            assert_ne!(
                rescue_line(&host, &root, "op resume", json!({"op":id})).1,
                0
            );
            assert!(unfinished(&root));
        }
        assert_eq!(
            request_words(&host),
            [
                "dry run".to_owned(),
                format!("pause {TARGET} {REMOVING}"),
                "apply".to_owned()
            ]
        );
    }
    for held in [false, true] {
        let host = FakeHost::new(&temp.path().join(format!("guard-work-{held}")));
        let root = running(temp.path(), &format!("guarded-{held}"), &host, APPLIES);
        let old = config_of(&root);
        host.runtime.pause_as(OTHER, PERSON);
        if held {
            host.runtime.pause_as(TARGET, PERSON);
        }
        let (line, exit) = remove_only(&host, &root);
        assert_eq!(exit, 0, "{line}");
        assert_eq!(line["runtime_restarted"], false);
        assert_eq!(config_of(&root), without(&old, TARGET));
        assert!(!registered(&host, TARGET));
        assert_eq!(host.runtime.pause_of(OTHER).as_deref(), Some(PERSON));
        let mut expected = vec!["dry run".to_owned()];
        if !held {
            expected.push(format!("pause {TARGET} {REMOVING}"));
        }
        expected.push("apply".to_owned());
        assert_eq!(request_words(&host), expected);
        assert!(!unfinished(&root));
    }
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "removed", &host, APPLIES);
    let old = config_of(&root);
    let old_bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let before = journals(&root);

    let (line, exit) = remove(&host, &root);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert_eq!(
        top_value(&line, "operation"),
        "install_instance_remove",
        "{line}"
    );
    assert_eq!(top_value(&line, "alias"), TARGET, "{line}");
    assert_eq!(top_value(&line, "game"), GAME, "{line}");
    assert_eq!(line["runtime_running"], json!(true), "{line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "pause", "apply"],
        "{line}"
    );
    let dry_run = &step_named(&line, "dry_run")["result"];
    assert_eq!(dry_run["kind"], "remove", "{line}");
    assert_eq!(dry_run["instance_alias"], TARGET, "{line}");
    assert_eq!(dry_run["instance_id"], ID_A, "{line}");
    assert_eq!(
        step_named(&line, "pause")["result"]["evidence"]["held"],
        json!([TARGET]),
        "{line}"
    );
    // Ruling 93: the hold went with the instance; nothing to hand back, no way out named.
    assert!(line.get("hold").is_none(), "{line}");
    assert!(line.get("next").is_none(), "{line}");

    // The dry run, the pause of the target alone with its reason, then the apply of the new file's
    // hash; no shutdown, no start, no other pause.
    let new = file_hash(&root);
    assert_eq!(
        calls(&host),
        [
            format!("dry run {new}"),
            format!("pause {TARGET} {REMOVING}"),
            format!("apply {new}"),
        ]
    );
    assert_eq!(*host.runtime.batches.borrow(), [vec![TARGET.to_owned()]]);
    assert_eq!(host.runtime.pause_of(OTHER), None);
    assert!(host.runtime.global_pause.borrow().is_none());
    assert!(!registered(&host, TARGET));
    assert!(registered(&host, OTHER));

    // The file: without the entry and its row, every other member as it was; the replaced file
    // kept byte for byte.
    assert_eq!(config_of(&root), without(&old, TARGET));
    let backup = line["backup"].as_str().expect("the kept file's path");
    assert_eq!(fs::read(backup).expect("the kept file"), old_bytes);

    // One journal: the hold of the target alone, then the files and the apply, each done; no
    // close, no start.
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let journal = &written[0].1;
    assert_eq!(journal["kind"], "config_replace", "{journal}");
    assert_eq!(journal["inputs"]["hold"], REMOVING, "{journal}");
    assert_eq!(
        journal["inputs"]["instance_remove"]["alias"], TARGET,
        "{journal}"
    );
    assert_eq!(
        journal["inputs"]["instance_remove"]["instance_id"], ID_A,
        "{journal}"
    );
    assert_eq!(
        step_kinds(journal),
        [
            ("pause", "done"),
            ("stage_file", "done"),
            ("swap_file", "done"),
            ("apply_change", "done"),
        ],
        "{journal}"
    );
    assert_eq!(
        step_of(journal, "pause")["intent"]["instances"],
        json!([TARGET]),
        "{journal}"
    );
    let applied = step_of(journal, "apply_change");
    assert_eq!(applied["intent"]["remove"], json!(true), "{applied}");
    assert_eq!(
        applied["intent"]["config_sha256"],
        new.as_str(),
        "{applied}"
    );
    // Ruling 93: the three checks: not registered, no pause row, the new file in use.
    let verified = &applied["evidence"]["verified"];
    assert_eq!(verified["failed"], json!([]), "{applied}");
    assert_eq!(verified["registered"], json!(false), "{applied}");
    assert_eq!(verified["pause"], Value::Null, "{applied}");
    assert_eq!(verified["pause_row"], json!(false), "{applied}");
    assert_eq!(verified["selection"], new.as_str(), "{applied}");
    assert!(!unfinished(&root));
}

#[test]
fn b13b_t2_a_dry_run_refused_unsupported_change_is_refused() {
    assert_dry_run_refused("unsupported_change");
}

#[test]
fn b13b_t3_a_dry_run_refused_not_single_instance_is_refused() {
    assert_dry_run_refused("not_single_instance");
}

#[test]
fn b13b_t4_a_dry_run_refused_subsystems_changed_is_refused() {
    assert_dry_run_refused("subsystems_changed");
}

#[test]
fn b13b_t5_a_runtime_that_cannot_be_asked_is_refused() {
    let temp = TempDir::new().expect("tempdir");
    for case in ["offline", "old", "handset", "group", "identity", "denied"] {
        let host = FakeHost::new(&temp.path().join(format!("guard-work-{case}")));
        let client = if case == "old" { BEFORE } else { APPLIES };
        let root = running(temp.path(), &format!("guarded-{case}"), &host, client);
        match case {
            "offline" => host.runtime.running.set(false),
            "handset" | "group" => {
                let mut config = config_of(&root);
                if case == "group" {
                    config["instances"][0]["device_group"] = json!("neutral.group");
                } else {
                    config["instances"][0]["device"] = json!({"kind":"handset","transport":"usb"});
                }
                write_json(&root.join("actingd.config.json"), &config);
                *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
            }
            "identity" => {
                host.runtime
                    .instance_ids
                    .borrow_mut()
                    .insert(TARGET.to_owned(), ID_B.to_owned());
            }
            "denied" => host
                .runtime
                .changes
                .borrow_mut()
                .push_back(FakeChange::Refused("not_single_instance")),
            _ => {}
        }
        let before = (file_hash(&root), journals(&root));
        let (line, exit) = remove_only(&host, &root);
        assert_ne!(exit, 0, "{case}: {line}");
        assert!(line.get("next").is_none());
        assert_eq!((file_hash(&root), journals(&root)), before);
        assert!(request_words(&host).iter().all(|word| word == "dry run"));
    }
    // A Runtime that does not know the request: the client's `runtime_operation_unsupported`.
    let host = FakeHost::new(&temp.path().join("work-unknown"));
    let root = running(temp.path(), "unknown", &host, APPLIES);
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let old = config_of(&root);
    host.runtime
        .changes
        .borrow_mut()
        .push_back(FakeChange::Unsupported);
    let (line, exit) = remove(&host, &root);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    assert!(
        link_of(&line["outcome"], "runtime_operation_unsupported").is_some(),
        "{line}"
    );
    assert_way_out(&line, &root, &old);
    assert_eq!(request_words(&host), ["dry run"]);
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        bytes
    );
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert!(!unfinished(&root));

    // A Runtime whose manifest declares 20 is not asked: the edge.
    let host = FakeHost::new(&temp.path().join("work-before"));
    let root = running(temp.path(), "before", &host, BEFORE);
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let old = config_of(&root);
    let (line, exit) = remove(&host, &root);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "interface_edge",
        "{line}"
    );
    assert_eq!(top_value(&line, "count"), &json!(1), "{line}");
    let edge = &line["edges"][0];
    assert_eq!(edge["interface"], "runtime-client", "{line}");
    assert_eq!(edge["result"], "fail", "{line}");
    assert_eq!(edge["parties"][0]["range"], json!(BEFORE), "{line}");
    assert_way_out(&line, &root, &old);
    assert!(calls(&host).is_empty(), "{:?}", calls(&host));
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        bytes
    );
    assert!(!unfinished(&root));

    // No Runtime running: `runtime_not_running`, the same way out.
    let host = FakeHost::new(&temp.path().join("work-stopped"));
    let root = running(temp.path(), "stopped", &host, APPLIES);
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let old = config_of(&root);
    host.runtime.running.set(false);
    let (line, exit) = remove(&host, &root);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "runtime_not_running",
        "{line}"
    );
    assert_way_out(&line, &root, &old);
    assert!(calls(&host).is_empty(), "{:?}", calls(&host));
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        bytes
    );
    assert!(!unfinished(&root));
}

#[test]
fn b13b_t6_an_apply_refused_not_quiet_puts_the_file_back_and_releases_its_own_pause() {
    let temp = TempDir::new().expect("tempdir");
    // A completed hand-back and a failed reconnect are both true. Preserve
    // the original refusal as well as the actual return and its revision.
    let host = FakeHost::new(&temp.path().join("work-check"));
    let root = running(temp.path(), "guard-return-check", &host, APPLIES);
    let old = file_hash(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Refused("instance_not_quiet"),
    ]);
    host.runtime.selfchecks_at_release.borrow_mut().insert(
        TARGET.to_owned(),
        super::gate_513_b1_4::reconnect(Some("capture_check_failed")),
    );
    let (answer, exit) = remove_only(&host, &root);
    assert_ne!(exit, 0, "{answer}");
    assert_eq!(
        top_value(&answer, "install_refusal"),
        "config_refused_by_target"
    );
    assert!(link_of(&answer["outcome"], "instance_change_refused").is_some());
    assert!(link_of(&answer["outcome"], "capture_check_failed").is_some());
    assert_eq!(answer["failed_checks"], json!(["selfcheck"]));
    let returned = &answer["hand_back"]["reply"]["returned"];
    assert!(returned["revision"].is_u64());
    assert_eq!(
        returned["selfcheck"]["failure_code"],
        "capture_check_failed"
    );
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert_eq!(file_hash(&root), old);
    assert!(!unfinished(&root));
    assert_eq!(request_words(&host).len(), 4);
    for lost in [false, true] {
        let host = FakeHost::new(&temp.path().join(format!("guard-work-{lost}")));
        let root = running(
            temp.path(),
            &format!("guard-refusal-{lost}"),
            &host,
            APPLIES,
        );
        let old = file_hash(&root);
        host.runtime.pause_as(OTHER, REMOVING);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Refused("instance_not_quiet"),
        ]);
        if lost {
            host.runtime
                .unanswered_resume
                .borrow_mut()
                .push(TARGET.to_owned());
        }
        let (line, exit) = remove_only(&host, &root);
        assert_ne!(exit, 0, "{line}");
        assert_eq!(file_hash(&root), old);
        assert_eq!(host.runtime.pause_of(OTHER).as_deref(), Some(REMOVING));
        assert_eq!(unfinished(&root), lost);
        if lost {
            let id = &line["operation_id"];
            for command in ["op resume", "undo", "op resume"] {
                let (answer, exit) = rescue_line(&host, &root, command, json!({"op":id}));
                assert_ne!(exit, 0, "{answer}");
                assert_eq!(answer["hand_back"], line["hand_back"]);
                assert!(link_of(&answer["outcome"], "shutdown_wait_timeout").is_some());
            }
        } else {
            assert!(link_of(&line["outcome"], "instance_change_refused").is_some());
            assert_eq!(host.runtime.pause_of(TARGET), None);
        }
        let calls = request_words(&host);
        assert_eq!(calls.len(), 4, "{calls:?}");
        assert!(calls[3].starts_with(&format!("resume {TARGET}")));
    }
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "not-quiet", &host, APPLIES);
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let before = journals(&root);
    // Another party's pause of the other instance, before the removal.
    host.runtime.pause_as(OTHER, PERSON);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Refused("instance_not_quiet"),
    ]);
    let (line, exit) = remove(&host, &root);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_code(&line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    let refused = link_of(&line["outcome"], "instance_change_refused").expect("the refusal");
    assert_eq!(
        refused["values"]["instance_change_problem"], "instance_not_quiet",
        "{line}"
    );
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "pause", "apply"],
        "{line}"
    );
    // The operation's own pause handed back; nothing else named.
    assert_eq!(line["hold"]["reason"], REMOVING, "{line}");
    assert_eq!(line["hold"]["kept"], json!(false), "{line}");
    assert_eq!(
        line["hold"]["release"]["resumed"],
        json!([TARGET]),
        "{line}"
    );
    assert!(line.get("next").is_none(), "{line}");

    // The file back, the target registered and released, the other party's pause kept.
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        bytes
    );
    assert!(registered(&host, TARGET));
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert_eq!(host.runtime.pause_of(OTHER).as_deref(), Some(PERSON));
    assert_eq!(
        request_words(&host),
        [
            "dry run".to_owned(),
            format!("pause {TARGET} {REMOVING}"),
            "apply".to_owned(),
            format!("resume {TARGET}"),
        ]
    );
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let journal = &written[0].1;
    assert_eq!(
        step_kinds(journal),
        [
            ("pause", "done"),
            ("stage_file", "done"),
            ("swap_file", "undone"),
            ("apply_change", "done"),
        ],
        "{journal}"
    );
    let evidence = &step_of(journal, "apply_change")["evidence"];
    assert_eq!(evidence["put_back"], json!(true), "{journal}");
    assert_eq!(
        evidence["refused"]["values"]["instance_change_problem"], "instance_not_quiet",
        "{journal}"
    );
    assert_eq!(
        journal["result"]["code"], "install_command_refused",
        "{journal}"
    );
    assert!(!unfinished(&root));
}

#[test]
fn b13b_t7_an_apply_with_no_answer_leaves_the_file_and_the_pause() {
    let temp = TempDir::new().expect("tempdir");
    for case in ["pause", "replacement", "apply", "late"] {
        let host = FakeHost::new(&temp.path().join(format!("guard-work-{case}")));
        let root = running(temp.path(), &format!("guard-lost-{case}"), &host, APPLIES);
        let old = file_hash(&root);
        let sent = matches!(case, "apply" | "late");
        host.runtime.lose_pause_answer.set(case == "pause");
        host.runtime.replace_pause.set(case == "replacement");
        if sent {
            host.runtime.changes.borrow_mut().extend([
                FakeChange::Judged(Skip::Nothing),
                FakeChange::Lost {
                    applied: case == "late",
                },
            ]);
        }
        let (line, exit) = remove_only(&host, &root);
        assert_ne!(exit, 0, "{case}: {line}");
        let id = &line["operation_id"];
        let installed = file_hash(&root);
        assert_eq!(installed != old, sent);
        let calls = request_words(&host);
        assert_eq!(calls.len(), if sent { 3 } else { 2 }, "{calls:?}");
        assert!(line["pause"]["request_id"].is_string());
        assert!(line["pause"]["correlation_id"].is_string());
        let log = journal_of(&root, id.as_str().expect("operation id"));
        let guard = step_of(&log, "guard_instance");
        assert_eq!(guard["evidence"]["pause"], line["pause"]);
        assert_eq!(guard["state"], if sent { "done" } else { "started" });
        if sent {
            assert_eq!(step_of(&log, "apply_change")["state"], "started");
            assert_eq!(guard["evidence"]["apply"], line["apply"]);
        }
        // A later pause under the same spelling grants neither release nor a retry.
        if case != "late" {
            host.runtime.pause_as(TARGET, REMOVING);
        }
        for command in ["op resume", "undo", "op resume"] {
            let (answer, exit) = rescue_line(&host, &root, command, json!({"op":id}));
            assert_ne!(exit, 0, "{answer}");
            assert_eq!(answer["next"], json!({"resume":["op","resume",id]}));
            assert_eq!(answer["pause"], line["pause"]);
            assert_eq!(answer["apply"], line["apply"]);
            assert!(unfinished(&root));
            assert_eq!(file_hash(&root), installed);
        }
        assert_eq!(request_words(&host), calls);
    }
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "lost", &host, APPLIES);
    let old = config_of(&root);
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Lost { applied: false },
    ]);
    let (line, exit) = remove(&host, &root);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    assert_eq!(
        line["next"]["resume"],
        json!(["op", "resume", id]),
        "{line}"
    );
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "pause", "apply"],
        "{line}"
    );
    // The file stays the new one, the target stays held, the journal unfinished.
    assert_eq!(config_of(&root), without(&old, TARGET));
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(REMOVING));
    assert!(unfinished(&root));
    assert_eq!(
        step_of(&written[0].1, "apply_change")["state"],
        "started",
        "{written:?}"
    );
    assert!(
        !request_words(&host)
            .iter()
            .any(|call| call.starts_with("resume"))
    );
}

#[test]
fn b13b_t8_op_resume_with_the_new_file_in_use_checks_and_ends() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "resume-new", &host, APPLIES);
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Lost { applied: true },
    ]);
    let (line, exit) = remove(&host, &root);
    assert_ne!(exit, 0, "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    assert!(!registered(&host, TARGET));

    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
    assert_eq!(exit, 0, "{resumed}");
    assert_eq!(top_code(&resumed), "install_command_done", "{resumed}");
    assert!(!unfinished(&root));
    // Nothing sent again: the new file in use, checked.
    let applies = request_words(&host)
        .iter()
        .filter(|call| *call == "apply")
        .count();
    assert_eq!(applies, 1, "{:?}", calls(&host));
    let journal = journal_of(&root, &id);
    let step = step_of(&journal, "apply_change");
    assert_eq!(step["state"], "done", "{journal}");
    assert_eq!(
        step["evidence"]["resumed"][0]["sent"],
        json!(false),
        "{journal}"
    );
    assert_eq!(
        step["evidence"]["verified"]["failed"],
        json!([]),
        "{journal}"
    );
    assert_eq!(resumed["post_check"], step["evidence"], "{resumed}");
    assert!(resumed.get("next").is_none(), "{resumed}");
    assert!(resumed.get("hold").is_none(), "{resumed}");
}

#[test]
fn b13b_t9_op_resume_with_the_old_file_holds_the_target_and_applies() {
    let temp = TempDir::new().expect("tempdir");
    // Still held by the operation's pause: the apply sent again alone; its pause lifted since (a
    // person's resume): held again with the removal's reason first, then the apply.
    for (case, lifted) in [("held", false), ("lifted", true)] {
        let host = FakeHost::new(&temp.path().join(format!("work-{case}")));
        let root = running(temp.path(), &format!("resume-old-{case}"), &host, APPLIES);
        let before = journals(&root);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Lost { applied: false },
        ]);
        let (line, exit) = remove(&host, &root);
        assert_ne!(exit, 0, "{case}: {line}");
        let written = new_journals(&root, &before);
        assert_eq!(written.len(), 1, "{case}: {written:?}");
        let id = written[0].0.clone();
        if lifted {
            for instance in host.runtime.instances.borrow_mut().iter_mut() {
                if instance.alias == TARGET {
                    instance.pause = None;
                }
            }
        }

        let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
        assert_eq!(exit, 0, "{case}: {resumed}");
        assert_eq!(
            top_code(&resumed),
            "install_command_done",
            "{case}: {resumed}"
        );
        assert!(!unfinished(&root), "{case}");
        assert!(!registered(&host, TARGET), "{case}");
        let pause = format!("pause {TARGET} {REMOVING}");
        let mut expected = vec!["dry run".to_owned(), pause.clone(), "apply".to_owned()];
        if lifted {
            expected.push(pause);
        }
        expected.push("apply".to_owned());
        assert_eq!(request_words(&host), expected, "{case}");
        let journal = journal_of(&root, &id);
        let step = step_of(&journal, "apply_change");
        assert_eq!(step["state"], "done", "{case}: {journal}");
        let runs = step["evidence"]["resumed"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if lifted {
            assert_eq!(runs.len(), 2, "{case}: {journal}");
            assert_eq!(runs[0]["repaused"], json!(true), "{case}: {journal}");
            assert_eq!(runs[1]["sent"], json!(true), "{case}: {journal}");
        } else {
            assert_eq!(runs.len(), 1, "{case}: {journal}");
            assert_eq!(runs[0]["sent"], json!(true), "{case}: {journal}");
        }
        assert_eq!(
            step["evidence"]["verified"]["failed"],
            json!([]),
            "{case}: {journal}"
        );
    }
}

#[test]
fn b13b_t10_op_resume_with_no_runtime_ends_by_what_the_journal_holds() {
    let temp = TempDir::new().expect("tempdir");
    // No refusal recorded: the step done unchecked; the next start reads the new file, which holds
    // no such instance; the answer names the start alone.
    let host = FakeHost::new(&temp.path().join("work-unchecked"));
    let root = running(temp.path(), "unchecked", &host, APPLIES);
    let old = config_of(&root);
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Lost { applied: false },
    ]);
    let (line, exit) = remove(&host, &root);
    assert_ne!(exit, 0, "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    host.runtime.running.set(false);
    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
    assert_eq!(exit, 0, "{resumed}");
    assert_eq!(top_code(&resumed), "install_command_done", "{resumed}");
    assert!(!unfinished(&root));
    assert_eq!(config_of(&root), without(&old, TARGET));
    let journal = journal_of(&root, &id);
    let evidence = &step_of(&journal, "apply_change")["evidence"];
    assert_eq!(
        evidence["resumed"],
        json!([{"sent": false, "runtime_running": false}]),
        "{journal}"
    );
    assert!(evidence.get("verified").is_none(), "{journal}");
    assert_eq!(resumed["post_check"], *evidence, "{resumed}");
    assert_eq!(resumed["next"], json!({"up": ["up"]}), "{resumed}");
    assert!(resumed.get("hold").is_none(), "{resumed}");

    // A refusal recorded before the Runtime went away: the file put back and the operation ended
    // with that refusal; the pause cannot be handed back with no Runtime: kept, `release-hold`
    // named.
    let host = FakeHost::new(&temp.path().join("work-refused"));
    let root = running(temp.path(), "refused", &host, APPLIES);
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::RefusedThenGone("instance_not_quiet"),
    ]);
    // An actingd still under the root once the Runtime refused and went away: the stopped rule
    // keeps the file from being put back, and the operation stops there.
    host.processes.borrow_mut().push(RunningImage {
        pid: 7_777,
        path: format!("{}\\runtime\\actingcommand-actingd.exe", root.display()),
        mcp_serve: false,
        parent_pid: None,
    });
    let (line, exit) = remove(&host, &root);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    assert_eq!(
        step_of(&written[0].1, "apply_change")["evidence"]["refused"]["values"]["instance_change_problem"],
        "instance_not_quiet",
        "{written:?}"
    );
    host.processes.borrow_mut().clear();
    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
    assert_eq!(exit, 1, "{resumed}");
    assert_eq!(top_code(&resumed), "install_command_refused", "{resumed}");
    assert_eq!(
        top_value(&resumed, "install_refusal"),
        "config_refused_by_target",
        "{resumed}"
    );
    let refused = link_of(&resumed["outcome"], "instance_change_refused").expect("the refusal");
    assert_eq!(
        refused["values"]["instance_change_problem"], "instance_not_quiet",
        "{resumed}"
    );
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        bytes
    );
    assert_eq!(resumed["hold"]["kept"], json!(true), "{resumed}");
    assert_eq!(
        resumed["next"]["release_hold"],
        json!(["release-hold", REMOVING]),
        "{resumed}"
    );
    assert!(!unfinished(&root));
    let journal = journal_of(&root, &id);
    assert_eq!(
        step_kinds(&journal),
        [
            ("pause", "done"),
            ("stage_file", "done"),
            ("swap_file", "undone"),
            ("apply_change", "done"),
        ],
        "{journal}"
    );
    // The apply never sent again.
    assert_eq!(
        request_words(&host),
        [
            "dry run".to_owned(),
            format!("pause {TARGET} {REMOVING}"),
            "apply".to_owned(),
        ]
    );
}

#[test]
fn b13b_t11_undo_before_the_apply_puts_the_file_back_and_releases_the_pause() {
    let temp = TempDir::new().expect("tempdir");
    // #513, 89ff94f5: a failure opening the write connection, before the
    // callback, has no ids, unlike the lost responses in t7.
    for (step, command) in [
        (super::journal::StepKind::GuardInstance, "op resume"),
        (super::journal::StepKind::ApplyChange, "op resume"),
        (super::journal::StepKind::ApplyChange, "undo"),
    ] {
        let name = format!("not-sent-{step:?}-{command}");
        let host = FakeHost::new(&temp.path().join(format!("work-{name}")));
        let root = running(temp.path(), &name, &host, APPLIES);
        let old = file_hash(&root);
        host.runtime.hot_connection_failure.set(Some(step));
        let (line, exit) = remove_only(&host, &root);
        assert_ne!(exit, 0, "{line}");
        let id = line["operation_id"]
            .as_str()
            .expect("interrupted operation");
        let log = journal_of(&root, id);
        assert_eq!(step_of(&log, "apply_change")["state"], "planned");
        assert!(line.get("apply").is_none());
        let owns = step == super::journal::StepKind::ApplyChange;
        assert_eq!(file_hash(&root) != old, owns);
        if !owns {
            assert_eq!(step_of(&log, "guard_instance")["state"], "planned");
            assert!(line.get("pause").is_none());
        }
        if command == "undo" {
            host.runtime.selfchecks_at_release.borrow_mut().insert(
                TARGET.to_owned(),
                super::gate_513_b1_4::reconnect(Some("capture_check_failed")),
            );
            host.crash_before_retire.set(true);
            let (interrupted, exit) = rescue_line(&host, &root, "undo", json!({"op":id}));
            assert_ne!(exit, 0, "{interrupted}");
            assert!(unfinished(&root));
        }
        let (answer, exit) = rescue_line(&host, &root, "op resume", json!({"op":id}));
        assert_ne!(exit, 0, "{answer}");
        assert_eq!(answer["not_submitted"], true);
        assert!(link_of(&answer["outcome"], "shutdown_wait_timeout").is_some());
        if command == "undo" {
            assert_eq!(top_value(&answer, "install_refusal"), "post_check_failed");
            assert!(link_of(&answer["outcome"], "capture_check_failed").is_some());
        }
        assert_eq!(file_hash(&root), old);
        assert_eq!(host.runtime.pause_of(TARGET), None);
        let mut expected = vec!["dry run".to_owned()];
        if owns {
            expected.extend([
                format!("pause {TARGET} {REMOVING}"),
                format!("resume {TARGET}"),
            ]);
        }
        assert_eq!(request_words(&host), expected);
        assert!(!unfinished(&root));
    }
    for replaced in [false, true] {
        let host = FakeHost::new(&temp.path().join(format!("guard-work-{replaced}")));
        let root = running(
            temp.path(),
            &format!("guard-rollback-{replaced}"),
            &host,
            APPLIES,
        );
        let old = file_hash(&root);
        host.crash_after.set(Some(3));
        let (line, exit) = remove_only(&host, &root);
        assert_ne!(exit, 0, "{line}");
        let id = &line["operation_id"];
        let current = file_hash(&root);
        if replaced {
            host.runtime.pause_as(TARGET, REMOVING);
        }
        let (answer, exit) = rescue_line(&host, &root, "undo", json!({"op":id}));
        if replaced {
            assert_ne!(exit, 0, "{answer}");
            assert_eq!(file_hash(&root), current);
            assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(REMOVING));
            assert_eq!(request_words(&host).len(), 2);
        } else {
            assert_eq!(exit, 0, "{answer}");
            assert_eq!(file_hash(&root), old);
            assert_eq!(host.runtime.pause_of(TARGET), None);
            assert_eq!(
                request_words(&host),
                [
                    "dry run".to_owned(),
                    format!("pause {TARGET} {REMOVING}"),
                    format!("resume {TARGET}")
                ]
            );
        }
    }
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "undo-before", &host, APPLIES);
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let before = journals(&root);
    // Stopped once the swap (step 3) is done: the apply not sent.
    host.crash_after.set(Some(3));
    let (line, exit) = remove(&host, &root);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    assert_eq!(
        step_of(&written[0].1, "apply_change")["state"],
        "planned",
        "{written:?}"
    );
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(REMOVING));

    let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
    assert_eq!(exit, 0, "{undone}");
    assert_eq!(top_code(&undone), "install_command_done", "{undone}");
    assert_eq!(top_value(&undone, "operation"), "install_undo", "{undone}");
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        bytes
    );
    // Ruling 95: the operation's pause handed back once the file is.
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert!(registered(&host, TARGET));
    assert_eq!(undone["hold"]["kept"], json!(false), "{undone}");
    assert_eq!(
        undone["hold"]["release"]["resumed"],
        json!([TARGET]),
        "{undone}"
    );
    assert_eq!(
        request_words(&host),
        [
            "dry run".to_owned(),
            format!("pause {TARGET} {REMOVING}"),
            format!("resume {TARGET}"),
        ]
    );
    assert!(!unfinished(&root));
}

/// Ruling 95: the undo of the removal `id` of `root` refused `change_applied`, with nothing moved.
/// Fix round 1 (ruling 105): naming `op resume` of the operation while it is unfinished, and
/// `instance add` again once it `ended`.
fn assert_undo_refused(host: &FakeHost, root: &Path, id: &str, ended: bool) {
    let halfway = tree(root);
    let (refused, exit) = rescue_line(host, root, "undo", json!({"op": id}));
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
    assert_eq!(top_value(&refused, "alias"), TARGET, "{refused}");
    assert_eq!(top_value(&refused, "install_operation_id"), id, "{refused}");
    if ended {
        assert_eq!(
            refused["next"]["instance_add"],
            json!([
                "instance",
                "add",
                TARGET,
                "--game",
                GAME,
                "--server",
                SERVER,
                "--mumu-index",
                "0",
                "--touch-backend",
                "neutral-touch",
                "--capture-backend",
                "neutral-capture"
            ]),
            "{refused}"
        );
    } else {
        assert_eq!(
            refused["next"]["resume"],
            json!(["op", "resume", id]),
            "{refused}"
        );
        assert!(refused["next"].get("instance_add").is_none(), "{refused}");
    }
    assert_eq!(tree(root), halfway);
}

/// A removal of [`TARGET`] whose apply was sent and got no answer (the operation unfinished), and
/// one that finished, each on a root of its own below `base`; the roots and their operations.
fn sent_removals(base: &Path, host: &FakeHost, other: &FakeHost) -> [(PathBuf, String); 2] {
    let lost = running(base, "undo-lost", host, APPLIES);
    let before = journals(&lost);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Lost { applied: false },
    ]);
    let (line, exit) = remove(host, &lost);
    assert_ne!(exit, 0, "{line}");
    let written = new_journals(&lost, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let lost_id = written[0].0.clone();
    assert!(unfinished(&lost));

    let done = running(base, "undo-done", other, APPLIES);
    let before = journals(&done);
    let (line, exit) = remove(other, &done);
    assert_eq!(exit, 0, "{line}");
    let written = new_journals(&done, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let done_id = written[0].0.clone();
    [(lost, lost_id), (done, done_id)]
}

#[test]
fn b13b_t12_undo_after_the_apply_is_refused_while_the_runtime_runs() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work-lost"));
    let other = FakeHost::new(&temp.path().join("work-done"));
    let [(lost, lost_id), (done, done_id)] = sent_removals(temp.path(), &host, &other);
    assert_undo_refused(&host, &lost, &lost_id, false);
    assert!(unfinished(&lost));
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(REMOVING));
    assert_undo_refused(&other, &done, &done_id, true);
    assert!(!unfinished(&done));
}

#[test]
fn b13b_t13_undo_after_the_apply_is_refused_with_no_runtime() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work-lost"));
    let other = FakeHost::new(&temp.path().join("work-done"));
    let [(lost, lost_id), (done, done_id)] = sent_removals(temp.path(), &host, &other);
    host.runtime.running.set(false);
    other.runtime.running.set(false);
    assert_undo_refused(&host, &lost, &lost_id, false);
    assert!(unfinished(&lost));
    assert_undo_refused(&other, &done, &done_id, true);
    assert!(!unfinished(&done));
}

#[test]
fn b13b_t14_a_live_file_changed_since_the_candidate_refuses_and_releases_the_pause() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "base", &host, APPLIES);
    let config = root.join("actingd.config.json");
    let mut changed = fs::read(&config).expect("the configuration");
    changed.push(b'\n');
    let before = journals(&root);
    // Another hand changes the live file once the candidate is composed (while check-config
    // judges it).
    let hook: OnceHook = {
        let config = config.clone();
        Box::new(move || touch(&config))
    };
    *host.programs.on_check_config.borrow_mut() = Some(hook);
    let (line, exit) = remove(&host, &root);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_code(&line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_base_changed",
        "{line}"
    );
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "pause"],
        "{line}"
    );
    // The pause just set handed back; the file as the other hand left it; nothing swapped.
    assert_eq!(line["hold"]["kept"], json!(false), "{line}");
    assert_eq!(
        line["hold"]["release"]["resumed"],
        json!([TARGET]),
        "{line}"
    );
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert!(registered(&host, TARGET));
    assert_eq!(fs::read(&config).expect("the configuration"), changed);
    assert_eq!(
        request_words(&host),
        [
            "dry run".to_owned(),
            format!("pause {TARGET} {REMOVING}"),
            format!("resume {TARGET}"),
        ]
    );
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(
        step_kinds(&written[0].1),
        [
            ("pause", "started"),
            ("stage_file", "planned"),
            ("swap_file", "planned"),
            ("apply_change", "planned"),
        ],
        "{written:?}"
    );
    assert!(!unfinished(&root));
}

#[test]
fn b13b_t15_an_alias_the_configuration_has_not_is_refused() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "missing", &host, APPLIES);
    let before = tree(&root);
    let (line, exit) = remove_alias(&host, &root, "neutral.missing");
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_code(&line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(&line, "operation"),
        "install_instance_remove",
        "{line}"
    );
    assert_eq!(
        top_value(&line, "install_refusal"),
        "instance_invalid",
        "{line}"
    );
    assert_eq!(top_value(&line, "alias"), "neutral.missing", "{line}");
    // Nothing written, nothing asked.
    assert_eq!(tree(&root), before);
    assert!(calls(&host).is_empty(), "{:?}", calls(&host));
}

#[test]
fn b13b_t16_a_target_paused_by_another_party_keeps_that_pause() {
    let temp = TempDir::new().expect("tempdir");
    // Done: no pause of the operation's own set, none left.
    let host = FakeHost::new(&temp.path().join("work-done"));
    let root = running(temp.path(), "paused-done", &host, APPLIES);
    let before = journals(&root);
    host.runtime.pause_as(TARGET, PERSON);
    let (line, exit) = remove(&host, &root);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert_eq!(request_words(&host), ["dry run", "apply"]);
    assert!(!registered(&host, TARGET));
    assert!(!any_removing(&host));
    assert!(line.get("hold").is_none(), "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(
        step_of(&written[0].1, "pause")["intent"]["instances"],
        json!([]),
        "{written:?}"
    );

    // Refused: the other party's pause stays, nothing resumed.
    let host = FakeHost::new(&temp.path().join("work-refused"));
    let root = running(temp.path(), "paused-refused", &host, APPLIES);
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    host.runtime.pause_as(TARGET, PERSON);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Refused("instance_not_quiet"),
    ]);
    let (line, exit) = remove(&host, &root);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(PERSON));
    assert!(!any_removing(&host));
    assert_eq!(request_words(&host), ["dry run", "apply"]);
    assert_eq!(line["hold"]["release"]["resumed"], json!([]), "{line}");
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        bytes
    );
    assert!(!unfinished(&root));
}

/// Lifts another party's pause of `alias` in the fake Runtime (its owner resumed it).
fn lift(host: &FakeHost, alias: &str) {
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        if instance.alias == alias {
            instance.pause = None;
        }
    }
}

#[test]
fn b13b_t17_an_undo_with_no_runtime_keeps_the_pause_for_release_hold() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "undo-stopped", &host, APPLIES);
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let before = journals(&root);
    // Stopped once the swap (step 3) is done, the apply not sent; then the Runtime stops too.
    host.crash_after.set(Some(3));
    let (line, exit) = remove(&host, &root);
    assert_ne!(exit, 0, "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    host.runtime.running.set(false);

    // Ruling 100: the file back; no Runtime takes the hand-back, so the hold stays and the pause
    // step keeps its record, not undone.
    let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": id.clone()}));
    assert_eq!(exit, 0, "{undone}");
    assert_eq!(top_code(&undone), "install_command_done", "{undone}");
    assert_eq!(top_value(&undone, "operation"), "install_undo", "{undone}");
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        bytes
    );
    assert_eq!(undone["hold"]["reason"], REMOVING, "{undone}");
    assert_eq!(undone["hold"]["kept"], json!(true), "{undone}");
    assert_eq!(
        undone["next"]["release_hold"],
        json!(["release-hold", REMOVING]),
        "{undone}"
    );
    assert!(!unfinished(&root));
    let journal = journal_of(&root, &id);
    let pause = step_of(&journal, "pause");
    assert_eq!(pause["state"], "done", "{journal}");
    assert_eq!(
        pause["evidence"]["drained"][0]["alias"], TARGET,
        "{journal}"
    );
    assert_eq!(
        step_of(&journal, "swap_file")["state"],
        "undone",
        "{journal}"
    );

    // A Runtime started again on the old file holds the target with the removal's reason;
    // `release-hold` of it hands it back as the module's own.
    host.runtime.restart_restored();
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(REMOVING));
    let (released, exit) = rescue_line(&host, &root, "release-hold", json!({"reason": REMOVING}));
    assert_eq!(exit, 0, "{released}");
    assert_eq!(top_code(&released), "install_command_done", "{released}");
    assert_eq!(host.runtime.pause_of(TARGET), None);
    assert!(registered(&host, TARGET));

    // A new removal is not refused `hold_not_owned`.
    let (again, exit) = remove(&host, &root);
    assert_eq!(exit, 0, "{again}");
    assert_eq!(top_code(&again), "install_command_done", "{again}");
    assert!(!registered(&host, TARGET));
}

#[test]
fn b13b_t18_a_way_out_is_named_only_for_the_live_file_it_was_composed_from() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "moved", &host, APPLIES);
    let config = root.join("actingd.config.json");
    let mut changed = fs::read(&config).expect("the configuration");
    changed.push(b'\n');
    let before = journals(&root);
    // Another hand changes the live file once the candidate is composed; the dry run is then
    // refused with a problem the restart path answers.
    let hook: OnceHook = {
        let config = config.clone();
        Box::new(move || touch(&config))
    };
    *host.programs.on_check_config.borrow_mut() = Some(hook);
    host.runtime
        .changes
        .borrow_mut()
        .push_back(FakeChange::Refused("not_single_instance"));
    let (line, exit) = remove(&host, &root);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_code(&line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(&line, "operation"),
        "install_instance_remove",
        "{line}"
    );
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_base_changed",
        "{line}"
    );
    let refused = link_of(&line["outcome"], "instance_change_refused").expect("the refusal");
    assert_eq!(
        refused["values"]["instance_change_problem"], "not_single_instance",
        "{line}"
    );
    // Ruling 101: no way out named; nothing held, swapped or journalled.
    assert!(line.get("next").is_none(), "{line}");
    assert_eq!(step_names(&line), ["check_config", "dry_run"], "{line}");
    assert_eq!(fs::read(&config).expect("the configuration"), changed);
    assert!(new_journals(&root, &before).is_empty());
    assert!(!unfinished(&root));
    assert_eq!(request_words(&host), ["dry run"]);
    assert_eq!(host.runtime.pause_of(TARGET), None);
}

#[test]
fn b13b_t19_the_held_pauses_fact_is_read_whole_or_reported_unread() {
    // A row of the held pauses as the Runtime writes it: its scope, its reason and, for an
    // instance, its alias.
    let row = |scope: &str, alias: Option<&str>| {
        let mut row = BTreeMap::from([
            ("scope".to_owned(), FactScalar::String(scope.to_owned())),
            (
                "pause_reason".to_owned(),
                FactScalar::String(REMOVING.to_owned()),
            ),
        ]);
        if let Some(alias) = alias {
            row.insert(
                "instance_alias".to_owned(),
                FactScalar::String(alias.to_owned()),
            );
        }
        row
    };
    // The fact, its key spelled as the Runtime writes it.
    let record = |value: FactValue| RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key: "host.scheduling_pause".to_owned(),
        value,
        observed_at_unix_ms: 1_800_000_000_000,
        source: OriginModule::Runtime,
        ttl_ms: None,
    };
    let paused = |records: &[RuntimeFactRecord]| {
        config_seen(records)
            .expect("the configuration facts")
            .paused
    };
    // A row of the target, beside the global pause's row.
    assert_eq!(
        paused(&[record(FactValue::RecordList(vec![
            row("global", None),
            row("instance", Some(TARGET)),
        ]))]),
        Some(BTreeSet::from([TARGET.to_owned()]))
    );
    // No row of it: another instance's row, or none at all.
    let other = paused(&[record(FactValue::RecordList(vec![row(
        "instance",
        Some(OTHER),
    )]))]);
    assert_eq!(
        other.as_ref().map(|rows| rows.contains(TARGET)),
        Some(false)
    );
    assert_eq!(
        paused(&[record(FactValue::RecordList(Vec::new()))]),
        Some(BTreeSet::new())
    );
    // The fact absent: not read.
    assert_eq!(paused(&[]), None);
    // Shapes that do not read: no record list, an instance row without its alias, a row of an
    // unknown scope.
    for value in [
        FactValue::String("held".to_owned()),
        FactValue::RecordList(vec![row("instance", None)]),
        FactValue::RecordList(vec![row("device", Some(TARGET))]),
    ] {
        let shown = format!("{value:?}");
        assert_eq!(paused(&[record(value)]), None, "{shown}");
    }
}

#[test]
fn b13b_t20_a_pause_op_resume_set_again_is_handed_back_by_release_hold() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "repaused", &host, APPLIES);
    let bytes = fs::read(root.join("actingd.config.json")).expect("the configuration");
    let before = journals(&root);
    // Another party holds the target, so the hold sets no pause of its own; the apply gets no
    // answer.
    host.runtime.pause_as(TARGET, PERSON);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Lost { applied: false },
        FakeChange::RefusedThenGone("instance_not_quiet"),
    ]);
    let (line, exit) = remove(&host, &root);
    assert_ne!(exit, 0, "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    assert_eq!(
        step_of(&written[0].1, "pause")["intent"]["instances"],
        json!([]),
        "{written:?}"
    );
    // That party lifts its pause; `op resume` holds the target again with the removal's reason,
    // then the apply is refused and the Runtime goes away: the pause cannot be handed back.
    lift(&host, TARGET);
    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
    assert_eq!(exit, 1, "{resumed}");
    assert_eq!(
        top_value(&resumed, "install_refusal"),
        "config_refused_by_target",
        "{resumed}"
    );
    assert_eq!(resumed["hold"]["kept"], json!(true), "{resumed}");
    assert_eq!(
        fs::read(root.join("actingd.config.json")).expect("the configuration"),
        bytes
    );
    let journal = journal_of(&root, &id);
    assert_eq!(
        step_of(&journal, "apply_change")["evidence"]["resumed"][0]["repaused"],
        json!(true),
        "{journal}"
    );

    // Ruling 103: a Runtime started again holds the target with the removal's reason, and
    // `release-hold` of it hands it back as the module's own.
    host.runtime.restart_restored();
    assert_eq!(host.runtime.pause_of(TARGET).as_deref(), Some(REMOVING));
    let (released, exit) = rescue_line(&host, &root, "release-hold", json!({"reason": REMOVING}));
    assert_eq!(exit, 0, "{released}");
    assert_eq!(top_code(&released), "install_command_done", "{released}");
    assert_eq!(
        released["release"]["resumed"],
        json!([TARGET]),
        "{released}"
    );
    assert_eq!(host.runtime.pause_of(TARGET), None);
}

#[test]
fn b13b_t21_undo_is_refused_once_the_runtime_runs_on_the_new_file() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "undo-new", &host, APPLIES);
    let before = journals(&root);
    // Stopped once the swap (step 3) is done, the apply not sent.
    host.crash_after.set(Some(3));
    let (line, exit) = remove(&host, &root);
    assert_ne!(exit, 0, "{line}");
    let written = new_journals(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    // The Runtime started again on the new file: the instance is not registered, the new file is
    // its selection.
    host.runtime.restart_restored();
    host.runtime
        .instances
        .borrow_mut()
        .retain(|instance| instance.alias != TARGET);
    *host.runtime.selection.borrow_mut() = Some(file_hash(&root));

    // Ruling 104: the change took effect: the undo is refused, naming `op resume` (ruling 105).
    let halfway = tree(&root);
    let (refused, exit) = rescue_line(&host, &root, "undo", json!({"op": id.clone()}));
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "change_applied",
        "{refused}"
    );
    assert_eq!(top_value(&refused, "alias"), TARGET, "{refused}");
    assert_eq!(
        refused["next"],
        json!({"resume": ["op", "resume", id.clone()]}),
        "{refused}"
    );
    assert_eq!(tree(&root), halfway);
    assert!(unfinished(&root));

    // `op resume` checks the new file in use and ends.
    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
    assert_eq!(exit, 0, "{resumed}");
    assert_eq!(top_code(&resumed), "install_command_done", "{resumed}");
    assert!(!unfinished(&root));
    assert!(!registered(&host, TARGET));
    let journal = journal_of(&root, &id);
    let step = step_of(&journal, "apply_change");
    assert_eq!(step["state"], "done", "{journal}");
    assert_eq!(
        step["evidence"]["verified"]["failed"],
        json!([]),
        "{journal}"
    );
}

/// The instance remove of [`remove_only`] left unfinished: its operation.
fn left(host: &FakeHost, root: &Path, label: &str) -> String {
    let (line, exit) = remove_only(host, root);
    assert_ne!(exit, 0, "{label}: {line}");
    assert!(unfinished(root), "{label}");
    line["operation_id"]
        .as_str()
        .expect("the operation")
        .to_owned()
}

/// The caveat of a removal that went back after a start that may have dropped the application's pause.
const PAUSE_MAY_BE_DROPPED: &str = "pause_may_be_dropped";

/// That caveat's note in the outcome of `line`, if it has one.
fn pause_warning(line: &Value) -> Option<&Value> {
    link_of(&line["outcome"], "install_caveat_noted")
        .filter(|noted| noted["values"]["install_caveat"] == PAUSE_MAY_BE_DROPPED)
}

// Goes red when a hot-only removal cannot be settled once its reply is lost or its owner is gone, or is
// settled by sending, pausing or releasing anything under an owner it never asked: the pause it set then
// stays, and the answer names the resume that ends it, and none where the pause was another party's. And
// when, once it was sent, the file from before goes back with no Runtime running: the one it was asked of
// may have dropped the application's pause with it, and the next start would bring the application back
// without the pause a person set; so may another that was started on the candidate since. When one never
// sent, or refused, goes back after a start on the candidate that failed before it was ready and does not
// say that this one may have dropped the pause, or says so where there was no such start. And when the
// file from before copied back by hand leaves no command that ends it, or the answer keeps quiet about
// that pause.
#[test]
fn b13b_t22_a_hot_only_removal_whose_reply_or_runtime_is_gone_is_settled() {
    use super::gate_513_b1_2::terminal;
    let temp = TempDir::new().expect("tempdir");
    let resume = |host: &FakeHost, root: &Path, id: &str| {
        rescue_line(host, root, "op resume", json!({"op": id}))
    };
    let fresh = |name: &str| {
        let host = FakeHost::new(&temp.path().join(format!("work-{name}")));
        let root = running(temp.path(), name, &host, APPLIES);
        (host, root)
    };
    let pause = format!("pause {TARGET} {REMOVING}");

    // Its own owner answers and its ledger holds the terminal of the lost reply.
    for performed in [true, false] {
        let (host, root) = fresh(&format!("found-{performed}"));
        let old = file_hash(&root);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Lost { applied: performed },
        ]);
        let id = left(&host, &root, "found");
        let swapped = file_hash(&root);
        *host.runtime.hot_terminal.borrow_mut() = Some(terminal(performed));
        if performed {
            host.runtime.hot_selected_at.set(2);
        }
        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, u8::from(!performed), "{line}");
        assert_eq!(line["applied"], performed, "{line}");
        assert!(line.get("settled_by").is_none(), "{line}");
        assert_eq!(
            file_hash(&root),
            if performed { swapped } else { old },
            "{line}"
        );
        assert_eq!(registered(&host, TARGET), !performed);
        // Refused: its own pause handed back, by the owner that took it.
        assert!(!any_removing(&host));
        let mut asked = vec!["dry run".to_owned(), pause.clone(), "apply".to_owned()];
        if !performed {
            asked.push(format!("resume {TARGET}"));
        }
        assert_eq!(request_words(&host), asked);
        assert!(!unfinished(&root));
    }

    // Its owner gone with the reply and another on the candidate: removed. Nothing is asked of it.
    let lost = |host: &FakeHost, applied: bool| {
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Lost { applied },
        ]);
    };
    for held in [false, true] {
        let (host, root) = fresh(&format!("later-{held}"));
        if held {
            host.runtime.pause_as(TARGET, PERSON);
        }
        lost(&host, false);
        let id = left(&host, &root, "later");
        let asked = request_words(&host);
        host.runtime.starts_on(&root);
        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, 0, "held {held}: {line}");
        assert_eq!(line["applied"], true, "held {held}: {line}");
        assert_eq!(line["settled_by"], "in_use", "held {held}: {line}");
        assert_eq!(line["removed"]["alias"], TARGET, "held {held}: {line}");
        assert!(line.get("next").is_none(), "held {held}: {line}");
        assert!(!registered(&host, TARGET), "held {held}");
        assert!(!unfinished(&root), "held {held}");
        assert_eq!(request_words(&host), asked, "held {held}");
    }

    // No Runtime runs. Before the apply is sent the file from before goes back, and the next start holds
    // the application as before. Once it was sent, taken or not and answered or not, the file without the
    // application stays, and no next start brings the application back: least of all without the pause a
    // person set, which the Runtime dropped with it.
    for held in [false, true] {
        for stop in [
            "before the send",
            "unanswered",
            "applied unanswered",
            "answered",
        ] {
            for command in ["op resume", "undo"] {
                let label = format!("held {held}, {stop}, {command}");
                let (host, root) = fresh(&label.replace([' ', ','], "-"));
                let old = file_hash(&root);
                if held {
                    host.runtime.pause_as(TARGET, PERSON);
                }
                match stop {
                    "before the send" => host.crash_after.set(Some(3)),
                    "answered" => host.runtime.changes.borrow_mut().extend([
                        FakeChange::Judged(Skip::Nothing),
                        FakeChange::Judged(Skip::Registration),
                    ]),
                    _ => lost(&host, stop == "applied unanswered"),
                }
                let id = left(&host, &root, &label);
                let installed = file_hash(&root);
                assert_ne!(installed, old, "{label}");
                let asked = request_words(&host);
                assert_eq!(
                    awaits_only_its_answer(&root, &id),
                    stop.ends_with("unanswered"),
                    "{label}"
                );
                assert_eq!(owes_only_its_end(&root, &id), stop == "answered", "{label}");
                host.runtime.running.set(false);
                let (line, exit) = rescue_line(&host, &root, command, json!({"op": id}));

                if stop == "before the send" {
                    assert_eq!(exit, u8::from(command != "undo"), "{label}: {line}");
                    assert_eq!(line["applied"], false, "{label}: {line}");
                    assert_eq!(line["not_submitted"], true, "{label}: {line}");
                    assert_eq!(line["settled_by"], "returned", "{label}: {line}");
                    assert!(line["note"].is_string(), "{label}: {line}");
                    if command != "undo" {
                        assert_eq!(top_value(&line, "install_refusal"), "runtime_not_running");
                        let mut next = json!({"instance_remove": ["instance", "remove", TARGET, "--hot-only"]});
                        if !held {
                            next["resume"] = json!([["resume", TARGET]]);
                        }
                        assert_eq!(line["next"], next, "{label}: {line}");
                    }
                    assert!(!unfinished(&root), "{label}");
                    assert_eq!(file_hash(&root), old, "{label}");
                    host.runtime.starts_on(&root);
                    assert_eq!(
                        host.runtime.pause_of(TARGET).as_deref(),
                        Some(if held { PERSON } else { REMOVING }),
                        "{label}"
                    );
                    continue;
                }

                let (line, exit) = if command == "undo" {
                    assert_ne!(exit, 0, "{label}: {line}");
                    assert!(line.to_string().contains("change_applied"), "{line}");
                    assert_eq!(line["next"], json!({"resume": ["op", "resume", id]}));
                    assert!(unfinished(&root), "{label}");
                    assert_eq!(file_hash(&root), installed, "{label}");
                    resume(&host, &root, &id)
                } else {
                    (line, exit)
                };
                assert_eq!(exit, 0, "{label}: {line}");
                assert_eq!(line["applied"], true, "{label}: {line}");
                let answered = stop == "answered";
                assert_eq!(
                    line["settled_by"],
                    if answered { "answered" } else { "kept" },
                    "{label}: {line}"
                );
                assert_eq!(line["note"].is_string(), !answered, "{label}: {line}");
                assert_eq!(line["next"], json!({"up": ["up"]}), "{label}: {line}");
                assert_eq!(line["removed"]["alias"], TARGET, "{label}: {line}");
                assert!(!unfinished(&root), "{label}");
                assert_eq!(file_hash(&root), installed, "{label}");
                assert_eq!(request_words(&host), asked, "{label}");
                host.runtime.starts_on(&root);
                assert!(!registered(&host, TARGET), "{label}");
                // Over: the way back is the addition, whether a Runtime runs or not.
                let (line, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
                assert_eq!(exit, 1, "{label}: {line}");
                assert_eq!(top_value(&line, "install_refusal"), "change_applied");
            }
        }
    }

    // Refused, or never sent, but another Runtime started on the candidate and dropped the pause with the
    // application: gone too, asked anything while it ran or not, it leaves a file from before that would
    // bring the application back without it.
    for case in ["refused, asked", "unsent, not asked"] {
        let (host, root) = fresh(&case.replace([' ', ','], "-"));
        host.runtime.pause_as(TARGET, PERSON);
        let refused = case.starts_with("refused");
        if refused {
            lost(&host, false);
        } else {
            host.crash_after.set(Some(3));
        }
        let asked = host.runtime.owner.borrow().epoch.clone();
        let id = left(&host, &root, case);
        let installed = file_hash(&root);
        if refused {
            *host.runtime.hot_terminal.borrow_mut() = Some(terminal(false));
            host.runtime.starts_on(&root);
            let (line, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
            assert_ne!(exit, 0, "{case}: {line}");
        }
        write_owners(
            &root,
            &[
                (asked.as_str(), OwnerRun::Died),
                ("epoch-later", OwnerRun::Died),
            ],
        );
        host.runtime.running.set(false);
        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, 0, "{case}: {line}");
        assert_eq!(line["settled_by"], "later_start", "{case}: {line}");
        assert!(pause_warning(&line).is_none(), "{case}: {line}");
        assert_eq!(file_hash(&root), installed, "{case}");
        assert!(!unfinished(&root), "{case}");
    }

    // The same with no Runtime ready on the candidate since: the file from before goes back. A start that
    // took the state root and failed may have dropped the pause before it did, which the answer and the
    // operation's record say, a return cut off half way or not; nobody else's epoch does.
    for refused in [true, false] {
        for (since, command, cut) in [
            (Some(OwnerRun::Failed), "op resume", false),
            (Some(OwnerRun::Failed), "undo", false),
            (Some(OwnerRun::Failed), "op resume", true),
            (Some(OwnerRun::Offline), "op resume", false),
            (Some(OwnerRun::Cut), "undo", false),
            (None, "op resume", true),
        ] {
            let case = format!("refused {refused}, {since:?}, {command}, cut off {cut}");
            let name = case.replace(|letter: char| !letter.is_ascii_alphanumeric(), "-");
            let (host, root) = fresh(&name);
            let old = file_hash(&root);
            host.runtime.pause_as(TARGET, PERSON);
            if refused {
                lost(&host, false);
            } else {
                host.crash_after.set(Some(3));
            }
            let asked = host.runtime.owner.borrow().epoch.clone();
            let id = left(&host, &root, &case);
            if refused {
                // The refusal is found in the ledger of one that answers on the candidate, and kept.
                *host.runtime.hot_terminal.borrow_mut() = Some(terminal(false));
                host.runtime.starts_on(&root);
                let (line, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
                assert_ne!(exit, 0, "{case}: {line}");
            }
            let mut owners = vec![(asked.as_str(), OwnerRun::Died)];
            owners.extend(since.map(|run| ("epoch-later", run)));
            write_owners(&root, &owners);
            host.runtime.running.set(false);
            if cut {
                host.crash_after_undone.set(Some(3));
                let (line, exit) = rescue_line(&host, &root, command, json!({"op": id}));
                assert_ne!(exit, 0, "{case}: {line}");
                assert!(unfinished(&root), "{case}");
                assert_eq!(file_hash(&root), old, "{case}");
            }
            let (line, exit) = rescue_line(&host, &root, command, json!({"op": id}));
            assert_eq!(exit, u8::from(command != "undo"), "{case}: {line}");
            assert_eq!(line["applied"], false, "{case}: {line}");
            assert_eq!(line["settled_by"], "returned", "{case}: {line}");
            assert_eq!(file_hash(&root), old, "{case}");
            assert!(!unfinished(&root), "{case}");
            let failed = since == Some(OwnerRun::Failed);
            let warned = pause_warning(&line);
            assert_eq!(warned.is_some(), failed, "{case}: {line}");
            if let Some(warned) = warned {
                assert_eq!(warned["values"]["operation"], "install_instance_remove");
                assert_eq!(warned["values"]["names"], json!([TARGET]), "{case}: {line}");
            }
            let (_, journal) = journals(&root)
                .into_iter()
                .find(|(operation, _)| *operation == id)
                .expect("the operation's journal");
            assert_eq!(
                journal["result"].to_string().contains(PAUSE_MAY_BE_DROPPED),
                failed,
                "{case}: {journal}"
            );
        }
    }

    // Sent, and the file from before copied back by hand: that stands, the operation ends, and the answer
    // says that the application's pause may be gone, and names the resume of the one it set itself.
    for held in [false, true] {
        let (host, root) = fresh(&format!("overtaken-{held}"));
        if held {
            host.runtime.pause_as(TARGET, PERSON);
        }
        let config = root.join("actingd.config.json");
        let before = fs::read(&config).expect("the configuration");
        lost(&host, false);
        let id = left(&host, &root, "overtaken");
        fs::write(&config, &before).expect("the file from before, back");
        host.runtime.running.set(false);
        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, 1, "held {held}: {line}");
        assert_eq!(top_value(&line, "install_refusal"), "config_base_changed");
        assert_eq!(line["settled_by"], "superseded", "held {held}: {line}");
        assert!(line["applied"].is_null(), "held {held}: {line}");
        assert!(
            line["note"]
                .as_str()
                .is_some_and(|note| note.contains("the application's pause")),
            "held {held}: {line}"
        );
        let next = (!held).then(|| json!({"resume": [["resume", TARGET]]}));
        assert_eq!(line.get("next"), next.as_ref(), "held {held}: {line}");
        assert_eq!(fs::read(&config).expect("the configuration"), before);
        assert!(!unfinished(&root), "held {held}");
    }

    // Before the apply, the answer of the pause lost; after a refusal, that of its hand-back. Neither
    // could ever be sent again: with their owner gone the operation ends without them.
    for case in ["pause", "hand-back"] {
        let (host, root) = fresh(case);
        let old = file_hash(&root);
        if case == "pause" {
            host.runtime.lose_pause_answer.set(true);
        } else {
            host.runtime.changes.borrow_mut().extend([
                FakeChange::Judged(Skip::Nothing),
                FakeChange::Refused("instance_not_quiet"),
            ]);
            host.runtime
                .unanswered_resume
                .borrow_mut()
                .push(TARGET.to_owned());
        }
        let id = left(&host, &root, case);
        assert!(!awaits_only_its_answer(&root, &id), "{case}");
        assert_ne!(resume(&host, &root, &id).1, 0, "{case}");
        let asked = request_words(&host);
        host.runtime.starts_on(&root);
        let (line, exit) = resume(&host, &root, &id);
        assert_eq!(exit, 1, "{case}: {line}");
        assert_eq!(
            top_value(&line, "install_refusal"),
            if case == "pause" {
                "post_check_failed"
            } else {
                "config_refused_by_target"
            },
            "{case}: {line}"
        );
        assert_eq!(line["settled_by"], "in_use", "{case}: {line}");
        assert_eq!(
            line["next"]["resume"],
            json!([["resume", TARGET]]),
            "{case}: {line}"
        );
        assert_eq!(request_words(&host), asked, "{case}");
        assert_eq!(file_hash(&root), old, "{case}");
        assert!(!unfinished(&root), "{case}");
    }
}
