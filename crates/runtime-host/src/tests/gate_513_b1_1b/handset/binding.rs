// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #513 hot slice 6 (since 0.12.200; contracts/runtime-interface.md, "A handset bound anew"): a
// handset bound to a phone, to another one or to none while the Runtime runs (`instance_rebind.rs`), on
// the bench of `gate_513_b1_1b` and its handsets'. The configuration file is the one in use throughout
// (A and B, no pause): A runs on a default fake device, B is a handset the private binding file binds as
// a test says (`To`; its two serials are made-up ones no other test module uses). The scripted reader
// answers the apply with B's change in its binding alone, and the test's backend table replaces B's entry
// as the registry does. The watch reports nothing by itself: a test hands the host its lists. A restart
// is a start of the same root with the same file and B bound as the change left it.
//
// - hot6_b1: a phone bound to B, bound to none: watched, prepared once its link is up, available; the
//   state of a restart.
// - hot6_b2: B bound to none: its kept session closed, the watch ended, both machines empty, what was
//   known of the phone gone, unavailable as an unbound handset; the state of a restart.
// - hot6_b3: B bound to another phone, or to the same one again: a new watch, nothing kept of the phone
//   before (a hot one's hold among it), A untouched; the state of a restart.
// - hot6_b4: somebody has the phone (a run, a policy run, a lease, a takeover of either mode): refused,
//   nothing changed; let go, the change is made.
// - hot6_b5: a close not confirmed keeps the phone; a fence whose cause is that its own backends did not
//   open does not, and is gone with the phone.
// - hot6_b6: under a person's pause the change is made, the pause stands and nothing is opened until its
//   resume.
// - hot6_b7: stopped after any of its steps, then a restart: the state of a restart after the whole
//   change.
// - hot6_b8: an iOS handset: no watch, its two facts, the start's preparation owed and made.
// - hot6_b9: a sample of the phone before, taken and not yet written: nothing of it is written of B.
// - hot6_b10: what is no such change is refused, nothing changed.
// - hot6_b11: the registry itself replaces the entry it holds, and no other.
// - hot6_b12: a task that waits, or is set aside, for its runs that kept failing on the phone before does so
//   no more on the new one, as after a restart; A's go on.
// - hot6_b13 (since 0.12.205): a request asked for the phone before taps there or nowhere, never on the new
//   one.

use super::super::super::gate_369_s6c::{pause, send};
use super::super::super::gate_398_rd1b::{handset_registration, last_availability};
use super::super::super::gate_479_f3a::bound_ios;
use super::*;
use actingcommand_contract::codes::DeviceSelfCheckFailure;
use actingcommand_contract::{DEVICE_BINDING_MEMBER, SchedulingPauseMode, SchedulingPauseReason};

const SERIAL_ONE: &str = "TESTSERIAL0520";
const SERIAL_OTHER: &str = "TESTSERIAL0521";
/// The settle wait of a link back at `device`.
const SETTLE_MS: u64 = 3_000;
/// The availability of an unbound handset, and of one whose self-check is still to be made.
const UNBOUND: &str = "device_link:unbound";
const UNCHECKED: &str = "backend_selfcheck:unchecked";

/// What the private binding file binds B to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum To {
    Nothing,
    One,
    Other,
    /// B an iOS handset, bound to no phone and to one.
    NoIphone,
    Iphone,
}

impl To {
    fn endpoint(self) -> HandsetEndpoint {
        match self {
            Self::Nothing => HandsetEndpoint::Unbound,
            Self::One => bound(B, SERIAL_ONE),
            Self::Other => bound(B, SERIAL_OTHER),
            Self::NoIphone => HandsetEndpoint::Ios(None),
            Self::Iphone => bound_ios(),
        }
    }
}

/// A backend table that replaces B's entry by one bound as the private binding file binds it now.
struct Rebinder {
    provider: Arc<FakeProvider>,
    to: Mutex<To>,
    replaced: Mutex<Vec<String>>,
}

impl InstanceRegistry for Rebinder {
    fn stage_instance(&self, spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        panic!("no instance is added: {}", spec.alias())
    }

    fn register_staged(&self, staged: StagedInstance) -> RuntimeHostResult<()> {
        panic!("no instance is added: {}", staged.alias())
    }

    fn discover_for_change(&self) -> Result<MumuDiscoveryReport, Box<InstanceDiscoveryFailure>> {
        panic!("nothing is discovered")
    }

    fn retire_registered(&self, alias: &str, _instance_id: InstanceId) -> RuntimeHostResult<()> {
        panic!("no instance is removed: {alias}")
    }

    fn stage_replacement(&self, spec: InstanceSpec) -> RuntimeHostResult<StagedInstance> {
        let to = *self.to.lock().expect("the binding");
        Ok(StagedInstance::for_test(
            spec.alias(),
            spec.instance_id(),
            resolved_handset(spec.alias(), spec.instance_id(), to.endpoint()),
        ))
    }

    fn replace_registered(&self, staged: StagedInstance) -> RuntimeHostResult<()> {
        self.provider
            .replace_resolution(staged.alias(), staged.resolved().clone());
        self.replaced
            .lock()
            .expect("the replaced entries")
            .push(staged.alias().to_owned());
        Ok(())
    }
}

/// The fake provider of A and B, B bound to `to`.
fn provider_of(
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    watches: &Arc<FakeLinkWatches>,
    handset: &Arc<FakeHandset>,
    to: To,
) -> FakeProvider {
    provider(ids, states, false)
        .with_resolved_for(B, resolved_handset(B, ids[1], to.endpoint()))
        .with_link_watch(Arc::clone(watches))
        .with_handset(B, Arc::clone(handset))
}

/// The reader's answer for the file in use beside which B's row alone differs.
fn binding_change(state_root: &Path, ids: [InstanceId; 3]) -> AppliedConfiguration {
    AppliedConfiguration {
        candidate: ReassembledCandidate {
            config_sha256: IN_USE.to_owned(),
            kind: InstanceChangeKind::Change,
            instance: Some((B.to_owned(), ids[1])),
            changed_members: vec![DEVICE_BINDING_MEMBER.to_owned()],
            manifest: manifest(&ids[..2]),
            discovery_bound: BTreeSet::new(),
            added_binding: None,
        },
        host: file_settings(
            RuntimeHostConfig::new(state_root, SALT),
            state_root,
            ids,
            false,
        ),
        added: Some(AddedInstance::Registered(spec_of(B, ids[1]))),
        application_id: None,
    }
}

/// A Runtime on the file in use, B a handset.
struct Running {
    root: TempDir,
    ids: [InstanceId; 3],
    states: [Arc<FakeState>; 3],
    watches: Arc<FakeLinkWatches>,
    handset: Arc<FakeHandset>,
    clock: Arc<ManualRuntimeClock>,
    host: RuntimeHost,
    reader: Arc<FileReader>,
    table: Arc<Rebinder>,
}

impl Running {
    /// A start with B bound to `to`.
    fn start(to: To) -> Self {
        Self::start_at(
            [(); 3].map(|()| instance_id()),
            to,
            POLICY_NOW_UNIX_MS,
            None,
        )
    }

    /// [`Self::start`] of instances `ids` on a manual clock that stands at `now_unix_ms`.
    fn start_at(
        ids: [InstanceId; 3],
        to: To,
        now_unix_ms: u64,
        installation: Option<&Path>,
    ) -> Self {
        let root = TempDir::new().expect("tempdir");
        let states = devices();
        let watches = Arc::<FakeLinkWatches>::default();
        let handset = Arc::<FakeHandset>::default();
        let clock = Arc::new(ManualRuntimeClock::new(now_unix_ms, 0));
        let provider = Arc::new(provider_of(ids, &states, &watches, &handset, to));
        let state_root = root.path().to_path_buf();
        let reader = FileReader::new(Box::new(move || Ok(binding_change(&state_root, ids))));
        let table = Arc::new(Rebinder {
            provider: Arc::clone(&provider),
            to: Mutex::new(to),
            replaced: Mutex::new(Vec::new()),
        });
        let offered: Arc<dyn InstanceRegistry> = Arc::clone(&table) as Arc<dyn InstanceRegistry>;
        let provider: Arc<dyn ExecutionBackendProvider> = provider;
        let on_clock: Arc<ManualRuntimeClock> = Arc::clone(&clock);
        let settings = file_settings(config(&root), root.path(), ids, false)
            .with_instance_reassembler(Arc::clone(&reader) as Arc<dyn InstanceReassembler>)
            .with_runtime_clock(on_clock);
        let settings = match installation {
            Some(root) => settings.with_installation_root(root),
            None => settings,
        };
        let host = RuntimeHost::start_with_provider(settings, move |startup| {
            startup.offer_instance_registry(offered);
            Ok(provider)
        })
        .expect("the host starts");
        Self {
            root,
            ids,
            states,
            watches,
            handset,
            clock,
            host,
            reader,
            table,
        }
    }

    /// The private binding file binds B to `to` now, and the apply of it is asked: its receipt and the
    /// outcome of its refusal.
    fn ask_to_bind(&self, to: To) -> (RuntimeReceipt, Option<Outcome>, RequestId) {
        *self.table.to.lock().expect("the binding") = to;
        apply(&self.host, IN_USE, None)
    }

    /// B bound to `to`: the apply completes with B's change in its binding alone, B's entry replaced and
    /// the two files the ones in use.
    fn binds(&self, to: To) {
        let (receipt, outcome, _) = self.ask_to_bind(to);
        assert!(outcome.is_none(), "{to:?}: {outcome:?}");
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{to:?}: {receipt:?}"
        );
        assert!(receipt.terminal().is_some(), "command.validated");
        assert_eq!(
            receipt.result(),
            Some(&RuntimeResult::InstanceChangeApplied {
                change: actingcommand_contract::InstanceChange {
                    dry_run: false,
                    config_sha256: IN_USE.to_owned(),
                    kind: InstanceChangeKind::Change,
                    instance_alias: Some(B.to_owned()),
                    instance_id: Some(self.ids[1]),
                    changed_members: vec![DEVICE_BINDING_MEMBER.to_owned()],
                    paused_tasks: Vec::new(),
                    device: None,
                },
            })
        );
        assert_eq!(
            self.table
                .replaced
                .lock()
                .expect("the replaced entries")
                .last()
                .map(String::as_str),
            Some(B)
        );
        assert_eq!(
            self.reader
                .adopted
                .lock()
                .expect("the adoptions")
                .last()
                .map(String::as_str),
            Some(IN_USE)
        );
        assert!(self.host.fatal_error().expect("runtime health").is_none());
    }

    /// B bound to `to` is refused with `expected` naming `alias`: its request recorded as its command,
    /// `command.received` and `command.rejected` alone, no session closed, no watch opened or stopped, no
    /// entry replaced, no file taken in use, and the summary as it was. The refusal.
    #[track_caller]
    fn refuses(
        &self,
        to: To,
        expected: InstanceChangeProblem,
        alias: &str,
        label: &str,
    ) -> Outcome {
        let before = summary(&self.host);
        let (watched, closes) = (self.opened(), self.closes());
        let replaced = self.replaced();
        let adopted = self.reader.adopted.lock().expect("the adoptions").len();
        let (receipt, outcome, request_id) = self.ask_to_bind(to);
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Denied,
            "{label}: {receipt:?}"
        );
        assert_eq!(problem(outcome.clone()), expected.as_str(), "{label}");
        assert_refusal_records_alone(&self.host, request_id, label);
        assert_eq!(summary(&self.host), before, "{label}: nothing changes");
        assert_eq!((self.opened(), self.closes()), (watched, closes), "{label}");
        assert_eq!(self.replaced(), replaced, "{label}");
        assert_eq!(
            self.reader.adopted.lock().expect("the adoptions").len(),
            adopted,
            "{label}"
        );
        let outcome = outcome.expect("the refusal's outcome");
        assert_eq!(outcome_str(&outcome, "alias"), Some(alias), "{label}");
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        outcome
    }

    fn replaced(&self) -> usize {
        self.table
            .replaced
            .lock()
            .expect("the replaced entries")
            .len()
    }

    /// How many watches were opened and stopped.
    fn opened(&self) -> (usize, usize) {
        (self.watches.opened(), self.watches.stopped())
    }

    /// How often B's capture backend was closed.
    fn closes(&self) -> usize {
        self.states[1].capture_close_count.load(Ordering::SeqCst)
    }

    /// Whether B is available, and what says so.
    fn availability(&self) -> (bool, String) {
        let events = self
            .host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("ledger events");
        last_availability(&events, B)
    }

    /// The device each `runtime.instance_bound` of B names, by its fingerprint, in ledger order.
    fn bound_devices(&self) -> Vec<Option<String>> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::RuntimeInstanceBound),
                ..EventQuery::default()
            })
            .expect("the binding records")
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::InstanceBound(binding))
                    if binding.instance_alias() == B =>
                {
                    Some(
                        binding
                            .device()
                            .and_then(|device| device.fingerprint())
                            .map(|fingerprint| fingerprint.as_str().to_owned()),
                    )
                }
                _ => None,
            })
            .collect()
    }

    /// The machines that watch and sample the handsets have those of `handsets`.
    #[track_caller]
    fn watched(&self, handsets: &[&str]) {
        let state = summary(&self.host);
        assert_eq!(state.link_handsets, aliases(handsets), "{state:?}");
        assert_eq!(state.state_handsets, aliases(handsets), "{state:?}");
    }

    /// The running watch lists B at `device` and the settle wait passes.
    fn link_up(&self) {
        list(&self.host, &[(B, DeviceLinkState::Device)]);
        self.clock.advance(SETTLE_MS);
        self.host.device_link_tick_for_test().expect("tick");
    }

    /// B's link comes up: its restore prepares it once, and B is available.
    fn comes_back(&self) {
        let restored = || records_of(&self.host, HostCode::DeviceLinkRestored, B).len();
        let (before, opened) = (restored(), opens(&self.states[1]));
        self.link_up();
        wait_until(GATE_WAIT, || restored() == before + 1);
        assert!(opens(&self.states[1]) > opened, "B's backends were opened");
        assert_eq!(
            link_of(&self.host, self.ids[1]),
            link_state(DeviceLinkState::Device)
        );
        assert!(self.availability().0, "{:?}", self.availability());
        assert!(self.host.fatal_error().expect("runtime health").is_none());
    }

    /// Closes the host and starts the same root with the same file, B bound to `to`: the summary that
    /// start leaves, and the one the host left.
    fn restarted(self, to: To) -> (InstanceStateSummary, InstanceStateSummary) {
        let left = summary(&self.host).without_pause_revisions();
        self.host.close().expect("close the host");
        let again = restarted_state(
            &self.root,
            self.ids,
            &self.states,
            &self.watches,
            &self.handset,
            &self.clock,
            to,
        );
        (again, left)
    }
}

/// The summary a start of `root` with the file in use leaves, B bound to `to`; the host closed again.
fn restarted_state(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    watches: &Arc<FakeLinkWatches>,
    handset: &Arc<FakeHandset>,
    clock: &Arc<ManualRuntimeClock>,
    to: To,
) -> InstanceStateSummary {
    let on_clock: Arc<ManualRuntimeClock> = Arc::clone(clock);
    let host = RuntimeHost::start(
        file_settings(config(root), root.path(), ids, false).with_runtime_clock(on_clock),
        Arc::new(provider_of(ids, states, watches, handset, to)),
    )
    .expect("the restart of the two files");
    let state = summary(&host).without_pause_revisions();
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
    state
}

fn unavailable(source: &str) -> (bool, String) {
    (false, source.to_owned())
}

// (1) B, a handset bound to no phone: no watch, unavailable as an unbound one. A phone is bound to it: the
// change's record names the phone's fingerprint, a watch is opened, both machines have B, and B, under no
// pause, waits for its self-check, with nothing opened yet. Its link up, B is prepared and available. A
// restart with the binding leaves the same state.
#[test]
fn hot6_b1_a_phone_bound_to_an_unbound_handset_is_watched_and_prepared() {
    use actingcommand_contract::{
        CONFIG_OVERRIDES_FACT_KEY, CONFIG_SELECTION_FACT_KEY, HandsetBindingExpectation,
        HandsetBindingFile, HandsetBindingTarget, Initiator, RuntimeChannel, SecretField,
        SecretFingerprinter, handset_registry_sha256,
    };
    use actingcommand_ledger::Sha256SecretFingerprinter;

    let running = Running::start(To::Nothing);
    assert_eq!(running.availability(), unavailable(UNBOUND));
    assert_eq!(running.opened(), (0, 0));
    running.watched(&[]);
    let opened = opens(&running.states[1]);

    running.binds(To::One);
    assert_eq!(running.opened(), (1, 0));
    running.watched(&[B]);
    assert_eq!(running.availability(), unavailable(UNCHECKED));
    assert_eq!(opens(&running.states[1]), opened, "nothing opened yet");
    assert!(summary(&running.host).instance_pauses.is_empty());
    let bound_to = running.bound_devices();
    assert!(
        matches!(bound_to.as_slice(), [None, Some(_)]),
        "{bound_to:?}"
    );

    running.comes_back();
    assert!(records_of(&running.host, HostCode::DeviceLinkWaiting, B).is_empty());
    let (restarted, applied) = running.restarted(To::One);
    assert_eq!(restarted, applied);

    // The guarded form takes its evidence from the same host's reads. Give the other
    // physical instance its explicit endpoint too, as the daemon does at startup.
    let installation = super::super::super::gate_453_s11::installation_root();
    let running = Running::start_at(
        [(); 3].map(|()| instance_id()),
        To::Nothing,
        POLICY_NOW_UNIX_MS,
        Some(installation.path()),
    );
    let host = &running.host;
    let other = running
        .table
        .provider
        .resolve(A)
        .expect("A")
        .with_adb_endpoint(ResolvedAdbEndpoint::new("127.0.0.1", 16384, false));
    host.replace_instance_endpoint_for_test(A, other.adb_endpoint().cloned())
        .expect("A's endpoint");
    running.table.provider.replace_resolution(A, other);
    let lab = |operation| send(host, operation, 5181);
    let channel = lab(RuntimeOperation::BindChannel {
        channel: RuntimeChannel::Lab,
        via: None,
        initiator: Some(Initiator::LabCli.into()),
    });
    assert_eq!(channel.state(), RuntimeReceiptState::Completed);
    let status = lab(RuntimeOperation::status_with_handset_bindings());
    let Some(RuntimeResult::Status { status }) = status.result() else {
        panic!("registry");
    };
    let rows = status.handset_bindings().expect("bindings");
    let [source] = rows else {
        panic!("B is the sole handset");
    };
    let facts = lab(RuntimeOperation::runtime_fact_snapshot());
    let Some(RuntimeResult::RuntimeFactSnapshot {
        snapshot,
        config_version: Some(version),
        ..
    }) = facts.result()
    else {
        panic!("settings");
    };
    let observed = |key: &str| {
        snapshot
            .records
            .iter()
            .find(|record| record.key == key)
            .map(|record| record.observed_at_unix_ms)
    };
    let key = Sha256SecretFingerprinter::new(SALT)
        .expect("fingerprinter")
        .fingerprint(SecretField::DeviceSerial, SERIAL_ONE)
        .expect("phone");
    let expected = HandsetBindingExpectation {
        owner_epoch: status.owner_epoch(),
        selection_observed_at_unix_ms: observed(CONFIG_SELECTION_FACT_KEY).expect("selection"),
        overrides_observed_at_unix_ms: observed(CONFIG_OVERRIDES_FACT_KEY),
        config_version: *version,
        registry_sha256: handset_registry_sha256(rows),
        source: source.clone(),
        target: HandsetBindingTarget::Bind {
            device_key: key.as_str().to_owned(),
        },
        previous_file: HandsetBindingFile::Absent,
        candidate_sha256: "34".repeat(32),
        stage_ms: None,
    };
    let operation = |dry_run: bool| RuntimeOperation::ApplyInstanceChange {
        config_sha256: IN_USE.to_owned(),
        part: None,
        dry_run,
        with_device: false,
        with_paused_tasks: false,
        expected_group_binding: None,
        expected_binding: Some(Box::new(HandsetBindingExpectation {
            stage_ms: dry_run.then_some(1),
            ..expected.clone()
        })),
    };
    *running.table.to.lock().expect("another phone") = To::Other;
    let refused = lab(operation(false));
    assert_eq!(refused.state(), RuntimeReceiptState::Denied);
    assert_refusal_records_alone(host, refused.request_id(), "wrong phone");
    *running.table.to.lock().expect("the phone") = To::One;
    let direct = send(host, operation(false), 5182);
    assert_eq!(direct.state(), RuntimeReceiptState::Denied);
    let guard = host.instance_admission_for_test(B).expect("admission");
    let busy = guard.lock().expect("in use");
    assert_eq!(lab(operation(true)).state(), RuntimeReceiptState::Denied);
    drop(busy);
    let preview = lab(operation(true));
    assert_eq!(
        preview.state(),
        RuntimeReceiptState::Completed,
        "{preview:?}"
    );
    assert!(preview.terminal().is_none());
    assert!(of_request(host, preview.request_id()).is_empty());
    assert_eq!(running.replaced(), 0);
    assert_eq!(running.opened(), (0, 0));
    let applied = lab(operation(false));
    assert_eq!(
        applied.state(),
        RuntimeReceiptState::Completed,
        "{applied:?}"
    );
    assert!(applied.terminal().is_some());
    let evidence = of_request(host, applied.request_id());
    for kind in [EventType::CommandReceived, EventType::CommandValidated] {
        let mut events = evidence.iter().filter(|event| event.event_type() == kind);
        let event = events.next().expect("the original request");
        assert_eq!(event.links().instance_id(), Some(&running.ids[1]));
        assert!(events.next().is_none());
    }
    assert_eq!(
        running.bound_devices(),
        [None, Some(key.as_str().to_owned())]
    );
    assert_eq!(running.replaced(), 1);
    assert_eq!(lab(operation(true)).state(), RuntimeReceiptState::Denied);
    assert_eq!(running.replaced(), 1, "no stale confirmation");
    running.host.close().expect("close the host");
}

// (2) B bound to a phone, its link up, a session kept after a person's observation. Bound to none: the
// session is closed once, the watch ends with its only handset, neither machine has B, no fact of its
// link is kept, and B is unavailable as an unbound handset. A restart leaves the same state.
#[test]
fn hot6_b2_a_handset_bound_to_no_phone_any_more_lets_it_go_at_once() {
    let running = Running::start(To::One);
    let (host, b) = (&running.host, running.ids[1]);
    list(host, &[(B, DeviceLinkState::Device)]);
    assert!(running.availability().0);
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
    let closes = running.closes();

    running.binds(To::Nothing);
    assert_eq!(running.closes(), closes + 1, "the session B kept");
    assert_eq!(running.opened(), (1, 1), "the watch ended with B");
    running.watched(&[]);
    assert_eq!(running.availability(), unavailable(UNBOUND));
    let facts = instance_facts(host, b);
    for key in [DEVICE_LINK, "device.connected"] {
        assert_eq!(fact(&facts, key), None, "{key}");
    }
    assert!(
        !facts
            .iter()
            .any(|record| record.key.starts_with("backend.selfcheck.")),
        "{facts:?}"
    );
    let bound_to = running.bound_devices();
    assert!(
        matches!(bound_to.as_slice(), [Some(_), None]),
        "{bound_to:?}"
    );
    let (restarted, applied) = running.restarted(To::Nothing);
    assert_eq!(restarted, applied);
}

// (3) B bound to a phone that is hot, its thermal hold entered. Bound to another phone, a cool one, or to
// the same one again: a watch that lists it is opened before the old one is stopped, nothing known of the
// phone before is kept, and B waits for its self-check under no hold. Its link up, it is prepared and
// available. A is not opened, closed or withheld for it. A restart leaves the same state.
#[test]
fn hot6_b3_a_handset_bound_to_another_phone_keeps_nothing_of_the_one_before() {
    for to in [To::Other, To::One] {
        let running = Running::start(To::One);
        let (host, b) = (&running.host, running.ids[1]);
        list(host, &[(B, DeviceLinkState::Device)]);
        running.handset.script(|state| state.thermal_status = 3);
        host.device_state_sample_for_test().expect("a sample");
        assert!(!running.availability().0, "{to:?}: a hot phone holds B");
        assert!(fact(&instance_facts(host, b), "device.thermal").is_some());
        running.handset.script(|state| state.thermal_status = 0);
        let of_a = opens(&running.states[0]);

        running.binds(to);
        assert_eq!(
            running.watches.log(),
            [
                FakeWatchStep::Opened(1),
                FakeWatchStep::Opened(2),
                FakeWatchStep::Stopped(1)
            ],
            "{to:?}"
        );
        running.watched(&[B]);
        assert_eq!(running.availability(), unavailable(UNCHECKED), "{to:?}");
        let facts = instance_facts(host, b);
        for key in [
            DEVICE_LINK,
            "device.connected",
            "device.thermal",
            "device.battery",
            "device.screen",
        ] {
            assert_eq!(fact(&facts, key), None, "{to:?}: {key}");
        }
        let bound_to = running.bound_devices();
        let [Some(before), Some(after)] = bound_to.as_slice() else {
            panic!("{to:?}: two bindings: {bound_to:?}");
        };
        assert_eq!(before == after, to == To::One);

        running.comes_back();
        assert_eq!(opens(&running.states[0]), of_a, "{to:?}: A is not touched");
        let (restarted, applied) = running.restarted(to);
        assert_eq!(restarted, applied, "{to:?}");
    }
}

/// A takeover's hold and its deadline, on a manual clock that stands at 1 000.
const TAKEOVER: &str = "lab-takeover-3601000";
const TAKEOVER_ENDS: u64 = 3_601_000;

// (4) B bound to a phone somebody has: a contained run, a policy run, a client's lease, a takeover, normal
// and realtime. Bound to another phone or to none, each is refused `instance_not_quiet` naming B, the
// takeover's hold with its deadline, and nothing changes. The takeover handed back, B is let go.
#[test]
fn hot6_b4_a_phone_somebody_has_is_neither_changed_nor_let_go() {
    let running = Running::start_at([(); 3].map(|()| instance_id()), To::One, 1_000, None);
    let (host, b) = (&running.host, running.ids[1]);
    let not_quiet = |label: &str| {
        [To::Other, To::Nothing].map(|to| {
            running.refuses(
                to,
                InstanceChangeProblem::InstanceNotQuiet,
                B,
                &format!("{label}, {to:?}"),
            )
        })
    };
    host.hold_contained_run_for_test(b, true)
        .expect("a contained run");
    not_quiet("a contained run");
    host.hold_contained_run_for_test(b, false)
        .expect("no contained run");
    host.hold_policy_run_for_test(b, true)
        .expect("a policy run");
    not_quiet("a policy run");
    host.hold_policy_run_for_test(b, false)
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
    for realtime in [true, false] {
        host.write_realtime_takeover_for_test(B, &hold, realtime)
            .expect("the takeover's mode");
        for refusal in not_quiet(if realtime {
            "a realtime takeover"
        } else {
            "a takeover"
        }) {
            assert_eq!(outcome_str(&refusal, "hold_reason"), Some(TAKEOVER));
            assert_eq!(
                refusal.value("due_at_unix_ms").and_then(Value::as_u64),
                Some(TAKEOVER_ENDS)
            );
        }
    }
    let handed_back = resume(host, instance_scope(B), 5701);
    assert_eq!(
        handed_back.state(),
        RuntimeReceiptState::Completed,
        "{handed_back:?}"
    );
    running.binds(To::Nothing);
    assert_eq!(running.availability(), unavailable(UNBOUND));
    running.host.close().expect("close the host");
}

// (5) A close of B's own that was not confirmed keeps its phone: bound to another one or to none, B is
// refused `instance_not_quiet`, its fence the cause, and nothing changes. A B fenced because its capture
// did not open on its phone, waiting for a person, is bound to another phone: the fence is gone with the
// phone, and B is prepared and available.
#[test]
fn hot6_b5_a_close_not_confirmed_keeps_the_phone_and_a_failed_open_does_not() {
    use super::super::super::gate_403::status_fence;

    let running = Running::start(To::One);
    // The fence's ladder waits, so that nothing lifts the fence and nothing else has the phone.
    running
        .host
        .suspend_member_performance_for_test(B, true, true)
        .expect("B's ladders wait for the performance release");
    running
        .host
        .fence_instance_unconfirmed_for_test(B)
        .expect("B's close is not confirmed");
    for to in [To::Other, To::Nothing] {
        let refusal = running.refuses(
            to,
            InstanceChangeProblem::InstanceNotQuiet,
            B,
            "a close not confirmed",
        );
        assert!(
            refusal
                .causes()
                .iter()
                .any(|link| link.outcome().is(HostCode::InstanceResourcesFenced)),
            "{to:?}: {refusal:?}"
        );
    }
    drop(running);

    let running = Running::start(To::One);
    let (host, b) = (&running.host, running.ids[1]);
    list(host, &[(B, DeviceLinkState::Device)]);
    // A ladder waiting for performance release can still queue ahead of the close.
    // Let this fence go straight to a person, without disabling the link's own restore.
    let (set, _, _) = ask(
        host,
        RuntimeOperation::ConfigureSettings {
            changes: vec![ConfigSettingChange {
                key: instance_key(&id_text(b), STUCK_RECOVERY),
                value: Some(json!(false)),
            }],
            expected_version: None,
        },
    );
    assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");
    assert!(
        !host
            .stuck_recovery_for_test(b)
            .expect("B's settings")
            .enabled
    );
    host.fence_instance_awaiting_person_for_test(
        B,
        DeviceSelfCheckFailure::CaptureBackendOpenFailed.code(),
    )
    .expect("B's capture did not open");
    let fence = status_fence(host, B).expect("B still has the failed-open fence");
    assert_eq!(
        fence.cause,
        DeviceSelfCheckFailure::CaptureBackendOpenFailed.code()
    );
    assert!(
        fence.awaiting_person && fence.person_wait.is_some(),
        "{fence:?}"
    );
    assert!(
        host.holds_device_session_for_test(B)
            .expect("B's old session"),
        "the change has a session to close"
    );
    assert_eq!(
        host.instance_claims_for_test(B).expect("B's claims"),
        (None, Vec::new()),
        "no holder or queued claim before the change"
    );
    running.binds(To::Other);
    assert!(status_fence(host, B).is_none());
    running.comes_back();
    running.host.close().expect("close the host");
}

// (6) B under a person's pause, which has no deadline: the change is made and the pause stands. The link of
// the phone B has now comes up and nothing of B is opened while the pause holds it; its resume prepares
// it, and B is available.
#[test]
fn hot6_b6_a_paused_handset_is_bound_and_left_alone_until_its_resume() {
    let running = Running::start(To::One);
    let host = &running.host;
    let paused = pause(host, instance_scope(B), 5711);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let held = summary(host).instance_pauses;
    let opened = opens(&running.states[1]);

    running.binds(To::Other);
    assert_eq!(summary(host).instance_pauses, held, "the pause stands");
    running.link_up();
    wait_until(GATE_WAIT, || {
        host.device_link_waits_out_a_pause_for_test(running.ids[1])
            .expect("the link's machine")
    });
    assert_eq!(opens(&running.states[1]), opened, "nothing of B was opened");
    assert_eq!(running.availability(), unavailable(UNCHECKED));

    let resumed = resume(host, instance_scope(B), 5712);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    assert!(opens(&running.states[1]) > opened, "its resume opened B");
    assert!(running.availability().0, "{:?}", running.availability());
    assert!(host.fatal_error().expect("runtime health").is_none());
    running.host.close().expect("close the host");
}

// (7) The change stopped after each of its steps, from its first record to the handset's joining of the
// watch: the Runtime halts, and a start of the same root with the same two files leaves the state of a
// restart after the whole change, for a B bound to another phone, to a first one and to none.
#[test]
fn hot6_b7_a_change_stopped_after_any_step_restarts_to_the_whole_changes_state() {
    let ids = [(); 3].map(|()| instance_id());
    for (from, to) in [
        (To::One, To::Other),
        (To::Nothing, To::One),
        (To::One, To::Nothing),
    ] {
        let whole = Running::start_at(ids, from, POLICY_NOW_UNIX_MS, None);
        whole.binds(to);
        let reference = rootless(whole.restarted(to).0);
        for step in [
            ApplyStep::Bound,
            ApplyStep::Configured,
            ApplyStep::InEffect,
            ApplyStep::Adopted,
            ApplyStep::Joined,
        ] {
            let label = format!("{from:?} to {to:?}, {step:?}");
            let running = Running::start_at(ids, from, POLICY_NOW_UNIX_MS, None);
            running
                .host
                .stop_apply_after_for_test(Some(step))
                .expect("arm the stop");
            let (receipt, _, _) = running.ask_to_bind(to);
            assert_eq!(
                receipt.state(),
                RuntimeReceiptState::Failed,
                "{label}: {receipt:?}"
            );
            assert!(
                running
                    .host
                    .fatal_error()
                    .expect("runtime health")
                    .is_some(),
                "{label}"
            );
            assert!(running.host.close().is_err(), "{label}: the Runtime halted");
            let again = restarted_state(
                &running.root,
                ids,
                &running.states,
                &running.watches,
                &running.handset,
                &running.clock,
                to,
            );
            assert_eq!(rootless(again), reference, "{label}");
        }
    }
}

// (8) B an iOS handset bound to no phone, which no watch sees and no sampler reads. A phone bound to it:
// its fact says so, it is owed the preparation of a start, and the sweep makes it. Bound to none again:
// the fact says that. No watch is ever opened.
#[test]
fn hot6_b8_an_ios_handset_is_bound_prepared_and_let_go_without_a_watch() {
    let running = Running::start(To::NoIphone);
    let (host, b) = (&running.host, running.ids[1]);
    let is_bound = || fact(&instance_facts(host, b), "device.bound");
    assert_eq!(is_bound(), Some(ContractFactValue::Boolean(false)));
    let opened = opens(&running.states[1]);

    running.binds(To::Iphone);
    assert_eq!(is_bound(), Some(ContractFactValue::Boolean(true)));
    host.queue_members_after_device_hold_for_test()
        .expect("the sweep's step");
    wait_until(GATE_WAIT, || opens(&running.states[1]) > opened);
    wait_until(GATE_WAIT, || running.availability().0);
    running.watched(&[]);

    // A window opened on the phone (0.12.205; while work holds it, so that nothing is asked of it) goes
    // with its binding, as an Android handset's does.
    #[cfg(windows)]
    let (watcher, window) = {
        use crate::tests::gate_live_view_s2::{connection, longest_lease, open_of};

        let watcher = IdentifierIssuer::new().expect("the window's client");
        let mut granted = None;
        wait_until(GATE_WAIT, || {
            let holder = watcher.mint_holder_id().expect("holder");
            let (held, _, _) = ask(host, RuntimeOperation::acquire_lease(B, holder));
            if let Some(RuntimeResult::LeaseGranted { token }) = held.result() {
                granted = Some(token.clone());
            }
            granted.is_some()
        });
        let window = open_of(
            host,
            &watcher,
            connection(5_135),
            B,
            actingcommand_contract::LiveViewRequest {
                window_for: Some(b),
                ios_window: true,
                ..longest_lease()
            },
        );
        let token = granted.expect("the lease on B");
        let (released, _, _) = ask(host, RuntimeOperation::ReleaseLease { token });
        assert_eq!(
            released.state(),
            RuntimeReceiptState::Completed,
            "{released:?}"
        );
        (watcher, window)
    };

    // The preparation lets its lease go after it wrote what it found: refused until then, asked again.
    wait_until(GATE_WAIT, || {
        let (receipt, _, _) = running.ask_to_bind(To::NoIphone);
        receipt.state() == RuntimeReceiptState::Completed
    });
    #[cfg(windows)]
    assert_eq!(
        crate::tests::gate_live_view_s2::status_of(
            host,
            &watcher,
            crate::tests::gate_live_view_s2::connection(5_135),
            window.view_id,
        )
        .end,
        Some(actingcommand_contract::LiveViewEnd::InstanceRemoved)
    );
    assert_eq!(is_bound(), Some(ContractFactValue::Boolean(false)));
    assert_eq!(running.availability(), unavailable(UNBOUND));
    assert_eq!(running.opened(), (0, 0));
    assert!(host.fatal_error().expect("runtime health").is_none());
    running.host.close().expect("close the host");
}

// (9) A sample read B's phone, a hot one, and before it writes any of that B is bound to another. Nothing
// of the sample is written of B, no hold and no fact, and the sample ends well.
#[test]
fn hot6_b9_a_sample_of_the_phone_before_is_not_written_of_the_new_one() {
    let running = Running::start(To::One);
    let (host, b) = (&running.host, running.ids[1]);
    list(host, &[(B, DeviceLinkState::Device)]);
    running.handset.script(|state| state.thermal_status = 3);
    let (reached, taken) = mpsc::channel();
    let (go_on, gone_on) = mpsc::channel::<()>();
    host.run_at_membership_point_for_test(
        MembershipPoint::SampleTaken,
        Box::new(move || {
            reached.send(()).expect("the point is reached");
            gone_on.recv_timeout(GATE_WAIT).expect("the sample goes on");
        }),
    )
    .expect("arm the point");
    let sampled = thread::scope(|scope| {
        let sampling = scope.spawn(|| host.device_state_sample_for_test());
        taken.recv_timeout(GATE_WAIT).expect("the sample was taken");
        running.binds(To::Other);
        go_on.send(()).expect("the sample waits");
        sampling.join().expect("the sample's thread")
    });
    sampled.expect("the sample ends well");
    assert_eq!(fact(&instance_facts(host, b), "device.thermal"), None);
    assert_eq!(running.availability(), unavailable(UNCHECKED));
    running.handset.script(|state| state.thermal_status = 0);
    running.comes_back();
    running.host.close().expect("close the host");
}

// (10) What is no handset bound anew is refused `unsupported_change` naming the instance, nothing changed:
// a binding of the other device system, a change without B's registration, and one of A, no handset.
#[test]
fn hot6_b10_what_is_no_handset_bound_anew_is_refused() {
    let running = Running::start(To::One);
    let unsupported = |to: To, alias: &str, label: &str| {
        running.refuses(to, InstanceChangeProblem::UnsupportedChange, alias, label)
    };
    unsupported(To::Iphone, B, "the other device system");
    type Changed = fn(&mut AppliedConfiguration, [InstanceId; 3]);
    let cases: [(&str, &str, Changed); 2] = [
        ("no registration", B, |change, _| change.added = None),
        ("no handset", A, |change, ids| {
            change.candidate.instance = Some((A.to_owned(), ids[0]));
            change.added = Some(AddedInstance::Registered(spec_of(A, ids[0])));
        }),
    ];
    for (label, alias, changed) in cases {
        let (state_root, ids) = (running.root.path().to_path_buf(), running.ids);
        running.reader.answer(Box::new(move || {
            let mut change = binding_change(&state_root, ids);
            changed(&mut change, ids);
            Ok(change)
        }));
        unsupported(To::Other, alias, label);
    }
    running.host.close().expect("close the host");
}

// (11) The registry the daemon hands over, holding B bound to no phone: B's entry staged with a phone
// changes nothing, and in its place B resolves as bound to it. An alias it does not hold, and B under
// another id, cannot be staged; what another table staged replaces nothing.
#[test]
fn hot6_b11_the_registry_replaces_the_entry_it_holds_and_no_other() {
    let id = instance_id();
    let registry =
        ExecutionBackendRegistry::new([handset_registration(B, id, To::Nothing.endpoint())])
            .expect("the registry of B");
    let spec = |alias: &str, id: InstanceId| {
        InstanceSpec::real(handset_registration(alias, id, To::One.endpoint()))
    };
    let is_bound = || {
        let resolved = registry.resolve(B).expect("B is registered");
        resolved
            .adb_endpoint()
            .and_then(actingcommand_execution_kernel::ResolvedInstanceEndpoint::bound)
            .and_then(actingcommand_execution_kernel::ResolvedAdbEndpoint::handset)
            .map(HandsetEndpoint::is_bound)
    };
    let staged = registry
        .stage_replacement(spec(B, id))
        .expect("B's entry is staged");
    assert_eq!(is_bound(), Some(false), "staged alone, it changes nothing");
    registry
        .replace_registered(staged)
        .expect("B's entry is replaced");
    assert_eq!(is_bound(), Some(true));

    for (alias, id) in [(C, id), (B, instance_id())] {
        assert!(
            registry
                .stage_replacement(spec(alias, id))
                .is_err_and(|error| error.is_fatal()),
            "{alias}"
        );
    }
    let of_another_table =
        StagedInstance::for_test(B, id, resolved_handset(B, id, To::Nothing.endpoint()));
    assert!(registry.replace_registered(of_another_table).is_err());
    assert_eq!(is_bound(), Some(true));

    // A bad last entry in a batch must not replace its valid first entry either.
    let members = [(B, id), (C, instance_id())];
    let group = ExecutionBackendRegistry::new(
        members.map(|(alias, id)| handset_registration(alias, id, bound(alias, "TESTBATCHOLD52"))),
    )
    .expect("group");
    let stage = || {
        members.map(|(alias, id)| {
            let next = handset_registration(alias, id, bound(alias, "TESTBATCHNEW52"));
            group
                .stage_replacement(InstanceSpec::real(next))
                .expect("replacement")
        })
    };
    let on_phone = |serial| {
        for (alias, _) in members {
            let registration = group.resolve(alias).expect("member");
            let phone = registration
                .adb_endpoint()
                .and_then(ResolvedInstanceEndpoint::bound)
                .and_then(ResolvedAdbEndpoint::handset);
            assert_eq!(phone, Some(&bound(alias, serial)));
        }
    };
    let mut incomplete = stage();
    incomplete[1] = StagedInstance::for_test(C, members[1].1, group.resolve(C).expect("C"));
    assert!(group.replace_registered_group(&incomplete, false).is_err());
    on_phone("TESTBATCHOLD52");
    let both = stage();
    group
        .replace_registered_group(&both, true)
        .expect("preview");
    on_phone("TESTBATCHOLD52");
    group.replace_registered_group(&both, false).expect("apply");
    on_phone("TESTBATCHNEW52");
}

// (12) A task whose runs kept failing on B's phone, in its main package and at its entry, waits until a time
// and is set aside, and so is A's. B bound to another phone: nothing holds its task to that time any more, as
// a restart keeps none of it; A's task waits as before.
#[test]
fn hot6_b12_a_task_that_failed_on_the_phone_before_waits_no_more_on_the_new_one() {
    const TASK: &str = "neutral.task";
    let running = Running::start(To::One);
    let host = &running.host;
    let until = POLICY_NOW_UNIX_MS + 3_600_000;
    for alias in [A, B] {
        host.seed_failure_pair_for_test(alias, TASK, (3, POLICY_NOW_UNIX_MS, until, until, true))
            .expect("its runs that failed");
        host.seed_entry_pair_for_test(alias, TASK, (2, 0, until, true))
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
    let waits = [Some((3_u32, 1_u32, until, true)), Some((2, 1, until, true))];
    assert_eq!([held(A), held(B)], [waits, waits]);

    running.binds(To::Other);
    assert_eq!([held(A), held(B)], [waits, [None, None]]);
    running.host.close().expect("close the host");
}

// (13) Since 0.12.205. A client asks B's lease while B's session closes for another phone, so that it waits in
// the queue as the change looks there again: `instance_not_quiet`, B bound as it was, its entry and its watch
// with it; the client's turn comes and its one tap goes to the phone before. Asked again, the change is made
// while another request of the client, which named B before it, has not met the queue yet: that one is denied,
// waits for nothing and taps nowhere. Goes red when a request asked for one phone taps on the other, and when
// a refusal that comes so late lets the phone go.
#[test]
fn hot6_b13_no_request_asked_for_one_phone_taps_on_the_other() {
    let running = Running::start(To::One);
    let (host, b) = (&running.host, running.ids[1]);
    list(host, &[(B, DeviceLinkState::Device)]);
    let client = Tapper {
        host,
        alias: B,
        id: b,
        connection: 5721,
    };
    *running.table.to.lock().expect("the binding") = To::Other;
    let change = || {
        let (receipt, outcome, _) = apply(host, IN_USE, None);
        (receipt, outcome)
    };
    // How often B was tapped, its entry replaced and its binding recorded.
    let tapped = || {
        (
            running.states[1].input_count.load(Ordering::Acquire),
            running.replaced(),
            running.bound_devices().len(),
        )
    };

    let (asked, (receipt, outcome)) = client.asks_during_the_close(change);
    assert_eq!(asked.state(), RuntimeReceiptState::Queued, "{asked:?}");
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(
        problem(outcome),
        InstanceChangeProblem::InstanceNotQuiet.as_str()
    );
    assert_eq!(tapped(), (0, 0, 1), "nothing changed");
    running.watched(&[B]);
    assert_eq!(running.opened(), (1, 0));
    assert!(client.taps_in_turn(&asked), "its turn comes");
    assert_eq!(tapped(), (1, 0, 1), "on the phone before");

    let (asked, (receipt, outcome)) = client.asks_before(change);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_asked_too_late(host, &asked, "B bound anew");
    assert!(!client.taps_in_turn(&asked));
    assert_eq!(
        host.instance_claims_for_test(B).expect("B's claims"),
        (None, Vec::new())
    );
    assert_eq!(tapped(), (1, 1, 2), "none on the phone after");
    assert!(host.fatal_error().expect("runtime health").is_none());
    running.host.close().expect("close the host");
}
