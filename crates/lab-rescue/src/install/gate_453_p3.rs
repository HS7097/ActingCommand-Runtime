// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #453 P3 (since 0.12.205; contracts/install-cli.md, "The packages its server declares"): the
// rescue module's `instance add` without `--like`, on the fake roots of `gate_479_inst_h` (two emulator
// instances, one phone), whose game's bundle the tests rewrite with maintenance declarations.
// - `p3_without_like_the_servers_own_two_packages_are_written_and_named`: of an emulator with the
//   Runtime running and stopped, and of a handset, with the other server's pair declared first: the new
//   entry names this server's two packages by their directories in the game root, last before
//   `start_paused`, the file otherwise as it was; `added` and the journal's input name both by package
//   id; nothing is noted;
// - `p3_a_relative_standard_pack_root_gives_relative_packages`: the packages' paths are relative where
//   the configuration's `standard_packs.root` is;
// - `p3_an_undeclared_package_is_noted_and_the_instance_added_all_the_same`: with no declaration, and
//   with the startup package's alone: the command is done, the entry has what was declared and no more,
//   `default_packages` has `null` for the other, and the caveat `default_packages_undeclared` names the
//   game, the bundle and the members left unwritten;
// - `p3_another_servers_packages_are_never_taken`: with both declared for the other server alone, and
//   beside this server's startup package: no package of the other server reaches the file; an instance
//   of that other server takes them;
// - `p3_with_like_the_entry_the_record_and_the_answer_are_those_of_before`: with this server's two
//   declared, an emulator `--like` one that names two packages, one `--like` one that names none, and a
//   handset `--like` the first: each entry and each record member for member those of before, no
//   `default_packages`, nothing noted;
// - `p3_an_answer_that_fails_after_the_swap_notes_it_too`: a start that does not register the instance
//   and a refused pause of it each fail the command, its answer naming the instance as added and
//   carrying the caveat. (`gate_513_b1_2`, `b12_t1`, has the two paths without a restart.)
// Fix round 1, the first two on the roots of `gate_513_b1_2`, whose Runtime applies an added instance and
// whose two instances name no package:
// - `p3_the_first_recognition_package_is_said_to_need_one_restart`: a dry run refused as the Runtime
//   refuses the first recognition package (`subsystems_changed` naming `recognition_packages`:
//   `gate_513_b1_1a`, `b1_1a_5`, has that refusal). `hot_only` ends refused with nothing changed, and
//   without it the restart follows; either answer says that it is the first such package and needs one
//   restart, the refused one what to do (without `--hot-only`, or with the Runtime stopped) and no
//   `next`. Another subsystem's refusal says nothing of the package;
// - `p3_a_later_recognition_package_is_added_without_a_restart`: with a Runtime that takes the addition,
//   `hot_only` adds the instance with the two declared packages, and nothing is said of a restart;
// - `p3_a_refused_recognition_package_is_said_to_be_the_commands_own_choice`: check-config refuses the
//   new instance's recognition package, on the restart path, with the Runtime stopped, of a handset and
//   with `hot_only`: the command ends refused with nothing changed, and the answer says which package it
//   is, that nobody named it, and what to do. Nothing is said where it refuses another instance's, and
//   with `--like`.
// The machine is the fake host of `fixture.rs`: no device, no emulator, no sleep; every root is a
// temporary folder with neutral files.

use super::fixture::{FakeChange, FakeHost, write_json};
use super::gate_479_inst_h::{listed_key, rescue_line, running};
use super::gate_513_b1_2 as hot;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const GAME: &str = "neutral-game";
const SERVER: &str = "neutral-server";
/// A server of the same game, which no instance of the fake root is on.
const OTHER_SERVER: &str = "neutral-server-other";
/// The alias the tests add.
const ADDED: &str = "neutral.added";
/// The startup and the recognition package of [`SERVER`], and those of [`OTHER_SERVER`].
const START: &str = "neutral.start";
const READ: &str = "neutral.read";
const OTHER_START: &str = "neutral.other.start";
const OTHER_READ: &str = "neutral.other.read";
/// What only the ids of the other server's two packages hold.
const OTHER_MARK: &str = "neutral.other";
const CONFIG: &str = "actingd.config.json";
const UNDECLARED: &str = "default_packages_undeclared";
/// What a Runtime's refusal `subsystems_changed` names when the instance brings the first recognition
/// package it would use, and when a change is of another subsystem.
const RECOGNITION_SUBSYSTEM: &[&str] = &["recognition_packages"];
const OTHER_SUBSYSTEM: &[&str] = &["neutral_subsystem"];

/// A maintenance declaration: the package, its server and its uses.
type Declared = (&'static str, &'static str, &'static [&'static str]);

const OTHERS: [Declared; 2] = [
    (OTHER_START, OTHER_SERVER, &["startup"]),
    (OTHER_READ, OTHER_SERVER, &["recognition"]),
];
const OWN: [Declared; 2] = [
    (START, SERVER, &["startup", "return_home"]),
    (READ, SERVER, &["recognition"]),
];

/// A pack of a bundle, as its index lists it.
fn pack(package_id: &str, server: &str) -> Value {
    json!({
        "package_id": package_id,
        "server": server,
        "entry_task_id": "neutral.entry",
        "path": format!("packs/{package_id}"),
        "file_count": 1,
        "byte_count": 2,
    })
}

/// Writes the bundle of [`GAME`] below the standard-pack root `packs`: one plain pack of [`SERVER`],
/// then each package of `declared`, with its declaration.
fn declare(packs: &Path, declared: &[Declared]) {
    let mut listed = vec![pack("neutral.pack", SERVER)];
    let mut maintenance = Vec::new();
    for (package_id, server, uses) in declared {
        listed.push(pack(package_id, server));
        maintenance.push(json!({"package_id": package_id, "server": server, "uses": uses}));
    }
    write_json(
        &packs.join(GAME).join("bundle.json"),
        &json!({
            "schema_version": "actingcommand.bundle.v4",
            "game": GAME,
            "packs": listed,
            "maintenance": maintenance,
        }),
    );
}

/// The standard-pack root of the root `name` below `base`.
fn packs_of(base: &Path, name: &str) -> PathBuf {
    base.join(format!("{name}-packs"))
}

/// A root whose next start registers [`ADDED`], its bundle declaring `declared`; the Runtime running
/// when `live`, else stopped.
fn root_of(base: &Path, name: &str, host: &FakeHost, live: bool, declared: &[Declared]) -> PathBuf {
    let root = running(base, name, host);
    declare(&packs_of(base, name), declared);
    host.runtime
        .registers_at_start
        .borrow_mut()
        .push(ADDED.to_owned());
    host.runtime.running.set(live);
    root
}

/// `params` with the members of `more`.
fn with(mut params: Value, more: Value) -> Value {
    if let Value::Object(more) = more {
        for (name, value) in more {
            params[name.as_str()] = value;
        }
    }
    params
}

/// `instance add <alias>` of [`GAME`] on [`SERVER`] at the emulator index `index`, with `more`.
fn emulator(alias: &str, index: u16, more: Value) -> Value {
    with(
        json!({
            "alias": alias,
            "game": GAME,
            "server": SERVER,
            "mumu_index": index,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
        }),
        more,
    )
}

/// `instance add <alias> --handset ios` of [`GAME`] on [`SERVER`], the fake root's phone, with `more`.
fn handset(alias: &str, more: Value) -> Value {
    with(
        json!({
            "alias": alias,
            "game": GAME,
            "server": SERVER,
            "handset": "ios",
            "device_key": listed_key(),
        }),
        more,
    )
}

fn config_of(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join(CONFIG)).expect("the configuration")).expect("JSON")
}

/// The entry of `alias` in `config`.
fn entry_of<'a>(config: &'a Value, alias: &str) -> &'a Value {
    config["instances"]
        .as_array()
        .and_then(|entries| entries.iter().find(|entry| entry["alias"] == alias))
        .unwrap_or_else(|| panic!("an entry of {alias}: {config}"))
}

/// `config` without the entry and the row of `alias`.
fn without(config: &Value, alias: &str) -> Value {
    let mut config = config.clone();
    for pointer in ["/instances", "/policy/facts/instances"] {
        if let Some(Value::Array(items)) = config.pointer_mut(pointer) {
            items.retain(|item| item["alias"] != alias && item["instance_id"] != alias);
        }
    }
    config
}

/// The names of an object's members, in order.
fn names_of(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .map(|members| members.keys().map(String::as_str).collect())
        .unwrap_or_default()
}

/// What the one journal of `root` that added an instance records of it.
fn recorded(root: &Path) -> Value {
    let operations = root.join("install").join("operations");
    let found = fs::read_dir(&operations)
        .expect("the operations")
        .map(|entry| entry.expect("an operation").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .map(|path| {
            serde_json::from_slice::<Value>(&fs::read(path).expect("a journal")).expect("JSON")
        })
        .map(|journal| journal["inputs"]["instance_add"].clone())
        .filter(Value::is_object)
        .collect::<Vec<_>>();
    match found.as_slice() {
        [record] => record.clone(),
        other => panic!("one addition: {other:?}"),
    }
}

/// The caveat [`UNDECLARED`] in `outcome` or in a link below it.
fn noted(outcome: &Value) -> Option<&Value> {
    if outcome["values"]["install_caveat"] == UNDECLARED {
        return Some(outcome);
    }
    outcome["causes"].as_array()?.iter().find_map(noted)
}

/// The answer `line` notes that the members `left` were not written: a warning of `instance add` with
/// the game and its bundle.
fn assert_noted(line: &Value, left: &[&str], case: &str) {
    let note = noted(&line["outcome"]).unwrap_or_else(|| panic!("{case}: no caveat: {line}"));
    assert_eq!(note["code"], "install_caveat_noted", "{case}: {note}");
    assert_eq!(note["category"], "warning", "{case}: {note}");
    assert_eq!(note["relation"], "note", "{case}: {note}");
    let values = &note["values"];
    assert_eq!(values["operation"], "install_instance_add", "{case}");
    assert_eq!(values["game"], GAME, "{case}: {note}");
    assert_eq!(values["names"], json!(left), "{case}: {note}");
    assert!(
        values["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("bundle.json")),
        "{case}: {note}"
    );
}

#[test]
fn p3_without_like_the_servers_own_two_packages_are_written_and_named() {
    let temp = TempDir::new().expect("tempdir");
    for (name, live, params) in [
        ("running", true, emulator(ADDED, 2, json!({}))),
        ("stopped", false, emulator(ADDED, 2, json!({}))),
        ("phone", false, handset(ADDED, json!({}))),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let declared = [OTHERS, OWN].concat();
        let root = root_of(temp.path(), name, &host, live, &declared);
        let old = config_of(&root);

        let (line, exit) = rescue_line(&host, &root, "instance add", params);
        assert_eq!(exit, 0, "{name}: {line}");
        assert_eq!(
            line["outcome"]["code"], "install_command_done",
            "{name}: {line}"
        );
        assert_eq!(line["runtime_running"], json!(live), "{name}: {line}");

        // The entry names this server's two, each its directory in the game root, last but for the
        // pause of a start; the file is otherwise as it was.
        let config = config_of(&root);
        let entry = entry_of(&config, ADDED);
        let game_root = packs_of(temp.path(), name).join(GAME);
        assert_eq!(
            entry["startup_package"],
            json!({"package": game_root.join(START)}),
            "{name}"
        );
        assert_eq!(
            entry["recognition_package"],
            json!({"package": game_root.join(READ)}),
            "{name}"
        );
        let mut last = vec!["startup_package", "recognition_package"];
        if !live {
            last.push("start_paused");
        }
        let names = names_of(entry);
        assert!(names.ends_with(&last), "{name}: {names:?}");
        assert_eq!(without(&config, ADDED), old, "{name}");

        // The answer and the journal say which, by package id; nothing is left to note.
        let both = json!({"startup_package": START, "recognition_package": READ});
        assert_eq!(line["added"]["default_packages"], both, "{name}: {line}");
        assert_eq!(recorded(&root)["default_packages"], both, "{name}");
        assert!(line["added"].get("like").is_none(), "{name}: {line}");
        assert!(line["added"].get("copied").is_none(), "{name}: {line}");
        assert!(noted(&line["outcome"]).is_none(), "{name}: {line}");
    }
}

#[test]
fn p3_a_relative_standard_pack_root_gives_relative_packages() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = root_of(temp.path(), "relative", &host, false, &OWN);
    // The same game root, below the installation root, where the configuration names it relatively.
    let outside = packs_of(temp.path(), "relative").join(GAME);
    let inside = root.join("packs").join(GAME);
    fs::create_dir_all(&inside).expect("the game root");
    for file in ["bundle.json", "applications.json"] {
        let bytes = fs::read(outside.join(file)).expect("the game root's file");
        fs::write(inside.join(file), bytes).expect("the game root's file");
    }
    let mut config = config_of(&root);
    config["standard_packs"]["root"] = json!("packs");
    write_json(&root.join(CONFIG), &config);

    let params = emulator(ADDED, 2, json!({}));
    let (line, exit) = rescue_line(&host, &root, "instance add", params);
    assert_eq!(exit, 0, "{line}");
    let config = config_of(&root);
    let entry = entry_of(&config, ADDED);
    let written = Path::new("packs").join(GAME);
    assert_eq!(
        entry["startup_package"],
        json!({"package": written.join(START)})
    );
    assert_eq!(
        entry["recognition_package"],
        json!({"package": written.join(READ)})
    );
}

#[test]
fn p3_an_undeclared_package_is_noted_and_the_instance_added_all_the_same() {
    let temp = TempDir::new().expect("tempdir");
    let startup = [OWN[0]];
    let two = ["startup_package", "recognition_package"];
    let none = json!({"startup_package": null, "recognition_package": null});
    let one = json!({"startup_package": START, "recognition_package": null});
    for (name, live, declared, taken, left) in [
        ("none-running", true, &[][..], &none, &two[..]),
        ("none-stopped", false, &[][..], &none, &two[..]),
        ("startup-alone", false, &startup[..], &one, &two[1..]),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let root = root_of(temp.path(), name, &host, live, declared);
        let params = emulator(ADDED, 2, json!({}));
        let (line, exit) = rescue_line(&host, &root, "instance add", params);
        assert_eq!(exit, 0, "{name}: {line}");
        assert_eq!(
            line["outcome"]["code"], "install_command_done",
            "{name}: {line}"
        );
        // The entry has each package declared and no member for the other.
        let config = config_of(&root);
        let entry = entry_of(&config, ADDED);
        for member in two {
            assert_eq!(
                entry.get(member).is_some(),
                taken[member].is_string(),
                "{name}: {entry}"
            );
        }
        assert_eq!(&line["added"]["default_packages"], taken, "{name}: {line}");
        assert_eq!(&recorded(&root)["default_packages"], taken, "{name}");
        assert_noted(&line, left, name);
    }
}

#[test]
fn p3_another_servers_packages_are_never_taken() {
    let temp = TempDir::new().expect("tempdir");
    let beside = [OTHERS[0], OTHERS[1], OWN[0]];
    for (name, declared, start, left) in [
        (
            "others-alone",
            &OTHERS[..],
            Value::Null,
            &["startup_package", "recognition_package"][..],
        ),
        (
            "others-beside",
            &beside[..],
            json!(START),
            &["recognition_package"][..],
        ),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let root = root_of(temp.path(), name, &host, false, declared);
        let params = emulator(ADDED, 2, json!({}));
        let (line, exit) = rescue_line(&host, &root, "instance add", params);
        assert_eq!(exit, 0, "{name}: {line}");
        assert_eq!(
            line["added"]["default_packages"],
            json!({"startup_package": start, "recognition_package": null}),
            "{name}: {line}"
        );
        assert_noted(&line, left, name);
        let text = config_of(&root).to_string();
        assert!(!text.contains(OTHER_MARK), "{name}: {text}");

        // They are that other server's own instance's. Its application is given: the fake root's
        // `applications.json` declares none for that server.
        let more = json!({"server": OTHER_SERVER, "application_id": "neutral.application.b"});
        let params = emulator("neutral.elsewhere", 3, more);
        let (line, exit) = rescue_line(&host, &root, "instance add", params);
        assert_eq!(exit, 0, "{name}: {line}");
        assert_eq!(
            line["added"]["default_packages"],
            json!({"startup_package": OTHER_START, "recognition_package": OTHER_READ}),
            "{name}: {line}"
        );
        assert!(noted(&line["outcome"]).is_none(), "{name}: {line}");
    }
}

#[test]
fn p3_with_like_the_entry_the_record_and_the_answer_are_those_of_before() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = root_of(temp.path(), "like", &host, false, &OWN);
    // `neutral.a` names two packages of its own, which are not the declared ones; `neutral.b` none.
    let two = json!({
        "startup_package": {"package": "packages/neutral-startup.zip"},
        "recognition_package": {"package": "packages/neutral-recognition.zip"},
    });
    let of_an_emulator = |index: u16| {
        json!({
            "application_id": "neutral.application",
            "instance_index": index,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
        })
    };
    let of_the_phone = json!({
        "application_id": "neutral.Application-Phone",
        "device": {"kind": "handset", "system": "ios"},
    });
    let emulators = [
        "instance_index",
        "touch_backend",
        "capture_backend",
        "like",
        "copied",
    ];
    for (alias, params, own, taken, said) in [
        (
            "neutral.c",
            emulator("neutral.c", 2, json!({"like": "neutral.a"})),
            of_an_emulator(2),
            two.clone(),
            &emulators[..],
        ),
        (
            "neutral.d",
            emulator("neutral.d", 3, json!({"like": "neutral.b"})),
            of_an_emulator(3),
            json!({}),
            &emulators[..],
        ),
        (
            "neutral.phone",
            handset("neutral.phone", json!({"like": "neutral.a"})),
            of_the_phone,
            two,
            &["device", "like"][..],
        ),
    ] {
        let old = config_of(&root);
        let (line, exit) = rescue_line(&host, &root, "instance add", params);
        assert_eq!(exit, 0, "{alias}: {line}");
        let config = config_of(&root);
        let entry = entry_of(&config, alias);
        let id = &line["added"]["instance_id"];
        let expected = with(
            with(
                with(json!({"alias": alias, "instance_id": id}), own),
                taken.clone(),
            ),
            json!({"start_paused": true}),
        );
        assert_eq!(*entry, expected, "{alias}");
        assert_eq!(names_of(entry), names_of(&expected), "{alias}");
        assert_eq!(without(&config, alias), old, "{alias}");

        let mut names = vec!["alias", "instance_id", "game", "server"];
        names.extend(said);
        names.extend([
            "capabilities_from",
            "pause_reason",
            "application_id",
            "application_id_from",
            "start_paused",
        ]);
        assert_eq!(names_of(&line["added"]), names, "{alias}: {line}");
        if said.contains(&"copied") {
            assert_eq!(
                line["added"]["copied"],
                json!(names_of(&taken)),
                "{alias}: {line}"
            );
        }
        assert!(noted(&line["outcome"]).is_none(), "{alias}: {line}");
    }
}

#[test]
fn p3_an_answer_that_fails_after_the_swap_notes_it_too() {
    let temp = TempDir::new().expect("tempdir");
    for name in ["not-registered", "pause-refused"] {
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let root = root_of(temp.path(), name, &host, true, &[]);
        if name == "not-registered" {
            host.runtime.registers_at_start.borrow_mut().clear();
        } else {
            host.runtime
                .refuse_pause
                .borrow_mut()
                .push(ADDED.to_owned());
        }
        let params = emulator(ADDED, 2, json!({}));
        let (line, exit) = rescue_line(&host, &root, "instance add", params);
        assert_eq!(exit, 1, "{name}: {line}");
        assert_eq!(
            line["outcome"]["values"]["install_refusal"], "post_check_failed",
            "{name}: {line}"
        );
        assert_eq!(line["added"]["alias"], ADDED, "{name}: {line}");
        assert_noted(&line, &["startup_package", "recognition_package"], name);
    }
}

/// A root of `gate_513_b1_2` whose running Runtime takes `hot_only`, its bundle declaring [`OWN`].
fn applying(base: &Path, name: &str) -> (FakeHost, PathBuf) {
    let (host, root) = hot::guarded(base, name, hot::APPLIES);
    declare(&packs_of(base, name), &OWN);
    (host, root)
}

/// The bytes of the live configuration.
fn bytes_of(root: &Path) -> Vec<u8> {
    fs::read(root.join(CONFIG)).expect("the configuration")
}

/// `said` is of the recognition package this server declares, its note holding each of `words`.
fn assert_said(said: &Value, words: &[&str], case: &str) {
    assert_eq!(
        names_of(said),
        ["member", "package_id", "declared_in", "note"],
        "{case}: {said}"
    );
    assert_eq!(said["member"], "recognition_package", "{case}: {said}");
    assert_eq!(said["package_id"], READ, "{case}: {said}");
    assert!(
        said["declared_in"]
            .as_str()
            .is_some_and(|path| path.ends_with("bundle.json")),
        "{case}: {said}"
    );
    let note = said["note"].as_str().unwrap_or_default();
    for word in words {
        assert!(note.contains(word), "{case}: {word}: {note}");
    }
}

/// `line` is a refusal of `instance add` by the target whose cause has the code `cause`.
fn assert_refused(line: &Value, exit: u8, cause: &str, case: &str) {
    assert_eq!(exit, 1, "{case}: {line}");
    let values = &line["outcome"]["values"];
    assert_eq!(values["operation"], "install_instance_add", "{case}");
    assert_eq!(
        values["install_refusal"], "config_refused_by_target",
        "{case}: {line}"
    );
    assert_eq!(
        line["outcome"]["causes"][0]["code"], cause,
        "{case}: {line}"
    );
}

#[test]
fn p3_the_first_recognition_package_is_said_to_need_one_restart() {
    let temp = TempDir::new().expect("tempdir");
    for (name, keys, first) in [
        ("first", RECOGNITION_SUBSYSTEM, true),
        ("another", OTHER_SUBSYSTEM, false),
    ] {
        let answer = FakeChange::RefusedNaming("subsystems_changed", keys);

        // With `hot_only`: refused, the file as it was, the dry run alone asked.
        let (host, root) = applying(temp.path(), &format!("only-{name}"));
        let old = bytes_of(&root);
        host.runtime.changes.borrow_mut().push_back(answer);
        let params = emulator(ADDED, 2, json!({"hot_only": true}));
        let (line, exit) = rescue_line(&host, &root, "instance add", params);
        assert_refused(&line, exit, "instance_change_refused", name);
        assert_eq!(bytes_of(&root), old, "{name}");
        let asked = host.runtime.calls.borrow().clone();
        assert!(
            matches!(asked.as_slice(), [one] if one.starts_with("dry run ")),
            "{name}: {asked:?}"
        );
        assert!(line.get("next").is_none(), "{name}: {line}");
        if first {
            let words = [
                "the first recognition package",
                "needs one restart",
                "again without --hot-only",
                "stop the Runtime first",
            ];
            assert_said(&line["default_package"], &words, name);
        } else {
            assert!(line.get("default_package").is_none(), "{name}: {line}");
        }

        // Without it: the restart follows, its reason said beside the keys.
        let restart = format!("restart-{name}");
        let host = FakeHost::new(&temp.path().join(format!("{restart}-work")));
        let root = hot::running(temp.path(), &restart, &host, hot::APPLIES);
        declare(&packs_of(temp.path(), &restart), &OWN);
        hot::holds_added_at_start(&host);
        host.runtime.changes.borrow_mut().push_back(answer);
        let params = emulator(ADDED, 2, json!({}));
        let (line, exit) = rescue_line(&host, &root, "instance add", params);
        assert_eq!(exit, 0, "{name}: {line}");
        let both = json!({"startup_package": START, "recognition_package": READ});
        assert_eq!(line["added"]["default_packages"], both, "{name}: {line}");
        let result = line["steps"]
            .as_array()
            .and_then(|steps| steps.iter().find(|step| step["step"] == "dry_run"))
            .map(|step| &step["result"])
            .unwrap_or_else(|| panic!("{name}: no dry run: {line}"));
        assert_eq!(result["restart_keys"], json!(keys), "{name}: {line}");
        if first {
            let words = [
                "the first recognition package",
                "needs one restart",
                "goes on with it",
            ];
            assert_said(&result["default_package"], &words, name);
        } else {
            assert!(result.get("default_package").is_none(), "{name}: {line}");
        }
    }
}

#[test]
fn p3_a_later_recognition_package_is_added_without_a_restart() {
    let temp = TempDir::new().expect("tempdir");
    let (host, root) = applying(temp.path(), "later");
    let params = emulator(ADDED, 2, json!({"hot_only": true}));
    let (line, exit) = rescue_line(&host, &root, "instance add", params);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["runtime_restarted"], json!(false), "{line}");
    let both = json!({"startup_package": START, "recognition_package": READ});
    assert_eq!(line["added"]["default_packages"], both, "{line}");
    assert!(line.get("default_package").is_none(), "{line}");
    let config = config_of(&root);
    let game_root = packs_of(temp.path(), "later").join(GAME);
    assert_eq!(
        entry_of(&config, ADDED)["recognition_package"],
        json!({"package": game_root.join(READ)})
    );
}

#[test]
fn p3_a_refused_recognition_package_is_said_to_be_the_commands_own_choice() {
    let temp = TempDir::new().expect("tempdir");
    let hot_only = || emulator(ADDED, 2, json!({"hot_only": true}));
    let other = "neutral.a";
    // The root: one whose Runtime takes `hot_only` (`None`), or one with the Runtime running or not.
    for (name, live, params, whose, said) in [
        (
            "running",
            Some(true),
            emulator(ADDED, 2, json!({})),
            ADDED,
            true,
        ),
        (
            "stopped",
            Some(false),
            emulator(ADDED, 2, json!({})),
            ADDED,
            true,
        ),
        ("phone", Some(false), handset(ADDED, json!({})), ADDED, true),
        ("only", None, hot_only(), ADDED, true),
        (
            "another",
            Some(true),
            emulator(ADDED, 2, json!({})),
            other,
            false,
        ),
        ("another-only", None, hot_only(), other, false),
        (
            "like",
            Some(false),
            emulator(ADDED, 2, json!({"like": other})),
            ADDED,
            false,
        ),
    ] {
        let (host, root) = match live {
            Some(live) => {
                let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
                let root = root_of(temp.path(), name, &host, live, &OWN);
                (host, root)
            }
            None => applying(temp.path(), name),
        };
        let old = bytes_of(&root);
        // As check-config refuses a recognition package it cannot read: the instance, the package.
        *host.programs.check_config_line.borrow_mut() = Some((
            1,
            json!({
                "schema_version": "actingcommand.actingd.check-config.v2",
                "outcome": {
                    "schema_version": "actingcommand.outcome.v1",
                    "code": "fact_reader_binding_invalid",
                    "category": "error",
                    "values": {
                        "instance_id": whose,
                        "path": "neutral-package",
                        "reader_problem": "package_unreadable",
                    },
                },
            }),
        ));
        let (line, exit) = rescue_line(&host, &root, "instance add", params);
        assert_refused(&line, exit, "fact_reader_binding_invalid", name);
        assert_eq!(bytes_of(&root), old, "{name}");
        assert!(line.get("added").is_none(), "{name}: {line}");
        if said {
            let words = [
                "nobody named this package",
                "declares for the server",
                "Mend it first",
                "--like <alias>",
            ];
            assert_said(&line["default_package"], &words, name);
        } else {
            assert!(line.get("default_package").is_none(), "{name}: {line}");
        }
    }
}
