// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 NAMED-TAP (`actingd-config` 56; `contracts/runtime-config.md`, "The `named_tap`
// section"): `named_tap.allowed_application_ids` parses as a list of Android package names,
// defaults to `[]` from the defaults file and allows nothing then; a value that is no list, an
// entry that is no string, a malformed entry, seventeen entries and an entry listed twice are
// refused (`config_value_invalid` naming the key), sixteen pass; an entry equal to a configured
// instance's application is refused at actingd's assembly (`section_check`); and no instruction
// may change it (`config_key_not_settable`), so the list in effect stays the file's. The ids are
// made up.

use super::*;
use crate::named_tap::{ALLOWED_APPLICATION_IDS, MAX_ALLOWED_APPLICATION_IDS};
use actingcommand_contract::{ConfigSettingChange, RuntimeConfigManifest};
use serde_json::{Value, json};

const DIALOG: &str = "com.example.dialog";
const OTHER_DIALOG: &str = "com.example.prompt";

const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};

fn context() -> CheckContext {
    CheckContext::new(5_000, DEVICE)
}

// The configuration a start renders from `file`, over the shipped defaults.
fn effective(file: Value) -> EffectiveConfig {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &[], &defaults, &file, &|_| None)
        .expect("every key resolves");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    })
    .expect("the configuration in effect")
}

fn section(ids: Value) -> Value {
    json!({"named_tap": {"allowed_application_ids": ids}})
}

/// `count` made-up packages.
fn packages(count: usize) -> Value {
    Value::Array(
        (0..count)
            .map(|index| json!(format!("com.example.p{index}")))
            .collect(),
    )
}

#[test]
fn named_tap_k1_the_list_parses_defaults_to_empty_and_is_not_settable() {
    // Default: no package, from the defaults file; the parameter row is not settable.
    let default = effective(json!({}));
    default.check(&context()).expect("the default passes");
    let allowlist = default.named_tap().expect("the section in effect");
    assert!(allowlist.allowed_application_ids.is_empty());
    assert!(!allowlist.allows(DIALOG));
    let parameter = default
        .manifest()
        .parameters
        .into_iter()
        .find(|parameter| parameter.key == ALLOWED_APPLICATION_IDS)
        .expect("the parameter row");
    assert!(!parameter.settable);
    assert_eq!(
        parameter.source,
        actingcommand_contract::ConfigParameterSource::Default
    );

    // Listed packages, compared for equality only.
    let listed = effective(section(json!([DIALOG, OTHER_DIALOG])));
    listed.check(&context()).expect("two packages pass");
    let allowlist = listed.named_tap().expect("the section in effect");
    assert_eq!(allowlist.allowed_application_ids, [DIALOG, OTHER_DIALOG]);
    assert!(allowlist.allows(DIALOG) && allowlist.allows(OTHER_DIALOG));
    assert!(!allowlist.allows("com.example"));
    assert!(!allowlist.allows("com.example.dialog.x"));

    // Refusals, each naming the key.
    for (ids, problem) in [
        (json!("com.example.dialog"), ConfigValueProblem::WrongType),
        (json!([7]), ConfigValueProblem::WrongType),
        (json!(["dialog"]), ConfigValueProblem::OutOfRange),
        (json!(["com..dialog"]), ConfigValueProblem::OutOfRange),
        (json!(["1com.dialog"]), ConfigValueProblem::OutOfRange),
        (
            json!(["com.example-dialog"]),
            ConfigValueProblem::OutOfRange,
        ),
        (json!([""]), ConfigValueProblem::OutOfRange),
        (
            packages(MAX_ALLOWED_APPLICATION_IDS + 1),
            ConfigValueProblem::OutOfRange,
        ),
        (json!([DIALOG, DIALOG]), ConfigValueProblem::SectionCheck),
    ] {
        let config = if ids.is_array() {
            effective(section(ids.clone()))
        } else {
            // A value that is no list is refused where the file layer reads it.
            let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
            let refused = render_parameters(
                &mechanism_rows(),
                &[],
                &defaults,
                &section(ids.clone()),
                &|_| None,
            )
            .expect_err("a value that is no list");
            assert_eq!(refused.failure_code(), ConfigCode::ConfigValueInvalid);
            assert_eq!(refused.config_key(), ALLOWED_APPLICATION_IDS);
            assert_eq!(refused.problem(), Some(problem), "{ids}");
            continue;
        };
        let refused = config
            .check(&context())
            .expect_err("a broken named tap list is refused");
        assert_eq!(
            refused.failure_code(),
            ConfigCode::ConfigValueInvalid,
            "{ids}"
        );
        assert_eq!(refused.config_key(), ALLOWED_APPLICATION_IDS, "{ids}");
        assert_eq!(refused.problem(), Some(problem), "{ids}");
    }
    effective(section(packages(MAX_ALLOWED_APPLICATION_IDS)))
        .check(&context())
        .expect("sixteen packages pass");

    // No entry is a configured instance's own application (actingd's assembly reads them).
    let allowlist = listed.named_tap().expect("the section in effect");
    allowlist
        .refuse_instance_applications(["neutral.application"])
        .expect("an instance whose application is no listed package");
    let refused = allowlist
        .refuse_instance_applications(["neutral.application", OTHER_DIALOG])
        .expect_err("an instance whose application is a listed package");
    assert_eq!(refused.config_key(), ALLOWED_APPLICATION_IDS);
    assert_eq!(refused.problem(), Some(ConfigValueProblem::SectionCheck));

    // No instruction changes it, not even to empty it; the list in effect stays the file's.
    for value in [json!([DIALOG, "com.example.third"]), json!([])] {
        let refused = listed
            .apply(
                &[ConfigSettingChange {
                    key: ALLOWED_APPLICATION_IDS.to_owned(),
                    value: Some(value.clone()),
                }],
                &InstructionStamp {
                    set_unix_ms: 1,
                    set_in_owner_epoch: "epoch".to_owned(),
                    request_id: "request".to_owned(),
                    channel: None,
                },
                &context(),
            )
            .expect_err("the named tap list is not settable");
        assert_eq!(
            refused.failure_code(),
            ConfigCode::ConfigKeyNotSettable,
            "{value}"
        );
        assert_eq!(refused.config_key(), ALLOWED_APPLICATION_IDS, "{value}");
    }
    assert_eq!(
        listed
            .named_tap()
            .expect("the section in effect")
            .allowed_application_ids,
        [DIALOG, OTHER_DIALOG]
    );
}
