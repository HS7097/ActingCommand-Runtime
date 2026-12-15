// SPDX-License-Identifier: AGPL-3.0-only

// The diagnostic JSON objects of ended runs (`contracts/ledger-store.md`, "Frame cleaner";
// `contracts/runtime-config.md`; `actingd-config` revision 50): the frame cleaner's age for them,
// `frame_retention_diagnostic_max_age_days`, is a top-level key with no default anywhere. A
// configuration that names it not renders no row of it and has none in effect, so the cleaner
// removes no JSON object; a file value within `1..=3650` is in effect, explicit and settable; an
// instruction sets it over no base, and clearing the instruction leaves none in effect again; a
// value outside its range or of another type is refused (`config_value_invalid`), from the file
// and through an instruction, and the value in effect stays.

use super::*;
use crate::frame_retention::DIAGNOSTIC_MAX_AGE_DAYS;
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

// The rows a start renders from `file`, over the shipped defaults.
fn render(file: &Value) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &[], &defaults, file, &|_| None)?;
    annotate_settable(&mut parameters)?;
    Ok(parameters)
}

// The configuration a start puts in effect from `file`.
fn effective(file: &Value) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: render(file).expect("every key resolves"),
    })
    .expect("the configuration in effect")
}

fn change(value: Option<Value>) -> ConfigSettingChange {
    ConfigSettingChange {
        key: DIAGNOSTIC_MAX_AGE_DAYS.to_owned(),
        value,
    }
}

fn assert_refused(refused: &ConfigFailure, problem: ConfigValueProblem, case: &str) {
    assert_eq!(
        refused.failure_code(),
        ConfigCode::ConfigValueInvalid,
        "{case}"
    );
    assert_eq!(refused.config_key(), DIAGNOSTIC_MAX_AGE_DAYS, "{case}");
    assert_eq!(refused.problem(), Some(problem), "{case}");
}

#[test]
fn diag_evict_the_age_has_no_default_is_settable_within_its_range_and_refused_outside_it() {
    // Named nowhere: no row of it, and none in effect; the evidence age keeps its default.
    let parameters = render(&json!({})).expect("the defaults resolve");
    assert!(
        parameters
            .iter()
            .all(|parameter| parameter.key != DIAGNOSTIC_MAX_AGE_DAYS),
        "{parameters:?}"
    );
    let none = effective(&json!({}));
    none.check(&context())
        .expect("a configuration without it passes");
    assert_eq!(none.frame_retention_diagnostic_max_age_days(), Ok(None));
    assert_eq!(none.frame_retention_evidence_max_age_days(), Ok(15));
    assert_eq!(
        EffectiveConfig::default().frame_retention_diagnostic_max_age_days(),
        Ok(None)
    );

    // A file value: its one row, explicit and settable, and in effect.
    let file = json!({"frame_retention_diagnostic_max_age_days": 3});
    let parameters = render(&file).expect("three days");
    let rows = parameters
        .iter()
        .filter(|parameter| parameter.key == DIAGNOSTIC_MAX_AGE_DAYS)
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].value, FactScalar::Integer(3));
    assert_eq!(rows[0].source, ConfigParameterSource::Explicit);
    assert!(rows[0].settable);
    let set_in_file = effective(&file);
    set_in_file
        .check(&context())
        .expect("a value within the range passes");
    assert_eq!(
        set_in_file.frame_retention_diagnostic_max_age_days(),
        Ok(Some(3))
    );

    // Outside its range or of another type, in the file: refused where the file is rendered.
    for (value, problem) in [
        (json!(0), ConfigValueProblem::OutOfRange),
        (json!(3_651), ConfigValueProblem::OutOfRange),
        (json!("3"), ConfigValueProblem::WrongType),
    ] {
        let case = value.to_string();
        let refused = render(&json!({"frame_retention_diagnostic_max_age_days": value}))
            .expect_err("a file value outside the age's range or type");
        assert_refused(&refused, problem, &case);
    }

    // Through an instruction, over no base: within the range, at both ends, in effect at once
    // (the cleaner's next pass takes it).
    for days in [1, 3, 3_650] {
        let applied = none
            .apply(&[change(Some(json!(days)))], &stamp(), &context())
            .expect("an age within its range");
        assert_eq!(
            applied.config.frame_retention_diagnostic_max_age_days(),
            Ok(Some(days))
        );
    }
    // Outside its range or of another type: refused, and the value in effect stays.
    for (value, problem) in [
        (json!(0), ConfigValueProblem::OutOfRange),
        (json!(3_651), ConfigValueProblem::OutOfRange),
        (json!("3"), ConfigValueProblem::WrongType),
    ] {
        let case = value.to_string();
        for config in [&none, &set_in_file] {
            let refused = config
                .apply(&[change(Some(value.clone()))], &stamp(), &context())
                .expect_err("an instruction outside the age's range or type");
            assert_refused(&refused, problem, &case);
        }
    }
    assert_eq!(none.frame_retention_diagnostic_max_age_days(), Ok(None));
    assert_eq!(
        set_in_file.frame_retention_diagnostic_max_age_days(),
        Ok(Some(3))
    );

    // Cleared, an instruction set over no base leaves none in effect again; one set over the
    // file's value leaves the file's.
    let applied = none
        .apply(&[change(Some(json!(3)))], &stamp(), &context())
        .expect("three days");
    let cleared = applied
        .config
        .apply(&[change(None)], &stamp(), &context())
        .expect("cleared");
    assert_eq!(
        cleared.config.frame_retention_diagnostic_max_age_days(),
        Ok(None)
    );
    let applied = set_in_file
        .apply(&[change(Some(json!(10)))], &stamp(), &context())
        .expect("ten days");
    assert_eq!(
        applied.config.frame_retention_diagnostic_max_age_days(),
        Ok(Some(10))
    );
    let cleared = applied
        .config
        .apply(&[change(None)], &stamp(), &context())
        .expect("cleared");
    assert_eq!(
        cleared.config.frame_retention_diagnostic_max_age_days(),
        Ok(Some(3))
    );
}
