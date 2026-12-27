// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #501 S2 (the coordinator's rulings of 12-14, C1 to C4; `contracts/runtime-config.md`,
// "External runners"; `actingd-config` revision 49): the configuration's `external_runners`. Each
// mistake of its shape refuses the start and check-config (which assembles the same way) as
// `config_value_invalid` naming the key, with its own `config_value_problem` and (fix round 2)
// the runner and the file by its place, never a path. Fix round 2 of the review: a program or file
// that is missing (a folder at its place too), or has another digest than the one written, refuses
// neither: the Runtime assembles, that runner alone is set aside as unavailable (one warning
// `external_runner_unavailable` naming the runner, the file by its place and its state, never a
// path, also a note link of the `external_runners` subsystem row and a note of check-config),
// and the host's recheck refuses it as `external_runner_hash_mismatch` with the same values. A
// digest left out is no mistake and only the file is checked (the owner's direction of 12-14);
// an empty section and no section assemble as before; the host's recheck hands back what a start
// takes and, once a file was replaced, refuses naming that file; check-config passes a
// configuration with the section; an instruction never sets the key (`config_key_not_settable`,
// with or without the section). A runner's optional `probe` (`level`
// `events`, `max_events` 10000 and `max_bytes` 1073741824 when left out) is refused member by
// member as the runner is, and the recheck hands back the values in effect. Every program, file
// and folder is one the test makes in its own temporary folder, and nothing is started. The
// identifiers and contents are made up; the instance is a fixture (no device).

use super::*;
use actingcommand_contract::outcome::{Category, CauseRelation};
use actingcommand_contract::{
    ConfigParameterSource, ConfigSettingChange, ConfigSubsystem, FactScalar, IdentifierIssuer,
};
use actingcommand_runtime_config::{
    CheckContext, ConfigCode, DeviceAccess, DeviceBounds, EXTERNAL_RUNNERS, EffectiveConfig,
    ExternalRunners, InstructionStamp, ProbeLevel, RunnerProbe,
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

/// Asserts that `outcome` names [`RUNNER`], the file at `index` and `state`, and no path of the
/// test's folder anywhere, its links included.
fn names_the_file(root: &TempDir, outcome: &Outcome, index: usize, state: &str) {
    assert_eq!(outcome.value("external_runner"), Some(&json!(RUNNER)));
    assert_eq!(outcome.value("external_runner_file"), Some(&json!(index)));
    assert_eq!(outcome.value("state"), Some(&json!(state)));
    let text = format!("{outcome:?}");
    // The test folder's own name: a path in it would carry that name, however it is escaped.
    let folder = root
        .path()
        .file_name()
        .expect("the folder's name")
        .to_string_lossy();
    assert!(
        !text.contains(PROGRAM_NAME)
            && !text.contains(SCRIPT_NAME)
            && !text.contains(folder.as_ref()),
        "no path in {text}"
    );
}

/// The `external_runners` row of an assembly's manifest, when it has one.
fn runners_row(assembly: &RuntimeAssembly) -> Option<&ConfigSubsystem> {
    assembly
        .manifest
        .subsystems
        .iter()
        .find(|subsystem| subsystem.name == EXTERNAL_RUNNERS)
}

/// The `note` links of `outcome`, in order.
fn notes_of(outcome: &Outcome) -> Vec<Outcome> {
    outcome
        .causes()
        .iter()
        .filter(|link| link.relation().as_str() == CauseRelation::Note.as_str())
        .map(|link| link.outcome().clone())
        .collect()
}

/// Asserts that a start (and so check-config) assembles `section`, of the one runner [`RUNNER`],
/// and sets that runner aside as unavailable: one warning `external_runner_unavailable` naming it,
/// the file at `index` and `state`, and no path; the `external_runners` row, disabled, with that
/// warning as its one note link; and the host's recheck, read from the section in effect, refuses
/// it as before, `external_runner_hash_mismatch` with the same values.
fn set_aside(root: &TempDir, section: &Value, index: usize, state: &str) -> RuntimeAssembly {
    let assembly = assemble(root, instance_id(), Some(section.clone()))
        .unwrap_or_else(|(code, outcome)| panic!("{section} assembles: {code:?} {outcome}"));
    let [warning] = assembly.external_runners_unavailable.as_slice() else {
        panic!("one warning: {:?}", assembly.external_runners_unavailable);
    };
    assert!(
        warning.is(ConfigCode::ExternalRunnerUnavailable),
        "{warning}"
    );
    assert_eq!(warning.category(), Category::Warning);
    names_the_file(root, warning, index, state);
    let row = runners_row(&assembly).expect("the external_runners row");
    assert!(!row.enabled, "its one runner is set aside");
    assert_eq!(notes_of(&row.outcome), vec![warning.clone()]);

    let refusal = EffectiveConfig::from_manifest(&assembly.manifest)
        .and_then(|effective| effective.external_runners())
        .expect("the section in effect")
        .recheck(RUNNER)
        .expect_err("the recheck refuses it");
    assert_eq!(refusal.code(), SharedCode::ExternalRunnerHashMismatch);
    assert_eq!(refusal.file_index(), Some(index));
    let outcome = refusal.outcome();
    assert!(outcome.is(SharedCode::ExternalRunnerHashMismatch));
    names_the_file(root, &outcome, index, state);
    assembly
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

// Any `device_access` but `lent` and (Workflow #501 P2, `actingd-config` 51) `proxy`: a word no
// revision takes, or either word in capitals.
#[test]
fn s2_a_device_access_outside_its_words_is_device_access_unknown() {
    let root = TempDir::new().expect("tempdir");
    for word in ["shared", "LENT", "PROXY"] {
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

// Fix round 2 of the review: the program, then the script, rewritten after the section named
// their digests. The start assembles; the runner is set aside (`sha256_mismatch`, file 0, then
// file 1) and its recheck refuses it as `external_runner_hash_mismatch`. A second runner of the
// same section, naming the same files without a digest, stays available: the row is enabled, with
// the one note, and its recheck passes.
#[test]
fn s2_a_file_of_another_digest_leaves_the_start_going_and_the_runner_unavailable() {
    let root = TempDir::new().expect("tempdir");
    let runner = entry(&root);
    fs::write(root.path().join(PROGRAM_NAME), b"an updated program").expect("update");
    set_aside(&root, &section(runner.clone()), 0, "sha256_mismatch");

    fs::write(root.path().join(PROGRAM_NAME), PROGRAM_BYTES).expect("put the program back");
    fs::write(root.path().join(SCRIPT_NAME), b"an updated script").expect("update");
    set_aside(&root, &section(runner.clone()), 1, "sha256_mismatch");

    // Beside a runner that names no digest, which the update does not touch.
    let mut plain = runner.clone();
    plain
        .as_object_mut()
        .and_then(|members| members.remove("sha256"))
        .expect("the runner names its program's digest");
    plain["files"][0]
        .as_object_mut()
        .and_then(|members| members.remove("sha256"))
        .expect("the file names its digest");
    let assembly = assemble(
        &root,
        instance_id(),
        Some(json!({ RUNNER: runner, "neutral_plain": plain })),
    )
    .unwrap_or_else(|(code, outcome)| panic!("the section assembles: {code:?} {outcome}"));
    let [warning] = assembly.external_runners_unavailable.as_slice() else {
        panic!("one warning: {:?}", assembly.external_runners_unavailable);
    };
    names_the_file(&root, warning, 1, "sha256_mismatch");
    let row = runners_row(&assembly).expect("the external_runners row");
    assert!(row.enabled, "the other runner is available");
    assert!(
        row.outcome
            .is(ActingdCode::ConfigSubsystemConfigured.code())
    );
    assert_eq!(notes_of(&row.outcome), vec![warning.clone()]);
    let runners = EffectiveConfig::from_manifest(&assembly.manifest)
        .and_then(|effective| effective.external_runners())
        .expect("the section in effect");
    assert!(runners.recheck("neutral_plain").is_ok(), "the other runner");
    let refusal = runners.recheck(RUNNER).expect_err("the updated script");
    assert_eq!(refusal.code(), SharedCode::ExternalRunnerHashMismatch);
}

// Fix round 2 of the review: the script, then the program, moved away after the section named
// them. The start assembles; the runner is set aside (`missing`, file 1, then file 0), its recheck
// refuses it as `external_runner_hash_mismatch`, and check-config passes with the warning as a
// note and the row in its manifest. Once both are back, the same section in effect rechecks
// clean: the recheck, not the start's finding, decides each run.
#[test]
fn s2_a_moved_file_leaves_the_start_going_and_the_runner_unavailable() {
    let root = TempDir::new().expect("tempdir");
    let runner = entry(&root);
    let moved = root.path().join("moved-away.bin");
    fs::rename(root.path().join(SCRIPT_NAME), &moved).expect("move the script away");
    let assembly = set_aside(&root, &section(runner.clone()), 1, "missing");

    let path = root.path().join("actingd.config.json");
    fs::write(
        &path,
        serde_json::to_vec(&file(&root, instance_id(), Some(section(runner.clone()))))
            .expect("the configuration JSON"),
    )
    .expect("write the configuration");
    let reported = crate::check_config::run(vec![
        OsString::from("check-config"),
        OsString::from("--config"),
        path.as_os_str().to_owned(),
    ])
    .unwrap_or_else(|error| panic!("check-config passes: {}", error.outcome()));
    let noted = notes_of(&reported.outcome)
        .into_iter()
        .filter(|note| note.is(ConfigCode::ExternalRunnerUnavailable))
        .collect::<Vec<_>>();
    assert_eq!(noted, assembly.external_runners_unavailable);
    let report = reported.data.get("report").expect("the report");
    let rows = report["config_manifest"]["subsystems"]
        .as_array()
        .expect("the manifest's subsystems");
    assert!(
        rows.iter()
            .any(|row| row["name"] == EXTERNAL_RUNNERS && row["enabled"] == json!(false)),
        "{report}"
    );

    fs::rename(&moved, root.path().join(SCRIPT_NAME)).expect("put the script back");
    fs::rename(
        root.path().join(PROGRAM_NAME),
        root.path().join("moved-away.exe"),
    )
    .expect("move the program away");
    set_aside(&root, &section(runner), 0, "missing");

    fs::rename(
        root.path().join("moved-away.exe"),
        root.path().join(PROGRAM_NAME),
    )
    .expect("put the program back");
    let runners = EffectiveConfig::from_manifest(&assembly.manifest)
        .and_then(|effective| effective.external_runners())
        .expect("the section in effect");
    assert!(
        runners.recheck(RUNNER).is_ok(),
        "both files are back as written"
    );
}

// Fix round 2 of the review: a folder at the program's place, then at the script's. No regular
// file is there, so it is `missing`, never `unreadable` (which Windows' refusal to open a folder
// for reading gave before), at the start and in the recheck alike.
#[test]
fn s2_a_folder_at_a_file_place_is_missing() {
    let root = TempDir::new().expect("tempdir");
    let folder = root.path().join("a-folder");
    fs::create_dir(&folder).expect("the folder");
    let mut program = entry(&root);
    program["program"] = json!(folder);
    set_aside(&root, &section(program), 0, "missing");
    let mut script = entry(&root);
    script["files"][0]["path"] = json!(folder);
    set_aside(&root, &section(script), 1, "missing");
    // Without a digest too: a folder is no file there.
    let mut plain = entry(&root);
    plain["files"][0] = json!({ "path": folder });
    set_aside(&root, &section(plain), 1, "missing");
}

// Fix round 2 of the review: a refusal of the section's shape names the runner and, for a mistake
// of its program or of an entry of its `files`, the file by its place, never its path; with two
// runners it names the one that is wrong. A mistake of the runner itself names no file, and an
// identifier outside its form (the mistake itself) no runner.
#[test]
fn s2_a_shape_refusal_names_the_runner_and_the_file() {
    let root = TempDir::new().expect("tempdir");
    let named = |outcome: &Outcome, file: Option<usize>| {
        assert_eq!(outcome.value("external_runner"), Some(&json!(RUNNER)));
        assert_eq!(
            outcome.value("external_runner_file"),
            file.map(|file| json!(file)).as_ref()
        );
        let text = format!("{outcome:?}");
        assert!(
            !text.contains(PROGRAM_NAME) && !text.contains(SCRIPT_NAME),
            "no path in {text}"
        );
    };
    let beside = |runner: Value| json!({ "neutral_plain": entry(&root), RUNNER: runner });

    let mut program = entry(&root);
    program["sha256"] = json!("0".repeat(63));
    named(
        &refused_as(&root, &beside(program), "sha256_invalid"),
        Some(0),
    );
    let mut relative = entry(&root);
    relative["program"] = json!(PROGRAM_NAME);
    named(
        &refused_as(&root, &beside(relative), "path_not_absolute"),
        Some(0),
    );
    let mut no_program = entry(&root);
    no_program
        .as_object_mut()
        .and_then(|members| members.remove("program"))
        .expect("the runner names its program");
    named(
        &refused_as(&root, &beside(no_program), "required_missing"),
        Some(0),
    );

    let mut second = entry(&root);
    second["files"] = json!([
        { "path": root.path().join(SCRIPT_NAME) },
        { "path": SCRIPT_NAME },
    ]);
    named(
        &refused_as(&root, &beside(second), "path_not_absolute"),
        Some(2),
    );
    let mut member = entry(&root);
    member["files"][0]["size"] = json!(1);
    named(
        &refused_as(&root, &beside(member), "member_unknown"),
        Some(1),
    );

    let mut max_ms = entry(&root);
    max_ms["max_ms"] = json!(0);
    named(&refused_as(&root, &beside(max_ms), "out_of_range"), None);
    let mut probe = entry(&root);
    probe["probe"] = json!({"level": "all"});
    named(
        &refused_as(&root, &beside(probe), "probe_level_unknown"),
        None,
    );
    let mut work_dir = entry(&root);
    work_dir["work_dir"] = json!(root.path());
    named(
        &refused_as(&root, &beside(work_dir), "member_unknown"),
        None,
    );

    let outcome = refused_as(
        &root,
        &json!({ "Neutral_runner": entry(&root) }),
        "runner_id_invalid",
    );
    assert_eq!(outcome.value("external_runner"), None);
    assert_eq!(outcome.value("external_runner_file"), None);
}

// The key is never set by an instruction: an instruction naming it is `config_key_not_settable`
// with the section and without it (a key with no default counts once its section, here the top
// level, is in the configuration). The row the start records carries the section as written, its
// fixed arguments among them.
#[test]
fn s2_an_instruction_never_sets_the_section() {
    let root = TempDir::new().expect("tempdir");
    let stamp = InstructionStamp {
        set_unix_ms: 1,
        set_in_owner_epoch: "epoch".to_owned(),
        request_id: "request".to_owned(),
        channel: None,
    };
    let context = CheckContext::new(
        5_000,
        DeviceBounds {
            application_stop_ms: 60_000,
            emulator_stop_ms: 200_000,
            emulator_start_ms: 190_000,
        },
    );
    let change = [ConfigSettingChange {
        key: EXTERNAL_RUNNERS.to_owned(),
        value: Some(json!({})),
    }];
    let refused = |assembly: &RuntimeAssembly| {
        EffectiveConfig::from_manifest(&assembly.manifest)
            .expect("the configuration in effect")
            .apply(&change, &stamp, &context)
            .expect_err("no instruction sets the key")
            .failure_code()
    };

    let without = assemble(&root, instance_id(), None).expect("no section assembles");
    assert_eq!(refused(&without), ConfigCode::ConfigKeyNotSettable);

    let runner = entry(&root);
    let with = assemble(&root, instance_id(), Some(section(runner.clone())))
        .unwrap_or_else(|(code, outcome)| panic!("the section assembles: {code:?} {outcome}"));
    assert_eq!(refused(&with), ConfigCode::ConfigKeyNotSettable);
    let row = with
        .manifest
        .parameters
        .iter()
        .find(|parameter| parameter.key == EXTERNAL_RUNNERS)
        .expect("the row");
    let FactScalar::String(text) = &row.value else {
        panic!("the row is the section's JSON: {:?}", row.value);
    };
    let recorded = serde_json::from_str::<Value>(text).expect("the row's JSON");
    assert_eq!(recorded, section(runner));
    assert_eq!(recorded[RUNNER]["args"], json!(["--neutral-flag", "first"]));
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
    set_aside(&root, &section(absent), 1, "missing");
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
        assert!(assembly.external_runners_unavailable.is_empty());
    }
    // Fix round 2: the subsystem row is there only for a file that names the key, the assembly's
    // last row; an empty section's is disabled and notes nothing.
    assert!(runners_row(&without).is_none(), "no section, no row");
    let subsystem = empty.manifest.subsystems.last().expect("the rows");
    assert_eq!(subsystem.name, EXTERNAL_RUNNERS);
    assert!(!subsystem.enabled);
    assert!(notes_of(&subsystem.outcome).is_empty());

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
    assert_eq!(refusal.code(), SharedCode::ExternalRunnerHashMismatch);
    assert_eq!(refusal.file_index(), Some(1));
    let outcome = refusal.outcome();
    assert_eq!(outcome.value("external_runner"), Some(&json!(RUNNER)));
    assert_eq!(outcome.value("external_runner_file"), Some(&json!(1)));
    assert_eq!(outcome.value("state"), Some(&json!("sha256_mismatch")));

    let unknown = runners
        .recheck("neutral_other")
        .expect_err("a runner the section does not have");
    assert_eq!(unknown.code(), SharedCode::ExternalRunnerUnknown);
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

// Since 0.12.194 (`contracts/linear-steps.md`, "External steps", "The adb guard"): judged from an
// install root whose Tools lack the adb guard, a configuration that names a runner assembles with
// one warning `external_adb_guard_unready`, the guard's place and `missing`, also the row's one note
// link, the row off though the runner's own files pass; a guard of other bytes than the Tools'
// manifest lists says `sha256_mismatch`. With the guard as listed, and with an empty section, there
// is nothing to say.
#[test]
fn an_installation_without_its_adb_guard_says_so_and_starts() {
    use actingcommand_contract::external_adb::{ADB_GUARD_FILE, adb_guard_path};
    let root = TempDir::new().expect("tempdir");
    let install_root = root.path().join("installation");
    let tools = install_root.join("tools");
    fs::create_dir_all(&tools).expect("the tools' folder");
    let judged = |section: Value| {
        serde_json::from_value::<ActingdConfigFile>(file(&root, instance_id(), Some(section)))
            .expect("typed config")
            .with_install_root(install_root.clone())
            .assemble_or_refusal()
            .expect("the configuration assembles")
    };
    let says = |state: &str| {
        let assembly = judged(section(entry(&root)));
        let [warning] = assembly.external_runners_unavailable.as_slice() else {
            panic!("one warning: {:?}", assembly.external_runners_unavailable);
        };
        assert!(
            warning.is(ActingdCode::ExternalAdbGuardUnready),
            "{warning}"
        );
        assert_eq!(warning.category(), Category::Warning);
        assert_eq!(warning.value("state"), Some(&json!(state)));
        assert_eq!(
            warning.value("program"),
            Some(&json!(adb_guard_path(&install_root)))
        );
        let row = runners_row(&assembly).expect("the external_runners row");
        assert!(!row.enabled, "no runner starts without the guard");
        assert_eq!(notes_of(&row.outcome), vec![warning.clone()]);
    };
    says("missing");
    let empty = judged(json!({}));
    assert!(empty.external_runners_unavailable.is_empty());

    let guard = b"no program";
    fs::write(tools.join(ADB_GUARD_FILE), guard).expect("the guard's file");
    let manifest = json!({"files": [
        {"path": ADB_GUARD_FILE, "size_bytes": guard.len(), "sha256": sha256(guard)},
    ]});
    fs::write(tools.join("BUILD-MANIFEST.json"), manifest.to_string()).expect("the manifest");
    let ready = judged(section(entry(&root)));
    assert!(ready.external_runners_unavailable.is_empty());
    assert!(runners_row(&ready).expect("the row").enabled);

    fs::write(tools.join(ADB_GUARD_FILE), b"another").expect("another guard");
    says("sha256_mismatch");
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

// Workflow #501 S4 fix round 1 (the review's fourth finding; `actingd-config` 49, not raised): a
// runner's optional `handshake_ms`, how long the host waits for its program's reply to its
// greeting. Left out it is 30000; 1000 and 600000 are taken as written, and the recheck hands each
// back; 999 and 600001 are `out_of_range` with the range and the runner named; a text is
// `wrong_type`.
#[test]
fn s4_fix1_a_runners_handshake_ms_takes_its_default_its_bounds_and_nothing_outside() {
    let root = TempDir::new().expect("tempdir");
    let with_handshake = |handshake: Option<Value>| {
        let mut runner = entry(&root);
        if let Some(handshake) = handshake {
            runner["handshake_ms"] = handshake;
        }
        section(runner)
    };
    let in_effect = |handshake: Option<Value>| {
        let assembly = assemble(&root, instance_id(), Some(with_handshake(handshake)))
            .unwrap_or_else(|(code, _)| panic!("the section assembles: {code:?}"));
        let runners = EffectiveConfig::from_manifest(&assembly.manifest)
            .and_then(|effective| effective.external_runners())
            .expect("the section in effect");
        let declared = runners.get(RUNNER).expect("the runner").handshake_ms;
        let rechecked = runners
            .recheck(RUNNER)
            .expect("every file matches")
            .handshake_ms();
        assert_eq!(declared, rechecked);
        rechecked
    };
    assert_eq!(in_effect(None), 30_000, "left out");
    assert_eq!(in_effect(Some(json!(1_000))), 1_000);
    assert_eq!(in_effect(Some(json!(600_000))), 600_000);
    for number in [999_u64, 600_001] {
        let outcome = refused_as(&root, &with_handshake(Some(json!(number))), "out_of_range");
        assert_eq!(outcome.value("range_min"), Some(&json!(1_000)), "{number}");
        assert_eq!(
            outcome.value("range_max"),
            Some(&json!(600_000)),
            "{number}"
        );
        assert_eq!(
            outcome.value("external_runner"),
            Some(&json!(RUNNER)),
            "{number}"
        );
    }
    refused_as(&root, &with_handshake(Some(json!("30000"))), "wrong_type");
}

// Workflow #501 P2 (the coordinator's first item; `actingd-config` 51): `device_access` `proxy` is
// taken, and the recheck hands it back; a runner's optional `capture_interval_ms`, the shortest
// time between two frames a proxy program's run takes for it: left out it is 1000; 200 and 10000
// are taken as written, and the recheck hands each back; 199 and 10001 are `out_of_range` with the
// range and the runner named; a text is `wrong_type`.
#[test]
fn p2_a_proxy_runner_and_its_capture_interval_take_their_default_their_bounds_and_nothing_outside()
{
    let root = TempDir::new().expect("tempdir");
    let with_interval = |interval: Option<Value>| {
        let mut runner = entry(&root);
        runner["device_access"] = json!("proxy");
        if let Some(interval) = interval {
            runner["capture_interval_ms"] = interval;
        }
        section(runner)
    };
    let in_effect = |interval: Option<Value>| {
        let assembly = assemble(&root, instance_id(), Some(with_interval(interval)))
            .unwrap_or_else(|(code, _)| panic!("the section assembles: {code:?}"));
        let runners = EffectiveConfig::from_manifest(&assembly.manifest)
            .and_then(|effective| effective.external_runners())
            .expect("the section in effect");
        let declared = runners.get(RUNNER).expect("the runner");
        assert_eq!(declared.device_access, DeviceAccess::Proxy);
        let verified = runners.recheck(RUNNER).expect("every file matches");
        assert_eq!(verified.device_access(), DeviceAccess::Proxy);
        assert_eq!(declared.capture_interval_ms, verified.capture_interval_ms());
        verified.capture_interval_ms()
    };
    assert_eq!(in_effect(None), 1_000, "left out");
    assert_eq!(in_effect(Some(json!(200))), 200);
    assert_eq!(in_effect(Some(json!(10_000))), 10_000);
    for number in [199_u64, 10_001] {
        let outcome = refused_as(&root, &with_interval(Some(json!(number))), "out_of_range");
        assert_eq!(outcome.value("range_min"), Some(&json!(200)), "{number}");
        assert_eq!(outcome.value("range_max"), Some(&json!(10_000)), "{number}");
        assert_eq!(
            outcome.value("external_runner"),
            Some(&json!(RUNNER)),
            "{number}"
        );
    }
    refused_as(&root, &with_interval(Some(json!("1000"))), "wrong_type");
}

// External runners E3 (`contracts/runtime-config.md`, "External runners"; `actingd-config` 67): a
// runner's optional `label` and `describe`, which no run reads: taken as written and kept in the
// section in effect and in the start's record of its parameters, absent when left out; a label that
// is not one line of 1 to 128 bytes is `label_invalid`; a `describe` without one of its three
// members `required_missing`, with another one `member_unknown`, with a relative file
// `path_not_absolute`, with a text that is no JSON pointer `pointer_invalid`, and with a file the
// runner does not register `describe_file_unregistered`; each names the runner.
#[test]
fn e3_a_runners_label_and_description_are_kept_as_written_and_checked() {
    let root = TempDir::new().expect("tempdir");
    let script = root.path().join(SCRIPT_NAME);
    let with = |member: &str, value: Value| {
        let mut runner = entry(&root);
        runner[member] = value;
        section(runner)
    };
    let described = |member: &str, value: Value| {
        let mut describe = json!({"file": script, "name": "/name", "version": "/a~1b/~0c"});
        describe[member] = value;
        with("describe", describe)
    };
    let in_effect = |section: Value| {
        let assembly = assemble(&root, instance_id(), Some(section))
            .unwrap_or_else(|(code, _)| panic!("the section assembles: {code:?}"));
        EffectiveConfig::from_manifest(&assembly.manifest)
            .and_then(|effective| effective.external_runners())
            .expect("the section in effect")
            .get(RUNNER)
            .expect("the runner")
            .clone()
    };
    let bare = in_effect(section(entry(&root)));
    assert_eq!((bare.label, bare.describe), (None, None));
    let longest = "n".repeat(128);
    for label in ["A neutral engine", longest.as_str()] {
        let runner = in_effect(with("label", json!(label)));
        assert_eq!(runner.label.as_deref(), Some(label));
    }
    let runner = in_effect(described("name", json!("/name")));
    let describe = runner.describe.expect("the description");
    assert_eq!(describe.file, script);
    assert_eq!(
        (describe.name.as_str(), describe.version.as_str()),
        ("/name", "/a~1b/~0c")
    );

    let too_long = "n".repeat(129);
    let refused = [
        (with("label", json!("")), "label_invalid"),
        (with("label", json!("two\nlines")), "label_invalid"),
        (with("label", json!(too_long)), "label_invalid"),
        (with("label", json!(7)), "wrong_type"),
        (
            with("describe", json!({"file": script})),
            "required_missing",
        ),
        (described("size", json!(1)), "member_unknown"),
        (described("file", json!(SCRIPT_NAME)), "path_not_absolute"),
        (described("name", json!("name")), "pointer_invalid"),
        (described("version", json!("/a~2")), "pointer_invalid"),
        (
            described("file", json!(root.path().join("other.txt"))),
            "describe_file_unregistered",
        ),
    ];
    for (section, problem) in refused {
        let outcome = refused_as(&root, &section, problem);
        assert_eq!(
            outcome.value("external_runner"),
            Some(&json!(RUNNER)),
            "{section}"
        );
    }
}
