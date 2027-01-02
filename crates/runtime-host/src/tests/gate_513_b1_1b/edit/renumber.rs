// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.200 (Workflow #513, an emulator renumbered; the coordinator's rulings of 12-28;
// contracts/runtime-interface.md, "A change of an entry", "The emulator"): a person gave A's emulator
// another number in the vendor's tool and the file says so, on the bench of `gate_513_b1_1b::edit`. A is
// bound by discovery to one emulator of a made-up vendor; the reader hands over A's entry bound by its
// number, completed from the discovery the test's table answers, as the daemon's reader does
// (`gate_513_b1_1b` of actingd). The real registry of the table holds A alone, and the fake device
// resolves A as that registry's new registration says; B has no endpoint, so no start prepares it. The
// fake answers no read of an emulator's status. A's stuck recovery is off (`backend_rows`) but in (10): a
// failed preparation starts no ladder. Nothing reaches a device or runs a vendor's tool.

use super::super::super::emulator_controller::{FAKE_EMULATOR_PORT, running_state};
use super::super::super::gate_369_s6c::instance_status;
use super::super::super::gate_398_rd1b::last_availability;
use super::super::super::gate_412_b3_s2::{OPERATION, write_package};
use super::super::handset::members::stop_at;
use super::backends::{available, instruct_touch, recovering_rows};
use super::*;
use actingcommand_contract::codes::{DeviceSelfCheckFailure, SharedCode};
use actingcommand_contract::{
    ContainedLabOperationRequest, InstanceDeviceChange, InstanceDeviceKind, InstanceDeviceView,
    LabOperationSelection, LabOperationStage, LabProjectionHint,
};
use actingcommand_execution_kernel::DiscoveredInstanceBinding;

/// The backends A's entry names, the touch backend first, in the file in use and in the changed one.
pub(super) const BACKENDS: [&str; 2] = ["maatouch", "adb"];
/// The touch backend an instruction sets on A.
const INSTRUCTED: &str = "minitouch";
/// The members the changed file names.
const NUMBER: &[&str] = &["instance_index"];
const MANAGER: &str = "C:/fixture/nx_main/MuMuManager.exe";

/// One emulator of the vendor: its number, its name and whether it runs.
#[derive(Clone, Copy, Debug)]
pub(super) struct Emulator {
    pub(super) index: u16,
    pub(super) name: &'static str,
    pub(super) running: bool,
}

/// A's emulator before it was renumbered, and under its new number.
pub(super) const BEFORE: Emulator = Emulator {
    index: A_INDEX,
    name: "neutral-one",
    running: true,
};
pub(super) const AFTER: Emulator = Emulator { index: 7, ..BEFORE };

impl Emulator {
    pub(super) const fn stopped(self) -> Self {
        Self {
            running: false,
            ..self
        }
    }

    const fn named(self, name: &'static str) -> Self {
        Self { name, ..self }
    }

    /// The port it answers at while it runs.
    pub(super) fn port(self) -> u16 {
        mumu_instance_port(self.index).expect("base port")
    }

    /// As the vendor's discovery reports it.
    fn reported(self) -> DiscoveredMumuInstance {
        let one = one_emulator()
            .instances
            .into_iter()
            .next()
            .expect("the reported emulator");
        DiscoveredMumuInstance {
            instance_index: self.index,
            instance_name: self.name.to_owned(),
            adb_host: self.running.then(|| "127.0.0.1".to_owned()),
            adb_port: self.running.then(|| self.port()),
            running: self.running,
            ..one
        }
    }

    /// The registration of `alias` on it with these backends, pending while it is stopped, as the start's
    /// resolution completes an entry bound by discovery.
    fn registration(
        self,
        alias: &str,
        id: InstanceId,
        touch: TouchBackendChoice,
        capture: CaptureBackendChoice,
    ) -> ExecutionBackendRegistration {
        let target = DeviceTarget {
            port: self.port(),
            ..DeviceTarget::default()
        };
        let adb = AdbConfig {
            adb_path: "neutral-adb".to_owned(),
            ..AdbConfig::default()
        };
        let registration = ExecutionBackendRegistration::new(
            alias,
            id,
            OLD_APPLICATION,
            TouchBackendConfig::new(adb.clone(), target.clone(), MaaTouchConfig::default())
                .with_requested(touch),
            CaptureBackendConfig::new(adb, target).with_requested(capture),
        )
        .expect("a registration");
        let binding = DiscoveredInstanceBinding::new(self.index, self.name, "6.5.7.0", MANAGER);
        if self.running {
            registration.with_discovered_binding(binding)
        } else {
            registration.with_pending_discovered_binding(binding)
        }
    }

    /// A's registration on it with [`BACKENDS`].
    pub(super) fn of_a(self, a: InstanceId) -> ExecutionBackendRegistration {
        self.registration(
            A,
            a,
            TouchBackendChoice::MaaTouch,
            CaptureBackendChoice::Adb,
        )
    }

    /// How a registry that holds [`Self::of_a`] resolves A.
    fn resolved(self, a: InstanceId) -> ResolvedExecutionInstance {
        ExecutionBackendRegistry::new([self.of_a(a)])
            .expect("a registry of A")
            .resolve(A)
            .expect("A is registered")
    }

    /// As an answer of `runtime-client` 46 names it.
    pub(super) fn viewed(self) -> InstanceDeviceView {
        InstanceDeviceView {
            kind: InstanceDeviceKind::Emulator,
            system: None,
            instance_index: Some(self.index),
            instance_name: Some(self.name.to_owned()),
            running: Some(self.running),
        }
    }
}

/// A discovery that reports `emulators`.
pub(super) fn discovered(emulators: &[Emulator]) -> MumuDiscoveryReport {
    MumuDiscoveryReport {
        instances: emulators
            .iter()
            .map(|emulator| emulator.reported())
            .collect(),
        ..one_emulator()
    }
}

/// The entry of the instance `id`, as A, bound by the number of `emulator`, completed from a discovery
/// that reports it.
pub(super) struct ByNumber {
    pub(super) id: InstanceId,
    pub(super) emulator: Emulator,
}

impl DeferredInstanceRegistration for ByNumber {
    fn resolve(
        self: Box<Self>,
        report: &MumuDiscoveryReport,
    ) -> Result<InstanceSpec, InstanceChangeRefusal> {
        if report.instances.contains(&self.emulator.reported()) {
            Ok(InstanceSpec::real(self.emulator.of_a(self.id)))
        } else {
            Err(
                InstanceChangeRefusal::new(InstanceChangeProblem::DiscoveryFailed)
                    .with_alias(A)
                    .caused_by(Outcome::relayed("instance_discovery_no_match")),
            )
        }
    }
}

/// The file whose entry of A differs from the one in use in `members`.
fn renumbered(members: &'static [&'static str]) -> Edit {
    Edit {
        members,
        settings: |config, _| config,
        rows: |_| backend_rows(BACKENDS),
        application_id: None,
    }
}

/// The reader answers with the file `edit`, whose entry of A, as the instance `id`, is on `emulator`.
fn answer_as(
    bench: &EditBench,
    root: &TempDir,
    ids: [InstanceId; 3],
    edit: &Edit,
    (id, emulator): (InstanceId, Emulator),
) {
    let file = ChangedFile::of(root, ids, edit);
    bench.reader.answer_with(Box::new(move || {
        let mut applied = file.read();
        applied.candidate.discovery_bound = BTreeSet::from([ids[0]]);
        applied.added = Some(AddedInstance::Deferred(Box::new(ByNumber { id, emulator })));
        applied
    }));
}

/// The reader answers with the file that puts A's entry on `emulator`, which the vendor's tool reports.
fn answer_on(bench: &EditBench, root: &TempDir, ids: [InstanceId; 3], emulator: Emulator) {
    *bench.table.report.lock().expect("the discovery") = Some(discovered(&[emulator]));
    answer_as(bench, root, ids, &renumbered(NUMBER), (ids[0], emulator));
}

/// The devices of A, B and C, each one's opens passing their self-check, and refused while its emulator
/// is stopped, as the real registry refuses them.
pub(super) fn devices() -> [Arc<FakeState>; 3] {
    [(); 3].map(|()| {
        let state = Arc::new(FakeState::default());
        state.observed_open.store(true, Ordering::Release);
        state.refuse_pending_opens.store(true, Ordering::Release);
        state
    })
}

/// The fake provider that resolves A as `resolved` says, and B and C without an endpoint.
fn on_emulator(
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    resolved: Arc<Mutex<ResolvedExecutionInstance>>,
) -> FakeProvider {
    let plain = |id: InstanceId| ResolvedExecutionInstance::new(id, "127.0.0.1:16384");
    provider(ids, states, false)
        .with_resolved_override(resolved)
        .with_resolved_for(B, plain(ids[1]))
        .with_resolved_for(C, plain(ids[2]))
}

/// A start of `root` running the file in use, which has A on `emulator`, its settings changed by
/// `settings`.
fn start_on_emulator(
    root: &TempDir,
    ids: [InstanceId; 3],
    states: &[Arc<FakeState>; 3],
    emulator: Emulator,
    settings: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> EditBench {
    register_backends(&states[0], BACKENDS);
    let resolved = Arc::new(Mutex::new(emulator.resolved(ids[0])));
    let provider = on_emulator(ids, states, Arc::clone(&resolved));
    let table = Applications::holding(Arc::new(provider), emulator.of_a(ids[0]), Some(resolved));
    start_with_table(
        table,
        settings(
            file_settings(config(root), root.path(), ids, false)
                .with_config_manifest(manifest_with(ids, backend_rows(BACKENDS))),
        ),
    )
}

/// The apply of the changed file by a client that asks for the device too.
pub(super) fn apply_asking_for_the_device(host: &RuntimeHost) -> (RuntimeReceipt, Option<Outcome>) {
    let (receipt, outcome, _) = ask(
        host,
        RuntimeOperation::ApplyInstanceChange {
            config_sha256: CHANGED.to_owned(),
            part: None,
            dry_run: false,
            with_paused_tasks: false,
            with_device: true,
            expected_binding: None,
            expected_group_binding: None,
        },
    );
    (receipt, outcome)
}

/// The device the answer names.
pub(super) fn device_of(receipt: &RuntimeReceipt) -> Option<InstanceDeviceChange> {
    match receipt.result() {
        Some(RuntimeResult::InstanceChangeApplied { change }) => change.device.as_deref().cloned(),
        _ => panic!("a change: {receipt:?}"),
    }
}

/// The number of the emulator the real registry of `bench` holds A on.
fn registry_number(bench: &EditBench) -> Option<u16> {
    bench
        .table
        .registry
        .resolve(A)?
        .adb_endpoint()?
        .discovered_binding()
        .map(DiscoveredInstanceBinding::instance_index)
}

/// The codes of what caused `refused`.
fn causes(refused: &Outcome) -> Vec<String> {
    refused
        .causes()
        .iter()
        .map(|link| link.outcome().code().as_str().to_owned())
        .collect()
}

/// A, paused by a person first, moved from the emulator `before` to `after` by the changed file, on a root
/// of its own, stopped after the step `stop` when given; then a start of the same root with that file.
/// What the apply left (none when it was stopped) and what the start holds.
fn moved_then_restarted(
    ids: [InstanceId; 3],
    [before, after]: [Emulator; 2],
    stop: Option<ApplyStep>,
) -> (Option<InstanceStateSummary>, InstanceStateSummary) {
    let root = TempDir::new().expect("tempdir");
    let states = devices();
    let bench = start_on_emulator(&root, ids, &states, before, |settings| settings);
    let host = &bench.host;
    let label = format!("{before:?} {after:?} {stop:?}");
    pause_released(host, A, 5700);
    let opened = sessions(&states);
    assert_eq!(
        opened[0][1],
        opened[0][2] + usize::from(before.running),
        "{label}: a session of A is open while its emulator runs"
    );
    answer_on(&bench, &root, ids, after);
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
        assert_changed(&receipt, ids, &renumbered(NUMBER), false);
        let device = device_of(&receipt).expect("the device it asked for");
        assert_eq!(
            device,
            InstanceDeviceChange {
                from: before.viewed(),
                to: after.viewed(),
                same_name: true,
            },
            "{label}"
        );
        assert_eq!(bench.reader.adopted(), [CHANGED], "{label}");
        assert_eq!(registry_number(&bench), Some(after.index), "{label}");
        let records = bound_records(host, A);
        assert_eq!(records.len(), bound + 1, "{label}");
        assert_eq!(
            records.last(),
            Some(&(
                InstanceBindingSource::Discovered,
                Some(after.index),
                Some(after.name.to_owned())
            )),
            "{label}"
        );
        let after_it = sessions(&states);
        let [inputs, captures, _] = opened[0];
        assert_eq!(
            after_it[0],
            [inputs, captures, captures],
            "{label}: A's session is closed and nothing is opened"
        );
        assert_eq!(
            after_it[1..],
            opened[1..],
            "{label}: no other session moved"
        );
        let applied = summary(host);
        assert!(!applied.instance_pauses.contains_key(B), "{label}");
        assert_eq!(applied.global_pause, None, "{label}");
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
        Some(applied)
    };
    register_backends(&states[0], BACKENDS);
    let resolved = Arc::new(Mutex::new(after.resolved(ids[0])));
    let restarted = RuntimeHost::start(
        changed_file(config(&root), root.path(), ids, &renumbered(NUMBER)),
        Arc::new(on_emulator(ids, &states, resolved)),
    )
    .expect("the restart of the changed file");
    let again = summary(&restarted);
    assert!(restarted.fatal_error().expect("runtime health").is_none());
    restarted.close().expect("close the restarted host");
    (applied, again)
}

// (1) A file that puts A's entry on another number, its emulator running, stopped since, stopped before
// and after, or started since: the apply completes, A's session closed and nothing opened, one more
// `runtime.instance_bound` of A on the new number, the answer naming both emulators; the registry and the
// host hold A on the new one, bound to its port or pending. A start of the same root with that file holds
// what the apply left. Goes red when a stopped emulator refuses the change, when either copy of the
// registration keeps the number, the name or the port of before, and when anything a start holds differs.
#[test]
fn renumber_h1_a_restart_of_a_file_with_a_renumbered_emulator_holds_what_the_apply_left() {
    for moved in [
        [BEFORE, AFTER],
        [BEFORE, AFTER.stopped()],
        [BEFORE.stopped(), AFTER.stopped()],
        [BEFORE.stopped(), AFTER],
    ] {
        let ids = [instance_id(), instance_id(), instance_id()];
        let (applied, restarted) = moved_then_restarted(ids, moved, None);
        let applied = applied.expect("the completed apply's summary");
        let after = moved[1];
        assert_eq!(
            applied.emulators,
            BTreeMap::from([(
                A.to_owned(),
                (
                    after.index,
                    after.name.to_owned(),
                    after.running.then(|| after.port())
                )
            )]),
            "{moved:?}"
        );
        assert_eq!(compared(restarted), compared(applied), "{moved:?}");
    }
}

// (2) As (1), the apply stopped after each of its steps from its first record on: the Runtime halts, and a
// start of the same root with the changed file holds what a start after the completed apply holds. Goes
// red when a step leaves something the next start does not read from the file.
#[test]
fn renumber_h2_a_change_stopped_after_any_step_restarts_to_the_completed_changes_state() {
    let ids = [instance_id(), instance_id(), instance_id()];
    let moved = [BEFORE, AFTER];
    let reference = compared(moved_then_restarted(ids, moved, None).1);
    for step in [
        ApplyStep::Bound,
        ApplyStep::Configured,
        ApplyStep::InEffect,
        ApplyStep::Adopted,
    ] {
        let (_, restarted) = moved_then_restarted(ids, moved, Some(step));
        assert_eq!(compared(restarted), reference, "{step:?}");
    }
}

// (3) B's direct run is held at its device's open while A's emulator is changed: the apply completes, B is
// never paused, and B's run then ends a success. Goes red when the change waits for another instance, or
// ends its run.
#[test]
fn renumber_h3_another_instances_run_goes_on_while_the_emulator_changes() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let mut states = devices();
    states[1] = Arc::new(FakeState::default());
    let package = direct_run_package(&root, &states[1]);
    let bench = start_on_emulator(&root, ids, &states, BEFORE, |settings| settings);
    let host = &bench.host;
    let (entered, opening) = mpsc::channel();
    let (release, released) = mpsc::channel();
    *states[1].open_hold.lock().expect("fake open hold") = Some((entered, released));
    let run_ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &run_ids,
        RuntimeOperation::run_contained_task(
            B,
            run_ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    let ran = thread::scope(|scope| {
        let running = scope.spawn(|| {
            host.process_request_for_test(&run, ConnectionId::new(5710).expect("connection"))
                .expect("B's run")
        });
        opening
            .recv_timeout(GATE_WAIT)
            .expect("B's run is opening its device");
        pause_released(host, A, 5711);
        answer_on(&bench, &root, ids, AFTER);
        let (receipt, outcome, _) = apply(host, CHANGED, None);
        assert!(outcome.is_none(), "{outcome:?}");
        assert_changed(&receipt, ids, &renumbered(NUMBER), false);
        let after = summary(host);
        assert!(!after.instance_pauses.contains_key(B), "{after:?}");
        release.send(()).expect("let B's open go on");
        running.join().expect("B's run thread")
    });
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert!(matches!(
        ran.result(),
        Some(RuntimeResult::ContainedTaskCompleted {
            task_result: TaskOutcome::Success,
            ..
        })
    ));
    assert_eq!(registry_number(&bench), Some(AFTER.index));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (4) Each refusal of the change leaves its request's records alone, the summary and the facts as they
// were, the file not adopted, A's registration on the number before, one `runtime.instance_bound` of A and
// its session as it was: A unpaused, a policy run, a person's emulator control waiting and a device step
// that does not end (`instance_not_quiet`); no answer of the vendor's tool, a number it does not report
// and a name no record takes (`discovery_failed`); the registration of another instance
// (`candidate_invalid`); a fence other backends do not remedy (`instance_not_quiet` caused by it). Goes red
// when a refusal comes after a record or a close.
#[test]
fn renumber_h4_every_refusal_leaves_the_registration_as_it_was() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let bench = start_on_emulator(&root, ids, &states, BEFORE, |settings| settings);
    let host = &bench.host;
    let not_quiet = InstanceChangeProblem::InstanceNotQuiet;
    let refused = |expected: InstanceChangeProblem, label: &str| -> Vec<String> {
        let before = sessions(&states);
        let outcome = assert_answer_refused(&bench, expected, label);
        assert_eq!(registry_number(&bench), Some(BEFORE.index), "{label}");
        assert_eq!(bound_records(host, A).len(), 1, "{label}");
        assert_eq!(sessions(&states), before, "{label}: no session moved");
        causes(&outcome)
    };
    answer_on(&bench, &root, ids, AFTER);
    refused(not_quiet, "A unpaused");

    pause_released(host, A, 5720);
    host.hold_policy_run_for_test(ids[0], true)
        .expect("a policy run");
    refused(not_quiet, "a policy run");
    host.hold_policy_run_for_test(ids[0], false)
        .expect("no policy run");
    host.queue_bare_claim_for_test(ids[0], Some(ClaimKind::EmulatorControl))
        .expect("a person's emulator control waits");
    refused(not_quiet, "an emulator control waiting");
    host.queue_bare_claim_for_test(ids[0], None)
        .expect("the queue emptied");
    let device = host
        .instance_admission_for_test(A)
        .expect("A's admission guard");
    thread::scope(|scope| {
        let (begun, holds) = mpsc::channel();
        let (end, ended) = mpsc::channel::<()>();
        scope.spawn(move || {
            let _step = device.lock().expect("A's admission guard");
            begun.send(()).expect("the test waits for the step");
            let _ = ended.recv_timeout(GATE_WAIT);
        });
        holds.recv_timeout(GATE_WAIT).expect("the step holds A");
        refused(not_quiet, "a device step that does not end");
        end.send(()).expect("the step ends");
    });

    let failed = InstanceChangeProblem::DiscoveryFailed;
    *bench.table.report.lock().expect("the discovery") = None;
    assert_eq!(
        refused(failed, "no answer of the vendor's tool"),
        ["instance_discovery_unavailable"]
    );
    *bench.table.report.lock().expect("the discovery") = Some(discovered(&[BEFORE]));
    assert_eq!(
        refused(failed, "a number it does not report"),
        ["instance_discovery_no_match"]
    );
    answer_on(&bench, &root, ids, AFTER.named("neutral\u{7}one"));
    refused(failed, "a name no record takes");
    answer_on(&bench, &root, ids, AFTER);
    answer_as(&bench, &root, ids, &renumbered(NUMBER), (ids[1], AFTER));
    refused(
        InstanceChangeProblem::CandidateInvalid,
        "another instance's registration",
    );

    answer_on(&bench, &root, ids, AFTER);
    host.fence_instance_awaiting_person_for_test(
        A,
        SharedCode::CaptureBackendOperationFailed.code(),
    )
    .expect("A is fenced");
    assert_eq!(
        refused(not_quiet, "a fence other backends do not remedy"),
        ["instance_resources_fenced"]
    );
    assert!(status_fence(host, A).is_some());
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (5) A under a takeover declared realtime, its emulator stopped: the change is refused
// `instance_not_quiet` with the takeover's hold and its deadline, nothing changed; once the takeover is
// normal the same file is applied. Goes red when an emulator is changed under the hands of who drives it.
#[test]
fn renumber_h5_a_realtime_takeover_refuses_the_change_with_its_hold_and_deadline() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let clock = Arc::new(ManualRuntimeClock::new(1_000, 0));
    let bench = start_on_emulator(&root, ids, &states, BEFORE.stopped(), |settings| {
        settings.with_runtime_clock(clock)
    });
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
    host.write_realtime_takeover_for_test(A, &hold, true)
        .expect("the takeover is realtime");
    answer_on(&bench, &root, ids, AFTER.stopped());
    let refused = assert_answer_refused(
        &bench,
        InstanceChangeProblem::InstanceNotQuiet,
        "a realtime takeover",
    );
    assert_eq!(
        refused.value("hold_reason").and_then(Value::as_str),
        Some(TAKEOVER),
        "{refused:?}"
    );
    assert_eq!(
        refused.value("due_at_unix_ms").and_then(Value::as_u64),
        Some(TAKEOVER_ENDS),
        "{refused:?}"
    );
    assert_eq!(registry_number(&bench), Some(BEFORE.index));

    host.write_realtime_takeover_for_test(A, &hold, false)
        .expect("the takeover is normal");
    let (receipt, outcome, _) = apply(host, CHANGED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_changed(&receipt, ids, &renumbered(NUMBER), false);
    assert_eq!(registry_number(&bench), Some(AFTER.index));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (6) A's session on the emulator before does not close confirmed: the change is refused
// `instance_not_quiet` with that failure its cause, no `runtime.instance_bound` and no fact of the file
// recorded, A still on the number before; A is fenced and the Runtime runs on. Goes red when an instance
// is given another emulator while what drives the one before may still run.
#[test]
fn renumber_h6_a_close_that_stays_unconfirmed_keeps_the_emulator_before() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let bench = start_on_emulator(&root, ids, &states, BEFORE, |settings| settings);
    let host = &bench.host;
    pause_released(host, A, 5730);
    let unconfirmed = || {
        DeviceError::fatal("synthetic close left its child unconfirmed").with_resource_summary(
            actingcommand_device::DeviceResourceQuiescence::Unconfirmed,
            1,
        )
    };
    *states[0]
        .capture_close_error
        .lock()
        .expect("capture close error") = Some(unconfirmed());
    *states[0].close_error.lock().expect("close error") = Some(unconfirmed());
    let before = summary(host);
    answer_on(&bench, &root, ids, AFTER);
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
    assert_eq!(after.emulators, before.emulators);
    assert_eq!(after.registered, before.registered);
    assert_eq!(after.config_facts, before.config_facts);
    assert_eq!(registry_number(&bench), Some(BEFORE.index));
    assert_eq!(bound_records(host, A).len(), 1);
    assert!(bench.reader.adopted().is_empty());
    assert!(status_fence(host, A).is_some(), "A is fenced");
    assert!(status_fence(host, B).is_none(), "B is not");
    assert!(host.fatal_error().expect("runtime health").is_none());
}

// (7) A's touch backend set by an instruction, then its emulator changed: the instructed backend is in
// effect on the new registration, beside the file's capture backend. Goes red when the registration built
// of the file loses what an instruction set.
#[test]
fn renumber_h7_a_backend_an_instruction_set_stays_in_effect_on_the_new_number() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let bench = start_on_emulator(&root, ids, &states, BEFORE, |settings| settings);
    let host = &bench.host;
    instruct_touch(host, ids, INSTRUCTED);
    let instructed = [INSTRUCTED, BACKENDS[1]];
    assert_eq!(registered_backends(&states[0]), instructed);
    pause_released(host, A, 5740);
    answer_on(&bench, &root, ids, AFTER);
    let (receipt, outcome, _) = apply(host, CHANGED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_changed(&receipt, ids, &renumbered(NUMBER), false);
    assert_eq!(registry_number(&bench), Some(AFTER.index));
    assert_eq!(registered_backends(&states[0]), instructed);
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (8) Two captures of A failed on the emulator before; the second was the first frame of the capture it
// opened anew, so A's self-check there fails with it and A is unavailable, until a capture that opens
// again passes. With A available and the two failures counted, the emulator changes: A is unavailable and
// neither failure counts, since all of it was said of that emulator; A's resume opens the new one for the
// first time and passes, and A is available. A task whose runs kept failing on that emulator, in its main
// package and at its entry, waits until a time and is set aside, and so is B's: after the change nothing
// holds A's to that time any more, as after a restart, and B's waits as before. Goes red when what was seen
// of the emulator before still speaks for A.
#[test]
fn renumber_h8_nothing_seen_of_the_emulator_before_speaks_for_the_new_one() {
    const TASK: &str = "neutral.task";
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let bench = start_on_emulator(&root, ids, &states, BEFORE, |settings| settings);
    let host = &bench.host;
    for _ in 0..2 {
        observation_fails(host, &states[0]);
    }
    assert_eq!(counted(host), (2, 0), "the failures on the emulator before");
    assert_eq!(available(&summary(host), A), Some(false));
    observed_while_paused(host, &states[0], 5745);
    assert_eq!(counted(host), (2, 0), "they count on after one that passed");
    assert_eq!(available(&summary(host), A), Some(true));
    // 2100: this host runs on the system's clock, and the time is still to come.
    let until = 4_102_444_800_000;
    for alias in [A, B] {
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
    let waits = [Some((3_u32, 1_u32, until, true)), Some((2, 1, until, true))];
    assert_eq!([held(A), held(B)], [waits, waits]);

    answer_on(&bench, &root, ids, AFTER);
    let (receipt, outcome, _) = apply(host, CHANGED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_changed(&receipt, ids, &renumbered(NUMBER), false);
    assert_eq!(available(&summary(host), A), Some(false));
    assert_eq!(counted(host), (0, 0));
    assert_eq!([held(A), held(B)], [[None, None], waits]);

    let opened = sessions(&states)[0];
    let check = resumed_check(host, 5746);
    assert!(
        check.capture.ok && check.touch.ok && check.failure_code.is_none(),
        "{check:?}"
    );
    assert_eq!(sessions(&states)[0][1], opened[1] + 1, "opened once");
    assert_eq!(available(&summary(host), A), Some(true));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (9) The emulator under the new number has another name: the change is made all the same, and only a
// client that asks is told of either emulator and that the names differ; a dry run names none even so. A
// fence of a backend that did not open, which other backends remedy, lets the change through. Goes red
// when another name refuses the change, when an answer names a device nobody asked for, which a client of
// revision 45 could not read, and when the way out of such a fence is shut.
#[test]
fn renumber_h9_another_name_is_taken_and_said_to_who_asks_alone() {
    let other = AFTER.named("neutral-two");
    for asked in [true, false] {
        let root = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = devices();
        let bench = start_on_emulator(&root, ids, &states, BEFORE, |settings| settings);
        let host = &bench.host;
        pause_released(host, A, 5750);
        host.fence_instance_awaiting_person_for_test(
            A,
            DeviceSelfCheckFailure::InputBackendOpenFailed.code(),
        )
        .expect("A is fenced");
        answer_on(&bench, &root, ids, other);
        let (checked, outcome, _) = ask(
            host,
            RuntimeOperation::ApplyInstanceChange {
                config_sha256: CHANGED.to_owned(),
                part: Some(PART.to_owned()),
                dry_run: true,
                with_paused_tasks: false,
                with_device: asked,
                expected_binding: None,
                expected_group_binding: None,
            },
        );
        assert!(outcome.is_none(), "{outcome:?}");
        assert_changed(&checked, ids, &renumbered(NUMBER), true);
        assert_eq!(device_of(&checked), None, "a dry run looks for none");

        let (receipt, outcome) = if asked {
            apply_asking_for_the_device(host)
        } else {
            let (receipt, outcome, _) = apply(host, CHANGED, None);
            (receipt, outcome)
        };
        assert!(outcome.is_none(), "{outcome:?}");
        assert_changed(&receipt, ids, &renumbered(NUMBER), false);
        assert_eq!(
            device_of(&receipt),
            asked.then(|| InstanceDeviceChange {
                from: BEFORE.viewed(),
                to: other.viewed(),
                same_name: false,
            })
        );
        assert_eq!(
            summary(host).emulators[A],
            (other.index, other.name.to_owned(), Some(other.port()))
        );
        let check = resumed_check(host, 5751);
        assert!(check.failure_code.is_none(), "{check:?}");
        assert!(status_fence(host, A).is_none(), "the fence is lifted");
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

// (10) A's stuck recovery is on and three captures of A failed on the emulator before: the ladder they
// raise waits in A's queue (for performance release, then behind A's pause) while A's emulator is changed.
// The change completes and cancels it, recorded once as `recovery_ladder_suppressed` `admission_denied`;
// released and resumed, A climbs no ladder. Goes red when the ladder keeps its place: resumed, it would
// climb on the new emulator, up to its restart, for what failed on the one before.
#[test]
fn renumber_h10_a_ladder_raised_on_the_emulator_before_never_climbs_on_the_new_one() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let bench = start_on_emulator(&root, ids, &states, BEFORE, |settings| {
        settings.with_config_manifest(manifest_with(ids, recovering_rows(BACKENDS)))
    });
    let host = &bench.host;
    host.suspend_member_performance_for_test(A, true, true)
        .expect("A's ladders wait for performance release");
    for _ in 0..3 {
        observation_fails(host, &states[0]);
    }
    let waiting = (None, vec![ClaimKind::Ladder]);
    wait_until("the ladder of A's failures in A's queue", || {
        claims_of_a(host) == waiting
    });
    pause_released(host, A, 5755);
    assert_eq!(claims_of_a(host), waiting);
    assert!(suppressions(host).is_empty());
    let inputs = states[0].input_count.load(Ordering::Acquire);

    let edit = Edit {
        rows: |_| recovering_rows(BACKENDS),
        ..renumbered(NUMBER)
    };
    *bench.table.report.lock().expect("the discovery") = Some(discovered(&[AFTER]));
    answer_as(&bench, &root, ids, &edit, (ids[0], AFTER));
    let (receipt, outcome, _) = apply(host, CHANGED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_changed(&receipt, ids, &edit, false);
    assert_eq!(registry_number(&bench), Some(AFTER.index));
    assert_eq!(claims_of_a(host), (None, Vec::new()));
    assert_eq!(
        suppressions(host),
        [(RecoveryLadderSuppression::AdmissionDenied, 0)]
    );
    host.suspend_member_performance_for_test(A, false, false)
        .expect("A is released");
    assert_no_ladder_after_the_pause(host, &states[0], inputs, 5756);
    bench.host.close().expect("close the host");
}

// (11) A start and a stop of A's emulator, asked of the backend table's real registry as the host asks
// it, name the number the entry has to the vendor's tool: the one before until the change, and the new
// one alone after it, the emulator running or stopped while the file changed. Goes red when a start or a
// stop reaches the emulator that has A's old number now.
#[test]
fn renumber_h11_a_start_and_a_stop_after_the_change_name_the_new_number_to_the_vendors_tool() {
    let controls = [EmulatorInstanceAction::Start, EmulatorInstanceAction::Stop];
    for [before, after] in [[BEFORE, AFTER], [BEFORE.stopped(), AFTER.stopped()]] {
        let root = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = devices();
        let bench = start_on_emulator(&root, ids, &states, before, |settings| settings);
        let host = &bench.host;
        let named = || {
            for action in controls {
                assert!(
                    bench.table.registry.control_instance(A, action).is_err(),
                    "the test's tool runs nothing"
                );
            }
            std::mem::take(&mut *bench.table.asked.controls.lock().expect("the controls"))
        };
        let of = |emulator: Emulator| {
            controls.map(|action| (PathBuf::from(MANAGER), emulator.index, action))
        };
        assert_eq!(named(), of(before), "{before:?}");

        pause_released(host, A, 5760);
        answer_on(&bench, &root, ids, after);
        let (receipt, outcome, _) = apply(host, CHANGED, None);
        assert!(outcome.is_none(), "{outcome:?}");
        assert_changed(&receipt, ids, &renumbered(NUMBER), false);
        assert_eq!(named(), of(after), "{after:?}");
        assert!(host.fatal_error().expect("runtime health").is_none());
        bench.host.close().expect("close the host");
    }
}

/// The source of the withdrawal of an instance whose number the start's discovery did not find.
const LEFT_OUT: &str = "emulator_discovery:instance_discovery_no_match";

/// A start of `root` running the file in use, whose discovery does not find A's number
/// (contracts/provider-startup.md, "An entry the discovery does not resolve"): the fake resolves A as the
/// real registry resolves an entry registered with that refusal. The table's own registry, which no start
/// reads, holds A on the number before.
fn start_left_out(root: &TempDir, ids: [InstanceId; 3], states: &[Arc<FakeState>; 3]) -> EditBench {
    register_backends(&states[0], BACKENDS);
    let refusal = Outcome::relayed("instance_discovery_no_match")
        .alias(A)
        .instance_index(BEFORE.index);
    let resolved = ExecutionBackendRegistry::from_assembly(crate::ProviderAssembly {
        instances: vec![InstanceSpec::real(BEFORE.of_a(ids[0])).with_unresolved_emulator(refusal)],
        vision: None,
        discovery: None,
    })
    .expect("a registry of A")
    .resolve(A)
    .expect("A is registered");
    let resolved = Arc::new(Mutex::new(resolved));
    let provider = on_emulator(ids, states, Arc::clone(&resolved));
    start_with_table(
        Applications::holding(Arc::new(provider), BEFORE.of_a(ids[0]), Some(resolved)),
        file_settings(config(root), root.path(), ids, false)
            .with_config_manifest(manifest_with(ids, backend_rows(BACKENDS))),
    )
}

// (12) The start's discovery did not find A's number, so A has no emulator and is unavailable for that. A
// file with another number the discovery does not report either is `discovery_failed`, A as it was; one with
// the number it reports puts A on that emulator without a restart: its first `runtime.instance_bound`, the
// answer naming none before, nothing opened, and A unavailable as one not checked yet, no longer for its
// number. A's resume opens the emulator and passes, and A is available. Goes red when such an instance waits
// for a restart, and when the reason of the start outlives the change.
#[test]
fn renumber_h12_an_instance_left_without_an_emulator_gets_the_one_the_file_names() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let bench = start_left_out(&root, ids, &states);
    let host = &bench.host;
    let withdrawn = || last_availability(&all_events(host), A);
    assert_eq!(withdrawn(), (false, LEFT_OUT.to_owned()));
    assert!(!summary(host).emulators.contains_key(A));
    pause_released(host, A, 5770);
    answer_on(&bench, &root, ids, AFTER);
    *bench.table.report.lock().expect("the discovery") = Some(discovered(&[BEFORE]));
    let refused = assert_answer_refused(
        &bench,
        InstanceChangeProblem::DiscoveryFailed,
        "a number the discovery does not report",
    );
    assert_eq!(causes(&refused), ["instance_discovery_no_match"]);
    assert_eq!(withdrawn(), (false, LEFT_OUT.to_owned()));

    answer_on(&bench, &root, ids, AFTER);
    let (receipt, outcome) = apply_asking_for_the_device(host);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_changed(&receipt, ids, &renumbered(NUMBER), false);
    assert_eq!(
        device_of(&receipt),
        Some(InstanceDeviceChange {
            from: InstanceDeviceView {
                instance_index: None,
                instance_name: None,
                running: None,
                ..BEFORE.viewed()
            },
            to: AFTER.viewed(),
            same_name: false,
        })
    );
    assert_eq!(
        bound_records(host, A),
        [(
            InstanceBindingSource::Discovered,
            Some(AFTER.index),
            Some(AFTER.name.to_owned())
        )]
    );
    assert_eq!(
        summary(host).emulators[A],
        (AFTER.index, AFTER.name.to_owned(), Some(AFTER.port()))
    );
    assert_eq!(
        withdrawn(),
        (false, "backend_selfcheck:unchecked".to_owned())
    );
    assert_eq!(sessions(&states)[0], [0, 0, 0], "nothing is opened");

    let check = resumed_check(host, 5771);
    assert!(
        check.capture.ok && check.touch.ok && check.failure_code.is_none(),
        "{check:?}"
    );
    assert_eq!(sessions(&states)[0][1], 1, "opened once");
    assert!(withdrawn().0, "available");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (13) The application of an instance without an emulator changed: taken as any, with no
// `runtime.instance_bound`, since it is bound to nothing, and A stays unavailable for its number. Goes red
// when the change records A as bound.
#[test]
fn renumber_h13_an_application_changed_without_an_emulator_records_no_binding() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let bench = start_left_out(&root, ids, &states);
    let host = &bench.host;
    pause_released(host, A, 5775);
    let edit = Edit {
        rows: |_| backend_rows(BACKENDS),
        ..application_changed()
    };
    assert_applied(&bench, &root, ids, &edit);
    assert!(bound_records(host, A).is_empty(), "bound to nothing");
    assert_eq!(
        last_availability(&all_events(host), A),
        (false, LEFT_OUT.to_owned())
    );
    assert_eq!(sessions(&states)[0], [0, 0, 0], "nothing is opened");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

// (15) While the Runtime was down A's emulator got another number and another emulator A's old one, so the
// start holds A for it (contracts/provider-startup.md, "The emulator under a number"). The file that says
// the new number ends the hold without a restart: one `runtime.instance_bound` of A's own emulator on it,
// A unavailable as one not checked yet and, once resumed, checked and available; a start of the same root
// with that file holds nothing either and says nothing of a name. Goes red when a person who mends the
// entry has to restart, and when the emulator that has the old number is ever bound.
#[test]
fn renumber_h15_the_new_number_ends_the_hold_of_the_old_ones_other_emulator() {
    const HELD: &str = "emulator_discovery:emulator_name_mismatch";
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let first = start_on_emulator(&root, ids, &states, BEFORE.stopped(), |settings| settings);
    first.host.close().expect("close the first host");
    let taken = BEFORE.stopped().named("neutral-two");
    let bench = start_on_emulator(&root, ids, &states, taken, |settings| settings);
    let host = &bench.host;
    let withdrawn = |host: &RuntimeHost| last_availability(&all_events(host), A);
    assert_eq!(withdrawn(host), (false, HELD.to_owned()));
    let own = |emulator: Emulator| {
        (
            InstanceBindingSource::Discovered,
            Some(emulator.index),
            Some(emulator.name.to_owned()),
        )
    };
    assert_eq!(bound_records(host, A), [own(BEFORE)]);

    pause_released(host, A, 5780);
    // A different application index alone must never take the stranger as the new binding.
    *bench.table.report.lock().expect("the discovery") = Some(discovered(&[taken]));
    answer_as(
        &bench,
        &root,
        ids,
        &renumbered(&["nemu_app_index"]),
        (ids[0], taken),
    );
    let refused = assert_answer_refused(
        &bench,
        InstanceChangeProblem::CandidateInvalid,
        "an application index cannot accept a new name",
    );
    assert_eq!(causes(&refused), ["emulator_name_mismatch"]);
    assert_eq!(withdrawn(host), (false, HELD.to_owned()));
    assert_eq!(bound_records(host, A), [own(BEFORE)]);
    answer_on(&bench, &root, ids, AFTER);
    let (receipt, outcome, _) = apply(host, CHANGED, None);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_changed(&receipt, ids, &renumbered(NUMBER), false);
    assert_eq!(bound_records(host, A), [own(BEFORE), own(AFTER)]);
    assert_eq!(
        withdrawn(host),
        (false, "backend_selfcheck:unchecked".to_owned())
    );
    let check = resumed_check(host, 5781);
    assert!(
        check.capture.ok && check.touch.ok && check.failure_code.is_none(),
        "{check:?}"
    );
    assert!(withdrawn(host).0, "available");
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");

    register_backends(&states[0], BACKENDS);
    let resolved = Arc::new(Mutex::new(AFTER.resolved(ids[0])));
    let restarted = RuntimeHost::start(
        changed_file(config(&root), root.path(), ids, &renumbered(NUMBER)),
        Arc::new(on_emulator(ids, &states, resolved)),
    )
    .expect("the restart of the changed file");
    assert!(withdrawn(&restarted).0, "available");
    let said = all_events(&restarted)
        .iter()
        .filter(|event| match event.payload() {
            EventPayload::Runtime(actingcommand_contract::RuntimePayload::Failed(record)) => record
                .outcome()
                .code()
                .as_str()
                .starts_with("emulator_name"),
            _ => false,
        })
        .count();
    assert_eq!(said, 1, "the hold of the second start alone");
    restarted.close().expect("close the restarted host");
}

// (16) Since 0.12.205. A client asks A's lease while A's session closes for another number, so that it waits
// in the queue as the change looks there again: `instance_not_quiet`, A on the number before, no binding
// recorded and nothing adopted; the client's turn comes and its one tap goes to that emulator. Asked again,
// the change is made while another request of the client, which named A before it, has not met the queue yet:
// that one is denied, waits for nothing and taps nowhere; asked once more, it taps on the new number. Goes
// red when a request asked for the emulator before taps on the one that A is given, and when A, renumbered,
// takes no request any more.
#[test]
fn renumber_h16_no_request_asked_for_one_number_taps_on_the_other() {
    let root = TempDir::new().expect("tempdir");
    let ids = [instance_id(), instance_id(), instance_id()];
    let states = devices();
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let bench = start_on_emulator(&root, ids, &states, BEFORE, |settings| {
        settings.with_runtime_clock(clock)
    });
    let host = &bench.host;
    pause_released(host, A, 5785);
    answer_on(&bench, &root, ids, AFTER);
    let client = Tapper {
        host,
        alias: A,
        id: ids[0],
        connection: 5786,
    };
    let change = || {
        let (receipt, outcome, _) = apply(host, CHANGED, None);
        (receipt, outcome)
    };
    let tapped = || {
        let taps = states[0].input_count.load(Ordering::Acquire);
        (taps, registry_number(&bench))
    };

    let (asked, (receipt, outcome)) = client.asks_during_the_close(change);
    assert_eq!(asked.state(), RuntimeReceiptState::Queued, "{asked:?}");
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(
        problem(outcome),
        InstanceChangeProblem::InstanceNotQuiet.as_str()
    );
    assert_eq!(tapped(), (0, Some(BEFORE.index)), "nothing changed");
    assert_eq!(bound_records(host, A).len(), 1);
    assert!(bench.reader.adopted().is_empty());
    assert!(client.taps_in_turn(&asked), "its turn comes");
    assert_eq!(tapped(), (1, Some(BEFORE.index)), "on the one before");

    let (asked, (receipt, outcome)) = client.asks_before(change);
    assert!(outcome.is_none(), "{outcome:?}");
    assert_changed(&receipt, ids, &renumbered(NUMBER), false);
    assert_asked_too_late(host, &asked, "A renumbered");
    assert!(!client.taps_in_turn(&asked));
    assert_eq!(claims_of_a(host), (None, Vec::new()));
    assert_eq!(tapped(), (1, Some(AFTER.index)), "none on the one after");

    assert!(client.taps_in_turn(&client.asks()), "asked once more");
    assert_eq!(tapped(), (2, Some(AFTER.index)));
    assert!(host.fatal_error().expect("runtime health").is_none());
    bench.host.close().expect("close the host");
}

/// A on the emulator [`BEFORE`], its session open, paused by a person; the file that puts it on [`AFTER`],
/// not applied yet; and what a client asks of A while it is.
struct Meanwhile {
    ids: [InstanceId; 3],
    state: Arc<FakeState>,
    bench: EditBench,
    request: RuntimeRequest,
    /// The host's root, and the package the request names: it goes last.
    _root: TempDir,
}

impl Meanwhile {
    /// The client's request is made by `request` on the root and A's device, before the host starts.
    fn start(request: impl FnOnce(&TempDir, &FakeState) -> RuntimeRequest) -> Self {
        let root = TempDir::new().expect("tempdir");
        let ids = [instance_id(), instance_id(), instance_id()];
        let states = devices();
        let request = request(&root, &states[0]);
        let bench = start_on_emulator(&root, ids, &states, BEFORE, |settings| settings);
        pause_released(&bench.host, A, 5790);
        answer_on(&bench, &root, ids, AFTER);
        Self {
            ids,
            state: Arc::clone(&states[0]),
            bench,
            request,
            _root: root,
        }
    }

    /// The client's answer, on a connection of its own.
    fn answer(&self) -> RuntimeReceipt {
        self.bench
            .host
            .process_request_for_test(&self.request, ConnectionId::new(5791).expect("connection"))
            .expect("the client's answer")
    }

    /// Whether the client's request recorded an `event_type`.
    fn recorded(&self, event_type: EventType) -> bool {
        of_request(&self.bench.host, self.request.request_id())
            .iter()
            .any(|event| event.event_type() == event_type)
    }

    /// How often A's device took an input, a command of its application and a picture, whichever emulator
    /// it was on.
    fn touched(&self) -> [usize; 3] {
        [
            &self.state.input_count,
            &self.state.application_count,
            &self.state.capture_count,
        ]
        .map(|count| count.load(Ordering::Acquire))
    }

    /// A's emulator is changed while the client's request is on its way: the change closed A's session when
    /// the request names A and makes ready what it does, and is made when the request meets A's queue.
    /// The client's answer, with what holds of every such request: the change completes, A is on the new
    /// number, and nothing of the request reached either emulator: it got no lease, waits for nothing and
    /// A's device is as untouched as before.
    fn asked_too_late(&self, label: &str) -> RuntimeReceipt {
        let host = &self.bench.host;
        let before = self.touched();
        let (closed, look) = stop_at(host, MembershipPoint::SessionClosed);
        let (ready, ask) = stop_at(host, MembershipPoint::LeaseAsked);
        let ((receipt, outcome, _), answer) = thread::scope(|scope| {
            let changing = scope.spawn(|| apply(host, CHANGED, None));
            closed
                .recv_timeout(GATE_WAIT)
                .expect("A's session is closed");
            let asking = scope.spawn(|| self.answer());
            ready
                .recv_timeout(GATE_WAIT)
                .expect("the request is ready for the queue");
            look.send(()).expect("let the change go on");
            let changed = changing.join().expect("the change's thread");
            ask.send(()).expect("let the request go on");
            (changed, asking.join().expect("the client's thread"))
        });
        assert!(outcome.is_none(), "{label}: {outcome:?}");
        assert_changed(&receipt, self.ids, &renumbered(NUMBER), false);
        assert_eq!(registry_number(&self.bench), Some(AFTER.index), "{label}");
        assert!(
            !self.recorded(EventType::LeaseGranted),
            "{label}: no lease: {answer:?}"
        );
        assert_eq!(claims_of_a(host), (None, Vec::new()), "{label}");
        assert_eq!(self.touched(), before, "{label}: neither emulator");
        answer
    }

    /// A's emulator is changed while the client's request, which came as A's session closed for it, waits in
    /// A's queue as `kind`: the change is refused `instance_not_quiet`, A on the number before and nothing
    /// adopted, and the request has its turn there.
    fn waited_in_the_queue(&self, kind: ClaimKind, label: &str) {
        let host = &self.bench.host;
        let (closed, look) = stop_at(host, MembershipPoint::SessionClosed);
        let ((receipt, outcome, _), answer) = thread::scope(|scope| {
            let changing = scope.spawn(|| apply(host, CHANGED, None));
            closed
                .recv_timeout(GATE_WAIT)
                .expect("A's session is closed");
            let asking = scope.spawn(|| self.answer());
            wait_until("the client's request in A's queue", || {
                claims_of_a(host) == (None, vec![kind])
            });
            look.send(()).expect("let the change go on");
            let changed = changing.join().expect("the change's thread");
            (changed, asking.join().expect("the client's thread"))
        });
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
        assert_eq!(registry_number(&self.bench), Some(BEFORE.index), "{label}");
        assert!(self.bench.reader.adopted().is_empty(), "{label}");
        assert_ne!(
            answer.state(),
            RuntimeReceiptState::Denied,
            "{label}: {answer:?}"
        );
        assert!(
            self.recorded(EventType::LeaseGranted),
            "{label}: its turn comes: {answer:?}"
        );
    }

    fn end(self) {
        let host = self.bench.host;
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the host");
    }
}

/// A person's request from the command line.
fn from_the_cli(operation: impl FnOnce(&IdentifierIssuer) -> RuntimeOperation) -> RuntimeRequest {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let operation = operation(&ids);
    runtime_request(&ids, operation)
}

/// A direct run of A, which takes one input on `state`, its package under `root`.
fn direct_run(root: &TempDir, state: &FakeState) -> RuntimeRequest {
    let task = ContainedTaskRequest::new(direct_run_package(root, state)).expect("task request");
    from_the_cli(|ids| {
        RuntimeOperation::run_contained_task(A, ids.mint_holder_id().expect("holder"), task)
    })
}

fn safe_reset() -> RuntimeRequest {
    from_the_cli(|ids| RuntimeOperation::safe_reset(A, ids.mint_holder_id().expect("holder")))
}

fn application_command(action: ApplicationLifecycleAction) -> RuntimeRequest {
    from_the_cli(|ids| {
        RuntimeOperation::application_lifecycle(A, ids.mint_holder_id().expect("holder"), action)
    })
}

/// One step of the Lab on A by `selection`, its package under `root`: a page where a tap leads to another.
fn lab_step(root: &TempDir, selection: LabOperationSelection) -> RuntimeRequest {
    let package = write_package(
        root,
        (2, 1),
        json!({
            "id": OPERATION,
            "from": "page_a",
            "to": "page_b",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }),
    );
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        unix_ms_now().expect("wall clock"),
        RuntimeOperation::RunContainedLabOperation {
            instance_alias: A.to_owned(),
            holder_id: *ids.mint_holder_id().expect("holder").transport(),
            request: ContainedLabOperationRequest {
                package_path: text(&package),
                selection,
                projection_hint: LabProjectionHint::default(),
                after: None,
            },
        },
    )
    .expect("runtime request")
}

// (17) Since 0.12.205. A direct run of A is asked while A's session closes for another number: it names A,
// registers itself and reads its package, and meets A's queue once the change is made, which looked at a
// queue and a lease that knew nothing of it. It is denied `runtime_instance_identity_mismatch`, without a
// lease, a picture or an input on either emulator. Goes red when the run is judged by the registration A has
// as it asks: it then runs whole on the new number.
#[test]
fn renumber_h17_a_direct_run_reading_its_package_through_the_change_runs_on_neither_number() {
    let meanwhile = Meanwhile::start(direct_run);
    let answer = meanwhile.asked_too_late("a direct run");
    assert_asked_too_late(&meanwhile.bench.host, &answer, "a direct run");
    meanwhile.end();
}

// (18) As (17), a step of the Lab: a tap by its coordinates, and an operation its package declares. Each
// fails at its lease with that code, in its own record, no input sent: its display rule was settled by the
// emulator before. Goes red when a step takes its lease by the registration A has as it asks.
#[test]
fn renumber_h18_a_lab_step_reading_its_package_through_the_change_taps_on_neither_number() {
    for (label, selection) in [
        (
            "a tap of the Lab",
            LabOperationSelection::Coordinates {
                action: InputAction::Tap { x: 1, y: 0 },
            },
        ),
        (
            "an operation of the Lab",
            LabOperationSelection::Operation {
                operation_id: OPERATION.to_owned(),
                seed: None,
            },
        ),
    ] {
        let meanwhile = Meanwhile::start(|root, _| lab_step(root, selection));
        let answer = meanwhile.asked_too_late(label);
        assert_eq!(
            answer.state(),
            RuntimeReceiptState::Failed,
            "{label}: {answer:?}"
        );
        let Some(RuntimeResult::ContainedLabOperation { operation }) = answer.result() else {
            panic!("{label}: the operation's record: {answer:?}");
        };
        let record = &operation.record;
        let failure = record.failure.as_ref().expect("the operation's failure");
        assert_eq!(failure.stage, LabOperationStage::Lease, "{label}");
        assert_eq!(
            failure.code,
            HostCode::RuntimeInstanceIdentityMismatch.as_str(),
            "{label}"
        );
        assert_eq!(failure.error.code, RuntimeErrorCode::RuntimeBusy, "{label}");
        assert!(!record.input_returned, "{label}");
        assert!(record.prepared.lease_id.is_none(), "{label}");
        meanwhile.end();
    }
}

// (19) As (17), a person's reset of A. Goes red when it resets the new emulator.
#[test]
fn renumber_h19_a_reset_named_before_the_change_resets_neither_number() {
    let meanwhile = Meanwhile::start(|_, _| safe_reset());
    let answer = meanwhile.asked_too_late("a reset");
    assert_asked_too_late(&meanwhile.bench.host, &answer, "a reset");
    meanwhile.end();
}

// (20) As (17), a launch and a stop of A's application. Goes red when either reaches the new emulator.
#[test]
fn renumber_h20_an_application_command_named_before_the_change_reaches_neither_number() {
    for action in [
        ApplicationLifecycleAction::Launch,
        ApplicationLifecycleAction::Stop,
    ] {
        let label = format!("{action:?} of the application");
        let meanwhile = Meanwhile::start(|_, _| application_command(action));
        let answer = meanwhile.asked_too_late(&label);
        assert_asked_too_late(&meanwhile.bench.host, &answer, &label);
        meanwhile.end();
    }
}

// (21) As (17), a start and a stop of A's emulator. Goes red when either is granted A's key after the change,
// which would drive the new emulator.
#[test]
fn renumber_h21_an_emulator_control_named_before_the_change_drives_neither_number() {
    for action in [EmulatorInstanceAction::Start, EmulatorInstanceAction::Stop] {
        let label = format!("{action:?} of the emulator");
        let meanwhile = Meanwhile::start(|_, _| {
            from_the_cli(|_| RuntimeOperation::ControlEmulatorInstance {
                instance_alias: A.to_owned(),
                action,
            })
        });
        let answer = meanwhile.asked_too_late(&label);
        assert_asked_too_late(&meanwhile.bench.host, &answer, &label);
        meanwhile.end();
    }
}

// (22) The same requests where they reach A's queue while A's session still closes, each waiting there for
// its turn: the change finds it at its last look and is refused, and the run, the reset and the launch have
// their turn on the number before. (An emulator control that waits is among the refusals of (4); a step of
// the Lab never waits in the queue.) Goes red when what a request brings to the queue denies it on the
// device it was asked for, and when the change goes on over it.
#[test]
fn renumber_h22_a_request_that_waits_as_the_session_closes_is_served_on_the_number_before() {
    let waits = |label: &str, kind: ClaimKind, meanwhile: Meanwhile| {
        meanwhile.waited_in_the_queue(kind, label);
        meanwhile.end();
    };
    waits(
        "a direct run",
        ClaimKind::DirectTaskRun,
        Meanwhile::start(direct_run),
    );
    waits(
        "a reset",
        ClaimKind::InputLifecycle,
        Meanwhile::start(|_, _| safe_reset()),
    );
    waits(
        "a launch",
        ClaimKind::InputLifecycle,
        Meanwhile::start(|_, _| application_command(ApplicationLifecycleAction::Launch)),
    );
}

// (23) On a host of its own, whose emulator's status is scripted: a direct run named A and made ready what
// it does when A's emulator, the same one, answers at another port. A person's self-check recognizes it, so
// A is bound to that port in place, before the run meets A's queue. No device was changed: the run gets its
// lease, sends its input and ends a success. Goes red when a port bound anew gives the instance another
// registration, which would deny what was asked of it each time its emulator comes back at another port.
#[test]
fn renumber_h23_a_run_whose_emulator_answers_at_another_port_meanwhile_still_runs() {
    let root = TempDir::new().expect("tempdir");
    let [state, ..] = devices();
    state.emulator_control.store(true, Ordering::Release);
    let run = direct_run(&root, &state);
    let provider = FakeProvider::one(A, instance_id(), Arc::clone(&state));
    let host = RuntimeHost::start(config(&root), Arc::new(provider)).expect("the host starts");
    let moved = FAKE_EMULATOR_PORT + 1;
    state.emulator.script_read(running_state(moved));
    let (ready, go_on) = stop_at(&host, MembershipPoint::LeaseAsked);
    let ran = thread::scope(|scope| {
        let running = scope.spawn(|| {
            host.process_request_for_test(&run, ConnectionId::new(5795).expect("connection"))
                .expect("the run's answer")
        });
        ready
            .recv_timeout(GATE_WAIT)
            .expect("the run is ready for the queue");
        assert_eq!(
            instance_status(&host, A).adb_port(),
            Some(FAKE_EMULATOR_PORT),
            "the port A had as the run named it"
        );
        let (checked, outcome, _) = ask(
            &host,
            RuntimeOperation::SelfCheckInstance {
                instance_alias: A.to_owned(),
                accept_name: None,
            },
        );
        assert!(outcome.is_none(), "{checked:?} {outcome:?}");
        assert_eq!(
            instance_status(&host, A).adb_port(),
            Some(moved),
            "bound in place: {checked:?}"
        );
        go_on.send(()).expect("let the run go on");
        running.join().expect("the run's thread")
    });
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert!(
        matches!(
            ran.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        ),
        "{ran:?}"
    );
    assert!(state.input_count.load(Ordering::Acquire) > 0, "it ran");
    assert_eq!(instance_status(&host, A).adb_port(), Some(moved));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// (14) The real registry: the new registration of A is built and resolved while the one before stays in
// use, and is refused for an instance the table does not hold under that alias and id. Once it takes its
// place, every read by a number goes to the new one: the emulator's status, the capture's index and port,
// and the state of A's application that a paired open reads, which is read again and not kept; the
// binding, which a start, a stop and the reads of the emulator's processes name, is the new one, and the
// backends are the file's until those in effect are taken again. B's entry stays as it was. Goes red when
// any of them keeps the number of before.
#[test]
fn renumber_t1_a_replaced_registration_answers_for_the_new_number_alone() {
    let [a, b, stranger] = [(); 3].map(|()| instance_id());
    let other = Emulator {
        index: 5,
        name: "neutral-three",
        running: true,
    };
    let (nemu_touch, nemu) = (TouchBackendChoice::NemuIpc, CaptureBackendChoice::NemuIpc);
    let states = Arc::new(Mutex::new(Vec::new()));
    let applications = Arc::new(Mutex::new(Vec::new()));
    let opens = Arc::new(Mutex::new(Vec::new()));
    let registry = ExecutionBackendRegistry::new([
        BEFORE.registration(A, a, nemu_touch, nemu),
        other.registration(B, b, nemu_touch, nemu),
    ])
    .expect("the registry of A and B")
    .with_manager_version_reader(accepted_version)
    .with_instance_state_reader({
        let states = Arc::clone(&states);
        move |_, index| {
            states.lock().expect("the reads").push(index);
            Ok(InstanceState {
                process_started: true,
                android_started: true,
                adb_port: mumu_instance_port(index),
                player_state: None,
                launch_err_code: 0,
                launch_err_msg: String::new(),
                instance_name: None,
            })
        }
    })
    .with_application_state_reader({
        let applications = Arc::clone(&applications);
        move |_, index, _| {
            applications.lock().expect("the reads").push(index);
            Ok(MumuApplicationState::Running)
        }
    })
    .with_nemu_session_opener({
        let opens = Arc::clone(&opens);
        move |capture, _, _, _| {
            opens
                .lock()
                .expect("the opens")
                .push(capture.nemu.instance_id);
            Err(DeviceError::fatal(
                "fixture paired open: no device in a test",
            ))
        }
    });
    let numbered = |alias: &str| {
        registry
            .resolve(alias)
            .expect("a registered instance")
            .adb_endpoint()
            .and_then(ResolvedInstanceEndpoint::discovered_binding)
            .map(DiscoveredInstanceBinding::instance_index)
    };
    let open = |alias: &str| {
        assert!(
            registry.open_nemu_session(alias, None).is_err(),
            "no device in a test"
        );
    };
    open(A);
    open(A);
    let instructed = || {
        registry
            .switch_instance_backends(
                A,
                TouchBackendChoice::AdbShellInput,
                CaptureBackendChoice::NemuIpc,
            )
            .expect("the backends an instruction sets");
    };
    instructed();

    for (alias, id) in [(C, a), (A, stranger)] {
        assert!(
            registry
                .stage_replacement(InstanceSpec::real(
                    AFTER.registration(alias, id, nemu_touch, nemu)
                ))
                .is_err(),
            "an instance the table does not hold"
        );
    }
    let staged = registry
        .stage_replacement(InstanceSpec::real(
            AFTER.registration(A, a, nemu_touch, nemu),
        ))
        .expect("A's new registration");
    assert_eq!(numbered(A), Some(BEFORE.index), "not in use yet");
    registry
        .replace_registered(staged)
        .expect("A's new registration in use");

    assert_eq!(numbered(A), Some(AFTER.index));
    let backends = || {
        let resolved = registry.resolve(A).expect("A");
        let configuration = resolved.configuration().expect("A's configuration");
        [
            configuration.input_backend.clone(),
            configuration.capture_backend.clone(),
        ]
    };
    assert_eq!(backends(), ["nemu_ipc", "nemu_ipc"], "the file's");
    open(A);
    assert_eq!(
        *applications.lock().expect("the reads"),
        [BEFORE.index, AFTER.index],
        "the application's state is read once on each number"
    );
    let opened = [BEFORE, BEFORE, AFTER].map(|emulator| Some(i32::from(emulator.index)));
    assert_eq!(*opens.lock().expect("the opens"), opened);
    states.lock().expect("the reads").clear();
    registry.read_instance_state(A).expect("A's emulator");
    assert_eq!(*states.lock().expect("the reads"), [AFTER.index]);
    let capture = registry.capture_for_open(A).expect("A's capture");
    assert_eq!(capture.nemu.instance_id, Some(i32::from(AFTER.index)));
    assert_eq!(capture.target.port, AFTER.port());
    instructed();
    assert_eq!(backends(), ["adb_shell_input", "nemu_ipc"]);

    assert_eq!(numbered(B), Some(other.index), "B's entry stays");
    let capture = registry.capture_for_open(B).expect("B's capture");
    assert_eq!(capture.nemu.instance_id, Some(i32::from(other.index)));
}
