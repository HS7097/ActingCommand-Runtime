// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 CONFIG-PREFLIGHT (contracts/actingd-check-config.md, "Invocation"): check-config's
// `--instructions` checks the configuration in effect over the instructions as a start checks
// what it records from it, before anything is recorded or stopped.
// - c1: the records a start writes, from manifests built by hand: one instance's fact of 257 rows
//   is refused `runtime_fact_record_list_too_large` naming that fact
//   (`config.parameters.instance.<instance id>`), 257 against 256, and 256 rows pass; 257 restored
//   instruction rows are refused naming `host.config_overrides` likewise, and 256 pass.
// - c2: eleven fixture instances, each naming two keys whose default is none (its template
//   allowance and its template variants), and one instruction per instance on a third such key
//   (its own blackout list), so that their rows together pass the bound of the one fact a build
//   before the split recorded: check-config with `--instructions` passes and restores every
//   instruction, each instance's rows being a fact of its own.
// - c3 (fix round 1): the list of records check-config checks is written apart from the start's,
//   so it is held to it: two fixture instances, a first run that takes an instruction on each one's
//   own blackout list (a key whose default is none, which the file does not write), then a start of
//   the same file that restores them. The keys of the configuration records that start holds
//   (`host.config_overrides` and every `config.` record but the start's own `config.start` and the
//   policy catalog's `config.catalog*`) are the keys of the records check-config's preflight checks
//   of the same file and the same instructions; a key either side lacks is named.
// - c4 (External runners E0): a runner that names 3500 files with a digest each, in a file under the
//   configuration's own size bound, makes `config.parameters.top_level` larger than one snapshot
//   part carries, which the first seal of a Runtime started on it would stop over. check-config
//   refuses it at stage `config_validate`, without `--instructions` and with it,
//   `runtime_fact_snapshot_payload_too_large` naming the record (`fact_key`) and its bytes
//   (`actual_bytes`) against the bound (`limit_bytes`).
// - c5 (External runners E0): the same record at exactly the bound passes check-config both ways;
//   one byte more is refused both ways.
// The ids, aliases and paths are made up.

use super::*;
use actingcommand_contract::{
    CONFIG_CATALOG_FACT_KEY, CONFIG_OVERRIDES_FACT_KEY, CONFIG_START_FACT_KEY,
    CONFIG_TOP_LEVEL_SECTION, ConfigParameter, ConfigParameterSource, ConfigSettingChange,
    EventActor, EventSource, FactScalar, FactValue, IdentifierIssuer, InstallConfigPurpose,
    MAX_RUNTIME_FACT_RECORD_ROWS, MAX_RUNTIME_FACT_SNAPSHOT_BYTES, OriginModule,
    RuntimeConfigManifest, RuntimeFactScope, config_instance_parameters_fact_key,
    config_parameters_fact_key,
};
use actingcommand_runtime_client::{RuntimeChannel, RuntimeClient, RuntimeClientConfig};
use actingcommand_runtime_config::scheduling::INSTANCE_BLACKOUT;
use actingcommand_runtime_config::{canonical_json, instance_key};
use actingcommand_runtime_host::RuntimeHost;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// c1: the instance whose rows the hand-built manifests hold.
const INSTANCE: &str = "instance_00000000000000000000000000000515";
/// c2: the instances of the configuration.
const FLEET: usize = 11;
/// c2: the `schema` of the file `--instructions` names.
const INSTRUCTIONS_SCHEMA: &str = "actingcommand.actingd.check-config.instructions.v1";

/// c1: `count` rows of [`INSTANCE`], as a manifest's parameters.
fn instance_rows(count: usize) -> Vec<ConfigParameter> {
    (0..count)
        .map(|row| ConfigParameter {
            key: format!("instance.{INSTANCE}.member_{row:03}"),
            value: FactScalar::Integer(1),
            source: ConfigParameterSource::Default,
            settable: false,
        })
        .collect()
}

fn manifest(parameters: Vec<ConfigParameter>) -> RuntimeConfigManifest {
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// c1: `count` restored `host.config_overrides` rows.
fn override_rows(count: usize) -> Vec<BTreeMap<String, FactScalar>> {
    (0..count)
        .map(|row| {
            BTreeMap::from([(
                "config_key".to_owned(),
                FactScalar::String(format!("instance.{INSTANCE}.member_{row:03}")),
            )])
        })
        .collect()
}

/// c1: the values of a refusal of a record list past its bound.
fn too_large(refused: Option<(Code, Outcome)>) -> (Value, Value, Value) {
    let (code, outcome) = refused.expect("refused");
    assert_eq!(code.as_str(), outcome.code().as_str(), "{outcome}");
    assert_eq!(
        outcome.code().as_str(),
        "runtime_fact_record_list_too_large",
        "{outcome}"
    );
    let value = |key: &str| outcome.value(key).cloned().unwrap_or(Value::Null);
    (value("fact_key"), value("count"), value("limit_count"))
}

#[test]
fn preflight_c1_a_record_a_start_could_not_write_is_refused_naming_it_and_the_bound_passes() {
    let file_layer = manifest(Vec::new());
    let past = MAX_RUNTIME_FACT_RECORD_ROWS + 1;

    // One instance's fact past the bound, then at it.
    let refused = crate::check_config::start_records_refusal(
        &file_layer,
        None,
        None,
        &manifest(instance_rows(past)),
    );
    assert_eq!(
        too_large(refused),
        (
            json!(config_instance_parameters_fact_key(INSTANCE)),
            json!(past),
            json!(MAX_RUNTIME_FACT_RECORD_ROWS),
        )
    );
    assert!(
        crate::check_config::start_records_refusal(
            &file_layer,
            None,
            None,
            &manifest(instance_rows(MAX_RUNTIME_FACT_RECORD_ROWS)),
        )
        .is_none()
    );

    // The restored instructions past the bound, then at it.
    let refused = crate::check_config::start_records_refusal(
        &file_layer,
        None,
        Some(override_rows(past)),
        &manifest(Vec::new()),
    );
    assert_eq!(
        too_large(refused),
        (
            json!(actingcommand_contract::CONFIG_OVERRIDES_FACT_KEY),
            json!(past),
            json!(MAX_RUNTIME_FACT_RECORD_ROWS),
        )
    );
    assert!(
        crate::check_config::start_records_refusal(
            &file_layer,
            None,
            Some(override_rows(MAX_RUNTIME_FACT_RECORD_ROWS)),
            &manifest(Vec::new()),
        )
        .is_none()
    );
}

fn instance_id() -> String {
    match serde_json::to_value(
        IdentifierIssuer::new()
            .expect("issuer")
            .mint_instance_id()
            .expect("instance id")
            .transport(),
    ) {
        Ok(Value::String(id)) => id,
        other => panic!("an instance id is text: {other:?}"),
    }
}

/// c2: a fixture instance's entry naming its template allowance and its template variants, two
/// keys whose default is none.
fn fixture_entry(alias: &str, id: &str) -> Value {
    json!({
        "alias": alias,
        "instance_id": id,
        "fixture_backend": {
            "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}],
            "max_inputs": 1
        },
        "execution": {"template_allowance_milli": 30, "template_variants": ["tablet"]},
    })
}

/// c2: a `host.config_overrides` row setting the instance's own blackout list, a key whose default
/// is none that the file does not write, each field its fact scalar, as a start reads it.
fn blackout_row(id: &str) -> Value {
    let away = json!([{"kind": "once", "id": "away", "from_unix_ms": 1_800_000_000_000_u64,
        "until_unix_ms": 1_800_003_600_000_u64}]);
    json!({
        "config_key": {"type": "string", "value": instance_key(id, INSTANCE_BLACKOUT)},
        "value_json": {"type": "string", "value": canonical_json(&away)},
        "base_json": {"type": "string", "value": "null"},
        "base_source": {"type": "string", "value": "default"},
        "set_unix_ms": {"type": "timestamp_ms", "value": 1},
        "set_in_owner_epoch": {"type": "string", "value": "epoch_neutral"},
        "request_id": {"type": "string", "value": "request_neutral"}
    })
}

#[test]
fn preflight_c2_eleven_instances_with_an_instruction_each_pass_check_config() {
    let temp = TempDir::new().expect("tempdir");
    let state_root = temp.path().join("state");
    fs::create_dir_all(&state_root).expect("the state root");
    let ids = (0..FLEET).map(|_| instance_id()).collect::<Vec<_>>();
    let entries = ids
        .iter()
        .enumerate()
        .map(|(index, id)| fixture_entry(&format!("neutral.p{index:02}"), id))
        .collect::<Vec<_>>();
    let path = temp.path().join("candidate.json");
    let document = json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": state_root,
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": entries,
    });
    fs::write(&path, serde_json::to_vec(&document).expect("the JSON")).expect("the candidate");
    let instructions = temp.path().join("instructions.json");
    let rows = ids
        .iter()
        .map(String::as_str)
        .map(blackout_row)
        .collect::<Vec<_>>();
    fs::write(
        &instructions,
        serde_json::to_vec(&json!({"schema": INSTRUCTIONS_SCHEMA, "rows": rows}))
            .expect("the JSON"),
    )
    .expect("the instructions file");

    let arguments = vec![
        OsString::from("check-config"),
        OsString::from("--config"),
        path.as_os_str().to_owned(),
        OsString::from("--instructions"),
        instructions.as_os_str().to_owned(),
    ];
    let (outcome, report) = match crate::check_config::run(arguments) {
        Ok(reported) => {
            let report = reported.data.get("report").cloned().unwrap_or(Value::Null);
            (reported.outcome, report)
        }
        Err(error) => (error.outcome(), Value::Null),
    };
    assert_eq!(outcome.code().as_str(), "check_config_passed", "{outcome}");
    // Every instruction restored.
    assert_eq!(
        report["instructions"],
        json!({"rows": FLEET, "not_restored": []}),
        "{report}"
    );
    // The file's per-instance rows and one restored row per instance together pass one record's
    // bound: the one fact of a build before the split could not hold them.
    let file_rows = report["config_manifest"]["parameters"]
        .as_array()
        .expect("the manifest's rows")
        .iter()
        .filter(|row| {
            row["key"]
                .as_str()
                .is_some_and(|key| key.starts_with("instance."))
        })
        .count();
    assert!(
        file_rows + FLEET > MAX_RUNTIME_FACT_RECORD_ROWS,
        "{file_rows} rows and {FLEET} instructions"
    );
}

/// c3: a fixture instance's entry that names nothing else.
fn bare_entry(alias: &str, id: &str) -> Value {
    json!({
        "alias": alias,
        "instance_id": id,
        "fixture_backend": {
            "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}],
            "max_inputs": 1
        },
    })
}

/// c3: a host running the configuration file at `path`, read and assembled as a start reads and
/// assembles it, its provider the assembly's.
fn started(path: &Path) -> RuntimeHost {
    let read = load_for(path, InstallConfigPurpose::CandidateCheck).expect("the file reads");
    let assembly = crate::assemble_configuration(read)
        .unwrap_or_else(|error| panic!("the file assembles: {}", error.outcome()));
    let provider = assembly.provider;
    RuntimeHost::start_with_provider(
        assembly.host.with_frame_cleaner_held_for_test(),
        |startup| provider.assemble_provider(startup),
    )
    .expect("the host starts")
}

#[test]
fn preflight_c3_check_config_checks_the_records_a_start_of_the_file_and_instructions_writes() {
    let temp = TempDir::new().expect("tempdir");
    let state_root = temp.path().join("state");
    fs::create_dir_all(&state_root).expect("the state root");
    let ids = [instance_id(), instance_id()];
    let path = temp.path().join("actingd.config.json");
    let document = json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": state_root,
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": [bare_entry("neutral.c3a", &ids[0]), bare_entry("neutral.c3b", &ids[1])],
    });
    fs::write(&path, serde_json::to_vec(&document).expect("the JSON")).expect("the file");

    // A first run takes an instruction on each instance's own blackout list.
    let host = started(&path);
    let client = RuntimeClient::connect(RuntimeClientConfig::new(
        state_root.as_path(),
        RuntimeChannel::Cli,
        EventActor::Cli,
        EventSource::Cli,
    ))
    .expect("connect a client");
    let away = json!([{"kind": "once", "id": "away", "from_unix_ms": 1_800_000_000_000_u64,
        "until_unix_ms": 1_800_003_600_000_u64}]);
    let changes = ids
        .iter()
        .map(|id| ConfigSettingChange {
            key: instance_key(id, INSTANCE_BLACKOUT),
            value: Some(away.clone()),
        })
        .collect::<Vec<_>>();
    client
        .configure_settings(changes, None)
        .unwrap_or_else(|error| panic!("the instructions are taken: {:?}", error.outcome()));
    drop(client);
    host.close().expect("close the host");

    // A start of the same file restores them: the records it holds.
    let host = started(&path);
    let records = host
        .runtime_fact_snapshot()
        .expect("the Runtime's facts")
        .records;
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
    let rows = records
        .iter()
        .find(|record| {
            record.scope == RuntimeFactScope::Runtime && record.key == CONFIG_OVERRIDES_FACT_KEY
        })
        .map(|record| match &record.value {
            FactValue::RecordList(rows) => rows.clone(),
            other => panic!("host.config_overrides is a record list: {other:?}"),
        })
        .expect("the instructions the start restored");
    assert_eq!(rows.len(), ids.len(), "{rows:?}");
    let written = records
        .iter()
        .filter(|record| record.scope == RuntimeFactScope::Runtime)
        .map(|record| record.key.as_str())
        .filter(|key| {
            *key == CONFIG_OVERRIDES_FACT_KEY
                || (key.starts_with("config.")
                    && *key != CONFIG_START_FACT_KEY
                    && !key.starts_with(CONFIG_CATALOG_FACT_KEY))
        })
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();

    // check-config's preflight of the same file over the same rows, handed over as
    // `restored_instructions` hands them: the restored rows when there are any, and the manifest in
    // effect over them.
    let read = load_for(&path, InstallConfigPurpose::CandidateCheck).expect("the file reads");
    let assembly = crate::assemble_configuration(read)
        .unwrap_or_else(|error| panic!("the file assembles: {}", error.outcome()));
    let Ok((effective, not_restored)) =
        crate::check_config::restored_over(&assembly.host, &assembly.manifest, &rows)
    else {
        panic!("check-config restores the instructions");
    };
    assert!(not_restored.is_empty(), "{not_restored:?}");
    let checked = crate::check_config::start_records(
        &assembly.manifest,
        assembly.config_selection.as_ref(),
        (!rows.is_empty()).then(|| effective.override_rows()),
        &effective.manifest(),
    )
    .into_iter()
    .map(|record| record.key)
    .collect::<BTreeSet<_>>();

    let unchecked = written.difference(&checked).collect::<Vec<_>>();
    let unwritten = checked.difference(&written).collect::<Vec<_>>();
    assert!(
        unchecked.is_empty() && unwritten.is_empty(),
        "written by the start but not checked: {unchecked:?}; checked but not written by the \
         start: {unwritten:?}"
    );
}

/// c4: how many files the runner of the configuration names: with a digest each, more than one
/// snapshot part carries, in a file under the configuration's own size bound.
const RUNNER_FILES: usize = 3_500;

/// c4, c5: the configuration file of one bare instance whose `external_runners` is `runner`, and
/// an instructions file of no rows, both written into `root`.
fn runner_files(root: &TempDir, id: &str, runner: &Value) -> (PathBuf, PathBuf) {
    let state_root = root.path().join("state");
    fs::create_dir_all(&state_root).expect("the state root");
    let path = root.path().join("actingd.config.json");
    let document = json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": state_root,
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": [bare_entry("neutral.c4", id)],
        "external_runners": {"neutral_runner": runner},
    });
    fs::write(&path, serde_json::to_vec(&document).expect("the JSON")).expect("the file");
    let instructions = root.path().join("instructions.json");
    let rows = json!({"schema": INSTRUCTIONS_SCHEMA, "rows": []});
    fs::write(&instructions, serde_json::to_vec(&rows).expect("the JSON")).expect("the rows");
    (path, instructions)
}

/// c4, c5: check-config of `path`, with `--instructions` when a file is given.
fn checked(path: &Path, instructions: Option<&Path>) -> Result<(), Outcome> {
    let mut arguments = vec![
        OsString::from("check-config"),
        OsString::from("--config"),
        path.as_os_str().to_owned(),
    ];
    if let Some(instructions) = instructions {
        arguments.push(OsString::from("--instructions"));
        arguments.push(instructions.as_os_str().to_owned());
    }
    crate::check_config::run(arguments)
        .map(|_| ())
        .map_err(|error| error.outcome())
}

/// c4: a runner that names [`RUNNER_FILES`] files with a digest each; none of them is there.
fn runner_of_many_files(root: &TempDir) -> Value {
    let folder = root.path().join("neutral");
    let files = (0..RUNNER_FILES)
        .map(|index| {
            json!({"path": folder.join(format!("part_{index:04}.bin")), "sha256": "a".repeat(64)})
        })
        .collect::<Vec<_>>();
    json!({
        "program": folder.join("neutral.exe"),
        "files": files,
        "max_ms": 1_000,
        "device_access": "lent",
    })
}

/// c4, c5: asserts that `refused` names the record of the top-level keys past the bound: its bytes.
fn too_many_bytes(refused: Result<(), Outcome>) -> u64 {
    let Err(outcome) = refused else {
        panic!("check-config refuses the configuration");
    };
    assert_eq!(
        outcome.code().as_str(),
        "runtime_fact_snapshot_payload_too_large",
        "{outcome}"
    );
    assert_eq!(outcome.value("stage"), Some(&json!("config_validate")));
    assert_eq!(
        outcome.value("fact_key"),
        Some(&json!(config_parameters_fact_key(CONFIG_TOP_LEVEL_SECTION)))
    );
    assert_eq!(
        outcome.value("limit_bytes"),
        Some(&json!(MAX_RUNTIME_FACT_SNAPSHOT_BYTES))
    );
    outcome
        .value("actual_bytes")
        .and_then(Value::as_u64)
        .expect("the record's bytes")
}

#[test]
fn preflight_c4_a_runner_of_too_many_files_is_refused_naming_the_record_its_bytes_and_the_bound() {
    let root = TempDir::new().expect("tempdir");
    let (path, instructions) = runner_files(&root, &instance_id(), &runner_of_many_files(&root));
    for instructions in [None, Some(instructions.as_path())] {
        let bytes = too_many_bytes(checked(&path, instructions));
        assert!(bytes > MAX_RUNTIME_FACT_SNAPSHOT_BYTES as u64, "{bytes}");
    }
}

/// c5: a runner with one argument of `argument` bytes.
fn runner_of_argument(root: &TempDir, argument: usize) -> Value {
    json!({
        "program": root.path().join("neutral.exe"),
        "args": ["x".repeat(argument)],
        "max_ms": 1_000,
        "device_access": "lent",
    })
}

#[test]
fn preflight_c5_a_record_at_the_bound_of_a_snapshot_part_passes_and_one_byte_more_is_refused() {
    let root = TempDir::new().expect("tempdir");
    let id = instance_id();
    let (path, _) = runner_files(&root, &id, &runner_of_argument(&root, 0));
    let read = load_for(&path, InstallConfigPurpose::CandidateCheck).expect("the file reads");
    let assembly = crate::assemble_configuration(read)
        .unwrap_or_else(|error| panic!("the file assembles: {}", error.outcome()));
    let bytes = assembly
        .manifest
        .parameter_section_fact_record(CONFIG_TOP_LEVEL_SECTION, 0, OriginModule::Runtime)
        .snapshot_part_bytes()
        .expect("the record's bytes");
    let room = MAX_RUNTIME_FACT_SNAPSHOT_BYTES - bytes;

    let (path, instructions) = runner_files(&root, &id, &runner_of_argument(&root, room));
    for instructions in [None, Some(instructions.as_path())] {
        checked(&path, instructions).unwrap_or_else(|refused| panic!("at the bound: {refused}"));
    }
    let (path, instructions) = runner_files(&root, &id, &runner_of_argument(&root, room + 1));
    for instructions in [None, Some(instructions.as_path())] {
        assert_eq!(
            too_many_bytes(checked(&path, instructions)),
            MAX_RUNTIME_FACT_SNAPSHOT_BYTES as u64 + 1
        );
    }
}
