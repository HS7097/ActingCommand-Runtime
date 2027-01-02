// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.200 (`contracts/provider-startup.md`, "The emulator under a number"; the coordinator's
// rulings of 12-28): an entry names its emulator by number, and the vendor's tool may give that number
// to another emulator, which is another account. The Runtime knows the instance's own again by its name
// and holds that instance alone while another one is there: nothing is started, stopped, pressed or run
// on it, it says why once, and the hold ends by itself when the name is back, with a changed entry
// (`gate_513_b1_1b::edit::renumber`) or by a person's word.
//
// Two policy instances, A and B, each bound by discovery to a scripted emulator of its own number and
// name (`FakeEmulatorController::place`), on a manual Runtime clock; what the vendor's tool answers for a
// number is scripted, the status with its name (`script_read`) apart from the reads of the name alone
// (`script_name`, `answer_names`). A new `FakeState` for a start of the same root is what that start's
// discovery finds. Every wait returns as soon as what it waits for is polled or reported; `GATE_WAIT`
// only bounds a broken run.

use super::emulator_controller::{
    EmulatorCall, FakeEmulatorController, ScriptedName, running_state, stopped_state,
};
use super::gate_369_s6c::{GATE_WAIT, connectivity, control, head, instance_status, send};
use super::gate_369s5::direct_run_package;
use super::gate_398_rd1b::last_availability;
use super::gate_479_f3a::cause_of;
use super::gate_idle1p::{
    NOW_UNIX_MS, WAKE_UNIX_MS, close_x, idle_records, kept_rows, no_plan, start, stops,
    wake_records, x_row, x_state,
};
use super::instance_workers::{all_events, phases};
use super::*;
use crate::InstanceState;
use crate::codes::HostCode;
use actingcommand_adb_gate_link::{AskedDevice, DeviceOwnership};
use actingcommand_contract::codes::DeviceSelfCheckFailure;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    EmulatorInstanceAction, EmulatorRunningState, RuntimeLifecyclePhase, RuntimePayload,
};
use actingcommand_execution_kernel::{DiscoveredInstanceBinding, PendingAdbEndpoint};
use actingcommand_host_metrics::NetworkConnectivity;
use serde_json::{Value, json};

const A: &str = POLICY_INSTANCE_ALIAS;
const B: &str = POLICY_INSTANCE_ALIAS_B;
/// The number and the name of A's emulator and of B's, and the port each answers at.
const A_EMULATOR: (u16, &str) = (3, "neutral-one");
const B_EMULATOR: (u16, &str) = (4, "neutral-two");
const A_PORT: u16 = 16_480;
const B_PORT: u16 = 16_512;
/// The emulator that takes A's number, and a third one.
const STRANGER: &str = "neutral-three";
const ANOTHER: &str = "neutral-four";
/// The source of the withdrawal of an instance held for it.
const HELD: &str = "emulator_discovery:emulator_name_mismatch";
/// The default polling interval (`emulator_control.watch_interval_ms`).
const WATCH_INTERVAL_MS: u64 = 60_000;
/// Every code of this gate's subject that a start or a poll records.
const NAME_CODES: [HostCode; 3] = [
    HostCode::EmulatorNameMismatch,
    HostCode::EmulatorNameChangedWithNumber,
    HostCode::EmulatorNamesShared,
];

/// A device whose emulator is `placed`, running on `port` or (`None`) stopped, its opens passing their
/// self-check and refused while no port is bound, as the device registry refuses them.
fn device(placed: (u16, &'static str), port: Option<u16>) -> Arc<FakeState> {
    let state = Arc::new(FakeState {
        emulator: port.map_or_else(
            FakeEmulatorController::pending,
            FakeEmulatorController::bound,
        ),
        ..FakeState::default()
    });
    state.emulator.place(placed.0, placed.1);
    for set in [
        &state.emulator_control,
        &state.refuse_pending_opens,
        &state.physical_task_geometry,
        &state.transition_capture_after_input,
        &state.observed_open,
    ] {
        set.store(true, Ordering::Release);
    }
    state
}

fn a_device(name: &'static str) -> Arc<FakeState> {
    device((A_EMULATOR.0, name), Some(A_PORT))
}

fn b_device() -> Arc<FakeState> {
    device(B_EMULATOR, Some(B_PORT))
}

/// The status of a number whose emulator, named `name` when the answer names one, runs on `port`.
fn running(name: Option<&str>, port: u16) -> InstanceState {
    InstanceState {
        instance_name: name.map(str::to_owned),
        ..running_state(port)
    }
}

fn stopped(name: &str) -> InstanceState {
    InstanceState {
        instance_name: Some(name.to_owned()),
        ..stopped_state()
    }
}

/// What the Runtime's warnings told the daemon's log.
#[derive(Default)]
struct DaemonLog(std::sync::Mutex<Vec<Outcome>>);

impl DaemonLog {
    fn told(&self, code: HostCode) -> usize {
        self.0
            .lock()
            .expect("the daemon's log")
            .iter()
            .filter(|outcome| outcome.is(code))
            .count()
    }
}

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, outcome: &Outcome) {
        self.0
            .lock()
            .expect("the daemon's log")
            .push(outcome.clone());
    }
}

/// A state root and its two instances, started again and again on one clock.
struct Bench {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    a: InstanceId,
    b: InstanceId,
}

/// One start of a [`Bench`].
struct Started {
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    ids: [InstanceId; 2],
    a: Arc<FakeState>,
    b: Arc<FakeState>,
    log: Arc<DaemonLog>,
}

impl Bench {
    fn new() -> Self {
        Self {
            root: TempDir::new().expect("tempdir"),
            clock: Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)),
            a: instance_id(),
            b: instance_id(),
        }
    }

    fn start(&self, a: Arc<FakeState>, b: Arc<FakeState>) -> Started {
        self.start_with(a, b, |config| config, |provider| provider)
    }

    fn with_startup(&self, port: Option<u16>) -> Started {
        let a = device(A_EMULATOR, port);
        let package = direct_run_package(&self.root, &a);
        let request = ContainedTaskRequest::new(package).expect("startup package");
        self.start_with(
            a,
            b_device(),
            |config| config.with_startup_packages(BTreeMap::from([(A.to_owned(), request)])),
            |provider| provider,
        )
    }

    /// The pending endpoint's failed open also makes a probe due at 60 s by default. Keep
    /// it out of this poll so only the watch and its claim take the scripted status reads.
    fn stopped_for_watch(&self) -> Started {
        self.start_with(
            device(A_EMULATOR, None),
            b_device(),
            |config| {
                config.with_config_manifest(super::gate_store_fg2::manifest(&json!({
                    "scheduling": {"unavailable_probe": {"first_interval_ms": 120_000}}
                })))
            },
            |provider| provider,
        )
    }

    fn start_with(
        &self,
        a: Arc<FakeState>,
        b: Arc<FakeState>,
        settings: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
        resolved: impl FnOnce(FakeProvider) -> FakeProvider,
    ) -> Started {
        self.clock.advance(1_000);
        // An open takes a moment: its first frame moves the clock.
        for state in [&a, &b] {
            let moved = Arc::clone(&self.clock);
            *state.capture_hook.lock().expect("capture hook") =
                Some(Box::new(move || moved.advance(1)));
        }
        let provider = resolved(FakeProvider::from_entries([
            (A.to_owned(), self.a, Arc::clone(&a)),
            (B.to_owned(), self.b, Arc::clone(&b)),
        ]));
        let (read, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
        let log = Arc::new(DaemonLog::default());
        let host = RuntimeHost::start(
            settings(
                config(&self.root)
                    .with_runtime_clock(self.clock.clone())
                    .with_policy_inputs(PolicyInputSnapshot::new(
                        pending_policy_facts(),
                        pending_policy_resources(),
                    ))
                    .with_emulator_autostart(vec![A.to_owned(), B.to_owned()])
                    .with_network_connectivity_for_test(read)
                    .with_daemon_reporter(log.clone()),
            ),
            Arc::new(provider),
        )
        .expect("the start goes on");
        Started {
            host,
            clock: Arc::clone(&self.clock),
            ids: [self.a, self.b],
            a,
            b,
            log,
        }
    }

    /// The root whose last start bound A and B to their own emulators.
    fn bound() -> Self {
        let bench = Self::new();
        let started = bench.start(a_device(A_EMULATOR.1), b_device());
        assert!(started.names_told().is_empty(), "each is seen first");
        started.close();
        bench
    }
}

impl Started {
    /// The records from this start's own on.
    fn events(&self) -> Vec<PersistedEvent> {
        let events = all_events(&self.host);
        let start = events
            .iter()
            .rposition(|event| {
                matches!(
                    event.event_type(),
                    EventType::RuntimeStarted | EventType::RuntimeTakeover
                )
            })
            .expect("the start's record");
        events.into_iter().skip(start).collect()
    }

    /// The outcomes of this start's `runtime.failed` records of `code`, each with its instance.
    fn told(&self, code: HostCode) -> Vec<(Option<InstanceId>, Value)> {
        self.events()
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::Failed(record))
                    if record.outcome().is(code) =>
                {
                    Some((
                        event.links().instance_id().copied(),
                        Value::Object(record.outcome().values().clone()),
                    ))
                }
                _ => None,
            })
            .collect()
    }

    /// Every record of this start's subject.
    fn names_told(&self) -> Vec<(Option<InstanceId>, Value)> {
        NAME_CODES
            .into_iter()
            .flat_map(|code| self.told(code))
            .collect()
    }

    /// The number and the name of each `runtime.instance_bound` of `alias` since this start.
    fn bound(&self, alias: &str) -> Vec<(Option<u16>, Option<String>)> {
        self.events()
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::InstanceBound(record))
                    if record.instance_alias() == alias =>
                {
                    Some((
                        record.discovered_instance_index(),
                        record.discovered_instance_name().map(str::to_owned),
                    ))
                }
                _ => None,
            })
            .collect()
    }

    fn availability(&self, alias: &str) -> (bool, String) {
        last_availability(&all_events(&self.host), alias)
    }

    /// How many `device_state_observed` records of `code` A has since this start.
    fn observed_of_a(&self, code: HostCode) -> Vec<Outcome> {
        let events = self.events();
        phases(&events)
            .into_iter()
            .filter(|(event, _)| event.links().instance_id() == Some(&self.ids[0]))
            .filter_map(|(_, phase)| match phase {
                RuntimeLifecyclePhase::DeviceStateObserved { outcome } if outcome.is(code) => {
                    Some(outcome)
                }
                _ => None,
            })
            .collect()
    }

    /// The watch's poll of this number, B's emulator its own and running, A's status `a` (none: the
    /// vendor's tool does not answer).
    fn poll(&self, number: u64, a: Option<InstanceState>) {
        if let Some(state) = a {
            self.a.emulator.script_read(state);
        }
        self.b
            .emulator
            .script_read(running(Some(B_EMULATOR.1), B_PORT));
        self.clock.advance(WATCH_INTERVAL_MS);
        self.host
            .await_emulator_watch_polls_for_test(number, GATE_WAIT)
            .expect("the poll");
    }

    /// The report line of an automatic start of A that the hold ended or withheld.
    #[track_caller]
    fn await_skip(&self) -> Outcome {
        let skipped = |line: &Outcome| {
            line.is(HostCode::EmulatorAutostartSkipped)
                && line.value("skip_reason") == Some(&json!("emulator_name_mismatch"))
                && line.value("alias") == Some(&json!(A))
        };
        self.host
            .emulator_autostart_reports()
            .await_lines_for_test(|lines| lines.iter().any(skipped), GATE_WAIT)
            .unwrap_or_else(|| {
                panic!(
                    "the skip is reported; reports: {:?}; calls: {:?}; claims: {:?}",
                    self.host.emulator_autostart_reports().take(),
                    self.a.emulator.calls(),
                    self.host.instance_claims_for_test(A),
                )
            })
            .into_iter()
            .find(skipped)
            .expect("the reported skip")
    }

    /// A alone is held for `there`: one error under it, told to the daemon's log once, its availability
    /// withdrawn for it and nothing known of its emulator; B is as it was.
    #[track_caller]
    fn assert_only_a_is_held(&self, there: &str) {
        assert_eq!(self.names_told(), [(Some(self.ids[0]), mismatch(there))]);
        assert_eq!(self.log.told(HostCode::EmulatorNameMismatch), 1);
        assert_eq!(self.availability(A), (false, HELD.to_owned()));
        assert!(self.availability(B).0, "B is available");
        assert_eq!(
            instance_status(&self.host, A).emulator_state(),
            EmulatorRunningState::Unknown
        );
        assert_eq!(self.a.emulator.bound_port(), None, "A's is pending again");
        assert_eq!(self.b.emulator.bound_port(), Some(B_PORT));
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the host");
    }
}

/// The values of A's `emulator_name_mismatch` while `there` is under its number.
fn mismatch(there: &str) -> Value {
    json!({
        "alias": A,
        "instance_index": A_EMULATOR.0,
        "instance_name": A_EMULATOR.1,
        "instances": [{"instance_index": A_EMULATOR.0, "instance_name": there}],
    })
}

/// What a `runtime.instance_bound` says of an emulator.
fn binding((number, name): (u16, &str)) -> (Option<u16>, Option<String>) {
    (Some(number), Some(name.to_owned()))
}

/// The commands the vendor's tool was sent.
fn commands(state: &FakeState) -> Vec<EmulatorCall> {
    state
        .emulator
        .calls()
        .into_iter()
        .filter(|call| matches!(call, EmulatorCall::Control(_)))
        .collect()
}

/// Everything that can reach the endpoint, including probes before any backend opens.
pub(super) fn touched(state: &FakeState) -> [usize; 6] {
    [
        &state.open_count,
        &state.capture_open_count,
        &state.input_count,
        &state.application_count,
        &state.foreground_reads,
        &state.adb_probe_count,
    ]
    .map(|count| count.load(Ordering::Acquire))
}

/// `receipt` refused with `code`, A's hold its cause.
#[track_caller]
fn assert_refused(receipt: &RuntimeReceipt, state: RuntimeReceiptState, code: &str) {
    assert_eq!(receipt.state(), state, "{receipt:?}");
    assert_eq!(receipt.outcome().code().as_str(), code, "{receipt:?}");
    let cause = cause_of(receipt, HostCode::EmulatorNameMismatch.as_str())
        .unwrap_or_else(|| panic!("the hold is the cause: {receipt:?}"));
    assert_eq!(Value::Object(cause.values().clone()), mismatch(STRANGER));
}

/// A self-check of A, taking `accept_name` as its emulator's when given.
fn self_check(host: &RuntimeHost, accept_name: Option<&str>, connection: u64) -> RuntimeReceipt {
    send(
        host,
        RuntimeOperation::SelfCheckInstance {
            instance_alias: A.to_owned(),
            accept_name: accept_name.map(str::to_owned),
        },
        connection,
    )
}

// (1) While the Runtime was down another emulator got A's number: the start holds A alone, records no
// binding of it and opens, starts and prepares nothing of it, its `start_emulator` told as held; B is
// bound, opened and available. Every request on A but its self-check is refused with that cause. A second
// such start holds it still, by the name it was bound with. Goes red when the emulator there is taken for
// A's, when the first start's look makes it so for the second, and when B notices.
#[test]
fn emulator_name_1_a_number_given_to_another_emulator_holds_its_instance_alone() {
    let bench = Bench::bound();
    for _ in 0..2 {
        let started = bench.start(a_device(STRANGER), b_device());
        started.assert_only_a_is_held(STRANGER);
        assert!(
            started.bound(A).is_empty(),
            "the name it had stays the last"
        );
        assert_eq!(started.bound(B), [binding(B_EMULATOR)]);
        assert_eq!(
            started.host.enqueue_emulator_autostart().expect("enqueue"),
            0
        );
        started.await_skip();

        let host = &started.host;
        for (action, connection) in [
            (EmulatorInstanceAction::Start, 6_101),
            (EmulatorInstanceAction::Stop, 6_102),
            (EmulatorInstanceAction::Restart, 6_103),
        ] {
            assert_refused(
                &control(host, A, action, connection),
                RuntimeReceiptState::Denied,
                HostCode::EmulatorControlUnavailable.as_str(),
            );
        }
        let observed = send(
            host,
            RuntimeOperation::ObserveReadonly {
                instance_alias: A.to_owned(),
            },
            6_104,
        );
        assert_refused(
            &observed,
            RuntimeReceiptState::Denied,
            HostCode::InstanceNotRunning.as_str(),
        );
        assert_eq!(touched(&started.a), [0; 6]);
        assert!(commands(&started.a).is_empty());
        assert!(touched(&started.b)[0] > 0);
        started.close();
    }
}

// (2) An instance whose last binding was no discovery's (it gave its address then) sees its emulator for
// the first time: taken, whatever its name, and recorded; so does one with no binding at all (the first
// start of `Bench::bound`). From then on it is held to that name. Goes red when an emulator nothing is
// known of is held, or when it is taken without its name being kept.
#[test]
fn emulator_name_2_an_emulator_seen_for_the_first_time_is_taken_and_kept() {
    let bench = Bench::new();
    let addressed = a_device(ANOTHER);
    addressed.emulator_control.store(false, Ordering::Release);
    let started = bench.start(addressed, b_device());
    assert_eq!(started.bound(A), [(None, None)]);
    started.close();

    let started = bench.start(a_device(A_EMULATOR.1), b_device());
    assert!(started.names_told().is_empty());
    assert_eq!(started.bound(A), [binding(A_EMULATOR)]);
    assert!(started.availability(A).0);
    started.close();

    let started = bench.start(a_device(STRANGER), b_device());
    started.assert_only_a_is_held(STRANGER);
    started.close();
}

// (3) The file gives A another number than it was bound with: taken at its word. The same name under it
// tells nothing; another name is one warning with both, once: the next start of the same file compares
// with what this one recorded. An entry that names its emulator by its name is compared with nothing.
// Goes red when a person's renumbering holds the instance, or passes unsaid when the name differs.
#[test]
fn emulator_name_3_a_number_the_file_changed_is_taken_at_its_word() {
    let bench = Bench::bound();
    let renumbered = (7, A_EMULATOR.1);
    let started = bench.start(device(renumbered, Some(A_PORT)), b_device());
    assert!(started.names_told().is_empty());
    assert_eq!(started.bound(A), [binding(renumbered)]);
    started.close();

    let replaced = (8, STRANGER);
    let started = bench.start(device(replaced, Some(A_PORT)), b_device());
    let warned = json!({
        "alias": A,
        "instance_index": replaced.0,
        "instance_name": replaced.1,
        "instances": [{"instance_index": renumbered.0, "instance_name": renumbered.1}],
    });
    assert_eq!(started.names_told(), [(Some(bench.a), warned)]);
    assert_eq!(started.log.told(HostCode::EmulatorNameChangedWithNumber), 1);
    assert_eq!(started.bound(A), [binding(replaced)]);
    assert!(started.availability(A).0);
    started.close();
    let started = bench.start(device(replaced, Some(A_PORT)), b_device());
    assert!(started.names_told().is_empty(), "said once");
    started.close();

    let by_name = a_device(ANOTHER);
    by_name.emulator_control.store(false, Ordering::Release);
    let resolved = ResolvedExecutionInstance::new(bench.a, "127.0.0.1:16384")
        .with_pending_endpoint(PendingAdbEndpoint::new(
            "127.0.0.1",
            DiscoveredInstanceBinding::new(
                replaced.0,
                ANOTHER,
                "1.0.0",
                "C:/fixture/MuMuManager.exe",
            )
            .declared_by_name(),
        ));
    let started = bench.start_with(
        by_name,
        b_device(),
        |config| config,
        |provider| provider.with_resolved_for(A, resolved),
    );
    assert!(started.names_told().is_empty());
    assert_eq!(started.bound(A), [binding((replaced.0, ANOTHER))]);
    started.close();
}

// (4) Another emulator gets A's number while the Runtime runs: the first poll that reads it holds A, its
// session closed and its endpoint pending again, recorded once however often it is read; no start and no
// recognition is asked for it. B's session, readings and availability do not move. Goes red when the
// status of the emulator there is taken for A's.
#[test]
fn emulator_name_4_the_first_poll_that_reads_another_emulator_holds_its_instance() {
    let bench = Bench::bound();
    let started = bench.start(a_device(A_EMULATOR.1), b_device());
    assert!(started.availability(A).0);
    let beside = touched(&started.b);
    started.host.start_emulator_watch().expect("the watch");
    started
        .a
        .emulator
        .script_read(running(Some(STRANGER), A_PORT));
    for number in 1..=2 {
        started.poll(number, Some(running(Some(STRANGER), A_PORT)));
        started.assert_only_a_is_held(STRANGER);
    }
    assert_eq!(
        started
            .a
            .emulator
            .calls()
            .iter()
            .filter(|call| **call == EmulatorCall::ReadState)
            .count(),
        3,
        "two polls, confirmed once with a full status"
    );
    assert!(commands(&started.a).is_empty());
    assert!(
        started
            .observed_of_a(HostCode::EmulatorAutostartQueued)
            .is_empty()
    );
    assert_eq!(started.bound(A).len(), 1, "the start's alone");
    assert_eq!(touched(&started.b), beside);
    started.close();
}

// (5) A lease holds A, as a run's does, when the poll finds another emulator under its number: the next
// input is refused with that cause and reaches no device; the session is left to who holds the lease, and
// the poll after its end returns A's endpoint to pending. Goes red when a run goes on pressing until its
// end.
#[test]
fn emulator_name_5_an_input_under_way_is_cut_off() {
    let bench = Bench::bound();
    let started = bench.start_with(
        a_device(A_EMULATOR.1),
        b_device(),
        |config| {
            config.with_scheduler(SchedulerConfig {
                maximum_client_heartbeat_interval_ms: 20,
                takeover_cooldown_ms: 40,
                // Past the polls below.
                lease_ttl_ms: 10 * WATCH_INTERVAL_MS,
                ..SchedulerConfig::default()
            })
        },
        |provider| provider,
    );
    let mut client = TestClient::connect(&started.host);
    let (_, token) = client.acquire(A);
    let press = |token: &LeaseToken| RuntimeOperation::Input {
        token: token.clone(),
        action: InputAction::Tap { x: 10, y: 20 },
        frame: None,
    };
    let request = client.request(press(&token));
    let pressed = client.send(&request);
    assert_eq!(pressed.state(), RuntimeReceiptState::Completed);
    assert_eq!(started.a.input_count.load(Ordering::Acquire), 1);

    started.host.start_emulator_watch().expect("the watch");
    started
        .a
        .emulator
        .script_read(running(Some(STRANGER), A_PORT));
    started.poll(1, Some(running(Some(STRANGER), A_PORT)));
    let request = client.request(press(&token));
    assert_refused(
        &client.send(&request),
        RuntimeReceiptState::Denied,
        DeviceSelfCheckFailure::InputBackendOpenFailed.as_str(),
    );
    assert_eq!(started.a.input_count.load(Ordering::Acquire), 1);
    assert_eq!(started.a.emulator.bound_port(), Some(A_PORT));

    let request = client.request(RuntimeOperation::ReleaseLease { token });
    assert_eq!(
        client.send(&request).state(),
        RuntimeReceiptState::Completed
    );
    started.poll(2, Some(running(Some(STRANGER), A_PORT)));
    started.assert_only_a_is_held(STRANGER);
    drop(client);
    started.close();
}

// (6) An emulator that stood stopped is replaced between the Runtime's reads: a person's start, stop and
// restart, the daemon start's own start and the watch's restart each read the name just before their
// command and send none, a stop neither. Goes red when a command goes to whatever has the number.
#[test]
fn emulator_name_6_no_command_is_sent_to_an_emulator_that_took_the_number() {
    let bench = Bench::bound();
    let replaced = |port: Option<u16>| {
        let started = bench.start(device(A_EMULATOR, port), b_device());
        assert!(started.names_told().is_empty(), "A's at the start");
        started
            .a
            .emulator
            .answer_names(ScriptedName::Named(STRANGER));
        started
    };
    for (action, port) in [
        (EmulatorInstanceAction::Start, None),
        (EmulatorInstanceAction::Stop, Some(A_PORT)),
        (EmulatorInstanceAction::Restart, Some(A_PORT)),
    ] {
        let started = replaced(port);
        assert_refused(
            &control(&started.host, A, action, 6_601),
            RuntimeReceiptState::Denied,
            HostCode::EmulatorControlUnavailable.as_str(),
        );
        assert!(commands(&started.a).is_empty(), "{action:?}");
        assert_eq!(started.told(HostCode::EmulatorNameMismatch).len(), 1);
        started.close();
    }

    let started = replaced(None);
    assert_eq!(
        started.host.enqueue_emulator_autostart().expect("enqueue"),
        1
    );
    assert_eq!(started.await_skip().value("watch_kind"), None);
    assert!(commands(&started.a).is_empty(), "the daemon start's");
    assert_eq!(started.a.emulator.name_reads(), 2);
    assert_eq!(
        started
            .observed_of_a(HostCode::EmulatorAutostartSkipped)
            .len(),
        1
    );
    started.assert_only_a_is_held(STRANGER);
    started.close();

    let started = bench.stopped_for_watch();
    assert!(started.names_told().is_empty());
    started.host.start_emulator_watch().expect("the watch");
    // The poll reads A's own, and the claim's last read, before its start, the other one.
    started.a.emulator.script_read(stopped(A_EMULATOR.1));
    started.a.emulator.script_read(stopped(STRANGER));
    started.poll(1, Some(stopped(STRANGER)));
    assert_eq!(
        started.await_skip().value("watch_kind"),
        Some(&json!("restart"))
    );
    assert!(commands(&started.a).is_empty(), "the watch's restart");
    assert_eq!(
        started
            .a
            .emulator
            .calls()
            .iter()
            .filter(|call| **call == EmulatorCall::ReadState)
            .count(),
        3,
        "poll, claimed status and confirmation"
    );
    assert_eq!(
        started
            .observed_of_a(HostCode::EmulatorAutostartSkipped)
            .len(),
        1
    );
    started.assert_only_a_is_held(STRANGER);
    started.close();
}

// The watch does not start from an unnamed status, nor on a name lost on the last read.
#[test]
fn emulator_name_6b_a_watch_start_needs_a_name() {
    for last in [false, true] {
        let bench = Bench::bound();
        let started = bench.stopped_for_watch();
        started.host.start_emulator_watch().expect("the watch");
        started.a.emulator.script_read(stopped(A_EMULATOR.1));
        started.a.emulator.answer_names(ScriptedName::Unnamed);
        let mut claimed = stopped(A_EMULATOR.1);
        if !last {
            claimed.instance_name = None;
        }
        started.poll(1, Some(claimed));
        started
            .host
            .emulator_autostart_reports()
            .await_lines_for_test(
                |lines| {
                    lines.iter().any(|line| {
                        line.is(HostCode::EmulatorAutostartFailed)
                            && line.value("alias") == Some(&json!(A))
                    })
                },
                GATE_WAIT,
            )
            .expect("the watch reports the unread claim");
        assert!(commands(&started.a).is_empty());
        assert_eq!(started.a.emulator.name_reads(), usize::from(last));
        assert!(started.names_told().is_empty());
        assert_eq!(
            started
                .observed_of_a(HostCode::EmulatorStateReadFailed)
                .len(),
            1
        );
        started.close();
    }
}

// A launch changed owner at readiness. The reported port must never be bound and the host
// must not open a backend, run a startup package or stop what the other emulator runs.
#[test]
fn emulator_name_6c_ready_under_another_name_binds_nothing() {
    let bench = Bench::bound();
    let started = bench.with_startup(None);
    let before = touched(&started.a);
    let bindings = started.bound(A);
    started
        .a
        .emulator
        .script_name(ScriptedName::Named(A_EMULATOR.1));
    started.a.emulator.script_ready_name(STRANGER);
    started
        .a
        .emulator
        .script_read(running(Some(STRANGER), A_PORT));
    let receipt = control(&started.host, A, EmulatorInstanceAction::Start, 6_603);
    assert_refused(
        &receipt,
        RuntimeReceiptState::Failed,
        HostCode::EmulatorControlUnavailable.as_str(),
    );
    assert_eq!(
        commands(&started.a),
        [EmulatorCall::Control(EmulatorInstanceAction::Start)]
    );
    assert_eq!(started.a.emulator.name_reads(), 1);
    assert_eq!(
        started
            .a
            .emulator
            .calls()
            .iter()
            .filter(|call| **call == EmulatorCall::ReadState)
            .count(),
        1
    );
    assert_eq!(started.bound(A), bindings);
    assert_eq!(touched(&started.a), before);
    assert!(
        !phases(&started.events()).iter().any(|(_, phase)| matches!(
            phase,
            RuntimeLifecyclePhase::StartupPackageScheduled { .. }
        ))
    );
    assert_eq!(
        started.host.instance_claims_for_test(A).expect("claims"),
        (None, Vec::new())
    );
    started.assert_only_a_is_held(STRANGER);
    started.close();

    // A conflicting first status and a confirmed return to the right name: only the second
    // port is the instance's. Exercise both the self-check and launch-readiness users.
    for launch in [false, true] {
        let started = bench.start(device(A_EMULATOR, None), b_device());
        if launch {
            started.a.emulator.script_ready_name(STRANGER);
        } else {
            started
                .a
                .emulator
                .script_read(running(Some(STRANGER), B_PORT));
        }
        started
            .a
            .emulator
            .script_read(running(Some(A_EMULATOR.1), A_PORT));
        let receipt = if launch {
            control(&started.host, A, EmulatorInstanceAction::Start, 6_604)
        } else {
            self_check(&started.host, None, 6_605)
        };
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
        assert_eq!(started.a.emulator.bound_port(), Some(A_PORT));
        assert!(started.a.emulator.calls().iter().all(|call| !matches!(call,
            EmulatorCall::Rebind(Some(port)) if *port != A_PORT)));
        assert!(started.availability(A).0);
        started.close();
    }
}

// (7) Another emulator got A's number since the last poll and A's run comes up: the read before it holds
// A, and the run is refused before anything of it opens, presses or starts, its key given back. Goes red
// when the minute between two polls is enough for a run on another account.
#[test]
fn emulator_name_7_a_run_asks_for_the_name_before_it_touches_the_device() {
    let bench = Bench::bound();
    let started = bench.start(a_device(A_EMULATOR.1), b_device());
    let package = direct_run_package(&bench.root, &started.a);
    let before = touched(&started.a);
    started
        .a
        .emulator
        .answer_names(ScriptedName::Named(STRANGER));
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let refused = send(
        &started.host,
        RuntimeOperation::run_contained_task(
            A,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
        6_701,
    );
    assert_refused(
        &refused,
        RuntimeReceiptState::Failed,
        HostCode::InstanceNotRunning.as_str(),
    );
    assert_eq!(touched(&started.a), before);
    assert_eq!(
        started.host.instance_claims_for_test(A).expect("claims"),
        (None, Vec::new())
    );
    assert_eq!(started.names_told(), [(Some(bench.a), mismatch(STRANGER))]);
    started.close();
}

// A startup claim, and a ladder whose first device action would stop the application.
#[test]
fn emulator_name_7b_a_startup_package_and_a_recovery_stop_check_first() {
    for recovery in [false, true] {
        let bench = Bench::bound();
        let started = bench.with_startup(Some(A_PORT));
        let before = touched(&started.a);
        started
            .a
            .emulator
            .answer_names(ScriptedName::Named(STRANGER));
        if recovery {
            let ladder = super::gate_503_mem3::drill(&started.host, A, 6_703);
            assert!(
                phases(&ladder).iter().any(|(_, phase)| matches!(
                    phase,
                    RuntimeLifecyclePhase::RecoveryRungFinished {
                        rung: actingcommand_contract::RecoveryRung::ApplicationRestart,
                        rung_result: actingcommand_contract::RecoveryRungOutcome::Failed,
                        run_id: None,
                        ..
                    }
                )),
                "stopped before the application or the rung's package: {ladder:?}"
            );
        } else {
            // The real claim gives its key back even if preparation fails before the run.
            let scheduled = started
                .host
                .schedule_startup_package_for_test(A)
                .expect("schedule");
            assert_eq!(
                scheduled,
                actingcommand_contract::StartupPackageDisposition::Scheduled
            );
            super::instance_workers::wait_until("startup claim refused and released", || {
                !started.told(HostCode::InstanceNotRunning).is_empty()
                    && started.host.instance_claims_for_test(A).expect("claims")
                        == (None, Vec::new())
            });
        }
        assert_eq!(started.names_told(), [(Some(bench.a), mismatch(STRANGER))]);
        assert_eq!(touched(&started.a), before);
        assert!(commands(&started.a).is_empty());
        assert_eq!(
            started.host.instance_claims_for_test(A).expect("claims"),
            (None, Vec::new())
        );
        started.close();
    }
}

// The stop check run by a lent process notices the hold even with the key still valid.
// Its tree ends; a second lend is refused before its program could start.
#[test]
fn emulator_name_7c_an_external_lend_is_cut_short_and_cannot_restart() {
    let bench = Bench::bound();
    let started = bench.start_with(
        a_device(A_EMULATOR.1),
        b_device(),
        |config| {
            config.with_scheduler(SchedulerConfig {
                maximum_client_heartbeat_interval_ms: 20,
                takeover_cooldown_ms: 40,
                lease_ttl_ms: 10 * WATCH_INTERVAL_MS,
                ..SchedulerConfig::default()
            })
        },
        |provider| provider,
    );
    let host = &started.host;
    let mut client = TestClient::connect(host);
    let (_, token) = client.acquire(A);
    host.start_emulator_watch().expect("the watch");
    host.lend_and_end_for_test(&token, false, || {
        assert_eq!(
            host.external_key_refusal_for_test(&token)
                .expect("valid key"),
            None
        );
        super::gate_501_s4::assert_lent_program_ends(|| {
            assert!(host.instance_lent_for_test(A).expect("still lent"));
            started
                .a
                .emulator
                .script_read(running(Some(STRANGER), A_PORT));
            started.poll(1, Some(running(Some(STRANGER), A_PORT)));
            let refusal = host
                .external_key_refusal_for_test(&token)
                .expect_err("the hold ends the tree");
            assert_eq!(refusal.code(), HostCode::InstanceNotRunning.as_str());
            assert!(
                refusal
                    .outcome()
                    .codes()
                    .iter()
                    .any(|code| code.as_str() == HostCode::EmulatorNameMismatch.as_str())
            );
            true
        });
    })
    .expect("lend ends");
    assert!(!host.instance_lent_for_test(A).expect("given back"));
    let refusal = host
        .lend_and_end_for_test(&token, false, || panic!("no new lend"))
        .expect_err("held");
    assert_eq!(refusal.code(), HostCode::InstanceNotRunning.as_str());
    let release = client.request(RuntimeOperation::ReleaseLease { token });
    assert_eq!(
        client.send(&release).state(),
        RuntimeReceiptState::Completed
    );
    drop(client);
    started.close();
}

// (8) What tells nothing changes nothing. An answer without a name, one odd name the second read does not
// confirm, two different ones and a tool that does not answer: A is not held, its session and its
// availability stay, and each streak is one warning. The same silence does not let a held A go. Goes red
// when weak evidence stops an account, or frees one.
#[test]
fn emulator_name_8_a_read_that_tells_nothing_neither_holds_nor_frees() {
    let bench = Bench::bound();
    let started = bench.start(a_device(A_EMULATOR.1), b_device());
    started.host.start_emulator_watch().expect("the watch");
    let unread = || {
        started
            .observed_of_a(HostCode::EmulatorStateReadFailed)
            .len()
    };
    started.poll(1, Some(running(None, A_PORT)));
    started.poll(2, Some(running(None, A_PORT)));
    assert_eq!(unread(), 1, "one warning for the streak");
    started
        .a
        .emulator
        .script_read(running(Some(STRANGER), B_PORT));
    started.poll(3, Some(running(Some(A_EMULATOR.1), A_PORT)));
    assert_eq!(unread(), 1, "the second read told");
    started
        .a
        .emulator
        .script_read(running(Some(STRANGER), A_PORT));
    started.poll(4, Some(running(Some(ANOTHER), A_PORT)));
    assert_eq!(unread(), 2, "a new streak");
    started.poll(5, None);
    started.poll(6, None);
    assert_eq!(unread(), 3, "no answer is a streak of its own");
    assert!(started.names_told().is_empty());
    assert!(started.availability(A).0);
    assert_eq!(started.a.emulator.bound_port(), Some(A_PORT));

    started
        .a
        .emulator
        .script_read(running(Some(STRANGER), A_PORT));
    started.poll(7, Some(running(Some(STRANGER), A_PORT)));
    started.poll(8, None);
    started.poll(9, Some(running(None, A_PORT)));
    started.assert_only_a_is_held(STRANGER);
    started.close();
}

// (8, a run) The vendor's tool does not answer the read before a run: the run goes on and completes. Goes
// red when a stuck tool stops every account.
#[test]
fn emulator_name_8b_a_run_goes_on_when_the_tool_does_not_answer() {
    let root = TempDir::new().expect("tempdir");
    let state = a_device(A_EMULATOR.1);
    let package = direct_run_package(&root, &state);
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(A, instance_id(), Arc::clone(&state))),
    )
    .expect("runtime host");
    state.emulator.answer_names(ScriptedName::Silent);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let ran = send(
        &host,
        RuntimeOperation::run_contained_task(
            A,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
        6_801,
    );
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert_eq!(state.emulator.name_reads(), 1);
    assert!(state.input_count.load(Ordering::Acquire) > 0);
    host.close().expect("close the host");
}

// (9) The name is back under the number: the next poll ends the hold by itself, and in the same step the
// emulator is recognized, bound to its port under its own name, checked and available. Goes red when a
// hold waits for a person or a restart although nothing is wrong any more.
#[test]
fn emulator_name_9_the_name_that_is_back_ends_the_hold() {
    let bench = Bench::bound();
    let started = bench.start(a_device(STRANGER), b_device());
    started.assert_only_a_is_held(STRANGER);
    started.host.start_emulator_watch().expect("the watch");
    // The poll's read, the recognition claim's on its key, and the recognition's own.
    for _ in 0..2 {
        started
            .a
            .emulator
            .script_read(running(Some(A_EMULATOR.1), A_PORT));
    }
    started.poll(1, Some(running(Some(A_EMULATOR.1), A_PORT)));
    started
        .host
        .emulator_autostart_reports()
        .await_lines_for_test(
            |lines| {
                lines
                    .iter()
                    .any(|line| line.is(HostCode::EmulatorAutostartRecognized))
            },
            GATE_WAIT,
        )
        .expect("the recognition");
    assert_eq!(started.a.emulator.bound_port(), Some(A_PORT));
    assert_eq!(started.bound(A), [binding(A_EMULATOR)]);
    assert!(started.availability(A).0);
    assert!(commands(&started.a).is_empty());
    assert_eq!(started.told(HostCode::EmulatorNameMismatch).len(), 1);
    started.close();
}

// (10) A's own emulator was renamed. A self-check that names another name than the one there now is
// refused with the one read, and nothing changes; one that names it to the letter takes it: recorded as
// bound, the hold over, A checked and available, and the next start compares with the new name. A
// self-check without a name takes nothing. Goes red when a name nobody read is taken, and when the word
// is forgotten at the next start.
#[test]
fn emulator_name_10_a_person_takes_the_emulator_under_its_present_name() {
    let bench = Bench::bound();
    let started = bench.start(a_device(STRANGER), b_device());
    let host = &started.host;
    started
        .a
        .emulator
        .script_read(running(Some(STRANGER), A_PORT));
    let plain = self_check(host, None, 7_001);
    let Some(RuntimeResult::InstanceSelfChecked { selfcheck, .. }) = plain.result() else {
        panic!("a self-check: {plain:?}");
    };
    assert_eq!(
        selfcheck.failure_code.as_deref(),
        Some(HostCode::InstanceNotRunning.as_str())
    );

    let wrong = self_check(host, Some(ANOTHER), 7_002);
    assert_eq!(wrong.state(), RuntimeReceiptState::Denied, "{wrong:?}");
    assert!(
        wrong.outcome().is(HostCode::EmulatorNameNotAccepted),
        "{wrong:?}"
    );
    assert_eq!(
        wrong.outcome().value("instances"),
        Some(&json!([{"instance_index": A_EMULATOR.0, "instance_name": STRANGER}]))
    );
    started.assert_only_a_is_held(STRANGER);
    assert!(started.bound(A).is_empty());
    assert_eq!(touched(&started.a), [0; 6]);

    started
        .a
        .emulator
        .script_read(running(Some(STRANGER), A_PORT));
    let taken = self_check(host, Some(STRANGER), 7_003);
    let Some(RuntimeResult::InstanceSelfChecked { selfcheck, .. }) = taken.result() else {
        panic!("a self-check: {taken:?}");
    };
    assert_eq!(selfcheck.failure_code, None);
    let bound = started.bound(A);
    assert!(!bound.is_empty());
    assert!(
        bound
            .iter()
            .all(|bound| *bound == binding((A_EMULATOR.0, STRANGER))),
        "{bound:?}"
    );
    assert_eq!(started.a.emulator.bound_port(), Some(A_PORT));
    assert!(started.availability(A).0);
    started.close();

    let started = bench.start(a_device(STRANGER), b_device());
    assert!(started.names_told().is_empty());
    assert!(started.availability(A).0);
    started.close();

    // A stopped emulator cannot pass the self-check, but its accepted name is durable.
    let renamed = (A_EMULATOR.0, ANOTHER);
    let started = bench.start(device(renamed, None), b_device());
    started.a.emulator.script_read(stopped(ANOTHER));
    let taken = self_check(&started.host, Some(ANOTHER), 7_004);
    let Some(RuntimeResult::InstanceSelfChecked { selfcheck, .. }) = taken.result() else {
        panic!("the name was accepted: {taken:?}");
    };
    assert_eq!(
        selfcheck.failure_code.as_deref(),
        Some(HostCode::InstanceNotRunning.as_str())
    );
    assert_eq!(started.bound(A), [binding(renamed)]);
    assert!(commands(&started.a).is_empty());
    started.close();
    let started = bench.start(a_device(ANOTHER), b_device());
    assert!(started.names_told().is_empty());
    assert!(started.availability(A).0);
    started.close();
}

// (12) Every number has the emulator it had: a start records each binding once and nothing of this, asks
// for no name of its own, and polls find nothing either. Goes red when an ordinary start or poll costs or
// says anything new.
#[test]
fn emulator_name_12_nothing_is_new_while_every_name_is_the_one_it_was() {
    let bench = Bench::bound();
    let started = bench.start(a_device(A_EMULATOR.1), b_device());
    started.host.start_emulator_watch().expect("the watch");
    started.poll(1, Some(running(Some(A_EMULATOR.1), A_PORT)));
    assert!(started.names_told().is_empty());
    assert_eq!(started.bound(A), [binding(A_EMULATOR)]);
    assert_eq!(started.bound(B), [binding(B_EMULATOR)]);
    assert!(started.availability(A).0 && started.availability(B).0);
    assert!(
        started
            .observed_of_a(HostCode::EmulatorStateReadFailed)
            .is_empty()
    );
    assert_eq!(started.a.emulator.name_reads(), 0);
    assert_eq!(started.b.emulator.name_reads(), 0);
    started.close();
}

// (13) A's and B's emulators have one name: exchanged, they could not be told apart. One warning of the
// start names both instances; neither is held. Goes red when such a pair passes unsaid, or stops anything.
#[test]
fn emulator_name_13_two_emulators_of_one_name_are_said_once_and_not_held() {
    let bench = Bench::new();
    let twin = device((B_EMULATOR.0, A_EMULATOR.1), Some(B_PORT));
    let started = bench.start(a_device(A_EMULATOR.1), twin);
    assert_eq!(
        started.names_told(),
        [(
            None,
            json!({"aliases": [A, B], "instance_name": A_EMULATOR.1})
        )]
    );
    assert_eq!(started.log.told(HostCode::EmulatorNamesShared), 1);
    assert_eq!(started.bound(A), [binding(A_EMULATOR)]);
    assert!(started.availability(A).0 && started.availability(B).0);
    started.close();
}

// (14) X sleeps by its idle action, its emulator stopped and a wake owed, when a restart finds another
// emulator under its number: the wake stays kept, does not come while X is held, even once its time has
// passed, and comes after the poll that finds the name back. Goes red when the hold forgets that X was
// closed by the Runtime, so nothing wakes it any more.
#[test]
fn emulator_name_14_a_wake_owed_before_the_hold_comes_after_it() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let x = instance_id();
    let (first, _) = close_x(&root, &clock, x);
    first.close().expect("close the first host");

    clock.set_unix_ms(NOW_UNIX_MS + 1_800_000);
    let state = x_state();
    let own = state.emulator.placed();
    state.emulator.place(own.0, STRANGER);
    let host = start(&root, &clock, x, &state, false).expect("the restart");
    let after_start = head(&host);
    assert_eq!(kept_rows(&host), Some(vec![x_row(Some(WAKE_UNIX_MS))]));
    clock.set_unix_ms(WAKE_UNIX_MS);
    host.check_idle_instances_for_test(&no_plan())
        .expect("the check at the wake");
    assert!(idle_records(&host, x, after_start).is_empty(), "held");

    state.emulator.place(own.0, own.1);
    host.start_emulator_watch().expect("the watch");
    state.emulator.script_read(stopped(own.1));
    clock.advance(WATCH_INTERVAL_MS);
    host.await_emulator_watch_polls_for_test(1, GATE_WAIT)
        .expect("the poll");
    host.check_idle_instances_for_test(&no_plan())
        .expect("the check after the hold");
    assert_eq!(idle_records(&host, x, after_start), wake_records());
    assert_eq!(stops(&state), 0);
    host.close().expect("close the restarted host");
}

// (15) While another emulator has A's number, A's own may be behind any port of this machine: the adb gate
// is told that nobody knows whose such a target is, also where the last reading of the number, which is the
// other one's, gives a port or says that it stands still. B's port stays managed, and a phone on USB that is
// nobody's unmanaged. Goes red when what is read of the emulator there is taken for A's.
#[test]
fn emulator_name_15_the_adb_gate_is_told_that_no_port_is_known_to_be_another_ones() {
    let bench = Bench::bound();
    let started = bench.start(a_device(STRANGER), b_device());
    started.assert_only_a_is_held(STRANGER);
    let whose = |name: &str| {
        let asked = AskedDevice::named(name).expect("a target");
        let answer = started.host.device_ownership_for_test(asked, 0);
        answer.expect("an answer").0
    };
    let of_b = format!("127.0.0.1:{B_PORT}");
    let of_the_number = format!("127.0.0.1:{A_PORT}");
    let read = |port| {
        fake_placed_instance(started.ids[0], A_EMULATOR, port)
            .adb_endpoint()
            .cloned()
    };
    for (endpoint, state) in [
        (read(Some(A_PORT)), EmulatorRunningState::observed(true, 1)),
        (read(None), EmulatorRunningState::observed(false, 2)),
        (read(None), EmulatorRunningState::Unknown),
    ] {
        started
            .host
            .set_emulator_for_test(A, endpoint, state)
            .expect("what the number reads");
        for name in [of_the_number.as_str(), "127.0.0.1:5555", "192.0.2.7:5555"] {
            assert_eq!(whose(name), DeviceOwnership::Unknown, "{state:?}: {name}");
        }
        assert_eq!(whose(&of_b), DeviceOwnership::Managed, "{state:?}");
        assert_eq!(
            whose("TESTGATEPHONE1"),
            DeviceOwnership::Unmanaged,
            "{state:?}"
        );
    }
    started.close();
}
