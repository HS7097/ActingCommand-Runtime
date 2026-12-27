// SPDX-License-Identifier: AGPL-3.0-only

// External runners L1 (contracts/install-cli.md, "Changing one external runner", *Attached to an
// application*; contracts/runtime-config.md, *One copy, one application*; the owner's direction of
// 12-27: an external program is only ever attached to a configured application, one copy of it to one
// at most, and a second application takes a copy in another folder): the rescue rows `external-runner
// add`, `update`, `remove` and the list, and `instance remove`, on `gate_external_e3`'s bench.
// The bench has the production's shape: two applications, one on an emulator and one on a phone; and a
// registration written before `actingd-config` 71, with none of the three members, whose program is a
// host of its own folder that is told the engine's folder by an argument (`before`). Nothing is
// started, fetched or waited for, and no device is touched.
// - a1: `add` registers the runner and attaches it in one entry whose arguments name the folder
//   `{home}` and are given back filled as the declaration says them; `--kind` names the kind and, with
//   no `--id`, the runner; the application and the folder are required, and one that is not there is
//   refused by name.
// - a2: the copy another application has is refused `runner_home_in_use` with the folder, the runner
//   and its application, however the folder is written (case, separators, a junction, a folder in it,
//   the one around it), nothing written, `json_pointer` `/home`; a copy in another folder is attached
//   beside it, under a numbered identifier the answer says; a second of one kind on one application
//   is `runner_kind_in_use`.
// - a4 (fix round 1): with a folder of its own given, an argument or a registered file that names the
//   copy another application has is refused the same, `json_pointer` that argument or file; and the
//   other way round, a folder that an argument of an attached runner names is that runner's.
// - a5 (fix round 1): a folder that only holds the program, a host of its own whose argument names
//   another folder, is `runner_home_unrelated` with that argument: two applications given a copy of
//   the host each never both get the one engine, the first registered by hand too; a program that
//   names no other folder is attached by its own.
// - a3: a phone's application is attached with a dry run, a swap and an apply, nothing paused, closed
//   or started; a Runtime that declares `actingd-config` 70 gets no such entry, a plan neither, while
//   what writes none of the three members goes on.
// - u1: one `update` with the application and the folder attaches the registration of before without
//   its declaration; either alone needs the other; a folder no argument names is
//   `runner_home_unrelated`, and so is the host's own; an `add` of its copy beside it names it, with
//   no application.
// - u2: `--instance` alone gives the runner to another application, its files and digests as they were
//   registered, a file written over since too; `--home` alone follows the program to another folder,
//   its files at the same places there: one that is not the file registered, and one that is not
//   there, are each named; an update from the declaration alone keeps it attached and names the file
//   whose digest is another, one in another folder too; an update that says nothing is refused.
// - u3 (fix round 1): an `update` to the copy another application has is refused as an `add` of it is,
//   from the declaration or without it, whatever the version there.
// - u4 (fix round 1): a program is not moved while an argument names the folder it was in otherwise
//   than `{home}` stands for (`/` for `\`, another case, a JSON text, a junction): the argument is
//   named; one that names it as it is written is moved with it.
// - r1: a removal takes the whole entry, says where it was attached, and leaves its working folder,
//   which it names.
// - l1: the list says kind, folder and application of each runner, and of each application what it may
//   use, nothing for one with none; the runs asked for are those of a runner's kind on its own
//   application, and another application's newer one is not its.
// - h1: an argument names the folder alone, in a longer text and more than once, and `{home}` in it
//   fills back to the same text; one in another case or with other separators keeps its own, and one
//   that names a folder whose name begins with it does not name it.
// - h2 (fix round 1): whether an argument still names the folder a program left, and whether it names
//   another folder than its own, is found in a longer text, in any case, with either separator and
//   with doubled ones; a folder whose name begins with it, a relative path and a web address are none.
// - i1: `instance remove` of an application a runner is attached to is refused before anything is
//   written, naming that runner's removal; of another application it goes on.

use super::files;
use super::fixture::{FakeHost, sha256_hex, tree, write_json};
use super::gate_503_inst_keep::junction;
use super::gate_513_b1_3b as removal;
use super::gate_external_e2::run;
use super::gate_external_e3::{
    ADD, APPLIES, Bench, EMULATOR, ENGINE, LIST, PHONE, REMOVE, UPDATE, at, entry, registered,
    step_names, top, written,
};
use super::runner_declaration;
use super::runtime::{ExternalRunsSeen, RunsOf};
use actingcommand_contract::{ExternalDeviceAccess, InstanceId};
use actingcommand_runtime_config::{
    ExternalRunners, HOME_PLACEHOLDER, home_in_text, names_another_folder, names_folder_left,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The identifier the Lab gives a second runner of the engine's kind.
const SECOND: &str = "engine_a_2";
/// A runner of another kind, registered before the revision.
const OTHER: &str = "engine_b";

/// The bench whose Runtime runs on a file with the registration of before.
fn before() -> Bench {
    let bench = Bench::stopped(APPLIES, None);
    let mut config = bench.document();
    config["external_runners"] = json!({ENGINE: entry(&bench.programs, true)});
    write_json(&bench.config(), &config);
    bench.start();
    bench
}

/// A copy of the engine in the folder `name` beside the first, the same files.
fn moved_engine(bench: &Bench, name: &str) -> PathBuf {
    let copy = copy_of_the_engine(bench, name);
    written(&files::join_relative(&copy, "lib/One.bin"), "one");
    copy
}

/// The parameters of an `add`, for the application `alias`, of a program ([`OTHER`]) of the folder
/// `home`, which is its own, its declaration with `more`; `engine` is the engine's folder, when the
/// declaration uses it. Both are below the bench's programs.
fn hosted(bench: &Bench, more: Value, home: &str, engine: Option<&str>, alias: &str) -> Value {
    let folder = bench.programs.join(home);
    written(&folder.join("runner.exe"), "a program");
    let mut declaration = json!({
        "schema_version": runner_declaration::SCHEMA,
        "id": OTHER,
        "program": "host:runner.exe",
        "max_ms": 1_000,
        "device_access": "lent",
    });
    for (name, value) in more.as_object().expect("an object") {
        declaration[name.as_str()] = value.clone();
    }
    let path = bench.programs.join("hosted.json");
    write_json(&path, &declaration);
    let mut dir = vec![format!("host={}", folder.display())];
    if let Some(engine) = engine {
        dir.push(format!("engine={}", bench.programs.join(engine).display()));
    }
    json!({"instance": alias, "home": folder, "declaration": path, "dir": dir})
}

/// `line` refuses the folder `path` below the bench's programs as the copy the runner `runner` of the
/// application `alias` has, by the part of the entry at `pointer`.
fn assert_in_use(
    bench: &Bench,
    line: &Value,
    path: &str,
    (runner, alias): (&str, &str),
    pointer: &str,
) {
    assert_eq!(top(line, "install_refusal"), "runner_home_in_use", "{line}");
    assert_eq!(
        top(line, "path"),
        &json!(at(&bench.programs, path)),
        "{line}"
    );
    assert_eq!(top(line, "external_runner"), runner, "{line}");
    assert_eq!(top(line, "alias"), alias, "{line}");
    assert_eq!(top(line, "json_pointer"), pointer, "{line}");
}

/// A second copy of the engine in the folder `name` beside the first, its library another one.
fn copy_of_the_engine(bench: &Bench, name: &str) -> PathBuf {
    let copy = bench.programs.join(name);
    for file in ["lib/deep/two.BIN", "lib/skip.bin", "about.json"] {
        let from = files::join_relative(&bench.programs.join("engine"), file);
        let text = fs::read_to_string(from).expect("a file of the engine");
        written(&files::join_relative(&copy, file), &text);
    }
    written(
        &files::join_relative(&copy, "lib/One.bin"),
        "one of the copy",
    );
    copy
}

/// The parameters of an `add` of the copy `copy` for the application `alias`.
fn second(bench: &Bench, copy: &Path, alias: &str) -> Value {
    let mut dir = ["host", "adapter", "data"]
        .map(|name| format!("{name}={}", bench.programs.join(name).display()))
        .to_vec();
    dir.push(format!("engine={}", copy.display()));
    bench.declared(json!({"instance": alias, "home": copy, "dir": dir}))
}

/// The entry of the bench's `add` as it is with the engine's copy in the folder `name`.
fn registered_in(bench: &Bench, name: &str) -> Value {
    let mut entry = registered(&bench.programs);
    entry["home"] = json!(at(&bench.programs, name));
    for (index, file) in ["about.json", "lib/deep/two.BIN", "lib/One.bin"]
        .into_iter()
        .enumerate()
    {
        let path = at(&bench.programs, &format!("{name}/{file}"));
        let bytes = fs::read(&path).expect("a file of the copy");
        entry["files"][index] = json!({"path": path, "sha256": sha256_hex(&bytes)});
    }
    entry["describe"]["file"] = json!(at(&bench.programs, &format!("{name}/about.json")));
    entry
}

/// `value` with `member` as `to`.
fn with(mut value: Value, member: &str, to: Value) -> Value {
    value[member] = to;
    value
}

/// `value` without `member`.
fn without(mut value: Value, member: &str) -> Value {
    value
        .as_object_mut()
        .expect("an object")
        .shift_remove(member);
    value
}

/// The line of the row `name` with `params`, which is refused: the root is as it was and the Runtime
/// was asked nothing.
fn refused(bench: &Bench, name: &str, params: Value) -> Value {
    let root = tree(&bench.root);
    let (line, exit) = bench.row(name, params);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(tree(&bench.root), root, "nothing is written: {line}");
    assert!(bench.asked().is_empty(), "nothing is asked: {line}");
    line
}

/// `line` refuses the option `flag` with `problem`.
fn assert_usage(line: &Value, flag: &str, problem: &str) {
    assert_eq!(line["outcome"]["code"], "actingctl_usage_invalid", "{line}");
    assert_eq!(top(line, "argument"), flag, "{line}");
    assert_eq!(top(line, "argument_problem"), problem, "{line}");
}

/// The runners of the root's file, as a start reads them.
fn runners(bench: &Bench) -> ExternalRunners {
    ExternalRunners::parse(&bench.section()).expect("a section a start reads")
}

/// The id of the application at `index` of the root's file.
fn instance_id(bench: &Bench, index: usize) -> InstanceId {
    serde_json::from_value(bench.document()["instances"][index]["instance_id"].clone())
        .expect("an instance id")
}

#[test]
fn external_l1_a1_an_add_registers_the_runner_and_attaches_it_in_one_entry() {
    let bench = Bench::running(APPLIES, None);
    let done = bench.added();
    assert_eq!(
        bench.section(),
        json!({ENGINE: registered(&bench.programs)}),
        "one entry, whole"
    );
    let home = at(&bench.programs, "engine");
    assert_eq!(done["kind"], ENGINE, "{done}");
    assert_eq!(done["home"], json!(home), "{done}");
    assert_eq!(done["instance"], EMULATOR, "{done}");
    // Attached to that application alone, and its program is told the folder as the declaration does.
    let in_file = runners(&bench);
    let runner = in_file.attached(ENGINE, EMULATOR).expect("attached");
    assert_eq!(in_file.attached_to(PHONE).count(), 0);
    assert_eq!(
        json!(runner.filled_args()),
        entry(&bench.programs, true)["args"]
    );

    // Another kind, and with no `--id` the runner goes by it.
    let bench = Bench::running(APPLIES, None);
    let named = json!({"kind": "engine_z", "plan": true});
    let (plan, exit) = bench.row(ADD, bench.declared(named));
    assert_eq!(exit, 0, "{plan}");
    assert_eq!(plan["runner"], "engine_z", "{plan}");
    assert_eq!(plan["kind"], "engine_z", "{plan}");
    assert_eq!(plan["declared_id"], ENGINE, "{plan}");

    // Neither the application nor the folder is guessed.
    let whole = bench.declared(json!({"plan": true}));
    for (member, flag) in [("instance", "--instance"), ("home", "--home")] {
        let line = refused(&bench, ADD, without(whole.clone(), member));
        assert_usage(&line, flag, "required");
    }
    let gone = bench.programs.join("gone");
    for (home, problem) in [(json!("engine"), "not_absolute"), (json!(gone), "unusable")] {
        let line = refused(&bench, ADD, with(whole.clone(), "home", home));
        assert_usage(&line, "--home", problem);
    }
    let line = refused(&bench, ADD, with(whole, "instance", json!("neutral.gone")));
    assert_eq!(top(&line, "install_refusal"), "instance_invalid", "{line}");
    assert_eq!(top(&line, "alias"), "neutral.gone", "{line}");
}

#[test]
fn external_l1_a2_one_copy_serves_one_application_and_a_second_takes_another_folder() {
    let bench = Bench::running(APPLIES, None);
    bench.added();
    bench.asked();
    let engine = bench.programs.join("engine");
    let linked = bench.programs.join("linked");
    junction(&linked, &engine);
    let spelled = engine.display().to_string();
    for home in [
        spelled.clone(),
        spelled.to_uppercase(),
        format!("{spelled}\\"),
        spelled.replace('\\', "/"),
        linked.display().to_string(),
        // A folder in it, and the one around it.
        engine.join("lib").display().to_string(),
        bench.programs.display().to_string(),
    ] {
        let params = bench.declared(json!({"instance": PHONE, "home": home, "plan": true}));
        let line = refused(&bench, ADD, params);
        let refusal = &line["outcome"]["values"];
        assert_eq!(refusal["install_refusal"], "runner_home_in_use", "{home}");
        assert_eq!(
            refusal["path"],
            json!(at(&bench.programs, "engine")),
            "{home}: {line}"
        );
        assert_eq!(refusal["external_runner"], ENGINE, "{home}: {line}");
        assert_eq!(refusal["alias"], EMULATOR, "{home}: {line}");
        assert_eq!(refusal["json_pointer"], "/home", "{home}: {line}");
    }

    // Its own copy, in a folder whose name begins with the first one's.
    let copy = copy_of_the_engine(&bench, "engine-2");
    let (done, exit) = bench.confirmed(ADD, &second(&bench, &copy, PHONE));
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["runner"], SECOND, "the identifier it was given");
    assert_eq!(done["kind"], ENGINE, "{done}");
    let own = with(registered_in(&bench, "engine-2"), "instance", json!(PHONE));
    assert_eq!(
        bench.section(),
        json!({ENGINE: registered(&bench.programs), SECOND: own})
    );
    let in_file = runners(&bench);
    for (alias, id) in [(EMULATOR, ENGINE), (PHONE, SECOND)] {
        let runner = in_file.attached(ENGINE, alias).expect("its own copy");
        assert_eq!(runner.id, id, "{alias}");
    }
    bench.asked();

    // The phone's application has one of the kind now.
    let params = json!({"runner": ENGINE, "instance": PHONE, "plan": true});
    let line = refused(&bench, UPDATE, params);
    assert_eq!(top(&line, "install_refusal"), "runner_kind_in_use");
    assert_eq!(top(&line, "alias"), PHONE, "{line}");
    assert_eq!(top(&line, "external_runner"), SECOND, "{line}");
}

#[test]
fn external_l1_a4_what_names_anothers_copy_beside_a_folder_of_its_own_is_that_copy() {
    let bench = Bench::running(APPLIES, None);
    bench.added();
    bench.asked();
    let engine = (ENGINE, EMULATOR);
    // The folder given is its own, and the program is told of it; the engine is the other's.
    let told = json!({"args": ["--own={dir:host}", "--lib={dir:engine:lib}"]});
    let params = hosted(&bench, told.clone(), "host-2", Some("engine"), PHONE);
    let line = refused(&bench, ADD, params);
    assert_in_use(&bench, &line, "engine", engine, "/args/1");
    let listed = json!({"args": ["--own={dir:host}"], "files": ["engine:about.json"]});
    let params = hosted(&bench, listed, "host-2", Some("engine"), PHONE);
    let line = refused(&bench, ADD, params);
    assert_in_use(&bench, &line, "engine", engine, "/files/0");

    // With an engine of its own it is attached; that engine is its from then on, though its entry
    // has another folder.
    let copy = moved_engine(&bench, "engine-2");
    let params = hosted(&bench, told, "host-2", Some("engine-2"), PHONE);
    let (done, exit) = bench.confirmed(ADD, &params);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["runner"], OTHER, "{done}");
    bench.asked();
    let line = refused(&bench, ADD, second(&bench, &copy, PHONE));
    assert_in_use(&bench, &line, "engine-2", (OTHER, PHONE), "/home");
}

#[test]
fn external_l1_a5_a_folder_that_holds_only_the_program_is_not_the_copy_it_loads() {
    let told = || json!({"args": ["--lib={dir:engine:lib}"]});
    let unrelated = |bench: &Bench, line: &Value, home: &str, runner: &str| {
        assert_eq!(
            top(line, "install_refusal"),
            "runner_home_unrelated",
            "{line}"
        );
        assert_eq!(
            top(line, "path"),
            &json!(at(&bench.programs, home)),
            "{line}"
        );
        assert_eq!(top(line, "external_runner"), runner, "{line}");
        assert_eq!(top(line, "json_pointer"), "/args/0", "{line}");
    };
    let bench = Bench::running(APPLIES, None);
    for (home, alias) in [("host-2", EMULATOR), ("host-3", PHONE)] {
        let params = hosted(&bench, told(), home, Some("engine"), alias);
        let line = refused(&bench, ADD, params);
        unrelated(&bench, &line, home, OTHER);
    }

    // The first is in the file all the same, written by hand: a start reads it, and the second
    // application still gets nothing that is told of the one engine.
    let mut config = bench.document();
    config["external_runners"] = json!({OTHER: {
        "home": at(&bench.programs, "host-2"),
        "instance": EMULATOR,
        "program": at(&bench.programs, "host-2/runner.exe"),
        "args": [format!("--lib={}", at(&bench.programs, "engine/lib"))],
        "max_ms": 1_000,
        "device_access": "lent",
    }});
    write_json(&bench.config(), &config);
    bench.start();
    assert!(runners(&bench).attached(OTHER, EMULATOR).is_some());
    let params = hosted(&bench, told(), "host-3", Some("engine"), PHONE);
    let line = refused(&bench, ADD, params);
    unrelated(&bench, &line, "host-3", "engine_b_2");

    // A program that is all there is of it, and is told of no folder.
    let alone = json!({"args": ["--quiet", "--mode=fast"]});
    let params = hosted(&bench, alone, "host-3", None, PHONE);
    let (done, exit) = bench.confirmed(ADD, &params);
    assert_eq!(exit, 0, "{done}");
    let in_file = runners(&bench);
    let runner = in_file.attached(OTHER, PHONE).expect("attached");
    assert_eq!(
        runner.home.as_deref(),
        Some(Path::new(&at(&bench.programs, "host-3")))
    );
}

#[test]
fn external_l1_a3_a_phone_is_attached_without_a_restart_and_only_where_it_can_be_read() {
    let bench = Bench::running(APPLIES, None);
    let to_the_phone = bench.declared(json!({"instance": PHONE}));
    let (done, exit) = bench.confirmed(ADD, &to_the_phone);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(step_names(&done), ["check_config", "dry_run", "apply"]);
    assert_eq!(done["applied"], true, "{done}");
    assert_eq!(bench.asked(), ["dry run", "apply"], "nothing else");
    for alias in [EMULATOR, PHONE] {
        assert_eq!(bench.host.runtime.pause_of(alias), None, "{alias}");
    }
    assert_eq!(bench.section()[ENGINE]["instance"], PHONE);
    assert_eq!(
        bench.host.runtime.in_use.borrow().as_ref(),
        Some(&bench.document()),
        "in effect"
    );

    // A Runtime of before the revision, running and stopped.
    for runs in [true, false] {
        let bench = Bench::declaring(APPLIES, [5, 70], None);
        let mut config = bench.document();
        config["external_runners"] = json!({OTHER: entry(&bench.programs, true)});
        write_json(&bench.config(), &config);
        if runs {
            bench.start();
        }
        let attached = json!({"runner": OTHER, "instance": EMULATOR,
            "home": bench.programs.join("engine")});
        for (name, params) in [
            (ADD, bench.declared(json!({}))),
            (ADD, bench.declared(json!({"plan": true}))),
            (UPDATE, attached),
        ] {
            let line = refused(&bench, name, params);
            assert_eq!(top(&line, "install_refusal"), "interface_edge", "{line}");
            let edge = &line["edges"][0];
            assert_eq!(edge["interface"], "actingd-config", "{line}");
            assert_eq!(edge["parties"][0]["range"], json!([5, 70]), "{line}");
            assert_eq!(edge["parties"][1]["range"], json!([71, 71]), "{line}");
        }
        // What writes none of the three members is made as before.
        let again = bench.declared(json!({"runner": OTHER}));
        let again = without(without(again, "instance"), "home");
        let (line, exit) = bench.row(UPDATE, again);
        assert_eq!(exit, 0, "{line}");
        assert_eq!(line["unchanged"], true, "{line}");
        let (line, exit) = bench.row(REMOVE, json!({"runner": OTHER}));
        assert_eq!(exit, 0, "{line}");
        assert_eq!(bench.section(), json!({}));
    }
}

#[test]
fn external_l1_u1_one_update_attaches_a_registration_of_before() {
    let bench = before();
    let home = bench.programs.join("engine");
    let whole = json!({"runner": ENGINE, "instance": EMULATOR, "home": home});

    // One of the two alone says half of it; a folder none of its arguments names is not its.
    for (member, flag) in [("instance", "--instance"), ("home", "--home")] {
        let line = refused(&bench, UPDATE, without(whole.clone(), member));
        assert_usage(&line, flag, "required");
    }
    let copy = copy_of_the_engine(&bench, "engine-2");
    let line = refused(&bench, UPDATE, with(whole.clone(), "home", json!(copy)));
    assert_eq!(top(&line, "install_refusal"), "runner_home_unrelated");
    assert_eq!(
        top(&line, "path"),
        &json!(at(&bench.programs, "engine-2")),
        "{line}"
    );
    assert_eq!(top(&line, "external_runner"), ENGINE, "{line}");
    // Nor is the folder of its host, which the program lies in: its arguments name others.
    let host = json!(bench.programs.join("host"));
    let line = refused(&bench, UPDATE, with(whole.clone(), "home", host));
    assert_eq!(top(&line, "install_refusal"), "runner_home_unrelated");
    assert_eq!(top(&line, "json_pointer"), "/args/1", "{line}");
    // A second registration of its copy names it, and no application, since it is attached to none.
    let line = refused(&bench, ADD, bench.declared(json!({"plan": true})));
    assert_eq!(top(&line, "install_refusal"), "runner_home_in_use");
    assert_eq!(
        top(&line, "path"),
        &json!(at(&bench.programs, "engine")),
        "{line}"
    );
    assert_eq!(top(&line, "external_runner"), ENGINE, "{line}");
    assert_eq!(top(&line, "alias"), &Value::Null, "{line}");
    assert_eq!(top(&line, "json_pointer"), "/home", "{line}");

    let (done, exit) = bench.confirmed(UPDATE, &whole);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["file_list"], "kept", "{done}");
    assert_eq!(
        done["changes"],
        json!({"changed": [], "added": [], "removed": []}),
        "{done}"
    );
    assert_eq!(bench.asked(), ["dry run", "apply"], "no restart");
    assert_eq!(
        bench.section(),
        json!({ENGINE: registered(&bench.programs)}),
        "as an add writes it"
    );
    assert!(runners(&bench).attached(ENGINE, EMULATOR).is_some());
    // Said again, it changes nothing.
    let (line, exit) = bench.row(UPDATE, whole);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["unchanged"], true, "{line}");
}

#[test]
fn external_l1_u2_a_runner_goes_to_another_application_and_follows_its_program() {
    let bench = Bench::running(APPLIES, None);
    bench.added();
    let of_the_phone = |entry: Value| with(entry, "instance", json!(PHONE));
    let digest = |bytes: &str| json!(format!("sha256:{}", sha256_hex(bytes.as_bytes())));

    // Another application, everything else as it was: a file written over since is not taken in.
    let looked_at = registered(&bench.programs);
    let start = files::join_relative(&bench.programs, "adapter/start.txt");
    written(&start, "another start");
    let params = json!({"runner": ENGINE, "instance": PHONE});
    let (done, exit) = bench.confirmed(UPDATE, &params);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["instance"], PHONE, "{done}");
    assert_eq!(
        done["changes"],
        json!({"changed": [], "added": [], "removed": []}),
        "{done}"
    );
    assert_eq!(bench.section()[ENGINE], of_the_phone(looked_at));
    written(&start, "a start");
    bench.asked();

    // Nothing said is nothing done, not the files taken in as they are.
    let line = refused(&bench, UPDATE, json!({"runner": ENGINE}));
    assert_usage(&line, "--declaration", "required");

    // Another folder: a library there that is not the one registered is named, nothing written.
    let copy = copy_of_the_engine(&bench, "engine-2");
    let moved = json!({"runner": ENGINE, "home": copy});
    let line = refused(&bench, UPDATE, moved.clone());
    assert_eq!(top(&line, "install_refusal"), "runner_file_changed");
    let library = json!(at(&bench.programs, "engine-2/lib/One.bin"));
    assert_eq!(top(&line, "path"), &library, "{line}");
    assert_eq!(top(&line, "external_runner"), ENGINE, "{line}");
    assert_eq!(top(&line, "expected_sha256"), &digest("one"), "{line}");
    assert_eq!(
        top(&line, "actual_sha256"),
        &digest("one of the copy"),
        "{line}"
    );

    // The same files: moved, the application as it was.
    moved_engine(&bench, "engine-2");
    let (done, exit) = bench.confirmed(UPDATE, &moved);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["home"], json!(at(&bench.programs, "engine-2")));
    assert_eq!(done["changes"]["changed"], json!([]), "{done}");
    assert_eq!(
        done["changes"]["added"].as_array().map(Vec::len),
        Some(3),
        "{done}"
    );
    assert_eq!(
        bench.section()[ENGINE],
        of_the_phone(registered_in(&bench, "engine-2"))
    );
    assert_eq!(done["describe"]["read"], true, "{done}");
    bench.asked();

    // A folder without them: the first that is not there is named.
    fs::create_dir_all(bench.programs.join("empty")).expect("an empty folder");
    let params = json!({"runner": ENGINE, "home": bench.programs.join("empty"), "plan": true});
    let line = refused(&bench, UPDATE, params);
    assert_eq!(top(&line, "install_refusal"), "runner_file_unmatched");
    let missing = PathBuf::from(at(&bench.programs, "empty")).join("about.json");
    assert_eq!(top(&line, "path"), &json!(missing), "{line}");

    // From its declaration alone: where it belongs is kept.
    let declared = second(&bench, &bench.programs.join("engine-2"), PHONE);
    let mut params = without(without(declared, "instance"), "home");
    params["runner"] = json!(ENGINE);
    let (line, exit) = bench.row(UPDATE, params.clone());
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["unchanged"], true, "{line}");
    assert_eq!(line["file_list"], "listed", "{line}");

    // Another version of it: only the declaration takes it in, and the file that is another is named,
    // where it was and in a folder beside it.
    written(
        &files::join_relative(&bench.programs, "engine-2/lib/One.bin"),
        "a newer one",
    );
    let (done, exit) = bench.confirmed(UPDATE, &params);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(
        done["changes"],
        json!({"changed": [library], "added": [], "removed": []}),
        "{done}"
    );
    let next = copy_of_the_engine(&bench, "engine-3");
    let mut params = without(second(&bench, &next, PHONE), "instance");
    params["runner"] = json!(ENGINE);
    let (done, exit) = bench.confirmed(UPDATE, &params);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(
        done["changes"]["changed"],
        json!([at(&bench.programs, "engine-3/lib/One.bin")]),
        "{done}"
    );
    assert_eq!(
        bench.section()[ENGINE],
        of_the_phone(registered_in(&bench, "engine-3"))
    );
}

#[test]
fn external_l1_u3_an_update_to_the_copy_another_application_has_is_refused() {
    let bench = Bench::running(APPLIES, None);
    bench.added();
    let copy = moved_engine(&bench, "engine-2");
    let (done, exit) = bench.confirmed(ADD, &second(&bench, &copy, PHONE));
    assert_eq!(exit, 0, "{done}");
    bench.asked();
    let engine = bench.programs.join("engine");
    let alone = json!({"runner": SECOND, "home": engine});
    let mut declared = without(second(&bench, &engine, PHONE), "instance");
    declared["runner"] = json!(SECOND);
    for params in [alone.clone(), declared] {
        let line = refused(&bench, UPDATE, params);
        assert_in_use(&bench, &line, "engine", (ENGINE, EMULATOR), "/home");
    }
    // Another version of the program there is no less the other's.
    written(&engine.join("about.json"), "{}");
    let line = refused(&bench, UPDATE, alone);
    assert_in_use(&bench, &line, "engine", (ENGINE, EMULATOR), "/home");
}

#[test]
fn external_l1_u4_a_program_is_not_moved_while_an_argument_names_the_folder_it_left() {
    let bench = Bench::running(APPLIES, None);
    let engine = at(&bench.programs, "engine");
    let linked = bench.programs.join("linked");
    junction(&linked, Path::new(&engine));
    let copy = moved_engine(&bench, "engine-2");
    let moved = json!({"runner": ENGINE, "home": copy});
    // The registration with one argument more, in the file by another hand.
    let register = |argument: &str| {
        let mut entry = registered(&bench.programs);
        let args = entry["args"].as_array_mut().expect("the arguments");
        assert_eq!(args.len(), 4, "the fifth is the one asked about");
        args.push(json!(argument));
        let mut config = bench.document();
        config["external_runners"] = json!({ENGINE: entry});
        write_json(&bench.config(), &config);
        bench.start();
    };
    for argument in [
        format!("--cfg={}/about.json", engine.replace('\\', "/")),
        format!(r"--cfg={}\about.json", engine.to_uppercase()),
        json!({"dir": engine}).to_string(),
        format!(r"--cfg={}\about.json", linked.display()),
    ] {
        register(&argument);
        let line = refused(&bench, UPDATE, moved.clone());
        assert_eq!(
            top(&line, "install_refusal"),
            "runner_home_left_named",
            "{argument}: {line}"
        );
        assert_eq!(top(&line, "path"), &json!(engine), "{argument}: {line}");
        assert_eq!(top(&line, "external_runner"), ENGINE, "{argument}: {line}");
        assert_eq!(top(&line, "json_pointer"), "/args/4", "{argument}: {line}");
    }

    // As the entry writes the folder: it goes with the program.
    register(&format!(r"--cfg={engine}\about.json"));
    let (done, exit) = bench.confirmed(UPDATE, &moved);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["args"][4], r"--cfg={home}\about.json", "{done}");
    let in_file = runners(&bench);
    let runner = in_file.attached(ENGINE, EMULATOR).expect("attached");
    let told = format!(r"--cfg={}\about.json", at(&bench.programs, "engine-2"));
    assert_eq!(runner.filled_args()[4], told);
}

#[test]
fn external_l1_r1_a_removal_leaves_no_registration_and_names_the_working_folder() {
    let bench = Bench::running(APPLIES, None);
    bench.added();
    let folder = bench
        .temp
        .path()
        .join("runners-state")
        .join("private")
        .join("external-runners")
        .join(ENGINE);
    written(&folder.join("kept.txt"), "what the program left");

    let (line, exit) = bench.row(REMOVE, json!({"runner": ENGINE}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(bench.section(), json!({}), "nothing stays registered");
    assert_eq!(line["kind"], ENGINE, "{line}");
    assert_eq!(line["home"], json!(at(&bench.programs, "engine")), "{line}");
    assert_eq!(line["instance"], EMULATOR, "{line}");
    assert_eq!(
        line["work_dir"],
        json!({"path": files::plain(&folder), "exists": true}),
        "{line}"
    );
    assert_eq!(
        fs::read_to_string(folder.join("kept.txt")).expect("the file"),
        "what the program left"
    );
    let (line, _) = bench.row(LIST, json!({}));
    assert_eq!(line["runners"], json!([]), "{line}");
}

#[test]
fn external_l1_l1_the_list_says_where_each_runner_belongs_and_what_each_application_may_use() {
    let bench = Bench::running(APPLIES, None);
    bench.added();
    let mut config = bench.document();
    config["external_runners"][OTHER] = json!({
        "program": at(&bench.programs, "host/runner.exe"),
        "max_ms": 1_000,
        "device_access": "lent",
    });
    write_json(&bench.config(), &config);
    bench.start();

    let (line, exit) = bench.row(LIST, json!({}));
    assert_eq!(exit, 0, "{line}");
    let home = at(&bench.programs, "engine");
    for (index, row) in [
        json!({"runner": ENGINE, "kind": ENGINE, "home": home, "instance": EMULATOR}),
        json!({"runner": OTHER, "kind": OTHER, "home": null, "instance": null}),
    ]
    .into_iter()
    .enumerate()
    {
        for (member, value) in row.as_object().expect("the members") {
            let listed = &line["runners"][index];
            assert_eq!(listed.get(member), Some(value), "{member}: {listed}");
        }
    }
    assert_eq!(
        line["instances"],
        json!([
            {"instance": EMULATOR, "runners": [{"runner": ENGINE, "kind": ENGINE}]},
            {"instance": PHONE, "runners": []},
        ]),
        "{line}"
    );

    // Whose runs were asked for: of the attached one those on its own application.
    let of = |kind: &str, instance_id| {
        let kind = kind.to_owned();
        (kind.clone(), RunsOf { kind, instance_id })
    };
    let (own, phones) = (instance_id(&bench, 0), instance_id(&bench, 1));
    let asked = BTreeMap::from([of(ENGINE, Some(own)), of(OTHER, None)]);
    assert_eq!(
        bench.host.runtime.external_runs_asked.borrow().last(),
        Some(&asked)
    );
    let on = |at: u64, runner: &str, instance_id| {
        let mut row = run(at, &[(runner, ExternalDeviceAccess::Lent)]);
        row.status.instance_id = Some(instance_id);
        row
    };
    let rows = [
        on(90, ENGINE, phones),
        on(80, OTHER, phones),
        on(70, ENGINE, own),
        on(60, ENGINE, own),
    ];
    let mut seen = ExternalRunsSeen::default();
    assert!(seen.examine(&asked, &rows), "{seen:?}");
    let newest = |runner: &str| seen.latest[runner].first_fact_unix_ms;
    assert_eq!(newest(ENGINE), 70, "the phone's run is not its");
    assert_eq!(newest(OTHER), 80, "attached to none: on any");
}

#[test]
fn external_l1_h1_an_argument_names_the_folder_and_never_one_that_begins_like_it() {
    let home = Path::new(r"D:\programs\engine");
    for (argument, named) in [
        (r"D:\programs\engine", Some("{home}")),
        (r"--lib=D:\programs\engine\lib", Some(r"--lib={home}\lib")),
        (
            r"D:\programs\engine\one;D:\programs\engine",
            Some(r"{home}\one;{home}"),
        ),
        (r#"["D:\programs\engine"]"#, Some(r#"["{home}"]"#)),
        (r"D:\programs\engine/lib", Some("{home}/lib")),
        // It would not come back as it is.
        ("--lib=d:/PROGRAMS/engine/lib", None),
        (r"D:\Programs\engine", None),
        (r#"{"dir":"D:/programs/engine"}"#, None),
        ("file:///D:/programs/engine/about.json", None),
        (r"D:\programs\engine\one;D:/programs/engine", None),
        (r"D:\programs\engine-2\lib", None),
        (r"D:\programs\engine 2", None),
        (r"D:\programs", None),
        ("--quiet", None),
    ] {
        assert_eq!(home_in_text(argument, home).as_deref(), named, "{argument}");
        if let Some(named) = named {
            let filled = named.replace(HOME_PLACEHOLDER, r"D:\programs\engine");
            assert_eq!(filled, argument, "letter for letter");
        }
    }
}

#[test]
fn external_l1_h2_a_folder_an_argument_names_is_found_in_any_text() {
    let left = Path::new(r"D:\programs\engine");
    let now = Path::new(r"D:\programs\engine-2");
    // Whether it names the folder left, and whether it names another than the one it is in now.
    for (argument, still, another) in [
        (r"D:\programs\engine\lib", true, true),
        ("--lib=d:/PROGRAMS/engine", true, true),
        (r#"{"dir":"D:\\programs\\engine\\lib"}"#, true, true),
        (r#"{"dir":"D:/programs/engine"}"#, true, true),
        ("file:///D:/programs/engine/about.json", true, true),
        (r"[D:\programs\engine,D:\programs\data]", true, true),
        (r"{home}\lib;D:\programs\.\engine", true, true),
        // Right after an option's letter it is found, and no other folder is looked for there.
        ("-Id:/programs/engine/include", true, false),
        (r"D:\programs\engine-20", false, true),
        (r"D:\programs\engine 2\lib", false, true),
        (r"D:\programs", false, true),
        ("--lib=d:/PROGRAMS/engine-2/lib", false, false),
        (r"{home}\lib", false, false),
        (r"parts\engine", false, false),
        ("http://localhost:8080/engine", false, false),
        ("--quiet", false, false),
    ] {
        assert_eq!(names_folder_left(argument, left, now), still, "{argument}");
        assert_eq!(names_another_folder(argument, now), another, "{argument}");
    }
    // A place of the folder left that is in the one given too is not left behind.
    let around = Path::new(r"D:\programs");
    assert!(!names_folder_left("d:/programs/engine/lib", left, around));
}

#[test]
fn external_l1_i1_an_application_with_a_runner_is_not_removed_before_the_runner() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = removal::running(temp.path(), "attached", &host, removal::APPLIES);
    let attach_to = |alias: &str| {
        let mut config = removal::config_of(&root);
        config["external_runners"] = json!({ENGINE: {
            "kind": ENGINE,
            "home": temp.path().join("engine"),
            "instance": alias,
            "program": temp.path().join("runner.exe"),
            "args": ["{home}"],
            "max_ms": 1_000,
            "device_access": "lent",
        }});
        write_json(&root.join("actingd.config.json"), &config);
        *host.runtime.selection.borrow_mut() = Some(removal::file_hash(&root));
    };

    attach_to(removal::TARGET);
    let before = tree(&root);
    let (line, exit) = removal::remove(&host, &root);
    assert_eq!(exit, 1, "{line}");
    let refusal = &line["outcome"]["values"];
    assert_eq!(refusal["operation"], "install_instance_remove", "{line}");
    assert_eq!(refusal["install_refusal"], "instance_invalid", "{line}");
    assert_eq!(refusal["alias"], removal::TARGET, "{line}");
    assert_eq!(refusal["config_key"], "external_runners", "{line}");
    assert_eq!(refusal["external_runner"], ENGINE, "{line}");
    assert_eq!(
        line["next"],
        json!({"external_runner_remove": [["external-runner", "remove", ENGINE]]}),
        "{line}"
    );
    assert_eq!(tree(&root), before, "nothing is written");
    assert!(removal::request_words(&host).is_empty(), "nothing is asked");
    assert_eq!(host.runtime.pause_of(removal::TARGET), None);

    // Attached to the other one it is in nobody's way.
    attach_to(removal::OTHER);
    let (line, exit) = removal::remove(&host, &root);
    assert_eq!(exit, 0, "{line}");
    let after = removal::config_of(&root);
    assert_eq!(
        after["external_runners"][ENGINE]["instance"],
        removal::OTHER,
        "{line}"
    );
}
