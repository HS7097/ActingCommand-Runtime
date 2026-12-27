// SPDX-License-Identifier: AGPL-3.0-only

//! The production stop of 2026-12-27 (`contracts/ledger-observer.md` §9.1, §9.5;
//! `contracts/ledger-store.md`, "The records of a settlement"): one ledger commit took 21 s; an
//! append behind it waited out its 10 s reply limit, the host took that for a fatal failure and the
//! Runtime stopped, though the record was written. The two starts after it failed too, one for each
//! scheduled run the stop had cut: the settlement of a run read the whole policy history, longer
//! than the same limit, and its failure named no reason. The host's part, on three instances with
//! one open scheduled dispatch each where a start settles:
//! - H1: a commit held 30 s by the writer's clock, below the probe's limit, holds the append in it;
//!   the append commits, nothing latches and no stop is requested;
//! - H2: one start settles all three dispatches, and no read of its settlement walks an event type's
//!   history from before the first of them;
//! - H3: with the ledger's writer held past the reply limit when the start's settlement begins, in a
//!   commit or in a read, the start waits, completes and settles all three;
//! - H4: a settlement whose write the ledger refuses for another reason than the run's own records
//!   fails the start, and the failure names the ledger's code as its cause.
//!
//! The writer is held by the ledger's stall and read-hold gates, which the test releases. The only
//! real waits are the reply limit (H1) and one a little longer (H3).

use super::*;
use crate::host::AROUND_START_SETTLEMENT;
use actingcommand_ledger::{
    LedgerCode, LedgerStatementRun, LedgerWriteFaultGate, WriterReadHoldGate, WriterStallGate,
    WriterStatementRecorder,
};
use std::sync::Mutex;

/// The third instance, beside `POLICY_INSTANCE_ALIAS` and `POLICY_INSTANCE_ALIAS_B`.
const C: &str = "fixture-instance-c";
const HOST_C: &str = "fixture-host-c";
const ALIASES: [&str; 3] = [POLICY_INSTANCE_ALIAS, POLICY_INSTANCE_ALIAS_B, C];
/// The procedure of each instance's task, in `ALIASES`' order.
const PROCEDURES: [&str; 3] = [
    "procedure.observe",
    "procedure.observe-b",
    "procedure.detect",
];
const SEED: u64 = 7;
/// The reply limit a read waits (`ledger_observer.writer_reply_timeout_ms`).
const REPLY_TIMEOUT: Duration = Duration::from_secs(3);
/// H3: how long the start is watched while the writer is held: past the reply limit.
const PAST_THE_LIMIT: Duration = Duration::from_secs(4);
/// The bound of the test's positive waits; it only ends a broken run.
const GATE_WAIT: Duration = Duration::from_secs(60);
/// H1: how long the commit is held by the writer's clock, and the read budget on it.
const HELD_MS: u64 = 30_000;
const READ_BUDGET: Duration = Duration::from_millis(1_000);
/// H2: how a history statement selects by event type.
const BY_TYPE: [&str; 2] = ["e.event_type=?", "e.event_type IN ("];
/// H2: how one selects by the links of one run, or by a set of links, whose index drives it.
const BY_LINKS: [&str; 7] = [
    "l.request_id=?",
    "l.correlation_id=?",
    "l.causation_id=?",
    "l.task_id=?",
    "l.run_id=?",
    "l.lease_id=?",
    "json_each(?)",
];

/// The pending catalog with a third copy of its task, on C.
fn sources() -> CatalogSources {
    let mut sources = pending_policy_sources(1);
    let mut tasks: serde_json::Value =
        serde_json::from_slice(&sources.tasks.bytes).expect("the pending tasks");
    let mut third = tasks["tasks"][1].clone();
    third["id"] = serde_json::json!("fixture.observe-c");
    third["scope"] = serde_json::json!({"kind": "instance", "instance_id": C});
    third["procedure_ref"] = serde_json::json!(PROCEDURES[2]);
    tasks["tasks"]
        .as_array_mut()
        .expect("the pending tasks array")
        .push(third);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    sources
}

fn facts() -> EvaluationFacts {
    let mut facts = pending_policy_facts();
    facts.instances.push(InstanceSnapshot {
        instance_id: C.to_owned(),
        server_id: "fixture-server-c".to_owned(),
        game_id: "fixture-game-a".to_owned(),
        host_id: HOST_C.to_owned(),
        available: true,
        capability_operation_ids: vec!["operation.observe".to_owned()],
        preferred_task_ids: Vec::new(),
    });
    facts
}

fn resources() -> EvaluationResources {
    let mut resources = pending_policy_resources();
    let mut host = resources.hosts[0].clone();
    host.host_id = HOST_C.to_owned();
    resources.hosts.push(host);
    resources
}

/// One dispatch left open: its decision and its run.
struct OpenRun {
    decision_id: String,
    run_id: RunId,
}

/// A state root and its three instances, started again and again.
struct Fixture {
    root: TempDir,
    ids: [InstanceId; 3],
}

impl Fixture {
    fn new() -> Self {
        Self {
            root: TempDir::new().expect("tempdir"),
            ids: [instance_id(), instance_id(), instance_id()],
        }
    }

    /// A start with the Runtime clock at `clock_unix_ms`.
    fn try_start(&self, clock_unix_ms: u64) -> RuntimeHostResult<RuntimeHost> {
        let entries = ALIASES
            .into_iter()
            .zip(self.ids)
            .map(|(alias, id)| (alias.to_owned(), id, Arc::new(FakeState::default())))
            .collect::<Vec<_>>();
        RuntimeHost::start(
            config(&self.root)
                .with_runtime_clock(Arc::new(ManualRuntimeClock::new(clock_unix_ms, 0)))
                .with_policy_inputs(PolicyInputSnapshot::new(facts(), resources()))
                .with_scheduled_procedures(PROCEDURES.map(str::to_owned))
                .with_frame_cleaner_held_for_test()
                .with_ledger_reply_timeout(REPLY_TIMEOUT),
            Arc::new(FakeProvider::from_entries(entries)),
        )
    }

    fn start(&self, clock_unix_ms: u64) -> RuntimeHost {
        self.try_start(clock_unix_ms)
            .unwrap_or_else(|error| panic!("the start at {clock_unix_ms}: {error:?}"))
    }

    /// A root whose Runtime closed with the three dispatches open, each instance's lease ended by
    /// the close, on the first start of the root.
    fn with_three_open_runs() -> (Self, Vec<OpenRun>) {
        let fixture = Self::new();
        let host = fixture.start(POLICY_NOW_UNIX_MS);
        host.activate_policy_catalog(&sources())
            .expect("activate the catalog");
        let runs = dispatch_each(&host, POLICY_NOW_UNIX_MS);
        host.close().expect("close with three dispatches open");
        (fixture, runs)
    }
}

/// Evaluates at `now` and admits each instance's dispatch; no run starts.
fn dispatch_each(host: &RuntimeHost, now: u64) -> Vec<OpenRun> {
    let evaluation = host
        .evaluate_policy_cycle_with_test_inputs(
            &facts(),
            &resources(),
            EvaluationTime {
                unix_ms: now,
                monotonic_ms: now,
            },
            SEED,
            PolicyTrigger::Recovery,
        )
        .expect("the evaluation")
        .evaluation
        .expect("an evaluated cycle");
    let mut runs = Vec::new();
    for alias in ALIASES {
        let intent = evaluation
            .dispatch_intents
            .iter()
            .find(|intent| intent.instance_id == alias)
            .unwrap_or_else(|| panic!("{alias} is dispatched: {evaluation:#?}"))
            .clone();
        let reasons = evaluation
            .reason_chains
            .iter()
            .find(|chain| chain.id == intent.reason_chain_id)
            .expect("the dispatch's reason chain")
            .clone();
        if runs.is_empty() {
            record_policy_approval(host, &intent);
        }
        host.capacity_sampler_for_test().expect("capacity owner")()
            .expect("a capacity sample at the admission time");
        let context = match host
            .admit_policy_dispatch(&intent, &reasons, &policy_context(host, &intent))
            .unwrap_or_else(|error| panic!("{alias}'s dispatch is admitted: {error:?}"))
        {
            PolicyDispatchAdmission::Granted { context } => context,
            other => panic!("{alias}'s dispatch is granted: {other:?}"),
        };
        runs.push(OpenRun {
            decision_id: intent.decision_id.clone(),
            run_id: context.run_id(),
        });
    }
    runs
}

/// The execution and the completion records of the run `run_id`.
fn settlement_records(host: &RuntimeHost, run_id: RunId) -> (usize, usize) {
    let records = host
        .query_persisted_events_for_test(EventQuery {
            run_id: Some(run_id),
            ..EventQuery::default()
        })
        .expect("the run's records");
    let count = |event_type| {
        records
            .iter()
            .filter(|event| event.event_type() == event_type)
            .count()
    };
    (
        count(EventType::PolicyExecutionRecorded),
        count(EventType::PolicyDispatchCompleted),
    )
}

/// Every run of `runs` is settled, once, its dispatch closed, and nothing latched.
fn assert_all_settled(host: &RuntimeHost, runs: &[OpenRun], case: &str) {
    assert_eq!(runs.len(), ALIASES.len());
    for run in runs {
        assert_eq!(
            settlement_records(host, run.run_id),
            (1, 1),
            "{case}: {}'s execution and completion, once each",
            run.decision_id
        );
        assert!(
            host.pinned_policy_catalog(&run.decision_id)
                .expect("catalog pin")
                .is_none(),
            "{case}: {} is closed",
            run.decision_id
        );
    }
    assert_running(host, case);
}

fn assert_running(host: &RuntimeHost, case: &str) {
    assert!(
        host.fatal_error().expect("health").is_none(),
        "{case}: nothing latched"
    );
    assert!(
        !host.is_shutdown_requested().expect("shutdown flag"),
        "{case}: no stop requested"
    );
}

/// Installs `around` on this thread around the next start's settlement of the scheduled dispatches.
fn around_the_start_settlement(around: impl FnOnce() -> Box<dyn std::any::Any> + 'static) {
    AROUND_START_SETTLEMENT.with(|hook| *hook.borrow_mut() = Some(Box::new(around)));
}

#[test]
fn i1227_h1_a_commit_held_30_s_holds_its_append_and_the_runtime_keeps_running() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(AtomicU64::new(0));
    let reading = Arc::clone(&clock);
    let host = RuntimeHost::start(
        config(&root)
            .with_frame_cleaner_held_for_test()
            .with_ledger_reply_timeout(REPLY_TIMEOUT)
            .with_ledger_read_budget_for_test(
                READ_BUDGET,
                Arc::new(move || reading.load(Ordering::SeqCst)),
            ),
        Arc::new(FakeProvider::one(
            "node.a",
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    let stall = WriterStallGate::arm(root.path()).expect("writer stall gate");
    let (reached, read, waiting, appended) = thread::scope(|scope| {
        let host = &host;
        let appending = scope.spawn(move || {
            host.append_approval_event_for_test(
                EventSource::Adapter,
                EventActor::Agent,
                ApprovalDecisionRecord::new(
                    "approval:incident-1227-fixture",
                    ApprovalDisposition::Approved,
                    ApprovalTarget::Catalog {
                        catalog_hash: format!("sha256:{}", "c".repeat(64)),
                        catalog_version: 1,
                    },
                    actingcommand_contract::ApprovalReasonCode::new("agent_claimed_approval")
                        .expect("approval reason"),
                )
                .expect("approval decision"),
            )
        });
        let reached = stall.wait_held_commit(GATE_WAIT);
        clock.store(HELD_MS, Ordering::SeqCst);
        // This read waits out the whole reply limit behind the held commit.
        let read = host.query_persisted_events_for_test(EventQuery::default());
        let waiting = !appending.is_finished();
        stall.release();
        (
            reached,
            read,
            waiting,
            appending.join().expect("the append's thread"),
        )
    });
    assert!(reached, "a commit is held");
    read.expect_err("a read keeps the reply limit");
    assert!(
        waiting,
        "the append still waited once the reply limit passed"
    );
    appended.expect("the append waited for its commit");
    let approvals = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::ApprovalDecision),
            ..EventQuery::default()
        })
        .expect("the approvals");
    assert_eq!(approvals.len(), 1, "written once: {approvals:?}");
    assert_running(&host, "after the held commit");
    host.close().expect("close host");
}

/// H2: records the statements the ledger's writer reads with during the start's settlement; what
/// they were, once it ended.
struct RecordedSettlement {
    recorder: WriterStatementRecorder,
    statements: Arc<Mutex<Vec<LedgerStatementRun>>>,
}

impl Drop for RecordedSettlement {
    fn drop(&mut self) {
        self.statements
            .lock()
            .expect("the recorded statements")
            .extend(
                self.recorder
                    .take()
                    .into_iter()
                    .flat_map(|command| command.statements),
            );
    }
}

#[test]
fn i1227_h2_one_start_settles_three_open_dispatches_and_reads_no_history_before_them() {
    let fixture = Fixture::new();
    let host = fixture.start(POLICY_NOW_UNIX_MS);
    host.activate_policy_catalog(&sources())
        .expect("activate the catalog");
    host.close().expect("close the first start");
    // The root's second start seeds its decision memory, so the third loads it, as every start of a
    // root in use does; the dispatches are the second's.
    let host = fixture.start(POLICY_RESTART_UNIX_MS);
    let before = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("every record")
        .last()
        .expect("a start's records")
        .sequence();
    let runs = dispatch_each(&host, POLICY_RESTART_UNIX_MS);
    host.close().expect("close with three dispatches open");

    let statements = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&statements);
    let state_root = fixture.root.path().to_path_buf();
    around_the_start_settlement(move || {
        Box::new(RecordedSettlement {
            recorder: WriterStatementRecorder::arm(&state_root).expect("the statement recorder"),
            statements: recorded,
        })
    });
    let host = fixture.start(POLICY_RESTART_UNIX_MS + 60_000);
    assert_all_settled(&host, &runs, "the third start");
    host.close().expect("close host");

    // The reads that select by event type and by no link of one run: each begins at the earliest
    // where the first dispatch was written.
    let statements = statements.lock().expect("the recorded statements");
    let by_type = statements
        .iter()
        .filter(|statement| {
            let has =
                |clauses: &[&str]| clauses.iter().any(|clause| statement.sql.contains(clause));
            statement.sql.starts_with("SELECT e.sequence,") && has(&BY_TYPE) && !has(&BY_LINKS)
        })
        .collect::<Vec<_>>();
    assert!(
        by_type.len() >= runs.len(),
        "each decision's records are read by their types: {statements:#?}"
    );
    let walking = by_type
        .iter()
        .filter(|statement| statement.after.is_none_or(|after| after < before))
        .collect::<Vec<_>>();
    assert!(
        walking.is_empty(),
        "read from before the dispatches (which begin after {before}): {walking:#?}"
    );
}

/// H3: what holds the ledger's writer when the start's settlement begins.
#[derive(Clone, Copy, Debug)]
enum HeldIn {
    Commit,
    Read,
}

enum Hold {
    Commit(WriterStallGate),
    Read(WriterReadHoldGate),
}

impl HeldIn {
    fn arm(self, state_root: &Path) -> Hold {
        match self {
            Self::Commit => {
                Hold::Commit(WriterStallGate::arm(state_root).expect("writer stall gate"))
            }
            Self::Read => Hold::Read(WriterReadHoldGate::arm(state_root).expect("read hold")),
        }
    }
}

impl Hold {
    fn reached(&self) -> bool {
        match self {
            Self::Commit(gate) => gate.wait_held_commit(GATE_WAIT),
            Self::Read(gate) => gate.wait_held(GATE_WAIT),
        }
    }
}

#[test]
fn i1227_h3_a_start_whose_settlement_meets_a_held_writer_waits_and_settles_every_run() {
    for held_in in [HeldIn::Commit, HeldIn::Read] {
        let (fixture, runs) = Fixture::with_three_open_runs();
        let (armed, holds) = mpsc::channel();
        let (ended, starts) = mpsc::channel();
        let (reached, early, host) = thread::scope(|scope| {
            let fixture = &fixture;
            scope.spawn(move || {
                let state_root = fixture.root.path().to_path_buf();
                around_the_start_settlement(move || {
                    let _ = armed.send(held_in.arm(&state_root));
                    Box::new(())
                });
                let _ = ended.send(fixture.try_start(POLICY_RESTART_UNIX_MS));
            });
            let hold = holds
                .recv_timeout(GATE_WAIT)
                .expect("the start's settlement begins");
            let reached = hold.reached();
            // The reply limit passes and the start neither fails nor ends.
            let early = starts.recv_timeout(PAST_THE_LIMIT);
            drop(hold);
            (reached, early, starts.recv_timeout(GATE_WAIT))
        });
        assert!(reached, "{held_in:?}: the writer is held");
        match early {
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(error) => panic!("{held_in:?}: the start's thread ended: {error}"),
            Ok(Err(error)) => panic!("{held_in:?}: the start failed for the wait: {error:?}"),
            Ok(Ok(_)) => panic!("{held_in:?}: the start ended while the writer was held"),
        }
        let host = host
            .expect("the start ends once the writer goes on")
            .unwrap_or_else(|error| panic!("{held_in:?}: the start completes: {error:?}"));
        assert_all_settled(&host, &runs, &format!("{held_in:?}"));
        host.close().expect("close host");
    }
}

#[test]
fn i1227_h4_a_failed_settlement_write_fails_the_start_naming_the_ledgers_code() {
    let (fixture, _runs) = Fixture::with_three_open_runs();
    let state_root = fixture.root.path().to_path_buf();
    around_the_start_settlement(move || {
        let faults = LedgerWriteFaultGate::arm(&state_root).expect("write fault gate");
        faults.integrity_failure(1);
        Box::new(faults)
    });
    let Err(error) = fixture.try_start(POLICY_RESTART_UNIX_MS) else {
        panic!("the settlement's write failed and the start went on");
    };
    assert!(error.is_fatal(), "{error:?}");
    assert_eq!(error.code(), "ledger_failure", "{error:?}");
    assert_eq!(error.operation(), "reconcile_policy_outcomes", "{error:?}");
    let outcome = error.outcome();
    assert!(
        outcome
            .causes()
            .iter()
            .any(|link| link.outcome().code().as_str() == LedgerCode::LedgerMetaMismatch.as_str()),
        "the failure names the ledger's code: {outcome:?}"
    );
}
