// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.200 (contracts/install-cli.md, "A root of the A/B layout"): the real binary, placed in a
//! made-up root in a temporary folder, for one line of each of its three ways in: an operation of the
//! CLI module that reads the root's configuration and nothing else (`packs`), one of its own commands
//! (`help`), and the line with `--via`. No Runtime is there and none is asked.
//! - `actinglab_of_a_root_that_holds_a_selection_is_refused` and
//!   `actinglab_started_from_a_slot_is_refused`: each is refused as the installer refuses such a root,
//!   and nothing is answered of what was asked;
//! - `actinglab_answers_the_same_with_and_without_the_installation_variables`: the two variables an A/B
//!   installation's launcher handed its selection in are not read: the output, the errors and the exit
//!   of a single-location root's program are the same bytes with them set and without.

#![cfg(windows)]

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

const VARIABLES: [(&str, &str); 2] = [
    ("ACTINGCOMMAND_INSTALL_ROOT", "no-such-root"),
    ("ACTINGCOMMAND_INSTALL_SELECTION", "{no document"),
];

/// A single-location root in `base`: the Runtime member's manifest and a configuration without an
/// instance.
fn single_root(base: &Path) -> PathBuf {
    let root = base.join("root");
    fs::create_dir_all(root.join("runtime")).expect("the Runtime member's folder");
    fs::write(root.join("runtime").join("BUILD-MANIFEST.json"), b"{}").expect("the manifest");
    let config = json!({"state_root": base.join("state"), "instances": []});
    fs::write(root.join("actingd.config.json"), config.to_string()).expect("the configuration");
    root
}

/// actinglab.exe in the folder `tools\` of `folder`, a root or a slot.
fn place(folder: &Path) -> PathBuf {
    let tools = folder.join("tools");
    fs::create_dir_all(&tools).expect("the Tools member's folder");
    let program = tools.join("actinglab.exe");
    fs::copy(env!("CARGO_BIN_EXE_actinglab"), &program).expect("place actinglab.exe");
    program
}

/// `program` run with `words`, neither of the two variables inherited, `variables` set.
fn run(program: &Path, words: &[&str], variables: &[(&str, &str)]) -> Output {
    Command::new(program)
        .env_remove("ACTINGCOMMAND_INITIATOR")
        .env_remove("ACTINGCOMMAND_DETAIL")
        .env_remove("ACTINGCOMMAND_RUNTIME_STATE_ROOT")
        .env_remove("ACTINGCOMMAND_INSTALL_ROOT")
        .env_remove("ACTINGCOMMAND_INSTALL_SELECTION")
        .envs(variables.iter().copied())
        .args(words)
        .stdin(Stdio::null())
        .output()
        .expect("actinglab runs")
}

/// The program at `program` refuses each of its ways in; `mark` ends the path the refusal names.
#[track_caller]
fn assert_refused(program: &Path, mark: &str) {
    for words in [["--json", "packs"], ["--json", "help"]] {
        let output = run(program, &words, &[]);
        assert_eq!(output.status.code(), Some(1), "{words:?}: {output:?}");
        let line = serde_json::from_slice::<Value>(&output.stdout).expect("one line of JSON");
        assert_eq!(
            line.as_object().map(serde_json::Map::len),
            Some(1),
            "{words:?}: {line}"
        );
        let outcome = &line["outcome"];
        assert_eq!(outcome["code"], "install_command_refused", "{line}");
        assert_eq!(
            outcome["values"]["install_refusal"], "layout_ab_unsupported",
            "{line}"
        );
        assert!(
            outcome["values"]["path"]
                .as_str()
                .is_some_and(|path| path.ends_with(mark)),
            "{line}"
        );
    }
    let output = run(program, &["--json", "--via", "mcp", "help"], &[]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let refused = String::from_utf8(output.stderr).expect("UTF-8");
    assert!(
        refused.starts_with("FATAL actinglab: install_command_refused ")
            && refused.contains("install_refusal=layout_ab_unsupported"),
        "{refused}"
    );
}

#[test]
fn actinglab_of_a_root_that_holds_a_selection_is_refused() {
    let base = TempDir::new().expect("tempdir");
    let root = single_root(base.path());
    let program = place(&root);
    fs::create_dir_all(root.join("install")).expect("the install folder");
    for held in [r#"{"slot":"A"}"#, "{no document", ""] {
        fs::write(root.join("install").join("active.json"), held).expect("the selection file");
        assert_refused(&program, "\\root\\install\\active.json");
    }
}

#[test]
fn actinglab_started_from_a_slot_is_refused() {
    let base = TempDir::new().expect("tempdir");
    let root = single_root(base.path());
    assert_refused(&place(&root.join("A")), "\\root\\A");
}

#[test]
fn actinglab_answers_the_same_with_and_without_the_installation_variables() {
    let base = TempDir::new().expect("tempdir");
    let program = place(&single_root(base.path()));
    for words in [
        &["--json", "packs"][..],
        &["--json", "help"],
        &["--json", "--via", "mcp", "help"],
    ] {
        let plain = run(&program, words, &[]);
        assert_eq!(plain.status.code(), Some(0), "{words:?}: {plain:?}");
        assert!(!plain.stdout.is_empty(), "{words:?}: {plain:?}");
        for variables in [&VARIABLES[..], &VARIABLES[..1], &VARIABLES[1..]] {
            let named = run(&program, words, variables);
            assert_eq!(named, plain, "{words:?} with {variables:?}");
        }
    }
}
