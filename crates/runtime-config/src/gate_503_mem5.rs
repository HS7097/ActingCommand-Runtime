// SPDX-License-Identifier: AGPL-3.0-only

// #503 MEM-5 (`contracts/runtime-config.md`, "The `emulator_control` section"; `actingd-config`
// revision 66): the physical memory an automatic emulator start waits for, and how long at most, are
// two keys of the `emulator_control` section. A file that names neither has the defaults file's
// 10 GiB and 600 000 ms (source `default`, settable), and the section in effect reads them; their
// ranges are the key table's, 0 to one tebibyte and one second to one hour (no 0: the wait always
// ends), and a value outside is `config_value_invalid` (`out_of_range`) in the file and in an
// instruction; an instruction sets each over the default. The default of `start_spacing_ms` is two
// minutes.

use super::*;
use crate::emulator_control::{START_MEMORY_RESERVE_BYTES, START_MEMORY_WAIT_MS, START_SPACING_MS};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, FactScalar, RuntimeConfigManifest,
};
use serde_json::{Value, json};

const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};
/// `emulator_control.start_memory_reserve_bytes`'s default: 10 GiB.
const MEMORY_RESERVE_BYTES: u64 = 10_737_418_240;
/// `emulator_control.start_memory_wait_ms`'s default: ten minutes.
const MEMORY_WAIT_MS: u64 = 600_000;
/// `emulator_control.start_spacing_ms`'s default: two minutes.
const SPACING_MS: u64 = 120_000;
/// The largest `start_memory_reserve_bytes`: one tebibyte.
const TEBIBYTE: u64 = 1 << 40;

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

// The rows a start renders from a file whose `emulator_control` section is `section`.
fn render(section: Value) -> Result<Vec<ConfigParameter>, ConfigFailure> {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({ "emulator_control": section }),
        &|_| None,
    )?;
    annotate_settable(&mut parameters)?;
    Ok(parameters)
}

fn from_file(section: Value) -> EffectiveConfig {
    EffectiveConfig::from_manifest(&RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters: render(section).expect("every key resolves"),
    })
    .expect("every key is in the key table")
}

fn change(key: &str, value: Value) -> ConfigSettingChange {
    ConfigSettingChange {
        key: key.to_owned(),
        value: Some(value),
    }
}

fn assert_out_of_range(refused: &ConfigFailure, key: &str, max: u64, case: &str) {
    assert_eq!(
        refused.failure_code(),
        ConfigCode::ConfigValueInvalid,
        "{case}"
    );
    assert_eq!(refused.config_key(), key, "{case}");
    assert_eq!(
        refused.problem(),
        Some(ConfigValueProblem::OutOfRange),
        "{case}"
    );
    assert_eq!(
        refused.outcome().value("range_max"),
        Some(&json!(max)),
        "{case}"
    );
}

#[test]
fn mem5_c_the_two_keys_and_the_spacing_default_from_the_defaults_file_bounded_and_settable() {
    // A file that names none: the defaults file's values, source default, settable; the gate's keys
    // in effect read them.
    let parameters = render(json!({})).expect("the defaults resolve");
    for (key, value) in [
        (
            START_MEMORY_RESERVE_BYTES,
            FactScalar::Integer(i64::try_from(MEMORY_RESERVE_BYTES).expect("10 GiB is an i64")),
        ),
        (START_MEMORY_WAIT_MS, FactScalar::DurationMs(MEMORY_WAIT_MS)),
        (START_SPACING_MS, FactScalar::DurationMs(SPACING_MS)),
    ] {
        let parameter = parameters
            .iter()
            .find(|parameter| parameter.key == key)
            .unwrap_or_else(|| panic!("no parameter {key}"));
        assert_eq!(parameter.value, value, "{key}");
        assert_eq!(parameter.source, ConfigParameterSource::Default, "{key}");
        assert!(parameter.settable, "{key}");
    }
    let defaults = from_file(json!({}));
    defaults
        .check(&context())
        .expect("the defaults pass the check");
    let gate = defaults
        .emulator_start_gate()
        .expect("the gate's keys in effect");
    assert_eq!(
        (
            gate.memory_reserve_bytes,
            gate.memory_wait_ms,
            gate.spacing_ms
        ),
        (MEMORY_RESERVE_BYTES, MEMORY_WAIT_MS, SPACING_MS)
    );
    assert_eq!(EffectiveConfig::default().emulator_start_gate(), Ok(gate));

    // The schema's bounds, and only they: the smallest and the largest values are taken, one past
    // them is out of range, a wait of 0 among them.
    for (reserve_bytes, wait_ms) in [(0, 1_000), (TEBIBYTE, 3_600_000)] {
        let config = from_file(json!({
            "start_memory_reserve_bytes": reserve_bytes,
            "start_memory_wait_ms": wait_ms
        }));
        config.check(&context()).expect("the bounds pass");
        let gate = config
            .emulator_start_gate()
            .expect("the gate's keys in effect");
        assert_eq!(
            (gate.memory_reserve_bytes, gate.memory_wait_ms),
            (reserve_bytes, wait_ms)
        );
    }
    for (member, key, past, max) in [
        (
            "start_memory_reserve_bytes",
            START_MEMORY_RESERVE_BYTES,
            json!(TEBIBYTE + 1),
            TEBIBYTE,
        ),
        (
            "start_memory_reserve_bytes",
            START_MEMORY_RESERVE_BYTES,
            json!(-1),
            TEBIBYTE,
        ),
        (
            "start_memory_wait_ms",
            START_MEMORY_WAIT_MS,
            json!(3_600_001),
            3_600_000,
        ),
        (
            "start_memory_wait_ms",
            START_MEMORY_WAIT_MS,
            json!(999),
            3_600_000,
        ),
        (
            "start_memory_wait_ms",
            START_MEMORY_WAIT_MS,
            json!(0),
            3_600_000,
        ),
    ] {
        let case = format!("{member} {past} in the file");
        let mut section = json!({});
        section[member] = past;
        let refused = render(section).expect_err(&case);
        assert_out_of_range(&refused, key, max, &case);
    }

    // Through an instruction over the defaults: each is set, the section is checked, and a value
    // past the range is refused with the key as it was.
    let applied = defaults
        .apply(
            &[
                change(START_MEMORY_RESERVE_BYTES, json!(0)),
                change(START_MEMORY_WAIT_MS, json!(60_000)),
            ],
            &stamp(),
            &context(),
        )
        .expect("both keys are settable");
    assert!(applied.sections.contains("emulator_control"));
    let gate = applied
        .config
        .emulator_start_gate()
        .expect("the gate's keys in effect");
    assert_eq!(
        (gate.memory_reserve_bytes, gate.memory_wait_ms),
        (0, 60_000)
    );
    let refused = defaults
        .apply(
            &[change(START_MEMORY_WAIT_MS, json!(0))],
            &stamp(),
            &context(),
        )
        .expect_err("a wait of 0 is no wait without an end");
    assert_out_of_range(
        &refused,
        START_MEMORY_WAIT_MS,
        3_600_000,
        "an instruction of a wait of 0",
    );
}
