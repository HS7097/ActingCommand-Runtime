// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #479 APP-SYS (0.12.116; `contracts/resource-declarations.md`, "The applications
//! table"; `contracts/runtime-config.md`, the idle action `close_app`): the one place the Runtime
//! takes an instance's application from a game's applications table, `close_app`'s check that the
//! declared application is the instance's own, reads the id the table declares for the instance's
//! device system (`host::idle::declared_application_id`, by the contract crate's one rule). Every
//! other place takes the instance's configured `application_id`, its own device's.
//!
//! - h1: the reader, on a game root of its own: a table without `system_application_ids` gives
//!   `application_id` on Android and on iOS, and its refusals keep their text of before; an `ios`
//!   row is the iOS instance's while Android keeps `application_id`; an `android` row is the
//!   Android instance's while iOS keeps `application_id`; a member that breaks its rules refuses
//!   both systems, naming its place.
//! - h2: through the host, an emulator instance (an Android device; its configured application
//!   the fake device's `neutral.application`) under `close_app`: a table whose server writes only
//!   an `ios` row leaves it `application_id`, its own, and it is closed as before; one whose
//!   `android` row is its own, beside another `application_id`, closes it; one whose `android` row
//!   is another application refuses it `invalid_application_identity` naming the declared one,
//!   as a mismatch is refused, and nothing is stopped.
//!
//! Every wait returns as soon as what it waits for has happened; `WAIT` only bounds a broken run.
//! Every game, server and identifier is made up.

use super::gate_369_s6c::head;
use super::gate_idle1p::{NOW_UNIX_MS, X_ALIAS, x_plan_at, x_state};
use super::instance_workers::all_events;
use super::*;
use crate::codes::HostCode;
use crate::host::{DeclaredApplicationMiss, declared_application_id};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    DeclaredApplicationIssue, DeviceSystem, InstanceStuckRecovery, RuntimeConfigManifest,
    RuntimePayload, SystemApplicationIdsProblem,
};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(60);
const GAME: &str = "neutral";
const SERVER: &str = "test";
/// The application the fake instance is assigned (`FakeState`'s default).
const ASSIGNED: &str = "neutral.application";
/// Another Android package name.
const OTHER: &str = "neutral.application.other";
/// An iOS bundle identifier of the form only iOS takes (a `-`).
const PHONE: &str = "neutral.Application-Phone";

fn instance_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// X's configuration over the defaults file: its entry names the idle action `close_app`.
fn close_app_manifest(x: InstanceId) -> RuntimeConfigManifest {
    let id = instance_text(x);
    let file = json!({"instances": [{
        "instance_id": id,
        "idle": {"action": "close_app"}
    }]});
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        std::slice::from_ref(&id),
        &defaults,
        &file,
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The entry of [`SERVER`]: `application_id` `base`, with `rows` as its `system_application_ids`
/// when given.
fn entry(base: &str, rows: Option<Value>) -> Value {
    let mut entry = json!({"application_id": base, "label": "Neutral"});
    if let Some(rows) = rows {
        entry["system_application_ids"] = rows;
    }
    entry
}

/// The standard-pack root under `base` whose game [`GAME`] holds `applications.json` with `entry`
/// as the entry of [`SERVER`].
fn packs(base: &Path, entry: &Value) -> PathBuf {
    let packs = base.join("packages");
    let game = packs.join(GAME);
    fs::create_dir_all(&game).expect("the game's root");
    let table = json!({
        "schema_version": "actingcommand.applications.v1",
        "game": GAME,
        "servers": {SERVER: entry}
    });
    fs::write(
        game.join("applications.json"),
        serde_json::to_vec_pretty(&table).expect("the table's JSON"),
    )
    .expect("write the table");
    packs
}

#[test]
fn app_sys_h1_the_reader_takes_the_id_the_table_declares_for_the_instances_system() {
    let temp = TempDir::new().expect("tempdir");
    let read = |entry: &Value, system: DeviceSystem| {
        let root = packs(temp.path(), entry);
        declared_application_id(&root.join(GAME), SERVER, system)
    };

    // Without the member: `application_id` on both systems, as before.
    let plain = entry(ASSIGNED, None);
    for system in [DeviceSystem::Android, DeviceSystem::Ios] {
        assert_eq!(
            read(&plain, system).expect("declared"),
            ASSIGNED,
            "{system:?}"
        );
    }
    // An `ios` row: the iOS instance's; Android keeps `application_id`.
    let ios = entry(
        ASSIGNED,
        Some(json!([{"system": "ios", "application_id": PHONE}])),
    );
    assert_eq!(read(&ios, DeviceSystem::Ios).expect("declared"), PHONE);
    assert_eq!(
        read(&ios, DeviceSystem::Android).expect("declared"),
        ASSIGNED
    );
    // An `android` row: the Android instance's; iOS keeps `application_id`.
    let android = entry(
        OTHER,
        Some(json!([{"system": "android", "application_id": ASSIGNED}])),
    );
    assert_eq!(
        read(&android, DeviceSystem::Android).expect("declared"),
        ASSIGNED
    );
    assert_eq!(read(&android, DeviceSystem::Ios).expect("declared"), OTHER);

    // The refusals of a table without the member keep their text.
    let undeclared =
        read(&json!({"label": "Neutral"}), DeviceSystem::Ios).expect_err("no application_id");
    assert!(
        matches!(
            undeclared,
            DeclaredApplicationMiss::Table(DeclaredApplicationIssue::Undeclared)
        ),
        "{undeclared:?}"
    );
    assert_eq!(
        undeclared.to_string(),
        "applications.json declares no servers.<server>.application_id for the instance's server"
    );
    let unread =
        declared_application_id(&temp.path().join("no-game"), SERVER, DeviceSystem::Android)
            .expect_err("no file");
    assert!(
        matches!(unread, DeclaredApplicationMiss::Unreadable(_)),
        "{unread:?}"
    );
    assert!(
        unread
            .to_string()
            .starts_with("applications.json does not read: "),
        "{unread}"
    );

    // A member that breaks its rules refuses both systems, naming its place.
    let wrong = entry(
        ASSIGNED,
        Some(json!([{"system": "windows", "application_id": ASSIGNED}])),
    );
    for system in [DeviceSystem::Android, DeviceSystem::Ios] {
        let refused = read(&wrong, system).expect_err("a word of no system");
        let DeclaredApplicationMiss::Table(DeclaredApplicationIssue::Rows(issue)) = &refused else {
            panic!("{refused:?}");
        };
        assert!(
            matches!(
                issue.problem,
                SystemApplicationIdsProblem::SystemUnknown { .. }
            ),
            "{refused}"
        );
        assert_eq!(
            refused.to_string(),
            "applications.json: servers.test.system_application_ids[0].system \"windows\" is neither android nor ios"
        );
    }
}

/// X alone on a host of its own under `close_app`, its game's table holding `entry` for its
/// server, after one idle check with a plan whose next task is hours away: how many times X's
/// application was stopped, and the outcomes of the failures recorded under X.
fn close_with(entry: &Value) -> (usize, Vec<Outcome>) {
    close_with_name(entry, false)
}

fn close_with_name(entry: &Value, changed: bool) -> (usize, Vec<Outcome>) {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let x = instance_id();
    let state = x_state();
    let package_path = root.path().join("app-sys-startup-package.zip");
    fs::write(&package_path, neutral_contained_task_package(true)).expect("write startup package");
    let startup = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .and_then(|request| request.with_response_deadline_ms(60_000))
        .expect("startup package request");
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(BTreeMap::from([(
                X_ALIAS.to_owned(),
                InstanceStuckRecovery {
                    enabled: false,
                    cooldown_secs: 600,
                },
            )]))
            .with_startup_packages(BTreeMap::from([(X_ALIAS.to_owned(), startup)]))
            .with_standard_packs_root(Some(packs(root.path(), entry)))
            .with_config_manifest(close_app_manifest(x)),
        Arc::new(FakeProvider::from_entries([(
            X_ALIAS.to_owned(),
            x,
            Arc::clone(&state),
        )])),
    )
    .expect("the start");
    let before = head(&host);
    let foreground = state.foreground_reads.load(Ordering::Acquire);
    let probes = state.adb_probe_count.load(Ordering::Acquire);
    if changed {
        state
            .emulator
            .answer_names(super::emulator_controller::ScriptedName::Named(
                "neutral-other",
            ));
    }

    host.check_idle_instances_with_identities_for_test(
        &x_plan_at(NOW_UNIX_MS),
        &BTreeMap::from([(X_ALIAS.to_owned(), (GAME.to_owned(), SERVER.to_owned()))]),
    )
    .expect("the idle check");
    assert_eq!(
        host.await_idle_action_ends_for_test(1, WAIT),
        Some(1),
        "X's close ended"
    );
    if changed {
        assert_eq!(state.foreground_reads.load(Ordering::Acquire), foreground);
        assert_eq!(state.adb_probe_count.load(Ordering::Acquire), probes);
        assert!(
            super::gate_idle1p::kept_rows(&host).is_none_or(|rows| rows.is_empty()),
            "a refused close owes no wake"
        );
    } else {
        assert_eq!(
            state.emulator.name_reads(),
            1,
            "one check for the close and its query"
        );
    }
    let closes = state
        .application_actions
        .lock()
        .expect("application actions")
        .iter()
        .filter(|action| **action == ApplicationLifecycleAction::Stop)
        .count();
    let failures = all_events(&host)
        .iter()
        .filter(|event| event.sequence() > before && event.links().instance_id() == Some(&x))
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record)) => Some(record.outcome().clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "the Runtime goes on"
    );
    host.close().expect("close the host");
    (closes, failures)
}

/// Whether one of `failures` is the refusal of a declared application that is not the instance's.
fn refused_identity(failures: &[Outcome]) -> Option<&Outcome> {
    failures
        .iter()
        .find(|outcome| outcome.is(HostCode::InvalidApplicationIdentity))
}

#[test]
fn app_sys_h2_close_app_takes_the_android_row_of_an_emulator_instance_and_refuses_another() {
    let (closes, failures) = close_with_name(&entry(ASSIGNED, None), true);
    assert_eq!(closes, 0, "a changed emulator is never queried or stopped");
    assert!(
        failures
            .iter()
            .any(|outcome| outcome.is(HostCode::EmulatorNameMismatch))
    );
    // Only an `ios` row: the emulator instance keeps `application_id`, its own; closed as before.
    let (closes, failures) = close_with(&entry(
        ASSIGNED,
        Some(json!([{"system": "ios", "application_id": PHONE}])),
    ));
    assert_eq!(closes, 1, "{failures:?}");
    assert!(refused_identity(&failures).is_none(), "{failures:?}");

    // Its own application as the `android` row, beside another `application_id`: closed.
    let (closes, failures) = close_with(&entry(
        OTHER,
        Some(json!([{"system": "android", "application_id": ASSIGNED}])),
    ));
    assert_eq!(closes, 1, "{failures:?}");
    assert!(refused_identity(&failures).is_none(), "{failures:?}");

    // Another application as the `android` row, its own as `application_id`: the declared one is
    // not the instance's, so it is refused as before, naming the declared one; nothing stopped.
    let (closes, failures) = close_with(&entry(
        ASSIGNED,
        Some(json!([{"system": "android", "application_id": OTHER}])),
    ));
    assert_eq!(closes, 0, "{failures:?}");
    let refusal = refused_identity(&failures).unwrap_or_else(|| panic!("{failures:?}"));
    assert_eq!(
        refusal.value("application_id"),
        Some(&json!(OTHER)),
        "{refusal:?}"
    );
}
