// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S6 (since 0.12.190; contracts/live-view.md, "The managed stream";
// contracts/actingd-check-config.md, what the check noted): check-config of a configuration whose
// `live_view.display_stream.instances` names an alias no entry has, an emulator, a simulation and
// a handset passes, and notes `config_live_view_stream_instance_unusable`, a warning, for each of
// the three that never get a stream, in the list's order, with why; the emulator is noted by
// nothing, and neither is a configuration that does not name the list. The ids, aliases, paths and
// keys are made up.

use super::device_binding::write_private_file_for_test;
use super::*;
use actingcommand_contract::IdentifierIssuer;
use actingcommand_contract::outcome::Category;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use tempfile::TempDir;

const EMULATOR: &str = "neutral.emulator";
const FIXTURE: &str = "neutral.fixture";
const PHONE: &str = "neutral.phone";
/// An alias no entry of the configuration has.
const GONE: &str = "neutral.gone";
/// The phone's key the private file holds, made under the installation's own secret.
const KEY: &str = "sha256:4790f2000000000000000000000000000000000000000000000000000000f2a1";

fn instance_id() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// check-config of a configuration of `EMULATOR`, `FIXTURE` and `PHONE` with the top-level members
/// `extra`, which must pass: its notes of an entry that does nothing, as their values.
fn unusable(extra: Value) -> Vec<Value> {
    let root = TempDir::new().expect("tempdir");
    write_private_file_for_test(
        root.path(),
        &serde_json::to_vec(&json!({
            "schema": "actingcommand.device-bindings.v2",
            "bindings": [{
                "alias": PHONE,
                "system": "ios",
                "device_key": KEY,
                "bound_at_unix_ms": 1_700_000_000_479_u64,
                "bound_via": "cli"
            }]
        }))
        .expect("the private file"),
    );
    let mut config = json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": root.path(),
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": [
            {
                "alias": EMULATOR,
                "instance_id": instance_id(),
                "application_id": "neutral.application",
                "adb_path": root.path().join("missing-adb.exe"),
                "connect": false, "host": "127.0.0.1", "port": 16384,
                "touch_backend": "adb_shell_input",
                "capture_backend": "adb"
            },
            {
                "alias": FIXTURE,
                "instance_id": instance_id(),
                "fixture_backend": {
                    "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}],
                    "max_inputs": 1
                }
            },
            {
                "alias": PHONE,
                "instance_id": instance_id(),
                "application_id": "neutral.application",
                "device": {"kind": "handset", "system": "ios"}
            }
        ]
    });
    for (member, value) in extra.as_object().expect("the top-level members") {
        config[member.as_str()] = value.clone();
    }
    let path = root.path().join("actingd.json");
    fs::write(
        &path,
        serde_json::to_vec(&config).expect("the configuration JSON"),
    )
    .expect("write the configuration");
    let reported = crate::check_config::run(vec![
        OsString::from("check-config"),
        OsString::from("--config"),
        path.into_os_string(),
    ])
    .unwrap_or_else(|error| panic!("check-config passes: {}", error.outcome()));
    assert_eq!(
        reported.outcome.category().exit_code(),
        0,
        "{}",
        reported.outcome
    );
    reported
        .outcome
        .causes()
        .iter()
        .filter(|link| link.relation().as_str() == "note")
        .map(|link| link.outcome())
        .filter(|note| note.code().as_str() == "config_live_view_stream_instance_unusable")
        .map(|note| {
            assert_eq!(note.category(), Category::Warning);
            Value::Object(note.values().clone())
        })
        .collect()
}

#[test]
fn live_view_s6_check_config_notes_each_list_entry_that_never_gets_a_stream_and_passes() {
    let note = |alias: &str, problem: &str| {
        json!({
            "config_key": "live_view.display_stream.instances",
            "alias": alias,
            "config_value_problem": problem,
        })
    };
    let named = unusable(json!({
        "live_view": {"display_stream": {"instances": [GONE, EMULATOR, FIXTURE, PHONE]}}
    }));
    assert_eq!(
        named,
        [
            note(GONE, "instance_unknown"),
            note(FIXTURE, "emulator_required"),
            note(PHONE, "emulator_required"),
        ]
    );
    let none: Vec<Value> = Vec::new();
    assert_eq!(unusable(json!({})), none);
}
