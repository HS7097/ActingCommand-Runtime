// SPDX-License-Identifier: AGPL-3.0-only

// #479 TPL-ALLOW (`contracts/runtime-config.md`, "Template allowance"): an instance's template
// score allowance is `instance.<id>.execution.template_allowance_milli`, per instance only, in
// thousandths. A configuration that names none renders no row and every instance has none (0), so
// its manifest is the one it was; an instance's entry or an instruction sets it for that instance
// alone; its range, 0 to 80, is the key table's, and a value outside it is `config_value_invalid`
// (`out_of_range`) for the key, another type `wrong_type`; clearing the instruction leaves the
// instance with none.

use super::*;
use crate::execution::TEMPLATE_ALLOWANCE_MILLI;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, FactScalar, RuntimeConfigManifest,
};
use serde_json::{Value, json};

const INSTANCE_A: &str = "instance_0123456789abcdef0123456789abcdef";
const INSTANCE_B: &str = "instance_fedcba9876543210fedcba9876543210";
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

// The rows a start renders from a file whose instance A names `own_a` as its allowance; instance
// B names none.
fn render(own_a: Option<Value>) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let mut a = json!({"instance_id": INSTANCE_A, "alias": "node.a"});
    if let Some(own_a) = own_a {
        a["execution"] = json!({"template_allowance_milli": own_a});
    }
    let b = json!({"instance_id": INSTANCE_B, "alias": "node.b"});
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[INSTANCE_A.to_owned(), INSTANCE_B.to_owned()],
        &defaults,
        &json!({"instances": [a, b]}),
        &|_| None,
    )?;
    annotate_settable(&mut parameters)?;
    Ok(parameters)
}

fn from_file(own_a: Option<Value>) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: render(own_a).expect("every key resolves"),
    })
    .expect("every key is in the key table")
}

fn change(key: &str, value: Option<Value>) -> ConfigSettingChange {
    ConfigSettingChange {
        key: key.to_owned(),
        value,
    }
}

fn assert_refused(refused: &ConfigFailure, key: &str, problem: ConfigValueProblem, case: &str) {
    assert_eq!(
        refused.failure_code(),
        ConfigCode::ConfigValueInvalid,
        "{case}"
    );
    assert_eq!(refused.config_key(), key, "{case}");
    assert_eq!(refused.problem(), Some(problem), "{case}");
}

#[test]
fn tpl_allow_the_key_is_per_instance_none_by_default_settable_and_bounded_by_its_schema() {
    let own_a = instance_key(INSTANCE_A, TEMPLATE_ALLOWANCE_MILLI);
    let own_b = instance_key(INSTANCE_B, TEMPLATE_ALLOWANCE_MILLI);

    // None named: no row at all, so the manifest is the one it was, and no instance has one.
    let parameters = render(None).expect("the defaults resolve");
    assert!(
        parameters
            .iter()
            .all(|parameter| !parameter.key.ends_with(TEMPLATE_ALLOWANCE_MILLI)),
        "{parameters:?}"
    );
    let none = from_file(None);
    none.check(&context())
        .expect("a configuration without it passes");
    assert_eq!(none.template_allowance_milli(INSTANCE_A), Ok(0));
    assert_eq!(none.template_allowance_milli(INSTANCE_B), Ok(0));
    assert_eq!(
        EffectiveConfig::default().template_allowance_milli(INSTANCE_A),
        Ok(0)
    );

    // Instance A's entry names 30: its row alone, explicit and settable; B has none.
    let parameters = render(Some(json!(30))).expect("an allowance within the range");
    let rows = parameters
        .iter()
        .filter(|parameter| parameter.key.ends_with(TEMPLATE_ALLOWANCE_MILLI))
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].key, own_a);
    assert_eq!(rows[0].value, FactScalar::Integer(30));
    assert_eq!(rows[0].source, ConfigParameterSource::Explicit);
    assert!(rows[0].settable);
    let set_in_file = from_file(Some(json!(30)));
    set_in_file
        .check(&context())
        .expect("an instance's own allowance passes");
    assert_eq!(set_in_file.template_allowance_milli(INSTANCE_A), Ok(30));
    assert_eq!(set_in_file.template_allowance_milli(INSTANCE_B), Ok(0));

    // The schema's bounds, and only they: 0 and 80 are taken, 81 and -1 are out of range, a word
    // is of the wrong type.
    for value in [0, 80] {
        assert_eq!(
            from_file(Some(json!(value))).template_allowance_milli(INSTANCE_A),
            Ok(value)
        );
    }
    for value in [81, -1] {
        let case = format!("{value} in the file");
        let refused = render(Some(json!(value))).expect_err(&case);
        assert_refused(&refused, &own_a, ConfigValueProblem::OutOfRange, &case);
        assert_eq!(
            refused.outcome().value("range_max"),
            Some(&json!(80)),
            "{case}"
        );
    }
    let refused = render(Some(json!("thirty"))).expect_err("a word");
    assert_refused(&refused, &own_a, ConfigValueProblem::WrongType, "a word");

    // Through an instruction, over no base: A alone takes it, the section `instance` is checked,
    // a value past the range is refused, and clearing it leaves A with none.
    let applied = none
        .apply(&[change(&own_a, Some(json!(30)))], &stamp(), &context())
        .expect("the key is settable over no base");
    assert!(applied.sections.contains("instance"));
    assert_eq!(applied.config.template_allowance_milli(INSTANCE_A), Ok(30));
    assert_eq!(applied.config.template_allowance_milli(INSTANCE_B), Ok(0));
    assert_eq!(applied.config.value(&own_a), Some(&FactScalar::Integer(30)));
    assert_eq!(applied.config.value(&own_b), None);
    let refused = none
        .apply(&[change(&own_a, Some(json!(81)))], &stamp(), &context())
        .expect_err("past the range");
    assert_refused(
        &refused,
        &own_a,
        ConfigValueProblem::OutOfRange,
        "an instruction past the range",
    );
    let cleared = applied
        .config
        .apply(&[change(&own_a, None)], &stamp(), &context())
        .expect("the instruction is cleared");
    assert_eq!(cleared.config.template_allowance_milli(INSTANCE_A), Ok(0));
    assert_eq!(cleared.config.value(&own_a), None);
}
