// SPDX-License-Identifier: AGPL-3.0-only

// External runners E3 (contracts/install-cli.md, "Changing one external runner"; contracts/
// external-runner-declaration.md): the rescue rows `external-runner add`, `external-runner remove`
// and `external-runner update`, on made-up files in a temporary folder and a root whose fake Runtime
// compares the file a change names with the configuration it uses (`FakeRuntime::runners_changed`).
// Nothing is started, fetched or waited for.
// The declaration (`runner_declaration::expand`):
// - d1: names match whatever their case, `exclude` takes files out, and what is left is in the order
//   of its relative path in lowercase, each file once, the program not among them; how many files each
//   item matched or took out is counted, and an `exclude` that takes nothing out named.
// - d2: with `digests` `files` (and without the member) the program and every file have their
//   digest, with `none` neither.
// - d3: the three placeholders become canonical absolute paths; any other brace, and `{file:...}` of
//   a file that is not registered, are refused.
// - d4: four named folders, one of them used by an argument alone; one that is missing and one that
//   is not used are refused by name, and so is each word that names no folder.
// - d5: `label` and `describe` go into the entry, and an answer shows them with the name and the
//   version read; what cannot be read is said and refuses nothing.
// - d6: 512 files are taken, 513 refused with both numbers.
// - d7: every other mistake is refused with its place, a list or a program that matches nothing by
//   its own word.
// - d8: a junction that leads out of a named folder refuses nothing: the plan and the finished `add`
//   name the program, the file and the folder it led out, each with its item and where it is; `**`
//   does not enter it, and says so.
// The rows:
// - p1: `--plan` writes nothing and asks the Runtime for nothing; its digest is what `--expect`
//   takes: none, another one, and the same once a file changed are each refused, nothing written.
// - p2: a digest that is not the entry's is refused by an update that would change nothing too, of
//   the root's configuration and of a candidate; without one, or with the entry's own, it is
//   `unchanged`.
// - o1: other runners the file has otherwise than the Runtime are named by `--plan`, by the finished
//   `add` and by its undo, each added, removed or updated, and the undo leaves them in effect.
// - h1: add, update (from the declaration: a file changed, then one more) and remove, each with a dry
//   run, the swap, the apply and the two checks, no pause, no close, no start; every other value of
//   the file and the members' order as they were; a removal names the working folder and the package.
// - h2: a runner in use: the file put back byte for byte, the instances named, nothing unfinished.
// - h3: an apply with no answer: `op resume` checks a change that took effect, sends one that did
//   not again, and with no Runtime ends unchecked naming the start and the undo.
// - h4: each check after the apply fails alone.
// - h5: a removal of a runner that is only in the file, never in effect: the file alone changes, and
//   its undo changes the file alone too, a Runtime on a file of the same bytes.
// - r1: a refusal that was recorded, the operation stopped before or after the file was put back: `op
//   resume` ends it refused, the file from before in place, nothing asked or swapped again.
// - u1: `undo` of an applied change puts the file back and applies it; with the Runtime stopped the
//   file alone; with the runner in use it is refused, the change standing as it did, and passes once
//   the run ended.
// - u2: `undo` of a change made while none ran, once a Runtime started on it, applies too; a file
//   another hand changed refuses it.
// - u3: `undo` of an apply that got no answer applies the file from before whatever the Runtime shows:
//   one still making the change, one that made it and one that did not all end on that file.
// - u4: the kept copy copied back by hand keeps nothing from ending: `undo` is refused while the runner
//   is in use, the operation as it was, and passes once the run ended; `op resume` of an apply with no
//   answer ends too.
// - u5 (since 0.12.195): an undo whose own apply got no answer, run again, says that the Runtime took
//   the file from before when it had used the change, by the lost apply or by this one, and that it is
//   not known (`null`) when the Runtime did not show the change then, or is gone since.
// - s1: a Runtime that declares 37, and one whose configuration differs elsewhere too, stop the
//   command: nothing swapped, nothing restarted, `next` naming `config replace` of the candidate.
// - c1: with no Runtime running the file alone is swapped, under the stopped rule.
// - k1: `--config` changes a candidate without a root, the version before kept; never the root's own
//   (which file that is, as the programs find it: `apps/actinglab/tests/external_runner_candidate.rs`).
// - v1: the section in effect is read from its row of the Runtime's configuration facts.
// - e4 (External runners E4): the tasks a pause still holds over a runner a change registers are asked
//   of a Runtime that declares `runtime-client` 40 and named by the finished `add` and by the undo of a
//   removal; of one that declares 39 they are neither asked nor named.
// - e4_r1 (since 0.12.195): `op resume` of an apply with no answer names them when it sends the apply
//   again, and answers `null` when the Runtime uses the change already; nothing of a removal, nor of a
//   Runtime that declares 39.
// External runners L1: every `add` here attaches the runner to the emulator's application by the
// engine's folder, which its arguments then name `{home}` (`registered`); what the rows make of the
// application and the folder is `gate_external_l1`'s, which uses this file's bench.

use super::files;
use super::fixture::{
    BuildSpec, C1, FakeChange, FakeHost, Skip, code, live_root, run, sha256_hex, tree, word,
    write_json,
};
use super::gate_503_inst_keep::junction;
use super::host::RunningImage;
use super::runner_declaration::{self, Declaration, Expanded, Folders, KnownHome, MAX_FILES};
use super::runner_edit;
use super::runtime::config_seen;
use crate::agent_channel::Answer as Answered;
use crate::codes::InstallLocation;
use crate::rescue::{self, Context};
use crate::rescue_reads;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    CONFIG_PARAMETERS_FACT_PREFIX, FactScalar, FactValue, OriginModule, RunnerPausedTask,
    RuntimeFactRecord, RuntimeFactScope,
};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use tempfile::TempDir;

pub(super) const ADD: &str = "external-runner add";
pub(super) const REMOVE: &str = "external-runner remove";
pub(super) const UPDATE: &str = "external-runner update";
pub(super) const LIST: &str = "external-runner";
/// The runner the declaration names, and one registered before it.
pub(super) const ENGINE: &str = "engine_a";
const OTHER: &str = "engine_b";
/// The applications of the bench's configuration, one on an emulator and one on a phone.
pub(super) const EMULATOR: &str = "neutral.a";
pub(super) const PHONE: &str = "neutral.phone";
/// The `runtime-client` range of a Runtime that applies a change of the runners, and of one before.
pub(super) const APPLIES: [u64; 2] = [18, 38];
const BEFORE: [u64; 2] = [18, 37];
/// The `actingd-config` range of a Runtime whose runners name an application.
const ATTACHES: [u64; 2] = [5, 71];
const GAME: &str = "neutral-game";

/// The folders the declaration's files are in, below `base`.
fn programs(base: &Path) -> PathBuf {
    let base = base.join("programs");
    for (name, bytes) in [
        ("host/runner.exe", "a program"),
        ("adapter/start.txt", "a start"),
        ("engine/lib/One.bin", "one"),
        ("engine/lib/deep/two.BIN", "two"),
        ("engine/lib/skip.bin", "skipped"),
        (
            "engine/about.json",
            r#"{"name": "Neutral engine", "build": {"version": "1.2.3"}}"#,
        ),
    ] {
        written(&files::join_relative(&base, name), bytes);
    }
    fs::create_dir_all(base.join("data")).expect("the data folder");
    base
}

pub(super) fn written(path: &Path, bytes: &str) {
    fs::create_dir_all(path.parent().expect("a parent")).expect("create a folder");
    fs::write(path, bytes).expect("write a file");
}

/// The canonical spelling of the path `relative` below `base`.
pub(super) fn at(base: &Path, relative: &str) -> String {
    let path = files::join_relative(base, relative);
    files::plain(&fs::canonicalize(path).expect("a path that is there"))
}

/// The declaration of [`ENGINE`]; `data` is a folder only an argument uses.
fn declaration() -> Value {
    json!({
        "schema_version": runner_declaration::SCHEMA,
        "id": ENGINE,
        "program": "host:Runner.exe",
        "files": [
            "adapter:start.txt",
            "engine:LIB/**/*.bin",
            "engine:lib/one.*",
            "engine:about.json",
        ],
        "exclude": ["engine:lib/Skip.*", "engine:lib/none.bin"],
        "args": ["--quiet", "{file:adapter:start.txt}", "--lib={dir:engine:lib}", "{dir:data}"],
        "max_ms": 900_000,
        "device_access": "lent",
        "label": "Neutral engine",
        "describe": {
            "file": "engine:about.json", "name": "/name", "version": "/build/version",
        },
    })
}

/// External runners L1: [`entry`] with its digests as an `add` of the bench registers it: attached to
/// the emulator's application by the engine's folder, the argument that names a folder in it told so.
pub(super) fn registered(base: &Path) -> Value {
    let mut entry = entry(base, true);
    entry["kind"] = json!(ENGINE);
    entry["home"] = json!(at(base, "engine"));
    entry["instance"] = json!(EMULATOR);
    entry["args"][2] = json!(format!("--lib={{home}}{MAIN_SEPARATOR}lib"));
    entry
}

/// The entry [`declaration`] reads as against `base`, the digests written when `digests`.
pub(super) fn entry(base: &Path, digests: bool) -> Value {
    let listed = [
        "engine/about.json",
        "engine/lib/deep/two.BIN",
        "engine/lib/One.bin",
        "adapter/start.txt",
    ];
    let sha256 = |relative: &str| {
        let bytes = fs::read(files::join_relative(base, relative)).expect("a file");
        json!(sha256_hex(&bytes))
    };
    let rows = listed
        .iter()
        .map(|relative| {
            let mut row = json!({"path": at(base, relative)});
            if digests {
                row["sha256"] = sha256(relative);
            }
            row
        })
        .collect::<Vec<_>>();
    let mut entry = json!({
        "program": at(base, "host/runner.exe"),
        "files": rows,
        "args": [
            "--quiet",
            at(base, "adapter/start.txt"),
            format!("--lib={}", at(base, "engine/lib")),
            at(base, "data"),
        ],
        "max_ms": 900_000,
        "device_access": "lent",
        "label": "Neutral engine",
        "describe": {
            "file": at(base, "engine/about.json"),
            "name": "/name",
            "version": "/build/version",
        },
    });
    if digests {
        entry["sha256"] = sha256("host/runner.exe");
    }
    entry
}

/// The words of `--dir` for the folders `names` of `base`.
fn dirs(base: &Path, names: &[&str]) -> Vec<String> {
    names
        .iter()
        .map(|name| format!("{name}={}", base.join(name).display()))
        .collect()
}

/// The folders the declaration uses.
const FOLDERS: [&str; 4] = ["host", "adapter", "engine", "data"];

/// The folders `words` name, read as the row reads them.
fn folders(words: &[String]) -> Result<Folders, Outcome> {
    let mut params = Map::new();
    params.insert("dir".to_owned(), json!(words));
    Folders::of(rescue_reads::read_here(ADD, &params).expect("the row's constant"))
}

/// `document` written beside `base` and read against its folders `names`.
fn expand_with(base: &Path, document: &Value, names: &[&str]) -> Result<Expanded, Outcome> {
    let path = base.join("declaration.json");
    write_json(&path, document);
    let folders = folders(&dirs(base, names))?;
    Declaration::read(InstallLocation::ExternalRunnerAdd, &path)?
        .expand(&folders, KnownHome::default())
}

fn expand(base: &Path, document: &Value) -> Result<Expanded, Outcome> {
    expand_with(base, document, &FOLDERS)
}

/// The value `key` of a refusal, as text.
fn value_of(outcome: &Outcome, key: &str) -> String {
    outcome
        .value(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn external_e3_d1_names_match_in_any_case_and_the_files_are_sorted_and_listed_once() {
    let temp = TempDir::new().expect("tempdir");
    let base = programs(temp.path());
    let expanded = expand(&base, &declaration()).expect("the declaration reads");
    let path = base.join("declaration.json");
    let read = Declaration::read(InstallLocation::ExternalRunnerAdd, &path).expect("it reads");
    assert_eq!(read.id, ENGINE);
    assert_eq!(expanded.entry, entry(&base, true));
    let paths = expanded.entry["files"]
        .as_array()
        .expect("the files")
        .iter()
        .map(|file| file["path"].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        paths,
        [
            json!(at(&base, "engine/about.json")),
            json!(at(&base, "engine/lib/deep/two.BIN")),
            json!(at(&base, "engine/lib/One.bin")),
            json!(at(&base, "adapter/start.txt")),
        ]
    );
    assert_eq!(
        expanded.matched,
        json!({
            "files": [
                {"item": "adapter:start.txt", "count": 1},
                {"item": "engine:LIB/**/*.bin", "count": 3},
                {"item": "engine:lib/one.*", "count": 1},
                {"item": "engine:about.json", "count": 1},
            ],
            "exclude": [
                {"item": "engine:lib/Skip.*", "count": 1},
                {"item": "engine:lib/none.bin", "count": 0},
            ],
        })
    );
    assert_eq!(expanded.exclude_unmatched, ["engine:lib/none.bin"]);
    assert!(expanded.passed_over.is_empty(), "{expanded:?}");
    assert!(expanded.outside.is_empty(), "{expanded:?}");

    // A list that matches the program too: it is the program alone.
    let mut document = declaration();
    document["files"] = json!(["host:*.exe", "adapter:start.txt"]);
    document["exclude"] = json!([]);
    document["args"] = json!(["{dir:engine}", "{dir:data}"]);
    document
        .as_object_mut()
        .expect("an object")
        .shift_remove("describe");
    let expanded = expand(&base, &document).expect("the declaration reads");
    assert_eq!(
        expanded.entry["files"].as_array().map(Vec::len),
        Some(1),
        "{expanded:?}"
    );
}

#[test]
fn external_e3_d2_the_digests_are_of_every_file_and_the_program_or_of_none() {
    let temp = TempDir::new().expect("tempdir");
    let base = programs(temp.path());
    let mut document = declaration();
    document["digests"] = json!("files");
    let expanded = expand(&base, &document).expect("the declaration reads");
    assert_eq!(expanded.entry, entry(&base, true));
    let bytes = expanded.bytes;

    document["digests"] = json!("none");
    let expanded = expand(&base, &document).expect("the declaration reads");
    assert_eq!(expanded.entry, entry(&base, false));
    assert_eq!(expanded.bytes, bytes, "the bytes are counted all the same");
}

#[test]
fn external_e3_d3_the_placeholders_become_canonical_paths_and_no_other_brace_passes() {
    let temp = TempDir::new().expect("tempdir");
    let base = programs(temp.path());
    let with_first = |argument: &str| {
        let mut document = declaration();
        document["args"] = json!([argument, "{dir:data}"]);
        expand(&base, &document)
    };
    for (argument, filled) in [
        ("{dir:engine}", at(&base, "engine")),
        ("{dir:engine:LIB/deep}", at(&base, "engine/lib/deep")),
        ("{file:host:runner.exe}", at(&base, "host/runner.exe")),
        (
            "a={file:engine:lib/one.bin};b={dir:adapter}",
            format!(
                "a={};b={}",
                at(&base, "engine/lib/One.bin"),
                at(&base, "adapter")
            ),
        ),
    ] {
        // On a file system that tells names apart by case, only a folder of the case written is
        // there (the files are found by the declaration's own rule).
        if argument.contains("LIB") && !base.join("engine").join("LIB").exists() {
            continue;
        }
        let expanded = with_first(argument)
            .unwrap_or_else(|refused| panic!("{argument} is filled in: {refused}"));
        assert_eq!(expanded.entry["args"][0], json!(filled), "{argument}");
    }
    for argument in [
        "{engine}",
        "{dir:engine",
        "dir:engine}",
        "{work_dir}",
        "{dir:Engine}",
        "{dir:engine:lib/*}",
        "{dir:engine:../host}",
        "{}",
        // There, but excluded: not registered.
        "{file:engine:lib/skip.bin}",
    ] {
        let refused = with_first(argument).expect_err(argument);
        assert_eq!(
            value_of(&refused, "install_refusal"),
            "runner_declaration_invalid",
            "{argument}"
        );
        assert_eq!(value_of(&refused, "json_pointer"), "/args/0", "{argument}");
    }
    for argument in ["{dir:engine:gone}", "{file:engine:gone.bin}"] {
        let refused = with_first(argument).expect_err(argument);
        assert_eq!(
            value_of(&refused, "install_refusal"),
            "runner_file_unmatched",
            "{argument}"
        );
    }
}

#[test]
fn external_e3_d4_four_folders_are_taken_and_a_missing_or_unused_one_is_named() {
    let temp = TempDir::new().expect("tempdir");
    let base = programs(temp.path());
    // `data` is used by an argument alone and names no file.
    assert!(expand(&base, &declaration()).is_ok());
    let refused = expand_with(&base, &declaration(), &["host", "adapter", "engine"])
        .expect_err("a folder nobody gave");
    assert_eq!(value_of(&refused, "argument"), "--dir data", "{refused}");
    assert_eq!(value_of(&refused, "argument_problem"), "required");
    let mut document = declaration();
    document["args"] = json!([]);
    let refused = expand(&base, &document).expect_err("a folder nothing uses");
    assert_eq!(value_of(&refused, "argument"), "--dir data", "{refused}");
    assert_eq!(value_of(&refused, "argument_problem"), "unusable");

    // One folder alone needs no name in the declaration.
    let document = json!({
        "schema_version": runner_declaration::SCHEMA, "id": ENGINE, "program": "runner.exe",
        "max_ms": 1_000, "device_access": "lent",
    });
    let expanded = expand_with(&base, &document, &["host"]).expect("the declaration reads");
    assert_eq!(
        expanded.entry["program"],
        json!(at(&base, "host/runner.exe"))
    );

    let host = base.join("host").display().to_string();
    for (words, problem) in [
        (vec!["host".to_owned()], "not_recognised"),
        (vec![format!("Host={host}")], "not_recognised"),
        (vec!["host=programs/host".to_owned()], "not_absolute"),
        (vec![format!("host={host}-gone")], "unusable"),
        (
            vec![format!("host={host}"), format!("host={host}")],
            "repeated",
        ),
    ] {
        let refused = folders(&words).expect_err(problem);
        assert_eq!(value_of(&refused, "argument"), "--dir", "{words:?}");
        assert_eq!(value_of(&refused, "argument_problem"), problem, "{words:?}");
    }
}

#[test]
fn external_e3_d6_five_hundred_and_twelve_files_are_the_most() {
    let temp = TempDir::new().expect("tempdir");
    let base = programs(temp.path());
    for n in 0..MAX_FILES {
        written(&base.join("data").join(format!("part-{n:04}.bin")), "");
    }
    let mut document = declaration();
    document["files"] = json!(["data:part-*.bin"]);
    document["exclude"] = json!([]);
    document["args"] = json!(["{dir:adapter}", "{dir:engine}"]);
    document
        .as_object_mut()
        .expect("an object")
        .shift_remove("describe");
    let expanded = expand(&base, &document).expect("512 files are taken");
    assert_eq!(
        expanded.entry["files"].as_array().map(Vec::len),
        Some(MAX_FILES)
    );
    written(&base.join("data").join("part-last.bin"), "");
    let refused = expand(&base, &document).expect_err("one more is refused");
    assert_eq!(
        value_of(&refused, "install_refusal"),
        "runner_files_too_many"
    );
    assert_eq!(refused.value("count"), Some(&json!(513)), "{refused}");
    assert_eq!(refused.value("limit_count"), Some(&json!(512)), "{refused}");
}

/// One change of a declaration's member at a JSON pointer's parent, by name.
type Mistake = (&'static str, Value, &'static str, &'static str);

#[test]
fn external_e3_d7_every_mistake_of_a_declaration_is_refused_with_its_place() {
    let temp = TempDir::new().expect("tempdir");
    let base = programs(temp.path());
    let invalid = "runner_declaration_invalid";
    let unmatched = "runner_file_unmatched";
    let mistakes: Vec<Mistake> = vec![
        (
            "schema_version",
            json!("other.v1"),
            invalid,
            "/schema_version",
        ),
        ("work_dir", json!("anywhere"), invalid, "/work_dir"),
        ("id", json!("Engine A"), invalid, "/id"),
        ("id", Value::Null, invalid, "/id"),
        ("program", json!(7), invalid, "/program"),
        ("program", json!("host:*.exe"), invalid, "/program"),
        ("program", json!("runner.exe"), invalid, "/program"),
        ("program", json!("host:gone.exe"), unmatched, "/program"),
        ("files", json!("adapter:start.txt"), invalid, "/files"),
        ("files", json!([1]), invalid, "/files/0"),
        (
            "files",
            json!(["engine:../host/runner.exe"]),
            invalid,
            "/files/0",
        ),
        ("files", json!(["engine:lib\\One.bin"]), invalid, "/files/0"),
        ("files", json!(["engine:*/One.bin"]), invalid, "/files/0"),
        (
            "files",
            json!(["engine:**/a/**/b.bin"]),
            invalid,
            "/files/0",
        ),
        ("files", json!(["engine:lib/**"]), invalid, "/files/0"),
        (
            "files",
            json!(["adapter:start.txt", "engine:lib/*.none"]),
            unmatched,
            "/files/1",
        ),
        ("files", json!(["engine:gone/*"]), unmatched, "/files/0"),
        ("exclude", json!(["engine:/lib"]), invalid, "/exclude/0"),
        ("args", json!({"a": 1}), invalid, "/args"),
        ("digests", json!("some"), invalid, "/digests"),
        (
            "describe",
            json!({"name": "/name"}),
            invalid,
            "/describe/file",
        ),
        // Judged by the reader a start uses: its refusal is the cause.
        ("max_ms", json!(0), invalid, ""),
        ("device_access", json!("own"), invalid, ""),
        ("label", json!("two\nlines"), invalid, ""),
        (
            "describe",
            json!({"file": "engine:lib/skip.bin", "name": "/name", "version": "/v"}),
            invalid,
            "",
        ),
        (
            "describe",
            json!({"file": "engine:about.json", "name": "name", "version": "/v"}),
            invalid,
            "",
        ),
    ];
    for (member, value, refusal, pointer) in mistakes {
        let mut document = declaration();
        document[member] = value.clone();
        let Err(refused) = expand(&base, &document) else {
            panic!("{member} {value} is taken");
        };
        assert_eq!(
            value_of(&refused, "install_refusal"),
            refusal,
            "{member} {value}: {refused}"
        );
        assert_eq!(
            value_of(&refused, "json_pointer"),
            pointer,
            "{member} {value}: {refused}"
        );
        if pointer.is_empty() {
            assert!(
                refused
                    .causes()
                    .iter()
                    .any(|cause| cause.outcome().code().as_str() == "config_value_invalid"),
                "{member} {value}: {refused}"
            );
        }
    }

    // A member twice is ambiguous, whatever the two values are.
    let path = base.join("twice.json");
    written(&path, r#"{"id": "engine_a", "id": "engine_a"}"#);
    let refused =
        Declaration::read(InstallLocation::ExternalRunnerAdd, &path).expect_err("a member twice");
    assert_eq!(value_of(&refused, "install_refusal"), invalid, "{refused}");
    assert!(refused.value("json_pointer").is_none(), "{refused}");
}

#[test]
fn external_e3_d8_what_a_link_leads_out_of_its_folder_is_named_with_where_it_is() {
    let bench = Bench::running(APPLIES, None);
    let elsewhere = bench.temp.path().join("elsewhere");
    for name in ["runner.exe", "extra.bin", "sub/inner.bin"] {
        written(&files::join_relative(&elsewhere, name), name);
    }
    for folder in ["host", "engine"] {
        junction(&bench.programs.join(folder).join("linked"), &elsewhere);
    }
    let mut document = declaration();
    document["program"] = json!("host:linked/runner.exe");
    document["files"] = json!([
        "adapter:start.txt",
        "engine:**/*.bin",
        "engine:linked/extra.bin",
        "engine:about.json",
    ]);
    document["args"] = json!([
        "{dir:engine:linked/sub}",
        "{file:engine:linked/extra.bin}",
        "{dir:data}",
        "{dir:engine}",
    ]);
    write_json(&bench.programs.join("declaration.json"), &document);
    let named = |item: &str, place: &str, below: &str| json!({"item": item, "place": place, "path": at(&elsewhere, below)});
    let outside = json!([
        named("/args/0", "engine:linked/sub", "sub"),
        named("/args/1", "engine:linked/extra.bin", "extra.bin"),
        named("/files/2", "engine:linked/extra.bin", "extra.bin"),
        named("/program", "host:linked/runner.exe", "runner.exe"),
    ]);
    let (plan, exit) = bench.row(ADD, bench.declared(json!({"plan": true})));
    assert_eq!(exit, 0, "a link is no mistake: {plan}");
    assert_eq!(plan["outside"], outside, "{plan}");
    // What `**` passed over is no file of the entry; the one the declaration names itself is.
    assert_eq!(
        plan["passed_over"],
        json!([{"place": "engine:linked", "why": "link"}]),
        "{plan}"
    );
    assert_eq!(plan["files"], 5, "{plan}");
    let done = bench.added();
    assert_eq!(done["outside"], outside, "{done}");
    assert_eq!(
        bench.section()[ENGINE]["program"],
        json!(at(&elsewhere, "runner.exe"))
    );
}

/// The bench's two applications as a configuration has them: an emulator's and a phone's.
fn applications() -> Value {
    json!([
        {
            "alias": EMULATOR,
            "instance_id": "instance_0000000000000000000000000000000a",
            "application_id": "neutral.application",
            "instance_index": 0,
            "touch_backend": "neutral-touch",
            "capture_backend": "neutral-capture",
        },
        {
            "alias": PHONE,
            "instance_id": "instance_0000000000000000000000000000000b",
            "application_id": "neutral.application",
            "device": {"kind": "handset", "system": "ios"},
        },
    ])
}

/// A root whose configuration has the two applications and registers `section`, its live build
/// declaring `runtime-client` `client`, with the declaration and its folders beside it.
pub(super) struct Bench {
    pub(super) temp: TempDir,
    pub(super) host: FakeHost,
    pub(super) root: PathBuf,
    pub(super) programs: PathBuf,
}

impl Bench {
    /// The root with no Runtime running.
    pub(super) fn stopped(client: [u64; 2], section: Option<Value>) -> Self {
        Self::declaring(client, ATTACHES, section)
    }

    /// External runners L1: the same of a build that declares `actingd-config` `config`.
    pub(super) fn declaring(client: [u64; 2], config: [u64; 2], section: Option<Value>) -> Self {
        let temp = TempDir::new().expect("tempdir");
        let host = FakeHost::new(&temp.path().join("work"));
        let mut build = BuildSpec::new(C1);
        for half in [&mut build.runtime, &mut build.tools] {
            half.speaks["runtime-client"] = json!(client);
            half.speaks["actingd-config"] = json!(config);
        }
        let root = live_root(temp.path(), "runners", &build);
        let programs = programs(temp.path());
        write_json(&programs.join("declaration.json"), &declaration());
        let bench = Self {
            temp,
            host,
            root,
            programs,
        };
        let mut config = bench.document();
        config["instances"] = applications();
        if let Some(section) = section {
            config["external_runners"] = section;
        }
        config["standard_packs"] = json!({"root": bench.temp.path().join("packs")});
        config["neutral_last"] = json!({"kept": [3, 1, 2]});
        write_json(&bench.config(), &config);
        let adopted = run(&bench.host, &["adopt", "--root", word(&bench.root)]);
        assert_eq!(code(&adopted), "install_command_done", "{adopted:?}");
        bench.host.log.borrow_mut().clear();
        // One installed package, with an external step of the runner.
        let packs = bench.temp.path().join("packs").join(GAME);
        let operations = files::join_relative(&packs, "packs/neutral.pack/operations");
        fs::create_dir_all(&operations).expect("the package");
        write_json(
            &packs.join("bundle.json"),
            &json!({
                "schema_version": "actingcommand.bundle.v4",
                "game": GAME,
                "packs": [{
                    "package_id": "neutral.pack",
                    "server": "neutral-server",
                    "entry_task_id": "neutral.entry",
                    "path": "packs/neutral.pack",
                    "file_count": 1,
                    "byte_count": 2,
                }],
            }),
        );
        let steps = json!({"steps": [{"effect": {"external": {"runner": ENGINE, "args": []}}}]});
        write_json(&operations.join("neutral.json"), &steps);
        bench
    }

    /// The same with a Runtime running on that file.
    pub(super) fn running(client: [u64; 2], section: Option<Value>) -> Self {
        let bench = Self::stopped(client, section);
        bench.start();
        bench
    }

    /// The Runtime starts on the root's file as it is now.
    pub(super) fn start(&self) {
        let runtime = &self.host.runtime;
        runtime.boot(&[EMULATOR, PHONE]);
        *runtime.change_root.borrow_mut() = Some(self.root.clone());
        *runtime.in_use.borrow_mut() = Some(self.document());
        *runtime.selection.borrow_mut() = Some(self.config_hash());
    }

    pub(super) fn config(&self) -> PathBuf {
        self.root.join("actingd.config.json")
    }

    pub(super) fn bytes(&self) -> Vec<u8> {
        fs::read(self.config()).expect("the configuration")
    }

    pub(super) fn document(&self) -> Value {
        serde_json::from_slice(&self.bytes()).expect("the configuration's JSON")
    }

    fn config_hash(&self) -> String {
        format!("sha256:{}", sha256_hex(&self.bytes()))
    }

    /// The rescue row `name` with `params`: its line and exit code.
    pub(super) fn row(&self, name: &str, params: Value) -> (Value, u8) {
        let Value::Object(params) = params else {
            panic!("the parameters are an object: {params}");
        };
        let config = self.config();
        let state_root = self.temp.path().join("runners-state");
        let location = rescue::location_of(&self.root, &config, &state_root);
        let context = Context {
            host: &self.host,
            location: &location,
            initiator: Initiator::LabRescue,
        };
        line_of(rescue::answer_with(&context, name, &params))
    }

    /// The parameters of an `add` or `update` from the declaration, attached to the emulator's
    /// application by the engine's folder, with `more`.
    pub(super) fn declared(&self, more: Value) -> Value {
        let mut params = json!({
            "instance": EMULATOR,
            "home": self.programs.join("engine"),
            "declaration": self.programs.join("declaration.json"),
            "dir": dirs(&self.programs, &FOLDERS),
        });
        for (name, value) in more.as_object().expect("an object") {
            params[name.as_str()] = value.clone();
        }
        params
    }

    /// `row` planned first, then run with the digest the plan answered.
    pub(super) fn confirmed(&self, name: &str, params: &Value) -> (Value, u8) {
        let mut plan = params.clone();
        plan["plan"] = json!(true);
        let (line, exit) = self.row(name, plan);
        assert_eq!(exit, 0, "{line}");
        let mut params = params.clone();
        params["expect"] = line["entry_sha256"].clone();
        self.row(name, params)
    }

    /// The runner added, done.
    pub(super) fn added(&self) -> Value {
        let (line, exit) = self.confirmed(ADD, &self.declared(json!({})));
        assert_eq!(exit, 0, "{line}");
        line
    }

    /// The entries of the file, by runner.
    pub(super) fn section(&self) -> Value {
        self.document()["external_runners"].clone()
    }

    /// What the Runtime was asked, each request's first words without its hash, since the last call.
    pub(super) fn asked(&self) -> Vec<String> {
        self.host
            .runtime
            .calls
            .borrow_mut()
            .drain(..)
            .map(|call| {
                call.rsplit_once(' ')
                    .map_or(call.clone(), |(words, _)| words.to_owned())
            })
            .collect()
    }

    /// The newest journal.
    pub(super) fn journal(&self) -> Value {
        let directory = self.root.join("install").join("operations");
        let mut names = fs::read_dir(directory)
            .expect("the journals")
            .map(|entry| entry.expect("a journal").path())
            .collect::<Vec<_>>();
        names.sort();
        let newest = names.last().expect("a journal");
        serde_json::from_slice(&fs::read(newest).expect("the journal")).expect("the journal's JSON")
    }

    pub(super) fn operation(&self) -> String {
        self.journal()["operation_id"]
            .as_str()
            .expect("an operation id")
            .to_owned()
    }

    pub(super) fn unfinished(&self) -> bool {
        self.root.join("install").join("current.json").exists()
    }
}

fn line_of(answered: Answered) -> (Value, u8) {
    match answered {
        Answered::Line(exit) => (exit.line.expect("an encoded line"), exit.code),
        other => panic!("a line, not {other:?}"),
    }
}

pub(super) fn top<'a>(line: &'a Value, key: &str) -> &'a Value {
    &line["outcome"]["values"][key]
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

/// The steps of a journal: each its kind and its state.
pub(super) fn journalled(journal: &Value) -> Vec<(&str, &str)> {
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

/// `document` without its external runners, and the names of its members in order.
fn elsewhere(document: &Value) -> (Value, Vec<String>) {
    let mut rest = document.clone();
    let members = rest.as_object_mut().expect("an object");
    members.shift_remove("external_runners");
    let names = members.keys().cloned().collect();
    (rest, names)
}

/// A registered runner of one program, for a section a test begins with.
fn other(base: &Path) -> Value {
    json!({"program": at(base, "host/runner.exe"), "max_ms": 1_000, "device_access": "lent"})
}

#[test]
fn external_e3_d5_the_label_and_the_programs_own_name_and_version_are_shown() {
    let bench = Bench::stopped(APPLIES, None);
    let shown = |line: &Value| line["describe"].clone();
    let (line, exit) = bench.row(ADD, bench.declared(json!({"plan": true})));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["label"], "Neutral engine", "{line}");
    let about = at(&bench.programs, "engine/about.json");
    assert_eq!(
        shown(&line),
        json!({"file": about, "name": "Neutral engine", "version": "1.2.3", "read": true}),
        "{line}"
    );
    bench.added();
    assert_eq!(
        bench.section()[ENGINE],
        registered(&bench.programs),
        "written with the entry"
    );
    // The list says them without the declaration at hand.
    let (line, _) = bench.row(LIST, json!({}));
    assert_eq!(line["runners"][0]["label"], "Neutral engine", "{line}");
    assert_eq!(line["runners"][0]["describe"]["version"], "1.2.3", "{line}");

    // A pointer that leads to no text, then a file that is no JSON: said, and no mistake.
    written(
        &files::join_relative(&bench.programs, "engine/about.json"),
        r#"{"name": "Neutral engine"}"#,
    );
    let (line, exit) = bench.row(LIST, json!({}));
    assert_eq!(exit, 0, "{line}");
    let row = &line["runners"][0]["describe"];
    assert_eq!(row["name"], "Neutral engine", "{line}");
    assert_eq!(row["version"], Value::Null, "{line}");
    assert_eq!(row["read"], false, "{line}");
    assert!(row.get("cause").is_none(), "{line}");
    written(
        &files::join_relative(&bench.programs, "engine/about.json"),
        "no json",
    );
    let (line, exit) = bench.row(LIST, json!({}));
    assert_eq!(exit, 0, "{line}");
    let row = &line["runners"][0]["describe"];
    assert_eq!(row["read"], false, "{line}");
    assert_eq!(row["cause"]["code"], "foreign_data_error", "{line}");
}

#[test]
fn external_e3_p1_a_plan_writes_nothing_and_its_digest_is_what_expect_takes() {
    let bench = Bench::running(APPLIES, None);
    let before = tree(bench.temp.path());
    let (line, exit) = bench.row(ADD, bench.declared(json!({"plan": true})));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
    assert_eq!(top(&line, "installation_changed"), false, "{line}");
    assert_eq!(top(&line, "external_runner"), ENGINE, "{line}");
    let expected = registered(&bench.programs);
    let digest = runner_edit::entry_sha256(&expected).expect("a digest");
    assert_eq!(line["entry_sha256"], json!(digest), "{line}");
    assert_eq!(line["program"], expected["program"], "{line}");
    assert_eq!(line["args"], expected["args"], "{line}");
    assert_eq!(line["files"], 4, "{line}");
    let bytes = [
        "host/runner.exe",
        "adapter/start.txt",
        "engine/lib/One.bin",
        "engine/lib/deep/two.BIN",
        "engine/about.json",
    ]
    .iter()
    .map(|file| {
        fs::metadata(files::join_relative(&bench.programs, file))
            .expect("a file")
            .len()
    })
    .sum::<u64>();
    assert_eq!(line["bytes"], json!(bytes), "{line}");
    assert_eq!(line["plan"], true, "{line}");
    assert_eq!(line["unchanged"], false, "{line}");
    assert_eq!(line["config"]["in_effect"], "yes", "{line}");
    assert_eq!(line["exclude_unmatched"], json!(["engine:lib/none.bin"]));
    assert_eq!(
        line["matched"]["files"][1],
        json!({"item": "engine:LIB/**/*.bin", "count": 3}),
        "{line}"
    );
    assert!(line.get("outside").is_none(), "{line}");
    assert_eq!(line["also_takes_effect"], json!([]), "{line}");

    // No digest, another one, and both words at once.
    for (more, code, key, value) in [
        (
            json!({}),
            "actingctl_usage_invalid",
            "argument_problem",
            "required",
        ),
        (
            json!({"expect": "0".repeat(64)}),
            "install_command_refused",
            "install_refusal",
            "runner_entry_changed",
        ),
        (
            json!({"expect": "a digest"}),
            "actingctl_usage_invalid",
            "argument_problem",
            "not_recognised",
        ),
        (
            json!({"plan": true, "expect": digest}),
            "actingctl_usage_invalid",
            "argument_problem",
            "conflicting",
        ),
    ] {
        let (line, exit) = bench.row(ADD, bench.declared(more.clone()));
        assert_eq!(exit, 1, "{more}: {line}");
        assert_eq!(line["outcome"]["code"], code, "{more}: {line}");
        assert_eq!(top(&line, key), value, "{more}: {line}");
    }
    assert_eq!(tree(bench.temp.path()), before, "nothing is written");
    assert!(bench.host.log.borrow().is_empty(), "no program is run");
    assert!(bench.asked().is_empty(), "no change is asked");

    // A file changed since the plan: what would be registered is not what was looked at.
    written(
        &files::join_relative(&bench.programs, "adapter/start.txt"),
        "another start",
    );
    let before = tree(bench.temp.path());
    let (line, exit) = bench.row(ADD, bench.declared(json!({"expect": digest})));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top(&line, "install_refusal"), "runner_entry_changed");
    assert_eq!(top(&line, "expected_sha256"), &json!(digest), "{line}");
    let now = runner_edit::entry_sha256(&registered(&bench.programs)).expect("a digest");
    assert_eq!(top(&line, "actual_sha256"), &json!(now), "{line}");
    assert_eq!(tree(bench.temp.path()), before, "nothing is written");
}

#[test]
fn external_e3_p2_a_digest_that_is_not_the_entrys_is_refused_when_nothing_changes_too() {
    let bench = Bench::stopped(APPLIES, None);
    bench.added();
    let candidate = bench.temp.path().join("candidate.json");
    fs::copy(bench.config(), &candidate).expect("the candidate");
    let before = tree(bench.temp.path());
    let digest = runner_edit::entry_sha256(&registered(&bench.programs)).expect("a digest");
    let another = "0".repeat(64);
    // External runners L1: without its declaration an update says where the runner belongs.
    let of_the_entry = json!({"runner": ENGINE, "instance": EMULATOR});
    let of_the_declaration = bench.declared(json!({"runner": ENGINE}));
    let of_a_candidate = json!({"runner": ENGINE, "instance": EMULATOR, "config": candidate});
    for mut params in [of_the_entry, of_the_declaration, of_a_candidate] {
        params["expect"] = json!(another);
        let (line, exit) = bench.row(UPDATE, params.clone());
        assert_eq!(exit, 1, "{params}: {line}");
        assert_eq!(top(&line, "install_refusal"), "runner_entry_changed");
        assert_eq!(
            top(&line, "expected_sha256"),
            &json!(format!("sha256:{another}")),
            "{params}: {line}"
        );
        assert_eq!(top(&line, "actual_sha256"), &json!(digest), "{line}");
        for expect in [Some(&digest), None] {
            match expect {
                Some(digest) => params["expect"] = json!(digest),
                None => {
                    let members = params.as_object_mut().expect("an object");
                    members.shift_remove("expect");
                }
            }
            let (line, exit) = bench.row(UPDATE, params.clone());
            assert_eq!(exit, 0, "{params}: {line}");
            assert_eq!(line["unchanged"], true, "{params}: {line}");
        }
    }
    assert_eq!(tree(bench.temp.path()), before, "nothing is written");
}

#[test]
fn external_e3_o1_other_runners_that_take_effect_with_the_change_are_named_beforehand() {
    let bench = Bench::running(APPLIES, None);
    let same = other(&bench.programs);
    let mut newer = same.clone();
    newer["max_ms"] = json!(2_000);
    // By another hand, never in effect: one runner more, one less and one changed; one is the same.
    let mut used = bench.document();
    used["external_runners"] = json!({"gone": same, "newer": same, "same": same});
    let mut file = bench.document();
    file["external_runners"] = json!({OTHER: same, "newer": newer, "same": same});
    write_json(&bench.config(), &file);
    *bench.host.runtime.in_use.borrow_mut() = Some(used);
    let before = bench.bytes();
    let also = json!([
        {"runner": OTHER, "change": "add", "undo_takes_back": false},
        {"runner": "gone", "change": "remove", "undo_takes_back": false},
        {"runner": "newer", "change": "update", "undo_takes_back": false},
    ]);

    let (plan, exit) = bench.row(ADD, bench.declared(json!({"plan": true})));
    assert_eq!(exit, 0, "{plan}");
    assert_eq!(plan["config"]["in_effect"], "no", "{plan}");
    assert_eq!(plan["also_takes_effect"], also, "{plan}");
    assert!(bench.asked().is_empty(), "no change is asked");

    let done = bench.added();
    assert_eq!(done["also_takes_effect"], also, "{done}");
    let in_use = || bench.host.runtime.in_use.borrow().clone();
    assert_eq!(in_use(), Some(bench.document()), "the whole file");

    let (line, exit) = bench.row("undo", json!({"op": bench.operation()}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        line["external_runner"],
        json!({"runner": ENGINE, "undone": "add", "applied": true, "also_takes_effect": also}),
        "{line}"
    );
    assert_eq!(bench.bytes(), before);
    assert_eq!(in_use(), Some(bench.document()), "they stay in effect");
}

#[test]
fn external_e3_h1_add_update_and_remove_take_effect_without_a_restart() {
    let bench = Bench::running(APPLIES, None);
    let other = other(&bench.programs);
    let mut config = bench.document();
    config["external_runners"] = json!({OTHER: other});
    write_json(&bench.config(), &config);
    bench.start();
    let untouched = elsewhere(&bench.document());
    let takes_effect = |what: &str, line: &Value, exit: u8, before: &[u8]| {
        assert_eq!(exit, 0, "{what}: {line}");
        assert_eq!(line["outcome"]["code"], "install_command_done", "{what}");
        assert_eq!(top(line, "external_runner"), ENGINE, "{what}: {line}");
        assert_eq!(step_names(line), ["check_config", "dry_run", "apply"]);
        assert_eq!(line["runtime_running"], true, "{what}: {line}");
        assert_eq!(line["applied"], true, "{what}: {line}");
        assert_eq!(bench.asked(), ["dry run", "apply"], "{what}: nothing else");
        assert_eq!(bench.host.runtime.pause_of("neutral.a"), None, "{what}");
        assert_eq!(elsewhere(&bench.document()), untouched, "{what}");
        assert_eq!(bench.section()[OTHER], other, "{what}");
        assert_eq!(
            bench.host.runtime.in_use.borrow().as_ref(),
            Some(&bench.document()),
            "{what}: in effect"
        );
        let backup = line["backup"].as_str().expect("the kept file");
        assert_eq!(fs::read(backup).expect("the kept file"), before, "{what}");
        let journal = bench.journal();
        assert_eq!(journal["kind"], "config_replace", "{what}");
        assert_eq!(
            journalled(&journal),
            [
                ("stage_file", "done"),
                ("swap_file", "done"),
                ("apply_change", "done")
            ],
            "{what}"
        );
        assert_eq!(journal["inputs"]["external_runner"]["runner"], ENGINE);
        assert_eq!(
            journal["steps"][2]["evidence"]["verified"]["failed"],
            json!([]),
            "{what}: {journal}"
        );
        assert!(!bench.unfinished(), "{what}");
    };

    let before = bench.bytes();
    let (line, exit) = bench.confirmed(ADD, &bench.declared(json!({})));
    takes_effect("add", &line, exit, &before);
    assert_eq!(bench.section()[ENGINE], registered(&bench.programs));
    let again = json!({"plan": true, "id": ENGINE});
    let (line, exit) = bench.row(ADD, bench.declared(again));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top(&line, "install_refusal"), "runner_exists", "{line}");

    // Its files hashed again, from its declaration: the one digest changed, and is named.
    let again = bench.declared(json!({"runner": ENGINE}));
    let (line, exit) = bench.row(UPDATE, again.clone());
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["unchanged"], true, "{line}");
    assert!(bench.asked().is_empty(), "nothing to change");
    let start = files::join_relative(&bench.programs, "adapter/start.txt");
    written(&start, "a newer start");
    let before = bench.bytes();
    let (line, exit) = bench.confirmed(UPDATE, &again);
    takes_effect("update", &line, exit, &before);
    assert_eq!(line["file_list"], "listed", "{line}");
    assert_eq!(
        line["changes"],
        json!({"changed": [at(&bench.programs, "adapter/start.txt")], "added": [], "removed": []}),
        "{line}"
    );
    assert_eq!(bench.section()[ENGINE], registered(&bench.programs));

    // And a file more.
    written(
        &files::join_relative(&bench.programs, "engine/lib/three.bin"),
        "three",
    );
    let before = bench.bytes();
    let (line, exit) = bench.confirmed(UPDATE, &again);
    takes_effect("update with a file more", &line, exit, &before);
    assert_eq!(line["file_list"], "listed", "{line}");
    assert_eq!(
        line["changes"]["added"],
        json!([at(&bench.programs, "engine/lib/three.bin")]),
        "{line}"
    );

    // A removal names what it leaves.
    let before = bench.bytes();
    let (line, exit) = bench.row(REMOVE, json!({"runner": ENGINE}));
    takes_effect("remove", &line, exit, &before);
    assert_eq!(line["entry_sha256"], Value::Null, "{line}");
    assert!(bench.section().get(ENGINE).is_none());
    let folder = bench
        .temp
        .path()
        .join("runners-state")
        .join("private")
        .join("external-runners")
        .join(ENGINE);
    assert_eq!(
        line["work_dir"],
        json!({"path": files::plain(&folder), "exists": false}),
        "{line}"
    );
    assert_eq!(
        line["named_by"],
        json!({"packages": [{"game": GAME, "package_id": "neutral.pack"}], "unread": []}),
        "{line}"
    );
    for (name, params) in [
        (REMOVE, json!({"runner": ENGINE})),
        (UPDATE, json!({"runner": ENGINE, "instance": EMULATOR})),
    ] {
        let (line, exit) = bench.row(name, params);
        assert_eq!(exit, 1, "{line}");
        assert_eq!(top(&line, "install_refusal"), "runner_not_registered");
    }
}

#[test]
fn external_e3_h2_a_runner_in_use_has_the_file_put_back_and_its_instances_named() {
    let bench = Bench::running(APPLIES, None);
    bench.added();
    bench.asked();
    let before = bench.bytes();
    bench
        .host
        .runtime
        .runner_users
        .borrow_mut()
        .push("neutral.a".to_owned());
    let (line, exit) = bench.row(REMOVE, json!({"runner": ENGINE}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(
        top(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    assert_eq!(top(&line, "aliases"), &json!(["neutral.a"]), "{line}");
    assert_eq!(top(&line, "external_runner"), ENGINE, "{line}");
    let cause = &line["outcome"]["causes"][0];
    assert_eq!(cause["code"], "instance_change_refused", "{line}");
    assert_eq!(
        cause["values"]["instance_change_problem"],
        "external_runner_in_use"
    );
    assert_eq!(bench.bytes(), before, "the file is put back");
    assert_eq!(
        bench.host.runtime.in_use.borrow().as_ref(),
        Some(&bench.document())
    );
    assert_eq!(bench.asked(), ["dry run", "apply"], "asked once");
    assert_eq!(
        journalled(&bench.journal()),
        [
            ("stage_file", "done"),
            ("swap_file", "undone"),
            ("apply_change", "done")
        ]
    );
    assert!(!bench.unfinished());
    assert_eq!(bench.host.runtime.pause_of("neutral.a"), None);
}

#[test]
fn external_e3_h3_an_apply_with_no_answer_is_finished_by_op_resume() {
    for applied in [true, false] {
        let bench = Bench::running(APPLIES, None);
        bench.host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Lost { applied },
        ]);
        let (line, exit) = bench.confirmed(ADD, &bench.declared(json!({})));
        assert_ne!(exit, 0, "{line}");
        assert_eq!(
            line["outcome"]["code"], "install_operation_interrupted",
            "{line}"
        );
        let operation = bench.operation();
        assert_eq!(
            line["next"]["resume"],
            json!(["op", "resume", operation]),
            "{line}"
        );
        assert!(bench.unfinished());
        assert!(bench.section().get(ENGINE).is_some(), "the file stays");
        assert_eq!(bench.asked(), ["dry run", "apply"]);

        let (line, exit) = bench.row("op resume", json!({"op": operation}));
        assert_eq!(exit, 0, "{line}");
        let sent: &[&str] = if applied { &[] } else { &["apply"] };
        assert_eq!(bench.asked(), sent, "applied {applied}: {line}");
        assert_eq!(
            bench.host.runtime.in_use.borrow().as_ref(),
            Some(&bench.document())
        );
        assert!(!bench.unfinished());
    }

    // The Runtime gone meanwhile: done unchecked, the next start reads the file.
    let bench = Bench::running(APPLIES, None);
    bench.host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Lost { applied: false },
    ]);
    bench.confirmed(ADD, &bench.declared(json!({})));
    bench.host.runtime.running.set(false);
    let (line, exit) = bench.row("op resume", json!({"op": bench.operation()}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["next"]["up"], json!(["up"]), "{line}");
    assert_eq!(
        line["next"]["undo"],
        json!(["undo", bench.operation()]),
        "{line}"
    );
    assert!(!bench.unfinished());
}

#[test]
fn external_e3_h4_each_check_after_the_apply_fails_alone() {
    for (skip, check) in [
        (Skip::Registration, "external_runner"),
        (Skip::Selection, "config"),
    ] {
        let bench = Bench::running(APPLIES, None);
        bench
            .host
            .runtime
            .changes
            .borrow_mut()
            .extend([FakeChange::Judged(Skip::Nothing), FakeChange::Judged(skip)]);
        let (line, exit) = bench.confirmed(ADD, &bench.declared(json!({})));
        assert_eq!(exit, 1, "{check}: {line}");
        assert_eq!(top(&line, "install_refusal"), "post_check_failed", "{line}");
        assert_eq!(line["failed_checks"], json!([check]), "{line}");
        assert!(bench.section().get(ENGINE).is_some(), "the file stays");
        assert!(!bench.unfinished());
    }
}

#[test]
fn external_e3_h5_a_runner_that_was_never_in_effect_leaves_the_file_alone_changed() {
    let bench = Bench::running(APPLIES, None);
    let in_use = bench.document();
    let mut config = in_use.clone();
    config["external_runners"] = json!({OTHER: other(&bench.programs)});
    write_json(&bench.config(), &config);
    // The Runtime uses a file with an empty section; the one on the disk names a runner more.
    let mut empty = in_use;
    empty["external_runners"] = json!({});
    *bench.host.runtime.in_use.borrow_mut() = Some(empty);
    let (line, exit) = bench.row(REMOVE, json!({"runner": OTHER}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["applied"], false, "{line}");
    assert_eq!(line["runtime_running"], true, "{line}");
    assert_eq!(bench.section(), json!({}), "{line}");
    assert_eq!(bench.asked(), ["dry run"], "no apply of no change");
    assert_eq!(
        bench.journal()["steps"][2]["evidence"]["sent"],
        false,
        "{line}"
    );

    // Its undo asks nothing either, though the file in use is now, byte for byte, the change's.
    *bench.host.runtime.selection.borrow_mut() = Some(bench.config_hash());
    let in_use = bench.host.runtime.in_use.borrow().clone();
    let (line, exit) = bench.row("undo", json!({"op": bench.operation()}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["external_runner"]["applied"], false, "{line}");
    assert_eq!(
        bench.section(),
        json!({OTHER: other(&bench.programs)}),
        "{line}"
    );
    assert!(bench.asked().is_empty(), "what was not in effect stays so");
    assert_eq!(*bench.host.runtime.in_use.borrow(), in_use);
}

#[test]
fn external_e3_r1_a_refusal_that_was_recorded_is_ended_and_nothing_is_done_twice() {
    for put_back in [false, true] {
        let bench = Bench::running(APPLIES, None);
        let before = bench.bytes();
        let runtime = &bench.host.runtime;
        if put_back {
            // Stopped right after the file was put back (the swap is the second step). No runner is
            // removed or replaced by an `add`: the refusal is the test's.
            runtime.changes.borrow_mut().extend([
                FakeChange::Judged(Skip::Nothing),
                FakeChange::Refused("external_runner_in_use"),
            ]);
            bench.host.crash_after_undone.set(Some(2));
        } else {
            // Stopped before it: the Runtime went away with its answer, and whether an actingd still
            // runs cannot be read.
            runtime.changes.borrow_mut().extend([
                FakeChange::Judged(Skip::Nothing),
                FakeChange::RefusedThenGone("external_runner_in_use"),
            ]);
            bench.host.probe_fails.set(true);
        }
        let (line, exit) = bench.confirmed(ADD, &bench.declared(json!({})));
        assert_ne!(exit, 0, "{line}");
        assert_eq!(
            line["outcome"]["code"], "install_operation_interrupted",
            "{line}"
        );
        assert!(bench.unfinished(), "{line}");
        assert_eq!(bench.bytes() == before, put_back, "{line}");
        assert_eq!(bench.asked(), ["dry run", "apply"]);

        // The Runtime answers again, and would take the change now.
        bench.host.probe_fails.set(false);
        runtime.running.set(true);
        let (line, exit) = bench.row("op resume", json!({"op": bench.operation()}));
        assert_eq!(exit, 1, "{line}");
        assert_eq!(
            top(&line, "install_refusal"),
            "config_refused_by_target",
            "{line}"
        );
        assert!(
            bench.asked().is_empty(),
            "a refused apply is not sent again"
        );
        assert_eq!(bench.bytes(), before, "the file from before, once");
        assert_eq!(runtime.in_use.borrow().as_ref(), Some(&bench.document()));
        assert_eq!(
            journalled(&bench.journal()),
            [
                ("stage_file", "done"),
                ("swap_file", "undone"),
                ("apply_change", "done")
            ]
        );
        assert!(!bench.unfinished());
    }
}

#[test]
fn external_e3_u1_an_undo_puts_the_file_back_and_applies_it() {
    // While the Runtime runs.
    let bench = Bench::running(APPLIES, None);
    let before = bench.bytes();
    bench.added();
    bench.asked();
    let (line, exit) = bench.row("undo", json!({"op": bench.operation()}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(
        line["external_runner"],
        json!({"runner": ENGINE, "undone": "add", "applied": true}),
        "{line}"
    );
    assert_eq!(bench.bytes(), before);
    assert_eq!(bench.asked(), ["apply"]);
    assert_eq!(
        bench.host.runtime.in_use.borrow().as_ref(),
        Some(&bench.document())
    );
    assert!(!bench.unfinished());

    // With none running: the file alone.
    let bench = Bench::running(APPLIES, None);
    let before = bench.bytes();
    bench.added();
    bench.asked();
    bench.host.runtime.running.set(false);
    let (line, exit) = bench.row("undo", json!({"op": bench.operation()}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["external_runner"]["applied"], false, "{line}");
    assert_eq!(bench.bytes(), before);
    assert!(bench.asked().is_empty());

    // While a run uses the runner: refused, the change as it was; and undone once the run ended.
    let bench = Bench::running(APPLIES, None);
    let before = bench.bytes();
    bench.added();
    bench.asked();
    let changed = bench.bytes();
    let operation = bench.operation();
    let users = &bench.host.runtime.runner_users;
    users.borrow_mut().push("neutral.a".to_owned());
    let (line, exit) = bench.row("undo", json!({"op": operation}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top(&line, "operation"), "install_undo", "{line}");
    assert_eq!(top(&line, "install_refusal"), "config_refused_by_target");
    assert_eq!(top(&line, "aliases"), &json!(["neutral.a"]), "{line}");
    assert_eq!(bench.bytes(), changed, "the change stands");
    assert_eq!(
        bench.host.runtime.in_use.borrow().as_ref(),
        Some(&bench.document())
    );
    let journal = bench.journal();
    assert_eq!(journal["undo"], Value::Null, "{journal}");
    assert!(!bench.unfinished());
    users.borrow_mut().clear();
    let (line, exit) = bench.row("undo", json!({"op": operation}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(bench.bytes(), before);
}

#[test]
fn external_e3_u2_an_undo_judges_the_file_and_the_runtime_as_they_are_now() {
    // Made while none ran; a Runtime then started on it.
    let bench = Bench::stopped(APPLIES, None);
    let before = bench.bytes();
    bench.added();
    bench.start();
    let (line, exit) = bench.row("undo", json!({"op": bench.operation()}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["external_runner"]["applied"], true, "{line}");
    assert_eq!(bench.bytes(), before);
    assert_eq!(
        bench.host.runtime.in_use.borrow().as_ref(),
        Some(&bench.document())
    );

    // Another hand's file is never put back over.
    let bench = Bench::running(APPLIES, None);
    bench.added();
    bench.asked();
    let mut bytes = bench.bytes();
    bytes.push(b'\n');
    fs::write(bench.config(), &bytes).expect("another hand");
    let (line, exit) = bench.row("undo", json!({"op": bench.operation()}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top(&line, "install_refusal"), "config_base_changed");
    assert_eq!(bench.bytes(), bytes);
    assert!(bench.asked().is_empty());
    assert!(!bench.unfinished());
}

#[test]
fn external_e3_u3_an_undo_of_an_apply_with_no_answer_applies_the_file_from_before() {
    // What became of the apply, and whether the Runtime had a change to take back when the undo asked.
    for (answer, took_back) in [
        (FakeChange::Late, true),
        (FakeChange::Lost { applied: true }, true),
        (FakeChange::Lost { applied: false }, false),
    ] {
        let bench = Bench::running(APPLIES, None);
        let before = bench.bytes();
        bench
            .host
            .runtime
            .changes
            .borrow_mut()
            .extend([FakeChange::Judged(Skip::Nothing), answer]);
        let (line, exit) = bench.confirmed(ADD, &bench.declared(json!({})));
        assert_ne!(exit, 0, "{answer:?}: {line}");
        assert_eq!(
            line["next"]["undo"],
            json!(["undo", bench.operation()]),
            "{answer:?}: {line}"
        );
        assert_eq!(bench.asked(), ["dry run", "apply"], "{answer:?}");

        let (line, exit) = bench.row("undo", json!({"op": bench.operation()}));
        assert_eq!(exit, 0, "{answer:?}: {line}");
        assert_eq!(
            bench.asked(),
            ["apply"],
            "{answer:?}: asked whatever it shows"
        );
        assert_eq!(
            line["external_runner"]["applied"], took_back,
            "{answer:?}: {line}"
        );
        // Nothing the Runtime was still at comes after the undo.
        bench.host.runtime.settle();
        assert_eq!(bench.bytes(), before, "{answer:?}");
        assert_eq!(
            bench.host.runtime.in_use.borrow().as_ref(),
            Some(&bench.document()),
            "{answer:?}: the file and the one in use are the same"
        );
        assert!(!bench.unfinished(), "{answer:?}");
    }
}

#[test]
fn external_e3_u4_the_kept_copy_copied_back_by_hand_keeps_nothing_from_ending() {
    let bench = Bench::running(APPLIES, None);
    let before = bench.bytes();
    let line = bench.added();
    bench.asked();
    let with_the_runner = bench.host.runtime.in_use.borrow().clone();
    let backup = line["backup"].as_str().expect("the kept file");
    fs::copy(backup, bench.config()).expect("copied back by hand");
    let operation = bench.operation();

    // While a run uses the runner: refused, and nothing is left under way.
    let users = &bench.host.runtime.runner_users;
    users.borrow_mut().push("neutral.a".to_owned());
    let (line, exit) = bench.row("undo", json!({"op": operation}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top(&line, "install_refusal"), "config_refused_by_target");
    assert_eq!(top(&line, "aliases"), &json!(["neutral.a"]), "{line}");
    assert_eq!(bench.bytes(), before, "the file stays as the hand left it");
    assert_eq!(*bench.host.runtime.in_use.borrow(), with_the_runner);
    assert_eq!(bench.journal()["undo"], Value::Null);
    assert!(!bench.unfinished(), "no other operation is kept waiting");
    bench.asked();

    // Once it ended: the Runtime takes the file from before.
    users.borrow_mut().clear();
    let (line, exit) = bench.row("undo", json!({"op": operation}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(line["external_runner"]["applied"], true, "{line}");
    assert_eq!(bench.asked(), ["apply"]);
    assert_eq!(bench.bytes(), before);
    assert_eq!(
        bench.host.runtime.in_use.borrow().as_ref(),
        Some(&bench.document())
    );
    assert!(!bench.unfinished());

    // An apply with no answer and no effect, the copy back by hand, then `op resume`: the file is no
    // longer the change's, so the change is refused and the operation ends.
    let bench = Bench::running(APPLIES, None);
    let before = bench.bytes();
    bench.host.runtime.changes.borrow_mut().extend([
        FakeChange::Judged(Skip::Nothing),
        FakeChange::Lost { applied: false },
    ]);
    bench.confirmed(ADD, &bench.declared(json!({})));
    let journal = bench.journal();
    let backup = journal["inputs"]["backup"].as_str().expect("the kept file");
    fs::copy(backup, bench.config()).expect("copied back by hand");
    let (line, exit) = bench.row("op resume", json!({"op": bench.operation()}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top(&line, "install_refusal"), "config_refused_by_target");
    assert_eq!(bench.bytes(), before);
    assert_eq!(
        bench.host.runtime.in_use.borrow().as_ref(),
        Some(&bench.document())
    );
    assert!(!bench.unfinished());
}

#[test]
fn external_e3_u5_an_undo_whose_own_apply_got_no_answer_says_what_is_known_of_it() {
    const JUDGED: FakeChange = FakeChange::Judged(Skip::Nothing);
    const TAKEN: FakeChange = FakeChange::Lost { applied: true };
    const NOT_TAKEN: FakeChange = FakeChange::Lost { applied: false };
    // What became of the change's own apply (none: it was made while no Runtime ran) and of the
    // undo's first, whether the Runtime is gone after it, and what the undo run again answers.
    for (change, undo, gone, applied) in [
        (Some(JUDGED), TAKEN, false, json!(true)),
        (Some(JUDGED), NOT_TAKEN, false, json!(true)),
        (None, TAKEN, false, json!(true)),
        (Some(FakeChange::Late), TAKEN, false, Value::Null),
        (Some(NOT_TAKEN), NOT_TAKEN, false, Value::Null),
        (Some(JUDGED), TAKEN, true, Value::Null),
    ] {
        let case = format!("{change:?}, {undo:?}, gone {gone}");
        let bench = if change.is_some() {
            Bench::running(APPLIES, None)
        } else {
            Bench::stopped(APPLIES, None)
        };
        let before = bench.bytes();
        let changes = &bench.host.runtime.changes;
        if let Some(change) = change {
            changes.borrow_mut().extend([JUDGED, change]);
        }
        bench.confirmed(ADD, &bench.declared(json!({})));
        if change.is_none() {
            bench.start();
        }
        bench.asked();
        changes.borrow_mut().extend([undo]);
        let operation = bench.operation();
        let (line, exit) = bench.row("undo", json!({"op": operation}));
        assert_ne!(exit, 0, "{case}: {line}");
        assert_eq!(
            line["outcome"]["code"], "install_operation_interrupted",
            "{case}: {line}"
        );
        assert_eq!(bench.asked(), ["apply"], "{case}");
        assert!(bench.unfinished(), "{case}");

        if gone {
            bench.host.runtime.running.set(false);
        }
        let (line, exit) = bench.row("undo", json!({"op": operation}));
        assert_eq!(exit, 0, "{case}: {line}");
        let sent: &[&str] = if gone { &[] } else { &["apply"] };
        assert_eq!(bench.asked(), sent, "{case}");
        assert_eq!(
            line["external_runner"],
            json!({"runner": ENGINE, "undone": "add", "applied": applied}),
            "{case}: {line}"
        );
        assert_eq!(bench.bytes(), before, "{case}");
        assert_eq!(
            bench.host.runtime.in_use.borrow().as_ref(),
            Some(&bench.document()),
            "{case}: the file and the one in use are the same"
        );
        assert!(!bench.unfinished(), "{case}");
    }
}

#[test]
fn external_e3_s1_what_only_a_restart_takes_stops_and_names_config_replace() {
    // A Runtime of before the change is not asked.
    let bench = Bench::running(BEFORE, None);
    let stops = |bench: &Bench, before: &[u8]| {
        let (line, exit) = bench.confirmed(ADD, &bench.declared(json!({})));
        assert_eq!(exit, 1, "{line}");
        assert_eq!(bench.bytes(), before, "nothing is swapped: {line}");
        assert!(!bench.unfinished(), "{line}");
        assert_eq!(bench.host.runtime.pause_of("neutral.a"), None);
        let next = line["next"]["config_replace"]
            .as_array()
            .expect("the way out");
        assert_eq!(next[..2], [json!("config"), json!("replace")], "{line}");
        let candidate = next[2].as_str().expect("the candidate");
        let candidate = serde_json::from_slice::<Value>(&fs::read(candidate).expect("a candidate"))
            .expect("the candidate's JSON");
        assert_eq!(
            candidate["external_runners"][ENGINE],
            registered(&bench.programs)
        );
        line
    };
    let line = stops(&bench, &bench.bytes());
    assert_eq!(top(&line, "install_refusal"), "interface_edge", "{line}");
    assert_eq!(line["edges"][0]["parties"][0]["range"], json!(BEFORE));
    assert_eq!(line["edges"][0]["parties"][1]["range"], json!([38, 38]));
    assert!(bench.asked().is_empty(), "nothing is asked, held or closed");

    // The file on the disk holds another change that is not in effect.
    let bench = Bench::running(APPLIES, None);
    let mut config = bench.document();
    config["neutral_last"] = json!({"kept": []});
    write_json(&bench.config(), &config);
    let line = stops(&bench, &bench.bytes());
    assert_eq!(
        top(&line, "install_refusal"),
        "config_refused_by_target",
        "{line}"
    );
    assert_eq!(
        line["outcome"]["causes"][0]["values"]["instance_change_problem"], "not_single_instance",
        "{line}"
    );
    assert_eq!(bench.asked(), ["dry run"], "no restart follows");
}

#[test]
fn external_e3_c1_with_no_runtime_the_file_alone_is_swapped() {
    let bench = Bench::stopped(APPLIES, None);
    let line = bench.added();
    assert_eq!(step_names(&line), ["check_config", "swap"], "{line}");
    assert_eq!(line["runtime_running"], false, "{line}");
    assert_eq!(line["applied"], false, "{line}");
    assert_eq!(line["also_takes_effect"], Value::Null, "{line}");
    assert_eq!(bench.section()[ENGINE], registered(&bench.programs));
    assert_eq!(
        journalled(&bench.journal()),
        [("stage_file", "done"), ("swap_file", "done")]
    );
    assert!(bench.asked().is_empty());

    // An actingd under the root that does not answer yet: refused, the file as it was.
    let before = bench.bytes();
    bench.host.processes.borrow_mut().push(RunningImage {
        pid: 7_777,
        path: format!(
            "{}\\runtime\\actingcommand-actingd.exe",
            bench.root.display()
        ),
        mcp_serve: false,
        parent_pid: None,
    });
    let (line, exit) = bench.row(REMOVE, json!({"runner": ENGINE}));
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top(&line, "install_refusal"), "runtime_running", "{line}");
    assert_eq!(bench.bytes(), before);
}

#[test]
fn external_e3_k1_a_candidate_is_changed_without_a_root_and_the_roots_own_file_is_none() {
    let bench = Bench::running(APPLIES, None);
    let candidate = bench.temp.path().join("candidate.json");
    fs::copy(bench.config(), &candidate).expect("the candidate");
    let own = bench.bytes();
    let params = bench.declared(json!({"config": candidate}));

    let (plan, exit) = bench.row(ADD, {
        let mut plan = params.clone();
        plan["plan"] = json!(true);
        plan
    });
    assert_eq!(exit, 0, "{plan}");
    assert_eq!(plan["config"]["in_effect"], "not_applicable", "{plan}");
    let Value::Object(mut given) = params.clone() else {
        panic!("an object");
    };
    // The same without a located root, as an installer runs it before any root is there.
    let (line, exit) = line_of(rescue::answer_here(ADD, &given, Initiator::LabCli));
    assert_eq!(exit, 1, "no digest: {line}");
    assert_eq!(fs::read(&candidate).expect("the candidate"), own);
    given.insert("expect".to_owned(), plan["entry_sha256"].clone());
    let (line, exit) = line_of(rescue::answer_here(ADD, &given, Initiator::LabCli));
    assert_eq!(exit, 0, "{line}");
    let backup = line["backup"].as_str().expect("the version before");
    assert_eq!(fs::read(backup).expect("the version before"), own);
    let read = |path: &Path| {
        serde_json::from_slice::<Value>(&fs::read(path).expect("a configuration"))
            .expect("its JSON")
    };
    assert_eq!(
        read(&candidate)["external_runners"][ENGINE],
        registered(&bench.programs)
    );
    let (line, exit) = bench.row(REMOVE, json!({"runner": ENGINE, "config": candidate}));
    assert_eq!(exit, 0, "{line}");
    assert_eq!(read(&candidate)["external_runners"], json!({}));
    assert_eq!(bench.bytes(), own, "the root's own file is not touched");
    assert!(bench.asked().is_empty(), "no Runtime is asked");

    // The root's own configuration takes the row without the option.
    let (line, exit) = bench.row(
        ADD,
        bench.declared(json!({"config": bench.config(), "expect": plan["entry_sha256"]})),
    );
    assert_eq!(exit, 1, "{line}");
    assert_eq!(top(&line, "argument"), "--config", "{line}");
    assert_eq!(top(&line, "argument_problem"), "unusable", "{line}");
    assert_eq!(bench.bytes(), own);
}

#[test]
fn external_e3_v1_the_section_in_effect_is_read_from_its_row_of_the_facts() {
    let row = |key: &str, value: &str| {
        BTreeMap::from(
            [("key", key), ("value", value), ("source", "explicit")]
                .map(|(name, text)| (name.to_owned(), FactScalar::String(text.to_owned()))),
        )
    };
    let record = |rows| RuntimeFactRecord {
        scope: RuntimeFactScope::Runtime,
        key: format!("{CONFIG_PARAMETERS_FACT_PREFIX}top_level"),
        value: FactValue::RecordList(rows),
        observed_at_unix_ms: 1_800_000_000_000,
        source: OriginModule::Runtime,
        ttl_ms: None,
    };
    let section = json!({ENGINE: {"program": "a", "max_ms": 1}});
    let seen = config_seen(&[record(vec![
        row("neutral_key", "1"),
        row("external_runners", &section.to_string()),
    ])])
    .expect("the configuration facts");
    assert_eq!(seen.external_runners, Some(section));
    let seen = config_seen(&[record(vec![row("neutral_key", "1")])]).expect("the facts");
    assert_eq!(seen.external_runners, None);
}

#[test]
fn external_e4_the_tasks_a_pause_still_holds_are_named_by_the_runtime_that_answers_them() {
    let named = json!([{
        "instance_alias": "neutral.a", "task_id": "neutral.task", "external_runner": ENGINE,
    }]);
    for (client, answers) in [([18, 40], true), ([18, 39], false)] {
        let bench = Bench::running(client, None);
        *bench.host.runtime.paused_tasks.borrow_mut() = vec![RunnerPausedTask {
            instance_alias: "neutral.a".to_owned(),
            task_id: "neutral.task".to_owned(),
            external_runner: ENGINE.to_owned(),
        }];
        let expected = answers.then_some(&named);
        let done = bench.added();
        assert_eq!(done.get("paused_tasks"), expected, "{client:?}: {done}");
        assert_eq!(bench.asked(), ["dry run", "apply"], "{client:?}");

        bench.host.runtime.paused_tasks.borrow_mut().clear();
        let (removed, exit) = bench.row(REMOVE, json!({"runner": ENGINE}));
        assert_eq!(exit, 0, "{removed}");
        assert!(removed.get("paused_tasks").is_none(), "{removed}");

        *bench.host.runtime.paused_tasks.borrow_mut() =
            serde_json::from_value(named.clone()).expect("the tasks");
        let (undone, exit) = bench.row("undo", json!({"op": bench.operation()}));
        assert_eq!(exit, 0, "{undone}");
        assert_eq!(
            undone["external_runner"].get("paused_tasks"),
            expected,
            "{client:?}: {undone}"
        );
    }
}

#[test]
fn external_e4_r1_op_resume_names_the_tasks_a_pause_still_holds_or_says_they_are_not_known() {
    let named = json!([{
        "instance_alias": "neutral.a", "task_id": "neutral.task", "external_runner": ENGINE,
    }]);
    // The change whose apply got no answer, whether the Runtime made it, and what the resume names.
    for (client, name, applied, expected) in [
        ([18, 40], ADD, false, Some(named.clone())),
        ([18, 40], ADD, true, Some(Value::Null)),
        ([18, 40], REMOVE, true, None),
        ([18, 39], ADD, false, None),
        ([18, 39], ADD, true, None),
    ] {
        let case = format!("{client:?}, {name}, applied {applied}");
        let bench = Bench::running(client, None);
        if name == REMOVE {
            bench.added();
        }
        *bench.host.runtime.paused_tasks.borrow_mut() =
            serde_json::from_value(named.clone()).expect("the tasks");
        bench.host.runtime.changes.borrow_mut().extend([
            FakeChange::Judged(Skip::Nothing),
            FakeChange::Lost { applied },
        ]);
        let (line, exit) = if name == REMOVE {
            bench.row(REMOVE, json!({"runner": ENGINE}))
        } else {
            bench.confirmed(ADD, &bench.declared(json!({})))
        };
        assert_ne!(exit, 0, "{case}: {line}");
        let (line, exit) = bench.row("op resume", json!({"op": bench.operation()}));
        assert_eq!(exit, 0, "{case}: {line}");
        assert_eq!(
            line.get("paused_tasks"),
            expected.as_ref(),
            "{case}: {line}"
        );
        assert!(!bench.unfinished(), "{case}");
    }
}
