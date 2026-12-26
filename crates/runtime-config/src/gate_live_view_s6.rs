// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S6 (`contracts/runtime-config.md`, "The `live_view` section";
// `actingd-config` revision 63; the coordinator's rulings of 12-20 on S6, items 3 and 4): the five
// keys of the stream the Runtime manages for the views, `live_view.display_stream.*`: their
// defaults in the shipped defaults file, their bounds, the refusals of the list of applications,
// and each set by an instruction while the Runtime runs. Since 0.12.190 an entry that never gets a
// stream is named by a warning, and refused by nothing. The aliases are made up.

use super::*;
use crate::live_view::{
    DISPLAY_STREAM_INSTANCES, DISPLAY_STREAM_LINGER_MS, DISPLAY_STREAM_MAX_FPS,
    DISPLAY_STREAM_RETRY_MS, DISPLAY_STREAM_VIDEO_BIT_RATE, MAX_DISPLAY_STREAM_INSTANCES,
};
use actingcommand_contract::outcome::Category;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, RuntimeConfigManifest,
};
use serde_json::{Value, json};

const KEYS: [&str; 5] = [
    DISPLAY_STREAM_INSTANCES,
    DISPLAY_STREAM_VIDEO_BIT_RATE,
    DISPLAY_STREAM_MAX_FPS,
    DISPLAY_STREAM_RETRY_MS,
    DISPLAY_STREAM_LINGER_MS,
];
/// Each number's key and its bounds.
const NUMBERS: [(&str, i64, i64); 4] = [
    (DISPLAY_STREAM_VIDEO_BIT_RATE, 100_000, 100_000_000),
    (DISPLAY_STREAM_MAX_FPS, 1, 60),
    (DISPLAY_STREAM_RETRY_MS, 1_000, 3_600_000),
    (DISPLAY_STREAM_LINGER_MS, 0, 600_000),
];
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

/// The rows a start renders from a file whose `live_view` section holds `written` as its
/// `display_stream`, over the shipped defaults.
fn render(written: Value) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({"live_view": {"display_stream": written}}),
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

/// The member of `key` under `display_stream`.
fn member(key: &str) -> &str {
    key.rsplit('.').next().expect("a key's last segment")
}

/// `count` made-up aliases.
fn aliases(count: usize) -> Value {
    Value::Array(
        (0..count)
            .map(|index| json!(format!("node.{index}")))
            .collect(),
    )
}

#[test]
fn s6_c1_the_five_keys_default_to_no_application_and_are_settable() {
    let default = effective(json!({}));
    default.check(&context()).expect("the default passes");
    let stream = default
        .live_view()
        .expect("the section in effect")
        .display_stream;
    assert_eq!(
        stream,
        LiveViewDisplayStream {
            instances: Vec::new(),
            video_bit_rate: 8_000_000,
            max_fps: 60,
            retry_ms: 30_000,
            linger_ms: 5_000,
        }
    );
    let parameters = default.manifest().parameters;
    for key in KEYS {
        let parameter = parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("the row of {key}"));
        assert!(parameter.settable, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
    }
}

#[test]
fn s6_c2_each_number_keeps_its_bounds_and_the_list_its_shape() {
    for (key, low, high) in NUMBERS {
        for value in [low, high] {
            effective(json!({member(key): value}))
                .check(&context())
                .unwrap_or_else(|refused| panic!("{key} {value}: {refused:?}"));
        }
        for value in [low - 1, high + 1] {
            let refused = render(json!({member(key): value})).expect_err("past a bound");
            assert_refused(&refused, key, ConfigValueProblem::OutOfRange, key);
        }
        let refused = render(json!({member(key): "7"})).expect_err("a text");
        assert_refused(&refused, key, ConfigValueProblem::WrongType, key);
    }

    let listed = effective(json!({"instances": ["node.a", "node.b"]}));
    listed.check(&context()).expect("two applications pass");
    assert_eq!(
        listed
            .live_view()
            .expect("the section in effect")
            .display_stream
            .instances,
        ["node.a", "node.b"]
    );
    effective(json!({"instances": aliases(MAX_DISPLAY_STREAM_INSTANCES)}))
        .check(&context())
        .expect("the most applications pass");
    for (case, written, problem) in [
        (
            "an entry that is no string",
            json!([7]),
            ConfigValueProblem::WrongType,
        ),
        (
            "an empty alias",
            json!([""]),
            ConfigValueProblem::OutOfRange,
        ),
        (
            "one application too many",
            aliases(MAX_DISPLAY_STREAM_INSTANCES + 1),
            ConfigValueProblem::OutOfRange,
        ),
        (
            "an application twice",
            json!(["node.a", "node.a"]),
            ConfigValueProblem::SectionCheck,
        ),
    ] {
        let refused = effective(json!({ "instances": written }))
            .check(&context())
            .expect_err(case);
        assert_refused(&refused, DISPLAY_STREAM_INSTANCES, problem, case);
    }
    // A value that is no list is refused where the file layer reads it.
    let refused = render(json!({"instances": "node.a"})).expect_err("no list");
    assert_refused(
        &refused,
        DISPLAY_STREAM_INSTANCES,
        ConfigValueProblem::WrongType,
        "no list",
    );
}

#[test]
fn s6_c3_an_instruction_sets_the_five_keys_and_is_held_to_the_same_checks() {
    let base = effective(json!({}));
    let applied = base
        .apply(
            &[
                change(DISPLAY_STREAM_INSTANCES, json!(["node.a"])),
                change(DISPLAY_STREAM_VIDEO_BIT_RATE, json!(4_000_000)),
                change(DISPLAY_STREAM_MAX_FPS, json!(30)),
                change(DISPLAY_STREAM_RETRY_MS, json!(10_000)),
                change(DISPLAY_STREAM_LINGER_MS, json!(0)),
            ],
            &stamp(),
            &context(),
        )
        .expect("each key is settable");
    assert!(applied.sections.contains("live_view"));
    assert_eq!(
        applied
            .config
            .live_view()
            .expect("the section in effect")
            .display_stream,
        LiveViewDisplayStream {
            instances: vec!["node.a".to_owned()],
            video_bit_rate: 4_000_000,
            max_fps: 30,
            retry_ms: 10_000,
            linger_ms: 0,
        }
    );
    for (case, key, value, problem) in [
        (
            "a frame rate past 60",
            DISPLAY_STREAM_MAX_FPS,
            json!(61),
            ConfigValueProblem::OutOfRange,
        ),
        (
            "an application twice",
            DISPLAY_STREAM_INSTANCES,
            json!(["node.a", "node.a"]),
            ConfigValueProblem::SectionCheck,
        ),
    ] {
        let refused = base
            .apply(&[change(key, value)], &stamp(), &context())
            .expect_err(case);
        assert_refused(&refused, key, problem, case);
    }
}

#[test]
fn s6_c4_an_entry_that_never_gets_a_stream_is_a_warning_with_why_and_the_list_passes() {
    let stream = |written: Value| {
        let config = effective(written);
        config.check(&context()).expect("nothing is refused");
        config
            .live_view()
            .expect("the section in effect")
            .display_stream
    };
    let on_emulator = |alias: &str| match alias {
        "node.a" => Some(true),
        "node.phone" => Some(false),
        _ => None,
    };
    let warnings = stream(json!({"instances": ["node.phone", "node.a", "node.gone"]}))
        .unusable_instances(&on_emulator);
    for warning in &warnings {
        assert_eq!(
            warning.code().as_str(),
            "config_live_view_stream_instance_unusable"
        );
        assert_eq!(warning.category(), Category::Warning);
    }
    let named = warnings
        .iter()
        .map(|warning| Value::Object(warning.values().clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        named,
        [
            json!({
                "config_key": DISPLAY_STREAM_INSTANCES,
                "alias": "node.phone",
                "config_value_problem": "emulator_required",
            }),
            json!({
                "config_key": DISPLAY_STREAM_INSTANCES,
                "alias": "node.gone",
                "config_value_problem": "instance_unknown",
            }),
        ]
    );
    assert!(
        stream(json!({}))
            .unusable_instances(&on_emulator)
            .is_empty()
    );
}
