// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::PersistedEvent;
use crate::fact::StoredEventRecord;
use actingcommand_contract::{
    AuditInput, ClientPayloadDraft, CommandPayloadDraft, DiagnosticCode, EffectDisposition,
    EventAction, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventPayload,
    EventPayloadDraft, EventQuery, EventSeverity, EventSource, EventType, IdentifierIssuer,
    InputAction, InputPayloadDraft, IssuedActionId, IssuedCausationId, IssuedCorrelationId,
    IssuedEventId, IssuedFrameId, IssuedInstanceId, IssuedLeaseId, IssuedRecognitionId,
    IssuedRequestId, IssuedRunId, IssuedTaskId, LeasePayloadDraft, OriginModule,
    PerformanceContext, PolicyActivitySample, PolicyAdmissionRecord, PolicyBudgetReceipt,
    PolicyDispatchEventData, PolicyExecutionEventData, PolicyExecutionOutcome, PolicyFailureClass,
    PolicyFailureDisposition, PolicyFailureRecord, PolicyPayload, PolicyPayloadDraft,
    PolicyReasonRecord, ProjectionPayload, ProjectionProfile, SchedulingDisposition,
    SchedulingEffectEvidence, SchedulingOutcomeIdentity, SecretField, SecretFingerprinter,
    SubscriptionCursor, TaskOutcome, TaskPayloadDraft, TaskSemanticFact, outcome::Outcome,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// A registered code that `is_severe_policy_failure` does not list: with `failure_severe`
/// false, a recoverable failure.
const RECOVERABLE_FAILURE_CODE: &str = "capture_failed";
/// A registered code that `is_severe_policy_failure` lists: a severe failure whatever
/// `failure_severe` says.
const SEVERE_FAILURE_CODE: &str = "execution_kernel_closed";

fn config(temp: &TempDir, owner_id: &str) -> GlobalLedgerConfig {
    GlobalLedgerConfig::new(temp.path(), owner_id)
        .with_segment_max_bytes(16 * 1024)
        .with_ingress_capacity(8)
}

// Workflow #257 SIGNATURE-REPLAY-v1: catalog and finite matching specification.
#[test]
fn signature_catalog_rebuilds_versions_and_binds_paginated_multiple_matches() {
    store_contract::signature_catalog_rebuilds_versions_and_binds_paginated_multiple_matches(
        GlobalLedger::open,
    );
}

#[test]
fn idle_writer_health_needs_no_command_sender_or_new_fact() {
    let temp = TempDir::new().expect("temp");
    let mut ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
    let before = ledger.latest_sequence().expect("initial sequence");
    let sender = ledger.sender.take().expect("retain writer sender");

    ledger
        .check_writer_health()
        .expect("idle writer is healthy");

    ledger.sender = Some(sender);
    assert_eq!(ledger.latest_sequence().expect("final sequence"), before);
    ledger
        .close()
        .expect("normal close retains writer ownership");
}

// Workflow #382 L-3 (test plan §4 #12, LED-R7): the one bound of the barrier waits of the three
// tests below that replaced fixed sleeps. A wait returns as soon as its message arrives; the
// bound only ends a broken run.
const BARRIER_WAIT: Duration = Duration::from_secs(30);

#[test]
fn idle_writer_health_reports_exit_without_business_commands() {
    let temp = TempDir::new().expect("temp");
    let mut ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
    let terminal = GlobalLedgerError::fatal_untyped("test_terminal", "test_writer_failure");
    ledger
        .sender
        .as_ref()
        .expect("writer sender")
        .send(WriterCommand::TestTerminalFailure {
            error: terminal.clone(),
        })
        .expect("inject terminal failure");
    // The ledger's own end barrier: the writer closes the capture queue when its loop ends, and
    // the barrier's wait wakes then. No record carries this capture number, so the wait ends
    // only through the writer's end.
    let queue = Arc::clone(&ledger.queue);
    let (ended_sender, ended) = mpsc::channel();
    thread::spawn(move || {
        let _ = ended_sender.send(queue.wait_done(u64::MAX));
    });
    assert_eq!(
        ended
            .recv_timeout(BARRIER_WAIT)
            .expect("the writer ends its loop"),
        Err(Outcome::new(LedgerCode::WriterUnavailable))
    );
    // `check_writer_health` reads the end from the join handle: `is_finished` turns true once the
    // writer thread's closure has returned, which follows the queue close with no I/O left (the
    // store was dropped before it). std has no blocking wait on that short of `join`, which
    // would take the handle the check reads, so only this return is awaited, without sleeping.
    let writer = ledger.writer.as_ref().expect("writer handle");
    let deadline = Instant::now() + BARRIER_WAIT;
    while !writer.is_finished() {
        assert!(
            Instant::now() < deadline,
            "the ended writer's thread returns"
        );
        thread::yield_now();
    }

    let error = ledger.check_writer_health().expect_err("writer has exited");
    assert!(error.is_fatal());
    assert_eq!(error.code(), "writer_unavailable");
    assert_eq!(error.operation(), "read_writer_health");
    assert_eq!(error.detail(), None);
    assert_eq!(ledger.check_writer_health(), Err(error));

    ledger.sender.take();
    assert_eq!(
        ledger
            .writer
            .take()
            .expect("health read preserves writer handle")
            .join()
            .expect("writer must not panic"),
        Err(terminal)
    );
}

/// Waits for `ready`, for what has no barrier of its own (a thread's return, what the writer says it
/// is in); whether it came. `BARRIER_WAIT` only ends a broken run.
fn wait_until(ready: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + BARRIER_WAIT;
    while !ready() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::yield_now();
    }
    true
}

fn identifiers() -> IdentifierIssuer {
    IdentifierIssuer::new().expect("identifier issuer")
}

fn event_id() -> IssuedEventId {
    identifiers().mint_event_id().expect("event id")
}

fn instance_id() -> IssuedInstanceId {
    identifiers().mint_instance_id().expect("instance id")
}

fn request_id() -> IssuedRequestId {
    identifiers().mint_request_id().expect("request id")
}

fn correlation_id() -> IssuedCorrelationId {
    identifiers().mint_correlation_id().expect("correlation id")
}

fn causation_id() -> IssuedCausationId {
    identifiers().mint_causation_id().expect("causation id")
}

fn task_id() -> IssuedTaskId {
    identifiers().mint_task_id().expect("task id")
}

fn run_id() -> IssuedRunId {
    identifiers().mint_run_id().expect("run id")
}

fn lease_id() -> IssuedLeaseId {
    identifiers().mint_lease_id().expect("lease id")
}

fn frame_id() -> IssuedFrameId {
    identifiers().mint_frame_id().expect("frame id")
}

fn action_id() -> IssuedActionId {
    identifiers().mint_action_id().expect("action id")
}

fn recognition_id() -> IssuedRecognitionId {
    identifiers().mint_recognition_id().expect("recognition id")
}

#[test]
fn open_never_returns_with_a_detached_future_owner() {
    let temp = TempDir::new().expect("temp");
    let open_config = config(&temp, "writer-delayed");
    let (entered_sender, entered) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let (opened_sender, opened) = mpsc::channel();
    // The store open signals that it runs and then waits for the test's release.
    let opener = thread::spawn(move || {
        let result = GlobalLedger::open_with_store(open_config, move |config| {
            entered_sender.send(()).expect("store open entered");
            released.recv().expect("store open released");
            SegmentStore::open(config)
        });
        let _ = opened_sender.send(result);
    });

    entered
        .recv_timeout(BARRIER_WAIT)
        .expect("the store open runs");
    assert!(
        matches!(opened.try_recv(), Err(mpsc::TryRecvError::Empty)),
        "open must not return while its store open runs"
    );
    release.send(()).expect("release the store open");
    let ledger = opened
        .recv_timeout(BARRIER_WAIT)
        .expect("open returns once its store open finished")
        .expect("delayed store open must finish before return");
    opener.join().expect("opener thread");

    ledger.close().expect("close delayed writer");
    let replacement = GlobalLedger::open(config(&temp, "writer-after-delay"))
        .expect("replacement writer must open immediately");
    replacement.close().expect("close replacement writer");
}

#[test]
fn store_open_failure_joins_waiting_writer() {
    let temp = TempDir::new().expect("temp");
    let error =
        GlobalLedger::open_with_store::<SegmentStore, _>(config(&temp, "writer-failed"), |_| {
            Err(GlobalLedgerError::fatal_untyped(
                "test_store_open_failed",
                "open_test_store",
            ))
        })
        .expect_err("store open must fail");

    assert_eq!(error.code(), "test_store_open_failed");
    GlobalLedger::open(config(&temp, "writer-after-failure"))
        .expect("joined waiting writer must not conflict")
        .close()
        .expect("close replacement writer");
}

#[test]
fn immediate_retry_after_failed_open_has_no_writer_conflict() {
    let temp = TempDir::new().expect("temp");
    let root = temp.path().join("ledger-root");
    fs::write(&root, b"not a directory").expect("blocking root file");
    let failed = GlobalLedgerConfig::new(&root, "writer-failed");

    let error = GlobalLedger::open(failed).expect_err("file root must fail store open");
    assert_eq!(error.code(), "ledger_io");

    fs::remove_file(&root).expect("remove blocking root file");
    GlobalLedger::open(GlobalLedgerConfig::new(&root, "writer-retry"))
        .expect("retry must not conflict with a detached writer")
        .close()
        .expect("close retry writer");
}

#[test]
fn empty_ledger_reopens_without_treating_the_segment_as_a_blank_record() {
    let temp = TempDir::new().expect("temp");
    GlobalLedger::open(config(&temp, "first-owner"))
        .expect("first owner")
        .close()
        .expect("close first owner");

    GlobalLedger::open(config(&temp, "second-owner"))
        .expect("reopen empty ledger")
        .close()
        .expect("close second owner");
}

fn event(event_label: &str) -> actingcommand_contract::SanitizedEventDraft {
    event_with_links(event_label, EventLinksDraft::default(), AuditInput::new())
}

fn event_with_links(
    event_label: &str,
    links: EventLinksDraft,
    audit: AuditInput,
) -> actingcommand_contract::SanitizedEventDraft {
    event_with_id_and_links(event_label, event_id(), links, audit)
}

fn event_with_id_and_links(
    _event_label: &str,
    event_id: IssuedEventId,
    links: EventLinksDraft,
    audit: AuditInput,
) -> actingcommand_contract::SanitizedEventDraft {
    let payload = CommandPayloadDraft::received(EventAction::RuntimeStart, audit);
    EventDraft::new(
        event_id,
        1_752_147_200_000,
        EventSeverity::Info,
        EventOrigin::new(EventSource::Cli, OriginModule::Actingctl, EventActor::User),
        links,
        payload.into(),
    )
    .sanitize(&Sha256SecretFingerprinter::new(b"test-private-salt").expect("fingerprinter"))
    .expect("sanitize")
}

#[derive(Clone)]
struct ScheduledRecoveryDrafts {
    intent: actingcommand_contract::SanitizedEventDraft,
    lease_granted: actingcommand_contract::SanitizedEventDraft,
    admission: actingcommand_contract::SanitizedEventDraft,
    execution: actingcommand_contract::SanitizedEventDraft,
    task_request: actingcommand_contract::SanitizedEventDraft,
    task_completed: actingcommand_contract::SanitizedEventDraft,
    task_completed_mapped: actingcommand_contract::SanitizedEventDraft,
    task_completed_mapped_other_request: actingcommand_contract::SanitizedEventDraft,
    task_failed_warning: actingcommand_contract::SanitizedEventDraft,
    task_failed_fatal: actingcommand_contract::SanitizedEventDraft,
    /// A failed terminal of the recoverable code whose failure point was severe
    /// (`failure_severe`, Workflow #378 A3 ruling 9).
    task_failed_severe: actingcommand_contract::SanitizedEventDraft,
    task_failed_legacy: actingcommand_contract::SanitizedEventDraft,
    task_failed_invalid: actingcommand_contract::SanitizedEventDraft,
    task_effect: actingcommand_contract::SanitizedEventDraft,
    /// UNSET-2: the run's input records, an intent and its committed outcome, under the run's
    /// task request.
    task_input_intent: actingcommand_contract::SanitizedEventDraft,
    task_input_committed: actingcommand_contract::SanitizedEventDraft,
    task_release: actingcommand_contract::SanitizedEventDraft,
    duplicate_task_release: actingcommand_contract::SanitizedEventDraft,
    wrong_chain_task_release: actingcommand_contract::SanitizedEventDraft,
    interrupted_release: actingcommand_contract::SanitizedEventDraft,
    duplicate_interrupted_release: actingcommand_contract::SanitizedEventDraft,
    recovered_success_execution: actingcommand_contract::SanitizedEventDraft,
    recovered_warning_execution: actingcommand_contract::SanitizedEventDraft,
    recovered_fatal_execution: actingcommand_contract::SanitizedEventDraft,
    /// The recoverable code's failure settled `Severe` (the class of `task_failed_severe`).
    recovered_severe_execution: actingcommand_contract::SanitizedEventDraft,
    recovered_interrupted_execution: actingcommand_contract::SanitizedEventDraft,
    /// #670 verification N-2: the start's recovered release (grant chain, `not_performed`)
    /// after the run's terminal, the lease's expiry after it, and the interrupted settlement
    /// timed at either.
    recovered_release_after_terminal: actingcommand_contract::SanitizedEventDraft,
    lease_expired_after_terminal: actingcommand_contract::SanitizedEventDraft,
    interrupted_execution_after_terminal: actingcommand_contract::SanitizedEventDraft,
    /// Workflow #429 R-6b1: the `task.failed` terminal of a scheduled run a `StopInstanceRun`
    /// stopped (`contained_task_cancelled`), and that run's `stopped` settlement measured from it.
    task_failed_cancelled: actingcommand_contract::SanitizedEventDraft,
    recovered_stopped_execution: actingcommand_contract::SanitizedEventDraft,
}

fn scheduled_recovery_drafts() -> ScheduledRecoveryDrafts {
    let issuer = identifiers();
    let instance_id = issuer.mint_instance_id().expect("instance id");
    let request_id = issuer.mint_request_id().expect("request id");
    let task_request_id = issuer.mint_request_id().expect("task request id");
    let correlation_id = issuer.mint_correlation_id().expect("correlation id");
    let task_id = issuer.mint_task_id().expect("task id");
    let run_id = issuer.mint_run_id().expect("run id");
    let lease_id = issuer.mint_lease_id().expect("lease id");
    let dispatch_links = EventLinksDraft::default()
        .with_instance_id(instance_id)
        .with_request_id(request_id)
        .with_correlation_id(correlation_id)
        .with_task_id(task_id)
        .with_run_id(run_id)
        .with_action_id(issuer.mint_action_id().expect("dispatch action"));
    let lease_links = dispatch_links
        .clone()
        .with_lease_id(lease_id)
        .with_action_id(issuer.mint_action_id().expect("lease action"));
    let execution_links = lease_links
        .clone()
        .with_action_id(issuer.mint_action_id().expect("execution action"));
    let task_request_links = EventLinksDraft::default()
        .with_instance_id(instance_id)
        .with_request_id(task_request_id)
        .with_correlation_id(correlation_id)
        .with_task_id(task_id)
        .with_run_id(run_id);
    let task_terminal_links = task_request_links.clone().with_lease_id(lease_id);
    let task_terminal_other_request_links = EventLinksDraft::default()
        .with_instance_id(instance_id)
        .with_request_id(issuer.mint_request_id().expect("second task request id"))
        .with_correlation_id(correlation_id)
        .with_task_id(task_id)
        .with_run_id(run_id)
        .with_lease_id(lease_id);
    let task_release_links = task_terminal_links
        .clone()
        .with_action_id(issuer.mint_action_id().expect("task release action"));
    let task_input_links = task_terminal_links
        .clone()
        .with_action_id(issuer.mint_action_id().expect("task input action"));
    let interrupted_release_links = lease_links
        .clone()
        .with_action_id(issuer.mint_action_id().expect("interrupted release action"));
    let recovered_release_links = lease_links
        .clone()
        .with_action_id(issuer.mint_action_id().expect("recovered release action"));
    let expiry_links = EventLinksDraft::default()
        .with_instance_id(instance_id)
        .with_request_id(issuer.mint_request_id().expect("sweep request id"))
        .with_correlation_id(issuer.mint_correlation_id().expect("sweep correlation id"))
        .with_lease_id(lease_id)
        .with_action_id(issuer.mint_action_id().expect("expiry action"));
    let wrong_chain_task_release_links = EventLinksDraft::default()
        .with_instance_id(instance_id)
        .with_request_id(issuer.mint_request_id().expect("wrong request id"))
        .with_correlation_id(correlation_id)
        .with_task_id(task_id)
        .with_run_id(run_id)
        .with_lease_id(lease_id)
        .with_action_id(issuer.mint_action_id().expect("wrong-chain release action"));
    let dispatch = PolicyDispatchEventData {
        decision_id: "decision:recovery-fixture".to_owned(),
        task_id: "task:recovery-fixture".to_owned(),
        instance_id: "instance:recovery-fixture".to_owned(),
        operation_id: "operation:recovery-fixture".to_owned(),
        procedure_binding_digest: format!("sha256:{}", "2".repeat(64)),
        reason_chain_id: "reason:recovery-fixture".to_owned(),
        reasons: vec![PolicyReasonRecord(Outcome::relayed("placement_selected"))],
        catalog_hash: format!("sha256:{}", "3".repeat(64)),
        catalog_version: 1,
        input_ledger_position: 1,
        fact_snapshot_id: "snapshot:recovery-fixture".to_owned(),
        approval_fact_ids: vec![],
        urgency_milli: 100,
    };
    let admission = PolicyAdmissionRecord {
        activity: PolicyActivitySample {
            profile_id: "profile:recovery-fixture".to_owned(),
            local_day: 1,
            window_id: "window:recovery-fixture".to_owned(),
            window_until_unix_ms: None,
            admitted_at_unix_ms: 1_752_147_200_100,
            seed: 7,
            interval_ms: 1_000,
            next_eligible_unix_ms: 1_752_147_201_100,
        },
        budget: PolicyBudgetReceipt {
            task_daily_used: Some(1),
            task_daily_limit: Some(1),
            task_window_used: Some(1),
            task_window_limit: Some(1),
            task_runtime_reserved_ms: Some(1),
            task_runtime_limit_ms: Some(1),
            activity_daily_used: Some(1),
            activity_daily_limit: Some(1),
            activity_window_used: Some(1),
            activity_window_limit: Some(1),
            activity_runtime_reserved_ms: Some(1),
            activity_runtime_limit_ms: Some(1),
        },
    };
    let execution = PolicyExecutionEventData {
        decision_id: dispatch.decision_id.clone(),
        task_id: dispatch.task_id.clone(),
        instance_id: dispatch.instance_id.clone(),
        observed_at_unix_ms: 1_752_147_200_400,
        outcome: PolicyExecutionOutcome::Succeeded { runtime_ms: 50 },
    };
    // Ledger revision 3 (Workflow #378 A3): the class of a failed run is read from its terminal
    // (`scheduled_failure_class`: `failure_severe`, else an always-severe code); the terminals
    // here are not `failure_severe`, so the fixture names a registered recoverable code and a
    // registered always-severe one.
    let policy_failure_of =
        |error_code: &str, class: PolicyFailureClass, runtime_ms| PolicyFailureRecord {
            outcome: Outcome::relayed(error_code),
            failure_identity: None,
            reported_success: false,
            original_class: class,
            effective_class: class,
            consecutive_same_error: 1,
            escalation_streak: 1,
            performance_tax_exempt: false,
            retry_attempt: 0,
            disposition: if class == PolicyFailureClass::Severe {
                PolicyFailureDisposition::PausedTask
            } else {
                PolicyFailureDisposition::Continue
            },
            retry_at_unix_ms: None,
            runtime_ms,
            sensitive: false,
            perf_context: Box::new(PerformanceContext::unavailable(1_752_147_200_400)),
            condition: None,
        };
    let policy_failure = |class, runtime_ms| {
        policy_failure_of(
            if class == PolicyFailureClass::Recoverable {
                RECOVERABLE_FAILURE_CODE
            } else {
                SEVERE_FAILURE_CODE
            },
            class,
            runtime_ms,
        )
    };
    let recovered_execution = |outcome| PolicyExecutionEventData {
        decision_id: dispatch.decision_id.clone(),
        task_id: dispatch.task_id.clone(),
        instance_id: dispatch.instance_id.clone(),
        observed_at_unix_ms: 1_752_147_200_400,
        outcome,
    };
    let interrupted_failure = PolicyFailureRecord {
        outcome: Outcome::relayed("policy_settlement_interrupted"),
        failure_identity: None,
        reported_success: false,
        original_class: PolicyFailureClass::Severe,
        effective_class: PolicyFailureClass::Severe,
        consecutive_same_error: 1,
        escalation_streak: 1,
        performance_tax_exempt: false,
        retry_attempt: 0,
        disposition: PolicyFailureDisposition::PausedTask,
        retry_at_unix_ms: None,
        runtime_ms: 0,
        sensitive: false,
        perf_context: Box::new(PerformanceContext::unavailable(1_752_147_200_350)),
        condition: None,
    };
    let sanitize = |timestamp_unix_ms, severity, origin, links, payload: EventPayloadDraft| {
        EventDraft::new(
            issuer.mint_event_id().expect("event id"),
            timestamp_unix_ms,
            severity,
            origin,
            links,
            payload,
        )
        .sanitize(&Sha256SecretFingerprinter::new(b"scheduled-recovery-test").expect("salt"))
        .expect("sanitize scheduled recovery fixture")
    };
    ScheduledRecoveryDrafts {
        intent: sanitize(
            1_752_147_200_100,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            dispatch_links.clone(),
            PolicyPayloadDraft::dispatch_intent(dispatch.clone(), AuditInput::new()).into(),
        ),
        lease_granted: sanitize(
            1_752_147_200_200,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
            ),
            lease_links,
            LeasePayloadDraft::granted(
                EventAction::LeaseAcquire,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        ),
        admission: sanitize(
            1_752_147_200_300,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            dispatch_links,
            PolicyPayloadDraft::dispatch_admitted(
                dispatch.clone(),
                admission.clone(),
                AuditInput::new(),
            )
            .into(),
        ),
        execution: sanitize(
            1_752_147_200_400,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            execution_links,
            PolicyPayloadDraft::execution_recorded(execution, AuditInput::new()).into(),
        ),
        task_request: sanitize(
            1_752_147_200_350,
            EventSeverity::Info,
            EventOrigin::new(EventSource::Lab, OriginModule::Actinglab, EventActor::Lab),
            task_request_links,
            ClientPayloadDraft::lab_request(EventAction::RuntimeTaskRun, AuditInput::new()).into(),
        ),
        task_completed: sanitize(
            1_752_147_200_400,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            task_terminal_links.clone(),
            TaskPayloadDraft::semantic(
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Success,
                    final_page: Some("home".to_owned()),
                    executed_steps: Some(0),
                    outcome: None,
                    failure_severe: false,
                    scheduling_disposition: None,
                    task_timing: None,
                    external_result: None,
                },
                AuditInput::new(),
            )
            .into(),
        ),
        task_completed_mapped: sanitize(
            1_752_147_200_400,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            task_terminal_links.clone(),
            TaskPayloadDraft::semantic(
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Success,
                    final_page: Some("home".to_owned()),
                    executed_steps: Some(0),
                    outcome: None,
                    failure_severe: false,
                    scheduling_disposition: Some(
                        SchedulingDisposition::new(
                            "mapped-result",
                            SchedulingEffectEvidence::NoDesignatedEffect,
                        )
                        .expect("mapped disposition"),
                    ),
                    task_timing: None,
                    external_result: None,
                },
                AuditInput::new(),
            )
            .into(),
        ),
        task_completed_mapped_other_request: sanitize(
            1_752_147_200_401,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            task_terminal_other_request_links,
            TaskPayloadDraft::semantic(
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Success,
                    final_page: Some("home".to_owned()),
                    executed_steps: Some(0),
                    outcome: None,
                    failure_severe: false,
                    scheduling_disposition: Some(
                        SchedulingDisposition::new(
                            "mapped-result",
                            SchedulingEffectEvidence::NoDesignatedEffect,
                        )
                        .expect("mapped disposition"),
                    ),
                    task_timing: None,
                    external_result: None,
                },
                AuditInput::new(),
            )
            .into(),
        ),
        task_failed_warning: sanitize(
            1_752_147_200_400,
            EventSeverity::Warning,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            task_terminal_links.clone(),
            TaskPayloadDraft::semantic(
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Failure,
                    final_page: None,
                    executed_steps: Some(0),
                    outcome: Some(Outcome::relayed(RECOVERABLE_FAILURE_CODE)),
                    failure_severe: false,
                    scheduling_disposition: None,
                    task_timing: None,
                    external_result: None,
                },
                AuditInput::new(),
            )
            .into(),
        ),
        task_failed_severe: sanitize(
            1_752_147_200_400,
            EventSeverity::Error,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            task_terminal_links.clone(),
            TaskPayloadDraft::semantic(
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Failure,
                    final_page: None,
                    executed_steps: Some(0),
                    outcome: Some(Outcome::relayed(RECOVERABLE_FAILURE_CODE)),
                    failure_severe: true,
                    scheduling_disposition: None,
                    task_timing: None,
                    external_result: None,
                },
                AuditInput::new(),
            )
            .into(),
        ),
        task_failed_fatal: sanitize(
            1_752_147_200_400,
            EventSeverity::Fatal,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            task_terminal_links.clone(),
            TaskPayloadDraft::semantic(
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Failure,
                    final_page: None,
                    executed_steps: Some(0),
                    outcome: Some(Outcome::relayed(SEVERE_FAILURE_CODE)),
                    failure_severe: false,
                    scheduling_disposition: None,
                    task_timing: None,
                    external_result: None,
                },
                AuditInput::new(),
            )
            .into(),
        ),
        // Ledger revision 3: a stored severity is the record's category; only a debug record
        // breaks that rule, so the ambiguous terminal is a debug one.
        task_failed_legacy: sanitize(
            1_752_147_200_400,
            EventSeverity::Debug,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            task_terminal_links.clone(),
            TaskPayloadDraft::semantic(
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Failure,
                    final_page: None,
                    executed_steps: Some(0),
                    outcome: Some(Outcome::relayed(RECOVERABLE_FAILURE_CODE)),
                    failure_severe: false,
                    scheduling_disposition: None,
                    task_timing: None,
                    external_result: None,
                },
                AuditInput::new(),
            )
            .into(),
        ),
        task_failed_invalid: sanitize(
            1_752_147_200_400,
            EventSeverity::Warning,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            task_terminal_links.clone(),
            TaskPayloadDraft::failed(
                EventAction::RuntimeTaskRun,
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::Indeterminate,
                AuditInput::new(),
            )
            .into(),
        ),
        task_effect: sanitize(
            1_752_147_200_325,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            task_terminal_links.clone(),
            TaskPayloadDraft::semantic(
                TaskSemanticFact::EffectIntent {
                    frame_extent: None,
                    step_index: 0,
                    operation_label: "fixture".to_owned(),
                    action: InputAction::Reset,
                },
                AuditInput::new(),
            )
            .into(),
        ),
        task_input_intent: sanitize(
            1_752_147_200_330,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Device,
                OriginModule::DeviceProxy,
                EventActor::Runtime,
            ),
            task_input_links.clone(),
            InputPayloadDraft::intent(EventAction::InputTap, AuditInput::new()).into(),
        ),
        task_input_committed: sanitize(
            1_752_147_200_331,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Device,
                OriginModule::DeviceProxy,
                EventActor::Runtime,
            ),
            task_input_links,
            InputPayloadDraft::committed(
                EventAction::InputTap,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        ),
        task_release: sanitize(
            1_752_147_200_450,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
            ),
            task_release_links.clone(),
            LeasePayloadDraft::released(
                EventAction::LeaseRelease,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        ),
        duplicate_task_release: sanitize(
            1_752_147_200_451,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
            ),
            task_release_links,
            LeasePayloadDraft::released(
                EventAction::LeaseRelease,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        ),
        wrong_chain_task_release: sanitize(
            1_752_147_200_450,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
            ),
            wrong_chain_task_release_links,
            LeasePayloadDraft::released(
                EventAction::LeaseRelease,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        ),
        interrupted_release: sanitize(
            1_752_147_200_350,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
            ),
            interrupted_release_links.clone(),
            LeasePayloadDraft::released(
                EventAction::LeaseRelease,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        ),
        duplicate_interrupted_release: sanitize(
            1_752_147_200_351,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
            ),
            interrupted_release_links,
            LeasePayloadDraft::released(
                EventAction::LeaseRelease,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        ),
        recovered_success_execution: sanitize(
            1_752_147_200_400,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            EventLinksDraft::default(),
            PolicyPayloadDraft::execution_recorded(
                recovered_execution(PolicyExecutionOutcome::Succeeded { runtime_ms: 50 }),
                AuditInput::new(),
            )
            .into(),
        ),
        recovered_warning_execution: sanitize(
            1_752_147_200_400,
            EventSeverity::Warning,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            EventLinksDraft::default(),
            PolicyPayloadDraft::execution_recorded(
                recovered_execution(PolicyExecutionOutcome::Failed {
                    failure: policy_failure(PolicyFailureClass::Recoverable, 50),
                }),
                AuditInput::new(),
            )
            .into(),
        ),
        recovered_severe_execution: sanitize(
            1_752_147_200_400,
            EventSeverity::Error,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            EventLinksDraft::default(),
            PolicyPayloadDraft::execution_recorded(
                recovered_execution(PolicyExecutionOutcome::Failed {
                    failure: policy_failure_of(
                        RECOVERABLE_FAILURE_CODE,
                        PolicyFailureClass::Severe,
                        50,
                    ),
                }),
                AuditInput::new(),
            )
            .into(),
        ),
        recovered_fatal_execution: sanitize(
            1_752_147_200_400,
            EventSeverity::Error,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            EventLinksDraft::default(),
            PolicyPayloadDraft::execution_recorded(
                recovered_execution(PolicyExecutionOutcome::Failed {
                    failure: policy_failure(PolicyFailureClass::Severe, 50),
                }),
                AuditInput::new(),
            )
            .into(),
        ),
        recovered_release_after_terminal: sanitize(
            1_752_147_200_450,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
            ),
            recovered_release_links,
            LeasePayloadDraft::released(
                EventAction::LeaseRelease,
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            )
            .into(),
        ),
        lease_expired_after_terminal: sanitize(
            1_752_147_200_450,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
            ),
            expiry_links,
            LeasePayloadDraft::expired(
                EventAction::LeaseExpire,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        ),
        interrupted_execution_after_terminal: sanitize(
            1_752_147_200_450,
            EventSeverity::Error,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            EventLinksDraft::default(),
            PolicyPayloadDraft::execution_recorded(
                PolicyExecutionEventData {
                    decision_id: dispatch.decision_id.clone(),
                    task_id: dispatch.task_id.clone(),
                    instance_id: dispatch.instance_id.clone(),
                    observed_at_unix_ms: 1_752_147_200_450,
                    outcome: PolicyExecutionOutcome::Failed {
                        failure: PolicyFailureRecord {
                            perf_context: Box::new(PerformanceContext::unavailable(
                                1_752_147_200_450,
                            )),
                            ..interrupted_failure.clone()
                        },
                    },
                },
                AuditInput::new(),
            )
            .into(),
        ),
        task_failed_cancelled: sanitize(
            1_752_147_200_400,
            EventSeverity::Error,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            task_terminal_links.clone(),
            TaskPayloadDraft::semantic(
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Failure,
                    final_page: None,
                    executed_steps: Some(0),
                    outcome: Some(Outcome::new(
                        actingcommand_contract::RuntimeErrorCode::ContainedTaskCancelled,
                    )),
                    failure_severe: false,
                    scheduling_disposition: None,
                    task_timing: None,
                    external_result: None,
                },
                AuditInput::new(),
            )
            .into(),
        ),
        recovered_stopped_execution: sanitize(
            1_752_147_200_400,
            EventSeverity::Error,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            EventLinksDraft::default(),
            PolicyPayloadDraft::execution_recorded(
                recovered_execution(PolicyExecutionOutcome::Stopped {
                    outcome: Outcome::new(
                        actingcommand_contract::RuntimeErrorCode::ContainedTaskCancelled,
                    ),
                    runtime_ms: 50,
                }),
                AuditInput::new(),
            )
            .into(),
        ),
        recovered_interrupted_execution: sanitize(
            1_752_147_200_350,
            EventSeverity::Error,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            EventLinksDraft::default(),
            PolicyPayloadDraft::execution_recorded(
                PolicyExecutionEventData {
                    decision_id: dispatch.decision_id,
                    task_id: dispatch.task_id,
                    instance_id: dispatch.instance_id,
                    observed_at_unix_ms: 1_752_147_200_350,
                    outcome: PolicyExecutionOutcome::Failed {
                        failure: interrupted_failure,
                    },
                },
                AuditInput::new(),
            )
            .into(),
        ),
    }
}

fn append_scheduled_recovery_prefix(
    ledger: &GlobalLedger,
    drafts: &ScheduledRecoveryDrafts,
) -> (PersistedEvent, PersistedEvent) {
    ledger.append(drafts.intent.clone()).expect("intent");
    ledger
        .append(drafts.lease_granted.clone())
        .expect("lease grant");
    let admission = ledger.append(drafts.admission.clone()).expect("admission");
    ledger
        .append(drafts.task_request.clone())
        .expect("task request");
    ledger
        .append(drafts.task_completed.clone())
        .expect("task completed");
    ledger
        .append(drafts.task_release.clone())
        .expect("task release");
    let execution = ledger.append(drafts.execution.clone()).expect("execution");
    (admission, execution)
}

fn append_scheduled_execution_recovery_prefix(
    ledger: &GlobalLedger,
    drafts: &ScheduledRecoveryDrafts,
) {
    ledger.append(drafts.intent.clone()).expect("intent");
    ledger
        .append(drafts.lease_granted.clone())
        .expect("lease grant");
    ledger.append(drafts.admission.clone()).expect("admission");
}

fn assert_recovered_execution_chain(recovered: &PersistedEvent, drafts: &ScheduledRecoveryDrafts) {
    assert_eq!(recovered.event_type(), EventType::PolicyExecutionRecorded);
    assert_eq!(
        recovered.links().instance_id(),
        drafts.lease_granted.links().instance_id()
    );
    assert_eq!(
        recovered.links().request_id(),
        drafts.lease_granted.links().request_id()
    );
    assert_eq!(
        recovered.links().correlation_id(),
        drafts.lease_granted.links().correlation_id()
    );
    assert_eq!(
        recovered.links().task_id(),
        drafts.lease_granted.links().task_id()
    );
    assert_eq!(
        recovered.links().run_id(),
        drafts.lease_granted.links().run_id()
    );
    assert_eq!(
        recovered.links().lease_id(),
        drafts.lease_granted.links().lease_id()
    );
    assert!(recovered.links().action_id().is_some());
}

fn recovery_execution_data(
    draft: &actingcommand_contract::SanitizedEventDraft,
) -> PolicyExecutionEventData {
    let EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) = draft.payload() else {
        panic!("scheduled recovery fixture must carry an execution payload");
    };
    PolicyExecutionEventData {
        decision_id: payload.decision_id().to_owned(),
        task_id: payload.task_id().to_owned(),
        instance_id: payload.instance_id().to_owned(),
        observed_at_unix_ms: payload.observed_at_unix_ms(),
        outcome: payload.policy_result().clone(),
    }
}

#[test]
fn scheduling_projection_rejects_a_second_same_run_terminal_with_another_request() {
    store_contract::scheduling_projection_rejects_a_second_same_run_terminal_with_another_request(
        GlobalLedger::open,
    );
}

fn reconcile_scheduled_settlement(
    ledger: &GlobalLedger,
    draft: &actingcommand_contract::SanitizedEventDraft,
) -> GlobalLedgerResult<PersistedEvent> {
    ledger.reconcile_scheduled_policy_settlement(recovery_execution_data(draft), None)
}

fn recovered_execution_fact(
    ledger: &GlobalLedger,
    draft: &actingcommand_contract::SanitizedEventDraft,
) -> PersistedEvent {
    let decision_id = recovery_execution_data(draft).decision_id;
    let events = ledger
        .query(EventQuery::default())
        .expect("query recovered facts");
    let executions = events
        .into_iter()
        .filter(|event| {
            matches!(
                event.payload(),
                EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload))
                    if payload.decision_id() == decision_id
            )
        })
        .collect::<Vec<_>>();
    let [execution] = executions.as_slice() else {
        panic!("expected exactly one recovered execution fact");
    };
    execution.clone()
}

fn expect_recovered_execution_error(
    ledger: GlobalLedger,
    draft: actingcommand_contract::SanitizedEventDraft,
    expected_code: &str,
) {
    let error = reconcile_scheduled_settlement(&ledger, &draft)
        .expect_err("invalid recovery evidence must fail");
    assert_eq!(error.code(), expected_code);
    // Workflow #369 E3 (#670 verification N-1): a refusal of one run's settlement is not
    // terminal; the writer keeps running for the next append.
    assert!(!error.is_fatal(), "{error:?}");
    ledger
        .latest_sequence()
        .expect("the writer still answers after a settlement refusal");
    ledger
        .close()
        .expect("a settlement refusal leaves the writer running");
}

#[test]
fn generic_append_rejects_an_unlinked_scheduled_settlement() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "generic-settlement-writer")).expect("ledger");
    let drafts = scheduled_recovery_drafts();

    let error = ledger
        .append(drafts.recovered_interrupted_execution)
        .expect_err("generic append must not become recovery authority");

    assert_eq!(error.code(), "scheduled_settlement_continuation_required");
    assert!(error.is_fatal());
    ledger
        .close()
        .expect_err("fatal generic settlement rejection terminates the ledger");
}

#[test]
fn recovered_policy_completion_preserves_the_persisted_scheduled_chain() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "recovery-writer")).expect("ledger");
    let drafts = scheduled_recovery_drafts();
    let (_, execution) = append_scheduled_recovery_prefix(&ledger, &drafts);

    let completion =
        reconcile_scheduled_settlement(&ledger, &drafts.execution).expect("recover completion");

    assert_eq!(completion.event_type(), EventType::PolicyDispatchCompleted);
    assert_eq!(
        completion.links().instance_id(),
        execution.links().instance_id()
    );
    assert_eq!(
        completion.links().request_id(),
        execution.links().request_id()
    );
    assert_eq!(
        completion.links().correlation_id(),
        execution.links().correlation_id()
    );
    assert_eq!(completion.links().task_id(), execution.links().task_id());
    assert_eq!(completion.links().run_id(), execution.links().run_id());
    assert_eq!(completion.links().lease_id(), execution.links().lease_id());
    assert!(completion.links().action_id().is_some());
    assert_ne!(
        completion.links().action_id(),
        execution.links().action_id(),
        "recovery must mint a fresh action"
    );
    ledger.close().expect("close ledger");
}

#[test]
fn scheduled_settlement_continuation_is_one_shot_and_idempotent() {
    store_contract::scheduled_settlement_continuation_is_one_shot_and_idempotent(
        GlobalLedger::open,
    );
}

#[test]
fn recovered_policy_execution_accepts_only_the_four_structured_outcome_lanes() {
    let success_root = TempDir::new().expect("success temp");
    let success =
        GlobalLedger::open(config(&success_root, "success-recovery-writer")).expect("ledger");
    let success_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&success, &success_drafts);
    success
        .append(success_drafts.task_request.clone())
        .expect("task request");
    let completed = success
        .append(success_drafts.task_completed.clone())
        .expect("task completed");
    success
        .append(success_drafts.task_release.clone())
        .expect("task release");
    reconcile_scheduled_settlement(&success, &success_drafts.recovered_success_execution)
        .expect("recover successful execution");
    let recovered = recovered_execution_fact(&success, &success_drafts.recovered_success_execution);
    assert_recovered_execution_chain(&recovered, &success_drafts);
    assert_eq!(recovered.timestamp_unix_ms(), completed.timestamp_unix_ms());
    success.close().expect("close success ledger");

    let recoverable_root = TempDir::new().expect("recoverable temp");
    let recoverable = GlobalLedger::open(config(&recoverable_root, "recoverable-recovery-writer"))
        .expect("ledger");
    let recoverable_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&recoverable, &recoverable_drafts);
    recoverable
        .append(recoverable_drafts.task_request.clone())
        .expect("task request");
    recoverable
        .append(recoverable_drafts.task_failed_warning.clone())
        .expect("recoverable task failure");
    recoverable
        .append(recoverable_drafts.task_release.clone())
        .expect("task release");
    reconcile_scheduled_settlement(
        &recoverable,
        &recoverable_drafts.recovered_warning_execution,
    )
    .expect("recover recoverable execution");
    let recovered = recovered_execution_fact(
        &recoverable,
        &recoverable_drafts.recovered_warning_execution,
    );
    assert_recovered_execution_chain(&recovered, &recoverable_drafts);
    // Ledger revision 3 (Workflow #378 A2-P): a failed execution record carries its failure's
    // outcome; its severity is that outcome's category (`capture_failed`: error), whatever the
    // policy's class.
    assert_eq!(recovered.severity(), EventSeverity::Error);
    recoverable.close().expect("close recoverable ledger");

    let severe_root = TempDir::new().expect("severe temp");
    let severe =
        GlobalLedger::open(config(&severe_root, "severe-recovery-writer")).expect("ledger");
    let severe_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&severe, &severe_drafts);
    severe
        .append(severe_drafts.task_request.clone())
        .expect("task request");
    severe
        .append(severe_drafts.task_failed_fatal.clone())
        .expect("severe task failure");
    severe
        .append(severe_drafts.task_release.clone())
        .expect("task release");
    reconcile_scheduled_settlement(&severe, &severe_drafts.recovered_fatal_execution)
        .expect("recover severe execution");
    let recovered = recovered_execution_fact(&severe, &severe_drafts.recovered_fatal_execution);
    assert_recovered_execution_chain(&recovered, &severe_drafts);
    // Its failure outcome's category (`execution_kernel_closed`: error).
    assert_eq!(recovered.severity(), EventSeverity::Error);
    severe.close().expect("close severe ledger");

    let interrupted_root = TempDir::new().expect("interrupted temp");
    let interrupted = GlobalLedger::open(config(&interrupted_root, "interrupted-recovery-writer"))
        .expect("ledger");
    let interrupted_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&interrupted, &interrupted_drafts);
    let release = interrupted
        .append(interrupted_drafts.interrupted_release.clone())
        .expect("failure release");
    reconcile_scheduled_settlement(
        &interrupted,
        &interrupted_drafts.recovered_interrupted_execution,
    )
    .expect("recover interrupted settlement");
    let recovered = recovered_execution_fact(
        &interrupted,
        &interrupted_drafts.recovered_interrupted_execution,
    );
    assert_recovered_execution_chain(&recovered, &interrupted_drafts);
    assert_eq!(recovered.timestamp_unix_ms(), release.timestamp_unix_ms());
    interrupted.close().expect("close interrupted ledger");
}

/// Workflow #429 R-6b1 (register §1.314 R6B-7, §1.315; the ledger half): a recovered settlement
/// of the kind `stopped` is accepted from a `task.failed` terminal whose outcome is
/// `contained_task_cancelled`, with `runtime_ms` measured as a failure's (the terminal's time
/// less the run's task request's, 50 ms here), and its stored severity is its outcome's category;
/// it is refused from a success terminal and from a failed terminal of another code.
#[test]
fn r6b1_l1_a_stopped_settlement_is_recovered_only_from_a_cancelled_task_failure() {
    let root = TempDir::new().expect("stopped temp");
    let ledger = GlobalLedger::open(config(&root, "stopped-recovery-writer")).expect("ledger");
    let drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&ledger, &drafts);
    ledger
        .append(drafts.task_request.clone())
        .expect("task request");
    let terminal = ledger
        .append(drafts.task_failed_cancelled.clone())
        .expect("the stopped run's task failure");
    ledger
        .append(drafts.task_release.clone())
        .expect("task release");
    reconcile_scheduled_settlement(&ledger, &drafts.recovered_stopped_execution)
        .expect("recover the stopped run's settlement");
    let recovered = recovered_execution_fact(&ledger, &drafts.recovered_stopped_execution);
    assert_recovered_execution_chain(&recovered, &drafts);
    assert_eq!(recovered.timestamp_unix_ms(), terminal.timestamp_unix_ms());
    let EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) = recovered.payload()
    else {
        panic!("a recovered execution record");
    };
    assert_eq!(
        payload.policy_result(),
        &PolicyExecutionOutcome::Stopped {
            outcome: Outcome::new(actingcommand_contract::RuntimeErrorCode::ContainedTaskCancelled),
            runtime_ms: 50,
        }
    );
    // Its outcome's category (`contained_task_cancelled`: error).
    assert_eq!(recovered.severity(), EventSeverity::Error);
    ledger.close().expect("close the stopped ledger");

    let success_root = TempDir::new().expect("success temp");
    let success =
        GlobalLedger::open(config(&success_root, "stopped-success-writer")).expect("ledger");
    let success_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&success, &success_drafts);
    success
        .append(success_drafts.task_request.clone())
        .expect("task request");
    success
        .append(success_drafts.task_completed.clone())
        .expect("task completed");
    success
        .append(success_drafts.task_release.clone())
        .expect("task release");
    expect_recovered_execution_error(
        success,
        success_drafts.recovered_stopped_execution,
        LedgerCode::ScheduledExecutionRecoverySuccessConflict.as_str(),
    );

    let failure_root = TempDir::new().expect("failure temp");
    let failure =
        GlobalLedger::open(config(&failure_root, "stopped-failure-writer")).expect("ledger");
    let failure_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&failure, &failure_drafts);
    failure
        .append(failure_drafts.task_request.clone())
        .expect("task request");
    failure
        .append(failure_drafts.task_failed_warning.clone())
        .expect("a task failure of another code");
    failure
        .append(failure_drafts.task_release.clone())
        .expect("task release");
    expect_recovered_execution_error(
        failure,
        failure_drafts.recovered_stopped_execution,
        LedgerCode::ScheduledExecutionRecoveryFailureConflict.as_str(),
    );
}

/// Workflow #378 A3 (acceptance CL-L1, coordinator ruling 9): a failed terminal whose failure
/// point was severe (`failure_severe`) settles `Severe` though its code is not on the static
/// always-severe list.
#[test]
fn recovered_policy_execution_settles_a_failure_severe_terminal_severe() {
    let root = TempDir::new().expect("failure-severe temp");
    let ledger =
        GlobalLedger::open(config(&root, "failure-severe-recovery-writer")).expect("ledger");
    let drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&ledger, &drafts);
    ledger
        .append(drafts.task_request.clone())
        .expect("task request");
    ledger
        .append(drafts.task_failed_severe.clone())
        .expect("severe task failure of a recoverable code");
    ledger
        .append(drafts.task_release.clone())
        .expect("task release");
    reconcile_scheduled_settlement(&ledger, &drafts.recovered_severe_execution)
        .expect("a failure_severe terminal settles Severe");
    let recovered = recovered_execution_fact(&ledger, &drafts.recovered_severe_execution);
    assert_recovered_execution_chain(&recovered, &drafts);
    let EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) = recovered.payload()
    else {
        panic!("recovered execution payload");
    };
    assert!(matches!(
        payload.policy_result(),
        PolicyExecutionOutcome::Failed { failure }
            if failure.outcome.code().as_str() == RECOVERABLE_FAILURE_CODE
                && failure.failure_identity.is_none()
                && failure.original_class == PolicyFailureClass::Severe
    ));
    ledger.close().expect("close failure-severe ledger");
}

/// Workflow #378 A3 (acceptance CL-L1): the ledger re-derives the class from the terminal with
/// the shared function and refuses an execution whose class disagrees with it, in either
/// direction, with `scheduled_execution_recovery_failure_conflict`.
#[test]
fn recovered_policy_execution_refuses_a_class_the_terminal_does_not_give() {
    for severe_terminal in [false, true] {
        let drafts = scheduled_recovery_drafts();
        let (terminal, execution) = if severe_terminal {
            (
                &drafts.task_failed_severe,
                &drafts.recovered_warning_execution,
            )
        } else {
            (
                &drafts.task_failed_warning,
                &drafts.recovered_severe_execution,
            )
        };
        let root = TempDir::new().expect("class conflict temp");
        let ledger =
            GlobalLedger::open(config(&root, "class-conflict-recovery-writer")).expect("ledger");
        append_scheduled_execution_recovery_prefix(&ledger, &drafts);
        ledger
            .append(drafts.task_request.clone())
            .expect("task request");
        ledger.append(terminal.clone()).expect("task failure");
        ledger
            .append(drafts.task_release.clone())
            .expect("task release");
        expect_recovered_execution_error(
            ledger,
            execution.clone(),
            "scheduled_execution_recovery_failure_conflict",
        );
    }
}

#[test]
fn recovered_policy_execution_rejects_ambiguous_task_failure_evidence() {
    let legacy_root = TempDir::new().expect("legacy temp");
    let legacy =
        GlobalLedger::open(config(&legacy_root, "legacy-recovery-writer")).expect("ledger");
    let legacy_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&legacy, &legacy_drafts);
    legacy
        .append(legacy_drafts.task_request.clone())
        .expect("task request");
    legacy
        .append(legacy_drafts.task_failed_legacy.clone())
        .expect("legacy task failure");
    legacy
        .append(legacy_drafts.task_release.clone())
        .expect("task release");
    expect_recovered_execution_error(
        legacy,
        legacy_drafts.recovered_warning_execution,
        "scheduled_execution_recovery_failure_severity_ambiguous",
    );

    let invalid_root = TempDir::new().expect("invalid temp");
    let invalid =
        GlobalLedger::open(config(&invalid_root, "invalid-recovery-writer")).expect("ledger");
    let invalid_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&invalid, &invalid_drafts);
    invalid
        .append(invalid_drafts.task_request.clone())
        .expect("task request");
    invalid
        .append(invalid_drafts.task_failed_invalid.clone())
        .expect("invalid task failure");
    invalid
        .append(invalid_drafts.task_release.clone())
        .expect("task release");
    expect_recovered_execution_error(
        invalid,
        invalid_drafts.recovered_warning_execution,
        "scheduled_execution_recovery_failure_invalid",
    );

    let duplicate_root = TempDir::new().expect("duplicate terminal temp");
    let duplicate = GlobalLedger::open(config(
        &duplicate_root,
        "duplicate-terminal-recovery-writer",
    ))
    .expect("ledger");
    let duplicate_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&duplicate, &duplicate_drafts);
    duplicate
        .append(duplicate_drafts.task_request.clone())
        .expect("task request");
    duplicate
        .append(duplicate_drafts.task_failed_warning.clone())
        .expect("warning failure");
    duplicate
        .append(duplicate_drafts.task_failed_fatal.clone())
        .expect("conflicting fatal failure");
    duplicate
        .append(duplicate_drafts.task_release.clone())
        .expect("task release");
    expect_recovered_execution_error(
        duplicate,
        duplicate_drafts.recovered_warning_execution,
        "scheduled_execution_recovery_terminal_not_unique",
    );
}

#[test]
fn recovered_policy_execution_requires_one_matching_release() {
    let missing_root = TempDir::new().expect("missing release temp");
    let missing =
        GlobalLedger::open(config(&missing_root, "missing-release-writer")).expect("ledger");
    let missing_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&missing, &missing_drafts);
    missing
        .append(missing_drafts.task_request.clone())
        .expect("task request");
    missing
        .append(missing_drafts.task_failed_warning.clone())
        .expect("task failure");
    expect_recovered_execution_error(
        missing,
        missing_drafts.recovered_warning_execution,
        "scheduled_execution_recovery_release_not_unique",
    );

    let duplicate_root = TempDir::new().expect("duplicate release temp");
    let duplicate =
        GlobalLedger::open(config(&duplicate_root, "duplicate-release-recovery-writer"))
            .expect("ledger");
    let duplicate_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&duplicate, &duplicate_drafts);
    duplicate
        .append(duplicate_drafts.task_request.clone())
        .expect("task request");
    duplicate
        .append(duplicate_drafts.task_failed_warning.clone())
        .expect("task failure");
    duplicate
        .append(duplicate_drafts.task_release.clone())
        .expect("task release");
    duplicate
        .append(duplicate_drafts.duplicate_task_release.clone())
        .expect("duplicate task release");
    expect_recovered_execution_error(
        duplicate,
        duplicate_drafts.recovered_warning_execution,
        "scheduled_execution_recovery_release_not_unique",
    );

    let wrong_chain_root = TempDir::new().expect("wrong-chain release temp");
    let wrong_chain = GlobalLedger::open(config(
        &wrong_chain_root,
        "wrong-chain-release-recovery-writer",
    ))
    .expect("ledger");
    let wrong_chain_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&wrong_chain, &wrong_chain_drafts);
    wrong_chain
        .append(wrong_chain_drafts.task_request.clone())
        .expect("task request");
    wrong_chain
        .append(wrong_chain_drafts.task_failed_warning.clone())
        .expect("task failure");
    wrong_chain
        .append(wrong_chain_drafts.wrong_chain_task_release.clone())
        .expect("wrong-chain task release");
    expect_recovered_execution_error(
        wrong_chain,
        wrong_chain_drafts.recovered_warning_execution,
        "scheduled_execution_recovery_failure_conflict",
    );
}

/// UNSET-2 (register §1.296) adapts this test's first half on purpose: it pinned #670's rule R4
/// that a run with an effect record is never settled as interrupted. A run with its own release
/// (the failure path's, effect `performed`), an effect record and no terminal is now settled as
/// interrupted from that release. The second half is unchanged: two run-linked releases are
/// still refused.
#[test]
fn interrupted_policy_execution_recovery_accepts_effects_and_rejects_duplicate_release() {
    let effect_root = TempDir::new().expect("effect temp");
    let effect =
        GlobalLedger::open(config(&effect_root, "effect-recovery-writer")).expect("ledger");
    let effect_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&effect, &effect_drafts);
    effect
        .append(effect_drafts.task_effect.clone())
        .expect("task effect");
    let release = effect
        .append(effect_drafts.interrupted_release.clone())
        .expect("failure release");
    reconcile_scheduled_settlement(&effect, &effect_drafts.recovered_interrupted_execution)
        .expect("a run with an effect record and its own release is settled as interrupted");
    let recovered =
        recovered_execution_fact(&effect, &effect_drafts.recovered_interrupted_execution);
    assert_recovered_execution_chain(&recovered, &effect_drafts);
    assert_eq!(recovered.timestamp_unix_ms(), release.timestamp_unix_ms());
    effect.close().expect("close effect ledger");

    let duplicate_root = TempDir::new().expect("duplicate interrupted release temp");
    let duplicate = GlobalLedger::open(config(
        &duplicate_root,
        "duplicate-interrupted-release-writer",
    ))
    .expect("ledger");
    let duplicate_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&duplicate, &duplicate_drafts);
    duplicate
        .append(duplicate_drafts.interrupted_release.clone())
        .expect("failure release");
    duplicate
        .append(duplicate_drafts.duplicate_interrupted_release.clone())
        .expect("duplicate failure release");
    expect_recovered_execution_error(
        duplicate,
        duplicate_drafts.recovered_interrupted_execution,
        "scheduled_execution_recovery_release_not_unique",
    );
}

/// UNSET-2 (register §1.296): a run cut by a stop after it wrote its own release (the failure
/// path's, effect `performed`) and its inputs, and before its terminal, is settled as
/// interrupted from that release, once: the same settlement again is the recorded one and
/// appends nothing. The same run with a terminal is still refused: a run that has a terminal is
/// settled only from it (#670 R4), and an interrupted settlement is not its terminal's.
#[test]
fn unset2_own_release_with_inputs_settles_as_interrupted_and_a_terminal_still_refuses() {
    let root = TempDir::new().expect("own release temp");
    let ledger = GlobalLedger::open(config(&root, "own-release-recovery-writer")).expect("ledger");
    let drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&ledger, &drafts);
    ledger
        .append(drafts.task_request.clone())
        .expect("task request");
    ledger
        .append(drafts.task_input_intent.clone())
        .expect("input intent");
    ledger
        .append(drafts.task_input_committed.clone())
        .expect("input committed");
    let release = ledger
        .append(drafts.interrupted_release.clone())
        .expect("the run's own release");
    let completion =
        reconcile_scheduled_settlement(&ledger, &drafts.recovered_interrupted_execution)
            .expect("a run with inputs and its own release is settled as interrupted");
    assert_eq!(completion.event_type(), EventType::PolicyDispatchCompleted);
    let recovered = recovered_execution_fact(&ledger, &drafts.recovered_interrupted_execution);
    assert_recovered_execution_chain(&recovered, &drafts);
    assert_eq!(recovered.timestamp_unix_ms(), release.timestamp_unix_ms());
    let head = ledger.latest_sequence().expect("head after the settlement");
    let again = reconcile_scheduled_settlement(&ledger, &drafts.recovered_interrupted_execution)
        .expect("the same settlement again is the recorded one");
    assert_eq!(again.sequence(), completion.sequence());
    assert_eq!(
        ledger
            .latest_sequence()
            .expect("head after the second settlement"),
        head,
        "settled once"
    );
    ledger.close().expect("close own-release ledger");

    let terminal_root = TempDir::new().expect("own release with terminal temp");
    let terminal =
        GlobalLedger::open(config(&terminal_root, "own-release-terminal-writer")).expect("ledger");
    let terminal_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&terminal, &terminal_drafts);
    terminal
        .append(terminal_drafts.task_request.clone())
        .expect("task request");
    terminal
        .append(terminal_drafts.task_input_intent.clone())
        .expect("input intent");
    terminal
        .append(terminal_drafts.task_input_committed.clone())
        .expect("input committed");
    terminal
        .append(terminal_drafts.interrupted_release.clone())
        .expect("the run's own release");
    terminal
        .append(terminal_drafts.task_failed_warning.clone())
        .expect("the run's terminal");
    expect_recovered_execution_error(
        terminal,
        terminal_drafts.recovered_interrupted_execution,
        "scheduled_execution_recovery_failure_conflict",
    );
}

#[test]
fn recovered_policy_completion_requires_a_complete_local_chain() {
    let first_root = TempDir::new().expect("first temp");
    let second_root = TempDir::new().expect("second temp");
    let first = GlobalLedger::open(config(&first_root, "first-writer")).expect("first ledger");
    let second = GlobalLedger::open(config(&second_root, "second-writer")).expect("second ledger");
    let drafts = scheduled_recovery_drafts();
    append_scheduled_recovery_prefix(&first, &drafts);

    let error = reconcile_scheduled_settlement(&second, &drafts.execution)
        .expect_err("a recovery continuation cannot import another ledger's facts");

    assert_eq!(
        error.code(),
        "scheduled_execution_recovery_intent_not_unique"
    );
    assert!(!error.is_fatal());
    first.close().expect("close first ledger");
    second
        .close()
        .expect("a settlement refusal leaves the second ledger's writer running");
}

#[test]
fn recovered_policy_completion_rejects_missing_execution_and_lease_facts() {
    let missing_execution_root = TempDir::new().expect("missing execution temp");
    let missing_execution =
        GlobalLedger::open(config(&missing_execution_root, "missing-execution-writer"))
            .expect("ledger");
    let drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&missing_execution, &drafts);
    let error = reconcile_scheduled_settlement(&missing_execution, &drafts.execution)
        .expect_err("missing release must fail");
    assert_eq!(
        error.code(),
        "scheduled_execution_recovery_release_not_unique"
    );
    assert!(!error.is_fatal());
    missing_execution
        .close()
        .expect("a missing-execution refusal leaves the writer running");

    let missing_root = TempDir::new().expect("missing temp");
    let missing = GlobalLedger::open(config(&missing_root, "missing-writer")).expect("ledger");
    let drafts = scheduled_recovery_drafts();
    missing.append(drafts.intent).expect("intent");
    missing.append(drafts.admission).expect("admission");
    missing.append(drafts.execution.clone()).expect("execution");
    let error = reconcile_scheduled_settlement(&missing, &drafts.execution)
        .expect_err("missing lease fact must fail");
    assert_eq!(
        error.code(),
        "scheduled_execution_recovery_lease_not_unique"
    );
    assert!(!error.is_fatal());
    missing
        .close()
        .expect("a missing-evidence refusal leaves the writer running");
}

#[test]
fn recovered_policy_completion_rejects_duplicate_execution_evidence() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "duplicate-writer")).expect("ledger");
    let drafts = scheduled_recovery_drafts();
    append_scheduled_recovery_prefix(&ledger, &drafts);
    let duplicate = scheduled_recovery_drafts();
    ledger
        .append(duplicate.execution)
        .expect("append conflicting execution");

    let error = reconcile_scheduled_settlement(&ledger, &drafts.execution)
        .expect_err("duplicate execution must fail");

    assert_eq!(error.code(), "scheduled_execution_recovery_not_unique");
    assert!(!error.is_fatal());
    ledger
        .close()
        .expect("a duplicate refusal leaves the writer running");
}

/// Coordinator ruling on #670 (R4; verification N-2): a run that has a terminal is settled
/// from it, so the ledger refuses an interrupted settlement for it, in both shapes: a terminal
/// before the start's recovered release (grant chain, `not_performed`), and a terminal before
/// the end that ended its lease (here its expiry).
#[test]
fn interrupted_policy_execution_recovery_refuses_a_run_that_has_a_terminal() {
    let release_root = TempDir::new().expect("recovered release temp");
    let release = GlobalLedger::open(config(&release_root, "terminal-then-recovered-release"))
        .expect("ledger");
    let release_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&release, &release_drafts);
    release
        .append(release_drafts.task_failed_warning.clone())
        .expect("task terminal");
    release
        .append(release_drafts.recovered_release_after_terminal.clone())
        .expect("recovered release");
    expect_recovered_execution_error(
        release,
        release_drafts.interrupted_execution_after_terminal,
        "scheduled_execution_recovery_interruption_conflict",
    );

    let expiry_root = TempDir::new().expect("expiry temp");
    let expiry = GlobalLedger::open(config(&expiry_root, "terminal-then-expiry")).expect("ledger");
    let expiry_drafts = scheduled_recovery_drafts();
    append_scheduled_execution_recovery_prefix(&expiry, &expiry_drafts);
    expiry
        .append(expiry_drafts.task_failed_warning.clone())
        .expect("task terminal");
    expiry
        .append(expiry_drafts.lease_expired_after_terminal.clone())
        .expect("lease expiry");
    expect_recovered_execution_error(
        expiry,
        expiry_drafts.interrupted_execution_after_terminal,
        "scheduled_execution_recovery_interruption_conflict",
    );
}

#[test]
fn query_filters_by_sequence_and_all_typed_correlation_ids() {
    store_contract::query_filters_by_sequence_and_all_typed_correlation_ids(
        GlobalLedger::open,
        |config| {
            GlobalLedger::open_read_only(config, |_| None)
                .map(Box::new)
                .map(store_contract::ContractReadOnly::Segment)
        },
    );
}

#[test]
fn query_pages_are_bounded_ordered_and_pinned_to_the_requested_snapshot() {
    store_contract::query_pages_are_bounded_ordered_and_pinned_to_the_requested_snapshot(
        GlobalLedger::open,
    );
}

#[test]
fn indexed_event_pages_visit_history_once_and_retain_only_each_page() {
    const EVENT_COUNT: u64 = 4_096;
    const PAGE_EVENTS: usize = 64;

    let events = (1..=EVENT_COUNT)
        .map(|sequence| {
            PersistedEvent::from_sanitized(sequence, event("evt-linear-page"))
                .expect("persisted event")
        })
        .collect::<Vec<_>>();
    let indexes = projection::EventIndexes::from_events(&events);
    let query = EventQuery {
        event_type: Some(EventType::CommandReceived),
        origin_module: Some(OriginModule::Actingctl),
        ..EventQuery::default()
    };
    let mut after_sequence = 0;
    let mut total_visited = 0;
    let mut max_retained = 0;
    let mut page_count = 0;

    while after_sequence < EVENT_COUNT {
        let (page, visited) = indexes.query_page_with_visit_count(
            &events,
            &query,
            after_sequence,
            EVENT_COUNT,
            PAGE_EVENTS,
        );
        assert!(!page.is_empty());
        total_visited += visited;
        max_retained = max_retained.max(page.len());
        page_count += 1;
        after_sequence = page.last().expect("page tail").sequence();
    }

    assert_eq!(page_count, EVENT_COUNT as usize / PAGE_EVENTS);
    assert_eq!(total_visited, EVENT_COUNT as usize);
    assert_eq!(max_retained, PAGE_EVENTS);
    let (missing, visited) = indexes.query_page_with_visit_count(
        &events,
        &EventQuery {
            event_type: Some(EventType::FactPublished),
            ..EventQuery::default()
        },
        0,
        EVENT_COUNT,
        PAGE_EVENTS,
    );
    assert!(missing.is_empty());
    assert_eq!(visited, 0);
    for absent in [
        EventQuery {
            origin_module: Some(OriginModule::Runtime),
            ..EventQuery::default()
        },
        EventQuery {
            diagnostic_code: Some(DiagnosticCode::CommandRejected),
            ..EventQuery::default()
        },
    ] {
        let (page, visited) =
            indexes.query_page_with_visit_count(&events, &absent, 0, EVENT_COUNT, PAGE_EVENTS);
        assert!(page.is_empty());
        assert_eq!(visited, 0, "missing module/code uses its empty index");
    }
}

#[test]
fn subscription_replays_after_cursor_then_receives_live_events() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
    let first = ledger.append(event("evt-one")).expect("append one");
    let replay = ledger.append(event("evt-two")).expect("append two");

    let mut subscription = ledger
        .subscribe(SubscriptionCursor {
            after_sequence: first.sequence(),
        })
        .expect("subscribe");
    assert_eq!(
        subscription
            .recv_timeout(Duration::from_secs(1))
            .expect("replay event"),
        replay
    );

    let live = ledger.append(event("evt-three")).expect("append live");
    assert_eq!(
        subscription
            .recv_timeout(Duration::from_secs(1))
            .expect("live event"),
        live
    );
}

mod subscription {
    use super::*;

    #[test]
    fn subscription_registration_does_not_clone_unbounded_history() {
        let temp = TempDir::new().expect("temp");
        let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
        for index in 0..32 {
            ledger
                .append(event(&format!("evt-registration-{index}")))
                .expect("append history");
        }

        let subscription = ledger
            .subscribe_with_options(
                SubscriptionCursor::default(),
                SubscriptionOptions::new(2).expect("subscription options"),
            )
            .expect("subscribe");

        assert!(subscription.replay.is_empty());
        assert_eq!(subscription.replay_through_sequence(), 32);
    }

    #[test]
    fn replay_pages_are_bounded_and_writer_remains_responsive() {
        let temp = TempDir::new().expect("temp");
        let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
        for index in 0..8 {
            ledger
                .append(event(&format!("evt-page-{index}")))
                .expect("append history");
        }
        let mut subscription = ledger
            .subscribe_with_options(
                SubscriptionCursor::default(),
                SubscriptionOptions::new(2).expect("subscription options"),
            )
            .expect("subscribe");

        assert_eq!(
            subscription
                .recv_timeout(Duration::from_secs(1))
                .expect("first replay")
                .sequence(),
            1
        );
        assert!(subscription.replay.len() <= 1);

        let live = ledger
            .append(event("evt-writer-responsive"))
            .expect("writer remains responsive");
        let mut sequences = vec![1];
        while sequences.len() < 9 {
            sequences.push(
                subscription
                    .recv_timeout(Duration::from_secs(1))
                    .expect("remaining replay or live")
                    .sequence(),
            );
            assert!(subscription.replay.len() <= 1);
        }
        assert_eq!(sequences, (1..=live.sequence()).collect::<Vec<_>>());
    }

    #[test]
    fn paged_replay_then_live_is_gap_free_and_ordered() {
        let temp = TempDir::new().expect("temp");
        let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
        for index in 0..5 {
            ledger
                .append(event(&format!("evt-ordered-{index}")))
                .expect("append history");
        }
        let mut subscription = ledger
            .subscribe_with_options(
                SubscriptionCursor { after_sequence: 1 },
                SubscriptionOptions::new(2).expect("subscription options"),
            )
            .expect("subscribe");
        let live = ledger
            .append(event("evt-ordered-live"))
            .expect("append live");

        let mut sequences = Vec::new();
        while sequences.len() < 5 {
            sequences.push(
                subscription
                    .recv_timeout(Duration::from_secs(1))
                    .expect("ordered event")
                    .sequence(),
            );
        }

        assert_eq!(sequences, vec![2, 3, 4, 5, live.sequence()]);
    }

    #[test]
    fn subscription_lag_is_absorbing_and_discards_buffered_events() {
        let temp = TempDir::new().expect("temp");
        let ledger = GlobalLedger::open(config(&temp, "writer-one").with_subscription_capacity(1))
            .expect("ledger");
        ledger.append(event("evt-replay")).expect("append replay");
        let mut subscription = ledger
            .subscribe_with_options(
                SubscriptionCursor::default(),
                SubscriptionOptions::new(1).expect("subscription options"),
            )
            .expect("subscribe");

        ledger.append(event("evt-live-one")).expect("first live");
        ledger.append(event("evt-live-two")).expect("second live");

        let first = subscription
            .recv_timeout(Duration::from_secs(1))
            .expect_err("lag must preempt buffered events");
        let second = subscription
            .recv_timeout(Duration::from_secs(1))
            .expect_err("lag must remain terminal");
        assert_eq!(first.code(), "subscription_lagged");
        assert_eq!(first, second);
        assert!(subscription.replay.is_empty());
    }

    #[test]
    fn terminal_writer_failure_preempts_replay_and_is_stable() {
        let temp = TempDir::new().expect("temp");
        let mut ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
        for index in 0..3 {
            ledger
                .append(event(&format!("evt-terminal-{index}")))
                .expect("append history");
        }
        let mut subscription = ledger
            .subscribe_with_options(
                SubscriptionCursor::default(),
                SubscriptionOptions::new(2).expect("subscription options"),
            )
            .expect("subscribe");
        let terminal = GlobalLedgerError::fatal_untyped("test_terminal", "test_writer_failure");
        ledger
            .sender
            .as_ref()
            .expect("writer sender")
            .send(WriterCommand::TestTerminalFailure {
                error: terminal.clone(),
            })
            .expect("inject terminal failure");

        let first = subscription
            .recv_timeout(Duration::from_secs(1))
            .expect_err("terminal error must preempt replay");
        let second = subscription
            .recv_timeout(Duration::from_secs(1))
            .expect_err("terminal error must be stable");
        assert_eq!(first, terminal);
        assert_eq!(second, terminal);
        assert!(subscription.replay.is_empty());

        ledger.sender.take();
        let writer = ledger.writer.take().expect("writer handle");
        assert_eq!(
            writer
                .join()
                .expect("writer must not panic")
                .expect_err("writer must return terminal error"),
            terminal
        );
    }

    #[test]
    fn resume_cursor_recovers_every_missing_event() {
        let temp = TempDir::new().expect("temp");
        let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
        for index in 0..6 {
            ledger
                .append(event(&format!("evt-resume-{index}")))
                .expect("append history");
        }
        let options = SubscriptionOptions::new(4).expect("subscription options");
        let mut first = ledger
            .subscribe_with_options(SubscriptionCursor::default(), options)
            .expect("first subscription");
        assert_eq!(
            first
                .recv_timeout(Duration::from_secs(1))
                .expect("first event")
                .sequence(),
            1
        );
        assert_eq!(
            first
                .recv_timeout(Duration::from_secs(1))
                .expect("second event")
                .sequence(),
            2
        );
        let resume = first.resume_cursor();
        drop(first);

        let mut resumed = ledger
            .subscribe_with_options(resume, options)
            .expect("resumed subscription");
        let mut sequences = Vec::new();
        while sequences.len() < 4 {
            sequences.push(
                resumed
                    .recv_timeout(Duration::from_secs(1))
                    .expect("resumed event")
                    .sequence(),
            );
        }
        assert_eq!(sequences, vec![3, 4, 5, 6]);
    }

    #[test]
    fn future_cursor_remains_gap_free() {
        let temp = TempDir::new().expect("temp");
        let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
        let mut subscription = ledger
            .subscribe_with_options(
                SubscriptionCursor { after_sequence: 3 },
                SubscriptionOptions::new(1).expect("subscription options"),
            )
            .expect("subscribe");

        for index in 1..=3 {
            ledger
                .append(event(&format!("evt-future-{index}")))
                .expect("append suppressed event");
        }
        assert_eq!(
            subscription
                .recv_timeout(Duration::from_millis(50))
                .expect_err("events through the future cursor stay suppressed")
                .code(),
            "subscription_timeout"
        );
        let visible = ledger
            .append(event("evt-future-visible"))
            .expect("append visible event");
        assert_eq!(
            subscription
                .recv_timeout(Duration::from_secs(1))
                .expect("visible event"),
            visible
        );
        assert_eq!(subscription.resume_cursor().after_sequence, 4);
    }

    #[test]
    fn invalid_replay_page_size_is_rejected() {
        for page_size in [0, 1025] {
            let error = SubscriptionOptions::new(page_size).expect_err("invalid page size");
            assert_eq!(error.code(), "invalid_replay_page_size");
            assert!(error.is_fatal());
        }
        assert!(SubscriptionOptions::new(1).is_ok());
        assert!(SubscriptionOptions::new(1024).is_ok());
    }

    #[test]
    fn local_terminal_state_detaches_writer_registration() {
        let (sender, _commands) = mpsc::sync_channel(1);
        let (_live, live) = mpsc::sync_channel(1);
        let (_terminal, terminal) = mpsc::sync_channel(1);
        let liveness = Arc::new(());
        let weak = Arc::downgrade(&liveness);
        let mut subscription = LedgerSubscription {
            sender,
            replay: VecDeque::new(),
            replay_fetch_after_sequence: 0,
            last_delivered_sequence: 0,
            replay_through_sequence: 0,
            replay_page_events: 1,
            reply_timeout: GlobalLedger::REPLY_TIMEOUT,
            live,
            terminal,
            terminal_error: None,
            liveness: Some(liveness),
        };

        let terminal = GlobalLedgerError::fatal(
            LedgerCode::SubscriptionReplayInvalid.code(),
            LedgerLocation::ValidateReplayPage.location(),
        );
        assert_eq!(subscription.latch_terminal(terminal.clone()), terminal);
        assert!(weak.upgrade().is_none());
        assert_eq!(subscription.terminal_error, Some(terminal));
    }
}

#[test]
fn subscription_reports_timeout_and_clean_close_separately() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
    let mut subscription = ledger
        .subscribe(SubscriptionCursor::default())
        .expect("subscribe");

    let timeout = subscription
        .recv_timeout(Duration::from_millis(50))
        .expect_err("empty subscription must time out");
    assert_eq!(timeout.code(), "subscription_timeout");
    assert!(!timeout.is_fatal());

    ledger
        .append(event("evt-buffered-before-close"))
        .expect("append buffered event");
    ledger.close().expect("close ledger");
    let closed = subscription
        .recv_timeout(Duration::from_millis(50))
        .expect_err("closed subscription must report closure");
    assert_eq!(closed.code(), "subscription_closed");
    assert!(!closed.is_fatal());
    assert_eq!(
        subscription
            .recv_timeout(Duration::from_millis(50))
            .expect_err("clean closure must remain latched"),
        closed
    );
}

#[test]
fn dropped_subscription_does_not_block_remaining_live_subscribers() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "writer-one").with_subscription_capacity(1))
        .expect("ledger");
    drop(
        ledger
            .subscribe(SubscriptionCursor::default())
            .expect("dropped subscription"),
    );
    let mut active = ledger
        .subscribe(SubscriptionCursor::default())
        .expect("active subscription");

    let event = ledger.append(event("evt-active")).expect("append event");
    assert_eq!(
        active
            .recv_timeout(Duration::from_secs(1))
            .expect("active subscriber event"),
        event
    );
}

#[test]
fn dropped_subscription_response_does_not_register_a_live_sender() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
    let (response, dropped_receiver) = mpsc::sync_channel(1);
    drop(dropped_receiver);
    ledger
        .sender
        .as_ref()
        .expect("writer sender")
        .send(WriterCommand::Subscribe {
            cursor: SubscriptionCursor::default(),
            response,
        })
        .expect("enqueue dropped subscription response");
    let (count_response, count_receiver) = mpsc::sync_channel(1);
    ledger
        .sender
        .as_ref()
        .expect("writer sender")
        .send(WriterCommand::TestSubscriberCount {
            response: count_response,
        })
        .expect("enqueue subscriber count");

    assert_eq!(
        count_receiver
            .recv_timeout(Duration::from_secs(1))
            .expect("subscriber count"),
        0
    );
}

#[test]
fn dropped_future_cursor_subscription_is_pruned_before_cursor_is_crossed() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
    drop(
        ledger
            .subscribe(SubscriptionCursor {
                after_sequence: 100,
            })
            .expect("future subscription"),
    );

    ledger
        .append(event("evt-before-future-cursor"))
        .expect("append before cursor");
    let (count_response, count_receiver) = mpsc::sync_channel(1);
    ledger
        .sender
        .as_ref()
        .expect("writer sender")
        .send(WriterCommand::TestSubscriberCount {
            response: count_response,
        })
        .expect("request subscriber count");

    assert_eq!(
        count_receiver
            .recv_timeout(Duration::from_secs(1))
            .expect("subscriber count"),
        0
    );
}

#[test]
fn subscription_reports_terminal_writer_failure() {
    store_contract::subscription_reports_terminal_writer_failure(GlobalLedger::open);
}

#[test]
fn slow_subscription_receives_bounded_lag_failure() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "writer-one").with_subscription_capacity(1))
        .expect("ledger");
    let mut subscription = ledger
        .subscribe(SubscriptionCursor::default())
        .expect("subscribe");

    ledger.append(event("evt-lag-one")).expect("first event");
    ledger.append(event("evt-lag-two")).expect("second event");

    let (count_response, count_receiver) = mpsc::sync_channel(1);
    ledger
        .sender
        .as_ref()
        .expect("writer sender")
        .send(WriterCommand::TestSubscriberCount {
            response: count_response,
        })
        .expect("request subscriber count after lag");
    assert_eq!(
        count_receiver
            .recv_timeout(Duration::from_secs(1))
            .expect("subscriber count after lag"),
        0
    );

    let first = subscription
        .recv_timeout(Duration::from_secs(1))
        .expect_err("lagged subscriber must receive its lag");
    let second = subscription
        .recv_timeout(Duration::from_secs(1))
        .expect_err("lag failure must remain terminal");
    assert_eq!(first.code(), "subscription_lagged");
    // #419 SUB-LAG-1: the lag ends only this subscription; it is not a ledger fault.
    assert!(!first.is_fatal());
    assert_eq!(second, first);
}

#[test]
fn subscription_suppresses_events_before_a_future_cursor() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
    let mut subscription = ledger
        .subscribe(SubscriptionCursor { after_sequence: 3 })
        .expect("subscribe");

    for event_id in ["evt-one", "evt-two", "evt-three"] {
        ledger
            .append(event(event_id))
            .expect("append suppressed event");
    }
    let timeout = subscription
        .recv_timeout(Duration::from_millis(50))
        .expect_err("future cursor must suppress earlier live events");
    assert_eq!(timeout.code(), "subscription_timeout");

    let visible = ledger
        .append(event("evt-four"))
        .expect("append visible event");
    assert_eq!(
        subscription
            .recv_timeout(Duration::from_secs(1))
            .expect("future cursor event"),
        visible
    );
}

#[test]
fn cli_projection_is_concise_and_correlated() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
    let correlation = correlation_id();
    let expected_correlation = *correlation.transport();
    ledger
        .append(event_with_links(
            "evt-cli",
            EventLinksDraft::default().with_correlation_id(correlation),
            AuditInput::new(),
        ))
        .expect("append");

    let projected = ledger
        .project(
            EventQuery {
                correlation_id: Some(expected_correlation),
                ..EventQuery::default()
            },
            ProjectionProfile::Cli,
        )
        .expect("project");

    assert_eq!(projected.len(), 1);
    assert_eq!(
        projected[0].links.correlation_id(),
        Some(&expected_correlation)
    );
    assert!(matches!(projected[0].payload, ProjectionPayload::Omitted));
}

#[test]
fn ui_projection_exposes_sanitized_state_without_secret_fields() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
    let secret = "C:\\private\\token";
    ledger
        .append(event_with_links(
            "evt-ui",
            EventLinksDraft::default(),
            AuditInput::new().with_account(secret),
        ))
        .expect("append");

    let projected = ledger
        .project(EventQuery::default(), ProjectionProfile::Ui)
        .expect("project");

    assert_eq!(projected.len(), 1);
    let payload = serde_json::to_string(&projected[0].payload).expect("sanitized payload");
    assert!(matches!(projected[0].payload, ProjectionPayload::Public(_)));
    assert!(!payload.contains(secret));
}

#[test]
fn ui_projection_hides_forensic_fields_while_lab_retains_them() {
    const MACHINE_PATH: &str = r"C:\private\folder\capture trace (α).json";
    const BASENAME: &str = "capture trace (α).json";
    let machine_audit = format!(
        "basename:{}|sha256:{:x}",
        serde_json::to_string(BASENAME).expect("canonical basename JSON"),
        Sha256::digest(MACHINE_PATH.as_bytes())
    );
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
    let persisted = ledger
        .append(event_with_links(
            "evt-projection-separation",
            EventLinksDraft::default(),
            AuditInput::new()
                .with_account("secret-value")
                .with_authentication("authentication-value")
                .with_machine_path(MACHINE_PATH),
        ))
        .expect("append");

    let ui = ledger
        .project(EventQuery::default(), ProjectionProfile::Ui)
        .expect("UI project");
    let ui_payload = serde_json::to_string(&ui[0].payload).expect("UI payload");
    assert!(!ui_payload.contains(MACHINE_PATH));
    assert!(!ui_payload.contains(BASENAME));
    assert!(!ui_payload.contains(&machine_audit));
    assert!(!ui_payload.contains("sha256:"));
    assert!(!ui_payload.contains("authentication_redacted"));

    let normal = ledger
        .project(EventQuery::default(), ProjectionProfile::Normal)
        .expect("Normal project");
    assert_eq!(normal[0].payload, ui[0].payload);
    let normal_payload = serde_json::to_string(&normal[0].payload).expect("Normal payload");
    assert!(!normal_payload.contains(MACHINE_PATH));
    assert!(!normal_payload.contains(BASENAME));
    assert!(!normal_payload.contains(&machine_audit));

    let lab = ledger
        .project(EventQuery::default(), ProjectionProfile::Lab)
        .expect("Lab project");
    let lab_payload = serde_json::to_string(&lab[0].payload).expect("Lab payload");
    assert!(!lab_payload.contains(MACHINE_PATH));
    assert!(lab_payload.contains("sha256:"));
    assert!(lab_payload.contains("authentication_redacted"));
    let lab_value = serde_json::to_value(&lab[0].payload).expect("Lab payload value");
    assert_eq!(
        lab_value["payload"]["payload"]["data"]["audit"]["machine_path"],
        machine_audit
    );
    assert_eq!(lab[0].schema_version, persisted.schema_version());
    assert_eq!(lab[0].sensitivity, persisted.sensitivity());
}

#[test]
fn lab_projection_exposes_full_sanitized_fact() {
    for open in [GlobalLedger::open, sqlite_contract::open] {
        let temp = TempDir::new().expect("temp");
        let ledger = open(config(&temp, "writer-one")).expect("ledger");
        let persisted = ledger
            .append(event_with_links(
                "evt-lab",
                EventLinksDraft::default().with_run_id(run_id()),
                AuditInput::new(),
            ))
            .expect("append");

        let projected = ledger
            .project(EventQuery::default(), ProjectionProfile::Lab)
            .expect("project");

        assert_eq!(projected.len(), 1);
        assert_eq!(projected[0].sequence, persisted.sequence());
        assert_eq!(projected[0].schema_version, persisted.schema_version());
        assert_eq!(projected[0].sensitivity, persisted.sensitivity());
        assert_eq!(&projected[0].links, persisted.links());
        assert_eq!(
            projected[0].payload,
            ProjectionPayload::Full(Box::new(persisted.payload().clone()))
        );
        assert!(projected[0].artifacts.is_empty());
        let drafts = scheduled_recovery_drafts();
        let result = ledger
            .append(drafts.task_completed)
            .expect("Runtime result");
        let lab_query = EventQuery {
            view: Some(actingcommand_contract::LedgerView::Lab),
            ..EventQuery::default()
        };
        assert!(
            ledger
                .query_page(lab_query.clone(), 0, result.sequence(), 10)
                .unwrap()
                .is_empty()
        );
        let anchor = ledger
            .append(drafts.task_request)
            .expect("Lab request anchor");
        assert!(
            ledger
                .query_page(lab_query.clone(), 0, result.sequence(), 10)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            ledger
                .query_page(lab_query.clone(), 0, anchor.sequence(), 10)
                .unwrap(),
            vec![result.clone(), anchor.clone()]
        );
        for (snapshot, expected) in [
            (result.sequence(), Vec::new()),
            (
                anchor.sequence(),
                vec![*result.event_id(), *anchor.event_id()],
            ),
        ] {
            let page = ledger
                .project_view_page(
                    lab_query.clone(),
                    ProjectionProfile::Lab,
                    actingcommand_contract::RuntimeEventQueryPageRequest::default()
                        .at_snapshot(snapshot)
                        .unwrap(),
                )
                .unwrap();
            assert_eq!(
                page.events()
                    .iter()
                    .map(|event| event.event_id)
                    .collect::<Vec<_>>(),
                expected
            );
            assert_eq!(page.snapshot_ledger_position(), snapshot);
            assert_eq!(
                page.read_scope().unwrap().scanned_through_position,
                snapshot
            );
        }
        ledger.close().unwrap();
    }
}

#[test]
fn indexes_rebuild_after_reopen() {
    store_contract::indexes_rebuild_after_reopen(GlobalLedger::open);
}

#[test]
fn query_intersects_multiple_links_in_sequence_order() {
    let temp = TempDir::new().expect("temp");
    let ledger = GlobalLedger::open(config(&temp, "writer-one")).expect("ledger");
    let instance = instance_id();
    let request = request_id();
    let other_request = request_id();
    let expected_instance = *instance.transport();
    let expected_request = *request.transport();
    let first = ledger
        .append(event_with_links(
            "evt-intersection-first",
            EventLinksDraft::default()
                .with_instance_id(instance)
                .with_request_id(request),
            AuditInput::new(),
        ))
        .expect("first matching event");
    ledger
        .append(event_with_links(
            "evt-intersection-other",
            EventLinksDraft::default()
                .with_instance_id(instance)
                .with_request_id(other_request),
            AuditInput::new(),
        ))
        .expect("nonmatching event");
    let second = ledger
        .append(event_with_links(
            "evt-intersection-second",
            EventLinksDraft::default()
                .with_instance_id(instance)
                .with_request_id(request),
            AuditInput::new(),
        ))
        .expect("second matching event");

    let matching = ledger
        .query(EventQuery {
            instance_id: Some(expected_instance),
            request_id: Some(expected_request),
            ..EventQuery::default()
        })
        .expect("intersection query");
    assert_eq!(matching, vec![first.clone(), second.clone()]);
    assert_eq!(
        ledger
            .query(EventQuery {
                instance_id: Some(expected_instance),
                request_id: Some(expected_request),
                from_sequence: Some(second.sequence()),
                ..EventQuery::default()
            })
            .expect("bounded intersection query"),
        vec![second]
    );
}

fn segment_paths(root: &Path) -> Vec<PathBuf> {
    let mut paths = fs::read_dir(root.join("segments"))
        .expect("segments")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect::<Vec<_>>();
    paths.sort();
    paths
}

fn read_events(root: &Path) -> Vec<PersistedEvent> {
    let mut events = Vec::new();
    for path in segment_paths(root) {
        let text = fs::read_to_string(path).expect("segment text");
        for line in text.lines() {
            let value: Value = serde_json::from_str(line).expect("line JSON");
            let stored: StoredEventRecord =
                serde_json::from_value(value["event"].clone()).expect("stored event");
            events.push(stored.into_event().expect("persisted event"));
        }
    }
    events
}

fn write_owner_metadata(root: &Path, active: bool, valid: bool) {
    fs::create_dir_all(root).expect("root");
    let content = if valid {
        serde_json::json!({
            "schema_version": "actingcommand.ledger-writer.v2",
            "owner_id": "previous-owner",
            "pid": 999_999_u32,
            "active": active,
            "started_at_unix_ms": 1_u64,
            "closed_at_unix_ms": Value::Null
        })
        .to_string()
    } else {
        "{not-json".to_string()
    };
    fs::write(root.join("writer.lock"), content).expect("owner metadata");
}

#[test]
fn sha256_fingerprinter_requires_non_empty_private_salt() {
    let error = Sha256SecretFingerprinter::new([]).expect_err("empty fingerprinter salt must fail");

    assert_eq!(error.code(), "invalid_redactor_config");
}

#[test]
fn sha256_fingerprinter_returns_fixed_lowercase_fingerprint() {
    let fingerprinter = Sha256SecretFingerprinter::new(b"private-salt").expect("fingerprinter");

    let fingerprint = fingerprinter
        .fingerprint(SecretField::AccountIdentity, "secret-value")
        .expect("fingerprint");

    assert!(fingerprint.as_str().starts_with("sha256:"));
    assert_eq!(fingerprint.as_str().len(), 71);
    assert!(
        fingerprint.as_str()[7..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    );
    assert!(!fingerprint.as_str().contains("secret-value"));
}

// Workflow #398 RD-1b, test row T3 (model-398 v1.1 §3.4, §12): a handset's serial is recorded
// only as its fingerprint under the ledger's salt. The same salt and serial give the same
// fingerprint, another salt gives another one, and the fingerprint is never the serial.
#[test]
fn rd1b_t3_a_device_serial_fingerprint_follows_the_salt_and_never_is_the_serial() {
    const SERIAL: &str = "TESTSERIAL0001";
    let fingerprint = |salt: &[u8], serial: &str| {
        Sha256SecretFingerprinter::new(salt)
            .expect("fingerprinter")
            .fingerprint(SecretField::DeviceSerial, serial)
            .expect("device serial fingerprint")
    };
    let first = fingerprint(b"neutral-salt-a", SERIAL);
    assert_eq!(first, fingerprint(b"neutral-salt-a", SERIAL));
    assert_ne!(first, fingerprint(b"neutral-salt-b", SERIAL));
    assert_ne!(first, fingerprint(b"neutral-salt-a", "TESTSERIAL0002"));
    assert_ne!(first.as_str(), SERIAL);
    assert!(!first.as_str().contains(SERIAL));
    assert!(first.as_str().starts_with("sha256:"));
}

// Workflow #479 ACIB-2 (apps/acib, its README): the iOS bridge acib names a phone by a key it
// makes itself, of the identifier usbmuxd lists, by this fingerprinter's function for a handset's
// serial. acib depends on no crate of the Runtime, so the two implementations hold one test
// vector, the same literal salt, identifier and expected string, asserted here and in acib's
// own test (`key::tests::the_key_function_gives_the_test_vector_the_ledger_gives`).
#[test]
fn acib2_the_device_key_test_vector_is_the_device_serial_fingerprint() {
    let fingerprint = Sha256SecretFingerprinter::new(b"acib-and-ledger-shared-test-salt")
        .expect("fingerprinter")
        .fingerprint(SecretField::DeviceSerial, "TESTSERIAL0001")
        .expect("device serial fingerprint");
    assert_eq!(
        fingerprint.as_str(),
        "sha256:b74e1be265fea5ee2fd1b1b2243df7dcb16530f24a6b1bef41b050f8b2f427bf"
    );
}

#[test]
fn config_debug_redacts_owner_and_root() {
    let temp = TempDir::new().expect("temp");
    let owner = "private-writer-owner";
    let config = config(&temp, owner);

    let debug = format!("{config:?}");

    assert!(!debug.contains(&temp.path().display().to_string()));
    assert!(!debug.contains(owner));
    assert!(debug.contains("<redacted-root>"));
    assert!(debug.contains("<redacted-owner-id>"));
}

#[test]
fn shutdown_waits_for_a_full_ingress_queue_to_drain() {
    let (sender, receiver) = mpsc::sync_channel(1);
    let (prefill_response, _prefill_receiver) = mpsc::sync_channel(1);
    sender
        .send(WriterCommand::Shutdown {
            response: prefill_response,
        })
        .expect("fill queue");
    // The hand-built writer holds the full queue until the test releases it.
    let (release, released) = mpsc::channel::<()>();
    let writer = thread::spawn(move || {
        released.recv().expect("writer released");
        let _ = receiver.recv().expect("prefill");
        if let WriterCommand::Shutdown { response } = receiver.recv().expect("shutdown") {
            response.send(Ok(())).expect("shutdown response");
        }
        Ok(())
    });
    // Workflow #383 AO-2: every writer has its capture queue; this one has no spill thread.
    let queue = Arc::new(
        super::capture::CaptureQueue::new(
            super::LedgerCapturePolicy::default(),
            None,
            sender.clone(),
        )
        .expect("capture queue"),
    );
    let ledger = GlobalLedger {
        // LN-5 (#422): the default rows of one page of a history read.
        history_page_rows: super::history::DEFAULT_HISTORY_PAGE_ROWS,
        sender: Some(sender),
        writer: Some(writer),
        commit_statistics: Arc::new(CommitStatistics::new(0).expect("statistics")),
        deferred: Mutex::new(Vec::new()),
        reply_timeout: GlobalLedger::REPLY_TIMEOUT,
        // Incident 12-27: no read of it waives the reply limit.
        reply_limit_waivers: Arc::default(),
        waived_threads: super::WaivedThreads::default(),
        probe: None,
        queue,
        spill: None,
        // #411 A51: no close bound, so the close waits as long as the writer runs.
        close_timeout: None,
        clock: super::write_failure::process_clock(),
        writer_work: Arc::new(super::WriterWork::default()),
        // LN-9 (#422): a writer without a failure plan has no scrub.
        scrub: None,
        // Workflow #468 S2a: and so no run index fill.
        run_facts: None,
        // Workflow #285 M1: nor a usage tally that says anything.
        usage_tally: Arc::default(),
        // Since 0.12.193: nor a background copy of its log, which then says nothing.
        wal: None,
        closing_reports: Vec::new(),
        // LN-7c Q (#422): a hand-built writer has no frame query database; the check interval
        // is `ledger_observer.read_check_vm_steps`'s default.
        frame_query_database: None,
        read_check_vm_steps: super::read_work::DEFAULT_READ_CHECK_VM_STEPS,
        // #422 QR-1: a hand-built writer reads its pages itself.
        reader_pool: None,
        reader_pool_finding: None,
        // #422 W1-8 (P30): and publishes no point.
        read_points: None,
    };
    let (closing_sender, closing) = mpsc::channel();
    let (done_sender, done_receiver) = mpsc::channel();
    thread::spawn(move || {
        let _ = closing_sender.send(());
        let _ = done_sender.send(ledger.close());
    });

    // The close begins while the writer still holds the full queue, so it cannot be answered yet.
    closing.recv_timeout(BARRIER_WAIT).expect("close begins");
    assert!(
        matches!(done_receiver.try_recv(), Err(mpsc::TryRecvError::Empty)),
        "close must wait while the ingress queue is full"
    );
    release.send(()).expect("release the writer");
    let result = done_receiver
        .recv_timeout(BARRIER_WAIT)
        .expect("close must not deadlock");

    result.expect("close");
}

#[test]
fn second_writer_is_rejected_while_first_is_alive() {
    let temp = TempDir::new().expect("temp");
    let first = GlobalLedger::open(config(&temp, "writer-one")).expect("first writer");

    let error =
        GlobalLedger::open(config(&temp, "writer-two")).expect_err("second writer must fail");

    assert_eq!(error.code(), "writer_conflict");
    first.close().expect("close first");
}

#[test]
fn malformed_writer_metadata_is_fatal_without_path_disclosure() {
    let temp = TempDir::new().expect("temp");
    write_owner_metadata(temp.path(), true, false);

    let error =
        GlobalLedger::open(config(&temp, "writer-one")).expect_err("malformed metadata must fail");

    assert_eq!(error.code(), "malformed_owner_metadata");
    assert!(
        !error
            .to_string()
            .contains(&temp.path().display().to_string())
    );
}

#[test]
fn contradictory_writer_metadata_is_fatal() {
    let cases = [
        serde_json::json!({
            "schema_version": "actingcommand.ledger-writer.v2",
            "owner_id": "previous-owner",
            "pid": 42,
            "active": true,
            "started_at_unix_ms": 10,
            "closed_at_unix_ms": 11
        }),
        serde_json::json!({
            "schema_version": "actingcommand.ledger-writer.v2",
            "owner_id": "previous-owner",
            "pid": 42,
            "active": false,
            "started_at_unix_ms": 10,
            "closed_at_unix_ms": Value::Null
        }),
    ];
    for metadata in cases {
        let temp = TempDir::new().expect("temp");
        fs::write(temp.path().join("writer.lock"), metadata.to_string()).expect("metadata");

        let error = GlobalLedger::open(config(&temp, "writer-new"))
            .expect_err("contradictory metadata must fail");

        assert_eq!(error.code(), "malformed_owner_metadata");
    }
}

#[test]
fn backward_close_wall_clock_is_valid_diagnostic_metadata() {
    let temp = TempDir::new().expect("temp");
    fs::write(
        temp.path().join("writer.lock"),
        serde_json::json!({
            "schema_version": "actingcommand.ledger-writer.v2",
            "owner_id": "previous-owner",
            "pid": 42,
            "active": false,
            "started_at_unix_ms": 10,
            "closed_at_unix_ms": 9
        })
        .to_string(),
    )
    .expect("metadata");

    GlobalLedger::open(config(&temp, "writer-new"))
        .expect("wall-clock ordering is diagnostic only")
        .close()
        .expect("close writer");
}

#[test]
fn stale_active_owner_is_recovered_explicitly() {
    let temp = TempDir::new().expect("temp");
    write_owner_metadata(temp.path(), true, true);

    GlobalLedger::open(config(&temp, "writer-new"))
        .expect("recover writer")
        .close()
        .expect("close");

    let events = read_events(temp.path());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type(), EventType::LedgerRecovered);
    assert_eq!(events[0].sequence(), 1);
}

#[test]
fn append_assigns_contiguous_sequences_across_reopen() {
    let temp = TempDir::new().expect("temp");
    let first = GlobalLedger::open(config(&temp, "writer-one")).expect("first");
    assert_eq!(
        first
            .append(event("evt-one"))
            .expect("append one")
            .sequence(),
        1
    );
    first.close().expect("close first");

    let second = GlobalLedger::open(config(&temp, "writer-two")).expect("second");
    assert_eq!(
        second
            .append(event("evt-two"))
            .expect("append two")
            .sequence(),
        2
    );
    second.close().expect("close second");

    let sequences = read_events(temp.path())
        .into_iter()
        .map(|event| event.sequence())
        .collect::<Vec<_>>();
    assert_eq!(sequences, vec![1, 2]);
}

// Workflow #382 L-4 (test plan §4 #17): the Segment writer-open corruption tests (LED-R2) are
// retired as duplicates of the legacy-parser rows of read_only_tests.rs, and
// `duplicate_event_id_is_fatal` (LED-R3) as a duplicate of the store contract's `event_trace`.
mod store_contract;

#[path = "tests/forensics_cli.rs"]
mod forensics_cli;
#[path = "tests/forensics_read_only.rs"]
mod forensics_read_only;
#[path = "tests/missing_material.rs"]
mod missing_material;
#[path = "tests/process.rs"]
mod process;
#[path = "tests/sealed_global_ledger.rs"]
pub(super) mod sealed_global_ledger;

#[path = "tests/sqlite_contract.rs"]
pub(super) mod sqlite_contract;
#[path = "tests/sqlite_prefix.rs"]
mod sqlite_prefix;
#[path = "tests/sqlite_selection.rs"]
mod sqlite_selection;
// Workflow #285 R2: the frame view and the eviction proofs of a ledger without its reclaimed records
// are those it had with them.
#[path = "tests/gate_285_r2_frames.rs"]
mod gate_285_r2_frames;

#[path = "tests/fixture.rs"]
mod fixture;
#[path = "tests/gate_l2.rs"]
mod gate_l2;
#[path = "tests/retention_events.rs"]
mod retention_events;
// Workflow #395 (LEDG-395): per-phase deadlines of the offline material and runtime fact reads.
#[path = "tests/gate_395.rs"]
mod gate_395;
// Workflow #382 L-5b: replay refuses an eviction intent that carries retired failed-run evidence.
#[path = "tests/gate_l5b.rs"]
mod gate_l5b;
// Workflow #383 AO-1: retry, dump, fatal stop and import (test rows AO1-a to AO1-k).
#[path = "tests/gate_383_ao1.rs"]
mod gate_383_ao1;
// Since 0.12.195 (contracts/ledger-observer.md §9.4): a start imports from a dump the record closing a
// prior owner that the dump's own writer was writing, and refuses any other.
#[path = "tests/gate_dump_prior_epoch.rs"]
mod gate_dump_prior_epoch;
// #411 A51 (ledger key 51): a Lab page is bounded by its candidates, a writer read stops at its
// work budget, and the close waits for the writer at most its bound.
#[path = "tests/gate_411_a51.rs"]
mod gate_411_a51;
// Workflow #336 PKG-S2: package facts name packages by label and a digest member is not read.
#[path = "tests/gate_pkg_s2.rs"]
mod gate_pkg_s2;
// Workflow #336 PKG-S3: a dispatch intent names no package digest and one that does is not read.
#[path = "tests/gate_pkg_s3.rs"]
mod gate_pkg_s3;
// Workflow #357 DB-3s: a multi select's record follows its tap intents and reads back.
#[path = "tests/gate_357_db3s.rs"]
mod gate_357_db3s;
// Workflow #411 BT-LR (ledger keys 54, 55): ledger revision 4's records read back on a formal
// root, and the writer admits a run's refused effect and capped operation only in order.
#[path = "tests/gate_411_bt_lr.rs"]
mod gate_411_bt_lr;
// Workflow #383 AO-2 (ledger observer §7, §8, §10, §11.1).
#[path = "tests/gate_383_ao2.rs"]
mod gate_383_ao2;
// Workflow #382 L-3 G5 (LED-I1): an uncertain COMMIT of a joint record stops the writer with its
// readback classification.
#[path = "tests/gate_l3_g5.rs"]
mod gate_l3_g5;
// Workflow #382 L-3 G8 (LED-I3, LED-I8): the subscription contracts on the SQLite store.
#[path = "tests/gate_l3_g8.rs"]
mod gate_l3_g8;
// #419 SUB-LAG-1: a lag ends only that subscription, never fatal; a writer failure is still
// fatal to every subscriber.
#[path = "tests/gate_sub_lag_1.rs"]
mod gate_sub_lag_1;
// Workflow #382 L-3 G9 (LED-I5): the formal open reads each row once and no material.
#[path = "tests/gate_l3_g9.rs"]
mod gate_l3_g9;
// Workflow #382 A-4 G8 (LED-I5): the check-config preview's selected open and verify, counted.
#[path = "tests/gate_382_a4_g8.rs"]
mod gate_382_a4_g8;
// Workflow #411 A4: `actingledger events` reads only its range, counted, with the same report.
#[path = "tests/gate_0121_a4.rs"]
mod gate_0121_a4;
// ROUT-L RL-1c follow-up (#411 L1; 0.12 wave 1 W1-9, fix round 1; since 0.12.205 by a report's
// reader): the read of one run under a deadline stops wherever it passes and keeps none of the run.
#[path = "tests/gate_rl1c_follow.rs"]
mod gate_rl1c_follow;
// #411 A24 (ledger key 50): the offline facts read takes its snapshot at the latest time through
// its position.
#[path = "tests/gate_411_a24.rs"]
mod gate_411_a24;
// LN-5 (#422, LEAN-L): the writer's reads and its append checks read the history from the store.
#[path = "tests/gate_ln5.rs"]
mod gate_ln5;
// LN-6 (#422, LEAN-L): the Runtime's view pages and artifact resolution read the store.
#[path = "tests/gate_ln6.rs"]
mod gate_ln6;
// #422 LN-TUNE: a paged history read reads and authenticates each row once.
#[path = "tests/gate_ln_tune.rs"]
mod gate_ln_tune;
// LN-7 (#422, LEAN-L §3.5): an old artifact's identity is read through its index. #422 LN-7c Q:
// the frame cleaner's query decides the live frames of A6's case fixture as the full view does
// (T-eq).
#[path = "tests/gate_ln7.rs"]
mod gate_ln7;
// LN-8 (#422, LEAN-L §3.2 step 2, §6): the writer open authenticates the meta row, the end of the
// rows and the newest records only; damage in that tail is refused at open, damage in an older row
// by its read and by `ledger-maintenance verify --full`.
#[path = "tests/gate_ln8.rs"]
mod gate_ln8;
// #422 LN-8d: on a history whose live frames span it, the open's SQLite work per record it reads
// does not grow with the history, and the open's deadline stops its retention read.
#[path = "tests/gate_ln8d.rs"]
mod gate_ln8d;
// #422 LN-9: the paced background scrub finds old damage within one pass, keeps its rate and
// never holds the writer.
#[path = "tests/gate_ln9.rs"]
mod gate_ln9;
// #422 LN-7c R: the frame index of payload-only pointers, written with each batch, filled at the
// open (gap and backfill) and checked by the scrub.
#[path = "tests/gate_ln7c_r.rs"]
mod gate_ln7c_r;
// #422 LN-WS: no read can make a write fail: a request's read stops inside a statement at its
// budget, its history statements are bounded spans from the window's first record, and an append
// behind it commits.
#[path = "tests/gate_ln_ws.rs"]
mod gate_ln_ws;
// The production stop of 2026-12-27: an append waits until it is written or the probe judged its
// writer stalled, and a scheduled settlement reads its decision from its dispatch intent on.
#[path = "tests/gate_incident_1227.rs"]
mod gate_incident_1227;
// #422 LN-7c O: the open reads the owner records of the two latest owner epochs (and of the older
// owners a start may still close) and keeps the owner state, the frame cleaner's decisions and the
// startup closes of the read of every owner record; a dump present at the open makes it read every
// owner record.
#[path = "tests/gate_ln7c_o.rs"]
mod gate_ln7c_o;
// #422 LN-7c Q: the frame cleaner by ledger query: T-eq on a production-shaped history, the
// evidence-frame rule (T-evidence), the open that reads no frame (T-open) and the stop (T-pace).
#[path = "tests/gate_ln7c_q.rs"]
mod gate_ln7c_q;
// The diagnostic JSON objects of ended runs: statement D answers `remove` only when every
// condition holds, on a real formal root.
#[path = "tests/gate_diag_evict.rs"]
mod gate_diag_evict;
// #422 LN-7c V: `ledger-maintenance verify` checks the frame cleaner's statements against the full
// view: a matching root reports nothing, a consistently wrong frame index row is reported.
#[path = "tests/gate_ln7c_v.rs"]
mod gate_ln7c_v;
// #422 IDLE-OV: a view page reads the Lab relations only when it needs them: an empty page never
// reads them and is never refused for them; the Lab view still gets them.
#[path = "tests/gate_idle_ov.rs"]
mod gate_idle_ov;
// #422 QR-1: view pages are read by the Runtime writer's reader pool, off the writer thread, and
// the frame cleaner's trim reaches the writer in bounded chunks.
#[path = "tests/gate_qr1.rs"]
mod gate_qr1;
// #422 QR-2: a page asked without run recovery reads no run's context; a reader-pool thread reads
// the Lab relations once per snapshot, for a few snapshots, and a window's start once.
#[path = "tests/gate_qr2.rs"]
mod gate_qr2;
// #422 LN-OFF-1: the bounded offline snapshot (`open_metadata`): the writer open's checks, the
// reader pool's pages at a pinned point, a point read for material, a deadline per read, pages of
// at most their limit with a cursor to the rest.
#[path = "tests/gate_ln_off1.rs"]
mod gate_ln_off1;
// #422 LN-VERIFY: `ledger-maintenance verify` without flags reads what the start's open reads, the
// same rows however long the history, and does not complete a pending eviction.
#[path = "tests/gate_ln_verify.rs"]
mod gate_ln_verify;
// #422 RB-1: the reader pool builds its Lab relations once in the background and its pages read
// only the records after the build: the same pages with and without it, no full-history read on
// a linked page, a failed build said as a warning, a new anchor naming an old request.
#[path = "tests/gate_rb1.rs"]
mod gate_rb1;
// #422 W1-8: the QR-1 leftovers and the published read point: the persistent proof set (P27), a
// pool page with real proofs, the pool's budget refusal and the trim's keep rule (P28), the pool's
// page times (P29) and the published head (P30).
#[path = "tests/gate_w1_8.rs"]
mod gate_w1_8;
// #422 RA-1: the Runtime's artifact resolution is answered by the reader pool, off the writer
// thread, with the writer's answers; the writer resolves only when no reader serves.
#[path = "tests/gate_ra1.rs"]
mod gate_ra1;
// Workflow 114-A (register §1.236): the index keys and the durability of `policy.not_run_changed`.
#[path = "tests/gate_114a.rs"]
mod gate_114a;
// Workflow #429 RG-STOP (register §1.337): a record whose outcome code is of the ladder class
// `planned_stop` is no failure of the run-recovery grouping.
#[path = "tests/gate_429_rg_stop.rs"]
mod gate_429_rg_stop;
// Workflow #463 S1-10 (register §1.430): a Lab pin's admission looks first whether a Lab anchor,
// stored or staged, names its trigger's request or correlation, by index; it reads every Lab
// relation only when none does, with the same answer, on both stores.
#[path = "tests/gate_463_s110.rs"]
mod gate_463_s110;
// Workflow #503 FR-1 (register §1.527): a run open at its epoch's end holds no frame, an open run
// of the current epoch holds its instance and statement W names it; statement L answers a frame's
// own links; statement C answers only what was recorded after its head.
#[path = "tests/gate_503_fr1.rs"]
mod gate_503_fr1;
// Workflow #512: an event query's policy task prefix, judged alike by the in-memory indexes and the
// writer's history read on both stores (the SQLite view pages are the forensics crate's gate).
#[path = "tests/gate_512.rs"]
mod gate_512;
// Workflow #392 (`runtime-client` 22): a page asked `with_sampling` on the segment store carries each
// effect intent's sampling evidence (the SQLite view pages are the forensics crate's gate).
#[path = "tests/gate_392_rev22.rs"]
mod gate_392_rev22;
// LIFECYCLE-PHASE (`runtime-client` 26): a page asked `with_lifecycle_phase` on the segment store
// carries each runtime lifecycle record's phase (the SQLite view pages are the forensics crate's
// gate).
#[path = "tests/gate_rc26_lifecycle.rs"]
mod gate_rc26_lifecycle;
// RUN-LEASE-END (O1): a run of the current epoch whose lease was released or expired without a
// terminal holds no frame of its instance; the full view classes the frames as the query does.
#[path = "tests/gate_run_lease_end.rs"]
mod gate_run_lease_end;
// The production stop of 2026-12-27 (register §1.574): no commit copies the write-ahead log back, the
// background copy does, and the scrub's whole-file check keeps its own interval and gives its
// snapshot back once the log passes its limit.
#[path = "tests/gate_wal_1227.rs"]
mod gate_wal_1227;
// Since 0.12.196: how far the scrub is lies in the ledger, a restart goes on there, and a round
// missing for too long is said.
#[path = "tests/gate_scrub_1227.rs"]
mod gate_scrub_1227;
// Since 0.12.200: the scrub's whole-file check reads the file table by table, under a log limit of its
// own, waits for the log between two tables and goes on with the tables left.
#[path = "tests/gate_scrub_tables_1228.rs"]
mod gate_scrub_tables_1228;
// Since 0.12.206: a start's index reads are a listing and batches no read budget stops, told as of the
// listing; the one load that goes on past the budget says so while it does.
#[path = "tests/gate_index_read.rs"]
mod gate_index_read;
