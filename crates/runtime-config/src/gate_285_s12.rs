// SPDX-License-Identifier: AGPL-3.0-only

// #285 S12 (`contracts/runtime-config.md`, "The `storage` section"; `actingd-config` revision 82): how
// often the Runtime reads how much it stores and the two lines it warns at are four keys of the
// `storage` section. A file that does not name the section has the defaults file's values (source
// `default`, settable): half an hour, 32 GiB, 30 days, a day; a file that names one member keeps the
// other three defaults. Either line may be 0, which is off. A value outside its range is
// `config_value_invalid` (`out_of_range`) in the file and in an instruction, and an instruction sets
// each key over the file. A wake rule may name the kind `storage_low`, alone or beside another.

use super::*;
use crate::agent_wake::{KIND_STORAGE_LOW, RULES};
use crate::storage::{DAYS_LEFT_WARN, FREE_WARN_BYTES, SAMPLE_INTERVAL_MS, WARN_REPEAT_MS};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, FactScalar, RuntimeConfigManifest,
};
use serde_json::{Value, json};

const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};

const DEFAULTS: StorageConfig = StorageConfig {
    sample_interval_ms: 1_800_000,
    free_warn_bytes: 34_359_738_368,
    days_left_warn: 30,
    warn_repeat_ms: 86_400_000,
};

fn context() -> CheckContext {
    CheckContext::new(5_000, DEVICE)
}

// The rows a start renders from `file`, over the shipped defaults.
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

#[test]
fn s12_c1_a_file_without_the_section_has_the_defaults_and_each_key_is_bounded_and_settable() {
    let parameters = render(json!({})).expect("the defaults resolve");
    for (key, value) in [
        (SAMPLE_INTERVAL_MS, FactScalar::DurationMs(1_800_000)),
        (FREE_WARN_BYTES, FactScalar::Integer(34_359_738_368)),
        (DAYS_LEFT_WARN, FactScalar::Integer(30)),
        (WARN_REPEAT_MS, FactScalar::DurationMs(86_400_000)),
    ] {
        let parameter = parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("no parameter {key}"));
        assert_eq!(parameter.value, value, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
        assert!(parameter.settable, "{key}");
    }
    let old_file = from_file(json!({}));
    old_file.check(&context()).expect("the defaults pass");
    assert_eq!(old_file.storage(), Ok(DEFAULTS));

    // One member named: the other three stay the defaults'.
    let off = from_file(json!({"storage": {"days_left_warn": 0}}));
    off.check(&context()).expect("a line may be off");
    assert_eq!(
        off.storage(),
        Ok(StorageConfig {
            days_left_warn: 0,
            ..DEFAULTS
        })
    );

    for (key, member, refused) in [
        (SAMPLE_INTERVAL_MS, "sample_interval_ms", json!(59_999)),
        (FREE_WARN_BYTES, "free_warn_bytes", json!(-1)),
        (DAYS_LEFT_WARN, "days_left_warn", json!(3_651)),
        (WARN_REPEAT_MS, "warn_repeat_ms", json!(3_599_999)),
    ] {
        let of_the_file =
            render(json!({"storage": {member: refused.clone()}})).expect_err("out of its range");
        let of_an_instruction = set(&old_file, key, refused).expect_err("out of its range");
        for failure in [of_the_file, of_an_instruction] {
            assert_eq!(failure.failure_code(), ConfigCode::ConfigValueInvalid);
            assert_eq!(failure.config_key(), key);
            assert_eq!(failure.problem(), Some(ConfigValueProblem::OutOfRange));
        }
    }

    let changed = set(&old_file, FREE_WARN_BYTES, json!(1_048_576)).expect("a line is settable");
    assert_eq!(
        changed.config.storage(),
        Ok(StorageConfig {
            free_warn_bytes: 1_048_576,
            ..DEFAULTS
        })
    );
}

#[test]
fn s12_c2_a_wake_rule_may_name_the_storage_kind() {
    assert_eq!(KIND_STORAGE_LOW, "storage_low");
    let wakes = |kinds: Value| {
        from_file(json!({"agent_wake": {
            "enabled": true,
            "summary": {"max_chars": 100},
            "body": {"dir": "agent-wakes", "max_bytes": 65536, "retention_days": 14, "max_files": 512},
            "delivery": {
                "queue_capacity": 64, "coalesce_ms": 3000, "send_deadline_ms": 30000,
                "retry_interval_ms": 300000, "give_up_ms": 86400000, "channel_gap_ms": 5000,
                "history_rows": 32, "panic_backoff_ms": 60000, "panic_backoff_max_ms": 900000,
            },
            "quiet": {"windows": [], "hold_until_unix_ms": 0},
            "budget": {"daily_cap": 24},
            "rules": [{
                "id": "disk", "on": {"kinds": kinds}, "instances": "*",
                "to": "channel", "cooldown_ms": 0, "daily_cap": 8,
            }],
        }}))
        .agent_wake()
    };
    for kinds in [
        json!(["storage_low"]),
        json!(["instance_fenced", "storage_low"]),
    ] {
        let section = wakes(kinds.clone())
            .unwrap_or_else(|failure| panic!("{kinds}: {failure:?}"))
            .expect("the section");
        assert!(
            section.rules[0]
                .kinds
                .iter()
                .any(|kind| kind == KIND_STORAGE_LOW)
        );
    }
    let refused = wakes(json!(["storage_full"])).expect_err("a kind nobody knows");
    assert_eq!(refused.config_key(), RULES);
    assert_eq!(refused.problem(), Some(ConfigValueProblem::KindUnknown));
}
