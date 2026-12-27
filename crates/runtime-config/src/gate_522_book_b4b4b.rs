// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B4b-4b (`contracts/runtime-config.md`, "The `scheduling` section";
// `actingd-config` revision 77): the switch `scheduling.resource_book.spending`, default `false`, also
// per instance (`instance.<id>.scheduling.resource_book.spending`) defaulting to the section's and
// overriding it where the instance names its own, from the file and through an instruction; both
// settable, and in effect only where `scheduling.resource_book.enabled` is on for the instance.

use super::*;
use crate::scheduling::{RESOURCE_BOOK_ENABLED, RESOURCE_BOOK_SPENDING};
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
    let config = EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: render(scheduling, own_a),
    })
    .expect("every key is in the key table");
    config.check(&context()).expect("the file passes");
    config
}

// Both switches in effect for the instance: whether its book is read, and whether its rows may stand
// for the runs before them.
fn in_effect(config: &EffectiveConfig, instance: &str) -> (bool, bool) {
    (
        config
            .resource_book_enabled(instance)
            .expect("the first switch"),
        config
            .resource_book_spending(instance)
            .expect("the second switch"),
    )
}

// c1: off by default, for the section and for each instance. Turned on alone, in the file or by an
// instruction, for the section or for one instance, it does nothing: neither switch is in effect. With
// the first on as well it is, for the instance that names both and for one the section turns on; an
// instance's own `false` stands against the section's `true`. By an instruction it is turned on and off
// while the first stays on, and turning the first off turns both off, whatever this one says.
#[test]
fn book_b4b4_c1_the_switch_defaults_off_and_does_nothing_alone() {
    let parameters = render(json!({}), Value::Null);
    for key in [
        RESOURCE_BOOK_SPENDING.to_owned(),
        instance_key(INSTANCE_A, RESOURCE_BOOK_SPENDING),
        instance_key(INSTANCE_B, RESOURCE_BOOK_SPENDING),
    ] {
        let reported = parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("no parameter {key}"));
        assert_eq!(reported.value, FactScalar::Boolean(false), "{key}");
        assert_eq!(reported.source, ConfigParameterSource::Default, "{key}");
        assert!(reported.settable, "{key}");
    }
    let defaults = from_file(json!({}), Value::Null);
    assert_eq!(in_effect(&defaults, INSTANCE_A), (false, false));
    assert_eq!(
        defaults
            .scheduling()
            .map(|scheduling| scheduling.resource_book_spending),
        Ok(false)
    );

    let alone = json!({"resource_book": {"spending": true}});
    let both = json!({"resource_book": {"enabled": true, "spending": true}});
    let own_off = json!({"resource_book": {"spending": false}});
    for (case, scheduling, own_a, of_a, of_b) in [
        (
            "the section's alone",
            alone.clone(),
            Value::Null,
            (false, false),
            (false, false),
        ),
        (
            "A's alone",
            json!({}),
            alone.clone(),
            (false, false),
            (false, false),
        ),
        (
            "A's own both",
            json!({}),
            both.clone(),
            (true, true),
            (false, false),
        ),
        (
            "the section's both",
            both.clone(),
            Value::Null,
            (true, true),
            (true, true),
        ),
        (
            "the section's both, A's own off",
            both,
            own_off,
            (true, false),
            (true, true),
        ),
        (
            "the section's first, A's own second",
            json!({"resource_book": {"enabled": true}}),
            alone,
            (true, true),
            (true, false),
        ),
    ] {
        let config = from_file(scheduling, own_a);
        assert_eq!(in_effect(&config, INSTANCE_A), of_a, "{case}: A");
        assert_eq!(in_effect(&config, INSTANCE_B), of_b, "{case}: B");
    }

    let set = |config: &EffectiveConfig, key: &str, value: Option<Value>| {
        config
            .apply(
                &[ConfigSettingChange {
                    key: instance_key(INSTANCE_A, key),
                    value,
                }],
                &stamp(),
                &context(),
            )
            .expect("the key is settable")
            .config
    };
    let mut config = defaults;
    for (case, key, value, expected) in [
        (
            "alone",
            RESOURCE_BOOK_SPENDING,
            Some(json!(true)),
            (false, false),
        ),
        (
            "with the first",
            RESOURCE_BOOK_ENABLED,
            Some(json!(true)),
            (true, true),
        ),
        (
            "turned off",
            RESOURCE_BOOK_SPENDING,
            Some(json!(false)),
            (true, false),
        ),
        (
            "turned on again",
            RESOURCE_BOOK_SPENDING,
            Some(json!(true)),
            (true, true),
        ),
        (
            "the first turned off",
            RESOURCE_BOOK_ENABLED,
            Some(json!(false)),
            (false, false),
        ),
        (
            "the first back on",
            RESOURCE_BOOK_ENABLED,
            Some(json!(true)),
            (true, true),
        ),
        ("cleared", RESOURCE_BOOK_SPENDING, None, (true, false)),
    ] {
        config = set(&config, key, value);
        assert_eq!(in_effect(&config, INSTANCE_A), expected, "{case}");
        assert_eq!(in_effect(&config, INSTANCE_B), (false, false), "{case}: B");
    }
}

fn stamp() -> InstructionStamp {
    InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    }
}
