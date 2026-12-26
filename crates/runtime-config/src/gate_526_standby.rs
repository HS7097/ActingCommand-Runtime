// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #526 standby (`actingd-config` revision 68; `contracts/runtime-config.md`, "The standby
// package"): an instance's `idle.standby_package`, by its `package_id`, in its entry alone. The
// section's file type refuses the member, no exact key of that name is in the key table, and a value
// that is no package id is refused in the file and through an instruction; one an instruction sets
// is held to what the caller judged, and a start's restore is not. Neutral fixtures only.

use super::*;
use crate::idle::STANDBY_PACKAGE;
use actingcommand_contract::{
    ConfigParameter, ConfigSettingChange, FactScalar, RuntimeConfigManifest,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

const INSTANCE_A: &str = "instance_0123456789abcdef0123456789abcdef";
const INSTANCE_B: &str = "instance_fedcba9876543210fedcba9876543210";
const PACKAGE: &str = "neutral.test.standby";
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

fn change(key: &str, value: Option<Value>) -> ConfigSettingChange {
    ConfigSettingChange {
        key: key.to_owned(),
        value,
    }
}

/// The rows a start renders over the shipped defaults, instance A's entry with the `idle` member
/// `idle_a` and B's with none.
fn rendered(idle_a: &Value) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let mut a = json!({"instance_id": INSTANCE_A, "alias": "node.a"});
    if !idle_a.is_null() {
        a["idle"] = idle_a.clone();
    }
    render_parameters(
        &mechanism_rows(),
        &[INSTANCE_A.to_owned(), INSTANCE_B.to_owned()],
        &DefaultsFile::shipped()
            .expect("the shipped defaults file parses")
            .1,
        &json!({"instances": [a, {"instance_id": INSTANCE_B, "alias": "node.b"}]}),
        &|_| None,
    )
}

fn effective(idle_a: &Value) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: rendered(idle_a).expect("every key resolves"),
    })
    .expect("every key is in the key table")
}

fn refusal(failure: &ConfigFailure) -> (ConfigCode, &str, Option<ConfigValueProblem>) {
    (
        failure.failure_code(),
        failure.config_key(),
        failure.problem(),
    )
}

// c1: the entry's member takes the package, the section's type refuses it and the key table holds no
// section key of the name; without it nothing is rendered of it. A value that is empty, longer than
// a package id, a path or no text is refused, in the file by the start's check and through an
// instruction; the key is daily, and an instruction on one instance reaches it alone.
#[test]
fn sb_c1_an_instance_names_its_standby_package_and_the_section_none() {
    let member = json!({"standby_package": PACKAGE});
    serde_json::from_value::<InstanceIdleFile>(member.clone()).expect("the entry's member");
    serde_json::from_value::<IdleFile>(member.clone())
        .expect_err("the section has no standby package");
    assert!(
        find_row(STANDBY_PACKAGE).is_none(),
        "no section key of the name"
    );
    let key_a = instance_key(INSTANCE_A, STANDBY_PACKAGE);
    let key_b = instance_key(INSTANCE_B, STANDBY_PACKAGE);
    assert_eq!(ui_tier(&key_a), UiTier::Daily);

    let without = effective(&Value::Null);
    assert!(
        without
            .manifest()
            .parameters
            .iter()
            .all(|parameter| !parameter.key.ends_with(STANDBY_PACKAGE)),
        "a configuration without the key renders the rows it rendered before"
    );
    assert_eq!(without.standby_package(INSTANCE_A), Ok(None));

    let named = effective(&member);
    named.check(&context()).expect("the file passes");
    assert_eq!(
        named.standby_package(INSTANCE_A),
        Ok(Some(PACKAGE.to_owned()))
    );
    assert_eq!(named.standby_package(INSTANCE_B), Ok(None));
    assert_eq!(
        named.idle(INSTANCE_A),
        without.idle(INSTANCE_A),
        "no other idle key moves with it"
    );

    let long = "p".repeat(129);
    for text in ["", long.as_str(), "packs/neutral", "packs\\neutral", ".."] {
        let failure = effective(&json!({"standby_package": text}))
            .check(&context())
            .expect_err("no package id");
        assert_eq!(
            refusal(&failure),
            (
                ConfigCode::ConfigValueInvalid,
                key_a.as_str(),
                Some(ConfigValueProblem::OutOfRange)
            ),
            "{text:?} in the file"
        );
        let failure = without
            .apply(&[change(&key_a, Some(json!(text)))], &stamp(), &context())
            .expect_err("no package id");
        assert_eq!(
            refusal(&failure),
            (
                ConfigCode::ConfigValueInvalid,
                key_a.as_str(),
                Some(ConfigValueProblem::OutOfRange)
            ),
            "{text:?} through an instruction"
        );
    }
    let failure = rendered(&json!({"standby_package": 7})).expect_err("no text");
    assert_eq!(
        failure.problem(),
        Some(ConfigValueProblem::WrongType),
        "a number"
    );

    let set = without
        .apply(
            &[change(&key_b, Some(json!(PACKAGE)))],
            &stamp(),
            &context(),
        )
        .expect("the key is settable")
        .config;
    assert_eq!(
        set.value(&key_b),
        Some(&FactScalar::String(PACKAGE.to_owned()))
    );
    assert_eq!(set.standby_package(INSTANCE_A), Ok(None));
    let cleared = set
        .apply(&[change(&key_b, None)], &stamp(), &context())
        .expect("the key is cleared")
        .config;
    assert_eq!(cleared.manifest(), without.manifest());
}

// c2, the configuration's half: an instruction that names a package the caller judged unfit is
// refused on its key with `standby_package_unfit` and changes nothing; clearing the key is not
// asked; and a start restores a value whose package would be refused now, for the run's own check.
#[test]
fn sb_c2_an_unfit_package_is_refused_as_it_is_named_and_a_start_keeps_it() {
    let key = instance_key(INSTANCE_A, STANDBY_PACKAGE);
    let base = effective(&Value::Null);
    let judged = context().with_standby_refused(BTreeSet::from([key.clone()]));
    let failure = base
        .apply(&[change(&key, Some(json!(PACKAGE)))], &stamp(), &judged)
        .expect_err("the package is unfit");
    assert_eq!(
        refusal(&failure),
        (
            ConfigCode::ConfigValueInvalid,
            key.as_str(),
            Some(ConfigValueProblem::StandbyPackageUnfit)
        )
    );

    let set = base
        .apply(&[change(&key, Some(json!(PACKAGE)))], &stamp(), &context())
        .expect("a fit package")
        .config;
    set.apply(&[change(&key, None)], &stamp(), &judged)
        .expect("clearing it asks nothing of the package");

    let mut restarted = effective(&Value::Null);
    let notes = restarted
        .restore(&set.override_rows(), &judged)
        .expect("the rows are this build's");
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(
        restarted.standby_package(INSTANCE_A),
        Ok(Some(PACKAGE.to_owned())),
        "a start keeps the value"
    );
}
