// SPDX-License-Identifier: AGPL-3.0-only

//! RUN-SCOPE (0.12.149; the coordinator's ruling of 12-09; `contracts/runtime-outcomes.md`, "A
//! breach of one run's own account"). A check of what one run's kernel sent the host (the order,
//! pairing, identity, count or size of its records), or of the host's own state of that run, used
//! to poison the Runtime and stop every instance. Now a failed one is a breach of that run alone:
//! the run ends with the check's own code, not severe, its failure terminal written and its lease
//! released; nothing latches; the run's first breach answers every later request of its kernel,
//! so nothing more of it reaches the device or the ledger, and its end fails with it whatever its
//! kernel returned; one warning `contained_task_breach_contained` tells of it, in the ledger and
//! in the daemon's log.
//!
//! - 1: each group of checks that can be met from the run's own requests, sent on the run object
//!   of a real run before its kernel's first request (`RuntimeHost::before_run_kernel_for_test`):
//!   the failure poisons nothing, carries task failure evidence of its own code, not severe, its
//!   scope at the run's instance is not `Global`; the run ends failed with that code, told once.
//! - 2: after a breach, a capture, an input and a seed are each answered with the first failure,
//!   and the device takes no frame and no input more.
//! - 3: a kernel that took the breach and returned a success, or another breach, ends the run with
//!   the first breach.
//! - 4: end to end, a direct run that breaches at a step's start and a scheduled run that breaches
//!   at its `Finalizing`: each ends failed with its code, its lease released once, the Runtime not
//!   latched, one warning; the next run of the same instance completes, and a run of another
//!   instance going on meanwhile completes.
//! - 6: the tripwire: every poison left on the run's path (`host/contained_task.rs`), by function
//!   and by what it poisons with, and why it is the Runtime's (or left for a later slice).
//!
//! Row 5 (a refused ledger write on the same path still stops the Runtime) is
//! `gate_403::gate_a_ledger_writer_failure_still_ends_the_whole_runtime`. The fixture is
//! `gate_press_seed`'s press package on a fake device and, for the scheduled run, the ladder
//! fixture of `instance_workers`. Every alias and package is neutral; nothing sleeps.

use super::gate_369_s6c::send;
use super::gate_press_seed::{ALIAS, assert_completed, press_package, show_from};
use super::instance_workers::{admit_ladder_run, ladder_setup};
use super::*;
use crate::codes::HostCode;
use crate::host::AnsweredForTest;
use actingcommand_contract::RuntimePayload;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_execution_kernel::{
    ContainedTaskGuardOutcome, ContainedTaskTrace, StabilityTerminalReason,
};
use std::sync::Mutex;
use std::sync::mpsc;

/// A second instance, whose run goes on while the first one's breaches.
const OTHER: &str = "neutral.other";
const BREACH_WARNING: &str = "contained_task_breach_contained";
/// How long a test waits for a run to reach a point; a bound, not a sleep.
const WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The daemon's log, as actingd's reporter writes it: the warnings the host records.
#[derive(Default)]
struct DaemonLog {
    warnings: Mutex<Vec<Outcome>>,
}

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, outcome: &Outcome) {
        self.warnings
            .lock()
            .expect("daemon log")
            .push(outcome.clone());
    }
}

impl DaemonLog {
    /// The breach warnings handed to the log so far.
    fn breaches(&self) -> Vec<Outcome> {
        self.warnings
            .lock()
            .expect("daemon log")
            .iter()
            .filter(|outcome| outcome.code().as_str() == BREACH_WARNING)
            .cloned()
            .collect()
    }
}

/// A fake device of the press package, its display observed, showing a run's screens from its
/// `inputs_before`-th input on.
fn press_device() -> Arc<FakeState> {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    show_from(&state, 0);
    state
}

/// A host with `ALIAS` on `first` and `OTHER` on `second`, its daemon's log `log`.
fn press_host(
    root: &TempDir,
    log: &Arc<DaemonLog>,
    first: (InstanceId, &Arc<FakeState>),
    second: (InstanceId, &Arc<FakeState>),
) -> RuntimeHost {
    RuntimeHost::start(
        config(root).with_daemon_reporter(log.clone()),
        Arc::new(FakeProvider::from_entries([
            (ALIAS.to_owned(), first.0, Arc::clone(first.1)),
            (OTHER.to_owned(), second.0, Arc::clone(second.1)),
        ])),
    )
    .expect("runtime host")
}

/// A direct run of the package at `package` on `alias`, on `connection`.
fn run_on(host: &RuntimeHost, alias: &str, package: &Path, connection: u64) -> RuntimeReceipt {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    send(
        host,
        RuntimeOperation::run_contained_task(
            alias,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        ),
        connection,
    )
}

/// Every `task.failed` of `instance`, in ledger order: its failure's code, whether it is severe,
/// and its lease.
fn failed_terminals(host: &RuntimeHost, instance: InstanceId) -> Vec<(String, bool, LeaseId)> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::TaskFailed),
        ..EventQuery::default()
    })
    .expect("task.failed records")
    .into_iter()
    .filter(|event| event.links().instance_id() == Some(&instance))
    .map(|event| {
        let EventPayload::Task(TaskPayload::Semantic(semantic)) = event.payload() else {
            panic!("a terminal keeps its typed task payload: {event:?}")
        };
        let TaskSemanticFact::TerminalCommitted {
            task_result,
            outcome,
            failure_severe,
            ..
        } = semantic.fact()
        else {
            panic!("a terminal's fact: {event:?}")
        };
        assert_eq!(*task_result, TaskOutcome::Failure, "{event:?}");
        (
            outcome
                .as_ref()
                .map(|outcome| outcome.code().as_str().to_owned())
                .unwrap_or_default(),
            *failure_severe,
            *event.links().lease_id().expect("a terminal's lease"),
        )
    })
    .collect()
}

/// How many times the lease `lease` was released.
fn releases(host: &RuntimeHost, lease: LeaseId) -> usize {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::LeaseReleased),
        lease_id: Some(lease),
        ..EventQuery::default()
    })
    .expect("lease.released records")
    .len()
}

/// Every breach warning of the ledger, in order: its record's severity and outcome.
fn recorded_breaches(host: &RuntimeHost) -> Vec<(EventSeverity, Outcome)> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::RuntimeFailed),
        ..EventQuery::default()
    })
    .expect("runtime.failed records")
    .into_iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Runtime(RuntimePayload::Failed(record))
            if record.outcome().code().as_str() == BREACH_WARNING =>
        {
            Some((event.severity(), record.outcome().clone()))
        }
        _ => None,
    })
    .collect()
}

/// A breach of the run, as its run object answers it: of `code`, poisoning nothing, not fatal, its
/// own task failure evidence not severe, not `Global` at the run's instance.
#[track_caller]
fn assert_breach(answer: &AnsweredForTest, code: &str) {
    assert_eq!(
        answer,
        &AnsweredForTest {
            code: answer.code,
            poison_runtime: false,
            fatal: false,
            evidence: Some((code.to_owned(), false)),
            global: false,
            breach: true,
        },
        "{code}"
    );
    assert_eq!(answer.code, code);
}

/// The step `step_index` of `operation` starting on the press package's first page.
fn step_started(step_index: u32, operation: &str) -> ContainedTaskTrace {
    ContainedTaskTrace::StepStarted {
        step_index,
        operation_label: operation.to_owned(),
        from_page: "neutral/shop".to_owned(),
        phase: None,
    }
}

/// One group of the ruling's table, met from the run's own requests: what the test sends, and the
/// code of the breach its last request meets.
struct Group {
    name: &'static str,
    code: &'static str,
    send: fn(&mut crate::host::RunObjectForTest<'_, '_>) -> Vec<Result<(), AnsweredForTest>>,
}

fn groups() -> Vec<Group> {
    vec![
        // B1: a seed of a step that is not open.
        Group {
            name: "B1",
            code: "contained_task_step_identity_mismatch",
            send: |run| vec![run.action_seed(0, "open")],
        },
        // B2: a step started twice without its end.
        Group {
            name: "B2",
            code: "contained_task_step_identity_reused",
            send: |run| {
                vec![
                    run.record(step_started(0, "open")),
                    run.record(step_started(0, "open")),
                ]
            },
        },
        // B4: a `Finalizing` while a step is still open.
        Group {
            name: "B4",
            code: "contained_task_finalizing_state_invalid",
            send: |run| {
                vec![
                    run.record(step_started(0, "open")),
                    run.record(ContainedTaskTrace::Finalizing {
                        outcome: TaskOutcome::Success,
                    }),
                ]
            },
        },
        // B5: a success its `Finalizing` did not announce (the host's end of a kernel that
        // returned one).
        Group {
            name: "B5",
            code: "contained_task_finalizing_state_invalid",
            send: |run| vec![run.settle_success()],
        },
        // B6: a recognition started while the one before it is open.
        Group {
            name: "B6",
            code: "contained_task_recognition_state_invalid",
            send: |run| {
                let started = || ContainedTaskTrace::RecognitionStarted {
                    candidate_pages: Vec::new(),
                    width: 2,
                    height: 1,
                };
                vec![run.capture(), run.record(started()), run.record(started())]
            },
        },
        // B7: a capture's completion with no frame captured.
        Group {
            name: "B7",
            code: "contained_task_frame_identity_missing",
            send: |run| {
                vec![run.record(ContainedTaskTrace::CaptureCompleted {
                    width: 2,
                    height: 1,
                })]
            },
        },
        // B8: a recognition abandoned that never started.
        Group {
            name: "B8",
            code: "contained_task_recognition_identity_missing",
            send: |run| {
                vec![
                    run.capture(),
                    run.record(ContainedTaskTrace::RecognitionAbandoned {
                        outcome: Outcome::new(SharedCode::ContainedTaskRecognitionFailed),
                    }),
                ]
            },
        },
        // B11: a frame handed to recognition before any frame was captured.
        Group {
            name: "B11",
            code: "contained_task_resource_reading_frame_missing",
            send: |run| {
                vec![run.record(ContainedTaskTrace::ResourceReadingFrame {
                    captured_at: std::time::UNIX_EPOCH,
                })]
            },
        },
        // B13: a stability terminal with no baseline.
        Group {
            name: "B13",
            code: "contained_task_stability_baseline_missing",
            send: |run| {
                vec![run.record(ContainedTaskTrace::StabilityTerminal {
                    step_index: 0,
                    operation_label: "open".to_owned(),
                    reason: StabilityTerminalReason::MaxStepsReached,
                })]
            },
        },
        // B14: a step's effect completed twice with no frame stored between.
        Group {
            name: "B14",
            code: "capture_summary_phase_conflict",
            send: |run| {
                let completed = || ContainedTaskTrace::EffectCompleted {
                    step_index: 0,
                    operation_label: "open".to_owned(),
                };
                vec![
                    run.record(step_started(0, "open")),
                    run.record(completed()),
                    run.record(completed()),
                ]
            },
        },
        // A3: an effect the kernel worked out that no input could be.
        Group {
            name: "A3",
            code: "contained_task_effect_invalid",
            send: |run| {
                vec![
                    run.record(step_started(0, "open")),
                    run.record(ContainedTaskTrace::EffectIntent {
                        step_index: 0,
                        operation_label: "open".to_owned(),
                        action: InputAction::Tap { x: -1, y: -1 },
                        sampling: None,
                        guard: ContainedTaskGuardOutcome::TrustedCoordinate,
                    }),
                ]
            },
        },
    ]
}

/// The ruling's test 1: each group, sent on the run object of its own direct run of `ALIAS` before
/// its kernel's first request. Every request before the last is answered, the last one's breach is
/// the group's code, poisoning nothing, not fatal, its own task failure evidence not severe, not
/// `Global` at the run's instance; the run is `Failed` with that code, its projection not fatal,
/// its one `task.failed` carries it, not severe, its lease released once; one warning more in the
/// ledger and in the daemon's log, under the run's instance, its `failure_code` the group's code;
/// the Runtime is never latched.
#[test]
fn run_scope_1_each_group_fails_only_its_run_with_its_own_code() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press.zip");
    fs::write(&package, press_package()).expect("write the package");
    let (first, second) = (instance_id(), instance_id());
    let (device, other) = (press_device(), press_device());
    let log = Arc::new(DaemonLog::default());
    let host = press_host(&root, &log, (first, &device), (second, &other));

    for (index, group) in groups().into_iter().enumerate() {
        let answers = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&answers);
        let requests = group.send;
        host.before_run_kernel_for_test(ALIAS, move |run| {
            *kept.lock().expect("the answers") = requests(run);
        })
        .expect("the run object hook");
        let connection = 4_100 + u64::try_from(index).expect("index");
        let receipt = run_on(&host, ALIAS, &package, connection);

        let answers = answers.lock().expect("the answers").clone();
        let (last, before) = answers.split_last().expect("one request at least");
        assert!(
            before.iter().all(Result::is_ok),
            "{}: {answers:?}",
            group.name
        );
        assert_breach(last.as_ref().expect_err(group.name), group.code);
        assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
        assert_eq!(receipt.outcome().code().as_str(), group.code, "{receipt:?}");
        assert!(
            !receipt.error_projection().expect("the run's failure").fatal,
            "{receipt:?}"
        );
        let terminals = failed_terminals(&host, first);
        let (code, severe, lease) = terminals.last().expect("the run's terminal").clone();
        assert_eq!(terminals.len(), index + 1, "{}: {terminals:?}", group.name);
        assert_eq!(
            (code.as_str(), severe),
            (group.code, false),
            "{}",
            group.name
        );
        assert_eq!(releases(&host, lease), 1, "{}", group.name);
        let recorded = recorded_breaches(&host);
        assert_eq!(recorded.len(), index + 1, "{}: {recorded:?}", group.name);
        let (severity, warning) = recorded.last().expect("the run's warning");
        assert_eq!(*severity, EventSeverity::Warning);
        assert_eq!(
            (
                warning.value("failure_code"),
                warning.value("alias"),
                warning.value("request_id").is_some(),
            ),
            (
                Some(&serde_json::json!(group.code)),
                Some(&serde_json::json!(ALIAS)),
                true,
            ),
            "{warning:?}"
        );
        assert_eq!(log.breaches().len(), index + 1, "{}", group.name);
        assert!(host.fatal_error().expect("runtime health").is_none());
    }
    host.close().expect("close the host");
}

/// The ruling's test 2: after a breach (a capture's completion with no frame), a capture, an input
/// and a seed of the run are each answered with that first failure, and the device takes no frame
/// and no input more, during the requests and to the run's end.
#[test]
fn run_scope_2_after_a_breach_the_run_reaches_the_device_no_more() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press.zip");
    fs::write(&package, press_package()).expect("write the package");
    let (first, second) = (instance_id(), instance_id());
    let (device, other) = (press_device(), press_device());
    let log = Arc::new(DaemonLog::default());
    let host = press_host(&root, &log, (first, &device), (second, &other));

    let answers = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&answers);
    let seen = Arc::clone(&device);
    host.before_run_kernel_for_test(ALIAS, move |run| {
        let breach = run.record(ContainedTaskTrace::CaptureCompleted {
            width: 2,
            height: 1,
        });
        let before = (
            seen.capture_count.load(Ordering::Acquire),
            seen.input_count.load(Ordering::Acquire),
        );
        let later = vec![
            run.capture(),
            run.input(InputAction::Tap { x: 1, y: 0 }),
            run.action_seed(0, "open"),
        ];
        let after = (
            seen.capture_count.load(Ordering::Acquire),
            seen.input_count.load(Ordering::Acquire),
        );
        *kept.lock().expect("the answers") = vec![(breach, later, before, after)];
    })
    .expect("the run object hook");
    let receipt = run_on(&host, ALIAS, &package, 4_201);

    let answers = answers.lock().expect("the answers").clone();
    let [(breach, later, before, after)] = answers.as_slice() else {
        panic!("the hook ran once: {answers:?}")
    };
    let first_failure = breach.clone().expect_err("the breach");
    assert_breach(&first_failure, "contained_task_frame_identity_missing");
    for answer in later {
        assert_eq!(answer.as_ref().expect_err("refused"), &first_failure);
    }
    assert_eq!(before, after, "no frame and no input during the requests");
    assert_eq!(
        (
            device.capture_count.load(Ordering::Acquire),
            device.input_count.load(Ordering::Acquire),
        ),
        *before,
        "no frame and no input to the run's end"
    );
    assert_eq!(
        receipt.outcome().code().as_str(),
        "contained_task_frame_identity_missing"
    );
    assert_eq!(recorded_breaches(&host).len(), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// The ruling's test 3: a run that met a breach ends with it when its kernel returns a success
/// after it, and when it returns a later, different breach; its terminal carries the first.
#[test]
fn run_scope_3_a_kernel_that_went_on_ends_the_run_with_the_first_breach() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press.zip");
    fs::write(&package, press_package()).expect("write the package");
    let (first, second) = (instance_id(), instance_id());
    let (device, other) = (press_device(), press_device());
    let log = Arc::new(DaemonLog::default());
    let host = press_host(&root, &log, (first, &device), (second, &other));

    let answers = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&answers);
    host.before_run_kernel_for_test(ALIAS, move |run| {
        *kept.lock().expect("the answers") = vec![
            run.record(ContainedTaskTrace::CaptureCompleted {
                width: 2,
                height: 1,
            }),
            run.settle_success(),
            run.settle_other_breach(HostCode::ContainedTaskStepIdentityReused),
        ];
    })
    .expect("the run object hook");
    let receipt = run_on(&host, ALIAS, &package, 4_301);

    let answers = answers.lock().expect("the answers").clone();
    let [breach, success, other_breach] = answers.as_slice() else {
        panic!("three answers: {answers:?}")
    };
    let first_failure = breach.clone().expect_err("the breach");
    assert_breach(&first_failure, "contained_task_frame_identity_missing");
    assert_eq!(
        success
            .as_ref()
            .expect_err("a success after a breach fails"),
        &first_failure
    );
    assert_eq!(
        other_breach.as_ref().expect_err("a later breach"),
        &first_failure,
        "the first breach is the run's"
    );
    assert_eq!(
        receipt.outcome().code().as_str(),
        "contained_task_frame_identity_missing"
    );
    let terminals = failed_terminals(&host, first);
    let [(code, severe, _)] = terminals.as_slice() else {
        panic!("one terminal: {terminals:?}")
    };
    assert_eq!(
        (code.as_str(), *severe),
        ("contained_task_frame_identity_missing", false)
    );
    assert_eq!(recorded_breaches(&host).len(), 1, "told once");
    assert_eq!(log.breaches().len(), 1, "told once");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// Runs `breached` while a direct run of the press package on `OTHER` is held at its first frame,
/// then lets that run go on; the other run's receipt.
fn while_other_runs<T>(
    host: &RuntimeHost,
    other: &FakeState,
    package: &Path,
    breached: impl FnOnce() -> T,
) -> (T, RuntimeReceipt) {
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (proceed_tx, proceed) = mpsc::channel::<()>();
    *other.capture_hook.lock().expect("capture hook") = Some(Box::new(move || {
        let _ = entered_tx.send(());
        let _ = proceed.recv_timeout(WAIT);
    }));
    std::thread::scope(|scope| {
        let running = scope.spawn(|| run_on(host, OTHER, package, 4_499));
        entered
            .recv_timeout(WAIT)
            .expect("the other instance's run took its first frame");
        let result = breached();
        proceed_tx.send(()).expect("the other run goes on");
        let other_receipt = running.join().expect("the other run's thread");
        (result, other_receipt)
    })
}

/// The ruling's test 4, a direct run: the second step the run starts (`plus`, after `open`'s input)
/// finds itself open already. While a direct run of `OTHER` is held at its first frame, the run is
/// `Failed` with `contained_task_step_identity_reused`, not fatal; its one `task.failed` carries
/// it, not severe; its lease is released once; the Runtime is not latched; one warning in the
/// ledger and in the daemon's log; its device took `open`'s input only. The other run then
/// completes, and the next direct run of the same instance completes.
#[test]
fn run_scope_4_a_direct_run_that_breaches_at_a_step_ends_alone() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press.zip");
    fs::write(&package, press_package()).expect("write the package");
    let (first, second) = (instance_id(), instance_id());
    let (device, other) = (press_device(), press_device());
    let log = Arc::new(DaemonLog::default());
    let host = press_host(&root, &log, (first, &device), (second, &other));
    host.reopen_step_for_test(2)
        .expect("the second step reopens");

    let (failed, other_receipt) = while_other_runs(&host, &other, &package, || {
        run_on(&host, ALIAS, &package, 4_401)
    });

    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    assert_eq!(
        failed.outcome().code().as_str(),
        "contained_task_step_identity_reused"
    );
    assert!(!failed.error_projection().expect("the failure").fatal);
    let terminals = failed_terminals(&host, first);
    let [(code, severe, lease)] = terminals.as_slice() else {
        panic!("one terminal: {terminals:?}")
    };
    assert_eq!(
        (code.as_str(), *severe),
        ("contained_task_step_identity_reused", false)
    );
    assert_eq!(releases(&host, *lease), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert_eq!(recorded_breaches(&host).len(), 1);
    assert_eq!(log.breaches().len(), 1);
    assert_eq!(device.input_count.load(Ordering::Acquire), 1, "open's only");
    assert_completed(&other_receipt);
    assert!(failed_terminals(&host, second).is_empty());

    show_from(&device, device.input_count.load(Ordering::Acquire));
    assert_completed(&run_on(&host, ALIAS, &package, 4_402));
    assert_eq!(recorded_breaches(&host).len(), 1, "nothing more told");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// The ruling's test 4, a scheduled run: on the ladder fixture (its startup package taken off), the
/// policy's run of its package reaches its `Finalizing`, which finds one step still open. While a
/// direct run of `OTHER` is held at its first frame, the scheduled run fails with
/// `contained_task_finalizing_state_invalid`, not fatal; its one `task.failed` carries it, not
/// severe; its lease is released once; the Runtime is not latched; one warning in the ledger and in
/// the daemon's log. The other run then completes, and a direct run of the same instance completes.
#[test]
fn run_scope_4_a_scheduled_run_that_breaches_at_its_finalizing_ends_alone() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press.zip");
    fs::write(&package, press_package()).expect("write the package");
    let (host_config, request) = ladder_setup(root.path());
    let (scheduled, second) = (instance_id(), instance_id());
    // The package's home until the run's tap, its terminal page after it.
    let device = Arc::new(FakeState::default());
    device.physical_task_geometry.store(true, Ordering::Release);
    device
        .transition_capture_after_inputs
        .store(1, Ordering::Release);
    let other = press_device();
    let log = Arc::new(DaemonLog::default());
    let host = RuntimeHost::start(
        host_config
            .with_startup_packages(BTreeMap::new())
            .with_daemon_reporter(log.clone()),
        Arc::new(FakeProvider::from_entries([
            (
                POLICY_INSTANCE_ALIAS.to_owned(),
                scheduled,
                Arc::clone(&device),
            ),
            (OTHER.to_owned(), second, Arc::clone(&other)),
        ])),
    )
    .expect("runtime host");
    // The start lets go of the instance (its preparation's claim) before the policy admits a run on
    // it; the test waits for that by yielding, not sleeping, within a bound.
    let deadline = std::time::Instant::now() + WAIT;
    while host
        .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
        .map(|(holder, queued)| holder.is_some() || !queued.is_empty())
        .expect("instance claims")
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the start let go of the instance"
        );
        std::thread::yield_now();
    }
    let context = admit_ladder_run(&host, &request);
    host.open_step_at_finalizing_for_test()
        .expect("the finalizing finds a step open");

    let (failed, other_receipt) = while_other_runs(&host, &other, &package, || {
        host.run_scheduled_contained_task(&context, &request)
            .expect_err("the scheduled run fails")
    });

    assert_eq!(failed.code(), "contained_task_finalizing_state_invalid");
    assert!(!failed.is_fatal());
    let terminals = failed_terminals(&host, scheduled);
    let [(code, severe, lease)] = terminals.as_slice() else {
        panic!("one terminal: {terminals:?}")
    };
    assert_eq!(
        (code.as_str(), *severe),
        ("contained_task_finalizing_state_invalid", false)
    );
    assert_eq!(releases(&host, *lease), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    assert_eq!(recorded_breaches(&host).len(), 1);
    assert_eq!(log.breaches().len(), 1);
    assert_completed(&other_receipt);

    // The device shows the home again until the next run's tap.
    device.transition_capture_after_inputs.store(
        device.input_count.load(Ordering::Acquire) + 1,
        Ordering::Release,
    );
    let next = send(
        &host,
        RuntimeOperation::run_contained_task(
            POLICY_INSTANCE_ALIAS,
            IdentifierIssuer::new()
                .expect("identifier issuer")
                .mint_holder_id()
                .expect("holder"),
            request.clone(),
        ),
        4_502,
    );
    assert_eq!(next.state(), RuntimeReceiptState::Completed, "{next:?}");
    assert_eq!(recorded_breaches(&host).len(), 1, "nothing more told");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// What a poison left on the run's path is (the ruling's P1 and P6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kept {
    /// The ledger: a record that cannot be written or read, or what it holds of a run read by a
    /// recovery, a settlement or a cancel.
    Ledger,
    /// Issuing an identifier (or a connection id).
    Identifier,
    /// A clock.
    Clock,
    /// A lock or a table every instance shares (the run registry, the scheduler, the device links,
    /// the activity table, the switch's series, the settled holds).
    SharedState,
    /// Reading the configuration.
    Configuration,
    /// Frames and diagnostics written to disk (the artifact store), and the count and size of a
    /// run's configuration records (A1: its layers' count is bounded by its admission).
    Artifact,
    /// The fact store.
    FactStore,
    /// The kernel's session table.
    Kernel,
    /// C2: a device child not confirmed closed, with no instance to fence.
    Unconfirmed,
    /// A failure handed on as its producer made it; its own scope decides.
    Relayed,
    /// The settlement projection of a terminal (P3: the settlement is not changed).
    Settlement,
    /// P6 C1: the lease the sweep took before the terminal.
    LeaseSwept,
    /// P6 H1: the scheduling context against the request, the instance and the package.
    PolicyContext,
    /// P6 H4: two terminals or two summaries of one run in the ledger.
    TwoTerminals,
    /// H3 left: the lease time of a claim, which claims outside any run share.
    ClaimTime,
    /// Outside the ruling's table, and unreachable as the run builds its state.
    Unlisted,
    /// A failure a test injects.
    TestHook,
}

/// The poisons left on the run's path, by function and by what each poisons with (its code, or the
/// call whose failure it is), each with its class. A new poison on the path, or one gone, fails
/// the tripwire until this table says what it is.
const KEPT: &[(&str, &str, &[Kept])] = &[
    (
        "contained_task_recovery_identity",
        "HostCode::ContainedTaskRecoveryIdentityInvalid",
        &[Kept::Ledger],
    ),
    ("reading_unix_ms", "code", &[Kept::Clock]),
    ("pause_drain_fatal", "code", &[Kept::Clock]),
    (
        "geometry_operation_deadline",
        "kernel_instant",
        &[Kept::Clock],
    ),
    ("kernel_clock_read", "error.clone", &[Kept::Clock]),
    (
        "record_task_geometry",
        "error.clone",
        &[Kept::Ledger, Kept::Unconfirmed, Kept::Relayed],
    ),
    (
        "record_task_geometry",
        "failure.with_related_failure",
        &[Kept::Unconfirmed, Kept::Ledger],
    ),
    (
        "record_task_geometry",
        "task_geometry_error",
        &[Kept::Unlisted],
    ),
    (
        "record_initial_configuration",
        "HostLocation::ResolveContainedTaskConfiguration",
        &[Kept::Kernel],
    ),
    (
        "record_initial_configuration",
        "monotonic_ms",
        &[Kept::Clock],
    ),
    (
        "record_configuration",
        "artifact_store_error",
        &[Kept::Artifact, Kept::Artifact, Kept::Artifact],
    ),
    ("record_configuration", "unix_ms_now", &[Kept::Clock]),
    (
        "plan_resource_adjustments",
        "active_fact_revision",
        &[Kept::FactStore],
    ),
    ("plan_resource_adjustments", "sample", &[Kept::Clock]),
    ("ensure_active", "monotonic_ms", &[Kept::Clock]),
    ("poll_capture_pressure", "unix_ms_now", &[Kept::Clock]),
    ("poll_capture_pressure", "error.code()", &[Kept::Ledger]),
    ("record_capture_recognition", "error", &[Kept::Artifact]),
    (
        "persist_post_admission_ocr_diagnostic",
        "unix_ms_now",
        &[Kept::Clock],
    ),
    (
        "record_post_admission_ocr_failure",
        "artifact_store_error",
        &[Kept::TestHook],
    ),
    ("record_stability_comparison", "unix_ms_now", &[Kept::Clock]),
    (
        "record_stability_comparison",
        "artifact_store_error",
        &[Kept::TestHook],
    ),
    (
        "step_pacing",
        "sample_timeout_retries",
        &[Kept::Configuration],
    ),
    ("step_pacing", "effective_pacing", &[Kept::Configuration]),
    (
        "step_pacing",
        "pre_input_wait_base_ms",
        &[Kept::Configuration],
    ),
    ("step_pacing", "capture_cadence", &[Kept::Configuration]),
    ("step_pacing", "action_gap", &[Kept::Configuration]),
    (
        "step_pacing",
        "effective_pacing_stage",
        &[Kept::Configuration],
    ),
    ("step_pacing", "loading_mode", &[Kept::Configuration]),
    ("step_action_gap", "action_gap", &[Kept::Configuration]),
    (
        "settled_path_held",
        "settled_path_held",
        &[Kept::SharedState],
    ),
    (
        "settled_path_fell_back",
        "action_gap",
        &[Kept::Configuration],
    ),
    (
        "settled_path_fell_back",
        "hold_settled_path",
        &[Kept::SharedState],
    ),
    ("reading_join_timeout", "map", &[Kept::Configuration]),
    (
        "capture_frame",
        "runtime_identifier_error",
        &[Kept::Identifier],
    ),
    (
        "capture_frame",
        "append_backend_open_observations",
        &[Kept::Ledger],
    ),
    ("capture_frame", "unix_ms_now", &[Kept::Clock]),
    (
        "capture_frame",
        "append_run_capture_failure_observations",
        &[Kept::Ledger],
    ),
    (
        "capture_frame",
        "finish_capture_failure_while_guarded",
        &[Kept::Unconfirmed],
    ),
    ("capture_frame", "runtime_error", &[Kept::Unconfirmed]),
    ("capture_frame", "fatal", &[Kept::Unconfirmed]),
    ("touch_keys", "touch_config", &[Kept::Configuration]),
    (
        "touch_candidate",
        "choose_touch_candidate",
        &[Kept::SharedState],
    ),
    ("selection_snapshot", "error", &[Kept::FactStore]),
    (
        "application_effect",
        "front_after_own_application_effect",
        &[Kept::SharedState],
    ),
    (
        "record_trace",
        "consume_contained_task_checkpoint_for_test",
        &[Kept::TestHook],
    ),
    (
        "record_trace",
        "record_changed_instance_string_fact",
        &[Kept::FactStore, Kept::FactStore],
    ),
    (
        "record_trace",
        "runtime_identifier_error",
        &[Kept::Identifier, Kept::Identifier],
    ),
    ("record_trace", "monotonic_ms", &[Kept::Clock, Kept::Clock]),
    (
        "select_scheduling_disposition",
        "HostCode::ContainedTaskOutcomeDispositionInvalid",
        &[Kept::Settlement, Kept::Settlement],
    ),
    ("run_receipt_deadline", "monotonic_ms", &[Kept::Clock]),
    (
        "cancel_contained_task",
        "HostCode::ContainedTaskActiveIdentityMismatch",
        &[Kept::Ledger],
    ),
    (
        "cancel_contained_task",
        "HostCode::ContainedTaskTerminalStateInconsistent",
        &[Kept::Ledger],
    ),
    (
        "cancel_contained_task",
        "HostCode::ContainedTaskIdentityMissing",
        &[Kept::Ledger],
    ),
    ("cancel_contained_task", "ledger_error", &[Kept::Ledger]),
    (
        "cancel_contained_task",
        "HostCode::ContainedTaskLeaseTerminalStateInconsistent",
        &[Kept::Ledger],
    ),
    (
        "run_contained_task",
        "runtime_identifier_error",
        &[Kept::Identifier, Kept::Identifier, Kept::Identifier],
    ),
    ("run_contained_task", "monotonic_ms", &[Kept::Clock]),
    (
        "run_contained_task",
        "error",
        &[Kept::SharedState, Kept::SharedState],
    ),
    (
        "run_contained_task",
        "begin_instance_activity",
        &[Kept::SharedState],
    ),
    (
        "run_contained_task",
        "note_routine_run",
        &[Kept::SharedState],
    ),
    ("package_material_deadline", "monotonic_ms", &[Kept::Clock]),
    (
        "contained_task_deadline_until",
        "monotonic_ms",
        &[Kept::Clock],
    ),
    (
        "contained_task_lease_ttl",
        "HostCode::ContainedTaskLeaseTtlOverflow",
        &[Kept::ClaimTime],
    ),
    ("prepare_package_run", "error", &[Kept::Identifier]),
    (
        "prepare_package_run",
        "runtime_identifier_error",
        &[Kept::Identifier],
    ),
    ("prepare_package_run", "unix_ms_now", &[Kept::Clock]),
    (
        "prepare_package_run",
        "recovery_entry_unavailable",
        &[Kept::SharedState],
    ),
    ("prepare_package_run", "fatal", &[Kept::Unconfirmed]),
    (
        "run_prepared_package_on_borrowed_key",
        "switches_before_run",
        &[Kept::SharedState],
    ),
    (
        "run_held_package",
        "begin_instance_activity",
        &[Kept::SharedState],
    ),
    (
        "run_scheduled_contained_task",
        "error",
        &[Kept::PolicyContext, Kept::PolicyContext],
    ),
    (
        "run_scheduled_contained_task",
        "HostCode::PolicyRunRequestInvalid",
        &[Kept::PolicyContext],
    ),
    (
        "run_scheduled_contained_task",
        "HostCode::PolicyRunIdentityMismatch",
        &[Kept::PolicyContext],
    ),
    (
        "run_scheduled_contained_task",
        "HostCode::PolicyRunLeaseInstanceMismatch",
        &[Kept::PolicyContext],
    ),
    (
        "run_scheduled_contained_task",
        "runtime_identifier_error",
        &[Kept::Identifier],
    ),
    (
        "run_scheduled_contained_task",
        "unix_ms_now",
        &[Kept::Clock],
    ),
    (
        "run_scheduled_contained_task",
        "HostCode::PolicyTaskRequestInvalid",
        &[Kept::PolicyContext, Kept::PolicyContext],
    ),
    (
        "run_scheduled_contained_task",
        "HostLocation::BuildPolicyConnection",
        &[Kept::Identifier],
    ),
    (
        "run_scheduled_contained_task",
        "consume_contained_task_checkpoint_for_test",
        &[Kept::TestHook],
    ),
    (
        "run_scheduled_contained_task",
        "HostCode::PolicyRunExecutionIdentityMismatch",
        &[Kept::PolicyContext],
    ),
    (
        "run_scheduled_contained_task",
        "run_switch_applies",
        &[Kept::SharedState],
    ),
    (
        "run_scheduled_contained_task",
        "note_policy_run_switch",
        &[Kept::SharedState],
    ),
    (
        "run_scheduled_contained_task",
        "run_token",
        &[Kept::SharedState],
    ),
    (
        "run_scheduled_contained_task",
        "scheduled_run_past_break_in",
        &[Kept::Ledger],
    ),
    (
        "run_scheduled_contained_task",
        "begin_instance_activity",
        &[Kept::SharedState],
    ),
    (
        "run_scheduled_contained_task",
        "note_scheduled_package_began",
        &[Kept::SharedState],
    ),
    (
        "run_scheduled_contained_task",
        "note_routine_run",
        &[Kept::SharedState],
    ),
    (
        "run_scheduled_contained_task",
        "note_policy_run_pacing",
        &[Kept::SharedState],
    ),
    (
        "execute_contained_task_with_lease",
        "device_link_lost",
        &[Kept::SharedState],
    ),
    (
        "execute_contained_task_with_lease",
        "unrecorded.unwrap_or_else",
        &[Kept::Ledger],
    ),
    (
        "execute_contained_task_with_lease",
        "ios_handset",
        &[Kept::SharedState],
    ),
    (
        "execute_contained_task_with_lease",
        "consume_contained_task_checkpoint_for_test",
        &[Kept::TestHook, Kept::TestHook],
    ),
    (
        "execute_contained_task_with_lease",
        "monotonic_ms",
        &[Kept::Clock],
    ),
    (
        "execute_contained_task_with_lease",
        "take_failed_terminal",
        &[Kept::SharedState, Kept::SharedState],
    ),
    (
        "execute_contained_task_with_lease",
        "error",
        &[Kept::Relayed, Kept::SharedState],
    ),
    (
        "execute_contained_task_with_lease",
        "*diagnostic_failure.error",
        &[Kept::Artifact],
    ),
    (
        "execute_contained_task_with_lease",
        "record_error",
        &[Kept::Ledger],
    ),
    (
        "run_preflighted_contained_task",
        "record_required_failure",
        &[Kept::Ledger],
    ),
    (
        "recover_contained_task",
        "HostCode::ContainedTaskTerminalStateInconsistent",
        &[Kept::Ledger, Kept::Ledger],
    ),
    (
        "recover_contained_task",
        "HostCode::ContainedTaskLeaseTerminalStateInconsistent",
        &[Kept::Ledger],
    ),
    (
        "append_recovered_contained_task_terminal",
        "lock",
        &[Kept::SharedState],
    ),
    (
        "append_recovered_contained_task_terminal",
        "append_event_under_fact_gate",
        &[Kept::Ledger, Kept::Ledger],
    ),
    (
        "append_recovered_contained_task_terminal",
        "synchronize_fact_store_under_gate",
        &[Kept::FactStore],
    ),
    (
        "append_recovered_contained_task_terminal",
        "observe_pipeline_event",
        &[Kept::Ledger],
    ),
    (
        "append_recovered_contained_task_release",
        "HostCode::ContainedTaskRecoveryInstanceMissing",
        &[Kept::Ledger],
    ),
    (
        "append_recovered_contained_task_release",
        "action_id",
        &[Kept::Identifier],
    ),
    (
        "settle_previous_epoch_contained_run",
        "HostCode::ContainedTaskIdentityMissing",
        &[Kept::Ledger],
    ),
    (
        "settle_previous_epoch_contained_run",
        "ledger_error_caused_by",
        &[Kept::Ledger],
    ),
    (
        "settle_previous_epoch_contained_run",
        "HostCode::ContainedTaskRequestPackageReused",
        &[Kept::Ledger],
    ),
    (
        "settle_previous_epoch_contained_run",
        "HostCode::ContainedTaskTerminalStateInconsistent",
        &[Kept::Ledger],
    ),
    (
        "settle_previous_epoch_contained_run",
        "HostCode::ContainedTaskRecoveryIdentityInvalid",
        &[Kept::Ledger],
    ),
    (
        "settle_previous_epoch_contained_run",
        "runtime_clock_sample",
        &[Kept::Clock],
    ),
    (
        "settle_previous_epoch_contained_run",
        "HostCode::ContainedTaskLeaseTerminalStateInconsistent",
        &[Kept::Ledger],
    ),
    (
        "enter_run_end_phase",
        "run_end_grace_ms",
        &[Kept::Configuration],
    ),
    ("enter_run_end_phase", "monotonic_ms", &[Kept::Clock]),
    (
        "policy_run_boundary_terminal",
        "run_end_phase_of_lease",
        &[Kept::SharedState],
    ),
    (
        "drain_contained_runs_for_pause",
        "current",
        &[Kept::SharedState],
    ),
    ("drain_contained_runs_for_pause", "error", &[Kept::Relayed]),
    (
        "drain_contained_runs_for_pause",
        "instance_pause_held",
        &[Kept::SharedState],
    ),
    (
        "append_contained_task_terminal",
        "run_end_phase_of_lease",
        &[Kept::SharedState],
    ),
    (
        "append_contained_task_terminal",
        "HostLocation::ReadTaskLeaseConnection",
        &[Kept::LeaseSwept],
    ),
    (
        "append_contained_task_terminal",
        "consume_contained_task_checkpoint_for_test",
        &[Kept::TestHook],
    ),
    (
        "append_contained_task_terminal",
        "lock",
        &[Kept::SharedState],
    ),
    (
        "append_contained_task_terminal",
        "append_event_under_fact_gate",
        &[Kept::Ledger, Kept::Ledger, Kept::Ledger],
    ),
    (
        "append_contained_task_terminal",
        "HostCode::ContainedTaskTerminalSeverityInvalid",
        &[Kept::TwoTerminals],
    ),
    (
        "append_contained_task_terminal",
        "crate::codes::test_spellings::TestCode::SchedulingTerminalAppendInjectedFailure",
        &[Kept::TestHook],
    ),
    (
        "append_contained_task_terminal",
        "synchronize_fact_store_under_gate",
        &[Kept::FactStore],
    ),
    (
        "append_contained_task_terminal",
        "observe_pipeline_event",
        &[Kept::Ledger],
    ),
    (
        "append_contained_task_terminal",
        "settle_refused_close",
        &[Kept::Unconfirmed],
    ),
    (
        "append_contained_task_terminal",
        "lapse",
        &[Kept::LeaseSwept],
    ),
    (
        "append_contained_task_terminal",
        "note_failed_task_terminal",
        &[Kept::SharedState],
    ),
    (
        "append_contained_task_terminal",
        "note_busy_task_terminal",
        &[Kept::SharedState],
    ),
    (
        "append_contained_task_terminal",
        "note_entry_success",
        &[Kept::SharedState],
    ),
    (
        "append_contained_task_terminal",
        "end_switch_failing",
        &[Kept::SharedState],
    ),
    (
        "check_contained_task_terminal",
        "ledger_error",
        &[Kept::Ledger],
    ),
    (
        "check_contained_task_terminal",
        "append_event_under_fact_gate",
        &[Kept::Ledger],
    ),
    (
        "check_contained_task_terminal",
        "synchronize_fact_store_under_gate",
        &[Kept::FactStore],
    ),
    (
        "check_contained_task_terminal",
        "HostCode::ContainedTaskTerminalStateInconsistent",
        &[Kept::TwoTerminals],
    ),
    (
        "check_contained_task_terminal",
        "HostCode::CaptureSummaryStateInconsistent",
        &[Kept::TwoTerminals, Kept::TwoTerminals],
    ),
    (
        "check_contained_task_terminal",
        "HostCode::CaptureSummaryStateConflict",
        &[Kept::TwoTerminals, Kept::TwoTerminals],
    ),
    (
        "check_contained_task_terminal",
        "error.code()",
        &[Kept::TwoTerminals],
    ),
    (
        "contained_task_terminal_already_committed",
        "error",
        &[Kept::Ledger],
    ),
    (
        "publish_resource_readings_in_order",
        "lock",
        &[Kept::SharedState],
    ),
    (
        "publish_resource_readings_in_order",
        "error",
        &[
            Kept::FactStore,
            Kept::FactStore,
            Kept::FactStore,
            Kept::FactStore,
        ],
    ),
    (
        "publish_resource_readings_in_order",
        "publish_run_list_reading",
        &[Kept::FactStore],
    ),
];

/// The constructors that poison the Runtime.
const POISONS: [&str; 3] = [
    "poison_without_terminal",
    "RequestFailure::poison(",
    "replace_with_poison(",
];
/// How many lines before and after a poison its reading looks at.
const BEFORE: usize = 40;
const AFTER: usize = 8;

fn compact(text: &str) -> String {
    text.chars()
        .filter(|letter| !letter.is_whitespace())
        .collect()
}

/// The text up to the first `,` or the `)` that closes the call, at depth zero.
fn first_argument(text: &str) -> &str {
    let mut depth = 0_usize;
    for (index, letter) in text.char_indices() {
        match letter {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                if depth == 0 {
                    return &text[..index];
                }
                depth -= 1;
            }
            ',' if depth == 0 => return &text[..index],
            _ => {}
        }
    }
    text
}

/// The name of the call that ends `text` (`...name(args)`), or its last name.
fn callee_before(text: &str) -> String {
    let chars = text.chars().collect::<Vec<_>>();
    let mut end = chars.len();
    if chars.last() == Some(&')') {
        let mut depth = 0_usize;
        let mut index = chars.len();
        while index > 0 {
            index -= 1;
            match chars[index] {
                ')' => depth += 1,
                '(' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        end = index;
    }
    let mut start = end;
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
        start -= 1;
    }
    let name = chars[start..end].iter().collect::<String>();
    if name.is_empty() {
        "?".to_owned()
    } else {
        name
    }
}

/// What the poison `pattern` at the end of `before` and the start of `after` poisons with.
fn token_of(pattern: &str, before: &str, after: &str) -> String {
    if pattern == POISONS[0] && after.starts_with(')') {
        let stem = before.strip_suffix("RequestFailure::").unwrap_or(before);
        let stem = stem.strip_suffix(".map_err(").unwrap_or(stem);
        return callee_before(stem);
    }
    let after = if pattern == POISONS[0] {
        match after.strip_prefix('(') {
            Some(after) => after,
            None => return "?".to_owned(),
        }
    } else {
        after
    };
    let argument = first_argument(after);
    if argument.starts_with("RuntimeHostError::")
        && let Some(open) = argument.find('(')
    {
        return first_argument(&argument[open + 1..]).to_owned();
    }
    argument
        .find('(')
        .map_or(argument, |cut| &argument[..cut])
        .to_owned()
}

/// The function a line declares, if it declares one.
fn declared_fn(line: &str) -> Option<String> {
    let words = line.split_whitespace().collect::<Vec<_>>();
    let at = words.iter().position(|word| *word == "fn")?;
    let name = words.get(at + 1)?;
    let name = name
        .chars()
        .take_while(|letter| letter.is_alphanumeric() || *letter == '_')
        .collect::<String>();
    (!name.is_empty()).then_some(name)
}

/// Every poison of `source` by function and token, with how many there are, in first-seen order.
fn poison_sites(source: &str) -> Vec<(String, String, usize)> {
    let lines = source
        .split('\n')
        .map(|line| {
            if line.trim().starts_with("//") {
                ""
            } else {
                line
            }
        })
        .collect::<Vec<_>>();
    let mut current = "?".to_owned();
    let mut sites: Vec<(String, String, usize)> = Vec::new();
    for (number, line) in lines.iter().enumerate() {
        let stripped = line.trim();
        if [
            "fn ",
            "pub fn ",
            "pub(super) fn ",
            "pub(crate) fn ",
            "const fn ",
            "pub(super) const fn ",
            "pub(crate) const fn ",
        ]
        .iter()
        .any(|start| stripped.starts_with(start))
            && let Some(name) = declared_fn(stripped)
        {
            current = name;
        }
        let mut position = 0;
        while let Some((index, pattern)) = POISONS
            .iter()
            .filter_map(|pattern| {
                line[position..]
                    .find(pattern)
                    .map(|found| (position + found, *pattern))
            })
            .min()
        {
            let before = compact(&format!(
                "{}{}",
                lines[number.saturating_sub(BEFORE)..number].join("\n"),
                &line[..index]
            ));
            let after = compact(&format!(
                "{}{}",
                &line[index + pattern.len()..],
                lines[(number + 1).min(lines.len())..(number + 1 + AFTER).min(lines.len())]
                    .join("\n")
            ));
            let token = token_of(pattern, &before, &after);
            match sites
                .iter_mut()
                .find(|(function, kept, _)| *function == current && *kept == token)
            {
                Some((_, _, count)) => *count += 1,
                None => sites.push((current.clone(), token, 1)),
            }
            position = index + pattern.len();
        }
    }
    sites
}

/// The ruling's test 6, the tripwire: every poison left in `host/contained_task.rs`, by function
/// and by what it poisons with, is the table's, as many times as the table says, and the table
/// names nothing more; each has its class. A check of a run's own account that poisons again, or a
/// new poison on the path, fails here until the table says what it is and why it stops the
/// Runtime.
#[test]
fn run_scope_6_every_poison_left_on_the_run_path_is_the_runtimes_or_left_for_later() {
    let sites = poison_sites(include_str!("../host/contained_task.rs"));
    let mut missing = Vec::new();
    for (function, token, count) in &sites {
        match KEPT.iter().find(|(kept_function, kept_token, _)| {
            *kept_function == function.as_str() && *kept_token == token.as_str()
        }) {
            Some((_, _, classes)) if classes.len() == *count => {}
            found => missing.push(format!("{function} {token} x{count}: {found:?}")),
        }
    }
    for (function, token, _) in KEPT {
        if !sites.iter().any(|(site_function, site_token, _)| {
            site_function.as_str() == *function && site_token.as_str() == *token
        }) {
            missing.push(format!("{function} {token}: no longer on the path"));
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
    // The breaches of the ruling's table poison nothing: none of their codes is left among the
    // poisons, and the precedent's helper is the one the checks share.
    for (_, token, _) in &sites {
        for code in [
            "ContainedTaskStepIdentity",
            "ContainedTaskFinalizingStateInvalid",
            "ContainedTaskRecognitionStateInvalid",
            "ContainedTaskFrameIdentityMissing",
            "ContainedTaskRecognitionIdentityMissing",
            "ContainedTaskEffectFrameIdentityMismatch",
            "ContainedTaskSelectionRecordUnreturned",
            "ContainedTaskResourceReading",
            "ContainedTaskPostAdmissionOcr",
            "ContainedTaskStability",
            "CaptureSummaryPhaseConflict",
            "ContainedTaskStepIndexOverflow",
            "ContainedTaskEffectInvalid",
        ] {
            assert!(!token.contains(code), "{token}");
        }
    }
}
