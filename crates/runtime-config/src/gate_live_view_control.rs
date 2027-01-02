// SPDX-License-Identifier: AGPL-3.0-only

// What a window that takes the device over goes by (since 0.12.206; `contracts/runtime-config.md`, "The
// `live_view` section"; `contracts/live-view.md`, "Window control"; `actingd-config` revision 84): the
// four keys `live_view.control.*`: their defaults in the shipped defaults file, the numbers the host
// had as constants before; their bounds, an iPhone's picture never so young that nothing could be
// pressed; the hold refused where the scheduler would not take it as a lease, in the file and by an
// instruction alike.

use super::*;
use crate::live_view::{
    CONTROL_HOLD_MS, CONTROL_IOS_PICTURE_MAX_AGE_MS, CONTROL_PICTURE_MAX_AGE_MS,
    CONTROL_REFRESHES_ALONE_MS,
};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, FactScalar, RuntimeConfigManifest,
};
use serde_json::{Value, json};

/// Each key, its bounds and its default.
const KEYS: [(&str, i64, i64, i64); 4] = [
    (CONTROL_HOLD_MS, 10_000, 1_800_000, 120_000),
    (CONTROL_REFRESHES_ALONE_MS, 0, 3_600_000, 300_000),
    (CONTROL_PICTURE_MAX_AGE_MS, 500, 30_000, 3_000),
    (CONTROL_IOS_PICTURE_MAX_AGE_MS, 4_000, 60_000, 10_000),
];
const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};

/// The check's facts where the scheduler's heartbeat bound is `heartbeat_ms`.
fn context(heartbeat_ms: u64) -> CheckContext {
    CheckContext::new(heartbeat_ms, DEVICE)
}

/// The heartbeat bound of the scheduler's defaults.
const HEARTBEAT_MS: u64 = 5_000;

fn stamp() -> InstructionStamp {
    InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    }
}

/// The rows a start renders from a file whose `live_view` section holds `written` as its `control`,
/// over the shipped defaults.
fn render(written: Value) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({"live_view": {"control": written}}),
        &|_| None,
    )?;
    annotate_settable(&mut parameters)?;
    Ok(parameters)
}

fn effective(written: Value) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: render(written).expect("every key resolves"),
    })
    .expect("every key is in the key table")
}

fn control(config: &EffectiveConfig) -> LiveViewControlSettings {
    config.live_view().expect("the section in effect").control
}

fn change(key: &str, value: Value) -> ConfigSettingChange {
    ConfigSettingChange {
        key: key.to_owned(),
        value: Some(value),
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

/// The member of `key` under `control`.
fn member(key: &str) -> &str {
    key.rsplit('.').next().expect("a key's last segment")
}

#[test]
fn lv_control_c1_the_four_keys_default_to_the_numbers_the_host_had_and_are_settable() {
    let default = effective(json!({}));
    default
        .check(&context(HEARTBEAT_MS))
        .expect("the default passes");
    assert_eq!(
        control(&default),
        LiveViewControlSettings {
            hold_ms: 120_000,
            refreshes_alone_ms: 300_000,
            picture_max_age_ms: 3_000,
            ios_picture_max_age_ms: 10_000,
        }
    );
    let parameters = default.manifest().parameters;
    for (key, _, _, _) in KEYS {
        let parameter = parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("the row of {key}"));
        assert!(parameter.settable, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
    }
}

#[test]
fn lv_control_c2_each_key_keeps_its_bounds_and_an_iphones_picture_leaves_time_to_press() {
    for (key, low, high, _) in KEYS {
        for value in [low, high] {
            effective(json!({member(key): value}))
                .check(&context(HEARTBEAT_MS))
                .unwrap_or_else(|refused| panic!("{key} {value}: {refused:?}"));
        }
        for value in [low - 1, high + 1] {
            let refused = render(json!({member(key): value})).expect_err("past a bound");
            assert_refused(&refused, key, ConfigValueProblem::OutOfRange, key);
        }
        let refused = render(json!({member(key): "7"})).expect_err("a text");
        assert_refused(&refused, key, ConfigValueProblem::WrongType, key);
    }
    // A gesture's program may take three seconds before its press: an age of that or less would
    // leave none to press in.
    for age_ms in [0, 2_999, 3_000] {
        let refused =
            render(json!({"ios_picture_max_age_ms": age_ms})).expect_err("no time to press");
        assert_refused(
            &refused,
            CONTROL_IOS_PICTURE_MAX_AGE_MS,
            ConfigValueProblem::OutOfRange,
            &format!("{age_ms} ms"),
        );
    }
}

#[test]
fn lv_control_c3_a_hold_the_scheduler_takes_as_no_lease_is_refused_in_the_file_and_when_set() {
    // Within the key's own range, and not above this scheduler's heartbeat bound.
    const SLOW_HEARTBEAT_MS: u64 = 30_000;
    let slow = context(SLOW_HEARTBEAT_MS);
    for (hold_ms, taken) in [(10_000, false), (30_000, false), (30_001, true)] {
        let case = format!("{hold_ms} ms");
        let in_the_file = effective(json!({"hold_ms": hold_ms})).check(&slow);
        let set = effective(json!({}))
            .apply(&[change(CONTROL_HOLD_MS, json!(hold_ms))], &stamp(), &slow)
            .map(|applied| control(&applied.config).hold_ms);
        if taken {
            in_the_file.unwrap_or_else(|refused| panic!("{case}: {refused:?}"));
            assert_eq!(set.expect("a lease it takes"), 30_001, "{case}");
        } else {
            for refused in [
                in_the_file.expect_err("no lease"),
                set.expect_err("no lease"),
            ] {
                assert_refused(
                    &refused,
                    CONTROL_HOLD_MS,
                    ConfigValueProblem::SectionCheck,
                    &case,
                );
            }
        }
    }
}

#[test]
fn lv_control_c4_an_instruction_sets_the_four_keys_and_is_held_to_the_same_bounds() {
    let base = effective(json!({}));
    let applied = base
        .apply(
            &[
                change(CONTROL_HOLD_MS, json!(600_000)),
                change(CONTROL_REFRESHES_ALONE_MS, json!(0)),
                change(CONTROL_PICTURE_MAX_AGE_MS, json!(8_000)),
                change(CONTROL_IOS_PICTURE_MAX_AGE_MS, json!(20_000)),
            ],
            &stamp(),
            &context(HEARTBEAT_MS),
        )
        .expect("each key is settable");
    assert!(applied.sections.contains("live_view"));
    assert_eq!(
        control(&applied.config),
        LiveViewControlSettings {
            hold_ms: 600_000,
            refreshes_alone_ms: 0,
            picture_max_age_ms: 8_000,
            ios_picture_max_age_ms: 20_000,
        }
    );
    for (key, low, high, default) in KEYS {
        for value in [low - 1, high + 1] {
            let refused = base
                .apply(
                    &[change(key, json!(value))],
                    &stamp(),
                    &context(HEARTBEAT_MS),
                )
                .expect_err("past a bound");
            assert_refused(&refused, key, ConfigValueProblem::OutOfRange, key);
        }
        let in_effect = base.value(key).expect("the row");
        assert!(
            matches!(in_effect, FactScalar::DurationMs(ms) if i64::try_from(*ms) == Ok(default)),
            "{key}: {in_effect:?}"
        );
    }
}
