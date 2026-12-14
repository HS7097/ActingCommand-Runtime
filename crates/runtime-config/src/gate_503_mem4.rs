// SPDX-License-Identifier: AGPL-3.0-only

// #503 MEM-4 (`contracts/runtime-config.md`, "The `emulator_control` section"; `actingd-config`
// revision 41): the start gate's share of the emulators just started is two keys of the
// `emulator_control` section. A file that names neither has the defaults file's 300 000 ms and
// 6 GiB (source `default`, settable), and the section in effect reads them; their ranges are the
// key table's, 0 to one hour and 0 to one tebibyte, and a value outside is `config_value_invalid`
// (`out_of_range`) in the file and in an instruction; an instruction sets each over the default.
// Either key `0`, or the reserve `0`, turns the share off.

use super::*;
use crate::emulator_control::{
    START_COMMIT_RESERVE_BYTES, START_RAMP_MS, START_RAMP_RESERVE_BYTES,
};
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, ConfigSettingChange, FactScalar, RuntimeConfigManifest,
};
use serde_json::{Value, json};

const DEVICE: DeviceBounds = DeviceBounds {
    application_stop_ms: 60_000,
    emulator_stop_ms: 200_000,
    emulator_start_ms: 190_000,
};
/// `emulator_control.start_ramp_ms`'s default: five minutes.
const RAMP_MS: u64 = 300_000;
/// `emulator_control.start_ramp_reserve_bytes`'s default: 6 GiB.
const RAMP_RESERVE_BYTES: u64 = 6_442_450_944;
/// The largest `start_ramp_reserve_bytes`: one tebibyte.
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
fn mem4_c_the_two_keys_default_from_the_defaults_file_are_bounded_and_settable() {
    // A file that names neither: the defaults file's values, source default, settable; the gate's
    // keys in effect read them, and the share is on.
    let parameters = render(json!({})).expect("the defaults resolve");
    for (key, value) in [
        (START_RAMP_MS, FactScalar::DurationMs(RAMP_MS)),
        (
            START_RAMP_RESERVE_BYTES,
            FactScalar::Integer(i64::try_from(RAMP_RESERVE_BYTES).expect("6 GiB is an i64")),
        ),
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
        (gate.ramp_ms, gate.ramp_reserve_bytes),
        (RAMP_MS, RAMP_RESERVE_BYTES)
    );
    assert_eq!(gate.ramp_in_effect(), Some((RAMP_MS, RAMP_RESERVE_BYTES)));
    assert_eq!(EffectiveConfig::default().emulator_start_gate(), Ok(gate));

    // Either key 0, or the reserve 0, turns the share off.
    for (section, case) in [
        (json!({"start_ramp_ms": 0}), "the window 0"),
        (json!({"start_ramp_reserve_bytes": 0}), "the share 0"),
        (json!({"start_commit_reserve_bytes": 0}), "the reserve 0"),
    ] {
        let config = from_file(section);
        config.check(&context()).expect(case);
        let gate = config.emulator_start_gate().expect(case);
        assert_eq!(gate.ramp_in_effect(), None, "{case}");
    }

    // The schema's bounds, and only they: the largest values are taken, one past them and -1 are
    // out of range.
    let largest = from_file(json!({
        "start_ramp_ms": 3_600_000,
        "start_ramp_reserve_bytes": TEBIBYTE
    }));
    largest.check(&context()).expect("the largest values pass");
    let gate = largest
        .emulator_start_gate()
        .expect("the gate's keys in effect");
    assert_eq!(gate.ramp_in_effect(), Some((3_600_000, TEBIBYTE)));
    for (member, key, past, max) in [
        ("start_ramp_ms", START_RAMP_MS, json!(3_600_001), 3_600_000),
        (
            "start_ramp_reserve_bytes",
            START_RAMP_RESERVE_BYTES,
            json!(TEBIBYTE + 1),
            TEBIBYTE,
        ),
        ("start_ramp_ms", START_RAMP_MS, json!(-1), 3_600_000),
        (
            "start_ramp_reserve_bytes",
            START_RAMP_RESERVE_BYTES,
            json!(-1),
            TEBIBYTE,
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
                change(START_RAMP_MS, json!(60_000)),
                change(START_RAMP_RESERVE_BYTES, json!(4_294_967_296_u64)),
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
    assert_eq!(gate.ramp_in_effect(), Some((60_000, 4_294_967_296)));
    let off = applied
        .config
        .apply(
            &[change(START_COMMIT_RESERVE_BYTES, json!(0))],
            &stamp(),
            &context(),
        )
        .expect("the reserve is settable");
    assert_eq!(
        off.config
            .emulator_start_gate()
            .expect("the gate's keys in effect")
            .ramp_in_effect(),
        None,
        "the reserve 0 turns the share off"
    );
    let refused = defaults
        .apply(
            &[change(START_RAMP_MS, json!(3_600_001))],
            &stamp(),
            &context(),
        )
        .expect_err("past the range");
    assert_out_of_range(
        &refused,
        START_RAMP_MS,
        3_600_000,
        "an instruction past the range",
    );
}
