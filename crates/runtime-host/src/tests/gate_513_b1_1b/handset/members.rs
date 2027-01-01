// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 (since 0.12.197; contracts/runtime-interface.md, "Changing one instance while the
// Runtime runs"; contracts/device-group.md, "Handsets of one Android device"): the applications of one
// phone changed while the Runtime runs, on the bench of `gate_513_b1_1b` and its handsets'. A runs on a
// default fake device; B and C are applications of one phone (one made-up serial no other test module
// uses, one fake handset answering for both), in one device group whose key is the smaller of their
// ids, B's unless a test says otherwise. The scripted reader answers an apply with the file a test
// names (`File`); a restart is a start of the same root with that file's settings. The watch reports
// nothing by itself: a test hands the host its lists. A worker's thread keeps the name it was spawned
// under, where a restart names it after who is on the device then, so the summaries are compared
// without the workers' names (`same_state`).
//
// - hot5_h1: C joins B's phone: B's kept session closed once, the watch relisted, the device's worker
//   kept; the two then take turns, and a pause of B holds B's claim alone. A window B already
//   had follows C's session only while that application shares the phone.
// - hot5_h2: C joined, then a restart: the same state; the join stopped after any step, then a restart:
//   the state of a restart after the completed one.
// - hot5_h3: C leaves the phone: the watch is not touched, B's link does not move and nothing of C is
//   read any more; B runs on, alone; C is added again on the same phone.
// - hot5_h4: C left, then a restart, and the removal stopped after any step: likewise.
// - hot5_h5: the only handset leaves: the watch ends with it; added again, it is watched again.
// - hot5_h6: a new id smaller than B's is refused with B named and nothing changed; so is the removal
//   of B, whose id is the key of C.
// - hot5_h7: a phone somebody has (a run, a lease, a realtime takeover of either member) refuses both
//   changes `instance_not_quiet`, whoever has it named, nothing changed; a normal takeover does not.
// - hot5_h8: an iOS handset comes in with its two facts and no watch, and goes.
// - hot5_h9: C leaves while a sample taken for it waits to be written: nothing of C is written, no
//   decision of C's availability is one any more, and nothing stops.
// - hot5_h10: a pump of C right after it left the table, with B's entry held by B's pause: no grant.
// - hot5_h11: the registered set is held while a lease's end resolves the instances in it, and C goes
//   after it.
// - hot5_h12: C joins and leaves B on an iOS phone: one device for the table and for the scheduler.

use super::super::super::gate_369_s6c::{pause, send};
use super::super::super::gate_479_f3a::bound_ios;
use super::*;
use crate::codes::DeviceStateHostCode;
use actingcommand_contract::{
    DeviceBoundVia, SchedulingPauseMode, SchedulingPauseReason, Sha256Fingerprint,
};
use actingcommand_execution_kernel::KeyedHandsetBinding;
use actingcommand_scheduler::ClaimKind;

const SERIAL_PHONE: &str = "TESTSERIAL0517";
const GROUP: &str = "b1-1b-phone";
/// The hashes of the file one instance left, and of the file that adds it again.
const LEFT: &str = "sha256:5555555555555555555555555555555555555555555555555555555555555555";
const AGAIN: &str = "sha256:6666666666666666666666666666666666666666666666666666666666666666";
const ALL: [&str; 3] = [A, B, C];

/// A configuration file: the places in `ids` of its instances, its hash, and the places of those whose
/// entry declares `start_paused`.
#[derive(Clone, Copy)]
struct File {
    present: &'static [usize],
    sha256: &'static str,
    paused: &'static [usize],
}

/// The file in use of B alone on the phone, and the one that adds C to it.
const ONE: File = File {
    present: &[0, 1],
    sha256: IN_USE,
    paused: &[],
};
const C_JOINED: File = File {
    present: &[0, 1, 2],
    sha256: APPLIED,
    paused: &[2],
};
/// The file in use of B and C on the phone, the one C left, and the one that adds C again.
const TWO: File = File {
    present: &[0, 1, 2],
    sha256: IN_USE,
    paused: &[],
};
const C_LEFT: File = File {
    present: &[0, 1],
    sha256: LEFT,
    paused: &[],
};
const C_AGAIN: File = File {
    present: &[0, 1, 2],
    sha256: AGAIN,
    paused: &[2],
};

/// The phone of B and C: its watches, what answers for its device state, and whether it is an iOS one.
#[derive(Default)]
struct Phone {
    watches: Arc<FakeLinkWatches>,
    handset: Arc<FakeHandset>,
    ios: bool,
    installation: Option<PathBuf>,
}

impl Phone {
    fn opened(&self) -> (usize, usize) {
        (self.watches.opened(), self.watches.stopped())
    }
}

/// The ids of A, B and C in ascending order, so that B's is the phone's key.
fn ordered() -> [InstanceId; 3] {
    let mut ids = [(); 3].map(|()| instance_id());
    ids.sort();
    ids
}

/// Three fake devices, each of its own application, each one's opens passing their self-check.
fn applications() -> [Arc<FakeState>; 3] {
    let states = devices();
    for (state, application) in states
        .iter()
        .zip(["neutral.h5.a", "neutral.h5.b", "neutral.h5.c"])
    {
        *state.application_id.lock().expect("fake application id") = Some(application.to_owned());
    }
    states
}

/// `config` with what a start takes of `file`: its manifest, selection, order, policy inputs, the
/// entries that start paused and the device group of B and C.
fn file_of(config: RuntimeHostConfig, ids: [InstanceId; 3], file: File) -> RuntimeHostConfig {
    let own = |at: &usize| ids[*at];
    let aliases = file.present.iter().map(|at| ALL[*at]).collect::<Vec<_>>();
    let phone = file
        .present
        .iter()
        .copied()
        .filter(|at| *at > 0)
        .collect::<Vec<_>>();
    let key = phone.iter().map(own).min();
    let keyed = |at: &usize| match key {
        Some(key) if *at > 0 => (ids[*at], key),
        _ => (ids[*at], ids[*at]),
    };
    config
        .with_config_manifest(manifest(&file.present.iter().map(own).collect::<Vec<_>>()))
        .with_config_selection(selection(file.sha256))
        .with_instance_order(aliases.iter().map(|alias| (*alias).to_owned()).collect())
        .with_policy_inputs(policy(&aliases))
        .with_start_paused(file.paused.iter().map(own).collect())
        .with_device_keys(file.present.iter().map(keyed).collect())
        .with_device_group_names(
            phone
                .iter()
                .map(|at| (ALL[*at].to_owned(), GROUP.to_owned()))
                .collect(),
        )
}

/// The reader's answer for `file`, which adds or removes (`kind`) the instance at `at`.
fn answer(
    kind: InstanceChangeKind,
    at: usize,
    file: File,
    root: &TempDir,
    ids: [InstanceId; 3],
) -> Answer {
    let state_root = root.path().to_path_buf();
    Box::new(move || {
        let present = file.present.iter().map(|at| ids[*at]).collect::<Vec<_>>();
        Ok(AppliedConfiguration {
            candidate: ReassembledCandidate {
                config_sha256: file.sha256.to_owned(),
                kind,
                instance: Some((ALL[at].to_owned(), ids[at])),
                changed_members: Vec::new(),
                manifest: manifest(&present),
                discovery_bound: BTreeSet::new(),
                added_binding: None,
            },
            host: file_of(RuntimeHostConfig::new(&state_root, SALT), ids, file),
            added: (kind == InstanceChangeKind::Add)
                .then(|| AddedInstance::Registered(spec_of(ALL[at], ids[at]))),
            application_id: None,
        })
    })
}

/// The fake provider of A and the phone's B and C, advertising the instances of `file`.
fn phone_provider_of(
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    phone: &Phone,
    file: File,
) -> FakeProvider {
    let mut provider = FakeProvider::from_entries(
        ALL.into_iter()
            .zip(ids)
            .zip(states.iter())
            .map(|((alias, id), state)| (alias.to_owned(), id, Arc::clone(state)))
            .collect::<Vec<_>>(),
    )
    .with_inventory(file.present.iter().map(|at| ALL[*at].to_owned()))
    .with_link_watch(Arc::clone(&phone.watches));
    if phone.installation.is_some() {
        provider = provider.with_device_endpoints();
    }
    for (alias, id) in [(B, ids[1]), (C, ids[2])] {
        let endpoint = if phone.ios {
            bound_ios()
        } else {
            bound(alias, SERIAL_PHONE)
        };
        provider = provider
            .with_resolved_for(alias, resolved_handset(alias, id, endpoint))
            .with_handset(alias, Arc::clone(&phone.handset));
    }
    provider
}

/// A start of `root` running `file` with a reader and a table, on `clock` when given.
fn start_file(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    phone: &Phone,
    file: File,
    clock: Option<Arc<ManualRuntimeClock>>,
) -> Bench {
    let provider = Arc::new(phone_provider_of(ids, states, phone, file));
    let reader = FileReader::new(answer(InstanceChangeKind::Add, 2, C_JOINED, root, ids));
    let table = Arc::new(Table {
        provider: Arc::clone(&provider),
        registered: Mutex::new(Vec::new()),
        report: None,
    });
    let offered: Arc<dyn InstanceRegistry> = Arc::clone(&table) as Arc<dyn InstanceRegistry>;
    let provider: Arc<dyn ExecutionBackendProvider> = provider;
    let settings = file_of(config(root), ids, file)
        .with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>);
    let settings = match phone.installation.as_deref() {
        Some(root) => settings.with_installation_root(root),
        None => settings,
    };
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

/// The state a start of `root` with `file`'s settings leaves; the host closed again.
fn restarted_state(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    file: File,
) -> InstanceStateSummary {
    restarted_on(root, ids, states, &Phone::default(), file)
}

/// [`restarted_state`] with `phone` the phone of B and C.
fn restarted_on(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    phone: &Phone,
    file: File,
) -> InstanceStateSummary {
    let host = RuntimeHost::start(
        file_of(config(root), ids, file),
        Arc::new(phone_provider_of(ids, states, phone, file)),
    )
    .expect("the restart of the applied file");
    let state = same_state(summary(&host));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
    state
}

/// `summary` as the state left by a change and the state left by a restart after it are compared:
/// without the pauses' revisions and the workers' names.
fn same_state(summary: InstanceStateSummary) -> InstanceStateSummary {
    let mut summary = rootless(summary.without_pause_revisions());
    summary.worker_names.clear();
    summary
}

/// `alias` paused by a person's pause, released before the request answers.
fn pause_released(host: &RuntimeHost, alias: &str, connection: u64) {
    let paused = pause(host, instance_scope(alias), connection);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
}

/// One direct run of the neutral package on `alias`, whose device is `state`, ending a success.
fn runs(host: &RuntimeHost, root: &TempDir, alias: &str, state: &FakeState) {
    let package = direct_run_package(root, state);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let (ran, outcome, _) = ask(
        host,
        RuntimeOperation::run_contained_task(
            alias,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    assert_eq!(
        ran.state(),
        RuntimeReceiptState::Completed,
        "{alias}: {ran:?} {outcome:?}"
    );
}

/// The apply of the file whose hash is `sha256` completed.
fn applied(host: &RuntimeHost, sha256: &str) {
    let (receipt, outcome, _) = apply(host, sha256, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
}

/// The apply of the file whose hash is `sha256` is Denied with `expected`, naming `alias`; its request is
/// recorded as its command, `command.received` and `command.rejected` alone, and the summary is as it
/// was. The refusal.
#[track_caller]
fn refused(
    host: &RuntimeHost,
    sha256: &str,
    expected: InstanceChangeProblem,
    alias: &str,
    label: &str,
) -> Outcome {
    let before = summary(host);
    let (receipt, outcome, request_id) = apply(host, sha256, None);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Denied,
        "{label}: {receipt:?}"
    );
    assert_eq!(problem(outcome.clone()), expected.as_str(), "{label}");
    assert_refusal_records_alone(host, request_id, label);
    assert_eq!(summary(host), before, "{label}: nothing changes");
    let outcome = outcome.expect("the refusal's outcome");
    assert_eq!(outcome_str(&outcome, "alias"), Some(alias), "{label}");
    outcome
}

/// What `outcome` carries as `key`, a list of texts; empty when it carries none.
fn named(outcome: &Outcome, key: &str) -> Vec<String> {
    outcome
        .value(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

// (1) B alone on its phone, its link at `device` and its session kept after a person's observation; C
// joins. The apply completes with C's add; B's kept session is closed once, on the way in, and B is
// neither paused nor made to wait for its link; the new watch opened before the old one stopped, both
// machines have both; C is keyed to B's device, and the device's one worker is B's. Then C is resumed:
// C runs, B runs. B paused, its own ladder claim waits behind its pause, and C, not paused, runs on.
#[test]
fn hot5_h1_a_second_application_joins_its_phone_and_the_two_take_turns() {
    let root = TempDir::new().expect("tempdir");
    let ids = ordered();
    let states = applications();
    let phone = Phone::default();
    let bench = start_file(&root, ids, &states, &phone, ONE, None);
    let host = &bench.host;
    list(host, &[(B, DeviceLinkState::Device)]);
    let (observed, outcome, _) = ask(
        host,
        RuntimeOperation::ObserveReadonly {
            instance_alias: B.to_owned(),
        },
    );
    assert_eq!(
        observed.state(),
        RuntimeReceiptState::Completed,
        "{observed:?} {outcome:?}"
    );
    let closes = states[1].capture_close_count.load(Ordering::SeqCst);

    let (receipt, outcome, _) = apply(host, APPLIED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_c_added(&receipt, ids);
    assert_eq!(
        states[1].capture_close_count.load(Ordering::SeqCst),
        closes + 1,
        "the session B kept while it was alone"
    );
    assert_eq!(phone.opened(), (2, 1));
    assert_eq!(link_of(host, ids[1]), link_state(DeviceLinkState::Device));
    assert!(records_of(host, HostCode::DeviceLinkWaiting, B).is_empty());
    let after = summary(host);
    assert_eq!(after.link_handsets, aliases(&[B, C]));
    assert_eq!(after.state_handsets, aliases(&[B, C]));
    assert_eq!(after.instance_table[&ids[2]].device_key, ids[1]);
    assert_eq!(after.instance_table[&ids[1]].device_key, ids[1]);
    assert!(!after.instance_pauses.contains_key(B), "{after:?}");
    assert_eq!(after.global_pause, None);
    assert!(
        !after
            .worker_names
            .contains(&format!("actingd-instance-{C}")),
        "one worker per device: {after:?}"
    );

    let resumed = resume(host, instance_scope(C), 5401);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    runs(host, &root, C, &states[2]);
    runs(host, &root, B, &states[1]);

    pause_released(host, B, 5402);
    let ladder = host
        .request_host_claim_for_test(B, ClaimKind::Ladder)
        .expect("B's ladder claim");
    assert!(ladder.queued.is_some(), "B's pause holds it: {ladder:?}");
    runs(host, &root, C, &states[2]);
    let paused = summary(host);
    assert!(paused.instance_pauses.contains_key(B));
    assert!(!paused.instance_pauses.contains_key(C), "{paused:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    // B's window predates C's membership. A keyless observation of a shared device closes its
    // session before returning, so hold C's actual run after it has handed over its stream.
    #[cfg(windows)]
    {
        use crate::host::DisplayStreamForTest;
        use crate::tests::gate_live_view_s2::{
            FRAME, connection, latest_frame, longest_lease, manual_clock, open_of, reader_of,
            status_of, writer_served,
        };
        use crate::tests::gate_live_view_s3::{FakeStream, INTERVAL_AT_60, all_of};
        use crate::tests::gate_live_view_s6::FakeDisplays;
        use actingcommand_contract::{LiveViewRequest, LiveViewState};
        use actingcommand_live_view_surface::FrameSource;

        let root = TempDir::new().expect("tempdir");
        let states = applications();
        *states[1].display_streams.lock().expect("B's streams") =
            Some(Arc::new(FakeDisplays::default()));
        let clock = manual_clock();
        let bench = start_file(
            &root,
            ids,
            &states,
            &Phone::default(),
            ONE,
            Some(clock.clone()),
        );
        let host = &bench.host;
        list(host, &[(B, DeviceLinkState::Device)]);
        let client = IdentifierIssuer::new().expect("window client");
        let owner = connection(5_471);
        let window = open_of(
            host,
            &client,
            owner,
            B,
            LiveViewRequest {
                window_for: Some(ids[1]),
                ..longest_lease()
            },
        );
        let reader = reader_of(&window);
        let picture = |phase| {
            clock.advance(INTERVAL_AT_60);
            status_of(host, &client, owner, window.view_id);
            assert!(
                host.display_stream_becomes_for_test(B, phase)
                    .expect("B's stream")
            );
            writer_served(&clock, window.view_id);
            let status = status_of(host, &client, owner, window.view_id);
            assert_eq!(status.state, LiveViewState::Live, "{status:?}");
            let frame = latest_frame(&reader);
            assert_eq!(frame.meta.source, FrameSource::Stream);
            frame
        };
        assert_eq!(picture(DisplayStreamForTest::Open).meta.session_alias, None);
        applied(host, APPLIED);
        list(
            host,
            &[(B, DeviceLinkState::Device), (C, DeviceLinkState::Device)],
        );
        let resumed = resume(host, instance_scope(C), 5_472);
        assert_eq!(
            resumed.state(),
            RuntimeReceiptState::Completed,
            "{resumed:?}"
        );
        let stream = FakeStream::handed_by(&states[2], FRAME, 71);
        let (pressed, reached) = mpsc::channel();
        let (release, proceed) = mpsc::channel();
        *states[2].input_hook.lock().expect("C's input hook") = Some(Box::new(move || {
            pressed.send(()).expect("C took its frame");
            proceed.recv_timeout(GATE_WAIT).expect("finish C's input");
        }));
        thread::scope(|scope| {
            let run = scope.spawn(|| runs(host, &root, C, &states[2]));
            reached.recv_timeout(GATE_WAIT).expect("C's first input");
            let shared = picture(DisplayStreamForTest::Closed);
            assert_eq!(shared.meta.session_alias.as_deref(), Some(C));
            assert!(all_of(&shared, 71));
            release.send(()).expect("let C finish");
            run.join().expect("C's run");
        });
        pause_released(host, C, 5_473);
        bench
            .reader
            .answer(answer(InstanceChangeKind::Remove, 2, C_LEFT, &root, ids));
        applied(host, LEFT);
        stream.publish(FRAME, 72);
        let alone = picture(DisplayStreamForTest::Open);
        assert_eq!(alone.meta.session_alias, None);
        assert!(!all_of(&alone, 72));
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

/// The state C's join left on a root of its own, and the state of a restart after it.
fn joined_and_restarted(ids: [InstanceId; 3]) -> (InstanceStateSummary, InstanceStateSummary) {
    let root = TempDir::new().expect("tempdir");
    let states = applications();
    let bench = start_file(&root, ids, &states, &Phone::default(), ONE, None);
    applied(&bench.host, APPLIED);
    let joined = same_state(summary(&bench.host));
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
    (joined, restarted_state(&root, ids, &states, C_JOINED))
}

/// The change to the file whose hash is `sha256` stopped after `step` on `bench`: its Runtime halts.
fn stopped_after(bench: Bench, sha256: &str, step: ApplyStep) {
    bench
        .host
        .stop_apply_after_for_test(Some(step))
        .expect("arm the stop");
    let (receipt, _, _) = apply(&bench.host, sha256, None);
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
}

// (2) C joined B's phone, then the host closed and the same root started with the applied file: the two
// leave one state, who shares a device by the scheduler's own map in it. The join stopped after each of its steps from its first record on, then the same
// start: the state of the restart after the completed join.
#[test]
fn hot5_h2_a_restart_after_a_join_leaves_the_state_the_join_left() {
    let ids = ordered();
    let (joined, reference) = joined_and_restarted(ids);
    assert_eq!(joined.link_handsets, aliases(&[B, C]));
    assert_eq!(
        joined.scheduler_shared_devices,
        BTreeMap::from([(ids[2], ids[1])])
    );
    assert_eq!(reference, joined);
    for step in [
        ApplyStep::Paused,
        ApplyStep::Applied,
        ApplyStep::Bound,
        ApplyStep::Configured,
        ApplyStep::Admitted,
        ApplyStep::Joined,
    ] {
        let root = TempDir::new().expect("tempdir");
        let states = applications();
        let bench = start_file(&root, ids, &states, &Phone::default(), ONE, None);
        stopped_after(bench, APPLIED, step);
        assert_eq!(
            restarted_state(&root, ids, &states, C_JOINED),
            reference,
            "{step:?}"
        );
    }
}

// (3) B and C on their phone, both links at `device`, C paused; C leaves. The apply completes, C's
// backend entry retired; the watch is the one that ran, neither opened nor stopped again, B's link stays
// `device` with no wait recorded and B is not paused; both machines have B alone, nothing of C is kept,
// and a list that still names C (the running watch does) is not read for it. B, alone on its phone, runs.
// Then C is added again on the same phone: a watch that lists it, both machines have both, and C's claims
// queue on the device again.
#[test]
fn hot5_h3_an_application_leaves_its_phone_and_the_other_goes_on() {
    let root = TempDir::new().expect("tempdir");
    let ids = ordered();
    let states = applications();
    let phone = Phone::default();
    let bench = start_file(&root, ids, &states, &phone, TWO, None);
    let host = &bench.host;
    list(
        host,
        &[(B, DeviceLinkState::Device), (C, DeviceLinkState::Device)],
    );
    pause_released(host, C, 5411);
    bench
        .reader
        .answer(answer(InstanceChangeKind::Remove, 2, C_LEFT, &root, ids));
    applied(host, LEFT);
    assert_eq!(
        *bench.table.registered.lock().expect("the table"),
        [format!("-{C}")]
    );
    assert_eq!(phone.opened(), (1, 0), "the watch goes on untouched");
    let after = summary(host);
    assert!(!after.registered.contains_key(C), "{after:?}");
    assert!(!after.instance_table.contains_key(&ids[2]), "{after:?}");
    assert!(after.instance_pauses.is_empty(), "{after:?}");
    assert_eq!(after.link_handsets, aliases(&[B]));
    assert_eq!(after.state_handsets, aliases(&[B]));
    assert_eq!(
        host.instance_leftovers_for_test(ids[2], C)
            .expect("what the stores keep of C"),
        Vec::<&str>::new()
    );
    list(
        host,
        &[(B, DeviceLinkState::Device), (C, DeviceLinkState::Offline)],
    );
    assert!(records_of(host, HostCode::DeviceLinkWaiting, C).is_empty());
    assert!(records_of(host, HostCode::DeviceLinkWaiting, B).is_empty());
    assert_eq!(link_of(host, ids[1]), link_state(DeviceLinkState::Device));
    runs(host, &root, B, &states[1]);

    bench
        .reader
        .answer(answer(InstanceChangeKind::Add, 2, C_AGAIN, &root, ids));
    applied(host, AGAIN);
    assert_eq!(phone.opened(), (2, 1));
    let back = summary(host);
    assert_eq!(back.link_handsets, aliases(&[B, C]));
    assert_eq!(back.state_handsets, aliases(&[B, C]));
    assert_eq!(back.instance_table[&ids[2]].device_key, ids[1]);
    let ladder = host
        .request_host_claim_for_test(C, ClaimKind::Ladder)
        .expect("C's claims are taken again");
    assert!(ladder.queued.is_some(), "{ladder:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (4) C left the phone, then the host closed and the same root started with the applied file: the two
// leave one state, nobody sharing a device by the scheduler's own map. The removal stopped after each of its steps from its door on, then the same start: the
// state of the restart after the completed removal.
#[test]
fn hot5_h4_a_restart_after_an_application_left_leaves_the_state_the_removal_left() {
    let ids = ordered();
    let leaving = |root: &TempDir, states: &[Arc<FakeState>; 3]| {
        let bench = start_file(root, ids, states, &Phone::default(), TWO, None);
        pause_released(&bench.host, C, 5421);
        bench
            .reader
            .answer(answer(InstanceChangeKind::Remove, 2, C_LEFT, root, ids));
        bench
    };
    let root = TempDir::new().expect("tempdir");
    let states = applications();
    let bench = leaving(&root, &states);
    applied(&bench.host, LEFT);
    let left = same_state(summary(&bench.host));
    assert!(bench.host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
    let reference = restarted_state(&root, ids, &states, C_LEFT);
    assert_eq!(left.link_handsets, aliases(&[B]));
    assert!(left.scheduler_shared_devices.is_empty(), "{left:?}");
    assert_eq!(reference, left);
    for step in [
        ApplyStep::DoorClosed,
        ApplyStep::Closed,
        ApplyStep::Paused,
        ApplyStep::Configured,
        ApplyStep::Retired,
    ] {
        let root = TempDir::new().expect("tempdir");
        let states = applications();
        stopped_after(leaving(&root, &states), LEFT, step);
        assert_eq!(
            restarted_state(&root, ids, &states, C_LEFT),
            reference,
            "{step:?}"
        );
    }
}

// (5) B, the one handset, alone on its phone and paused, leaves: the watch is stopped and neither machine
// has a handset. B is then added again on the same phone: a watch opens, both machines have B, held by its
// first-start pause.
#[test]
fn hot5_h5_the_last_handset_ends_the_watch_and_comes_back_to_a_new_one() {
    const GONE: File = File {
        present: &[0],
        sha256: LEFT,
        paused: &[],
    };
    const BACK: File = File {
        present: &[0, 1],
        sha256: AGAIN,
        paused: &[1],
    };
    let root = TempDir::new().expect("tempdir");
    let ids = ordered();
    let states = applications();
    let phone = Phone::default();
    let bench = start_file(&root, ids, &states, &phone, ONE, None);
    let host = &bench.host;
    list(host, &[(B, DeviceLinkState::Device)]);
    pause_released(host, B, 5431);
    assert_eq!(phone.opened(), (1, 0));
    bench
        .reader
        .answer(answer(InstanceChangeKind::Remove, 1, GONE, &root, ids));
    applied(host, LEFT);
    assert_eq!(phone.opened(), (1, 1), "no handset, no watch");
    let gone = summary(host);
    assert!(gone.link_handsets.is_empty(), "{gone:?}");
    assert!(gone.state_handsets.is_empty(), "{gone:?}");
    assert_eq!(
        host.instance_leftovers_for_test(ids[1], B)
            .expect("what the stores keep of B"),
        Vec::<&str>::new()
    );

    bench
        .reader
        .answer(answer(InstanceChangeKind::Add, 1, BACK, &root, ids));
    applied(host, AGAIN);
    assert_eq!(phone.opened(), (2, 1), "watched again");
    let back = summary(host);
    assert_eq!(back.link_handsets, aliases(&[B]));
    assert_eq!(back.state_handsets, aliases(&[B]));
    assert_eq!(back.instance_pauses[B].0, INSTANCE_ADDED_PAUSE_REASON);
    assert!(link_records(host, HostCode::DeviceWatchFailed).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (6) An id of C smaller than B's would key B's device anew: C's add is `other_instances_affected` naming
// its entry's `instance_id` and B. B and C on the phone, B, whose id keys C, paused and removed:
// `unsupported_change` naming its entry's `device_group` and C. Neither changes anything, closes a session
// or touches the watch.
#[test]
fn hot5_h6_no_change_moves_the_key_of_the_other_application() {
    use actingcommand_contract::{
        CONFIG_OVERRIDES_FACT_KEY, CONFIG_SELECTION_FACT_KEY, DEVICE_BINDING_MEMBER,
        HandsetBindingFile, HandsetBindingTarget, HandsetGroupBindingExpectation,
        HandsetGroupSource, Initiator, RuntimeChannel, RuntimeFactScope, SecretField,
        SecretFingerprinter, handset_registry_sha256,
    };
    use actingcommand_ledger::Sha256SecretFingerprinter;

    const B_LEFT: File = File {
        present: &[0, 2],
        sha256: LEFT,
        paused: &[],
    };
    let root = TempDir::new().expect("tempdir");
    let mut ids = ordered();
    ids.swap(1, 2);
    let states = applications();
    let phone = Phone::default();
    let bench = start_file(&root, ids, &states, &phone, ONE, None);
    let host = &bench.host;
    let closes = states[1].capture_close_count.load(Ordering::SeqCst);
    let smaller = refused(
        host,
        APPLIED,
        InstanceChangeProblem::OtherInstancesAffected,
        C,
        "a smaller id",
    );
    assert_eq!(
        named(&smaller, "keys"),
        [format!("instances[{C}].instance_id")]
    );
    assert_eq!(named(&smaller, "aliases"), [B]);
    assert_eq!(phone.opened(), (1, 0));
    assert_eq!(
        states[1].capture_close_count.load(Ordering::SeqCst),
        closes,
        "no session closed"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    let root = TempDir::new().expect("tempdir");
    let ids = ordered();
    let states = applications();
    let phone = Phone::default();
    let bench = start_file(&root, ids, &states, &phone, TWO, None);
    let host = &bench.host;
    pause_released(host, B, 5441);
    bench
        .reader
        .answer(answer(InstanceChangeKind::Remove, 1, B_LEFT, &root, ids));
    let keyed = refused(
        host,
        LEFT,
        InstanceChangeProblem::UnsupportedChange,
        B,
        "the key of the other",
    );
    assert_eq!(
        named(&keyed, "keys"),
        [format!("instances[{B}].device_group")]
    );
    assert_eq!(named(&keyed, "aliases"), [C]);
    assert_eq!(phone.opened(), (1, 0));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    // A complete replacement keeps that key, including when it belongs to the second
    // alias. A named group of one still needs the group instruction.
    for (file, ios) in [(ONE, false), (TWO, false), (TWO, true)] {
        let root = TempDir::new().expect("tempdir");
        let installation = super::super::super::gate_453_s11::installation_root();
        let phone = Phone {
            ios,
            installation: Some(installation.path().to_owned()),
            ..Phone::default()
        };
        let mut ids = ordered();
        ids.swap(1, 2);
        let anchor = file.present.len() - 1;
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let bench = start_file(&root, ids, &applications(), &phone, file, Some(clock));
        let host = &bench.host;
        let candidate = answer(InstanceChangeKind::Change, anchor, file, &root, ids);
        bench.reader.answer(Box::new(move || {
            let mut next = candidate()?;
            next.candidate.changed_members = vec![DEVICE_BINDING_MEMBER.to_owned()];
            Ok(next)
        }));
        pause_released(host, B, 5450);
        if anchor == 2 {
            host.note_device_front_for_test(B).expect("old front");
            assert_eq!(
                host.device_front_for_test(C).expect("front").as_deref(),
                Some(B)
            );
        }
        let lab = |operation| send(host, operation, 5451);
        let channel = lab(RuntimeOperation::BindChannel {
            channel: RuntimeChannel::Lab,
            via: None,
            initiator: Some(Initiator::LabCli.into()),
        });
        assert_eq!(channel.state(), RuntimeReceiptState::Completed);
        let read = || {
            let receipt = lab(RuntimeOperation::status_with_handset_bindings());
            let Some(RuntimeResult::Status { status }) = receipt.result() else {
                panic!("registered phones");
            };
            status.handset_bindings().expect("bindings").to_vec()
        };
        let rows = read();
        assert_eq!(rows.len(), anchor);
        let before = summary(host);
        let observed = |key| {
            host.runtime_fact_for_test(&RuntimeFactScope::Runtime, key)
                .expect("a fact")
                .map(|record| record.observed_at_unix_ms)
        };
        let device_key = if ios {
            format!("sha256:{}", "5a".repeat(32))
        } else {
            Sha256SecretFingerprinter::new(SALT)
                .expect("fingerprinter")
                .fingerprint(SecretField::DeviceSerial, NEXT_GROUP_PHONE)
                .expect("the new phone")
                .as_str()
                .to_owned()
        };
        let expected = HandsetGroupBindingExpectation {
            owner_epoch: host.runtime_info().owner_epoch(),
            selection_observed_at_unix_ms: observed(CONFIG_SELECTION_FACT_KEY).expect("selection"),
            overrides_observed_at_unix_ms: observed(CONFIG_OVERRIDES_FACT_KEY),
            config_version: before.config_version,
            registry_sha256: handset_registry_sha256(&rows),
            source: HandsetGroupSource {
                device_group: GROUP.to_owned(),
                members: rows.clone(),
            },
            target: HandsetBindingTarget::Bind {
                device_key: device_key.clone(),
            },
            previous_file: HandsetBindingFile::Present {
                sha256: "23".repeat(32),
            },
            candidate_sha256: "34".repeat(32),
            stage_ms: None,
        };
        let operation = |mut guard: HandsetGroupBindingExpectation, dry_run: bool| {
            guard.stage_ms = dry_run.then_some(1);
            RuntimeOperation::ApplyInstanceChange {
                config_sha256: IN_USE.to_owned(),
                part: None,
                dry_run,
                with_device: false,
                with_paused_tasks: false,
                expected_binding: None,
                expected_group_binding: Some(Box::new(guard)),
            }
        };
        if anchor == 2 {
            let mut partial = expected.clone();
            partial.source.members.remove(0);
            let denied = lab(operation(partial, false));
            assert_eq!(denied.state(), RuntimeReceiptState::Denied);
            assert_refusal_records_alone(host, denied.request_id(), "not the whole phone");
        }
        host.hold_contained_run_for_test(ids[1], true)
            .expect("B has a run");
        let busy = lab(operation(expected.clone(), true));
        assert_eq!(busy.state(), RuntimeReceiptState::Denied);
        host.hold_contained_run_for_test(ids[1], false)
            .expect("B's run ended");
        let preview = lab(operation(expected.clone(), true));
        assert_eq!(
            preview.state(),
            RuntimeReceiptState::Completed,
            "{preview:?}"
        );
        assert!(preview.terminal().is_none());
        assert!(of_request(host, preview.request_id()).is_empty());
        assert_eq!(read(), rows);
        assert_eq!(phone.opened(), if ios { (0, 0) } else { (1, 0) });
        let applied = lab(operation(expected.clone(), false));
        assert_eq!(applied.result(), Some(&expected.applied(IN_USE)));
        assert!(applied.terminal().is_some());
        let evidence = of_request(host, applied.request_id());
        for kind in [EventType::CommandReceived, EventType::CommandValidated] {
            let mut events = evidence.iter().filter(|event| event.event_type() == kind);
            let event = events.next().expect("one command");
            assert_eq!(event.links().instance_id(), Some(&ids[anchor]));
            assert!(events.next().is_none());
        }
        let mut changed = rows;
        for row in &mut changed {
            row.device_key = Some(device_key.clone());
        }
        assert_eq!(read(), changed);
        assert_eq!(host.device_front_for_test(B).expect("front"), None);
        assert_eq!(phone.opened(), if ios { (0, 0) } else { (2, 1) });
        assert_eq!(bench.reader.adopted.lock().expect("adoptions").len(), 1);
        let after = summary(host);
        assert_eq!(after.instance_table, before.instance_table);
        assert_eq!(after.instance_pauses, before.instance_pauses);
        assert_eq!(
            after.scheduler_shared_devices,
            before.scheduler_shared_devices
        );
        assert_eq!(after.worker_names, before.worker_names);
        assert_eq!(after.link_handsets, before.link_handsets);
        assert_eq!(after.state_handsets, before.state_handsets);
        assert_eq!(
            lab(operation(expected, true)).state(),
            RuntimeReceiptState::Denied
        );
        bench.host.close().expect("close the host");
    }
}

/// A takeover's hold and its deadline, on a manual clock that stands at 1 000.
const TAKEOVER: &str = "lab-takeover-3601000";
const TAKEOVER_ENDS: u64 = 3_601_000;

/// The change `bench`'s reader answers for the file whose hash is `sha256`, of C joining or leaving B's
/// phone, is refused while somebody has the phone through B: a contained run, a policy run, a client's
/// lease, and B's takeover while it is realtime; the refusal names B, and the takeover's hold with its
/// deadline. Once the takeover is normal the change is made, and the takeover stands.
fn waits_for_the_phone(bench: &Bench, ids: [InstanceId; 3], sha256: &str) {
    let host = &bench.host;
    let not_quiet = |label: &str| {
        let outcome = refused(
            host,
            sha256,
            InstanceChangeProblem::InstanceNotQuiet,
            C,
            label,
        );
        assert_eq!(named(&outcome, "aliases"), [B], "{label}");
        outcome
    };
    host.hold_contained_run_for_test(ids[1], true)
        .expect("a contained run");
    not_quiet("a contained run");
    host.hold_contained_run_for_test(ids[1], false)
        .expect("no contained run");
    host.hold_policy_run_for_test(ids[1], true)
        .expect("a policy run");
    not_quiet("a policy run");
    host.hold_policy_run_for_test(ids[1], false)
        .expect("no policy run");
    let holder = IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_holder_id()
        .expect("holder");
    let (held, _, _) = ask(host, RuntimeOperation::acquire_lease(B, holder));
    let Some(RuntimeResult::LeaseGranted { token }) = held.result() else {
        panic!("B's lease: {held:?}");
    };
    not_quiet("a lease");
    let (released, _, _) = ask(
        host,
        RuntimeOperation::ReleaseLease {
            token: token.clone(),
        },
    );
    assert_eq!(
        released.state(),
        RuntimeReceiptState::Completed,
        "{released:?}"
    );

    let hold = SchedulingPauseReason::new(TAKEOVER).expect("a takeover's hold");
    let (taken, outcome, _) = ask(
        host,
        RuntimeOperation::PauseScheduling {
            scope: instance_scope(B),
            pause_reason: hold.clone(),
            drain_timeout_ms: 1_000,
            pause_mode: SchedulingPauseMode::QuietOrLift,
            expires_at_unix_ms: Some(TAKEOVER_ENDS),
        },
    );
    assert_eq!(
        taken.state(),
        RuntimeReceiptState::Completed,
        "{taken:?} {outcome:?}"
    );
    host.write_realtime_takeover_for_test(B, &hold, true)
        .expect("the takeover is realtime");
    let realtime = not_quiet("a realtime takeover");
    assert_eq!(outcome_str(&realtime, "hold_reason"), Some(TAKEOVER));
    assert_eq!(
        realtime.value("due_at_unix_ms").and_then(Value::as_u64),
        Some(TAKEOVER_ENDS)
    );
    host.write_realtime_takeover_for_test(B, &hold, false)
        .expect("the takeover is normal");
    applied(host, sha256);
    let after = summary(host);
    assert_eq!(after.instance_pauses[B].0, TAKEOVER, "B's takeover stands");
    assert!(host.fatal_error().expect("runtime health").is_none());
}

// (7) Neither change is made while somebody has the phone through B (`waits_for_the_phone`): C joining B,
// and C, paused, leaving B; nor does C leave while a run of its own is registered, refused with nobody
// else named.
#[test]
fn hot5_h7_no_application_comes_or_goes_while_somebody_has_the_phone() {
    let clock = || Some(Arc::new(ManualRuntimeClock::new(1_000, 0)));
    let root = TempDir::new().expect("tempdir");
    let ids = ordered();
    let states = applications();
    let bench = start_file(&root, ids, &states, &Phone::default(), ONE, clock());
    waits_for_the_phone(&bench, ids, APPLIED);
    bench.host.close().expect("close the host");

    let root = TempDir::new().expect("tempdir");
    let states = applications();
    let bench = start_file(&root, ids, &states, &Phone::default(), TWO, clock());
    pause_released(&bench.host, C, 5451);
    bench
        .reader
        .answer(answer(InstanceChangeKind::Remove, 2, C_LEFT, &root, ids));
    bench
        .host
        .hold_contained_run_for_test(ids[2], true)
        .expect("a run of C's own");
    let own = refused(
        &bench.host,
        LEFT,
        InstanceChangeProblem::InstanceNotQuiet,
        C,
        "a run of its own",
    );
    assert!(named(&own, "aliases").is_empty(), "{own:?}");
    bench
        .host
        .hold_contained_run_for_test(ids[2], false)
        .expect("no run of C's");
    waits_for_the_phone(&bench, ids, LEFT);
    bench.host.close().expect("close the host");
}

// (8) C, an iOS handset bound by its phone's key, is added to A and B, which drive no handset, as an
// emulator is: in, held by its first-start pause, with the two facts a start records of it; no watch is
// opened, no sampler started and neither machine has it. Then it is removed: nothing of it is kept.
#[test]
fn hot5_h8_an_ios_handset_comes_in_with_its_facts_and_no_watch_and_goes() {
    let root = TempDir::new().expect("tempdir");
    let ids = ordered();
    let states = devices();
    let key = format!("sha256:{}", "c5".repeat(32));
    let ios = HandsetEndpoint::Ios(Some(KeyedHandsetBinding::new(
        Sha256Fingerprint::stored(&key).expect("a key of the fingerprint's form"),
        1_700_000_000_517,
        DeviceBoundVia::Cli,
    )));
    let bench = start_with(
        &root,
        ids,
        &states,
        Setup {
            resolved_c: Some(resolved_handset(C, ids[2], ios)),
            ..Setup::default()
        },
    );
    let host = &bench.host;
    let (receipt, outcome, _) = apply(host, APPLIED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_c_added(&receipt, ids);
    let after = summary(host);
    assert_c_in(&after, ids);
    assert!(after.link_handsets.is_empty(), "{after:?}");
    assert!(after.state_handsets.is_empty(), "{after:?}");
    assert!(sampler(host).is_none());
    let facts = instance_facts(host, ids[2]);
    assert_eq!(
        fact(&facts, "device.system"),
        Some(ContractFactValue::String("ios".to_owned()))
    );
    assert_eq!(
        fact(&facts, "device.bound"),
        Some(ContractFactValue::Boolean(true))
    );

    let state_root = root.path().to_path_buf();
    bench.reader.answer(Box::new(move || {
        Ok(AppliedConfiguration {
            candidate: ReassembledCandidate {
                config_sha256: LEFT.to_owned(),
                kind: InstanceChangeKind::Remove,
                instance: Some((C.to_owned(), ids[2])),
                changed_members: Vec::new(),
                manifest: manifest(&ids[..2]),
                discovery_bound: BTreeSet::new(),
                added_binding: None,
            },
            host: file_settings(
                RuntimeHostConfig::new(&state_root, SALT),
                &state_root,
                ids,
                false,
            )
            .with_config_selection(selection(LEFT)),
            added: None,
            application_id: None,
        })
    }));
    applied(host, LEFT);
    assert!(!summary(host).registered.contains_key(C));
    assert_eq!(
        host.instance_leftovers_for_test(ids[2], C)
            .expect("what the stores keep of C"),
        Vec::<&str>::new()
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// The next thread that reaches `point` waits there: what tells that one did, and what lets it go on.
pub(in super::super) fn stop_at(
    host: &RuntimeHost,
    point: MembershipPoint,
) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (reached, there) = mpsc::channel();
    let (go_on, gone_on) = mpsc::channel::<()>();
    host.run_at_membership_point_for_test(
        point,
        Box::new(move || {
            reached.send(()).expect("the point is reached");
            gone_on.recv_timeout(GATE_WAIT).expect("the thread goes on");
        }),
    )
    .expect("arm the point");
    (there, go_on)
}

// (9) B and C on their phone, C paused, the phone hot. A sample read the phone and entered both members'
// thermal hold, and before it writes any of that C leaves. The sample then writes B's facts and hold and
// nothing of C, and ends well. The three decisions of an availability a step may still ask for C, whose
// instance is gone, are none: nothing of C is kept for them and the Runtime goes on.
#[test]
fn hot5_h9_a_sample_in_hand_while_an_application_leaves_writes_nothing_of_it_and_stops_nothing() {
    let root = TempDir::new().expect("tempdir");
    let ids = ordered();
    let states = applications();
    let phone = Phone::default();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let bench = start_file(&root, ids, &states, &phone, TWO, Some(clock));
    let host = &bench.host;
    pause_released(host, C, 5461);
    bench
        .reader
        .answer(answer(InstanceChangeKind::Remove, 2, C_LEFT, &root, ids));
    phone.handset.script(|state| state.thermal_status = 3);
    let (taken, go_on) = stop_at(host, MembershipPoint::SampleTaken);
    let (sampled, at_removal) = thread::scope(|scope| {
        let sampling = scope.spawn(|| host.device_state_sample_for_test());
        taken.recv_timeout(GATE_WAIT).expect("the sample was taken");
        applied(host, LEFT);
        let at_removal = instance_facts(host, ids[2]);
        go_on.send(()).expect("let the sample go on");
        (sampling.join().expect("the sampling thread"), at_removal)
    });
    sampled.expect("the sample ends well");
    assert_eq!(fact(&at_removal, "device.thermal"), None);
    assert_eq!(instance_facts(host, ids[2]), at_removal, "nothing of C");
    assert_eq!(
        fact(&instance_facts(host, ids[1]), "device.thermal"),
        Some(ContractFactValue::String("severe".to_owned()))
    );
    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    let held = phases(&events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                if outcome.is(DeviceStateHostCode::ThermalHold) =>
            {
                outcome_str(&outcome, "device_label").map(str::to_owned)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(held, [handset_label(B)]);

    host.decide_availability_for_test(ids[2])
        .expect("an instance that is gone has no availability to decide");
    assert_eq!(
        host.instance_leftovers_for_test(ids[2], C)
            .expect("what the stores keep of C"),
        Vec::<&str>::new()
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (10) B and C on their phone, both paused, B's ladder claim waiting behind B's pause; C leaves. Right
// after C left the registered set and the table, a pump of C, as the sweep makes one that listed its
// instances before: it grants nothing, B's claim still waiting, and so once the removal ended.
#[test]
fn hot5_h10_a_pump_of_an_application_that_just_left_grants_nothing_of_the_other() {
    let root = TempDir::new().expect("tempdir");
    let ids = ordered();
    let states = applications();
    let bench = start_file(&root, ids, &states, &Phone::default(), TWO, None);
    let host = &bench.host;
    pause_released(host, B, 5471);
    pause_released(host, C, 5472);
    let ladder = host
        .request_host_claim_for_test(B, ClaimKind::Ladder)
        .expect("B's ladder claim");
    assert!(ladder.queued.is_some(), "B's pause holds it: {ladder:?}");
    let waiting = (None, vec![ClaimKind::Ladder]);
    assert_eq!(
        host.instance_claims_for_test(B).expect("B's claims"),
        waiting
    );
    bench
        .reader
        .answer(answer(InstanceChangeKind::Remove, 2, C_LEFT, &root, ids));
    let (left, go_on) = stop_at(host, MembershipPoint::LeftTheTable);
    let (pumped, during) = thread::scope(|scope| {
        let removing = scope.spawn(|| applied(host, LEFT));
        left.recv_timeout(GATE_WAIT).expect("C left the table");
        let pumped = host.pump_for_test(ids[2]);
        let during = host.instance_claims_for_test(B);
        go_on.send(()).expect("let the removal go on");
        removing.join().expect("the removal's thread");
        (pumped, during)
    });
    pumped.expect("a pump of an instance that is gone");
    assert_eq!(during.expect("B's claims"), waiting);
    assert_eq!(
        host.instance_claims_for_test(B).expect("B's claims"),
        waiting
    );
    assert!(summary(host).instance_pauses.contains_key(B));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (11) A's lease is released, and its end asks whether A's session is kept, which resolves every
// registered instance: the set is held there, so C, whose removal is asked meanwhile, is retired from no
// backend table yet. Let go, the release completes, then C's removal does, and nothing stops.
#[test]
fn hot5_h11_no_instance_goes_while_a_leases_end_resolves_the_registered_ones() {
    let root = TempDir::new().expect("tempdir");
    let ids = ordered();
    let states = applications();
    let bench = start_file(&root, ids, &states, &Phone::default(), TWO, None);
    let host = &bench.host;
    pause_released(host, C, 5481);
    bench
        .reader
        .answer(answer(InstanceChangeKind::Remove, 2, C_LEFT, &root, ids));
    let issuer = IdentifierIssuer::new().expect("identifier issuer");
    let connection = ConnectionId::new(5482).expect("connection");
    let acquire = runtime_request(
        &issuer,
        RuntimeOperation::acquire_lease(A, issuer.mint_holder_id().expect("holder")),
    );
    let held = host
        .process_request_for_test(&acquire, connection)
        .expect("A's lease");
    let Some(RuntimeResult::LeaseGranted { token }) = held.result() else {
        panic!("A's lease: {held:?}");
    };
    let release = runtime_request(
        &issuer,
        RuntimeOperation::ReleaseLease {
            token: token.clone(),
        },
    );
    let (asked, go_on) = stop_at(host, MembershipPoint::SessionKeptAsked);
    let (released, set_held, retired) = thread::scope(|scope| {
        let releasing = scope.spawn(|| host.process_request_for_test(&release, connection));
        asked.recv_timeout(GATE_WAIT).expect("the lease's end asks");
        let removing = scope.spawn(|| applied(host, LEFT));
        let set_held = host.registered_set_is_held_for_test();
        let retired = bench.table.registered.lock().expect("the table").clone();
        go_on.send(()).expect("let the lease's end go on");
        removing.join().expect("the removal's thread");
        (
            releasing.join().expect("the releasing thread"),
            set_held,
            retired,
        )
    });
    assert!(set_held.expect("the registered set"), "held while resolved");
    assert!(retired.is_empty(), "C still has its backend: {retired:?}");
    let released = released.expect("the release");
    assert_eq!(
        released.state(),
        RuntimeReceiptState::Completed,
        "{released:?}"
    );
    assert!(!summary(host).registered.contains_key(C));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (12) B on an iOS phone; C joins it, then leaves. In between C is keyed to B's device by the table and by
// the scheduler alike, held by its first-start pause, with the two facts of an iOS handset; no watch, no
// sampler and neither machine has either. Then nothing of C is kept, B is not paused, and a restart of the
// applied file has the same table and the same map.
#[test]
fn hot5_h12_an_application_joins_and_leaves_the_other_of_an_ios_phone() {
    let root = TempDir::new().expect("tempdir");
    let ids = ordered();
    let states = applications();
    let phone = Phone {
        ios: true,
        ..Phone::default()
    };
    let bench = start_file(&root, ids, &states, &phone, ONE, None);
    let host = &bench.host;
    applied(host, APPLIED);
    let joined = summary(host);
    assert_eq!(joined.instance_table[&ids[1]].device_key, ids[1]);
    assert_eq!(joined.instance_table[&ids[2]].device_key, ids[1]);
    assert_eq!(
        joined.scheduler_shared_devices,
        BTreeMap::from([(ids[2], ids[1])])
    );
    assert_eq!(joined.instance_pauses[C].0, INSTANCE_ADDED_PAUSE_REASON);
    assert!(!joined.instance_pauses.contains_key(B), "{joined:?}");
    assert!(joined.link_handsets.is_empty(), "{joined:?}");
    assert!(joined.state_handsets.is_empty(), "{joined:?}");
    let facts = instance_facts(host, ids[2]);
    assert_eq!(
        fact(&facts, "device.system"),
        Some(ContractFactValue::String("ios".to_owned()))
    );
    assert_eq!(
        fact(&facts, "device.bound"),
        Some(ContractFactValue::Boolean(true))
    );

    bench
        .reader
        .answer(answer(InstanceChangeKind::Remove, 2, C_LEFT, &root, ids));
    applied(host, LEFT);
    let left = summary(host);
    assert!(!left.registered.contains_key(C), "{left:?}");
    assert!(left.scheduler_shared_devices.is_empty(), "{left:?}");
    assert!(left.instance_pauses.is_empty(), "{left:?}");
    assert_eq!(
        host.instance_leftovers_for_test(ids[2], C)
            .expect("what the stores keep of C"),
        Vec::<&str>::new()
    );
    assert!(sampler(host).is_none());
    assert_eq!(phone.opened(), (0, 0));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
    let again = restarted_on(&root, ids, &states, &phone, C_LEFT);
    assert_eq!(again.instance_table, left.instance_table);
    assert_eq!(
        again.scheduler_shared_devices,
        left.scheduler_shared_devices
    );
}
