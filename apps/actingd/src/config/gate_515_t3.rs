// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 T3 (contracts/device-binding.md, "The application commands of an Android handset";
// contracts/device-group.md, "The configuration form"; `actingd-config` revision 53): an Android
// handset's entry takes `android_user_id` (the Android user its package is installed for, `0` when
// it names none) and `launch_component` (`<package>/<activity>`):
// - t3_config_members: an Android handset that names both assembles and its registration carries
//   them; a launch component of another form (a `$` in it too) is `instance_config_invalid`.
// - t3_config_kinds: an emulator or an iOS handset that names either is refused by the existing
//   rule for a device member its kind does not have (`device_config_invalid`,
//   `android_handset_member`), and a fixture as for every device member.
// - t3_config_group: in one device group, two members of one package under two Android users are
//   two applications and assemble; under one user (named or not) they are `application_shared`.
// The ids, aliases, serials, packages and paths are made up.

use super::device_binding::write_private_file_for_test;
use super::*;
use crate::codes::{DeviceConfigProblem, DeviceGroupProblem};
use actingcommand_contract::IdentifierIssuer;
use serde_json::{Value, json};
use tempfile::TempDir;

const OWNER: &str = "neutral.t3-owner";
const CLONE: &str = "neutral.t3-clone";
const PACKAGE: &str = "com.example.app";
const GROUP: &str = "device.t3";
/// The one Android device, distinct from the other actingd tests' serials so that the process-wide
/// label of each stays its own.
const SERIAL: &str = "TESTSERIAL5153";
const BOUND_AT_UNIX_MS: u64 = 1_700_000_005_153;

fn instance_id() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// An Android handset's entry of `PACKAGE`, as a member of a group of several is written when
/// `group` is given (a startup package and `idle.action` `none`).
fn android_entry(root: &Path, alias: &str, group: Option<&str>) -> Value {
    let mut entry = json!({
        "alias": alias,
        "instance_id": instance_id(),
        "application_id": PACKAGE,
        "adb_path": "neutral-adb",
        "touch_backend": "adb_shell_input",
        "capture_backend": "adb",
        "device": {"kind": "handset"},
        "startup_package": {"package": root.join(format!("{alias}-startup.zip"))},
        "idle": {"action": "none"},
    });
    if let Some(group) = group {
        entry["device_group"] = json!(group);
    }
    entry
}

/// An emulator's entry of `PACKAGE`, addressed by its port.
fn emulator_entry() -> Value {
    json!({
        "alias": "neutral.t3-emulator",
        "instance_id": instance_id(),
        "application_id": PACKAGE,
        "adb_path": "neutral-adb",
        "port": 16515,
        "touch_backend": "adb_shell_input",
        "capture_backend": "adb"
    })
}

/// An iOS handset's entry of `PACKAGE`: no backend.
fn ios_entry() -> Value {
    json!({
        "alias": "neutral.t3-iphone",
        "instance_id": instance_id(),
        "application_id": PACKAGE,
        "device": {"kind": "handset", "system": "ios"}
    })
}

/// The private binding file of `root` binding every alias of `aliases` to the one device.
fn bind(root: &Path, aliases: &[&str]) {
    let rows = aliases
        .iter()
        .map(|alias| {
            json!({
                "alias": alias,
                "serial": SERIAL,
                "bound_at_unix_ms": BOUND_AT_UNIX_MS,
                "bound_via": "cli"
            })
        })
        .collect::<Vec<_>>();
    write_private_file_for_test(
        root,
        &serde_json::to_vec(&json!({
            "schema": "actingcommand.device-bindings.v1",
            "bindings": rows
        }))
        .expect("the file"),
    );
}

fn config(root: &Path, instances: Vec<Value>) -> ActingdConfigFile {
    serde_json::from_value(json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": root,
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": instances
    }))
    .expect("typed config")
}

// An Android handset that names `android_user_id` and `launch_component` assembles, and its
// registration carries the user (one that names neither carries `0`); a launch component that is
// not `<package>/<activity>` of the entry's own package, or has a `$` the phone's shell would
// expand, is `instance_config_invalid`.
#[test]
fn t3_config_an_android_handset_takes_its_user_and_launch_component() {
    let root = TempDir::new().expect("tempdir");
    bind(root.path(), &[OWNER, CLONE]);
    let mut clone = android_entry(root.path(), CLONE, Some(GROUP));
    clone["android_user_id"] = json!(999);
    clone["launch_component"] = json!("com.example.app/.MainActivity");
    let owner = android_entry(root.path(), OWNER, Some(GROUP));
    let assembly = config(root.path(), vec![owner, clone])
        .assemble()
        .unwrap_or_else(|code| panic!("assembles: {code:?}"));
    let registry = assembly
        .provider
        .into_registry()
        .expect("configured registry");
    assert_eq!(registry.assigned_android_user(OWNER), Some(0));
    assert_eq!(registry.assigned_android_user(CLONE), Some(999));

    for component in [
        "com.example.other/.MainActivity",
        "com.example.app",
        "com.example.app/.Main;reboot",
        "com.example.app/.Main$Inner",
    ] {
        let root = TempDir::new().expect("tempdir");
        bind(root.path(), &[CLONE]);
        let mut entry = android_entry(root.path(), CLONE, None);
        entry["launch_component"] = json!(component);
        assert_eq!(
            config(root.path(), vec![entry])
                .assemble()
                .err()
                .map(Code::as_str),
            Some(ActingdCode::InstanceConfigInvalid.as_str()),
            "{component}"
        );
    }
}

// An emulator or an iOS handset that names `android_user_id` or `launch_component` is refused by
// the existing rule for a device member its kind does not have: `device_config_invalid` with
// `android_handset_member`. A fixture names no device member at all.
#[test]
fn t3_config_an_emulator_or_an_ios_handset_names_neither_member() {
    for (member, value) in [
        ("android_user_id", json!(0)),
        ("android_user_id", json!(999)),
        ("launch_component", json!("com.example.app/.MainActivity")),
    ] {
        for mut entry in [emulator_entry(), ios_entry()] {
            entry[member] = value.clone();
            let alias = entry["alias"].clone();
            let root = TempDir::new().expect("tempdir");
            let config = config(root.path(), vec![entry]);
            let refused = config.device_refusal().expect("a device refusal");
            assert_eq!(
                Value::Object(refused.outcome().values().clone()),
                json!({
                    "alias": alias,
                    "device_config_problem": DeviceConfigProblem::AndroidHandsetMember.as_str(),
                }),
                "{alias} {member}"
            );
            assert_eq!(
                config.assemble().err().map(Code::as_str),
                Some(ActingdCode::DeviceConfigInvalid.as_str()),
                "{alias} {member}"
            );
        }
        let root = TempDir::new().expect("tempdir");
        let mut fixture = json!({
            "alias": "neutral.t3-fixture",
            "instance_id": instance_id(),
            "fixture_backend": {"frames": [{"width": 1, "height": 1, "rgb": [0, 0, 0]}], "max_inputs": 1}
        });
        fixture[member] = value;
        assert_eq!(
            config(root.path(), vec![fixture])
                .assemble()
                .err()
                .map(Code::as_str),
            Some(ActingdCode::FixtureDeviceFieldsForbidden.as_str()),
            "fixture {member}"
        );
    }
}

// In one device group on one Android device, two members of one package are two applications
// under two Android users (the owner's `0`, named or not, and a clone's `999`) and assemble as one
// group of several; under one user they are `application_shared` on `application_id`.
#[test]
fn t3_config_one_package_under_two_users_is_two_members_and_under_one_is_shared() {
    for owner_user in [None, Some(0)] {
        let root = TempDir::new().expect("tempdir");
        bind(root.path(), &[OWNER, CLONE]);
        let mut owner = android_entry(root.path(), OWNER, Some(GROUP));
        if let Some(user) = owner_user {
            owner["android_user_id"] = json!(user);
        }
        let mut clone = android_entry(root.path(), CLONE, Some(GROUP));
        clone["android_user_id"] = json!(999);
        let assembly = config(root.path(), vec![owner, clone])
            .assemble()
            .unwrap_or_else(|code| panic!("{owner_user:?}: assembles: {code:?}"));
        assert_eq!(
            assembly.device_groups.several(),
            vec![vec![CLONE.to_owned(), OWNER.to_owned()]],
            "{owner_user:?}"
        );
    }

    for (owner_user, clone_user) in [(None, Some(0)), (Some(999), Some(999)), (None, None)] {
        let case = format!("{owner_user:?} beside {clone_user:?}");
        let root = TempDir::new().expect("tempdir");
        bind(root.path(), &[OWNER, CLONE]);
        let mut owner = android_entry(root.path(), OWNER, Some(GROUP));
        if let Some(user) = owner_user {
            owner["android_user_id"] = json!(user);
        }
        let mut clone = android_entry(root.path(), CLONE, Some(GROUP));
        if let Some(user) = clone_user {
            clone["android_user_id"] = json!(user);
        }
        let Err((code, outcome)) = config(root.path(), vec![owner, clone]).assemble_or_refusal()
        else {
            panic!("{case}: one package under one user is refused");
        };
        assert_eq!(
            code,
            ActingdCode::DeviceGroupConfigInvalid.code(),
            "{case}: {outcome:?}"
        );
        assert_eq!(
            outcome.values(),
            json!({
                "aliases": [CLONE, OWNER],
                "config_key": "application_id",
                "device_group_problem": DeviceGroupProblem::ApplicationShared.as_str(),
            })
            .as_object()
            .expect("values"),
            "{case}: {outcome:?}"
        );
    }
}
