// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-0 (the coordinator's shape for changing instances while the Runtime runs; this
// first slice changes no behaviour): the instance table, and the instance state summary every
// later slice compares across a restart (`instance_table.rs`). Two starts of one state root, one
// after the other with one configuration, leave the same summary: the registered instances, the
// scheduling pauses with their revision (never their time), the instances
// `host.start_pause_applied` names, the configuration's version token and facts, the policy
// identities, the monitor registry's aliases, the workers' names, the idle planner's holds, the
// configured emulator starts in configuration order and the instance table. Workflow #513 B1-1a
// (the gate strengthened): the second start records one pause record more, the restore's, and no
// second `host.start_pause_applied`; and the configured emulator starts come in
// configuration order where it is not the aliases' order. Host starts on a temp state root with
// the start-hold fixture (`config`, `FakeProvider`): three instances, FIRST declaring
// `start_paused` with stuck-recovery settings of its own, SECOND with a resource package and a
// startup package, SECOND and THIRD one device group, THIRD and FIRST naming `start_emulator`, and
// the configuration order THIRD, FIRST, SECOND. No test reads a clock.

use super::*;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, FactScalar, INSTANCE_ADDED_PAUSE_REASON,
    InstancePauseStage, InstanceResourcePackage, InstanceResourcePackageKind,
    InstanceStuckRecovery, RuntimeConfigManifest, RuntimePayload,
};
use actingcommand_runtime_config::scheduling::DEVICE_GROUP_SWITCH_FAILURE_COOLDOWN_MS;

const FIRST: &str = "b1_0.first";
const SECOND: &str = "b1_0.second";
const THIRD: &str = "b1_0.third";
/// The device group of SECOND and THIRD.
const GROUP: &str = "b1_0_group";
/// The fact of the held pauses.
const PAUSES: &str = "host.scheduling_pause";
/// The fact of the entries whose first-start pause was applied.
const APPLIED: &str = "host.start_pause_applied";

/// The configuration's one parameter row, so that the start records its configuration facts.
fn manifest() -> RuntimeConfigManifest {
    let mut parameters = vec![ConfigParameter {
        key: DEVICE_GROUP_SWITCH_FAILURE_COOLDOWN_MS.to_owned(),
        value: FactScalar::DurationMs(300_000),
        source: ConfigParameterSource::Default,
        settable: false,
    }];
    actingcommand_runtime_config::annotate_settable(&mut parameters)
        .expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// SECOND's startup package: a package file under `root`, the same request for every start.
fn startup_package(root: &TempDir) -> ContainedTaskRequest {
    let package_path = root.path().join("startup-package.zip");
    fs::write(&package_path, neutral_contained_task_package(true)).expect("write startup package");
    ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .and_then(|request| request.with_response_deadline_ms(60_000))
        .expect("startup package request")
}

/// A start on `root` of FIRST, SECOND and THIRD (`ids`), each on a default fake device, with the
/// module's configuration and SECOND's `startup` package. The configured emulator starts are named
/// in configuration order, THIRD then FIRST, as actingd names them.
fn start(root: &TempDir, ids: [InstanceId; 3], startup: &ContainedTaskRequest) -> RuntimeHost {
    let device = ids[1].min(ids[2]);
    RuntimeHost::start(
        config(root)
            .with_config_manifest(manifest())
            .with_instance_order(vec![THIRD.to_owned(), FIRST.to_owned(), SECOND.to_owned()])
            .with_start_paused(BTreeSet::from([ids[0]]))
            .with_stuck_recovery(BTreeMap::from([(
                FIRST.to_owned(),
                InstanceStuckRecovery {
                    enabled: false,
                    cooldown_secs: 900,
                },
            )]))
            .with_resource_packages(BTreeMap::from([(
                SECOND.to_owned(),
                InstanceResourcePackage {
                    path: root.path().join("resources").to_string_lossy().into_owned(),
                    kind: InstanceResourcePackageKind::Directory,
                },
            )]))
            .with_startup_packages(BTreeMap::from([(SECOND.to_owned(), startup.clone())]))
            .with_emulator_autostart(vec![THIRD.to_owned(), FIRST.to_owned()])
            .with_device_keys(BTreeMap::from([(ids[1], device), (ids[2], device)]))
            .with_device_group_names(BTreeMap::from([
                (SECOND.to_owned(), GROUP.to_owned()),
                (THIRD.to_owned(), GROUP.to_owned()),
            ])),
        Arc::new(FakeProvider::from_entries(
            [FIRST, SECOND, THIRD]
                .into_iter()
                .zip(ids)
                .map(|(alias, id)| (alias.to_owned(), id, Arc::new(FakeState::default())))
                .collect::<Vec<_>>(),
        )),
    )
    .expect("the host starts")
}

/// The records of the runtime fact `key` in the root's ledger.
fn fact_records(host: &RuntimeHost, key: &str) -> usize {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::RuntimeFactRecorded),
        ..EventQuery::default()
    })
    .expect("the fact records")
    .iter()
    .filter(|event| {
        matches!(
            event.payload(),
            EventPayload::Runtime(RuntimePayload::FactRecorded(recorded))
                if recorded.record().key == key
        )
    })
    .count()
}

// (1) A first start and a second start of one state root with one configuration leave the same
// instance state summary. The first start's summary is the configuration's: the three instances
// registered; FIRST alone paused, with `instance.added` at stage `released` and revision 1, and
// named by `host.start_pause_applied`; the configuration facts recorded; each record of the
// instance table with its place in the configuration (THIRD 0, FIRST 1, SECOND 2), FIRST's
// stuck-recovery settings and `start_paused`, SECOND's resource package and startup package,
// THIRD's and FIRST's configured emulator start, SECOND and THIRD on one device key (the smaller
// id) and named by the group, FIRST alone on its own; the configured emulator starts THIRD then
// FIRST, the configuration's order, which is not the aliases'; and the workers one for FIRST and
// one for the group. The second start restores FIRST's pause and applies nothing again: its ledger
// holds one pause record more than the first start left (the restore's) and still one applied
// record; every part of its summary equals the first's.
#[test]
fn b1_0_1_two_starts_of_one_state_root_leave_equal_instance_summaries() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let device = ids[1].min(ids[2]);
    let startup = startup_package(&root);

    let host = start(&root, ids, &startup);
    let first = host
        .instance_state_summary_for_test()
        .expect("the first start's summary");
    let pause_records = fact_records(&host, PAUSES);
    let applied_records = fact_records(&host, APPLIED);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the first host");

    assert_eq!(
        first.registered.keys().cloned().collect::<Vec<_>>(),
        [FIRST, SECOND, THIRD].map(str::to_owned),
        "{first:?}"
    );
    assert_eq!(first.global_pause, None);
    assert_eq!(
        first.instance_pauses,
        BTreeMap::from([(
            FIRST.to_owned(),
            (
                INSTANCE_ADDED_PAUSE_REASON.to_owned(),
                InstancePauseStage::Released,
                1
            )
        )])
    );
    assert_eq!(first.start_pause_applied.len(), 1, "{first:?}");
    assert_eq!(applied_records, 1, "the first start applied FIRST once");
    assert!(pause_records >= 1, "the first start recorded FIRST's pause");
    assert!(!first.config_facts.is_empty(), "{first:?}");
    assert_eq!(
        first.emulator_autostart,
        [THIRD, FIRST].map(str::to_owned),
        "configuration order, not the aliases'"
    );
    let records = &first.instance_table;
    assert_eq!(records.len(), 3, "{first:?}");
    let [first_record, second_record, third_record] = ids.map(|id| &records[&id]);
    assert_eq!(
        [
            first_record.file_position,
            second_record.file_position,
            third_record.file_position
        ],
        [1, 2, 0]
    );
    assert_eq!(
        first_record.stuck_recovery,
        Some(InstanceStuckRecovery {
            enabled: false,
            cooldown_secs: 900,
        })
    );
    assert_eq!(
        [
            first_record.start_paused,
            second_record.start_paused,
            third_record.start_paused
        ],
        [true, false, false]
    );
    assert_eq!(
        [
            first_record.resource_package.is_some(),
            second_record.resource_package.is_some(),
            third_record.resource_package.is_some()
        ],
        [false, true, false]
    );
    assert_eq!(
        [
            first_record.startup_package.as_ref(),
            second_record.startup_package.as_ref(),
            third_record.startup_package.as_ref()
        ],
        [None, Some(&startup), None]
    );
    assert_eq!(
        [
            first_record.emulator_autostart,
            second_record.emulator_autostart,
            third_record.emulator_autostart
        ],
        [true, false, true]
    );
    assert_eq!(first_record.device_key, ids[0]);
    assert_eq!(
        [second_record.device_key, third_record.device_key],
        [device, device]
    );
    assert_eq!(first_record.device_group_name, None);
    assert_eq!(second_record.device_group_name.as_deref(), Some(GROUP));
    assert_eq!(third_record.device_group_name.as_deref(), Some(GROUP));
    assert_eq!(
        first.worker_names,
        BTreeSet::from([
            format!("actingd-instance-{FIRST}"),
            format!("actingd-device-{GROUP}")
        ])
    );

    let restarted = start(&root, ids, &startup);
    let second = restarted
        .instance_state_summary_for_test()
        .expect("the second start's summary");
    assert_eq!(
        fact_records(&restarted, PAUSES),
        pause_records + 1,
        "the restore's pause record alone"
    );
    assert_eq!(
        fact_records(&restarted, APPLIED),
        applied_records,
        "no second applied record"
    );
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");

    assert_eq!(first, second);
}
