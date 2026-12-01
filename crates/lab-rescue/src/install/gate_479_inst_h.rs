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
// - `insth_l5_a_device_there_and_back_gives_the_files_bytes_again`: `instance device` to a handset
//   changes the entry alone, binds it, and pauses it `instance.device_changed` with the others
//   handed back; back to an emulator the file is byte for byte the old one, the row taken out.
// - `insth_l6_each_instruction_in_the_way_is_refused_on_its_own`: a touch backend, a capture
//   backend, a `start_emulator` and (joining a group) an `idle.action` other than `none` the
//   Runtime holds for the instance are each `instance_instruction_conflict` naming it; nothing
//   written, nothing paused.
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
//   step and its journal input have the members of 0.12.116, with a Runtime and without one.
// The machine is the fake host of `fixture.rs`: no device, no emulator, no sleep; every root is a
// temporary folder with neutral files, and every key is made up.

use super::fixture::{BuildSpec, C1, FakeHost, code, live_root, run, tree, word, write_json};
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

/// The key `devices` listed the phone by.
fn listed_key() -> String {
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

/// The root with the Runtime running `neutral.a` and `neutral.b`.
fn running(base: &Path, name: &str, host: &FakeHost) -> PathBuf {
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
fn rescue_line(host: &FakeHost, root: &Path, name: &str, params: Value) -> (Value, u8) {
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
fn to_handset(more: Value) -> Value {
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
    for (name, flag, value) in [
        ("device_key", "--device-key", json!(listed_key())),
        ("device_group", "--device-group", json!(GROUP)),
        ("like", "--like", json!("neutral.a")),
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
    cases.push((
        "instance add",
        handset_add(PHONE, json!({"handset": "android"})),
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
    }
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

    // Back to an emulator: the file's bytes of before; its row taken out.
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
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        old_bytes
    );
    assert!(binding_rows(&root).is_empty());
    assert_eq!(line["changed"]["to"], "emulator", "{line}");
    assert_eq!(
        host.runtime.pause_of("neutral.b").as_deref(),
        Some("instance.device_changed")
    );
}

#[test]
fn insth_l6_each_instruction_in_the_way_is_refused_on_its_own() {
    let temp = TempDir::new().expect("tempdir");
    let cases = [
        ("touch_backend", "\"adb\"", false),
        ("capture_backend", "\"adb\"", false),
        ("start_emulator", "false", false),
        ("idle.action", "\"close_app\"", true),
    ];
    for (member, value, grouped) in cases {
        let host = FakeHost::new(&temp.path().join(format!("{member}-work")));
        let root = running(temp.path(), member, &host);
        let held = format!("instance.{ID_B}.{member}");
        *host.runtime.instructions.borrow_mut() = vec![(held.clone(), value.to_owned())];
        let before = (tree(&root), live_files(&state_of(&root)));
        let params = if grouped {
            to_handset(json!({"device_group": GROUP}))
        } else {
            to_handset(json!({}))
        };

        let (refused, exit) = rescue_line(&host, &root, "instance device", params);
        assert_eq!(exit, 1, "{member}: {refused}");
        assert_eq!(
            top_value(&refused, "install_refusal"),
            "instance_instruction_conflict",
            "{member}: {refused}"
        );
        assert_eq!(top_value(&refused, "alias"), "neutral.b", "{refused}");
        assert_eq!(top_value(&refused, "config_key"), &json!(held), "{refused}");
        assert_eq!((tree(&root), live_files(&state_of(&root))), before);
        assert!(calls(&host).is_empty(), "{member}: {:?}", calls(&host));
    }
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
        if keep_gone {
            let refused = refusal_in(&stopped["outcome"], "swap_not_reversed")
                .unwrap_or_else(|| panic!("{name}: swap_not_reversed: {stopped}"));
            let kept = refused["values"]["path"].as_str().expect("the copy kept");
            assert!(kept.contains(".prev-"), "{name}: {kept}");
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
        let (_, journal) = newest_journal(&root).expect("the journal");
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
