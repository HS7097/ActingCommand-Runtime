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
// - L4: while the reply limit is waived, each read a start makes on the writer waits out a held
//   commit as an append does; once the waiver is dropped, the limit is back;
// - L5: a settlement read from its dispatch intent takes at most 1.5 times the SQLite work after a
//   policy history four times as long;
// - L6: the records it reads from the intent on are, one for one, those of the read of the whole
//   history, at every stage of the decision and with a second record of the decision under other
//   links; the settlement from the intent on is the one the whole read gives;
// - L7: so is the end of a lease that has no release of its run's, read from the lease's grant on;
// - L8: a writer held in a read past `flush_attempt_stall_ms` is judged as one held in a commit is:
//   the append behind it ends with `ledger_write_failed` while the writer is still held, the verdict
//   and the stop name the read, and the dump holds the append. At the limit nothing is judged. The
//   stop is `ledger_writer_stuck`, an error, by which the process exits with 1 and the watchdog
//   considers a start; that of a stuck commit (L2) is `ledger_write_failed`, fatal, 2;
// - L9: a flush of three commits, each shorter than that limit and together longer, is no stuck
//   writer, nor is one that then waits, in the same flush, for a spill that takes as long as one of
//   them;
// - L10: a writer that waits for a spill that does not end is judged too: the verdict is said though
//   the dump cannot be written yet. The seal ends the writer's wait, so the writer ends; the close
//   ends at its bound with the probe and the spill thread left behind: `ledger_close_timeout` naming
//   the dump, before the deferred appends whose replies come only with it, which its detail names.
//   Once the spill ends, the dump is written;
// - L11: a command of many steps, each shorter than the limit and together longer, is no stuck
//   writer: the read it begins, each page of that read and each write attempt that ends move it;
// - L12: a close whose probe is still at the dump once the probe's own bound has run out waits on for
//   it, for what a writer that ended has left of its bound: the dump is whole when the close ends;
// - L13: with the reply limit waived on one thread, that thread's read waits out a held writer while
//   another thread's reads of the same ledger end at the limit; it stays waived until the thread's
//   last waiver is dropped, and a waiver of another ledger waives nothing of this one;
// - L14: a thread's dropped waiver takes out one entry of its own and none of another thread's,
//   whichever came first, and a thread that unwinds leaves none;
// - L15: a close whose writer is held past the reply limit, two deferred appends behind it, waits for
//   them within its own bound and ends well, both written once; one the ledger refused still fails
//   the close with its own code;
// - L16: a close whose writer is still held at the close's bound ends there, whatever the reply limit
//   is: `ledger_close_timeout` naming what the writer is in, the missing reply in its detail; its wait
//   for that reply and its wait for the writer share the one bound;
// - L17: a close without a bound whose writer ended without answering a deferred append ends too, as
//   `deferred_append_unconfirmed`.
//
// The writer is held by the ledger's stall, read hold and write fault gates, which the test
// releases; the probe reads a clock the test drives. No test waits for time to pass: where a wait
// must outlast the reply limit, another caller's wait, which ends at that limit, is what passes it, or
// in L15 the close's own, of which each `CLOSE_POLL` is a look at its clock.

use super::*;
use crate::global::history::HistorySelection;
use crate::global::sqlite::SqliteLedgerStore;
use crate::global::storage::unique_lease_end;
use crate::global::write_failure::WriteFailureState;
use crate::global::{
    CLOSE_POLL, GlobalLedger, GlobalLedgerConfig, LedgerCapturePolicy, LedgerFailurePlan,
    LedgerFailureSink, LedgerTransactionWork, LedgerWritePolicy, LedgerWriterCommandKind,
    Sha256SecretFingerprinter, TransactionStateObservation, TransactionWorkError, WaivedThreads,
};
use crate::{
    LedgerCode, LedgerLocation, LedgerWriteFaultGate, PersistedEvent, WriterReadHoldGate,
    WriterStallGate, WriterStatementRecorder,
};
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
// The bound of a wait for something the test expects; it only ends a broken run.
const GATE_WAIT: Duration = Duration::from_secs(30);
// L1: how long the commit is held by the writer's clock.
const HELD_MS: u64 = 30_000;
// L4: the reads a start makes on the writer (`start_read`).
const START_READS: [&str; 3] = [
    "the head",
    "a scheduling outcome",
    "the retention candidates",
];
// L9, L11: how long each step takes, a commit, a wait or a page: one is below the stall limit, two
// are past it.
const STEP_MS: u64 = 80_000;
// L9, L10, L12: a capture queue of 100 records spills at the 75th in memory: 74 records and the
// finding that it is busy, taken at the 60th.
const BUFFER_RECORDS: u64 = 100;
const RECORDS_TO_A_SPILL: usize = 74;
// L10, L12, L15, L16: the close's bound, and how far each look at the writer's clock moves it once the
// spill holds the writer (L10) or the dump (L12), and throughout (L16).
const CLOSE_BOUND_MS: u64 = 5_000;
const CLOSE_BOUND: Duration = Duration::from_millis(CLOSE_BOUND_MS);
const LOOK_MS: u64 = 500;
// L15: the close's looks at the clock, one as it begins to wait and one after each `CLOSE_POLL`
// without an answer, by which two reply limits have passed.
const LOOKS_PAST_THE_LIMIT: u64 =
    1 + 2 * (REPLY_TIMEOUT.as_millis() / CLOSE_POLL.as_millis()) as u64;
// L16: a reply limit that ends no wait of the test.
const NO_REPLY_LIMIT: Duration = Duration::from_secs(600);
// L11: the records of the history the read walks, one a page.
const PAGES: usize = 3;
// L12: the clock's time at which the spill ends: the close begins just past the stall limit, and its
// first wait, the probe's own bound, is over by then.
const SPILL_ENDS_MS: u64 = STALL_MS + 5_000 + 4 * LOOK_MS;
// L5: two policy histories, one four times the other, in dispatch intents.
const SMALL_HISTORY: u64 = 300;
const LARGE_HISTORY: u64 = 1_200;
// The decision of `scheduled_recovery_drafts`.
const DECISION: &str = "decision:recovery-fixture";

/// What the failure plan's sink is told: the verdict on a stuck writer, and the Runtime's stop.
struct Reports {
    stalls: Mutex<mpsc::Sender<Outcome>>,
    stops: Mutex<mpsc::Sender<Outcome>>,
}

impl LedgerFailureSink for Reports {
    fn write_retried(&self, _outcome: &Outcome) {}

    fn stalled(&self, outcome: &Outcome) {
        let _ = self
            .stalls
            .lock()
            .expect("stall reports")
            .send(outcome.clone());
    }

    fn stop(&self, outcome: &Outcome) {
        let _ = self
            .stops
            .lock()
            .expect("stop reports")
            .send(outcome.clone());
    }
}

/// A writer with a failure plan, as the running Runtime's, on a clock the test drives: each look at
/// it moves it by `step`, 0 until the test sets one.
struct RuntimeWriter {
    ledger: GlobalLedger,
    clock: Arc<AtomicU64>,
    step: Arc<AtomicU64>,
    stalls: mpsc::Receiver<Outcome>,
    stops: mpsc::Receiver<Outcome>,
    root: TempDir,
}

fn runtime_writer() -> RuntimeWriter {
    runtime_writer_with(std::convert::identity)
}

/// The failure plan of a writer of `root`, on the process's clock and without a sink.
fn failure_plan(root: &TempDir) -> LedgerFailurePlan {
    let epoch: OwnerEpoch = *identifiers()
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport();
    LedgerFailurePlan::new(
        LedgerWritePolicy::new(1, vec![0], STALL_MS, PROBE_MS, DUMP_MAX_BYTES)
            .expect("write policy"),
        &root.path().canonicalize().expect("state root"),
        None,
        epoch,
        AT_MS,
    )
}

/// [`runtime_writer`] with its plan as `configure` changes it.
fn runtime_writer_with(
    configure: impl FnOnce(LedgerFailurePlan) -> LedgerFailurePlan,
) -> RuntimeWriter {
    let root = TempDir::new().expect("candidate root");
    let clock = Arc::new(AtomicU64::new(0));
    let step = Arc::new(AtomicU64::new(0));
    let (reading, moving) = (Arc::clone(&clock), Arc::clone(&step));
    let (stalled, stalls) = mpsc::channel();
    let (stopped, stops) = mpsc::channel();
    let plan = failure_plan(&root)
        .with_sink(Arc::new(Reports {
            stalls: Mutex::new(stalled),
            stops: Mutex::new(stopped),
        }) as Arc<dyn LedgerFailureSink>)
        .with_clock(Arc::new(move || {
            reading.fetch_add(moving.load(Ordering::SeqCst), Ordering::SeqCst)
        }));
    let ledger = GlobalLedger::open_sqlite_candidate(
        GlobalLedgerConfig::new(root.path(), OWNER)
            .with_failure_plan(configure(plan))
            .with_reply_timeout(REPLY_TIMEOUT),
        sqlite_contract::database(root.path()),
    )
    .expect("the writer opens with its failure plan");
    RuntimeWriter {
        ledger,
        clock,
        step,
        stalls,
        stops,
        root,
    }
}

/// `told` is what a writer stuck in `stage` is called: in a commit `ledger_write_failed` with its one
/// attempt, whose category exits the process with 2; in anything else `ledger_writer_stuck`, with 1.
fn assert_stuck_in(told: &Outcome, stage: LedgerLocation) {
    let (code, attempts, exit_code) = if stage == LedgerLocation::CommitSqliteEvent {
        (LedgerCode::LedgerWriteFailed, Some(1), 2)
    } else {
        (LedgerCode::LedgerWriterStuck, None, 1)
    };
    assert!(told.is(code), "{told:?}");
    assert_eq!(told.category().exit_code(), exit_code, "{told:?}");
    assert_eq!(
        told.value("attempts").and_then(Value::as_u64),
        attempts,
        "{told:?}"
    );
    assert_eq!(
        told.value("stage"),
        Some(&serde_json::json!(stage.as_str())),
        "{told:?}"
    );
    assert_eq!(
        told.value("timeout_ms"),
        Some(&serde_json::json!(STALL_MS)),
        "{told:?}"
    );
}

/// The identity of an outcome the ledger does not hold.
fn no_outcome() -> SchedulingOutcomeIdentity {
    SchedulingOutcomeIdentity::new(
        *event_id().transport(),
        1,
        *instance_id().transport(),
        *task_id().transport(),
        *run_id().transport(),
        *request_id().transport(),
        *correlation_id().transport(),
        *lease_id().transport(),
        DECISION,
        "task:incident-1227",
        "instance:incident-1227",
    )
    .expect("an outcome identity")
}

/// The code the read `read` of `START_READS` ends with, if it fails.
fn start_read(ledger: &GlobalLedger, read: &str) -> Option<&'static str> {
    let ended = match read {
        "the head" => ledger.latest_sequence().map(|_| ()),
        "a scheduling outcome" => ledger
            .project_scheduling_outcomes(no_outcome(), 1)
            .map(|_| ()),
        "the retention candidates" => ledger.retention_candidates(None).map(|_| ()),
        other => panic!("no read of a start: {other}"),
    };
    ended.err().map(|error| error.code())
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
        let reached = stall.wait_held_commit(GATE_WAIT);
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
        writer.stalls.try_recv().is_err() && writer.stops.try_recv().is_err(),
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
        let reached = stall.wait_held_commit(GATE_WAIT);
        scope.spawn(move || {
            let _ = ended.send(ledger.append(behind));
        });
        let early = writer.stops.try_recv().is_ok();
        writer.clock.store(STALL_MS + 1, Ordering::SeqCst);
        // Both end while the writer is still held in its commit.
        let ends = [ends.recv_timeout(GATE_WAIT), ends.recv_timeout(GATE_WAIT)];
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
    for told in [&writer.stalls, &writer.stops] {
        let told = told
            .recv_timeout(GATE_WAIT)
            .expect("the probe says its verdict and stops the writer");
        assert_stuck_in(&told, LedgerLocation::CommitSqliteEvent);
    }
    writer
        .ledger
        .close()
        .expect_err("the stalled writer ended with its failure");
}

#[test]
fn i1227_l3_a_write_whose_writer_ended_without_an_answer_is_refused() {
    let RuntimeWriter {
        mut ledger, root, ..
    } = runtime_writer();
    ledger
        .sender
        .as_ref()
        .expect("writer sender")
        .send(WriterCommand::TestTerminalFailure {
            error: GlobalLedgerError::fatal_untyped("test_terminal", "test_writer_failure"),
        })
        .expect("inject a terminal failure");
    // The writer's thread is joined, so it has ended for certain. std has no other wait on a
    // thread's end; a ledger without the handle is one whose writer ended, by the check under test
    // (as in `w1_8_l2_a_the_published_head_of_a_writer_that_ended_is_writer_unavailable`).
    let writer = ledger.writer.take().expect("the writer's thread");
    let (joined_sender, joined) = mpsc::channel();
    thread::spawn(move || {
        let _ = joined_sender.send(writer.join().is_ok());
    });
    let without_a_panic = joined
        .recv_timeout(GATE_WAIT)
        .expect("the writer's thread ends");
    assert!(without_a_panic, "the writer ended with the failure");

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
    ledger.close().expect("the ledger's other threads close");
    drop(root);
}

#[test]
fn i1227_l4_a_waived_reply_limit_lets_a_read_wait_out_a_held_commit() {
    let writer = runtime_writer();
    let ledger = &writer.ledger;
    let head = ledger.latest_sequence().expect("head");
    let stall = WriterStallGate::arm(writer.root.path()).expect("writer stall gate");
    let draft = event("held");
    let timed_out = Some(LedgerCode::WriterResponseTimeout.as_str());
    let (reached, waited, early, answers) = thread::scope(|scope| {
        scope.spawn(move || ledger.append(draft));
        let reached = stall.wait_held_commit(GATE_WAIT);
        let waiver = ledger.waive_reply_limit();
        let (answered, answers) = mpsc::channel();
        for read in START_READS {
            let answered = answered.clone();
            scope.spawn(move || {
                let _ = answered.send((read, start_read(ledger, read)));
            });
        }
        // A subscription is no read of a start and keeps its limit: two of them, one after the
        // other, end at theirs, and none of the reads sent before has.
        let waited = [(); 2].map(|()| {
            ledger
                .subscribe(SubscriptionCursor { after_sequence: 0 })
                .err()
                .map(|error| error.code())
        });
        let early = answers.try_recv();
        stall.release();
        let answers = START_READS.map(|_| answers.recv_timeout(GATE_WAIT));
        drop(waiver);
        (reached, waited, early, answers)
    });
    assert!(reached, "the append is held in its commit");
    assert_eq!(waited, [timed_out; 2], "two reply limits passed");
    assert!(early.is_err(), "a read ended at its limit: {early:?}");
    for answer in answers {
        let (read, code) = answer.expect("each read ends once the commit does");
        assert_ne!(code, timed_out, "{read}");
    }
    assert_eq!(
        ledger.latest_sequence().expect("the head"),
        head + 1,
        "the append is written"
    );

    let stall = WriterStallGate::arm(writer.root.path()).expect("writer stall gate");
    ledger
        .append_deferred(event("held again"))
        .expect("accepted");
    let reached = stall.wait_held_commit(GATE_WAIT);
    let codes = START_READS.map(|read| start_read(ledger, read));
    stall.release();
    assert!(reached, "the second append is held in its commit");
    assert_eq!(codes, [timed_out; 3], "the limit is back");
    let confirmed = ledger.confirm_deferred(GATE_WAIT).expect("the reply");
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

#[test]
fn i1227_l8_a_writer_stuck_in_a_read_is_judged_as_one_stuck_in_a_commit() {
    let writer = runtime_writer();
    let ledger = &writer.ledger;
    let behind = event("behind");
    let behind_id = serde_json::to_string(behind.event_id()).expect("the append's id");
    let hold = WriterReadHoldGate::arm(writer.root.path()).expect("read hold");
    let (ended, ends) = mpsc::channel();
    let (held, waited, early, end, told) = thread::scope(|scope| {
        scope.spawn(move || ledger.query(EventQuery::default()));
        let held = hold.wait_held(GATE_WAIT);
        scope.spawn(move || {
            let _ = ended.send(ledger.append(behind));
        });
        // At the limit nothing is judged: a second read waits out its own reply limit, and the
        // probe looks every millisecond of it.
        writer.clock.store(STALL_MS, Ordering::SeqCst);
        let waited = ledger.latest_sequence().err().map(|error| error.code());
        let early = ends.try_recv().is_ok() || writer.stalls.try_recv().is_ok();
        // Past it the append ends while the writer is still held in its read.
        writer.clock.store(STALL_MS + 1, Ordering::SeqCst);
        let end = ends.recv_timeout(GATE_WAIT);
        let told = [&writer.stalls, &writer.stops].map(|told| told.recv_timeout(GATE_WAIT));
        hold.release();
        (held, waited, early, end, told)
    });
    assert!(held, "the writer is held in the read");
    assert_eq!(waited, Some(LedgerCode::WriterResponseTimeout.as_str()));
    assert!(!early, "nothing is judged at the limit");
    let error = end
        .expect("the append ends once the probe judged the read stuck")
        .expect_err("the append is not written");
    assert_eq!(error.code(), LedgerCode::LedgerWriteFailed.as_str());
    assert!(error.is_fatal(), "{error:?}");
    let told = told.map(|told| told.expect("the verdict and the stop"));
    for told in &told {
        assert_stuck_in(told, LedgerLocation::QueryEvents);
        assert_eq!(
            told.value("elapsed_ms"),
            Some(&serde_json::json!(STALL_MS + 1)),
            "{told:?}"
        );
    }
    let [_, stop] = told;
    let dump = stop
        .value("path")
        .and_then(Value::as_str)
        .map(|path| fs::read_to_string(path).expect("the dump"))
        .expect("the stop names the dump");
    assert!(dump.contains(&behind_id), "the dump holds the append");
    let trailer = dump.lines().next_back().expect("the dump's last line");
    assert!(
        trailer.contains(&format!(
            "\"reason_code\":\"{}\"",
            LedgerCode::LedgerWriterStuck
        )),
        "the trailer names what sealed the dump: {trailer}"
    );
    writer
        .ledger
        .close()
        .expect_err("the stuck writer ended with its failure");
}

#[test]
fn i1227_l9_a_flush_longer_than_the_limit_whose_commits_are_not_is_no_stuck_writer() {
    let writer = runtime_writer_with(|plan| {
        plan.with_capture_policy(LedgerCapturePolicy {
            flush_batch_records: 1,
            buffer_records: BUFFER_RECORDS,
            ..LedgerCapturePolicy::default()
        })
    });
    let ledger = &writer.ledger;
    let faults = LedgerWriteFaultGate::arm(writer.root.path()).expect("write fault gate");
    faults.hold_spills();
    // Four records captured while the writer is in a read: the next flush is to write all four, the
    // first three each in a commit of its own.
    let hold = WriterReadHoldGate::arm(writer.root.path()).expect("read hold");
    let read = ledger
        .query_unawaited_for_test(EventQuery::default())
        .expect("a read queued");
    assert!(hold.wait_held(GATE_WAIT), "the writer is in the read");
    for label in ["first", "second", "third", "fourth"] {
        ledger.append_deferred(event(label)).expect("accepted");
    }
    let fourth = ledger.queue.status().captured;
    let [first, second, third] = [(); 3]
        .map(|()| WriterStallGate::arm(writer.root.path()).expect("the stall gate of one commit"));
    hold.release();
    // The commit takes `STEP_MS`, and the probe looks at it every millisecond of a read's reply
    // limit.
    let held = |commit: &WriterStallGate| {
        assert!(commit.wait_held_commit(GATE_WAIT), "a commit is held");
        writer.clock.fetch_add(STEP_MS, Ordering::SeqCst);
        ledger
            .latest_sequence()
            .expect_err("a read behind the flush ends at its limit");
    };
    held(&first);
    first.release();
    held(&second);
    second.release();
    held(&third);
    // The fourth record goes to the spill, which is held: the flush will wait for it.
    for _ in 0..RECORDS_TO_A_SPILL {
        ledger.append_deferred(event("queued")).expect("accepted");
    }
    assert!(
        faults.wait_spill_reached(GATE_WAIT),
        "the spill thread is held before its write"
    );
    third.release();
    // Once the third record is finished its commit is over, and the same flush, begun three steps
    // ago, is outside every write attempt: there the probe judges what the writer said of itself,
    // for the whole of a read's reply limit.
    ledger
        .queue
        .wait_done(fourth - 1)
        .expect("the third record is written");
    writer.clock.fetch_add(STEP_MS, Ordering::SeqCst);
    ledger
        .latest_sequence()
        .expect_err("a read behind the flush ends at its limit");
    let judged = writer.stalls.try_recv();
    faults.release_spills();
    assert!(
        judged.is_err(),
        "the flush moved with each commit: {judged:?}"
    );
    let confirmed = ledger.confirm_deferred(GATE_WAIT).expect("the replies");
    assert_eq!(
        confirmed.committed.len(),
        4 + RECORDS_TO_A_SPILL,
        "{confirmed:?}"
    );
    assert!(
        writer.stalls.try_recv().is_err() && writer.stops.try_recv().is_err(),
        "nothing was judged"
    );
    drop(read);
    writer.ledger.close().expect("close");
}

#[test]
fn i1227_l10_a_writer_stuck_behind_a_spill_is_judged_and_the_close_ends_at_its_bound() {
    let RuntimeWriter {
        ledger,
        step,
        stalls,
        stops,
        root,
        ..
    } = runtime_writer_with(|plan| {
        plan.with_capture_policy(LedgerCapturePolicy {
            buffer_records: BUFFER_RECORDS,
            ..LedgerCapturePolicy::default()
        })
        .with_close_timeout(CLOSE_BOUND)
    });
    let faults = LedgerWriteFaultGate::arm(root.path()).expect("write fault gate");
    faults.hold_spills();
    let commit = WriterStallGate::arm(root.path()).expect("writer stall gate");
    let (committing, spilling, written, waiting, end) = thread::scope(|scope| {
        let ledger = &ledger;
        let first = scope.spawn(move || ledger.append(event("in the held commit")));
        let committing = commit.wait_held_commit(GATE_WAIT);
        for _ in 0..RECORDS_TO_A_SPILL {
            ledger.append_deferred(event("queued")).expect("accepted");
        }
        let spilling = faults.wait_spill_reached(GATE_WAIT);
        let (ended, ends) = mpsc::channel();
        scope.spawn(move || {
            let _ = ended.send(ledger.append(event("behind")));
        });
        commit.release();
        let written = first.join().expect("the first append's thread").is_ok();
        // The writer goes on to the wait for the spill, and says so. From then on only the probe
        // looks at the clock, and each look moves it.
        let waiting = wait_until(|| {
            ledger
                .writer_work
                .at(0)
                .is_some_and(|(stage, _)| stage == LedgerLocation::LedgerSpillRecords.location())
        });
        step.store(LOOK_MS, Ordering::SeqCst);
        let end = ends.recv_timeout(GATE_WAIT);
        if end.is_err() {
            // A broken run: the append's thread ends with the spill.
            faults.release_spills();
        }
        (committing, spilling, written, waiting, end)
    });
    let stall = stalls.recv_timeout(GATE_WAIT);
    let stopped_before_the_spill = stops.try_recv().is_ok();
    // The seal ends the writer's wait, and the sealed writer ends by itself: the close finds only
    // the probe, whose dump waits for the spill, and the deferred appends without the replies that
    // come with that dump.
    let ended = wait_until(|| {
        ledger
            .writer
            .as_ref()
            .is_some_and(|writer| writer.is_finished())
    });
    let (closed_sender, closed) = mpsc::channel();
    thread::spawn(move || {
        let _ = closed_sender.send(ledger.close());
    });
    let closed = closed.recv_timeout(GATE_WAIT);
    faults.release_spills();
    let stop = stops.recv_timeout(GATE_WAIT);

    assert!(committing, "the first append is held in its commit");
    assert!(spilling, "the spill thread is held before its write");
    assert!(written, "the held commit commits once it is released");
    assert!(waiting, "the writer waits for the spill");
    assert!(ended, "the sealed writer ends");
    let error = end
        .expect("the append ends once the probe judged the wait stuck")
        .expect_err("the append is not written");
    assert_eq!(error.code(), LedgerCode::LedgerWriteFailed.as_str());
    assert_stuck_in(
        &stall.expect("the verdict is said before the dump"),
        LedgerLocation::LedgerSpillRecords,
    );
    assert!(
        !stopped_before_the_spill,
        "the dump waits for the spill, and the stop for the dump"
    );
    let error = closed
        .expect("the close ends while the spill is still held")
        .expect_err("the probe is left behind");
    // Both are true, and what was left behind comes first; the missing replies are its detail.
    assert_eq!(
        error.code(),
        LedgerCode::LedgerCloseTimeout.as_str(),
        "{error:?}"
    );
    assert_eq!(
        error
            .outcome_values()
            .and_then(|outcome| outcome.value("stage")),
        Some(&serde_json::json!(LedgerLocation::WriteLedgerDump.as_str())),
        "{error:?}"
    );
    assert!(
        error
            .detail()
            .is_some_and(|detail| detail.contains(LedgerCode::DeferredAppendUnconfirmed.as_str())),
        "{error:?}"
    );
    assert_stuck_in(
        &stop.expect("the dump is written once the spill ends"),
        LedgerLocation::LedgerSpillRecords,
    );
}

#[test]
fn i1227_l11_a_command_of_many_steps_is_stuck_only_when_one_of_them_is() {
    let root = TempDir::new().expect("candidate root");
    let mut store = store(&root);
    let ids = identifiers();
    for index in 0..PAGES {
        store
            .append(other_intent(&ids, &format!("decision:page-{index}")))
            .expect("a record of the history");
    }
    // The writer's store as the running Runtime's: it says what moved, and a page is one record.
    // No probe runs; the test asks what it would find.
    let clock = Arc::new(AtomicU64::new(0));
    let reading = Arc::clone(&clock);
    let state = WriteFailureState::new(
        failure_plan(&root).with_clock(Arc::new(move || reading.load(Ordering::SeqCst))),
    );
    store.write_failure = Some(Arc::clone(&state));
    store.history_page_rows = 1;
    // The command in the writer's hand began at 0.
    let stuck = || {
        state
            .seal_if_stalled(Some((LedgerLocation::QueryEvents.location(), 0)))
            .is_some()
    };

    clock.store(STALL_MS + 1, Ordering::SeqCst);
    let query = EventQuery::default();
    let read = store
        .history()
        .select_where(
            &HistorySelection::of(&query),
            |_| {
                assert!(!stuck(), "the read, or its next page, began just now");
                clock.fetch_add(STEP_MS, Ordering::SeqCst);
                true
            },
            |_| {},
        )
        .expect("the whole history");
    assert!(read.len() >= PAGES, "the read has {PAGES} pages at least");

    for attempt in 1..=3 {
        state
            .begin_attempt(attempt)
            .expect("the writer is not sealed");
        clock.fetch_add(STEP_MS, Ordering::SeqCst);
        assert!(!state.end_attempt(), "nothing sealed the writer");
        assert!(!stuck(), "a write attempt ended just now");
    }

    clock.fetch_add(STALL_MS, Ordering::SeqCst);
    assert!(!stuck(), "nothing is judged at the limit");
    clock.fetch_add(1, Ordering::SeqCst);
    assert!(stuck(), "past it, the step after the last attempt is");
    store.write_failure = None;
    store.close().expect("close the store");
}

#[test]
fn i1227_l12_a_close_gives_a_slow_dump_what_the_writer_left_of_its_bound() {
    // The spill, which the dump waits for, ends at `SPILL_ENDS_MS` of the writer's clock; each look
    // at the clock moves it until then, and none after.
    let clock = Arc::new(AtomicU64::new(0));
    let step = Arc::new(AtomicU64::new(0));
    let (reading, moving) = (Arc::clone(&clock), Arc::clone(&step));
    let mut armed = None;
    let RuntimeWriter {
        ledger,
        stalls,
        stops,
        root,
        ..
    } = runtime_writer_with(|plan| {
        let state_root = plan.dump_path().parent().expect("the state root");
        let faults = Arc::new(LedgerWriteFaultGate::arm(state_root).expect("write fault gate"));
        faults.hold_spills();
        armed = Some(Arc::clone(&faults));
        plan.with_capture_policy(LedgerCapturePolicy {
            buffer_records: BUFFER_RECORDS,
            ..LedgerCapturePolicy::default()
        })
        .with_close_timeout(CLOSE_BOUND)
        .with_clock(Arc::new(move || {
            let now = reading.fetch_add(moving.load(Ordering::SeqCst), Ordering::SeqCst);
            if now >= SPILL_ENDS_MS {
                moving.store(0, Ordering::SeqCst);
                faults.release_spills();
            }
            now
        }))
    });
    let faults = armed.expect("the write fault gate");
    // The writer is stuck in a read while the spill is held, and the probe judges it.
    let hold = WriterReadHoldGate::arm(root.path()).expect("read hold");
    let read = ledger
        .query_unawaited_for_test(EventQuery::default())
        .expect("a read queued");
    let held = hold.wait_held(GATE_WAIT);
    for _ in 0..RECORDS_TO_A_SPILL {
        ledger.append_deferred(event("queued")).expect("accepted");
    }
    let spilling = faults.wait_spill_reached(GATE_WAIT);
    clock.store(STALL_MS + 1, Ordering::SeqCst);
    let stall = stalls.recv_timeout(GATE_WAIT);
    // The read ends after all, and the sealed writer with it: from then on only the close looks at
    // the clock.
    hold.release();
    let ended = wait_until(|| {
        ledger
            .writer
            .as_ref()
            .is_some_and(|writer| writer.is_finished())
    });
    drop(read);
    let stopped_before_the_close = stops.try_recv().is_ok();
    step.store(LOOK_MS, Ordering::SeqCst);
    let (closed_sender, closed) = mpsc::channel();
    thread::spawn(move || {
        let _ = closed_sender.send(ledger.close());
    });
    let closed = closed.recv_timeout(GATE_WAIT);
    let stop = stops.try_recv();
    // A broken run: the threads left behind end with the spill.
    faults.release_spills();

    assert!(held, "the writer is held in the read");
    assert!(spilling, "the spill thread is held before its write");
    assert!(ended, "the sealed writer ends once its read does");
    assert_stuck_in(
        &stall.expect("the probe judges the writer"),
        LedgerLocation::QueryEvents,
    );
    assert!(!stopped_before_the_close, "the dump waits for the spill");
    closed
        .expect("the close ends")
        .expect_err("the stuck writer ended with its failure");
    let stop = stop.expect("the dump was written before the close ended");
    assert_stuck_in(&stop, LedgerLocation::QueryEvents);
    let dump = stop
        .value("path")
        .and_then(Value::as_str)
        .map(|path| fs::read_to_string(path).expect("the dump"))
        .expect("the stop names the dump");
    assert!(
        dump.lines()
            .next_back()
            .is_some_and(|line| line.contains("\"trailer\"")),
        "the dump is whole"
    );
}

#[test]
fn i1227_l13_a_reply_limit_waived_on_one_thread_is_waived_for_its_reads_alone() {
    let writer = runtime_writer();
    let other = runtime_writer();
    let ledger = &writer.ledger;
    let timed_out = Some(LedgerCode::WriterResponseTimeout.as_str());
    let hold = WriterReadHoldGate::arm(writer.root.path()).expect("read hold");
    let (answered, answers) = mpsc::channel();
    let (held, behind, early, answer) = thread::scope(|scope| {
        scope.spawn(move || {
            // The second waiver goes at once; the first still holds.
            let _waives = ledger.waive_reply_limit_on_this_thread();
            drop(ledger.waive_reply_limit_on_this_thread());
            let _ = answered.send(ledger.latest_sequence());
        });
        let held = hold.wait_held(GATE_WAIT);
        // Two reads of this thread, one after the other, end at their limits, and the one sent
        // before them has not.
        let behind = [(); 2].map(|()| ledger.latest_sequence().err().map(|error| error.code()));
        let early = answers.try_recv();
        hold.release();
        (held, behind, early, answers.recv_timeout(GATE_WAIT))
    });
    assert!(held, "the writer is held in the read");
    assert_eq!(behind, [timed_out; 2], "two reply limits passed");
    assert!(
        early.is_err(),
        "the waiting read ended while the writer was held: {early:?}"
    );
    answer
        .expect("the read ends once the writer goes on")
        .expect("and has its answer");

    let hold = WriterReadHoldGate::arm(writer.root.path()).expect("read hold");
    drop(ledger.waive_reply_limit_on_this_thread());
    let after = ledger.latest_sequence().err().map(|error| error.code());
    let elsewhere = {
        let _waives = other.ledger.waive_reply_limit_on_this_thread();
        ledger.latest_sequence().err().map(|error| error.code())
    };
    hold.release();
    assert_eq!(after, timed_out, "the limit is back");
    assert_eq!(
        elsewhere, timed_out,
        "another ledger's waiver is not this one's"
    );
    writer.ledger.close().expect("close");
    other.ledger.close().expect("close the other ledger");
}

#[test]
fn i1227_l14_a_dropped_waiver_takes_out_one_entry_of_its_own_thread() {
    let here = thread::current().id();
    let ended = thread::spawn(|| {});
    let there = ended.thread().id();
    ended.join().expect("the other thread");
    let waived = WaivedThreads::default();
    let both = || [waived.contains(here), waived.contains(there)];
    waived.add(here);
    waived.add(there);
    waived.add(here);
    assert_eq!(both(), [true, true]);
    waived.remove(there);
    assert_eq!(both(), [true, false], "the other thread's entry alone");
    waived.remove(here);
    assert_eq!(both(), [true, false], "this thread has another");
    waived.remove(here);
    assert_eq!(both(), [false, false], "and that was its last");

    let writer = runtime_writer();
    let ledger = &writer.ledger;
    let waives = ledger.waive_reply_limit_on_this_thread();
    let (unwound, end) = thread::scope(|scope| {
        let unwinding: thread::ScopedJoinHandle<'_, ()> = scope.spawn(|| {
            let _waives = ledger.waive_reply_limit_on_this_thread();
            std::panic::resume_unwind(Box::new(ledger.reply_limit_waived()));
        });
        (unwinding.thread().id(), unwinding.join())
    });
    let waived_there = end
        .expect_err("the thread unwinds")
        .downcast::<bool>()
        .expect("what it saw");
    assert!(*waived_there, "the limit was waived on that thread");
    assert!(
        !ledger.waived_threads.contains(unwound),
        "the unwound thread left its entry"
    );
    assert!(ledger.reply_limit_waived(), "this thread's waiver holds");
    drop(waives);
    assert!(!ledger.reply_limit_waived(), "the limit is back");
    writer.ledger.close().expect("close");
}

/// L15, L16: a writer without a failure plan, so without a probe: while the writer is held, only the
/// close looks at its clock, and each look moves it by `step_ms`.
fn writer_timed_by_its_close(
    root: &TempDir,
    reply_limit: Duration,
    step_ms: u64,
) -> (GlobalLedger, Arc<AtomicU64>) {
    let clock = Arc::new(AtomicU64::new(0));
    let reading = Arc::clone(&clock);
    let ledger = sqlite_contract::open(
        config(root, OWNER)
            .with_reply_timeout(reply_limit)
            .with_close_timeout(CLOSE_BOUND)
            .with_clock(Arc::new(move || {
                reading.fetch_add(step_ms, Ordering::SeqCst)
            })),
    )
    .expect("a SQLite ledger");
    (ledger, clock)
}

/// The close of `ledger` on a thread of its own; its end.
fn closing(ledger: GlobalLedger) -> mpsc::Receiver<GlobalLedgerResult<()>> {
    let (ended, end) = mpsc::channel();
    thread::spawn(move || {
        let _ = ended.send(ledger.close());
    });
    end
}

#[test]
fn i1227_l15_a_close_behind_a_writer_held_past_the_reply_limit_waits_for_its_deferred_appends() {
    for refused in [false, true] {
        let root = TempDir::new().expect("candidate root");
        let (ledger, clock) = writer_timed_by_its_close(&root, REPLY_TIMEOUT, 1);
        let hold = WriterReadHoldGate::arm(root.path()).expect("read hold");
        let read = ledger
            .query_unawaited_for_test(EventQuery::default())
            .expect("a read queued");
        let held = hold.wait_held(GATE_WAIT);
        // The ledger refuses the second of two records with one event id.
        let first = event("first");
        let second = if refused {
            first.clone()
        } else {
            event("second")
        };
        let mut accepted = vec![*first.event_id(), *second.event_id()];
        for draft in [first, second] {
            ledger.append_deferred(draft).expect("accepted");
        }
        let before = clock.load(Ordering::SeqCst);
        let end = closing(ledger);
        let waited = wait_until(|| clock.load(Ordering::SeqCst) >= before + LOOKS_PAST_THE_LIMIT);
        let early = end.try_recv();
        hold.release();
        assert!(held, "the writer is held in the read");
        assert!(waited, "two reply limits passed while the close waited");
        assert!(
            early.is_err(),
            "the close ended while the writer was held: {early:?}"
        );
        let closed = end
            .recv_timeout(GATE_WAIT)
            .expect("the close ends once the writer goes on");
        drop(read);
        if refused {
            let error = closed.expect_err("a refused deferred append fails the close");
            assert_eq!(
                error.code(),
                LedgerCode::DuplicateEventId.as_str(),
                "{error:?}"
            );
            accepted.truncate(1);
        } else {
            closed.expect("a slow writer is no failure of the close");
        }

        let reopened = sqlite_contract::open(config(&root, "ledger-incident-1227-reopened"))
            .expect("the closed ledger opens");
        let written = reopened
            .query(EventQuery::default())
            .expect("the records")
            .iter()
            .map(|record| *record.event_id())
            .filter(|event_id| accepted.contains(event_id))
            .collect::<Vec<_>>();
        assert_eq!(written, accepted, "each accepted record is written once");
        reopened.close().expect("close the reopened writer");
    }
}

#[test]
fn i1227_l16_a_close_whose_writer_outlasts_its_bound_names_the_missing_reply() {
    let root = TempDir::new().expect("candidate root");
    let (ledger, clock) = writer_timed_by_its_close(&root, NO_REPLY_LIMIT, LOOK_MS);
    let hold = WriterReadHoldGate::arm(root.path()).expect("read hold");
    let read = ledger
        .query_unawaited_for_test(EventQuery::default())
        .expect("a read queued");
    let held = hold.wait_held(GATE_WAIT);
    ledger
        .append_deferred(event("held back"))
        .expect("accepted");
    let before = clock.load(Ordering::SeqCst);
    let closed = closing(ledger).recv_timeout(GATE_WAIT);
    // Only the close looked at the clock: its whole wait, for the reply and then for the writer.
    let waited_ms = clock.load(Ordering::SeqCst) - before;
    hold.release();
    assert!(held, "the writer is held in the read");
    assert!(
        (CLOSE_BOUND_MS..2 * CLOSE_BOUND_MS).contains(&waited_ms),
        "the wait for the reply and the wait for the writer share one bound: {waited_ms} ms"
    );
    let error = closed
        .expect("the close ends at its bound while the writer is held")
        .expect_err("the writer is left behind");
    drop(read);
    assert_eq!(
        error.code(),
        LedgerCode::LedgerCloseTimeout.as_str(),
        "{error:?}"
    );
    assert!(error.is_fatal(), "{error:?}");
    assert_eq!(
        error
            .outcome_values()
            .and_then(|outcome| outcome.value("stage")),
        Some(&serde_json::json!(LedgerLocation::QueryEvents.as_str())),
        "{error:?}"
    );
    assert!(
        error
            .detail()
            .is_some_and(|detail| detail.contains(LedgerCode::DeferredAppendUnconfirmed.as_str())),
        "the record is not taken for written: {error:?}"
    );
}

#[test]
fn i1227_l17_a_close_whose_writer_ended_without_answering_a_deferred_append_ends() {
    let RuntimeWriter { ledger, root, .. } = runtime_writer();
    ledger
        .append_deferred(event("unanswered"))
        .expect("accepted");
    // As in L3, a reply nobody sends and nobody drops.
    let (kept, unanswered) = mpsc::sync_channel(1);
    ledger.deferred.lock().expect("the deferred appends")[0].receiver = unanswered;
    ledger
        .sender
        .as_ref()
        .expect("writer sender")
        .send(WriterCommand::TestTerminalFailure {
            error: GlobalLedgerError::fatal_untyped("test_terminal", "test_writer_failure"),
        })
        .expect("inject a terminal failure");
    let error = closing(ledger)
        .recv_timeout(GATE_WAIT)
        .expect("the close ends with its writer")
        .expect_err("a reply is missing");
    assert_eq!(
        error.code(),
        LedgerCode::DeferredAppendUnconfirmed.as_str(),
        "{error:?}"
    );
    assert!(error.is_fatal(), "{error:?}");
    drop(kept);
    drop(root);
}
