// SPDX-License-Identifier: AGPL-3.0-only

// What a window that takes the device over goes by (since 0.12.206; `contracts/runtime-config.md`, "The
// `live_view` section"; `contracts/live-view.md`, "Window control"; `actingd-config` revisions 84, 86 and
// 88): the seventeen keys `live_view.control.*`: their defaults in the shipped defaults file, of the first
// four the numbers the host had as constants before; their bounds, an iPhone's picture never so young
// that nothing could be pressed; the hold refused where the scheduler would not take it as a lease, and
// the frames of the video kept refused where they would be more than a window may keep, in the file and
// by an instruction alike.

use super::*;
use crate::live_view::{
    CONTROL_CHANGED_GESTURE_MAX_MS, CONTROL_HOLD_MS, CONTROL_IOS_PICTURE_MAX_AGE_MS,
    CONTROL_PICTURE_AFTER_MS, CONTROL_PICTURE_COARSE_STEP_MS, CONTROL_PICTURE_FINE_MS,
    CONTROL_PICTURE_FINE_STEP_MS, CONTROL_PICTURE_KEEP_MS, CONTROL_PICTURE_MAX_AGE_MS,
    CONTROL_PICTURE_QUEUE_MAX, CONTROL_PICTURE_STOP_WITHIN_MS, CONTROL_PRESENCE_ALONE_MS,
    CONTROL_PRESS_MARGIN_MS, CONTROL_REFRESHES_ALONE_MS, CONTROL_VIDEO_LAG_WINDOW_MS,
    CONTROL_VIDEO_MAX_LAG_MS, CONTROL_VIDEO_QUIET_MS,
};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, FactScalar, RuntimeConfigManifest,
};
use serde_json::{Value, json};

/// Each key, its bounds and its default.
const KEYS: [(&str, i64, i64, i64); 17] = [
    (CONTROL_HOLD_MS, 60_000, 1_800_000, 120_000),
    (CONTROL_REFRESHES_ALONE_MS, 0, 3_600_000, 300_000),
    (CONTROL_PICTURE_MAX_AGE_MS, 500, 30_000, 3_000),
    (CONTROL_IOS_PICTURE_MAX_AGE_MS, 4_000, 60_000, 10_000),
    (CONTROL_PRESENCE_ALONE_MS, 0, 3_600_000, 300_000),
    (CONTROL_VIDEO_MAX_LAG_MS, 200, 30_000, 3_000),
    (CONTROL_VIDEO_QUIET_MS, 200, 30_000, 3_000),
    (CONTROL_VIDEO_LAG_WINDOW_MS, 10_000, 3_600_000, 600_000),
    (CONTROL_CHANGED_GESTURE_MAX_MS, 0, 60_000, 3_000),
    (CONTROL_PICTURE_KEEP_MS, 0, 10_000, 3_000),
    (CONTROL_PICTURE_FINE_MS, 0, 3_000, 600),
    (CONTROL_PICTURE_FINE_STEP_MS, 10, 1_000, 50),
    (CONTROL_PICTURE_COARSE_STEP_MS, 20, 2_000, 200),
    (CONTROL_PICTURE_AFTER_MS, 0, 5_000, 400),
    (CONTROL_PICTURE_QUEUE_MAX, 1, 32, 8),
    (CONTROL_PICTURE_STOP_WITHIN_MS, 0, 9_000, 5_000),
    (CONTROL_PRESS_MARGIN_MS, 1_000, 10_000, 5_000),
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

/// The shipped settings.
const SHIPPED: LiveViewControlSettings = LiveViewControlSettings {
    hold_ms: 120_000,
    refreshes_alone_ms: 300_000,
    picture_max_age_ms: 3_000,
    ios_picture_max_age_ms: 10_000,
    presence_alone_ms: 300_000,
    video_max_lag_ms: 3_000,
    video_quiet_ms: 3_000,
    video_lag_window_ms: 600_000,
    changed_gesture_max_ms: 3_000,
    picture_keep_ms: 3_000,
    picture_fine_ms: 600,
    picture_fine_step_ms: 50,
    picture_coarse_step_ms: 200,
    picture_after_ms: 400,
    picture_queue_max: 8,
    picture_stop_within_ms: 5_000,
    press_margin_ms: 5_000,
};

#[test]
fn lv_control_c1_the_keys_default_to_the_shipped_numbers_and_are_settable() {
    let default = effective(json!({}));
    default
        .check(&context(HEARTBEAT_MS))
        .expect("the default passes");
    assert_eq!(control(&default), SHIPPED);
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
            // The shortest step over the shipped three seconds is more frames than a window keeps.
            let written = if (key, value) == (CONTROL_PICTURE_COARSE_STEP_MS, low) {
                json!({member(key): value, "picture_keep_ms": 1_000})
            } else {
                json!({member(key): value})
            };
            effective(written)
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
    const SLOW_HEARTBEAT_MS: u64 = 90_000;
    let slow = context(SLOW_HEARTBEAT_MS);
    for (hold_ms, taken) in [(60_000, false), (90_000, false), (90_001, true)] {
        let case = format!("{hold_ms} ms");
        let in_the_file = effective(json!({"hold_ms": hold_ms})).check(&slow);
        let set = effective(json!({}))
            .apply(&[change(CONTROL_HOLD_MS, json!(hold_ms))], &stamp(), &slow)
            .map(|applied| control(&applied.config).hold_ms);
        if taken {
            in_the_file.unwrap_or_else(|refused| panic!("{case}: {refused:?}"));
            assert_eq!(set.expect("a lease it takes"), 90_001, "{case}");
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
fn lv_control_c4_an_instruction_sets_each_key_and_is_held_to_the_same_bounds() {
    let base = effective(json!({}));
    let set = LiveViewControlSettings {
        hold_ms: 600_000,
        refreshes_alone_ms: 0,
        picture_max_age_ms: 8_000,
        ios_picture_max_age_ms: 20_000,
        presence_alone_ms: 0,
        video_max_lag_ms: 1_000,
        video_quiet_ms: 2_000,
        video_lag_window_ms: 60_000,
        changed_gesture_max_ms: 0,
        picture_keep_ms: 2_000,
        picture_fine_ms: 300,
        picture_fine_step_ms: 30,
        picture_coarse_step_ms: 100,
        picture_after_ms: 0,
        picture_queue_max: 4,
        picture_stop_within_ms: 0,
        press_margin_ms: 2_000,
    };
    let applied = base
        .apply(
            &[
                change(CONTROL_HOLD_MS, json!(set.hold_ms)),
                change(CONTROL_REFRESHES_ALONE_MS, json!(set.refreshes_alone_ms)),
                change(CONTROL_PICTURE_MAX_AGE_MS, json!(set.picture_max_age_ms)),
                change(
                    CONTROL_IOS_PICTURE_MAX_AGE_MS,
                    json!(set.ios_picture_max_age_ms),
                ),
                change(CONTROL_PRESENCE_ALONE_MS, json!(set.presence_alone_ms)),
                change(CONTROL_VIDEO_MAX_LAG_MS, json!(set.video_max_lag_ms)),
                change(CONTROL_VIDEO_QUIET_MS, json!(set.video_quiet_ms)),
                change(CONTROL_VIDEO_LAG_WINDOW_MS, json!(set.video_lag_window_ms)),
                change(
                    CONTROL_CHANGED_GESTURE_MAX_MS,
                    json!(set.changed_gesture_max_ms),
                ),
                change(CONTROL_PICTURE_KEEP_MS, json!(set.picture_keep_ms)),
                change(CONTROL_PICTURE_FINE_MS, json!(set.picture_fine_ms)),
                change(
                    CONTROL_PICTURE_FINE_STEP_MS,
                    json!(set.picture_fine_step_ms),
                ),
                change(
                    CONTROL_PICTURE_COARSE_STEP_MS,
                    json!(set.picture_coarse_step_ms),
                ),
                change(CONTROL_PICTURE_AFTER_MS, json!(set.picture_after_ms)),
                change(CONTROL_PICTURE_QUEUE_MAX, json!(set.picture_queue_max)),
                change(
                    CONTROL_PICTURE_STOP_WITHIN_MS,
                    json!(set.picture_stop_within_ms),
                ),
                change(CONTROL_PRESS_MARGIN_MS, json!(set.press_margin_ms)),
            ],
            &stamp(),
            &context(HEARTBEAT_MS),
        )
        .expect("each key is settable");
    assert!(applied.sections.contains("live_view"));
    assert_eq!(control(&applied.config), set);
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
        let held = match in_effect {
            FactScalar::DurationMs(ms) => i64::try_from(*ms).ok(),
            FactScalar::Integer(count) => Some(*count),
            _ => None,
        };
        assert_eq!(held, Some(default), "{key}: {in_effect:?}");
    }
}

#[test]
fn lv_control_c5_more_frames_than_a_window_may_keep_are_refused_in_the_file_and_when_set() {
    // Twelve steps of fifty milliseconds, then 9.4 seconds: 105 steps of 90, or 106 of 89.
    let at = context(HEARTBEAT_MS);
    for (coarse_step_ms, taken) in [(90, true), (89, false)] {
        let case = format!("steps of {coarse_step_ms} ms");
        let in_the_file = effective(json!({
            "picture_keep_ms": 10_000,
            "picture_coarse_step_ms": coarse_step_ms,
        }))
        .check(&at);
        let set = effective(json!({"picture_keep_ms": 10_000})).apply(
            &[change(
                CONTROL_PICTURE_COARSE_STEP_MS,
                json!(coarse_step_ms),
            )],
            &stamp(),
            &at,
        );
        if taken {
            in_the_file.unwrap_or_else(|refused| panic!("{case}: {refused:?}"));
            let applied = set.unwrap_or_else(|refused| panic!("{case}: {refused:?}"));
            assert_eq!(control(&applied.config).picture_coarse_step_ms, 90);
        } else {
            for refused in [
                in_the_file.expect_err("too many"),
                set.map(drop).expect_err("too many"),
            ] {
                assert_refused(
                    &refused,
                    CONTROL_PICTURE_KEEP_MS,
                    ConfigValueProblem::SectionCheck,
                    &case,
                );
            }
        }
    }
}
