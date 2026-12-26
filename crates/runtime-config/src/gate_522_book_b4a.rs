// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4a-3 (the coordinator's rulings of 12-26; `contracts/runtime-config.md`, "The
// `scheduling` section"; `actingd-config` revision 65): the switch `scheduling.resource_book.enabled`,
// default `false`, also per instance (`instance.<id>.scheduling.resource_book.enabled`) defaulting to
// the section's and overriding it where the instance names its own, from the file and through an
// instruction; both settable.

use super::*;
use crate::scheduling::RESOURCE_BOOK_ENABLED;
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

// The rows a start renders from a file of `scheduling` and, for instance A, its own `scheduling`
// member; instance B names none.
fn render(scheduling: Value, own_a: Value) -> Vec<ConfigParameter> {
    let mut a = json!({"instance_id": INSTANCE_A, "alias": "node.a"});
    if !own_a.is_null() {
        a["scheduling"] = own_a;
    }
    let b = json!({"instance_id": INSTANCE_B, "alias": "node.b"});
    render_parameters(
        &mechanism_rows(),
        &[INSTANCE_A.to_owned(), INSTANCE_B.to_owned()],
        &DefaultsFile::shipped()
            .expect("the shipped defaults file parses")
            .1,
        &json!({"scheduling": scheduling, "instances": [a, b]}),
        &|_| None,
    )
    .expect("every key resolves")
}

fn from_file(scheduling: Value, own_a: Value) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: render(scheduling, own_a),
    })
    .expect("every key is in the key table")
}

fn stamp() -> InstructionStamp {
    InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    }
}

// c1: no instance's book is read by default; the file turns it on for one instance or for the
// section; an instruction turns it on for one instance alone, and clearing it returns the instance
// to the section's.
#[test]
fn book_b4a_c1_the_switch_defaults_off_and_an_instance_overrides_it() {
    let parameters = render(json!({}), Value::Null);
    let reported = |key: &str| {
        parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("no parameter {key}"))
    };
    let section = reported(RESOURCE_BOOK_ENABLED);
    assert_eq!(section.value, FactScalar::Boolean(false));
    assert_eq!(section.source, ConfigParameterSource::Default);
    assert!(section.settable);
    for instance in [INSTANCE_A, INSTANCE_B] {
        let own = reported(&instance_key(instance, RESOURCE_BOOK_ENABLED));
        assert_eq!(own.value, FactScalar::Boolean(false), "{instance}");
        assert_eq!(own.source, ConfigParameterSource::Default, "{instance}");
        assert!(own.settable, "{instance}");
    }
    let defaults = from_file(json!({}), Value::Null);
    defaults.check(&context()).expect("the defaults pass");
    assert_eq!(defaults.resource_book_enabled(INSTANCE_A), Ok(false));
    assert_eq!(
        defaults
            .scheduling()
            .map(|scheduling| scheduling.resource_book_enabled),
        Ok(false)
    );

    // The file: A turns it on for itself; the section's switch on reaches B, while A's own off
    // stays off.
    let own_on = from_file(json!({}), json!({"resource_book": {"enabled": true}}));
    own_on
        .check(&context())
        .expect("an instance's own key passes");
    assert_eq!(own_on.resource_book_enabled(INSTANCE_A), Ok(true));
    assert_eq!(own_on.resource_book_enabled(INSTANCE_B), Ok(false));
    let section_on = from_file(
        json!({"resource_book": {"enabled": true}}),
        json!({"resource_book": {"enabled": false}}),
    );
    section_on
        .check(&context())
        .expect("the section's key passes");
    assert_eq!(section_on.resource_book_enabled(INSTANCE_A), Ok(false));
    assert_eq!(section_on.resource_book_enabled(INSTANCE_B), Ok(true));

    // Through an instruction: A's own switch on, B keeps the section's; cleared, A keeps it too.
    let set = |config: &EffectiveConfig, value: Option<Value>| {
        config
            .apply(
                &[ConfigSettingChange {
                    key: instance_key(INSTANCE_A, RESOURCE_BOOK_ENABLED),
                    value,
                }],
                &stamp(),
                &context(),
            )
            .expect("the key is settable")
            .config
    };
    let changed = set(&defaults, Some(json!(true)));
    assert_eq!(changed.resource_book_enabled(INSTANCE_A), Ok(true));
    assert_eq!(changed.resource_book_enabled(INSTANCE_B), Ok(false));
    let cleared = set(&changed, None);
    assert_eq!(cleared.resource_book_enabled(INSTANCE_A), Ok(false));
}
