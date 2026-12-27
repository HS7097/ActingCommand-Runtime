// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 (`contracts/runtime-config.md`, Key table; since 0.12.197): five keys a start read
// once may change while the Runtime runs: the frame classes' two dedup switches, the two capacity
// thresholds and the performance monitor's sampling period. Each is reported settable; an
// instruction's value is the one in effect, clearing it leaves the file's; a configuration that
// carries none of them (a host started without actingd's manifest) has none in effect. The
// thresholds are checked as a pair whichever was set, a sampling period against the windows that
// must hold one, and a value outside a key's range or type is refused; the value in effect stays.

use super::*;
use crate::capacity_thresholds::{HARD_BYTES, SOFT_BYTES};
use crate::frame_retention::{DEDUP_ERROR, DEDUP_LAB};
use crate::performance::monitor::{CONTEXT_WINDOW_MS, SAMPLE_INTERVAL_MS};
use actingcommand_contract::{
    CapacityThresholds, ConfigParameter, ConfigParameterSource, ConfigSettingChange, FactScalar,
    RuntimeConfigManifest,
};
use serde_json::{Value, json};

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

// The file layer actingd's assembly reports: the four keys it parses itself, and the period.
fn manifest() -> RuntimeConfigManifest {
    let mut parameters = [
        (DEDUP_ERROR, FactScalar::Boolean(true)),
        (DEDUP_LAB, FactScalar::Boolean(false)),
        (HARD_BYTES, FactScalar::Integer(100)),
        (SOFT_BYTES, FactScalar::Integer(200)),
        (SAMPLE_INTERVAL_MS, FactScalar::DurationMs(2_000)),
        (CONTEXT_WINDOW_MS, FactScalar::DurationMs(4_000)),
    ]
    .into_iter()
    .map(|(key, value)| ConfigParameter {
        key: key.to_owned(),
        value,
        source: ConfigParameterSource::Default,
        settable: false,
    })
    .collect::<Vec<_>>();
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

fn file_layer() -> EffectiveConfig {
    let effective = EffectiveConfig::from_manifest(&manifest()).expect("the file layer");
    effective.check(&context()).expect("the file layer passes");
    effective
}

fn pair(hard_bytes: u64, soft_bytes: u64) -> Result<Option<CapacityThresholds>, ConfigFailure> {
    Ok(Some(CapacityThresholds {
        hard_bytes,
        soft_bytes,
    }))
}

#[test]
fn hot2_the_five_keys_are_settable_and_an_instruction_is_in_effect_until_it_is_cleared() {
    // Reported settable; a neighbour of the sampling period still is not.
    for parameter in manifest().parameters {
        assert_eq!(
            parameter.settable,
            parameter.key != CONTEXT_WINDOW_MS,
            "{}",
            parameter.key
        );
    }
    let file = file_layer();
    assert_eq!(file.frame_retention_dedup(), Ok((Some(true), Some(false))));
    assert_eq!(file.capacity_thresholds(), pair(100, 200));
    assert_eq!(file.performance_sample_interval_ms(), Ok(Some(2_000)));

    // All in one request, in effect at once.
    let set = file
        .apply(
            &[
                change(DEDUP_ERROR, Some(json!(false))),
                change(DEDUP_LAB, Some(json!(true))),
                change(HARD_BYTES, Some(json!(300))),
                change(SOFT_BYTES, Some(json!(400))),
                change(SAMPLE_INTERVAL_MS, Some(json!(4_000))),
            ],
            &stamp(),
            &context(),
        )
        .expect("five values that fit")
        .config;
    assert_eq!(set.frame_retention_dedup(), Ok((Some(false), Some(true))));
    assert_eq!(set.capacity_thresholds(), pair(300, 400));
    assert_eq!(set.performance_sample_interval_ms(), Ok(Some(4_000)));

    // A start over the same file restores them.
    let mut restarted = file_layer();
    assert_eq!(
        restarted.restore(&set.override_rows(), &context()),
        Ok(Vec::new())
    );
    assert_eq!(
        restarted.frame_retention_dedup(),
        Ok((Some(false), Some(true)))
    );
    assert_eq!(restarted.capacity_thresholds(), pair(300, 400));
    assert_eq!(restarted.performance_sample_interval_ms(), Ok(Some(4_000)));

    // Cleared, the file's are in effect again.
    let cleared = set
        .apply(
            &[
                change(DEDUP_ERROR, None),
                change(DEDUP_LAB, None),
                change(HARD_BYTES, None),
                change(SOFT_BYTES, None),
                change(SAMPLE_INTERVAL_MS, None),
            ],
            &stamp(),
            &context(),
        )
        .expect("cleared")
        .config;
    assert_eq!(cleared, file);

    // A configuration that carries none of them has none in effect, the defaults file's period
    // neither.
    let none = EffectiveConfig::default();
    assert_eq!(none.frame_retention_dedup(), Ok((None, None)));
    assert_eq!(none.capacity_thresholds(), Ok(None));
    assert_eq!(none.performance_sample_interval_ms(), Ok(None));
}

#[test]
fn hot2_a_value_that_breaks_a_rule_or_a_range_is_refused_and_changes_nothing() {
    use ConfigValueProblem::{OutOfRange, SectionCheck, WrongType};
    let file = file_layer();
    for (key, value, named, problem) in [
        // The pair, whichever of the two is set.
        (HARD_BYTES, json!(200), HARD_BYTES, SectionCheck),
        (HARD_BYTES, json!(300), HARD_BYTES, SectionCheck),
        (SOFT_BYTES, json!(100), HARD_BYTES, SectionCheck),
        // A context window of 4 s holds no period of 5 s.
        (
            SAMPLE_INTERVAL_MS,
            json!(5_000),
            CONTEXT_WINDOW_MS,
            SectionCheck,
        ),
        (HARD_BYTES, json!(0), HARD_BYTES, OutOfRange),
        (SOFT_BYTES, json!(-1), SOFT_BYTES, OutOfRange),
        (
            SAMPLE_INTERVAL_MS,
            json!(999),
            SAMPLE_INTERVAL_MS,
            OutOfRange,
        ),
        (
            SAMPLE_INTERVAL_MS,
            json!(5_001),
            SAMPLE_INTERVAL_MS,
            OutOfRange,
        ),
        (HARD_BYTES, json!("1"), HARD_BYTES, WrongType),
        (DEDUP_ERROR, json!(1), DEDUP_ERROR, WrongType),
        (DEDUP_LAB, json!("true"), DEDUP_LAB, WrongType),
    ] {
        let case = format!("{key} {value}");
        let refused = file
            .apply(&[change(key, Some(value))], &stamp(), &context())
            .expect_err("a value the key does not take");
        assert_eq!(
            (
                refused.failure_code(),
                refused.config_key(),
                refused.problem()
            ),
            (ConfigCode::ConfigValueInvalid, named, Some(problem)),
            "{case}"
        );
    }
    // Both at once: a pair above the file's soft threshold passes.
    let moved = file
        .apply(
            &[
                change(HARD_BYTES, Some(json!(300))),
                change(SOFT_BYTES, Some(json!(400))),
            ],
            &stamp(),
            &context(),
        )
        .expect("the pair moves in one request");
    assert_eq!(moved.config.capacity_thresholds(), pair(300, 400));
    assert_eq!(file.capacity_thresholds(), pair(100, 200));

    // A file whose pair is broken is refused by the whole-section check, naming the hard one.
    let mut broken = manifest();
    for parameter in &mut broken.parameters {
        if parameter.key == HARD_BYTES {
            parameter.value = FactScalar::Integer(200);
        }
    }
    let refused = EffectiveConfig::from_manifest(&broken)
        .expect("the file layer")
        .check(&context())
        .expect_err("a hard threshold that is not below the soft one");
    assert_eq!(
        (
            refused.failure_code(),
            refused.config_key(),
            refused.problem()
        ),
        (
            ConfigCode::ConfigValueInvalid,
            HARD_BYTES,
            Some(SectionCheck)
        )
    );
}
