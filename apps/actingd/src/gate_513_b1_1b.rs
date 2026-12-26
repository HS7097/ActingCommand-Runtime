// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-1b (the coordinator's shape for changing instances while the Runtime runs): the
// apply of `ApplyInstanceChange` through the daemon's own reader and backend table, on real files.
// A configuration of the fixture A is read and assembled as a start reads and assembles it, and a
// Runtime host runs it with the reader and the backend table the start's provider offers. The test
// then writes the configuration file itself (as the Lab's swap leaves it) and sends the apply of its
// hash through the client; a restart reads the file on disk as the start reads it. The ids, names
// and paths are made up; no device is touched.

use crate::config::{self, ScheduledExecutionMode};
use crate::instance_change::ReadConfig;
use crate::{registry_mode, validate_scheduled_execution_mode};
use actingcommand_contract::{
    EventActor, EventSource, FactScalar, FactValue, IdentifierIssuer, InstallConfigPurpose,
    InstanceChangeKind, InstanceId,
};
use actingcommand_runtime_client::{RuntimeChannel, RuntimeClient, RuntimeClientConfig};
use actingcommand_runtime_host::RuntimeHost;
use actingcommand_runtime_host::codes::InstanceChangeProblem;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

const A: &str = "b1_1b.a";
const C: &str = "b1_1b.c";
/// The configuration file's name.
pub(super) const LIVE: &str = "actingd.config.json";

pub(super) fn instance_id() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// A fixture entry (no device) of `alias` and `id`.
pub(super) fn entry(alias: &str, id: InstanceId) -> Value {
    json!({
        "alias": alias,
        "instance_id": id,
        "fixture_backend": {
            "frames": [{"width": 1, "height": 1, "rgb": [1, 2, 3]}],
            "max_inputs": 1
        }
    })
}

/// The configuration file's JSON around `entries`, its state root under `root`.
pub(super) fn file(root: &Path, entries: Vec<Value>) -> Value {
    json!({
        "schema_version": "actingcommand.actingd.config.v1",
        "state_root": root.join("state"),
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": entries,
    })
}

/// Writes `value` to `path` and returns the bytes' `sha256:<hex>`.
pub(super) fn write(path: &Path, value: &Value) -> String {
    let bytes = serde_json::to_vec_pretty(value).expect("the file's bytes");
    fs::write(path, &bytes).expect("write the file");
    actingcommand_runtime_config::sha256_text(&bytes)
}

/// A host running the configuration of A written under `root`, started as the daemon starts it
/// (the reader of its file and the provider's backend table), and a client of it.
fn start(root: &TempDir, a: InstanceId) -> (RuntimeHost, RuntimeClient, Value) {
    let in_use = file(root.path(), vec![entry(A, a)]);
    write(&root.path().join(LIVE), &in_use);
    let (host, client) = start_from_file(root);
    (host, client, in_use)
}

/// A host running the configuration file under `root` as it is on disk, started as the daemon
/// starts it (the reader of its file and the provider's backend table), and a client of it.
pub(super) fn start_from_file(root: &TempDir) -> (RuntimeHost, RuntimeClient) {
    let live = root.path().join(LIVE);
    let read_file =
        config::load_for(&live, InstallConfigPurpose::CandidateCheck).expect("the file reads");
    let read = ReadConfig::of(&read_file);
    let assembly = crate::assemble_configuration(read_file)
        .unwrap_or_else(|error| panic!("the file assembles: {}", error.outcome()));
    let reader = read
        .reassembler(assembly.device_bindings, &assembly.device_groups)
        .expect("a file the start's reader read has a canonical form");
    let resource_packages = crate::admit_resource_packages(&assembly.resource_packages)
        .unwrap_or_else(|error| panic!("the packages admit: {}", error.outcome()));
    let provider = assembly.provider;
    let host = RuntimeHost::start_with_provider(
        assembly
            .host
            .with_resource_packages(resource_packages)
            .with_emulator_autostart(assembly.emulator_autostart)
            .with_frame_cleaner_held_for_test()
            .with_instance_reassembler(Arc::new(reader)),
        |startup| provider.assemble_provider(startup),
    )
    .expect("the host starts");
    let state_root = root.path().join("state");
    let client = RuntimeClient::connect(RuntimeClientConfig::new(
        state_root.as_path(),
        RuntimeChannel::Cli,
        EventActor::Cli,
        EventSource::Cli,
    ))
    .expect("connect a client");
    (host, client)
}

/// What a Runtime holds of its configuration file and of its instances' first-start pauses: the
/// configuration facts it recorded from the file (`config.selection`, `config.subsystems`, each
/// `config.parameters.<section>`), its held pauses (`host.scheduling_pause`, each row by its scope,
/// alias and reason: a restart restores a pause in an epoch of its own, which the row says) and
/// the instances whose first-start pause was applied (`host.start_pause_applied`), each by its
/// key.
pub(super) fn file_state(host: &RuntimeHost) -> BTreeMap<String, FactValue> {
    host.runtime_fact_snapshot()
        .expect("the Runtime's facts")
        .records
        .into_iter()
        .filter(|record| {
            record.key == actingcommand_contract::CONFIG_SELECTION_FACT_KEY
                || record.key == actingcommand_contract::CONFIG_SUBSYSTEMS_FACT_KEY
                || record
                    .key
                    .starts_with(actingcommand_contract::CONFIG_PARAMETERS_FACT_PREFIX)
                || record.key == "host.scheduling_pause"
                || record.key == "host.start_pause_applied"
        })
        .map(|record| match record.value {
            FactValue::RecordList(rows) if record.key == "host.scheduling_pause" => {
                let rows = rows
                    .into_iter()
                    .map(|row| {
                        row.into_iter()
                            .filter(|(field, _)| {
                                matches!(
                                    field.as_str(),
                                    "scope" | "instance_alias" | "pause_reason"
                                )
                            })
                            .collect()
                    })
                    .collect();
                (record.key, FactValue::RecordList(rows))
            }
            value => (record.key, value),
        })
        .collect()
}

/// The problem of a refused apply.
pub(super) fn problem(refused: &actingcommand_runtime_client::RuntimeClientError) -> String {
    refused
        .outcome()
        .value("instance_change_problem")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("a refusal of the change: {}", refused.outcome()))
        .to_owned()
}

// (1) The configuration file with the fixture C added last, declaring `start_paused`, applied
// through the client: the answer names C's add, not a dry run, with the file's hash; the host holds
// C as a fixture simulation, so a configured scheduled task of fixture simulations run on C passes
// the policy driver's check of its mode (where an unknown instance ends the driver); C is held by
// its first-start pause. The same file applied again is no change any more (the reader took it as
// the configuration in use): `unsupported_change`.
#[test]
fn b1_1b_actingd_a_fixture_added_to_the_file_is_applied_and_the_driver_knows_it() {
    let root = TempDir::new().expect("tempdir");
    let (a, c) = (instance_id(), instance_id());
    let (host, client, in_use) = start(&root, a);
    assert_eq!(
        registry_mode(&host, C).expect("the mode of C"),
        None,
        "C is not registered before the apply"
    );
    let mut added = entry(C, c);
    added["start_paused"] = json!(true);
    let mut applied = in_use.clone();
    applied["instances"]
        .as_array_mut()
        .expect("the entries")
        .push(added);
    let sha256 = write(&root.path().join(LIVE), &applied);
    let change = client
        .apply_instance_change(&sha256, None, false)
        .unwrap_or_else(|error| panic!("C is added: {}", error.outcome()));
    assert!(!change.dry_run);
    assert_eq!(change.config_sha256, sha256);
    assert_eq!(change.kind, InstanceChangeKind::Add);
    assert_eq!(change.instance_alias.as_deref(), Some(C));
    assert_eq!(change.instance_id, Some(c));
    let mode = registry_mode(&host, C).expect("the mode of C");
    assert_eq!(mode, Some(ScheduledExecutionMode::FixtureSimulation));
    validate_scheduled_execution_mode(ScheduledExecutionMode::FixtureSimulation, mode)
        .unwrap_or_else(|error| panic!("a scheduled task on C passes: {}", error.outcome()));
    let pauses = host
        .runtime_fact_snapshot()
        .expect("the Runtime's facts")
        .records
        .into_iter()
        .find(|record| record.key == "host.scheduling_pause")
        .expect("the held pauses");
    let held_by_its_rule = match &pauses.value {
        actingcommand_contract::FactValue::RecordList(rows) => rows.iter().any(|row| {
            row.get("instance_alias") == Some(&FactScalar::String(C.to_owned()))
                && row.get("pause_reason")
                    == Some(&FactScalar::String(
                        actingcommand_contract::INSTANCE_ADDED_PAUSE_REASON.to_owned(),
                    ))
        }),
        _ => false,
    };
    assert!(
        held_by_its_rule,
        "C is held by its first-start pause: {pauses:?}"
    );

    let again = client
        .apply_instance_change(&sha256, None, false)
        .expect_err("the applied file is in use");
    assert_eq!(
        problem(&again),
        InstanceChangeProblem::UnsupportedChange.as_str()
    );
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// (2) Refused applies of the configuration file, each changing nothing: C naming a resource package
// that is not there (`candidate_invalid`, the start's refusal of the package its cause), C not
// declaring `start_paused` (`unsupported_change`), a hash that is not the file's
// (`config_changed`), and an apply that names a candidate (`candidate_name_invalid`). C stays
// unregistered after each.
#[test]
fn b1_1b_actingd_a_package_a_start_refuses_and_an_entry_not_held_are_refused() {
    let root = TempDir::new().expect("tempdir");
    let (a, c) = (instance_id(), instance_id());
    let (host, client, in_use) = start(&root, a);
    let with = |added: Value| {
        let mut applied = in_use.clone();
        applied["instances"]
            .as_array_mut()
            .expect("the entries")
            .push(added);
        applied
    };
    let mut missing_package = entry(C, c);
    missing_package["start_paused"] = json!(true);
    missing_package["resource_package"] = json!(root.path().join("missing-package"));
    let not_held = entry(C, c);
    let mut held = entry(C, c);
    held["start_paused"] = json!(true);
    let live = root.path().join(LIVE);
    for (value, part, other_hash, expected) in [
        (
            with(missing_package),
            None,
            false,
            InstanceChangeProblem::CandidateInvalid,
        ),
        (
            with(not_held),
            None,
            false,
            InstanceChangeProblem::UnsupportedChange,
        ),
        (
            with(held.clone()),
            None,
            true,
            InstanceChangeProblem::ConfigChanged,
        ),
        (
            with(held),
            Some(format!("{LIVE}.new-1.part")),
            false,
            InstanceChangeProblem::CandidateNameInvalid,
        ),
    ] {
        let mut sha256 = write(&live, &value);
        if other_hash {
            let last = if sha256.ends_with('0') { "1" } else { "0" };
            sha256.replace_range(sha256.len() - 1.., last);
        }
        let refused = client
            .apply_instance_change(&sha256, part.as_deref(), false)
            .expect_err("refused");
        assert_eq!(problem(&refused), expected.as_str());
        assert_eq!(
            registry_mode(&host, C).expect("the mode of C"),
            None,
            "{expected:?}: C is not registered"
        );
    }
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// (3) The configuration file with the fixture C added last, declaring `start_paused`, applied through
// the client; then the host closed and the same root started from the file on disk as the daemon
// starts it (the daemon's own reading and assembly of the file, not what its reader handed the
// apply): the configuration facts recorded from the file, the held pauses (C held by
// `instance.added`) and the instances whose first-start pause was applied are after the restart
// what the apply left, and C is a fixture simulation in both.
#[test]
fn b1_1b_actingd_a_restart_of_the_applied_file_holds_what_the_apply_took() {
    let root = TempDir::new().expect("tempdir");
    let (a, c) = (instance_id(), instance_id());
    let (host, client, in_use) = start(&root, a);
    let mut added = entry(C, c);
    added["start_paused"] = json!(true);
    let mut applied = in_use.clone();
    applied["instances"]
        .as_array_mut()
        .expect("the entries")
        .push(added);
    let sha256 = write(&root.path().join(LIVE), &applied);
    client
        .apply_instance_change(&sha256, None, false)
        .unwrap_or_else(|error| panic!("C is added: {}", error.outcome()));
    let after_apply = file_state(&host);
    assert_eq!(
        registry_mode(&host, C).expect("the mode of C"),
        Some(ScheduledExecutionMode::FixtureSimulation)
    );
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");

    let (restarted, client) = start_from_file(&root);
    assert_eq!(
        registry_mode(&restarted, C).expect("the mode of C"),
        Some(ScheduledExecutionMode::FixtureSimulation)
    );
    assert_eq!(file_state(&restarted), after_apply);
    drop(client);
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");
}
