// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #437 AG-2 (the coordinator's work order and rulings of 12-05; contracts/install-cli.md,
// "An Android handset", "An Android handset without a restart" and "What device drives an
// instance"; contracts/device-group.md, "Handsets of one Android device"): the rescue module's
// `instance add --handset android --device-group` and `instance device --handset android
// --device-group`, on fake roots whose Runtime manifest declares `runtime-client` [12, 21], a fake
// Runtime that judges `ApplyInstanceChange` as the fixture does (a test queues the refusal a
// Runtime with AG-1 answers for a member added to a group that has one: `unsupported_change`) and
// a fake adb listing one Android phone of a made-up serial.
// - `ag2_t1_the_first_member_of_a_group_is_added_without_a_restart`: the hot path of B1-H2 step
//   for step (the dry run, then the apply; one journal staging both parts, the binding file swapped
//   before the configuration, then `apply_change`; no hold), the entry the Android handset's
//   members, then `device_group` and `idle {action none}`, then `start_paused`, no startup package
//   asked for; the phone bound, the instance held `instance.added`, no global pause.
// - `ag2_t2_a_second_member_takes_the_restart_path_with_the_same_parts`: the dry run refused
//   `unsupported_change`, then the restart path's steps (`swap`, `pause_added`, `alive`,
//   `release`), no apply; its journal stages the pair check-config judged and swaps the
//   configuration first; both entries name the group, the file binds both aliases to one serial.
// - `ag2_t3_a_phone_bound_outside_the_group_is_refused_before_anything_is_written`: the phone bound
//   to an alias of no group, or of another group: `device_bindings_invalid` `duplicate_serial`, the
//   two live files and the journals as they were, no request sent.
// - `ag2_t4_a_runtime_whose_check_refuses_the_group_writes_nothing`: a live check-config that
//   refuses a group of several Android handsets (a build before AG-1): `config_refused_by_target`,
//   its refusal the cause, nothing written, no dry run.
// - `ag2_t5_instance_device_joins_a_group_on_the_restart_path_and_leaves_it_as_an_emulator`: a
//   handset alone made a member of a group, and an emulator made one, each on the restart path with
//   no dry run, the entry gaining the group's two members; `--restore` and the explicit emulator
//   form take `device`, `device_group` and `idle` out, the entry the emulator's of before.
// - `ag2_t6_a_second_member_stopped_between_the_two_swaps_resumes_or_undoes`: stopped after the
//   configuration's swap on the restart path (both entries in the group, the file binding the first
//   alone, the operation unfinished): `op resume` binds both and starts the Runtime with both
//   registered and held; `undo` puts both files back byte for byte.
// - `ag2_t7_while_stopped_a_second_member_writes_both_files`: with no Runtime, the second member's
//   operation stages and swaps the configuration and the binding file, nothing else, and asks the
//   Runtime nothing.
// - `ag2_t8_a_handset_without_a_group_and_an_ios_member_write_the_bytes_of_before`: an Android
//   handset without a group (hot) and an iOS handset with one (restart) write the live file's
//   document with their entry and row appended, byte for byte as the module wrote them before.
// The machine is the fake host of `fixture.rs` with its fake Runtime and fake clock: no device, no
// emulator, no sleep; every root is a temporary folder with neutral files, every key made up.

use super::fixture::{
    BuildSpec, C1, FakeChange, FakeHost, code, live_root, run, sha256_hex, word, write_json,
};
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use actingcommand_lab_ops::devices::{AcibCall, AcibRun, AdbRun, Against, ListRequest};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const WORD: Initiator = Initiator::LabRescue;
const GAME: &str = "neutral-game";
const SERVER: &str = "neutral-server";
const HOST_ID: &str = "neutral.host";
const CONFIG: &str = "actingd.config.json";
const ID_A: &str = "instance_0000000000000000000000000000000a";
const ID_B: &str = "instance_0000000000000000000000000000000b";
const ANDROID_APPLICATION: &str = "neutral.application";
const IOS_APPLICATION: &str = "neutral.Application-Phone";
/// The group's first and second members, Android handsets of one phone, its made-up serial and the
/// listing adb gives of it, and the backends their entries name.
const PHONE: &str = "neutral.android";
const SECOND: &str = "neutral.android2";
const SERIAL: &str = "NEUTRALSERIAL0437";
const LISTING: &str = "List of devices attached\n\
    NEUTRALSERIAL0437      device usb:1-1 model:Neutral_Phone transport_id:7\n\n";
const TOUCH: &str = "adb_shell_input";
const CAPTURE: &str = "adb";
/// The device group the members join, and another one.
const GROUP: &str = "device.phone";
const OTHER_GROUP: &str = "device.other";
/// The iOS handset of `t8`.
const IOS_PHONE: &str = "neutral.phone";
/// The `runtime-client` range of a Runtime that applies an added instance.
const APPLIES: [u64; 2] = [12, 21];
const ADDED_REASON: &str = "instance.added";
/// The answer steps of `instance device`, the restart path's.
const DEVICE_RESTART: [&str; 5] = ["check_config", "swap", "pause_changed", "alive", "release"];
/// The answer steps of `instance add` sent back to the restart path by its dry run.
const ADD_RESTART: [&str; 6] = [
    "check_config",
    "dry_run",
    "swap",
    "pause_added",
    "alive",
    "release",
];
/// The hot operation's steps (B1-H2): both parts staged, the binding file swapped first, then the
/// apply.
const HOT_STEPS: [(&str, &str); 5] = [
    ("stage_file", "config"),
    ("stage_file", "bindings"),
    ("swap_file", "bindings"),
    ("swap_file", "config"),
    ("apply_change", "-"),
];
/// The step after which an `instance add` on the restart path, a Runtime running, has swapped the
/// configuration and not the binding file: pause, close, stage, stage, the configuration's swap.
const CONFIG_SWAPPED: usize = 5;

/// A device key: `sha256:` and 64 lowercase hexadecimal digits, `tag` first.
fn key(tag: &str) -> String {
    format!("sha256:{tag}{}", "0".repeat(64 - tag.len()))
}

fn emulator(alias: &str, id: &str, index: u16) -> Value {
    json!({
        "alias": alias,
        "instance_id": id,
        "application_id": ANDROID_APPLICATION,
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

/// The module's encoding of a configuration: pretty JSON with a final line end.
fn encoded(document: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(document).expect("JSON");
    bytes.push(b'\n');
    bytes
}

/// The hash of the root's configuration file, as a request names it.
fn file_hash(root: &Path) -> String {
    let bytes = fs::read(root.join(CONFIG)).expect("the configuration");
    format!("sha256:{}", sha256_hex(&bytes))
}

/// A root whose live build is C1 declaring `runtime-client` [`APPLIES`], adopted, its configuration
/// (in the module's encoding) with the emulators `neutral.a` and `neutral.b` in both places and a
/// writer lock wait of one second, its standard-pack root binding [`GAME`] on [`SERVER`] with an
/// Android and an iOS application, the install root's `acib` listing an iOS phone and its adb
/// listing [`LISTING`]. With `boot` the Runtime runs `neutral.a` and `neutral.b`, reads the root's
/// files for `ApplyInstanceChange` and uses the live file; without it no Runtime runs.
fn root_of(base: &Path, name: &str, host: &FakeHost, boot: bool) -> PathBuf {
    let mut build = BuildSpec::new(C1);
    for half in [&mut build.runtime, &mut build.tools] {
        half.speaks["runtime-client"] = json!(APPLIES);
    }
    let root = live_root(base, name, &build);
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
    config["install"] = json!({"lock_wait_ms": 1000});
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
    fs::write(root.join("tools").join("acib.exe"), b"neutral phone bridge").expect("acib");
    *host.acib_line.borrow_mut() = Some(json!({"devices": [{
        "connection": "usb",
        "device_key": key("437a"),
        "binding_key": key("437b"),
    }]}));
    *host.adb_listing.borrow_mut() = Some(LISTING.to_owned());
    if boot {
        host.runtime.boot(&["neutral.a", "neutral.b"]);
        *host.runtime.change_root.borrow_mut() = Some(root.clone());
        *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
    }
    root
}

/// The state root the configuration of `root` names.
fn state_of(root: &Path) -> PathBuf {
    actingcommand_lab_ops::locate::configured_state_root(&root.join(CONFIG))
        .expect("the configured state root")
}

/// The key `devices` lists the phone of [`LISTING`] by under the installation's own secret.
fn android_key(root: &Path) -> String {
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
        &|_: &Path, _: u16| AdbRun::Printed(LISTING.to_owned()),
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

/// `instance add <alias> --handset android` of the listed phone, in `group` when one is given.
fn add(host: &FakeHost, root: &Path, alias: &str, group: Option<&str>) -> (Value, u8) {
    let mut params = json!({
        "alias": alias,
        "game": GAME,
        "server": SERVER,
        "handset": "android",
        "device_key": android_key(root),
        "touch_backend": TOUCH,
        "capture_backend": CAPTURE,
    });
    if let Some(group) = group {
        params["device_group"] = json!(group);
    }
    rescue_line(host, root, "instance add", params)
}

/// `instance device neutral.b --handset android` of the listed phone, in `group` when one is
/// given.
fn to_android(root: &Path, group: Option<&str>) -> Value {
    let mut params = json!({
        "alias": "neutral.b",
        "handset": "android",
        "device_key": android_key(root),
        "touch_backend": TOUCH,
        "capture_backend": CAPTURE,
    });
    if let Some(group) = group {
        params["device_group"] = json!(group);
    }
    params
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

/// The step `name` of an answer.
fn step_named<'a>(line: &'a Value, name: &str) -> &'a Value {
    line["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["step"] == name))
        .unwrap_or_else(|| panic!("a step {name}: {line}"))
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

/// The `config_replace` journals written since `before`, in order.
fn new_replaces(root: &Path, before: &[(String, Value)]) -> Vec<(String, Value)> {
    journals(root)
        .into_iter()
        .filter(|(id, journal)| {
            !before.iter().any(|(known, _)| known == id) && journal["kind"] == "config_replace"
        })
        .collect()
}

/// Each step of a journal: its kind, whether it acts on the configuration file (`config`), the
/// binding file (`bindings`) or neither, and its state.
fn step_rows(journal: &Value) -> Vec<(String, &'static str, String)> {
    journal["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .map(|step| {
            let kind = step["kind"].as_str().unwrap_or_default().to_owned();
            let dst = step["intent"]["dst"].as_str().unwrap_or_default();
            let on = if !matches!(kind.as_str(), "stage_file" | "swap_file") {
                "-"
            } else if dst == CONFIG {
                "config"
            } else {
                "bindings"
            };
            (
                kind,
                on,
                step["state"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// The rows of [`step_rows`] for a journal whose steps are all in `state`, as written.
fn rows_in(steps: &[(&str, &'static str)], state: &str) -> Vec<(String, &'static str, String)> {
    steps
        .iter()
        .map(|&(kind, on)| (String::from(kind), on, state.to_owned()))
        .collect()
}

/// The file each swap of a journal acts on (`config` or `bindings`), in order.
fn swaps(journal: &Value) -> Vec<&'static str> {
    step_rows(journal)
        .into_iter()
        .filter(|(kind, _, _)| kind == "swap_file")
        .map(|(_, on, _)| on)
        .collect()
}

/// The parts the stage steps of a journal stage: the configuration's source and the binding
/// file's part.
fn staged_parts(journal: &Value) -> (String, String) {
    let stages = journal["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .filter(|step| step["kind"] == "stage_file")
        .collect::<Vec<_>>();
    let of = |config: bool, member: &str| {
        stages
            .iter()
            .find(|step| (step["intent"]["dst"] == CONFIG) == config)
            .and_then(|step| step["intent"][member].as_str())
            .unwrap_or_else(|| panic!("a stage {member}: {journal}"))
            .to_owned()
    };
    (of(true, "source"), of(false, "part"))
}

/// What the fake Runtime was asked, in order.
fn calls(host: &FakeHost) -> Vec<String> {
    host.runtime.calls.borrow().clone()
}

/// The words of each request asked, its last word (a hash, an alias or a reason) left out.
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

fn config_of(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join(CONFIG)).expect("the configuration")).expect("JSON")
}

/// The entry of `alias` in the root's configuration.
fn entry_of(root: &Path, alias: &str) -> Option<Value> {
    config_of(root)["instances"].as_array().and_then(|entries| {
        entries
            .iter()
            .find(|entry| entry["alias"] == alias)
            .cloned()
    })
}

/// The names of an object's members, in order.
fn names_of(value: &Value) -> Vec<String> {
    value
        .as_object()
        .map(|members| members.keys().cloned().collect())
        .unwrap_or_default()
}

/// The live binding file of the root's state root: the one `.json` file of its private folder.
pub(super) fn binding_file(root: &Path) -> Option<PathBuf> {
    let private = actingcommand_lab_ops::devices::private_folder(&state_of(root));
    let entries = match fs::read_dir(private) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => panic!("the private folder: {error}"),
    };
    let files = entries
        .map(|entry| entry.expect("a private file").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect::<Vec<_>>();
    match files.as_slice() {
        [] => None,
        [file] => Some(file.clone()),
        more => panic!("one private file: {more:?}"),
    }
}

/// The rows of the live binding file; none when there is none.
fn binding_rows(root: &Path) -> Vec<Value> {
    binding_file(root).map_or_else(Vec::new, |file| {
        let document: Value =
            serde_json::from_slice(&fs::read(file).expect("the private file")).expect("JSON");
        document["bindings"].as_array().cloned().unwrap_or_default()
    })
}

/// The bytes of the live binding file.
fn binding_bytes(root: &Path) -> Vec<u8> {
    fs::read(binding_file(root).expect("the binding file")).expect("the binding file's bytes")
}

/// The aliases the live binding file binds, each with its serial, in the file's order.
fn bound(root: &Path) -> Vec<(Value, Value)> {
    binding_rows(root)
        .iter()
        .map(|row| (row["alias"].clone(), row["serial"].clone()))
        .collect()
}

/// Whether an operation is unfinished on the root.
fn unfinished(root: &Path) -> bool {
    root.join("install").join("current.json").exists()
}

/// The pause of `alias` lifted by a person.
fn resumed_by_hand(host: &FakeHost, alias: &str) {
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        if instance.alias == alias {
            instance.pause = None;
        }
    }
}

/// The next start registers [`SECOND`] and holds it with `instance.added` (a Runtime holds an
/// entry that declares `start_paused` at its first start), and the dry run of the second member is
/// refused `unsupported_change`, as a Runtime with AG-1 refuses an instance added to a group that
/// has a member.
fn second_member_restarts(host: &FakeHost) {
    host.runtime
        .changes
        .borrow_mut()
        .push_back(FakeChange::Refused("unsupported_change"));
    host.runtime
        .registers_at_start
        .borrow_mut()
        .push(SECOND.to_owned());
    host.runtime
        .pauses_at_start
        .borrow_mut()
        .push((SECOND.to_owned(), ADDED_REASON.to_owned()));
}

/// The entry of `alias` names `group` and the idle action a group's member is written with.
fn assert_member(root: &Path, alias: &str, group: &str) {
    let entry = entry_of(root, alias).unwrap_or_else(|| panic!("the entry of {alias}"));
    assert_eq!(entry["device_group"], group, "{entry}");
    assert_eq!(entry["idle"], json!({"action": "none"}), "{entry}");
}

#[test]
fn ag2_t1_the_first_member_of_a_group_is_added_without_a_restart() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = root_of(temp.path(), "first", &host, true);
    let before = journals(&root);

    let (line, exit) = add(&host, &root, PHONE, Some(GROUP));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert_eq!(top_value(&line, "alias"), PHONE, "{line}");
    // B1-H2's hot add, step for step: the dry run, then the apply of the new file's hash; nothing
    // paused, closed or started.
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "apply"],
        "{line}"
    );
    let new = file_hash(&root);
    assert_eq!(
        calls(&host),
        [format!("dry run {new}"), format!("apply {new}")]
    );
    assert!(host.runtime.global_pause.borrow().is_none());
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let journal = &written[0].1;
    assert!(journal["inputs"]["hold"].is_null(), "{journal}");
    assert_eq!(step_rows(journal), rows_in(&HOT_STEPS, "done"), "{journal}");
    assert!(!unfinished(&root));

    // The entry: the Android handset's members, then the group's two, then `start_paused`; no
    // startup package was asked for (check-config judges the group, the second member's).
    let entry = entry_of(&root, PHONE).expect("the entry");
    assert_eq!(
        names_of(&entry),
        [
            "alias",
            "instance_id",
            "application_id",
            "touch_backend",
            "capture_backend",
            "device",
            "device_group",
            "idle",
            "start_paused",
        ],
        "{entry}"
    );
    assert_eq!(
        entry["device"],
        json!({"kind": "handset", "transport": "usb"})
    );
    assert_member(&root, PHONE, GROUP);
    assert_eq!(entry["start_paused"], json!(true), "{entry}");
    assert_eq!(line["added"]["device_group"], GROUP, "{line}");
    assert_eq!(bound(&root), [(json!(PHONE), json!(SERIAL))]);
    assert_eq!(host.runtime.pause_of(PHONE).as_deref(), Some(ADDED_REASON));
}

#[test]
fn ag2_t2_a_second_member_takes_the_restart_path_with_the_same_parts() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = root_of(temp.path(), "second", &host, true);
    let (line, exit) = add(&host, &root, PHONE, Some(GROUP));
    assert_eq!(exit, 0, "{line}");
    let before = journals(&root);
    let asked = calls(&host).len();

    second_member_restarts(&host);
    let (line, exit) = add(&host, &root, SECOND, Some(GROUP));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    // The answer names the restart: the dry run's refusal, then the restart path's steps.
    assert_eq!(step_names(&line), ADD_RESTART, "{line}");
    let refused = link_of(
        &step_named(&line, "dry_run")["outcome"],
        "instance_change_refused",
    )
    .expect("the dry run's refusal");
    assert_eq!(
        refused["values"]["instance_change_problem"], "unsupported_change",
        "{line}"
    );
    let sent = calls(&host).split_off(asked);
    assert!(sent[0].starts_with("dry run sha256:"), "{sent:?}");
    assert!(
        sent.iter().all(|call| !call.starts_with("apply ")),
        "{sent:?}"
    );
    assert!(sent.iter().any(|call| call == "shutdown"), "{sent:?}");

    // One journal, the restart's: the pair check-config judged, the configuration swapped first.
    let checked = &step_named(&line, "check_config")["result"];
    let pair = (
        checked["file"].as_str().unwrap_or_default().to_owned(),
        checked["device_bindings"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    );
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let restart = &written[0].1;
    assert!(restart["inputs"]["hold"].is_string(), "{restart}");
    assert_eq!(staged_parts(restart), pair, "{restart}");
    assert_eq!(swaps(restart), ["config", "bindings"], "{restart}");
    assert!(!unfinished(&root));

    // Two members of one group on one phone: both entries, both rows of one serial.
    assert_member(&root, PHONE, GROUP);
    assert_member(&root, SECOND, GROUP);
    assert_eq!(
        entry_of(&root, SECOND).expect("the entry")["start_paused"],
        json!(true)
    );
    assert_eq!(
        bound(&root),
        [
            (json!(PHONE), json!(SERIAL)),
            (json!(SECOND), json!(SERIAL))
        ]
    );
    assert_eq!(
        step_named(&line, "pause_added")["result"]["already_paused"],
        json!(true),
        "{line}"
    );
    assert_eq!(host.runtime.pause_of(SECOND).as_deref(), Some(ADDED_REASON));
    assert_eq!(host.runtime.pause_of(PHONE).as_deref(), Some(ADDED_REASON));
}

#[test]
fn ag2_t3_a_phone_bound_outside_the_group_is_refused_before_anything_is_written() {
    let temp = TempDir::new().expect("tempdir");
    // The phone bound to an alias of no group, and to one of another group.
    for (index, first_group) in [None, Some(OTHER_GROUP)].into_iter().enumerate() {
        let host = FakeHost::new(&temp.path().join(format!("work-{index}")));
        let root = root_of(temp.path(), &format!("outside-{index}"), &host, true);
        let (line, exit) = add(&host, &root, PHONE, first_group);
        assert_eq!(exit, 0, "{index}: {line}");
        let config = fs::read(root.join(CONFIG)).expect("the configuration");
        let bindings = binding_bytes(&root);
        let before = journals(&root);
        let asked = calls(&host).len();

        let (refused, exit) = add(&host, &root, SECOND, Some(GROUP));
        assert_ne!(exit, 0, "{index}: {refused}");
        assert_eq!(
            top_code(&refused),
            "device_bindings_invalid",
            "{index}: {refused}"
        );
        assert_eq!(
            top_value(&refused, "device_binding_problem"),
            "duplicate_serial",
            "{index}: {refused}"
        );
        // Neither live file changed, no operation opened, nothing asked of the Runtime.
        assert_eq!(
            fs::read(root.join(CONFIG)).expect("the configuration"),
            config,
            "{index}"
        );
        assert_eq!(binding_bytes(&root), bindings, "{index}");
        assert_eq!(journals(&root).len(), before.len(), "{index}");
        assert_eq!(calls(&host).len(), asked, "{index}: {:?}", calls(&host));
        assert!(!unfinished(&root), "{index}");
    }
}

#[test]
fn ag2_t4_a_runtime_whose_check_refuses_the_group_writes_nothing() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = root_of(temp.path(), "before-ag1", &host, true);
    let (line, exit) = add(&host, &root, PHONE, Some(GROUP));
    assert_eq!(exit, 0, "{line}");
    let config = fs::read(root.join(CONFIG)).expect("the configuration");
    let bindings = binding_bytes(&root);
    let before = journals(&root);
    let asked = calls(&host).len();

    // The live build's check-config refuses a group of several Android handsets, as a build before
    // AG-1 does.
    *host.programs.check_config_line.borrow_mut() = Some((
        1,
        json!({
            "schema_version": "actingcommand.actingd.check-config.v2",
            "outcome": {
                "schema_version": "actingcommand.outcome.v1",
                "code": "device_group_config_invalid",
                "category": "error",
                "values": {
                    "aliases": [PHONE, SECOND],
                    "config_key": "device_group",
                    "device_group_problem": "several_members_unsupported",
                },
            },
        }),
    ));
    let (refused, exit) = add(&host, &root, SECOND, Some(GROUP));
    assert_ne!(exit, 0, "{refused}");
    assert_eq!(top_code(&refused), "install_command_refused", "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "config_refused_by_target",
        "{refused}"
    );
    let cause =
        link_of(&refused["outcome"], "device_group_config_invalid").expect("the check's refusal");
    assert_eq!(
        cause["values"]["device_group_problem"], "several_members_unsupported",
        "{refused}"
    );
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        config
    );
    assert_eq!(binding_bytes(&root), bindings);
    assert_eq!(journals(&root).len(), before.len());
    assert_eq!(calls(&host).len(), asked, "{:?}", calls(&host));
    assert!(!unfinished(&root));
}

#[test]
fn ag2_t5_instance_device_joins_a_group_on_the_restart_path_and_leaves_it_as_an_emulator() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = root_of(temp.path(), "device", &host, true);
    let old_bytes = fs::read(root.join(CONFIG)).expect("the configuration");
    let emulator_b = emulator("neutral.b", ID_B, 1);
    let member_names = [
        "alias",
        "instance_id",
        "application_id",
        "touch_backend",
        "capture_backend",
        "device",
        "device_group",
        "idle",
    ];

    // An emulator made an Android handset alone, then that handset made a member of a group: the
    // one way a handset that runs alone joins a group, on the restart path, no dry run asked.
    let (line, exit) = rescue_line(&host, &root, "instance device", to_android(&root, None));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(step_names(&line), DEVICE_RESTART, "{line}");
    let alone = entry_of(&root, "neutral.b").expect("the entry");
    assert!(alone.get("device_group").is_none(), "{alone}");
    resumed_by_hand(&host, "neutral.b");
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        to_android(&root, Some(GROUP)),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(step_names(&line), DEVICE_RESTART, "{line}");
    let member = entry_of(&root, "neutral.b").expect("the entry");
    assert_eq!(names_of(&member), member_names, "{member}");
    assert_member(&root, "neutral.b", GROUP);
    assert_eq!(line["changed"]["device_group"], GROUP, "{line}");
    assert_eq!(line["changed"]["removed"], json!([]), "{line}");
    assert_eq!(
        line["changed"]["written"],
        json!(["device_group", "idle"]),
        "{line}"
    );
    // The same phone: its row stays as it was, no binding file judged or swapped.
    assert!(
        step_named(&line, "check_config")["result"]
            .get("device_bindings")
            .is_none(),
        "{line}"
    );
    assert_eq!(bound(&root), [(json!("neutral.b"), json!(SERIAL))]);

    // Back by `--restore`: `device`, `device_group` and the group's `idle` go, the emulator's
    // entry of before, the file's bytes of before, its row taken out.
    resumed_by_hand(&host, "neutral.b");
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        json!({"alias": "neutral.b", "restore": true}),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(step_names(&line), DEVICE_RESTART, "{line}");
    assert_eq!(
        line["changed"]["removed"],
        json!(["device", "device_group", "idle"]),
        "{line}"
    );
    assert_eq!(entry_of(&root, "neutral.b"), Some(emulator_b.clone()));
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        old_bytes
    );
    assert!(binding_rows(&root).is_empty());

    // An emulator made a member straight away, then made an emulator again by the explicit form:
    // the same three go, and the file's bytes of before come back.
    resumed_by_hand(&host, "neutral.b");
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance device",
        to_android(&root, Some(GROUP)),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(step_names(&line), DEVICE_RESTART, "{line}");
    let member = entry_of(&root, "neutral.b").expect("the entry");
    assert_eq!(names_of(&member), member_names, "{member}");
    assert_eq!(
        line["changed"]["removed"],
        json!(["instance_index"]),
        "{line}"
    );
    assert_eq!(bound(&root), [(json!("neutral.b"), json!(SERIAL))]);
    resumed_by_hand(&host, "neutral.b");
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
    assert_eq!(step_names(&line), DEVICE_RESTART, "{line}");
    assert_eq!(
        line["changed"]["removed"],
        json!(["device", "device_group", "idle"]),
        "{line}"
    );
    assert_eq!(entry_of(&root, "neutral.b"), Some(emulator_b));
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        old_bytes
    );
    assert!(binding_rows(&root).is_empty());

    // Never a dry run or an apply: a Runtime that declares less than `runtime-client` 46 takes no change of
    // a device and is not asked (`gate_513_swap` has the one that is).
    assert!(
        request_words(&host)
            .iter()
            .all(|call| call != "dry run" && call != "apply"),
        "{:?}",
        calls(&host)
    );
}

#[test]
fn ag2_t6_a_second_member_stopped_between_the_two_swaps_resumes_or_undoes() {
    let temp = TempDir::new().expect("tempdir");
    for undo in [false, true] {
        let label = if undo { "undo" } else { "resume" };
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = root_of(temp.path(), &format!("between-{label}"), &host, true);
        let (line, exit) = add(&host, &root, PHONE, Some(GROUP));
        assert_eq!(exit, 0, "{label}: {line}");
        let config = fs::read(root.join(CONFIG)).expect("the configuration");
        let bindings = binding_bytes(&root);
        let before = journals(&root);

        // Stopped once the restart path swapped the configuration: both entries name the group,
        // the file binds the first member alone (a start would meet `device_mismatch`), and the
        // operation is unfinished.
        second_member_restarts(&host);
        host.crash_after.set(Some(CONFIG_SWAPPED));
        let (stopped, exit) = add(&host, &root, SECOND, Some(GROUP));
        assert_ne!(exit, 0, "{label}: {stopped}");
        assert_eq!(
            top_code(&stopped),
            "install_operation_interrupted",
            "{label}: {stopped}"
        );
        assert_member(&root, PHONE, GROUP);
        assert_member(&root, SECOND, GROUP);
        assert_eq!(bound(&root), [(json!(PHONE), json!(SERIAL))], "{label}");
        assert!(unfinished(&root), "{label}");
        let written = new_replaces(&root, &before);
        assert_eq!(written.len(), 1, "{label}: {written:?}");
        let id = written[0].0.clone();
        assert_eq!(swaps(&written[0].1), ["config", "bindings"], "{label}");

        if undo {
            // Both files as before the command, byte for byte.
            let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
            assert_eq!(exit, 0, "{label}: {undone}");
            assert_eq!(
                top_code(&undone),
                "install_command_done",
                "{label}: {undone}"
            );
            assert_eq!(
                fs::read(root.join(CONFIG)).expect("the configuration"),
                config,
                "{label}"
            );
            assert_eq!(binding_bytes(&root), bindings, "{label}");
        } else {
            // The binding file swapped in, the Runtime started on both files: both members bound
            // to the phone, both registered and held.
            let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id}));
            assert_eq!(exit, 0, "{label}: {resumed}");
            assert_member(&root, PHONE, GROUP);
            assert_member(&root, SECOND, GROUP);
            assert_eq!(
                bound(&root),
                [
                    (json!(PHONE), json!(SERIAL)),
                    (json!(SECOND), json!(SERIAL))
                ],
                "{label}"
            );
            assert!(host.runtime.running.get(), "{label}");
            assert_eq!(
                host.runtime.pause_of(SECOND).as_deref(),
                Some(ADDED_REASON),
                "{label}"
            );
            assert_eq!(
                host.runtime.pause_of(PHONE).as_deref(),
                Some(ADDED_REASON),
                "{label}"
            );
        }
        assert!(!unfinished(&root), "{label}");
    }
}

#[test]
fn ag2_t7_while_stopped_a_second_member_writes_both_files() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = root_of(temp.path(), "stopped", &host, false);
    let (line, exit) = add(&host, &root, PHONE, Some(GROUP));
    assert_eq!(exit, 0, "{line}");
    let before = journals(&root);

    let (line, exit) = add(&host, &root, SECOND, Some(GROUP));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert_eq!(step_names(&line), ["check_config", "swap"], "{line}");
    assert_eq!(line["runtime_running"], json!(false), "{line}");
    // The two files, nothing else: the configuration first, then the binding file.
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(
        step_rows(&written[0].1),
        rows_in(
            &[
                ("stage_file", "config"),
                ("stage_file", "bindings"),
                ("swap_file", "config"),
                ("swap_file", "bindings"),
            ],
            "done"
        ),
        "{written:?}"
    );
    for alias in [PHONE, SECOND] {
        assert_member(&root, alias, GROUP);
        assert_eq!(
            entry_of(&root, alias).expect("the entry")["start_paused"],
            json!(true),
            "{alias}"
        );
    }
    assert_eq!(
        bound(&root),
        [
            (json!(PHONE), json!(SERIAL)),
            (json!(SECOND), json!(SERIAL))
        ]
    );
    assert!(calls(&host).is_empty(), "{:?}", calls(&host));
    assert!(!unfinished(&root));
}

#[test]
fn ag2_t8_a_handset_without_a_group_and_an_ios_member_write_the_bytes_of_before() {
    let temp = TempDir::new().expect("tempdir");

    // An Android handset without a group, hot: the live document with its entry and its row
    // appended, in the module's encoding.
    let host = FakeHost::new(&temp.path().join("work-android"));
    let root = root_of(temp.path(), "android", &host, true);
    let mut expected = config_of(&root);
    let (line, exit) = add(&host, &root, PHONE, None);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "apply"],
        "{line}"
    );
    let id = entry_of(&root, PHONE).expect("the entry")["instance_id"].clone();
    expected["instances"]
        .as_array_mut()
        .expect("the entries")
        .push(json!({
            "alias": PHONE,
            "instance_id": id,
            "application_id": ANDROID_APPLICATION,
            "touch_backend": TOUCH,
            "capture_backend": CAPTURE,
            "device": {"kind": "handset", "transport": "usb"},
            "start_paused": true,
        }));
    expected["policy"]["facts"]["instances"]
        .as_array_mut()
        .expect("the rows")
        .push(row(PHONE));
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        encoded(&expected)
    );

    // An iOS handset in a group, on the restart path as before: the same.
    let host = FakeHost::new(&temp.path().join("work-ios"));
    let root = root_of(temp.path(), "ios", &host, true);
    *host.adb_listing.borrow_mut() = None;
    *host.runtime.registers_at_start.borrow_mut() = vec![IOS_PHONE.to_owned()];
    let mut expected = config_of(&root);
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        json!({
            "alias": IOS_PHONE,
            "game": GAME,
            "server": SERVER,
            "handset": "ios",
            "device_key": key("437a"),
            "device_group": GROUP,
        }),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "swap", "pause_added", "alive", "release"],
        "{line}"
    );
    let id = entry_of(&root, IOS_PHONE).expect("the entry")["instance_id"].clone();
    expected["instances"]
        .as_array_mut()
        .expect("the entries")
        .push(json!({
            "alias": IOS_PHONE,
            "instance_id": id,
            "application_id": IOS_APPLICATION,
            "device": {"kind": "handset", "system": "ios"},
            "device_group": GROUP,
            "idle": {"action": "none"},
        }));
    expected["policy"]["facts"]["instances"]
        .as_array_mut()
        .expect("the rows")
        .push(row(IOS_PHONE));
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        encoded(&expected)
    );
}
