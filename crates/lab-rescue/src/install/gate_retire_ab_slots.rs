// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.200 (contracts/install-cli.md, "A root of the A/B layout"): the rescue module on a root
// that holds `install\active.json`, whatever the file holds, though the root holds a single-location
// root's build, manifests and configuration too:
// - `ab_r1_...`: its commands refuse it, `install_command_refused` with `layout_ab_unsupported`, the
//   two that only read among them (`install status`, whose `layout` was `ab` there, and `install
//   leftovers`); the same root without the file is read as `single`;
// - `ab_r2_...`: the start of `restart` refuses it before it looks for an owner or an installer; the
//   same root without the file gets past every check before the start.
// The machine is the fake host of `fixture.rs`; every root is a temporary folder with neutral files.

use super::fixture::{BuildSpec, C1, FakeHost, code, live_root, run, word};
use crate::runtime_start::start_refusal_for_test;
use crate::watchdog::observe;
use actingcommand_contract::outcome::Outcome;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// What a selection file may hold: the document the A/B installer wrote, no document, nothing.
const HELD: [&str; 3] = [
    r#"{"schema_version":"actingcommand.install-selection.v1","slot":"A","generation":7}"#,
    "{no document",
    "",
];

/// The selection file of `root`, written with `held`; its path in its ordinary spelling.
fn select(root: &Path, held: &str) -> PathBuf {
    let install = root.join("install");
    fs::create_dir_all(&install).expect("the install folder");
    let selection = install.join("active.json");
    fs::write(&selection, held).expect("the selection file");
    observe::plain_path(&fs::canonicalize(selection).expect("the selection file is there"))
}

/// `outcome` is the refusal of an A/B root by the command `operation`, `selection` its `path`.
fn assert_refused(outcome: &Outcome, operation: &str, selection: &Path) {
    let text = |key: &str| outcome.value(key).and_then(Value::as_str);
    assert_eq!(
        outcome.code().as_str(),
        "install_command_refused",
        "{outcome}"
    );
    assert_eq!(text("operation"), Some(operation), "{outcome}");
    assert_eq!(
        text("install_refusal"),
        Some("layout_ab_unsupported"),
        "{outcome}"
    );
    let path = text("path").map(|path| observe::plain_path(Path::new(path)));
    assert_eq!(path.as_deref(), Some(selection), "{outcome}");
}

#[test]
fn ab_r1_the_commands_that_read_refuse_a_root_that_holds_a_selection() {
    let temp = TempDir::new().expect("tempdir");
    let host = FakeHost::new(&temp.path().join("work"));
    let root = live_root(temp.path(), "root", &BuildSpec::new(C1));
    let read = run(&host, &["status", "--root", word(&root)]);
    assert_eq!(code(&read), "install_command_done", "{read:?}");
    assert_eq!(read.members["layout"], "single", "{read:?}");

    for held in HELD {
        let selection = select(&root, held);
        for (command, operation) in [
            ("status", "install_status"),
            ("leftovers", "install_leftovers"),
            ("adopt", "install_adopt"),
        ] {
            let refused = run(&host, &[command, "--root", word(&root)]);
            assert_refused(&refused.outcome, operation, &selection);
        }
    }
}

#[test]
fn ab_r2_a_restart_refuses_a_root_that_holds_a_selection() {
    let temp = TempDir::new().expect("tempdir");
    let root = live_root(temp.path(), "root", &BuildSpec::new(C1));
    let config = root.join("actingd.config.json");
    let start = start_refusal_for_test(&root, &config);
    assert!(start.is_none(), "{start:?}");

    for held in HELD {
        let selection = select(&root, held);
        let refused = start_refusal_for_test(&root, &config).expect("the A/B root is refused");
        assert_refused(&refused, "install_start", &selection);
    }
}
