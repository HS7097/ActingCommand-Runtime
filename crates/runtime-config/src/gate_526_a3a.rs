// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #526 A3a (`actingd-config` revision 58; `contracts/device-group.md`, "The configuration
// form" and "Device-level actions", row 3): a member of a device group of several may name
// `idle.action` `return_home` as it names `none`, since the idle check rests the device by its
// member in front; `close_app`, `auto` and `stop_emulator` stay refused there (`config_value_invalid`
// with `section_check` on the key that names the value), in the file at the check and through an
// instruction, nothing set. One test per word: c1 `return_home` (also the section's, where a member
// takes it), c2 `close_app`, c3 `auto`, c4 `stop_emulator`. The ids are made up; neutral fixtures
// only.

use super::*;
use actingcommand_contract::{ConfigSettingChange, RuntimeConfigManifest};
use serde_json::{Value, json};

/// Two members of the group `device.one`.
const FIRST: &str = "instance_4123456789abcdef0123456789abcdef";
const SECOND: &str = "instance_5123456789abcdef0123456789abcdef";
/// The defaults file's ladder profile without `emulator_restart` (MAPP-1), so that a member turns
/// no device-level action on by its ladder.
const PROFILE: &str = "without_emulator_restart";
/// `idle.return_home_min_gap_ms`'s default.
const HOME_MS: u64 = 600_000;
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

/// The two members of `device.one`, each with the profile without `emulator_restart`: the first
/// with its own idle action `first_action` (none: its entry names no `idle` member, so it takes the
/// section's), the second with `none`.
fn group(first_action: Option<&str>) -> EffectiveConfig {
    let member = |instance_id: &str, alias: &str, action: Option<&str>| {
        let mut entry = json!({
            "instance_id": instance_id,
            "alias": alias,
            "device_group": "device.one",
            "recovery_ladder_profile": PROFILE,
        });
        if let Some(action) = action {
            entry["idle"] = json!({"action": action});
        }
        entry
    };
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let parameters = render_parameters(
        &mechanism_rows(),
        &[FIRST.to_owned(), SECOND.to_owned()],
        &defaults,
        &json!({"instances": [
            member(FIRST, "neutral.a", first_action),
            member(SECOND, "neutral.b", Some("none")),
        ]}),
        &|_| None,
    )
    .expect("every key resolves");
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    })
    .expect("every key is in the key table")
}

/// `word` is refused on the first member, `section_check` on its own key: in the file at the
/// check, and through an instruction over its `none`, nothing set.
fn assert_refused_on_a_member(word: &str) {
    let key = instance_key(FIRST, idle::ACTION);
    let section_check = (
        ConfigCode::ConfigValueInvalid,
        key.as_str(),
        Some(ConfigValueProblem::SectionCheck),
    );
    let in_file = group(Some(word))
        .check(&context())
        .expect_err("a member names an idle action that closes or stops");
    assert_eq!(refusal(&in_file), section_check, "{word} in the file");

    let config = group(Some("none"));
    config
        .check(&context())
        .expect("members under none turn no device-level action on");
    let instructed = config
        .apply(&[change(&key, json!(word))], &stamp(), &context())
        .map(|_| ())
        .expect_err("the member would turn the idle action on");
    assert_eq!(
        refusal(&instructed),
        section_check,
        "{word} through an instruction"
    );
    assert!(config.override_rows().is_empty(), "{word}: nothing was set");
}

// c1: a member's own `return_home` passes the check in the file and turns no device-level action
// on, with the rest's default threshold; an instruction sets it over the member's `none`. Where a
// member takes the section's action, the defaults' `close_app` is refused on the section's key as
// before, and an instruction of the section's `return_home` passes.
#[test]
fn a3a_c1_a_member_takes_return_home_in_the_file_and_through_an_instruction() {
    let in_file = group(Some("return_home"));
    in_file
        .check(&context())
        .expect("a member under return_home turns no device-level action on");
    assert_eq!(in_file.device_action_in_effect(FIRST, &context()), Ok(None));
    assert_eq!(
        in_file.idle(FIRST).map(|config| config.action),
        Ok(IdleAction::ReturnHome(HOME_MS))
    );

    let instructed = group(Some("none"))
        .apply(
            &[change(
                &instance_key(FIRST, idle::ACTION),
                json!("return_home"),
            )],
            &stamp(),
            &context(),
        )
        .expect("an instruction sets it on a member")
        .config;
    assert_eq!(
        instructed.idle(FIRST).map(|config| config.action),
        Ok(IdleAction::ReturnHome(HOME_MS))
    );
    assert_eq!(
        instructed.device_action_in_effect(FIRST, &context()),
        Ok(None)
    );

    let section = group(None);
    let refused = section
        .check(&context())
        .expect_err("the member takes the defaults' close_app");
    assert_eq!(
        refusal(&refused),
        (
            ConfigCode::ConfigValueInvalid,
            idle::ACTION,
            Some(ConfigValueProblem::SectionCheck)
        )
    );
    let applied = section
        .apply(
            &[change(idle::ACTION, json!("return_home"))],
            &stamp(),
            &context(),
        )
        .expect("the section's return_home, which the member takes")
        .config;
    assert_eq!(applied.device_action_in_effect(FIRST, &context()), Ok(None));
    assert_eq!(
        applied.idle(FIRST).map(|config| config.action),
        Ok(IdleAction::ReturnHome(HOME_MS))
    );
}

// c2: `close_app` (the defaults' action) stays refused on a member.
#[test]
fn a3a_c2_a_member_is_refused_close_app() {
    assert_refused_on_a_member("close_app");
}

// c3: `auto` stays refused on a member.
#[test]
fn a3a_c3_a_member_is_refused_auto() {
    assert_refused_on_a_member("auto");
}

// c4: `stop_emulator` stays refused on a member.
#[test]
fn a3a_c4_a_member_is_refused_stop_emulator() {
    assert_refused_on_a_member("stop_emulator");
}
