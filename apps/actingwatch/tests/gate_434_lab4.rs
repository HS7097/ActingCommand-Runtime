// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #434 LAB-4 (register §1.287, "Slice LAB-4"; contracts/lab-two-entries.md §7, §8.1;
// contracts/runtime-watchdog.md, "Launcher"): `actingwatch_tick_in_process`. One tick runs in
// actingwatch.exe's own process, with the decisions the crate's tick makes: the program, run as
// the task runs it (no argument, in the root), ticks a root that holds no actingctl.exe, so no
// child could have ticked it, and it decides, records and logs what `crates/watchdog`'s task tick
// decides, records and logs on a twin root.
//
// The roots are single-location roots whose state root holds no owner journal: row 3,
// `watchdog_never_started`, decided before any probe of the machine.

#![cfg(windows)]

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::TempDir;

#[test]
fn actingwatch_tick_in_process() {
    let temp = TempDir::new().expect("tempdir");
    let root = single_root(&temp, "program");
    let twin = single_root(&temp, "crate");
    let program = root.join("tools").join("actingwatch.exe");
    fs::copy(env!("CARGO_BIN_EXE_actingwatch"), &program).expect("place actingwatch.exe");

    // The task's action: the program without arguments, in the root.
    let status = Command::new(&program)
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("run actingwatch.exe");
    // The crate's task tick on the twin root.
    let decided =
        actingcommand_watchdog::tick_for_test(&actingcommand_watchdog::start::system(), &twin);

    assert_eq!(decided.code().as_str(), "watchdog_never_started");
    assert_eq!(
        status.code(),
        Some(0),
        "the exit of a never-started root's tick"
    );
    assert!(
        !root.join("runtime").join("actingctl.exe").exists(),
        "the root holds no fixed entry that could have run the tick"
    );
    let (state, twin_state) = (state(&root), state(&twin));
    assert_eq!(
        state["last_decision"],
        json!({ "code": "watchdog_never_started" }),
        "{state}"
    );
    assert_eq!(state["last_decision"], twin_state["last_decision"]);
    assert_eq!(state["starts"], twin_state["starts"]);
    // A task tick records its end, which opens the gap grace of the next one.
    assert!(state["last_task_tick_end_unix_ms"].is_u64(), "{state}");
    assert!(
        twin_state["last_task_tick_end_unix_ms"].is_u64(),
        "{twin_state}"
    );
    let (log, twin_log) = (decision_lines(&root), decision_lines(&twin));
    assert_eq!(log, ["INFO watchdog_never_started"]);
    assert_eq!(log, twin_log);
}

// Since 0.12.200 (contracts/install-cli.md, "A root of the A/B layout"): the task's tick in a root that
// holds a selection file, whatever the file holds, ends 1 before it decides anything, its log line the
// installer's refusal; no state is saved, so no start was made or recorded.
#[test]
fn actingwatch_refuses_a_root_that_holds_a_selection() {
    let temp = TempDir::new().expect("tempdir");
    for (name, held) in [("document", r#"{"slot":"A"}"#), ("empty", "")] {
        let root = single_root(&temp, name);
        fs::create_dir_all(root.join("install")).expect("the install folder");
        fs::write(root.join("install").join("active.json"), held).expect("the selection file");
        assert_eq!(tick(&place(&root), &root, &[]), Some(1), "{name}");
        let lines = decision_lines(&root);
        assert_eq!(lines.len(), 1, "{name}: {lines:?}");
        assert!(
            lines[0].starts_with("install_command_refused ")
                && lines[0].contains("install_refusal=layout_ab_unsupported"),
            "{name}: {lines:?}"
        );
        assert!(
            !root.join("watchdog").join("state.json").exists(),
            "{name}: nothing was decided"
        );
    }
}

// Since 0.12.200: the program started from a slot answers a subcommand with the installer's refusal,
// the slot its path, though no selection file is there.
#[test]
fn actingwatch_started_from_a_slot_is_refused() {
    let temp = TempDir::new().expect("tempdir");
    let slot = temp.path().join("root").join("A");
    fs::create_dir_all(slot.join("tools")).expect("the slot's tools folder");
    let output = Command::new(place(&slot))
        .arg("status")
        .stdin(Stdio::null())
        .output()
        .expect("run actingwatch.exe status");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let line = serde_json::from_slice::<Value>(&output.stdout).expect("one line of JSON");
    assert_eq!(line["outcome"]["code"], "install_command_refused", "{line}");
    assert_eq!(
        line["outcome"]["values"]["install_refusal"], "layout_ab_unsupported",
        "{line}"
    );
    assert!(
        line["outcome"]["values"]["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("\\root\\A")),
        "{line}"
    );
}

// Since 0.12.200: the two variables an A/B installation's launcher handed its selection in are not read:
// a tick with them set, to a root and a selection that are none, exits, decides and logs as one without.
#[test]
fn actingwatch_ticks_the_same_with_and_without_the_installation_variables() {
    let temp = TempDir::new().expect("tempdir");
    let (plain, named) = (single_root(&temp, "plain"), single_root(&temp, "named"));
    let variables = [
        ("ACTINGCOMMAND_INSTALL_ROOT", "no-such-root"),
        ("ACTINGCOMMAND_INSTALL_SELECTION", "{no document"),
    ];
    assert_eq!(tick(&place(&plain), &plain, &[]), Some(0));
    assert_eq!(tick(&place(&named), &named, &variables), Some(0));
    assert_eq!(decision_lines(&named), ["INFO watchdog_never_started"]);
    assert_eq!(decision_lines(&named), decision_lines(&plain));
    let (state, plain_state) = (state(&named), state(&plain));
    assert_eq!(state["last_decision"], plain_state["last_decision"]);
    assert_eq!(state["starts"], plain_state["starts"]);
}

/// actingwatch.exe in the `tools\` of `root`.
fn place(root: &Path) -> PathBuf {
    let program = root.join("tools").join("actingwatch.exe");
    fs::copy(env!("CARGO_BIN_EXE_actingwatch"), &program).expect("place actingwatch.exe");
    program
}

/// The task's action, `program` without arguments in `root`, with `variables` set and neither of the
/// installation's inherited; its exit code.
fn tick(program: &Path, root: &Path, variables: &[(&str, &str)]) -> Option<i32> {
    Command::new(program)
        .current_dir(root)
        .env_remove("ACTINGCOMMAND_INSTALL_ROOT")
        .env_remove("ACTINGCOMMAND_INSTALL_SELECTION")
        .envs(variables.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("run actingwatch.exe")
        .code()
}

/// `<temp>\<name>`: `runtime\BUILD-MANIFEST.json`, `actingd.config.json` naming the absolute
/// state root `<temp>\<name>-state`, which holds no owner journal, and empty `tools\` and
/// `watchdog\` folders; no `runtime\actingctl.exe` and no `install\`.
fn single_root(temp: &TempDir, name: &str) -> PathBuf {
    let root = temp.path().join(name);
    let state = temp.path().join(format!("{name}-state"));
    for directory in [
        root.join("runtime"),
        root.join("tools"),
        root.join("watchdog"),
        state.clone(),
    ] {
        fs::create_dir_all(directory).expect("create a fixture directory");
    }
    fs::write(
        root.join("runtime").join("BUILD-MANIFEST.json"),
        br#"{"fixture":"actingwatch-tick"}"#,
    )
    .expect("write the build manifest");
    let config = serde_json::to_vec(&json!({
        "schema_version": "actingcommand.actingd.config.v1",
        "state_root": state,
        "instances": []
    }))
    .expect("the config JSON");
    fs::write(root.join("actingd.config.json"), config).expect("write the config");
    root
}

/// `<root>\watchdog\state.json`.
fn state(root: &Path) -> Value {
    let bytes = fs::read(root.join("watchdog").join("state.json")).expect("state.json");
    serde_json::from_slice(&bytes).expect("state.json is JSON")
}

/// The lines of `<root>\watchdog\watchdog.log` without their time: `<LEVEL> <code> …`.
fn decision_lines(root: &Path) -> Vec<String> {
    fs::read_to_string(root.join("watchdog").join("watchdog.log"))
        .expect("watchdog.log")
        .lines()
        .map(|line| line.splitn(3, ' ').nth(2).unwrap_or(line).to_owned())
        .collect()
}
