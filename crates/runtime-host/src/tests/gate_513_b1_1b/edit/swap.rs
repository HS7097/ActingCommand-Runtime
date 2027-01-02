// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.201 (Workflow #513, an application between an emulator and a phone;
// contracts/runtime-interface.md, "An emulator and a phone"): A's entry gives up the emulator it names for
// a phone A has to itself, an Android or an iOS one, or that phone for an emulator, on the bench of
// `gate_513_b1_1b::edit` and with the emulators of `renumber`. The reader hands over A's registration as
// the daemon's does (`gate_513_b1_1a` of actingd): a phone's bound by a made-up serial or key, an
// emulator's completed from the discovery the test's table answers. The real registry of the table holds A
// alone, and the fake device resolves A as that registry's registration says. B has no endpoint, or a phone
// of its own. The Runtime's clock stands still but where a test moves it, so no sample, no settle wait and
// no sweep's idle check comes between two steps; the link watches report what a test hands the host.
// Nothing reaches a device or runs a vendor's tool.

use super::super::super::gate_398_rd1b::{bound, handset_registration, resolved_handset};
use super::super::super::gate_398_rd2::instance_facts;
use super::super::super::gate_479_f3a::bound_ios;
use super::super::handset::members::stop_at;
use super::renumber::{
    AFTER, BACKENDS, BEFORE, ByNumber, Emulator, apply_asking_for_the_device, device_of, devices,
    discovered,
};
use super::*;
use crate::codes::{HostCode, IdleWakeCause};
use crate::idle_action::{HandsetRest, IdlePlanner, IdleStep, IdleView, KeptIdle, WakeWork};
use actingcommand_contract::codes::{DeviceSelfCheckFailure, SharedCode};
use actingcommand_contract::{
    DEVICE_MEMBER, DeviceLinkState, DeviceSystem, InstanceDeviceChange, InstanceDeviceKind,
    InstanceDeviceView,
};
use actingcommand_execution_kernel::{
    DeviceLinkWatchEvent, DiscoveredInstanceBinding, ResolvedAdbEndpoint,
};
use actingcommand_runtime_config::{DEVICE_KIND, DEVICE_SYSTEM, IdleAction, IdleConfig, idle};

/// The made-up serials of A's phone and of B's, distinct from the other test modules'.
const SERIAL_A: &str = "TESTSERIAL0530";
const SERIAL_B: &str = "TESTSERIAL0531";
/// The backends A's entry names on an Android phone, the touch backend first.
const PHONE_BACKENDS: [&str; 2] = ["adb_shell_input", "adb"];
const NUMBER: &str = "instance_index";
/// A time no test's clock reaches (2100).
const FAR_UNIX_MS: u64 = 4_102_444_800_000;
/// The settle wait of a link back at `device`.
const SETTLE_MS: u64 = 3_000;

/// What A is on.
#[derive(Clone, Copy, Debug)]
enum On {
    Emulator(Emulator),
    Phone(DeviceSystem),
}

const ANDROID: On = On::Phone(DeviceSystem::Android);
const IOS: On = On::Phone(DeviceSystem::Ios);

/// A's device before the change and after it, each way for each kind of phone.
const EACH_WAY: [[On; 2]; 4] = [
    [On::Emulator(BEFORE), ANDROID],
    [On::Emulator(BEFORE), IOS],
    [ANDROID, On::Emulator(AFTER)],
    [IOS, On::Emulator(AFTER)],
];

impl On {
    /// A's registration there, as the start of a file that has it there registers it.
    fn registration(self, a: InstanceId) -> ExecutionBackendRegistration {
        match self {
            Self::Emulator(emulator) => emulator.of_a(a),
            Self::Phone(DeviceSystem::Android) => handset_registration(A, a, bound(A, SERIAL_A)),
            Self::Phone(DeviceSystem::Ios) => handset_registration(A, a, bound_ios()),
        }
    }

    /// How a registry that holds [`Self::registration`] resolves A.
    fn resolved(self, a: InstanceId) -> ResolvedExecutionInstance {
        ExecutionBackendRegistry::new([self.registration(a)])
            .expect("a registry of A")
            .resolve(A)
            .expect("A is registered")
    }

    fn backends(self) -> [&'static str; 2] {
        match self {
            Self::Emulator(_) => BACKENDS,
            Self::Phone(_) => PHONE_BACKENDS,
        }
    }

    /// A's rows in the manifest of a file that has it there.
    fn rows(self) -> fn(&Path) -> Rows {
        match self {
            Self::Emulator(_) => |_| backend_rows(BACKENDS),
            Self::Phone(DeviceSystem::Android) => |_| phone_rows(DeviceSystem::Android),
            Self::Phone(DeviceSystem::Ios) => |_| phone_rows(DeviceSystem::Ios),
        }
    }

    /// As an answer of `runtime-client` 46 names it.
    fn viewed(self) -> InstanceDeviceView {
        match self {
            Self::Emulator(emulator) => emulator.viewed(),
            Self::Phone(system) => InstanceDeviceView {
                kind: InstanceDeviceKind::Handset,
                system: Some(system),
                instance_index: None,
                instance_name: None,
                running: None,
            },
        }
    }

    /// The phone's device system and the emulator's number, as the real registry holds A there.
    fn held(self) -> (Option<DeviceSystem>, Option<u16>) {
        match self {
            Self::Emulator(emulator) => (None, Some(emulator.index)),
            Self::Phone(system) => (Some(system), None),
        }
    }

    /// The facts that say what A's device is like once A is there and was not prepared yet: a phone's
    /// device system and whether it is bound are recorded of an iOS one alone.
    fn facts(self) -> BTreeMap<String, ContractFactValue> {
        match self {
            Self::Phone(DeviceSystem::Ios) => BTreeMap::from([
                ("device.bound".to_owned(), ContractFactValue::Boolean(true)),
                (
                    "device.system".to_owned(),
                    ContractFactValue::String("ios".to_owned()),
                ),
            ]),
            Self::Emulator(_) | Self::Phone(DeviceSystem::Android) => BTreeMap::new(),
        }
    }
}

/// The rows of an entry of a phone of `system`: an iOS one names no backend.
fn phone_rows(system: DeviceSystem) -> Rows {
    let mut rows = match system {
        DeviceSystem::Android => backend_rows(PHONE_BACKENDS),
        DeviceSystem::Ios => vec![(STUCK_RECOVERY, FactScalar::Boolean(false))],
    };
    rows.extend(
        [(DEVICE_KIND, "handset"), (DEVICE_SYSTEM, system.as_str())]
            .map(|(member, value)| (member, FactScalar::String(value.to_owned()))),
    );
    rows
}

/// The file that moves A's entry so; an iOS phone's application has another name.
fn moved(ends: [On; 2]) -> Edit {
    let ios = ends
        .iter()
        .any(|on| matches!(on, On::Phone(DeviceSystem::Ios)));
    Edit {
        members: if ios {
            &[
                APPLICATION_ID_MEMBER,
                CAPTURE_BACKEND,
                DEVICE_MEMBER,
                NUMBER,
                TOUCH_BACKEND,
            ]
        } else {
            &[DEVICE_MEMBER, NUMBER, TOUCH_BACKEND]
        },
        settings: |config, _| config,
        rows: ends[1].rows(),
        application_id: ios.then_some(NEW_APPLICATION),
    }
}

/// What the daemon's reader hands over of A, as the instance `id`, on `to`: a phone's registration as it is, an
/// emulator's to be completed from a discovery that binds it.
fn registered_on(
    to: On,
    id: InstanceId,
) -> impl Fn(&mut AppliedConfiguration) + Send + Sync + 'static {
    move |applied: &mut AppliedConfiguration| {
        applied.added = Some(match to {
            On::Emulator(emulator) => {
                applied.candidate.discovery_bound = BTreeSet::from([id]);
                AddedInstance::Deferred(Box::new(ByNumber { id, emulator }))
            }
            On::Phone(_) => AddedInstance::Registered(InstanceSpec::real(to.registration(id))),
        });
    }
}

/// One root of the tests, A on the first of `ends` in the file in use and on the second in the changed one.
struct Moving {
    root: TempDir,
    ids: [InstanceId; 3],
    states: [Arc<FakeState>; 3],
    ends: [On; 2],
    /// Whether B is on a phone of its own.
    b_on_a_phone: bool,
    watches: Arc<FakeLinkWatches>,
    handset: Arc<FakeHandset>,
    clock: Arc<ManualRuntimeClock>,
}

impl Moving {
    fn new(ids: [InstanceId; 3], ends: [On; 2], b_on_a_phone: bool) -> Self {
        Self {
            root: TempDir::new().expect("tempdir"),
            ids,
            states: devices(),
            ends,
            b_on_a_phone,
            watches: Arc::default(),
            handset: Arc::default(),
            clock: Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)),
        }
    }

    /// The fake provider that resolves A as `resolved` says, B on its phone or without an endpoint.
    fn provider(&self, resolved: Arc<Mutex<ResolvedExecutionInstance>>) -> FakeProvider {
        let plain = |id: InstanceId| ResolvedExecutionInstance::new(id, "127.0.0.1:16384");
        let b = if self.b_on_a_phone {
            resolved_handset(B, self.ids[1], bound(B, SERIAL_B))
        } else {
            plain(self.ids[1])
        };
        provider(self.ids, &self.states, false)
            .with_resolved_override(resolved)
            .with_resolved_for(B, b)
            .with_resolved_for(C, plain(self.ids[2]))
            .with_link_watch(Arc::clone(&self.watches))
            .with_handset(A, Arc::clone(&self.handset))
    }

    /// A start running the file in use, its settings changed by `settings`.
    fn start(&self, settings: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig) -> EditBench {
        let (from, a) = (self.ends[0], self.ids[0]);
        register_backends(&self.states[0], from.backends());
        let resolved = Arc::new(Mutex::new(from.resolved(a)));
        let provider = self.provider(Arc::clone(&resolved));
        let clock: Arc<ManualRuntimeClock> = Arc::clone(&self.clock);
        let rows = from.rows()(self.root.path());
        let in_use = file_settings(config(&self.root), self.root.path(), self.ids, false)
            .with_config_manifest(manifest_with(self.ids, rows))
            .with_runtime_clock(clock);
        start_with_table(
            Applications::holding(Arc::new(provider), from.registration(a), Some(resolved)),
            settings(in_use),
        )
    }

    /// A start running the file changed as `edit` says, as a restart after the apply.
    fn restart(&self, edit: &Edit) -> RuntimeHost {
        let to = self.ends[1];
        register_backends(&self.states[0], to.backends());
        let resolved = Arc::new(Mutex::new(to.resolved(self.ids[0])));
        let clock: Arc<ManualRuntimeClock> = Arc::clone(&self.clock);
        RuntimeHost::start(
            changed_file(config(&self.root), self.root.path(), self.ids, edit)
                .with_runtime_clock(clock),
            Arc::new(self.provider(resolved)),
        )
        .expect("the restart of the changed file")
    }

    /// The reader answers with the file `edit`, what it hands over of it completed by `complete`: nothing of
    /// A is registered or bound by discovery otherwise.
    fn answer_with(
        &self,
        bench: &EditBench,
        edit: &Edit,
        complete: impl Fn(&mut AppliedConfiguration) + Send + Sync + 'static,
    ) {
        let file = ChangedFile::of(&self.root, self.ids, edit);
        bench.reader.answer_with(Box::new(move || {
            let mut applied = file.read();
            complete(&mut applied);
            applied
        }));
    }

    /// The reader answers with the file `edit`, whose entry of A is on the second of `ends`, an emulator
    /// the vendor's tool reports or a phone the private binding file binds.
    fn answer(&self, bench: &EditBench, edit: &Edit) {
        let to = self.ends[1];
        if let On::Emulator(emulator) = to {
            *bench.table.report.lock().expect("the discovery") = Some(discovered(&[emulator]));
        }
        self.answer_with(bench, edit, registered_on(to, self.ids[0]));
    }

    /// The Android handsets of a file that has A on `on`, which the link watch and the device state have.
    fn watched(&self, on: On) -> BTreeSet<String> {
        let a = matches!(on, On::Phone(DeviceSystem::Android)).then_some(A);
        let b = self.b_on_a_phone.then_some(B);
        a.into_iter().chain(b).map(str::to_owned).collect()
    }

    /// The running watch lists every Android handset at `device`, A among them on `on`, as a fact of each
    /// says then.
    fn links_up(&self, host: &RuntimeHost, on: On) {
        let watched = self.watched(on);
        if watched.is_empty() {
            return;
        }
        host.device_link_event_for_test(DeviceLinkWatchEvent::Links(
            watched
                .into_iter()
                .map(|alias| (alias, DeviceLinkState::Device))
                .collect(),
        ))
        .expect("the host applies the list");
    }

    /// How many watches were opened and stopped.
    fn opened(&self) -> (usize, usize) {
        (self.watches.opened(), self.watches.stopped())
    }
}

/// What the real registry of `bench` holds A on, as [`On::held`] says it.
fn registry_holds(bench: &EditBench) -> (Option<DeviceSystem>, Option<u16>) {
    let resolved = bench.table.registry.resolve(A).expect("A is registered");
    let endpoint = resolved.adb_endpoint().expect("A's endpoint");
    (
        endpoint
            .bound()
            .and_then(ResolvedAdbEndpoint::handset)
            .map(HandsetEndpoint::system),
        endpoint
            .discovered_binding()
            .map(DiscoveredInstanceBinding::instance_index),
    )
}

/// What a host holds of A's device and of everything else a change and a restart are compared by: the
/// summary, and every fact of A that says what its device is like.
type Holds = (InstanceStateSummary, BTreeMap<String, ContractFactValue>);

fn holds(host: &RuntimeHost, a: InstanceId) -> Holds {
    let of_the_device = |key: &str| {
        ["device.", "backend.", "application."]
            .iter()
            .any(|family| key.starts_with(family))
    };
    let facts = instance_facts(host, a)
        .into_iter()
        .filter(|record| of_the_device(&record.key))
        .map(|record| (record.key, record.value))
        .collect();
    (compared(summary(host)), facts)
}

/// `moving`'s A, paused by a person first, moved by the changed file, stopped after the step `stop` when
/// given; then a start of the same root with that file. What the apply left (none when it was stopped) and
/// what the start holds.
fn swapped_then_restarted(moving: &Moving, stop: Option<ApplyStep>) -> (Option<Holds>, Holds) {
    let [from, to] = moving.ends;
    let (ids, states) = (moving.ids, &moving.states);
    let label = format!("{from:?} to {to:?}, {stop:?}");
    let bench = moving.start(|settings| settings);
    let host = &bench.host;
    pause_released(host, A, 5800);
    moving.links_up(host, from);
    let opened = sessions(states);
    let edit = moved(moving.ends);
    moving.answer(&bench, &edit);
    let applied = if stop.is_some() {
        host.stop_apply_after_for_test(stop).expect("arm the stop");
        let (receipt, _) = apply_asking_for_the_device(host);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Failed,
            "{label}: {receipt:?}"
        );
        assert!(host.fatal_error().expect("runtime health").is_some());
        assert!(bench.host.close().is_err(), "{label}: the Runtime halted");
        None
    } else {
        let bound = bound_records(host, A).len();
        let (receipt, outcome) = apply_asking_for_the_device(host);
        assert!(outcome.is_none(), "{label}: {outcome:?}");
        assert_changed(&receipt, ids, &edit, false);
        assert_eq!(
            device_of(&receipt),
            Some(InstanceDeviceChange {
                from: from.viewed(),
                to: to.viewed(),
                same_name: false,
            }),
            "{label}"
        );
        assert_eq!(bench.reader.adopted(), [CHANGED], "{label}");
        assert_eq!(registry_holds(&bench), to.held(), "{label}");
        let records = bound_records(host, A);
        assert_eq!(records.len(), bound + 1, "{label}");
        assert_eq!(
            records.last().expect("A's binding").1,
            to.held().1,
            "{label}"
        );
        let now = sessions(states);
        let [inputs, captures, _] = opened[0];
        assert_eq!(
            now[0],
            [inputs, captures, captures],
            "{label}: A's session is closed and nothing is opened"
        );
        assert_eq!(now[1..], opened[1..], "{label}: no other session moved");
        let applied = holds(host, ids[0]);
        assert_eq!(applied.0.instance_pauses.len(), 1, "{label}: A's alone");
        assert_eq!(applied.0.global_pause, None, "{label}");
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
        Some(applied)
    };
    let restarted = moving.restart(&edit);
    let again = holds(&restarted, ids[0]);
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");
    (applied, again)
}

// (1) A moved from an emulator to an Android phone and to an iOS one, from a stopped emulator, and from
// each phone to an emulator, running and stopped: the apply completes, A's session closed and nothing
// opened, one more `runtime.instance_bound` of A, the answer naming the device it was on and the one it is
// on, the registry and the host holding A there, both machines of the handsets having A exactly while it is
// on an Android phone, and nothing said of the device before: no self-check, no link, no device system of a
// phone given up, which an overview would still show. A start of the same root with that file holds what the
// apply left, those facts among it. Goes red when either way leaves A on the device it was on, in a machine
// of a phone it is not on or out of the one it is, and when anything a start holds differs.
#[test]
fn swap_h1_a_restart_after_a_swap_holds_what_the_apply_left_each_way() {
    let stopped = [
        [On::Emulator(BEFORE.stopped()), ANDROID],
        [ANDROID, On::Emulator(AFTER.stopped())],
    ];
    for ends in EACH_WAY.into_iter().chain(stopped) {
        let moving = Moving::new([instance_id(), instance_id(), instance_id()], ends, false);
        let (applied, restarted) = swapped_then_restarted(&moving, None);
        let applied = applied.expect("what the completed apply left");
        let to = ends[1];
        let (state, facts) = &applied;
        assert_eq!(state.link_handsets, moving.watched(to), "{ends:?}");
        assert_eq!(state.state_handsets, moving.watched(to), "{ends:?}");
        let emulators = match to {
            On::Emulator(emulator) => BTreeMap::from([(
                A.to_owned(),
                (
                    emulator.index,
                    emulator.name.to_owned(),
                    emulator.running.then(|| emulator.port()),
                ),
            )]),
            On::Phone(_) => BTreeMap::new(),
        };
        assert_eq!(state.emulators, emulators, "{ends:?}");
        assert_eq!(*facts, to.facts(), "{ends:?}");
        assert_eq!(restarted, applied, "{ends:?}");
    }
}

// (2) As (1), the apply stopped after each of its steps, from its first record to the phone's joining of the
// link watch or the watch's end: the Runtime halts, and a start of the same root with the changed file holds
// what a start after the completed apply holds. Goes red when a step leaves something the next start does
// not read from the file, a fact of the device before among it.
#[test]
fn swap_h2_a_swap_stopped_after_any_step_restarts_to_the_completed_swaps_state() {
    for ends in EACH_WAY {
        let ids = [instance_id(), instance_id(), instance_id()];
        let whole = Moving::new(ids, ends, false);
        let reference = swapped_then_restarted(&whole, None).1;
        for step in [
            ApplyStep::Bound,
            ApplyStep::Configured,
            ApplyStep::InEffect,
            ApplyStep::Adopted,
            ApplyStep::Joined,
        ] {
            let moving = Moving::new(ids, ends, false);
            let (_, restarted) = swapped_then_restarted(&moving, Some(step));
            assert_eq!(restarted, reference, "{ends:?}, {step:?}");
        }
    }
}

// (3) The link watch while A comes to an Android phone or leaves it, B on none or on a phone of its own, its
// link up: the first phone opens the watch, one beside B's has the running one replaced by one that lists
// both, A gone from beside B leaves the running one as it is, and the last phone gone ends it; an iOS phone
// moves none. B is never paused, its facts, its link's among them, and its session are as they were. Goes
// red when a phone is not watched, when a watch runs for no phone, and when B's link is taken down with A's.
#[test]
fn swap_h3_the_watch_follows_the_phones_and_no_other_phones_link_moves() {
    let (to_android, from_android) = (EACH_WAY[0], EACH_WAY[2]);
    let (to_ios, from_ios) = (EACH_WAY[1], EACH_WAY[3]);
    for (ends, b_on_a_phone, before, after) in [
        (to_android, false, (0, 0), (1, 0)),
        (to_android, true, (1, 0), (2, 1)),
        (from_android, false, (1, 0), (1, 1)),
        (from_android, true, (1, 0), (1, 0)),
        (to_ios, true, (1, 0), (1, 0)),
        (from_ios, true, (1, 0), (1, 0)),
    ] {
        let label = format!("{ends:?}, B on a phone: {b_on_a_phone}");
        let ids = [instance_id(), instance_id(), instance_id()];
        let moving = Moving::new(ids, ends, b_on_a_phone);
        let bench = moving.start(|settings| settings);
        let host = &bench.host;
        pause_released(host, A, 5810);
        moving.links_up(host, ends[0]);
        assert_eq!(moving.opened(), before, "{label}");
        let of_b = || (instance_facts(host, ids[1]), sessions(&moving.states)[1]);
        let b_before = of_b();
        assert_eq!(
            b_before.0.iter().any(|record| record.key == "device.link"),
            b_on_a_phone,
            "{label}: {b_before:?}"
        );

        let edit = moved(ends);
        moving.answer(&bench, &edit);
        let (receipt, outcome, _) = apply(host, CHANGED, None);
        assert!(outcome.is_none(), "{label}: {outcome:?}");
        assert_changed(&receipt, ids, &edit, false);
        assert_eq!(moving.opened(), after, "{label}");
        let state = summary(host);
        assert_eq!(state.link_handsets, moving.watched(ends[1]), "{label}");
        assert_eq!(state.state_handsets, moving.watched(ends[1]), "{label}");
        assert!(!state.instance_pauses.contains_key(B), "{label}");
        assert_eq!(of_b(), b_before, "{label}");
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }

    // A sample still writing its facts and a reconnect about to use its old transport each
    // refuse a swap. An old list that has not started either step cannot follow A to a new
    // registration, even when A has already gone back to a phone under the same alias.
    swap_during_phone_work();
}

fn swap_during_phone_work() {
    fn kick_once(mut rows: Rows) -> Rows {
        rows.push((
            actingcommand_runtime_config::device_link::OFFLINE_ACTION,
            FactScalar::String("kick_once".to_owned()),
        ));
        rows
    }

    let mut ids = [instance_id(), instance_id(), instance_id()];
    ids.sort_unstable(); // A's sample is first. B keeps the watch open when A leaves.
    let moving = Moving::new(ids, EACH_WAY[2], true);
    let phone = Edit {
        rows: |_| kick_once(phone_rows(DeviceSystem::Android)),
        ..moved([moving.ends[1], ANDROID])
    };
    let emulator = Edit {
        rows: |_| kick_once(backend_rows(BACKENDS)),
        ..moved(moving.ends)
    };
    let bench = moving.start(|settings| {
        settings.with_config_manifest(manifest_with(ids, (phone.rows)(moving.root.path())))
    });
    let host = &bench.host;
    pause_released(host, A, 5811);
    moving.links_up(host, ANDROID);
    moving.answer(&bench, &emulator);
    let offline = || {
        host.device_link_event_for_test(DeviceLinkWatchEvent::Links(BTreeMap::from([(
            A.to_owned(),
            DeviceLinkState::Offline,
        )])))
    };
    for point in [MembershipPoint::SampleTaken, MembershipPoint::Reconnecting] {
        let (reached, go) = stop_at(host, point);
        thread::scope(|scope| {
            let worker = scope.spawn(|| {
                if point == MembershipPoint::SampleTaken {
                    host.device_state_sample_for_test()
                } else {
                    offline()
                }
            });
            reached
                .recv_timeout(GATE_WAIT)
                .expect("phone work in flight");
            assert_answer_refused(
                &bench,
                InstanceChangeProblem::InstanceNotQuiet,
                "the phone is busy",
            );
            assert_eq!(registry_holds(&bench), ANDROID.held());
            go.send(()).expect("let the phone finish");
            worker
                .join()
                .expect("the phone thread")
                .expect("phone work finishes");
        });
    }
    assert_eq!(
        moving.watches.reconnects(),
        [A],
        "the refusal kept the kick"
    );
    moving.links_up(host, ANDROID);

    let (sampled, read) = stop_at(host, MembershipPoint::SampleListed);
    let (listed, act) = stop_at(host, MembershipPoint::LinksListed);
    thread::scope(|scope| {
        let sample = scope.spawn(|| host.device_state_sample_for_test());
        let watch = scope.spawn(offline);
        sampled.recv_timeout(GATE_WAIT).expect("sample listed");
        listed
            .recv_timeout(GATE_WAIT)
            .expect("offline actions listed");
        let swap = |edit: &Edit| {
            let (receipt, outcome, _) = apply(host, CHANGED, None);
            assert!(outcome.is_none(), "{outcome:?}");
            assert_changed(&receipt, ids, edit, false);
        };
        swap(&emulator);
        assert_eq!(registry_holds(&bench), moving.ends[1].held());
        moving.answer_with(&bench, &phone, registered_on(ANDROID, ids[0]));
        swap(&phone);
        moving.links_up(host, ANDROID);
        let before = (moving.handset.commands(), instance_facts(host, ids[0]));
        read.send(()).expect("let the old sample continue");
        act.send(()).expect("let the old list continue");
        sample.join().expect("sampler").expect("stale sample ends");
        watch.join().expect("reader").expect("stale list ends");
        assert_eq!(
            (moving.handset.commands(), instance_facts(host, ids[0])),
            before
        );
        assert_eq!(moving.watches.reconnects(), [A], "no old kick");
    });
    let reads = moving.handset.commands().len();
    host.device_state_sample_for_test().expect("new sample");
    assert!(moving.handset.commands().len() > reads);
    offline().expect("new offline episode");
    assert_eq!(moving.watches.reconnects(), [A, A], "the new kick alone");
    bench.host.close().expect("close the host");
}

// (4) Each refusal of the change, both ways, leaves its request's records alone, the summary and the facts as
// they were, the file not adopted, A's registration, its session, its binding record and the link watch as
// they were: A unpaused, which a dry run does not ask, and a policy run (`instance_not_quiet`); a phone the
// private binding file binds to nothing (`unsupported_change`, in the apply alone); and a file whose entry of
// A is the last or the first bound by discovery, so that a subsystem changes (`subsystems_changed`). A phone's
// entry given another phone's device, and an A in a device group, are `unsupported_change` naming `device` in
// a dry run and in an apply alike. An apply also names the fence that holds A, or the hold and deadline
// of a takeover in either mode. Goes red when a refusal comes after the phone was let go.
#[test]
fn swap_h4_every_refusal_leaves_the_device_before_and_its_watch() {
    let not_quiet = InstanceChangeProblem::InstanceNotQuiet;
    for ends in [EACH_WAY[0], EACH_WAY[2]] {
        let ids = [instance_id(), instance_id(), instance_id()];
        let moving = Moving::new(ids, ends, false);
        let bench = moving.start(|settings| settings);
        let host = &bench.host;
        moving.links_up(host, ends[0]);
        let refused = |expected: InstanceChangeProblem, label: &str| {
            let before = (sessions(&moving.states), moving.opened());
            let outcome = assert_answer_refused(&bench, expected, label);
            assert_eq!(registry_holds(&bench), ends[0].held(), "{ends:?}, {label}");
            assert_eq!(bound_records(host, A).len(), 1, "{ends:?}, {label}");
            assert_eq!(
                (sessions(&moving.states), moving.opened()),
                before,
                "{ends:?}, {label}"
            );
            outcome
        };
        let edit = moved(ends);
        moving.answer(&bench, &edit);
        let (checked, outcome, _) = dry_run(host);
        assert!(outcome.is_none(), "{ends:?}: {outcome:?}");
        assert_changed(&checked, ids, &edit, true);
        refused(not_quiet, "A unpaused");

        pause_released(host, A, 5820);
        host.hold_policy_run_for_test(ids[0], true)
            .expect("a policy run");
        refused(not_quiet, "a policy run");
        host.hold_policy_run_for_test(ids[0], false)
            .expect("no policy run");
        if matches!(ends[1], On::Phone(_)) {
            let a = ids[0];
            moving.answer_with(&bench, &edit, move |applied| {
                let unbound = handset_registration(A, a, HandsetEndpoint::Unbound);
                applied.added = Some(AddedInstance::Registered(InstanceSpec::real(unbound)));
            });
            let (checked, outcome, _) = dry_run(host);
            assert!(outcome.is_none(), "{ends:?}: {outcome:?}");
            assert_changed(&checked, ids, &edit, true);
            refused(
                InstanceChangeProblem::UnsupportedChange,
                "a phone bound to nothing",
            );
            moving.answer_with(&bench, &edit, registered_on(IOS, a));
            refused(
                InstanceChangeProblem::UnsupportedChange,
                "a registration for the other phone system",
            );
        }

        // As the daemon's manifest says it when no other entry is bound by discovery.
        let registers = registered_on(ends[1], ids[0]);
        moving.answer_with(&bench, &edit, move |applied| {
            registers(applied);
            applied.candidate.manifest.subsystems.push(ConfigSubsystem {
                name: "mumu_discovery".to_owned(),
                enabled: true,
                outcome: Outcome::relayed("config_subsystem_configured"),
            });
        });
        let before = (summary(host), sessions(&moving.states), moving.opened());
        for (receipt, outcome, _) in [dry_run(host), apply(host, CHANGED, None)] {
            assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
            let outcome = outcome.expect("the refusal's outcome");
            assert_eq!(named(&outcome, "keys"), ["mumu_discovery"], "{outcome:?}");
            assert_eq!(
                problem(Some(outcome)),
                InstanceChangeProblem::SubsystemsChanged.as_str()
            );
        }
        let after = (summary(host), sessions(&moving.states), moving.opened());
        assert_eq!(after, before, "{ends:?}, a subsystem changed");
        assert_eq!(registry_holds(&bench), ends[0].held(), "{ends:?}");
        moving.answer(&bench, &edit);
        host.fence_instance_awaiting_person_for_test(
            A,
            SharedCode::CaptureBackendOperationFailed.code(),
        )
        .expect("A is fenced");
        let fenced = refused(not_quiet, "a fence other backends do not remedy");
        assert!(
            fenced
                .causes()
                .iter()
                .any(|cause| cause.outcome().code().as_str() == "instance_resources_fenced")
        );
        assert!(status_fence(host, A).is_some());
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }

    for ends in [EACH_WAY[0], EACH_WAY[2]] {
        let mut moving = Moving::new([instance_id(), instance_id(), instance_id()], ends, false);
        moving.clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
        let bench = moving.start(|settings| settings);
        let host = &bench.host;
        let hold = SchedulingPauseReason::new(TAKEOVER).expect("a takeover's hold");
        let (held, outcome, _) = ask(
            host,
            RuntimeOperation::PauseScheduling {
                scope: instance_scope(A),
                pause_reason: hold.clone(),
                drain_timeout_ms: 1_000,
                pause_mode: SchedulingPauseMode::QuietOrLift,
                expires_at_unix_ms: Some(TAKEOVER_ENDS),
            },
        );
        assert_eq!(
            held.state(),
            RuntimeReceiptState::Completed,
            "{held:?} {outcome:?}"
        );
        for realtime in [true, false] {
            host.write_realtime_takeover_for_test(A, &hold, realtime)
                .expect("the takeover's mode");
            let mut edit = moved(ends);
            if realtime {
                // Even a member protected by the realtime package must name the deadline.
                edit.members = &[DEVICE_MEMBER, "execution", NUMBER, TOUCH_BACKEND];
            }
            moving.answer(&bench, &edit);
            let refusal = assert_answer_refused(&bench, not_quiet, "a takeover");
            assert_eq!(
                refusal.value("hold_reason").and_then(Value::as_str),
                Some(TAKEOVER)
            );
            assert_eq!(
                refusal.value("due_at_unix_ms").and_then(Value::as_u64),
                Some(TAKEOVER_ENDS)
            );
            assert_eq!(registry_holds(&bench), ends[0].held());
        }
        bench.host.close().expect("close the host");
    }

    let device = [format!("instances[{A}].{DEVICE_MEMBER}")];
    let ids = [instance_id(), instance_id(), instance_id()];
    let another_phone = Moving::new(ids, [ANDROID, IOS], false);
    let bench = another_phone.start(|settings| settings);
    pause_released(&bench.host, A, 5822);
    let edit = Edit {
        members: &[DEVICE_MEMBER],
        application_id: None,
        ..moved(another_phone.ends)
    };
    another_phone.answer_with(&bench, &edit, |_| {});
    assert_answer_takes_the_restart(&bench, &device);
    assert_eq!(registry_holds(&bench), ANDROID.held());
    bench.host.close().expect("close the host");

    let in_a_group = Moving::new(ids, EACH_WAY[2], false);
    let bench = in_a_group.start(|settings| {
        settings.with_device_group_names(BTreeMap::from([(A.to_owned(), "swap.phone".to_owned())]))
    });
    pause_released(&bench.host, A, 5823);
    in_a_group.answer(&bench, &moved(in_a_group.ends));
    assert_answer_takes_the_restart(&bench, &device);
    assert_eq!(registry_holds(&bench), ANDROID.held());
    bench.host.close().expect("close the host");
}

// (5) A's session on its phone does not close confirmed: the change to an emulator is refused
// `instance_not_quiet` with that failure its cause, no `runtime.instance_bound` and no fact of the file
// recorded, and A is still on its phone, which both machines have and the running watch lists, its link's
// fact kept; A is fenced and the Runtime runs on. Goes red when an application is given an emulator while
// what drives its phone may still run, and when the refusal leaves the phone unwatched.
#[test]
fn swap_h5_a_close_that_stays_unconfirmed_keeps_the_phone_and_its_watch() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let moving = Moving::new(ids, EACH_WAY[2], false);
    let bench = moving.start(|settings| settings);
    let host = &bench.host;
    observed_while_paused(host, &moving.states[0], 5830);
    moving.links_up(host, ANDROID);
    let [_, captures, closed] = sessions(&moving.states)[0];
    assert_eq!(captures, closed + 1, "a session of A is open");
    let unconfirmed = || {
        DeviceError::fatal("synthetic close left its child unconfirmed").with_resource_summary(
            actingcommand_device::DeviceResourceQuiescence::Unconfirmed,
            1,
        )
    };
    *moving.states[0]
        .capture_close_error
        .lock()
        .expect("capture close error") = Some(unconfirmed());
    *moving.states[0].close_error.lock().expect("close error") = Some(unconfirmed());
    let before = summary(host);
    let link = || {
        instance_facts(host, ids[0])
            .into_iter()
            .find(|record| record.key == "device.link")
            .map(|record| record.value)
    };
    let was_linked = link();
    assert!(was_linked.is_some());

    moving.answer(&bench, &moved(moving.ends));
    let (receipt, outcome, _) = apply(host, CHANGED, None);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    let outcome = outcome.expect("the refusal's outcome");
    assert!(
        !outcome.causes().is_empty(),
        "the close's failure: {outcome:?}"
    );
    assert_eq!(
        problem(Some(outcome)),
        InstanceChangeProblem::InstanceNotQuiet.as_str()
    );
    let after = summary(host);
    assert_eq!(after.registered, before.registered);
    assert_eq!(after.config_facts, before.config_facts);
    assert_eq!(after.link_handsets, moving.watched(ANDROID));
    assert_eq!(after.state_handsets, moving.watched(ANDROID));
    assert_eq!(moving.opened(), (1, 0));
    assert_eq!(link(), was_linked);
    assert_eq!(registry_holds(&bench), ANDROID.held());
    assert_eq!(bound_records(host, A).len(), 1);
    assert!(bench.reader.adopted().is_empty());
    assert!(status_fence(host, A).is_some(), "A is fenced");
    assert!(host.fatal_error().expect("runtime health").is_none());
}

// (6) Two captures of A failed on its emulator, a task of A waits until a time and is set aside for its runs
// that kept failing there, and A is fenced for an input that did not open; so waits a task of B. A moved to
// an Android phone: nothing of it is held against A any more, as after a restart, the fence gone with the
// emulator and not left to a person, and B's task waits as before. A's resume opens the phone, passes, and
// nothing was opened before it. Goes red when what an emulator did to an application follows it to its phone,
// and when the change itself opens the phone.
#[test]
fn swap_h6_nothing_the_emulator_did_to_an_application_follows_it_to_its_phone() {
    const TASK: &str = "neutral.task";
    let ids = [instance_id(), instance_id(), instance_id()];
    let moving = Moving::new(ids, EACH_WAY[0], false);
    let bench = moving.start(|settings| settings);
    let host = &bench.host;
    for _ in 0..2 {
        observation_fails(host, &moving.states[0]);
    }
    assert_eq!(counted(host), (2, 0), "the failures on the emulator");
    for alias in [A, B] {
        let until = FAR_UNIX_MS;
        host.seed_failure_pair_for_test(alias, TASK, (3, POLICY_NOW_UNIX_MS, until, until, true))
            .expect("its runs that failed");
        host.seed_entry_pair_for_test(alias, TASK, (2, POLICY_NOW_UNIX_MS, until, true))
            .expect("its runs that failed at the entry");
    }
    let held = |alias: &str| {
        [
            host.failure_pair_for_test(alias, TASK)
                .expect("the failures of its runs"),
            host.entry_pair_for_test(alias, TASK)
                .expect("the failures at its entry"),
        ]
    };
    let waits = held(B);
    assert!(waits.iter().all(Option::is_some), "{waits:?}");
    assert_eq!(held(A), waits);
    pause_released(host, A, 5840);
    host.fence_instance_awaiting_person_for_test(
        A,
        DeviceSelfCheckFailure::InputBackendOpenFailed.code(),
    )
    .expect("A is fenced");

    let edit = moved(moving.ends);
    moving.answer(&bench, &edit);
    let (receipt, outcome, _) = apply(host, CHANGED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_changed(&receipt, ids, &edit, false);
    assert_eq!(counted(host), (0, 0));
    assert_eq!([held(A), held(B)], [[None, None], waits]);
    assert!(status_fence(host, A).is_none(), "no fence of the phone");
    let kept = host
        .instance_leftovers_for_test(ids[0], A)
        .expect("what the stores keep");
    assert!(!kept.contains(&"resource_fences"), "{kept:?}");

    // The new phone's link comes up under the pause, which leaves it alone.
    let opened = sessions(&moving.states)[0];
    moving.links_up(host, ANDROID);
    moving.clock.advance(SETTLE_MS);
    host.device_link_tick_for_test().expect("the watch's tick");
    assert_eq!(sessions(&moving.states)[0], opened, "nothing is opened yet");
    let check = resumed_check(host, 5841);
    assert!(check.failure_code.is_none(), "{check:?}");
    assert!(
        sessions(&moving.states)[0][1] > opened[1],
        "opened by the resume"
    );
    assert_eq!(registry_holds(&bench), ANDROID.held());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (7) No apply: the file is changed while no Runtime runs, as the restart path of the Lab changes it. A start
// that finds A on another kind of device than the facts of the last start say, from an emulator to a phone,
// back, and from an Android phone to an iOS one, holds nothing of the device before; one that finds A where
// it was keeps what is known of it. Goes red when an application moved over a restart is still shown as a
// phone's, and when every start forgets what it knows of every device.
#[test]
fn swap_h7_a_start_drops_the_facts_of_a_device_the_file_took_away_and_no_others() {
    let same = [On::Emulator(BEFORE), On::Emulator(BEFORE)];
    for ends in EACH_WAY.into_iter().chain([[ANDROID, IOS], same]) {
        let ids = [instance_id(), instance_id(), instance_id()];
        let moving = Moving::new(ids, ends, false);
        let bench = moving.start(|settings| settings);
        let host = &bench.host;
        pause_released(host, A, 5850);
        moving.links_up(host, ends[0]);
        let (_, before) = holds(host, ids[0]);
        assert!(!before.is_empty(), "{ends:?}: something is known of it");
        bench.host.close().expect("close the host");

        let restarted = moving.restart(&moved(ends));
        let (_, after) = holds(&restarted, ids[0]);
        let expected = match ends {
            [On::Emulator(_), On::Emulator(_)] => before,
            [_, to] => to.facts(),
        };
        assert_eq!(after, expected, "{ends:?}");
        assert!(restarted.fatal_error().expect("runtime health").is_none());
        restarted.close().expect("close the restarted host");
    }
}

/// A's idle action does nothing. This manifest has no section-level idle timings to inherit.
fn with_idle(mut rows: Rows) -> Rows {
    use FactScalar::DurationMs;
    rows.extend([
        (idle::ACTION, FactScalar::String("none".to_owned())),
        (idle::MIN_GAP_MS, DurationMs(1_800_000)),
        (idle::CLOSE_APP_WAKE_LEAD_MS, DurationMs(300_000)),
        (idle::STOP_EMULATOR_WAKE_LEAD_MS, DurationMs(300_000)),
        (idle::RETURN_HOME_MIN_GAP_MS, DurationMs(600_000)),
        (idle::STOP_EMULATOR_MIN_GAP_MS, DurationMs(7_200_000)),
    ]);
    rows
}

/// How many records of `code` the Runtime's own steps of a device and its idle check left.
fn said(host: &RuntimeHost, code: HostCode) -> usize {
    phases(&all_events(host))
        .into_iter()
        .filter(|(_, phase)| {
            matches!(phase, RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                if outcome.is(code))
        })
        .count()
}

// (8) A's emulator was stopped by the idle action, its wake owed, and A is paused: on the emulator the wake
// waits, since it starts the emulator, which is said once. A moved to an Android phone still sleeps, as a
// restart would find it, and the next idle check wakes it: its startup package alone waits behind A's pause,
// and no emulator is started, asked for or said to be skipped; a start of the changed file does the same.
// Goes red when the wake of an application on a phone goes to an emulator, when it brings nothing back, and
// when the swap forgets that A sleeps.
#[test]
fn swap_h8_an_application_asleep_with_its_emulator_stopped_wakes_on_its_phone_without_one() {
    let edit = Edit {
        settings: with_startup_of_before,
        rows: |_| with_idle(phone_rows(DeviceSystem::Android)),
        ..moved(EACH_WAY[0])
    };
    for restarted in [false, true] {
        let ids = [instance_id(), instance_id(), instance_id()];
        let ends = [On::Emulator(BEFORE.stopped()), ANDROID];
        let moving = Moving::new(ids, ends, false);
        let root = moving.root.path().to_path_buf();
        let bench = moving.start(|settings| {
            with_startup_of_before(settings, &root)
                .with_config_manifest(manifest_with(ids, with_idle(backend_rows(BACKENDS))))
        });
        let host = &bench.host;
        host.spend_idle_sweep_for_test()
            .expect("no sweep checks from now on");
        pause_released(host, A, 5860);
        host.asleep_by_idle_for_test(A, IdleAction::StopEmulator, FAR_UNIX_MS)
            .expect("A sleeps, its emulator stopped");
        let check = |host: &RuntimeHost| {
            host.check_idle_instances_for_test(&BTreeMap::new())
                .expect("an idle check");
        };
        check(host);
        let asleep = BTreeSet::from([A.to_owned()]);
        assert_eq!(claims_of_a(host), (None, Vec::new()));
        assert_eq!(summary(host).idle_emulators_held_stopped, asleep);
        assert_eq!(said(host, HostCode::EmulatorAutostartSkipped), 1);

        moving.answer(&bench, &edit);
        let (receipt, outcome, _) = apply(host, CHANGED, None);
        assert!(outcome.is_none(), "{outcome:?}");
        assert_changed(&receipt, ids, &edit, false);
        assert_eq!(claims_of_a(host), (None, Vec::new()));
        assert_eq!(summary(host).idle_emulators_held_stopped, asleep);

        let wakes = |host: &RuntimeHost| {
            check(host);
            assert_eq!(
                claims_of_a(host),
                (None, vec![ClaimKind::StartupPackage]),
                "restarted {restarted}"
            );
            assert_eq!(said(host, HostCode::EmulatorAutostartQueued), 0);
            assert_eq!(said(host, HostCode::EmulatorAutostartSkipped), 1);
            assert!(host.fatal_error().expect("runtime health").is_none());
        };
        if restarted {
            bench.host.close().expect("close the host");
            let again = moving.restart(&edit);
            wakes(&again);
            again.close().expect("close the restarted host");
        } else {
            wakes(host);
            assert!(
                bench
                    .table
                    .asked
                    .controls
                    .lock()
                    .expect("the controls")
                    .is_empty(),
                "the vendor's tool is asked nothing"
            );
            bench.host.close().expect("close the host");
        }
    }
}

// (9) Since 0.12.205, each way for an Android phone. A client asks A's lease while A's session closes for the
// change, so that it waits in the queue as the change looks there again: `instance_not_quiet`, A on the
// device it was on, in the machines and under the watch of it, no binding recorded and nothing adopted; the
// client's turn comes and its one tap goes to that device. Asked again, the change is made while another
// request of the client, which named A before it, has not met the queue yet: that one is denied, it waits
// for nothing and taps nowhere. Goes red when the change goes on over a request that waits, which the device
// of after would then grant its lease, when a registration replaced still gets one a lease, and when a
// refusal that comes so late lets the phone go.
#[test]
fn swap_h9_no_request_asked_for_one_device_taps_on_the_other() {
    for ends in [EACH_WAY[0], EACH_WAY[2]] {
        let label = format!("{ends:?}");
        let ids = [instance_id(), instance_id(), instance_id()];
        let moving = Moving::new(ids, ends, false);
        let bench = moving.start(|settings| settings);
        let host = &bench.host;
        pause_released(host, A, 5870);
        moving.links_up(host, ends[0]);
        let edit = moved(ends);
        moving.answer(&bench, &edit);
        let client = Tapper {
            host,
            alias: A,
            id: ids[0],
            connection: 5871,
        };
        let change = || {
            let (receipt, outcome, _) = apply(host, CHANGED, None);
            (receipt, outcome)
        };
        let tapped = || {
            let taps = moving.states[0].input_count.load(Ordering::Acquire);
            (taps, registry_holds(&bench))
        };
        let watches = moving.opened();

        let (asked, (receipt, outcome)) = client.asks_during_the_close(change);
        assert_eq!(
            asked.state(),
            RuntimeReceiptState::Queued,
            "{label}: {asked:?}"
        );
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Denied,
            "{label}: {receipt:?}"
        );
        assert_eq!(
            problem(outcome),
            InstanceChangeProblem::InstanceNotQuiet.as_str(),
            "{label}"
        );
        assert_eq!(tapped(), (0, ends[0].held()), "{label}: nothing changed");
        assert_eq!(bound_records(host, A).len(), 1, "{label}");
        assert!(bench.reader.adopted().is_empty(), "{label}");
        let state = summary(host);
        assert_eq!(state.link_handsets, moving.watched(ends[0]), "{label}");
        assert_eq!(state.state_handsets, moving.watched(ends[0]), "{label}");
        assert_eq!(moving.opened(), watches, "{label}");
        assert!(client.taps_in_turn(&asked), "{label}: its turn comes");
        assert_eq!(tapped(), (1, ends[0].held()), "{label}: on the one before");

        let (asked, (receipt, outcome)) = client.asks_before(change);
        assert!(outcome.is_none(), "{label}: {outcome:?}");
        assert_changed(&receipt, ids, &edit, false);
        assert_asked_too_late(host, &asked, &label);
        assert!(!client.taps_in_turn(&asked), "{label}");
        assert_eq!(claims_of_a(host), (None, Vec::new()), "{label}");
        assert_eq!(
            tapped(),
            (1, ends[1].held()),
            "{label}: none on the one after"
        );
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// (p1) The planner alone, of an application put to sleep by `stop_emulator`, by its own idle action or by
// memory relief under one that keeps the emulator on: on its emulator, under a pause, the first owes a wake
// that waits for the start to be free and the second sleeps on. On a phone since: what the host keeps of its
// sleep and its queued startup package is as it was, and the next check wakes either, whatever holds an
// emulator's start, by the startup package alone; free again, it owes nothing. Goes red when a phone's
// application sleeps on, waits for an emulator, or has one started.
#[test]
fn swap_p1_a_sleep_with_the_emulator_stopped_ends_on_a_phone_with_the_startup_package_alone() {
    let on_emulator = IdleView {
        app_wakeable: true,
        emulator_wakeable: true,
        paused: true,
        start_held: true,
        ..IdleView::default()
    };
    let on_phone = IdleView {
        emulator_wakeable: false,
        handset: Some(HandsetRest::Unready),
        ..on_emulator
    };
    let now = POLICY_NOW_UNIX_MS;
    for action in [IdleAction::None, IdleAction::ReturnHome(1_800_000)] {
        let config = IdleConfig {
            action,
            min_gap_ms: 1_800_000,
            close_app_wake_lead_ms: 300_000,
            stop_emulator_wake_lead_ms: 300_000,
        };
        for always_on in [false, true] {
            let label = format!("{action:?}, stopped by relief: {always_on}");
            let mut planner = IdlePlanner::default();
            planner.restore(
                A,
                KeptIdle {
                    action: IdleAction::StopEmulator,
                    wake_at_unix_ms: Some(FAR_UNIX_MS),
                    woken: false,
                    always_on,
                },
            );
            planner.restore_startup_queued(A);
            assert_eq!(
                planner.check(A, &config, on_emulator, None, now),
                (!always_on).then_some(IdleStep::WakeHeld),
                "{label}"
            );
            let kept = (planner.closed(), planner.startup_queued());
            assert!(kept.0.contains_key(A), "{label}");
            planner.device_changed(A);
            assert_eq!(
                (planner.closed(), planner.startup_queued()),
                kept,
                "{label}"
            );
            assert_eq!(
                planner.check(A, &config, on_phone, None, now + 1),
                Some(IdleStep::Wake {
                    action: IdleAction::StopEmulator,
                    work: &[WakeWork::StartupPackage],
                }),
                "{label}"
            );
            assert_eq!(
                planner.woken_by(A),
                Some(IdleWakeCause::ActionChanged),
                "{label}"
            );
            planner.check(A, &config, on_phone, None, now + 2);
            assert!(planner.closed().is_empty(), "{label}: awake");
        }
    }
}
