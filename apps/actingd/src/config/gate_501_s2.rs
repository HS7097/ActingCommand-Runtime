// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #501 S2 (the coordinator's rulings of 12-14, C1 to C4; `contracts/runtime-config.md`,
// "External runners"; `actingd-config` revision 49): the configuration's `external_runners`. Each
// mistake of its shape refuses the start and check-config (which assembles the same way) as
// `config_value_invalid` naming the key, with its own `config_value_problem`; a program or file
// that is missing or has another digest than the one written refuses them as
// `external_runner_hash_mismatch`, naming the runner and the file by its place, never by its
// path; a digest left out is no mistake and only the file is checked (the owner's direction of
// 12-14); an empty section and no section assemble as before; the host's recheck hands back what
// a start takes and, once a file was replaced, refuses naming that file; check-config passes a
// configuration with the section. A runner's optional `probe` (`level` `events`, `max_events`
// 10000 and `max_bytes` 1073741824 when left out) is refused member by member as the runner is,
// and the recheck hands back the values in effect. Every program and file is one the test writes
// into its own temporary folder, and nothing is started. The identifiers and contents are made
// up; the instance is a fixture (no device).

use super::*;
use actingcommand_contract::{ConfigParameterSource, FactScalar, IdentifierIssuer};
use actingcommand_runtime_config::{
    ConfigCode, DeviceAccess, EXTERNAL_RUNNERS, EffectiveConfig, ExternalRunners, ProbeLevel,
    RunnerProbe,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::fs;
use tempfile::TempDir;

const RUNNER: &str = "neutral_runner";
const PROGRAM_BYTES: &[u8] = b"a made-up program";
const SCRIPT_BYTES: &[u8] = b"a made-up script";
const PROGRAM_NAME: &str = "runner.exe";
const SCRIPT_NAME: &str = "script.txt";

/// The SHA-256 of `bytes`, as the section writes it.
fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn instance_id() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// A program and one script written into `root`, and a runner naming both with their digests.
fn entry(root: &TempDir) -> Value {
    let program = root.path().join(PROGRAM_NAME);
    let script = root.path().join(SCRIPT_NAME);
    fs::write(&program, PROGRAM_BYTES).expect("write the program");
    fs::write(&script, SCRIPT_BYTES).expect("write the script");
    json!({
        "program": program,
        "sha256": sha256(PROGRAM_BYTES),
        "files": [{"path": script, "sha256": sha256(SCRIPT_BYTES)}],
        "args": ["--neutral-flag", "first"],
        "max_ms": 600_000,
        "device_access": "lent",
    })
}

/// The section with the one runner [`RUNNER`].
fn section(entry: Value) -> Value {
    json!({ RUNNER: entry })
}

/// The configuration file's JSON: one fixture instance of `id`, with this `external_runners`
/// member when one is given.
fn file(root: &TempDir, id: InstanceId, external_runners: Option<Value>) -> Value {
    let mut config = json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": root.path().join("state"),
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": [{
            "alias": "neutral.a",
            "instance_id": id,
            "fixture_backend": {
                "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}],
                "max_inputs": 1
            }
        }],
    });
    if let Some(section) = external_runners {
        config["external_runners"] = section;
    }
    config
}

fn assemble(
    root: &TempDir,
    id: InstanceId,
    external_runners: Option<Value>,
) -> Result<RuntimeAssembly, (Code, Outcome)> {
    serde_json::from_value::<ActingdConfigFile>(file(root, id, external_runners))
        .expect("typed config")
        .assemble_or_refusal()
}

/// Asserts that a start and check-config refuse `section` as `config_value_invalid` naming the
/// key, with `problem`.
fn refused_as(root: &TempDir, section: &Value, problem: &str) -> Outcome {
    let Err((code, outcome)) = assemble(root, instance_id(), Some(section.clone())) else {
        panic!("{section} is refused");
    };
    assert_eq!(code, ConfigCode::ConfigValueInvalid.code(), "{section}");
    assert_eq!(
        outcome.value("config_key"),
        Some(&json!(EXTERNAL_RUNNERS)),
        "{section}"
    );
    assert_eq!(
        outcome.value("config_value_problem"),
        Some(&json!(problem)),
        "{section}"
    );
    outcome
}

/// Asserts that a start and check-config refuse `section` as `external_runner_hash_mismatch`
/// naming [`RUNNER`], the file at `index` and `state`, and no path.
fn mismatched(root: &TempDir, section: &Value, index: usize, state: &str) {
    let Err((code, outcome)) = assemble(root, instance_id(), Some(section.clone())) else {
        panic!("{section} is refused");
    };
    assert_eq!(
        code,
        ConfigCode::ExternalRunnerHashMismatch.code(),
        "{section}"
    );
    assert_eq!(
        outcome.value("external_runner"),
        Some(&json!(RUNNER)),
        "{section}"
    );
    assert_eq!(
        outcome.value("external_runner_file"),
        Some(&json!(index)),
        "{section}"
    );
    assert_eq!(outcome.value("state"), Some(&json!(state)), "{section}");
    let values = serde_json::to_string(outcome.values()).expect("the values' JSON");
    assert!(
        !values.contains(PROGRAM_NAME) && !values.contains(SCRIPT_NAME),
        "no path in {values}"
    );
}

// An identifier with a capital, a hyphen, none at all or more than 32 bytes.
#[test]
fn s2_an_identifier_outside_its_form_is_runner_id_invalid() {
    let root = TempDir::new().expect("tempdir");
    let entry = entry(&root);
    let too_long = "a".repeat(33);
    for id in ["Neutral_runner", "neutral-runner", "", too_long.as_str()] {
        refused_as(&root, &json!({ id: entry.clone() }), "runner_id_invalid");
    }
    // 32 bytes of the form are taken.
    assert!(
        assemble(&root, instance_id(), Some(json!({ "a".repeat(32): entry }))).is_ok(),
        "an identifier of 32 bytes is taken"
    );
}

// A program or a file named by a relative path.
#[test]
fn s2_a_relative_path_is_path_not_absolute() {
    let root = TempDir::new().expect("tempdir");
    let mut relative_program = entry(&root);
    relative_program["program"] = json!(PROGRAM_NAME);
    refused_as(&root, &section(relative_program), "path_not_absolute");
    let mut relative_file = entry(&root);
    relative_file["files"][0]["path"] = json!(SCRIPT_NAME);
    refused_as(&root, &section(relative_file), "path_not_absolute");
}

// A digest in capitals, one digit short, or with a letter past `f`, of the program or of a file.
#[test]
fn s2_a_digest_not_of_64_lowercase_hexadecimal_digits_is_sha256_invalid() {
    let root = TempDir::new().expect("tempdir");
    let digest = sha256(PROGRAM_BYTES);
    for wrong in [
        digest.to_uppercase(),
        digest[1..].to_owned(),
        format!("g{}", &digest[1..]),
    ] {
        let mut program = entry(&root);
        program["sha256"] = json!(wrong);
        refused_as(&root, &section(program), "sha256_invalid");
        let mut file = entry(&root);
        file["files"][0]["sha256"] = json!(wrong);
        refused_as(&root, &section(file), "sha256_invalid");
    }
}

// `max_ms` 0 or past half an hour, with the range; half an hour itself is taken.
#[test]
fn s2_max_ms_outside_one_to_half_an_hour_is_out_of_range() {
    let root = TempDir::new().expect("tempdir");
    for max_ms in [0_u64, 1_800_001] {
        let mut runner = entry(&root);
        runner["max_ms"] = json!(max_ms);
        let outcome = refused_as(&root, &section(runner), "out_of_range");
        assert_eq!(outcome.value("range_min"), Some(&json!(1)));
        assert_eq!(outcome.value("range_max"), Some(&json!(1_800_000)));
    }
    let mut runner = entry(&root);
    runner["max_ms"] = json!(1_800_000);
    assert!(
        assemble(&root, instance_id(), Some(section(runner))).is_ok(),
        "half an hour is taken"
    );
}

// Any `device_access` but `lent`: the word of a later revision, or `lent` in capitals.
#[test]
fn s2_a_device_access_other_than_lent_is_device_access_unknown() {
    let root = TempDir::new().expect("tempdir");
    for word in ["proxy", "LENT"] {
        let mut runner = entry(&root);
        runner["device_access"] = json!(word);
        refused_as(&root, &section(runner), "device_access_unknown");
    }
}

// A working directory, which the Runtime fixes itself, or another member of a file.
#[test]
fn s2_a_member_the_entry_does_not_take_is_member_unknown() {
    let root = TempDir::new().expect("tempdir");
    let mut runner = entry(&root);
    runner["work_dir"] = json!(root.path());
    refused_as(&root, &section(runner), "member_unknown");
    let mut file = entry(&root);
    file["files"][0]["size"] = json!(SCRIPT_BYTES.len());
    refused_as(&root, &section(file), "member_unknown");
}

// The program, then the script, written with another digest than the section names.
#[test]
fn s2_a_program_or_file_of_another_digest_is_external_runner_hash_mismatch() {
    let root = TempDir::new().expect("tempdir");
    let mut program = entry(&root);
    program["sha256"] = json!(sha256(SCRIPT_BYTES));
    mismatched(&root, &section(program), 0, "sha256_mismatch");
    let mut script = entry(&root);
    script["files"][0]["sha256"] = json!(sha256(PROGRAM_BYTES));
    mismatched(&root, &section(script), 1, "sha256_mismatch");
}

// The program, then the script, named at a place where no file is.
#[test]
fn s2_a_missing_program_or_file_is_external_runner_hash_mismatch() {
    let root = TempDir::new().expect("tempdir");
    let mut program = entry(&root);
    program["program"] = json!(root.path().join("absent.exe"));
    mismatched(&root, &section(program), 0, "missing");
    let mut script = entry(&root);
    script["files"][0]["path"] = json!(root.path().join("absent.txt"));
    mismatched(&root, &section(script), 1, "missing");
}

// The owner's direction of 12-14: a digest is optional. A runner whose program and script name
// none assembles, and still does once both were rewritten; the host's recheck then hands back the
// start with `program_sha256_checked` false. A file without a digest is still checked to be there.
#[test]
fn s2_a_digest_left_out_is_no_mistake_and_only_the_file_is_checked() {
    let root = TempDir::new().expect("tempdir");
    let mut runner = entry(&root);
    runner
        .as_object_mut()
        .and_then(|members| members.remove("sha256"))
        .expect("the runner names its program's digest");
    runner["files"][0]
        .as_object_mut()
        .and_then(|members| members.remove("sha256"))
        .expect("the file names its digest");
    fs::write(root.path().join(PROGRAM_NAME), b"a rewritten program").expect("rewrite");
    fs::write(root.path().join(SCRIPT_NAME), b"a rewritten script").expect("rewrite");
    let assembly = assemble(&root, instance_id(), Some(section(runner.clone())))
        .unwrap_or_else(|(code, _)| panic!("no digest is no mistake: {code:?}"));
    let runners = EffectiveConfig::from_manifest(&assembly.manifest)
        .and_then(|effective| effective.external_runners())
        .expect("the section in effect");
    let verified = runners.recheck(RUNNER).expect("both files are there");
    assert!(!verified.program_sha256_checked(), "no digest was compared");
    assert_eq!(verified.program(), root.path().join(PROGRAM_NAME));
    drop(verified);

    let mut absent = runner;
    absent["files"][0]["path"] = json!(root.path().join("absent.txt"));
    mismatched(&root, &section(absent), 1, "missing");
}

// No section: no row, and no runner in effect. An empty section: the row `{}`, explicit and not
// settable, no runner, and every other row as without it. The key table's row: an object with no
// default, read once at assembly.
#[test]
fn s2_an_empty_section_and_no_section_assemble_as_before() {
    let root = TempDir::new().expect("tempdir");
    let id = instance_id();
    let without = assemble(&root, id, None).expect("no section assembles");
    let empty = assemble(&root, id, Some(json!({}))).expect("an empty section assembles");
    let row = |assembly: &RuntimeAssembly| {
        assembly
            .manifest
            .parameters
            .iter()
            .find(|parameter| parameter.key == EXTERNAL_RUNNERS)
            .cloned()
    };
    assert_eq!(row(&without), None, "no section renders no row");
    let reported = row(&empty).expect("an empty section renders its row");
    assert_eq!(reported.value, FactScalar::String("{}".to_owned()));
    assert_eq!(reported.source, ConfigParameterSource::Explicit);
    assert!(!reported.settable, "only the configuration file widens it");
    let others = empty
        .manifest
        .parameters
        .iter()
        .filter(|parameter| parameter.key != EXTERNAL_RUNNERS)
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(others, without.manifest.parameters);
    for assembly in [&without, &empty] {
        let runners = EffectiveConfig::from_manifest(&assembly.manifest)
            .and_then(|effective| effective.external_runners())
            .expect("the section in effect");
        assert_eq!(runners, ExternalRunners::default());
    }

    let (row, _) = actingcommand_runtime_config::find_row(EXTERNAL_RUNNERS).expect("the row");
    assert_eq!(
        row.value_type,
        actingcommand_runtime_config::ValueType::Object
    );
    assert_eq!(
        row.default,
        actingcommand_runtime_config::DefaultSource::None
    );
    assert_eq!(
        row.settable,
        actingcommand_runtime_config::Settable::No(
            actingcommand_runtime_config::NotSettable::ReadAtAssembly
        )
    );
}

// The host's recheck, from the section in effect as the start assembled it: a match hands back
// the program, its arguments, its bound and its device access; once the script is replaced the
// same recheck refuses, naming the script by its place; a runner the section does not have is
// `external_runner_unknown`.
#[test]
fn s2_the_recheck_refuses_a_file_replaced_after_the_start() {
    let root = TempDir::new().expect("tempdir");
    let assembly = assemble(&root, instance_id(), Some(section(entry(&root))))
        .unwrap_or_else(|(code, _)| panic!("the section assembles: {code:?}"));
    let runners = EffectiveConfig::from_manifest(&assembly.manifest)
        .and_then(|effective| effective.external_runners())
        .expect("the section in effect");

    let verified = runners.recheck(RUNNER).expect("every file matches");
    assert_eq!(verified.id(), RUNNER);
    assert_eq!(verified.program(), root.path().join(PROGRAM_NAME));
    assert_eq!(
        verified.args().to_vec(),
        vec!["--neutral-flag".to_owned(), "first".to_owned()]
    );
    assert_eq!(verified.max_ms(), 600_000);
    assert_eq!(verified.device_access(), DeviceAccess::Lent);
    assert!(verified.program_sha256_checked(), "the section writes it");
    // The files are let go before one of them is replaced.
    drop(verified);

    fs::write(root.path().join(SCRIPT_NAME), b"a replaced script").expect("replace the script");
    let refusal = runners.recheck(RUNNER).expect_err("the replaced script");
    assert_eq!(refusal.code(), ConfigCode::ExternalRunnerHashMismatch);
    assert_eq!(refusal.file_index(), Some(1));
    let outcome = refusal.outcome();
    assert_eq!(outcome.value("external_runner"), Some(&json!(RUNNER)));
    assert_eq!(outcome.value("external_runner_file"), Some(&json!(1)));
    assert_eq!(outcome.value("state"), Some(&json!("sha256_mismatch")));

    let unknown = runners
        .recheck("neutral_other")
        .expect_err("a runner the section does not have");
    assert_eq!(unknown.code(), ConfigCode::ExternalRunnerUnknown);
    assert_eq!(
        unknown.outcome().value("external_runner"),
        Some(&json!("neutral_other"))
    );
}

// check-config passes a configuration file with the section and reports its row.
#[test]
fn s2_check_config_passes_a_configuration_with_the_section() {
    let root = TempDir::new().expect("tempdir");
    let path = root.path().join("actingd.config.json");
    fs::write(
        &path,
        serde_json::to_vec(&file(&root, instance_id(), Some(section(entry(&root)))))
            .expect("the configuration JSON"),
    )
    .expect("write the configuration");
    let reported = crate::check_config::run(vec![
        OsString::from("check-config"),
        OsString::from("--config"),
        path.as_os_str().to_owned(),
    ])
    .unwrap_or_else(|error| panic!("check-config passes: {}", error.outcome()));
    let report = reported.data.get("report").expect("the report");
    assert!(
        report["config_manifest"]["parameters"]
            .as_array()
            .expect("the manifest's parameters")
            .iter()
            .any(|parameter| parameter["key"] == EXTERNAL_RUNNERS),
        "{report}"
    );
}

/// The probe the section in effect gives [`RUNNER`] once a start assembled it with this `probe`
/// member, or with none.
fn probe_in_effect(root: &TempDir, probe: Option<Value>) -> RunnerProbe {
    let mut runner = entry(root);
    if let Some(probe) = probe {
        runner["probe"] = probe;
    }
    let assembly = assemble(root, instance_id(), Some(section(runner)))
        .unwrap_or_else(|(code, _)| panic!("the section assembles: {code:?}"));
    EffectiveConfig::from_manifest(&assembly.manifest)
        .and_then(|effective| effective.external_runners())
        .expect("the section in effect")
        .get(RUNNER)
        .expect("the runner")
        .probe
}

/// A runner of [`entry`] with this `probe` member.
fn with_probe(root: &TempDir, probe: Value) -> Value {
    let mut runner = entry(root);
    runner["probe"] = probe;
    section(runner)
}

// No `probe`, and an empty one: `events`, 10000 events and 1073741824 bytes a step.
#[test]
fn s2_a_runner_without_probe_takes_its_three_defaults() {
    let root = TempDir::new().expect("tempdir");
    let defaults = RunnerProbe {
        level: ProbeLevel::Events,
        max_events: 10_000,
        max_bytes: 1_073_741_824,
    };
    assert_eq!(probe_in_effect(&root, None), defaults, "no probe");
    assert_eq!(
        probe_in_effect(&root, Some(json!({}))),
        defaults,
        "an empty probe"
    );
}

// Each member written alone; the other two keep their defaults.
#[test]
fn s2_a_probe_naming_one_member_keeps_the_other_two_defaults() {
    let root = TempDir::new().expect("tempdir");
    assert_eq!(
        probe_in_effect(&root, Some(json!({"level": "frames"}))),
        RunnerProbe {
            level: ProbeLevel::Frames,
            max_events: 10_000,
            max_bytes: 1_073_741_824,
        }
    );
    assert_eq!(
        probe_in_effect(&root, Some(json!({"max_events": 500}))),
        RunnerProbe {
            level: ProbeLevel::Events,
            max_events: 500,
            max_bytes: 1_073_741_824,
        }
    );
    assert_eq!(
        probe_in_effect(&root, Some(json!({"max_bytes": 2_097_152}))),
        RunnerProbe {
            level: ProbeLevel::Events,
            max_events: 10_000,
            max_bytes: 2_097_152,
        }
    );
}

// All three written, at their bounds: each is taken as written.
#[test]
fn s2_a_probe_naming_all_three_members_takes_them() {
    let root = TempDir::new().expect("tempdir");
    assert_eq!(
        probe_in_effect(
            &root,
            Some(json!({"level": "off", "max_events": 1, "max_bytes": 8_589_934_592_u64})),
        ),
        RunnerProbe {
            level: ProbeLevel::Off,
            max_events: 1,
            max_bytes: 8_589_934_592,
        }
    );
    assert_eq!(
        probe_in_effect(
            &root,
            Some(json!({"level": "events", "max_events": 1_000_000, "max_bytes": 1_048_576})),
        ),
        RunnerProbe {
            level: ProbeLevel::Events,
            max_events: 1_000_000,
            max_bytes: 1_048_576,
        }
    );
}

// A member `probe` does not take, alone or beside one it takes.
#[test]
fn s2_a_member_the_probe_does_not_take_is_member_unknown() {
    let root = TempDir::new().expect("tempdir");
    for probe in [
        json!({"max_frames": 10}),
        json!({"level": "events", "max_images": 1}),
    ] {
        refused_as(&root, &with_probe(&root, probe), "member_unknown");
    }
}

// A level outside `off`, `events` and `frames`: another word, one in capitals, none.
#[test]
fn s2_a_probe_level_outside_its_words_is_probe_level_unknown() {
    let root = TempDir::new().expect("tempdir");
    for word in ["all", "Frames", ""] {
        refused_as(
            &root,
            &with_probe(&root, json!({"level": word})),
            "probe_level_unknown",
        );
    }
}

// `max_events` 0 or past a million, `max_bytes` below 1 MiB or past 8 GiB, each with its range.
#[test]
fn s2_a_probe_bound_outside_its_range_is_out_of_range() {
    let root = TempDir::new().expect("tempdir");
    for (member, number, min, max) in [
        ("max_events", 0_u64, 1_u64, 1_000_000_u64),
        ("max_events", 1_000_001, 1, 1_000_000),
        ("max_bytes", 1_048_575, 1_048_576, 8_589_934_592),
        ("max_bytes", 8_589_934_593, 1_048_576, 8_589_934_592),
    ] {
        let outcome = refused_as(
            &root,
            &with_probe(&root, json!({ member: number })),
            "out_of_range",
        );
        assert_eq!(outcome.value("range_min"), Some(&json!(min)), "{member}");
        assert_eq!(outcome.value("range_max"), Some(&json!(max)), "{member}");
    }
}

// The host's recheck hands back the probe in effect: the values a runner writes, and the defaults
// for a runner of the same section that writes none.
#[test]
fn s2_the_recheck_hands_back_the_probe_in_effect() {
    let root = TempDir::new().expect("tempdir");
    let mut written = entry(&root);
    written["probe"] = json!({"level": "frames", "max_events": 500, "max_bytes": 2_097_152});
    let two_runners = json!({ RUNNER: written, "neutral_plain": entry(&root) });
    let assembly = assemble(&root, instance_id(), Some(two_runners))
        .unwrap_or_else(|(code, _)| panic!("the section assembles: {code:?}"));
    let runners = EffectiveConfig::from_manifest(&assembly.manifest)
        .and_then(|effective| effective.external_runners())
        .expect("the section in effect");

    let verified = runners.recheck(RUNNER).expect("every file matches");
    assert_eq!(
        verified.probe(),
        RunnerProbe {
            level: ProbeLevel::Frames,
            max_events: 500,
            max_bytes: 2_097_152,
        }
    );
    drop(verified);
    let plain = runners
        .recheck("neutral_plain")
        .expect("every file matches");
    assert_eq!(
        plain.probe(),
        RunnerProbe {
            level: ProbeLevel::Events,
            max_events: 10_000,
            max_bytes: 1_073_741_824,
        }
    );
}
