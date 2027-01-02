// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #285, what the ledger holds go by (since 0.12.206; `contracts/runtime-config.md`, "The
// `storage` section"; `contracts/ledger-store.md`, "Ledger holds"; `actingd-config` revision 85): the two
// keys `storage.ledger_holds.*`, whose defaults in the shipped defaults file are the numbers the host had
// as constants. A file that does not name them, or the section, has the defaults; each is settable, keeps
// its bounds in the file and in an instruction, and leaves the other and the rest of the section alone.

use super::*;
use crate::storage::{LEDGER_HOLDS_MAX_HOLDS, LEDGER_HOLDS_WIDEN_RECORDS};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, FactScalar, MAX_LEDGER_HOLDS,
    RuntimeConfigManifest,
};
use serde_json::{Value, json};

const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};

const DEFAULTS: StorageLedgerHolds = StorageLedgerHolds {
    widen_records: 4_096,
    max_holds: 256,
};

/// Each key, its member of `ledger_holds`, its bounds and its default.
const KEYS: [(&str, &str, i64, i64, i64); 2] = [
    (
        LEDGER_HOLDS_WIDEN_RECORDS,
        "widen_records",
        0,
        1_000_000,
        4_096,
    ),
    (LEDGER_HOLDS_MAX_HOLDS, "max_holds", 1, 256, 256),
];

fn context() -> CheckContext {
    CheckContext::new(5_000, DEVICE)
}

/// The rows a start renders from `file`, over the shipped defaults.
fn render(file: Value) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &[], &defaults, &file, &|_| None)?;
    annotate_settable(&mut parameters)?;
    Ok(parameters)
}

fn from_file(file: Value) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: render(file).expect("every key resolves"),
    })
    .expect("every key is in the key table")
}

fn set(
    config: &EffectiveConfig,
    key: &str,
    value: Value,
) -> Result<AppliedSettings, ConfigFailure> {
    config.apply(
        &[ConfigSettingChange {
            key: key.to_owned(),
            value: Some(value),
        }],
        &InstructionStamp {
            set_unix_ms: 1,
            set_in_owner_epoch: "epoch".to_owned(),
            request_id: "request".to_owned(),
            channel: None,
        },
        &context(),
    )
}

#[track_caller]
fn assert_refused(refused: &ConfigFailure, key: &str, problem: ConfigValueProblem) {
    assert_eq!(refused.failure_code(), ConfigCode::ConfigValueInvalid);
    assert_eq!(refused.config_key(), key);
    assert_eq!(refused.problem(), Some(problem));
}

#[test]
fn r6_config_a_a_file_that_does_not_name_them_has_the_defaults_and_each_is_settable() {
    let whole_section = json!({"storage": {"days_left_warn": 0}});
    for file in [json!({}), whole_section] {
        let parameters = render(file.clone()).expect("the defaults resolve");
        for (key, _, _, _, default) in KEYS {
            let parameter = parameters
                .iter()
                .find(|parameter| parameter.key == key)
                .unwrap_or_else(|| panic!("no parameter {key}"));
            assert_eq!(parameter.value, FactScalar::Integer(default), "{key}");
            assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
            assert!(parameter.settable, "{key}");
        }
        let config = from_file(file);
        config.check(&context()).expect("the defaults pass");
        assert_eq!(config.storage_ledger_holds(), Ok(DEFAULTS));
    }

    // One member named, in the file or by an instruction: the other stays the default's, and so does
    // the rest of the section.
    let config = from_file(json!({"storage": {"ledger_holds": {"max_holds": 12}}}));
    config.check(&context()).expect("twelve holds");
    let twelve = StorageLedgerHolds {
        max_holds: 12,
        ..DEFAULTS
    };
    assert_eq!(config.storage_ledger_holds(), Ok(twelve));
    assert_eq!(config.storage(), from_file(json!({})).storage());
    let changed = set(&config, LEDGER_HOLDS_WIDEN_RECORDS, json!(0)).expect("no record wider");
    assert!(changed.sections.contains("storage"));
    assert_eq!(
        changed.config.storage_ledger_holds(),
        Ok(StorageLedgerHolds {
            widen_records: 0,
            ..twelve
        })
    );
}

#[test]
fn r6_config_b_each_key_keeps_its_bounds_in_the_file_and_when_set() {
    // No more holds than the fact that has them carries rows.
    assert_eq!(MAX_LEDGER_HOLDS, 256);
    let config = from_file(json!({}));
    for (key, member, low, high, _) in KEYS {
        let written = |value: Value| json!({"storage": {"ledger_holds": {member: value}}});
        for value in [low, high] {
            from_file(written(json!(value)))
                .check(&context())
                .unwrap_or_else(|refused| panic!("{key} {value}: {refused:?}"));
            set(&config, key, json!(value))
                .unwrap_or_else(|refused| panic!("{key} {value}: {refused:?}"));
        }
        for value in [low - 1, high + 1] {
            let of_the_file = render(written(json!(value))).expect_err("past a bound");
            let of_an_instruction = set(&config, key, json!(value)).expect_err("past a bound");
            for refused in [of_the_file, of_an_instruction] {
                assert_refused(&refused, key, ConfigValueProblem::OutOfRange);
            }
        }
        let refused = render(written(json!("7"))).expect_err("a text");
        assert_refused(&refused, key, ConfigValueProblem::WrongType);
    }
}
