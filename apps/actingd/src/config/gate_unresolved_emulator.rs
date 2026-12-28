// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.200 (`contracts/provider-startup.md`, "An entry the discovery does not resolve"): an
// entry bound by discovery that the start's answered discovery refuses for itself alone (no emulator
// of its index or name, several of its name, a declared value that is not the discovered one) leaves
// that entry alone without an emulator, recorded once as an error under its own code; the start and
// every other entry go on, and the next start that resolves it binds it. A list that names no
// emulator at all still fails the start, and a start that resolves every entry writes what it wrote
// before.
//
// The configuration goes through actingd's own assembly and a real Runtime host with the real
// backend registry; only the discovery's answer is scripted. Every entry the start resolves is held
// from its first start (`start_paused`), so nothing is opened and no program is run. The ids, names
// and paths are made up.

use super::provider_startup::bind_discovered_instances_of_groups;
use super::*;
use actingcommand_contract::{
    DiscoveredInstanceObservation, EventPayload, EventSeverity, EventType, IdentifierIssuer,
    ProviderStartupObservation, ProviderStartupStage, RuntimePayload,
};
use actingcommand_device::{
    DiscoveredMumuInstance, MumuDiscoveryReport, MumuManagerSource, MumuManagerVersion,
};
use actingcommand_ledger::{GlobalLedger, GlobalLedgerEvidenceConfig, PersistedEvent};
use actingcommand_runtime_host::{RuntimeHost, RuntimeHostResult};
use serde_json::{Value, json};
use tempfile::TempDir;

const FIRST: &str = "neutral.a";
const REFUSED: &str = "neutral.b";
const THIRD: &str = "neutral.c";
const VERSION: &str = "6.5.7.0";
const MANAGER: &str = "C:/fixture/nx_main/MuMuManager.exe";
/// The three startup codes that leave one entry alone out.
const ALONE: [ActingdCode; 3] = [
    ActingdCode::InstanceDiscoveryNoMatch,
    ActingdCode::InstanceDiscoveryAmbiguous,
    ActingdCode::InstanceDiscoveryConflict,
];

fn instance_id() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// One entry bound by discovery with the members `binding`, held from its first start.
fn entry(alias: &str, id: InstanceId, binding: &Value) -> Value {
    let mut entry = json!({
        "alias": alias, "instance_id": id,
        "application_id": format!("com.example.{alias}"),
        "touch_backend": "adb_shell_input", "capture_backend": "adb",
        "start_paused": true,
    });
    let fields = entry.as_object_mut().expect("an entry");
    for (key, value) in binding.as_object().expect("a binding") {
        fields.insert(key.clone(), value.clone());
    }
    entry
}

/// One emulator of the discovery's answer, stopped when it has no `adb_port`.
fn emulator(index: u16, name: &str, adb_port: Option<u16>) -> DiscoveredMumuInstance {
    DiscoveredMumuInstance {
        install_root: PathBuf::from("C:/fixture"),
        mumu_manager_path: PathBuf::from(MANAGER),
        adb_path: PathBuf::from("C:/fixture/nx_main/adb.exe"),
        instance_index: index,
        instance_name: name.to_owned(),
        adb_host: adb_port.map(|_| "127.0.0.1".to_owned()),
        adb_port,
        running: adb_port.is_some(),
        player_state: adb_port.map(|_| "start_finished".to_owned()),
        android_version: Some("12".to_owned()),
        mumu_version: MumuManagerVersion::parse(VERSION).expect("a four-part version"),
    }
}

/// What the start records of a stopped emulator of the discovery's answer.
fn observed(index: u16, name: &str, bound_alias: Option<&str>) -> DiscoveredInstanceObservation {
    DiscoveredInstanceObservation {
        instance_index: index,
        instance_name: name.to_owned(),
        adb_host: None,
        adb_port: None,
        running: false,
        bound_alias: bound_alias.map(str::to_owned),
    }
}

/// What one start did: its result, what its provider startup wrote to actingd's stderr and the
/// ledger of its state root after it.
struct Start {
    result: RuntimeHostResult<()>,
    daemon_log: String,
    events: Vec<PersistedEvent>,
}

/// Starts a Runtime on `root` with these entries, assembled as actingd assembles its file, whose
/// discovery answers `emulators`; `running` sees it before it is closed.
fn start(
    root: &TempDir,
    instances: Vec<Value>,
    emulators: Vec<DiscoveredMumuInstance>,
    running: impl FnOnce(&RuntimeHost),
) -> Start {
    let state_root = root.path().join("state");
    let assembly = serde_json::from_value::<ActingdConfigFile>(json!({
        "schema_version": CONFIG_SCHEMA_VERSION,
        "state_root": state_root,
        "bind_host": "127.0.0.1",
        "bind_port": 0,
        "secret_fingerprint_salt": "0123456789abcdef",
        "instances": instances,
    }))
    .expect("typed config")
    .assemble()
    .unwrap_or_else(|code| panic!("the configuration assembles: {code:?}"));
    let report = MumuDiscoveryReport {
        source: MumuManagerSource::ExplicitRoot,
        mumu_manager_path: PathBuf::from(MANAGER),
        version: MumuManagerVersion::parse(VERSION).expect("a four-part version"),
        registry_display_version: None,
        instances: emulators,
    };
    let ConfiguredProvider {
        instances: explicit,
        deferred,
        device_groups,
        ..
    } = assembly.provider;
    let mut daemon_log = Vec::new();
    let started = RuntimeHost::start_with_provider(
        assembly
            .host
            .with_emulator_autostart(assembly.emulator_autostart)
            .with_frame_cleaner_held_for_test(),
        |startup| {
            let mut specs = explicit;
            specs.extend(bind_discovered_instances_of_groups(
                startup,
                None,
                || Ok(report.clone()),
                &mut daemon_log,
                deferred,
                &device_groups,
            )?);
            let registry = ExecutionBackendRegistry::from_assembly(ProviderAssembly {
                instances: specs,
                vision: None,
                discovery: None,
            })?;
            Ok(Arc::new(registry) as Arc<dyn ExecutionBackendProvider>)
        },
    );
    let result = started.map(|host| {
        running(&host);
        host.close().expect("close the host");
    });
    let events =
        GlobalLedger::open_evidence(GlobalLedgerEvidenceConfig::new(&state_root), |_| None)
            .expect("the startup ledger is readable")
            .events()
            .to_vec();
    Start {
        result,
        daemon_log: String::from_utf8(daemon_log).expect("daemon lines are text"),
        events,
    }
}

/// The start went on to a running Runtime.
#[track_caller]
fn assert_started(started: &Start) {
    if let Err(error) = &started.result {
        panic!("the start goes on: {error}");
    }
    assert!(
        started
            .events
            .iter()
            .any(|event| event.event_type() == EventType::RuntimeStarted)
    );
}

/// The provider startup observations of the ledger, in order.
fn observations(events: &[PersistedEvent]) -> Vec<&ProviderStartupObservation> {
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Provider(payload) => Some(&payload.record.observation),
            _ => None,
        })
        .collect()
}

/// Each `runtime.failed` whose code is one of [`ALONE`], in ledger order.
fn refusals(events: &[PersistedEvent]) -> Vec<(&PersistedEvent, &Outcome)> {
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(failed))
                if ALONE.into_iter().any(|code| failed.outcome().is(code)) =>
            {
                Some((event, failed.outcome()))
            }
            _ => None,
        })
        .collect()
}

/// Each `runtime.instance_bound`: the alias, and the index, the name and the vendor version of the
/// emulator it is bound to.
fn bound(events: &[PersistedEvent]) -> BTreeMap<String, (Option<u16>, String, String)> {
    let mut bound = BTreeMap::new();
    for event in events {
        let EventPayload::Runtime(RuntimePayload::InstanceBound(record)) = event.payload() else {
            continue;
        };
        let emulator = (
            record.discovered_instance_index(),
            record
                .discovered_instance_name()
                .unwrap_or_default()
                .to_owned(),
            record.provider_version().unwrap_or_default().to_owned(),
        );
        assert!(
            bound
                .insert(record.instance_alias().to_owned(), emulator)
                .is_none(),
            "one record per instance and start"
        );
    }
    bound
}

/// The row of [`bound`] of the emulator `index` named `name`.
fn on(index: u16, name: &str) -> (Option<u16>, String, String) {
    (Some(index), name.to_owned(), VERSION.to_owned())
}

// The incident: the emulator of one entry is not in the vendor tool's list under the index the entry
// names. The entry sits between two others, names `start_emulator` and is not paused. The start goes
// on; the discovery records both other emulators bound and no failure; each other instance has its
// `runtime.instance_bound`; the entry has none, but one error under its own instance with the code,
// its alias and the index it names. The daemon start's emulator start queues nothing for it.
#[test]
fn unresolved_emulator_one_missing_entry_leaves_the_start_and_the_others_as_they_are() {
    let root = TempDir::new().expect("tempdir");
    let refused_id = instance_id();
    let mut refused = entry(
        REFUSED,
        refused_id,
        &json!({"instance_index": 7, "start_emulator": true}),
    );
    refused["start_paused"] = json!(false);
    let started = start(
        &root,
        vec![
            entry(FIRST, instance_id(), &json!({"instance_index": 0})),
            refused,
            entry(THIRD, instance_id(), &json!({"instance_name": "neutral-c"})),
        ],
        vec![
            emulator(0, "neutral-a", None),
            emulator(2, "neutral-c", None),
        ],
        |host| {
            assert_eq!(
                host.enqueue_emulator_autostart().expect("the start turn"),
                0,
                "no emulator start is queued for it"
            );
        },
    );
    assert_started(&started);

    let observations = observations(&started.events);
    assert!(
        !observations
            .iter()
            .any(|observation| matches!(observation, ProviderStartupObservation::Failed { .. })),
        "the provider startup did not fail: {observations:?}"
    );
    let discovered = observations
        .iter()
        .find_map(|observation| match observation {
            ProviderStartupObservation::InstanceDiscovery { instances, .. } => Some(instances),
            _ => None,
        })
        .expect("the discovery is recorded");
    assert_eq!(
        *discovered,
        vec![
            observed(0, "neutral-a", Some(FIRST)),
            observed(2, "neutral-c", Some(THIRD)),
        ]
    );
    assert_eq!(
        bound(&started.events),
        BTreeMap::from([
            (FIRST.to_owned(), on(0, "neutral-a")),
            (THIRD.to_owned(), on(2, "neutral-c")),
        ])
    );

    let refusals = refusals(&started.events);
    let [(record, outcome)] = refusals.as_slice() else {
        panic!("one record of the one entry: {refusals:?}");
    };
    assert_eq!(record.severity(), EventSeverity::Error);
    assert_eq!(record.links().instance_id(), Some(&refused_id));
    assert!(outcome.is(ActingdCode::InstanceDiscoveryNoMatch));
    assert_eq!(outcome.value("alias"), Some(&json!(REFUSED)));
    assert_eq!(outcome.value("instance_index"), Some(&json!(7)));
}

// The three causes keep their own codes, in one start: a name two emulators have
// (`instance_discovery_ambiguous`, with both candidates), and each value an entry can declare that is
// not the discovered one (`instance_discovery_conflict`, caused by which): the port of a running
// emulator, the port of a stopped one, the host and the adb. The entry beside them is bound.
#[test]
fn unresolved_emulator_each_cause_is_recorded_under_its_own_code() {
    let root = TempDir::new().expect("tempdir");
    let refused = [
        ("neutral.twin", json!({"instance_name": "neutral-twin"})),
        ("neutral.port", json!({"instance_index": 5, "port": 16416})),
        (
            "neutral.stopped",
            json!({"instance_index": 6, "port": 16608}),
        ),
        (
            "neutral.host",
            json!({"instance_index": 7, "host": "127.0.0.2"}),
        ),
        (
            "neutral.adb",
            json!({"instance_index": 8, "adb_path": root.path().join("other-adb.exe")}),
        ),
    ];
    let mut instances = refused
        .iter()
        .map(|(alias, binding)| entry(alias, instance_id(), binding))
        .collect::<Vec<_>>();
    instances.push(entry(FIRST, instance_id(), &json!({"instance_index": 0})));
    let started = start(
        &root,
        instances,
        vec![
            emulator(0, "neutral-a", None),
            emulator(3, "neutral-twin", None),
            emulator(4, "neutral-twin", None),
            emulator(5, "neutral-e", Some(16544)),
            emulator(6, "neutral-f", None),
            emulator(7, "neutral-g", Some(16608)),
            emulator(8, "neutral-h", Some(16640)),
        ],
        |_| {},
    );
    assert_started(&started);
    assert_eq!(
        bound(&started.events),
        BTreeMap::from([(FIRST.to_owned(), on(0, "neutral-a"))])
    );

    let refusals = refusals(&started.events);
    let codes = refusals
        .iter()
        .map(|(record, outcome)| {
            assert_eq!(record.severity(), EventSeverity::Error, "{outcome}");
            let alias = outcome
                .value("alias")
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("the entry's alias: {outcome}"));
            let causes = outcome
                .causes()
                .iter()
                .map(|link| link.outcome().code().as_str())
                .collect::<Vec<_>>();
            (alias, (outcome.code().as_str(), causes))
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(refusals.len(), codes.len(), "one record per entry");
    assert_eq!(
        codes,
        BTreeMap::from([
            ("neutral.twin", ("instance_discovery_ambiguous", vec![])),
            (
                "neutral.port",
                ("instance_discovery_conflict", vec!["port_conflict"])
            ),
            (
                "neutral.stopped",
                ("instance_discovery_conflict", vec!["port_unverifiable"])
            ),
            (
                "neutral.host",
                ("instance_discovery_conflict", vec!["host_conflict"])
            ),
            (
                "neutral.adb",
                ("instance_discovery_conflict", vec!["adb_path_conflict"])
            ),
        ])
    );
    let of = |alias: &str| {
        refusals
            .iter()
            .map(|(_, outcome)| *outcome)
            .find(|outcome| outcome.value("alias") == Some(&json!(alias)))
            .expect("the entry's record")
    };
    assert_eq!(
        of("neutral.twin").value("instances"),
        Some(&json!([
            {"instance_index": 3, "instance_name": "neutral-twin"},
            {"instance_index": 4, "instance_name": "neutral-twin"},
        ]))
    );
    let port = of("neutral.port").causes()[0].outcome();
    assert_eq!(port.value("adb_port"), Some(&json!(16416)));
    assert_eq!(
        port.value("instances"),
        Some(&json!([
            {"instance_index": 5, "instance_name": "neutral-e", "adb_port": 16544},
        ]))
    );
}

// No entry resolves: with any emulator in the list the start goes on, each entry on its own record;
// with an empty list it fails as before, with the first entry's `instance_discovery_no_match` as the
// provider startup's failure and nothing started.
#[test]
fn unresolved_emulator_an_empty_list_still_fails_the_start_and_a_filled_one_does_not() {
    let entries = |ids: [InstanceId; 2]| {
        vec![
            entry(FIRST, ids[0], &json!({"instance_index": 7})),
            entry(THIRD, ids[1], &json!({"instance_name": "neutral-gone"})),
        ]
    };

    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id()];
    let started = start(
        &root,
        entries(ids),
        vec![emulator(0, "neutral-a", None)],
        |_| {},
    );
    assert_started(&started);
    assert_eq!(bound(&started.events), BTreeMap::new());
    let recorded = refusals(&started.events);
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    for id in ids {
        assert_eq!(
            recorded
                .iter()
                .filter(|(record, outcome)| {
                    record.links().instance_id() == Some(&id)
                        && outcome.is(ActingdCode::InstanceDiscoveryNoMatch)
                })
                .count(),
            1,
            "each entry has its own record"
        );
    }

    let root = TempDir::new().expect("tempdir");
    let failed = start(&root, entries(ids), Vec::new(), |_| {
        panic!("a start whose discovery lists nothing does not run")
    });
    let error = failed.result.expect_err("the start fails");
    assert_eq!(error.code(), ActingdCode::InstanceDiscoveryNoMatch.as_str());
    assert!(error.is_fatal());
    let observations = observations(&failed.events);
    let Some(ProviderStartupObservation::Failed { stage, failure }) = observations.last() else {
        panic!("the provider startup ends with its failure: {observations:?}");
    };
    assert_eq!(*stage, ProviderStartupStage::InstanceDiscovery);
    assert!(failure.outcome.is(ActingdCode::InstanceDiscoveryNoMatch));
    assert_eq!(failure.outcome.value("alias"), Some(&json!(FIRST)));
    assert!(!failed.events.iter().any(|event| matches!(
        event.event_type(),
        EventType::RuntimeStarted | EventType::RuntimeTakeover
    )));
}

// Recovery is the next start: on the same state root, the entry that named an index the list did not
// have names the one it has now. The second start binds it and records no refusal.
#[test]
fn unresolved_emulator_the_next_start_that_resolves_the_entry_binds_it() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id()];
    let entries = |index: u16| {
        vec![
            entry(FIRST, ids[0], &json!({"instance_index": 0})),
            entry(REFUSED, ids[1], &json!({"instance_index": index})),
        ]
    };
    let emulators = || {
        vec![
            emulator(0, "neutral-a", None),
            emulator(2, "neutral-b", None),
        ]
    };
    let first = start(&root, entries(1), emulators(), |_| {});
    assert_started(&first);
    assert_eq!(refusals(&first.events).len(), 1);
    assert_eq!(
        bound(&first.events),
        BTreeMap::from([(FIRST.to_owned(), on(0, "neutral-a"))])
    );
    let before = first
        .events
        .last()
        .map(PersistedEvent::sequence)
        .expect("the first start's records");

    let second = start(&root, entries(2), emulators(), |_| {});
    assert_started(&second);
    let since = second
        .events
        .iter()
        .filter(|event| event.sequence() > before)
        .cloned()
        .collect::<Vec<_>>();
    assert!(refusals(&since).is_empty());
    assert_eq!(
        bound(&since),
        BTreeMap::from([
            (FIRST.to_owned(), on(0, "neutral-a")),
            (REFUSED.to_owned(), on(2, "neutral-b")),
        ])
    );
}

// A start that resolves every entry writes what it wrote before 0.12.200: its provider startup's
// observations are these six in this order, the discovery's whole; one `runtime.instance_bound` per
// entry; nothing on actingd's stderr; and no record of the start holds a word of the new state.
#[test]
fn unresolved_emulator_a_start_that_resolves_every_entry_writes_what_it_wrote_before() {
    let root = TempDir::new().expect("tempdir");
    let started = start(
        &root,
        vec![
            entry(FIRST, instance_id(), &json!({"instance_index": 0})),
            entry(THIRD, instance_id(), &json!({"instance_name": "neutral-c"})),
        ],
        vec![
            emulator(0, "neutral-a", None),
            emulator(1, "neutral-b", None),
            emulator(2, "neutral-c", None),
        ],
        |_| {},
    );
    assert_started(&started);
    assert_eq!(started.daemon_log, "");
    let observations = observations(&started.events);
    let discovery = ProviderStartupStage::InstanceDiscovery;
    let admission = ProviderStartupStage::CapabilityAdmission;
    let [begun, admitting, profile, admitted, listed, completed] = observations.as_slice() else {
        panic!("six observations: {observations:?}");
    };
    assert_eq!(
        [*begun, *admitting, *admitted, *completed],
        [
            &ProviderStartupObservation::Started { stage: discovery },
            &ProviderStartupObservation::Started { stage: admission },
            &ProviderStartupObservation::Completed { stage: admission },
            &ProviderStartupObservation::Completed { stage: discovery },
        ]
    );
    assert!(
        matches!(
            profile,
            ProviderStartupObservation::CapabilityProfile { version, .. } if version == VERSION
        ),
        "{profile:?}"
    );
    assert_eq!(
        *listed,
        &ProviderStartupObservation::InstanceDiscovery {
            source: MumuManagerSource::ExplicitRoot.as_str().to_owned(),
            mumu_manager_path: MANAGER.to_owned(),
            version: VERSION.to_owned(),
            instances: vec![
                observed(0, "neutral-a", Some(FIRST)),
                observed(1, "neutral-b", None),
                observed(2, "neutral-c", Some(THIRD)),
            ],
        }
    );
    assert_eq!(
        bound(&started.events),
        BTreeMap::from([
            (FIRST.to_owned(), on(0, "neutral-a")),
            (THIRD.to_owned(), on(2, "neutral-c")),
        ])
    );
    assert!(refusals(&started.events).is_empty());
    for event in &started.events {
        let record = serde_json::to_string(event.payload()).expect("the record's payload");
        for word in [
            "emulator_discovery:",
            "runtime.emulator-discovery",
            "adb_endpoint_unresolved",
        ] {
            assert!(!record.contains(word), "{word} in {record}");
        }
    }
}
