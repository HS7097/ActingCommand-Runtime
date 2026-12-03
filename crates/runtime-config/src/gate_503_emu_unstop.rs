// SPDX-License-Identifier: AGPL-3.0-only

// #503 EMU-UNSTOP (`contracts/runtime-config.md`, "The `emulator_control` section";
// `actingd-config` revision 43): whether a restart whose old emulator still runs at its bound ends
// the instance's own emulator process is one boolean key of the `emulator_control` section. A file
// that names it not has the defaults file's `true` (source `default`, settable), and the section
// in effect reads it; a value that is no boolean is `config_value_invalid` (`wrong_type`) in the
// file and in an instruction; an instruction sets it to `false` and back.

use super::*;
use crate::emulator_control::END_UNSTOPPABLE_INSTANCE;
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

// The rows a start renders from a file whose `emulator_control` section is `section`.
fn render(section: Value) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({ "emulator_control": section }),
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
        key: END_UNSTOPPABLE_INSTANCE.to_owned(),
        value: Some(value),
    }
}

fn assert_wrong_type(refused: &ConfigFailure, case: &str) {
    assert_eq!(
        refused.failure_code(),
        ConfigCode::ConfigValueInvalid,
        "{case}"
    );
    assert_eq!(refused.config_key(), END_UNSTOPPABLE_INSTANCE, "{case}");
    assert_eq!(
        refused.problem(),
        Some(ConfigValueProblem::WrongType),
        "{case}"
    );
}

#[test]
fn emu_unstop_c_the_switch_defaults_true_from_the_defaults_file_and_is_settable() {
    // A file that does not name it: the defaults file's true, source default, settable; the
    // section in effect reads it, as the configuration without a file does.
    let parameters = render(json!({})).expect("the defaults resolve");
    let parameter = parameters
        .iter()
        .find(|parameter| parameter.key == END_UNSTOPPABLE_INSTANCE)
        .expect("the switch is a parameter");
    assert_eq!(parameter.value, FactScalar::Boolean(true));
    assert_eq!(parameter.source, ConfigParameterSource::Default);
    assert!(parameter.settable);
    let defaults = from_file(json!({}));
    defaults
        .check(&context())
        .expect("the defaults pass the check");
    assert_eq!(defaults.end_unstoppable_instance(), Ok(true));
    assert_eq!(
        EffectiveConfig::default().end_unstoppable_instance(),
        Ok(true)
    );

    // The file names it false: read so, and the section passes its check.
    let off = from_file(json!({"end_unstoppable_instance": false}));
    off.check(&context()).expect("false passes the check");
    assert_eq!(off.end_unstoppable_instance(), Ok(false));

    // No boolean in the file is refused.
    for (value, case) in [(json!("true"), "a string"), (json!(1), "a number")] {
        let refused = render(json!({ "end_unstoppable_instance": value }))
            .expect_err(&format!("{case} in the file"));
        assert_wrong_type(&refused, case);
    }

    // Through an instruction over the defaults: set false, then true again; no boolean refused.
    let applied = defaults
        .apply(&[change(json!(false))], &stamp(), &context())
        .expect("the switch is settable");
    assert!(applied.sections.contains("emulator_control"));
    assert_eq!(applied.config.end_unstoppable_instance(), Ok(false));
    let again = applied
        .config
        .apply(&[change(json!(true))], &stamp(), &context())
        .expect("the switch is settable again");
    assert_eq!(again.config.end_unstoppable_instance(), Ok(true));
    let refused = defaults
        .apply(&[change(json!("off"))], &stamp(), &context())
        .expect_err("no boolean");
    assert_wrong_type(&refused, "an instruction of a string");
}
