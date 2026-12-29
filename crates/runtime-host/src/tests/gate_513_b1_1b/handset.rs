// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 B1-H1 (the coordinator's rulings of 12-05 on adding a handset while the Runtime
// runs): the apply of one bound Android handset added, on the bench of `gate_513_b1_1b` (the
// scripted reader answers the file that adds C, the test's backend table stages C as the fake
// provider resolves it). Here the fake provider resolves C as the registry resolves a handset the
// private binding file binds (its serial a made-up one no other test module uses), answers C's
// device state from a fake handset, and opens device-link watches that report nothing by
// themselves: a test hands the host a watch's list as its reader would
// (`device_link_event_for_test`). B is such a handset too where a test says so; A, and B
// otherwise, run on default fake devices. Every device's opens pass their self-check. Fix round 1:
// the watches log their opens and stops in order, and a test can hold an open, have the provider
// open none, or have a stop answer a failure.

use super::super::gate_398_rd1b::{bound, resolved_handset};
use super::super::gate_398_rd2::{fact, instance_facts};
use super::super::instance_workers::phases;
use super::*;
use actingcommand_contract::{DeviceLinkState, RuntimeLifecyclePhase};
use actingcommand_device::{DeviceStateAction, handset_label};
use actingcommand_execution_kernel::DeviceLinkWatchEvent;

const SERIAL_B: &str = "TESTSERIAL0515";
const SERIAL_C: &str = "TESTSERIAL0516";
const DEVICE_LINK: &str = "device.link";

/// What a test's handsets are: the fake provider's watches, C's device state, whether B is a bound
/// handset, and whether the private binding file binds C.
struct Phones {
    watches: Arc<FakeLinkWatches>,
    c: Arc<FakeHandset>,
    b_phone: bool,
    c_bound: bool,
}

impl Phones {
    /// C alone a bound handset.
    fn c() -> Self {
        Self {
            watches: Arc::default(),
            c: Arc::default(),
            b_phone: false,
            c_bound: true,
        }
    }

    /// B and C bound handsets.
    fn b_and_c() -> Self {
        Self {
            b_phone: true,
            ..Self::c()
        }
    }

    /// C a handset the private binding file binds no device to.
    fn c_unbound() -> Self {
        Self {
            c_bound: false,
            ..Self::c()
        }
    }

    fn opened(&self) -> (usize, usize) {
        (self.watches.opened(), self.watches.stopped())
    }
}

/// Three fake devices, each one's opens passing their self-check.
fn devices() -> [Arc<FakeState>; 3] {
    [(); 3].map(|()| {
        let state = Arc::new(FakeState::default());
        state.observed_open.store(true, Ordering::Release);
        state
    })
}

/// `gate_513_b1_1b`'s provider (A, B and C, advertising A and B, or the three when `added`) with
/// the handsets of `phones`.
fn phone_provider(
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    added: bool,
    phones: &Phones,
) -> FakeProvider {
    let c = if phones.c_bound {
        bound(C, SERIAL_C)
    } else {
        HandsetEndpoint::Unbound
    };
    let provider = provider(ids, states, added)
        .with_resolved_for(C, resolved_handset(C, ids[2], c))
        .with_link_watch(Arc::clone(&phones.watches))
        .with_handset(C, Arc::clone(&phones.c));
    if phones.b_phone {
        provider.with_resolved_for(B, resolved_handset(B, ids[1], bound(B, SERIAL_B)))
    } else {
        provider
    }
}

/// A start of `root` running the file in use (A and B) with the reader and the table, the
/// handsets of `phones`, on `clock` when given.
fn start_phones(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    phones: &Phones,
    clock: Option<Arc<ManualRuntimeClock>>,
) -> Bench {
    let provider = Arc::new(phone_provider(ids, states, false, phones));
    let reader = FileReader::new(adds_c_answer(root.path(), ids));
    let table = Arc::new(Table {
        provider: Arc::clone(&provider),
        registered: Mutex::new(Vec::new()),
        report: None,
    });
    let offered: Arc<dyn InstanceRegistry> = Arc::clone(&table) as Arc<dyn InstanceRegistry>;
    let provider: Arc<dyn ExecutionBackendProvider> = provider;
    let settings = file_settings(config(root), root.path(), ids, false)
        .with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>);
    let settings = match clock {
        Some(clock) => settings.with_runtime_clock(clock),
        None => settings,
    };
    let host = RuntimeHost::start_with_provider(settings, move |startup| {
        startup.offer_instance_registry(offered);
        Ok(provider)
    })
    .expect("the host starts");
    Bench {
        host,
        reader,
        table,
    }
}

/// A start of `root` running the file that adds C, as a restart after the apply.
fn restart_phones(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    phones: &Phones,
) -> RuntimeHost {
    RuntimeHost::start(
        file_settings(config(root), root.path(), ids, true),
        Arc::new(phone_provider(ids, states, true, phones)),
    )
    .expect("the restart of the applied file")
}

/// The outcomes of the root's `device_link_observed` records of `code`, in ledger order.
fn link_records(host: &RuntimeHost, code: HostCode) -> Vec<Outcome> {
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    phases(&events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceLinkObserved { outcome }
                if outcome.code().as_str() == code.as_str() =>
            {
                Some(outcome)
            }
            _ => None,
        })
        .collect()
}

/// The `device_link_observed` records of `code` that name the handset `alias`.
fn records_of(host: &RuntimeHost, code: HostCode, alias: &str) -> Vec<Outcome> {
    let label = handset_label(alias);
    link_records(host, code)
        .into_iter()
        .filter(|outcome| outcome_str(outcome, "device_label") == Some(label.as_str()))
        .collect()
}

/// One list of the running watch, as its reader hands it over: each alias's link state.
fn list(host: &RuntimeHost, links: &[(&str, DeviceLinkState)]) {
    host.device_link_event_for_test(DeviceLinkWatchEvent::Links(
        links
            .iter()
            .map(|(alias, state)| ((*alias).to_owned(), *state))
            .collect(),
    ))
    .expect("the host applies the list");
}

/// The `device.link` fact of the instance `id`.
fn link_of(host: &RuntimeHost, id: InstanceId) -> Option<ContractFactValue> {
    fact(&instance_facts(host, id), DEVICE_LINK)
}

fn link_state(state: DeviceLinkState) -> Option<ContractFactValue> {
    Some(ContractFactValue::String(state.as_str().to_owned()))
}

fn aliases(aliases: &[&str]) -> BTreeSet<String> {
    aliases.iter().map(|alias| (*alias).to_owned()).collect()
}

/// The device-state sampler's thread, once one was started.
fn sampler(host: &RuntimeHost) -> Option<thread::ThreadId> {
    host.device_state_sampler_for_test()
        .expect("the device-state sampler")
}

// (1) A and B drive no handset, so no watch runs and no sampler: C, a bound Android handset, is
// added (the coordinator's rulings 40, 41 and 45). The apply completes with C's add; C is in as
// `gate_513_b1_1b` has an added instance in (registered once, held by `instance.added` at
// `released`, ...), and both machines have it; one watch opened and none stopped; the sampler
// runs. The close stops the watch.
#[test]
fn b1_h1_1_the_first_bound_handset_added_opens_the_watch_and_starts_the_sampler() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::c();
    let bench = start_phones(&root, ids, &states, &phones, None);
    let host = &bench.host;
    let before = summary(host);
    assert!(before.link_handsets.is_empty(), "{before:?}");
    assert!(before.state_handsets.is_empty(), "{before:?}");
    assert_eq!(phones.opened(), (0, 0));
    assert!(sampler(host).is_none());

    let (receipt, outcome, _) = apply(host, APPLIED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_c_added(&receipt, ids);
    let after = summary(host);
    assert_c_in(&after, ids);
    assert_eq!(after.link_handsets, aliases(&[C]));
    assert_eq!(after.state_handsets, aliases(&[C]));
    assert_eq!(*bench.table.registered.lock().expect("the table"), [C]);
    assert_eq!(phones.opened(), (1, 0), "the watch opened, none stopped");
    assert!(sampler(host).is_some());
    assert!(link_records(host, HostCode::DeviceWatchFailed).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
    assert_eq!(phones.opened(), (1, 1), "the close stops the watch");
}

// (2) B is a bound handset, its watch opened at the start; C is added (ruling 45). A watch that
// lists C is started and then the running one stopped (two opened, one stopped; fix round 1,
// ruling 59: the fake's log has the new watch opened before the old one stopped); both machines
// have B and C; nothing names B unwatched and no watch failed. The new watch's list then moves
// both: B and C at `device`.
#[test]
fn b1_h1_2_a_handset_added_beside_a_watched_one_starts_a_new_watch_before_the_old_one_stops() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::b_and_c();
    let bench = start_phones(&root, ids, &states, &phones, None);
    let host = &bench.host;
    assert_eq!(phones.opened(), (1, 0));
    assert_eq!(summary(host).link_handsets, aliases(&[B]));

    let (receipt, outcome, _) = apply(host, APPLIED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_c_added(&receipt, ids);
    assert_eq!(
        phones.opened(),
        (2, 1),
        "the new watch first, then the old one stopped"
    );
    assert_eq!(
        phones.watches.log(),
        [
            FakeWatchStep::Opened(1),
            FakeWatchStep::Opened(2),
            FakeWatchStep::Stopped(1)
        ],
        "the new watch opened before the old one stopped"
    );
    let after = summary(host);
    assert_eq!(after.link_handsets, aliases(&[B, C]));
    assert_eq!(after.state_handsets, aliases(&[B, C]));
    assert!(records_of(host, HostCode::DeviceLinkWaiting, B).is_empty());
    assert!(link_records(host, HostCode::DeviceWatchFailed).is_empty());

    list(
        host,
        &[(B, DeviceLinkState::Device), (C, DeviceLinkState::Device)],
    );
    assert_eq!(link_of(host, ids[1]), link_state(DeviceLinkState::Device));
    assert_eq!(link_of(host, ids[2]), link_state(DeviceLinkState::Device));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
    assert_eq!(phones.opened(), (2, 2));
}

// (3) C (the first handset) is added with a dark screen and resumed; a direct run on C passes the
// device-state start gate first (ruling 41): exactly one wake key reaches C before its run, which
// ends a success. Nothing reached C's device state before the run.
#[test]
fn b1_h1_3_a_resumed_handset_added_passes_the_device_state_gate_before_its_run() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::c();
    phones.c.script(|state| state.screen = "Asleep");
    let bench = start_phones(&root, ids, &states, &phones, None);
    let host = &bench.host;
    let (receipt, _, _) = apply(host, APPLIED, None);
    assert_c_added(&receipt, ids);
    let resumed = resume(host, instance_scope(C), 5137);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    assert!(phones.c.actions().is_empty(), "{:?}", phones.c.commands());

    let package = direct_run_package(&root, &states[2]);
    let run_ids = IdentifierIssuer::new().expect("identifier issuer");
    let (on_c, _, _) = ask(
        host,
        RuntimeOperation::run_contained_task(
            C,
            run_ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    assert_eq!(on_c.state(), RuntimeReceiptState::Completed, "{on_c:?}");
    assert_eq!(phones.c.actions(), [DeviceStateAction::Wake]);
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (4) B is a bound handset at `device`; then no watch can start, and C is added (ruling 45). The
// apply completes; the running watch is not stopped (one opened, none stopped); C alone is
// `unwatched`: one `device_watch_failed` (`spawn_failed`) names C, and its `device.link` is
// `unwatched`, while B's is `device` and no `device_link_waiting` names B. Once a watch can start
// again, a person's self-check of C asks for one that lists it: a tick starts it and then stops
// the running one (two opened, one stopped). Nothing is fatal.
#[test]
fn b1_h1_4_a_new_watch_that_cannot_start_leaves_the_old_one_and_unwatches_the_added_handset() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::b_and_c();
    let bench = start_phones(&root, ids, &states, &phones, None);
    let host = &bench.host;
    list(host, &[(B, DeviceLinkState::Device)]);
    phones.watches.fail_opens.store(true, Ordering::Release);

    let (receipt, outcome, _) = apply(host, APPLIED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_c_added(&receipt, ids);
    assert_eq!(phones.opened(), (1, 0), "the running watch stays");
    let failed = link_records(host, HostCode::DeviceWatchFailed);
    let [failed] = failed.as_slice() else {
        panic!("one failed watch: {failed:?}");
    };
    assert_eq!(
        outcome_str(failed, "device_label"),
        Some(handset_label(C).as_str())
    );
    assert_eq!(
        outcome_str(failed, "device_watch_problem"),
        Some("spawn_failed")
    );
    assert_eq!(
        link_of(host, ids[2]),
        link_state(DeviceLinkState::Unwatched)
    );
    assert_eq!(link_of(host, ids[1]), link_state(DeviceLinkState::Device));
    assert!(records_of(host, HostCode::DeviceLinkWaiting, B).is_empty());
    assert_eq!(summary(host).link_handsets, aliases(&[B, C]));

    phones.watches.fail_opens.store(false, Ordering::Release);
    let _ = ask(
        host,
        RuntimeOperation::SelfCheckInstance {
            instance_alias: C.to_owned(),
            accept_name: None,
        },
    );
    host.device_link_tick_for_test().expect("tick");
    wait_until(GATE_WAIT, || phones.opened() == (2, 1));
    assert!(records_of(host, HostCode::DeviceLinkWaiting, B).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (5) The watch's own state when C is added (ruling 46), B a bound handset. Restarting (its watch
// ended; the Runtime clock held, B's start preparation moving it one millisecond as a real open
// takes time, so no restart comes before the test's): C joins the machines and nothing is opened,
// stopped or recorded of C; at the restart's time a tick starts the watch again (two opened, one
// stopped), and C is not `unwatched`. Failed (an output of unknown shape): C joins `unwatched`
// with B, its `device.link` `unwatched`; nothing is opened or stopped and no other watch failure
// is recorded.
#[test]
fn b1_h1_5_a_handset_added_while_the_watch_restarts_or_has_failed_waits_with_the_others() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::b_and_c();
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let stepped = Arc::clone(&clock);
    *states[1].capture_hook.lock().expect("capture hook") =
        Some(Box::new(move || stepped.advance(1)));
    let bench = start_phones(&root, ids, &states, &phones, Some(Arc::clone(&clock)));
    let host = &bench.host;
    host.device_link_event_for_test(DeviceLinkWatchEvent::Ended)
        .expect("the watch ended");
    let (receipt, _, _) = apply(host, APPLIED, None);
    assert_c_added(&receipt, ids);
    assert_eq!(phones.opened(), (1, 0), "nothing opened while it restarts");
    let after = summary(host);
    assert_eq!(after.link_handsets, aliases(&[B, C]));
    assert_eq!(after.state_handsets, aliases(&[B, C]));
    assert!(records_of(host, HostCode::DeviceLinkWaiting, C).is_empty());
    clock.advance(60_000);
    host.device_link_tick_for_test().expect("tick");
    wait_until(GATE_WAIT, || phones.opened() == (2, 1));
    assert_eq!(link_records(host, HostCode::DeviceWatchRestarted).len(), 1);
    assert!(records_of(host, HostCode::DeviceLinkWaiting, C).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::b_and_c();
    let bench = start_phones(&root, ids, &states, &phones, None);
    let host = &bench.host;
    host.device_link_event_for_test(DeviceLinkWatchEvent::ProtocolInvalid)
        .expect("the watch failed");
    assert_eq!(link_records(host, HostCode::DeviceWatchFailed).len(), 1);
    let (receipt, _, _) = apply(host, APPLIED, None);
    assert_c_added(&receipt, ids);
    assert_eq!(phones.opened(), (1, 0), "nothing opened or stopped");
    assert_eq!(summary(host).link_handsets, aliases(&[B, C]));
    assert_eq!(
        link_of(host, ids[2]),
        link_state(DeviceLinkState::Unwatched)
    );
    assert_eq!(
        link_of(host, ids[1]),
        link_state(DeviceLinkState::Unwatched)
    );
    assert_eq!(link_records(host, HostCode::DeviceWatchFailed).len(), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// The summary a restart of the applied file leaves after C, the first handset, was added on a
/// root of its own, and the apply's summary before that restart.
fn phone_applied_and_restarted(
    ids: [InstanceId; 3],
) -> (InstanceStateSummary, InstanceStateSummary) {
    let root = TempDir::new().expect("tempdir");
    let states = devices();
    let bench = start_phones(&root, ids, &states, &Phones::c(), None);
    let (receipt, _, _) = apply(&bench.host, APPLIED, None);
    assert_c_added(&receipt, ids);
    let applied = summary(&bench.host);
    let pauses = fact_records(&bench.host, PAUSES);
    bench.host.close().expect("close the host");
    let restarted = restart_phones(&root, ids, &states, &Phones::c());
    assert_eq!(
        fact_records(&restarted, PAUSES),
        pauses + 1,
        "the restore's pause record alone"
    );
    assert_eq!(fact_records(&restarted, APPLIED_FACT), 1);
    let again = summary(&restarted);
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");
    (applied, again)
}

// (6) C, the first handset, added, then the host closed and the same root started with the applied
// file (ruling 49): the summary equals the apply's, the members of the device-link watch's machine
// and of the device-state machine (C in both) among it.
#[test]
fn b1_h1_6_a_restart_after_a_handset_was_added_leaves_the_summary_the_apply_left() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let (applied, restarted) = phone_applied_and_restarted(ids);
    assert_c_in(&applied, ids);
    assert_eq!(applied.link_handsets, aliases(&[C]));
    assert_eq!(applied.state_handsets, aliases(&[C]));
    assert_eq!(
        restarted.without_pause_revisions(),
        applied.without_pause_revisions()
    );
}

// (7) The apply of C stopped after each of its steps from its first record on, the handset's
// joining of the device-link watch's machine the last (fix round 1, ruling 56: it joined the
// device-state machine with its memory, before `Admitted`): the Runtime halts, and a start of the
// same root with the applied file leaves the summary of a restart after the completed apply
// (ruling 47), C's applied row recorded once.
#[test]
fn b1_h1_7_a_handsets_apply_stopped_after_any_step_restarts_to_the_completed_applys_state() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let reference = rootless(phone_applied_and_restarted(ids).1.without_pause_revisions());
    for step in [
        ApplyStep::Paused,
        ApplyStep::Applied,
        ApplyStep::Bound,
        ApplyStep::Configured,
        ApplyStep::Admitted,
        ApplyStep::Joined,
    ] {
        let root = TempDir::new().expect("tempdir");
        let states = devices();
        let bench = start_phones(&root, ids, &states, &Phones::c(), None);
        bench
            .host
            .stop_apply_after_for_test(Some(step))
            .expect("arm the stop");
        let (receipt, _, _) = apply(&bench.host, APPLIED, None);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Failed,
            "{step:?}: {receipt:?}"
        );
        assert!(
            bench.host.fatal_error().expect("runtime health").is_some(),
            "{step:?}"
        );
        assert!(bench.host.close().is_err(), "{step:?}: the Runtime halted");
        let restarted = restart_phones(&root, ids, &states, &Phones::c());
        assert_eq!(fact_records(&restarted, APPLIED_FACT), 1, "{step:?}");
        let again = summary(&restarted);
        assert!(restarted.fatal_error().expect("runtime health").is_none());
        restarted.close().expect("close the restarted host");
        assert_eq!(
            rootless(again.without_pause_revisions()),
            reference,
            "{step:?}"
        );
    }
}

/// How often C's input and capture backends were opened.
fn opens(state: &FakeState) -> usize {
    state.open_count.load(Ordering::Acquire) + state.capture_open_count.load(Ordering::Acquire)
}

/// C, held by its first-start pause with nothing of it opened: the watch lists C at `device` and the
/// settle wait passes (3 s, on `clock`), and the link's restore keeps its preparation back for the
/// pause, so nothing opens C's backends. A person's resume opens them, C is restored, and nothing
/// opens them again.
fn left_alone_until_its_resume(
    host: &RuntimeHost,
    c: InstanceId,
    state: &FakeState,
    clock: &ManualRuntimeClock,
) {
    const SETTLE_MS: u64 = 3_000;
    let settle = || {
        clock.advance(SETTLE_MS);
        host.device_link_tick_for_test().expect("tick");
    };
    assert_eq!(opens(state), 0, "nothing opened C's backends");
    list(host, &[(C, DeviceLinkState::Device)]);
    settle();
    wait_until(GATE_WAIT, || {
        host.device_link_waits_out_a_pause_for_test(c)
            .expect("the link's machine")
    });
    assert_eq!(opens(state), 0, "the link's restore opened nothing of C");
    assert_eq!(
        summary(host).instance_pauses[C].0,
        INSTANCE_ADDED_PAUSE_REASON
    );

    let resumed = resume(host, instance_scope(C), 5138);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    let prepared = opens(state);
    assert!(prepared > 0, "C's resume opened its backends");
    wait_until(GATE_WAIT, || {
        records_of(host, HostCode::DeviceLinkRestored, C).len() == 1
    });
    settle();
    assert_eq!(opens(state), prepared, "nothing opened them again");
    assert!(host.fatal_error().expect("runtime health").is_none());
}

// (8) The coordinator's ruling of 12-28, which takes back the ruling 48 of 12-05: the link's restore
// of a handset held by its first-start pause opens nothing of it, as the start that passes it over
// leaves its device untouched (contracts/scheduling-pause.md, "Restore at start"). C added as the first
// handset, and C held at a start of the applied file (as after a restart), alike: left alone while
// `instance.added` holds it, prepared once by its resume, and back.
#[test]
fn b1_h1_8_a_held_handset_added_is_left_alone_until_its_resume_as_after_a_restart() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let bench = start_phones(&root, ids, &states, &Phones::c(), Some(Arc::clone(&clock)));
    let (receipt, _, _) = apply(&bench.host, APPLIED, None);
    assert_c_added(&receipt, ids);
    left_alone_until_its_resume(&bench.host, ids[2], &states[2], &clock);
    bench.host.close().expect("close the host");

    let root = TempDir::new().expect("tempdir");
    let states = devices();
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let on_clock: Arc<ManualRuntimeClock> = Arc::clone(&clock);
    let restarted = RuntimeHost::start(
        file_settings(config(&root), root.path(), ids, true).with_runtime_clock(on_clock),
        Arc::new(phone_provider(ids, &states, true, &Phones::c())),
    )
    .expect("the restart of the applied file");
    left_alone_until_its_resume(&restarted, ids[2], &states[2], &clock);
    restarted.close().expect("close the restarted host");
}

// (9) C a handset the private binding file binds no device to (ruling 40): the apply is refused
// `unsupported_change` naming C, its request recorded as its command, `command.received` and
// `command.rejected` alone; nothing is registered, no watch opened and the summary as it was.
#[test]
fn b1_h1_9_a_handset_the_binding_file_binds_to_no_device_is_refused() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::c_unbound();
    let bench = start_phones(&root, ids, &states, &phones, None);
    let host = &bench.host;
    let before = summary(host);
    let (receipt, outcome, request_id) = apply(host, APPLIED, None);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    let alias = outcome
        .as_ref()
        .and_then(|outcome| outcome_str(outcome, "alias"))
        .map(str::to_owned);
    assert_eq!(alias.as_deref(), Some(C));
    assert_eq!(
        problem(outcome),
        InstanceChangeProblem::UnsupportedChange.as_str()
    );
    assert_refusal_records_alone(host, request_id, "an unbound handset");
    assert_eq!(summary(host), before);
    assert!(bench.table.registered.lock().expect("the table").is_empty());
    assert_eq!(phones.opened(), (0, 0));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// Lets the held opens of a fake provider's watches go on when dropped, so a test that fails while
/// an apply waits in an open does not leave the apply's thread waiting.
struct LetGo<'a>(&'a FakeLinkWatches);

impl Drop for LetGo<'_> {
    fn drop(&mut self) {
        self.0.release_opens();
    }
}

// (10) Fix round 1, the coordinator's ruling 56: C, the first handset, is added with a dark screen
// while its watch's process is slow to start. The apply waits in the watch's open with C
// registered, held by `instance.added` and already in the device-state machine. A direct run on C
// meanwhile (a direct run reads no pause) passes the device-state start gate first: exactly one
// wake key reaches C before its run goes on (how the run ends is not this test's). Then the open
// goes on: the apply completes with C's add, one watch opened.
#[test]
fn b1_h1_10_a_direct_run_while_the_added_handsets_watch_opens_passes_the_start_gate() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::c();
    phones.c.script(|state| state.screen = "Asleep");
    let bench = start_phones(&root, ids, &states, &phones, None);
    let host = &bench.host;
    let package = direct_run_package(&root, &states[2]);
    let run_ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &run_ids,
        RuntimeOperation::run_contained_task(
            C,
            run_ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    let connection = ConnectionId::new(5135).expect("connection");
    phones.watches.hold_opens();
    let (applied, waiting, ran, actions) = thread::scope(|scope| {
        let let_go = LetGo(&phones.watches);
        let applying = scope.spawn(|| apply(host, APPLIED, None));
        wait_until(GATE_WAIT, || phones.watches.held() == 1);
        let waiting = host.instance_state_summary_for_test();
        let ran = host.process_request_for_test(&run, connection);
        let actions = phones.c.actions();
        drop(let_go);
        let applied = applying.join().expect("the apply's thread");
        (applied, waiting, ran, actions)
    });
    let waiting = waiting.expect("the summary while the apply waits in the watch's open");
    assert_eq!(waiting.state_handsets, aliases(&[C]), "{waiting:?}");
    assert_eq!(waiting.instance_pauses[C].0, INSTANCE_ADDED_PAUSE_REASON);
    let ran = ran.expect("C's run");
    assert_eq!(
        actions,
        [DeviceStateAction::Wake],
        "the start gate ran: {ran:?}"
    );
    assert_c_added(&applied.0, ids);
    assert_eq!(phones.opened(), (1, 0));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (11) Fix round 1, the coordinator's ruling 58: B is a bound handset at `device`; then the
// provider opens no watch (it answers none), and C is added. The relist fails as one that cannot
// start: the apply completes, the running watch stays (one opened, none stopped), one
// `device_watch_failed` (`spawn_failed`) names C, C's `device.link` is `unwatched`, B's is
// `device` and no `device_link_waiting` names B. Nothing is fatal.
#[test]
fn b1_h1_11_a_new_watch_the_provider_does_not_open_unwatches_the_added_handset() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::b_and_c();
    let bench = start_phones(&root, ids, &states, &phones, None);
    let host = &bench.host;
    list(host, &[(B, DeviceLinkState::Device)]);
    phones.watches.no_watch.store(true, Ordering::Release);

    let (receipt, outcome, _) = apply(host, APPLIED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_c_added(&receipt, ids);
    assert_eq!(phones.opened(), (1, 0), "the running watch stays");
    let failed = link_records(host, HostCode::DeviceWatchFailed);
    let [failed] = failed.as_slice() else {
        panic!("one failed watch: {failed:?}");
    };
    assert_eq!(
        outcome_str(failed, "device_label"),
        Some(handset_label(C).as_str())
    );
    assert_eq!(
        outcome_str(failed, "device_watch_problem"),
        Some("spawn_failed")
    );
    assert_eq!(
        link_of(host, ids[2]),
        link_state(DeviceLinkState::Unwatched)
    );
    assert_eq!(link_of(host, ids[1]), link_state(DeviceLinkState::Device));
    assert!(records_of(host, HostCode::DeviceLinkWaiting, B).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (12) Fix round 1, the coordinator's ruling 59: B is a bound handset; C is added and a watch that
// lists C replaced B's. A person's self-check of C then asks for no other watch: after a tick, and
// until the close stops the running one, nothing else is opened or stopped (the lease sweep's own
// ticks included, which the close joins first).
#[test]
fn b1_h1_12_a_self_check_of_the_added_handset_after_its_relist_relists_nothing() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::b_and_c();
    let bench = start_phones(&root, ids, &states, &phones, None);
    let host = &bench.host;
    let (receipt, _, _) = apply(host, APPLIED, None);
    assert_c_added(&receipt, ids);
    assert_eq!(phones.opened(), (2, 1));

    let _ = ask(
        host,
        RuntimeOperation::SelfCheckInstance {
            instance_alias: C.to_owned(),
            accept_name: None,
        },
    );
    host.device_link_tick_for_test().expect("tick");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
    assert_eq!(
        phones.watches.log(),
        [
            FakeWatchStep::Opened(1),
            FakeWatchStep::Opened(2),
            FakeWatchStep::Stopped(1),
            FakeWatchStep::Stopped(2)
        ]
    );
}

// (13) Fix round 1, the coordinator's ruling 59: B, a bound handset, started the sampler at the
// start; C, a second handset, added joins the device-state machine and starts no other: the
// sampler's thread is the start's before and after.
#[test]
fn b1_h1_13_a_second_handset_added_starts_no_second_sampler() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::b_and_c();
    let bench = start_phones(&root, ids, &states, &phones, None);
    let host = &bench.host;
    let started = sampler(host);
    assert!(started.is_some(), "B's start started the sampler");

    let (receipt, _, _) = apply(host, APPLIED, None);
    assert_c_added(&receipt, ids);
    assert_eq!(summary(host).state_handsets, aliases(&[B, C]));
    assert_eq!(sampler(host), started);
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (14) Fix round 1, the coordinator's ruling 59 (47): B's watch, the running one, cannot be
// confirmed stopped once the watch that lists C runs. The new watch is stopped first, then the
// apply fails as the Runtime's own failure: the Runtime halts, and the close stops nothing more.
#[test]
fn b1_h1_14_an_old_watch_whose_stop_fails_has_the_new_one_stopped_and_halts() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let phones = Phones::b_and_c();
    let bench = start_phones(&root, ids, &states, &phones, None);
    let host = &bench.host;
    phones.watches.fail_next_stop.store(true, Ordering::Release);

    let (receipt, _, _) = apply(host, APPLIED, None);
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    let steps = [
        FakeWatchStep::Opened(1),
        FakeWatchStep::Opened(2),
        FakeWatchStep::StopFailed(1),
        FakeWatchStep::Stopped(2),
    ];
    assert_eq!(phones.watches.log(), steps, "the new watch stopped first");
    assert!(host.fatal_error().expect("runtime health").is_some());
    assert!(bench.host.close().is_err(), "the Runtime halted");
    assert_eq!(phones.watches.log(), steps);
}

// Workflow #513 (since 0.12.197): the applications of one phone come and go, on this module's handsets.
pub(super) mod members;
// Workflow #513 hot slice 6 (since 0.12.200): a handset bound to a phone, another one or none.
mod binding;
