// SPDX-License-Identifier: AGPL-3.0-only

// The adb gate, S0 (since 0.12.195; `contracts/runtime-config.md`, "The `adb_gate` section"): the
// assembly hands the start the port of the adb server its adb commands use. A file without the
// section, as every file of before, has adb's own, 5037; one that names a port has it; the row says
// which and no instruction may change it; a value that is no port, and a member the section does not
// have, are refused. That the start names the port to the device layer is held by
// `tools/actinglab-architecture/tests/workspace_guards.rs`, what an adb child is then given by
// `apps/adb-guard/tests/runtime_adb.rs`.

use super::*;
use actingcommand_contract::{ConfigParameterSource, FactScalar};
use actingcommand_runtime_config::adb_gate::SERVER_PORT;
use serde_json::{Value, json};

/// An actingd configuration without instances, with this `adb_gate` section when one is given.
fn written(adb_gate: Option<Value>) -> Value {
    let mut config = json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": "state",
        "bind_host": "127.0.0.1",
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": []
    });
    if let Some(section) = adb_gate {
        config["adb_gate"] = section;
    }
    config
}

fn configuration(adb_gate: Option<Value>) -> ActingdConfigFile {
    let mut config =
        serde_json::from_value::<ActingdConfigFile>(written(adb_gate)).expect("typed config");
    config.source_root = PathBuf::from("fixture-root");
    config
}

#[test]
fn the_start_takes_the_adb_server_port_of_its_configuration() {
    const UNNAMED: ConfigParameterSource = ConfigParameterSource::Default;
    const NAMED: ConfigParameterSource = ConfigParameterSource::Explicit;
    for (section, port, source) in [
        (None, 5037_u16, UNNAMED),
        (Some(json!({})), 5037, UNNAMED),
        (Some(json!({"server_port": 5037})), 5037, NAMED),
        (Some(json!({"server_port": 25_037})), 25_037, NAMED),
    ] {
        let assembly = configuration(section.clone())
            .assemble()
            .unwrap_or_else(|code| panic!("{section:?} is taken: {code:?}"));
        assert_eq!(assembly.adb_gate.server_port, port, "{section:?}");
        let row = assembly
            .manifest
            .parameters
            .iter()
            .find(|parameter| parameter.key == SERVER_PORT)
            .expect("the manifest reports the port");
        assert_eq!(row.value, FactScalar::Integer(i64::from(port)));
        assert_eq!(row.source, source, "{section:?}");
        assert!(!row.settable, "what is connected to a server stays on it");
    }

    for (value, problem) in [
        (json!(0), "out_of_range"),
        (json!(65_536), "out_of_range"),
        (json!("5037"), "wrong_type"),
        (json!(5037.5), "wrong_type"),
    ] {
        let Err((code, outcome)) =
            configuration(Some(json!({"server_port": value.clone()}))).assemble_or_refusal()
        else {
            panic!("{value} is refused");
        };
        assert_eq!(
            code,
            actingcommand_runtime_config::ConfigCode::ConfigValueInvalid.code(),
            "{value}"
        );
        assert_eq!(outcome.value("config_key"), Some(&json!(SERVER_PORT)));
        assert_eq!(
            outcome.value("config_value_problem"),
            Some(&json!(problem)),
            "{value}"
        );
    }

    assert!(
        serde_json::from_value::<ActingdConfigFile>(written(Some(json!({"another": 1})))).is_err()
    );
}
