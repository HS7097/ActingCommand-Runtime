// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 ACIPB-WIRE (`actingd-config` revision 55; contracts/device-binding.md, "The ACIPB
// backends"): `acipb` is a value of an instance's `touch_backend` and `capture_backend`, an
// Android handset's alone. A bound Android handset naming it for either or both assembles and its
// registration carries it; an emulator naming it for either is refused for its kind
// (`device_config_invalid`, `backend_kind_unsupported`), whether its entry names no `device` or
// `kind` `emulator`; an iOS handset names no backend, `acipb` included. The ids, aliases and serial
// are made up.

use super::device_binding::write_private_file_for_test;
use super::*;
use crate::codes::DeviceConfigProblem;
use actingcommand_contract::IdentifierIssuer;
use serde_json::{Value, json};
use tempfile::TempDir;

const PHONE: &str = "neutral.phone";
const EMULATOR: &str = "neutral.emulator";
const IPHONE: &str = "neutral.iphone";
const SERIAL: &str = "TESTSERIAL5150";

fn instance_id() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

fn config(state_root: &Path, instances: Vec<Value>) -> ActingdConfigFile {
    serde_json::from_value(json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": state_root,
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": instances
    }))
    .expect("typed config")
}

/// An Android handset's entry naming these backends.
fn android_entry(id: InstanceId, touch: &str, capture: &str) -> Value {
    json!({
        "alias": PHONE,
        "instance_id": id,
        "application_id": "neutral.application",
        "adb_path": "neutral-adb",
        "touch_backend": touch,
        "capture_backend": capture,
        "device": {"kind": "handset", "transport": "usb"}
    })
}

/// An emulator's entry naming these backends, with `device` when given.
fn emulator_entry(id: InstanceId, touch: &str, capture: &str, device: Option<Value>) -> Value {
    let mut entry = json!({
        "alias": EMULATOR,
        "instance_id": id,
        "application_id": "neutral.application",
        "adb_path": "neutral-adb",
        "port": 16515,
        "touch_backend": touch,
        "capture_backend": capture
    });
    if let Some(device) = device {
        entry["device"] = device;
    }
    entry
}

#[test]
fn acipb_wire_config_an_android_handset_takes_acipb_and_an_emulator_or_an_ios_handset_does_not() {
    // A bound Android handset: both backends `acipb`, or either beside another backend a
    // handset has (no pairing rule between the two).
    for (touch, capture) in [
        ("acipb", "acipb"),
        ("acipb", "adb"),
        ("adb_shell_input", "acipb"),
    ] {
        let root = TempDir::new().expect("tempdir");
        write_private_file_for_test(
            root.path(),
            &serde_json::to_vec(&json!({
                "schema": "actingcommand.device-bindings.v1",
                "bindings": [{
                    "alias": PHONE,
                    "serial": SERIAL,
                    "bound_at_unix_ms": 1_700_000_000_515_u64,
                    "bound_via": "cli"
                }]
            }))
            .expect("the file"),
        );
        let assembly = config(
            root.path(),
            vec![android_entry(instance_id(), touch, capture)],
        )
        .assemble()
        .unwrap_or_else(|code| panic!("{touch} and {capture} on a handset: {code:?}"));
        assert!(
            assembly.unbound_handsets.is_empty(),
            "{touch} and {capture}"
        );
        let registry = assembly
            .provider
            .into_registry()
            .expect("configured registry");
        let configuration = registry
            .resolve(PHONE)
            .expect("the registered handset")
            .configuration()
            .cloned()
            .expect("its configuration");
        assert_eq!(configuration.input_backend, touch);
        assert_eq!(configuration.capture_backend, capture);
    }

    // An emulator naming `acipb` for either backend, with no `device` or `kind` `emulator`.
    for device in [None, Some(json!({"kind": "emulator"}))] {
        for (touch, capture) in [("acipb", "adb"), ("adb_shell_input", "acipb")] {
            let root = TempDir::new().expect("tempdir");
            let config = config(
                root.path(),
                vec![emulator_entry(
                    instance_id(),
                    touch,
                    capture,
                    device.clone(),
                )],
            );
            let refused = config.device_refusal().expect("a device refusal");
            assert_eq!(
                Value::Object(refused.outcome().values().clone()),
                json!({
                    "alias": EMULATOR,
                    "device_config_problem": DeviceConfigProblem::BackendKindUnsupported.as_str()
                }),
                "{touch} and {capture} on an emulator, device {device:?}"
            );
            assert_eq!(
                config.assemble().err().map(Code::as_str),
                Some(ActingdCode::DeviceConfigInvalid.as_str()),
                "{touch} and {capture} on an emulator, device {device:?}"
            );
        }
    }

    // An iOS handset names no backend, `acipb` as any other.
    for member in ["touch_backend", "capture_backend"] {
        let root = TempDir::new().expect("tempdir");
        let mut entry = json!({
            "alias": IPHONE,
            "instance_id": instance_id(),
            "application_id": "neutral.application",
            "device": {"kind": "handset", "system": "ios"}
        });
        entry[member] = json!("acipb");
        let config = config(root.path(), vec![entry]);
        let refused = config.device_refusal().expect("a device refusal");
        assert_eq!(
            Value::Object(refused.outcome().values().clone()),
            json!({
                "alias": IPHONE,
                "device_config_problem": DeviceConfigProblem::BackendKindUnsupported.as_str()
            }),
            "an iOS handset's {member}"
        );
    }
}
