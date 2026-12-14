// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 APP-SYS (0.12.116; contracts/resource-declarations.md, "The applications table"):
// `package bundle` and `standard-pack check` hold a server's `system_application_ids` to the
// contract crate's one check of the member, each with the refusal it gives the table's other
// faults, naming the place: a word of no system at its row's `system`, a system written twice at
// the second row's `system`. A table with good rows, and one without the member, pass as before.
// Every game, server and identifier is made up.

use crate::standard_pack_check::check_root_applications;
use crate::{PackageBundleRequest, package_bundle};
use actingcommand_contract::LabError;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

const APPLICATIONS_INVALID: &str = "package_bundle_applications_invalid";
const PACKS_ROOT_INVALID: &str = "package_bundle_packs_root_invalid";
const ROOT_INVALID: &str = "standard_pack_root_invalid";

/// The applications table of game `neutral` whose server `test` writes `rows` as its
/// `system_application_ids` when given.
fn table(rows: Option<Value>) -> Value {
    let mut server = json!({"application_id": "com.example.neutral", "label": "Test"});
    if let Some(rows) = rows {
        server["system_application_ids"] = rows;
    }
    json!({
        "schema_version": "actingcommand.applications.v1",
        "game": "neutral",
        "servers": {"test": server}
    })
}

/// A word of no system in the first row.
fn wrong_word() -> Value {
    json!([{"system": "windows", "application_id": "com.example.neutral"}])
}

/// `ios` written in two rows.
fn ios_twice() -> Value {
    json!([
        {"system": "ios", "application_id": "com.example.Neutral-Phone"},
        {"system": "ios", "application_id": "com.example.Other-Phone"}
    ])
}

/// Good rows of both systems.
fn both_systems() -> Value {
    json!([
        {"system": "android", "application_id": "com.example.neutral.android"},
        {"system": "ios", "application_id": "com.example.Neutral-Phone"}
    ])
}

/// The refusal of `package bundle` of the table `table` and a packs root that does not exist: the
/// table is read first, so a table the bundle takes is refused at the packs root.
fn bundle_refusal(table: &Value) -> LabError {
    let temp = TempDir::new().expect("temporary directory");
    let applications = temp.path().join("applications.json");
    fs::write(
        &applications,
        serde_json::to_vec_pretty(table).expect("applications JSON"),
    )
    .expect("applications table");
    match package_bundle(PackageBundleRequest {
        applications,
        packs_root: temp.path().join("no-packs"),
        out: temp.path().join("bundle"),
        source: None,
        maintenance: None,
        root_files: Default::default(),
    }) {
        Ok(response) => panic!("a bundle was written: {:?}", response.index),
        Err(error) => error,
    }
}

#[test]
fn app_sys_b1_package_bundle_takes_the_rows_and_refuses_a_wrong_word_or_a_system_twice() {
    for (case, rows) in [("no member", None), ("both systems", Some(both_systems()))] {
        let error = bundle_refusal(&table(rows));
        assert_eq!(error.code, PACKS_ROOT_INVALID, "{case}: {}", error.message);
    }

    let wrong = bundle_refusal(&table(Some(wrong_word())));
    assert_eq!(wrong.code, APPLICATIONS_INVALID, "{}", wrong.message);
    assert_eq!(
        wrong.message,
        "applications table: servers.test.system_application_ids[0].system \"windows\" is neither android nor ios"
    );
    let twice = bundle_refusal(&table(Some(ios_twice())));
    assert_eq!(twice.code, APPLICATIONS_INVALID, "{}", twice.message);
    assert_eq!(
        twice.message,
        "applications table: servers.test.system_application_ids[1].system names the system of row 0 a second time"
    );
}

/// [`check_root_applications`] of a game root under `base` that holds `bytes` as its
/// `applications.json`, or no table when `None`.
fn root_check(base: &Path, bytes: Option<Vec<u8>>) -> Result<(), LabError> {
    let root = base.join("neutral");
    fs::create_dir_all(&root).expect("the game root");
    let path = root.join("applications.json");
    match bytes {
        Some(bytes) => fs::write(&path, bytes).expect("the table"),
        None => {
            if path.exists() {
                fs::rename(&path, root.join("applications.json.aside")).expect("moved aside");
            }
        }
    }
    check_root_applications(&root, "neutral")
}

#[test]
fn app_sys_s1_standard_pack_check_refuses_a_wrong_word_or_a_system_twice_at_its_pointer() {
    let temp = TempDir::new().expect("temporary directory");
    let bytes = |table: Value| Some(serde_json::to_vec(&table).expect("the table's JSON"));

    // No table, a table without the member and one with good rows: nothing to refuse.
    root_check(temp.path(), None).expect("a root without the table");
    root_check(temp.path(), bytes(table(None))).expect("a table without the member");
    root_check(temp.path(), bytes(table(Some(both_systems())))).expect("good rows");

    for (case, rows, pointer) in [
        (
            "a word of no system",
            wrong_word(),
            "/servers/test/system_application_ids/0/system",
        ),
        (
            "ios twice",
            ios_twice(),
            "/servers/test/system_application_ids/1/system",
        ),
    ] {
        let error =
            root_check(temp.path(), bytes(table(Some(rows)))).expect_err("a refused member");
        assert_eq!(error.code, ROOT_INVALID, "{case}: {}", error.message);
        assert!(
            error.message.ends_with(&format!(
                "applications.json: standard_pack_problem=malformed json_pointer={pointer}"
            )),
            "{case}: {}",
            error.message
        );
    }

    // A table that does not read as JSON is refused at the document.
    let error = root_check(temp.path(), Some(b"{ no JSON".to_vec())).expect_err("no JSON");
    assert_eq!(error.code, ROOT_INVALID, "{}", error.message);
    assert!(
        error
            .message
            .ends_with("applications.json: standard_pack_problem=malformed json_pointer="),
        "{}",
        error.message
    );
}
