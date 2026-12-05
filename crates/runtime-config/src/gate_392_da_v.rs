// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 DA-V (`contracts/runtime-config.md`, "Template variants"; the coordinator's rulings
// of 12-06, item 3): an instance's template variants are `instance.<id>.execution.template_variants`,
// per instance only, a list of 1 to 4 variant names in order, none twice. A configuration that
// names none renders no row and every instance has none, so its manifest is the one it was; an
// instance's entry or an instruction sets them for that instance alone, in the order written. A
// value that is no list is refused where the file is rendered (`wrong_type`); an empty list, five
// names, a name that breaks the rule (capitals, a leading `-`, a dot, 33 bytes) `out_of_range`, a
// name written twice `duplicate_id` and an item that is no string `wrong_type`, each
// `config_value_invalid` for the key, at a start's check and in an instruction; clearing the
// instruction leaves the instance with none.

use super::*;
use crate::execution::TEMPLATE_VARIANTS;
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

// The rows a start renders from a file whose instance A names `own_a` as its template variants;
// instance B names none.
fn render(own_a: Option<Value>) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let mut a = json!({"instance_id": INSTANCE_A, "alias": "node.a"});
    if let Some(own_a) = own_a {
        a["execution"] = json!({"template_variants": own_a});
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

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

// The key's form and its values: none by default and no row; a list of 1 to 4 names, kept in its
// order, for instance A alone; each refused value, from the file and through an instruction.
#[test]
fn da_v_the_key_is_per_instance_none_by_default_and_one_to_four_names_none_twice() {
    let own_a = instance_key(INSTANCE_A, TEMPLATE_VARIANTS);
    let own_b = instance_key(INSTANCE_B, TEMPLATE_VARIANTS);

    // None named: no row at all, so the manifest is the one it was, and no instance has any.
    let parameters = render(None).expect("the defaults resolve");
    assert!(
        parameters
            .iter()
            .all(|parameter| !parameter.key.ends_with(TEMPLATE_VARIANTS)),
        "{parameters:?}"
    );
    let none = from_file(None);
    none.check(&context())
        .expect("a configuration without it passes");
    assert_eq!(none.template_variants(INSTANCE_A), Ok(Vec::new()));
    assert_eq!(none.template_variants(INSTANCE_B), Ok(Vec::new()));
    assert_eq!(
        EffectiveConfig::default().template_variants(INSTANCE_A),
        Ok(Vec::new())
    );

    // Instance A's entry names two: its row alone, explicit and settable, the list's canonical
    // text; B has none. The order is the one written.
    let parameters = render(Some(json!(["phone", "tablet_2"]))).expect("two names");
    let rows = parameters
        .iter()
        .filter(|parameter| parameter.key.ends_with(TEMPLATE_VARIANTS))
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].key, own_a);
    assert_eq!(
        rows[0].value,
        FactScalar::String(r#"["phone","tablet_2"]"#.to_owned())
    );
    assert_eq!(rows[0].source, ConfigParameterSource::Explicit);
    assert!(rows[0].settable);
    let set_in_file = from_file(Some(json!(["phone", "tablet_2"])));
    set_in_file
        .check(&context())
        .expect("an instance's own variants pass");
    assert_eq!(
        set_in_file.template_variants(INSTANCE_A),
        Ok(names(&["phone", "tablet_2"]))
    );
    assert_eq!(set_in_file.template_variants(INSTANCE_B), Ok(Vec::new()));
    let reversed = from_file(Some(json!(["tablet_2", "phone"])));
    assert_eq!(
        reversed.template_variants(INSTANCE_A),
        Ok(names(&["tablet_2", "phone"]))
    );
    let four = from_file(Some(json!(["a", "b-1", "c_2", "0"])));
    four.check(&context()).expect("four names");
    assert_eq!(
        four.template_variants(INSTANCE_A),
        Ok(names(&["a", "b-1", "c_2", "0"]))
    );
    let longest = "x".repeat(32);
    assert_eq!(
        from_file(Some(json!([longest.clone()]))).template_variants(INSTANCE_A),
        Ok(vec![longest])
    );

    // Each refused value, at a start's check, for the key.
    for (value, problem, case) in [
        (json!([]), ConfigValueProblem::OutOfRange, "an empty list"),
        (
            json!(["a", "b", "c", "d", "e"]),
            ConfigValueProblem::OutOfRange,
            "five names",
        ),
        (
            json!(["Phone"]),
            ConfigValueProblem::OutOfRange,
            "a capital",
        ),
        (json!(["-a"]), ConfigValueProblem::OutOfRange, "a leading -"),
        (json!(["a.b"]), ConfigValueProblem::OutOfRange, "a dot"),
        (
            json!(["x".repeat(33)]),
            ConfigValueProblem::OutOfRange,
            "33 bytes",
        ),
        (
            json!(["phone", "phone"]),
            ConfigValueProblem::DuplicateId,
            "a name twice",
        ),
        (
            json!(["phone", 1]),
            ConfigValueProblem::WrongType,
            "a number",
        ),
    ] {
        let refused = from_file(Some(value)).check(&context()).expect_err(case);
        assert_refused(&refused, &own_a, problem, case);
    }
    // A value that is no list is refused where the file is rendered.
    let refused = render(Some(json!("phone"))).expect_err("a word");
    assert_refused(&refused, &own_a, ConfigValueProblem::WrongType, "a word");

    // Through an instruction, over no base: A alone takes them, the section `instance` is checked,
    // a name twice is refused, and clearing it leaves A with none.
    let applied = none
        .apply(
            &[change(&own_a, Some(json!(["phone"])))],
            &stamp(),
            &context(),
        )
        .expect("the key is settable over no base");
    assert!(applied.sections.contains("instance"));
    assert_eq!(
        applied.config.template_variants(INSTANCE_A),
        Ok(names(&["phone"]))
    );
    assert_eq!(applied.config.template_variants(INSTANCE_B), Ok(Vec::new()));
    assert_eq!(applied.config.value(&own_b), None);
    let refused = none
        .apply(
            &[change(&own_a, Some(json!(["phone", "phone"])))],
            &stamp(),
            &context(),
        )
        .expect_err("a name twice");
    assert_refused(
        &refused,
        &own_a,
        ConfigValueProblem::DuplicateId,
        "an instruction naming one variant twice",
    );
    let refused = none
        .apply(&[change(&own_a, Some(json!([])))], &stamp(), &context())
        .expect_err("an empty list");
    assert_refused(
        &refused,
        &own_a,
        ConfigValueProblem::OutOfRange,
        "an instruction of an empty list",
    );
    let cleared = applied
        .config
        .apply(&[change(&own_a, None)], &stamp(), &context())
        .expect("the instruction is cleared");
    assert_eq!(cleared.config.template_variants(INSTANCE_A), Ok(Vec::new()));
    assert_eq!(cleared.config.value(&own_a), None);
}
