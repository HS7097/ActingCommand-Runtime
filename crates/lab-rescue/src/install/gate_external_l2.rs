// SPDX-License-Identifier: AGPL-3.0-only

// External runners L2 (contracts/external-runner-declaration.md, "The second version"; contracts/
// install-cli.md, "Knowing a program by its folder"; the owner's direction of 12-27: a person gives the
// program's own folder and nothing else): a declaration of the second version, `external-runner add`
// from that folder alone and the read-only row `external-runner inspect`, on `gate_external_e3`'s bench.
// The bench has the production's shape (`bench`): two applications, one on an emulator and one on a
// phone; a registration written before `actingd-config` 71, with none of the three members and every
// digest, of an engine in a folder of its own; and beside the programs' folders a host with its
// declaration, `runner-hosts\neutral`. Nothing is fetched, started or waited for, and no device is
// touched; `inspected` holds every look to writing nothing and asking nothing.
// - a1: the application and the folder compose the whole entry: the host's program and files with their
//   digests, the program's own file without one, the folder named `{home}`, the optional folder and the
//   arguments in one group with it left out; the answer says where the declaration was, the version, the
//   answer about the adb server and the folders. With that folder given both are there, its file held.
// - a2: a declaration of the first version and the registration of before are as they were: every digest
//   written, its folders needed, and an update that names no declaration looks for none.
// - a3: a program that lies in its own folder may be told of another one, since the declaration says
//   which is its own; fix round 1: its digest is written all the same, and it is held to it.
// - h1: a `--home` that is not the program's is refused, whichever folder it is and whoever names the
//   declaration, so that two applications given wrong folders of one engine get neither; the folder under
//   its name must be the same one, and what is not the caller's to give is refused by name.
// - h2 (fix round 1): a declaration that calls the folder it is in the program's own is refused with that
//   folder, however it is written, a folder in it and the one around it too, so that two applications
//   given a host each never both get the one engine; a look says so of the `add`.
// - u1: an `update` from the declaration alone keeps the folder the runner has, follows one given under
//   either name, and refuses one that is not the program's; for the registration of before it needs both,
//   and a runner that is not there is said to be none.
// - u2 (fix round 1): a program told of another folder than its own goes to another application without
//   its declaration, everything else as it was; the copy it has is still one application's, and another
//   folder, or an entry attached to none, is asked about as before.
// - d1: a program's own file that is another one now keeps nothing from starting, one that is gone does,
//   and a file of its host that is another one does as before; so does every file of the registration of
//   before.
// - d2 (fix round 1): the host's program and files are held with `digests` `none` too, under a name of
//   the caller's and through a link in the program's own folder; a caller's file is not.
// - i1: a look answers what the plan of the `add` answers, with the digest its `--expect` takes; without
//   the application there is no digest; a candidate configuration is read in place of the root's; an
//   application that is not there is refused.
// - i2: a folder no declaration knows is `runner_not_recognised` with how many were looked at and what
//   each lacks, one that does not read and one of the first version among them, which keep the one that
//   knows its program from nothing; `add` is refused the same.
// - i3: a folder two declarations know is `runner_kind_ambiguous`; the one named is taken.
// - i4: a folder another runner has is said with that runner and its application, recognised or not, the
//   entry composed all the same and `add` said to refuse it; a registration of before has no
//   application; another copy is nobody's.
// - v1: the version is shown with whether it is in the range, never refused; one that is not there or
//   does not read is not guessed; a library's own is read from its version resource.
// - v2: the version resource is found in a library a linker made, and in nothing else.
// - v3 (fix round 1): a look and a plan each read the version's file once; one larger than the bound is a
//   version not read, with that bound, and refuses nothing.
// - g1: every mistake of the second version's members is refused with its place, and the first version
//   takes none of them.

use super::files;
use super::fixture::{sha256_hex, tree, write_json};
use super::gate_503_inst_keep::junction;
use super::gate_external_e3::{
    ADD, APPLIES, Bench, EMULATOR, ENGINE, PHONE, UPDATE, at, registered, top, written,
};
use super::runner_declaration::{self, Declaration, Expanded, Folders, KnownHome};
use super::runner_inspect::{DECLARATION_FILE, HOSTS_FOLDER};
use super::runner_version::{MAX_FILE_BYTES, file_version, image, reads};
use crate::codes::InstallLocation;
use actingcommand_contract::outcome::{FileState, Outcome};
use actingcommand_runtime_config::ExternalRunners;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const INSPECT: &str = "external-runner inspect";
/// The registration of before.
const OLD: &str = "engine_old";
/// The folder of the bench's host below the programs' folder.
const HOST: &str = "runner-hosts/neutral";
/// The declaration's answer about the adb server, in two lines.
const ADB_SERVER: &str =
    "It stops the server at its end when told to.\nIts host never tells it to.";

/// The declaration of the bench's host.
fn second() -> Value {
    json!({
        "schema_version": runner_declaration::SCHEMA_SECOND,
        "id": ENGINE,
        "label": "Neutral engine",
        "home": "engine",
        "detect": ["lib/One.bin", "about.json"],
        "versions": {
            "file": "about.json", "pointer": "/build/version", "min": "1.2", "max": "1.4",
        },
        "adb_server": ADB_SERVER,
        "folders": {
            "host": {"from": "declaration"},
            "overlay": {"from": "caller", "optional": true},
        },
        "program": "host:runner.exe",
        "files": ["host:jobs/*.txt", "engine:lib/One.bin", "overlay:*.txt"],
        "args": ["--engine={dir:engine}", ["--overlay", "{dir:overlay}"], "--quiet"],
        "max_ms": 900_000,
        "device_access": "lent",
    })
}

/// The path `relative` below the bench's programs.
fn below(bench: &Bench, relative: &str) -> PathBuf {
    files::join_relative(&bench.programs, relative)
}

/// A host in the folder `name` below the bench's programs with `declaration` beside it; the
/// declaration's path.
fn hosted(bench: &Bench, name: &str, declaration: &Value) -> PathBuf {
    let host = below(bench, name);
    written(&host.join("runner.exe"), "a host");
    written(&host.join("jobs").join("one.txt"), "a job");
    let path = host.join(DECLARATION_FILE);
    write_json(&path, declaration);
    path
}

/// A copy of the engine in the folder `name` below the bench's programs; its canonical path.
fn engine_in(bench: &Bench, name: &str) -> String {
    let folder = below(bench, name);
    written(&files::join_relative(&folder, "lib/One.bin"), "one");
    written(
        &folder.join("about.json"),
        r#"{"build": {"version": "1.2.3"}}"#,
    );
    at(&bench.programs, name)
}

fn digest(path: &str) -> String {
    sha256_hex(&fs::read(path).expect("a file"))
}

/// The registration of before, of an engine in `engine-old`: whole paths, every digest, no application.
fn old(bench: &Bench) -> Value {
    let program = at(&bench.programs, "host/runner.exe");
    let library = at(&bench.programs, "engine-old/lib/One.bin");
    json!({
        "program": program,
        "sha256": digest(&program),
        "files": [{"path": library, "sha256": digest(&library)}],
        "args": [format!("--lib={}", at(&bench.programs, "engine-old/lib"))],
        "max_ms": 1_000,
        "device_access": "lent",
    })
}

/// The bench of the module documentation, its Runtime running.
fn bench() -> Bench {
    let bench = Bench::stopped(APPLIES, None);
    engine_in(&bench, "engine-old");
    let mut config = bench.document();
    config["external_runners"] = json!({OLD: old(&bench)});
    write_json(&bench.config(), &config);
    hosted(&bench, HOST, &second());
    bench.start();
    bench
}

/// The entry an `add` of the engine in the folder `home` for the application `alias` writes from the
/// bench's host, no overlay given.
fn composed(bench: &Bench, home: &str, alias: &str) -> Value {
    let host = |file: &str| at(&bench.programs, &format!("{HOST}/{file}"));
    let (program, job) = (host("runner.exe"), host("jobs/one.txt"));
    json!({
        "kind": ENGINE,
        "home": at(&bench.programs, home),
        "instance": alias,
        "program": program,
        "sha256": digest(&program),
        "files": [
            {"path": job, "sha256": digest(&job)},
            {"path": at(&bench.programs, &format!("{home}/lib/One.bin"))},
        ],
        "args": ["--engine={home}", "--quiet"],
        "max_ms": 900_000,
        "device_access": "lent",
        "label": "Neutral engine",
    })
}

/// The words an `external-runner inspect` and an `external-runner add` of the engine for the emulator's
/// application share: the application and the folder.
fn engine_for_the_emulator(bench: &Bench) -> Value {
    json!({"instance": EMULATOR, "home": below(bench, "engine")})
}

/// The engine added for the emulator's application by its folder alone.
fn added(bench: &Bench) -> Value {
    let (done, exit) = bench.confirmed(ADD, &engine_for_the_emulator(bench));
    assert_eq!(exit, 0, "{done}");
    done
}

/// The parameters of an `add` for the emulator's application of a program that is the engine's own file,
/// told of the folder `data` alone, which the caller gives.
fn of_its_own_folder(bench: &Bench) -> Value {
    let mut document = second();
    document["folders"] = json!({"overlay": {"from": "caller"}});
    document["program"] = json!("engine:lib/One.bin");
    document["files"] = json!([]);
    document["args"] = json!(["--overlay={dir:overlay}"]);
    json!({
        "instance": EMULATOR,
        "home": below(bench, "engine"),
        "declaration": hosted(bench, "elsewhere", &document),
        "dir": [format!("overlay={}", at(&bench.programs, "data"))],
    })
}

/// The runners of the root's file, as a start reads them.
fn runners(bench: &Bench) -> ExternalRunners {
    ExternalRunners::parse(&bench.section()).expect("a section a start reads")
}

/// The file that keeps the program of `runner` from starting now, and its state, as the Runtime checks
/// it before a start.
fn stopped_by(bench: &Bench, runner: &str) -> Option<(usize, FileState)> {
    let refusal = runners(bench).recheck(runner).err()?;
    Some((refusal.file_index()?, refusal.file_state()?))
}

/// The line of `external-runner inspect` with `params`: nothing is written, asked or run.
fn inspected(bench: &Bench, params: Value) -> (Value, u8) {
    let before = tree(bench.temp.path());
    bench.asked();
    bench.host.log.borrow_mut().clear();
    let answered = bench.row(INSPECT, params);
    assert_eq!(tree(bench.temp.path()), before, "nothing is written");
    assert!(bench.asked().is_empty(), "nothing is asked");
    assert!(bench.host.log.borrow().is_empty(), "no program is run");
    answered
}

/// The refusal of the row `name` with `params`, which writes nothing.
fn refused(bench: &Bench, name: &str, params: Value) -> Value {
    let before = tree(&bench.root);
    let (line, exit) = bench.row(name, params);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(tree(&bench.root), before, "nothing is written: {line}");
    line
}

/// `line` refuses the option `flag` with `problem`.
fn assert_usage(line: &Value, flag: &str, problem: &str) {
    assert_eq!(line["outcome"]["code"], "actingctl_usage_invalid", "{line}");
    assert_eq!(top(line, "argument"), flag, "{line}");
    assert_eq!(top(line, "argument_problem"), problem, "{line}");
}

/// `line` refuses the folder `home` as none a declaration knows.
fn assert_not_recognised(line: &Value, home: &str, count: u64, pointer: &Value) {
    assert_eq!(
        top(line, "install_refusal"),
        "runner_not_recognised",
        "{line}"
    );
    assert_eq!(top(line, "path"), home, "{line}");
    assert_eq!(top(line, "count"), count, "{line}");
    assert_eq!(top(line, "json_pointer"), pointer, "{line}");
}

/// The states of the declarations an answer looked at, in its order.
fn states(line: &Value) -> Vec<&str> {
    let rows = line["declarations"].as_array().expect("the declarations");
    let states = rows.iter().map(|row| row["state"].as_str());
    states.map(|state| state.expect("a state")).collect()
}

#[test]
fn external_l2_a1_the_programs_folder_alone_composes_the_whole_entry() {
    let bench = bench();
    let before = bench.section()[OLD].clone();
    let done = added(&bench);
    assert_eq!(bench.asked(), ["dry run", "apply"], "no restart");
    assert_eq!(
        bench.section(),
        json!({OLD: before, ENGINE: composed(&bench, "engine", EMULATOR)})
    );
    let engine = at(&bench.programs, "engine");
    let in_file = runners(&bench);
    let runner = in_file.attached(ENGINE, EMULATOR).expect("attached");
    assert_eq!(
        runner.filled_args(),
        [format!("--engine={engine}"), "--quiet".to_owned()]
    );
    let host = at(&bench.programs, HOST);
    let declaration = below(&bench, HOST).join(DECLARATION_FILE);
    assert_eq!(
        done["declaration"],
        json!({"path": files::plain(&fs::canonicalize(declaration).expect("the file")),
            "source": "beside_program"}),
        "{done}"
    );
    assert_eq!(
        done["version"],
        json!({"min": "1.2", "max": "1.4", "file": at(&bench.programs, "engine/about.json"),
            "version": "1.2.3", "read": true, "in_range": true}),
        "{done}"
    );
    assert_eq!(done["adb_server"], ADB_SERVER, "as it is written");
    assert_eq!(
        done["folders"],
        json!([
            {"name": "host", "from": "declaration", "optional": false, "path": host},
            {"name": "overlay", "from": "caller", "optional": true, "path": null},
        ]),
        "{done}"
    );
    assert_eq!(
        done["matched"]["files"],
        json!([
            {"item": "host:jobs/*.txt", "count": 1},
            {"item": "engine:lib/One.bin", "count": 1},
        ]),
        "{done}"
    );

    // With the overlay both are there, and its file is held.
    written(&below(&bench, "data/theme.txt"), "a theme");
    let data = at(&bench.programs, "data");
    let params = json!({
        "instance": PHONE,
        "home": engine_in(&bench, "engine-2"),
        "dir": [format!("overlay={data}")],
        "plan": true,
    });
    let (plan, exit) = bench.row(ADD, params);
    assert_eq!(exit, 0, "{plan}");
    assert_eq!(
        plan["args"],
        json!(["--engine={home}", "--overlay", data, "--quiet"]),
        "{plan}"
    );
    assert_eq!(plan["files"], 3, "{plan}");
    assert_eq!(plan["files_sha256_written"], 2, "{plan}");
    assert_eq!(plan["folders"][1]["path"], json!(data), "{plan}");
}

#[test]
fn external_l2_a2_the_first_version_and_a_registration_of_before_are_as_they_were() {
    let bench = bench();
    let before = bench.section()[OLD].clone();
    // Its folders are the caller's to name, though a host beside the program knows it.
    let mut alone = bench.declared(json!({"plan": true}));
    alone
        .as_object_mut()
        .expect("an object")
        .shift_remove("dir");
    let line = refused(&bench, ADD, alone);
    assert_usage(&line, "--dir", "required");
    let done = bench.added();
    assert_eq!(
        bench.section(),
        json!({OLD: before, ENGINE: registered(&bench.programs)}),
        "every digest written"
    );
    for member in ["declaration", "version", "adb_server", "folders"] {
        assert!(done.get(member).is_none(), "{member}: {done}");
    }

    // The registration of before is attached with what it has.
    let home = at(&bench.programs, "engine-old");
    let params = json!({"runner": OLD, "instance": PHONE, "home": home});
    let (done, exit) = bench.confirmed(UPDATE, &params);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["file_list"], "kept", "{done}");
    let now = &bench.section()[OLD];
    assert_eq!(now["files"], before["files"], "its digests too");
    assert_eq!(now["program"], before["program"]);
    assert_eq!(now["sha256"], before["sha256"]);
}

#[test]
fn external_l2_a3_a_program_of_its_own_folder_may_be_told_of_another() {
    let bench = bench();
    let whole = of_its_own_folder(&bench);
    let mut alone = whole.clone();
    alone
        .as_object_mut()
        .expect("an object")
        .shift_remove("dir");
    let line = refused(&bench, ADD, alone);
    assert_usage(&line, "--dir overlay", "required");
    let (done, exit) = bench.confirmed(ADD, &whole);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["program_sha256_written"], true, "{done}");
    let program = at(&bench.programs, "engine/lib/One.bin");
    let entry = &bench.section()[ENGINE];
    assert_eq!(entry["home"], json!(at(&bench.programs, "engine")));
    assert_eq!(entry["program"], json!(program));
    assert_eq!(entry["sha256"], json!(digest(&program)));
    let data = at(&bench.programs, "data");
    assert_eq!(entry["args"], json!([format!("--overlay={data}")]));

    // What is started is what was looked at, in the folder that is updated freely too.
    assert_eq!(stopped_by(&bench, ENGINE), None);
    written(Path::new(&program), "a newer one");
    let changed = Some((0, FileState::Sha256Mismatch));
    assert_eq!(stopped_by(&bench, ENGINE), changed);
}

#[test]
fn external_l2_h1_a_folder_that_is_not_the_programs_is_refused() {
    let bench = bench();
    let declaration = below(&bench, HOST).join(DECLARATION_FILE);
    let engine = at(&bench.programs, "engine");
    // Two applications, each given a folder of its own that is not the engine's, and one engine.
    for (alias, name) in [(EMULATOR, "overlay-1"), (PHONE, "overlay-2")] {
        written(&below(&bench, name).join("theme.txt"), "a theme");
        let home = at(&bench.programs, name);
        let named = json!({"instance": alias, "home": home, "declaration": declaration});
        let line = refused(&bench, ADD, named.clone());
        assert_not_recognised(&line, &home, 1, &json!("/detect/0"));
        let beside = json!({"instance": alias, "home": home});
        let line = refused(&bench, ADD, beside);
        assert_not_recognised(&line, &home, 1, &Value::Null);
        let mut both = named;
        both["dir"] = json!([format!("engine={engine}"), format!("overlay={home}")]);
        let line = refused(&bench, ADD, both);
        assert_usage(&line, "--home", "conflicting");
    }
    // The host's own folder is none either.
    let host = at(&bench.programs, HOST);
    let line = refused(
        &bench,
        ADD,
        json!({"instance": PHONE, "home": host, "declaration": declaration}),
    );
    assert_not_recognised(&line, &host, 1, &json!("/detect/0"));
    // What the declaration takes from elsewhere is not the caller's to give, nor is a name it has not.
    for name in ["host", "other"] {
        let params = json!({"instance": PHONE, "home": engine, "dir": [format!("{name}={host}")]});
        let line = refused(&bench, ADD, params);
        assert_usage(&line, &format!("--dir {name}"), "unusable");
    }
    assert_eq!(bench.section(), json!({OLD: old(&bench)}));

    // The same folder under both names is one.
    let params = json!({"instance": EMULATOR, "home": engine, "dir": [format!("engine={engine}")]});
    let (done, exit) = bench.confirmed(ADD, &params);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(
        bench.section()[ENGINE],
        composed(&bench, "engine", EMULATOR)
    );
}

#[test]
fn external_l2_h2_the_folder_the_declaration_is_in_is_never_the_programs_own() {
    let bench = bench();
    // It calls that folder the program's own, known by the file `known_by`, and the engine one more
    // folder its program is told of.
    let calling = |known_by: &str| {
        let mut document = second();
        document["detect"] = json!([known_by]);
        document["folders"] = json!({"lib": {"from": "caller"}});
        document["program"] = json!(format!("engine:{known_by}"));
        document["files"] = json!([]);
        document["args"] = json!(["--lib={dir:lib}"]);
        document
    };
    let engine = at(&bench.programs, "engine");
    let added_by = |alias: &str, home: &str, declaration: &Path| {
        json!({"instance": alias, "home": home, "declaration": declaration,
            "dir": [format!("lib={engine}")]})
    };
    let of_the_host = |line: &Value, home: &str| {
        assert_eq!(
            top(line, "install_refusal"),
            "runner_home_of_host",
            "{line}"
        );
        assert_eq!(top(line, "path"), home, "{line}");
        assert_eq!(top(line, "json_pointer"), "/home", "{line}");
    };
    // Two applications, each given a host of its own, and one engine.
    for (alias, name) in [(EMULATOR, HOST), (PHONE, "runner-hosts/other")] {
        let declaration = hosted(&bench, name, &calling("runner.exe"));
        let home = at(&bench.programs, name);
        let params = added_by(alias, &home, &declaration);
        of_the_host(&refused(&bench, ADD, params.clone()), &home);
        let (line, exit) = inspected(&bench, params);
        assert_eq!(exit, 0, "{line}");
        assert_eq!(states(&line), ["recognised"], "{line}");
        assert_eq!(line["registration"], Value::Null, "{line}");
        of_the_host(&json!({"outcome": line["add_refused"]}), &home);
    }

    // However it is written.
    let declaration = below(&bench, HOST).join(DECLARATION_FILE);
    let host = at(&bench.programs, HOST);
    let linked = below(&bench, "linked");
    junction(&linked, Path::new(&host));
    for home in [
        host.to_uppercase(),
        format!("{host}\\"),
        host.replace('\\', "/"),
        linked.display().to_string(),
    ] {
        let line = refused(&bench, ADD, added_by(PHONE, &home, &declaration));
        of_the_host(&line, &host);
    }
    // A folder in it, and the one around it.
    let jobs = format!("{HOST}/jobs");
    for (name, known_by) in [
        (jobs.as_str(), "one.txt"),
        (HOSTS_FOLDER, "neutral/runner.exe"),
    ] {
        let declaration = hosted(&bench, HOST, &calling(known_by));
        let home = at(&bench.programs, name);
        let line = refused(&bench, ADD, added_by(PHONE, &home, &declaration));
        of_the_host(&line, &home);
    }
    assert_eq!(bench.section(), json!({OLD: old(&bench)}));
}

#[test]
fn external_l2_u1_an_update_from_the_declaration_needs_no_other_folder() {
    let bench = bench();
    added(&bench);
    let declaration = below(&bench, HOST).join(DECLARATION_FILE);
    let alone = json!({"runner": ENGINE, "declaration": declaration});
    let (line, exit) = bench.row(UPDATE, alone.clone());
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["unchanged"], true, "{line}");
    assert_eq!(line["declaration"]["source"], "given", "{line}");

    // A newer host, and the engine in another folder, by the name the declaration has for it.
    written(&below(&bench, HOST).join("runner.exe"), "a newer host");
    let next = engine_in(&bench, "engine-2");
    let mut moved = alone.clone();
    moved["dir"] = json!([format!("engine={next}")]);
    let (done, exit) = bench.confirmed(UPDATE, &moved);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["home"], json!(next), "{done}");
    assert_eq!(
        bench.section()[ENGINE],
        composed(&bench, "engine-2", EMULATOR)
    );
    // And without the declaration, as every runner: the host's digest stays, the engine's folder goes.
    let next = engine_in(&bench, "engine-3");
    let (done, exit) = bench.confirmed(UPDATE, &json!({"runner": ENGINE, "home": next}));
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["file_list"], "kept", "{done}");
    assert_eq!(
        bench.section()[ENGINE],
        composed(&bench, "engine-3", EMULATOR)
    );

    let data = at(&bench.programs, "data");
    let mut wrong = alone;
    wrong["home"] = json!(data);
    let line = refused(&bench, UPDATE, wrong);
    assert_not_recognised(&line, &data, 1, &json!("/detect/0"));

    // The registration of before has neither the folder nor an application to keep.
    let old = json!({"runner": OLD, "declaration": declaration});
    let line = refused(&bench, UPDATE, old.clone());
    assert_usage(&line, "--home", "required");
    let mut half = old;
    half["home"] = json!(at(&bench.programs, "engine-old"));
    let line = refused(&bench, UPDATE, half);
    assert_usage(&line, "--instance", "required");
    let line = refused(
        &bench,
        UPDATE,
        json!({"runner": "engine_z", "declaration": declaration}),
    );
    assert_eq!(
        top(&line, "install_refusal"),
        "runner_not_registered",
        "{line}"
    );
}

#[test]
fn external_l2_u2_a_program_told_of_another_folder_goes_to_another_application_as_it_is() {
    let bench = bench();
    let whole = of_its_own_folder(&bench);
    let (done, exit) = bench.confirmed(ADD, &whole);
    assert_eq!(exit, 0, "{done}");
    let mut entry = bench.section()[ENGINE].clone();
    entry["instance"] = json!(PHONE);
    let (done, exit) = bench.confirmed(UPDATE, &json!({"runner": ENGINE, "instance": PHONE}));
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["file_list"], "kept", "{done}");
    assert_eq!(bench.section()[ENGINE], entry, "everything else as it was");

    // The copy is one application's all the same.
    let engine = at(&bench.programs, "engine");
    let line = refused(&bench, ADD, whole);
    assert_eq!(
        top(&line, "install_refusal"),
        "runner_home_in_use",
        "{line}"
    );
    assert_eq!(top(&line, "path"), engine.as_str(), "{line}");
    assert_eq!(top(&line, "alias"), PHONE, "{line}");

    // Another folder is asked about, and so is an entry that is attached to none.
    let next = engine_in(&bench, "engine-2");
    let unrelated = |params: Value| {
        let line = refused(&bench, UPDATE, params);
        assert_eq!(
            top(&line, "install_refusal"),
            "runner_home_unrelated",
            "{line}"
        );
        assert_eq!(top(&line, "path"), next.as_str(), "{line}");
        assert_eq!(top(&line, "json_pointer"), "/args/0", "{line}");
    };
    unrelated(json!({"runner": ENGINE, "home": next}));
    let mut by_hand = entry;
    by_hand["kind"] = json!("engine_z");
    by_hand["home"] = json!(next);
    by_hand["program"] = json!(at(&bench.programs, "engine-2/lib/One.bin"));
    by_hand
        .as_object_mut()
        .expect("an object")
        .shift_remove("instance");
    let mut config = bench.document();
    config["external_runners"]["engine_z"] = by_hand;
    write_json(&bench.config(), &config);
    bench.start();
    unrelated(json!({"runner": "engine_z", "instance": EMULATOR}));
}

#[test]
fn external_l2_d1_the_programs_own_files_are_only_there_and_its_hosts_are_held() {
    let bench = bench();
    added(&bench);
    let stopped_by = |runner: &str| stopped_by(&bench, runner);
    let library = below(&bench, "engine/lib/One.bin");
    let job = below(&bench, HOST).join("jobs").join("one.txt");
    assert_eq!(stopped_by(ENGINE), None);
    assert_eq!(stopped_by(OLD), None);

    written(&library, "a newer one");
    assert_eq!(stopped_by(ENGINE), None, "it is updated freely");
    written(&job, "another job");
    assert_eq!(stopped_by(ENGINE), Some((1, FileState::Sha256Mismatch)));
    written(&job, "a job");
    assert_eq!(stopped_by(ENGINE), None);
    fs::rename(&library, library.with_extension("gone")).expect("move the file away");
    assert_eq!(stopped_by(ENGINE), Some((2, FileState::Missing)));

    written(&below(&bench, "engine-old/lib/One.bin"), "a newer one");
    assert_eq!(stopped_by(OLD), Some((1, FileState::Sha256Mismatch)));
}

#[test]
fn external_l2_d2_the_hosts_files_are_held_whatever_the_declaration_says() {
    let bench = bench();
    written(&below(&bench, "data/theme.txt"), "a theme");
    let host = at(&bench.programs, HOST);
    let program = at(&bench.programs, &format!("{HOST}/runner.exe"));
    let job = at(&bench.programs, &format!("{HOST}/jobs/one.txt"));
    let held_job = json!({"path": job, "sha256": digest(&job)});
    // Under a name of the caller's.
    let mut document = second();
    document["digests"] = json!("none");
    document["folders"] = json!({"own": {"from": "caller"}, "overlay": {"from": "caller"}});
    document["program"] = json!("own:runner.exe");
    document["files"] = json!(["own:jobs/*.txt", "engine:lib/One.bin", "overlay:*.txt"]);
    let data = at(&bench.programs, "data");
    let params = json!({
        "instance": EMULATOR,
        "home": below(&bench, "engine"),
        "declaration": hosted(&bench, HOST, &document),
        "dir": [format!("own={host}"), format!("overlay={data}")],
    });
    let (done, exit) = bench.confirmed(ADD, &params);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["program_sha256_written"], true, "{done}");
    let entry = bench.section()[ENGINE].clone();
    assert_eq!(entry["sha256"], json!(digest(&program)));
    assert_eq!(
        entry["files"],
        json!([
            held_job,
            {"path": at(&bench.programs, "engine/lib/One.bin")},
            {"path": at(&bench.programs, "data/theme.txt")},
        ])
    );

    // Under the name of the program's own folder, which a link leads out of.
    let engine = engine_in(&bench, "engine-2");
    junction(&below(&bench, "engine-2/linked"), Path::new(&host));
    document["folders"] = json!({});
    document["program"] = json!("engine:linked/runner.exe");
    document["files"] = json!(["engine:linked/jobs/*.txt", "engine:lib/One.bin"]);
    document["args"] = json!(["{dir:engine}"]);
    let params = json!({
        "instance": PHONE,
        "home": engine,
        "declaration": hosted(&bench, HOST, &document),
    });
    let (done, exit) = bench.confirmed(ADD, &params);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(done["program_sha256_written"], true, "{done}");
    let linked = done["runner"].as_str().expect("its identifier");
    let entry = bench.section()[linked].clone();
    assert_eq!(entry["program"], json!(program));
    assert_eq!(entry["sha256"], json!(digest(&program)));
    let library = at(&bench.programs, "engine-2/lib/One.bin");
    assert_eq!(entry["files"], json!([{"path": library}, held_job]));

    // The host's program itself is one that may not be another now.
    for runner in [ENGINE, linked] {
        assert_eq!(stopped_by(&bench, runner), None, "{runner}");
    }
    written(Path::new(&program), "another host");
    let changed = Some((0, FileState::Sha256Mismatch));
    for runner in [ENGINE, linked] {
        assert_eq!(stopped_by(&bench, runner), changed, "{runner}");
    }
}

#[test]
fn external_l2_i1_a_look_answers_what_the_add_would_register() {
    let bench = bench();
    let (line, exit) = inspected(&bench, engine_for_the_emulator(&bench));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
    assert_eq!(line["kind"], ENGINE, "{line}");
    assert_eq!(line["label"], "Neutral engine", "{line}");
    assert_eq!(line["home"], json!(at(&bench.programs, "engine")), "{line}");
    assert_eq!(line["version"]["version"], "1.2.3", "{line}");
    assert_eq!(line["adb_server"], ADB_SERVER, "{line}");
    assert_eq!(line["folders"][1]["name"], "overlay", "{line}");
    assert_eq!(line["in_use"], Value::Null, "{line}");
    assert_eq!(line["add_refused"], Value::Null, "{line}");
    assert_eq!(states(&line), ["recognised"], "{line}");
    // External runners L3: the folder of the root's placed hosts first, though none was ever placed.
    let root = files::plain(&fs::canonicalize(&bench.root).expect("the root"));
    assert_eq!(
        line["searched"],
        json!([
            format!("{root}\\{HOSTS_FOLDER}"),
            at(&bench.programs, HOSTS_FOLDER)
        ]),
        "{line}"
    );
    assert_eq!(line["config"]["in_effect"], "yes", "{line}");
    let mut plan = engine_for_the_emulator(&bench);
    plan["plan"] = json!(true);
    let (plan, exit) = bench.row(ADD, plan);
    assert_eq!(exit, 0, "{plan}");
    let registration = line["registration"].as_object().expect("the entry's part");
    for (member, value) in registration {
        assert_eq!(plan.get(member), Some(value), "{member}: {plan}");
    }
    for member in ["runner", "entry_sha256", "program", "args", "files", "home"] {
        assert!(registration.contains_key(member), "{member}: {line}");
    }

    // Without the application it is no whole entry, and in a candidate it is looked at beside that one.
    let candidate = bench.temp.path().join("candidate.json");
    let mut config = bench.document();
    config["external_runners"] = json!({ENGINE: old(&bench)});
    write_json(&candidate, &config);
    let params = json!({"home": below(&bench, "engine"), "config": candidate});
    let (line, exit) = inspected(&bench, params);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["config"]["in_effect"], "not_applicable", "{line}");
    let registration = &line["registration"];
    assert_eq!(registration["entry_sha256"], Value::Null, "{line}");
    assert_eq!(registration["instance"], Value::Null, "{line}");
    assert_eq!(registration["runner"], "engine_a_2", "{line}");
    assert_eq!(registration["args"][0], "--engine={home}", "{line}");

    let gone = json!({"home": below(&bench, "engine"), "instance": "neutral.gone"});
    let (line, exit) = inspected(&bench, gone);
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top(&line, "install_refusal"), "instance_invalid", "{line}");
    let (line, _) = inspected(&bench, json!({"home": "engine"}));
    assert_usage(&line, "<home>", "not_absolute");

    // The digest the look answered is the one the `add` takes.
    let (line, _) = inspected(&bench, engine_for_the_emulator(&bench));
    let mut add = engine_for_the_emulator(&bench);
    add["expect"] = line["registration"]["entry_sha256"].clone();
    let (done, exit) = bench.row(ADD, add);
    assert_eq!(exit, 0, "{done}");
    assert_eq!(
        bench.section()[ENGINE],
        composed(&bench, "engine", EMULATOR)
    );
}

#[test]
fn external_l2_i2_a_folder_no_declaration_knows_is_not_guessed_at() {
    let bench = bench();
    written(
        &below(&bench, "runner-hosts/broken").join(DECLARATION_FILE),
        "no json",
    );
    let first = json!({
        "schema_version": runner_declaration::SCHEMA, "id": "engine_b", "program": "host:runner.exe",
        "max_ms": 1_000, "device_access": "lent",
    });
    hosted(&bench, "runner-hosts/older", &first);
    // They keep the one that knows the program from nothing, and are named.
    let (line, exit) = inspected(&bench, json!({"home": below(&bench, "engine")}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        states(&line),
        ["unread", "recognised", "no_detect"],
        "{line}"
    );
    let unread = &line["declarations"][0];
    assert_eq!(unread["cause"]["code"], "install_command_refused", "{line}");
    assert_eq!(unread["id"], Value::Null, "{line}");

    let data = at(&bench.programs, "data");
    let (line, exit) = inspected(&bench, json!({"home": data}));
    assert_eq!(exit, 1, "{line}");
    assert_not_recognised(&line, &data, 3, &Value::Null);
    assert_eq!(states(&line), ["unread", "file_missing", "no_detect"]);
    assert_eq!(line["declarations"][1]["missing"], "lib/One.bin", "{line}");
    assert_eq!(line["in_use"], Value::Null, "{line}");
    assert!(line.get("registration").is_none(), "{line}");
    let linked = &line["outcome"]["causes"][0]["values"];
    assert_eq!(
        linked["install_refusal"], "runner_declaration_invalid",
        "{line}"
    );
    let line = refused(&bench, ADD, json!({"instance": PHONE, "home": data}));
    assert_not_recognised(&line, &data, 3, &Value::Null);

    // The one named alone, and what it asks for that is not there.
    let named = below(&bench, HOST).join(DECLARATION_FILE);
    let (line, exit) = inspected(&bench, json!({"home": data, "declaration": named}));
    assert_eq!(exit, 1, "{line}");
    assert_not_recognised(&line, &data, 1, &json!("/detect/0"));
    assert_eq!(line["declarations"][0]["source"], "given", "{line}");
    assert_eq!(line["searched"], json!([]), "{line}");

    // No host beside it at all.
    let alone = bench.temp.path().join("alone").join("engine");
    written(&files::join_relative(&alone, "lib/One.bin"), "one");
    let alone = files::plain(&fs::canonicalize(alone).expect("the folder"));
    let (line, exit) = inspected(&bench, json!({"home": alone}));
    assert_eq!(exit, 1, "{line}");
    assert_not_recognised(&line, &alone, 0, &Value::Null);
    assert_eq!(line["declarations"], json!([]), "{line}");
}

#[test]
fn external_l2_i3_a_folder_two_declarations_know_is_not_guessed_at() {
    let bench = bench();
    let mut other = second();
    other["id"] = json!("engine_z");
    let other = hosted(&bench, "runner-hosts/other", &other);
    let engine = at(&bench.programs, "engine");
    let ambiguous = |line: &Value| {
        assert_eq!(
            top(line, "install_refusal"),
            "runner_kind_ambiguous",
            "{line}"
        );
        assert_eq!(top(line, "path"), &json!(engine), "{line}");
        assert_eq!(top(line, "count"), 2, "{line}");
    };
    let (line, exit) = inspected(&bench, json!({"home": engine}));
    assert_eq!(exit, 1, "{line}");
    ambiguous(&line);
    assert_eq!(states(&line), ["recognised", "recognised"], "{line}");
    let params = json!({"instance": PHONE, "home": engine});
    ambiguous(&refused(&bench, ADD, params));

    let named = json!({"home": engine, "declaration": other});
    let (line, exit) = inspected(&bench, named);
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["kind"], "engine_z", "{line}");
}

#[test]
fn external_l2_i4_a_folder_another_runner_has_is_said_with_that_runner_and_its_application() {
    let bench = bench();
    added(&bench);
    let engine = at(&bench.programs, "engine");
    let of_the_emulator = json!({"path": engine, "external_runner": ENGINE, "alias": EMULATOR});
    let (line, exit) = inspected(&bench, json!({"instance": PHONE, "home": engine}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["in_use"], of_the_emulator, "{line}");
    assert_eq!(line["registration"]["instance"], PHONE, "{line}");
    let refused = &line["add_refused"]["values"];
    assert_eq!(refused["install_refusal"], "runner_home_in_use", "{line}");
    for member in ["path", "external_runner", "alias"] {
        assert_eq!(refused[member], of_the_emulator[member], "{line}");
    }
    // A folder in it is no program, and that copy all the same.
    let lib = at(&bench.programs, "engine/lib");
    let (line, exit) = inspected(&bench, json!({"home": lib}));
    assert_eq!(exit, 1, "{line}");
    assert_not_recognised(&line, &lib, 0, &Value::Null);
    assert_eq!(line["in_use"], of_the_emulator, "{line}");
    // A registration of before has that copy, and no application.
    let old = at(&bench.programs, "engine-old");
    let (line, exit) = inspected(&bench, json!({"home": old}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        line["in_use"],
        json!({"path": old, "external_runner": OLD, "alias": null}),
        "{line}"
    );

    let own = engine_in(&bench, "engine-2");
    let (line, exit) = inspected(&bench, json!({"instance": PHONE, "home": own}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["in_use"], Value::Null, "{line}");
    assert_eq!(line["add_refused"], Value::Null, "{line}");
    assert_eq!(line["registration"]["runner"], "engine_a_2", "{line}");
}

#[test]
fn external_l2_v1_a_version_outside_the_range_is_shown_and_one_not_there_is_not_guessed() {
    let bench = bench();
    let about = below(&bench, "engine/about.json");
    let version = |params: Value| {
        let (line, exit) = inspected(&bench, params);
        assert_eq!(exit, 0, "{line}");
        line["version"].clone()
    };
    let engine = || json!({"home": below(&bench, "engine")});
    for (written_there, shown, in_range) in [
        (json!("1.4.9"), json!("1.4.9"), json!(true)),
        (json!("v1.2.0-beta.3"), json!("v1.2.0-beta.3"), json!(true)),
        (json!("1.1.9"), json!("1.1.9"), json!(false)),
        (json!("1.5"), json!("1.5"), json!(false)),
        (json!("nightly"), json!("nightly"), Value::Null),
        (Value::Null, Value::Null, Value::Null),
    ] {
        write_json(&about, &json!({"build": {"version": written_there}}));
        let row = version(engine());
        assert_eq!(row["version"], shown, "{row}");
        assert_eq!(row["read"], json!(!shown.is_null()), "{row}");
        assert_eq!(row["in_range"], in_range, "{row}");
        assert!(row.get("cause").is_none(), "{row}");
    }
    written(&about, "no json");
    let row = version(engine());
    assert_eq!(row["read"], false, "{row}");
    assert_eq!(row["cause"]["code"], "foreign_data_error", "{row}");

    // Out of the range it is registered all the same, and the plan said so.
    write_json(&about, &json!({"build": {"version": "2.0.0"}}));
    let done = added(&bench);
    assert_eq!(done["version"]["in_range"], false, "{done}");

    // A library's own, a range alone, and none at all.
    let mut document = second();
    document["versions"] = json!({"file": "lib/One.bin", "min": "4.1", "max": "4"});
    let declaration = hosted(&bench, "elsewhere", &document);
    let library = below(&bench, "engine/lib/One.bin");
    fs::write(&library, image::of_version([4, 1, 0, 7])).expect("the library");
    let named = || json!({"home": below(&bench, "engine"), "declaration": declaration});
    let row = version(named());
    assert_eq!(row["version"], "4.1.0.7", "{row}");
    assert_eq!(row["in_range"], true, "{row}");
    written(&library, "no library");
    let row = version(named());
    assert_eq!(row["read"], false, "{row}");
    assert!(row.get("cause").is_none(), "{row}");
    document["versions"] = json!({"max": "4"});
    write_json(&declaration, &document);
    let row = version(named());
    assert_eq!(
        row,
        json!({"min": null, "max": "4", "file": null, "version": null, "read": false,
            "in_range": null})
    );
    document
        .as_object_mut()
        .expect("an object")
        .shift_remove("versions");
    write_json(&declaration, &document);
    assert_eq!(version(named()), Value::Null);
}

#[test]
fn external_l2_v2_a_version_resource_is_read_from_a_library_and_from_nothing_else() {
    let whole = image::of_version([10, 0, 26100, 1]);
    assert_eq!(file_version(&whole).as_deref(), Some("10.0.26100.1"));
    assert_eq!(
        file_version(&image::of_version([0; 4])),
        None,
        "it says none"
    );
    for length in [0, 1, 0x40, 0x80, 0x100, 0x400, 0x440, 0x490] {
        assert_eq!(file_version(&whole[..length]), None, "cut at {length}");
    }
    assert_eq!(file_version(b"{\"version\": \"1.2.3\"}"), None);
    // One a linker made: this system's own.
    let system = std::env::var_os("SystemRoot").expect("the system's folder");
    let library = Path::new(&system).join("System32").join("kernel32.dll");
    let version = file_version(&fs::read(library).expect("the library")).expect("its version");
    let parts = version.split('.').collect::<Vec<_>>();
    assert_eq!(parts.len(), 4, "{version}");
    assert!(parts[0].parse::<u16>().is_ok_and(|major| major >= 6));
}

#[test]
fn external_l2_v3_the_versions_file_is_read_once_and_a_larger_one_than_the_bound_is_not() {
    let bench = bench();
    let engine = engine_for_the_emulator(&bench);
    let mut plan = engine.clone();
    plan["plan"] = json!(true);
    reads::take();
    for (name, params) in [(INSPECT, engine.clone()), (ADD, plan)] {
        let (line, exit) = bench.row(name, params);
        assert_eq!(exit, 0, "{line}");
        assert_eq!(line["version"]["version"], "1.2.3", "{line}");
        assert_eq!(reads::take(), 1, "{name}");
    }

    let about = below(&bench, "engine/about.json");
    let large = fs::File::create(about).expect("the file");
    large.set_len(MAX_FILE_BYTES + 1).expect("its size");
    let (line, exit) = bench.row(INSPECT, engine);
    assert_eq!(exit, 0, "{line}");
    let version = &line["version"];
    assert_eq!(version["read"], false, "{line}");
    assert_eq!(version["version"], Value::Null, "{line}");
    assert_eq!(version["in_range"], Value::Null, "{line}");
    let cause = &version["cause"];
    assert_eq!(cause["code"], "mcp_file_too_large", "{line}");
    assert_eq!(cause["values"]["limit_bytes"], MAX_FILE_BYTES, "{line}");
    assert_eq!(line["add_refused"], Value::Null, "{line}");
}

/// `document` written as the declaration of the bench's host and read for the engine's folder.
fn expanded(bench: &Bench, document: &Value) -> Result<Expanded, Outcome> {
    let path = hosted(bench, HOST, document);
    let home = PathBuf::from(at(&bench.programs, "engine"));
    let known = KnownHome {
        given: Some(&home),
        registered: None,
    };
    Declaration::read(InstallLocation::ExternalRunnerAdd, &path)?.expand(&Folders::default(), known)
}

/// The members a mistake writes, and the place it is refused with.
type Mistake = (Value, &'static str);

#[test]
fn external_l2_g1_every_mistake_of_the_second_versions_members_is_refused_with_its_place() {
    let bench = bench();
    assert!(expanded(&bench, &second()).is_ok());
    let mistakes: Vec<Mistake> = vec![
        (json!({"home": null}), "/home"),
        (json!({"home": "The engine"}), "/home"),
        (json!({"detect": null}), "/detect"),
        (json!({"detect": []}), "/detect"),
        (json!({"detect": ["about.json", "lib/*.bin"]}), "/detect/1"),
        (json!({"detect": ["../engine/about.json"]}), "/detect/0"),
        (json!({"adb_server": null}), "/adb_server"),
        (json!({"adb_server": " \n"}), "/adb_server"),
        (json!({"adb_server": "a\tb"}), "/adb_server"),
        (json!({"adb_server": "a".repeat(2_049)}), "/adb_server"),
        (json!({"versions": {}}), "/versions"),
        (json!({"versions": {"min": "1", "from": "a"}}), "/versions"),
        (json!({"versions": {"min": "1.x"}}), "/versions/min"),
        (json!({"versions": {"min": "v1"}}), "/versions/min"),
        (json!({"versions": {"max": "1."}}), "/versions/max"),
        (
            json!({"versions": {"min": "2.1", "max": "2.0"}}),
            "/versions/max",
        ),
        (
            json!({"versions": {"max": "2", "pointer": "/version"}}),
            "/versions/pointer",
        ),
        (
            json!({"versions": {"max": "2", "file": "about.json", "pointer": "version"}}),
            "/versions/pointer",
        ),
        (
            json!({"versions": {"max": "2", "file": "engine:about.json"}}),
            "/versions/file",
        ),
        (json!({"folders": []}), "/folders"),
        (
            json!({"folders": {"host": {"from": "home"}}}),
            "/folders/host",
        ),
        (
            json!({"folders": {"host": {"from": "declaration", "optional": true}}}),
            "/folders/host",
        ),
        (
            json!({"folders": {"host": {"from": "declaration", "path": "a"}}}),
            "/folders/host",
        ),
        (
            json!({"folders": {"engine": {"from": "caller"}}}),
            "/folders/engine",
        ),
        // A folder an item names is declared, one declared is named, and the program's is always there.
        (
            json!({"folders": {"host": {"from": "declaration"}}}),
            "/files/2",
        ),
        (
            json!({"files": [], "args": ["{dir:engine}"]}),
            "/folders/overlay",
        ),
        (json!({"program": "overlay:runner.exe"}), "/program"),
        (json!({"program": "runner.exe"}), "/program"),
        (json!({"args": [[]]}), "/args/0"),
        (json!({"args": ["{dir:gone}"]}), "/args/0"),
        (
            json!({"args": ["--quiet", ["{dir:engine}", 1]]}),
            "/args/1/1",
        ),
        // The program is told of its folder, or lies in it; what goes with the overlay tells it nothing.
        (json!({"args": ["--quiet"]}), "/home"),
        (
            json!({"args": [["{dir:engine}", "{dir:overlay}"]]}),
            "/home",
        ),
        (json!({"work_dir": "anywhere"}), "/work_dir"),
    ];
    for (members, pointer) in mistakes {
        let mut document = second();
        for (name, value) in members.as_object().expect("the members") {
            document[name.as_str()] = value.clone();
        }
        let Err(refused) = expanded(&bench, &document) else {
            panic!("{members} is taken");
        };
        let value = |key: &str| refused.value(key).cloned().unwrap_or_default();
        assert_eq!(
            value("install_refusal"),
            "runner_declaration_invalid",
            "{members}: {refused}"
        );
        assert_eq!(value("json_pointer"), pointer, "{members}: {refused}");
    }

    // The first version has none of them.
    for (member, pointer) in [
        ("home", "/home"),
        ("detect", "/detect"),
        ("versions", "/versions"),
        ("adb_server", "/adb_server"),
        ("folders", "/folders"),
        ("args", "/args/0"),
    ] {
        let mut document = json!({
            "schema_version": runner_declaration::SCHEMA, "id": ENGINE, "program": "host:runner.exe",
            "max_ms": 1_000, "device_access": "lent",
        });
        document[member] = json!([["--quiet"]]);
        let path = hosted(&bench, HOST, &document);
        let host = at(&bench.programs, HOST);
        let params = json!({
            "instance": EMULATOR, "home": host, "declaration": path, "dir": [format!("host={host}")],
        });
        let line = refused(&bench, ADD, params);
        assert_eq!(
            top(&line, "install_refusal"),
            "runner_declaration_invalid",
            "{member}: {line}"
        );
        assert_eq!(top(&line, "json_pointer"), pointer, "{member}: {line}");
    }
}
