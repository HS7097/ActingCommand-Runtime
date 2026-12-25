// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #369 S2+S3b (model-369-queue v3.1 §7 row 4): the per-instance workers, a failed
//! policy run's hand-off to its ladder, the ladder's one continuous hold, and the startup
//! claim. The ladder's emulator-restart rung runs only on a fake given emulator control and a
//! discovery binding (`bind_fake_emulator`, review C-2); elsewhere it is skipped. A startup
//! claim on its own is queued without the control (`schedule_startup_package_for_test`).
//! Workflow #369 S6b (§7 row 7): an operator emulator control on that fake, as a holder of the
//! instance's key, and its hand-off to the startup claim or a ladder.

use super::*;
use crate::host::ContainedTaskCheckpointPoint as LapsePoint;
use actingcommand_contract::{
    DiagnosticCode, LeasePayload, RecoveryLadderOutcome, RecoveryRung, RecoveryRungOutcome,
    RequestId, RuntimeLifecyclePhase, RuntimePayload, SchedulerPayload, SchedulingPauseScope,
    StartupPackageDisposition,
};
use actingcommand_scheduler::ClaimKind;

const WAIT: Duration = Duration::from_secs(120);
const STARTUP_ALIAS: &str = "startup.instance";
/// The crash point of the coordinator's ruling of 12-09, row 4: a handset's start gate could not
/// read its screen (until 0.12.185 the foreground gate refused the run's first tap), the run
/// committed its terminal and its lease was released; the process ends before
/// `policy.execution_recorded`.
const START_GATE_ENDED_POINT: &str = "start_gate_ended_before_policy_execution";
/// The start gate's code, which the row's run ends with and its child's task-stage trigger item
/// names.
const START_GATE_ENDED_CODE: &str = super::gate_sched_terminal::UNREADABLE;

pub(super) fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// #71 FLK-20: [`wait_until`] whose timeout also says what `standing` reads of the state the wait
/// is for when it gives up (where each ladder stands, say), so that the failure names its cause.
pub(super) fn wait_until_or(
    what: &str,
    mut ready: impl FnMut() -> bool,
    mut standing: impl FnMut() -> String,
) {
    let deadline = Instant::now() + WAIT;
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}; {}",
            standing()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

pub(super) fn all_events(host: &RuntimeHost) -> Vec<PersistedEvent> {
    host.query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events")
}

pub(super) fn phases(events: &[PersistedEvent]) -> Vec<(&PersistedEvent, RuntimeLifecyclePhase)> {
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::LifecycleObserved(value)) => {
                Some((event, value.phase()))
            }
            _ => None,
        })
        .collect()
}

pub(super) fn ladder_finished(
    events: &[PersistedEvent],
) -> Option<(&PersistedEvent, RecoveryLadderOutcome, u8)> {
    phases(events)
        .into_iter()
        .find_map(|(event, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderFinished {
                ladder_result,
                rungs_tried,
                ..
            } => Some((event, ladder_result, rungs_tried)),
            _ => None,
        })
}

/// Ledger revision 3 (#378 A3): the code of the ladder end's outcome (an exhausted climb's why).
pub(super) fn ladder_end_code(event: &PersistedEvent) -> Option<&str> {
    match event.payload() {
        EventPayload::Runtime(RuntimePayload::LifecycleObserved(value)) => {
            value.outcome().map(|outcome| outcome.code().as_str())
        }
        _ => None,
    }
}

/// Each finished rung with its result and, ledger revision 3 (#378 A3), the code of its
/// outcome (the former `reason`): for a rung a holding interruption ended, the code of the
/// interruption its `recovery_ladder_interrupted` outcome is caused by.
pub(super) fn rung_outcomes(
    events: &[PersistedEvent],
) -> Vec<(RecoveryRung, RecoveryRungOutcome, Option<String>)> {
    phases(events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryRungFinished {
                rung,
                rung_result,
                outcome,
                ..
            } => Some((
                rung,
                rung_result,
                outcome.map(|outcome| {
                    let reason = if outcome.code().as_str() == "recovery_ladder_interrupted" {
                        outcome
                            .causes()
                            .first()
                            .map_or(&outcome, |link| link.outcome())
                    } else {
                        &outcome
                    };
                    reason.code().as_str().to_owned()
                }),
            )),
            _ => None,
        })
        .collect()
}

/// The outcome of a `runtime.failed` record: ledger revision 3 (#378 A3) records the failure
/// there instead of `code=<code>` and `key=value` tokens in a diagnostic message.
fn failure_outcome(event: &PersistedEvent) -> Option<&actingcommand_contract::outcome::Outcome> {
    match event.payload() {
        EventPayload::Runtime(RuntimePayload::Failed(record)) => Some(record.outcome()),
        _ => None,
    }
}

/// Whether `event` is a `runtime.failed` record whose outcome has the code `spelling`.
fn failure_coded(event: &PersistedEvent, spelling: &str) -> bool {
    failure_outcome(event).is_some_and(|outcome| outcome.code().as_str() == spelling)
}

fn count(events: &[PersistedEvent], event_type: EventType) -> usize {
    events
        .iter()
        .filter(|event| event.event_type() == event_type)
        .count()
}

/// The ladder finished and released its key: nothing holds the instance any more.
pub(super) fn wait_for_ladder_end(host: &RuntimeHost, instance_alias: &str) {
    wait_until("the ladder's end and its release", || {
        ladder_finished(&all_events(host)).is_some()
            && host
                .instance_claims_for_test(instance_alias)
                .expect("instance claims")
                .0
                .is_none()
    });
}

/// A rung run is in flight: the ladder queued its continuation just before it.
fn wait_for_rung_run(host: &RuntimeHost, instance_alias: &str) {
    wait_until("a rung run on the ladder's key", || {
        let (holder, queued) = host
            .instance_claims_for_test(instance_alias)
            .expect("instance claims");
        holder == Some(ClaimKind::Ladder) && queued.contains(&ClaimKind::LadderContinuation)
    });
}

pub(super) struct LadderRun {
    pub(super) root: TempDir,
    config: RuntimeHostConfig,
    instance_id: InstanceId,
    pub(super) host: RuntimeHost,
    pub(super) state: Arc<FakeState>,
    pub(super) context: Box<PolicyRunContext>,
    request: ContainedTaskRequest,
}

/// A physical policy run that binds a return-home package, on an instance whose startup package
/// is configured, admitted and then left with captures that stay unknown: the run fails with a
/// stuck-recovery trigger, and so does every rung run, each `capture_delay_ms` per capture. The
/// ladder runs rung 1 and rung 2 on its key; rung 3 is skipped (no emulator control; see
/// `emulator_ladder_fixture`).
fn ladder_fixture(capture_delay_ms: u64) -> LadderRun {
    ladder_fixture_with(capture_delay_ms, |_, _, _| {})
}

/// `ladder_fixture` with `prepare` applied to the started host before the run's admission.
fn ladder_fixture_with(
    capture_delay_ms: u64,
    prepare: impl FnOnce(&RuntimeHost, InstanceId, &FakeState),
) -> LadderRun {
    let root = TempDir::new().expect("tempdir");
    let (host_config, request) = ladder_setup(root.path());
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    let registered = instance_id();
    let host = RuntimeHost::start(
        host_config.clone(),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            registered,
            Arc::clone(&state),
        )),
    )
    .expect("physical runtime host");
    prepare(&host, registered, state.as_ref());
    let context = admit_ladder_run(&host, &request);
    state.unknown_capture.store(true, Ordering::Release);
    state
        .capture_delay_ms
        .store(capture_delay_ms, Ordering::Release);
    LadderRun {
        root,
        config: host_config,
        instance_id: registered,
        host,
        state,
        context,
        request,
    }
}

/// The ladder fixture's packages under `root`, its host configuration (the test `config`, with
/// the scheduled package as the procedure's primary and as the instance's startup package) and
/// the scheduled run's request, which binds the return-home package.
pub(super) fn ladder_setup(root: &Path) -> (RuntimeHostConfig, ContainedTaskRequest) {
    ladder_setup_with_package(root, &neutral_contained_task_package(true))
}

/// `ladder_setup` with `package` as the scheduled package and the instance's startup package
/// (Workflow #387 D1c: a scheduled run of NAV-6's run package, N6-9's ladder half).
pub(super) fn ladder_setup_with_package(
    root: &Path,
    package: &[u8],
) -> (RuntimeHostConfig, ContainedTaskRequest) {
    ladder_setup_with_packages(
        root,
        package,
        &neutral_non_home_start_contained_task_package(true),
    )
}

/// `ladder_setup_with_package` with `return_home` as the scheduled run's bound recovery package,
/// the package the ladder's return-home rung runs (#411 A56: one whose entry lists a page).
pub(super) fn ladder_setup_with_packages(
    root: &Path,
    package: &[u8],
    return_home: &[u8],
) -> (RuntimeHostConfig, ContainedTaskRequest) {
    let package_path = root.join("physical-scheduled-task.zip");
    fs::write(&package_path, package).expect("write scheduled package");
    let return_home_path = root.join("return-home.zip");
    fs::write(&return_home_path, return_home).expect("write return-home package");
    let startup = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .expect("startup package");
    let host_config = RuntimeHostConfig::new(root, b"runtime-host-test-salt")
        .with_policy_inputs(PolicyInputSnapshot::new(policy_facts(), policy_resources()))
        .with_procedure_manifest(procedure_manifest_with_primary(
            package,
            vec!["after_observation".to_owned()],
        ))
        .with_io_timeout(Duration::from_millis(500))
        .with_scheduler(SchedulerConfig {
            maximum_client_heartbeat_interval_ms: 20,
            takeover_cooldown_ms: 40,
            lease_ttl_ms: 5_000,
            ..SchedulerConfig::default()
        })
        .with_startup_packages(BTreeMap::from([(
            POLICY_INSTANCE_ALIAS.to_owned(),
            startup,
        )]))
        .with_scheduled_procedures(["procedure.observe".to_owned()]);
    let request = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .and_then(|request| {
            request.with_recovery(ContainedTaskRecoveryBinding::new(
                return_home_path.to_string_lossy().into_owned(),
            )?)
        })
        .expect("scheduled package request");
    (host_config, request)
}

/// Activates the policy catalog and admits the scheduled run.
pub(super) fn admit_ladder_run(
    host: &RuntimeHost,
    request: &ContainedTaskRequest,
) -> Box<PolicyRunContext> {
    host.activate_policy_catalog(&policy_sources(1))
        .expect("activate policy catalog");
    let (_, intent, reasons) = evaluated_policy_dispatch(host, PolicyTrigger::FactsChanged);
    record_policy_approval(host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &reasons, &policy_context(host, &intent), request)
        .expect("policy admission")
    else {
        panic!("expected a policy run context")
    };
    context
}

impl LadderRun {
    /// Runs the scheduled task; its failure hands the key to the ladder.
    pub(super) fn fail_scheduled_run(&self) {
        let error = self
            .host
            .run_scheduled_contained_task(&self.context, &self.request)
            .expect_err("the scheduled run fails");
        // Workflow #387 D1c: a code the default trigger item `pack_logic` matches by its class.
        assert!(
            !error.is_fatal()
                && actingcommand_runtime_config::ladder_class_of(
                    received_code(error.code()).as_str()
                ) == Some(actingcommand_contract::outcome::LadderClass::PackLogicMismatch),
            "a stuck-recovery trigger: {}",
            error.code()
        );
    }
}

/// Workflow #369 §6, H-1, H-3, E6 (and C12): the incident replay. The failed run's lease end
/// hands the key to its ladder (the claim's own records first, then the transfer and the run's
/// release); the rungs run on the ladder's key with no lease of their own, each release handing
/// the key back to the ladder's continuation; nothing else is granted the instance until the
/// ladder's own release; no rung meets `lease_busy`, and no ladder is suppressed.
#[test]
fn a_failed_policy_run_hands_its_key_to_its_ladder_which_holds_it_through_every_rung() {
    let run = ladder_fixture(0);
    run.fail_scheduled_run();
    wait_for_ladder_end(&run.host, POLICY_INSTANCE_ALIAS);
    let events = all_events(&run.host);
    let run_id = run.context.run_id();
    let correlation_id = run.context.correlation_id();

    let run_releases = events
        .iter()
        .filter(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().run_id() == Some(&run_id)
        })
        .collect::<Vec<_>>();
    let [run_release] = run_releases.as_slice() else {
        panic!(
            "one run-linked release of the failed run: {}",
            run_releases.len()
        );
    };
    let hand_offs = events
        .iter()
        .filter(|event| {
            event.event_type() == EventType::LeaseTransferred
                && event.links().correlation_id() == Some(&correlation_id)
                && event.links().run_id().is_none()
                && event.sequence() < run_release.sequence()
        })
        .collect::<Vec<_>>();
    let [hand_off] = hand_offs.as_slice() else {
        panic!(
            "one hand-off inside the run's lease end: {}",
            hand_offs.len()
        );
    };
    let ladder_request = *hand_off.links().request_id().expect("ladder claim request");
    let EventPayload::Lease(LeasePayload::Transferred(transfer)) = hand_off.payload() else {
        panic!("hand-off payload");
    };
    assert_eq!(transfer.queued_request_id(), ladder_request);
    assert_eq!(transfer.priority(), LeasePriority::High);
    assert_eq!(
        transfer.from_lease_id(),
        run.context.lease_token().lease_id()
    );
    // Review L-2: the ladder claim's own records, then the receiver's intent, before the transfer.
    assert_eq!(
        events
            .iter()
            .filter(|event| {
                event.links().request_id() == Some(&ladder_request)
                    && event.sequence() < hand_off.sequence()
            })
            .map(|event| event.event_type())
            .collect::<Vec<_>>(),
        vec![
            EventType::LeaseRequested,
            EventType::SchedulerQueued,
            EventType::LeaseTransitionIntent,
        ]
    );
    let queued = events
        .iter()
        .find(|event| {
            event.event_type() == EventType::SchedulerQueued
                && event.links().request_id() == Some(&ladder_request)
        })
        .expect("the ladder claim's scheduler.queued");
    let EventPayload::Scheduler(SchedulerPayload::Queued(queued)) = queued.payload() else {
        panic!("queued payload");
    };
    assert_eq!(queued.deadline_monotonic_ms(), u64::MAX);
    assert_eq!(queued.priority(), LeasePriority::High);
    assert!(!queued.preempt_requested());
    let task_failed = events
        .iter()
        .find(|event| {
            event.event_type() == EventType::TaskFailed && event.links().run_id() == Some(&run_id)
        })
        .expect("the run's task.failed");
    assert!(task_failed.sequence() < hand_off.sequence());

    // The ladder's key: the hand-off's lease, then every continuation's.
    let mut chain = vec![transfer.to_lease_id()];
    let mut continuations = Vec::new();
    for event in &events {
        if let EventPayload::Lease(LeasePayload::Transferred(next)) = event.payload()
            && chain.contains(&next.from_lease_id())
        {
            chain.push(next.to_lease_id());
            continuations.push(next.queued_request_id());
        }
    }
    assert_eq!(continuations.len(), 2, "one continuation per rung run");
    let rung_runs = events
        .iter()
        .filter(|event| {
            event
                .links()
                .lease_id()
                .is_some_and(|lease| chain.contains(lease))
        })
        .filter_map(|event| event.links().run_id().copied())
        .filter(|rung_run| *rung_run != run_id)
        .collect::<BTreeSet<_>>();
    assert_eq!(rung_runs.len(), 2, "rung 1 and rung 2 run on the key");
    for rung_run in &rung_runs {
        let releases = events
            .iter()
            .filter(|event| {
                event.event_type() == EventType::LeaseReleased
                    && event.links().run_id() == Some(rung_run)
            })
            .collect::<Vec<_>>();
        let [release] = releases.as_slice() else {
            panic!("one run-linked release per rung run: {}", releases.len());
        };
        assert!(chain.contains(release.links().lease_id().expect("rung release lease")));
        assert_eq!(
            release.payload().effect_disposition(),
            Some(EffectDisposition::Performed)
        );
    }
    // C12: only the policy dispatch was ever granted a lease; the ladder claim and the two
    // continuations were requested and handed the key, and no rung requested one.
    assert_eq!(count(&events, EventType::LeaseGranted), 1);
    assert_eq!(count(&events, EventType::LeaseRequested), 4);
    // E6: no run-less artifact is written under the ladder's key.
    assert!(events.iter().all(|event| {
        event.artifacts().is_empty()
            || !event
                .links()
                .lease_id()
                .is_some_and(|lease| chain.contains(lease))
            || event.links().run_id().is_some()
    }));

    let (finished, outcome, rungs_tried) = ladder_finished(&events).expect("ladder finished");
    assert_eq!(outcome, RecoveryLadderOutcome::Exhausted);
    assert_eq!(rungs_tried, 2);
    // Ledger revision 3 (#378 A3): the severity is the category of the ladder end's outcome.
    assert_eq!(ladder_end_code(finished), Some("recovery_ladder_exhausted"));
    assert_eq!(finished.severity(), EventSeverity::Error);
    assert_eq!(
        rung_outcomes(&events)
            .into_iter()
            .map(|(rung, outcome, _)| (rung, outcome))
            .collect::<Vec<_>>(),
        vec![
            (RecoveryRung::ReturnHome, RecoveryRungOutcome::Failed),
            (
                RecoveryRung::ApplicationRestart,
                RecoveryRungOutcome::Failed
            ),
            (RecoveryRung::EmulatorRestart, RecoveryRungOutcome::Skipped),
        ]
    );
    let final_releases = events
        .iter()
        .filter(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().request_id() == Some(&ladder_request)
        })
        .collect::<Vec<_>>();
    let [final_release] = final_releases.as_slice() else {
        panic!("the ladder releases once: {}", final_releases.len());
    };
    assert!(final_release.links().run_id().is_none());
    assert!(final_release.sequence() > finished.sequence());
    assert!(
        chain.contains(
            final_release
                .links()
                .lease_id()
                .expect("ladder release lease")
        )
    );
    // M-1: a failed rung run's end is an ordinary one: no ladder is suppressed or nested.
    assert!(phases(&events).iter().all(|(_, phase)| !matches!(
        phase,
        RuntimeLifecyclePhase::RecoveryLadderSuppressed { .. }
    )));
    assert_eq!(
        phases(&events)
            .iter()
            .filter(|(_, phase)| matches!(
                phase,
                RuntimeLifecyclePhase::RecoveryLadderStarted { .. }
            ))
            .count(),
        1
    );
    // No rung met `lease_busy`, and rung 2's stop ran on the key.
    assert_eq!(count(&events, EventType::SchedulerDenied), 0);
    assert!(events.iter().all(|event| {
        !failure_outcome(event).is_some_and(|outcome| {
            outcome
                .codes()
                .iter()
                .any(|code| code.as_str() == "lease_busy")
        })
    }));
    assert_eq!(run.state.application_count.load(Ordering::Acquire), 1);

    assert!(run.host.fatal_error().expect("runtime health").is_none());
    let mut client = TestClient::connect(&run.host);
    let (_, token) = client.acquire(POLICY_INSTANCE_ALIAS);
    let release = client.request(RuntimeOperation::ReleaseLease { token });
    assert_eq!(
        client.send(&release).state(),
        RuntimeReceiptState::Completed
    );
    drop(client);
    run.host.close().expect("close host");
    drop(run.root);
}

/// Workflow #369 H-3 (ruling Q8), §5.1: a pause during a rung run drains the run; its release
/// hands the key back to the ladder's continuation (the gate never holds it back), the ladder
/// sees the pause, fails its next rung with `recovery_admission_denied`, finishes exhausted at
/// Warning and releases once, and the pause completes. (A pause during the R4 readiness wait:
/// `a_pause_during_the_readiness_wait_ends_the_climb_at_warning_with_one_release`.)
#[test]
fn a_pause_during_a_rung_run_ends_the_climb_at_warning_and_completes() {
    let run = ladder_fixture(400);
    run.fail_scheduled_run();
    wait_for_rung_run(&run.host, POLICY_INSTANCE_ALIAS);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let pause = RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        unix_ms_now().expect("wall clock"),
        RuntimeOperation::PauseScheduling {
            scope: SchedulingPauseScope::Instance {
                instance_alias: POLICY_INSTANCE_ALIAS.to_owned(),
            },
            pause_reason: actingcommand_contract::SchedulingPauseReason::new(
                "s2_pause_during_climb",
            )
            .expect("pause reason"),
            drain_timeout_ms: 1_000,
            pause_mode: actingcommand_contract::SchedulingPauseMode::Stand,
            expires_at_unix_ms: None,
        },
    )
    .expect("pause request");
    let receipt = run
        .host
        .process_request_for_test(&pause, ConnectionId::new(71).expect("connection"))
        .expect("pause receipt");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    wait_for_ladder_end(&run.host, POLICY_INSTANCE_ALIAS);
    let events = all_events(&run.host);
    let (finished, outcome, _) = ladder_finished(&events).expect("ladder finished");
    assert_eq!(outcome, RecoveryLadderOutcome::Exhausted);
    // Ledger revision 3 (#378 A3): the severity is the category of the ladder end's outcome.
    assert_eq!(
        ladder_end_code(finished),
        Some("recovery_ladder_interrupted")
    );
    assert_eq!(finished.severity(), EventSeverity::Warning);
    let rungs = rung_outcomes(&events);
    assert!(
        rungs.iter().any(
            |(_, outcome, reason)| *outcome == RecoveryRungOutcome::Failed
                && reason.as_deref() == Some("recovery_admission_denied")
        ),
        "{rungs:?}"
    );
    assert!(phases(&events).iter().all(|(_, phase)| !matches!(
        phase,
        RuntimeLifecyclePhase::RecoveryLadderSuppressed { .. }
    )));
    assert!(run.host.fatal_error().expect("runtime health").is_none());
    run.host.close().expect("close host");
}

/// Review C-2 (#666): the ladder fixture on an instance with emulator control and a discovery
/// binding, so rung 3 runs its Stop and Start on the ladder's key and then the readiness wait
/// (R4). With `hold_android_boot`, Android reports no foreground activity after the Start, so
/// R4 keeps polling.
pub(super) fn emulator_ladder_fixture(capture_delay_ms: u64, hold_android_boot: bool) -> LadderRun {
    ladder_fixture_with(capture_delay_ms, |host, registered, state| {
        state
            .hold_android_boot
            .store(hold_android_boot, Ordering::Release);
        bind_fake_emulator(host, POLICY_INSTANCE_ALIAS, registered, state);
    })
}

fn emulator_actions(state: &FakeState) -> Vec<actingcommand_contract::EmulatorInstanceAction> {
    state
        .emulator_actions
        .lock()
        .expect("fake emulator actions lock")
        .clone()
}

/// Rung 3's Stop and Start ran on the fake; the ladder is in its readiness wait or later.
fn wait_for_rung_three_start(state: &FakeState) {
    use actingcommand_contract::EmulatorInstanceAction::{Start, Stop};
    wait_until("rung 3's Stop and Start", || {
        emulator_actions(state) == [Stop, Start]
    });
}

/// An instance pause with a 1 s drain, as the operator's `actingctl pause` sends it.
fn pause_instance(host: &RuntimeHost, instance_alias: &str, connection: u64) -> RuntimeReceipt {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let pause = RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        unix_ms_now().expect("wall clock"),
        RuntimeOperation::PauseScheduling {
            scope: SchedulingPauseScope::Instance {
                instance_alias: instance_alias.to_owned(),
            },
            pause_reason: actingcommand_contract::SchedulingPauseReason::new(
                "s2_pause_on_the_ladder",
            )
            .expect("pause reason"),
            drain_timeout_ms: 1_000,
            pause_mode: actingcommand_contract::SchedulingPauseMode::Stand,
            expires_at_unix_ms: None,
        },
    )
    .expect("pause request");
    host.process_request_for_test(&pause, ConnectionId::new(connection).expect("connection"))
        .expect("pause receipt")
}

/// The ladder claim's own release records (request links only), found through the hand-off
/// that took the failed run's lease.
pub(super) fn ladder_releases(
    events: &[PersistedEvent],
    run_lease: LeaseId,
) -> Vec<&PersistedEvent> {
    let ladder_request = events
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Lease(LeasePayload::Transferred(transfer))
                if transfer.from_lease_id() == run_lease =>
            {
                Some(transfer.queued_request_id())
            }
            _ => None,
        })
        .expect("the hand-off to the ladder");
    events
        .iter()
        .filter(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().request_id() == Some(&ladder_request)
        })
        .collect()
}

/// §7 row 4, H-3, review2 L7 (review C-2): a pause during rung 3's readiness wait (R4). The
/// Stop and Start ran on the ladder's key; while Android has not booted the wait polls, sees
/// the pause, fails rung 3 with `recovery_admission_denied` and ends the climb exhausted at
/// Warning; the ladder releases its key once, and the pause completes within its grace.
#[test]
fn a_pause_during_the_readiness_wait_ends_the_climb_at_warning_with_one_release() {
    let run = emulator_ladder_fixture(0, true);
    run.fail_scheduled_run();
    wait_for_rung_three_start(&run.state);
    let receipt = pause_instance(&run.host, POLICY_INSTANCE_ALIAS, 74);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "the pause completes within its grace: {receipt:?}"
    );
    wait_for_ladder_end(&run.host, POLICY_INSTANCE_ALIAS);
    let events = all_events(&run.host);
    let (finished, outcome, _) = ladder_finished(&events).expect("ladder finished");
    assert_eq!(outcome, RecoveryLadderOutcome::Exhausted);
    // Ledger revision 3 (#378 A3): the severity is the category of the ladder end's outcome.
    assert_eq!(
        ladder_end_code(finished),
        Some("recovery_ladder_interrupted")
    );
    assert_eq!(finished.severity(), EventSeverity::Warning);
    let rungs = rung_outcomes(&events);
    assert_eq!(
        rungs.last(),
        Some(&(
            RecoveryRung::EmulatorRestart,
            RecoveryRungOutcome::Failed,
            Some("recovery_admission_denied".to_owned())
        )),
        "{rungs:?}"
    );
    let releases = ladder_releases(&events, run.context.lease_token().lease_id());
    assert_eq!(releases.len(), 1, "the ladder releases its key once");
    assert!(releases[0].sequence() > finished.sequence());
    {
        use actingcommand_contract::EmulatorInstanceAction::{Start, Stop};
        assert_eq!(emulator_actions(&run.state), [Stop, Start]);
    }
    let (_, paused) = run.host.scheduling_pauses_for_test().expect("pauses");
    assert!(
        paused.contains_key(POLICY_INSTANCE_ALIAS),
        "the pause stays"
    );
    assert!(run.host.fatal_error().expect("runtime health").is_none());
    run.host.close().expect("close host");
}

/// §7 row 4, W-2 (review C-2): instance A's worker blocked in rung 3's readiness wait (R4)
/// holds only A. Instance B's startup claim is granted meanwhile and its startup run completes
/// on B's own worker, while A's ladder still holds A and is still waiting.
#[test]
fn a_ladder_blocked_in_the_readiness_wait_does_not_hold_up_another_instances_startup_claim() {
    let root = TempDir::new().expect("tempdir");
    let (host_config, request) = ladder_setup(root.path());
    let startup = ContainedTaskRequest::new(
        root.path()
            .join("physical-scheduled-task.zip")
            .to_string_lossy()
            .into_owned(),
    )
    .expect("startup package");
    let ladder_state = Arc::new(FakeState::default());
    ladder_state
        .physical_task_geometry
        .store(true, Ordering::Release);
    let startup_state = Arc::new(FakeState::default());
    startup_state
        .physical_task_geometry
        .store(true, Ordering::Release);
    startup_state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    let ladder_instance = instance_id();
    let startup_instance = instance_id();
    // The policy's configured identities are the registered aliases (both instances); only A
    // is available to the policy.
    let mut facts = policy_facts();
    let mut startup_identity = facts.instances[0].clone();
    startup_identity.instance_id = STARTUP_ALIAS.to_owned();
    startup_identity.available = false;
    facts.instances.push(startup_identity);
    let host = RuntimeHost::start(
        host_config
            .with_policy_inputs(PolicyInputSnapshot::new(facts.clone(), policy_resources()))
            .with_startup_packages(BTreeMap::from([
                (POLICY_INSTANCE_ALIAS.to_owned(), startup.clone()),
                (STARTUP_ALIAS.to_owned(), startup),
            ])),
        Arc::new(FakeProvider::from_entries([
            (
                POLICY_INSTANCE_ALIAS.to_owned(),
                ladder_instance,
                Arc::clone(&ladder_state),
            ),
            (
                STARTUP_ALIAS.to_owned(),
                startup_instance,
                Arc::clone(&startup_state),
            ),
        ])),
    )
    .expect("runtime host with two instances");
    ladder_state
        .hold_android_boot
        .store(true, Ordering::Release);
    bind_fake_emulator(&host, POLICY_INSTANCE_ALIAS, ladder_instance, &ladder_state);
    host.activate_policy_catalog(&policy_sources(1))
        .expect("activate policy catalog");
    let cycle = host
        .evaluate_policy_cycle_with_test_inputs(
            &facts,
            &policy_resources(),
            EvaluationTime {
                unix_ms: POLICY_NOW_UNIX_MS,
                monotonic_ms: POLICY_NOW_UNIX_MS,
            },
            7,
            PolicyTrigger::FactsChanged,
        )
        .expect("evaluate policy dispatch");
    let evaluation = cycle.evaluation.as_ref().expect("policy evaluation");
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.instance_id == POLICY_INSTANCE_ALIAS)
        .expect("A's dispatch intent")
        .clone();
    let reasons = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("dispatch reason chain")
        .clone();
    record_policy_approval(&host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(
            &intent,
            &reasons,
            &policy_context(&host, &intent),
            &request,
        )
        .expect("policy admission")
    else {
        panic!("expected a policy run context")
    };
    ladder_state.unknown_capture.store(true, Ordering::Release);
    let error = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails");
    // Workflow #387 D1c: a code the default trigger item `pack_logic` matches by its class.
    assert_eq!(
        actingcommand_runtime_config::ladder_class_of(received_code(error.code()).as_str()),
        Some(actingcommand_contract::outcome::LadderClass::PackLogicMismatch)
    );
    wait_for_rung_three_start(&ladder_state);
    assert_eq!(
        host.schedule_startup_package_for_test(STARTUP_ALIAS)
            .expect("schedule B's startup package"),
        StartupPackageDisposition::Scheduled
    );
    wait_until("B's startup run", || {
        host.instance_claims_for_test(STARTUP_ALIAS)
            .expect("B's claims")
            .0
            .is_none()
            && all_events(&host).iter().any(|event| {
                event.event_type() == EventType::TaskCompleted
                    && event.links().instance_id() == Some(&startup_instance)
            })
    });
    assert_eq!(
        host.instance_claims_for_test(POLICY_INSTANCE_ALIAS)
            .expect("A's claims")
            .0,
        Some(ClaimKind::Ladder),
        "A's ladder still holds A while B's startup run completed"
    );
    assert!(
        ladder_finished(&all_events(&host)).is_none(),
        "A's ladder is still waiting for readiness"
    );
    {
        use actingcommand_contract::EmulatorInstanceAction::{Start, Stop};
        assert_eq!(emulator_actions(&ladder_state), [Stop, Start]);
    }
    assert!(startup_state.capture_count.load(Ordering::Acquire) > 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Review L6 (#666), §5.10: when every rung ran and failed on its own, a holding interruption at
/// the climb's end does not soften the outcome. Rung 3's Start ends with the vendor's readiness
/// wait timing out while a pause has just closed the instance's gate: the climb is exhausted at
/// Error, the ladder releases its key once, and the pause completes.
#[test]
fn a_climb_whose_rungs_all_ran_and_failed_stays_at_error_under_a_pause_at_its_end() {
    let run = emulator_ladder_fixture(0, false);
    run.state
        .block_emulator_start
        .store(true, Ordering::Release);
    run.state.fail_emulator_start.store(true, Ordering::Release);
    run.fail_scheduled_run();
    wait_until("rung 3's Start", || {
        run.state.emulator_start_entered.load(Ordering::Acquire)
    });
    let receipt = thread::scope(|scope| {
        let host = &run.host;
        let pause = scope.spawn(move || pause_instance(host, POLICY_INSTANCE_ALIAS, 75));
        wait_until("the pause's gate", || {
            host.scheduling_pauses_for_test()
                .expect("pauses")
                .1
                .contains_key(POLICY_INSTANCE_ALIAS)
        });
        run.state
            .block_emulator_start
            .store(false, Ordering::Release);
        pause.join().expect("the pause's thread")
    });
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    wait_for_ladder_end(&run.host, POLICY_INSTANCE_ALIAS);
    let events = all_events(&run.host);
    let (finished, outcome, _) = ladder_finished(&events).expect("ladder finished");
    assert_eq!(outcome, RecoveryLadderOutcome::Exhausted);
    // Ledger revision 3 (#378 A3): the severity is the category of the ladder end's outcome.
    assert_eq!(ladder_end_code(finished), Some("recovery_ladder_exhausted"));
    assert_eq!(finished.severity(), EventSeverity::Error);
    let rungs = rung_outcomes(&events);
    assert_eq!(
        rungs.last(),
        Some(&(
            RecoveryRung::EmulatorRestart,
            RecoveryRungOutcome::Failed,
            Some("emulator_control_wait_timeout".to_owned())
        )),
        "rung 3 ran and failed on its own: {rungs:?}"
    );
    assert_eq!(
        ladder_releases(&events, run.context.lease_token().lease_id()).len(),
        1
    );
    assert!(run.host.fatal_error().expect("runtime health").is_none());
    run.host.close().expect("close host");
}

/// Review L6 (verify-666): a pause that cancels rung 3's own package run ends the climb at
/// Warning, as a pause during rung 1's or rung 2's run does: the run's `contained_task_paused`
/// is a holding interruption, not the rung's own failure. Rung 3's readiness passes here (the
/// fake's opens report a passed self-check once Android has booted), so rung 3 runs the startup
/// package on the key; the pause's drain cancels that run.
#[test]
fn a_pause_that_cancels_rung_three_s_package_run_ends_the_climb_at_warning() {
    let run = emulator_ladder_fixture(0, true);
    run.fail_scheduled_run();
    wait_for_rung_three_start(&run.state);
    // R4 polls an Android that has not booted. Its next attempt sees Android up, passes its
    // preparation, and rung 3 runs the startup package, each capture taking 3 s.
    run.state.observed_open.store(true, Ordering::Release);
    run.state.capture_delay_ms.store(3_000, Ordering::Release);
    run.state.android_down.store(false, Ordering::Release);
    wait_for_rung_run(&run.host, POLICY_INSTANCE_ALIAS);
    let receipt = pause_instance(&run.host, POLICY_INSTANCE_ALIAS, 76);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    wait_for_ladder_end(&run.host, POLICY_INSTANCE_ALIAS);
    let events = all_events(&run.host);
    assert!(
        phases(&events).iter().any(|(_, phase)| matches!(
            phase,
            RuntimeLifecyclePhase::RecoveryEnvironmentReady { .. }
        )),
        "rung 3's readiness passed"
    );
    let (finished, outcome, _) = ladder_finished(&events).expect("ladder finished");
    assert_eq!(outcome, RecoveryLadderOutcome::Exhausted);
    // Ledger revision 3 (#378 A3): the severity is the category of the ladder end's outcome.
    assert_eq!(
        ladder_end_code(finished),
        Some("recovery_ladder_interrupted")
    );
    assert_eq!(finished.severity(), EventSeverity::Warning);
    let rungs = rung_outcomes(&events);
    assert_eq!(
        rungs.last(),
        Some(&(
            RecoveryRung::EmulatorRestart,
            RecoveryRungOutcome::Failed,
            Some("contained_task_paused".to_owned())
        )),
        "{rungs:?}"
    );
    assert_eq!(
        ladder_releases(&events, run.context.lease_token().lease_id()).len(),
        1
    );
    assert!(run.host.fatal_error().expect("runtime health").is_none());
    run.host.close().expect("close host");
}

/// Workflow #369 W-2, H-3 (review L3): a shutdown during a climb cancels the queues
/// (`lease.queue_disconnected`), the worker ends the ladder with
/// `recovery_ladder_shutdown_requested` (exhausted at Warning), the host closes without a
/// fatal error and the next start finds the instance free.
#[test]
fn a_shutdown_during_a_climb_ends_the_ladder_without_a_leak_or_a_fatal_error() {
    let run = ladder_fixture(400);
    run.fail_scheduled_run();
    wait_for_rung_run(&run.host, POLICY_INSTANCE_ALIAS);
    let LadderRun {
        root,
        config: host_config,
        instance_id: registered,
        host,
        state,
        ..
    } = run;
    host.close().expect("close host during the climb");
    let events = closed_ledger_events(root.path());
    let (finished, outcome, _) = ladder_finished(&events).expect("ladder finished");
    assert_eq!(outcome, RecoveryLadderOutcome::Exhausted);
    // Ledger revision 3 (#378 A3): the severity is the category of the ladder end's outcome.
    assert_eq!(
        ladder_end_code(finished),
        Some("recovery_ladder_interrupted")
    );
    assert_eq!(finished.severity(), EventSeverity::Warning);
    let rungs = rung_outcomes(&events);
    assert!(
        rungs.iter().any(|(_, _, reason)| {
            reason.as_deref() == Some("recovery_ladder_shutdown_requested")
        }),
        "{rungs:?}"
    );
    assert!(
        events
            .iter()
            .all(|event| event.severity() != EventSeverity::Fatal),
        "no fatal record"
    );
    state.unknown_capture.store(false, Ordering::Release);
    state.capture_delay_ms.store(0, Ordering::Release);
    let reopened = RuntimeHost::start(
        host_config,
        Arc::new(FakeProvider::one(POLICY_INSTANCE_ALIAS, registered, state)),
    )
    .expect("restart after the climb");
    let (holder, queued) = reopened
        .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
        .expect("claims after restart");
    assert!(holder.is_none() && queued.is_empty(), "nothing leaked");
    assert!(reopened.fatal_error().expect("runtime health").is_none());
    reopened.close().expect("close reopened host");
}

fn startup_host(
    root: &TempDir,
    aliases: &[(&str, Arc<FakeState>)],
    deadline_ms: u64,
) -> RuntimeHost {
    startup_host_with(root, aliases, deadline_ms, |config| config)
}

/// `startup_host` with `configure` applied to its configuration.
fn startup_host_with(
    root: &TempDir,
    aliases: &[(&str, Arc<FakeState>)],
    deadline_ms: u64,
    configure: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> RuntimeHost {
    let startup = startup_package_request(root, deadline_ms);
    let mut startup_packages = BTreeMap::new();
    let mut entries = Vec::new();
    for (alias, state) in aliases {
        state.physical_task_geometry.store(true, Ordering::Release);
        state
            .transition_capture_after_input
            .store(true, Ordering::Release);
        startup_packages.insert((*alias).to_owned(), startup.clone());
        entries.push(((*alias).to_owned(), instance_id(), Arc::clone(state)));
    }
    RuntimeHost::start(
        configure(config(root).with_startup_packages(startup_packages)),
        Arc::new(FakeProvider::from_entries(entries)),
    )
    .expect("runtime host with startup packages")
}

/// The run ids of every completed contained run.
fn completed_runs(events: &[PersistedEvent]) -> Vec<RunId> {
    events
        .iter()
        .filter(|event| event.event_type() == EventType::TaskCompleted)
        .filter_map(|event| event.links().run_id().copied())
        .collect()
}

/// The neutral startup package, written under `root`, with `deadline_ms`.
fn startup_package_request(root: &TempDir, deadline_ms: u64) -> ContainedTaskRequest {
    let package = neutral_contained_task_package(true);
    let package_path = root.path().join("startup-package.zip");
    fs::write(&package_path, &package).expect("write startup package");
    ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .and_then(|request| request.with_response_deadline_ms(deadline_ms))
        .expect("startup package request")
}

/// Workflow #369 S6b: a started host whose one physical instance `STARTUP_ALIAS` (`instance`)
/// is discovery-bound to the fake emulator (`bind_fake_emulator`), with opens that pass a
/// preparation's self-check, and, when `with_startup` is set, the neutral startup package.
fn emulator_instance_host(
    root: &TempDir,
    state: &Arc<FakeState>,
    instance: InstanceId,
    with_startup: bool,
) -> RuntimeHost {
    state.physical_task_geometry.store(true, Ordering::Release);
    state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    state.observed_open.store(true, Ordering::Release);
    let mut startup_packages = BTreeMap::new();
    if with_startup {
        startup_packages.insert(
            STARTUP_ALIAS.to_owned(),
            startup_package_request(root, 60_000),
        );
    }
    let host = RuntimeHost::start(
        config(root).with_startup_packages(startup_packages),
        Arc::new(FakeProvider::one(
            STARTUP_ALIAS,
            instance,
            Arc::clone(state),
        )),
    )
    .expect("runtime host with the fake emulator");
    bind_fake_emulator(&host, STARTUP_ALIAS, instance, state);
    host
}

/// A request of `operation` from the CLI, as `actingctl` sends it.
fn cli_request(operation: RuntimeOperation) -> RuntimeRequest {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        unix_ms_now().expect("wall clock"),
        operation,
    )
    .expect("cli request")
}

/// `actingctl emulator <action>` on `STARTUP_ALIAS`: the request and its receipt.
fn control_emulator(
    host: &RuntimeHost,
    action: actingcommand_contract::EmulatorInstanceAction,
    connection: u64,
) -> (RuntimeRequest, RuntimeReceipt) {
    let request = cli_request(RuntimeOperation::ControlEmulatorInstance {
        instance_alias: STARTUP_ALIAS.to_owned(),
        action,
    });
    let receipt = host
        .process_request_for_test(&request, ConnectionId::new(connection).expect("connection"))
        .expect("emulator control receipt");
    (request, receipt)
}

/// `actingctl resume` of `STARTUP_ALIAS`: the request and its receipt.
fn resume_instance(host: &RuntimeHost, connection: u64) -> (RuntimeRequest, RuntimeReceipt) {
    let request = cli_request(RuntimeOperation::ResumeScheduling {
        scope: SchedulingPauseScope::Instance {
            instance_alias: STARTUP_ALIAS.to_owned(),
        },
        expected: None,
        person_dealt_with: false,
    });
    let receipt = host
        .process_request_for_test(&request, ConnectionId::new(connection).expect("connection"))
        .expect("resume receipt");
    (request, receipt)
}

/// The emulator control's result: its startup package disposition.
fn controlled_startup(receipt: &RuntimeReceipt) -> StartupPackageDisposition {
    match receipt.result() {
        Some(RuntimeResult::EmulatorInstanceControlled {
            startup_package, ..
        }) => *startup_package,
        _ => panic!("an emulator control result: {receipt:?}"),
    }
}

/// The events recorded under `request_id`.
fn of_request(events: &[PersistedEvent], request_id: RequestId) -> Vec<&PersistedEvent> {
    events
        .iter()
        .filter(|event| event.links().request_id() == Some(&request_id))
        .collect()
}

/// The one event of `event_type` among `events`.
fn only_one<'a>(events: &[&'a PersistedEvent], event_type: EventType) -> &'a PersistedEvent {
    let matching = events
        .iter()
        .filter(|event| event.event_type() == event_type)
        .collect::<Vec<_>>();
    let [event] = matching.as_slice() else {
        panic!("one {event_type:?}: {matching:#?}");
    };
    event
}

/// The `lease.transferred` that took the lease `from`.
fn transfer_from(events: &[PersistedEvent], from: LeaseId) -> &PersistedEvent {
    events
        .iter()
        .find(|event| {
            matches!(
                event.payload(),
                EventPayload::Lease(LeasePayload::Transferred(transfer))
                    if transfer.from_lease_id() == from
            )
        })
        .expect("the transfer of the lease")
}

/// The request id of the claim a `lease.transferred` granted.
fn transferred_to(event: &PersistedEvent) -> RequestId {
    match event.payload() {
        EventPayload::Lease(LeasePayload::Transferred(transfer)) => transfer.queued_request_id(),
        _ => panic!("a lease transfer: {event:?}"),
    }
}

/// The request of the startup claim of the latest `startup_package_scheduled`, found through its
/// causation id.
fn startup_claim_request(events: &[PersistedEvent]) -> RequestId {
    let scheduled = phases(events)
        .into_iter()
        .rev()
        .find(|(_, phase)| matches!(phase, RuntimeLifecyclePhase::StartupPackageScheduled { .. }))
        .map(|(event, _)| event)
        .expect("startup_package_scheduled");
    let causation = *scheduled
        .links()
        .causation_id()
        .expect("scheduling causation");
    *events
        .iter()
        .rev()
        .find(|event| {
            event.event_type() == EventType::LeaseRequested
                && event.links().causation_id() == Some(&causation)
        })
        .and_then(|event| event.links().request_id())
        .expect("the startup claim's request")
}

/// The startup run completed and its key's release is recorded: nothing holds the instance.
fn wait_for_startup_run(host: &RuntimeHost) {
    wait_until("the startup run and its release", || {
        completed_runs(&all_events(host)).len() == 1
            && host
                .instance_claims_for_test(STARTUP_ALIAS)
                .expect("claims")
                .0
                .is_none()
    });
}

/// Workflow #369 S6b (model-369-queue v3.1 §7 row 7; H-4, M6): an emulator start hands its key
/// to the startup package's claim on its release. The claim gets the key by one transfer from the
/// control's own lease, with no grant of its own, so the instance is never free between the
/// start and the startup run, and no dispatch can come between; the startup run runs on the
/// claim's key, and its release ends the hold.
#[test]
fn a_start_hands_its_key_to_the_startup_claim_with_no_dispatch_between() {
    use actingcommand_contract::EmulatorInstanceAction::Start;
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = emulator_instance_host(&root, &state, instance_id(), true);
    let (start, receipt) = control_emulator(&host, Start, 81);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(
        controlled_startup(&receipt),
        StartupPackageDisposition::Scheduled
    );
    wait_for_startup_run(&host);
    let events = all_events(&host);
    let control = of_request(&events, start.request_id());
    let received = only_one(&control, EventType::CommandReceived).sequence();
    let control_grant = only_one(&control, EventType::LeaseGranted);
    let control_lease = *control_grant
        .links()
        .lease_id()
        .expect("the control's lease");
    // The control's key went to the startup claim in one transfer, then the control released.
    let transferred = transfer_from(&events, control_lease);
    let claim_request = startup_claim_request(&events);
    assert_eq!(transferred_to(transferred), claim_request);
    // The claim's own records up to its grant (W-5, H-1): visible, then granted by the
    // transfer, with no `lease.granted` of its own.
    let claim = of_request(&events, claim_request);
    assert_eq!(
        claim
            .iter()
            .take(4)
            .map(|event| event.event_type())
            .collect::<Vec<_>>(),
        vec![
            EventType::LeaseRequested,
            EventType::SchedulerQueued,
            EventType::LeaseTransitionIntent,
            EventType::LeaseTransferred,
        ]
    );
    assert_eq!(claim[3].sequence(), transferred.sequence());
    assert!(
        !claim
            .iter()
            .any(|event| event.event_type() == EventType::LeaseGranted)
    );
    let EventPayload::Scheduler(SchedulerPayload::Queued(queued)) = claim[1].payload() else {
        panic!("queued payload");
    };
    assert_eq!(queued.priority(), LeasePriority::High);
    assert_eq!(queued.deadline_monotonic_ms(), u64::MAX);
    let control_release = only_one(&control, EventType::LeaseReleased);
    assert_eq!(control_release.links().lease_id(), Some(&control_lease));
    assert!(control_release.sequence() > transferred.sequence());
    // From the start on, one grant (the control's) and two releases: the control's after its
    // transfer, and the startup run's under its run links.
    let since_start = events
        .iter()
        .filter(|event| event.sequence() > received)
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(count(&since_start, EventType::LeaseGranted), 1);
    assert_eq!(count(&since_start, EventType::LeaseReleased), 2);
    let [startup_run] = completed_runs(&events)[..] else {
        panic!("one startup run");
    };
    let run_release = since_start
        .iter()
        .find(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().run_id() == Some(&startup_run)
        })
        .expect("the startup run's release");
    assert!(run_release.sequence() > transferred.sequence());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Workflow #369 S6b (§7 row 7; H-4, M6, §5.1): a start under a restored scheduling pause leaves
/// no startup run until the resume. The startup claim waits as a gated routine entry while the
/// control's key is released; the resume's release then hands the key to it and the startup
/// run completes.
#[test]
fn a_start_under_a_restored_pause_leaves_no_startup_run_until_resume() {
    use actingcommand_contract::EmulatorInstanceAction::Start;
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let instance = instance_id();
    let host = emulator_instance_host(&root, &state, instance, true);
    assert_eq!(
        pause_instance(&host, STARTUP_ALIAS, 82).state(),
        RuntimeReceiptState::Completed
    );
    host.close().expect("close the paused host");
    let host = emulator_instance_host(&root, &state, instance, true);
    let (_, paused) = host.scheduling_pauses_for_test().expect("pauses");
    assert!(paused.contains_key(STARTUP_ALIAS), "the pause is restored");

    let (_, receipt) = control_emulator(&host, Start, 83);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    // #411 A71: a paused instance's start queues its startup package behind the pause.
    assert_eq!(
        controlled_startup(&receipt),
        StartupPackageDisposition::Scheduled
    );
    // The control released its key; the startup claim waits, held back by the pause, also
    // after a sweep tick.
    host.expire_due_leases_for_test().expect("sweep tick");
    assert_eq!(
        host.instance_claims_for_test(STARTUP_ALIAS)
            .expect("claims"),
        (None, vec![ClaimKind::StartupPackage])
    );
    let held = all_events(&host);
    assert_eq!(count(&held, EventType::TaskRequested), 0, "no startup run");
    assert!(completed_runs(&held).is_empty());

    let (_, resumed) = resume_instance(&host, 84);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    wait_for_startup_run(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Workflow #369 S6b (§7 row 7; M-3, W-3): pause, then restart: the startup claim waits gated.
/// The resume's reconnect claim is granted first, ahead of it, and prepares on its key; the
/// reconnect's release then hands the key to the startup claim, and the startup run follows.
#[test]
fn after_a_restart_under_a_pause_the_resume_reconnects_first_then_the_startup_run_follows() {
    use actingcommand_contract::EmulatorInstanceAction::Restart;
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = emulator_instance_host(&root, &state, instance_id(), true);
    assert_eq!(
        pause_instance(&host, STARTUP_ALIAS, 85).state(),
        RuntimeReceiptState::Completed
    );
    let (_, restarted) = control_emulator(&host, Restart, 86);
    assert_eq!(
        restarted.state(),
        RuntimeReceiptState::Completed,
        "{restarted:?}"
    );
    // #411 A71: a paused instance's restart queues its startup package behind the pause.
    assert_eq!(
        controlled_startup(&restarted),
        StartupPackageDisposition::Scheduled
    );
    assert_eq!(
        host.instance_claims_for_test(STARTUP_ALIAS)
            .expect("claims"),
        (None, vec![ClaimKind::StartupPackage]),
        "the startup claim waits gated"
    );

    let (resume, resumed) = resume_instance(&host, 87);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    wait_for_startup_run(&host);
    let events = all_events(&host);
    let reconnect = events
        .iter()
        .filter(|event| event.links().correlation_id() == Some(&resume.correlation_id()))
        .collect::<Vec<_>>();
    let reconnect_grant = only_one(&reconnect, EventType::LeaseGranted);
    let reconnect_lease = *reconnect_grant
        .links()
        .lease_id()
        .expect("the reconnect claim's lease");
    let prepared = reconnect
        .iter()
        .find(|event| {
            matches!(
                event.payload(),
                EventPayload::Runtime(RuntimePayload::LifecycleObserved(value))
                    if matches!(
                        value.phase(),
                        RuntimeLifecyclePhase::InstancePreparationFinished { .. }
                    )
            )
        })
        .expect("the reconnect's preparation");
    let transferred = transfer_from(&events, reconnect_lease);
    assert_eq!(transferred_to(transferred), startup_claim_request(&events));
    assert!(reconnect_grant.sequence() < prepared.sequence());
    assert!(
        prepared.sequence() < transferred.sequence(),
        "the reconnect runs before the startup claim gets the key"
    );
    let first_task = events
        .iter()
        .find(|event| event.event_type() == EventType::TaskRequested)
        .expect("the startup run");
    assert!(first_task.sequence() > transferred.sequence());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Workflow #369 S6b (§7 row 7; H-2, Q-2a): an emulator start of a stopped (pending) instance
/// is granted its claim and completes: no `instance_not_running`, no Error record.
#[test]
fn a_start_of_a_stopped_instance_is_granted_its_claim_without_an_error_record() {
    use actingcommand_contract::EmulatorInstanceAction::{Start, Stop};
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = emulator_instance_host(&root, &state, instance_id(), false);
    let (_, stopped) = control_emulator(&host, Stop, 88);
    assert_eq!(
        stopped.state(),
        RuntimeReceiptState::Completed,
        "{stopped:?}"
    );
    assert_eq!(state.emulator.bound_port(), None, "the instance is pending");
    let (start, receipt) = control_emulator(&host, Start, 89);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(receipt.error_projection().is_none());
    let events = all_events(&host);
    let control = of_request(&events, start.request_id());
    let received = only_one(&control, EventType::CommandReceived).sequence();
    let granted = only_one(&control, EventType::LeaseGranted);
    let validated = only_one(&control, EventType::CommandValidated);
    assert!(granted.sequence() < validated.sequence());
    let since_start = events
        .iter()
        .filter(|event| event.sequence() > received)
        .collect::<Vec<_>>();
    assert!(
        since_start.iter().all(|event| !matches!(
            event.severity(),
            EventSeverity::Error | EventSeverity::Fatal
        )),
        "no Error record: {since_start:#?}"
    );
    // Ledger revision 3 (#378 A3): a failure's codes are its `runtime.failed` outcome's, not
    // tokens of a diagnostic message.
    assert!(
        since_start
            .iter()
            .copied()
            .filter_map(failure_outcome)
            .all(|outcome| {
                !outcome
                    .codes()
                    .iter()
                    .any(|code| code.as_str() == "instance_not_running")
            }),
        "no instance_not_running"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Workflow #369 S6b (§7 row 7; H-1, P1): an emulator start whose connection preparation fails
/// in a way the preparation rule calls recoverable hands its key to the ladder that failure
/// admits: the ladder's claim is made at the control's release (its own `lease.requested` and
/// `scheduler.queued`), and that release hands it the key by one transfer, with no grant of its
/// own, so the ladder holds the instance from the control's end on.
#[test]
fn a_start_whose_preparation_fails_hands_its_key_to_the_ladder() {
    use actingcommand_contract::EmulatorInstanceAction::Start;
    use actingcommand_device::{
        DeviceError, DeviceErrorCategory, DeviceErrorSensitivity, DeviceResourceQuiescence,
    };
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = emulator_instance_host(&root, &state, instance_id(), false);
    *state.input_open_error.lock().expect("input open error") = Some(
        DeviceError::transient("fixture input handshake failed")
            .with_diagnostic(
                DeviceErrorCategory::Handshake,
                crate::codes::HostLocation::DeviceRegistryInputOperation,
            )
            .with_diagnostic_context(
                "adb_shell_input",
                crate::codes::HostLocation::OpenInput,
                DeviceErrorSensitivity::Internal,
            )
            .with_resource_summary(DeviceResourceQuiescence::Confirmed, 1),
    );
    let (start, receipt) = control_emulator(&host, Start, 90);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "a failed preparation does not fail the start: {receipt:?}"
    );
    assert_eq!(
        controlled_startup(&receipt),
        StartupPackageDisposition::None
    );
    wait_until("the ladder's start", || {
        phases(&all_events(&host))
            .iter()
            .any(|(_, phase)| matches!(phase, RuntimeLifecyclePhase::RecoveryLadderStarted { .. }))
    });
    let events = all_events(&host);
    let (started, trigger) = phases(&events)
        .into_iter()
        .find_map(|(event, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderStarted { trigger, .. } => Some((event, trigger)),
            _ => None,
        })
        .expect("recovery_ladder_started");
    assert_eq!(
        trigger.stage,
        actingcommand_contract::RecoveryTriggerStage::ConnectionPreparation
    );
    let control = of_request(&events, start.request_id());
    let control_lease = *only_one(&control, EventType::LeaseGranted)
        .links()
        .lease_id()
        .expect("the control's lease");
    let transferred = transfer_from(&events, control_lease);
    let ladder_request = *started.links().request_id().expect("the ladder's request");
    assert_eq!(transferred_to(transferred), ladder_request);
    let ladder = of_request(&events, ladder_request);
    let requested = only_one(&ladder, EventType::LeaseRequested);
    let queued = only_one(&ladder, EventType::SchedulerQueued);
    assert!(requested.sequence() < transferred.sequence());
    assert!(queued.sequence() < transferred.sequence());
    assert!(
        !ladder
            .iter()
            .any(|event| event.event_type() == EventType::LeaseGranted),
        "the ladder is granted by the transfer"
    );
    let control_release = only_one(&control, EventType::LeaseReleased);
    assert!(control_release.sequence() > transferred.sequence());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host during the climb");
}

/// Coordinator ruling on review #716 (item 1): an emulator control whose hold hands no startup
/// claim over cancels the instance's queued startup claim, since a startup run against a stopped
/// emulator is meaningless. Under a pause, a start leaves its startup claim queued; a stop then
/// cancels it (`scheduler.denied lease.queue_cancelled`), so the resume runs no startup package.
#[test]
fn a_stop_under_a_pause_cancels_the_queued_startup_claim_so_the_resume_runs_none() {
    use actingcommand_contract::EmulatorInstanceAction::{Start, Stop};
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = emulator_instance_host(&root, &state, instance_id(), true);
    assert_eq!(
        pause_instance(&host, STARTUP_ALIAS, 91).state(),
        RuntimeReceiptState::Completed
    );
    let (_, started) = control_emulator(&host, Start, 92);
    assert_eq!(
        started.state(),
        RuntimeReceiptState::Completed,
        "{started:?}"
    );
    // #411 A71: a paused instance's start queues its startup package behind the pause.
    assert_eq!(
        controlled_startup(&started),
        StartupPackageDisposition::Scheduled
    );
    assert_eq!(
        host.instance_claims_for_test(STARTUP_ALIAS)
            .expect("claims"),
        (None, vec![ClaimKind::StartupPackage]),
        "the startup claim waits gated"
    );
    let startup_claim = startup_claim_request(&all_events(&host));

    let (_, stopped) = control_emulator(&host, Stop, 93);
    assert_eq!(
        stopped.state(),
        RuntimeReceiptState::Completed,
        "{stopped:?}"
    );
    assert_eq!(
        host.instance_claims_for_test(STARTUP_ALIAS)
            .expect("claims"),
        (None, vec![]),
        "the stop cancelled the startup claim"
    );
    let (_, resumed) = resume_instance(&host, 94);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    host.expire_due_leases_for_test().expect("sweep tick");
    assert_eq!(
        host.instance_claims_for_test(STARTUP_ALIAS)
            .expect("claims"),
        (None, vec![])
    );
    let events = all_events(&host);
    let claim = of_request(&events, startup_claim);
    let cancelled = only_one(&claim, EventType::SchedulerDenied);
    assert!(matches!(
        cancelled.payload(),
        EventPayload::Scheduler(SchedulerPayload::Denied(payload))
            if payload.diagnostic_code() == DiagnosticCode::LeaseQueueCancelled
    ));
    assert!(
        claim.iter().all(|event| !matches!(
            event.event_type(),
            EventType::LeaseGranted | EventType::LeaseTransferred
        )),
        "the startup claim never gets the key"
    );
    assert_eq!(
        count(&events, EventType::TaskRequested),
        0,
        "no startup run"
    );
    assert!(completed_runs(&events).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Workflow #369 H-1, P1 (coordinator ruling on review #716, item 2): a resume whose reconnect
/// preparation fails in a way the preparation rule calls recoverable hands its key straight to
/// the ladder that failure admits, ahead of the startup claim a start under the pause left
/// queued: the reconnect's lease goes to the ladder in one transfer, with no grant of its own.
#[test]
fn a_resume_whose_reconnect_fails_hands_its_key_to_the_ladder_ahead_of_a_queued_startup_claim() {
    use actingcommand_contract::EmulatorInstanceAction::Start;
    use actingcommand_device::{
        DeviceError, DeviceErrorCategory, DeviceErrorSensitivity, DeviceResourceQuiescence,
    };
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = emulator_instance_host(&root, &state, instance_id(), true);
    assert_eq!(
        pause_instance(&host, STARTUP_ALIAS, 95).state(),
        RuntimeReceiptState::Completed
    );
    let (_, started) = control_emulator(&host, Start, 96);
    assert_eq!(
        started.state(),
        RuntimeReceiptState::Completed,
        "{started:?}"
    );
    // #411 A71: a paused instance's start queues its startup package behind the pause.
    assert_eq!(
        controlled_startup(&started),
        StartupPackageDisposition::Scheduled
    );
    assert_eq!(
        host.instance_claims_for_test(STARTUP_ALIAS)
            .expect("claims"),
        (None, vec![ClaimKind::StartupPackage]),
        "the startup claim waits gated"
    );
    let startup_claim = startup_claim_request(&all_events(&host));
    *state.input_open_error.lock().expect("input open error") = Some(
        DeviceError::transient("fixture input handshake failed")
            .with_diagnostic(
                DeviceErrorCategory::Handshake,
                crate::codes::HostLocation::DeviceRegistryInputOperation,
            )
            .with_diagnostic_context(
                "adb_shell_input",
                crate::codes::HostLocation::OpenInput,
                DeviceErrorSensitivity::Internal,
            )
            .with_resource_summary(DeviceResourceQuiescence::Confirmed, 1),
    );

    let (resume, resumed) = resume_instance(&host, 97);
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "a failed reconnect does not fail the resume: {resumed:?}"
    );
    wait_until("the ladder's start", || {
        phases(&all_events(&host))
            .iter()
            .any(|(_, phase)| matches!(phase, RuntimeLifecyclePhase::RecoveryLadderStarted { .. }))
    });
    let events = all_events(&host);
    let ladder_request = phases(&events)
        .into_iter()
        .find_map(|(event, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderStarted { .. } => {
                Some(*event.links().request_id().expect("the ladder's request"))
            }
            _ => None,
        })
        .expect("recovery_ladder_started");
    let reconnect = events
        .iter()
        .filter(|event| event.links().correlation_id() == Some(&resume.correlation_id()))
        .collect::<Vec<_>>();
    let reconnect_lease = *only_one(&reconnect, EventType::LeaseGranted)
        .links()
        .lease_id()
        .expect("the reconnect claim's lease");
    let transferred = transfer_from(&events, reconnect_lease);
    assert_eq!(
        transferred_to(transferred),
        ladder_request,
        "the reconnect's key goes to the ladder"
    );
    assert_ne!(transferred_to(transferred), startup_claim);
    let ladder = of_request(&events, ladder_request);
    assert!(only_one(&ladder, EventType::LeaseRequested).sequence() < transferred.sequence());
    assert!(only_one(&ladder, EventType::SchedulerQueued).sequence() < transferred.sequence());
    assert!(
        !ladder
            .iter()
            .any(|event| event.event_type() == EventType::LeaseGranted),
        "the ladder is granted by the transfer"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host during the climb");
}

/// Workflow #369 H-1 (review M-1): a failed startup run is an ordinary lease end: it starts no
/// ladder and suppresses none.
#[test]
fn a_failed_startup_run_starts_no_ladder() {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = startup_host(&root, &[(STARTUP_ALIAS, Arc::clone(&state))], 60_000);
    state.unknown_capture.store(true, Ordering::Release);
    host.schedule_startup_package_for_test(STARTUP_ALIAS)
        .expect("schedule startup package");
    wait_until("the failed startup run", || {
        count(&all_events(&host), EventType::TaskFailed) == 1
            && host
                .instance_claims_for_test(STARTUP_ALIAS)
                .expect("claims")
                .0
                .is_none()
    });
    let events = all_events(&host);
    assert!(phases(&events).iter().all(|(_, phase)| !matches!(
        phase,
        RuntimeLifecyclePhase::RecoveryLadderStarted { .. }
            | RuntimeLifecyclePhase::RecoveryLadderSuppressed { .. }
    )));
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Review C-1 (#666), model H-6: a startup claim never waits for business capacity. A start
/// while capacity refuses has its claim granted; the startup run's own capacity check refuses
/// the run and records the refusal, and the claim's key is released: nothing stays queued and
/// nothing holds the instance.
#[test]
fn a_start_while_capacity_refuses_records_the_refusal_and_leaves_no_queued_entry() {
    use actingcommand_contract::CapacityThresholds;
    use actingcommand_host_metrics::{
        CapacitySample, CapacityTarget, HostSample, HostSampler, ProcessLoadThresholds,
    };

    struct NoFreeBytes;

    impl HostSampler for NoFreeBytes {
        fn sample_capacity(&mut self, targets: &[CapacityTarget]) -> Vec<CapacitySample> {
            actingcommand_host_metrics::sample_capacity(targets)
                .into_iter()
                .map(|mut sample| {
                    if sample.available_bytes.is_ok() {
                        sample.available_bytes = Ok(0);
                    }
                    sample
                })
                .collect()
        }

        fn sample(
            &mut self,
            _observed_at_unix_ms: u64,
            _owned_processes: &BTreeMap<u32, String>,
            _top_process_count: usize,
            _thresholds: ProcessLoadThresholds,
        ) -> Result<HostSample, actingcommand_contract::outcome::Code> {
            panic!("capacity-only specification does not enable performance counters")
        }
    }

    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = startup_host_with(
        &root,
        &[(STARTUP_ALIAS, Arc::clone(&state))],
        60_000,
        |config| config.with_capacity_thresholds(CapacityThresholds::default()),
    );
    host.replace_capacity_sampler_for_test(Box::new(NoFreeBytes))
        .expect("hard capacity pressure");
    assert_eq!(
        host.schedule_startup_package_for_test(STARTUP_ALIAS)
            .expect("schedule startup package"),
        StartupPackageDisposition::Scheduled
    );
    wait_until("the refused startup run and its key's release", || {
        let events = all_events(&host);
        let claims = host
            .instance_claims_for_test(STARTUP_ALIAS)
            .expect("claims");
        count(&events, EventType::LeaseReleased) == 1 && claims.0.is_none() && claims.1.is_empty()
    });
    let events = all_events(&host);
    // The claim was granted, not held back for capacity, and its key released once.
    assert_eq!(count(&events, EventType::LeaseGranted), 1);
    assert_eq!(count(&events, EventType::LeaseReleased), 1);
    // The run's own capacity check refused it and recorded the refusal; no task ran.
    assert!(
        events.iter().any(|event| {
            // Ledger revision 3 (#378 A3): the severity is the category of the record's
            // outcome, its diagnostic code `runtime_diagnostic` (error).
            event.event_type() == EventType::SchedulerDenied
                && event.severity() == EventSeverity::Error
                && event.payload().action() == actingcommand_contract::EventAction::ScheduleAdmit
        }),
        "the capacity refusal is recorded"
    );
    assert_eq!(count(&events, EventType::TaskCompleted), 0);
    assert_eq!(count(&events, EventType::TaskFailed), 0);
    assert_eq!(state.capture_count.load(Ordering::Acquire), 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Workflow #369 W-2 (review L-10): host work on one instance no longer waits for another's.
/// While instance A's worker is inside a long startup run, instance B's startup claim is granted
/// and completes on B's own worker.
#[test]
fn one_instances_worker_does_not_hold_up_another_instances_startup_claim() {
    let root = TempDir::new().expect("tempdir");
    let slow = Arc::new(FakeState::default());
    let quick = Arc::new(FakeState::default());
    let host = startup_host(
        &root,
        &[
            ("instance.a", Arc::clone(&slow)),
            ("instance.b", Arc::clone(&quick)),
        ],
        60_000,
    );
    slow.capture_delay_ms.store(3_000, Ordering::Release);
    host.schedule_startup_package_for_test("instance.a")
        .expect("schedule A");
    wait_until("A's startup run", || {
        slow.capture_count.load(Ordering::Acquire) > 0
            || host
                .instance_claims_for_test("instance.a")
                .expect("claims")
                .0
                == Some(ClaimKind::StartupPackage)
    });
    host.schedule_startup_package_for_test("instance.b")
        .expect("schedule B");
    wait_until("B's startup run", || {
        host.instance_claims_for_test("instance.b")
            .expect("claims")
            .0
            .is_none()
            && completed_runs(&all_events(&host)).len() == 1
    });
    assert_eq!(
        host.instance_claims_for_test("instance.a")
            .expect("claims")
            .0,
        Some(ClaimKind::StartupPackage),
        "A's worker still holds A while B's startup run completed"
    );
    assert!(quick.capture_count.load(Ordering::Acquire) > 0);
    wait_until("A's startup run", || {
        host.instance_claims_for_test("instance.a")
            .expect("claims")
            .0
            .is_none()
    });
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Workflow #369 W-2 (spec §7; review L-8): a worker panic is caught at the thread root and
/// recorded as `panic_caught` (warning) under the payload's failure category; the payload is
/// dropped and its key lapses at its TTL; the rebuilt worker runs the next payload.
#[test]
fn a_worker_panic_is_recorded_and_the_rebuilt_worker_runs_the_next_payload() {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let host = startup_host(&root, &[(STARTUP_ALIAS, Arc::clone(&state))], 2_000);
    host.inject_instance_worker_panic_for_test()
        .expect("inject worker panic");
    host.schedule_startup_package_for_test(STARTUP_ALIAS)
        .expect("schedule the panicking payload");
    wait_until("panic_caught", || {
        all_events(&host).iter().any(|event| {
            event.severity() == EventSeverity::Warning && failure_coded(event, "panic_caught")
        })
    });
    // The second claim waits behind the panicked payload's key until that key lapses.
    host.schedule_startup_package_for_test(STARTUP_ALIAS)
        .expect("schedule the next payload");
    wait_until("the next payload's run", || {
        completed_runs(&all_events(&host)).len() == 1
            && host
                .instance_claims_for_test(STARTUP_ALIAS)
                .expect("claims")
                .0
                .is_none()
    });
    let events = all_events(&host);
    // Ledger revision 3 (#378 A3): the panic is the record's `panic_caught` outcome, its
    // boundary and panic text values of that outcome.
    let panic = events
        .iter()
        .filter_map(failure_outcome)
        .find(|outcome| outcome.code().as_str() == "panic_caught")
        .expect("panic record");
    assert!(
        events.iter().any(|event| matches!(
            event.payload(),
            EventPayload::Runtime(RuntimePayload::Failed(record))
                if record.detail().is_some_and(|detail| detail.category() == "startup_package")
                    && record.outcome().code().as_str() == "panic_caught"
        )),
        "{panic:?}"
    );
    // The boundary is a registered location naming the instance worker.
    assert!(
        outcome_str(panic, "boundary")
            .is_some_and(|boundary| boundary.ends_with("instance_worker")),
        "{panic:?}"
    );
    assert!(
        outcome_str(panic, "raw_text")
            .is_some_and(|text| text.starts_with("injected instance worker panic")),
        "{panic:?}"
    );
    assert!(
        count(&events, EventType::LeaseExpired) + count(&events, EventType::LeaseTransferred) >= 1,
        "the panicked payload's key lapsed and was handed on"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// The events of a closed or crashed host's ledger, its artifacts verified.
pub(super) fn closed_ledger_events(root: &Path) -> Vec<PersistedEvent> {
    let artifacts = ArtifactStore::open(root).expect("open the artifact store");
    GlobalLedger::open_evidence(
        actingcommand_ledger::GlobalLedgerEvidenceConfig::new(root),
        |reference| artifacts.verify_recovery_reference(reference).ok(),
    )
    .expect("read the closed ledger")
    .query(&EventQuery::default())
}

/// Workflow #369 E3: the child process of the crash points around a hand-off. It starts the
/// ladder fixture's host on `ACTINGCOMMAND_LADDER_CRASH_ROOT`, admits the scheduled run, notes
/// its identity, arms the crash point and runs it; the crash point ends the process.
// Test plan v2.2 §4 #15: a child-process entry, not a test; `spawn_ladder_crash_child_with`
// runs it with `--ignored --exact`.
#[test]
#[ignore]
fn ladder_hand_off_crash_child_process() {
    let Ok(root) = std::env::var("ACTINGCOMMAND_LADDER_CRASH_ROOT") else {
        return;
    };
    let root = PathBuf::from(root);
    let registered: InstanceId =
        serde_json::from_slice(&fs::read(root.join("instance.json")).expect("instance bytes"))
            .expect("instance identifier");
    let (host_config, request) = ladder_setup(&root);
    let point = std::env::var("ACTINGCOMMAND_POLICY_CRASH_POINT").unwrap_or_default();
    // The coordinator's ruling of 12-09, row 4 (`START_GATE_ENDED_POINT`): a task-stage trigger item
    // names the gate's code, so the run's lease end would hand its key to a ladder were its
    // terminal a ladder trigger.
    let host_config = if point == START_GATE_ENDED_POINT {
        host_config.with_config_manifest(super::gate_sched_terminal::quiet_device_state_manifest(
            Some(serde_json::json!({"triggers": [
                {"id": "gate_code_at_task", "stages": ["task"], "codes": [START_GATE_ENDED_CODE]}
            ]})),
        ))
    } else {
        host_config
    };
    // The #670 test (e), the final review's M-1 and M-2 tests and tests (f) and (g): the
    // child's clock is driven by hand, so the run's lease can expire.
    let lapse_point = match point.as_str() {
        "lease_lapsed_mid_run" => Some(LapsePoint::FailedRunLeaseEnd),
        "terminal_after_expiry" => Some(LapsePoint::BeforeTerminalAppend),
        "lease_lapsed_before_package" => Some(LapsePoint::PackageAdmitted),
        _ => None,
    };
    // Board #71 (TCLOCK): a parent that restarts at a fixed instant runs its child on a manual
    // clock from that fixed time, so every record of the child precedes the restart.
    let fixed_clock_ms = std::env::var(LADDER_CRASH_CLOCK_ENV)
        .ok()
        .map(|at| at.parse::<u64>().expect("child clock instant"));
    let expiry_clock = (fixed_clock_ms.is_some()
        || lapse_point.is_some()
        || matches!(
            point.as_str(),
            "lease_expired_before_run" | "lease_expired_with_claim_queued" | "run_over_budget"
        ))
    .then(|| {
        Arc::new(ManualRuntimeClock::new(
            fixed_clock_ms.unwrap_or(POLICY_NOW_UNIX_MS),
            0,
        ))
    });
    let host_config = match &expiry_clock {
        Some(clock) => host_config.with_runtime_clock(clock.clone()),
        None => host_config,
    };
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    // Row 4 (`START_GATE_ENDED_POINT`): the instance is a bound handset, whose start gate ends the
    // run below.
    let handset = (point == START_GATE_ENDED_POINT).then(|| Arc::new(FakeHandset::default()));
    let provider = match &handset {
        Some(handset) => {
            state.observed_open.store(true, Ordering::Release);
            super::gate_sched_terminal::handset_provider(registered, &state, handset)
        }
        None => FakeProvider::one(POLICY_INSTANCE_ALIAS, registered, Arc::clone(&state)),
    };
    let host = RuntimeHost::start(host_config, Arc::new(provider)).expect("child runtime host");
    // A later crash on the same root admits at its own evaluation time; the catalog is
    // already active there.
    let context = match std::env::var("ACTINGCOMMAND_LADDER_CRASH_EVAL_MS") {
        Ok(at) => admit_ladder_run_at(&host, &request, at.parse().expect("evaluation time")),
        // Row 4: once the start's preparation of the handset let go of it, past the records it
        // left of its availability.
        Err(_) if point == START_GATE_ENDED_POINT => {
            wait_until("the start to let go of the instance", || {
                let (holder, queued) = host
                    .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
                    .expect("instance claims");
                holder.is_none() && queued.is_empty()
            });
            expiry_clock
                .as_ref()
                .expect("the manual clock")
                .advance(super::gate_sched_terminal::START_SETTLE_MS);
            host.activate_policy_catalog(&policy_sources(1))
                .expect("activate policy catalog");
            admit_ladder_run_at(
                &host,
                &request,
                POLICY_NOW_UNIX_MS + super::gate_sched_terminal::START_SETTLE_MS,
            )
        }
        // Test (k): the task's runtime budget is 30 s, so a run inside its 60 s lease can
        // exceed it.
        Err(_) if point == "run_over_budget" => {
            host.activate_policy_catalog(&over_budget_policy_sources())
                .expect("activate the over-budget catalog");
            admit_ladder_run_at(&host, &request, POLICY_NOW_UNIX_MS)
        }
        Err(_) => admit_ladder_run(&host, &request),
    };
    fs::write(
        root.join("crash-run.json"),
        serde_json::to_vec(&(context.run_id(), context.lease_token().lease_id()))
            .expect("run identity bytes"),
    )
    .expect("run identity file");
    // The coordinator's ruling of 12-09, row 4 (`START_GATE_ENDED_POINT`): the handset's screen
    // cannot be read from now on, so its start gate ends the run and the run commits its terminal
    // with the gate's code; the switch before the run is off, so nothing meets the device first. The
    // checkpoint below ends the process before the run's settlement is recorded.
    if let Some(handset) = &handset {
        host.switch_off_for_test(true)
            .expect("the test-only switch");
        super::gate_sched_terminal::make_the_screen_unreadable(handset);
    }
    // The #670 test (e): the dispatch's lease expires (the sweep writes `lease.expired`), then
    // the process ends. The final review's M-2 test: an operator's emulator-control claim
    // waits at the expiry, so the sweep hands the key on to it (`lease.transferred`) and also
    // records the lease's `lease.expired`.
    if let Some(clock) = &expiry_clock
        && matches!(
            point.as_str(),
            "lease_expired_before_run" | "lease_expired_with_claim_queued"
        )
    {
        let _waiting_claim = (point == "lease_expired_with_claim_queued").then(|| {
            let claim = host
                .request_host_claim_for_test(POLICY_INSTANCE_ALIAS, ClaimKind::EmulatorControl)
                .expect("queue a host claim");
            assert!(
                claim.queued.is_some(),
                "the claim waits behind the run's lease"
            );
            claim
        });
        clock.advance(3_600_000);
        let lease = context.lease_token().lease_id();
        wait_until("the run's lease expiry", || {
            all_events(&host).iter().any(|event| {
                event.event_type() == EventType::LeaseExpired
                    && event.links().lease_id() == Some(&lease)
            })
        });
        if point == "lease_expired_with_claim_queued" {
            wait_until("the hand-on of the run's lease", || {
                all_events(&host).iter().any(|event| {
                    matches!(
                        event.payload(),
                        EventPayload::Lease(LeasePayload::Transferred(transfer))
                            if transfer.from_lease_id() == lease
                    )
                })
            });
        }
        let marker = std::env::var_os("ACTINGCOMMAND_POLICY_CRASH_MARKER").expect("marker path");
        fs::write(marker, point.as_bytes()).expect("crash marker");
        loop {
            thread::sleep(Duration::from_secs(60));
        }
    }
    // The #670 rulings' test (c): the dispatch is admitted and its lease granted; the process
    // ends before the run's first task event.
    if std::env::var("ACTINGCOMMAND_POLICY_CRASH_POINT").as_deref()
        == Ok("after_admission_before_run")
    {
        let marker = std::env::var_os("ACTINGCOMMAND_POLICY_CRASH_MARKER").expect("marker path");
        fs::write(marker, b"after_admission_before_run").expect("crash marker");
        loop {
            thread::sleep(Duration::from_secs(60));
        }
    }
    // Test (h): the dispatch is admitted and its lease granted, and the host closes before the
    // run starts; the close releases the held lease without run links.
    if point == "host_close_before_run" {
        host.close()
            .expect("close the host with the dispatch's lease held");
        let marker = std::env::var_os("ACTINGCOMMAND_POLICY_CRASH_MARKER").expect("marker path");
        fs::write(marker, b"host_close_before_run").expect("crash marker");
        loop {
            thread::sleep(Duration::from_secs(60));
        }
    }
    if matches!(
        point.as_str(),
        "after_lease_release_before_policy_execution"
            | "lease_lapsed_mid_run"
            | "lease_lapsed_before_package"
            | START_GATE_ENDED_POINT
    ) {
        let marker = std::env::var_os("ACTINGCOMMAND_POLICY_CRASH_MARKER").expect("marker path");
        host.exit_at_scheduled_policy_checkpoint_for_test(&context, PathBuf::from(marker))
            .expect("arm the checkpoint");
    }
    // At the lapse point the clock passes the run's lease expiry and the run waits until the
    // sweep has recorded `lease.expired`. The final review's M-1 test: at the failed run's
    // lease end (after its `task.failed`, before the admission guard), so the run's own cleanup
    // finds the lease gone and releases it `not_performed` under the run's task request. Test
    // (f): after the check that the lease is current and before the run's terminal is
    // appended, so the terminal follows the expiry; the run then ends at its lease end
    // (`terminal_after_expiry`). Test (g): before the run's package admission, so the run fails
    // with no terminal and its settlement releases the lease.
    let lapsed = Arc::new(AtomicBool::new(false));
    if let Some(lapse_point) = lapse_point {
        let clock = Arc::clone(expiry_clock.as_ref().expect("the manual clock"));
        let lapsed = Arc::clone(&lapsed);
        // LEASE-GONE (the coordinator's ruling of 12-10, G1): the sweep leaves the lapsed lease of
        // a run that still executes under it until the run's deadline plus the end grace (60 s
        // plus 120 s), so test (g)'s run, executing at its package admission, moves past that
        // bound; M-1's and (f)'s points lie in the run's end phase, which keeps its lease only
        // until its own end grace, as before.
        let lapse_ms = if lapse_point == LapsePoint::PackageAdmitted {
            200_000
        } else {
            120_000
        };
        host.run_at_leased_checkpoint_for_test(
            lapse_point,
            registered,
            context.lease_token().lease_id(),
            move |_| {
                // Past the lease's expiry (its TTL is the run's 60 s response deadline plus
                // the heartbeat reserve), inside the task's 300 s runtime budget.
                clock.advance(lapse_ms);
                let deadline = Instant::now() + WAIT;
                while !lapsed.load(Ordering::Acquire) {
                    assert!(Instant::now() < deadline, "the run's lease did not lapse");
                    thread::sleep(Duration::from_millis(10));
                }
            },
        )
        .expect("arm the lapse");
    }
    // Test (k): before the run's terminal is appended the clock passes 45 s, over the task's
    // 30 s runtime budget and inside the run's 60 s lease; the run then ends at its lease end
    // (`run_over_budget`).
    if point == "run_over_budget" {
        let clock = Arc::clone(expiry_clock.as_ref().expect("the manual clock"));
        host.run_at_leased_checkpoint_for_test(
            LapsePoint::BeforeTerminalAppend,
            registered,
            context.lease_token().lease_id(),
            move |_| clock.advance(45_000),
        )
        .expect("arm the runtime");
    }
    if std::env::var_os("ACTINGCOMMAND_LADDER_CRASH_SUCCEED").is_some() {
        state
            .transition_capture_after_input
            .store(true, Ordering::Release);
    } else {
        state.unknown_capture.store(true, Ordering::Release);
    }
    let outcome = thread::scope(|scope| {
        if lapse_point.is_some() {
            let (host, lapsed) = (&host, &lapsed);
            let lease = context.lease_token().lease_id();
            scope.spawn(move || {
                wait_until("the lapse of the run's lease", || {
                    all_events(host).iter().any(|event| {
                        event.event_type() == EventType::LeaseExpired
                            && event.links().lease_id() == Some(&lease)
                    })
                });
                lapsed.store(true, Ordering::Release);
            });
        }
        host.run_scheduled_contained_task(&context, &request)
    });
    // A completed run's outcome is recorded by its caller, as the policy driver does; the
    // checkpoint ends the process there.
    if let Ok(receipt) = &outcome {
        let completed = host.complete_scheduled_policy_run(&context, receipt);
        panic!(
            "the crash point did not stop the child: {:?}",
            completed.err()
        );
    }
    if point == "mid_rung_run" {
        // E6 (#670 final review M-3): the run failed and handed its key to the ladder. From the
        // next capture on, captures are held: the rung run in flight persists a frame and then
        // stays in flight (one held before its first frame is let through once more). Once a
        // rung run in flight has a persisted frame, the marker is written and the parent kills
        // the process.
        state.capture_hold_after.store(
            state.capture_count.load(Ordering::Acquire) + 1,
            Ordering::Release,
        );
        let scheduled = context.run_id();
        loop {
            let events = all_events(&host);
            let in_flight = events
                .iter()
                .filter(|event| event.event_type() == EventType::TaskStarted)
                .filter_map(|event| event.links().run_id().copied())
                .filter(|run| *run != scheduled && !run_ended(&events, run))
                .collect::<Vec<_>>();
            if in_flight
                .iter()
                .any(|run| run_has_persisted_frame(&events, run))
            {
                break;
            }
            let done = state.capture_count.load(Ordering::Acquire);
            if !in_flight.is_empty() && done >= state.capture_hold_after.load(Ordering::Acquire) {
                state.capture_hold_after.store(done + 1, Ordering::Release);
            }
            thread::sleep(Duration::from_millis(20));
        }
        let marker = std::env::var_os("ACTINGCOMMAND_POLICY_CRASH_MARKER").expect("marker path");
        fs::write(marker, b"mid_rung_run").expect("crash marker");
        loop {
            thread::sleep(Duration::from_secs(60));
        }
    }
    panic!(
        "the crash point did not stop the child: {:?}",
        outcome.err()
    );
}

/// Test (k): the ladder's catalog with a task runtime budget of 30 s and an expected duration
/// of 10 s.
fn over_budget_policy_sources() -> CatalogSources {
    let mut sources = policy_sources(1);
    let mut tasks: serde_json::Value =
        serde_json::from_slice(&sources.tasks.bytes).expect("task fixture");
    tasks["tasks"][0]["expected_duration_ms"] = serde_json::json!(10_000);
    tasks["tasks"][0]["loop_budget"]["max_runtime_ms"] = serde_json::json!(30_000);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("task bytes");
    sources
}

/// Whether `run` has a persisted capture frame among `events`: an `artifact.verified` of a frame
/// and the `artifact.pin_recorded` of that frame's artifact. Board #71 (FLK-11): the frame's
/// publication appends the pin as its own record after the verified one
/// (`pin_published_frames`), and the frame retention view, like the cleaner's statement L, knows
/// only a pinned frame (its retention identity is the pin's). A kill between the two records
/// left the cut run with no frame in the view.
fn run_has_persisted_frame(events: &[PersistedEvent], run: &RunId) -> bool {
    let pinned = events
        .iter()
        .filter_map(|event| match event.payload().artifact_retention() {
            Some(actingcommand_contract::ArtifactRetentionFact::PinRecorded(pin)) => {
                Some(pin.identity.artifact.artifact_id)
            }
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    events.iter().any(|event| {
        event.event_type() == EventType::ArtifactVerified
            && event.links().run_id() == Some(run)
            && event.links().frame_id().is_some()
            && event.artifacts().iter().any(|artifact| {
                artifact.kind() == actingcommand_contract::ArtifactKind::CaptureFrame
                    && pinned.contains(artifact.artifact_id())
            })
    })
}

/// Whether `run` has a task terminal among `events`.
fn run_ended(events: &[PersistedEvent], run: &RunId) -> bool {
    events.iter().any(|event| {
        matches!(
            event.event_type(),
            EventType::TaskCompleted | EventType::TaskFailed | EventType::TaskCancelled
        ) && event.links().run_id() == Some(run)
    })
}

/// `admit_ladder_run` on a root whose catalog is already active, evaluated at `unix_ms`.
pub(super) fn admit_ladder_run_at(
    host: &RuntimeHost,
    request: &ContainedTaskRequest,
    unix_ms: u64,
) -> Box<PolicyRunContext> {
    let (_, intent, reasons) =
        evaluated_policy_dispatch_at(host, PolicyTrigger::FactsChanged, unix_ms, 8);
    record_policy_approval(host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &reasons, &policy_context(host, &intent), request)
        .expect("policy admission")
    else {
        panic!("expected a policy run context")
    };
    context
}

/// Starts the crash child at `point` on `root`, with its marker path.
fn spawn_ladder_crash_child(root: &Path, point: &str) -> (std::process::Child, PathBuf) {
    spawn_ladder_crash_child_with(root, point, &[])
}

/// The crash child's fixed clock: its Runtime clock starts at this unix ms (board #71).
const LADDER_CRASH_CLOCK_ENV: &str = "ACTINGCOMMAND_LADDER_CRASH_CLOCK_MS";

/// `spawn_ladder_crash_child` with the child's Runtime clock fixed at the fixture's time, for a
/// test that restarts at `POLICY_RESTART_UNIX_MS` (board #71).
fn spawn_fixed_clock_crash_child(root: &Path, point: &str) -> (std::process::Child, PathBuf) {
    spawn_ladder_crash_child_with(
        root,
        point,
        &[(LADDER_CRASH_CLOCK_ENV, POLICY_NOW_UNIX_MS.to_string())],
    )
}

/// `spawn_ladder_crash_child` with extra environment for the child.
fn spawn_ladder_crash_child_with(
    root: &Path,
    point: &str,
    environment: &[(&str, String)],
) -> (std::process::Child, PathBuf) {
    // A fresh marker for every child: a root can see more than one crash.
    static CHILDREN: AtomicUsize = AtomicUsize::new(0);
    let marker = root.join(format!(
        "ladder-crash-marker-{}",
        CHILDREN.fetch_add(1, Ordering::Relaxed)
    ));
    let mut command = Command::new(std::env::current_exe().expect("test executable"));
    command
        .args([
            "--ignored",
            "--exact",
            "tests::instance_workers::ladder_hand_off_crash_child_process",
            "--nocapture",
        ])
        .env("ACTINGCOMMAND_LADDER_CRASH_ROOT", root)
        .env("ACTINGCOMMAND_POLICY_CRASH_POINT", point)
        .env("ACTINGCOMMAND_POLICY_CRASH_MARKER", &marker)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (key, value) in environment {
        command.env(key, value);
    }
    (command.spawn().expect("spawn the crash child"), marker)
}

/// Waits for the crash child's marker (its barrier was reached), then kills it.
fn kill_at_marker(mut child: std::process::Child, marker: &Path) {
    let deadline = Instant::now() + WAIT;
    while !marker.is_file() {
        assert!(
            child.try_wait().expect("poll the crash child").is_none(),
            "the crash child exited before its crash point"
        );
        assert!(Instant::now() < deadline, "the crash barrier timed out");
        thread::sleep(Duration::from_millis(10));
    }
    child.kill().expect("kill the crash child");
    let _ = child.wait();
}

fn crash_run_identity(root: &Path) -> (RunId, LeaseId) {
    serde_json::from_slice(&fs::read(root.join("crash-run.json")).expect("run identity bytes"))
        .expect("run identity")
}

fn restart_ladder_host(root: &Path, registered: InstanceId) -> RuntimeHost {
    let (host_config, _) = ladder_setup(root);
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    RuntimeHost::start(
        host_config,
        Arc::new(FakeProvider::one(POLICY_INSTANCE_ALIAS, registered, state)),
    )
    .expect("restart after the crash")
}

/// A restarted host's Runtime clock runs this long after its start before the test acts on it
/// (board #71), as the wall clock ran on between a restart and the test's next step: past the
/// takeover cooldown the start records (40 ms in `ladder_setup`), inside every lease's TTL.
const RESTART_SETTLE_MS: u64 = 1_000;

/// The fixed instant at which a test acts after a restart at `POLICY_RESTART_UNIX_MS`: its
/// evaluations and admissions run here (board #71).
const AFTER_RESTART_UNIX_MS: u64 = POLICY_RESTART_UNIX_MS + RESTART_SETTLE_MS;

/// `restart_ladder_host` on a manual Runtime clock (board #71): it starts at `start_unix_ms`, so
/// the restart's own records are stamped there, and then runs `RESTART_SETTLE_MS`.
fn restart_ladder_host_at(root: &Path, registered: InstanceId, start_unix_ms: u64) -> RuntimeHost {
    let (host_config, _) = ladder_setup(root);
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    let clock = Arc::new(ManualRuntimeClock::new(start_unix_ms, 0));
    let host = RuntimeHost::start(
        host_config.with_runtime_clock(clock.clone()),
        Arc::new(FakeProvider::one(POLICY_INSTANCE_ALIAS, registered, state)),
    )
    .expect("restart after the crash");
    clock.advance(RESTART_SETTLE_MS);
    host
}

fn run_count(events: &[PersistedEvent], run_id: &RunId, event_type: EventType) -> usize {
    events
        .iter()
        .filter(|event| event.event_type() == event_type && event.links().run_id() == Some(run_id))
        .count()
}

fn crash_root() -> (TempDir, InstanceId) {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    fs::write(
        root.path().join("instance.json"),
        serde_json::to_vec(&registered).expect("instance bytes"),
    )
    .expect("instance file");
    (root, registered)
}

/// Workflow #369 E3, first crash point: after the hand-off's `lease.released` and before
/// `policy.execution_recorded`. The restart settles the failed run exactly once.
#[test]
fn a_crash_after_the_hand_off_release_settles_the_run_exactly_once() {
    let (root, registered) = crash_root();
    let (mut child, marker) =
        spawn_ladder_crash_child(root.path(), "after_lease_release_before_policy_execution");
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll the crash child") {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().expect("kill the timed-out child");
            let _ = child.wait();
            panic!("the crash child timed out");
        }
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(status.code(), Some(87), "the checkpoint ended the child");
    assert!(marker.is_file());
    let (run_id, lease_id): (RunId, LeaseId) = serde_json::from_slice(
        &fs::read(root.path().join("crash-run.json")).expect("run identity bytes"),
    )
    .expect("run identity");
    let prefix = closed_ledger_events(root.path());
    assert_eq!(run_count(&prefix, &run_id, EventType::LeaseReleased), 1);
    assert_eq!(
        run_count(&prefix, &run_id, EventType::PolicyExecutionRecorded),
        0
    );
    assert!(
        prefix.iter().any(|event| matches!(
            event.payload(),
            EventPayload::Lease(LeasePayload::Transferred(transfer))
                if transfer.from_lease_id() == lease_id
        )),
        "the run's lease end was a hand-off"
    );
    let host = restart_ladder_host(root.path(), registered);
    let events = all_events(&host);
    for event_type in [
        EventType::LeaseReleased,
        EventType::PolicyExecutionRecorded,
        EventType::PolicyDispatchCompleted,
    ] {
        assert_eq!(
            run_count(&events, &run_id, event_type),
            1,
            "settled once: {event_type:?}"
        );
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
}

/// The policy evaluation time of a dispatch after a restart: the wall clock. A restart's
/// interrupted settlement is observed at the wall clock, and an evaluation may not precede
/// what it reads.
fn evaluation_now() -> u64 {
    unix_ms_now().expect("wall clock")
}

/// A crash at E3's second crash point (between the ladder claim's `scheduler.queued` and the
/// run's `lease.released`) on `root`, admitted at `eval_ms` when given: the run has its
/// `task.failed` and no release, and the hand-off's transfer was not written. The child's
/// Runtime clock is fixed at its admission time (`eval_ms`, else the fixture's time; board
/// #71).
fn crash_inside_the_hand_off(root: &Path, eval_ms: Option<u64>) -> (RunId, LeaseId) {
    let mut environment = eval_ms
        .map(|at| vec![("ACTINGCOMMAND_LADDER_CRASH_EVAL_MS", at.to_string())])
        .unwrap_or_default();
    environment.push((
        LADDER_CRASH_CLOCK_ENV,
        eval_ms.unwrap_or(POLICY_NOW_UNIX_MS).to_string(),
    ));
    let (child, marker) = spawn_ladder_crash_child_with(
        root,
        "after_ladder_claim_queued_before_hand_off",
        &environment,
    );
    kill_at_marker(child, &marker);
    let (run_id, lease_id) = crash_run_identity(root);
    let prefix = closed_ledger_events(root);
    assert_eq!(run_count(&prefix, &run_id, EventType::TaskFailed), 1);
    assert_eq!(run_count(&prefix, &run_id, EventType::LeaseReleased), 0);
    assert!(!prefix.iter().any(|event| matches!(
        event.payload(),
        EventPayload::Lease(LeasePayload::Transferred(transfer))
            if transfer.from_lease_id() == lease_id
    )));
    (run_id, lease_id)
}

/// The failure the run's one `policy.execution_recorded` records (its failure identity, else
/// its outcome's code); `None` when it succeeded.
fn recorded_failure_code(events: &[PersistedEvent], run_id: &RunId) -> Option<String> {
    let executions = events
        .iter()
        .filter(|event| {
            event.event_type() == EventType::PolicyExecutionRecorded
                && event.links().run_id() == Some(run_id)
        })
        .collect::<Vec<_>>();
    let [execution] = executions.as_slice() else {
        panic!("one execution of the run: {}", executions.len());
    };
    match execution.payload() {
        EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) => {
            match payload.policy_result() {
                PolicyExecutionOutcome::Failed { failure } => Some(
                    failure
                        .failure_identity
                        .clone()
                        .unwrap_or_else(|| failure.outcome.code().as_str().to_owned()),
                ),
                PolicyExecutionOutcome::Succeeded { .. }
                | PolicyExecutionOutcome::Stopped { .. } => None,
            }
        }
        _ => panic!("execution payload"),
    }
}

/// Coordinator ruling on #670 (review H-1): the restart recovered the run's missing release (one
/// run-linked `lease.released`, effect `not_performed`), recorded
/// `policy_settlement_release_recovered` once under the run's links, at Info, and settled the
/// run once as interrupted.
fn assert_settled_once_as_interrupted(events: &[PersistedEvent], run_id: &RunId) {
    let releases = events
        .iter()
        .filter(|event| {
            event.event_type() == EventType::LeaseReleased && event.links().run_id() == Some(run_id)
        })
        .collect::<Vec<_>>();
    let [release] = releases.as_slice() else {
        panic!("one recovered release: {}", releases.len());
    };
    assert_eq!(
        release.payload().effect_disposition(),
        Some(EffectDisposition::NotPerformed)
    );
    assert_eq!(
        recorded_failure_code(events, run_id).as_deref(),
        Some("policy_settlement_interrupted")
    );
    assert_eq!(
        run_count(events, run_id, EventType::PolicyDispatchCompleted),
        1
    );
    let records = events
        .iter()
        .filter(|event| {
            event.links().run_id() == Some(run_id)
                && failure_coded(event, "policy_settlement_release_recovered")
        })
        .collect::<Vec<_>>();
    let [record] = records.as_slice() else {
        panic!("one recovery record: {}", records.len());
    };
    assert_eq!(record.severity(), EventSeverity::Info);
}

/// The retry backoff of the run's recorded failure, if it has one, has passed at the fixed
/// instant after the restart: a run settled from its failed terminal starts its pair's retry
/// backoff (P2), and the next dispatch of the pair is due only after it. The evaluations after
/// the restart run at `AFTER_RESTART_UNIX_MS` (board #71), so the backoff is checked against
/// that instant instead of being waited out on the wall clock.
fn assert_retry_backoff_passed(events: &[PersistedEvent], run_id: &RunId) {
    let retry_at = events.iter().find_map(|event| match event.payload() {
        EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload))
            if event.links().run_id() == Some(run_id) =>
        {
            match payload.policy_result() {
                PolicyExecutionOutcome::Failed { failure } => failure.retry_at_unix_ms,
                PolicyExecutionOutcome::Succeeded { .. }
                | PolicyExecutionOutcome::Stopped { .. } => None,
            }
        }
        _ => None,
    });
    if let Some(retry_at) = retry_at {
        assert!(
            retry_at <= AFTER_RESTART_UNIX_MS + 120_000,
            "a retry backoff of at most two minutes"
        );
        assert!(
            AFTER_RESTART_UNIX_MS > retry_at,
            "the retry backoff has passed at the instant after the restart"
        );
    }
}

/// The run's one task terminal among `events` and its failure code (`None` for a success).
fn run_terminal<'a>(
    events: &'a [PersistedEvent],
    run_id: &RunId,
) -> (&'a PersistedEvent, Option<String>) {
    let terminals = events
        .iter()
        .filter(|event| {
            event.links().run_id() == Some(run_id)
                && matches!(
                    event.event_type(),
                    EventType::TaskCompleted | EventType::TaskFailed | EventType::TaskCancelled
                )
        })
        .collect::<Vec<_>>();
    let [terminal] = terminals.as_slice() else {
        panic!("one terminal of the run: {}", terminals.len());
    };
    let code = match terminal.payload() {
        EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
            TaskSemanticFact::TerminalCommitted { outcome, .. } => outcome
                .as_ref()
                .map(|outcome| outcome.code().as_str().to_owned()),
            _ => panic!("the terminal's fact"),
        },
        _ => panic!("the terminal's payload"),
    };
    (terminal, code)
}

/// Coordinator ruling on the open case of #670 (a run that has a terminal is settled from it):
/// the restart recovered the run's missing release (one run-linked `lease.released`, effect
/// `not_performed`, after the run's terminal), recorded
/// `policy_settlement_release_recovered` once under the run's links, at Info, and settled the
/// run once from its terminal.
fn assert_settled_once_from_its_terminal(events: &[PersistedEvent], run_id: &RunId) {
    let (terminal, code) = run_terminal(events, run_id);
    let releases = events
        .iter()
        .filter(|event| {
            event.event_type() == EventType::LeaseReleased && event.links().run_id() == Some(run_id)
        })
        .collect::<Vec<_>>();
    let [release] = releases.as_slice() else {
        panic!("one recovered release: {}", releases.len());
    };
    assert_eq!(
        release.payload().effect_disposition(),
        Some(EffectDisposition::NotPerformed)
    );
    assert!(release.sequence() > terminal.sequence());
    assert_eq!(
        recorded_failure_code(events, run_id),
        code,
        "from the terminal"
    );
    assert_eq!(
        run_count(events, run_id, EventType::PolicyDispatchCompleted),
        1
    );
    let records = events
        .iter()
        .filter(|event| {
            event.links().run_id() == Some(run_id)
                && failure_coded(event, "policy_settlement_release_recovered")
        })
        .collect::<Vec<_>>();
    let [record] = records.as_slice() else {
        panic!("one recovery record: {}", records.len());
    };
    assert_eq!(record.severity(), EventSeverity::Info);
}

/// Workflow #369 E3, second crash point (model C1; coordinator ruling on #670 review H-1 and on
/// the open case). The failed run has its `task.failed` and no release. The restart writes the
/// missing run-linked release, records `policy_settlement_release_recovered` and settles the
/// run once from its terminal (a run that has a terminal is settled from it), so its dispatch
/// is closed: (a) a new dispatch on the same instance proceeds, and the evaluation after it is
/// not fatal.
#[test]
fn a_crash_inside_the_hand_off_is_settled_from_its_terminal_and_a_new_dispatch_proceeds() {
    let (root, registered) = crash_root();
    let (run_id, _) = crash_inside_the_hand_off(root.path(), None);
    let host = restart_ladder_host_at(root.path(), registered, POLICY_RESTART_UNIX_MS);
    let events = all_events(&host);
    assert_settled_once_from_its_terminal(&events, &run_id);
    assert_retry_backoff_passed(&events, &run_id);
    let (_, request) = ladder_setup(root.path());
    let context = admit_ladder_run_at(&host, &request, AFTER_RESTART_UNIX_MS);
    assert_ne!(context.run_id(), run_id);
    let at = AFTER_RESTART_UNIX_MS;
    host.evaluate_policy_cycle_with_test_inputs(
        &policy_facts(),
        &policy_resources(),
        EvaluationTime {
            unix_ms: at,
            monotonic_ms: at,
        },
        9,
        PolicyTrigger::FactsChanged,
    )
    .expect("the evaluation after the new dispatch");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
}

/// After a restart: a new dispatch on the instance is admitted, and the evaluation after it is
/// not fatal (an open dispatch left beside it would make it `policy_instance_dispatch_conflict`).
/// Both run at the fixed instant after the restart (board #71).
fn assert_a_new_dispatch_proceeds(host: &RuntimeHost, root: &Path, cut_run: &RunId) {
    let (_, request) = ladder_setup(root);
    let context = admit_ladder_run_at(host, &request, AFTER_RESTART_UNIX_MS);
    assert_ne!(context.run_id(), *cut_run);
    let at = AFTER_RESTART_UNIX_MS;
    host.evaluate_policy_cycle_with_test_inputs(
        &policy_facts(),
        &policy_resources(),
        EvaluationTime {
            unix_ms: at,
            monotonic_ms: at,
        },
        11,
        PolicyTrigger::FactsChanged,
    )
    .expect("the evaluation after the new dispatch");
    assert!(host.fatal_error().expect("runtime health").is_none());
}

/// Coordinator ruling on #670 (decision 1), test (c): a scheduled dispatch killed after its lease
/// grant and before its run's first task event. The restart closes it as it closes a cut run:
/// the missing run-linked release (effect `not_performed`), `policy_settlement_release_recovered`
/// once, the run settled once as interrupted; a new dispatch on the same instance then
/// proceeds. (A client run's dispatch keeps waiting for its late outcome:
/// `crash_recovery::policy_dispatch_accepts_one_late_outcome_after_process_crash`.)
#[test]
fn a_scheduled_dispatch_killed_before_its_first_task_event_is_settled_and_a_new_dispatch_proceeds()
{
    let (root, registered) = crash_root();
    let (child, marker) = spawn_fixed_clock_crash_child(root.path(), "after_admission_before_run");
    kill_at_marker(child, &marker);
    let (run_id, _) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    assert_eq!(run_count(&prefix, &run_id, EventType::LeaseGranted), 1);
    assert!(
        !prefix.iter().any(|event| {
            event.links().run_id() == Some(&run_id)
                && matches!(
                    event.payload(),
                    EventPayload::Task(TaskPayload::Semantic(_))
                )
        }),
        "the run has no task event"
    );
    let host = restart_ladder_host_at(root.path(), registered, POLICY_RESTART_UNIX_MS);
    assert_settled_once_as_interrupted(&all_events(&host), &run_id);
    assert_a_new_dispatch_proceeds(&host, root.path(), &run_id);
    host.close().expect("close the restarted host");
}

/// Coordinator ruling on #670 (decision 2, and on the open case), test (d): E3's second crash
/// point on the other side of the transfer, after the hand-off's `lease.transferred` and before
/// the run's `lease.released`. The new holder owns the lease, so the restart writes no release
/// for the run, but settles it once from its terminal; a new dispatch on the instance then
/// proceeds.
#[test]
fn a_crash_after_the_hand_off_transfer_settles_the_run_once_without_a_release() {
    let (root, registered) = crash_root();
    let (child, marker) =
        spawn_fixed_clock_crash_child(root.path(), "after_lease_transfer_before_release");
    kill_at_marker(child, &marker);
    let (run_id, lease_id) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    assert_eq!(run_count(&prefix, &run_id, EventType::TaskFailed), 1);
    assert_eq!(run_count(&prefix, &run_id, EventType::LeaseReleased), 0);
    assert!(prefix.iter().any(|event| matches!(
        event.payload(),
        EventPayload::Lease(LeasePayload::Transferred(transfer))
            if transfer.from_lease_id() == lease_id
    )));
    let host = restart_ladder_host_at(root.path(), registered, POLICY_RESTART_UNIX_MS);
    let events = all_events(&host);
    assert_eq!(
        run_count(&events, &run_id, EventType::LeaseReleased),
        0,
        "no release is written for a lease the transfer handed on"
    );
    assert_eq!(
        recorded_failure_code(&events, &run_id),
        run_terminal(&events, &run_id).1,
        "settled from the run's terminal"
    );
    assert_eq!(
        run_count(&events, &run_id, EventType::PolicyDispatchCompleted),
        1
    );
    assert_retry_backoff_passed(&events, &run_id);
    assert_a_new_dispatch_proceeds(&host, root.path(), &run_id);
    host.close().expect("close the restarted host");
}

/// Coordinator ruling on #670 (the expired lease), test (e): a scheduled dispatch whose lease
/// expired (`lease.expired`, no release), then a crash and a restart. No release is written (the
/// lease already ended); the run is settled once as interrupted; a new dispatch on the same
/// instance proceeds.
#[test]
fn a_scheduled_dispatch_whose_lease_expired_is_settled_once_and_a_new_dispatch_proceeds() {
    let (root, registered) = crash_root();
    let (child, marker) = spawn_fixed_clock_crash_child(root.path(), "lease_expired_before_run");
    kill_at_marker(child, &marker);
    let (run_id, lease_id) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    assert!(prefix.iter().any(|event| {
        event.event_type() == EventType::LeaseExpired && event.links().lease_id() == Some(&lease_id)
    }));
    assert!(!prefix.iter().any(|event| {
        event.event_type() == EventType::LeaseReleased
            && event.links().lease_id() == Some(&lease_id)
    }));
    let host = restart_ladder_host_at(root.path(), registered, POLICY_RESTART_UNIX_MS);
    let events = all_events(&host);
    assert!(
        !events.iter().any(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().lease_id() == Some(&lease_id)
        }),
        "no release is written for a lease that expired"
    );
    assert_eq!(
        recorded_failure_code(&events, &run_id).as_deref(),
        Some("policy_settlement_interrupted")
    );
    assert_eq!(
        run_count(&events, &run_id, EventType::PolicyDispatchCompleted),
        1
    );
    assert_a_new_dispatch_proceeds(&host, root.path(), &run_id);
    host.close().expect("close the restarted host");
}

/// The events of `run` or of its lease `lease` (sequence, type, effect, severity, message), one
/// line each, for a failure message.
fn run_shape(events: &[PersistedEvent], run: &RunId, lease: &LeaseId) -> String {
    events
        .iter()
        .filter(|event| {
            event.links().run_id() == Some(run)
                || event.links().lease_id() == Some(lease)
                || matches!(
                    event.payload(),
                    EventPayload::Lease(LeasePayload::Transferred(transfer))
                        if transfer.from_lease_id() == *lease
                )
        })
        .map(|event| {
            format!(
                "{} {:?} {:?} {:?} {}",
                event.sequence(),
                event.event_type(),
                event.payload().effect_disposition(),
                event.severity(),
                failure_outcome(event)
                    .map(|outcome| outcome.code().as_str())
                    .unwrap_or_default(),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// #670 final review M-2: a scheduled dispatch whose lease expired while an operator's
/// emulator-control claim waited on the instance. The sweep handed the key on
/// (`lease.transferred`) and recorded the lease's
/// `lease.expired`, which together are one lease end; then a crash and a restart. No release is
/// written; the run is settled once as interrupted, timed at the earlier of the two; a new
/// dispatch on the same instance proceeds.
#[test]
fn an_expiry_handed_on_to_a_waiting_claim_is_one_lease_end_and_settles_the_run_once() {
    let (root, registered) = crash_root();
    let (child, marker) =
        spawn_fixed_clock_crash_child(root.path(), "lease_expired_with_claim_queued");
    kill_at_marker(child, &marker);
    let (run_id, lease_id) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    let shape = run_shape(&prefix, &run_id, &lease_id);
    let expiry = prefix
        .iter()
        .find(|event| {
            event.event_type() == EventType::LeaseExpired
                && event.links().lease_id() == Some(&lease_id)
        })
        .unwrap_or_else(|| panic!("the lease's expiry:\n{shape}"));
    let transfer = prefix
        .iter()
        .find(|event| {
            matches!(
                event.payload(),
                EventPayload::Lease(LeasePayload::Transferred(transfer))
                    if transfer.from_lease_id() == lease_id
            )
        })
        .unwrap_or_else(|| panic!("the lease's hand-on:\n{shape}"));
    assert!(
        !prefix.iter().any(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().lease_id() == Some(&lease_id)
        }),
        "{shape}"
    );
    let ended_at = if transfer.sequence() < expiry.sequence() {
        transfer.timestamp_unix_ms()
    } else {
        expiry.timestamp_unix_ms()
    };
    let host = restart_ladder_host_at(root.path(), registered, POLICY_RESTART_UNIX_MS);
    let events = all_events(&host);
    assert!(
        !events.iter().any(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().lease_id() == Some(&lease_id)
        }),
        "no release is written for a lease that already ended"
    );
    assert_eq!(
        recorded_failure_code(&events, &run_id).as_deref(),
        Some("policy_settlement_interrupted")
    );
    assert_eq!(
        run_count(&events, &run_id, EventType::PolicyDispatchCompleted),
        1
    );
    let observed = events
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload))
                if event.links().run_id() == Some(&run_id) =>
            {
                Some(payload.observed_at_unix_ms())
            }
            _ => None,
        })
        .expect("the run's execution");
    assert_eq!(observed, ended_at, "settled at the earlier of the two ends");
    assert_a_new_dispatch_proceeds(&host, root.path(), &run_id);
    host.close().expect("close the restarted host");
}

/// #670 final review M-1: a scheduled run fails (`task.failed`), its lease lapses before its
/// lease end (the sweep's `lease.expired`), its own cleanup releases the lease with effect
/// `not_performed` under the run's task request, and the daemon ends after that release and
/// before `policy.execution_recorded`. The restart writes no recovered release and settles the
/// run once from its own facts (here its terminal); a new dispatch on the same instance
/// proceeds.
#[test]
fn a_lapsed_run_cut_after_its_own_release_is_settled_once_from_its_own_facts() {
    let (root, registered) = crash_root();
    let (mut child, marker) = spawn_fixed_clock_crash_child(root.path(), "lease_lapsed_mid_run");
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll the crash child") {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().expect("kill the timed-out child");
            let _ = child.wait();
            panic!("the crash child timed out");
        }
        thread::sleep(Duration::from_millis(10));
    };
    let (run_id, lease_id) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    let shape = run_shape(&prefix, &run_id, &lease_id);
    assert_eq!(
        status.code(),
        Some(87),
        "the checkpoint ended the child:\n{shape}"
    );
    assert!(marker.is_file());
    assert!(
        prefix.iter().any(|event| {
            event.event_type() == EventType::LeaseExpired
                && event.links().lease_id() == Some(&lease_id)
        }),
        "the run's lease lapsed:\n{shape}"
    );
    let releases = prefix
        .iter()
        .filter(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().run_id() == Some(&run_id)
        })
        .collect::<Vec<_>>();
    let [own] = releases.as_slice() else {
        panic!("the run's own release:\n{shape}");
    };
    assert_eq!(
        own.payload().effect_disposition(),
        Some(EffectDisposition::NotPerformed),
        "{shape}"
    );
    let grant = prefix
        .iter()
        .find(|event| {
            event.event_type() == EventType::LeaseGranted
                && event.links().lease_id() == Some(&lease_id)
        })
        .expect("the run's grant");
    assert_ne!(
        own.links().request_id(),
        grant.links().request_id(),
        "the run's own release is under its task request:\n{shape}"
    );
    let expiry = prefix
        .iter()
        .find(|event| {
            event.event_type() == EventType::LeaseExpired
                && event.links().lease_id() == Some(&lease_id)
        })
        .expect("the expiry");
    assert!(
        expiry.sequence() < own.sequence(),
        "the lease lapsed before the run's release:\n{shape}"
    );
    let terminal_code = prefix.iter().find_map(|event| match event.payload() {
        EventPayload::Task(TaskPayload::Semantic(payload))
            if event.links().run_id() == Some(&run_id)
                && event.event_type() == EventType::TaskFailed =>
        {
            match payload.fact() {
                TaskSemanticFact::TerminalCommitted {
                    outcome: Some(outcome),
                    ..
                } => Some(outcome.code().as_str().to_owned()),
                _ => None,
            }
        }
        _ => None,
    });
    assert!(terminal_code.is_some(), "the run's terminal:\n{shape}");
    let host = restart_ladder_host_at(root.path(), registered, POLICY_RESTART_UNIX_MS);
    let events = all_events(&host);
    assert_eq!(
        run_count(&events, &run_id, EventType::LeaseReleased),
        1,
        "no recovered release"
    );
    assert!(!events.iter().any(|event| {
        event.links().run_id() == Some(&run_id)
            && failure_coded(event, "policy_settlement_release_recovered")
    }));
    assert_eq!(
        recorded_failure_code(&events, &run_id),
        terminal_code,
        "settled from the run's terminal:\n{shape}"
    );
    assert_eq!(
        run_count(&events, &run_id, EventType::PolicyDispatchCompleted),
        1
    );
    assert_a_new_dispatch_proceeds(&host, root.path(), &run_id);
    host.close().expect("close the restarted host");
}

/// Coordinator ruling on the open case of #670, test (f): the run's lease expires (the sweep's
/// `lease.expired`) after the check that it is current and before the run's `task.failed` is
/// appended, so the terminal follows the expiry; the daemon ends before the run's lease end.
/// The restart writes no release (the lease already ended) and settles the run once from its
/// terminal; a new dispatch on the same instance proceeds.
#[test]
fn a_terminal_written_after_the_lease_expired_is_settled_from_the_terminal() {
    let (root, registered) = crash_root();
    let (child, marker) = spawn_fixed_clock_crash_child(root.path(), "terminal_after_expiry");
    kill_at_marker(child, &marker);
    let (run_id, lease_id) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    let shape = run_shape(&prefix, &run_id, &lease_id);
    let expiry = prefix
        .iter()
        .find(|event| {
            event.event_type() == EventType::LeaseExpired
                && event.links().lease_id() == Some(&lease_id)
        })
        .unwrap_or_else(|| panic!("the lease's expiry:\n{shape}"));
    let (terminal, code) = run_terminal(&prefix, &run_id);
    assert!(
        expiry.sequence() < terminal.sequence(),
        "the terminal follows the expiry:\n{shape}"
    );
    assert!(
        !prefix.iter().any(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().lease_id() == Some(&lease_id)
        }),
        "{shape}"
    );
    let host = restart_ladder_host_at(root.path(), registered, POLICY_RESTART_UNIX_MS);
    let events = all_events(&host);
    assert_eq!(
        run_count(&events, &run_id, EventType::LeaseReleased),
        0,
        "no release is written for a lease that already ended"
    );
    assert_eq!(
        recorded_failure_code(&events, &run_id),
        code,
        "settled from the run's terminal"
    );
    assert_eq!(
        run_count(&events, &run_id, EventType::PolicyDispatchCompleted),
        1
    );
    assert_retry_backoff_passed(&events, &run_id);
    assert_a_new_dispatch_proceeds(&host, root.path(), &run_id);
    host.close().expect("close the restarted host");
}

/// Coordinator ruling on #670 (runtime budget rewrite), test (k): a scheduled run runs 45 s,
/// over its task's 30 s runtime budget, fails (`task.failed`) and is cut before its release.
/// The restart recovers its release and settles it from its terminal with the policy's own
/// rewrite, `policy_runtime_budget_exceeded`; the next start settles nothing again, and the next
/// evaluation proceeds without a fatal error (the rewrite is Severe, so the policy holds the
/// pair, `policy_task_paused`, as for any Severe failure).
#[test]
fn a_run_over_its_runtime_budget_is_settled_with_the_policy_rewrite() {
    let (root, registered) = crash_root();
    let (child, marker) = spawn_ladder_crash_child(root.path(), "run_over_budget");
    kill_at_marker(child, &marker);
    let (run_id, lease_id) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    let shape = run_shape(&prefix, &run_id, &lease_id);
    assert_eq!(
        run_count(&prefix, &run_id, EventType::TaskFailed),
        1,
        "the run's terminal:\n{shape}"
    );
    assert_eq!(
        run_count(&prefix, &run_id, EventType::LeaseReleased),
        0,
        "{shape}"
    );
    let host = restart_ladder_host(root.path(), registered);
    let events = all_events(&host);
    assert_eq!(
        recorded_failure_code(&events, &run_id).as_deref(),
        Some("policy_runtime_budget_exceeded"),
        "{shape}"
    );
    assert_eq!(
        run_count(&events, &run_id, EventType::PolicyDispatchCompleted),
        1
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close after the settlement");
    let host = restart_ladder_host(root.path(), registered);
    let events = all_events(&host);
    assert_eq!(
        run_count(&events, &run_id, EventType::PolicyExecutionRecorded),
        1,
        "the next start settles nothing again"
    );
    let at = evaluation_now();
    let cycle = host
        .evaluate_policy_cycle_with_test_inputs(
            &policy_facts(),
            &policy_resources(),
            EvaluationTime {
                unix_ms: at,
                monotonic_ms: at,
            },
            12,
            PolicyTrigger::FactsChanged,
        )
        .expect("the next evaluation");
    let evaluation = cycle.evaluation.as_ref().expect("policy evaluation");
    assert!(
        evaluation
            .decisions
            .iter()
            .any(|decision| decision
                .reasons
                .iter()
                .any(|reason| reason.outcome.code().as_str() == "policy_task_paused")),
        "{evaluation:#?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the next start");
}

/// #670 final review, test (g): a run with no terminal and its run-linked release. The run's
/// lease lapses before its package admission, past the run's deadline plus the end grace (the
/// sweep leaves a running run's lapsed lease until then, LEASE-GONE G1), and the sweep expires
/// it; the run's end finds the lease gone (LEASE-GONE G3), so the run ends with no terminal, and
/// its settlement releases the lease (effect `not_performed`); the daemon ends before
/// `policy.execution_recorded`. The restart writes no further release and settles the run once
/// as interrupted, from that release; a new dispatch on the same instance proceeds.
#[test]
fn a_run_with_no_terminal_is_settled_as_interrupted_from_its_run_linked_release() {
    let (root, registered) = crash_root();
    let (mut child, marker) =
        spawn_fixed_clock_crash_child(root.path(), "lease_lapsed_before_package");
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll the crash child") {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().expect("kill the timed-out child");
            let _ = child.wait();
            panic!("the crash child timed out");
        }
        thread::sleep(Duration::from_millis(10));
    };
    let (run_id, lease_id) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    let shape = run_shape(&prefix, &run_id, &lease_id);
    assert_eq!(
        status.code(),
        Some(87),
        "the checkpoint ended the child:\n{shape}"
    );
    assert!(marker.is_file());
    assert!(
        !run_ended(&prefix, &run_id),
        "the run has no terminal:\n{shape}"
    );
    let releases = prefix
        .iter()
        .filter(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().run_id() == Some(&run_id)
        })
        .collect::<Vec<_>>();
    let [release] = releases.as_slice() else {
        panic!("the run's release:\n{shape}");
    };
    let released_at = release.timestamp_unix_ms();
    let host = restart_ladder_host_at(root.path(), registered, POLICY_RESTART_UNIX_MS);
    let events = all_events(&host);
    assert_eq!(
        run_count(&events, &run_id, EventType::LeaseReleased),
        1,
        "no further release"
    );
    assert_eq!(
        recorded_failure_code(&events, &run_id).as_deref(),
        Some("policy_settlement_interrupted")
    );
    assert_eq!(recorded_observed_at(&events, &run_id), released_at);
    assert_eq!(
        run_count(&events, &run_id, EventType::PolicyDispatchCompleted),
        1
    );
    assert_a_new_dispatch_proceeds(&host, root.path(), &run_id);
    host.close().expect("close the restarted host");
}

/// The coordinator's ruling of 12-09, row 4 (`contracts/policy-suspension.md`, "A failure without
/// task evidence"): a scheduled run its handset's start gate ended (it could not read the screen)
/// commits its terminal (`task.failed`, `device_state_unreadable`) and its lease is released; the
/// daemon ends before `policy.execution_recorded`. The child's configuration names the gate's code in a
/// task-stage trigger item, and the run's lease end hands its key to no ladder. The restart writes
/// no further release and settles the run once from its terminal: a failure of the gate's code,
/// not an interrupted settlement, of the class `recoverable` (original and effective), with the
/// fixture rule's first retry one backoff after the terminal (a settlement from a terminal at the
/// start records no failure identity, as every such settlement); no ladder starts or is
/// suppressed, before the restart or after it.
#[test]
fn a_run_its_start_gate_ended_is_settled_from_its_terminal_after_a_restart_and_starts_no_ladder() {
    const GATE_CODE: &str = START_GATE_ENDED_CODE;
    let (root, registered) = crash_root();
    let (mut child, marker) = spawn_fixed_clock_crash_child(root.path(), START_GATE_ENDED_POINT);
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll the crash child") {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().expect("kill the timed-out child");
            let _ = child.wait();
            panic!("the crash child timed out");
        }
        thread::sleep(Duration::from_millis(10));
    };
    let (run_id, lease_id) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    let shape = run_shape(&prefix, &run_id, &lease_id);
    assert_eq!(
        status.code(),
        Some(87),
        "the checkpoint ended the child:\n{shape}"
    );
    assert!(marker.is_file());
    let terminals = prefix
        .iter()
        .filter(|event| {
            event.event_type() == EventType::TaskFailed && event.links().run_id() == Some(&run_id)
        })
        .collect::<Vec<_>>();
    let [terminal] = terminals.as_slice() else {
        panic!("the run's terminal:\n{shape}");
    };
    assert_eq!(
        terminal
            .payload()
            .outcome()
            .map(|outcome| outcome.code().as_str()),
        Some(GATE_CODE),
        "{shape}"
    );
    assert_eq!(
        run_count(&prefix, &run_id, EventType::LeaseReleased),
        1,
        "{shape}"
    );
    assert_eq!(
        run_count(&prefix, &run_id, EventType::PolicyExecutionRecorded),
        0,
        "{shape}"
    );
    // The task-stage item names the gate's code: a terminal that were a ladder trigger would have
    // handed the run's key to a ladder at its lease end, before the checkpoint.
    assert!(
        !prefix.iter().any(|event| matches!(
            event.payload(),
            EventPayload::Lease(LeasePayload::Transferred(transfer))
                if transfer.from_lease_id() == lease_id
        )),
        "the run's lease end handed its key to no ladder:\n{shape}"
    );

    let host = restart_ladder_host_at(root.path(), registered, POLICY_RESTART_UNIX_MS);
    let events = all_events(&host);
    assert_eq!(
        run_count(&events, &run_id, EventType::LeaseReleased),
        1,
        "no further release"
    );
    assert_eq!(
        recorded_failure_code(&events, &run_id).as_deref(),
        Some(GATE_CODE),
        "settled from the run's terminal, not as interrupted"
    );
    let (observed_at_unix_ms, failure) = super::gate_sched_terminal::settlement_of(&events, run_id);
    assert_eq!(failure.outcome.code().as_str(), GATE_CODE);
    assert_eq!(failure.effective_class, PolicyFailureClass::Recoverable);
    let (disposition, retry_attempt, retry_at_unix_ms) =
        super::gate_sched_terminal::first_retry_by_the_rule(observed_at_unix_ms);
    assert_eq!(failure.disposition, disposition);
    assert_eq!(failure.retry_attempt, retry_attempt);
    assert_eq!(failure.retry_at_unix_ms, retry_at_unix_ms);
    let classes = events
        .iter()
        .filter(|event| event.links().run_id() == Some(&run_id))
        .filter_map(|event| match event.payload() {
            EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) => {
                match payload.policy_result() {
                    PolicyExecutionOutcome::Failed { failure } => Some(failure.original_class),
                    PolicyExecutionOutcome::Succeeded { .. }
                    | PolicyExecutionOutcome::Stopped { .. } => None,
                }
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(classes, [PolicyFailureClass::Recoverable]);
    assert_eq!(
        run_count(&events, &run_id, EventType::PolicyDispatchCompleted),
        1
    );
    let ladders = phases(&events)
        .into_iter()
        .filter(|(_, phase)| {
            matches!(
                phase,
                RuntimeLifecyclePhase::RecoveryLadderStarted { .. }
                    | RuntimeLifecyclePhase::RecoveryLadderSuppressed { .. }
            )
        })
        .count();
    assert_eq!(ladders, 0, "no ladder");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
}

/// The observed time of the run's one `policy.execution_recorded`.
fn recorded_observed_at(events: &[PersistedEvent], run_id: &RunId) -> u64 {
    events
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload))
                if event.links().run_id() == Some(run_id) =>
            {
                Some(payload.observed_at_unix_ms())
            }
            _ => None,
        })
        .expect("the run's execution")
}

/// #670 final review, test (h): a scheduled dispatch is admitted and its lease granted, and the
/// host closes before the run starts; the close releases the held lease without run links. The
/// restart counts that release as the lease's end: it writes no release for the run and settles
/// it once as interrupted, timed at the close's release; a new dispatch on the same instance
/// proceeds.
#[test]
fn a_release_without_run_links_is_the_lease_end_of_a_scheduled_dispatch() {
    let (root, registered) = crash_root();
    let (child, marker) = spawn_fixed_clock_crash_child(root.path(), "host_close_before_run");
    kill_at_marker(child, &marker);
    let (run_id, lease_id) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    let shape = run_shape(&prefix, &run_id, &lease_id);
    let releases = prefix
        .iter()
        .filter(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().lease_id() == Some(&lease_id)
        })
        .collect::<Vec<_>>();
    let [close_release] = releases.as_slice() else {
        panic!("the close's release:\n{shape}");
    };
    assert!(close_release.links().run_id().is_none(), "{shape}");
    let closed_at = close_release.timestamp_unix_ms();
    let host = restart_ladder_host_at(root.path(), registered, POLICY_RESTART_UNIX_MS);
    let events = all_events(&host);
    assert_eq!(
        run_count(&events, &run_id, EventType::LeaseReleased),
        0,
        "no release is written for a lease that already ended"
    );
    assert_eq!(
        recorded_failure_code(&events, &run_id).as_deref(),
        Some("policy_settlement_interrupted")
    );
    assert_eq!(recorded_observed_at(&events, &run_id), closed_at);
    assert_eq!(
        run_count(&events, &run_id, EventType::PolicyDispatchCompleted),
        1
    );
    assert_a_new_dispatch_proceeds(&host, root.path(), &run_id);
    host.close().expect("close the restarted host");
}

/// #670 final review, test (i): a scheduled dispatch killed before its run's first task event,
/// then a package rebind (the scheduled procedure's package, and so its binding digest,
/// changes) before the restart. The restart still finds the dispatch scheduled (by its task's
/// procedure ref in its pinned catalog) and closes it as test (c) does; nothing is left open.
#[test]
fn a_scheduled_dispatch_is_closed_after_a_package_rebind_before_the_restart() {
    let (root, registered) = crash_root();
    let (child, marker) = spawn_ladder_crash_child(root.path(), "after_admission_before_run");
    kill_at_marker(child, &marker);
    let (run_id, _) = crash_run_identity(root.path());
    let (host_config, _) = ladder_setup(root.path());
    let rebound = neutral_non_home_start_contained_task_package(true);
    let host_config = host_config.with_procedure_manifest(procedure_manifest_with_primary(
        &rebound,
        vec!["after_observation".to_owned()],
    ));
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        host_config,
        Arc::new(FakeProvider::one(POLICY_INSTANCE_ALIAS, registered, state)),
    )
    .expect("restart after the rebind");
    let events = all_events(&host);
    assert_settled_once_as_interrupted(&events, &run_id);
    assert!(
        !events
            .iter()
            .any(|event| { failure_coded(event, "policy_settlement_dispatch_left_open") })
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
}

/// #670 final review, test (j): a scheduled dispatch killed before its run's first task event,
/// then a restart whose configuration no longer registers the dispatch's instance. The start
/// cannot close the dispatch (its run's instance is gone), so it records
/// `policy_settlement_dispatch_left_open` once, at Warning, under the run's links.
#[test]
fn a_scheduled_dispatch_the_start_leaves_open_is_recorded_once() {
    let (root, _) = crash_root();
    let (child, marker) = spawn_ladder_crash_child(root.path(), "after_admission_before_run");
    kill_at_marker(child, &marker);
    let (run_id, _) = crash_run_identity(root.path());
    let (host_config, _) = ladder_setup(root.path());
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    let host = RuntimeHost::start(
        host_config.with_startup_packages(BTreeMap::new()),
        Arc::new(FakeProvider::one("other.instance", instance_id(), state)),
    )
    .expect("restart without the dispatch's instance");
    let events = all_events(&host);
    let records = events
        .iter()
        .filter(|event| failure_coded(event, "policy_settlement_dispatch_left_open"))
        .collect::<Vec<_>>();
    let [record] = records.as_slice() else {
        panic!("one record of the open dispatch: {}", records.len());
    };
    assert_eq!(record.severity(), EventSeverity::Warning);
    assert_eq!(record.links().run_id(), Some(&run_id));
    assert_eq!(
        run_count(&events, &run_id, EventType::PolicyExecutionRecorded),
        0
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
}

/// Coordinator ruling on #670 (review H-1, and on the open case), test (b): two runs on the
/// same instance cut inside their hand-offs, each followed by a restart. Each run is settled
/// once from its terminal, and the start after the second crash evaluates the policy without a
/// fatal error.
#[test]
fn two_cut_hand_offs_on_one_instance_are_each_settled_and_the_next_start_evaluates() {
    let (root, registered) = crash_root();
    let (first, _) = crash_inside_the_hand_off(root.path(), None);
    let host = restart_ladder_host_at(root.path(), registered, POLICY_RESTART_UNIX_MS);
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert_retry_backoff_passed(&all_events(&host), &first);
    host.close().expect("close after the first crash");
    let (second, _) = crash_inside_the_hand_off(root.path(), Some(AFTER_RESTART_UNIX_MS));
    assert_ne!(first, second);
    let host = restart_ladder_host_at(root.path(), registered, AFTER_RESTART_UNIX_MS);
    let at = AFTER_RESTART_UNIX_MS + RESTART_SETTLE_MS;
    host.evaluate_policy_cycle_with_test_inputs(
        &policy_facts(),
        &policy_resources(),
        EvaluationTime {
            unix_ms: at,
            monotonic_ms: at,
        },
        10,
        PolicyTrigger::Recovery,
    )
    .expect("the start's evaluation");
    let events = all_events(&host);
    assert_settled_once_from_its_terminal(&events, &first);
    assert_settled_once_from_its_terminal(&events, &second);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close after the second crash");
}

/// §7 row 4, E6 (review-670 M-1; #670 final review M-3): a crash while a rung run that has
/// persisted a frame is in flight. The next start settles cleanly: the failed policy run,
/// released by its hand-off, is settled once; the cut rung run gets its recovered terminal and
/// no recovered release; and retention closes the cut run at the epoch end (its frames exist,
/// none of them is still running once settled, and the run has its epoch-end point).
#[test]
fn a_crash_mid_rung_settles_cleanly_and_retention_closes_the_run_at_the_epoch_end() {
    let (root, registered) = crash_root();
    let (child, marker) = spawn_ladder_crash_child(root.path(), "mid_rung_run");
    kill_at_marker(child, &marker);
    let (run_id, _) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    let cut = prefix
        .iter()
        .filter(|event| event.event_type() == EventType::TaskStarted)
        .filter_map(|event| event.links().run_id().copied())
        .filter(|run| *run != run_id && !run_ended(&prefix, run))
        .collect::<Vec<_>>();
    let [cut] = cut.as_slice() else {
        panic!("one rung run in flight at the crash: {cut:?}");
    };
    assert!(
        run_has_persisted_frame(&prefix, cut),
        "the cut rung run persisted a frame"
    );
    let host = restart_ladder_host(root.path(), registered);
    let events = all_events(&host);
    assert!(host.fatal_error().expect("runtime health").is_none());
    for event_type in [
        EventType::LeaseReleased,
        EventType::PolicyExecutionRecorded,
        EventType::PolicyDispatchCompleted,
    ] {
        assert_eq!(
            run_count(&events, &run_id, event_type),
            1,
            "the failed run is settled once: {event_type:?}"
        );
    }
    assert!(run_ended(&events, cut), "the cut rung run has its terminal");
    assert_eq!(
        run_count(&events, cut, EventType::LeaseReleased),
        0,
        "the cut rung run gets no recovered release"
    );
    assert!(!events.iter().any(|event| {
        event.links().run_id() == Some(cut)
            && failure_coded(event, "policy_settlement_release_recovered")
    }));
    host.close().expect("close the restarted host");
    let artifacts = ArtifactStore::open(root.path()).expect("open the artifact store");
    let view = GlobalLedger::open_evidence(
        actingcommand_ledger::GlobalLedgerEvidenceConfig::new(root.path()),
        |reference| artifacts.verify_recovery_reference(reference).ok(),
    )
    .expect("read the closed ledger")
    // Read ten minutes on, past every frame's settle age (60 s after its capture).
    .frame_retention_view(
        unix_ms_now().expect("wall clock") + 600_000,
        actingcommand_ledger::FrameRetentionSwitches {
            dedup_error: true,
            dedup_lab: false,
        },
    )
    .expect("the frame retention view");
    let frames = view
        .frames
        .iter()
        .filter(|frame| frame.run_id.as_ref() == Some(cut))
        .collect::<Vec<_>>();
    assert!(!frames.is_empty(), "the cut rung run's frames");
    assert!(
        frames
            .iter()
            .all(|frame| frame.class != actingcommand_ledger::FrameRetentionClass::Running),
        "{frames:?}"
    );
    assert!(
        view.error_points
            .iter()
            .any(|point| point.epoch_end && point.run_id.as_ref() == Some(cut)),
        "the cut run's epoch-end point: {:?}",
        view.error_points
    );
}

/// Review-670 L-3: the physical success branch. A physical scheduled run completes, and the
/// daemon ends after its release and before `policy.execution_recorded`; the restart measures
/// it from its scheduler `command.received` and settles it once as succeeded.
#[test]
fn a_physical_run_cut_after_its_success_is_settled_once_as_succeeded() {
    let (root, registered) = crash_root();
    let (mut child, marker) = spawn_ladder_crash_child_with(
        root.path(),
        "after_lease_release_before_policy_execution",
        &[("ACTINGCOMMAND_LADDER_CRASH_SUCCEED", "1".to_owned())],
    );
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll the crash child") {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().expect("kill the timed-out child");
            let _ = child.wait();
            panic!("the crash child timed out");
        }
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(status.code(), Some(87), "the checkpoint ended the child");
    assert!(marker.is_file());
    let (run_id, _) = crash_run_identity(root.path());
    let prefix = closed_ledger_events(root.path());
    assert_eq!(run_count(&prefix, &run_id, EventType::TaskCompleted), 1);
    assert_eq!(run_count(&prefix, &run_id, EventType::LabRequest), 0);
    let host = restart_ladder_host(root.path(), registered);
    let events = all_events(&host);
    for event_type in [
        EventType::LeaseReleased,
        EventType::PolicyExecutionRecorded,
        EventType::PolicyDispatchCompleted,
    ] {
        assert_eq!(
            run_count(&events, &run_id, event_type),
            1,
            "settled once: {event_type:?}"
        );
    }
    assert_eq!(recorded_failure_code(&events, &run_id), None, "succeeded");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
}
