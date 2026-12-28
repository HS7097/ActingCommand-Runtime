// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-H2 (the coordinator's work order and rulings of 12-05, 27 to 38 and 40 to 61;
// contracts/install-cli.md, "An Android handset without a restart"; contracts/device-binding.md,
// "The private binding file"): the rescue module's `instance add --handset android` on a fake root
// whose Runtime manifest declares `runtime-client` [12, 21], a fake Runtime that judges
// `ApplyInstanceChange` from the root's files, and a fake adb listing one Android phone of a
// made-up serial.
// - `b1h2_t1_the_binding_file_is_swapped_before_the_configuration`: the dry run, then the apply,
//   nothing else asked; one journal staging both parts, swapping the binding file (step 3) before
//   the configuration (step 4), then `apply_change` naming both swaps; after step 3 the file binds
//   the phone and the configuration has no handset yet; a handset the Runtime left `unwatched` has
//   `next` name its self-check, one it watches none;
// - `b1h2_t2_a_refused_apply_puts_both_back_its_refusal_on_disk_first`: a refusal puts the
//   configuration and the binding file back, both swaps undone, no restart; a refusal recorded
//   before an interruption leaves both files new, and `op resume` puts both back, its `next` naming
//   `instance add` and the alias alone;
// - `b1h2_t3_a_problem_the_restart_answers_takes_the_restart_with_the_same_parts`: a dry run
//   refused `not_single_instance` and an apply refused `unsupported_change` each take the restart
//   path with the parts check-config judged, the configuration swapped first there;
// - `b1h2_t4_a_runtime_that_refuses_a_handset_takes_the_restart_of_before`: a Runtime that
//   declares 20 asks no dry run and its requests, entry and journal are the restart path's; one
//   that refuses the handset's dry run `unsupported_change` asks the same requests after it but the
//   pause of the new instance, which its start holds (ruling 33), the restart's journal step for
//   step the same, the entry the same but `start_paused`;
// - `b1h2_t5_op_resume_between_the_two_swaps_ends_consistent`: stopped with only the binding file
//   swapped, `op resume` swaps the configuration in and applies, with the Runtime running all along
//   and started again meanwhile; stopped with both swapped and a Runtime that came up on both, it
//   sends the apply once and takes the change as applied;
// - `b1h2_t6_undo_at_each_stop`: only the binding file swapped, both swapped, the apply sent with
//   no answer (`change_applied` while the Runtime runs, both back once it stopped), a refusal
//   recorded: each `undo` leaves both files as before the command;
// - `b1h2_t7_a_binding_file_another_hand_changed_is_refused`: changed while check-config judged
//   the candidate, `bindings_changed` before the operation opens, nothing journalled; changed after
//   the two parts were staged, the binding file's swap is refused, nothing of it replaced, the
//   configuration untouched;
// - `b1h2_t8_the_writer_lock_is_taken_once`: the command ends done with a one-second lock wait,
//   while another take of the lock is refused at once during its swaps (the lock is held), and
//   succeeds after it;
// - `b1h2_t9_an_ios_handset_takes_the_restart`: no dry run, the restart path's steps.
// Fix round 1 (the coordinator's rulings 62 to 64 of 12-05):
// - `b1h2_t10_a_binding_file_another_hand_replaced_has_the_configuration_put_back`: the binding
//   file rewritten by another hand before a refused apply: the configuration put back, that file
//   left, the operation ended refused with nothing unfinished and no restart, `files` listing both
//   files as they are and `next` naming the undo, which leaves both so;
// - `b1h2_t11_a_configuration_another_hand_replaced_leaves_both_files`: the configuration
//   rewritten by another hand, the phone's entry in it: both files left, which agree on the phone
//   (`pair`), ended refused; hot slice 5 fix round 1: no undo is named, and one is refused, both files
//   as they are, where it took the row away from beside that entry;
// - `b1h2_t12_a_stop_after_the_configuration_is_put_back_resumes_to_the_refusal`: stopped once the
//   configuration's swap is put back and recorded: the configuration old, the binding file still
//   binding the phone; `op resume` puts the binding file back and ends with the apply's refusal
//   (the order of the two put-backs pinned: the other order leaves no row at that stop);
// - `b1h2_t13_the_link_is_read_from_the_fact_snapshot_by_instance_id`: the records of a fact
//   snapshot read as the checks read them: an instance's `device.link` found by its instance id.
// Hot slice 1 (`gate_513_hot1`), of the handset's two files beside the emulators' entries:
// - `b1h2_t14_files_put_back_by_hand_end_the_refused_apply`: an apply with no answer, the kept
//   configuration copied back by hand, the new binding file left or taken away: `op resume` ends with
//   the refusal, both files as before the command, nothing unfinished;
// - `b1h2_t15_a_configuration_changed_between_the_two_swaps_has_the_binding_file_put_back`: stopped
//   with only the binding file swapped, the configuration changed by another hand: `op resume` ends
//   `config_base_changed`, that configuration left, the binding file put back, nothing applied.
// - `b1h2_t16_op_resume_with_no_runtime_ends_with_both_files_as_before` (its fix round 1): the apply
//   with no answer, the Runtime gone, one of the two files put back by hand: `op resume` puts the
//   other back, ends refused naming the file that hand changed and names the start, never done.
// The machine is the fake host of `fixture.rs` with its fake Runtime and fake clock: no device, no
// emulator, no sleep; every root is a temporary folder with neutral files, every key made up.

use super::fixture::{
    BuildSpec, C1, FakeChange, FakeHost, OnceHook, Skip, code, live_root, run, sha256_hex, tree,
    word, write_json,
};
use super::host::RunningImage;
use super::lock::WriterLock;
use super::runtime::config_seen;
use super::state::Paths;
use crate::agent_channel::Answer as Answered;
use crate::codes::InstallLocation;
use crate::rescue::{self, Context};
use actingcommand_contract::{
    DeviceLinkState, FactScalar, FactValue, InstanceId, OriginModule, RuntimeFactRecord,
    RuntimeFactScope,
};
use actingcommand_lab_ops::devices::{AcibCall, AcibRun, AdbRun, Against, ListRequest};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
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
/// The Android phone the tests add, its made-up serial and the listing adb gives of it.
const PHONE: &str = "neutral.android";
const SERIAL: &str = "NEUTRALSERIAL0513";
const LISTING: &str = "List of devices attached\n\
    NEUTRALSERIAL0513      device usb:1-1 model:Neutral_Phone transport_id:7\n\n";
/// The iOS phone of `t9`.
const IOS_PHONE: &str = "neutral.phone";
/// The `runtime-client` range of a Runtime that applies an added instance, and of one before it.
const APPLIES: [u64; 2] = [12, 21];
const BEFORE: [u64; 2] = [12, 20];
const ADDED_REASON: &str = "instance.added";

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

/// The hash of the root's configuration file, as a request names it.
fn file_hash(root: &Path) -> String {
    let bytes = fs::read(root.join(CONFIG)).expect("the configuration");
    format!("sha256:{}", sha256_hex(&bytes))
}

/// A root whose live build is C1 declaring `runtime-client` `client`, adopted, its configuration
/// with the emulators `neutral.a` and `neutral.b` in both places and a writer lock wait of one
/// second (the least the section takes), its standard-pack root binding [`GAME`] on [`SERVER`] with
/// an Android and an iOS application, the install root's `acib` listing an iOS phone and its adb
/// listing [`LISTING`]. The Runtime runs `neutral.a` and `neutral.b`, its next start registers
/// [`PHONE`], it reads the root's files for `ApplyInstanceChange` and uses the live file.
fn running(base: &Path, name: &str, host: &FakeHost, client: [u64; 2]) -> PathBuf {
    let mut build = BuildSpec::new(C1);
    for half in [&mut build.runtime, &mut build.tools] {
        half.speaks["runtime-client"] = json!(client);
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
    // Ruling 53: a second take of the writer lock by the command would wait this long and fail.
    config["install"] = json!({"lock_wait_ms": 1000});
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
            "servers": {SERVER: {
                "application_id": ANDROID_APPLICATION,
                "system_application_ids": [{"system": "ios", "application_id": IOS_APPLICATION}],
            }},
        }),
    );
    fs::write(root.join("tools").join("acib.exe"), b"neutral phone bridge").expect("acib");
    *host.acib_line.borrow_mut() = Some(json!({"devices": [{
        "connection": "usb",
        "device_key": key("513a"),
        "binding_key": key("513b"),
    }]}));
    *host.adb_listing.borrow_mut() = Some(LISTING.to_owned());
    host.runtime.boot(&["neutral.a", "neutral.b"]);
    host.runtime
        .registers_at_start
        .borrow_mut()
        .push(PHONE.to_owned());
    *host.runtime.change_root.borrow_mut() = Some(root.clone());
    *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
    root
}

/// The state root the configuration of `root` names.
fn state_of(root: &Path) -> PathBuf {
    actingcommand_lab_ops::locate::configured_state_root(&root.join(CONFIG))
        .expect("the configured state root")
}

/// The private folder of `root`'s state root, where the binding file and its parts lie.
fn private_of(root: &Path) -> PathBuf {
    actingcommand_lab_ops::devices::private_folder(&state_of(root))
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

/// `instance add` of [`PHONE`], an Android handset by the listed phone's key.
fn add(host: &FakeHost, root: &Path) -> (Value, u8) {
    let device_key = android_key(root);
    rescue_line(
        host,
        root,
        "instance add",
        json!({
            "alias": PHONE,
            "game": GAME,
            "server": SERVER,
            "handset": "android",
            "device_key": device_key,
            "touch_backend": "adb_shell_input",
            "capture_backend": "adb",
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

/// The journal `id` of the root as it is now.
fn journal_now(root: &Path, id: &str) -> Value {
    journals(root)
        .into_iter()
        .find(|(known, _)| known == id)
        .map(|(_, journal)| journal)
        .unwrap_or_else(|| panic!("the journal {id}"))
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

/// The step of `kind` of a journal.
fn step_of<'a>(journal: &'a Value, kind: &str) -> &'a Value {
    journal["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .find(|step| step["kind"] == kind)
        .unwrap_or_else(|| panic!("a step {kind}: {journal}"))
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

/// The calls with the milliseconds of the module's hold reason left out.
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
fn binding_file(root: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(private_of(root)).ok()?;
    let files = entries
        .flatten()
        .map(|entry| entry.path())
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

/// Whether the live binding file binds [`PHONE`] to [`SERIAL`].
fn binds_phone(root: &Path) -> bool {
    binding_rows(root)
        .iter()
        .any(|row| row["alias"] == PHONE && row["serial"] == SERIAL)
}

/// The path the live binding file has, from the part staged beside it: the part's name up to its
/// `.new-<ms>.part`.
fn binding_path_from_part(private: &Path) -> PathBuf {
    let part = fs::read_dir(private)
        .expect("the private folder")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .find(|name| {
            name.ends_with(".part") && name.contains(".new-") && !name.starts_with("instructions")
        })
        .expect("the binding file's part");
    let live = part.split(".new-").next().unwrap_or_default().to_owned();
    private.join(live)
}

/// Whether an operation is unfinished on the root.
fn unfinished(root: &Path) -> bool {
    root.join("install").join("current.json").exists()
}

/// The next start that comes ready holds the phone with `instance.added`, as a Runtime holds an
/// entry that declares `start_paused` at its first start.
fn holds_phone_at_start(host: &FakeHost) {
    host.runtime
        .pauses_at_start
        .borrow_mut()
        .push((PHONE.to_owned(), ADDED_REASON.to_owned()));
}

/// An actingd still under the root: the stopped rule keeps a refused apply from being put back.
fn actingd_under(host: &FakeHost, root: &Path) {
    host.processes.borrow_mut().push(RunningImage {
        pid: 7_777,
        path: format!("{}\\runtime\\actingcommand-actingd.exe", root.display()),
        mcp_serve: false,
        parent_pid: None,
    });
}

/// Both files as before the command: the configuration's bytes `old`, no binding file.
fn assert_as_before(root: &Path, old: &[u8], label: &str) {
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        old,
        "{label}"
    );
    assert!(
        binding_file(root).is_none(),
        "{label}: {:?}",
        binding_rows(root)
    );
}

/// Both files new: the phone's entry starting paused and its row.
fn assert_both_new(root: &Path, label: &str) {
    let entry = entry_of(root, PHONE).unwrap_or_else(|| panic!("{label}: the phone's entry"));
    assert_eq!(entry["start_paused"], json!(true), "{label}: {entry}");
    assert!(binds_phone(root), "{label}: {:?}", binding_rows(root));
}

/// The hot operation's steps: both parts staged, the binding file swapped first, then the apply.
const HOT_STEPS: [(&str, &str); 5] = [
    ("stage_file", "config"),
    ("stage_file", "bindings"),
    ("swap_file", "bindings"),
    ("swap_file", "config"),
    ("apply_change", "-"),
];
/// The step of the configuration's swap in [`HOT_STEPS`].
const CONFIG_SWAP: usize = 4;

/// The rows of [`step_rows`] for the steps of [`HOT_STEPS`], each in its state of `states`.
fn hot_rows(states: [&str; 5]) -> Vec<(String, &'static str, String)> {
    HOT_STEPS
        .iter()
        .zip(states)
        .map(|(&(kind, on), state)| (String::from(kind), on, state.to_owned()))
        .collect()
}

/// Fix round 1: another hand's rewrite of the file at `path` (one more line end, so neither the
/// version before the command nor the operation's); the bytes it leaves.
fn rewrite(path: &Path) -> Vec<u8> {
    let mut bytes = fs::read(path).expect("the file another hand rewrites");
    bytes.extend_from_slice(b"\n");
    fs::write(path, &bytes).expect("another hand's write");
    bytes
}

/// A file's name, as the end of the paths an answer names it by.
fn name_of(path: &Path) -> String {
    path.file_name()
        .expect("a file name")
        .to_string_lossy()
        .into_owned()
}

/// Fix round 1 (ruling 62): the record of the answer's `files` (its top outcome's) whose path ends
/// with `name`.
fn file_record<'a>(line: &'a Value, name: &str) -> &'a Value {
    top_value(line, "files")
        .as_array()
        .and_then(|records| {
            records.iter().find(|record| {
                record["path"]
                    .as_str()
                    .is_some_and(|path| path.ends_with(name))
            })
        })
        .unwrap_or_else(|| panic!("a record of {name}: {line}"))
}

/// Fix round 1 (ruling 62): whether the first file the outcome `swap_not_reversed` in `line` names
/// is the one of `name`.
fn left_file_is(line: &Value, name: &str) -> bool {
    refusal_of(&line["outcome"], "swap_not_reversed")
        .and_then(|left| left["values"]["files"][0]["path"].as_str())
        .is_some_and(|path| path.ends_with(name))
}

/// The SHA-256 (lowercase hex) a journal's swap of the binding file puts in place.
fn binding_swap_sha256(journal: &Value) -> String {
    journal["steps"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .find(|step| step["kind"] == "swap_file" && step["intent"]["dst"] != CONFIG)
        })
        .and_then(|step| step["intent"]["sha256"].as_str())
        .unwrap_or_else(|| panic!("the binding file's swap: {journal}"))
        .to_owned()
}

/// The apply refused `unsupported_change` (a problem the restart path answers) once another hand
/// rewrote, after both swaps, the file `rewritten` names (from the root); `instance add`'s line and
/// exit code, and the bytes that hand left.
fn refused_after_another_hand(
    host: &FakeHost,
    root: &Path,
    rewritten: fn(&Path) -> PathBuf,
) -> (Value, u8, Vec<u8>) {
    let other = Rc::new(RefCell::new(Vec::new()));
    {
        let other = Rc::clone(&other);
        let watched = root.to_path_buf();
        *host.on_step.borrow_mut() = Some(Box::new(move |n| {
            if n == CONFIG_SWAP {
                *other.borrow_mut() = rewrite(&rewritten(&watched));
            }
        }));
    }
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Refused("unsupported_change"),
    ]);
    let (line, exit) = add(host, root);
    host.on_step.replace(None);
    let left = other.borrow().clone();
    (line, exit, left)
}

/// Fix round 1 (ruling 62): the refusal both cases end with: the apply's refusal, the operation
/// done with nothing unfinished, no restart; the id and the journal of the one operation written since
/// `before`.
fn ended_refused(
    host: &FakeHost,
    root: &Path,
    before: &[(String, Value)],
    line: &Value,
) -> (String, Value) {
    assert_eq!(top_code(line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    let refused = link_of(&line["outcome"], "instance_change_refused").expect("the refusal");
    assert_eq!(
        refused["values"]["instance_change_problem"], "unsupported_change",
        "{line}"
    );
    let written = new_replaces(root, before);
    assert_eq!(written.len(), 1, "{written:?}");
    let (id, journal) = written[0].clone();
    let evidence = &step_of(&journal, "apply_change")["evidence"];
    assert_eq!(evidence["put_back"], json!(false), "{journal}");
    assert!(!unfinished(root));
    assert_eq!(request_words(host), ["dry run", "apply"]);
    (id, journal)
}

#[test]
fn b1h2_t1_the_binding_file_is_swapped_before_the_configuration() {
    let temp = TempDir::new().expect("tempdir");
    for unwatched in [false, true] {
        let label = if unwatched { "unwatched" } else { "watched" };
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = running(temp.path(), &format!("hot-{label}"), &host, APPLIES);
        host.runtime.unwatches_added.set(unwatched);
        let before = journals(&root);
        // After each swap: whether the configuration has the phone and the file binds it.
        let seen = Rc::new(RefCell::new(Vec::new()));
        {
            let seen = Rc::clone(&seen);
            let watched = root.clone();
            *host.on_step.borrow_mut() = Some(Box::new(move |n| {
                if n == 3 || n == 4 {
                    seen.borrow_mut().push((
                        n,
                        entry_of(&watched, PHONE).is_some(),
                        binds_phone(&watched),
                    ));
                }
            }));
        }

        let (line, exit) = add(&host, &root);
        host.on_step.replace(None);
        assert_eq!(exit, 0, "{label}: {line}");
        assert_eq!(top_code(&line), "install_command_done", "{label}: {line}");
        assert_eq!(top_value(&line, "alias"), PHONE, "{label}: {line}");
        assert_eq!(
            step_names(&line),
            ["check_config", "dry_run", "apply"],
            "{label}: {line}"
        );
        // Ruling 42: the binding file first, then the configuration.
        assert_eq!(
            *seen.borrow(),
            [(3, false, true), (4, true, true)],
            "{label}"
        );
        // The dry run, then the apply of the new file's hash; nothing paused, closed or started.
        let new = file_hash(&root);
        assert_eq!(
            calls(&host),
            [format!("dry run {new}"), format!("apply {new}")],
            "{label}"
        );
        assert_eq!(
            host.runtime.pause_of(PHONE).as_deref(),
            Some(ADDED_REASON),
            "{label}"
        );
        assert!(host.runtime.global_pause.borrow().is_none(), "{label}");
        assert_both_new(&root, label);

        let written = new_replaces(&root, &before);
        assert_eq!(written.len(), 1, "{label}: {written:?}");
        let journal = &written[0].1;
        assert!(journal["inputs"]["hold"].is_null(), "{journal}");
        assert_eq!(step_rows(journal), rows_in(&HOT_STEPS, "done"), "{journal}");
        let applied = step_of(journal, "apply_change");
        assert_eq!(applied["intent"]["swap"], json!(4), "{applied}");
        assert_eq!(applied["intent"]["bindings_swap"], json!(3), "{applied}");
        assert_eq!(
            applied["evidence"]["verified"]["failed"],
            json!([]),
            "{applied}"
        );
        assert!(!unfinished(&root), "{label}");

        // Ruling 61: a handset its watch does not see is named for its self-check.
        if unwatched {
            assert_eq!(
                applied["evidence"]["verified"]["link"], "unwatched",
                "{applied}"
            );
            assert_eq!(
                line["next"],
                json!({"selfcheck": ["emu", "selfcheck", PHONE]}),
                "{line}"
            );
        } else {
            assert!(
                applied["evidence"]["verified"].get("link").is_none(),
                "{applied}"
            );
            assert!(line.get("next").is_none(), "{line}");
        }
    }
}

#[test]
fn b1h2_t2_a_refused_apply_puts_both_back_its_refusal_on_disk_first() {
    let temp = TempDir::new().expect("tempdir");
    // A refusal the restart does not answer: both files back, both swaps undone, no restart.
    let host = FakeHost::new(&temp.path().join("work-refused"));
    let root = running(temp.path(), "refused", &host, APPLIES);
    let old = fs::read(root.join(CONFIG)).expect("the configuration");
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Refused("candidate_invalid"),
    ]);
    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_code(&line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    assert_as_before(&root, &old, "refused");
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let journal = &written[0].1;
    assert_eq!(
        step_rows(journal),
        [
            ("stage_file".to_owned(), "config", "done".to_owned()),
            ("stage_file".to_owned(), "bindings", "done".to_owned()),
            ("swap_file".to_owned(), "bindings", "undone".to_owned()),
            ("swap_file".to_owned(), "config", "undone".to_owned()),
            ("apply_change".to_owned(), "-", "done".to_owned()),
        ],
        "{journal}"
    );
    let evidence = &step_of(journal, "apply_change")["evidence"];
    assert_eq!(evidence["put_back"], json!(true), "{journal}");
    assert_eq!(
        evidence["refused"]["values"]["instance_change_problem"], "candidate_invalid",
        "{journal}"
    );
    assert_eq!(request_words(&host), ["dry run", "apply"]);
    assert!(!unfinished(&root));

    // Ruling 36: the refusal on disk before anything is put back. An actingd still under the root
    // once the Runtime refused and went away stops the operation there: both files new.
    let host = FakeHost::new(&temp.path().join("work-recorded"));
    let root = running(temp.path(), "recorded", &host, APPLIES);
    let old = fs::read(root.join(CONFIG)).expect("the configuration");
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::RefusedThenGone("unsupported_change"),
    ]);
    actingd_under(&host, &root);
    let (line, exit) = add(&host, &root);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    assert!(unfinished(&root));
    assert_both_new(&root, "recorded");
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    let step = step_of(&written[0].1, "apply_change");
    assert_eq!(step["state"], "started", "{step}");
    assert_eq!(
        step["evidence"]["refused"]["values"]["instance_change_problem"], "unsupported_change",
        "{step}"
    );

    // `op resume` with no Runtime puts both back and ends with the refusal; `next` names the
    // command and the alias alone (ruling 52).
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
        refused["values"]["instance_change_problem"], "unsupported_change",
        "{resumed}"
    );
    assert_eq!(
        resumed["next"]["instance_add"],
        json!(["instance", "add", PHONE]),
        "{resumed}"
    );
    assert_as_before(&root, &old, "resumed");
    let journal = journal_now(&root, &id);
    assert_eq!(
        step_rows(&journal)
            .iter()
            .filter(|(kind, _, state)| kind == "swap_file" && state == "undone")
            .count(),
        2,
        "{journal}"
    );
    assert_eq!(
        step_of(&journal, "apply_change")["evidence"]["put_back"],
        json!(true),
        "{journal}"
    );
    assert!(!unfinished(&root));
    assert_eq!(request_words(&host), ["dry run", "apply"]);
}

#[test]
fn b1h2_t3_a_problem_the_restart_answers_takes_the_restart_with_the_same_parts() {
    let temp = TempDir::new().expect("tempdir");
    let cases = [
        (
            "dry run",
            vec![FakeChange::Refused("not_single_instance")],
            vec![
                "check_config",
                "dry_run",
                "swap",
                "pause_added",
                "alive",
                "release",
            ],
        ),
        (
            "apply",
            vec![
                FakeChange::Judged(Skip::Nothing),
                FakeChange::Refused("unsupported_change"),
            ],
            vec![
                "check_config",
                "dry_run",
                "apply",
                "swap",
                "pause_added",
                "alive",
                "release",
            ],
        ),
    ];
    for (index, (label, answers, steps)) in cases.into_iter().enumerate() {
        let host = FakeHost::new(&temp.path().join(format!("work-{index}")));
        let root = running(temp.path(), &format!("back-{index}"), &host, APPLIES);
        let before = journals(&root);
        holds_phone_at_start(&host);
        host.runtime.changes.borrow_mut().extend(answers);
        let (line, exit) = add(&host, &root);
        assert_eq!(exit, 0, "{label}: {line}");
        assert_eq!(top_code(&line), "install_command_done", "{label}: {line}");
        assert_eq!(step_names(&line), steps, "{label}: {line}");
        // The pair check-config judged.
        let checked = &step_named(&line, "check_config")["result"];
        let pair = (
            checked["file"].as_str().unwrap_or_default().to_owned(),
            checked["device_bindings"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        );
        let written = new_replaces(&root, &before);
        let restart = written
            .iter()
            .map(|(_, journal)| journal)
            .find(|journal| journal["inputs"]["hold"].is_string())
            .unwrap_or_else(|| panic!("{label}: the restart's journal: {written:?}"));
        assert_eq!(staged_parts(restart), pair, "{label}: {restart}");
        // The restart path's order: the configuration first.
        let swaps = step_rows(restart)
            .into_iter()
            .filter(|(kind, _, _)| kind == "swap_file")
            .map(|(_, on, _)| on)
            .collect::<Vec<_>>();
        assert_eq!(swaps, ["config", "bindings"], "{label}: {restart}");
        if label == "apply" {
            // Ruling 51: both put back first, from the same parts.
            let hot = written
                .iter()
                .map(|(_, journal)| journal)
                .find(|journal| journal["inputs"]["hold"].is_null())
                .unwrap_or_else(|| panic!("the hot journal: {written:?}"));
            assert_eq!(staged_parts(hot), pair, "{hot}");
            assert_eq!(
                step_rows(hot)
                    .iter()
                    .filter(|(kind, _, state)| kind == "swap_file" && state == "undone")
                    .count(),
                2,
                "{hot}"
            );
        } else {
            assert_eq!(written.len(), 1, "{label}: {written:?}");
        }
        assert_both_new(&root, label);
        assert_eq!(
            step_named(&line, "pause_added")["result"]["already_paused"],
            json!(true),
            "{label}: {line}"
        );
        assert_eq!(
            host.runtime.pause_of(PHONE).as_deref(),
            Some(ADDED_REASON),
            "{label}"
        );
        assert!(!unfinished(&root), "{label}");
    }
}

#[test]
fn b1h2_t4_a_runtime_that_refuses_a_handset_takes_the_restart_of_before() {
    let temp = TempDir::new().expect("tempdir");
    // A Runtime that declares 20: no dry run; the restart path as before.
    let host = FakeHost::new(&temp.path().join("work-20"));
    let root = running(temp.path(), "declares-20", &host, BEFORE);
    let before = journals(&root);
    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "swap", "pause_added", "alive", "release"],
        "{line}"
    );
    assert_eq!(
        step_named(&line, "pause_added")["result"]["set"],
        json!(true),
        "{line}"
    );
    let requests = normalized(&calls(&host));
    assert!(
        requests
            .iter()
            .all(|call| !call.starts_with("dry run") && !call.starts_with("apply")),
        "{requests:?}"
    );
    let added_pause = format!("pause {PHONE} {ADDED_REASON}");
    assert_eq!(
        requests.iter().filter(|call| **call == added_pause).count(),
        1,
        "{requests:?}"
    );
    let entry = entry_of(&root, PHONE).expect("the phone's entry");
    assert!(entry.get("start_paused").is_none(), "{entry}");
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let restart_steps = step_rows(&written[0].1);
    assert!(binds_phone(&root));

    // A Runtime that refuses the handset's dry run `unsupported_change`: after the dry run the
    // same requests but the pause of the new instance, which its start holds (ruling 33); the
    // restart's journal step for step the same; the entry the same but `start_paused`.
    let host = FakeHost::new(&temp.path().join("work-21"));
    let root = running(temp.path(), "declares-21", &host, APPLIES);
    let before = journals(&root);
    holds_phone_at_start(&host);
    host.runtime
        .changes
        .borrow_mut()
        .push_back(FakeChange::Refused("unsupported_change"));
    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 0, "{line}");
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
        "{line}"
    );
    let sent = normalized(&calls(&host));
    assert!(sent[0].starts_with("dry run sha256:"), "{sent:?}");
    let expected = requests
        .iter()
        .filter(|call| **call != added_pause)
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(sent[1..], expected[..], "{line}");
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(step_rows(&written[0].1), restart_steps, "{written:?}");
    let held = entry_of(&root, PHONE).expect("the phone's entry");
    let mut names = names_of(&entry);
    names.push("start_paused".to_owned());
    assert_eq!(names_of(&held), names, "{held}");
    assert!(binds_phone(&root));
    assert_eq!(host.runtime.pause_of(PHONE).as_deref(), Some(ADDED_REASON));
}

#[test]
fn b1h2_t5_op_resume_between_the_two_swaps_ends_consistent() {
    let temp = TempDir::new().expect("tempdir");
    // Stopped once the binding file alone is swapped: the Runtime running all along, or started
    // again meanwhile (it then holds the row of no handset, which binds nothing).
    for restarted in [false, true] {
        let label = if restarted { "restarted" } else { "running" };
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = running(temp.path(), &format!("between-{label}"), &host, APPLIES);
        let before = journals(&root);
        host.crash_after.set(Some(3));
        let (line, exit) = add(&host, &root);
        assert_ne!(exit, 0, "{label}: {line}");
        assert_eq!(
            top_code(&line),
            "install_operation_interrupted",
            "{label}: {line}"
        );
        assert!(entry_of(&root, PHONE).is_none(), "{label}");
        assert!(binds_phone(&root), "{label}");
        let written = new_replaces(&root, &before);
        assert_eq!(written.len(), 1, "{label}: {written:?}");
        let id = written[0].0.clone();
        if restarted {
            host.runtime.restart_restored();
        }

        let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
        assert_eq!(exit, 0, "{label}: {resumed}");
        assert_eq!(
            top_code(&resumed),
            "install_command_done",
            "{label}: {resumed}"
        );
        assert_both_new(&root, label);
        let new = file_hash(&root);
        assert_eq!(
            calls(&host),
            [format!("dry run {new}"), format!("apply {new}")],
            "{label}"
        );
        assert_eq!(
            host.runtime.pause_of(PHONE).as_deref(),
            Some(ADDED_REASON),
            "{label}"
        );
        assert_eq!(
            host.runtime.selection.borrow().as_deref(),
            Some(new.as_str()),
            "{label}"
        );
        let journal = journal_now(&root, &id);
        assert_eq!(
            step_rows(&journal),
            rows_in(&HOT_STEPS, "done"),
            "{label}: {journal}"
        );
        assert!(!unfinished(&root), "{label}");
    }

    // Stopped once both are swapped, the Runtime come up on both since: the apply is sent once,
    // answered as no change, and the change taken as applied.
    let host = FakeHost::new(&temp.path().join("work-both"));
    let root = running(temp.path(), "both", &host, APPLIES);
    let before = journals(&root);
    host.crash_after.set(Some(4));
    let (line, exit) = add(&host, &root);
    assert_ne!(exit, 0, "{line}");
    assert_both_new(&root, "both");
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    host.runtime.restart_restored();
    host.runtime.register(PHONE);
    host.runtime.pause_as(PHONE, ADDED_REASON);
    *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
    assert_eq!(exit, 0, "{resumed}");
    assert_eq!(top_code(&resumed), "install_command_done", "{resumed}");
    assert_both_new(&root, "both");
    assert_eq!(request_words(&host), ["dry run", "apply"]);
    let journal = journal_now(&root, &id);
    assert_eq!(
        step_rows(&journal),
        rows_in(&HOT_STEPS, "done"),
        "{journal}"
    );
    let evidence = &step_of(&journal, "apply_change")["evidence"];
    assert!(evidence.get("put_back").is_none(), "{journal}");
    assert_eq!(evidence["verified"]["failed"], json!([]), "{journal}");
    assert!(!unfinished(&root));
}

#[test]
fn b1h2_t6_undo_at_each_stop() {
    let temp = TempDir::new().expect("tempdir");
    // Stopped after the binding file's swap, and after both: `undo` puts both back.
    for stop in [3_usize, 4] {
        let host = FakeHost::new(&temp.path().join(format!("work-{stop}")));
        let root = running(temp.path(), &format!("stop-{stop}"), &host, APPLIES);
        let old = fs::read(root.join(CONFIG)).expect("the configuration");
        let before = journals(&root);
        host.crash_after.set(Some(stop));
        let (line, exit) = add(&host, &root);
        assert_ne!(exit, 0, "{stop}: {line}");
        let written = new_replaces(&root, &before);
        assert_eq!(written.len(), 1, "{stop}: {written:?}");
        assert_eq!(
            step_of(&written[0].1, "apply_change")["state"],
            "planned",
            "{stop}"
        );
        let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": written[0].0.clone()}));
        assert_eq!(exit, 0, "{stop}: {undone}");
        assert_eq!(
            top_code(&undone),
            "install_command_done",
            "{stop}: {undone}"
        );
        assert_as_before(&root, &old, &format!("stop {stop}"));
        assert!(!unfinished(&root), "{stop}");
        assert_eq!(request_words(&host), ["dry run"], "{stop}");
    }

    // The apply sent with no answer: refused `change_applied` while the Runtime runs, nothing
    // moved; both back once it stopped.
    let host = FakeHost::new(&temp.path().join("work-sent"));
    let root = running(temp.path(), "sent", &host, APPLIES);
    let old = fs::read(root.join(CONFIG)).expect("the configuration");
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Lost { applied: false },
    ]);
    let (line, exit) = add(&host, &root);
    assert_ne!(exit, 0, "{line}");
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    let halfway = (tree(&root), binding_rows(&root));
    let (refused, exit) = rescue_line(&host, &root, "undo", json!({"op": id.clone()}));
    assert_eq!(exit, 1, "{refused}");
    assert_eq!(
        top_value(&refused, "install_refusal"),
        "change_applied",
        "{refused}"
    );
    assert_eq!((tree(&root), binding_rows(&root)), halfway);
    host.runtime.running.set(false);
    let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
    assert_eq!(exit, 0, "{undone}");
    assert_as_before(&root, &old, "sent");
    assert!(!unfinished(&root));

    // A refusal recorded before the operation stopped: the apply took no effect, both back.
    let host = FakeHost::new(&temp.path().join("work-recorded"));
    let root = running(temp.path(), "recorded", &host, APPLIES);
    let old = fs::read(root.join(CONFIG)).expect("the configuration");
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::RefusedThenGone("unsupported_change"),
    ]);
    actingd_under(&host, &root);
    let (line, exit) = add(&host, &root);
    assert_ne!(exit, 0, "{line}");
    host.processes.borrow_mut().clear();
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": written[0].0.clone()}));
    assert_eq!(exit, 0, "{undone}");
    assert_as_before(&root, &old, "recorded");
    assert!(!unfinished(&root));
    assert_eq!(request_words(&host), ["dry run", "apply"]);
}

#[test]
fn b1h2_t7_a_binding_file_another_hand_changed_is_refused() {
    const OTHER: &[u8] = b"another hand's file";
    let temp = TempDir::new().expect("tempdir");

    // While check-config judges the candidate (its part staged): `bindings_changed` before the
    // operation opens, nothing journalled, nothing replaced.
    let host = FakeHost::new(&temp.path().join("work-before"));
    let root = running(temp.path(), "changed-before", &host, APPLIES);
    let old = fs::read(root.join(CONFIG)).expect("the configuration");
    let before = journals(&root);
    let hook: OnceHook = {
        let private = private_of(&root);
        Box::new(move || {
            fs::write(binding_path_from_part(&private), OTHER).expect("the other hand's file");
        })
    };
    *host.programs.on_check_config.borrow_mut() = Some(hook);
    let (line, exit) = add(&host, &root);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top_code(&line), "install_command_refused", "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "bindings_changed",
        "{line}"
    );
    assert_eq!(step_names(&line), ["check_config", "dry_run"], "{line}");
    assert!(new_replaces(&root, &before).is_empty());
    assert_eq!(fs::read(root.join(CONFIG)).expect("the configuration"), old);
    let file = binding_file(&root).expect("the other hand's file");
    assert_eq!(fs::read(file).expect("the binding file"), OTHER);
    assert_eq!(request_words(&host), ["dry run"]);
    assert!(!unfinished(&root));

    // After both parts are staged: the binding file's swap (the first) is refused, nothing of it
    // replaced, the configuration never swapped, the apply never sent.
    let host = FakeHost::new(&temp.path().join("work-during"));
    let root = running(temp.path(), "changed-during", &host, APPLIES);
    let old = fs::read(root.join(CONFIG)).expect("the configuration");
    let before = journals(&root);
    {
        let watched = root.clone();
        *host.on_step.borrow_mut() = Some(Box::new(move |n| {
            if n != 2 {
                return;
            }
            let (_, journal) = journals(&watched).pop().expect("the journal");
            let dst = journal["steps"]
                .as_array()
                .and_then(|steps| {
                    steps
                        .iter()
                        .find(|step| step["kind"] == "swap_file" && step["intent"]["dst"] != CONFIG)
                })
                .and_then(|step| step["intent"]["dst"].as_str().map(str::to_owned))
                .expect("the binding file's swap");
            fs::write(dst, OTHER).expect("the other hand's file");
        }));
    }
    let (line, exit) = add(&host, &root);
    host.on_step.replace(None);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    assert!(
        refusal_of(&line["outcome"], "bindings_changed").is_some(),
        "{line}"
    );
    assert_eq!(fs::read(root.join(CONFIG)).expect("the configuration"), old);
    let file = binding_file(&root).expect("the other hand's file");
    assert_eq!(fs::read(file).expect("the binding file"), OTHER);
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(
        step_of(&written[0].1, "apply_change")["state"],
        "planned",
        "{written:?}"
    );
    assert_eq!(request_words(&host), ["dry run"]);
    assert!(unfinished(&root));
}

#[test]
fn b1h2_t8_the_writer_lock_is_taken_once() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "lock", &host, APPLIES);
    // During the swaps another take is refused at once: the command holds the lock.
    let refused_during = Rc::new(Cell::new(None));
    {
        let refused_during = Rc::clone(&refused_during);
        let watched = root.clone();
        *host.on_step.borrow_mut() = Some(Box::new(move |n| {
            if n == 3 {
                let paths = Paths::resolve(&watched).expect("the root");
                refused_during.set(Some(
                    WriterLock::take(&paths, 0, InstallLocation::InstanceAdd).is_err(),
                ));
            }
        }));
    }
    let (line, exit) = add(&host, &root);
    host.on_step.replace(None);
    // A second take by the command would have waited its second and refused the command.
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert!(
        refusal_of(&line["outcome"], "writer_lock_failed").is_none(),
        "{line}"
    );
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "apply"],
        "{line}"
    );
    assert_eq!(refused_during.get(), Some(true));
    // Let go once it ended.
    let paths = Paths::resolve(&root).expect("the root");
    assert!(WriterLock::take(&paths, 0, InstallLocation::InstanceAdd).is_ok());
}

#[test]
fn b1h2_t9_an_ios_handset_takes_the_restart() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "ios", &host, APPLIES);
    *host.adb_listing.borrow_mut() = None;
    *host.runtime.registers_at_start.borrow_mut() = vec![IOS_PHONE.to_owned()];
    let (line, exit) = rescue_line(
        &host,
        &root,
        "instance add",
        json!({
            "alias": IOS_PHONE,
            "game": GAME,
            "server": SERVER,
            "handset": "ios",
            "device_key": key("513a"),
        }),
    );
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "swap", "pause_added", "alive", "release"],
        "{line}"
    );
    assert!(
        request_words(&host)
            .iter()
            .all(|call| call != "dry run" && call != "apply"),
        "{:?}",
        calls(&host)
    );
    let entry = entry_of(&root, IOS_PHONE).expect("the phone's entry");
    assert!(entry.get("start_paused").is_none(), "{entry}");
    assert_eq!(entry["device"]["system"], "ios", "{entry}");
    assert_eq!(
        host.runtime.pause_of(IOS_PHONE).as_deref(),
        Some(ADDED_REASON)
    );
}

#[test]
fn b1h2_t10_a_binding_file_another_hand_replaced_has_the_configuration_put_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "bindings-replaced", &host, APPLIES);
    let old = fs::read(root.join(CONFIG)).expect("the configuration");
    let before = journals(&root);
    // Between the swaps and the apply another hand writes the binding file again whole, as a
    // `devices bind` of another phone would (the operation's row read with it).
    let (line, exit, other) = refused_after_another_hand(&host, &root, |at| {
        binding_file(at).expect("the binding file")
    });
    assert_eq!(exit, 1, "{line}");
    let (id, journal) = ended_refused(&host, &root, &before, &line);
    assert_eq!(
        line["next"],
        json!({"undo": ["undo", id.clone()]}),
        "{line}"
    );

    // Ruling 62: the configuration put back all the same; that hand's binding file left, named. Its row
    // of the phone is the only one of that phone, which a start only notes.
    assert_eq!(fs::read(root.join(CONFIG)).expect("the configuration"), old);
    let file = binding_file(&root).expect("the other hand's binding file");
    let name = name_of(&file);
    assert_eq!(fs::read(&file).expect("the binding file"), other);
    assert!(left_file_is(&line, &name), "{line}");
    assert_eq!(
        step_rows(&journal),
        hot_rows(["done", "done", "done", "undone", "done"]),
        "{journal}"
    );
    // Both files as they are now: the configuration the one from before, the binding file that
    // hand's.
    let config = file_record(&line, CONFIG);
    assert_eq!(config["state"], "ok", "{line}");
    assert_eq!(
        config["actual_sha256"],
        format!("sha256:{}", sha256_hex(&old)),
        "{line}"
    );
    let bindings = file_record(&line, &name);
    assert_eq!(
        bindings["actual_sha256"],
        format!("sha256:{}", sha256_hex(&other)),
        "{line}"
    );

    // The undo named leaves both so: nothing of that hand's file is the operation's own.
    let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
    assert_eq!(exit, 0, "{undone}");
    assert_eq!(top_code(&undone), "install_command_done", "{undone}");
    assert_eq!(fs::read(root.join(CONFIG)).expect("the configuration"), old);
    assert_eq!(fs::read(&file).expect("the binding file"), other);
    assert!(!unfinished(&root));
}

#[test]
fn b1h2_t11_a_configuration_another_hand_replaced_leaves_both_files() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "config-replaced", &host, APPLIES);
    let old = fs::read(root.join(CONFIG)).expect("the configuration");
    let before = journals(&root);
    let (line, exit, other) = refused_after_another_hand(&host, &root, |at| at.join(CONFIG));
    assert_eq!(exit, 1, "{line}");
    let (id, journal) = ended_refused(&host, &root, &before, &line);

    // Ruling 62: both left: that hand's configuration, named; the operation's binding file.
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        other
    );
    assert!(left_file_is(&line, CONFIG), "{line}");
    assert!(binds_phone(&root), "{:?}", binding_rows(&root));
    let file = binding_file(&root).expect("the operation's binding file");
    let name = name_of(&file);
    let ours = binding_swap_sha256(&journal);
    assert_eq!(
        sha256_hex(&fs::read(&file).expect("the binding file")),
        ours
    );
    assert_eq!(
        step_rows(&journal),
        rows_in(&HOT_STEPS, "done"),
        "{journal}"
    );
    // Both files as they are now: that hand's configuration against the one from before, the
    // binding file the operation's, where there was none before.
    let config = file_record(&line, CONFIG);
    assert_eq!(config["state"], "sha256_mismatch", "{line}");
    assert_eq!(
        config["expected_sha256"],
        format!("sha256:{}", sha256_hex(&old)),
        "{line}"
    );
    assert_eq!(
        config["actual_sha256"],
        format!("sha256:{}", sha256_hex(&other)),
        "{line}"
    );
    let bindings = file_record(&line, &name);
    assert_eq!(
        bindings["actual_sha256"],
        format!("sha256:{ours}"),
        "{line}"
    );
    assert!(bindings["expected_sha256"].is_null(), "{line}");

    // Hot slice 5 fix round 1: that configuration has the phone's entry and the file its row, so nothing
    // is named to do, and an undo, which would take the row away from beside the entry, is refused: both
    // files as they are.
    assert_eq!(line["pair"]["in_configuration"], json!(true), "{line}");
    assert_eq!(line["pair"]["in_device_bindings"], json!(true), "{line}");
    assert!(line.get("next").is_none(), "{line}");
    let (undone, exit) = rescue_line(&host, &root, "undo", json!({"op": id}));
    assert_eq!(exit, 1, "{undone}");
    assert_eq!(
        top_value(&undone, "install_refusal"),
        "swap_not_reversed",
        "{undone}"
    );
    assert_eq!(undone["pair"]["in_configuration"], json!(true), "{undone}");
    assert_eq!(
        undone["pair"]["in_device_bindings"],
        json!(false),
        "{undone}"
    );
    assert!(binds_phone(&root), "{:?}", binding_rows(&root));
    assert_eq!(
        fs::read(root.join(CONFIG)).expect("the configuration"),
        other
    );
    assert!(!unfinished(&root));
}

#[test]
fn b1h2_t12_a_stop_after_the_configuration_is_put_back_resumes_to_the_refusal() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "put-back-once", &host, APPLIES);
    let old = fs::read(root.join(CONFIG)).expect("the configuration");
    let before = journals(&root);
    host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Refused("unsupported_change"),
    ]);
    // Stopped once the configuration's swap is put back and recorded undone.
    host.crash_after_undone.set(Some(CONFIG_SWAP));
    let (line, exit) = add(&host, &root);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    assert!(unfinished(&root));

    // Ruling 63: there the configuration is the old one and the binding file still has the phone's
    // row (put back the other way round, this stop would leave no row).
    assert_eq!(fs::read(root.join(CONFIG)).expect("the configuration"), old);
    assert!(entry_of(&root, PHONE).is_none());
    assert!(binds_phone(&root), "{:?}", binding_rows(&root));
    let written = new_replaces(&root, &before);
    assert_eq!(written.len(), 1, "{written:?}");
    let id = written[0].0.clone();
    assert_eq!(
        step_rows(&written[0].1),
        hot_rows(["done", "done", "done", "undone", "started"]),
        "{written:?}"
    );

    // `op resume` puts the binding file back too and ends with the apply's refusal.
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
        refused["values"]["instance_change_problem"], "unsupported_change",
        "{resumed}"
    );
    assert_eq!(
        resumed["next"]["instance_add"],
        json!(["instance", "add", PHONE]),
        "{resumed}"
    );
    assert_as_before(&root, &old, "resumed");
    let journal = journal_now(&root, &id);
    assert_eq!(
        step_rows(&journal),
        hot_rows(["done", "done", "undone", "undone", "done"]),
        "{journal}"
    );
    assert_eq!(
        step_of(&journal, "apply_change")["evidence"]["put_back"],
        json!(true),
        "{journal}"
    );
    assert!(!unfinished(&root));
    assert_eq!(request_words(&host), ["dry run", "apply"]);
}

#[test]
fn b1h2_t14_files_put_back_by_hand_end_the_refused_apply() {
    let temp = TempDir::new().expect("tempdir");
    for bindings_too in [false, true] {
        let label = if bindings_too { "both" } else { "config" };
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = running(temp.path(), label, &host, APPLIES);
        let old = fs::read(root.join(CONFIG)).expect("the configuration");
        let before = journals(&root);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Lost { applied: false },
        ]);
        let (line, exit) = add(&host, &root);
        assert_ne!(exit, 0, "{label}: {line}");
        assert_both_new(&root, label);
        let (id, journal) = new_replaces(&root, &before)[0].clone();
        // A person copies the kept configuration back; with `bindings_too` the new binding file, of
        // which there was none before, is taken away too.
        let kept = journal["inputs"]["backup"].as_str().expect("the kept file");
        fs::copy(kept, root.join(CONFIG)).expect("copied back by hand");
        if bindings_too {
            let file = binding_file(&root).expect("the binding file");
            fs::rename(&file, file.with_extension("elsewhere")).expect("taken away by hand");
        }

        let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
        assert_eq!(exit, 1, "{label}: {resumed}");
        assert_eq!(
            top_value(&resumed, "install_refusal"),
            "config_refused_by_target",
            "{label}: {resumed}"
        );
        assert!(
            refusal_of(&resumed["outcome"], "swap_not_reversed").is_none(),
            "{label}: {resumed}"
        );
        assert_as_before(&root, &old, label);
        let journal = journal_now(&root, &id);
        assert_eq!(
            step_rows(&journal),
            hot_rows(["done", "done", "undone", "undone", "done"]),
            "{label}: {journal}"
        );
        assert!(!unfinished(&root), "{label}");
    }
}

#[test]
fn b1h2_t15_a_configuration_changed_between_the_two_swaps_has_the_binding_file_put_back() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = running(temp.path(), "base-changed", &host, APPLIES);
    let before = journals(&root);
    host.crash_after.set(Some(3));
    let (line, exit) = add(&host, &root);
    assert_ne!(exit, 0, "{line}");
    assert!(binds_phone(&root), "{:?}", binding_rows(&root));
    let id = new_replaces(&root, &before)[0].0.clone();
    let other = rewrite(&root.join(CONFIG));

    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
    assert_eq!(exit, 1, "{resumed}");
    assert_eq!(
        top_value(&resumed, "install_refusal"),
        "config_base_changed",
        "{resumed}"
    );
    // That hand's configuration whole, the binding file as before the command, nothing applied or
    // under way.
    assert_as_before(&root, &other, "base-changed");
    let journal = journal_now(&root, &id);
    assert_eq!(
        step_rows(&journal),
        hot_rows(["done", "done", "undone", "planned", "planned"]),
        "{journal}"
    );
    assert_eq!(request_words(&host), ["dry run"]);
    assert!(!unfinished(&root));
}

#[test]
fn b1h2_t16_op_resume_with_no_runtime_ends_with_both_files_as_before() {
    let temp = TempDir::new().expect("tempdir");
    // The kept configuration copied back, or the new binding file, of which there was none before,
    // taken away.
    for (label, refusal) in [
        ("config", "config_base_changed"),
        ("bindings", "bindings_changed"),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = running(temp.path(), label, &host, APPLIES);
        let old = fs::read(root.join(CONFIG)).expect("the configuration");
        let before = journals(&root);
        host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Lost { applied: false },
        ]);
        let (line, exit) = add(&host, &root);
        assert_ne!(exit, 0, "{label}: {line}");
        assert_both_new(&root, label);
        let (id, journal) = new_replaces(&root, &before)[0].clone();
        host.runtime.running.set(false);
        if label == "config" {
            let kept = journal["inputs"]["backup"].as_str().expect("the kept file");
            fs::copy(kept, root.join(CONFIG)).expect("copied back by hand");
        } else {
            let file = binding_file(&root).expect("the binding file");
            fs::rename(&file, file.with_extension("elsewhere")).expect("taken away by hand");
        }

        let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
        assert_eq!(exit, 1, "{label}: {resumed}");
        assert_eq!(
            top_value(&resumed, "install_refusal"),
            refusal,
            "{label}: {resumed}"
        );
        assert!(
            refusal_of(&resumed["outcome"], "swap_not_reversed").is_none(),
            "{label}: {resumed}"
        );
        assert_eq!(
            resumed["next"],
            json!({"start": ["up"]}),
            "{label}: {resumed}"
        );
        assert_as_before(&root, &old, label);
        let journal = journal_now(&root, &id);
        assert_eq!(
            step_rows(&journal),
            hot_rows(["done", "done", "undone", "undone", "done"]),
            "{label}: {journal}"
        );
        assert!(!unfinished(&root), "{label}");
        assert_eq!(request_words(&host), ["dry run", "apply"], "{label}");
    }
}

#[test]
fn b1h2_t13_the_link_is_read_from_the_fact_snapshot_by_instance_id() {
    let id =
        |text: &str| -> InstanceId { serde_json::from_value(json!(text)).expect("an instance id") };
    let record = |scope: RuntimeFactScope, name: &str, value: FactValue| RuntimeFactRecord {
        scope,
        key: name.to_owned(),
        value,
        observed_at_unix_ms: 1_800_000_000_000,
        source: OriginModule::Runtime,
        ttl_ms: None,
    };
    let unwatched = DeviceLinkState::Unwatched.as_str();
    let selection = key("513c");
    let records = [
        // A handset's link as the Runtime records it (`contracts/runtime-fact-store.md`), its key
        // spelled as there.
        record(
            RuntimeFactScope::Instance {
                instance_id: id(ID_B),
            },
            "device.link",
            FactValue::String(unwatched.to_owned()),
        ),
        // Another fact of an instance, and a link of no instance: neither is a handset's link.
        record(
            RuntimeFactScope::Instance {
                instance_id: id(ID_A),
            },
            "device.connected",
            FactValue::Boolean(false),
        ),
        record(
            RuntimeFactScope::Runtime,
            "device.link",
            FactValue::String(DeviceLinkState::Device.as_str().to_owned()),
        ),
        record(
            RuntimeFactScope::Runtime,
            "config.selection",
            FactValue::RecordList(vec![BTreeMap::from([(
                "config_sha256".to_owned(),
                FactScalar::String(selection.clone()),
            )])]),
        ),
    ];
    let seen = config_seen(&records).expect("the configuration facts");
    // By the instance id as the configuration and the journal spell it.
    assert_eq!(
        seen.links.get(ID_B).map(String::as_str),
        Some(unwatched),
        "{seen:?}"
    );
    assert_eq!(seen.links.len(), 1, "{seen:?}");
    assert_eq!(
        seen.selection.as_deref(),
        Some(selection.as_str()),
        "{seen:?}"
    );
}
