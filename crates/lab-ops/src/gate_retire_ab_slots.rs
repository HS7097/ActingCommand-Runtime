// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.200 (`contracts/install-cli.md`, "A root of the A/B layout"): the Lab's operation layer
//! refuses an A/B installation as the installer refuses its root, `install_command_refused` with
//! `layout_ab_unsupported`, and takes it neither for a single-location root nor for no root at all
//! (which would count every module as installed).
//! - `ab_t1`: a program in the `runtime` or `tools` of a root that holds a selection file, whatever the
//!   file holds, and one of a kept build of that root, is refused by every reader of a program's place
//!   with the file as `path`; the same places of the root without the file read as before.
//! - `ab_t2`: a program in a slot is refused by the same readers with the slot's folder as `path`, its
//!   root holding no selection file.
//! - `ab_t3`: a root given (`--root`) that holds a selection file is refused by `packs`, `overview` and
//!   `devices` (a listing, and an `unbind`, which goes on without a configuration that cannot be read
//!   but not without this refusal), which starts no adb for it; the same root without the file is not.

use crate::cli_line::Exit;
use crate::codes::ActingctlCode;
use crate::devices::{self, AdbRun};
use crate::locate::{
    AuthoringModule, authoring_module_from, installed_location_from, locate_from, program_root_of,
    root_of_place,
};
use crate::{overview, packs};
use actingcommand_contract::outcome::Outcome;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fmt::Debug;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// What a selection file may hold: the document the A/B installer wrote, no document, nothing. No
/// reader opens it.
const HELD: [&str; 3] = [
    r#"{"schema_version":"actingcommand.install-selection.v1","slot":"A","generation":7}"#,
    "{no document",
    "",
];

/// A single-location root in a folder of its own: the Runtime member's manifest and a configuration
/// that names a state root.
fn single_root() -> (TempDir, PathBuf) {
    let folder = TempDir::new().expect("tempdir");
    let root = folder.path().join("root");
    fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
    fs::write(root.join("runtime").join("BUILD-MANIFEST.json"), b"{}").expect("the manifest");
    fs::write(
        root.join(packs::ROOT_CONFIG_FILE),
        json!({"state_root": root.join("state"), "instances": []}).to_string(),
    )
    .expect("the configuration");
    (folder, root)
}

/// The selection file of `root`, written with `held`.
fn select(root: &Path, held: &str) -> PathBuf {
    let install = root.join("install");
    fs::create_dir_all(&install).expect("the install folder");
    let selection = install.join("active.json");
    fs::write(&selection, held).expect("the selection file");
    selection
}

/// `answer` is the installer's refusal of an A/B root, `mark` its `path`.
fn assert_refused<T: Debug>(answer: Result<T, Outcome>, mark: &Path, case: &str) {
    let outcome = match answer {
        Ok(found) => panic!("{case}: not refused, {found:?}"),
        Err(outcome) => outcome,
    };
    assert!(
        outcome.is(ActingctlCode::InstallCommandRefused),
        "{case}: {outcome}"
    );
    assert_eq!(
        outcome.value("install_refusal"),
        Some(&json!("layout_ab_unsupported")),
        "{case}"
    );
    assert_eq!(
        outcome.value("path").and_then(Value::as_str),
        mark.to_str(),
        "{case}"
    );
}

/// Every reader of a program's place refuses the program at `program`.
fn assert_place_refused(program: &Path, mark: &Path) {
    let case = program.display().to_string();
    assert_refused(root_of_place(program), mark, &case);
    assert_refused(program_root_of(program), mark, &case);
    assert_refused(locate_from(program), mark, &case);
    assert_refused(installed_location_from(program), mark, &case);
    assert_refused(authoring_module_from(program), mark, &case);
}

#[test]
fn ab_t1_a_program_of_a_root_that_holds_a_selection_is_refused_at_every_place() {
    let (_folder, root) = single_root();
    let kept = root.join("install").join("builds").join("0".repeat(40));
    let programs = [
        root.join("runtime").join("actinglab.exe"),
        root.join("tools").join("actinglab.exe"),
        kept.join("runtime").join("actinglab.exe"),
        kept.join("tools").join("actinglab.exe"),
    ];
    for program in &programs {
        let case = program.display();
        let place = root_of_place(program).unwrap_or_else(|outcome| panic!("{case}: {outcome}"));
        assert_eq!(place.as_deref(), Some(root.as_path()), "{case}");
        let location = locate_from(program).unwrap_or_else(|outcome| panic!("{case}: {outcome}"));
        assert_eq!(location.root, root, "{case}");
        assert_eq!(location.state_root, root.join("state"), "{case}");
        assert_eq!(
            authoring_module_from(program).unwrap_or_else(|outcome| panic!("{case}: {outcome}")),
            AuthoringModule::Configured {
                config: root.join(packs::ROOT_CONFIG_FILE),
                installed: false,
            },
            "{case}"
        );
    }
    for held in HELD {
        let selection = select(&root, held);
        for program in &programs {
            assert_place_refused(program, &selection);
        }
    }
}

#[test]
fn ab_t2_a_program_in_a_slot_is_refused_and_never_taken_for_one_outside_any_root() {
    let (_folder, root) = single_root();
    for slot in ["A", "B"] {
        let slot = root.join(slot);
        for member in ["runtime", "tools", "ui"] {
            assert_place_refused(&slot.join(member).join("actinglab.exe"), &slot);
        }
    }
}

/// The words of a command line that names `root` with `--root` after `words`.
fn line(words: &[&str], root: &Path) -> Vec<OsString> {
    let mut line = words.iter().map(OsString::from).collect::<Vec<_>>();
    line.push(OsString::from("--root"));
    line.push(root.as_os_str().to_owned());
    line
}

/// `exit` is the installer's refusal of the A/B root whose selection file is `selection`.
fn assert_line_refused(exit: &Exit, selection: &Path) {
    assert_eq!(exit.code, 1, "{exit:?}");
    let line = exit.line.as_ref().expect("the line encodes");
    assert_eq!(line["outcome"]["code"], "install_command_refused", "{line}");
    assert_eq!(
        line["outcome"]["values"]["install_refusal"], "layout_ab_unsupported",
        "{line}"
    );
    assert_eq!(
        line["outcome"]["values"]["path"].as_str(),
        selection.to_str(),
        "{line}"
    );
}

#[test]
fn ab_t3_a_root_given_that_holds_a_selection_is_refused_by_packs_overview_and_devices() {
    let (_folder, root) = single_root();
    assert_eq!(
        packs::selected_config(Some(&root)).expect("a single-location root"),
        root.join(packs::ROOT_CONFIG_FILE)
    );
    let no_rows = |_: &Path, _: u16| AdbRun::Printed("List of devices attached\n\n".to_owned());
    let nothing = |_: &str| -> Option<OsString> { None };
    let listed = devices::dispatch_in(&line(&["devices", "list"], &root), &no_rows, &nothing)
        .expect("a devices line");
    assert_eq!(listed.code, 0, "{listed:?}");

    let not_asked = |_: &Path, _: u16| -> AdbRun { panic!("an adb was started") };
    for held in HELD {
        let selection = select(&root, held);
        assert_refused(
            packs::selected_config(Some(&root)).map_err(|error| error.outcome()),
            &selection,
            "packs",
        );
        let listed = devices::dispatch_in(&line(&["devices", "list"], &root), &not_asked, &nothing)
            .expect("a devices line");
        assert_line_refused(&listed, &selection);
        let state_root = root.join("state");
        let state_root = state_root.to_str().expect("the temporary folder is UTF-8");
        let words = [
            "devices",
            "unbind",
            "neutral.phone",
            "--state-root",
            state_root,
        ];
        let unbound = devices::dispatch_in(&line(&words, &root), &not_asked, &nothing)
            .expect("a devices line");
        assert_line_refused(&unbound, &selection);
        let words = line(&["overview", "--state-root", state_root], &root);
        let overview = overview::dispatch(&words).expect("an overview line");
        assert_line_refused(&overview, &selection);
    }
}
