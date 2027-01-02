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
//!   instance going on meanwhile, let go by the test, completes.
//! - 6: the tripwire: every poison left on the run's path (`host/contained_task.rs`), by function
//!   and by what it poisons with, and why it is the Runtime's (or left for a later slice).
//!
//! Fix round 1 (the coordinator's revision of 12-10):
//! - U1: a host package run that meets no breach issues no identifier for it: every identifier
//!   issued between its start and its execution is in the ledger.
//! - U3: a breach whose warning the ledger refuses stops the Runtime with that refusal at once:
//!   the refusal, not the breach, answers the run's later requests, and no terminal is written.
//! - U6: a scheduled run that breaches starts no recovery ladder, though a trigger item names its
//!   code by a prefix.
//!
//! REC-CONTENT (the coordinator's ruling of 12-10): a record of a run's own path whose content the
//! ledger's check refuses is a breach of that run, with the check's own code; the write and what
//! follows it stay the Runtime's.
//! - 1 to 3: on a real run's run object, a recognition started with no candidate page, a
//!   recognition completed with a target outside its frame and a step ended on an empty page: the
//!   run fails alone with the check's code, the first record of each pair stays in the ledger, and
//!   runtime-client's run status read (its selection of the run's records, which holds no
//!   recognition record) folds what it selects with no anomaly. No read of the run's evidence is
//!   tested.
//! - 4: end to end, a device whose geometry reports insets that leave no safe area (no device
//!   backend reports insets in production; the value only makes a geometry record the check
//!   refuses): the run fails alone while a run of another instance goes on and completes.
//! - 5 and 6 are `gate_373_nav5`'s (a navigation's entry fact) and `gate_463_u1`'s (a linear
//!   failure's detail, written after the run's terminal).
//! - 7: a write the ledger refuses on the same exit still stops the Runtime; 8: a draft refused for
//!   what is not its content (the clock's zero, on the run's own thread only) is answered as the
//!   Runtime's failure, and stops the Runtime at the request door; 9: the tripwire of the check's
//!   family and the table of what is not a record's content.
//! - 10 (since 0.12.200): the end of the run of test 2 names the target its recognition was refused
//!   for, its region and the frame's size.
//!
//! REC-CONTENT fix round 1 (the coordinator's revision of 12-10), in `gate_463_u1`: test 6 on a
//! scheduled run (W1), a failure after the detail's record was written (W2), and test 1 on a
//! scheduled run (W6). Test 5 (an entry fact) has no scheduled run: the navigation tests' scheduled
//! fixture runs the same package as the instance's startup package in a switch before the run.
//!
//! Row 5 (a refused ledger write on the same path still stops the Runtime) is
//! `gate_403::gate_a_ledger_writer_failure_still_ends_the_whole_runtime`. The fixture is
//! `gate_press_seed`'s press package on a fake device and, for the scheduled run, the ladder
//! fixture of `instance_workers`. Every alias and package is neutral; nothing sleeps, and
//! `GATE_WAIT` only bounds a broken run.

use super::gate_369_s6c::send;
use super::gate_387_d1c::ladder_manifest;
use super::gate_press_seed::{ALIAS, assert_completed, press_package, show_from};
use super::instance_workers::{admit_ladder_run, all_events, ladder_setup, phases};
use super::*;
use crate::codes::{HostCode, HostLocation};
use crate::host::AnsweredForTest;
use actingcommand_contract::codes::{SanitizationCode, SharedCode};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::page_projection::Rect as PageRect;
use actingcommand_contract::{
    ActionId, CaptureInsets, LeasePayload, OCR_FIELDS_REPORT_SCHEMA, OcrFieldsDeclaration,
    OcrFieldsLimits, OcrFieldsMode, OcrFieldsReport, RecognitionCandidateScore,
    RecognitionCandidateScores, RecognizedTarget, RecognizedTargetRole, RunFact, RunFold,
    RuntimeLifecyclePhase, RuntimePayload,
};
use actingcommand_execution_kernel::{
    ContainedTaskGuardOutcome, ContainedTaskTrace, StabilityTerminalReason,
};
use actingcommand_scheduler::ClaimKind;
use serde_json::json;
use std::sync::Mutex;
use std::sync::mpsc;

/// A second instance, whose run goes on while the first one's breaches.
const OTHER: &str = "neutral.other";
pub(super) const BREACH_WARNING: &str = "contained_task_breach_contained";
/// The ledger's refusal of a breach warning the tests inject (U3).
const REFUSED_WARNING: &str = "run_breach_warning_injected_refusal";
/// How long a test waits for a run to reach a point; a bound, not a sleep.
const GATE_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The daemon's log, as actingd's reporter writes it: the warnings the host records.
#[derive(Default)]
pub(super) struct DaemonLog {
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
    pub(super) fn breaches(&self) -> Vec<Outcome> {
        self.warned(BREACH_WARNING)
    }

    /// The warnings of `code` handed to the log so far.
    pub(super) fn warned(&self, code: &str) -> Vec<Outcome> {
        self.warnings
            .lock()
            .expect("daemon log")
            .iter()
            .filter(|outcome| outcome.code().as_str() == code)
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
pub(super) fn recorded_breaches(host: &RuntimeHost) -> Vec<(EventSeverity, Outcome)> {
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
        (
            answer.code.as_str(),
            answer.poison_runtime,
            answer.fatal,
            answer
                .evidence
                .as_ref()
                .map(|(evidence, severe)| (evidence.as_str(), *severe)),
            answer.global,
            answer.breach,
        ),
        (code, false, false, Some((code, false)), false, true),
        "{answer:?}"
    );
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
        // B6: a recognition started while the one before it is open. Each record holds what the
        // ledger's content check takes (a candidate page), so the second meets B6's own check.
        Group {
            name: "B6",
            code: "contained_task_recognition_state_invalid",
            send: |run| {
                let started = || ContainedTaskTrace::RecognitionStarted {
                    candidate_pages: vec!["neutral/shop".to_owned()],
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
        // B12: a post-admission OCR report with no frame captured (a fields report: an observation
        // has no constructor outside the kernel, and both meet the same check of the run's frame).
        Group {
            name: "B12",
            code: "contained_task_post_admission_ocr_frame_missing",
            send: |run| {
                vec![run.record(ContainedTaskTrace::PostAdmissionOcrFields {
                    report: OcrFieldsReport {
                        schema_version: OCR_FIELDS_REPORT_SCHEMA.to_owned(),
                        declaration: OcrFieldsDeclaration {
                            mode: OcrFieldsMode::FieldsV1,
                            page_ids: vec!["neutral/shop".to_owned()],
                            fields: Vec::new(),
                            limits: OcrFieldsLimits {
                                max_frames: 1,
                                max_items: 1,
                                max_string_bytes: 1,
                                max_total_bytes: 1,
                                max_truth_entries: 1,
                            },
                            outcome_key: "neutral.fields".to_owned(),
                        },
                        frames_collected: 0,
                        items_collected: 0,
                        total_observed_utf8_bytes: 0,
                        records: Vec::new(),
                        failure: None,
                    },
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

/// Runs `breached` while a direct run of the press package on the instance `alias`, whose device is
/// `other`, is held at its first frame, then lets that run go on; the other run's receipt. The
/// other run was held for as long as `breached` ran: it is let go by the test, not by its bound.
fn while_other_runs<T>(
    host: &RuntimeHost,
    (alias, other): (&str, &FakeState),
    package: &Path,
    breached: impl FnOnce() -> T,
) -> (T, RuntimeReceipt) {
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (proceed_tx, proceed) = mpsc::channel::<()>();
    let (released_tx, released) = mpsc::channel::<bool>();
    *other.capture_hook.lock().expect("capture hook") = Some(Box::new(move || {
        let _ = entered_tx.send(());
        let _ = released_tx.send(proceed.recv_timeout(GATE_WAIT).is_ok());
    }));
    std::thread::scope(|scope| {
        let running = scope.spawn(|| run_on(host, alias, package, 4_499));
        entered
            .recv_timeout(GATE_WAIT)
            .expect("the other instance's run took its first frame");
        let result = breached();
        proceed_tx.send(()).expect("the other run goes on");
        let other_receipt = running.join().expect("the other run's thread");
        assert_eq!(
            released.recv_timeout(GATE_WAIT),
            Ok(true),
            "the other run was held while the breached run ran, and the test let it go"
        );
        (result, other_receipt)
    })
}

/// A fake device that shows the ladder fixture package's home until the run's tap, its terminal
/// page after it.
fn finalizing_device() -> Arc<FakeState> {
    let device = Arc::new(FakeState::default());
    device.physical_task_geometry.store(true, Ordering::Release);
    device
        .transition_capture_after_inputs
        .store(1, Ordering::Release);
    device
}

/// The result of every `Finalizing` intent of the run `run_id`, in ledger order.
fn finalizing_intents(host: &RuntimeHost, run_id: RunId) -> Vec<TaskOutcome> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::TaskTerminalIntent),
        run_id: Some(run_id),
        ..EventQuery::default()
    })
    .expect("task.terminal_intent records")
    .into_iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Task(TaskPayload::Semantic(semantic)) => match semantic.fact() {
            TaskSemanticFact::Finalizing { task_result } => Some(*task_result),
            _ => None,
        },
        _ => None,
    })
    .collect()
}

/// The scheduled run of the ladder fixture's `request` on `POLICY_INSTANCE_ALIAS`, on the pending
/// catalog and facts that name both instances of the policy (as `policy_admission`'s two-instance
/// runs): the catalog activated, the policy evaluated once, its dispatch of `fixture.observe` on
/// that instance approved and admitted.
fn admit_two_instance_run(
    host: &RuntimeHost,
    request: &ContainedTaskRequest,
) -> Box<PolicyRunContext> {
    host.activate_policy_catalog(&pending_policy_sources(1))
        .expect("activate the two-instance catalog");
    let cycle = host
        .evaluate_policy_cycle_with_test_inputs(
            &pending_policy_facts(),
            &pending_policy_resources(),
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
        .find(|intent| {
            intent.task_id == "fixture.observe" && intent.instance_id == POLICY_INSTANCE_ALIAS
        })
        .unwrap_or_else(|| panic!("a dispatch on the scheduled instance: {evaluation:#?}"))
        .clone();
    let reasons = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("dispatch reason chain")
        .clone();
    record_policy_approval(host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &reasons, &policy_context(host, &intent), request)
        .expect("policy admission")
    else {
        panic!("expected a policy run context")
    };
    context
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

    let (failed, other_receipt) = while_other_runs(&host, (OTHER, &other), &package, || {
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

/// The ruling's test 4, a scheduled run: on the ladder fixture (its startup package taken off, so
/// no switch runs before the run) with a second instance of the policy (`POLICY_INSTANCE_ALIAS_B`,
/// the pending facts' second instance, so that the policy trusts both registered instances), the
/// policy's run of its package reaches its `Finalizing`, which finds one step still open. The
/// daemon-start preparation of a physical instance runs and ends within `RuntimeHost::start`
/// (`prepare_physical_instances_on_start`), so the policy admits the run at once, as
/// `instance_workers`' ladder fixture does. While a direct run of the second instance is held at its
/// first frame, the scheduled run fails with `contained_task_finalizing_state_invalid`, not fatal;
/// it reached its `Finalizing`: its run holds one `Finalizing` intent, a failure (its own was
/// refused, its failure terminal wrote this one); its one `task.failed` carries the code, not
/// severe; its lease is released once; the Runtime is not latched; one warning in the ledger and in
/// the daemon's log. The other run then completes, and a direct run of the same instance completes.
#[test]
fn run_scope_4_a_scheduled_run_that_breaches_at_its_finalizing_ends_alone() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press.zip");
    fs::write(&package, press_package()).expect("write the package");
    let (host_config, request) = ladder_setup(root.path());
    let (scheduled, second) = (instance_id(), instance_id());
    let device = finalizing_device();
    let other = press_device();
    let log = Arc::new(DaemonLog::default());
    let host = RuntimeHost::start(
        host_config
            .with_startup_packages(BTreeMap::new())
            .with_policy_inputs(PolicyInputSnapshot::new(
                pending_policy_facts(),
                pending_policy_resources(),
            ))
            .with_daemon_reporter(log.clone()),
        Arc::new(FakeProvider::from_entries([
            (
                POLICY_INSTANCE_ALIAS.to_owned(),
                scheduled,
                Arc::clone(&device),
            ),
            (
                POLICY_INSTANCE_ALIAS_B.to_owned(),
                second,
                Arc::clone(&other),
            ),
        ])),
    )
    .expect("runtime host");
    let context = admit_two_instance_run(&host, &request);
    host.open_step_at_finalizing_for_test()
        .expect("the finalizing finds a step open");

    let (failed, other_receipt) =
        while_other_runs(&host, (POLICY_INSTANCE_ALIAS_B, &other), &package, || {
            host.run_scheduled_contained_task(&context, &request)
                .expect_err("the scheduled run fails")
        });

    assert_eq!(failed.code(), "contained_task_finalizing_state_invalid");
    assert!(!failed.is_fatal());
    assert_eq!(
        finalizing_intents(&host, context.run_id()),
        vec![TaskOutcome::Failure],
        "the run reached its Finalizing"
    );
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
    // A direct run binds no recovery package (the scheduled request's binding has no use in one,
    // `contained_task_recovery_binding_unused`), so the same package is run by its path alone.
    let next = run_on(
        &host,
        POLICY_INSTANCE_ALIAS,
        &root.path().join("physical-scheduled-task.zip"),
        4_502,
    );
    assert_eq!(next.state(), RuntimeReceiptState::Completed, "{next:?}");
    assert_eq!(recorded_breaches(&host).len(), 1, "nothing more told");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// The issuer's namespace (its 16 hex digits) and the sequence number of an identifier it issued.
fn issued(id: &ActionId) -> (String, u64) {
    let text = serde_json::to_value(id).expect("an identifier's text");
    let hex = text
        .as_str()
        .and_then(|text| text.strip_prefix("action_"))
        .expect("an action identifier");
    let (namespace, sequence) = hex.split_at(16);
    (
        namespace.to_owned(),
        u64::from_str_radix(sequence, 16).expect("its sequence number"),
    )
}

/// Fix round 1, U1: a host package run that meets no breach issues no identifier for one. While the
/// test watches the identifiers a host package run issues between its start and its execution
/// (`RuntimeHost::watch_held_package_identifiers_for_test`), a startup package's run on a held
/// claim completes, and every identifier issued between the two the run issued for the test is in
/// a record of the ledger: none was issued for a breach the run never met (before this round, the
/// run issued a request, a correlation and an action for its breach links at every start, and
/// the ledger never saw them).
#[test]
fn run_scope_u1_a_host_package_run_without_a_breach_issues_no_identifier_for_one() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("host-package.zip");
    fs::write(&package, neutral_contained_task_package(true)).expect("write the package");
    let device = Arc::new(FakeState::default());
    device.physical_task_geometry.store(true, Ordering::Release);
    device
        .transition_capture_after_input
        .store(true, Ordering::Release);
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(FakeProvider::one(ALIAS, instance_id(), Arc::clone(&device))),
    )
    .expect("runtime host");
    host.watch_held_package_identifiers_for_test()
        .expect("watch the host package runs");

    let (_claim, result) = host
        .run_package_on_held_claim_for_test(
            ALIAS,
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        )
        .expect("the host package run");

    assert!(
        matches!(
            result,
            Ok(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        ),
        "{result:?}"
    );
    let windows = host
        .held_package_identifier_windows_for_test()
        .expect("the host package runs' identifiers");
    let [(entered, left)] = windows.as_slice() else {
        panic!("one host package run: {} windows", windows.len())
    };
    let (namespace, first) = issued(entered);
    let (left_namespace, last) = issued(left);
    assert_eq!(namespace, left_namespace, "one issuer");
    assert!(first < last, "{first} {last}");
    let ledger = all_events(&host)
        .iter()
        .map(|event| serde_json::to_string(event).expect("a record's text"))
        .collect::<Vec<_>>();
    let unrecorded = (first + 1..last)
        .filter(|sequence| {
            let hex = format!("{namespace}{sequence:016x}");
            !ledger.iter().any(|record| record.contains(&hex))
        })
        .collect::<Vec<_>>();
    assert!(
        unrecorded.is_empty(),
        "issued between {first} and {last} and in no record: {unrecorded:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// Fix round 1, U3: a breach whose warning the ledger refuses stops the Runtime with that refusal,
/// at once. On the run object of a direct run, with the next breach warning refused: the breach (a
/// capture's completion with no frame) is answered with the refusal, poisoning, fatal, `Global`
/// at the run's instance, no breach; a capture after it is answered with the same refusal, not
/// with the breach, and the device takes no frame. The run ends with the refusal, fatal, and the
/// Runtime is latched with it; the run wrote no terminal (the breach never reached one), and no
/// breach warning is in the ledger or the daemon's log.
#[test]
fn run_scope_u3_a_refused_breach_warning_stops_the_runtime_at_once() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press.zip");
    fs::write(&package, press_package()).expect("write the package");
    let (first, second) = (instance_id(), instance_id());
    let (device, other) = (press_device(), press_device());
    let log = Arc::new(DaemonLog::default());
    let host = press_host(&root, &log, (first, &device), (second, &other));
    host.refuse_next_breach_warning_for_test()
        .expect("refuse the next breach warning");

    let answers = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&answers);
    let seen = Arc::clone(&device);
    host.before_run_kernel_for_test(ALIAS, move |run| {
        let breach = run.record(ContainedTaskTrace::CaptureCompleted {
            width: 2,
            height: 1,
        });
        let captures = seen.capture_count.load(Ordering::Acquire);
        let later = run.capture();
        let unchanged = seen.capture_count.load(Ordering::Acquire) == captures;
        *kept.lock().expect("the answers") = vec![(breach, later, unchanged)];
    })
    .expect("the run object hook");
    let receipt = run_on(&host, ALIAS, &package, 4_601);

    let answers = answers.lock().expect("the answers").clone();
    let [(breach, later, unchanged)] = answers.as_slice() else {
        panic!("the hook ran once: {answers:?}")
    };
    let refusal = breach.clone().expect_err("the breach");
    assert_eq!(
        (
            refusal.code.as_str(),
            refusal.poison_runtime,
            refusal.fatal,
            refusal.global,
            refusal.breach,
        ),
        (REFUSED_WARNING, true, true, true, false),
        "{refusal:?}"
    );
    assert_eq!(
        later.as_ref().expect_err("refused"),
        &refusal,
        "the refusal answers, not the breach"
    );
    assert!(*unchanged, "no frame after the refusal");
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert!(
        receipt.error_projection().expect("the run's failure").fatal,
        "{receipt:?}"
    );
    assert_eq!(
        host.fatal_error()
            .expect("runtime health")
            .expect("the Runtime latched")
            .code(),
        REFUSED_WARNING
    );
    assert!(failed_terminals(&host, first).is_empty(), "no terminal");
    assert!(
        recorded_breaches(&host).is_empty(),
        "the warning was refused"
    );
    assert!(log.breaches().is_empty(), "the warning was refused");
    assert!(host.close().is_err(), "the Runtime stopped");
}

/// Fix round 1, U6: a scheduled run that breaches starts no recovery ladder. On the ladder fixture
/// (its startup package taken off) whose configuration names the breach's code by a prefix in a
/// task-stage trigger item (`contained_task_finalizing*`), the policy's run of its package meets an
/// open step at its `Finalizing`: it ends failed with `contained_task_finalizing_state_invalid`, its
/// lease released once and handed to no ladder; no ladder starts, is suppressed or ends, and none
/// holds or waits for the instance; the Runtime is not latched.
#[test]
fn run_scope_u6_a_breach_starts_no_ladder_though_a_trigger_names_its_code() {
    let root = TempDir::new().expect("tempdir");
    let (host_config, request) = ladder_setup(root.path());
    let device = finalizing_device();
    let host = RuntimeHost::start(
        host_config
            .with_startup_packages(BTreeMap::new())
            .with_config_manifest(ladder_manifest(json!({"triggers": [{
                "id": "breach_by_prefix",
                "stages": ["task"],
                "codes": ["contained_task_finalizing*"]
            }]}))),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&device),
        )),
    )
    .expect("runtime host");
    let context = admit_ladder_run(&host, &request);
    host.open_step_at_finalizing_for_test()
        .expect("the finalizing finds a step open");

    let failed = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails");

    assert_eq!(failed.code(), "contained_task_finalizing_state_invalid");
    assert!(!failed.is_fatal());
    let run_lease = context.lease_token().lease_id();
    assert_eq!(releases(&host, run_lease), 1, "the run's lease ends once");
    let events = all_events(&host);
    assert!(
        !events.iter().any(|event| matches!(
            event.payload(),
            EventPayload::Lease(LeasePayload::Transferred(transfer))
                if transfer.from_lease_id() == run_lease
        )),
        "the run's lease end hands its key to no ladder"
    );
    let ladders = phases(&events)
        .into_iter()
        .filter(|(_, phase)| {
            matches!(
                phase,
                RuntimeLifecyclePhase::RecoveryLadderStarted { .. }
                    | RuntimeLifecyclePhase::RecoveryLadderSuppressed { .. }
                    | RuntimeLifecyclePhase::RecoveryLadderFinished { .. }
            )
        })
        .count();
    assert_eq!(ladders, 0, "no ladder");
    let (holder, queued) = host
        .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
        .expect("instance claims");
    assert_ne!(holder, Some(ClaimKind::Ladder));
    assert!(!queued.contains(&ClaimKind::Ladder), "{queued:?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// ---- REC-CONTENT (the coordinator's ruling of 12-10; `contracts/runtime-outcomes.md`, "A breach
// of one run's own account"): a record of a run's own path whose content the ledger's check refuses
// fails only that run, with the check's own code.

/// The content check's codes the tests meet.
const CANDIDATE_PAGES_REFUSED: &str = "invalid_task_candidate_pages";
const TARGETS_REFUSED: &str = "invalid_task_recognition_targets";
const LABEL_REFUSED: &str = "invalid_task_semantic_label";
const INSETS_REFUSED: &str = "invalid_sanitized_payload";
const NO_TIME: &str = "invalid_timestamp";
/// The ledger's write failure test 7 injects.
const WRITE_FAILED: &str = "run_record_write_injected_failure";

/// Every record of the run whose `task.failed` is the last one of `instance`, in ledger order.
fn last_failed_run(host: &RuntimeHost, instance: InstanceId) -> Vec<PersistedEvent> {
    let terminals = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::TaskFailed),
            ..EventQuery::default()
        })
        .expect("task.failed records")
        .into_iter()
        .filter(|event| event.links().instance_id() == Some(&instance))
        .collect::<Vec<_>>();
    let terminal = terminals.last().expect("the run's terminal");
    host.query_persisted_events_for_test(EventQuery {
        run_id: Some(*terminal.links().run_id().expect("a terminal's run")),
        ..EventQuery::default()
    })
    .expect("the run's records")
}

/// The event types of `records`, in order.
fn event_types(records: &[PersistedEvent]) -> Vec<EventType> {
    records.iter().map(PersistedEvent::event_type).collect()
}

/// The record types runtime-client's run status read selects of a run's request (its
/// `RUN_STATUS_EVENT_TYPES`).
const RUN_STATUS_EVENT_TYPES: [EventType; 17] = [
    EventType::CliCommand,
    EventType::UiAction,
    EventType::LabRequest,
    EventType::CommandReceived,
    EventType::TaskRequested,
    EventType::TaskStarted,
    EventType::TaskGeometryObserved,
    EventType::TaskEntryPreflight,
    EventType::TaskStepStarted,
    EventType::TaskStepFinished,
    EventType::TaskTerminalIntent,
    EventType::TaskCompleted,
    EventType::TaskFailed,
    EventType::TaskCancelled,
    EventType::TaskTerminalRejected,
    EventType::LeaseReleased,
    EventType::LeaseExpired,
];

/// The run status read of the run whose records are `records`, as runtime-client reads it: the
/// records of the run's request of the types it selects (`RUN_STATUS_EVENT_TYPES`, no recognition
/// record among them, so not the first record a refused pair left), folded by `RunFold` in ledger
/// order. No anomaly after any record, the run's links one value each, and its one terminal a
/// failure of `code`. It reads none of the run's evidence.
#[track_caller]
fn assert_read_back(host: &RuntimeHost, records: &[PersistedEvent], code: &str) {
    let request_id = *records
        .iter()
        .find(|event| event.event_type() == EventType::TaskFailed)
        .and_then(|event| event.links().request_id())
        .expect("the run's request");
    let selected = host
        .query_persisted_events_for_test(EventQuery {
            request_id: Some(request_id),
            event_types: RUN_STATUS_EVENT_TYPES.to_vec(),
            ..EventQuery::default()
        })
        .expect("the run status read's records");
    assert!(!selected.is_empty());
    let mut fold = RunFold::new();
    for event in &selected {
        let semantic = match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => Some(payload.fact()),
            _ => None,
        };
        fold.fold(RunFact {
            sequence: event.sequence(),
            event_id: *event.event_id(),
            timestamp_unix_ms: event.timestamp_unix_ms(),
            event_type: event.event_type(),
            source: event.origin().source(),
            links: event.links(),
            semantic,
        });
        assert_eq!(fold.anomaly_found(), None, "{:?}", event.event_type());
    }
    assert!(fold.links().is_ok(), "the run's links are one value each");
    let (terminal, _) = fold.terminal().expect("the run's one terminal");
    assert_eq!(
        (
            terminal.outcome,
            terminal
                .failure_code
                .as_ref()
                .map(|failure| failure.as_str())
        ),
        (TaskOutcome::Failure, Some(code))
    );
}

/// The ruling's tests 1 to 3: on the run object of a direct run of `ALIAS`, `requests` end with a
/// record the ledger's content check refuses with `code`. Every request before the last is
/// answered; the last is the run's breach of `code` (poisoning nothing, not fatal, its own task
/// failure evidence not severe, not `Global`). The run is `Failed` with `code`, not fatal; its one
/// `task.failed` carries it, not severe; its lease is released once; nothing is latched; one
/// warning in the ledger and in the daemon's log, its `failure_code` the code. The run's records
/// hold `kept`, the pair's first record, and no `refused`; runtime-client's run status read folds
/// the records it selects of the run (not `kept`, for a recognition) with no anomaly to the failed
/// terminal. The next direct run of the same instance completes.
fn refused_record_fails_only_its_run(
    requests: fn(&mut crate::host::RunObjectForTest<'_, '_>) -> Vec<Result<(), AnsweredForTest>>,
    code: &str,
    (kept, refused): (EventType, EventType),
) {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press.zip");
    fs::write(&package, press_package()).expect("write the package");
    let (first, second) = (instance_id(), instance_id());
    let (device, other) = (press_device(), press_device());
    let log = Arc::new(DaemonLog::default());
    let host = press_host(&root, &log, (first, &device), (second, &other));
    let answers = Arc::new(Mutex::new(Vec::new()));
    let kept_answers = Arc::clone(&answers);
    host.before_run_kernel_for_test(ALIAS, move |run| {
        *kept_answers.lock().expect("the answers") = requests(run);
    })
    .expect("the run object hook");
    let receipt = run_on(&host, ALIAS, &package, 4_701);

    let answers = answers.lock().expect("the answers").clone();
    let (last, before) = answers.split_last().expect("one request at least");
    assert!(before.iter().all(Result::is_ok), "{answers:?}");
    assert_breach(last.as_ref().expect_err("the refused record"), code);
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert_eq!(receipt.outcome().code().as_str(), code, "{receipt:?}");
    assert!(
        !receipt.error_projection().expect("the run's failure").fatal,
        "{receipt:?}"
    );
    let terminals = failed_terminals(&host, first);
    let [(terminal_code, severe, lease)] = terminals.as_slice() else {
        panic!("one terminal: {terminals:?}")
    };
    assert_eq!((terminal_code.as_str(), *severe), (code, false));
    assert_eq!(releases(&host, *lease), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    let recorded = recorded_breaches(&host);
    let [(severity, warning)] = recorded.as_slice() else {
        panic!("one warning: {recorded:?}")
    };
    assert_eq!(*severity, EventSeverity::Warning);
    assert_eq!(warning.value("failure_code"), Some(&json!(code)));
    assert_eq!(log.breaches().len(), 1);
    let records = last_failed_run(&host, first);
    let types = event_types(&records);
    assert!(types.contains(&kept), "{types:?}");
    assert!(!types.contains(&refused), "{types:?}");
    assert_read_back(&host, &records, code);

    show_from(&device, device.input_count.load(Ordering::Acquire));
    assert_completed(&run_on(&host, ALIAS, &package, 4_702));
    assert_eq!(recorded_breaches(&host).len(), 1, "nothing more told");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// The ruling's test 1: a recognition started on a frame with no candidate page
/// (`invalid_task_candidate_pages`, the case `run_scope_1`'s B6 group keeps clear of): its
/// `recognition.requested` stays in the ledger, its `task.recognition_started` was not written.
#[test]
fn rec_content_1_a_recognition_start_the_content_check_refuses_fails_only_its_run() {
    refused_record_fails_only_its_run(
        |run| {
            vec![
                run.capture(),
                run.record(ContainedTaskTrace::RecognitionStarted {
                    candidate_pages: Vec::new(),
                    width: 2,
                    height: 1,
                }),
            ]
        },
        CANDIDATE_PAGES_REFUSED,
        (
            EventType::RecognitionRequested,
            EventType::TaskRecognitionStarted,
        ),
    );
}

/// A recognition completed with the target `page/shop` whose region (1, 0, 2, 1) leaves its 2 x 1
/// frame.
fn target_outside_its_frame(
    run: &mut crate::host::RunObjectForTest<'_, '_>,
) -> Vec<Result<(), AnsweredForTest>> {
    vec![
        run.capture(),
        run.record(ContainedTaskTrace::RecognitionStarted {
            candidate_pages: vec!["neutral/shop".to_owned()],
            width: 2,
            height: 1,
        }),
        run.record(ContainedTaskTrace::RecognitionCompleted {
            candidate_pages: vec!["neutral/shop".to_owned()],
            page_label: None,
            width: 2,
            height: 1,
            targets: vec![RecognizedTarget {
                target_id: "page/shop".to_owned(),
                role: RecognizedTargetRole::Required,
                passed: false,
                region: Some(PageRect {
                    x: 1,
                    y: 0,
                    width: 2,
                    height: 1,
                }),
            }],
            candidate_scores: Box::new(RecognitionCandidateScores {
                pages: vec![RecognitionCandidateScore {
                    page_id: "neutral/shop".to_owned(),
                    passed: false,
                    best_score_milli: None,
                    first_failed_target_id: None,
                }],
                omitted: 0,
            }),
        }),
    ]
}

/// The ruling's test 2: a recognition completed with a target whose region leaves its 2 x 1 frame
/// (`invalid_task_recognition_targets`): its `recognition.completed` stays in the ledger, its
/// `task.recognition_completed` was not written.
#[test]
fn rec_content_2_a_recognition_end_the_content_check_refuses_fails_only_its_run() {
    refused_record_fails_only_its_run(
        target_outside_its_frame,
        TARGETS_REFUSED,
        (
            EventType::RecognitionCompleted,
            EventType::TaskRecognitionCompleted,
        ),
    );
}

/// Since 0.12.200: the end of the run of test 2 says which target it was and why. Its receipt and
/// its `task.failed` both carry, beside the code and the record's operation, the target's id, its
/// region (1, 0, 2, 1) and the frame's size (2 x 1).
#[test]
fn rec_content_10_the_runs_end_names_the_target_its_recognition_was_refused_for() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press.zip");
    fs::write(&package, press_package()).expect("write the package");
    let (first, second) = (instance_id(), instance_id());
    let (device, other) = (press_device(), press_device());
    let log = Arc::new(DaemonLog::default());
    let host = press_host(&root, &log, (first, &device), (second, &other));
    host.before_run_kernel_for_test(ALIAS, |run| {
        target_outside_its_frame(run);
    })
    .expect("the run object hook");

    let receipt = run_on(&host, ALIAS, &package, 4_951);

    let terminal = last_failed_run(&host, first)
        .iter()
        .find_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::TerminalCommitted {
                    outcome: Some(outcome),
                    ..
                } => Some(outcome.clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("the run's failed terminal");
    for (case, outcome) in [
        ("the receipt", receipt.outcome()),
        ("the terminal", &terminal),
    ] {
        assert_eq!(outcome.code().as_str(), TARGETS_REFUSED, "{case}");
        for (key, value) in [
            ("operation", json!("run_contained_task")),
            ("target_id", json!("page/shop")),
            ("box_x", json!(1)),
            ("box_y", json!(0)),
            ("box_width", json!(2)),
            ("box_height", json!(1)),
            ("frame_width", json!(2)),
            ("frame_height", json!(1)),
        ] {
            assert_eq!(outcome.value(key), Some(&value), "{case}: {key}");
        }
    }
    host.close().expect("close the host");
}

/// The ruling's test 3: a step ended on an empty page (`invalid_task_semantic_label`): its
/// `task.step_started` stays in the ledger, its `task.step_finished` was not written.
#[test]
fn rec_content_3_a_step_end_the_content_check_refuses_fails_only_its_run() {
    refused_record_fails_only_its_run(
        |run| {
            vec![
                run.record(step_started(0, "open")),
                run.record(ContainedTaskTrace::StepFinished {
                    step_index: 0,
                    operation_label: "open".to_owned(),
                    page_label: String::new(),
                    phase: None,
                }),
            ]
        },
        LABEL_REFUSED,
        (EventType::TaskStepStarted, EventType::TaskStepFinished),
    );
}

/// The ruling's test 4: the device of `ALIAS` reports a geometry whose insets (one pixel each side
/// of a 2-pixel-wide display) leave no safe area, which the content check refuses in the run's
/// geometry record (`invalid_sanitized_payload`). No device backend reports insets in production
/// (they come only from the declaration files, checked when read): the fake device's value only
/// makes a geometry record the check refuses; the one production can meet is an iOS handset's
/// geometry whose sources disagree. While a direct run of `OTHER` is held at its
/// first frame, the run of `ALIAS` is `Failed` with that code, not fatal, at its first capture and
/// before any input; its one `task.failed` carries it, not severe; its lease is released once; no
/// geometry record of it is in the ledger; nothing is latched; one warning in the ledger and in the
/// daemon's log. The other run then completes.
#[test]
fn rec_content_4_a_device_geometry_the_content_check_refuses_fails_only_its_run() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press.zip");
    fs::write(&package, press_package()).expect("write the package");
    let (first, second) = (instance_id(), instance_id());
    let (device, other) = (press_device(), press_device());
    *device
        .physical_task_safe_insets
        .lock()
        .expect("fake physical task safe insets") = Some(CaptureInsets {
        left: 1,
        top: 0,
        right: 1,
        bottom: 0,
    });
    let log = Arc::new(DaemonLog::default());
    let host = press_host(&root, &log, (first, &device), (second, &other));

    let (failed, other_receipt) = while_other_runs(&host, (OTHER, &other), &package, || {
        run_on(&host, ALIAS, &package, 4_801)
    });

    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    assert_eq!(failed.outcome().code().as_str(), INSETS_REFUSED);
    assert!(!failed.error_projection().expect("the failure").fatal);
    let terminals = failed_terminals(&host, first);
    let [(code, severe, lease)] = terminals.as_slice() else {
        panic!("one terminal: {terminals:?}")
    };
    assert_eq!((code.as_str(), *severe), (INSETS_REFUSED, false));
    assert_eq!(releases(&host, *lease), 1);
    assert!(
        !event_types(&last_failed_run(&host, first)).contains(&EventType::TaskGeometryObserved),
        "the refused geometry is not in the ledger"
    );
    assert_eq!(device.input_count.load(Ordering::Acquire), 0, "no input");
    assert!(host.fatal_error().expect("runtime health").is_none());
    let recorded = recorded_breaches(&host);
    let [(_, warning)] = recorded.as_slice() else {
        panic!("one warning: {recorded:?}")
    };
    assert_eq!(warning.value("failure_code"), Some(&json!(INSETS_REFUSED)));
    assert_eq!(log.breaches().len(), 1);
    assert_completed(&other_receipt);
    assert!(failed_terminals(&host, second).is_empty());
    host.close().expect("close the host");
}

/// The ruling's test 7: on the same exit, a write the ledger refuses still stops the Runtime. The
/// ledger's write of the run's first `task.step_started` fails after its draft passed the content
/// check (`RuntimeHost::fail_next_record_write_for_test`, a writer's `ledger_failure`): the direct
/// run's receipt is `Failed` and fatal, the Runtime latched with that failure; no
/// `task.step_started` is in the ledger, the device took no input, and no breach is told.
/// `gate_403::gate_a_ledger_writer_failure_still_ends_the_whole_runtime` pins the same, unchanged,
/// for a record of the capture pipeline.
#[test]
fn rec_content_7_a_write_the_ledger_refuses_on_the_run_exit_still_stops_the_runtime() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press.zip");
    fs::write(&package, press_package()).expect("write the package");
    let (first, second) = (instance_id(), instance_id());
    let (device, other) = (press_device(), press_device());
    let log = Arc::new(DaemonLog::default());
    let host = press_host(&root, &log, (first, &device), (second, &other));
    host.fail_next_record_write_for_test(EventType::TaskStepStarted)
        .expect("fail the next task.step_started write");

    let receipt = run_on(&host, ALIAS, &package, 4_901);

    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert!(
        receipt.error_projection().expect("the run's failure").fatal,
        "{receipt:?}"
    );
    assert_eq!(
        host.fatal_error()
            .expect("runtime health")
            .expect("the whole Runtime ended")
            .code(),
        WRITE_FAILED
    );
    let started = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::TaskStepStarted),
            ..EventQuery::default()
        })
        .expect("task.step_started records");
    assert!(started.is_empty(), "{started:?}");
    assert_eq!(device.input_count.load(Ordering::Acquire), 0, "no input");
    assert!(recorded_breaches(&host).is_empty(), "no breach");
    assert!(log.breaches().is_empty(), "no breach");
    assert!(host.close().is_err(), "the Runtime stopped");
}

/// The ruling's test 8 (the coordinator's revision of 12-10, W7): a draft of the run's record
/// refused for what is not its content stays the Runtime's failure, and the whole Runtime stops on
/// it. The zero is given to one draft at a time and only on the run's own thread
/// (`crate::events::zero_next_draft_time_on_this_thread_for_test`), so no other thread's draft (the
/// sweep's, a sampler's) meets it. On the run object of a direct run of `ALIAS`: first the record
/// of the run's start the test sends is drafted at 0 (`invalid_timestamp`,
/// `crate::events::NOT_RECORD_CONTENT`); its answer poisons the Runtime, fatal and `Global`, and is
/// no breach. The run object keeps no answer of the Runtime's own failure (only a breach is kept
/// for its run), so the test arms the zero once more for the next draft the run itself makes on
/// its thread, before any input: that refusal reaches the request door, as any failure of the run
/// that poisons does. The run's receipt is `Failed` and fatal, the Runtime latched with
/// `invalid_timestamp` at `sanitize_runtime_event`; nothing drafted at 0 is written, the device took
/// no input and no breach is told. Had the code been taken for the record's content, each would
/// have been the run's breach and the Runtime would go on. The other code the ruling names,
/// `fingerprinter_failed`, cannot be met on a run's path: every record of a run carries an empty
/// audit (no account, no device serial), so its draft never asks the fingerprinter.
#[test]
fn rec_content_8_a_draft_the_clock_gave_no_time_stays_the_runtimes() {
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
        crate::events::zero_next_draft_time_on_this_thread_for_test();
        let answer = run.record(ContainedTaskTrace::RunStarted);
        crate::events::zero_next_draft_time_on_this_thread_for_test();
        *kept.lock().expect("the answers") = vec![answer];
    })
    .expect("the run object hook");

    let receipt = run_on(&host, ALIAS, &package, 4_951);

    let answers = answers.lock().expect("the answers").clone();
    let [answer] = answers.as_slice() else {
        panic!("the hook ran once: {answers:?}")
    };
    let refusal = answer.clone().expect_err("the refused draft");
    assert_eq!(
        (
            refusal.code.as_str(),
            refusal.poison_runtime,
            refusal.fatal,
            refusal.global,
            refusal.breach,
        ),
        (NO_TIME, true, true, true, false),
        "{refusal:?}"
    );
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert!(
        receipt.error_projection().expect("the run's failure").fatal,
        "{receipt:?}"
    );
    let latched = host
        .fatal_error()
        .expect("runtime health")
        .expect("the whole Runtime ended");
    assert_eq!(
        (latched.code(), latched.operation()),
        (NO_TIME, crate::events::SANITIZE_RUNTIME_EVENT.as_str())
    );
    assert!(
        all_events(&host)
            .iter()
            .all(|event| event.timestamp_unix_ms() != 0),
        "nothing drafted at 0 was written"
    );
    assert_eq!(device.input_count.load(Ordering::Acquire), 0, "no input");
    assert!(recorded_breaches(&host).is_empty(), "no breach");
    assert!(log.breaches().is_empty(), "no breach");
    assert!(host.close().is_err(), "the Runtime stopped");
}

/// The ruling's test 9, the tripwire of the content check's family: `SanitizationCode` has the 228
/// codes it has had since Workflow #378 (the coordinator's ruling of 12-20) retired four in
/// 0.12.181, and the table of what is not a record's own content
/// (`crate::events::NOT_RECORD_CONTENT`) is the one drawn when it had 232. The four
/// (`invalid_diagnostic_detail_message`, `unsafe_diagnostic_detail_message`,
/// `invalid_diagnostic_detail_sensitivity`, `invalid_policy_text`) were not in the table, and
/// nothing emitted them since ledger revision 3. A code joining or
/// leaving the family fails here until someone says whether it is a record's content. Every code of
/// the family a run's exit meets in a draft's refusal is the record's content (a breach of the run)
/// unless the table names it, and none is once the draft was written (the writer's or the fact
/// store's failure carries another operation). Fix round 1 (the coordinator's revision of 12-10,
/// W8): the check also answers with codes of two other families, the shared one (the capture
/// summary's checks among them) and the runtime contract's (an event query's bounds among them);
/// each of them but `invalid_timestamp` is taken for the record's content too, and this tripwire
/// does not see a code of theirs join the check's answers: the host has no list of the codes the
/// check answers with outside `SanitizationCode`.
#[test]
fn rec_content_9_the_content_check_family_and_what_is_not_a_records_content() {
    assert_eq!(
        SanitizationCode::ALL.len(),
        228,
        "the content check's family changed: say in NOT_RECORD_CONTENT whether each new code is a \
         record's own content"
    );
    let excluded = crate::events::NOT_RECORD_CONTENT
        .iter()
        .map(|code| code.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        excluded,
        [
            "fingerprinter_failed",
            "invalid_fingerprint",
            "artifact_id_issuance_failed",
            "artifact_verification_failed",
            "invalid_artifact_byte_count",
            "invalid_event_query_instance_filter",
            "invalid_event_query_event_type_filter",
            "invalid_event_query_fact_key_filter",
            "invalid_event_query_policy_task_prefix_filter",
            "policy_runtime_budget_exceeded",
            NO_TIME,
        ]
    );
    for code in SanitizationCode::ALL
        .iter()
        .map(|code| code.code())
        .chain([SharedCode::InvalidTimestamp.code()])
    {
        let refused = RuntimeHostError::fatal(
            code,
            crate::events::SANITIZE_RUNTIME_EVENT,
            RuntimeErrorCode::LedgerFailure,
        );
        assert_eq!(
            crate::events::record_content_refusal(&refused).map(|found| found.as_str()),
            (!excluded.contains(&code.as_str())).then_some(code.as_str()),
            "{}",
            code.as_str()
        );
        let written = RuntimeHostError::fatal(
            code,
            HostLocation::AppendRuntimeEvent,
            RuntimeErrorCode::LedgerFailure,
        );
        assert_eq!(
            crate::events::record_content_refusal(&written).map(|found| found.as_str()),
            None,
            "{}",
            code.as_str()
        );
    }
}

/// What a poison left on the run's path is (the ruling's P1 and P6). The tripwire reads the source
/// text; what it does not see (fix round 1, U8):
/// - a poison made by `?` or by `From` (a `RuntimeHostResult` whose error a `?` turns into a
///   `RequestFailure` that poisons) names no constructor in the text, so the table lists none of
///   them;
/// - the last check (no breach code among the poisons) reads the text of each poison only (its
///   token and the whole of its arguments, or an assignment's right side), so a breach code reached
///   through a variable or a helper is not seen there.
///
/// REC-CONTENT (the coordinator's ruling of 12-10): a record of the run's own path whose content
/// the ledger's check refuses (`SanitizationCode`, as `invalid_task_candidate_pages` of a
/// recognition that names no candidate page) is no poison any more: the run's one exit
/// (`append_run_record`, which `append_task` and every record of the run's path take, the entry
/// facts of its layers too) answers it as a breach of the run with the check's own code. The
/// poisons left at that exit, and the content refusals that still stop the Runtime elsewhere, each
/// have their class: [`Kept::NotRecordContent`], [`Kept::RecordWrite`] (the ledger's own rules of
/// a run, C7), [`Kept::FactStore`] (the check of what the fact store writes after the record, C7),
/// [`Kept::TerminalRecord`] (the run's terminal and summary, C7), [`Kept::BreachWarning`] (U3, C7),
/// [`Kept::Artifact`] (an artifact's own record, C7) and [`Kept::Pipeline`] (the pipeline's
/// observation of a written record). Two of the ruling's C7 items share a class with an older
/// failure (fix round 1, W8): an artifact's own record refused by the check is met at the same
/// call as the artifact store's failure ([`Kept::Artifact`]), and the check of what the fact store
/// writes after a record at the same call as the fact store's synchronization
/// ([`Kept::FactStore`]); the tripwire tells sites apart by function and by call only, so a class
/// of their own would name the same sites. The capture's device observations
/// (`append_backend_open_observations`, `append_run_capture_failure_observations`) keep their own
/// exits and stay [`Kept::Ledger`], and so do the lifecycle records after a capture failure and
/// after a failed geometry read (`record_required_failure`, a `?`). The device's own text they
/// carry is cleaned where it is made (NATIVE-DETAIL: `LifecycleNativeDetail::new`, which
/// `bounded` takes), so a control character or a word of a secret in it no longer has them
/// refused; what else the check refuses there stops the Runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kept {
    /// The ledger: a record that cannot be written or read, or what it holds of a run read by a
    /// recovery, a settlement or a cancel.
    Ledger,
    /// REC-CONTENT (C1, C7): the ledger's write of a run's record whose content passed the check:
    /// the writer's failure, or one of the ledger's own rules of a run (`task.operation_capped`
    /// once per run, `task.effect_refused` only after its step's `task.effect_completed`), which
    /// the ledger answers as a failed write. The host checks neither before the write: a run
    /// records its one `task.operation_capped` as its kernel ends it capped, and writes no
    /// `task.effect_refused`. Fix round 1 (W8): also what the same write entry does after the
    /// write, the written record's device diagnostics and its stability count, each failure of
    /// which is latched there.
    RecordWrite,
    /// REC-CONTENT (C2): a draft of a run's record not made (an identifier, the clock), or refused
    /// by the content check for what is not the record's own content
    /// (`crate::events::NOT_RECORD_CONTENT`: the fingerprinter, the clock's zero, the artifact
    /// store, a query).
    NotRecordContent,
    /// REC-CONTENT (C7): the run's terminal (`task.terminal_committed`, `task.terminal_rejected`,
    /// the `Finalizing` its terminal writes, a recovered run's) and its capture summary (its
    /// record, and the record built again at the terminal): a write the ledger refused, or a
    /// record its content check refused. Their members are the host's own or bounded by the run's
    /// admission, no path to such a refusal is known, and a failure terminal in place of a refused
    /// one would need a terminal of its own.
    TerminalRecord,
    /// RUN-SCOPE fix round 1 (U3), REC-CONTENT (C7): the ledger's refusal of the run's breach
    /// warning: a run that cannot tell its breach stops the Runtime, on purpose.
    BreachWarning,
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
    /// REC-CONTENT (C7): also an artifact's own record that the ledger's content check refused
    /// (`artifact_event_sanitize_failed`), whose content is the references and hashes the host
    /// makes.
    Artifact,
    /// The fact store. REC-CONTENT (C7): also its synchronization after a record was written,
    /// whose invalidations are drafted and checked there, the record already in the ledger.
    FactStore,
    /// REC-CONTENT fix round 1 (W8): the pipeline's observation of a written record
    /// (`observe_pipeline_event`): its pairing of a run's records and its capacity, not the
    /// ledger.
    Pipeline,
    /// The kernel's session table.
    Kernel,
    /// C2: a device child not confirmed closed, with no instance to fence.
    Unconfirmed,
    /// A failure handed on as its producer made it; its own scope decides.
    Relayed,
    /// The settlement projection of a terminal (P3: the settlement is not changed).
    Settlement,
    /// P6 C1: the lease the sweep took before the terminal. Since LEASE-GONE (the coordinator's
    /// ruling of 12-10, G1-G3) a running run's lapsed lease is left to it, its end enters its end
    /// phase whenever the scheduler holds its lease, and a run whose lease is gone when its end
    /// begins writes no terminal (fix round 1, V8: a shutdown asked or not). What still meets this:
    /// the terminal of a run whose failure poisons and that did not end at its deadline (such a run
    /// enters no end phase; one that ended at its deadline does, and, fix round 1, V4, its lease
    /// gone, ends with its own poison and the lease's refusal joined to it, before any terminal), a
    /// lease gone after the end phase began while a shutdown is asked, and another refusal of the
    /// lease's position than its absence.
    LeaseSwept,
    /// P6 H1: the policy's own validation of the scheduling context against its dispatch and
    /// catalog. Since CTX (the coordinator's ruling of 12-10, X1) the checks of the context
    /// against the run's request, instance and package refuse only their run.
    PolicyContext,
    /// P6 H4: two terminals or two summaries of one run in the ledger.
    TwoTerminals,
    /// B10 left (fix round 1, U4): a run-ending select record whose own write failed so that it
    /// poisons (the ledger refused it), or whose failure record the ledger refused, while the
    /// kernel returned no failure: the Runtime stops with that record's own failure, the ledger's
    /// refusal, never `contained_task_selection_record_unreturned`, which since U4 only ends its
    /// run (a breach of the run's own account, below the poisons).
    SelectionRecord,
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
    // U3: the ledger's refusal of the run's breach warning, answered to each later request of the
    // run and at its end, before the breach.
    ("breach_gate", "refusal.clone", &[Kept::BreachWarning]),
    ("settle_breach", "refusal.clone", &[Kept::BreachWarning]),
    // REC-CONTENT (C1): the run's one exit for its records. A draft whose own content the check
    // refuses is the run's breach there, no poison; what poisons there is the shared fact write
    // gate, a draft not made or refused for what is not its content (C2), the write (the ledger's
    // own rules of a run among its refusals, C7), the fact store's synchronization after it (its
    // own check of what it writes, C7) and the pipeline's observation of the written record.
    (
        "append_run_record",
        "fact_write_gate_observed",
        &[Kept::SharedState],
    ),
    ("append_run_record", "error", &[Kept::NotRecordContent]),
    (
        "append_run_record",
        "append_sanitized_under_fact_gate",
        &[Kept::RecordWrite],
    ),
    (
        "append_run_record",
        "synchronize_after_append",
        &[Kept::FactStore],
    ),
    ("append_run_record", "observe_appended", &[Kept::Pipeline]),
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
    // SCAN-MEASURED: the scan margin's read, as the step's other keys. The configuration in effect
    // passed its `execution` section's check, which reads the margin within its range, at the
    // start (`EffectiveConfig::check`), at a restore (`restore`, which drops a refused instruction)
    // and at each instruction (`apply`), so the read fails only on the configuration's own lock.
    (
        "step_pacing",
        "scan_measured_margin_milli",
        &[Kept::Configuration],
    ),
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
    // Workflow #522 C3: capture_then owns the guarded capture for both frames,
    // including the proxy step on the requested record (Workflow #501 P2).
    (
        "capture_then",
        "runtime_identifier_error",
        &[Kept::Identifier],
    ),
    (
        "capture_then",
        "append_backend_open_observations",
        &[Kept::Ledger],
    ),
    ("capture_then", "unix_ms_now", &[Kept::Clock]),
    (
        "capture_then",
        "append_run_capture_failure_observations",
        &[Kept::Ledger],
    ),
    (
        "capture_then",
        "finish_capture_failure_while_guarded",
        &[Kept::Unconfirmed],
    ),
    ("capture_then", "runtime_error", &[Kept::Unconfirmed]),
    ("capture_then", "fatal", &[Kept::Unconfirmed]),
    ("touch_keys", "touch_config", &[Kept::Configuration]),
    (
        "touch_candidate",
        "choose_touch_candidate",
        &[Kept::SharedState],
    ),
    ("selection_snapshot", "error", &[Kept::FactStore]),
    // Workflow #501 P2: the body of the run's application effect, `application_effect_for`.
    (
        "application_effect_for",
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
    // U3, tests only: the ledger's refusal of a breach warning a test injects.
    (
        "warn_run_breach",
        "crate::codes::test_spellings::TestCode::RunBreachWarningInjectedRefusal",
        &[Kept::TestHook],
    ),
    // CTX (X2): the links of a refused scheduling context's warning (`policy_run_event_links`).
    // Fix round 1 (V12): they fail for one of two causes, the dispatch's request no longer
    // validating (the fatal `policy_run_request_invalid`; its admission validated it and the
    // validation is deterministic, so no path is known to reach it) or no action identifier
    // issued; the first is the scheduling context's, so the class is the context's.
    ("refuse_policy_run_context", "error", &[Kept::PolicyContext]),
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
    // Reading the configuration (U8): a request's response deadline is bounded when the request is
    // validated, so only the configured heartbeat reserve
    // (`scheduler.maximum_client_heartbeat_interval_ms`) can make the sum overflow.
    (
        "contained_task_lease_ttl",
        "HostCode::ContainedTaskLeaseTtlOverflow",
        &[Kept::Configuration],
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
    // In source order: U1's system links for a package request that does not validate,
    // then check_held_emulator's fatal branch. Only a poisoned shared instance registry
    // reaches that branch (runtime_state_poisoned); a name hold is instance_not_running,
    // a nonfatal request failure that ends only this package.
    (
        "run_held_package",
        "error",
        &[Kept::Identifier, Kept::SharedState],
    ),
    // Workflow #526 rest here: the idle check's rest shows in the same table by a call of its own,
    // which fails for the same causes as the other runs' (the table's lock, the clock's reading).
    (
        "run_held_package",
        "begin_idle_rest_activity",
        &[Kept::SharedState],
    ),
    (
        "run_held_package",
        "begin_instance_activity",
        &[Kept::SharedState],
    ),
    // CTX (the coordinator's ruling of 12-10, X1): the five checks of the scheduling context
    // against its run (`policy_run_request_invalid`, `policy_run_identity_mismatch`,
    // `policy_run_lease_instance_mismatch`, `policy_task_request_invalid` twice,
    // `policy_run_execution_identity_mismatch`) refuse only their run now
    // (`refuse_policy_run_context`, `told`); what is left here is the policy's own validation of
    // the context against its dispatch and catalog.
    (
        "run_scheduled_contained_task",
        "error",
        &[Kept::PolicyContext, Kept::PolicyContext],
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
    // A device failure met once the handset's link was lost: it poisons as the lost link's own
    // failure says (its producer's verdict).
    (
        "execute_contained_task_with_lease",
        "lost.is_fatal",
        &[Kept::Relayed],
    ),
    // B10 left (U4): the run's failure joins its unwritten select record's poison or the ledger's
    // refusal of its failure record; with no failure of the kernel, that record's own failure.
    (
        "execute_contained_task_with_lease",
        "poison||unrecorded.is_some",
        &[Kept::SelectionRecord],
    ),
    (
        "execute_contained_task_with_lease",
        "selection_failure",
        &[Kept::SelectionRecord],
    ),
    (
        "execute_contained_task_with_lease",
        "portrait_start_is_unknown",
        &[Kept::SharedState],
    ),
    // LEASE-GONE (test 2): the checkpoint between the run's execution and its end phase, beside
    // `EndWork` and `DiagnosticEnded`.
    (
        "execute_contained_task_with_lease",
        "consume_contained_task_checkpoint_for_test",
        &[Kept::TestHook, Kept::TestHook, Kept::TestHook],
    ),
    (
        "execute_contained_task_with_lease",
        "monotonic_ms",
        &[Kept::Clock],
    ),
    // A stopped run's, a boundary terminal's and (U6) a breach's terminal taken off the run's
    // control: the lock of the control the run registry shares.
    (
        "execute_contained_task_with_lease",
        "take_failed_terminal",
        &[Kept::SharedState, Kept::SharedState, Kept::SharedState],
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
        &[Kept::TerminalRecord, Kept::TerminalRecord],
    ),
    (
        "append_recovered_contained_task_terminal",
        "synchronize_fact_store_under_gate",
        &[Kept::FactStore],
    ),
    (
        "append_recovered_contained_task_terminal",
        "observe_pipeline_event",
        &[Kept::Pipeline],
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
    // REC-CONTENT (C7): the run's summary, its `Finalizing` and its terminal.
    (
        "append_contained_task_terminal",
        "append_event_under_fact_gate",
        &[
            Kept::TerminalRecord,
            Kept::TerminalRecord,
            Kept::TerminalRecord,
        ],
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
        &[Kept::Pipeline],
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
    // REC-CONTENT (C7): the rejection of a second terminal.
    (
        "check_contained_task_terminal",
        "append_event_under_fact_gate",
        &[Kept::TerminalRecord],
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
    // REC-CONTENT (C7): the run's summary record built again at the terminal (its first build, at
    // the run's end, is a breach since RUN-SCOPE).
    (
        "check_contained_task_terminal",
        "error.code()",
        &[Kept::TerminalRecord],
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
    // Workflow #501 S4 fix round 1 (an external step; a failure of one run ends that run or
    // fences its instance, never the Runtime): what is left poisons only where the Runtime's own
    // state failed. A refusal of the configuration's `external_runners`, of the run's key at the
    // lend, of an invalidation of the device's facts, and a fence with no registered instance to
    // take it end the run alone; a tree not confirmed empty fences its instance.
    // - The configuration's lock (`external_runners_in_effect`'s fatal failure; its refusal of
    //   the section is not fatal and ends the run alone).
    ("external_runners", "error", &[Kept::SharedState]),
    // - Workflow #501 P2 fix round 1: the configuration's lock read for the instance's declared
    //   device kind, when the run asks for a `proxy` runner.
    (
        "external_runner_known",
        "instance_declares_handset",
        &[Kept::SharedState],
    ),
    // - Workflow #501 P2: the fence table's lock, read before a proxy program's request is served
    //   (`resource_fenced` fails only when that lock, which every instance shares, is poisoned;
    //   a fenced instance is an answer, which ends the run alone with the fence's failure), as
    //   the lent form's `HostLend` reads it. Since 0.12.186 in the gates the run shares with its
    //   looks at and presses on a screen no page is recognised on.
    ("exit_gates", "resource_fenced", &[Kept::SharedState]),
    // - External runners R2 fix round 1: the fence table's lock again, read before a run starts its
    //   runner's program (a copy the fence holds is an answer, which ends the run alone).
    (
        "refuse_runner_left_running",
        "fence_over_runner",
        &[Kept::SharedState],
    ),
    // - The monotonic clock read for the run's time left, as at its end phase.
    ("external_step", "monotonic_ms", &[Kept::Clock]),
    // - The system clock read for an attachment's context, as for the run's configuration.
    ("external_step", "unix_ms_now", &[Kept::Clock]),
    // - The lend's locks (the admission guard, the scheduler, the lent table: `lend_instance`'s
    //   fatal failure; the scheduler's refusal of the key is not fatal and ends the run alone), and
    //   the fact store's own failure at the device's return, which `invalidate_runtime_fact`
    //   latched already (an invalidation refused for itself is not fatal and ends the run alone);
    //   Workflow #501 P2 fix round 1: the same failure of the fact store at the end of a proxy
    //   step whose program moved the device.
    (
        "external_step",
        "error",
        &[Kept::SharedState, Kept::FactStore, Kept::FactStore],
    ),
    // - A fence of an unconfirmed tree that could not be written (its lock, its clock, its record):
    //   containment never fails silently (ISO-M R0.7), as `contain_failure` latches a fence that
    //   failed; what the program started may still drive the device.
    ("fence_external_tree", "failure", &[Kept::Ledger]),
];

/// What poisons the Runtime: the constructors of a failure that poisons, and (fix round 1, U8) an
/// assignment to a failure's `poison_runtime`.
const POISONS: [&str; 5] = [
    "poison_without_terminal",
    "RequestFailure::poison(",
    "replace_with_poison(",
    "poison_runtime = ",
    "poison_runtime |= ",
];
/// How many lines before and after a poison its reading looks at (after it, room for a call whose
/// arguments run over many lines).
const BEFORE: usize = 40;
const AFTER: usize = 24;
/// The breach codes of the ruling's table (a stem names a group of them).
const BREACH_CODES: [&str; 13] = [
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
];

/// One poison of the path: the function it is in, what it poisons with (its token), and the whole
/// text it poisons with (the call's arguments, or an assignment's right side; empty where a
/// `map_err` hands it the failure of the call before it, which its token names).
struct Site {
    function: String,
    token: String,
    argument: String,
}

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

/// The text up to the `)` that closes the call at depth zero: all its arguments.
fn call_arguments(text: &str) -> &str {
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

/// What the poison `pattern` at the end of `before` and the start of `after` poisons with: its
/// token and the whole text (`Site`).
fn token_of(pattern: &str, before: &str, after: &str) -> (String, String) {
    if pattern.starts_with("poison_runtime") {
        let right = after.find(';').map_or(after, |cut| &after[..cut]);
        let token = right.find('(').map_or(right, |cut| &right[..cut]);
        return (token.to_owned(), right.to_owned());
    }
    if pattern == POISONS[0] && after.starts_with(')') {
        let stem = before.strip_suffix("RequestFailure::").unwrap_or(before);
        let stem = stem.strip_suffix(".map_err(").unwrap_or(stem);
        return (callee_before(stem), String::new());
    }
    let after = if pattern == POISONS[0] {
        match after.strip_prefix('(') {
            Some(after) => after,
            None => return ("?".to_owned(), String::new()),
        }
    } else {
        after
    };
    let whole = call_arguments(after).to_owned();
    let argument = first_argument(after);
    if argument.starts_with("RuntimeHostError::")
        && let Some(open) = argument.find('(')
    {
        return (first_argument(&argument[open + 1..]).to_owned(), whole);
    }
    (
        argument
            .find('(')
            .map_or(argument, |cut| &argument[..cut])
            .to_owned(),
        whole,
    )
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

/// Every poison of `source`, in source order.
fn poison_sites(source: &str) -> Vec<Site> {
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
    let mut sites = Vec::new();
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
            let (token, argument) = token_of(pattern, &before, &after);
            sites.push(Site {
                function: current.clone(),
                token,
                argument,
            });
            position = index + pattern.len();
        }
    }
    sites
}

/// `sites` by function and token, with how many there are, in first-seen order.
fn grouped(sites: &[Site]) -> Vec<(&str, &str, usize)> {
    let mut counted: Vec<(&str, &str, usize)> = Vec::new();
    for site in sites {
        match counted
            .iter_mut()
            .find(|(function, token, _)| *function == site.function && *token == site.token)
        {
            Some((_, _, count)) => *count += 1,
            None => counted.push((site.function.as_str(), site.token.as_str(), 1)),
        }
    }
    counted
}

/// The ruling's test 6, the tripwire: every poison left in `host/contained_task.rs`, by function
/// and by what it poisons with, is the table's, as many times as the table says, and the table
/// names nothing more; each has its class. A check of a run's own account that poisons again, or a
/// new poison on the path, fails here until the table says what it is and why it stops the
/// Runtime. Fix round 1 (U8): an assignment to a failure's `poison_runtime` is a poison too, and
/// no breach code is named in a poison's token or anywhere in the text it poisons with.
#[test]
fn run_scope_6_every_poison_left_on_the_run_path_is_the_runtimes_or_left_for_later() {
    let sites = poison_sites(include_str!("../host/contained_task.rs"));
    let by_token = grouped(&sites);
    let mut missing = Vec::new();
    for (function, token, count) in &by_token {
        match KEPT
            .iter()
            .find(|(kept_function, kept_token, _)| kept_function == function && kept_token == token)
        {
            Some((_, _, classes)) if classes.len() == *count => {}
            found => missing.push(format!("{function} {token} x{count}: {found:?}")),
        }
    }
    for (function, token, _) in KEPT {
        if !by_token
            .iter()
            .any(|(site_function, site_token, _)| site_function == function && site_token == token)
        {
            missing.push(format!("{function} {token}: no longer on the path"));
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
    // The breaches of the ruling's table poison nothing: none of their codes is named by a poison,
    // in its token or in the whole text it poisons with (a code there is a `...Code::` path; a
    // location that shares a stem is no code), and the precedent's helper is the one the checks
    // share.
    for site in &sites {
        for code in BREACH_CODES {
            assert!(
                !site.token.contains(code) && !site.argument.contains(&format!("Code::{code}")),
                "{} {} {}",
                site.function,
                site.token,
                site.argument
            );
        }
    }
}
