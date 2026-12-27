// SPDX-License-Identifier: AGPL-3.0-only

// MCP-OPTIONAL (since 0.12.195; contracts/install-cli.md, "Without the MCP programs"): `new` and
// `adopt` with `--mcp false`, on neutral builds whose Tools member lists the two MCP programs:
// - `mcp_optional_new_places_both_and_records_nothing_unless_told_otherwise`: without the option and
//   with `true`, every file is placed and `state.json` is, byte for byte, the five members it was;
//   the journal's inputs name no choice either;
// - `mcp_optional_a_root_built_without_them_stays_without_them`: with `false` the two are not placed,
//   every other file is, the kept build is whole and `state.json` records it; `up`, an update, its
//   verification, a rollback and its undo pass, none puts them back, and each plan names them;
// - `mcp_optional_an_adopted_root_stays_without_them_though_its_kept_build_lacks_them`: a root that
//   lacks them is refused as before without the option and with `true`, nothing written; with
//   `false` it is adopted, its kept build lacks them, and the same operations pass, the rollback
//   into that kept build among them;
// - `mcp_optional_copies_put_there_by_hand_are_nobodys`: an adopt with `false` neither checks nor
//   keeps them; an update leaves such a copy as it is and lists it in `extra`;
// - `mcp_optional_a_spoiled_choice_is_refused_never_taken_for_none`;
// - `mcp_optional_mcp_plan_and_op_status_say_it`: `mcp plan` refuses `mcp_not_installed`, whatever
//   a hand put there, and `op status` has `without`; a root with both programs has neither;
// - `mcp_optional_the_other_choice_for_the_build_taken_over_is_refused`: an adopt of the build
//   recorded as live with the other choice, whether the two are there or not, is refused by its
//   `--mcp` and changes nothing; the recorded choice or none is `unchanged`; another build laid over
//   the root is adopted as it is asked;
// - `mcp_optional_an_update_rolled_back_by_itself_leaves_them_out`: a composite update whose new build
//   does not start puts the previous one back without them, the choice recorded, and the root
//   verifies, whether its kept build is whole or lacks them;
// - `mcp_optional_an_interrupted_adopt_goes_on_by_its_choice`: an adopt with `false` stopped before
//   `state.json` is written, resumed: the choice, then in its journal alone, is recorded.
// The fake host of `fixture.rs` with its fake Runtime and fake clock; every root is a temporary
// folder with neutral files: no device, no sleep, no real program.

use super::Answer;
use super::fixture::{
    BuildSpec, C1, C2, FakeHost, FakeStart, code, live_root, run, tree, word, write_json,
};
use super::new;
use crate::agent_channel::Answer as Answered;
use crate::rescue::{self, Context};
use actingcommand_lab_ops::initiator::Initiator;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The first configuration's template the Runtime member ships.
const TEMPLATE: &str = include_str!("../../../../distribution/windows/actingd.config.first.json");
/// The two MCP programs, relative to a root.
const SERVER: &str = "tools/actinglab-mcp.exe";
const ENTRY: &str = "tools/actingcommand-mcp-entry-g2.exe";

/// A neutral build whose Runtime member carries the template and whose Tools member the command
/// line and the two MCP programs, each file with the commit in its bytes.
fn build(commit: &str) -> BuildSpec {
    let mut spec = BuildSpec::new(commit);
    spec.runtime
        .files
        .push((new::TEMPLATE_FILE.to_owned(), TEMPLATE.as_bytes().to_vec()));
    for path in ["tools/actinglab.exe", SERVER, ENTRY] {
        let name = path.trim_start_matches("tools/");
        spec.tools.files.push((
            name.to_owned(),
            format!("neutral {name} {commit}").into_bytes(),
        ));
    }
    spec
}

/// The files of `spec` as a root or a kept build holds them, manifests included; without the two
/// MCP programs unless `both`.
fn files_of(spec: &BuildSpec, both: bool) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    for (half, part) in [("runtime", &spec.runtime), ("tools", &spec.tools)] {
        for (path, bytes) in part.entries() {
            files.insert(format!("{half}/{path}"), bytes);
        }
    }
    if !both {
        files.retain(|path, _| path != SERVER && path != ENTRY);
    }
    files
}

/// The files of `runtime\` and `tools\` below `base`, but those an operation kept aside.
fn programs(base: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    for half in ["runtime", "tools"] {
        for (path, bytes) in tree(&base.join(half)) {
            if !path.contains(".old-") && !path.contains(".rolledback-") {
                files.insert(format!("{half}/{path}"), bytes);
            }
        }
    }
    files
}

fn kept(root: &Path, commit: &str) -> PathBuf {
    root.join("install").join("builds").join(commit)
}

fn at(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part))
}

fn state_file(root: &Path) -> PathBuf {
    root.join("install").join("state.json")
}

fn read_value(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read a JSON file")).expect("JSON")
}

fn text<'a>(answer: &'a Answer, key: &str) -> Option<&'a str> {
    answer.outcome.value(key).and_then(Value::as_str)
}

fn assert_done(answer: &Answer, operation: &str) {
    assert_eq!(code(answer), "install_command_done", "{answer:?}");
    assert_eq!(text(answer, "operation"), Some(operation), "{answer:?}");
}

fn assert_refused(answer: &Answer, operation: &str, why: &str) {
    assert_eq!(code(answer), "install_command_refused", "{answer:?}");
    assert_eq!(text(answer, "operation"), Some(operation), "{answer:?}");
    assert_eq!(text(answer, "install_refusal"), Some(why), "{answer:?}");
}

/// The one line of a row's answer.
fn line_of(answered: Answered) -> Value {
    match answered {
        Answered::Line(exit) => exit.line.expect("an encoded line"),
        other => panic!("a line, not {other:?}"),
    }
}

/// The rescue row `name` with `params` on `root` as the module's own root: its line.
fn row(host: &FakeHost, root: &Path, name: &str, params: Value) -> Value {
    let config = root.join("actingd.config.json");
    let state_root = actingcommand_lab_ops::locate::configured_state_root(&config)
        .expect("the configured state root");
    let location = rescue::location_of(root, &config, &state_root);
    let context = Context {
        host,
        location: &location,
        initiator: Initiator::LabRescue,
    };
    let Value::Object(params) = params else {
        panic!("{name}: the parameters are an object");
    };
    line_of(rescue::answer_with(&context, name, &params))
}

/// A root `name` below `base` built by the row `new` from a release of [`build`] of `C1`, with
/// `mcp` when it is given; and the row's line.
fn new_root(base: &Path, name: &str, host: &FakeHost, mcp: Option<bool>) -> (PathBuf, Value) {
    let release = base.join(format!("{name}-first"));
    build(C1).write_release(&release);
    let root = base.join(name);
    let mut params = json!({"new_root": word(&root), "build": word(&release)});
    if let Some(mcp) = mcp {
        params["mcp"] = json!(mcp);
    }
    let Value::Object(params) = params else {
        panic!("new: the parameters are an object");
    };
    let line = line_of(rescue::answer_new(host, Initiator::LabRescue, &params));
    assert_eq!(line["outcome"]["code"], "install_command_done", "{line}");
    (root, line)
}

/// A root `name` below `base` that scripts installed from [`build`] of `C1` without the two MCP
/// programs, its manifests listing them.
fn scripted_root(base: &Path, name: &str) -> PathBuf {
    let root = live_root(base, name, &build(C1));
    for path in [SERVER, ENTRY] {
        fs::remove_file(at(&root, path)).expect("take a program out of the made-up root");
    }
    root
}

/// `C2` staged on `root` from its release folder.
fn stage(host: &FakeHost, base: &Path, root: &Path) {
    let release = base.join("second");
    build(C2).write_release(&release);
    let staged = run(
        host,
        &[
            "release",
            "stage",
            "--root",
            word(root),
            "--dir",
            word(&release),
            "--local-build",
        ],
    );
    assert_done(&staged, "install_release_stage");
}

/// `update` or `rollback` (`kind`) of `root` to `commit`, no Runtime running: its plan and its
/// apply, both done.
fn change(host: &FakeHost, root: &Path, kind: &str, commit: &str) -> (Answer, Answer) {
    let flag = if kind == "update" { "--build" } else { "--to" };
    let planned = run(host, &[kind, "plan", "--root", word(root), flag, commit]);
    assert_done(&planned, &format!("install_{kind}_plan"));
    let plan = planned.members["plan_id"]
        .as_str()
        .expect("a plan id")
        .to_owned();
    let applied = run(
        host,
        &[
            kind,
            "apply",
            "--root",
            word(root),
            flag,
            commit,
            "--plan",
            &plan,
        ],
    );
    assert_done(&applied, &format!("install_{kind}_apply"));
    (planned, applied)
}

/// `root`, whose live build is `C1` without the two programs, through `up`, an update to `C2`, a
/// rollback to `C1` and that rollback's undo: each passes, and after each the root holds its build
/// without them and still records so; each plan names them.
fn stays_without_them(host: &FakeHost, base: &Path, root: &Path) {
    let holds = |commit: &str, after: &str| {
        assert_eq!(programs(root), files_of(&build(commit), false), "{after}");
        assert_eq!(
            read_value(&state_file(root))["without"],
            json!(["mcp"]),
            "{after}"
        );
    };
    holds(C1, "the beginning");

    // The start, whose log is also C1's own open, which the rollback's gate reads.
    assert_done(
        &run(host, &["start", "--root", word(root)]),
        "install_start",
    );
    host.runtime.running.set(false);

    stage(host, base, root);
    holds(C1, "the stage");
    let (planned, applied) = change(host, root, "update", C2);
    let named = json!([SERVER, ENTRY]);
    assert_eq!(planned.members["plan"]["not_placed"], named, "{planned:?}");
    assert_eq!(planned.members["extra"], json!([]), "{planned:?}");
    // Every file but the two and the two manifests, as the step after the swaps verified them.
    let verified = files_of(&build(C2), false).len() - 2;
    assert_eq!(applied.members["verified"], json!(verified), "{applied:?}");
    holds(C2, "the update");
    host.programs.ledger_head.set(150);

    let (planned, applied) = change(host, root, "rollback", C1);
    assert_eq!(planned.members["plan"]["not_placed"], named, "{planned:?}");
    holds(C1, "the rollback");

    let operation = text(&applied, "install_operation_id").expect("the rollback's id");
    let undone = run(
        host,
        &["undo", "--root", word(root), "--operation", operation],
    );
    assert_done(&undone, "install_undo");
    holds(C2, "the undo");
}

#[test]
fn mcp_optional_new_places_both_and_records_nothing_unless_told_otherwise() {
    let temp = TempDir::new().expect("tempdir");
    for (name, mcp) in [("absent", None), ("given", Some(true))] {
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let (root, line) = new_root(temp.path(), name, &host, mcp);
        let whole = files_of(&build(C1), true);
        assert_eq!(programs(&root), whole, "{name}");
        assert_eq!(programs(&kept(&root, C1)), whole, "{name}");

        let operation = line["operation_id"].as_str().expect("the operation id");
        let mut expected = serde_json::to_vec_pretty(&json!({
            "schema_version": "actingcommand.install-state.v1",
            "live": {"commit": C1, "operation_id": operation},
            "builds": [{"commit": C1, "tag": null, "origin": "local_build",
                "operation_id": operation}],
            "packs": [],
            "config_sha256": line["config_sha256"],
        }))
        .expect("JSON");
        expected.push(b'\n');
        assert_eq!(
            String::from_utf8(fs::read(state_file(&root)).expect("state.json")).expect("UTF-8"),
            String::from_utf8(expected).expect("UTF-8"),
            "{name}"
        );
        let journal = read_value(
            &root
                .join("install")
                .join("operations")
                .join(format!("{operation}.json")),
        );
        assert!(
            journal["inputs"]["commit"] == C1 && journal["inputs"].get("without").is_none(),
            "{name}: {}",
            journal["inputs"]
        );
    }
}

#[test]
fn mcp_optional_a_root_built_without_them_stays_without_them() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, _) = new_root(temp.path(), "fresh", &host, Some(false));
    assert_eq!(
        programs(&kept(&root, C1)),
        files_of(&build(C1), true),
        "the kept build is whole"
    );
    stays_without_them(&host, temp.path(), &root);
}

#[test]
fn mcp_optional_an_adopted_root_stays_without_them_though_its_kept_build_lacks_them() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = scripted_root(temp.path(), "scripted");
    let before = tree(&root);
    for params in [json!({}), json!({"mcp": true})] {
        let refused = row(&host, &root, "adopt", params.clone());
        let values = &refused["outcome"]["values"];
        assert_eq!(values["operation"], "install_adopt", "{params}: {refused}");
        assert_eq!(
            values["install_refusal"], "live_build_modified",
            "{params}: {refused}"
        );
        assert_eq!(values["count"], 2, "{params}: {refused}");
        assert!(tree(&root) == before, "{params}: the root changed");
    }

    let adopted = row(&host, &root, "adopt", json!({"mcp": false}));
    assert_eq!(
        adopted["outcome"]["code"], "install_command_done",
        "{adopted}"
    );
    assert_eq!(adopted["unchanged"], false, "{adopted}");
    assert_eq!(read_value(&state_file(&root))["without"], json!(["mcp"]));
    assert_eq!(
        programs(&kept(&root, C1)),
        files_of(&build(C1), false),
        "the kept build is what was live"
    );
    // Adopted again without the option: the recorded choice stands.
    let again = row(&host, &root, "adopt", json!({}));
    assert_eq!(again["unchanged"], true, "{again}");

    stays_without_them(&host, temp.path(), &root);
}

#[test]
fn mcp_optional_copies_put_there_by_hand_are_nobodys() {
    const COPY: &[u8] = b"a copy of another build";
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = live_root(temp.path(), "copied", &build(C1));
    fs::remove_file(at(&root, ENTRY)).expect("take a program out of the made-up root");
    fs::write(at(&root, SERVER), COPY).expect("the copy");
    let adopted = row(&host, &root, "adopt", json!({"mcp": false}));
    assert_eq!(
        adopted["outcome"]["code"], "install_command_done",
        "{adopted}"
    );
    assert_eq!(programs(&kept(&root, C1)), files_of(&build(C1), false));

    stage(&host, temp.path(), &root);
    let (planned, applied) = change(&host, &root, "update", C2);
    for answer in [&planned, &applied] {
        assert_eq!(answer.members["extra"], json!([SERVER]), "{answer:?}");
    }
    let mut expected = files_of(&build(C2), false);
    expected.insert(SERVER.to_owned(), COPY.to_vec());
    assert_eq!(programs(&root), expected);
    let moved = tree(&root.join("tools"))
        .into_keys()
        .filter(|path| path.starts_with("actinglab-mcp.exe."))
        .collect::<Vec<_>>();
    assert!(moved.is_empty(), "{moved:?}");
}

#[test]
fn mcp_optional_a_spoiled_choice_is_refused_never_taken_for_none() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let (root, _) = new_root(temp.path(), "spoiled", &host, Some(false));
    stage(&host, temp.path(), &root);
    let whole = read_value(&state_file(&root));
    for spoiled in [
        json!("mcp"),
        json!(["other"]),
        json!(null),
        json!({"mcp": false}),
    ] {
        let mut state = whole.clone();
        state["without"] = spoiled.clone();
        write_json(&state_file(&root), &state);
        let before = tree(&root);
        for (words, operation) in [
            (
                vec!["update", "plan", "--root", word(&root), "--build", C2],
                "install_update_plan",
            ),
            (vec!["start", "--root", word(&root)], "install_start"),
            (vec!["status", "--root", word(&root)], "install_status"),
            (vec!["adopt", "--root", word(&root)], "install_adopt"),
        ] {
            assert_refused(&run(&host, &words), operation, "state_invalid");
        }
        let planned = row(&host, &root, "mcp plan", json!({"entry_protocol": 2}));
        assert_eq!(
            planned["outcome"]["values"]["install_refusal"], "state_invalid",
            "{spoiled}: {planned}"
        );
        assert!(host.runtime.calls.borrow().is_empty(), "nothing started");
        assert!(tree(&root) == before, "{spoiled}: the root changed");
    }
}

#[test]
fn mcp_optional_mcp_plan_and_op_status_say_it() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let ask = json!({"entry_protocol": 2, "current_build": C2});

    let (root, _) = new_root(temp.path(), "without", &host, Some(false));
    let status = row(&host, &root, "op status", json!({}));
    assert_eq!(status["without"], json!(["mcp"]), "{status}");
    for by_hand in [false, true] {
        if by_hand {
            fs::write(at(&root, SERVER), b"a copy").expect("the copy");
        }
        let refused = row(&host, &root, "mcp plan", ask.clone());
        let values = &refused["outcome"]["values"];
        assert_eq!(
            refused["outcome"]["code"], "install_command_refused",
            "{refused}"
        );
        assert_eq!(values["operation"], "install_mcp_entry_plan", "{refused}");
        assert_eq!(values["install_refusal"], "mcp_not_installed", "{refused}");
        assert_eq!(values["commit_sha"], C1, "{refused}");
        assert!(refused["tunables"].is_object(), "{refused}");
        assert!(refused.get("child").is_none(), "{refused}");
    }

    let (root, _) = new_root(temp.path(), "with", &host, None);
    let status = row(&host, &root, "op status", json!({}));
    assert_eq!(status["adopted"], true, "{status}");
    assert!(status.get("without").is_none(), "{status}");
    let planned = row(&host, &root, "mcp plan", ask);
    assert_eq!(
        planned["outcome"]["code"], "install_command_done",
        "{planned}"
    );
    assert_eq!(planned["build"]["commit"], C1, "{planned}");
}

#[test]
fn mcp_optional_the_other_choice_for_the_build_taken_over_is_refused() {
    let temp = TempDir::new().expect("tempdir");
    let without = json!(["mcp"]);
    for (name, placed, by_hand) in [
        ("whole", true, false),
        ("without", false, false),
        ("copied", false, true),
    ] {
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let (root, _) = new_root(temp.path(), name, &host, Some(placed));
        if by_hand {
            for path in [SERVER, ENTRY] {
                fs::copy(at(&kept(&root, C1), path), at(&root, path)).expect("the copy");
            }
        }
        let before = tree(&root);
        let other = json!({"mcp": !placed});
        let refused = row(&host, &root, "adopt", other.clone());
        let outcome = &refused["outcome"];
        assert_eq!(
            outcome["code"], "actingctl_usage_invalid",
            "{name}: {refused}"
        );
        assert_eq!(outcome["values"]["argument"], "--mcp", "{name}: {refused}");
        assert_eq!(
            outcome["values"]["argument_problem"], "unusable",
            "{name}: {refused}"
        );
        for same in [json!({}), json!({"mcp": placed})] {
            let again = row(&host, &root, "adopt", same);
            assert_eq!(again["unchanged"], true, "{name}: {again}");
        }
        assert!(tree(&root) == before, "{name}: the root changed");

        // Another build, laid over the root by scripts, is adopted as it is asked.
        build(C2).write_build(&root);
        let adopted = row(&host, &root, "adopt", other);
        assert_eq!(
            adopted["outcome"]["code"], "install_command_done",
            "{name}: {adopted}"
        );
        assert_eq!(adopted["unchanged"], false, "{name}: {adopted}");
        let state = read_value(&state_file(&root));
        assert_eq!(state["live"]["commit"], C2, "{name}: {state}");
        assert_eq!(
            state.get("without"),
            placed.then_some(&without),
            "{name}: {state}"
        );
    }
}

#[test]
fn mcp_optional_an_update_rolled_back_by_itself_leaves_them_out() {
    let temp = TempDir::new().expect("tempdir");
    for name in ["fresh", "scripted"] {
        let base = temp.path().join(name);
        fs::create_dir_all(&base).expect("the root's own folder");
        let host = FakeHost::new(&base.join("work"));
        let root = if name == "fresh" {
            new_root(&base, name, &host, Some(false)).0
        } else {
            let root = scripted_root(&base, name);
            let adopted = row(&host, &root, "adopt", json!({"mcp": false}));
            assert_eq!(
                adopted["outcome"]["code"], "install_command_done",
                "{adopted}"
            );
            root
        };
        // C1's own open, which the rollback's gate reads; then C2 kept, C1 running, and both of
        // C2's starts ending before it answers.
        assert_done(
            &run(&host, &["start", "--root", word(&root)]),
            "install_start",
        );
        host.runtime.running.set(false);
        stage(&host, &base, &root);
        host.runtime.boot(&["node.a"]);
        for _ in 0..2 {
            host.runtime
                .starts
                .borrow_mut()
                .push_back(FakeStart::Exits { code: 3 });
        }

        let planned = run(
            &host,
            &[
                "update",
                "plan",
                "--root",
                word(&root),
                "--build",
                C2,
                "--preview",
            ],
        );
        assert_done(&planned, "install_update_plan");
        let plan = planned.members["plan_id"].as_str().expect("a plan id");
        let answer = run(
            &host,
            &[
                "update",
                "apply",
                "--root",
                word(&root),
                "--build",
                C2,
                "--plan",
                plan,
                "--stop",
                "--hold",
                "deploy-mcp",
                "--start",
            ],
        );
        assert_refused(&answer, "install_update_apply", "deploy_rolled_back");
        assert_eq!(*host.runtime.build.borrow(), C1, "{name}: C1 runs again");

        let expected = files_of(&build(C1), false);
        assert_eq!(programs(&root), expected, "{name}");
        let state = read_value(&state_file(&root));
        assert_eq!(state["live"]["commit"], C1, "{name}: {state}");
        assert_eq!(state["without"], json!(["mcp"]), "{name}: {state}");
        // The reversal verified every file but the two and the two manifests.
        let operation = text(&answer, "install_operation_id").expect("the update's id");
        let journal = read_value(
            &root
                .join("install")
                .join("operations")
                .join(format!("{operation}.json")),
        );
        let reversal = journal["steps"]
            .as_array()
            .and_then(|steps| steps.iter().find(|step| step["kind"] == "reverse_files"))
            .unwrap_or_else(|| panic!("{name}: no reversal: {journal}"));
        assert_eq!(
            reversal["evidence"]["files_verified"],
            json!(expected.len() - 2),
            "{name}: {reversal}"
        );
        // And the root verifies by the choice it recorded.
        let again = row(&host, &root, "adopt", json!({}));
        assert_eq!(again["unchanged"], true, "{name}: {again}");
    }
}

#[test]
fn mcp_optional_an_interrupted_adopt_goes_on_by_its_choice() {
    let temp = TempDir::new().expect("tempdir");
    // After `copy_build`, and after `place_build`.
    for step in [1, 2] {
        let name = format!("stopped-{step}");
        let host = FakeHost::new(&temp.path().join(format!("{name}-work")));
        let root = scripted_root(temp.path(), &name);
        host.crash_after.set(Some(step));
        let stopped = row(&host, &root, "adopt", json!({"mcp": false}));
        assert_eq!(
            stopped["outcome"]["code"], "install_operation_interrupted",
            "{name}: {stopped}"
        );
        assert!(
            !state_file(&root).exists(),
            "{name}: the choice is in the journal alone"
        );

        let operation = stopped["outcome"]["values"]["install_operation_id"].clone();
        let resumed = row(&host, &root, "op resume", json!({"op": operation}));
        assert_eq!(
            resumed["outcome"]["code"], "install_command_done",
            "{name}: {resumed}"
        );
        let state = read_value(&state_file(&root));
        assert_eq!(state["live"]["commit"], C1, "{name}: {state}");
        assert_eq!(state["without"], json!(["mcp"]), "{name}: {state}");
        let expected = files_of(&build(C1), false);
        assert_eq!(programs(&root), expected, "{name}");
        assert_eq!(programs(&kept(&root, C1)), expected, "{name}");
        // The root verifies by the choice it recorded.
        let again = row(&host, &root, "adopt", json!({}));
        assert_eq!(again["unchanged"], true, "{name}: {again}");
    }
}
