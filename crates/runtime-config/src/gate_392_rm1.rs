// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 RM-1 (`contracts/runtime-config.md`, "A second comparison on a resampled frame";
// `actingd-config` revision 48; the coordinator's rulings of 12-06, item 8 and test 10): whether a
// template that did not reach its bar on a frame the frame gate resampled is compared once more,
// both sides smoothed, is one boolean key of the `execution` section. A file that names it not has
// the defaults file's `false` (fix round 1, the coordinator's ruling of 12-06, item 20; source
// `default`, settable), and the configuration in effect reads it; a value that is no boolean is
// `config_value_invalid` (`wrong_type`) in the file and in an instruction; an instruction sets it
// to `true` and back while the Runtime runs.

use super::*;
use crate::execution::SMOOTHED_RETRY_ENABLED;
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

// The rows a start renders from a file whose `execution` section is `section`.
fn render(section: Value) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({ "execution": section }),
        &|_| None,
    )?;
    annotate_settable(&mut parameters)?;
    Ok(parameters)
}

fn from_file(section: Value) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: render(section).expect("every key resolves"),
    })
    .expect("every key is in the key table")
}

fn change(value: Value) -> ConfigSettingChange {
    ConfigSettingChange {
        key: SMOOTHED_RETRY_ENABLED.to_owned(),
        value: Some(value),
    }
}

fn assert_wrong_type(refused: &ConfigFailure, case: &str) {
    assert_eq!(
        refused.failure_code(),
        ConfigCode::ConfigValueInvalid,
        "{case}"
    );
    assert_eq!(refused.config_key(), SMOOTHED_RETRY_ENABLED, "{case}");
    assert_eq!(
        refused.problem(),
        Some(ConfigValueProblem::WrongType),
        "{case}"
    );
}

// Test 10 (the configuration's side; fix round 1, item 20): the switch is off from the defaults
// file, a file may turn it on, no boolean is refused, and an instruction turns it on and off again
// while the Runtime runs.
#[test]
fn rm1_t10_the_switch_defaults_off_from_the_defaults_file_and_an_instruction_turns_it() {
    // A file that does not name it: the defaults file's false, source default, settable; the
    // configuration in effect reads it, as the configuration without a file does.
    let parameters = render(json!({})).expect("the defaults resolve");
    let parameter = parameters
        .iter()
        .find(|parameter| parameter.key == SMOOTHED_RETRY_ENABLED)
        .expect("the switch is a parameter");
    assert_eq!(parameter.value, FactScalar::Boolean(false));
    assert_eq!(parameter.source, ConfigParameterSource::Default);
    assert!(parameter.settable);
    let defaults = from_file(json!({}));
    defaults
        .check(&context())
        .expect("the defaults pass the check");
    assert_eq!(defaults.smoothed_retry_enabled(), Ok(false));
    assert_eq!(
        EffectiveConfig::default().smoothed_retry_enabled(),
        Ok(false)
    );

    // The file names it true: read so, and the section passes its check.
    let on = from_file(json!({"smoothed_retry": {"enabled": true}}));
    on.check(&context()).expect("true passes the check");
    assert_eq!(on.smoothed_retry_enabled(), Ok(true));

    // No boolean in the file is refused.
    for (value, case) in [(json!("true"), "a string"), (json!(1), "a number")] {
        let refused = render(json!({"smoothed_retry": {"enabled": value}}))
            .expect_err(&format!("{case} in the file"));
        assert_wrong_type(&refused, case);
    }

    // Through an instruction over the defaults: on, then off again; no boolean refused.
    let applied = defaults
        .apply(&[change(json!(true))], &stamp(), &context())
        .expect("the switch is settable");
    assert!(applied.sections.contains("execution"));
    assert_eq!(applied.config.smoothed_retry_enabled(), Ok(true));
    let again = applied
        .config
        .apply(&[change(json!(false))], &stamp(), &context())
        .expect("the switch is settable again");
    assert_eq!(again.config.smoothed_retry_enabled(), Ok(false));
    let refused = defaults
        .apply(&[change(json!("off"))], &stamp(), &context())
        .expect_err("no boolean");
    assert_wrong_type(&refused, "an instruction of a string");
}
