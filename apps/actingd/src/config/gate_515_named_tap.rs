// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 NAMED-TAP's configuration section `named_tap` (`actingd-config` 56) is removed at
// `actingd-config` 64 (0.12.185; the coordinator's rulings of 12-25 on the foreground gate;
// contracts/component-interfaces.md, the `actingd-config` row of revision 64).
// - gone_a1: a configuration that still names the section, empty, with its list empty or with a
//   package it once took, is refused `config_decode_failed` when it is loaded, by a start and by
//   check-config alike; the same configuration without it loads, and the key table has no row for
//   the key.
// The package is made up.

use super::*;
use serde_json::json;
use tempfile::TempDir;

#[test]
fn named_tap_gone_a1_a_configuration_naming_the_section_is_config_decode_failed() {
    let root = TempDir::new().expect("tempdir");
    let path = root.path().join("actingd.config.json");
    let base = json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": "state",
        "bind_host": "127.0.0.1",
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": []
    });
    fs::write(
        &path,
        serde_json::to_vec(&base).expect("configuration JSON"),
    )
    .expect("write the configuration");
    assert!(
        load(&path).is_ok(),
        "the configuration without named_tap loads"
    );
    for section in [
        json!({}),
        json!({"allowed_application_ids": []}),
        json!({"allowed_application_ids": ["com.example.dialog"]}),
    ] {
        let mut named = base.clone();
        named["named_tap"] = section.clone();
        fs::write(
            &path,
            serde_json::to_vec(&named).expect("configuration JSON"),
        )
        .expect("write the configuration");
        assert_eq!(
            load(&path).err(),
            Some(SharedCode::ConfigDecodeFailed.code()),
            "named_tap {section}"
        );
    }
    assert!(
        actingcommand_runtime_config::find_row("named_tap.allowed_application_ids").is_none(),
        "the key has no key table row"
    );
}
