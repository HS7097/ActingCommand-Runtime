// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 hot slice 5 (since 0.12.198; contracts/install-cli.md, "The applications of one
// phone"): the rescue module's `instance add --device-group` and `instance remove` of the applications
// of one Android phone while the Runtime runs. Every root has two emulator applications and a phone
// adb lists; the fake Runtime judges each file against the one it runs on as the real one does
// (`judge`): one entry's change alone, the smallest id of a group its device's key, which no change
// moves, and, of an apply, the private binding file as it stands. The helpers are `gate_513_b1_3b`'s.
// - `hot5_t1_an_application_that_joins_a_phone_gets_the_larger_id`: beside one whose id no clock
//   reaches, a second and a third application are each added with one dry run and one apply, under an
//   id larger than every other of the phone;
// - `hot5_t2_a_phone_that_is_not_free_restarts_nothing_and_says_who_has_it`: an addition and a removal
//   refused while another application runs, is taken over, or runs a battle out: who, by which hold and
//   until when, the hand-back named for the takeover alone, both files as before, no restart; a removal
//   of the application held itself says the same with nothing sent;
// - `hot5_t3_a_removed_application_takes_its_binding_row_with_it`: check-config judges both parts, both
//   files are in place before the apply, the other application is not touched; then the last one;
// - `hot5_t4_a_swap_that_fails_leaves_both_files_as_before`: the binding file's swap, the second, fails
//   halfway, and is refused for another hand's change: the configuration is the one from before again,
//   the binding file too, or that hand's; `undo`, and `op resume`, end it with nothing held; stopped
//   between the two swaps, `undo` puts both back and `op resume` goes on to the end;
// - `hot5_t5_a_refused_removal_puts_the_binding_row_back_first`: stopped between the two put-backs, the
//   row is back and the entry not yet; `op resume` puts it back too; a binding file another hand
//   replaced meanwhile leaves both files, named;
// - `hot5_t6_an_addition_that_gives_the_first_application_its_group_restarts_once`: the entry alone on
//   the phone names no group: the candidate gives it the asked one, the Runtime answers that this is no
//   single instance's change, and one restart puts both in place; what was written is named;
// - `hot5_t7_the_application_the_others_are_keyed_by_leaves_by_the_restart_named`: refused naming
//   `config replace` of the candidate, which takes the row out with the entry.
// The machine is the fake host of `fixture.rs`: no device, no emulator, no sleep; every root is a
// temporary folder with neutral files, every serial and id made up.

use super::fixture::{FakeHost, sha256_hex, write_json};
use super::gate_513_b1_3b::{
    APPLIES, TARGET, config_of, file_hash, journal_of, journals, link_of, new_journals,
    request_words, rescue_line, running, step_kinds, step_named, step_names, step_of, top_code,
    top_value, unfinished,
};
use actingcommand_contract::InstanceId;
use actingcommand_lab_ops::devices::{AcibCall, AcibRun, AdbRun, Against, ListRequest};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tempfile::TempDir;

const CONFIG: &str = "actingd.config.json";
const GAME: &str = "neutral-game";
const SERVER: &str = "neutral-server";
const APPLICATION: &str = "neutral.application";
/// The applications of the phone, in the order the tests add them.
const FIRST: &str = "neutral.first";
const SECOND: &str = "neutral.second";
const THIRD: &str = "neutral.third";
const GROUP: &str = "device.phone";
const LISTING: &str = "List of devices attached\n\
    NEUTRALSERIAL0515      device usb:1-1 model:Neutral_Phone transport_id:7\n\n";
/// An instance id of a first half no clock reaches.
const FAR_ID: &str = "instance_f0000000000000000000000000000000";
const ADDED: &str = "instance.added";
const REMOVING: &str = "instance.removing";
/// A takeover's hold, its deadline, and the Runtime's own under which a battle runs out.
const TAKEOVER: &str = "lab-takeover-1900000000000";
const DUE: u64 = 1_900_000_000_000;
const RUNNING_OUT: &str = "takeover.running_out";
/// The steps of a handset's removal: the pause, the two stages, then these.
const CONFIG_SWAP: usize = 4;
const BINDINGS_SWAP: usize = 5;

/// What the fake Runtime runs on, and what an apply is refused for while it is there.
struct Runs {
    config: Value,
    in_the_way: Option<Value>,
}

/// The entries of `config`, by alias.
fn entries_of(config: &Value) -> BTreeMap<String, Value> {
    config["instances"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| {
            let alias = entry["alias"].as_str().unwrap_or_default().to_owned();
            (alias, entry.clone())
        })
        .collect()
}

/// The aliases and ids of the entries of `alias`'s device group in `entries`, but its own.
fn others_of(entries: &BTreeMap<String, Value>, alias: &str) -> Vec<(String, String)> {
    let group = &entries[alias]["device_group"];
    entries
        .iter()
        .filter(|(other, entry)| {
            other.as_str() != alias && !group.is_null() && entry["device_group"] == *group
        })
        .map(|(other, entry)| {
            let id = entry["instance_id"].as_str().unwrap_or_default().to_owned();
            (other.clone(), id)
        })
        .collect()
}

/// The refusal of a change of `alias` with `problem`, naming `keys` and the other applications.
fn refusal(problem: &str, alias: &str, keys: Value, others: &[(String, String)]) -> Value {
    let aliases = others.iter().map(|(alias, _)| alias).collect::<Vec<_>>();
    json!({
        "instance_change_problem": problem,
        "alias": alias,
        "keys": keys,
        "aliases": aliases,
    })
}

/// The change `file` makes of `in_use`, as the Runtime judges it (contracts/runtime-interface.md, "The
/// applications of one phone"): the alias removed, none for one added, or its refusal.
fn judged(in_use: &Value, file: &Value) -> Result<Option<String>, Value> {
    let (was, is) = (entries_of(in_use), entries_of(file));
    let differing = was
        .keys()
        .chain(is.keys())
        .filter(|alias| was.get(*alias) != is.get(*alias))
        .cloned()
        .collect::<BTreeSet<_>>();
    let members = |alias: &String| match (was.get(alias), is.get(alias)) {
        (Some(Value::Object(was)), Some(Value::Object(is))) => was
            .keys()
            .chain(is.keys())
            .filter(|member| was.get(*member) != is.get(*member))
            .map(|member| format!("instances[{alias}].{member}"))
            .collect::<BTreeSet<_>>(),
        _ => BTreeSet::from([format!("instances[{alias}]")]),
    };
    let keys = differing.iter().flat_map(members).collect::<Vec<_>>();
    let mut changed = differing.iter();
    let (Some(alias), None) = (changed.next(), changed.next()) else {
        return Err(json!({"instance_change_problem": "not_single_instance", "keys": keys}));
    };
    // Whether the id of `alias` is the smallest of its group in `entries`, so the key of the others.
    let keys_others = |entries: &BTreeMap<String, Value>| {
        let own = entries[alias]["instance_id"].as_str().unwrap_or_default();
        let others = others_of(entries, alias);
        let keys = !others.is_empty() && others.iter().all(|(_, id)| own < id.as_str());
        keys.then_some(others)
    };
    match (was.contains_key(alias), is.contains_key(alias)) {
        (false, _) => match keys_others(&is) {
            Some(others) => Err(refusal(
                "other_instances_affected",
                alias,
                json!([format!("instances[{alias}].instance_id")]),
                &others,
            )),
            None => Ok(None),
        },
        (true, false) => match keys_others(&was) {
            Some(others) => Err(refusal(
                "unsupported_change",
                alias,
                json!([format!("instances[{alias}].device_group")]),
                &others,
            )),
            None => Ok(Some(alias.clone())),
        },
        (true, true) => Err(refusal("unsupported_change", alias, json!(keys), &[])),
    }
}

/// The fake Runtime of `host` judging every file as [`judged`] does, from the configuration of `root`
/// on; an apply too by what is in the way and by the private binding file as it is then.
fn judge(host: &FakeHost, root: &Path) -> Rc<RefCell<Runs>> {
    let runs = Rc::new(RefCell::new(Runs {
        config: config_of(root),
        in_the_way: None,
    }));
    let own = Rc::clone(&runs);
    let watched = root.to_path_buf();
    *host.runtime.change_judge.borrow_mut() = Some(Box::new(move |file: &Value, dry_run: bool| {
        let mut runs = own.borrow_mut();
        let removed = judged(&runs.config, file)?;
        if dry_run {
            return Ok(removed);
        }
        if let Some(values) = &runs.in_the_way {
            return Err(values.clone());
        }
        // Every handset bound, and no row of another alias.
        let handsets = entries_of(file)
            .into_iter()
            .filter(|(_, entry)| entry["device"]["kind"] == "handset")
            .map(|(alias, _)| alias)
            .collect::<BTreeSet<_>>();
        if BTreeSet::from_iter(bound(&watched)) != handsets {
            return Err(json!({"instance_change_problem": "candidate_invalid"}));
        }
        runs.config = file.clone();
        Ok(removed)
    }));
    runs
}

/// A root of [`running`] whose Runtime runs two emulator applications, the first naming a startup
/// package a handset may be added `--like`, its game root declaring [`APPLICATION`], and whose adb
/// lists one phone.
fn phone_root(base: &Path, name: &str, host: &FakeHost) -> PathBuf {
    let root = running(base, name, host, APPLIES);
    let packs = base.join(format!("{name}-packs"));
    let mut config = config_of(&root);
    config["standard_packs"] = json!({"root": packs});
    // A second take of the writer lock by one command would wait this long and fail.
    config["install"] = json!({"lock_wait_ms": 1000});
    config["instances"][0]["startup_package"] = json!("neutral-startup");
    write_json(&root.join(CONFIG), &config);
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
            "servers": {SERVER: {"application_id": APPLICATION}},
        }),
    );
    *host.adb_listing.borrow_mut() = Some(LISTING.to_owned());
    *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
    root
}

fn state_of(root: &Path) -> PathBuf {
    actingcommand_lab_ops::locate::configured_state_root(&root.join(CONFIG))
        .expect("the configured state root")
}

/// The key `devices` lists the phone by under the installation's own secret.
fn phone_key(root: &Path) -> String {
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
        .expect("the phone's key")
        .to_owned()
}

/// `instance add <alias> --handset android` of the listed phone, `--like` the first emulator, in `group`
/// when one is given.
fn add(host: &FakeHost, root: &Path, alias: &str, group: Option<&str>) -> (Value, u8) {
    let mut params = json!({
        "alias": alias,
        "game": GAME,
        "server": SERVER,
        "handset": "android",
        "device_key": phone_key(root),
        "touch_backend": "adb_shell_input",
        "capture_backend": "adb",
        "like": TARGET,
    });
    if let Some(group) = group {
        params["device_group"] = json!(group);
    }
    rescue_line(host, root, "instance add", params)
}

/// [`add`] in [`GROUP`] without a restart, its pause then lifted by a person; the Runtime knows its id.
fn joined(host: &FakeHost, root: &Path, alias: &str) {
    let (line, exit) = add(host, root, alias, Some(GROUP));
    assert_eq!(exit, 0, "{alias}: {line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "apply"],
        "{alias}: {line}"
    );
    resumed_by_hand(host, alias);
    host.runtime
        .instance_ids
        .borrow_mut()
        .insert(alias.to_owned(), id_of(root, alias));
}

fn remove(host: &FakeHost, root: &Path, alias: &str) -> (Value, u8) {
    rescue_line(host, root, "instance remove", json!({"alias": alias}))
}

fn resumed_by_hand(host: &FakeHost, alias: &str) {
    for instance in host.runtime.instances.borrow_mut().iter_mut() {
        if instance.alias == alias {
            instance.pause = None;
        }
    }
}

fn entry_of(root: &Path, alias: &str) -> Value {
    entries_of(&config_of(root))
        .remove(alias)
        .unwrap_or_else(|| panic!("the entry of {alias}"))
}

fn id_of(root: &Path, alias: &str) -> String {
    entry_of(root, alias)["instance_id"]
        .as_str()
        .expect("an instance id")
        .to_owned()
}

/// The private binding file of the root: the one `.json` file of its private folder.
fn binding_file(root: &Path) -> PathBuf {
    fs::read_dir(actingcommand_lab_ops::devices::private_folder(&state_of(
        root,
    )))
    .expect("the private folder")
    .flatten()
    .map(|entry| entry.path())
    .find(|path| {
        path.extension()
            .is_some_and(|extension| extension == "json")
    })
    .expect("the binding file")
}

/// The aliases the private binding file binds, in its order.
fn bound(root: &Path) -> Vec<String> {
    let bytes = fs::read(binding_file(root)).expect("the binding file");
    let document: Value = serde_json::from_slice(&bytes).expect("JSON");
    document["bindings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["alias"].as_str().map(str::to_owned))
        .collect()
}

/// The bytes of the two files: the configuration's and the binding file's.
fn both_files(root: &Path) -> (Vec<u8>, Vec<u8>) {
    (
        fs::read(root.join(CONFIG)).expect("the configuration"),
        fs::read(binding_file(root)).expect("the binding file"),
    )
}

/// How often the Runtime was stopped.
fn restarts(host: &FakeHost) -> usize {
    request_words(host)
        .iter()
        .filter(|call| *call == "shutdown")
        .count()
}

/// The requests asked since the first `asked` ones, their hashes left out.
fn since(host: &FakeHost, asked: usize) -> Vec<String> {
    request_words(host).split_off(asked)
}

/// The one operation on the configuration written since `before` (a restart's release writes its own).
fn the_operation(root: &Path, before: &[(String, Value)]) -> (String, Value) {
    let mut written = new_journals(root, before);
    written.retain(|(_, journal)| journal["kind"] == "config_replace");
    assert_eq!(written.len(), 1, "{written:?}");
    written.into_iter().next().expect("the operation")
}

/// The file each swap of a journal puts in place, in order: the configuration's name, or the path of
/// the binding file.
fn swapped(journal: &Value) -> Vec<String> {
    journal["steps"]
        .as_array()
        .expect("the steps")
        .iter()
        .filter(|step| step["kind"] == "swap_file")
        .map(|step| {
            step["intent"]["dst"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// The parameters `--device-bindings` of the check-configs run since the first `ran` programs.
fn bindings_checked(host: &FakeHost, ran: usize) -> Vec<String> {
    host.log
        .borrow()
        .iter()
        .skip(ran)
        .filter(|line| line.contains(" check-config "))
        .map(|line| {
            line.split_once(" --device-bindings ")
                .map(|(_, after)| after.split(" --").next().unwrap_or_default())
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

#[test]
fn hot5_t1_an_application_that_joins_a_phone_gets_the_larger_id() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = phone_root(temp.path(), "larger", &host);
    let runs = judge(&host, &root);
    joined(&host, &root, FIRST);
    // The first one's id as another installation, or a clock ahead of this one, minted it.
    let mut config = config_of(&root);
    config["instances"][2]["instance_id"] = json!(FAR_ID);
    write_json(&root.join(CONFIG), &config);
    *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
    runs.borrow_mut().config = config;

    let mut largest = FAR_ID.to_owned();
    for alias in [SECOND, THIRD] {
        let asked = request_words(&host).len();
        joined(&host, &root, alias);
        // Asked once and applied once: no refusal in between, no restart.
        assert_eq!(since(&host, asked), ["dry run", "apply"], "{alias}");
        let id = id_of(&root, alias);
        assert!(id > largest, "{alias}: {id} after {largest}");
        assert!(
            serde_json::from_value::<InstanceId>(json!(id)).is_ok(),
            "{alias}: {id}"
        );
        largest = id;
    }
    assert_eq!(id_of(&root, FIRST), FAR_ID);
    assert_eq!(bound(&root), [FIRST, SECOND, THIRD]);
    assert_eq!(restarts(&host), 0);
}

#[test]
fn hot5_t2_a_phone_that_is_not_free_restarts_nothing_and_says_who_has_it() {
    let temp = TempDir::new().expect("tempdir");
    let refused = json!({
        "instance_change_problem": "instance_not_quiet",
        "alias": SECOND,
        "aliases": [FIRST],
    });
    let with_hold = |hold: &str| {
        let mut refused = refused.clone();
        refused["hold_reason"] = json!(hold);
        refused["due_at_unix_ms"] = json!(DUE);
        refused
    };
    let hand_back = json!(["handback", FIRST, "--takeover", TAKEOVER]);
    let cases = [
        ("runs", refused.clone(), None, None),
        (
            "taken-over",
            with_hold(TAKEOVER),
            Some(TAKEOVER),
            Some(hand_back),
        ),
        ("runs-out", with_hold(RUNNING_OUT), Some(RUNNING_OUT), None),
    ];
    for (case, values, hold, hand_back) in cases {
        for removes in [false, true] {
            let label = format!("{case}-{}", if removes { "remove" } else { "add" });
            let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
            let root = phone_root(temp.path(), &label, &host);
            let runs = judge(&host, &root);
            joined(&host, &root, FIRST);
            if removes {
                joined(&host, &root, SECOND);
            }
            let old = both_files(&root);
            let asked = request_words(&host).len();
            runs.borrow_mut().in_the_way = Some(values.clone());

            let (line, exit) = if removes {
                remove(&host, &root, SECOND)
            } else {
                add(&host, &root, SECOND, Some(GROUP))
            };
            assert_eq!(exit, 1, "{label}: {line}");
            assert_eq!(
                top_value(&line, "install_refusal"),
                "config_refused_by_target",
                "{label}: {line}"
            );
            // Who has the phone, by which hold and until when, as the Runtime named it.
            let waiting = &line["waiting_for"];
            assert_eq!(waiting["aliases"], json!([FIRST]), "{label}: {line}");
            assert_eq!(
                waiting.get("hold_reason"),
                hold.map(|hold| json!(hold)).as_ref(),
                "{label}: {line}"
            );
            assert_eq!(
                waiting.get("due_at_unix_ms"),
                hold.map(|_| json!(DUE)).as_ref(),
                "{label}: {line}"
            );
            assert!(
                waiting["note"]
                    .as_str()
                    .is_some_and(|note| !note.is_empty()),
                "{label}: {line}"
            );
            // The ways on: the command again, and the hand-back where somebody holds it.
            let (name, words) = if removes {
                ("instance_remove", json!(["instance", "remove", SECOND]))
            } else {
                ("instance_add", json!(["instance", "add", SECOND]))
            };
            let mut next = json!({ name: words });
            if let Some(hand_back) = &hand_back {
                next["handback"] = hand_back.clone();
            }
            assert_eq!(line["next"], next, "{label}: {line}");
            // Nothing is left of it: both files as before, nothing held, nothing restarted.
            assert_eq!(both_files(&root), old, "{label}");
            assert_eq!(restarts(&host), 0, "{label}");
            assert_eq!(host.runtime.pause_of(FIRST), None, "{label}");
            assert_eq!(host.runtime.pause_of(SECOND), None, "{label}");
            assert!(!unfinished(&root), "{label}");
            let expected = if removes {
                vec![
                    "dry run".to_owned(),
                    format!("pause {SECOND} {REMOVING}"),
                    "apply".to_owned(),
                    format!("resume {SECOND}"),
                ]
            } else {
                vec!["dry run".to_owned(), "apply".to_owned()]
            };
            assert_eq!(since(&host, asked), expected, "{label}");
        }
    }

    // The application to remove is held itself, by the takeover of its whole phone.
    let host = FakeHost::new(&temp.path().join("work-held"));
    let root = phone_root(temp.path(), "held", &host);
    judge(&host, &root);
    joined(&host, &root, FIRST);
    joined(&host, &root, SECOND);
    host.runtime.pause_until(SECOND, TAKEOVER, DUE);
    let old = both_files(&root);
    let before = journals(&root);
    let asked = request_words(&host).len();
    let (line, exit) = remove(&host, &root, SECOND);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(line["waiting_for"]["aliases"], json!([SECOND]), "{line}");
    assert_eq!(line["waiting_for"]["hold_reason"], TAKEOVER, "{line}");
    assert_eq!(line["waiting_for"]["due_at_unix_ms"], json!(DUE), "{line}");
    assert_eq!(
        line["next"],
        json!({
            "handback": ["handback", SECOND, "--takeover", TAKEOVER],
            "instance_remove": ["instance", "remove", SECOND],
        }),
        "{line}"
    );
    assert_eq!(since(&host, asked), ["dry run"]);
    assert_eq!(both_files(&root), old);
    assert!(new_journals(&root, &before).is_empty());
    assert_eq!(host.runtime.pause_of(SECOND).as_deref(), Some(TAKEOVER));
}

#[test]
fn hot5_t3_a_removed_application_takes_its_binding_row_with_it() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = phone_root(temp.path(), "row", &host);
    judge(&host, &root);
    joined(&host, &root, FIRST);
    joined(&host, &root, SECOND);
    let before = journals(&root);
    let asked = request_words(&host).len();
    let ran = host.log.borrow().len();

    let (line, exit) = remove(&host, &root, SECOND);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    assert_eq!(
        step_names(&line),
        ["check_config", "dry_run", "pause", "apply"],
        "{line}"
    );
    // check-config judged the two parts together.
    let part = step_named(&line, "check_config")["result"]["device_bindings"]
        .as_str()
        .expect("the binding file's part")
        .to_owned();
    assert_eq!(bindings_checked(&host, ran), [part]);
    // The entry and the row, both in place when the Runtime was asked (`judge` refuses it otherwise).
    assert!(!entries_of(&config_of(&root)).contains_key(SECOND));
    assert_eq!(bound(&root), [FIRST]);
    let (id, journal) = the_operation(&root, &before);
    assert_eq!(
        step_kinds(&journal),
        [
            ("pause", "done"),
            ("stage_file", "done"),
            ("stage_file", "done"),
            ("swap_file", "done"),
            ("swap_file", "done"),
            ("apply_change", "done"),
        ],
        "{journal}"
    );
    // The configuration first: a stop between the two leaves a row of an alias no handset has.
    let order = swapped(&journal);
    assert_eq!(order[0], CONFIG, "{journal}");
    assert_ne!(order[1], CONFIG, "{journal}");
    assert_eq!(
        step_of(&journal, "apply_change")["evidence"]["verified"]["failed"],
        json!([]),
        "{journal}"
    );
    // The application alone was held; the other one runs on, and so does the Runtime.
    assert_eq!(
        since(&host, asked),
        [
            "dry run".to_owned(),
            format!("pause {SECOND} {REMOVING}"),
            "apply".to_owned()
        ]
    );
    assert_eq!(host.runtime.pause_of(FIRST), None);
    assert!(!unfinished(&root));
    // Taken back by adding it again, by the phone's key, which no journal keeps.
    let (refused, _) = rescue_line(&host, &root, "undo", json!({"op": id}));
    assert_eq!(
        refused["next"]["instance_add"],
        json!(["instance", "add", SECOND]),
        "{refused}"
    );

    // The last application of the phone takes the last row.
    let (line, exit) = remove(&host, &root, FIRST);
    assert_eq!(exit, 0, "{line}");
    assert!(bound(&root).is_empty(), "{:?}", bound(&root));
    assert_eq!(restarts(&host), 0);
}

#[test]
fn hot5_t4_a_swap_that_fails_leaves_both_files_as_before() {
    const OTHER_HANDS: &[u8] = b"another hand's file";
    let temp = TempDir::new().expect("tempdir");
    for other_hand in [false, true] {
        let label = if other_hand { "other-hand" } else { "halfway" };
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = phone_root(temp.path(), label, &host);
        judge(&host, &root);
        joined(&host, &root, FIRST);
        joined(&host, &root, SECOND);
        let (old_config, old_bindings) = both_files(&root);
        let before = journals(&root);
        let asked = request_words(&host).len();
        // Once the configuration is swapped in: the binding file's part gone, so that its swap renames
        // the live file aside and finds nothing to put there; or that file written by another hand.
        {
            let watched = root.clone();
            *host.on_step.borrow_mut() = Some(Box::new(move |n| {
                if n != CONFIG_SWAP {
                    return;
                }
                assert!(!entries_of(&config_of(&watched)).contains_key(SECOND));
                let (_, journal) = journals(&watched).pop().expect("the journal");
                let intent = &journal["steps"][BINDINGS_SWAP - 1]["intent"];
                let path = |member: &str| PathBuf::from(intent[member].as_str().expect("a path"));
                if other_hand {
                    fs::write(path("dst"), OTHER_HANDS).expect("another hand's write");
                } else {
                    fs::rename(path("part"), path("part").with_extension("elsewhere"))
                        .expect("the part gone");
                }
            }));
        }

        let (line, exit) = remove(&host, &root, SECOND);
        host.on_step.replace(None);
        assert_ne!(exit, 0, "{label}: {line}");
        assert_eq!(
            top_code(&line),
            "install_operation_interrupted",
            "{label}: {line}"
        );
        // The configuration, swapped in first, is the one from before again, byte for byte, and so is
        // the binding file but for what another hand wrote; the Runtime was asked nothing.
        let left = if other_hand {
            OTHER_HANDS.to_vec()
        } else {
            old_bindings
        };
        let files = (old_config, left);
        assert_eq!(both_files(&root), files, "{label}");
        let expected = ["dry run".to_owned(), format!("pause {SECOND} {REMOVING}")];
        assert_eq!(since(&host, asked), expected, "{label}");
        let (id, journal) = the_operation(&root, &before);
        assert_eq!(
            step_of(&journal, "apply_change")["state"],
            "planned",
            "{label}: {journal}"
        );
        assert_eq!(
            line["next"]["resume"],
            json!(["op", "resume", id.clone()]),
            "{label}: {line}"
        );
        assert!(unfinished(&root), "{label}");

        // Its end: the undo, or `op resume`, which finds that hand's file before it swaps anything.
        let (ended, exit) = if other_hand {
            rescue_line(&host, &root, "op resume", json!({"op": id}))
        } else {
            rescue_line(&host, &root, "undo", json!({"op": id}))
        };
        if other_hand {
            assert_eq!(exit, 1, "{label}: {ended}");
            assert_eq!(
                top_value(&ended, "install_refusal"),
                "bindings_changed",
                "{label}: {ended}"
            );
        } else {
            assert_eq!(exit, 0, "{label}: {ended}");
        }
        assert_eq!(both_files(&root), files, "{label}");
        assert_eq!(host.runtime.pause_of(SECOND), None, "{label}");
        assert!(!unfinished(&root), "{label}");
        assert_eq!(restarts(&host), 0, "{label}");
    }

    // Stopped between the two swaps, as if the process had died: only the configuration is new. `undo`
    // puts it back; `op resume` swaps the binding file in too and applies both.
    for undo in [true, false] {
        let label = if undo {
            "stopped-undo"
        } else {
            "stopped-resume"
        };
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = phone_root(temp.path(), label, &host);
        judge(&host, &root);
        joined(&host, &root, FIRST);
        joined(&host, &root, SECOND);
        let old = both_files(&root);
        let before = journals(&root);
        host.crash_after.set(Some(CONFIG_SWAP));
        let (line, exit) = remove(&host, &root, SECOND);
        assert_ne!(exit, 0, "{label}: {line}");
        assert!(
            !entries_of(&config_of(&root)).contains_key(SECOND),
            "{label}"
        );
        assert_eq!(bound(&root), [FIRST, SECOND], "{label}");
        let (id, _) = the_operation(&root, &before);
        let word = if undo { "undo" } else { "op resume" };
        let (ended, exit) = rescue_line(&host, &root, word, json!({"op": id}));
        assert_eq!(exit, 0, "{label}: {ended}");
        if undo {
            assert_eq!(both_files(&root), old, "{label}");
            assert_eq!(host.runtime.pause_of(SECOND), None, "{label}");
        } else {
            assert!(
                !entries_of(&config_of(&root)).contains_key(SECOND),
                "{label}"
            );
            assert_eq!(bound(&root), [FIRST], "{label}");
        }
        assert!(!unfinished(&root), "{label}");
        assert_eq!(restarts(&host), 0, "{label}");
    }
}

#[test]
fn hot5_t5_a_refused_removal_puts_the_binding_row_back_first() {
    let temp = TempDir::new().expect("tempdir");
    let in_the_way = json!({
        "instance_change_problem": "instance_not_quiet",
        "alias": SECOND,
        "aliases": [FIRST],
    });

    // Stopped once the binding file's swap is put back and recorded.
    let host = FakeHost::new(&temp.path().join("work-stopped"));
    let root = phone_root(temp.path(), "stopped", &host);
    let runs = judge(&host, &root);
    joined(&host, &root, FIRST);
    joined(&host, &root, SECOND);
    let old = both_files(&root);
    let before = journals(&root);
    runs.borrow_mut().in_the_way = Some(in_the_way.clone());
    host.crash_after_undone.set(Some(BINDINGS_SWAP));
    let (line, exit) = remove(&host, &root, SECOND);
    assert_ne!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_operation_interrupted", "{line}");
    assert_eq!(bound(&root), [FIRST, SECOND], "the row is back");
    assert!(!entries_of(&config_of(&root)).contains_key(SECOND));
    let (id, _) = the_operation(&root, &before);
    let (resumed, exit) = rescue_line(&host, &root, "op resume", json!({"op": id.clone()}));
    assert_eq!(exit, 1, "{resumed}");
    let refused = link_of(&resumed["outcome"], "instance_change_refused").expect("the refusal");
    assert_eq!(
        refused["values"]["instance_change_problem"], "instance_not_quiet",
        "{resumed}"
    );
    assert_eq!(
        resumed["waiting_for"]["aliases"],
        json!([FIRST]),
        "{resumed}"
    );
    assert_eq!(both_files(&root), old);
    assert_eq!(
        step_of(&journal_of(&root, &id), "apply_change")["evidence"]["put_back"],
        json!(true)
    );
    assert_eq!(host.runtime.pause_of(SECOND), None);
    assert!(!unfinished(&root));

    // The binding file written by another hand once both were swapped: neither is put back, since the
    // entry beside a file without its row is a handset no file binds.
    let host = FakeHost::new(&temp.path().join("work-replaced"));
    let root = phone_root(temp.path(), "replaced", &host);
    let runs = judge(&host, &root);
    joined(&host, &root, FIRST);
    joined(&host, &root, SECOND);
    let before = journals(&root);
    runs.borrow_mut().in_the_way = Some(in_the_way);
    {
        let watched = root.clone();
        *host.on_step.borrow_mut() = Some(Box::new(move |n| {
            if n == BINDINGS_SWAP {
                let path = binding_file(&watched);
                let mut bytes = fs::read(&path).expect("the binding file");
                bytes.extend_from_slice(b"\n");
                fs::write(path, bytes).expect("another hand's write");
            }
        }));
    }
    let (line, exit) = remove(&host, &root, SECOND);
    host.on_step.replace(None);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    let (id, journal) = the_operation(&root, &before);
    let (config, bindings) = both_files(&root);
    let swap = |n: usize| journal["steps"][n - 1]["intent"]["sha256"].clone();
    assert_eq!(json!(sha256_hex(&config)), swap(CONFIG_SWAP), "{journal}");
    assert_ne!(
        json!(sha256_hex(&bindings)),
        swap(BINDINGS_SWAP),
        "that hand's file stays"
    );
    assert_eq!(bound(&root), [FIRST]);
    assert_eq!(
        step_of(&journal, "apply_change")["evidence"]["put_back"],
        json!(false),
        "{journal}"
    );
    assert_eq!(line["next"], json!({"undo": ["undo", id]}), "{line}");
    assert!(top_value(&line, "files").is_array(), "{line}");
    assert_eq!(host.runtime.pause_of(SECOND), None);
    assert!(!unfinished(&root));
}

#[test]
fn hot5_t6_an_addition_that_gives_the_first_application_its_group_restarts_once() {
    let temp = TempDir::new().expect("tempdir");
    // The section's idle action one no member may have (the default's), and one a member may.
    for section in [None, Some("return_home")] {
        let label = section.unwrap_or("default");
        let host = FakeHost::new(&temp.path().join(format!("work-{label}")));
        let root = phone_root(temp.path(), label, &host);
        if let Some(action) = section {
            let mut config = config_of(&root);
            config["idle"] = json!({"action": action});
            write_json(&root.join(CONFIG), &config);
            *host.runtime.selection.borrow_mut() = Some(file_hash(&root));
        }
        let runs = judge(&host, &root);
        // Alone on its phone, as an application is added there without a group.
        let (line, exit) = add(&host, &root, FIRST, None);
        assert_eq!(exit, 0, "{label}: {line}");
        assert!(line["added"].get("grouped").is_none(), "{label}: {line}");
        let alone = entry_of(&root, FIRST);
        let before = journals(&root);
        let asked = request_words(&host).len();
        host.runtime
            .registers_at_start
            .borrow_mut()
            .push(SECOND.to_owned());
        host.runtime
            .pauses_at_start
            .borrow_mut()
            .push((SECOND.to_owned(), ADDED.to_owned()));

        let (line, exit) = add(&host, &root, SECOND, Some(GROUP));
        assert_eq!(exit, 0, "{label}: {line}");
        assert_eq!(top_code(&line), "install_command_done", "{label}: {line}");
        // The Runtime said that two entries change, and which; then one restart, the command's own.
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
            "{label}: {line}"
        );
        let dry_run = step_named(&line, "dry_run");
        let refused = link_of(&dry_run["outcome"], "instance_change_refused").expect("the refusal");
        assert_eq!(
            refused["values"]["instance_change_problem"], "not_single_instance",
            "{label}: {line}"
        );
        let keys = dry_run["result"]["restart_keys"]
            .as_array()
            .unwrap_or_else(|| panic!("{label}: the keys: {line}"));
        for key in [
            format!("instances[{FIRST}].device_group"),
            format!("instances[{SECOND}]"),
        ] {
            assert!(keys.contains(&json!(key)), "{label}: {key}: {line}");
        }
        assert_eq!(restarts(&host), 1, "{label}");
        assert!(
            !since(&host, asked).contains(&"apply".to_owned()),
            "{label}: {:?}",
            since(&host, asked)
        );
        the_operation(&root, &before);

        // The first one's entry has the group and what a member must name, nothing else changed.
        let written = if section.is_some() {
            json!(["device_group"])
        } else {
            json!(["device_group", "idle"])
        };
        assert_eq!(
            line["added"]["grouped"],
            json!([{"alias": FIRST, "written": written}]),
            "{label}: {line}"
        );
        let mut expected = alone;
        expected["device_group"] = json!(GROUP);
        if section.is_none() {
            expected["idle"] = json!({"action": "none"});
        }
        assert_eq!(entry_of(&root, FIRST), expected, "{label}");
        assert_eq!(entry_of(&root, SECOND)["device_group"], GROUP, "{label}");
        assert!(id_of(&root, SECOND) > id_of(&root, FIRST), "{label}");
        assert_eq!(bound(&root), [FIRST, SECOND], "{label}");
        assert!(!unfinished(&root), "{label}");

        // From then on the phone's applications come without one.
        runs.borrow_mut().config = config_of(&root);
        joined(&host, &root, THIRD);
        assert_eq!(restarts(&host), 1, "{label}");
    }
}

#[test]
fn hot5_t7_the_application_the_others_are_keyed_by_leaves_by_the_restart_named() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = phone_root(temp.path(), "keyed", &host);
    judge(&host, &root);
    joined(&host, &root, FIRST);
    joined(&host, &root, SECOND);
    let old = both_files(&root);
    let before = journals(&root);
    let asked = request_words(&host).len();

    // Refused as before for what needs a restart, and it says why.
    let (line, exit) = remove(&host, &root, FIRST);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top_value(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    assert_eq!(
        step_named(&line, "dry_run")["result"]["restart_keys"],
        json!([format!("instances[{FIRST}].device_group")]),
        "{line}"
    );
    assert_eq!(since(&host, asked), ["dry run"]);
    assert_eq!(both_files(&root), old);
    assert!(new_journals(&root, &before).is_empty());
    let way = line["next"]["config_replace"]
        .as_array()
        .unwrap_or_else(|| panic!("the way out: {line}"));
    assert_eq!(way[..2], [json!("config"), json!("replace")], "{line}");

    // That command: the row goes with the entry, in one operation, the file judged with it.
    host.runtime
        .drops_at_start
        .borrow_mut()
        .push(FIRST.to_owned());
    let ran = host.log.borrow().len();
    let (line, exit) = rescue_line(&host, &root, "config replace", json!({"file": way[2]}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(top_code(&line), "install_command_done", "{line}");
    let checked = bindings_checked(&host, ran);
    assert!(!checked.is_empty() && !checked[0].is_empty(), "{checked:?}");
    assert!(!entries_of(&config_of(&root)).contains_key(FIRST));
    assert_eq!(bound(&root), [SECOND]);
    let (_, journal) = the_operation(&root, &before);
    assert_eq!(swapped(&journal).len(), 2, "{journal}");
    assert_eq!(restarts(&host), 1);
    assert!(!unfinished(&root));
}
