// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #398 RD-2 (model-398 v1.1 §4, §12 rows RD-2-T2, T3, T4, T6, T8, T9 and T12): the wired
// device link of a bound handset, through the host. The fake provider's watch reports nothing by
// itself; each test hands the host the watch's lists as its reader does
// (`device_link_event_for_test`); the lease sweep runs the timers on the host clock, and a test
// runs them at once with `device_link_tick_for_test`. Every expected value comes from the model: the state table of
// §4.2, the restore of §4.3, the in-flight rule of §4.4 and the records of §4.7. The serial is a
// neutral fake, distinct from the other test modules', and no record names it.

use super::gate_369_s6c::{instance_scope, pause, resume};
use super::gate_398_rd1b::{bound, last_availability, resolved_handset};
use super::gate_403::{assert_fence, fence_records, status_fence};
use super::gate_external_adb::DaemonLines;
use super::instance_workers::{admit_ladder_run, ladder_setup, phases};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::CauseRelation;
use actingcommand_contract::{
    DeviceLinkState, InstanceStuckRecovery, RuntimeFactRecord, RuntimeFactScope,
    RuntimeLifecyclePhase,
};
use actingcommand_device::handset_label;
use actingcommand_execution_kernel::DeviceLinkWatchEvent;

const GATE_WAIT: Duration = Duration::from_secs(120);
const SERIAL: &str = "TESTSERIAL0031";
const DEVICE_LINK: &str = "device.link";
const DEVICE_CONNECTED: &str = "device.connected";
const SELFCHECK_PREFIX: &str = "backend.selfcheck.";

// A started host whose policy instance is a handset bound to `SERIAL`, beside an emulator
// instance, with a device-link watch; `log` is what it handed the daemon's log.
struct HandsetHost {
    root: TempDir,
    host: RuntimeHost,
    state: Arc<FakeState>,
    watches: Arc<FakeLinkWatches>,
    handset: InstanceId,
    emulator: InstanceId,
    log: Arc<DaemonLines>,
}

fn handset_host() -> HandsetHost {
    handset_host_with(|_, settings| settings)
}

// [`handset_host`], its watches and its settings changed by `change` before its start.
fn handset_host_with(
    change: impl FnOnce(&FakeLinkWatches, RuntimeHostConfig) -> RuntimeHostConfig,
) -> HandsetHost {
    let state = Arc::new(FakeState::default());
    state.observed_open.store(true, Ordering::Release);
    start_handset(
        TempDir::new().expect("tempdir"),
        [instance_id(), instance_id()],
        state,
        change,
    )
}

// A start of `root` for [`handset_host_with`]: the handset, whose device is `state`, and the emulator
// under `ids`.
fn start_handset(
    root: TempDir,
    ids: [InstanceId; 2],
    state: Arc<FakeState>,
    change: impl FnOnce(&FakeLinkWatches, RuntimeHostConfig) -> RuntimeHostConfig,
) -> HandsetHost {
    let [handset, emulator] = ids;
    let emulator_state = Arc::new(FakeState::default());
    emulator_state.observed_open.store(true, Ordering::Release);
    let watches = Arc::new(FakeLinkWatches::default());
    let log = Arc::new(DaemonLines::default());
    let settings = config(&root)
        .with_policy_inputs(PolicyInputSnapshot::new(
            pending_policy_facts(),
            pending_policy_resources(),
        ))
        .with_daemon_reporter(Arc::clone(&log) as Arc<dyn RuntimeDaemonReporter>);
    let host = RuntimeHost::start(
        change(&watches, settings),
        Arc::new(
            FakeProvider::from_entries([
                (
                    POLICY_INSTANCE_ALIAS.to_owned(),
                    handset,
                    Arc::clone(&state),
                ),
                (POLICY_INSTANCE_ALIAS_B.to_owned(), emulator, emulator_state),
            ])
            .with_device_endpoints()
            .with_resolved_for(
                POLICY_INSTANCE_ALIAS,
                resolved_handset(
                    POLICY_INSTANCE_ALIAS,
                    handset,
                    bound(POLICY_INSTANCE_ALIAS, SERIAL),
                ),
            )
            .with_link_watch(Arc::clone(&watches)),
        ),
    )
    .expect("runtime host with a handset");
    HandsetHost {
        root,
        host,
        state,
        watches,
        handset,
        emulator,
        log,
    }
}

// One list of the watch: the handset's state.
fn list(host: &RuntimeHost, state: DeviceLinkState) {
    host.device_link_event_for_test(DeviceLinkWatchEvent::Links(BTreeMap::from([(
        POLICY_INSTANCE_ALIAS.to_owned(),
        state,
    )])))
    .expect("the host applies the list");
}

fn all_events(host: &RuntimeHost) -> Vec<PersistedEvent> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
}

// The outcomes of the `device_link_observed` records, in order.
fn link_records(events: &[PersistedEvent]) -> Vec<actingcommand_contract::outcome::Outcome> {
    phases(events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceLinkObserved { outcome } => Some(outcome),
            _ => None,
        })
        .collect()
}

fn records_of(
    events: &[PersistedEvent],
    code: HostCode,
) -> Vec<actingcommand_contract::outcome::Outcome> {
    link_records(events)
        .into_iter()
        .filter(|outcome| outcome.code().as_str() == code.as_str())
        .collect()
}

pub(super) fn instance_facts(
    host: &RuntimeHost,
    instance_id: InstanceId,
) -> Vec<RuntimeFactRecord> {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let receipt = host
        .process_request_for_test(
            &runtime_request(&ids, RuntimeOperation::runtime_fact_snapshot()),
            ConnectionId::new(398).expect("connection"),
        )
        .expect("fact snapshot receipt");
    let Some(RuntimeResult::RuntimeFactSnapshot { snapshot, .. }) = receipt.result() else {
        panic!("a fact snapshot: {receipt:?}");
    };
    snapshot
        .records
        .iter()
        .filter(|record| record.scope == RuntimeFactScope::Instance { instance_id })
        .cloned()
        .collect()
}

pub(super) fn fact(facts: &[RuntimeFactRecord], key: &str) -> Option<ContractFactValue> {
    facts
        .iter()
        .find(|record| record.key == key)
        .map(|record| record.value.clone())
}

// T12: no record names the bound serial.
fn assert_no_serial(events: &[PersistedEvent]) {
    for event in events {
        let shown = format!("{:?}", event.payload());
        assert!(
            !shown.contains(SERIAL),
            "a record names the serial: {shown}"
        );
    }
}

// T9 (§4.1): a configuration without a bound handset opens no watch process; one with a bound
// handset opens exactly one, and the close stops it.
#[test]
fn rd2_t9_only_a_bound_handset_opens_the_watch() {
    let root = TempDir::new().expect("tempdir");
    let watches = Arc::new(FakeLinkWatches::default());
    let emulators = RuntimeHost::start(
        config(&root),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::default())
                .with_device_endpoints()
                .with_link_watch(Arc::clone(&watches)),
        ),
    )
    .expect("runtime host with emulators only");
    emulators.close().expect("close host");
    assert_eq!(watches.opened(), 0);

    let run = handset_host();
    assert_eq!(run.watches.opened(), 1);
    run.host.close().expect("close host");
    assert_eq!(run.watches.stopped(), 1);
}

// T2 and T6 (§4.2, §4.3): an idle handset that leaves `device` is unavailable under
// `device_link:<state>` with `device.link` and `device.connected = false`, its self-check facts
// dropped and one `device_link_waiting` per state; the same state again records nothing;
// `unauthorized` only waits, with no command sent. The emulator stays available, and nothing is
// fatal.
#[test]
fn rd2_t2_t6_an_idle_handset_that_leaves_device_waits_once_per_state_and_is_unavailable() {
    let run = handset_host();
    let host = &run.host;
    list(host, DeviceLinkState::Device);
    let linked = instance_facts(host, run.handset);
    assert_eq!(
        fact(&linked, DEVICE_LINK),
        Some(ContractFactValue::String("device".to_owned()))
    );
    assert_eq!(
        fact(&linked, DEVICE_CONNECTED),
        Some(ContractFactValue::Boolean(true))
    );

    list(host, DeviceLinkState::Absent);
    list(host, DeviceLinkState::Absent);
    let events = all_events(host);
    let waiting = records_of(&events, HostCode::DeviceLinkWaiting);
    let [absent] = waiting.as_slice() else {
        panic!("one wait for absent: {waiting:?}");
    };
    assert_eq!(outcome_str(absent, "device_link_state"), Some("absent"));
    assert_eq!(
        outcome_str(absent, "device_label"),
        Some(handset_label(POLICY_INSTANCE_ALIAS).as_str())
    );
    assert_eq!(
        last_availability(&events, POLICY_INSTANCE_ALIAS),
        (false, "device_link:absent".to_owned())
    );
    let away = instance_facts(host, run.handset);
    assert_eq!(
        fact(&away, DEVICE_LINK),
        Some(ContractFactValue::String("absent".to_owned()))
    );
    assert_eq!(
        fact(&away, DEVICE_CONNECTED),
        Some(ContractFactValue::Boolean(false))
    );
    assert!(
        !away
            .iter()
            .any(|record| record.key.starts_with(SELFCHECK_PREFIX)),
        "{away:?}"
    );

    list(host, DeviceLinkState::Unauthorized);
    let events = all_events(host);
    let states = records_of(&events, HostCode::DeviceLinkWaiting)
        .iter()
        .map(|outcome| outcome_str(outcome, "device_link_state").map(str::to_owned))
        .collect::<Vec<_>>();
    assert_eq!(
        states,
        [Some("absent".to_owned()), Some("unauthorized".to_owned())]
    );
    assert_eq!(
        last_availability(&events, POLICY_INSTANCE_ALIAS),
        (false, "device_link:unauthorized".to_owned())
    );
    assert!(run.watches.reconnects().is_empty());
    assert!(last_availability(&events, POLICY_INSTANCE_ALIAS_B).0);
    assert!(
        !phases(&events)
            .iter()
            .any(|(_, phase)| matches!(phase, RuntimeLifecyclePhase::RecoveryLadderStarted { .. }))
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert_no_serial(&events);
    run.host.close().expect("close host");
}

// T3 (§4.3): back at `device`, the preparation is queued after `device_link.settle_ms` (default
// 3000) on the host clock; it runs on a self-check claim and passes, so the handset is available
// again with `device.connected = true` and exactly one `device_link_restored`. When the settle
// wait ends (0 and 3000 alike) is the machine row T3's, on hand-given times, so this row reads
// no clock. Workflow #526 standby: that preparation is an act on the handset, so a standby package
// that left it on its screen before the loss is run again.
#[test]
fn rd2_t3_a_handset_back_at_device_is_prepared_after_the_settle_wait_and_restored() {
    let run = handset_host();
    let host = &run.host;
    let acts = || {
        host.standby_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the handset's acts")
            .1
    };
    list(host, DeviceLinkState::Device);
    list(host, DeviceLinkState::Absent);
    let lost = acts();
    list(host, DeviceLinkState::Device);
    // A timer run at once (inside the settle wait) or the lease sweep's: once the wait passed,
    // the preparation is queued.
    host.device_link_tick_for_test().expect("tick");
    wait_until(GATE_WAIT, || {
        !records_of(&all_events(host), HostCode::DeviceLinkRestored).is_empty()
    });
    let events = all_events(host);
    let restored = records_of(&events, HostCode::DeviceLinkRestored);
    let [restored] = restored.as_slice() else {
        panic!("one restore: {restored:?}");
    };
    assert_eq!(
        outcome_str(restored, "device_label"),
        Some(handset_label(POLICY_INSTANCE_ALIAS).as_str())
    );
    assert!(acts() > lost, "the restore is an act on the handset");
    assert!(last_availability(&events, POLICY_INSTANCE_ALIAS).0);
    let back = instance_facts(host, run.handset);
    assert_eq!(
        fact(&back, DEVICE_LINK),
        Some(ContractFactValue::String("device".to_owned()))
    );
    assert_eq!(
        fact(&back, DEVICE_CONNECTED),
        Some(ContractFactValue::Boolean(true))
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert_no_serial(&events);
    run.host.close().expect("close host");
}

// Since 0.12.198 the applications of one phone each come back with it (`gate_437_ag1`); a handset alone
// on its device goes through the steps it had. Its start prepared it, so its first list, at `device`,
// queues nothing however long the link stays, and records no wait and no restore. Gone and back, it is
// prepared once, after its settle wait: one `device_link_waiting`, one `device_link_restored` and
// nothing else of the link. Until then its availability names the self-check it needs, no more the
// state it left.
#[test]
fn rd2_t3_a_handset_alone_is_prepared_by_its_start_and_once_by_its_links_return() {
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let on_clock = Arc::clone(&clock);
    let run = handset_host_with(|_, settings| settings.with_runtime_clock(on_clock));
    let host = &run.host;
    let preparations = || {
        phases(&all_events(host))
            .into_iter()
            .filter(|(event, phase)| {
                event.links().instance_id() == Some(&run.handset)
                    && matches!(
                        phase,
                        RuntimeLifecyclePhase::InstancePreparationFinished { outcome: None, .. }
                    )
            })
            .count()
    };
    list(host, DeviceLinkState::Device);
    clock.advance(10_000);
    host.device_link_tick_for_test().expect("tick");
    assert_eq!(preparations(), 1, "its start's");
    assert!(link_records(&all_events(host)).is_empty());
    assert!(last_availability(&all_events(host), POLICY_INSTANCE_ALIAS).0);

    list(host, DeviceLinkState::Absent);
    list(host, DeviceLinkState::Device);
    assert_eq!(preparations(), 1, "not before the settle wait");
    assert_eq!(
        last_availability(&all_events(host), POLICY_INSTANCE_ALIAS),
        (false, "backend_selfcheck:unchecked".to_owned())
    );
    clock.advance(3_000);
    host.device_link_tick_for_test().expect("tick");
    wait_until(GATE_WAIT, || {
        !records_of(&all_events(host), HostCode::DeviceLinkRestored).is_empty()
    });
    let events = all_events(host);
    assert_eq!(preparations(), 2, "one more, its link's");
    let steps = link_records(&events)
        .iter()
        .map(|outcome| outcome.code().as_str().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        steps,
        [
            HostCode::DeviceLinkWaiting.as_str(),
            HostCode::DeviceLinkRestored.as_str()
        ]
    );
    assert!(last_availability(&events, POLICY_INSTANCE_ALIAS).0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert_no_serial(&events);
    run.host.close().expect("close host");
}

// Since 0.12.198 (`contracts/scheduling-pause.md`, "Restore at start"): a handset alone on its device,
// left `unwatched` and paused by the last Runtime, its self-check passed there. The start passes it over
// and its list, at `device`, opens nothing of it: it is withheld until its self-check, under no link
// state. Its resume prepares it, and it is back: one `device_link_restored`, and nothing opened again.
#[test]
fn rd2_t3_a_paused_handset_alone_is_left_alone_until_its_resume() {
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let (on_clock, again) = (Arc::clone(&clock), Arc::clone(&clock));
    let last = handset_host_with(|_, settings| settings.with_runtime_clock(on_clock));
    list(&last.host, DeviceLinkState::Device);
    last.host
        .device_link_event_for_test(DeviceLinkWatchEvent::ProtocolInvalid)
        .expect("the host applies the watch's end");
    let paused = pause(&last.host, instance_scope(POLICY_INSTANCE_ALIAS), 3981);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let ids = [last.handset, last.emulator];
    let HandsetHost {
        root, host, state, ..
    } = last;
    host.close().expect("close host");
    clock.advance(60_000);

    let run = start_handset(root, ids, state, |_, settings| {
        settings.with_runtime_clock(again)
    });
    let host = &run.host;
    let opens = || {
        run.state.open_count.load(Ordering::Acquire)
            + run.state.capture_open_count.load(Ordering::Acquire)
    };
    let passed_over = opens();
    let withheld = (false, "backend_selfcheck:unchecked".to_owned());
    let availability = || last_availability(&all_events(host), POLICY_INSTANCE_ALIAS);
    assert_eq!(availability(), withheld);
    list(host, DeviceLinkState::Device);
    clock.advance(3_000);
    host.device_link_tick_for_test().expect("tick");
    wait_until(GATE_WAIT, || {
        host.device_link_waits_out_a_pause_for_test(run.handset)
            .expect("the link's machine")
    });
    assert_eq!(opens(), passed_over, "nothing of it was opened");
    assert_eq!(availability(), withheld);

    let resumed = resume(host, instance_scope(POLICY_INSTANCE_ALIAS), 3982);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    wait_until(GATE_WAIT, || {
        records_of(&all_events(host), HostCode::DeviceLinkRestored).len() == 1
    });
    assert!(availability().0);
    let prepared = opens();
    assert!(prepared > passed_over, "its resume prepared it");
    clock.advance(10_000);
    host.device_link_tick_for_test().expect("tick");
    assert_eq!(opens(), prepared, "and nothing else did");
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert_no_serial(&all_events(host));
    run.host.close().expect("close host");
}

// Since 0.12.198 (`contracts/runtime-config.md`, "The `device_link` section"): the watch runs and
// gives no list for the time its adb has for one command (12 s here, on a manual clock). It is told
// as a failed watch, once in the ledger and once in the daemon's log, and the handset is `unwatched`
// and unavailable, the emulator not; the watch itself goes on, none stopped and none opened. Its
// first list, late, is one `device_watch_recovered`, and the handset at `device` is prepared after
// its settle wait and available again, with nobody asked.
#[test]
fn rd2_t8_a_watch_without_a_first_list_is_told_and_its_late_list_brings_the_handset_back() {
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let on_clock = Arc::clone(&clock);
    let run = handset_host_with(|watches, settings| {
        *watches.first_list_within.lock().expect("fake first list") = Some(Duration::from_secs(12));
        settings.with_runtime_clock(on_clock)
    });
    let host = &run.host;
    host.device_link_tick_for_test().expect("tick");
    assert!(records_of(&all_events(host), HostCode::DeviceWatchFailed).is_empty());

    clock.advance(12_000);
    host.device_link_tick_for_test().expect("tick");
    // This tick or the lease sweep's told it; the handset's wait is the last it records.
    wait_until(GATE_WAIT, || {
        !records_of(&all_events(host), HostCode::DeviceLinkWaiting).is_empty()
    });
    host.device_link_tick_for_test().expect("tick");
    let events = all_events(host);
    let failed = records_of(&events, HostCode::DeviceWatchFailed);
    let [failed] = failed.as_slice() else {
        panic!("one failed watch: {failed:?}");
    };
    assert_eq!(
        outcome_str(failed, "device_watch_problem"),
        Some("first_list_overdue")
    );
    assert_eq!(run.log.count(HostCode::DeviceWatchFailed), 1);
    assert_eq!(
        last_availability(&events, POLICY_INSTANCE_ALIAS),
        (false, "device_link:unwatched".to_owned())
    );
    assert!(last_availability(&events, POLICY_INSTANCE_ALIAS_B).0);
    assert_eq!(
        fact(&instance_facts(host, run.handset), DEVICE_LINK),
        Some(ContractFactValue::String("unwatched".to_owned()))
    );

    list(host, DeviceLinkState::Device);
    let recovered = records_of(&all_events(host), HostCode::DeviceWatchRecovered);
    let [recovered] = recovered.as_slice() else {
        panic!("one recovered watch: {recovered:?}");
    };
    assert_eq!(
        outcome_str(recovered, "device_watch_problem"),
        Some("first_list_overdue")
    );
    clock.advance(3_000);
    host.device_link_tick_for_test().expect("tick");
    wait_until(GATE_WAIT, || {
        !records_of(&all_events(host), HostCode::DeviceLinkRestored).is_empty()
    });
    let events = all_events(host);
    assert!(last_availability(&events, POLICY_INSTANCE_ALIAS).0);
    assert_eq!(
        fact(&instance_facts(host, run.handset), DEVICE_LINK),
        Some(ContractFactValue::String("device".to_owned()))
    );
    assert_eq!(records_of(&events, HostCode::DeviceWatchFailed).len(), 1);
    assert_eq!((run.watches.opened(), run.watches.stopped()), (1, 0));
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert_no_serial(&events);
    run.host.close().expect("close host");
}

// Since 0.12.198: a list that leaves out lines is told by how many, as one warning record; no handset
// moves for it and the watch goes on.
#[test]
fn rd2_t1_the_lines_a_list_leaves_out_are_recorded_and_move_no_handset() {
    let run = handset_host();
    let host = &run.host;
    list(host, DeviceLinkState::Device);
    host.device_link_event_for_test(DeviceLinkWatchEvent::LinesSkipped(2))
        .expect("the host takes the event");
    let events = all_events(host);
    let skipped = records_of(&events, HostCode::DeviceWatchLinesSkipped);
    let [skipped] = skipped.as_slice() else {
        panic!("one record of the lines: {skipped:?}");
    };
    assert_eq!(skipped.value("count"), Some(&serde_json::json!(2)));
    assert!(records_of(&events, HostCode::DeviceWatchFailed).is_empty());
    assert!(records_of(&events, HostCode::DeviceLinkWaiting).is_empty());
    assert_eq!(
        fact(&instance_facts(host, run.handset), DEVICE_LINK),
        Some(ContractFactValue::String("device".to_owned()))
    );

    list(host, DeviceLinkState::Absent);
    assert_eq!(
        records_of(&all_events(host), HostCode::DeviceLinkWaiting).len(),
        1
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    run.host.close().expect("close host");
}

// The receipt of a direct run of `package` on the handset.
fn direct_run(run: &HandsetHost, package: &str) -> RuntimeReceipt {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    run.host
        .process_request_for_test(
            &runtime_request(
                &ids,
                RuntimeOperation::run_contained_task(
                    POLICY_INSTANCE_ALIAS,
                    ids.mint_holder_id().expect("holder"),
                    ContainedTaskRequest::new(package).expect("task request"),
                ),
            ),
            ConnectionId::new(399).expect("connection"),
        )
        .expect("the run's receipt")
}

// T4 (§4.4; spec §5, the condition is the result): a run whose device fails while its handset
// is not `device` ends with `device_link_lost`, the handset's label and link state its values
// and the device failure (a capture backend operation failure) its `caused_by` link; no input
// reaches the device. The capture fails as an adb command against a missing handset does, not
// transient, and still only the run ends: the receipt is not fatal and the Runtime runs.
#[test]
fn rd2_t4_a_run_whose_device_fails_after_the_cable_left_ends_with_device_link_lost() {
    let run = handset_host();
    let host = &run.host;
    let package = super::gate_369s5::direct_run_package(&run.root, &run.state);
    list(host, DeviceLinkState::Device);
    list(host, DeviceLinkState::Absent);
    run.state.fail_capture.store(true, Ordering::Release);
    let failed = direct_run(&run, &package);

    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    assert!(!failed.error_projection().expect("the run's failure").fatal);
    let outcome = failed.outcome();
    assert_eq!(outcome.code().as_str(), HostCode::DeviceLinkLost.as_str());
    assert_eq!(outcome_str(outcome, "device_link_state"), Some("absent"));
    assert_eq!(
        outcome_str(outcome, "device_label"),
        Some(handset_label(POLICY_INSTANCE_ALIAS).as_str())
    );
    let causes = outcome_links(outcome, CauseRelation::CausedBy);
    let [cause] = causes.as_slice() else {
        panic!("one cause: {causes:?}");
    };
    assert_eq!(cause.code().as_str(), "capture_backend_operation_failed");
    assert_eq!(run.state.input_count.load(Ordering::Acquire), 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert_no_serial(&all_events(host));
    run.host.close().expect("close host");
}

// Since 0.12.197 (production, 2026-12-28): the watch read an output of a shape it does not know, so
// every handset is `unwatched` and nobody knows whether one left. The same capture failure as T4's
// then ends the run with its own code and names no link state. The failed watch itself is one
// `device_watch_failed` record and one line of the daemon's log.
#[test]
fn rd2_t4_a_device_failure_on_an_unwatched_handset_keeps_its_own_code() {
    let run = handset_host();
    let host = &run.host;
    let package = super::gate_369s5::direct_run_package(&run.root, &run.state);
    list(host, DeviceLinkState::Device);
    assert_eq!(run.log.count(HostCode::DeviceWatchFailed), 0);
    host.device_link_event_for_test(DeviceLinkWatchEvent::ProtocolInvalid)
        .expect("the host applies the watch's end");
    assert_eq!(
        fact(&instance_facts(host, run.handset), DEVICE_LINK),
        Some(ContractFactValue::String("unwatched".to_owned()))
    );
    let watch = records_of(&all_events(host), HostCode::DeviceWatchFailed);
    let [watch] = watch.as_slice() else {
        panic!("one failed watch: {watch:?}");
    };
    assert_eq!(
        outcome_str(watch, "device_watch_problem"),
        Some("protocol_invalid")
    );
    assert_eq!(run.log.count(HostCode::DeviceWatchFailed), 1);

    run.state.fail_capture.store(true, Ordering::Release);
    let failed = direct_run(&run, &package);
    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    assert!(!failed.error_projection().expect("the run's failure").fatal);
    let outcome = failed.outcome();
    assert_eq!(outcome.code().as_str(), "capture_backend_operation_failed");
    assert_eq!(outcome_str(outcome, "device_link_state"), None);
    assert_eq!(run.state.input_count.load(Ordering::Acquire), 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert_no_serial(&all_events(host));
    run.host.close().expect("close host");
}

// Since 0.12.198 (`contracts/runtime-config.md`, "The `device_link` section", what a failure costs
// while the handset is `unwatched`): the input of a scheduled run fails fatally, as an adb command
// against a missing handset does, once the run was admitted and its handset's link changed. Nobody
// watches the handset: the failure is any instance's, so the handset's instance alone is isolated,
// for the input's own failure, and nothing says the link was lost. The watch sees it gone: the run
// ends with `device_link_lost` and nothing is isolated. The Runtime runs on either way. No ladder
// acts on the instance (its stuck recovery is off).
#[test]
fn rd2_t4_a_fatal_input_of_a_scheduled_run_isolates_an_unwatched_handset_and_not_one_that_left() {
    for (case, event, code) in [
        (
            "unwatched",
            DeviceLinkWatchEvent::ProtocolInvalid,
            HostCode::InstanceResourcesFenced,
        ),
        (
            "gone",
            DeviceLinkWatchEvent::Links(BTreeMap::from([(
                POLICY_INSTANCE_ALIAS.to_owned(),
                DeviceLinkState::Absent,
            )])),
            HostCode::DeviceLinkLost,
        ),
    ] {
        let root = TempDir::new().expect("tempdir");
        let (settings, request) = ladder_setup(root.path());
        let state = Arc::new(FakeState::default());
        state.observed_open.store(true, Ordering::Release);
        state.physical_task_geometry.store(true, Ordering::Release);
        let handset = instance_id();
        let resolved = resolved_handset(
            POLICY_INSTANCE_ALIAS,
            handset,
            bound(POLICY_INSTANCE_ALIAS, SERIAL),
        );
        let host = RuntimeHost::start(
            settings
                .with_startup_packages(BTreeMap::new())
                .with_stuck_recovery(BTreeMap::from([(
                    POLICY_INSTANCE_ALIAS.to_owned(),
                    InstanceStuckRecovery {
                        enabled: false,
                        cooldown_secs: 600,
                    },
                )])),
            Arc::new(
                FakeProvider::one(POLICY_INSTANCE_ALIAS, handset, Arc::clone(&state))
                    .with_resolved_for(POLICY_INSTANCE_ALIAS, resolved)
                    .with_link_watch(Arc::default()),
            ),
        )
        .expect("runtime host with a handset");
        let context = admit_ladder_run(&host, &request);
        host.device_link_event_for_test(event)
            .expect("the host applies the watch's event");
        state.fail_input.store(true, Ordering::Release);
        let error = host
            .run_scheduled_contained_task(&context, &request)
            .expect_err("the run's input fails");

        assert_eq!(error.code(), code.as_str(), "{case}: {error:?}");
        assert!(!error.is_fatal(), "{case}: {error:?}");
        let isolated = case == "unwatched";
        assert_eq!(
            status_fence(&host, POLICY_INSTANCE_ALIAS).is_some(),
            isolated,
            "{case}"
        );
        let events = all_events(&host);
        let fences = fence_records(&events);
        assert_eq!(!fences.is_empty(), isolated, "{case}: {fences:?}");
        for (_, fence) in &fences {
            assert_fence(
                fence,
                handset,
                SharedCode::InputBackendOperationFailed.as_str(),
            );
            assert!(
                !fence
                    .codes()
                    .iter()
                    .any(|code| code.as_str() == HostCode::DeviceLinkLost.as_str()),
                "{case}: {fence:?}"
            );
        }
        assert!(
            host.fatal_error().expect("runtime health").is_none(),
            "{case}"
        );
        assert_no_serial(&events);
        host.close().expect("close host");
    }
}

// Since 0.12.197: on a handset the watch sees gone, a frame the device delivered and the run could
// not measure (here one without an extent) is no failure of the device: the run ends with the
// geometry's own code. (A refused display map: `gate_522_c3`.)
#[test]
fn rd2_t4_a_geometry_failure_after_the_cable_left_keeps_its_own_code() {
    let run = handset_host();
    let host = &run.host;
    let package = super::gate_369s5::direct_run_package(&run.root, &run.state);
    list(host, DeviceLinkState::Device);
    list(host, DeviceLinkState::Absent);
    host.inject_frame_extent_fault_for_test()
        .expect("inject a frame without an extent");
    let failed = direct_run(&run, &package);
    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    assert!(!failed.error_projection().expect("the run's failure").fatal);
    let outcome = failed.outcome();
    assert_eq!(
        outcome.code().as_str(),
        HostCode::ContainedTaskGeometryFrameExtentInvalid.as_str()
    );
    assert_eq!(outcome_str(outcome, "device_link_state"), None);
    assert_eq!(run.state.input_count.load(Ordering::Acquire), 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    run.host.close().expect("close host");
}
