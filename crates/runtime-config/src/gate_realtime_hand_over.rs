// SPDX-License-Identifier: AGPL-3.0-only

// A realtime takeover handed over (`contracts/runtime-config.md`, "The `scheduling` section";
// `actingd-config` revision 76): how long its battle runs out at most, how far apart the Runtime looks
// at it and in how many rounds it presses its resume are three keys of the `scheduling` section. A
// file that names none has the defaults file's 1 200 000 ms, 20 000 ms and 3 (source `default`,
// settable), and the section in effect reads them; their ranges are the key table's, and a value
// outside is `config_value_invalid` (`out_of_range`) in the file and in an instruction; an instruction
// sets each over the default.

use super::*;
use crate::scheduling::{
    REALTIME_LOOK_INTERVAL_MS, REALTIME_RESUME_ROUNDS, REALTIME_RUN_OUT_WITHIN_MS,
};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, FactScalar, RuntimeConfigManifest,
};
use serde_json::{Value, json};

const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};

fn context() -> CheckContext {
    CheckContext::new(5_000, DEVICE)
}

fn stamp() -> InstructionStamp {
    InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    }
}

// The rows a start renders from a file whose `scheduling.realtime` member is `realtime`.
fn render(realtime: Value) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({ "scheduling": { "realtime": realtime } }),
        &|_| None,
    )?;
    annotate_settable(&mut parameters)?;
    Ok(parameters)
}

fn from_file(realtime: Value) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: render(realtime).expect("every key resolves"),
    })
    .expect("every key is in the key table")
}

fn in_effect(config: &EffectiveConfig) -> RealtimeRunOutConfig {
    config
        .scheduling()
        .expect("the section in effect")
        .realtime_run_out
}

#[test]
fn hand_over_k_the_three_keys_default_from_the_defaults_file_bounded_and_settable() {
    let parameters = render(json!({})).expect("the defaults resolve");
    for (key, value) in [
        (
            REALTIME_RUN_OUT_WITHIN_MS,
            FactScalar::DurationMs(1_200_000),
        ),
        (REALTIME_LOOK_INTERVAL_MS, FactScalar::DurationMs(20_000)),
        (REALTIME_RESUME_ROUNDS, FactScalar::Integer(3)),
    ] {
        let parameter = parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("no parameter {key}"));
        assert_eq!(parameter.value, value, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
        assert!(parameter.settable, "{key}");
    }
    let defaults = from_file(json!({}));
    defaults
        .check(&context())
        .expect("the defaults pass the check");
    assert_eq!(
        in_effect(&defaults),
        RealtimeRunOutConfig {
            run_out_within_ms: 1_200_000,
            look_interval_ms: 20_000,
            resume_rounds: 3,
        }
    );
    assert_eq!(
        in_effect(&EffectiveConfig::default()),
        in_effect(&defaults),
        "a configuration that carries none reads the shipped ones"
    );

    // The bounds are taken, one past them is out of range.
    for (run_out_within_ms, look_interval_ms, resume_rounds) in
        [(60_000, 1_000, 1), (86_400_000, 3_600_000, 10)]
    {
        let config = from_file(json!({
            "run_out_within_ms": run_out_within_ms,
            "look_interval_ms": look_interval_ms,
            "resume_rounds": resume_rounds
        }));
        config.check(&context()).expect("the bounds pass");
        assert_eq!(
            in_effect(&config),
            RealtimeRunOutConfig {
                run_out_within_ms,
                look_interval_ms,
                resume_rounds,
            }
        );
    }
    for (member, key, past) in [
        ("run_out_within_ms", REALTIME_RUN_OUT_WITHIN_MS, 59_999),
        ("run_out_within_ms", REALTIME_RUN_OUT_WITHIN_MS, 86_400_001),
        ("look_interval_ms", REALTIME_LOOK_INTERVAL_MS, 999),
        ("look_interval_ms", REALTIME_LOOK_INTERVAL_MS, 3_600_001),
        ("resume_rounds", REALTIME_RESUME_ROUNDS, 0),
        ("resume_rounds", REALTIME_RESUME_ROUNDS, 11),
    ] {
        let case = format!("{member} {past}");
        let mut file = json!({});
        file[member] = json!(past);
        let refused = render(file).expect_err(&case);
        assert_eq!(refused.config_key(), key, "{case}");
        assert_eq!(
            refused.problem(),
            Some(ConfigValueProblem::OutOfRange),
            "{case}"
        );
        let refused = defaults
            .apply(
                &[ConfigSettingChange {
                    key: key.to_owned(),
                    value: Some(json!(past)),
                }],
                &stamp(),
                &context(),
            )
            .expect_err(&case);
        assert_eq!(refused.config_key(), key, "{case}");
        assert_eq!(
            refused.problem(),
            Some(ConfigValueProblem::OutOfRange),
            "{case}"
        );
    }

    // Through an instruction over the defaults.
    let applied = defaults
        .apply(
            &[ConfigSettingChange {
                key: REALTIME_RUN_OUT_WITHIN_MS.to_owned(),
                value: Some(json!(600_000)),
            }],
            &stamp(),
            &context(),
        )
        .expect("the key is settable");
    assert!(applied.sections.contains("scheduling"));
    assert_eq!(in_effect(&applied.config).run_out_within_ms, 600_000);
}
