// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 INST-H (contracts/install-cli.md, "Instances, the first slice", "A handset" and
// "What device drives an instance"; contracts/device-binding.md, "The private binding file"; the
// work order rd-1123/brief-479-inst-handset.md and the coordinator's ruling on it): the rescue
// module's `instance add --handset ios` and `instance device`, on fake roots whose configuration has
// two emulator instances and whose game root declares an Android and an iOS application; the
// install root's `acib` lists one phone; the Runtime is the fixture's fake.
// - `insth_l1_a_handset_is_added_with_its_binding_and_starts_paused`: with a group and `--like`,
//   the file differs from the old one by the new entry and its row alone, the entry's members in
//   their order (device, the group's two members, the two members `--like` copies, nothing else of
//   that entry); check-config is given the binding file's part; the private file binds the handset
//   by the phone's key under the installation's secret; after the start it is paused
//   `instance.added` and the others are handed back; `added` names its device and no backend.
// - `insth_l2_the_handset_form_and_the_emulator_form_do_not_mix`: an emulator parameter beside
//   `handset`, a handset's parameter without it, no `device_key`, another system and a malformed
//   key are each `actingctl_usage_invalid` naming the flag; nothing written, nothing asked.
// - `insth_l3_without_a_group_no_idle_and_an_unknown_like_is_refused`: a handset added while the
//   Runtime is stopped is `{alias, instance_id, application_id, device, start_paused}`, no `idle`
//   and no `device_group`; a `--like` no entry has is `instance_invalid` with `aliases` and `game`.
// - `insth_l4_a_refused_binding_or_check_leaves_the_live_files`: a key no phone has, an `acib` that
//   does not answer and a check-config that refuses each leave the configuration and the private
//   file as they were and open no operation (the parts are kept, as every refused candidate's).
// - `insth_s2_a_handset_without_its_binding_is_refused_though_check_config_passes` (since 0.12.205,
//   when check-config came to note an unbound handset): with the binding file emptied by another hand
//   while check-config judges the candidate (the part the command staged, or the live file that bound
//   the alias already), `instance add` and `instance device` are each `instance_invalid` with the alias
//   and `config_key` `device_binding`; the configuration as it was, no operation, nothing asked.
// - `insth_s2_an_unbound_handset_stops_no_other_instances_command_and_no_start`: with check-config's
//   note of it, a file with an unbound handset goes in (`unbound_handsets` of the step
//   `check_config`), an emulator is added beside it, and `down` and `up` are done. The answers of
//   `config replace` (of an unchanged file too), `config restore` and `up` name it at their top and
//   in the caveat `handsets_unbound`.
// - `insth_s2_deploy_and_rollback_name_an_unbound_handset`: so do a deploy's and a rollback's.
// - `insth_l5_a_device_there_and_back_gives_the_files_bytes_again`: `instance device` to a handset
//   changes the entry alone, binds it, and pauses it `instance.device_changed` with the others
//   handed back; back to an emulator the file is byte for byte the old one, the row taken out.
// - `insth_l6_each_instruction_in_the_way_is_refused_on_its_own` (fix round 2 rewrote it): a
//   `start_emulator` the Runtime holds for the instance is `instance_instruction_conflict` naming
//   it before anything is held; an idle `stop_emulator` and (joining a group) a ladder profile,
//   each with another instance's instruction dropped beside it, are listed by the hold's
//   check-config `--instructions` and refused with each key and code, the hold handed back,
//   nothing closed or changed, the rows in a part of the private folder; an instance added beside
//   another instance's instruction the restore keeps goes through.
// - `insth_l7_instance_device_while_stopped_is_refused`: `runtime_not_running`, nothing written.
// - `insth_l8_a_stop_between_the_two_swaps_leaves_a_handset_unbound`: adding, the configuration
//   is swapped first (a stop between leaves the handset with no row, and `op resume` writes it);
//   making it an emulator again, the binding file first (a stop between leaves the handset entry
//   with its row gone).
// - `insth_l9_a_failed_second_swap_puts_the_first_back`: a binding file that another hand put in
//   place fails the second swap; the configuration is put back byte for byte and its swap is
//   recorded started again; when its kept file is gone too, the answer is `swap_not_reversed`
//   naming it.
// - `insth_l10_an_emulators_answer_is_the_one_of_before`: an emulator's `added`, its check-config
//   step and its journal input have the members of 0.12.116 (and `default_packages` since Workflow
//   #453 P3), with a Runtime and without one.
// Fix round 1 (the coordinator's ruling on the review of the first head):
// - `l4` also: the binding file's part a refused check-config leaves is in the private folder and
//   `leftovers` lists it; a refusal before it was staged leaves none.
// - `l5` now: `changed` names the members taken out and written; a person resumes the instance,
//   and back by `--restore` the file is byte for byte the old one and the instance is paused again
//   (`pause_changed` `set`, `from_hold`).
// - `l9` also: the binding file another hand wrote is `bindings_changed`; with the configuration's
//   copy gone `swap_not_reversed` carries `files` (the copy `missing`, the configuration holding the
//   operation's version); made an emulator again, the binding file swapped first is put back when
//   the configuration's swap fails.
// - `insth_l11_the_explicit_form_writes_its_members_and_restore_needs_its_record`: `--restore`
//   beside a device parameter is `conflicting`, without a recorded change `device_change_unrecorded`;
//   to a handset `start_emulator` and a `stop_emulator` idle go; the explicit emulator form writes
//   its own members alone; with the kept copy moved away `--restore` is
//   `device_change_backup_unusable` naming it and the operation; nothing written by any refusal.
// - `insth_l12_a_group_stopped_between_the_two_swaps_waits_for_resume`: a second member of a group
//   on one phone stopped after the configuration's swap: the watchdog's tick and the Lab's start
//   refuse (`watchdog_installer_unfinished`); `op resume` binds both and nothing refuses for it then.
// - `insth_l13_the_same_phone_again_is_no_change`: `unchanged`, nothing staged, paused or started,
//   no operation.
// - `insth_l14_a_key_listed_under_the_labs_own_variable`: an unset `--key-salt-env` is `unusable`
//   before anything is asked; a set one is `acib`'s key salt, the secret its binding salt, the
//   variable removed from its environment.
// Workflow #479 INST-HA (`--handset android`; the install root's adb lists one Android phone of a
// made-up serial; `l2`'s word of no system is `neutral` now, `android` being one):
// - `instha_a1_an_android_handset_is_added_with_its_binding_running_or_not`: with the Runtime
//   running and stopped, the new entry is the configuration contract's Android handset member by
//   member (`touch_backend`, `capture_backend`, `device {kind handset, transport usb}`, and
//   `start_paused` while stopped), the file otherwise as it was; the private file gains the
//   phone's Android row; `added` names the backends and the device.
// - `instha_a2_each_refusal_of_an_android_handset_writes_nothing`: an iOS phone's key is
//   `device_row_unbindable` `system_mismatch`, a key no device has `device_key_unknown`,
//   `--mumu-index` beside it `conflicting`, a missing backend `required`; nothing live written.
// - `instha_a3_instance_device_makes_an_emulator_an_android_handset`: the entry alone changed,
//   bound to the phone's serial and paused `instance.device_changed`.
// Workflow #437 AG-2 retired `instha_a4_an_android_handset_in_a_device_group_is_refused`: an
// Android handset joins a device group now (`gate_437_ag2`).
// Workflow #513 B0 (`--like` beside the emulator's three parameters; `l2` no longer counts it among
// a handset's parameters):
// - `b0_e1_an_emulator_like_another_takes_its_four_members_running_or_not`: with the Runtime
//   running and stopped, the new entry is the emulator's six members, then the `startup_package`,
//   `recognition_package`, `resource_package` and `start_emulator` of the `--like` entry in that
//   order (not its own order), nothing else of it, then `start_paused` while stopped; the file
//   otherwise as it was; `added` and the journal's input name `like` and `copied`.
// - `b0_e2_each_member_only_when_named_and_without_like_as_before`: without `--like` the file is
//   the old one with the entry of before and its row, byte for byte, and `added` names neither;
//   `--like` an entry that names two of the four, or only `start_emulator` `false`, takes those.
// - `b0_e3_a_like_of_another_server_game_or_device_is_refused`: an alias no entry has, an
//   emulator of another server or game and a handset's entry are each `instance_invalid` with
//   `aliases` and `game`, nothing written; a handset's `--like` of the other server's emulator
//   still takes its `startup_package` alone, its `added` as before.
// The machine is the fake host of `fixture.rs`: no device, no emulator, no sleep; every root is a
// temporary folder with neutral files, and every key is made up.

use super::fixture::{
    BuildSpec, C1, FakeHost, OnceHook, TAG, code, live_root, run, tree, word, write_json,
};
use super::gate_unresolved_emulator::deploy_root;
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const WORD: Initiator = Initiator::LabRescue;
const GAME: &str = "neutral-game";
const SERVER: &str = "neutral-server";
const HOST_ID: &str = "neutral.host";
const PHONE: &str = "neutral.phone";
const ID_A: &str = "instance_0000000000000000000000000000000a";
const ID_B: &str = "instance_0000000000000000000000000000000b";
const ANDROID_APPLICATION: &str = "neutral.application";
const IOS_APPLICATION: &str = "neutral.Application-Phone";
const GROUP: &str = "device.phone";
const CONFIG: &str = "actingd.config.json";

/// A device key: `sha256:` and 64 lowercase hexadecimal digits, `tag` first.
fn key(tag: &str) -> String {
    format!("sha256:{tag}{}", "0".repeat(64 - tag.len()))
}

/// The key `devices` listed the phone by (Workflow #453 P3: `gate_453_p3` adds that phone too).
pub(super) fn listed_key() -> String {
    key("479a")
}

/// The phone's key under the installation's own secret, which the private row holds.
fn binding_key() -> String {
    key("479b")
}

/// An emulator's entry; `neutral.a`'s also names the two members `--like` copies and two it does
/// not.
fn emulator(alias: &str, id: &str, index: u16) -> Value {
    let mut entry = json!({
        "alias": alias,
        "instance_id": id,
        "application_id": ANDROID_APPLICATION,
        "instance_index": index,
        "touch_backend": "neutral-touch",
        "capture_backend": "neutral-capture",
    });
    if alias == "neutral.a" {
        entry["startup_package"] = json!({"package": "packages/neutral-startup.zip"});
        entry["recognition_package"] = json!({"package": "packages/neutral-recognition.zip"});
        entry["display_safe_area"] = json!({"model": "neutral.model"});
        entry["idle"] = json!({"action": "close_app"});
    }
    entry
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

/// The module's encoding of a configuration: pretty JSON with a final line end.
fn encoded(document: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(document).expect("JSON");
    bytes.push(b'\n');
    bytes
}

/// A root whose live build is C1, adopted, its configuration (in the module's encoding) with the
/// emulators `neutral.a` (index 0) and `neutral.b` (index 1) in both places, its standard-pack
/// root binding [`GAME`] on [`SERVER`] with an Android and an iOS application, and the install
/// root's `acib`, which lists the phone.
fn installed(base: &Path, name: &str, host: &FakeHost) -> PathBuf {
    let root = live_root(base, name, &BuildSpec::new(C1));
    let packs = base.join(format!("{name}-packs"));
    let config_path = root.join(CONFIG);
    let mut config: Value =
        serde_json::from_slice(&fs::read(&config_path).expect("the configuration")).expect("JSON");
    config["standard_packs"] = json!({"root": packs});
    config["instances"] = json!([
        emulator("neutral.a", ID_A, 0),
        emulator("neutral.b", ID_B, 1)
    ]);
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
    fs::write(&config_path, encoded(&config)).expect("the configuration");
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
            "servers": {SERVER: {
                "application_id": ANDROID_APPLICATION,
                "system_application_ids": [{"system": "ios", "application_id": IOS_APPLICATION}],
            }},
        }),
    );
    // The install root's `acib`, where the Lab runs it, and the phone it lists.
    fs::write(root.join("tools").join("acib.exe"), b"neutral phone bridge").expect("acib");
    *host.acib_line.borrow_mut() = Some(json!({"devices": [{
        "connection": "usb",
        "device_key": listed_key(),
        "binding_key": binding_key(),
    }]}));
    root
}

/// The root with the Runtime running `neutral.a` and `neutral.b` (#503 INST-DISK: its gate's
/// `instance device` runs on it too; Workflow #453 P3: and `gate_453_p3`).
pub(super) fn running(base: &Path, name: &str, host: &FakeHost) -> PathBuf {
    let root = installed(base, name, host);
    host.runtime.boot(&["neutral.a", "neutral.b"]);
    root
}

/// The state root the configuration of `root` names.
fn state_of(root: &Path) -> PathBuf {
    actingcommand_lab_ops::locate::configured_state_root(&root.join(CONFIG))
        .expect("the configured state root")
}

/// The rescue row `name` with `params` on `root`, as [`WORD`]; its one line and exit code.
pub(super) fn rescue_line(host: &FakeHost, root: &Path, name: &str, params: Value) -> (Value, u8) {
    let config = root.join(CONFIG);
    let location = rescue::location_of(root, &config, &state_of(root));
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

/// `instance add <alias> --handset ios --device-key <the listed key>` of [`GAME`] on [`SERVER`],
/// with the members of `more`.
fn handset_add(alias: &str, more: Value) -> Value {
    let mut params = json!({
        "alias": alias,
        "game": GAME,
        "server": SERVER,
        "handset": "ios",
        "device_key": listed_key(),
    });
    if let Value::Object(more) = more {
        for (name, value) in more {
            params[name.as_str()] = value;
        }
    }
    params
}

/// `instance device neutral.b --handset ios --device-key <the listed key>`, with `more`.
pub(super) fn to_handset(more: Value) -> Value {
    let mut params = json!({
        "alias": "neutral.b",
        "handset": "ios",
        "device_key": listed_key(),
    });
    if let Value::Object(more) = more {
        for (name, value) in more {
            params[name.as_str()] = value;
        }
    }
    params
}

fn top_code(line: &Value) -> &str {
    line["outcome"]["code"].as_str().unwrap_or_default()
}

fn top_value<'a>(line: &'a Value, key: &str) -> &'a Value {
    &line["outcome"]["values"][key]
}

/// The names of the steps of an answer, in order.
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

/// The result of the step `name` of an answer.
fn step_result<'a>(line: &'a Value, name: &str) -> &'a Value {
    line["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["step"] == name))
        .map_or(&Value::Null, |step| &step["result"])
}

/// The names of an object's members, in order.
fn names_of(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .map(|members| members.keys().map(String::as_str).collect())
        .unwrap_or_default()
}

fn config_of(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join(CONFIG)).expect("the configuration")).expect("JSON")
}

/// The member of the list at `pointer` whose `member` is `value`.
fn member_of<'a>(config: &'a Value, pointer: &str, member: &str, value: &str) -> Option<&'a Value> {
    config
        .pointer(pointer)
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find(|item| item[member] == value))
}

/// The files of `dir` but the parts (a refused candidate keeps its part) and the writer lock.
fn live_files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    if !dir.exists() {
        return BTreeMap::new();
    }
    tree(dir)
        .into_iter()
        .filter(|(name, _)| !name.ends_with(".part") && !name.ends_with("writer.lock"))
        .collect()
}

/// The rows of the private binding file of `root`'s state root, the one `.json` file of its
/// private folder; none when there is none.
fn binding_rows(root: &Path) -> Vec<Value> {
    let private = state_of(root).join("private");
    let Ok(entries) = fs::read_dir(&private) else {
        return Vec::new();
    };
    let files = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect::<Vec<_>>();
    match files.as_slice() {
        [] => Vec::new(),
        [file] => {
            let document: Value =
                serde_json::from_slice(&fs::read(file).expect("the private file")).expect("JSON");
            document["bindings"].as_array().cloned().unwrap_or_default()
        }
        more => panic!("one private file: {more:?}"),
    }
}

/// The calls the fake Runtime was asked (pauses, resumes, closes, spawns).
fn calls(host: &FakeHost) -> Vec<String> {
    host.runtime.calls.borrow().clone()
}

/// The newest journal of `root`: its id and its document.
fn newest_journal(root: &Path) -> Option<(String, Value)> {
    let directory = root.join("install").join("operations");
    let mut found = fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".json")?.to_owned();
            id.starts_with("op-").then_some((id, entry.path()))
        })
        .collect::<Vec<_>>();
    found.sort();
    let (id, path) = found.pop()?;
    let journal = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    Some((id, journal))
}

/// The journal of the operation the answer `line` committed its change by: the one its `swap` step
/// names (`operation_id`), its id and its document. With a Runtime running the newest journal of
/// the root is not that one: the hold handed back at the end is journalled as an operation of its
/// own (`release_hold`). An answer whose `swap` step names none (nothing was released then) has
/// the newest journal.
fn change_journal(root: &Path, line: &Value) -> Option<(String, Value)> {
    let Some(id) = step_result(line, "swap")["operation_id"].as_str() else {
        return newest_journal(root);
    };
    let path = root
        .join("install")
        .join("operations")
        .join(format!("{id}.json"));
    let journal = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    Some((id.to_owned(), journal))
}

/// The link of `outcome` (or of its causes, at any depth) whose `install_refusal` is `refusal`.
fn refusal_in<'a>(outcome: &'a Value, refusal: &str) -> Option<&'a Value> {
    if outcome["values"]["install_refusal"] == refusal {
        return Some(outcome);
    }
    outcome["causes"]
        .as_array()?
        .iter()
        .find_map(|link| refusal_in(link, refusal))
}

#[test]
fn insth_l1_a_handset_is_added_with_its_binding_and_starts_paused() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "added", &host);
    host.runtime
        .registers_at_start
        .borrow_mut()
        .push(PHONE.to_owned());
    let old = config_of(&root);

    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        handset_add(PHONE, json!({"device_group": GROUP, "like": "neutral.a"})),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert_eq!(top_value(&line, "operation"), "install_instance_add");
    assert_eq!(
        step_names(&line),
        ["check_config", "swap", "pause_added", "alive", "release"],
        "{line}"
    );

    // The entry: its members in their order, the group's two, the two `--like` copies.
    let config = config_of(&root);
    let entry = member_of(&config, "/instances", "alias", PHONE).expect("the handset's entry");
    let id = entry["instance_id"]
        .as_str()
        .expect("an instance id")
        .to_owned();
    assert_eq!(
        *entry,
        json!({
            "alias": PHONE,
            "instance_id": id,
            "application_id": IOS_APPLICATION,
            "device": {"kind": "handset", "system": "ios"},
            "device_group": GROUP,
            "idle": {"action": "none"},
            "startup_package": {"package": "packages/neutral-startup.zip"},
            "recognition_package": {"package": "packages/neutral-recognition.zip"},
        })
    );
    assert_eq!(
        names_of(entry),
        [
            "alias",
            "instance_id",
            "application_id",
            "device",
            "device_group",
            "idle",
            "startup_package",
            "recognition_package"
        ]
    );
    // The file differs from the old one by the entry and its row alone.
    let mut without = config.clone();
    for pointer in ["/instances", "/policy/facts/instances"] {
        if let Some(Value::Array(items)) = without.pointer_mut(pointer) {
            items.retain(|item| item["alias"] != PHONE && item["instance_id"] != PHONE);
        }
    }
    assert_eq!(without, old);
    assert_eq!(
        member_of(&config, "/policy/facts/instances", "instance_id", PHONE),
        Some(&row(PHONE))
    );

    // check-config judged the candidate with the binding file's part; the private file binds the
    // handset by the phone's key under the installation's secret.
    let part = step_result(&line, "check_config")["device_bindings"]
        .as_str()
        .expect("the binding file's part")
        .to_owned();
    assert!(part.ends_with(".part"), "{part}");
    assert!(
        host.log
            .borrow()
            .iter()
            .any(|ran| ran.contains("check-config")
                && ran.contains(&format!("--device-bindings {part}"))),
        "{:?}",
        host.log.borrow()
    );
    let rows = binding_rows(&root);
    let [bound] = rows.as_slice() else {
        panic!("one row: {rows:?}");
    };
    assert_eq!(bound["alias"], PHONE);
    assert_eq!(bound["system"], "ios");
    assert_eq!(bound["device_key"], binding_key());
    assert_eq!(bound["bound_via"], "cli");
    assert!(
        host.acib_calls
            .borrow()
            .iter()
            .all(|arguments| arguments.first().map(String::as_str) == Some("devices")),
        "{:?}",
        host.acib_calls.borrow()
    );

    // After the start the handset is paused with its own reason; the others are handed back.
    assert_eq!(
        host.runtime.pause_of(PHONE).as_deref(),
        Some("instance.added")
    );
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_eq!(host.runtime.pause_of("neutral.b"), None);

    // `added` names the device, the group and `--like`, and no emulator member.
    assert_eq!(
        names_of(&line["added"]),
        [
            "alias",
            "instance_id",
            "game",
            "server",
            "device",
            "device_group",
            "like",
            "capabilities_from",
            "pause_reason",
            "application_id",
            "application_id_from"
        ],
        "{line}"
    );
    assert_eq!(line["added"]["application_id_from"], "declared");
}

#[test]
fn insth_l2_the_handset_form_and_the_emulator_form_do_not_mix() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = installed(temp.path(), "mixed", &host);
    let before = (tree(&root), live_files(&state_of(&root)));
    let emulator_add = json!({
        "alias": PHONE,
        "game": GAME,
        "server": SERVER,
        "mumu_index": 2,
        "touch_backend": "neutral-touch",
        "capture_backend": "neutral-capture",
    });
    let mut cases = Vec::new();
    for (name, flag) in [
        ("mumu_index", "--mumu-index"),
        ("touch_backend", "--touch-backend"),
        ("capture_backend", "--capture-backend"),
    ] {
        let mut params = handset_add(PHONE, json!({}));
        params[name] = emulator_add[name].clone();
        cases.push(("instance add", params, flag, "conflicting"));
        let mut params = to_handset(json!({}));
        params[name] = emulator_add[name].clone();
        cases.push(("instance device", params, flag, "conflicting"));
    }
    // Workflow #513 B0: `--like` is an emulator's too now (`b0_e1` to `b0_e3`).
    for (name, flag, value) in [
        ("device_key", "--device-key", json!(listed_key())),
        ("device_group", "--device-group", json!(GROUP)),
    ] {
        let mut params = emulator_add.clone();
        params[name] = value;
        cases.push(("instance add", params, flag, "conflicting"));
    }
    let mut params = handset_add(PHONE, json!({}));
    if let Value::Object(members) = &mut params {
        members.remove("device_key");
    }
    cases.push(("instance add", params, "--device-key", "required"));
    // Workflow #479 INST-HA: `android` is a system `--handset` takes now; a word of neither is not.
    cases.push((
        "instance add",
        handset_add(PHONE, json!({"handset": "neutral"})),
        "--handset",
        "not_recognised",
    ));
    cases.push((
        "instance device",
        to_handset(json!({"device_key": "sha256:XYZ"})),
        "--device-key",
        "unusable",
    ));
    for (row, params, flag, problem) in cases {
        let (refused, exit) = rescue_line(&host, &root, row, params);
        assert_eq!(exit, 1, "{row} {flag}: {refused}");
        assert_eq!(
            top_code(&refused),
            "actingctl_usage_invalid",
            "{row} {flag}: {refused}"
        );
        assert_eq!(top_value(&refused, "argument"), flag, "{refused}");
        assert_eq!(
            top_value(&refused, "argument_problem"),
            problem,
            "{refused}"
        );
    }
    assert_eq!((tree(&root), live_files(&state_of(&root))), before);
    assert!(calls(&host).is_empty(), "{:?}", calls(&host));
    assert!(host.acib_calls.borrow().is_empty());
}

#[test]
fn insth_l3_without_a_group_no_idle_and_an_unknown_like_is_refused() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = installed(temp.path(), "plain", &host);

    // An alias no entry has as `--like`: nothing written.
    let before = (live_files(&root), live_files(&state_of(&root)));
    let (refused, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        handset_add(PHONE, json!({"like": "neutral.elsewhere"})),
    );
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_value(&refused, "install_refusal"), "instance_invalid");
    assert_eq!(
        top_value(&refused, "aliases"),
        &json!(["neutral.elsewhere"])
    );
    assert_eq!(top_value(&refused, "game"), GAME);
    assert_eq!((live_files(&root), live_files(&state_of(&root))), before);

    // Without a group, no `device_group` and no `idle`; the Runtime stopped: it starts paused.
    let (line, exit) = rescue_line(&host, &root, "instance add", handset_add(PHONE, json!({})));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["runtime_running"], json!(false), "{line}");
    let config = config_of(&root);
    let entry = member_of(&config, "/instances", "alias", PHONE).expect("the handset's entry");
    assert_eq!(
        names_of(entry),
        [
            "alias",
            "instance_id",
            "application_id",
            "device",
            "start_paused"
        ],
        "{entry}"
    );
    assert_eq!(entry["start_paused"], json!(true));
    assert_eq!(binding_rows(&root).len(), 1);
}

#[test]
fn insth_l4_a_refused_binding_or_check_leaves_the_live_files() {
    let temp = TempDir::new().expect("tempdir");
    let cases: [(&str, Option<Value>, bool, &str); 3] = [
        (
            "unknown-key",
            Some(json!({"devices": [{
                "connection": "usb",
                "device_key": key("cafe"),
                "binding_key": key("beef"),
            }]})),
            false,
            "device_key_unknown",
        ),
        ("no-listing", None, false, "device_ios_list_failed"),
        ("check-refused", None, true, "install_command_refused"),
    ];
    for (name, listing, refuse_check, expected) in cases {
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let root = installed(temp.path(), name, &host);
        if !refuse_check {
            *host.acib_line.borrow_mut() = listing;
        } else {
            host.programs
                .refuse_check_config
                .borrow_mut()
                .push("live".to_owned());
        }
        let config = fs::read(root.join(CONFIG)).expect("the configuration");
        let before = (live_files(&root), live_files(&state_of(&root)));

        let (refused, exit) =
            rescue_line(&host, &root, "instance add", handset_add(PHONE, json!({})));
        assert_ne!(exit, 0, "{name}: {refused}");
        assert_eq!(top_code(&refused), expected, "{name}: {refused}");
        if refuse_check {
            assert_eq!(
                top_value(&refused, "install_refusal"),
                "config_refused_by_target",
                "{name}: {refused}"
            );
        }
        // The configuration and the private file as they were; no operation opened.
        assert_eq!(
            fs::read(root.join(CONFIG)).expect("the configuration"),
            config,
            "{name}"
        );
        assert!(binding_rows(&root).is_empty(), "{name}");
        assert_eq!(
            (live_files(&root), live_files(&state_of(&root))),
            before,
            "{name}: no journal, no current operation"
        );
        // Fix round 1: a part the refused command staged in the private folder is kept and listed
        // by `leftovers`; a refusal before the binding file was staged leaves none there.
        let parts = private_names(&root, ".part");
        let (listed, exit) = rescue_line(&host, &root, "leftovers", json!({}));
        assert_eq!(exit, 0, "{name}: {listed}");
        let rows = listed["leftovers"].as_array().cloned().unwrap_or_default();
        if refuse_check {
            assert_eq!(parts.len(), 1, "{name}: {parts:?}");
            assert!(
                rows.iter().any(|row| row["path"]
                    .as_str()
                    .is_some_and(|path| path.ends_with(&parts[0]))),
                "{name}: {listed}"
            );
        } else {
            assert!(parts.is_empty(), "{name}: {parts:?}");
        }
    }
}

/// Since 0.12.205: another hand rewrites, while the next check-config judges its file, the binding file
/// of `root`'s private folder whose name ends with `suffix` (the live one, or the part a command staged)
/// to one that binds nothing.
fn unbinds_meanwhile(host: &FakeHost, root: &Path, suffix: &'static str) {
    let private = state_of(root).join("private");
    let hook: OnceHook = Box::new(move || {
        for entry in fs::read_dir(&private)
            .expect("the private folder")
            .flatten()
        {
            if entry.file_name().to_string_lossy().ends_with(suffix) {
                write_json(
                    &entry.path(),
                    &json!({"schema": "actingcommand.device-bindings.v1", "bindings": []}),
                );
            }
        }
    });
    *host.programs.on_check_config.borrow_mut() = Some(hook);
}

#[test]
fn insth_s2_a_handset_without_its_binding_is_refused_though_check_config_passes() {
    let temp = TempDir::new().expect("tempdir");
    for (name, command, suffix) in [
        ("part", "instance add", ".part"),
        ("live", "instance add", ".json"),
        ("device", "instance device", ".part"),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let (root, alias, params) = if command == "instance device" {
            let root = running(temp.path(), name, &host);
            (root, "neutral.b", to_handset(json!({})))
        } else {
            let root = installed(temp.path(), name, &host);
            (root, PHONE, handset_add(PHONE, json!({})))
        };
        let config = fs::read(root.join(CONFIG)).expect("the configuration");
        if name == "live" {
            // The live file binds the alias to that phone already, so nothing is staged for it.
            let (line, exit) = rescue_line(&host, &root, command, params.clone());
            assert_eq!(exit, 0, "{line}");
            fs::write(root.join(CONFIG), &config).expect("the configuration without the handset");
            assert_eq!(binding_rows(&root).len(), 1);
        }
        unbinds_meanwhile(&host, &root, suffix);
        let operation = newest_journal(&root).map(|(id, _)| id);
        let asked = calls(&host).len();

        // check-config passes the candidate, as it passes one with an unbound handset; the command
        // refuses its own, and nothing live changed.
        let (refused, exit) = rescue_line(&host, &root, command, params);
        assert!(
            host.programs.on_check_config.borrow().is_none(),
            "{name}: check-config was asked"
        );
        assert_ne!(exit, 0, "{name}: {refused}");
        assert_eq!(
            top_code(&refused),
            "install_command_refused",
            "{name}: {refused}"
        );
        assert_eq!(
            top_value(&refused, "install_refusal"),
            "instance_invalid",
            "{name}: {refused}"
        );
        assert_eq!(top_value(&refused, "alias"), alias, "{name}: {refused}");
        assert_eq!(
            top_value(&refused, "config_key"),
            "device_binding",
            "{name}: {refused}"
        );
        assert_eq!(
            fs::read(root.join(CONFIG)).expect("the configuration"),
            config,
            "{name}"
        );
        assert!(binding_rows(&root).is_empty(), "{name}");
        assert_eq!(
            newest_journal(&root).map(|(id, _)| id),
            operation,
            "{name}: no operation opened"
        );
        assert_eq!(calls(&host).len(), asked, "{name}: {:?}", calls(&host));
    }
}

#[test]
fn insth_s2_an_unbound_handset_stops_no_other_instances_command_and_no_start() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "unbound", &host);
    // check-config passes each file with its note of the handset, as the real one gives it.
    *host.programs.check_config_notes.borrow_mut() = vec![json!({
        "code": "device_binding_missing",
        "category": "error",
        "relation": "note",
        "values": {"alias": PHONE},
    })];

    // A file with a handset nothing binds goes in, and the step names it.
    let mut config = config_of(&root);
    for (pointer, added) in [
        (
            "/instances",
            json!({
                "alias": PHONE,
                "instance_id": "instance_0000000000000000000000000000000c",
                "application_id": IOS_APPLICATION,
                "device": {"kind": "handset", "system": "ios"},
            }),
        ),
        ("/policy/facts/instances", row(PHONE)),
    ] {
        config
            .pointer_mut(pointer)
            .and_then(Value::as_array_mut)
            .expect("the list")
            .push(added);
    }
    let file = temp.path().join("with-the-phone.json");
    write_json(&file, &config);
    host.runtime
        .registers_at_start
        .borrow_mut()
        .push(PHONE.to_owned());
    let (line, exit) = rescue_line(&host, &root, "config replace", json!({"file": word(&file)}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        step_result(&line, "check_config")["unbound_handsets"],
        json!([PHONE]),
        "{line}"
    );
    assert_phone_named(&line);
    assert!(member_of(&config_of(&root), "/instances", "alias", PHONE).is_some());
    assert!(binding_rows(&root).is_empty());

    // The same file again changes nothing and still says so; so does the same configuration in other
    // bytes, put in place by `config restore`.
    let (line, exit) = rescue_line(&host, &root, "config replace", json!({"file": word(&file)}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["unchanged"], json!(true), "{line}");
    assert_phone_named(&line);
    let compact = temp.path().join("the-same-in-other-bytes.json");
    fs::write(&compact, serde_json::to_vec(&config).expect("JSON")).expect("the other bytes");
    let (line, exit) = rescue_line(
        &host,
        &root,
        "config restore",
        json!({"backup": word(&compact)}),
    );
    assert_eq!(exit, 0, "{line}");
    assert!(line.get("unchanged").is_none(), "{line}");
    assert_phone_named(&line);

    // Another instance is added beside it: the command asks for no binding but its own instance's,
    // and an emulator has none.
    host.runtime
        .registers_at_start
        .borrow_mut()
        .push("neutral.c".to_owned());
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        emulator_params("neutral.c", 2, json!({})),
    );
    assert_eq!(exit, 0, "{line}");
    assert!(member_of(&config_of(&root), "/instances", "alias", "neutral.c").is_some());
    assert_eq!(
        step_result(&line, "check_config")["unbound_handsets"],
        json!([PHONE]),
        "{line}"
    );

    // The Runtime stopped, the Lab's start takes the same file and names the handset.
    let (down, exit) = rescue_line(&host, &root, "down", json!({}));
    assert_eq!(exit, 0, "{down}");
    assert!(down.get("unbound_handsets").is_none(), "{down}");
    let (up, exit) = rescue_line(&host, &root, "up", json!({}));
    assert_eq!(exit, 0, "{up}");
    assert_phone_named(&up);
    assert!(host.runtime.running.get());
}

/// `line` names [`PHONE`] alone as a handset without a phone: in its member at the top, and in the
/// caveat that is a note of its own outcome.
fn assert_phone_named(line: &Value) {
    assert_eq!(line["unbound_handsets"], json!([PHONE]), "{line}");
    let caveat = line["outcome"]["causes"]
        .as_array()
        .and_then(|causes| {
            causes
                .iter()
                .find(|cause| cause["values"]["install_caveat"] == "handsets_unbound")
        })
        .unwrap_or_else(|| panic!("the caveat: {line}"));
    assert_eq!(caveat["relation"], "note", "{line}");
    assert_eq!(caveat["values"]["count"], json!(1), "{line}");
    assert_eq!(caveat["values"]["names"], json!([PHONE]), "{line}");
}

#[test]
fn insth_s2_deploy_and_rollback_name_an_unbound_handset() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, release) = deploy_root(temp.path(), &host);
    let mut config = config_of(&root);
    config["instances"] = json!([{
        "alias": PHONE,
        "instance_id": ID_A,
        "application_id": IOS_APPLICATION,
        "device": {"kind": "handset", "system": "ios"},
    }]);
    write_json(&root.join(CONFIG), &config);
    host.runtime.boot(&[PHONE]);

    let deploy = json!({"target": TAG, "dir": word(&release)});
    for (name, params) in [("deploy", deploy), ("rollback", json!({}))] {
        let (line, exit) = rescue_line(&host, &root, name, params);
        assert_eq!(exit, 0, "{name}: {line}");
        assert_eq!(top_code(&line), "install_command_done", "{name}: {line}");
        assert_phone_named(&line);
    }
    assert!(host.runtime.running.get());
}

/// Fix round 1: the names in the private folder of `root`'s state root that end with `suffix`.
fn private_names(root: &Path, suffix: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(state_of(root).join("private")) else {
        return Vec::new();
    };
    let mut names = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(suffix))
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[test]
fn insth_l5_a_device_there_and_back_gives_the_files_bytes_again() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "there-and-back", &host);
    let old_bytes = fs::read(root.join(CONFIG)).expect("the configuration");
    let old = config_of(&root);

    let (line, exit) = rescue_line(&host, &root, "instance device", to_handset(json!({})));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_value(&line, "operation"), "install_instance_device");
    assert_eq!(
        step_names(&line),
        ["check_config", "swap", "pause_changed", "alive", "release"],
        "{line}"
    );
    // The entry alone changed: no index, no backend, its device, the iOS application, in place.
    let config = config_of(&root);
    let entry = member_of(&config, "/instances", "alias", "neutral.b").expect("the entry");
    assert_eq!(
        *entry,
        json!({
            "alias": "neutral.b",
            "instance_id": ID_B,
            "application_id": IOS_APPLICATION,
            "device": {"kind": "handset", "system": "ios"},
        })
    );
    let mut put_back = config.clone();
    if let Some(Value::Array(items)) = put_back.pointer_mut("/instances") {
        items[1] = emulator("neutral.b", ID_B, 1);
    }
    assert_eq!(put_back, old);
    let rows = binding_rows(&root);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["alias"], "neutral.b");
    assert_eq!(rows[0]["device_key"], binding_key());
    // Paused with its own reason, the hold's pause of it handed over; the other handed back.
    assert_eq!(
        host.runtime.pause_of("neutral.b").as_deref(),
        Some("instance.device_changed")
    );
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_eq!(
        step_result(&line, "pause_changed")["from_hold"],
        json!(true)
    );
    assert_eq!(line["changed"]["to"], "handset", "{line}");
    // Fix round 1: the members taken out and written, by name only.
    assert_eq!(
        line["changed"]["removed"],
        json!(["instance_index", "touch_backend", "capture_backend"]),
        "{line}"
    );
    assert_eq!(
        line["changed"]["written"],
        json!(["application_id", "device"]),
        "{line}"
    );
    let (there, _) = change_journal(&root, &line).expect("the journal of the change");

    // Fix round 1: a person resumes it; back to an emulator by `--restore`: the file's bytes of
    // before, its row taken out, and the instance paused again by the change, its hold's pause
    // handed over.
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        if instance.alias == "neutral.b" {
            instance.pause = None;
        }
    }
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        json!({"alias": "neutral.b", "restore": true}),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        old_bytes
    );
    assert!(binding_rows(&root).is_empty());
    assert_eq!(line["changed"]["to"], "emulator", "{line}");
    assert_eq!(line["changed"]["restored_from"], json!(there), "{line}");
    assert_eq!(line["changed"]["removed"], json!(["device"]), "{line}");
    assert_eq!(
        line["changed"]["written"],
        json!([
            "application_id",
            "instance_index",
            "touch_backend",
            "capture_backend"
        ]),
        "{line}"
    );
    assert_eq!(
        host.runtime.pause_of("neutral.b").as_deref(),
        Some("instance.device_changed")
    );
    assert_eq!(step_result(&line, "pause_changed")["set"], json!(true));
    assert_eq!(
        step_result(&line, "pause_changed")["from_hold"],
        json!(true)
    );
}

/// Fix round 1: the files of the private folder of `root`'s state root that hold the instructions
/// handed to check-config, by name.
fn instruction_parts(root: &Path) -> Vec<String> {
    private_names(root, ".part")
        .into_iter()
        .filter(|name| name.starts_with("instructions."))
        .collect()
}

#[test]
fn insth_l6_each_instruction_in_the_way_is_refused_on_its_own() {
    let temp = TempDir::new().expect("tempdir");

    // A `start_emulator` instruction, which check-config cannot judge offline (which instances a
    // start binds by discovery only a start knows): refused by its key before anything is held.
    let host = FakeHost::new(&temp.path().join("start-work"));
    let root = running(temp.path(), "start", &host);
    let held = format!("instance.{ID_B}.start_emulator");
    *host.runtime.instructions.borrow_mut() = vec![(held.clone(), "false".to_owned())];
    let before = (tree(&root), live_files(&state_of(&root)));
    let (refused, exit) = rescue_line(&host, &root, "instance device", to_handset(json!({})));
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "instance_instruction_conflict",
        "{refused}"
    );
    assert_eq!(top_value(&refused, "config_key"), &json!(held), "{refused}");
    assert_eq!((tree(&root), live_files(&state_of(&root))), before);
    assert!(calls(&host).is_empty(), "{:?}", calls(&host));

    // Fix round 1: every other instruction is judged in the hold by the start's own restore over
    // the candidate (check-config's `--instructions`). An idle `stop_emulator` the handset cannot
    // carry, and a ladder profile a group's member may not climb, each with the other instance's
    // instruction its failure drops beside it: refused with each key and its code, never a value;
    // the hold handed back, nothing closed, the live files as they were.
    let cases = [
        (
            "stop-emulator",
            format!("instance.{ID_B}.idle.action"),
            "\"stop_emulator\"",
            json!({}),
        ),
        (
            "ladder",
            "recovery_ladder.profiles".to_owned(),
            "{\"neutral-profile\":{\"rungs\":[{\"action\":\"emulator_restart\"}]}}",
            json!({"device_group": GROUP}),
        ),
    ];
    for (name, key, value, more) in cases {
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let root = running(temp.path(), name, &host);
        let other = format!("instance.{ID_A}.scheduling.day_boundary.quiet");
        *host.runtime.instructions.borrow_mut() = vec![
            (key.clone(), value.to_owned()),
            (other.clone(), "true".to_owned()),
        ];
        for dropped in [&key, &other] {
            host.programs
                .instruction_drops
                .borrow_mut()
                .insert(dropped.clone(), "config_override_dropped".to_owned());
        }
        let config = fs::read(root.join(CONFIG)).expect("the configuration");
        let rows = binding_rows(&root);

        let (refused, exit) = rescue_line(&host, &root, "instance device", to_handset(more));
        assert_ne!(exit, 0, "{name}: {refused}");
        let conflict = refusal_in(&refused["outcome"], "instance_instruction_conflict")
            .unwrap_or_else(|| panic!("{name}: instance_instruction_conflict: {refused}"))
            .clone();
        assert_eq!(
            conflict["values"]["alias"], "neutral.b",
            "{name}: {conflict}"
        );
        assert_eq!(conflict["values"]["count"], json!(2), "{name}: {conflict}");
        let mut listed = conflict["causes"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter(|link| link["code"] == "config_override_dropped")
            .map(|link| {
                link["values"]["config_key"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect::<Vec<_>>();
        listed.sort();
        let mut expected = vec![key.clone(), other.clone()];
        expected.sort();
        assert_eq!(listed, expected, "{name}: {conflict}");
        assert!(!refused.to_string().contains(value), "{name}: {refused}");
        // Nothing changed: the live files as they were; paused and handed back, never closed.
        assert_eq!(
            fs::read(root.join(CONFIG)).expect("the configuration"),
            config,
            "{name}"
        );
        assert_eq!(binding_rows(&root), rows, "{name}");
        let asked = calls(&host);
        assert!(
            asked.iter().any(|call| call.starts_with("pause neutral.b")),
            "{name}: {asked:?}"
        );
        assert!(
            !asked
                .iter()
                .any(|call| call == "shutdown" || call.starts_with("spawn")),
            "{name}: {asked:?}"
        );
        assert_eq!(host.runtime.pause_of("neutral.a"), None, "{name}");
        assert_eq!(host.runtime.pause_of("neutral.b"), None, "{name}");
        assert!(host.runtime.global_pause.borrow().is_none(), "{name}");
        // The rows went to check-config whole, in a part of the private folder alone.
        let parts = instruction_parts(&root);
        assert_eq!(parts.len(), 1, "{name}: {parts:?}");
        let handed = host.programs.instruction_files.borrow();
        let (file, content) = handed.last().expect("check-config read the instructions");
        assert!(file.ends_with(&parts[0]), "{name}: {file}");
        assert_eq!(content["rows"].as_array().map(Vec::len), Some(2), "{name}");
    }

    // An instance added beside another instance's instruction that the restore keeps: the same
    // check runs and lets the change through.
    let host = FakeHost::new(&temp.path().join("kept-work"));
    let root = running(temp.path(), "kept", &host);
    host.runtime
        .registers_at_start
        .borrow_mut()
        .push(PHONE.to_owned());
    let other = format!("instance.{ID_A}.scheduling.day_boundary.quiet");
    *host.runtime.instructions.borrow_mut() = vec![(other.clone(), "true".to_owned())];
    let (line, exit) = rescue_line(&host, &root, "instance add", handset_add(PHONE, json!({})));
    assert_eq!(exit, 0, "{line}");
    let handed = host.programs.instruction_files.borrow();
    let (_, content) = handed.last().expect("check-config read the instructions");
    assert_eq!(
        content["rows"][0]["config_key"]["value"],
        json!(other),
        "{content}"
    );
    assert_eq!(
        host.runtime.pause_of(PHONE).as_deref(),
        Some("instance.added")
    );
}

#[test]
fn insth_l7_instance_device_while_stopped_is_refused() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = installed(temp.path(), "stopped", &host);
    let before = (tree(&root), live_files(&state_of(&root)));

    let (refused, exit) = rescue_line(&host, &root, "instance device", to_handset(json!({})));
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_value(&refused, "operation"), "install_instance_device");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "runtime_not_running",
        "{refused}"
    );
    assert_eq!((tree(&root), live_files(&state_of(&root))), before);
    assert!(host.acib_calls.borrow().is_empty());
}

#[test]
fn insth_l8_a_stop_between_the_two_swaps_leaves_a_handset_unbound() {
    let temp = TempDir::new().expect("tempdir");

    // Added while the Runtime is stopped: stage, stage, the configuration's swap, then the binding
    // file's. A stop after the third step leaves the handset with no row.
    let host = FakeHost::new(&temp.path().join("add-work"));
    let root = installed(temp.path(), "add", &host);
    host.crash_after.set(Some(3));
    let (stopped, exit) = rescue_line(&host, &root, "instance add", handset_add(PHONE, json!({})));
    assert_ne!(exit, 0, "{stopped}");
    assert_eq!(
        top_code(&stopped),
        "install_operation_interrupted",
        "{stopped}"
    );
    assert!(member_of(&config_of(&root), "/instances", "alias", PHONE).is_some());
    assert!(
        binding_rows(&root).is_empty(),
        "the handset is not bound yet"
    );
    let (id, _) = newest_journal(&root).expect("the journal");
    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
    assert_eq!(exit, 0, "{resumed}");
    assert_eq!(
        binding_rows(&root).len(),
        1,
        "op resume swaps the binding file in"
    );

    // Made an emulator again (the Runtime running): pause, close, stage, stage, the binding file's
    // swap, then the configuration's. A stop after the fifth step leaves the handset entry and no
    // row of it.
    let host = FakeHost::new(&temp.path().join("back-work"));
    let root = running(temp.path(), "back", &host);
    let (line, exit) = rescue_line(&host, &root, "instance device", to_handset(json!({})));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(binding_rows(&root).len(), 1);
    host.crash_after.set(Some(5));
    let (stopped, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        json!({
            "alias": "neutral.b",
            "mumu_index": 1,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
        }),
    );
    assert_ne!(exit, 0, "{stopped}");
    assert_eq!(
        top_code(&stopped),
        "install_operation_interrupted",
        "{stopped}"
    );
    let entry = member_of(&config_of(&root), "/instances", "alias", "neutral.b")
        .expect("the entry")
        .clone();
    assert_eq!(entry["device"]["system"], "ios", "{entry}");
    assert!(binding_rows(&root).is_empty(), "its row is gone first");
}

#[test]
fn insth_l9_a_failed_second_swap_puts_the_first_back() {
    let temp = TempDir::new().expect("tempdir");
    for (name, keep_gone) in [("put-back", false), ("kept-gone", true)] {
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let root = installed(temp.path(), name, &host);
        let old = fs::read(root.join(CONFIG)).expect("the configuration");
        // After the configuration's swap (the third step), another hand writes the binding file,
        // so the fourth step finds a file where it adds one; with `keep_gone`, the configuration's
        // kept file is gone too.
        let watched = root.clone();
        *host.on_step.borrow_mut() = Some(Box::new(move |n| {
            if n != 3 {
                return;
            }
            let (_, journal) = newest_journal(&watched).expect("the journal");
            let steps = journal["steps"].as_array().cloned().unwrap_or_default();
            let swap_of = |config: bool| {
                steps
                    .iter()
                    .find(|step| {
                        step["kind"] == "swap_file" && (step["target"] == CONFIG) == config
                    })
                    .cloned()
                    .expect("the swap step")
            };
            let bindings = swap_of(false);
            fs::write(
                bindings["intent"]["dst"].as_str().expect("the file"),
                b"another hand's file",
            )
            .expect("write the binding file");
            if keep_gone {
                let kept = watched.join(swap_of(true)["intent"]["old"].as_str().expect("kept"));
                fs::rename(&kept, kept.with_extension("elsewhere")).expect("move the kept file");
            }
        }));

        let (stopped, exit) =
            rescue_line(&host, &root, "instance add", handset_add(PHONE, json!({})));
        assert_ne!(exit, 0, "{name}: {stopped}");
        assert_eq!(
            top_code(&stopped),
            "install_operation_interrupted",
            "{name}: {stopped}"
        );
        let (_, journal) = newest_journal(&root).expect("the journal");
        // Fix round 1: the binding file another hand wrote is `bindings_changed`, never replaced.
        assert!(
            refusal_in(&stopped["outcome"], "bindings_changed").is_some(),
            "{name}: {stopped}"
        );
        if keep_gone {
            let refused = refusal_in(&stopped["outcome"], "swap_not_reversed")
                .unwrap_or_else(|| panic!("{name}: swap_not_reversed: {stopped}"));
            // Fix round 1: each file now against its version of before, and each copy.
            let files = refused["values"]["files"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let state_of_path = |matches: &dyn Fn(&str) -> bool| {
                files
                    .iter()
                    .find(|record| record["path"].as_str().is_some_and(matches))
                    .map(|record| record["state"].clone())
            };
            // The configuration's copy is gone; the configuration holds the operation's version.
            assert_eq!(
                state_of_path(&|path: &str| path.contains(".prev-")),
                Some(json!("missing")),
                "{refused}"
            );
            assert_eq!(
                state_of_path(&|path: &str| path.ends_with(CONFIG)),
                Some(json!("sha256_mismatch")),
                "{refused}"
            );
            // Nothing was moved: the configuration the first swap put in place is still there.
            assert!(
                member_of(&config_of(&root), "/instances", "alias", PHONE).is_some(),
                "{name}"
            );
        } else {
            assert!(
                refusal_in(&stopped["outcome"], "swap_not_reversed").is_none(),
                "{name}: {stopped}"
            );
            assert_eq!(
                fs::read(root.join(CONFIG)).expect("the configuration"),
                old,
                "{name}: the configuration is put back"
            );
            assert_eq!(journal["steps"][2]["state"], "started", "{journal}");
            assert_eq!(journal["steps"][2]["evidence"]["put_back"], json!(true));
            assert!(
                member_of(&config_of(&root), "/instances", "alias", PHONE).is_none(),
                "{name}"
            );
        }
        assert!(
            journal["finished_at_unix_ms"].is_null(),
            "{name}: unfinished"
        );
    }

    // Fix round 1, the other direction: made an emulator again (the Runtime running), the binding
    // file is swapped first (the fifth step, after the pause, the close and the two stages); a file
    // another hand left where the configuration's swap keeps its copy fails the sixth, and the
    // binding file is put back with its row.
    let host = FakeHost::new(&temp.path().join("unbind-work"));
    let root = running(temp.path(), "unbind", &host);
    let (line, exit) = rescue_line(&host, &root, "instance device", to_handset(json!({})));
    assert_eq!(exit, 0, "{line}");
    let handset_config = fs::read(root.join(CONFIG)).expect("the configuration");
    let rows = binding_rows(&root);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let watched = root.clone();
    *host.on_step.borrow_mut() = Some(Box::new(move |n| {
        if n != 5 {
            return;
        }
        let (_, journal) = newest_journal(&watched).expect("the journal");
        let config_swap = journal["steps"]
            .as_array()
            .and_then(|steps| {
                steps
                    .iter()
                    .find(|step| step["kind"] == "swap_file" && step["target"] == CONFIG)
            })
            .cloned()
            .expect("the configuration's swap");
        let kept = watched.join(config_swap["intent"]["old"].as_str().expect("its copy"));
        fs::write(kept, b"another hand's file").expect("write where the copy goes");
    }));
    let (stopped, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        json!({
            "alias": "neutral.b",
            "mumu_index": 1,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
        }),
    );
    host.on_step.replace(None);
    assert_ne!(exit, 0, "{stopped}");
    assert_eq!(
        top_code(&stopped),
        "install_operation_interrupted",
        "{stopped}"
    );
    assert!(
        refusal_in(&stopped["outcome"], "swap_not_reversed").is_none(),
        "{stopped}"
    );
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        handset_config,
        "the configuration was never swapped"
    );
    assert_eq!(binding_rows(&root), rows, "the binding file is put back");
    let (_, journal) = newest_journal(&root).expect("the journal");
    let binding_swap = journal["steps"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .find(|step| step["kind"] == "swap_file" && step["target"] != CONFIG)
        })
        .cloned()
        .expect("the binding file's swap");
    assert_eq!(binding_swap["n"], json!(5), "{journal}");
    assert_eq!(binding_swap["state"], "started", "{journal}");
    assert_eq!(binding_swap["evidence"]["put_back"], json!(true));
}

#[test]
fn insth_l10_an_emulators_answer_is_the_one_of_before() {
    let temp = TempDir::new().expect("tempdir");
    let emulator_add = json!({
        "alias": "neutral.c",
        "game": GAME,
        "server": SERVER,
        "mumu_index": 2,
        "touch_backend": "neutral-touch",
        "capture_backend": "neutral-capture",
    });
    let added = [
        "alias",
        "instance_id",
        "game",
        "server",
        "instance_index",
        "touch_backend",
        "capture_backend",
        // Workflow #453 P3: `null` twice here, the fixture's bundle declaring neither package.
        "default_packages",
        "capabilities_from",
        "pause_reason",
        "application_id",
        "application_id_from",
    ];
    for running_runtime in [true, false] {
        let name = if running_runtime {
            "running"
        } else {
            "stopped"
        };
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let root = if running_runtime {
            let root = running(temp.path(), name, &host);
            host.runtime
                .registers_at_start
                .borrow_mut()
                .push("neutral.c".to_owned());
            root
        } else {
            installed(temp.path(), name, &host)
        };
        let (line, exit) = rescue_line(&host, &root, "instance add", emulator_add.clone());
        assert_eq!(exit, 0, "{name}: {line}");
        let mut expected = added.to_vec();
        if !running_runtime {
            expected.push("start_paused");
        }
        assert_eq!(names_of(&line["added"]), expected, "{name}: {line}");
        assert_eq!(
            names_of(step_result(&line, "check_config")),
            ["file", "sha256"],
            "{name}: {line}"
        );
        let (_, journal) = change_journal(&root, &line).expect("the journal");
        assert_eq!(
            names_of(&journal["inputs"]["instance_add"]),
            expected,
            "{name}: {journal}"
        );
        assert!(journal["inputs"].get("instance_device").is_none());
        assert_eq!(
            journal["steps"].as_array().map(|steps| steps
                .iter()
                .filter(|step| step["kind"] == "swap_file")
                .count()),
            Some(1),
            "{name}: one swap"
        );
        assert!(binding_rows(&root).is_empty(), "{name}");
        assert!(host.acib_calls.borrow().is_empty(), "{name}");
    }
}

#[test]
fn insth_l11_the_explicit_form_writes_its_members_and_restore_needs_its_record() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = installed(temp.path(), "explicit", &host);
    // `neutral.b` is an emulator the Runtime starts and stops when idle: both an emulator's alone.
    let mut config = config_of(&root);
    if let Some(Value::Array(items)) = config.pointer_mut("/instances") {
        items[1]["start_emulator"] = json!(true);
        items[1]["idle"] = json!({"action": "stop_emulator"});
    }
    fs::write(root.join(CONFIG), encoded(&config)).expect("the configuration");
    host.runtime.boot(&["neutral.a", "neutral.b"]);

    // `--restore` beside a device parameter is `conflicting`; with no operation that made it a
    // handset, `device_change_unrecorded`; nothing written either way.
    let before = (tree(&root), live_files(&state_of(&root)));
    let (refused, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        json!({"alias": "neutral.b", "restore": true, "mumu_index": 1}),
    );
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_value(&refused, "argument"), "--mumu-index", "{refused}");
    assert_eq!(
        top_value(&refused, "argument_problem"),
        "conflicting",
        "{refused}"
    );
    let (refused, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        json!({"alias": "neutral.b", "restore": true}),
    );
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "device_change_unrecorded",
        "{refused}"
    );
    assert_eq!(top_value(&refused, "alias"), "neutral.b", "{refused}");
    assert_eq!((tree(&root), live_files(&state_of(&root))), before);
    assert!(calls(&host).is_empty(), "{:?}", calls(&host));

    // To a handset: `start_emulator` and the `stop_emulator` idle go with the emulator's members.
    let (line, exit) = rescue_line(&host, &root, "instance device", to_handset(json!({})));
    assert_eq!(exit, 0, "{line}");
    let entry = member_of(&config_of(&root), "/instances", "alias", "neutral.b")
        .expect("the entry")
        .clone();
    assert_eq!(
        names_of(&entry),
        ["alias", "instance_id", "application_id", "device"],
        "{entry}"
    );
    assert_eq!(
        line["changed"]["removed"],
        json!([
            "instance_index",
            "touch_backend",
            "capture_backend",
            "start_emulator",
            "idle"
        ]),
        "{line}"
    );
    let (there, journal) = change_journal(&root, &line).expect("the journal of the change");
    let kept = journal["steps"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .find(|step| step["kind"] == "swap_file" && step["target"] == CONFIG)
        })
        .and_then(|step| step["intent"]["old"].as_str())
        .map(|old| root.join(old))
        .expect("the copy the change kept");

    // The explicit emulator form writes the index, the two backends and the application id alone.
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        json!({
            "alias": "neutral.b",
            "mumu_index": 1,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
        }),
    );
    assert_eq!(exit, 0, "{line}");
    let entry = member_of(&config_of(&root), "/instances", "alias", "neutral.b")
        .expect("the entry")
        .clone();
    assert_eq!(
        names_of(&entry),
        [
            "alias",
            "instance_id",
            "application_id",
            "instance_index",
            "touch_backend",
            "capture_backend"
        ],
        "{entry}"
    );

    // The copy the change to a handset kept moved away: `device_change_backup_unusable` naming it
    // and the operation; nothing written.
    let moved = kept.with_extension("elsewhere");
    fs::rename(&kept, &moved).expect("move the kept copy");
    let before = (tree(&root), live_files(&state_of(&root)));
    let (refused, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        json!({"alias": "neutral.b", "restore": true}),
    );
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "device_change_backup_unusable",
        "{refused}"
    );
    assert_eq!(
        top_value(&refused, "install_operation_id"),
        &json!(there),
        "{refused}"
    );
    assert!(
        top_value(&refused, "path")
            .as_str()
            .is_some_and(|path| path.contains(".prev-")),
        "{refused}"
    );
    assert_eq!((tree(&root), live_files(&state_of(&root))), before);
}

/// Fix round 1: a machine for the watchdog's tick (as `gate_inst1_update`'s), booted a day before
/// it: nothing runs under the root, and nothing may be started.
struct TickMachine;

/// The tick's clock.
const TICK_T0: u64 = 1_800_000_000_000;
const HOUR_MS: u64 = 3_600_000;

impl crate::watchdog::start::TickSeams for TickMachine {
    fn now_unix_ms(&self) -> u64 {
        TICK_T0
    }

    fn monotonic(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }

    fn pause(&self, _interval: std::time::Duration) {}

    fn host_probe(
        &self,
        _root_plain: &Path,
    ) -> Result<crate::watchdog::observe::HostProbe, actingcommand_contract::outcome::Outcome> {
        Ok(crate::watchdog::observe::HostProbe {
            processes: Vec::new(),
            boot_unix_ms: Some(TICK_T0 - 24 * HOUR_MS),
        })
    }

    fn spawn(
        &self,
        _target: &crate::watchdog::start::Target<'_>,
        _entry: &Path,
        _log_file: fs::File,
        _log: &Path,
        _from_task: bool,
    ) -> Result<
        (
            &'static str,
            Box<dyn crate::watchdog::start::StartedProcess>,
        ),
        crate::watchdog::start::Attempt,
    > {
        panic!("no Runtime may be started while the operation is unfinished")
    }

    fn answering_owner(&self, _state_root: &Path) -> Option<crate::watchdog::decide::LiveOwner> {
        None
    }
}

/// The owner journal of a Runtime that ended without a close an hour before the tick, which the
/// watchdog would start.
fn crashed_owner(state_root: &Path) {
    fs::create_dir_all(state_root).expect("the state root");
    let record = json!({
        "schema_version": "actingcommand.runtime-owner.v2",
        "revision": 1,
        "owner_epoch": "epoch_neutral",
        "pid": 100,
        "started_at_unix_ms": TICK_T0 - HOUR_MS,
        "active": true,
        "active_instances": [],
        "closed_at_unix_ms": null,
        "resource_disposition": "in_use",
    });
    fs::write(state_root.join("owner.lock"), format!("{record}\n")).expect("the owner journal");
}

#[test]
fn insth_l12_a_group_stopped_between_the_two_swaps_waits_for_resume() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = installed(temp.path(), "group", &host);
    // The group's first member, added while the Runtime is stopped and bound to the phone.
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        handset_add("neutral.c", json!({"device_group": GROUP})),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(binding_rows(&root).len(), 1);

    // Its second member on the same phone, stopped after the configuration's swap (the third
    // step): both entries name the group, the file binds the first alone.
    host.crash_after.set(Some(3));
    let (stopped, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        handset_add(PHONE, json!({"device_group": GROUP})),
    );
    assert_ne!(exit, 0, "{stopped}");
    assert_eq!(
        top_code(&stopped),
        "install_operation_interrupted",
        "{stopped}"
    );
    let config = config_of(&root);
    for alias in ["neutral.c", PHONE] {
        assert_eq!(
            member_of(&config, "/instances", "alias", alias)
                .map(|entry| entry["device_group"].clone()),
            Some(json!(GROUP)),
            "{alias}"
        );
    }
    let rows = binding_rows(&root);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["alias"], "neutral.c");

    // The operation unfinished, the watchdog's tick and the Lab's start refuse to start the
    // Runtime (a start would meet `device_group_config_invalid`: actingd's `insth_c2`).
    crashed_owner(&state_of(&root));
    let tick = crate::watchdog::tick_for_test(&TickMachine, &root);
    assert_eq!(
        tick.code().as_str(),
        "watchdog_installer_unfinished",
        "{tick}"
    );
    let start = crate::runtime_start::start_refusal_for_test(&root, &root.join(CONFIG))
        .expect("the start refuses");
    assert_eq!(start.code().as_str(), "start_runtime_refused", "{start}");
    assert_eq!(
        start.causes()[0].outcome().code().as_str(),
        "watchdog_installer_unfinished",
        "{start}"
    );

    // `op resume` swaps the binding file in: both members bound to the phone, the operation
    // finished, and nothing of it refuses a start any more.
    let (id, _) = newest_journal(&root).expect("the journal");
    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
    assert_eq!(exit, 0, "{resumed}");
    let rows = binding_rows(&root);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0]["device_key"], rows[1]["device_key"]);
    assert!(crate::install::unfinished_operation(&root).is_none());
    let start = crate::runtime_start::start_refusal_for_test(&root, &root.join(CONFIG));
    assert!(
        start
            .as_ref()
            .is_none_or(|start| !start.to_string().contains("watchdog_installer_unfinished")),
        "{start:?}"
    );
}

#[test]
fn insth_l13_the_same_phone_again_is_no_change() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "again", &host);
    let (line, exit) = rescue_line(&host, &root, "instance device", to_handset(json!({})));
    assert_eq!(exit, 0, "{line}");
    let config = fs::read(root.join(CONFIG)).expect("the configuration");
    let private = live_files(&state_of(&root));
    let (operation, _) = newest_journal(&root).expect("the journal");
    let asked = calls(&host).len();

    // The same phone again: the row is compared without its time, so nothing is staged, paused,
    // closed or started, and no operation opens.
    let (line, exit) = rescue_line(&host, &root, "instance device", to_handset(json!({})));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["unchanged"], json!(true), "{line}");
    assert_eq!(step_names(&line), ["check_config"], "{line}");
    assert!(
        step_result(&line, "check_config")
            .get("device_bindings")
            .is_none(),
        "{line}"
    );
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        config
    );
    assert_eq!(live_files(&state_of(&root)), private);
    assert!(private_names(&root, ".part").is_empty());
    assert_eq!(
        newest_journal(&root).map(|(id, _)| id),
        Some(operation),
        "no operation opened"
    );
    assert_eq!(calls(&host).len(), asked, "{:?}", calls(&host));
}

#[test]
fn insth_l14_a_key_listed_under_the_labs_own_variable() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = installed(temp.path(), "salted", &host);

    // A variable no process sets: `--key-salt-env` `unusable` before anything is asked or written.
    let before = (live_files(&root), live_files(&state_of(&root)));
    let (refused, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        handset_add(
            PHONE,
            json!({"key_salt_env": "ACTINGCOMMAND_NEUTRAL_UNSET_SALT_479"}),
        ),
    );
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(top_code(&refused), "actingctl_usage_invalid", "{refused}");
    assert_eq!(top_value(&refused, "argument"), "--key-salt-env");
    assert_eq!(top_value(&refused, "argument_problem"), "unusable");
    assert_eq!((live_files(&root), live_files(&state_of(&root))), before);
    assert!(host.acib_calls.borrow().is_empty());

    // The test process's own `CARGO_PKG_NAME` (cargo sets it for its tests), a salt of its
    // length: `acib` lists the keys under it and the binding keys under the installation's secret,
    // without the variable in its environment; the row holds the key under the secret.
    let salt = std::env::var("CARGO_PKG_NAME").expect("cargo sets CARGO_PKG_NAME for its tests");
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        handset_add(PHONE, json!({"key_salt_env": "CARGO_PKG_NAME"})),
    );
    assert_eq!(exit, 0, "{line}");
    let environments = host.acib_environments.borrow();
    let (environment, removed) = environments.last().expect("acib ran");
    let value_of = |name: &str| {
        environment
            .iter()
            .find(|(named, _)| named == name)
            .map(|(_, value)| value.clone())
    };
    assert_eq!(
        value_of(actingcommand_lab_ops::devices::ACIB_KEY_SALT_VARIABLE),
        Some(salt)
    );
    assert_eq!(
        value_of(actingcommand_lab_ops::devices::ACIB_BINDING_SALT_VARIABLE),
        Some("0123456789abcdef".to_owned())
    );
    assert_eq!(removed, &vec!["CARGO_PKG_NAME".to_owned()]);
    let rows = binding_rows(&root);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["device_key"], binding_key());
}

// Workflow #479 INST-HA (0.12.126; contracts/install-cli.md, "An Android handset";
// contracts/device-binding.md, "Device kind" and "Choosing a device"): `--handset android`, on the
// same fake roots, with the install root's adb listing one Android phone (a made-up serial) beside
// the phone `acib` lists.

/// Workflow #479 INST-HA: the alias the Android phone is added under, its made-up serial, the
/// listing adb gives of it, and the two backends its entry names.
const ANDROID_PHONE: &str = "neutral.android";
const ANDROID_SERIAL: &str = "NEUTRALSERIAL0479";
const ANDROID_LISTING: &str = "List of devices attached\n\
    NEUTRALSERIAL0479      device usb:1-1 model:Neutral_Phone transport_id:7\n\n";
const ANDROID_TOUCH: &str = "adb_shell_input";
const ANDROID_CAPTURE: &str = "adb";

/// Workflow #479 INST-HA: the key `devices` lists the phone of [`ANDROID_LISTING`] by under the
/// installation's own secret, from the Lab's own listing against the configuration of `root`.
fn android_key(root: &Path) -> String {
    use actingcommand_lab_ops::devices::{AcibCall, AcibRun, AdbRun, Against, ListRequest};
    let against = Against::Candidate(root.join(CONFIG));
    let request = ListRequest {
        against: &against,
        root: Some(root),
        key_salt: None,
        unlocated: None,
    };
    let listed = actingcommand_lab_ops::devices::list_with_acib(
        &request,
        None,
        &|_: &Path, _: u16| AdbRun::Printed(ANDROID_LISTING.to_owned()),
        &|_: &Path, _: &AcibCall| {
            AcibRun::NotStarted(std::io::Error::from(std::io::ErrorKind::NotFound))
        },
    )
    .expect("the listing");
    listed["devices"][0]["device_key"]
        .as_str()
        .expect("the phone's key under the installation's secret")
        .to_owned()
}

/// Workflow #479 INST-HA: `instance add <alias> --handset android --device-key <device_key>
/// --touch-backend adb_shell_input --capture-backend adb` of [`GAME`] on [`SERVER`], with `more`.
fn android_add(alias: &str, device_key: &str, more: Value) -> Value {
    let mut params = json!({
        "alias": alias,
        "game": GAME,
        "server": SERVER,
        "handset": "android",
        "device_key": device_key,
        "touch_backend": ANDROID_TOUCH,
        "capture_backend": ANDROID_CAPTURE,
    });
    if let Value::Object(more) = more {
        for (name, value) in more {
            params[name.as_str()] = value;
        }
    }
    params
}

/// Workflow #479 INST-HA: the `device` of an Android handset, as the configuration contract
/// writes it.
fn android_device() -> Value {
    json!({"kind": "handset", "transport": "usb"})
}

#[test]
fn instha_a1_an_android_handset_is_added_with_its_binding_running_or_not() {
    let temp = TempDir::new().expect("tempdir");
    for running_runtime in [true, false] {
        let name = if running_runtime {
            "android-running"
        } else {
            "android-stopped"
        };
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let root = if running_runtime {
            let root = running(temp.path(), name, &host);
            host.runtime
                .registers_at_start
                .borrow_mut()
                .push(ANDROID_PHONE.to_owned());
            root
        } else {
            installed(temp.path(), name, &host)
        };
        *host.adb_listing.borrow_mut() = Some(ANDROID_LISTING.to_owned());
        let old = config_of(&root);
        let device_key = android_key(&root);

        let (line, exit) = rescue_line(
            &host,
            &root,
            "instance add",
            android_add(ANDROID_PHONE, &device_key, json!({})),
        );
        assert_eq!(exit, 0, "{name}: {line}");
        assert_eq!(top_code(&line), "install_command_done", "{name}: {line}");
        let mut steps = vec!["check_config", "swap"];
        if running_runtime {
            steps.extend(["pause_added", "alive", "release"]);
        }
        assert_eq!(step_names(&line), steps, "{name}: {line}");

        // The entry is the configuration contract's Android handset, member by member and in its
        // order: the two backends, `device` with its transport; no index, no `system`.
        let config = config_of(&root);
        let entry =
            member_of(&config, "/instances", "alias", ANDROID_PHONE).expect("the handset's entry");
        let id = entry["instance_id"]
            .as_str()
            .expect("an instance id")
            .to_owned();
        let mut expected = json!({
            "alias": ANDROID_PHONE,
            "instance_id": id,
            "application_id": ANDROID_APPLICATION,
            "touch_backend": ANDROID_TOUCH,
            "capture_backend": ANDROID_CAPTURE,
            "device": android_device(),
        });
        let mut names = vec![
            "alias",
            "instance_id",
            "application_id",
            "touch_backend",
            "capture_backend",
            "device",
        ];
        if !running_runtime {
            expected["start_paused"] = json!(true);
            names.push("start_paused");
        }
        assert_eq!(*entry, expected, "{name}");
        assert_eq!(names_of(entry), names, "{name}");
        // The file differs from the old one by the entry and its row alone.
        let mut without = config.clone();
        for pointer in ["/instances", "/policy/facts/instances"] {
            if let Some(Value::Array(items)) = without.pointer_mut(pointer) {
                items.retain(|item| {
                    item["alias"] != ANDROID_PHONE && item["instance_id"] != ANDROID_PHONE
                });
            }
        }
        assert_eq!(without, old, "{name}");
        assert_eq!(
            member_of(
                &config,
                "/policy/facts/instances",
                "instance_id",
                ANDROID_PHONE
            ),
            Some(&row(ANDROID_PHONE)),
            "{name}"
        );

        // check-config judged the candidate with the binding file's part; the private file has one
        // row more, the Android row of the phone's serial, written by the command line.
        let part = step_result(&line, "check_config")["device_bindings"]
            .as_str()
            .expect("the binding file's part")
            .to_owned();
        assert!(part.ends_with(".part"), "{name}: {part}");
        let rows = binding_rows(&root);
        let [bound] = rows.as_slice() else {
            panic!("{name}: one row: {rows:?}");
        };
        assert_eq!(
            names_of(bound),
            ["alias", "serial", "bound_at_unix_ms", "bound_via"],
            "{name}"
        );
        assert_eq!(bound["alias"], ANDROID_PHONE, "{name}");
        assert_eq!(bound["serial"], ANDROID_SERIAL, "{name}");
        assert_eq!(bound["bound_via"], "cli", "{name}");
        assert!(host.acib_calls.borrow().is_empty(), "{name}");

        // `added` names the two backends and the device, no index (and, since Workflow #453 P3, the
        // packages the bundle declares, here neither).
        let mut added = vec![
            "alias",
            "instance_id",
            "game",
            "server",
            "touch_backend",
            "capture_backend",
            "device",
            "default_packages",
            "capabilities_from",
            "pause_reason",
            "application_id",
            "application_id_from",
        ];
        if !running_runtime {
            added.push("start_paused");
        }
        assert_eq!(names_of(&line["added"]), added, "{name}: {line}");
        assert_eq!(line["added"]["device"], android_device(), "{name}: {line}");
        assert_eq!(line["added"]["application_id_from"], "declared", "{name}");
        if running_runtime {
            assert_eq!(
                host.runtime.pause_of(ANDROID_PHONE).as_deref(),
                Some("instance.added"),
                "{name}"
            );
            assert_eq!(host.runtime.pause_of("neutral.a"), None, "{name}");
            assert_eq!(host.runtime.pause_of("neutral.b"), None, "{name}");
        } else {
            assert_eq!(line["runtime_running"], json!(false), "{name}: {line}");
        }
    }
}

#[test]
fn instha_a2_each_refusal_of_an_android_handset_writes_nothing() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = installed(temp.path(), "android-refused", &host);
    *host.adb_listing.borrow_mut() = Some(ANDROID_LISTING.to_owned());
    // `acib` answers its phone's key alone, as it does when it is asked for no binding key.
    *host.acib_line.borrow_mut() = Some(json!({"devices": [{
        "connection": "usb",
        "device_key": listed_key(),
    }]}));
    let device_key = android_key(&root);
    let before = (live_files(&root), live_files(&state_of(&root)));

    // The key of the iOS phone `acib` lists, and a key no device has: refused by `devices bind`'s
    // rules before check-config, the live files as they were (a candidate keeps its part).
    for (named, code) in [
        (listed_key(), "device_row_unbindable"),
        (key("dead"), "device_key_unknown"),
    ] {
        let (refused, exit) = rescue_line(
            &host,
            &root,
            "instance add",
            android_add(ANDROID_PHONE, &named, json!({})),
        );
        assert_ne!(exit, 0, "{code}: {refused}");
        assert_eq!(top_code(&refused), code, "{refused}");
        if code == "device_row_unbindable" {
            assert_eq!(
                top_value(&refused, "device_row_problem"),
                "system_mismatch",
                "{refused}"
            );
            assert_eq!(top_value(&refused, "alias"), ANDROID_PHONE, "{refused}");
        }
        assert_eq!(
            (live_files(&root), live_files(&state_of(&root))),
            before,
            "{code}"
        );
        assert!(binding_rows(&root).is_empty(), "{code}");
    }

    // Beside the emulator's index, and without either backend: refused before anything is read.
    let mut cases = vec![(
        android_add(ANDROID_PHONE, &device_key, json!({"mumu_index": 2})),
        "--mumu-index",
        "conflicting",
    )];
    for (name, flag) in [
        ("touch_backend", "--touch-backend"),
        ("capture_backend", "--capture-backend"),
    ] {
        let mut params = android_add(ANDROID_PHONE, &device_key, json!({}));
        if let Value::Object(members) = &mut params {
            members.remove(name);
        }
        cases.push((params, flag, "required"));
    }
    for (params, flag, problem) in cases {
        let unchanged = (tree(&root), live_files(&state_of(&root)));
        let (refused, exit) = rescue_line(&host, &root, "instance add", params);
        assert_eq!(exit, 1, "{flag}: {refused}");
        assert_eq!(
            top_code(&refused),
            "actingctl_usage_invalid",
            "{flag}: {refused}"
        );
        assert_eq!(top_value(&refused, "argument"), flag, "{refused}");
        assert_eq!(
            top_value(&refused, "argument_problem"),
            problem,
            "{refused}"
        );
        assert_eq!(
            (tree(&root), live_files(&state_of(&root))),
            unchanged,
            "{flag}"
        );
    }
    assert!(binding_rows(&root).is_empty());
}

#[test]
fn instha_a3_instance_device_makes_an_emulator_an_android_handset() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "android-device", &host);
    *host.adb_listing.borrow_mut() = Some(ANDROID_LISTING.to_owned());
    let old = config_of(&root);
    let device_key = android_key(&root);

    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        json!({
            "alias": "neutral.b",
            "handset": "android",
            "device_key": device_key.as_str(),
            "touch_backend": ANDROID_TOUCH,
            "capture_backend": ANDROID_CAPTURE,
        }),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_value(&line, "operation"), "install_instance_device");
    assert_eq!(
        step_names(&line),
        ["check_config", "swap", "pause_changed", "alive", "release"],
        "{line}"
    );
    // The entry alone changed: no index, the handset's two backends and its device at the index's
    // place, the Android application in its place.
    let config = config_of(&root);
    let entry = member_of(&config, "/instances", "alias", "neutral.b").expect("the entry");
    assert_eq!(
        *entry,
        json!({
            "alias": "neutral.b",
            "instance_id": ID_B,
            "application_id": ANDROID_APPLICATION,
            "touch_backend": ANDROID_TOUCH,
            "capture_backend": ANDROID_CAPTURE,
            "device": android_device(),
        })
    );
    assert_eq!(
        names_of(entry),
        [
            "alias",
            "instance_id",
            "application_id",
            "touch_backend",
            "capture_backend",
            "device"
        ]
    );
    let mut put_back = config.clone();
    if let Some(Value::Array(items)) = put_back.pointer_mut("/instances") {
        items[1] = emulator("neutral.b", ID_B, 1);
    }
    assert_eq!(put_back, old);
    // Bound to the phone's serial; paused with its own reason, the other handed back.
    let rows = binding_rows(&root);
    let [bound] = rows.as_slice() else {
        panic!("one row: {rows:?}");
    };
    assert_eq!(bound["alias"], "neutral.b");
    assert_eq!(bound["serial"], ANDROID_SERIAL);
    assert_eq!(
        host.runtime.pause_of("neutral.b").as_deref(),
        Some("instance.device_changed")
    );
    assert_eq!(host.runtime.pause_of("neutral.a"), None);
    assert_eq!(line["changed"]["to"], "handset", "{line}");
    assert_eq!(line["changed"]["device"], android_device(), "{line}");
    assert_eq!(line["changed"]["touch_backend"], ANDROID_TOUCH, "{line}");
    assert_eq!(
        line["changed"]["capture_backend"], ANDROID_CAPTURE,
        "{line}"
    );
    assert_eq!(
        line["changed"]["removed"],
        json!(["instance_index"]),
        "{line}"
    );
    assert_eq!(
        line["changed"]["written"],
        json!(["touch_backend", "capture_backend", "device"]),
        "{line}"
    );
}

// Workflow #513 B0 (0.12.129; contracts/install-cli.md, "An emulator like another"): `--like`
// beside the emulator's three parameters, on the same fake roots.

/// Workflow #513 B0: `instance add <alias> --game <GAME> --server <SERVER> --mumu-index <index>
/// --touch-backend neutral-touch --capture-backend neutral-capture`, with the members of `more`.
fn emulator_params(alias: &str, index: u16, more: Value) -> Value {
    let mut params = json!({
        "alias": alias,
        "game": GAME,
        "server": SERVER,
        "mumu_index": index,
        "touch_backend": "neutral-touch",
        "capture_backend": "neutral-capture",
    });
    if let Value::Object(more) = more {
        for (name, value) in more {
            params[name.as_str()] = value;
        }
    }
    params
}

/// Workflow #513 B0: the configuration of `root` changed by `change`, written back in the module's
/// encoding.
fn rewrite_config(root: &Path, change: impl FnOnce(&mut Value)) {
    let mut config = config_of(root);
    change(&mut config);
    fs::write(root.join(CONFIG), encoded(&config)).expect("the configuration");
}

/// Workflow #513 B0: `config` without the entry and the row of `alias`.
fn without_instance(config: &Value, alias: &str) -> Value {
    let mut without = config.clone();
    for pointer in ["/instances", "/policy/facts/instances"] {
        if let Some(Value::Array(items)) = without.pointer_mut(pointer) {
            items.retain(|item| item["alias"] != alias && item["instance_id"] != alias);
        }
    }
    without
}

#[test]
fn b0_e1_an_emulator_like_another_takes_its_four_members_running_or_not() {
    let temp = TempDir::new().expect("tempdir");
    let four = [
        "startup_package",
        "recognition_package",
        "resource_package",
        "start_emulator",
    ];
    for running_runtime in [true, false] {
        let name = if running_runtime {
            "like-running"
        } else {
            "like-stopped"
        };
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let root = installed(temp.path(), name, &host);
        // `neutral.a` names the four, `start_emulator` before `resource_package`, beside its
        // `display_safe_area` and `idle`, which no entry takes from it.
        rewrite_config(&root, |config| {
            config["instances"][0]["start_emulator"] = json!(true);
            config["instances"][0]["resource_package"] = json!("packages/neutral-resources.zip");
        });
        if running_runtime {
            host.runtime.boot(&["neutral.a", "neutral.b"]);
            host.runtime
                .registers_at_start
                .borrow_mut()
                .push("neutral.c".to_owned());
        }
        let old = config_of(&root);

        let (line, exit) = rescue_line(
            &host,
            &root,
            "instance add",
            emulator_params("neutral.c", 2, json!({"like": "neutral.a"})),
        );
        assert_eq!(exit, 0, "{name}: {line}");
        assert_eq!(top_code(&line), "install_command_done", "{name}: {line}");

        // The entry: the emulator's six members, then the four in their order, nothing else of
        // `neutral.a`, then `start_paused` while stopped.
        let config = config_of(&root);
        let entry = member_of(&config, "/instances", "alias", "neutral.c").expect("the entry");
        let id = entry["instance_id"]
            .as_str()
            .expect("an instance id")
            .to_owned();
        let mut expected = json!({
            "alias": "neutral.c",
            "instance_id": id,
            "application_id": ANDROID_APPLICATION,
            "instance_index": 2,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
            "startup_package": {"package": "packages/neutral-startup.zip"},
            "recognition_package": {"package": "packages/neutral-recognition.zip"},
            "resource_package": "packages/neutral-resources.zip",
            "start_emulator": true,
        });
        let mut names = vec![
            "alias",
            "instance_id",
            "application_id",
            "instance_index",
            "touch_backend",
            "capture_backend",
        ];
        names.extend(four);
        if !running_runtime {
            expected["start_paused"] = json!(true);
            names.push("start_paused");
        }
        assert_eq!(*entry, expected, "{name}");
        assert_eq!(names_of(entry), names, "{name}");
        // The file differs from the old one by the entry and its row alone.
        assert_eq!(without_instance(&config, "neutral.c"), old, "{name}");
        assert_eq!(
            member_of(
                &config,
                "/policy/facts/instances",
                "instance_id",
                "neutral.c"
            ),
            Some(&row("neutral.c")),
            "{name}"
        );

        // `added` and the journal's input name `like` and the members taken, after the three.
        let mut added = vec![
            "alias",
            "instance_id",
            "game",
            "server",
            "instance_index",
            "touch_backend",
            "capture_backend",
            "like",
            "copied",
            "capabilities_from",
            "pause_reason",
            "application_id",
            "application_id_from",
        ];
        if !running_runtime {
            added.push("start_paused");
        }
        assert_eq!(names_of(&line["added"]), added, "{name}: {line}");
        assert_eq!(line["added"]["like"], "neutral.a", "{name}: {line}");
        assert_eq!(line["added"]["copied"], json!(four), "{name}: {line}");
        let (_, journal) = change_journal(&root, &line).expect("the journal");
        let input = &journal["inputs"]["instance_add"];
        assert_eq!(names_of(input), added, "{name}: {journal}");
        assert_eq!(input["copied"], json!(four), "{name}: {journal}");
        if running_runtime {
            assert_eq!(
                host.runtime.pause_of("neutral.c").as_deref(),
                Some("instance.added"),
                "{name}"
            );
        } else {
            assert_eq!(line["runtime_running"], json!(false), "{name}: {line}");
        }
    }
}

#[test]
fn b0_e2_each_member_only_when_named_and_without_like_as_before() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = installed(temp.path(), "partial", &host);
    // `neutral.b` names `start_emulator` `false` alone of the four.
    rewrite_config(&root, |config| {
        config["instances"][1]["start_emulator"] = json!(false);
    });

    // Without `--like`: the old file with the entry of before and its row, byte for byte (the
    // fixture's bundle declares no package: `gate_453_p3` has one that does); `added` names neither
    // `like` nor `copied`.
    let old = config_of(&root);
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        emulator_params("neutral.c", 2, json!({})),
    );
    assert_eq!(exit, 0, "{line}");
    let id = line["added"]["instance_id"].clone();
    let mut expected = old.clone();
    if let Some(Value::Array(items)) = expected.pointer_mut("/instances") {
        items.push(json!({
            "alias": "neutral.c",
            "instance_id": id,
            "application_id": ANDROID_APPLICATION,
            "instance_index": 2,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
            "start_paused": true,
        }));
    }
    if let Some(Value::Array(items)) = expected.pointer_mut("/policy/facts/instances") {
        items.push(row("neutral.c"));
    }
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        encoded(&expected)
    );
    assert_eq!(
        names_of(&line["added"]),
        [
            "alias",
            "instance_id",
            "game",
            "server",
            "instance_index",
            "touch_backend",
            "capture_backend",
            "default_packages",
            "capabilities_from",
            "pause_reason",
            "application_id",
            "application_id_from",
            "start_paused"
        ],
        "{line}"
    );

    // `--like` an entry that names two of the four, and one that names `start_emulator` `false`
    // alone: each new entry takes those, in that order, and `copied` names them.
    for (alias, index, like, taken) in [
        (
            "neutral.d",
            3,
            "neutral.a",
            json!({
                "startup_package": {"package": "packages/neutral-startup.zip"},
                "recognition_package": {"package": "packages/neutral-recognition.zip"},
            }),
        ),
        (
            "neutral.e",
            4,
            "neutral.b",
            json!({"start_emulator": false}),
        ),
    ] {
        let (line, exit) = rescue_line(
            &host,
            &root,
            "instance add",
            emulator_params(alias, index, json!({"like": like})),
        );
        assert_eq!(exit, 0, "{alias}: {line}");
        let config = config_of(&root);
        let entry = member_of(&config, "/instances", "alias", alias).expect("the entry");
        let id = line["added"]["instance_id"].clone();
        let mut expected = json!({
            "alias": alias,
            "instance_id": id,
            "application_id": ANDROID_APPLICATION,
            "instance_index": index,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
        });
        for (member, value) in taken.as_object().expect("the members taken") {
            expected[member.as_str()] = value.clone();
        }
        expected["start_paused"] = json!(true);
        assert_eq!(*entry, expected, "{alias}");
        assert_eq!(names_of(entry), names_of(&expected), "{alias}");
        assert_eq!(line["added"]["like"], like, "{alias}: {line}");
        assert_eq!(
            line["added"]["copied"],
            json!(names_of(&taken)),
            "{alias}: {line}"
        );
    }
}

#[test]
fn b0_e3_a_like_of_another_server_game_or_device_is_refused() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = installed(temp.path(), "refused", &host);
    // `neutral.d`, an emulator of the same game on another server, names three of the four;
    // `neutral.e` is an emulator of another game on the same server.
    rewrite_config(&root, |config| {
        let mut other_server =
            emulator("neutral.d", "instance_0000000000000000000000000000000d", 3);
        other_server["startup_package"] = json!({"package": "packages/neutral-startup.zip"});
        other_server["resource_package"] = json!("packages/neutral-resources.zip");
        other_server["start_emulator"] = json!(true);
        let mut other_server_row = row("neutral.d");
        other_server_row["server_id"] = json!("neutral-server-other");
        let mut other_game_row = row("neutral.e");
        other_game_row["game_id"] = json!("neutral-game-other");
        for (pointer, member) in [
            ("/instances", other_server),
            (
                "/instances",
                emulator("neutral.e", "instance_0000000000000000000000000000000e", 4),
            ),
            ("/policy/facts/instances", other_server_row),
            ("/policy/facts/instances", other_game_row),
        ] {
            if let Some(Value::Array(items)) = config.pointer_mut(pointer) {
                items.push(member);
            }
        }
    });

    // A handset's `--like` is as before: an entry of the same game on any server gives its
    // `startup_package` and `recognition_package` alone, here the one it names; `added` names no
    // `copied`.
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        handset_add(PHONE, json!({"like": "neutral.d"})),
    );
    assert_eq!(exit, 0, "{line}");
    let config = config_of(&root);
    let entry = member_of(&config, "/instances", "alias", PHONE).expect("the handset's entry");
    assert_eq!(
        names_of(entry),
        [
            "alias",
            "instance_id",
            "application_id",
            "device",
            "startup_package",
            "start_paused"
        ],
        "{entry}"
    );
    assert_eq!(
        entry["startup_package"],
        json!({"package": "packages/neutral-startup.zip"})
    );
    assert_eq!(
        names_of(&line["added"]),
        [
            "alias",
            "instance_id",
            "game",
            "server",
            "device",
            "like",
            "capabilities_from",
            "pause_reason",
            "application_id",
            "application_id_from",
            "start_paused"
        ],
        "{line}"
    );

    // An emulator's `--like`: an alias no entry has, the emulator of another server, the emulator
    // of another game and the handset's entry are each refused, nothing written.
    let before = (live_files(&root), live_files(&state_of(&root)));
    let asked = calls(&host);
    for like in ["neutral.elsewhere", "neutral.d", "neutral.e", PHONE] {
        let (refused, exit) = rescue_line(
            &host,
            &root,
            "instance add",
            emulator_params("neutral.c", 2, json!({"like": like})),
        );
        assert_eq!(exit, 1, "{like}: {refused}");
        assert_eq!(
            top_code(&refused),
            "install_command_refused",
            "{like}: {refused}"
        );
        assert_eq!(
            top_value(&refused, "operation"),
            "install_instance_add",
            "{refused}"
        );
        assert_eq!(
            top_value(&refused, "install_refusal"),
            "instance_invalid",
            "{refused}"
        );
        assert_eq!(top_value(&refused, "aliases"), &json!([like]), "{refused}");
        assert_eq!(top_value(&refused, "game"), GAME, "{refused}");
        assert_eq!(
            (live_files(&root), live_files(&state_of(&root))),
            before,
            "{like}"
        );
    }
    assert_eq!(calls(&host), asked);
}

/// Workflow #515 T3 (contracts/device-binding.md, "The application commands of an Android
/// handset"): beside `--handset android`, `--android-user-id` and `--launch-component` are written
/// as the entry's `android_user_id` and `launch_component` after its device, and `added` names
/// them; beside an emulator's three parameters or `--handset ios` either is `conflicting`, nothing
/// written.
#[test]
fn t3_instance_add_writes_an_android_handsets_user_and_launch_component() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = installed(temp.path(), "android-user", &host);
    *host.adb_listing.borrow_mut() = Some(ANDROID_LISTING.to_owned());
    let device_key = android_key(&root);
    let component = format!("{ANDROID_APPLICATION}/.MainActivity");

    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        android_add(
            ANDROID_PHONE,
            &device_key,
            json!({"android_user_id": 999, "launch_component": component}),
        ),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    let config = config_of(&root);
    let entry =
        member_of(&config, "/instances", "alias", ANDROID_PHONE).expect("the handset's entry");
    assert_eq!(
        names_of(entry),
        [
            "alias",
            "instance_id",
            "application_id",
            "touch_backend",
            "capture_backend",
            "device",
            "android_user_id",
            "launch_component",
            "start_paused",
        ]
    );
    assert_eq!(entry["device"], android_device());
    assert_eq!(entry["android_user_id"], json!(999));
    assert_eq!(entry["launch_component"], json!(component));
    assert_eq!(line["added"]["android_user_id"], json!(999), "{line}");
    assert_eq!(
        line["added"]["launch_component"],
        json!(component),
        "{line}"
    );

    let emulator_add = json!({
        "alias": "neutral.c",
        "game": GAME,
        "server": SERVER,
        "mumu_index": 2,
        "touch_backend": "neutral-touch",
        "capture_backend": "neutral-capture",
        "android_user_id": 999,
    });
    for (params, flag) in [
        (emulator_add, "--android-user-id"),
        (
            handset_add("neutral.iphone", json!({"launch_component": component})),
            "--launch-component",
        ),
    ] {
        let unchanged = (tree(&root), live_files(&state_of(&root)));
        let (refused, exit) = rescue_line(&host, &root, "instance add", params);
        assert_eq!(exit, 1, "{flag}: {refused}");
        assert_eq!(
            top_code(&refused),
            "actingctl_usage_invalid",
            "{flag}: {refused}"
        );
        assert_eq!(top_value(&refused, "argument"), flag, "{refused}");
        assert_eq!(
            top_value(&refused, "argument_problem"),
            "conflicting",
            "{refused}"
        );
        assert_eq!(
            (tree(&root), live_files(&state_of(&root))),
            unchanged,
            "{flag}"
        );
    }
}
