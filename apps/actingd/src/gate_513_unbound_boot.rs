// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513, a phone without a binding stops neither a start nor an update (since 0.12.205;
// contracts/device-binding.md, "The private binding file" and "Unbound handset";
// contracts/actingd-check-config.md): one configuration file with an Android handset the private
// binding file binds no device to and another application beside it, in composer mode, judged by
// check-config and then started as the daemon starts it (`gate_513_b1_1b`'s host and client, on real
// files). The ids, names and paths are made up; the other application is a fixture; no device is
// touched.
// - `s2_an_unbound_handset_passes_check_config_with_a_note_and_the_others_start`: check-config is
//   `check_config_passed` with one note `device_binding_missing` naming the handset alone; the start
//   of the same file goes on, the handset unavailable to scheduling under `device_link:unbound` and
//   the other application available. The handset's adb, a program that writes down each command it is
//   given, is given none from check-config to the Runtime's close (every other way in, entry by entry:
//   the runtime-host's `gate_513_unbound_entries`).
// - `s2_each_unbound_handset_has_its_note_and_a_broken_file_still_refuses`: two handsets without a
//   row, beside one bound, have a note each in the configuration's order; a binding file that is no
//   document still refuses the whole configuration (`device_binding_file_invalid`).

use crate::check_config;
use crate::gate_513_b1_1b::{LIVE, entry, file, instance_id, start_from_file, write};
use crate::schedule_fixture::{bundle, rule, schedule, write_json};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    DEVICE_BINDINGS_SCHEMA, EventPayload, EventQuery, EventType, FactContent, FactPayload,
    FactScope, FactValue, InstanceId,
};
#[cfg(windows)]
use actingcommand_device::{Adb, AdbConfig};
use actingcommand_ledger::{GlobalLedger, GlobalLedgerEvidenceConfig};
use actingcommand_policy::{
    DEFAULT_HEAVY_THRESHOLD_MILLI, EvaluationFacts, EvaluationResources, HostResourceSnapshot,
    InstanceSnapshot, STANDARD_PACK_OPERATION_ID,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

const PHONE: &str = "s2.phone";
const SECOND_PHONE: &str = "s2.second-phone";
const BOUND_PHONE: &str = "s2.bound-phone";
const OTHER: &str = "s2.other";
const GAME: &str = "fixture-game-a";
const SERVER: &str = "fixture-server-a";
const HOST: &str = "fixture-host-a";
const PACKAGE: &str = "fixture.clock";
/// The fact scheduling reads an application's availability from.
const AVAILABLE: &str = "session.instance.available";

/// An Android handset's entry. Its recovery ladder is off: nothing here waits for a climb.
fn phone(alias: &str, id: InstanceId) -> Value {
    json!({
        "alias": alias,
        "instance_id": id,
        "application_id": "neutral.application",
        "adb_path": "neutral-adb",
        "touch_backend": "adb_shell_input",
        "capture_backend": "adb",
        "stuck_recovery": false,
        "device": {"kind": "handset", "transport": "usb"}
    })
}

/// The composer-mode policy inputs of the applications `aliases`, each available and of one game.
fn policy(aliases: &[&str]) -> Value {
    let facts = EvaluationFacts {
        ledger_position: 0,
        fact_snapshot_id: "snapshot:s2".to_owned(),
        facts: Vec::new(),
        outcomes: Vec::new(),
        tasks: Vec::new(),
        instances: aliases
            .iter()
            .map(|alias| InstanceSnapshot {
                instance_id: (*alias).to_owned(),
                server_id: SERVER.to_owned(),
                game_id: GAME.to_owned(),
                host_id: HOST.to_owned(),
                available: true,
                capability_operation_ids: vec![STANDARD_PACK_OPERATION_ID.to_owned()],
                preferred_task_ids: Vec::new(),
            })
            .collect(),
        priority_offsets: Vec::new(),
    };
    let resources = EvaluationResources {
        pools: Vec::new(),
        hosts: vec![HostResourceSnapshot {
            host_id: HOST.to_owned(),
            cpu_available_milli: 1_000,
            gpu_available_milli: 1_000,
            io_available_milli: 1_000,
            host_responsiveness_basis_points: 10_000,
            third_party_pressure_basis_points: 0,
            heavy_dispatch_limit: 1,
            active_heavy_dispatches: 0,
            heavy_threshold_milli: DEFAULT_HEAVY_THRESHOLD_MILLI,
        }],
    };
    json!({
        "facts": serde_json::to_value(facts).expect("facts JSON"),
        "resources": serde_json::to_value(resources).expect("resources JSON"),
    })
}

/// check-config of the configuration file at `config`: its outcome, a refusal's or the pass's.
fn check(config: &Path) -> Outcome {
    let arguments = vec![
        OsString::from("check-config"),
        OsString::from("--config"),
        config.as_os_str().to_owned(),
    ];
    match check_config::run(arguments) {
        Ok(reported) => reported.outcome,
        Err(error) => error.outcome(),
    }
}

/// The values of the notes `device_binding_missing` of `checked`, in order.
fn unbound_notes(checked: &Outcome) -> Vec<Value> {
    checked
        .causes()
        .iter()
        .filter(|link| link.relation().as_str() == "note")
        .map(|link| link.outcome())
        .filter(|note| note.code().as_str() == "device_binding_missing")
        .map(|note| Value::Object(note.values().clone()))
        .collect()
}

#[test]
fn s2_an_unbound_handset_passes_check_config_with_a_note_and_the_others_start() {
    let root = TempDir::new().expect("tempdir");
    let game = root.path().join("packages").join(GAME);
    write_json(&game.join("bundle.json"), &bundle(GAME, SERVER, &[PACKAGE]));
    write_json(
        &game.join("schedule.json"),
        &schedule(&[rule(PACKAGE, PACKAGE, true)]),
    );
    // The handset's adb is a program that writes down each command it is given.
    let adb = root.path().join("adb.cmd");
    fs::write(
        &adb,
        "@echo off\r\n>>\"%~dp0calls.txt\" echo %*\r\necho device\r\nexit /b 0\r\n",
    )
    .expect("the handset's adb");
    let calls = root.path().join("calls.txt");
    let mut handset = phone(PHONE, instance_id());
    handset["adb_path"] = json!(adb);
    let mut value = file(root.path(), vec![handset, entry(OTHER, instance_id())]);
    value["standard_packs"] = json!({"root": "packages"});
    value["policy"] = policy(&[PHONE, OTHER]);
    let live = root.path().join(LIVE);
    write(&live, &value);

    // No private binding file: the handset is bound to nothing. The configuration passes, and the
    // one note names it.
    let checked = check(&live);
    assert_eq!(checked.code().as_str(), "check_config_passed", "{checked}");
    assert_eq!(
        unbound_notes(&checked),
        [json!({"alias": PHONE})],
        "{checked}"
    );
    assert!(
        !calls.exists(),
        "check-config gave the handset's adb a command"
    );

    // The same file started: the Runtime runs both, the handset unavailable to scheduling, its
    // record saying why, and the other application available.
    let (host, client) = start_from_file(&root);
    drop(client);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
    assert!(
        !calls.exists(),
        "the start gave the handset's adb a command"
    );
    // That adb does write down what it is given.
    #[cfg(windows)]
    {
        let asked = Adb::new(AdbConfig {
            adb_path: adb.display().to_string(),
            ..AdbConfig::default()
        })
        .get_state("TESTSERIAL5133");
        assert_eq!(asked.expect("the program runs"), "device");
        let written = fs::read_to_string(&calls).expect("the command it was given");
        assert!(written.contains("TESTSERIAL5133"), "{written}");
    }
    let state_root = root.path().join("state");
    let ledger = GlobalLedger::open_evidence(
        GlobalLedgerEvidenceConfig::new(state_root.as_path()),
        |_| None,
    )
    .expect("read the ledger");
    // The last record of each application's availability.
    let availability = ledger
        .query(&EventQuery {
            event_type: Some(EventType::FactPublished),
            ..EventQuery::default()
        })
        .into_iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Fact(FactPayload::Published(payload)) => Some(payload.record().clone()),
            _ => None,
        })
        .filter(|record| record.key == AVAILABLE)
        .filter_map(|record| match (&record.scope, &record.content) {
            (
                FactScope::Instance { instance_id },
                FactContent::Inline {
                    value: FactValue::Boolean(available),
                },
            ) => Some((
                instance_id.clone(),
                (*available, record.source_snapshot_id.clone()),
            )),
            _ => None,
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(
        availability.get(PHONE),
        Some(&(false, "device_link:unbound".to_owned())),
        "{availability:?}"
    );
    assert!(
        availability
            .get(OTHER)
            .is_some_and(|(available, _)| *available),
        "{availability:?}"
    );
}

#[test]
fn s2_each_unbound_handset_has_its_note_and_a_broken_file_still_refuses() {
    let root = TempDir::new().expect("tempdir");
    let value = file(
        root.path(),
        vec![
            phone(PHONE, instance_id()),
            phone(BOUND_PHONE, instance_id()),
            phone(SECOND_PHONE, instance_id()),
        ],
    );
    let live = root.path().join(LIVE);
    write(&live, &value);
    let state_root = root.path().join("state");
    crate::config::write_private_file_for_test(
        &state_root,
        &serde_json::to_vec(&json!({
            "schema": DEVICE_BINDINGS_SCHEMA,
            "bindings": [{
                "alias": BOUND_PHONE,
                "serial": "TESTSERIAL5132",
                "bound_at_unix_ms": 1_700_000_000_513_u64,
                "bound_via": "cli"
            }]
        }))
        .expect("the binding file"),
    );
    let checked = check(&live);
    assert_eq!(checked.code().as_str(), "check_config_passed", "{checked}");
    assert_eq!(
        unbound_notes(&checked),
        [json!({"alias": PHONE}), json!({"alias": SECOND_PHONE})],
        "{checked}"
    );

    // A file that cannot be taken says nothing of any handset: refused whole, as before.
    crate::config::write_private_file_for_test(&state_root, b"{not json");
    let refused = check(&live);
    assert_eq!(
        refused.code().as_str(),
        "device_binding_file_invalid",
        "{refused}"
    );
}
