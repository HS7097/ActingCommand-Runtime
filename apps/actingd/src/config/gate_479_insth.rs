// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #479 INST-H (contracts/device-binding.md, "The private binding file";
// contracts/actingd-check-config.md; the coordinator's ruling 2 and 3 on the work order
// rd-1123/brief-479-inst-handset.md): check-config's `--device-bindings <file>` and what a start
// makes of a configuration and a private file the Lab's two swaps leave half done.
// - `insth_c1_check_config_reads_the_named_binding_file_in_place_of_the_private_file`: without the
//   option an unbound iOS handset is `device_binding_missing` and a broken private file
//   `device_binding_file_invalid` naming it, as before; with it the named file binds the handset
//   and check-config passes, the state root's private file unread (a broken one too) and nothing
//   written; a named file that is not there is `device_binding_file_invalid` `unreadable` naming
//   it; the option twice is `check_config_option_invalid`.
// - `insth_c2_a_swap_stopped_between_the_two_files_leaves_a_handset_that_starts_unbound`: the
//   state each direction's order leaves when the operation stops between its two swaps (the
//   configuration new and the private file old when a handset is added or made one; the private
//   file new and the configuration old when one is made an emulator again) assembles as a start
//   assembles it: the handset registered unbound beside the other bound handset, nothing refused.
// The ids, aliases, paths and keys are made up.

use super::device_binding::write_private_file_for_test;
use super::*;
use actingcommand_contract::{DeviceBindingProblem, IdentifierIssuer};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use tempfile::TempDir;

const ADDED: &str = "neutral.insth-added";
const KEPT: &str = "neutral.insth-kept";
/// The two phones' keys, made under the installation's own secret.
const KEYS: [&str; 2] = [
    "sha256:4791000000000000000000000000000000000000000000000000000000000001",
    "sha256:4791000000000000000000000000000000000000000000000000000000000002",
];
const BOUND_AT_UNIX_MS: u64 = 1_700_000_000_479;
const SCHEMA_V2: &str = "actingcommand.device-bindings.v2";

fn instance_id() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// An iOS handset's entry, as the Lab's `instance add --handset ios` writes one.
fn ios_entry(alias: &str) -> Value {
    json!({
        "alias": alias,
        "instance_id": instance_id(),
        "application_id": format!("{alias}.application"),
        "device": {"kind": "handset", "system": "ios"}
    })
}

/// The iOS row binding `alias` to the phone `phone` (0 or 1).
fn ios_row(alias: &str, phone: usize) -> Value {
    json!({
        "alias": alias,
        "system": "ios",
        "device_key": KEYS[phone],
        "bound_at_unix_ms": BOUND_AT_UNIX_MS,
        "bound_via": "cli"
    })
}

fn bindings_file(rows: Vec<Value>) -> Vec<u8> {
    serde_json::to_vec(&json!({"schema": SCHEMA_V2, "bindings": rows})).expect("the binding file")
}

fn config(state_root: &Path, instances: Vec<Value>) -> Value {
    json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": state_root,
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": instances
    })
}

/// check-config of the configuration at `path`, with `--device-bindings <file>` when given: its
/// outcome, a refusal's or the pass's.
fn check(path: &Path, bindings: &[&Path]) -> Outcome {
    let mut arguments = vec![
        OsString::from("check-config"),
        OsString::from("--config"),
        path.as_os_str().to_owned(),
    ];
    for file in bindings {
        arguments.push(OsString::from("--device-bindings"));
        arguments.push(file.as_os_str().to_owned());
    }
    match crate::check_config::run(arguments) {
        Ok(reported) => reported.outcome,
        Err(error) => error.outcome(),
    }
}

/// The names in `folder`, none when it is not there.
fn names(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names = entries
        .map(|entry| {
            entry
                .expect("a folder entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[test]
fn insth_c1_check_config_reads_the_named_binding_file_in_place_of_the_private_file() {
    let temp = TempDir::new().expect("tempdir");
    let state_root = temp.path().join("state");
    fs::create_dir_all(&state_root).expect("the state root");
    let path = temp.path().join("candidate.json");
    fs::write(
        &path,
        serde_json::to_vec(&config(&state_root, vec![ios_entry(ADDED)])).expect("the JSON"),
    )
    .expect("the candidate");
    let named = temp.path().join("candidate-bindings.json");
    fs::write(&named, bindings_file(vec![ios_row(ADDED, 0)])).expect("the named file");

    // Without the option: the state root's private file, which binds nothing.
    let refused = check(&path, &[]);
    assert_eq!(
        refused.code().as_str(),
        "device_binding_missing",
        "{refused}"
    );
    assert_eq!(refused.value("alias"), Some(&json!(ADDED)), "{refused}");

    // With it: the named file binds the handset; nothing is written below the state root.
    let passed = check(&path, &[named.as_path()]);
    assert_eq!(passed.code().as_str(), "check_config_passed", "{passed}");
    assert!(names(&state_root).is_empty(), "{:?}", names(&state_root));

    // A broken private file: refused without the option, naming it; not read with it.
    write_private_file_for_test(&state_root, b"{not json");
    let refused = check(&path, &[]);
    assert_eq!(
        refused.code().as_str(),
        "device_binding_file_invalid",
        "{refused}"
    );
    assert_eq!(
        refused.value("device_binding_problem"),
        Some(&json!(DeviceBindingProblem::Malformed.as_str())),
        "{refused}"
    );
    assert_ne!(
        refused.value("path"),
        Some(&json!(named.to_string_lossy())),
        "{refused}"
    );
    let passed = check(&path, &[named.as_path()]);
    assert_eq!(passed.code().as_str(), "check_config_passed", "{passed}");

    // A named file that is not there binds nothing: it cannot be read.
    let missing = temp.path().join("no-such-bindings.json");
    let refused = check(&path, &[missing.as_path()]);
    assert_eq!(
        refused.code().as_str(),
        "device_binding_file_invalid",
        "{refused}"
    );
    assert_eq!(
        refused.value("device_binding_problem"),
        Some(&json!(DeviceBindingProblem::Unreadable.as_str())),
        "{refused}"
    );
    assert_eq!(
        refused.value("path"),
        Some(&json!(missing.to_string_lossy())),
        "{refused}"
    );

    // The option twice.
    let refused = check(&path, &[named.as_path(), named.as_path()]);
    assert_eq!(
        refused.code().as_str(),
        "check_config_option_invalid",
        "{refused}"
    );
}

#[test]
fn insth_c2_a_swap_stopped_between_the_two_files_leaves_a_handset_that_starts_unbound() {
    // Added, or made a handset: the configuration swapped in, the private file not yet (it binds
    // only the other handset). Made an emulator again: the private file swapped in (the handset's
    // row gone), the configuration not yet (it still names the handset). Both are one state: a
    // handset of the configuration the private file does not bind.
    for case in [
        "added, configuration first",
        "made an emulator, bindings first",
    ] {
        let root = TempDir::new().expect("tempdir");
        write_private_file_for_test(root.path(), &bindings_file(vec![ios_row(KEPT, 1)]));
        let file: ActingdConfigFile =
            serde_json::from_value(config(root.path(), vec![ios_entry(KEPT), ios_entry(ADDED)]))
                .expect("typed config");
        let assembly = file
            .assemble()
            .unwrap_or_else(|code| panic!("{case}: a start assembles it: {code:?}"));
        assert_eq!(assembly.unbound_handsets, vec![ADDED.to_owned()], "{case}");
        assert!(assembly.unused_device_bindings.is_empty(), "{case}");
        assert!(assembly.mismatched_handsets.is_empty(), "{case}");
    }
}
