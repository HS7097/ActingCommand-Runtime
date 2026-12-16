// SPDX-License-Identifier: AGPL-3.0-only

// SCAN-MEASURED (`contracts/runtime-config.md`, "A scan's need from what it measured";
// `actingd-config` revision 51): the margin by which a select step's scan multiplies the longest
// projection it has measured is one integer key of the `execution` section, in thousandths. A file
// that names it not has the defaults file's 1500 (source `default`, settable), and the
// configuration in effect reads it; another value within 1000 to 5000 is read as it is, from the
// file and from an instruction while the Runtime runs; a value outside the range is
// `config_value_invalid` (`out_of_range`) in the file, in a manifest's value (the whole-section
// check) and in an instruction, and a value that is no integer `wrong_type`. The kernel's use of
// the margin is the execution kernel's gate of the same name.

use super::*;
use crate::execution::SCAN_MEASURED_MARGIN_MILLI;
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
        key: SCAN_MEASURED_MARGIN_MILLI.to_owned(),
        value: Some(value),
    }
}

fn assert_refused(refused: &ConfigFailure, problem: ConfigValueProblem, case: &str) {
    assert_eq!(
        refused.failure_code(),
        ConfigCode::ConfigValueInvalid,
        "{case}"
    );
    assert_eq!(refused.config_key(), SCAN_MEASURED_MARGIN_MILLI, "{case}");
    assert_eq!(refused.problem(), Some(problem), "{case}");
}

// The default: a file that does not name the key has the defaults file's 1500, source default,
// settable, and the configuration in effect reads it, as the configuration without a file does.
#[test]
fn scan_measured_the_margin_defaults_to_1500_from_the_defaults_file() {
    let parameters = render(json!({})).expect("the defaults resolve");
    let parameter = parameters
        .iter()
        .find(|parameter| parameter.key == SCAN_MEASURED_MARGIN_MILLI)
        .expect("the margin is a parameter");
    assert_eq!(parameter.value, FactScalar::Integer(1_500));
    assert_eq!(parameter.source, ConfigParameterSource::Default);
    assert!(parameter.settable);
    let defaults = from_file(json!({}));
    defaults
        .check(&context())
        .expect("the defaults pass the check");
    assert_eq!(defaults.scan_measured_margin_milli(), Ok(1_500));
    assert_eq!(
        EffectiveConfig::default().scan_measured_margin_milli(),
        Ok(1_500)
    );
}

// Another value: a file names 3000 and the configuration reads it; an instruction over the defaults
// sets each end of the range, and the configuration in effect reads what it set.
#[test]
fn scan_measured_another_margin_is_read_from_the_file_and_set_by_an_instruction() {
    let named = from_file(json!({"scan": {"measured_margin_milli": 3_000}}));
    named.check(&context()).expect("3000 passes the check");
    assert_eq!(named.scan_measured_margin_milli(), Ok(3_000));

    let defaults = from_file(json!({}));
    for margin in [1_000, 2_000, 5_000] {
        let applied = defaults
            .apply(&[change(json!(margin))], &stamp(), &context())
            .unwrap_or_else(|error| panic!("{margin} is settable: {error:?}"));
        assert!(applied.sections.contains("execution"));
        assert_eq!(applied.config.scan_measured_margin_milli(), Ok(margin));
    }
}

// Out of bounds: 999 and 5001 are refused in the file (rendered at a start and by `check-config`),
// in a manifest's value (the whole-section check) and in an instruction, `out_of_range` for the
// key; a margin of text is `wrong_type` in the file and in an instruction.
#[test]
fn scan_measured_a_margin_out_of_its_range_or_of_another_type_is_refused() {
    let defaults = from_file(json!({}));
    for margin in [999_i64, 5_001] {
        let case = format!("{SCAN_MEASURED_MARGIN_MILLI} = {margin}");
        let refused = render(json!({"scan": {"measured_margin_milli": margin}})).expect_err(&case);
        assert_refused(&refused, ConfigValueProblem::OutOfRange, &case);

        let refused = EffectiveConfig::from_manifest(&RuntimeConfigManifest {
            subsystems: Vec::new(),
            parameters: vec![ConfigParameter {
                key: SCAN_MEASURED_MARGIN_MILLI.to_owned(),
                value: FactScalar::Integer(margin),
                source: ConfigParameterSource::Explicit,
                settable: true,
            }],
        })
        .expect("the key is in the key table")
        .check(&context())
        .expect_err(&case);
        assert_refused(&refused, ConfigValueProblem::OutOfRange, &case);

        let refused = defaults
            .apply(&[change(json!(margin))], &stamp(), &context())
            .expect_err(&case);
        assert_refused(&refused, ConfigValueProblem::OutOfRange, &case);
    }
    let case = "a margin of text";
    let refused = render(json!({"scan": {"measured_margin_milli": "1500"}})).expect_err(case);
    assert_refused(&refused, ConfigValueProblem::WrongType, case);
    let refused = defaults
        .apply(&[change(json!("1500"))], &stamp(), &context())
        .expect_err(case);
    assert_refused(&refused, ConfigValueProblem::WrongType, case);
}
