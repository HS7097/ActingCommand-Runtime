// SPDX-License-Identifier: AGPL-3.0-only

// The production stop of 2026-12-27 (`contracts/ledger-observer.md` §9.1, §9.5;
// `contracts/ledger-store.md`, "The records of a settlement"): one commit took 21 s, an append
// behind it stopped waiting after its 10 s reply limit and the Runtime stopped, though the record
// was written; the two starts after it failed on the settlement of the runs the stop had cut,
// whose read walked the whole policy history for longer than the same limit. The ledger's part:
// - L1: with a commit held 30 s by the writer's clock, below the probe's limit, the append in it, an
//   append behind it and a joint append wait past the reply limit and are written, once each; a
//   read beside them still ends at the limit, not fatal;
// - L2: a commit held past `flush_attempt_stall_ms` still stops the writer, and every append that
//   waits ends with `ledger_write_failed` while the writer is still held, the one in the held
//   commit, which the writer never answers, too;
// - L3: a write whose writer ended without answering it ends with `writer_unavailable`, not never;
//   an answer sent before that end is the answer;
// - L4: while the reply limit is waived, a read waits out a held commit as an append does; once the
//   waiver is dropped, the limit is back;
// - L5: a settlement read from its dispatch intent takes at most 1.5 times the SQLite work after a
//   policy history four times as long;
// - L6: the records it reads from the intent on are, one for one, those of the read of the whole
//   history, at every stage of the decision and with a second record of the decision under other
//   links; the settlement from the intent on is the one the whole read gives;
// - L7: so is the end of a lease that has no release of its run's, read from the lease's grant on.
//
// The commit is held by the writer stall gate, which the test releases; the probe reads a clock the
// test drives. The only real waits are the reply limit, `REPLY_TIMEOUT`, and four of them in L4.

use super::*;
use crate::global::sqlite::SqliteLedgerStore;
use crate::global::storage::unique_lease_end;
use crate::global::{
    GlobalLedger, GlobalLedgerConfig, LedgerFailurePlan, LedgerFailureSink, LedgerTransactionWork,
    LedgerWritePolicy, LedgerWriterCommandKind, Sha256SecretFingerprinter,
    TransactionStateObservation, TransactionWorkError,
};
use crate::{LedgerCode, LedgerLocation, PersistedEvent, WriterStallGate, WriterStatementRecorder};
use actingcommand_contract::{
    ApprovalDecisionRecord, ApprovalDisposition, ApprovalPayloadDraft, ApprovalReasonCode,
    ApprovalTarget, LeasePriority, OwnerEpoch, SanitizedEventDraft, VerifiedArtifactReference,
};
use actingcommand_runtime_database::RuntimeTransaction;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

// The writer's owner id and the fingerprint salt: neutral fixture words.
const OWNER: &str = "ledger-incident-1227";
const SALT: &[u8] = b"ledger-incident-1227-fixture";
// The records' time.
const AT_MS: u64 = 1_752_147_200_000;
// The reply limit a read waits (`writer_reply_timeout_ms`), short so that it passes in the test.
const REPLY_TIMEOUT: Duration = Duration::from_millis(200);
// The writer's policy: the shipped stall limit, one attempt, and a probe that looks every
// millisecond.
const STALL_MS: u64 = 120_000;
const PROBE_MS: u64 = 1;
const DUMP_MAX_BYTES: u64 = 1_073_741_824;
// L1: how long the commit is held by the writer's clock.
const HELD_MS: u64 = 30_000;
// L5: two policy histories, one four times the other, in dispatch intents.
const SMALL_HISTORY: u64 = 300;
const LARGE_HISTORY: u64 = 1_200;
// The decision of `scheduled_recovery_drafts`.
const DECISION: &str = "decision:recovery-fixture";

/// The Runtime's stop, as the failure plan's sink is told it.
struct Stops(Mutex<mpsc::Sender<Outcome>>);

impl LedgerFailureSink for Stops {
    fn write_retried(&self, _outcome: &Outcome) {}

    fn stop(&self, outcome: &Outcome) {
        let _ = self.0.lock().expect("stop reports").send(outcome.clone());
    }
}

/// A writer with a failure plan, as the running Runtime's, on a clock the test drives.
struct RuntimeWriter {
    ledger: GlobalLedger,
    clock: Arc<AtomicU64>,
    stops: mpsc::Receiver<Outcome>,
    root: TempDir,
}

fn runtime_writer() -> RuntimeWriter {
    let root = TempDir::new().expect("candidate root");
    let clock = Arc::new(AtomicU64::new(0));
    let reading = Arc::clone(&clock);
    let (stopped, stops) = mpsc::channel();
    let epoch: OwnerEpoch = *identifiers()
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport();
    let plan = LedgerFailurePlan::new(
        LedgerWritePolicy::new(1, vec![0], STALL_MS, PROBE_MS, DUMP_MAX_BYTES)
            .expect("write policy"),
        &root.path().canonicalize().expect("state root"),
        None,
        epoch,
        AT_MS,
    )
    .with_sink(Arc::new(Stops(Mutex::new(stopped))) as Arc<dyn LedgerFailureSink>)
    .with_clock(Arc::new(move || reading.load(Ordering::SeqCst)));
    let ledger = GlobalLedger::open_sqlite_candidate(
        GlobalLedgerConfig::new(root.path(), OWNER)
            .with_failure_plan(plan)
            .with_reply_timeout(REPLY_TIMEOUT),
        sqlite_contract::database(root.path()),
    )
    .expect("the writer opens with its failure plan");
    RuntimeWriter {
        ledger,
        clock,
        stops,
        root,
    }
}

fn salt() -> Sha256SecretFingerprinter {
    Sha256SecretFingerprinter::new(SALT).expect("fingerprint salt")
}

fn draft(
    ids: &IdentifierIssuer,
    module: OriginModule,
    links: EventLinksDraft,
    payload: EventPayloadDraft,
) -> SanitizedEventDraft {
    EventDraft::new(
        ids.mint_event_id().expect("event id"),
        AT_MS,
        EventSeverity::Info,
        EventOrigin::new(EventSource::Scheduler, module, EventActor::Scheduler),
        links,
        payload,
    )
    .sanitize(&salt())
    .expect("a fixture draft")
}

/// A joint record (`append_transaction` takes an approval decision) whose work changes nothing.
fn joint(ids: &IdentifierIssuer) -> SanitizedEventDraft {
    EventDraft::new(
        ids.mint_event_id().expect("event id"),
        AT_MS,
        EventSeverity::Info,
        EventOrigin::new(EventSource::Ui, OriginModule::Governance, EventActor::User),
        EventLinksDraft::default()
            .with_request_id(ids.mint_request_id().expect("request id"))
            .with_correlation_id(ids.mint_correlation_id().expect("correlation id"))
            .with_action_id(ids.mint_action_id().expect("action id")),
        ApprovalPayloadDraft::decision(
            ApprovalDecisionRecord::new(
                "approval:fixture-1227",
                ApprovalDisposition::Approved,
                ApprovalTarget::Catalog {
                    catalog_hash: format!("sha256:{}", "d".repeat(64)),
                    catalog_version: 1,
                },
                ApprovalReasonCode::new("user_confirmed").expect("approval reason"),
            )
            .expect("approval record"),
            AuditInput::new(),
        )
        .into(),
    )
    .sanitize(&salt())
    .expect("an approval decision draft")
}

struct NoWork;

impl LedgerTransactionWork for NoWork {
    fn apply(
        &self,
        _transaction: &RuntimeTransaction<'_, '_>,
        _event: &PersistedEvent,
    ) -> Result<(), TransactionWorkError> {
        Ok(())
    }

    fn observe(
        &self,
        _transaction: &RuntimeTransaction<'_, '_>,
    ) -> Result<TransactionStateObservation, TransactionWorkError> {
        Ok(TransactionStateObservation::Unknown)
    }
}

/// The dispatch intent of `decision_id`, another decision's than the fixture's, under links of
/// its own.
fn other_intent(ids: &IdentifierIssuer, decision_id: &str) -> SanitizedEventDraft {
    draft(
        ids,
        OriginModule::Policy,
        EventLinksDraft::default()
            .with_instance_id(ids.mint_instance_id().expect("instance id"))
            .with_request_id(ids.mint_request_id().expect("request id"))
            .with_correlation_id(ids.mint_correlation_id().expect("correlation id"))
            .with_task_id(ids.mint_task_id().expect("task id"))
            .with_run_id(ids.mint_run_id().expect("run id"))
            .with_action_id(ids.mint_action_id().expect("action id")),
        PolicyPayloadDraft::dispatch_intent(
            PolicyDispatchEventData {
                decision_id: decision_id.to_owned(),
                task_id: "task:incident-1227".to_owned(),
                instance_id: "instance:incident-1227".to_owned(),
                operation_id: "operation:incident-1227".to_owned(),
                procedure_binding_digest: format!("sha256:{}", "2".repeat(64)),
                reason_chain_id: format!("reason:{decision_id}"),
                reasons: vec![PolicyReasonRecord(Outcome::relayed("placement_selected"))],
                catalog_hash: format!("sha256:{}", "3".repeat(64)),
                catalog_version: 1,
                input_ledger_position: 1,
                fact_snapshot_id: "snapshot:incident-1227".to_owned(),
                approval_fact_ids: vec![],
                urgency_milli: 100,
            },
            AuditInput::new(),
        )
        .into(),
    )
}

#[test]
fn i1227_l1_appends_behind_a_commit_held_30_s_wait_for_it_and_are_written_once() {
    let writer = runtime_writer();
    let ledger = &writer.ledger;
    let head = ledger.latest_sequence().expect("head");
    let drafts = [event("held"), event("behind"), joint(&identifiers())];
    let written = drafts
        .iter()
        .map(|draft| *draft.event_id())
        .collect::<Vec<_>>();
    let [held, behind, with_work] = drafts;
    let stall = WriterStallGate::arm(writer.root.path()).expect("writer stall gate");
    let (read, waiting, appended) = thread::scope(|scope| {
        let held = scope.spawn(move || ledger.append(held));
        let reached = stall.wait_held_commit(BARRIER_WAIT);
        let behind = scope.spawn(move || ledger.append(behind));
        let with_work = scope.spawn(move || ledger.append_transaction(with_work, Box::new(NoWork)));
        writer.clock.store(HELD_MS, Ordering::SeqCst);
        // This read waits its whole limit, and the append in the held commit waited before it.
        let read = ledger.latest_sequence();
        let waiting =
            reached && !held.is_finished() && !behind.is_finished() && !with_work.is_finished();
        stall.release();
        (
            read,
            waiting,
            [held.join(), behind.join(), with_work.join()],
        )
    });
    let read = read.expect_err("a read keeps the reply limit");
    assert_eq!(read.code(), LedgerCode::WriterResponseTimeout.as_str());
    assert!(!read.is_fatal(), "{read:?}");
    assert!(waiting, "no append ended while the commit was held");
    for appended in appended {
        appended
            .expect("the append's thread")
            .expect("the append waited for its commit");
    }
    let mut records = ledger
        .query(EventQuery {
            from_sequence: Some(head + 1),
            ..EventQuery::default()
        })
        .expect("the records after the head")
        .iter()
        .map(|record| *record.event_id())
        .collect::<Vec<_>>();
    let mut written = written;
    records.sort();
    written.sort();
    assert_eq!(records, written, "each record is written once");
    assert!(
        writer.stops.try_recv().is_err(),
        "a commit held below the probe's limit stops nothing"
    );
    writer.ledger.close().expect("close");
}

#[test]
fn i1227_l2_a_commit_stalled_past_the_probes_limit_ends_every_append_that_waits() {
    let writer = runtime_writer();
    let ledger = &writer.ledger;
    let (held, behind) = (event("held"), event("behind"));
    let stall = WriterStallGate::arm(writer.root.path()).expect("writer stall gate");
    let (ended, ends) = mpsc::channel();
    let (reached, early, ends) = thread::scope(|scope| {
        let end = ended.clone();
        scope.spawn(move || {
            let _ = end.send(ledger.append(held));
        });
        let reached = stall.wait_held_commit(BARRIER_WAIT);
        scope.spawn(move || {
            let _ = ended.send(ledger.append(behind));
        });
        let early = writer.stops.try_recv().is_ok();
        writer.clock.store(STALL_MS + 1, Ordering::SeqCst);
        // Both end while the writer is still held in its commit.
        let ends = [
            ends.recv_timeout(BARRIER_WAIT),
            ends.recv_timeout(BARRIER_WAIT),
        ];
        stall.release();
        (reached, early, ends)
    });
    assert!(reached, "the first append is held in its commit");
    assert!(!early, "within the probe's limit no stop");
    for end in ends {
        let error = end
            .expect("the append ends once the probe judged the commit stalled")
            .expect_err("a stalled commit is no success");
        assert_eq!(error.code(), LedgerCode::LedgerWriteFailed.as_str());
        assert!(error.is_fatal(), "{error:?}");
    }
    let stop = writer
        .stops
        .recv_timeout(BARRIER_WAIT)
        .expect("the probe stops the writer");
    assert!(stop.is(LedgerCode::LedgerWriteFailed), "{stop:?}");
    assert_eq!(
        stop.value("timeout_ms"),
        Some(&serde_json::json!(STALL_MS)),
        "{stop:?}"
    );
    writer
        .ledger
        .close()
        .expect_err("the stalled writer ended with its failure");
}

#[test]
fn i1227_l3_a_write_whose_writer_ended_without_an_answer_is_refused() {
    let RuntimeWriter { ledger, root, .. } = runtime_writer();
    ledger
        .sender
        .as_ref()
        .expect("writer sender")
        .send(WriterCommand::TestTerminalFailure {
            error: GlobalLedgerError::fatal_untyped("test_terminal", "test_writer_failure"),
        })
        .expect("inject a terminal failure");
    // std has no blocking wait on a thread's end short of `join`, which takes the handle the wait
    // under test reads (as in `idle_writer_health_reports_exit_without_business_commands`).
    let deadline = Instant::now() + BARRIER_WAIT;
    while ledger.check_writer_health().is_ok() {
        assert!(
            Instant::now() < deadline,
            "the ended writer's thread returns"
        );
        thread::yield_now();
    }

    // The queue of a writer that ended keeps the reply channels of the records it still holds:
    // nobody answers them and nobody drops them.
    let (kept, unanswered) = mpsc::sync_channel::<()>(1);
    let error = ledger
        .receive_written(unanswered, LedgerLocation::AppendEvent.location())
        .expect_err("nobody answers");
    assert_eq!(error.code(), LedgerCode::WriterUnavailable.as_str());
    assert_eq!(error.operation(), LedgerLocation::AppendEvent.as_str());
    assert!(error.is_fatal(), "{error:?}");
    drop(kept);

    let (answer, answered) = mpsc::sync_channel(1);
    answer.send(7_u8).expect("an answer sent before the end");
    assert_eq!(
        ledger
            .receive_written(answered, LedgerLocation::AppendEvent.location())
            .expect("the answer"),
        7
    );
    ledger
        .close()
        .expect_err("the writer ended with the injected failure");
    drop(root);
}

#[test]
fn i1227_l4_a_waived_reply_limit_lets_a_read_wait_out_a_held_commit() {
    let writer = runtime_writer();
    let ledger = &writer.ledger;
    let head = ledger.latest_sequence().expect("head");
    let stall = WriterStallGate::arm(writer.root.path()).expect("writer stall gate");
    let draft = event("held");
    let (reached, early, answer) = thread::scope(|scope| {
        scope.spawn(move || ledger.append(draft));
        let reached = stall.wait_held_commit(BARRIER_WAIT);
        let waiver = ledger.waive_reply_limit();
        let (answered, answers) = mpsc::channel();
        scope.spawn(move || {
            let _ = answered.send(ledger.latest_sequence());
        });
        // Four reply limits pass and the read has not ended.
        let early = answers.recv_timeout(4 * REPLY_TIMEOUT);
        stall.release();
        let answer = answers.recv_timeout(BARRIER_WAIT);
        drop(waiver);
        (reached, early, answer)
    });
    assert!(reached, "the append is held in its commit");
    assert!(early.is_err(), "the read ended at its limit: {early:?}");
    assert_eq!(
        answer
            .expect("the read ends once the commit does")
            .expect("the head"),
        head + 1
    );

    let stall = WriterStallGate::arm(writer.root.path()).expect("writer stall gate");
    ledger
        .append_deferred(event("held again"))
        .expect("accepted");
    let reached = stall.wait_held_commit(BARRIER_WAIT);
    let read = ledger.latest_sequence();
    stall.release();
    assert!(reached, "the second append is held in its commit");
    assert_eq!(
        read.expect_err("the limit is back").code(),
        LedgerCode::WriterResponseTimeout.as_str()
    );
    let confirmed = ledger.confirm_deferred(BARRIER_WAIT).expect("the reply");
    assert_eq!(confirmed.committed.len(), 1, "{confirmed:?}");
    writer.ledger.close().expect("close");
}

/// The SQLite virtual-machine steps of the statements one settlement of an interrupted run reads
/// with, from its dispatch intent on, after `history` dispatch intents of other decisions.
fn settlement_steps(history: u64) -> u64 {
    let root = TempDir::new().expect("candidate root");
    let ledger = sqlite_contract::open(config(&root, OWNER)).expect("a SQLite ledger");
    let ids = identifiers();
    for index in 0..history {
        ledger
            .append_deferred(other_intent(
                &ids,
                &format!("decision:incident-1227-{index}"),
            ))
            .expect("accepted");
    }
    let confirmed = ledger
        .confirm_deferred(Duration::from_secs(600))
        .expect("the history's replies");
    assert_eq!(
        confirmed.committed.len() as u64,
        history,
        "the history is written: {:?}",
        confirmed.failed
    );
    let drafts = scheduled_recovery_drafts();
    let intent = ledger.append(drafts.intent.clone()).expect("intent");
    for draft in [
        &drafts.lease_granted,
        &drafts.admission,
        &drafts.interrupted_release,
    ] {
        ledger.append(draft.clone()).expect("the run's record");
    }
    let recorder = WriterStatementRecorder::arm(root.path()).expect("the statement recorder");
    let completion = ledger
        .reconcile_scheduled_policy_settlement(
            recovery_execution_data(&drafts.recovered_interrupted_execution),
            Some(intent.sequence()),
        )
        .expect("the run is settled as interrupted");
    assert_eq!(completion.event_type(), EventType::PolicyDispatchCompleted);
    // A command is recorded once it has replied: one more read makes it visible.
    ledger.latest_sequence().expect("the head");
    let steps = recorder
        .take()
        .iter()
        .filter(|command| {
            command.command == LedgerWriterCommandKind::ReconcileScheduledPolicySettlement
        })
        .flat_map(|command| command.statements.iter())
        .map(|statement| statement.vm_steps)
        .sum();
    drop(recorder);
    ledger.close().expect("close");
    steps
}

#[test]
fn i1227_l5_a_settlement_from_its_dispatch_does_not_grow_with_the_policy_history() {
    let small = settlement_steps(SMALL_HISTORY);
    let large = settlement_steps(LARGE_HISTORY);
    assert!(small > 0, "the settlement read its decision's chain");
    assert!(
        2 * large <= 3 * small,
        "{large} VM steps after {LARGE_HISTORY} dispatches, {small} after {SMALL_HISTORY}"
    );
}

/// The writer's store of `root`, without a writer thread.
fn store(root: &TempDir) -> SqliteLedgerStore {
    SqliteLedgerStore::open(
        config(root, OWNER),
        sqlite_contract::database(root.path()),
        None::<fn(&ProjectedArtifactReference) -> Option<VerifiedArtifactReference>>,
    )
    .expect("the store opens")
}

#[test]
fn i1227_l6_the_records_read_from_the_dispatch_on_are_those_of_the_whole_history() {
    let root = TempDir::new().expect("candidate root");
    let mut store = store(&root);
    let ids = identifiers();
    let mut others = 0_u32;
    let mut another = |store: &mut SqliteLedgerStore| {
        others += 1;
        store
            .append(other_intent(&ids, &format!("decision:other-{others}")))
            .expect("another decision's intent");
    };
    let drafts = scheduled_recovery_drafts();
    // The same decision's records under other links, as nothing writes them.
    let foreign = scheduled_recovery_drafts();
    another(&mut store);
    another(&mut store);
    let intent = store
        .append(drafts.intent.clone())
        .expect("the decision's intent")
        .sequence();

    // The read from the intent on, the whole read, and the four types' records of the history
    // that name the decision are the same `count` records.
    let compare = |store: &SqliteLedgerStore, stage: &str, count: usize| {
        let from = store
            .decision_records(DECISION, Some(intent))
            .expect("the read from the intent on");
        let whole = store
            .decision_records(DECISION, None)
            .expect("the whole read");
        let history = store
            .lookup(&EventQuery::default())
            .expect("every record")
            .into_iter()
            .filter(|event| match event.payload() {
                EventPayload::Policy(
                    PolicyPayload::DispatchIntent(payload)
                    | PolicyPayload::DispatchAdmitted(payload)
                    | PolicyPayload::DispatchCompleted(payload),
                ) => payload.decision_id() == DECISION,
                EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) => {
                    payload.decision_id() == DECISION
                }
                _ => false,
            })
            .collect::<Vec<_>>();
        assert_eq!(from.len(), count, "{stage}");
        assert_eq!(from, whole, "{stage}");
        assert_eq!(from, history, "{stage}");
    };
    compare(&store, "its intent alone", 1);
    another(&mut store);
    for draft in [&drafts.lease_granted, &drafts.admission] {
        store.append(draft.clone()).expect("the run's record");
    }
    compare(&store, "admitted", 2);
    store
        .append(drafts.interrupted_release.clone())
        .expect("the run's release");
    another(&mut store);

    // The settlement from the intent on, and the same settlement again by the whole read: the
    // second finds what the first wrote and appends nothing.
    let settlement = recovery_execution_data(&drafts.recovered_interrupted_execution);
    let (completion, appended) = store
        .reconcile_scheduled_policy_settlement(settlement.clone(), Some(intent))
        .expect("the settlement from the intent on");
    assert_eq!(appended.len(), 2, "its execution and its completion");
    let (again, appended) = store
        .reconcile_scheduled_policy_settlement(settlement.clone(), None)
        .expect("the settlement by the whole read");
    assert_eq!(again, completion);
    assert!(appended.is_empty(), "settled once: {appended:?}");
    compare(&store, "settled", 4);

    // A second execution of the decision, under other links: both reads find it, and both
    // settlements refuse the decision with the same code.
    another(&mut store);
    store
        .append(foreign.execution.clone())
        .expect("an execution under other links");
    compare(&store, "a second execution under other links", 5);
    let refused = [Some(intent), None].map(|from| {
        store
            .reconcile_scheduled_policy_settlement(settlement.clone(), from)
            .expect_err("two executions of one decision")
            .code()
    });
    assert_eq!(
        refused,
        [LedgerCode::ScheduledExecutionRecoveryNotUnique.as_str(); 2]
    );
    store.close().expect("close the store");
}

#[test]
fn i1227_l7_the_end_of_a_lease_read_from_its_grant_on_is_that_of_the_whole_history() {
    let root = TempDir::new().expect("candidate root");
    let mut store = store(&root);
    let ids = identifiers();
    let instance = ids.mint_instance_id().expect("instance id");
    let lease = ids.mint_lease_id().expect("lease id");
    let transfer = |from: actingcommand_contract::LeaseId| {
        draft(
            &ids,
            OriginModule::Scheduler,
            EventLinksDraft::default()
                .with_instance_id(instance)
                .with_request_id(ids.mint_request_id().expect("request id"))
                .with_correlation_id(ids.mint_correlation_id().expect("correlation id")),
            LeasePayloadDraft::transferred(
                EventAction::LeaseAcquire,
                EffectDisposition::Performed,
                *ids.mint_holder_id().expect("holder id").transport(),
                from,
                *ids.mint_holder_id().expect("holder id").transport(),
                *ids.mint_lease_id().expect("lease id").transport(),
                *ids.mint_request_id().expect("request id").transport(),
                LeasePriority::High,
                AuditInput::new(),
            )
            .into(),
        )
    };
    let another = || *ids.mint_lease_id().expect("lease id").transport();
    for _ in 0..3 {
        store
            .append(transfer(another()))
            .expect("an earlier transfer on the instance");
    }
    let granted = store
        .append(draft(
            &ids,
            OriginModule::Scheduler,
            EventLinksDraft::default()
                .with_instance_id(instance)
                .with_request_id(ids.mint_request_id().expect("request id"))
                .with_correlation_id(ids.mint_correlation_id().expect("correlation id"))
                .with_lease_id(lease),
            LeasePayloadDraft::granted(
                EventAction::LeaseAcquire,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        ))
        .expect("the lease's grant");
    store
        .append(transfer(another()))
        .expect("a later transfer of another lease");

    let ends = |store: &SqliteLedgerStore| {
        [granted.sequence(), 1].map(|from| {
            let candidates = store
                .lease_end_candidates(granted.links(), from)
                .expect("the lease's possible ends");
            let end = unique_lease_end(&candidates, granted.links())
                .map(|(end, expired)| (end.sequence(), expired));
            (candidates.len(), end)
        })
    };
    let [from_grant, whole] = ends(&store);
    assert_eq!(from_grant, (1, None), "the lease has not ended");
    assert_eq!(whole, (4, None), "the lease has not ended");

    let handed_on = store
        .append(transfer(*lease.transport()))
        .expect("the lease is handed on")
        .sequence();
    let [from_grant, whole] = ends(&store);
    assert_eq!(from_grant, (2, Some((handed_on, false))));
    assert_eq!(whole, (5, Some((handed_on, false))));
    store.close().expect("close the store");
}
