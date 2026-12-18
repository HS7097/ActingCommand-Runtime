// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #526 A1 (`actingd-config` revision 57; `contracts/runtime-config.md`, "The `idle`
// section"): the value `return_home` of `idle.action`, `auto`'s rest alone. The closed vocabulary
// holds it after revision 56's four words, whose row refuses it (`out_of_range`, as a Runtime of
// revision 56 does); it parses for the section and for an instance, carrying the rest's threshold
// in effect, needs no `start_emulator`, is not held to `auto`'s order of the three gaps, and an
// instruction sets it (gate_526_a1 (a)). A member of a device group of several is refused it as
// every value but `none` (`section_check` on the key that names it), in the file and through an
// instruction, while an instance in no group takes it (gate_526_a1 (f)). Neutral fixtures only.

use super::*;
use crate::idle::{ACTION, ACTION_TOKENS, IdleAction, IdleConfig, RETURN_HOME_MIN_GAP_MS};
use actingcommand_contract::{
    ConfigParameter, ConfigSettingChange, FactScalar, RuntimeConfigManifest,
};
use serde_json::{Value, json};

const INSTANCE_A: &str = "instance_0123456789abcdef0123456789abcdef";
const INSTANCE_B: &str = "instance_fedcba9876543210fedcba9876543210";
/// Two members of the group `device.one`.
const FIRST: &str = "instance_1123456789abcdef0123456789abcdef";
const SECOND: &str = "instance_2123456789abcdef0123456789abcdef";
/// An instance in no group.
const LONE: &str = "instance_3123456789abcdef0123456789abcdef";
/// The defaults file's ladder profile without `emulator_restart` (MAPP-1), so that a member with
/// `idle.action` `none` turns no device-level action on.
const PROFILE: &str = "without_emulator_restart";
/// `idle.action`'s words at `actingd-config` revision 56, before this slice.
const REVISION_56_WORDS: &[&str] = &["none", "close_app", "stop_emulator", "auto"];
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

fn change(key: &str, value: Value) -> ConfigSettingChange {
    ConfigSettingChange {
        key: key.to_owned(),
        value: Some(value),
    }
}

fn refusal(failure: &ConfigFailure) -> (ConfigCode, &str, Option<ConfigValueProblem>) {
    (
        failure.failure_code(),
        failure.config_key(),
        failure.problem(),
    )
}

/// The rows a start renders over the shipped defaults from the file `file`, whose instances are
/// `ids`.
fn try_render(ids: &[&str], file: &Value) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    render_parameters(
        &mechanism_rows(),
        &ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>(),
        &DefaultsFile::shipped()
            .expect("the shipped defaults file parses")
            .1,
        file,
        &|_| None,
    )
}

fn effective(ids: &[&str], file: &Value) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: try_render(ids, file).expect("every key resolves"),
    })
    .expect("every key is in the key table")
}

/// Instances A and B with the section `idle`, A's entry adding the members of `own_a`.
fn from_file(idle: Value, own_a: Value) -> EffectiveConfig {
    let mut a = json!({"instance_id": INSTANCE_A, "alias": "node.a"});
    if let Value::Object(members) = own_a {
        for (name, member) in members {
            a[name] = member;
        }
    }
    let b = json!({"instance_id": INSTANCE_B, "alias": "node.b"});
    effective(
        &[INSTANCE_A, INSTANCE_B],
        &json!({"idle": idle, "instances": [a, b]}),
    )
}

/// The two members of `device.one` with the idle action `first_action` for the first and `none`
/// for the second, each with the profile without `emulator_restart`, and the lone instance with
/// the defaults.
fn group(first_action: &str) -> EffectiveConfig {
    let member = |instance_id: &str, alias: &str, action: &str| {
        json!({
            "instance_id": instance_id,
            "alias": alias,
            "device_group": "device.one",
            "idle": {"action": action},
            "recovery_ladder_profile": PROFILE,
        })
    };
    effective(
        &[FIRST, SECOND, LONE],
        &json!({"instances": [
            member(FIRST, "neutral.a", first_action),
            member(SECOND, "neutral.b", "none"),
            {"instance_id": LONE, "alias": "neutral.c"},
        ]}),
    )
}

// (a) The closed vocabulary holds `return_home` after revision 56's four words; the action's row
// with revision 56's words refuses it `out_of_range` as a Runtime of that revision does, and a word
// of neither is refused where it enters. The section's `return_home` carries the default rest
// threshold, an instance's its own (above `idle.min_gap_ms`: `auto`'s order is not asked of it),
// none needs `start_emulator`, its wake lead is none, and an instruction sets it on one instance.
#[test]
fn a1_c1_return_home_parses_and_revision_56_s_vocabulary_refuses_it() {
    assert_eq!(
        ACTION_TOKENS,
        ["none", "close_app", "stop_emulator", "auto", "return_home"]
    );
    assert_eq!(&ACTION_TOKENS[..4], REVISION_56_WORDS);
    let (row, _) = find_row(ACTION).expect("the action's row");
    assert_eq!(row.range, KeyRange::Tokens(ACTION_TOKENS));
    let revision_56 = KeyRow {
        range: KeyRange::Tokens(REVISION_56_WORDS),
        ..*row
    };
    let refused = parse_value(&revision_56, ACTION, &json!("return_home"))
        .expect_err("revision 56's vocabulary does not hold the word");
    assert_eq!(
        refusal(&refused),
        (
            ConfigCode::ConfigValueInvalid,
            ACTION,
            Some(ConfigValueProblem::OutOfRange)
        )
    );
    assert_eq!(
        parse_value(row, ACTION, &json!("return_home")),
        Ok(FactScalar::String("return_home".to_owned()))
    );
    let unknown = try_render(
        &[INSTANCE_A, INSTANCE_B],
        &json!({
            "idle": {"action": "rest_at_home"},
            "instances": [
                {"instance_id": INSTANCE_A, "alias": "node.a"},
                {"instance_id": INSTANCE_B, "alias": "node.b"}
            ]
        }),
    )
    .expect_err("a word outside the vocabulary");
    assert_eq!(
        refusal(&unknown),
        (
            ConfigCode::ConfigValueInvalid,
            ACTION,
            Some(ConfigValueProblem::OutOfRange)
        )
    );

    // The section's `return_home`: no instance names `start_emulator`, and the check passes.
    let section = from_file(json!({"action": "return_home"}), Value::Null);
    section
        .check(&context())
        .expect("return_home needs no configured emulator start");
    let expected = IdleConfig {
        action: IdleAction::ReturnHome(600_000),
        min_gap_ms: 1_800_000,
        close_app_wake_lead_ms: 300_000,
        stop_emulator_wake_lead_ms: 300_000,
    };
    assert_eq!(section.idle_section(), Ok(expected));
    assert_eq!(section.idle(INSTANCE_A), Ok(expected));
    assert_eq!(section.idle(INSTANCE_B), Ok(expected));
    assert_eq!(expected.action.as_str(), "return_home");
    assert_eq!(
        expected.wake_lead_ms(expected.action),
        0,
        "a rest owes no wake"
    );

    // Instance A's own `return_home` with its own threshold above its gap; B keeps the section's
    // `close_app`.
    let own = from_file(
        json!({}),
        json!({"idle": {"action": "return_home", "return_home_min_gap_ms": 3_600_000}}),
    );
    own.check(&context())
        .expect("auto's order of the three gaps is not asked of return_home");
    assert_eq!(
        own.idle(INSTANCE_A).map(|config| config.action),
        Ok(IdleAction::ReturnHome(3_600_000))
    );
    assert_eq!(
        own.idle(INSTANCE_B).map(|config| config.action),
        Ok(IdleAction::CloseApp)
    );

    // Through instructions: B's own action, then B's own threshold, reach B alone.
    let changed = own
        .apply(
            &[change(
                &instance_key(INSTANCE_B, ACTION),
                json!("return_home"),
            )],
            &stamp(),
            &context(),
        )
        .expect("the word is settable")
        .config;
    assert_eq!(
        changed.idle(INSTANCE_B).map(|config| config.action),
        Ok(IdleAction::ReturnHome(600_000))
    );
    let changed = changed
        .apply(
            &[change(
                &instance_key(INSTANCE_B, RETURN_HOME_MIN_GAP_MS),
                json!(900_000),
            )],
            &stamp(),
            &context(),
        )
        .expect("the threshold is settable")
        .config;
    assert_eq!(
        changed.idle(INSTANCE_B).map(|config| config.action),
        Ok(IdleAction::ReturnHome(900_000))
    );
    assert_eq!(
        changed.idle(INSTANCE_A).map(|config| config.action),
        Ok(IdleAction::ReturnHome(3_600_000))
    );
}

// (f) A member of a device group of several is refused `return_home` as it is refused every value
// but `none`: in the file at the check, and through an instruction, `config_value_invalid`
// (`section_check`) on the member's own key, nothing set; the same instruction on the instance in
// no group passes.
#[test]
fn a1_c2_a_device_group_member_is_refused_return_home_and_a_lone_instance_takes_it() {
    let refused_key = instance_key(FIRST, ACTION);
    let section_check = (
        ConfigCode::ConfigValueInvalid,
        refused_key.as_str(),
        Some(ConfigValueProblem::SectionCheck),
    );

    let in_file = group("return_home");
    let refused = in_file
        .check(&context())
        .expect_err("a member names an idle action other than none");
    assert_eq!(refusal(&refused), section_check);

    let config = group("none");
    config
        .check(&context())
        .expect("a group of several that turns no device-level action on passes");
    let refused = config
        .apply(
            &[change(&refused_key, json!("return_home"))],
            &stamp(),
            &context(),
        )
        .map(|_| ())
        .expect_err("the member would turn the idle action on");
    assert_eq!(refusal(&refused), section_check);
    assert!(config.override_rows().is_empty(), "nothing was set");

    let lone = config
        .apply(
            &[change(&instance_key(LONE, ACTION), json!("return_home"))],
            &stamp(),
            &context(),
        )
        .expect("an instance in no group takes it")
        .config;
    assert_eq!(
        lone.idle(LONE).map(|config| config.action),
        Ok(IdleAction::ReturnHome(600_000))
    );
}
