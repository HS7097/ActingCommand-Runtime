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
//!   commit or in a read, or in a read once the start configures itself, the start waits, completes
//!   and settles all three;
//! - H4: a settlement whose write the ledger refuses for another reason than the run's own records
//!   fails the start, and the failure names the ledger's code as its cause;
//! - H5: a stop whose writer is stuck in a read ends: its first record is refused once the probe
//!   judged the writer, and the ledger's close ends at its bound;
//! - H6: an append of the running Runtime whose write the ledger gave up on fails naming the ledger's
//!   code as its cause, and the Runtime is stopped;
//! - H7: so does an append behind a writer stuck in a read, once the probe judged the writer;
//! - H8: with the writer held past the reply limit in either read by which the fact store follows an
//!   append, the store waits and follows it, nothing latches and no stop is requested;
//! - H9: with the writer stuck in that read the Runtime is stopped as before, once the probe judged
//!   the writer, and the failure names the ledger's code as its cause;
//! - H10: an evaluation whose confirmation of a completed run meets a writer held past the limit
//!   waits and evaluates;
//! - H11: an admission that meets one waits and grants its dispatch once: in its read of whether the
//!   decision is recorded already, and in its read of the position after its intent;
//! - H12: the same admission's read of its approvals, which it can do without, still ends at the
//!   limit: only that admission is refused, nothing is recorded of its dispatch, and it is granted when
//!   it is asked again;
//! - H13, H14, H15: a client's request with the writer held in one of its reads past the limit is
//!   answered `failed` with `writer_response_timeout`, not fatal; nothing latches, no stop is
//!   requested, and the same request is answered when it is asked again: a cancel's read of the ended
//!   run's lease (H13), a projection's two reads of the facts at an earlier position (H14) and a
//!   maintenance assessment's two reads (H15);
//! - H16: with the writer stuck in such a read the Runtime is stopped as before, once the probe judged
//!   the writer, and once the writer ended the same request's failure is fatal and names the ledger's
//!   code as its cause;
//! - H17, H18: so is the failure of a cancel's read of the lease that a writer judged stuck, and still
//!   held, does not answer (H17), and that of a projection's two reads of the facts that a writer
//!   ended after the verdict refuses, which names the ledger's code as its cause (H18); each stops
//!   the Runtime.
//!
//! In H8, H10 and H11 another thread's read, sent behind the held one, ends at the limit.
//!
//! The writer is held by the ledger's stall, read-hold and write fault gates, which the test
//! releases. No test waits for time to pass: where a wait must outlast the reply limit, another
//! read's, which ends at that limit, is what passes it.

use super::gate_369s5::direct_run_package;
use super::gate_ln_ws_f::hold_next_read;
use super::*;
use crate::PolicyCycle;
use crate::codes::{HostCode, HostLocation};
use crate::fact_store::{AROUND_FACT_HISTORY_HEAD_READ, AROUND_FACT_HISTORY_RECORDS_READ};
use crate::host::{
    AROUND_ADMISSION_POSITION_READ, AROUND_APPROVAL_READ, AROUND_CANCEL_LEASE_READ,
    AROUND_COMPLETED_RUN_READ, AROUND_START_CONFIGURE, AROUND_START_SETTLEMENT, AroundReadForTest,
};
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{ContainedTaskCancellationStatus, RuntimeMaintenanceQuery};
use actingcommand_ledger::{
    LedgerCode, LedgerFailureSink, LedgerLocation, LedgerStatementRun, LedgerWriteFaultGate,
    WriterReadHoldGate, WriterStallGate, WriterStatementRecorder,
};
use std::sync::Mutex;
use std::thread::LocalKey;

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
/// The bound of the test's positive waits; it only ends a broken run.
const GATE_WAIT: Duration = Duration::from_secs(60);
/// H1: how long the commit is held by the writer's clock, and the read budget on it.
const HELD_MS: u64 = 30_000;
const READ_BUDGET: Duration = Duration::from_millis(1_000);
/// H5, H7: the shipped `ledger_observer.flush_attempt_stall_ms`.
const STALL_MS: u64 = 120_000;
/// H5: how far each look at the ledger's clock moves it once the writer is judged; the close's bound
/// is the shipped 60 s.
const LOOK_MS: u64 = 1_000;
/// H10: the outcome key of the completed run, and how long after its dispatch the evaluation is: past
/// the cadence's cool-down.
const OUTCOME_KEY: &str = "incident-1227-confirmed";
const NEXT_CYCLE_MS: u64 = 60_000;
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
        self.try_start_with(clock_unix_ms, std::convert::identity)
    }

    /// [`Self::try_start`] with its configuration as `configure` changes it.
    fn try_start_with(
        &self,
        clock_unix_ms: u64,
        configure: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
    ) -> RuntimeHostResult<RuntimeHost> {
        let entries = ALIASES
            .into_iter()
            .zip(self.ids)
            .map(|(alias, id)| (alias.to_owned(), id, Arc::new(FakeState::default())))
            .collect::<Vec<_>>();
        RuntimeHost::start(
            configure(
                config(&self.root)
                    .with_runtime_clock(Arc::new(ManualRuntimeClock::new(clock_unix_ms, 0)))
                    .with_policy_inputs(PolicyInputSnapshot::new(facts(), resources()))
                    .with_scheduled_procedures(PROCEDURES.map(str::to_owned))
                    .with_frame_cleaner_held_for_test()
                    .with_ledger_reply_timeout(REPLY_TIMEOUT),
            ),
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

/// The cycle evaluated at `now`.
fn evaluated(host: &RuntimeHost, now: u64) -> PolicyCycle {
    host.evaluate_policy_cycle_with_test_inputs(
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
}

/// The dispatch of `alias` in `cycle`, with its reasons.
fn dispatch_of(cycle: &PolicyCycle, alias: &str) -> (DispatchIntent, DecisionReasonChain) {
    let evaluation = cycle.evaluation.as_ref().expect("an evaluated cycle");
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
    (intent, reasons)
}

/// Evaluates at `now` and admits each instance's dispatch; no run starts.
fn dispatch_each(host: &RuntimeHost, now: u64) -> Vec<OpenRun> {
    let cycle = evaluated(host, now);
    let mut runs = Vec::new();
    for alias in ALIASES {
        let (intent, reasons) = dispatch_of(&cycle, alias);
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

/// What the ledger tells the daemon: its verdict on a stuck writer, and the Runtime's stop.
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

/// The clock of a Runtime's ledger, which the test drives: each look at it moves it by `step`, 0
/// until the test sets one; and what that ledger tells the daemon.
struct LedgerControls {
    clock: Arc<AtomicU64>,
    step: Arc<AtomicU64>,
    stalls: mpsc::Receiver<Outcome>,
    stops: mpsc::Receiver<Outcome>,
}

/// The controls of the ledger of a Runtime whose configuration the second value completes.
fn driven_ledger() -> (
    LedgerControls,
    impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) {
    let clock = Arc::new(AtomicU64::new(0));
    let step = Arc::new(AtomicU64::new(0));
    let (reading, moving) = (Arc::clone(&clock), Arc::clone(&step));
    let (stalled, stalls) = mpsc::channel();
    let (stopped, stops) = mpsc::channel();
    let configure = move |config: RuntimeHostConfig| {
        config
            .with_ledger_reply_timeout(REPLY_TIMEOUT)
            .with_ledger_failure_sink(Arc::new(Reports {
                stalls: Mutex::new(stalled),
                stops: Mutex::new(stopped),
            }))
            .with_ledger_read_budget_for_test(
                READ_BUDGET,
                Arc::new(move || {
                    reading.fetch_add(moving.load(Ordering::SeqCst), Ordering::SeqCst)
                }),
            )
    };
    let controls = LedgerControls {
        clock,
        step,
        stalls,
        stops,
    };
    (controls, configure)
}

/// A Runtime of one instance whose ledger's clock the test drives, as [`LedgerControls`] says.
struct Driven {
    host: RuntimeHost,
    clock: Arc<AtomicU64>,
    step: Arc<AtomicU64>,
    stalls: mpsc::Receiver<Outcome>,
    stops: mpsc::Receiver<Outcome>,
    root: TempDir,
}

fn driven() -> Driven {
    let root = TempDir::new().expect("tempdir");
    let (controls, configure) = driven_ledger();
    let LedgerControls {
        clock,
        step,
        stalls,
        stops,
    } = controls;
    let host = RuntimeHost::start(
        configure(config(&root).with_frame_cleaner_held_for_test()),
        Arc::new(FakeProvider::one(
            "node.a",
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    Driven {
        host,
        clock,
        step,
        stalls,
        stops,
        root,
    }
}

/// An append of the running Runtime.
fn append_approval(host: &RuntimeHost) -> RuntimeHostResult<()> {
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
}

/// The append's failure is the host's fatal `ledger_failure` with the ledger's `code` as its cause.
fn assert_append_failed(error: &RuntimeHostError, code: LedgerCode) {
    assert!(error.is_fatal(), "{error:?}");
    assert_eq!(error.code(), "ledger_failure", "{error:?}");
    assert_eq!(error.operation(), "append_runtime_event", "{error:?}");
    let outcome = error.outcome();
    assert!(
        outcome
            .causes()
            .iter()
            .any(|link| link.outcome().code().as_str() == code.as_str()),
        "the failure names the ledger's code: {outcome:?}"
    );
}

/// `told` is `ledger_writer_stuck` of a writer stuck in what `stage` names, no write: the ledger's
/// own gate (`i1227_l8`) names the read, which here may be any of the Runtime's. actingd exits by its
/// category, with 1.
fn assert_stuck_in_a_read(told: &Outcome) {
    assert!(told.is(LedgerCode::LedgerWriterStuck), "{told:?}");
    assert_eq!(told.category().exit_code(), 1, "{told:?}");
    let stage = told
        .value("stage")
        .unwrap_or_else(|| panic!("the verdict names what the writer is in: {told:?}"));
    assert_ne!(
        stage,
        &serde_json::json!(LedgerLocation::CommitSqliteEvent.as_str()),
        "{told:?}"
    );
    assert_eq!(
        told.value("timeout_ms"),
        Some(&serde_json::json!(STALL_MS)),
        "{told:?}"
    );
}

#[test]
fn i1227_h1_a_commit_held_30_s_holds_its_append_and_the_runtime_keeps_running() {
    let Driven {
        host,
        clock,
        stops,
        root,
        ..
    } = driven();
    let stall = WriterStallGate::arm(root.path()).expect("writer stall gate");
    let (reached, read, waiting, appended) = thread::scope(|scope| {
        let host = &host;
        let appending = scope.spawn(move || append_approval(host));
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
    assert!(stops.try_recv().is_err(), "the ledger stops nothing");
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

/// H3: the step of the start that begins with the ledger's writer held.
#[derive(Clone, Copy, Debug)]
enum Step {
    Settlement,
    Configure,
}

/// H3: what holds the writer then.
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
    // Another Runtime, whose reads have the same reply limit.
    let other = driven();
    for (step, held_in) in [
        (Step::Settlement, HeldIn::Commit),
        (Step::Settlement, HeldIn::Read),
        (Step::Configure, HeldIn::Read),
    ] {
        let case = format!("{step:?}, {held_in:?}");
        let (fixture, runs) = Fixture::with_three_open_runs();
        let (armed, holds) = mpsc::channel();
        let (ended, starts) = mpsc::channel();
        let (reached, early, host) = thread::scope(|scope| {
            let fixture = &fixture;
            scope.spawn(move || {
                let state_root = fixture.root.path().to_path_buf();
                let hook = match step {
                    Step::Settlement => &AROUND_START_SETTLEMENT,
                    Step::Configure => &AROUND_START_CONFIGURE,
                };
                hook.with(|hook| {
                    *hook.borrow_mut() = Some(Box::new(move || -> Box<dyn std::any::Any> {
                        let _ = armed.send(held_in.arm(&state_root));
                        Box::new(())
                    }));
                });
                let _ = ended.send(fixture.try_start(POLICY_RESTART_UNIX_MS));
            });
            let hold = holds
                .recv_timeout(GATE_WAIT)
                .expect("the start's step begins");
            let reached = hold.reached();
            // The start's wait began. A read of the other Runtime, sent now behind its own held
            // writer, ends at the reply limit; the start neither failed nor ended by then.
            let others = WriterReadHoldGate::arm(other.root.path()).expect("read hold");
            other
                .host
                .query_persisted_events_for_test(EventQuery::default())
                .expect_err("a read of a running Runtime keeps the reply limit");
            others.release();
            let early = starts.try_recv();
            drop(hold);
            (reached, early, starts.recv_timeout(GATE_WAIT))
        });
        assert!(reached, "{case}: the writer is held");
        match early {
            Err(mpsc::TryRecvError::Empty) => {}
            Err(error) => panic!("{case}: the start's thread ended: {error}"),
            Ok(Err(error)) => panic!("{case}: the start failed for the wait: {error:?}"),
            Ok(Ok(_)) => panic!("{case}: the start ended while the writer was held"),
        }
        let host = host
            .expect("the start ends once the writer goes on")
            .unwrap_or_else(|error| panic!("{case}: the start completes: {error:?}"));
        assert_all_settled(&host, &runs, &case);
        host.close().expect("close host");
    }
    other.host.close().expect("close the other host");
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

#[test]
fn i1227_h5_a_stop_whose_writer_is_stuck_in_a_read_ends() {
    let Driven {
        host,
        clock,
        step,
        stalls,
        root,
        ..
    } = driven();
    let hold = WriterReadHoldGate::arm(root.path()).expect("read hold");
    // The writer is held in this read, whose caller stops waiting at the reply limit.
    host.query_persisted_events_for_test(EventQuery::default())
        .expect_err("the held read ends at its limit");
    let held = hold.wait_held(Duration::ZERO);
    let (closed_sender, closed) = mpsc::channel();
    thread::spawn(move || {
        let _ = closed_sender.send(host.close());
    });
    // The stop's first record waits behind the read until the probe judges the writer; then each
    // look at the clock moves it, and the ledger's close waits its bound on it.
    clock.store(STALL_MS + 1, Ordering::SeqCst);
    let stall = stalls.recv_timeout(GATE_WAIT);
    step.store(LOOK_MS, Ordering::SeqCst);
    let closed = closed.recv_timeout(GATE_WAIT);
    hold.release();
    assert!(held, "the writer is held in the read");
    assert_stuck_in_a_read(&stall.expect("the probe judges the writer"));
    let error = closed
        .expect("the stop ends while the writer is still held")
        .expect_err("the Runtime ended with its ledger failure");
    assert!(error.is_fatal(), "{error:?}");
}

#[test]
fn i1227_h6_an_append_the_ledger_gave_up_on_fails_naming_the_ledgers_code() {
    let Driven {
        host, stops, root, ..
    } = driven();
    let faults = LedgerWriteFaultGate::arm(root.path()).expect("write fault gate");
    faults.integrity_failure(1);
    let error = append_approval(&host).expect_err("the append's write is refused");
    assert_append_failed(&error, LedgerCode::LedgerMetaMismatch);
    let stop = stops
        .recv_timeout(GATE_WAIT)
        .expect("the Runtime is stopped through its sink");
    assert!(stop.is(LedgerCode::LedgerWriteFailed), "{stop:?}");
    drop(faults);
    host.close()
        .expect_err("the Runtime ended with its ledger failure");
}

#[test]
fn i1227_h7_an_append_behind_a_writer_stuck_in_a_read_stops_the_runtime() {
    let Driven {
        host,
        clock,
        stalls,
        stops,
        root,
        ..
    } = driven();
    let hold = WriterReadHoldGate::arm(root.path()).expect("read hold");
    let (ended, ends) = mpsc::channel();
    let (held, end) = thread::scope(|scope| {
        let host = &host;
        scope.spawn(move || host.query_persisted_events_for_test(EventQuery::default()));
        let held = hold.wait_held(GATE_WAIT);
        scope.spawn(move || {
            let _ = ended.send(append_approval(host));
        });
        clock.store(STALL_MS + 1, Ordering::SeqCst);
        // The append ends while the writer is still held in its read.
        let end = ends.recv_timeout(GATE_WAIT);
        hold.release();
        (held, end)
    });
    assert!(held, "the writer is held in the read");
    let error = end
        .expect("the append ends once the probe judged the writer")
        .expect_err("the append is not written");
    assert_append_failed(&error, LedgerCode::LedgerWriteFailed);
    for told in [&stalls, &stops] {
        assert_stuck_in_a_read(
            &told
                .recv_timeout(GATE_WAIT)
                .expect("the verdict, and the stop of the Runtime"),
        );
    }
    host.close()
        .expect_err("the Runtime ended with its ledger failure");
}

/// The read of a piece of work the ledger's writer is held in.
pub(super) enum HeldAt {
    /// Its read after this many.
    Read(usize),
    /// Its next read once it reaches this hook of its thread.
    Hook(&'static LocalKey<AroundReadForTest>),
}

/// What `work` gives, run on this thread with the ledger's writer held in its read `at` until a read
/// of another thread, sent behind that one, has ended at the reply limit: the held read has then
/// waited past the limit too. Those limits are the only real waits.
pub(super) fn past_the_reply_limit<T>(
    host: &RuntimeHost,
    state_root: &Path,
    at: HeldAt,
    work: impl FnOnce() -> T,
) -> T {
    let state_root = state_root.to_path_buf();
    let (armed, holds) = mpsc::channel();
    let arm = move |passing: usize| {
        let hold = WriterReadHoldGate::arm_after(&state_root, passing).expect("read hold");
        let _ = armed.send(hold);
    };
    thread::scope(|scope| {
        let behind = scope.spawn(move || {
            let hold = holds
                .recv_timeout(GATE_WAIT)
                .expect("the work reaches its read");
            let held = hold.wait_held(GATE_WAIT);
            let behind = host.query_persisted_events_for_test(EventQuery::default());
            hold.release();
            (held, behind)
        });
        match at {
            HeldAt::Read(passing) => arm(passing),
            HeldAt::Hook(hook) => hook.with(|around| {
                *around.borrow_mut() = Some(Box::new(move || -> Box<dyn std::any::Any> {
                    arm(0);
                    Box::new(())
                }));
            }),
        }
        let ended = work();
        let (held, behind) = behind.join().expect("the other thread");
        assert!(held, "the writer is held in the work's read");
        behind.expect_err("another thread's read keeps the reply limit");
        ended
    })
}

/// How many records of `event_type` the ledger holds.
fn recorded(host: &RuntimeHost, event_type: EventType) -> usize {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(event_type),
        ..EventQuery::default()
    })
    .expect("the records")
    .len()
}

#[test]
fn i1227_h8_the_fact_store_waits_out_a_held_read_and_follows_the_append() {
    for (case, passing) in [("the head", 0), ("the records since its last", 1)] {
        let Driven {
            host, stops, root, ..
        } = driven();
        past_the_reply_limit(&host, root.path(), HeldAt::Read(passing), || {
            append_approval(&host)
        })
        .unwrap_or_else(|error| panic!("{case}: the append and the store's read: {error:?}"));
        assert_eq!(
            recorded(&host, EventType::ApprovalDecision),
            1,
            "{case}: written once"
        );
        assert_running(&host, case);
        assert!(
            stops.try_recv().is_err(),
            "{case}: the ledger stops nothing"
        );
        host.close().expect("close host");
    }
}

#[test]
fn i1227_h9_a_fact_store_read_of_a_stuck_writer_stops_the_runtime() {
    let Driven {
        host,
        clock,
        stalls,
        stops,
        root,
        ..
    } = driven();
    let hold = WriterReadHoldGate::arm(root.path()).expect("read hold");
    let (ended, ends) = mpsc::channel();
    let (held, end) = thread::scope(|scope| {
        let host = &host;
        scope.spawn(move || {
            let _ = ended.send(append_approval(host));
        });
        // The record is written: the first read is the one by which the fact store follows it.
        let held = hold.wait_held(GATE_WAIT);
        clock.store(STALL_MS + 1, Ordering::SeqCst);
        // The read ends while the writer is still held in it.
        let end = ends.recv_timeout(GATE_WAIT);
        hold.release();
        (held, end)
    });
    assert!(held, "the writer is held in the fact store's read");
    let error = end
        .expect("the read ends once the probe judged the writer")
        .expect_err("the store did not follow the append");
    assert!(error.is_fatal(), "{error:?}");
    assert_eq!(error.code(), "fact_store_sync_failed", "{error:?}");
    let outcome = error.outcome();
    assert!(
        outcome
            .causes()
            .iter()
            .any(|link| link.outcome().code().as_str() == LedgerCode::LedgerWriteFailed.as_str()),
        "the failure names the ledger's code: {outcome:?}"
    );
    for told in [&stalls, &stops] {
        assert_stuck_in_a_read(
            &told
                .recv_timeout(GATE_WAIT)
                .expect("the verdict, and the stop of the Runtime"),
        );
    }
    assert!(
        host.is_shutdown_requested().expect("shutdown flag"),
        "the latch stops the Runtime"
    );
    host.close()
        .expect_err("the Runtime ended with its ledger failure");
}

#[test]
fn i1227_h10_an_evaluation_waits_out_a_held_read_of_a_completed_run() {
    let root = TempDir::new().expect("tempdir");
    let (host, _state, context, request, _policy_time, clock) =
        admitted_mapped_run_fixture_configured(&root, OUTCOME_KEY, |config| {
            config
                .with_frame_cleaner_held_for_test()
                .with_ledger_reply_timeout(REPLY_TIMEOUT)
        });
    let receipt = host
        .run_scheduled_contained_task(&context, &request)
        .expect("one mapped contained run");
    host.complete_scheduled_policy_run(&context, &receipt)
        .expect("the run settles");
    let reads = || {
        host.completed_run_reads_for_test()
            .expect("the completed runs read")
    };
    let before = reads();
    let at = POLICY_NOW_UNIX_MS + NEXT_CYCLE_MS;
    advance_manual_clock_to(&clock, at);
    let cycle = past_the_reply_limit(
        &host,
        root.path(),
        HeldAt::Hook(&AROUND_COMPLETED_RUN_READ),
        || {
            host.evaluate_policy_cycle_with_test_inputs(
                &mapped_policy_facts_at(OUTCOME_KEY, at, true),
                &policy_resources(),
                EvaluationTime {
                    unix_ms: at,
                    monotonic_ms: at,
                },
                SEED,
                PolicyTrigger::FactsChanged,
            )
        },
    )
    .unwrap_or_else(|error| panic!("the evaluation: {error:?}"));
    assert!(
        cycle.evaluation.is_some(),
        "it evaluates: {:?}",
        cycle.directive
    );
    assert_eq!(reads(), before + 1, "the run is confirmed, read once");
    assert_running(&host, "after the evaluation");
    host.close().expect("close host");
}

/// H11, H12: an evaluated and approved dispatch of the first instance, not admitted yet.
fn approved_dispatch(host: &RuntimeHost) -> (DispatchIntent, DecisionReasonChain) {
    host.activate_policy_catalog(&sources())
        .expect("activate the catalog");
    let (intent, reasons) = dispatch_of(&evaluated(host, POLICY_NOW_UNIX_MS), ALIASES[0]);
    record_policy_approval(host, &intent);
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("a capacity sample at the admission time");
    (intent, reasons)
}

#[test]
fn i1227_h11_an_admission_waits_out_a_held_read_and_grants_its_dispatch_once() {
    for (case, at) in [
        ("whether the decision is recorded", HeldAt::Read(0)),
        (
            "the position after the intent",
            HeldAt::Hook(&AROUND_ADMISSION_POSITION_READ),
        ),
    ] {
        let fixture = Fixture::new();
        let host = fixture.start(POLICY_NOW_UNIX_MS);
        let (intent, reasons) = approved_dispatch(&host);
        let context = policy_context(&host, &intent);
        let admitted = past_the_reply_limit(&host, fixture.root.path(), at, || {
            host.admit_policy_dispatch(&intent, &reasons, &context)
        })
        .unwrap_or_else(|error| panic!("{case}: the admission: {error:?}"));
        assert!(
            matches!(admitted, PolicyDispatchAdmission::Granted { .. }),
            "{case}: {admitted:?}"
        );
        for event_type in [
            EventType::PolicyDispatchIntent,
            EventType::PolicyDispatchAdmitted,
        ] {
            assert_eq!(recorded(&host, event_type), 1, "{case}: {event_type:?}");
        }
        assert_running(&host, case);
        host.close().expect("close host");
    }
}

#[test]
fn i1227_h12_an_admissions_read_of_its_approvals_keeps_the_reply_limit() {
    let fixture = Fixture::new();
    let host = fixture.start(POLICY_NOW_UNIX_MS);
    let (intent, reasons) = approved_dispatch(&host);
    let context = policy_context(&host, &intent);
    let held = hold_next_read(&AROUND_APPROVAL_READ, fixture.root.path());
    let refused = host
        .admit_policy_dispatch(&intent, &reasons, &context)
        .expect_err("the approvals were not read in time");
    assert!(
        held.load(Ordering::SeqCst),
        "the approvals' read was held past the reply limit"
    );
    assert_eq!(
        refused.code(),
        LedgerCode::WriterResponseTimeout.as_str(),
        "{refused:?}"
    );
    assert!(!refused.is_fatal(), "{refused:?}");
    assert_eq!(
        recorded(&host, EventType::PolicyDispatchIntent),
        0,
        "nothing of the dispatch is recorded"
    );
    assert_running(&host, "after the refused admission");
    let admitted = host
        .admit_policy_dispatch(&intent, &reasons, &context)
        .unwrap_or_else(|error| panic!("the same admission, asked again: {error:?}"));
    assert!(
        matches!(admitted, PolicyDispatchAdmission::Granted { .. }),
        "{admitted:?}"
    );
    host.close().expect("close host");
}

/// The receipt of a client's request of `operation`.
fn asked(host: &RuntimeHost, operation: &RuntimeOperation) -> RuntimeReceipt {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    host.process_request_for_test(
        &runtime_request(&ids, operation.clone()),
        ConnectionId::new(1).expect("connection"),
    )
    .expect("a receipt")
}

/// `receipt` fails its request alone: the ledger's code for a read not answered in time, at the read
/// `read_at` names.
fn assert_unanswered(receipt: &RuntimeReceipt, read_at: &str) {
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert_eq!(
        receipt.outcome().code().as_str(),
        LedgerCode::WriterResponseTimeout.as_str(),
        "{receipt:?}"
    );
    assert_eq!(
        serde_json::Value::Object(receipt.outcome().values().clone()),
        serde_json::json!({
            "operation": read_at,
            "runtime_code": "runtime_unavailable",
            "host_halted": false
        }),
        "{receipt:?}"
    );
}

/// Asks `operation` with the ledger's writer held in the request's read `at`, the one `read_at`
/// names, until that read ended at the reply limit: the request fails alone. Its receipt when it is
/// asked again, the writer free.
fn unanswered_then_asked_again(
    host: &RuntimeHost,
    state_root: &Path,
    operation: &RuntimeOperation,
    at: HeldAt,
    read_at: &str,
) -> RuntimeReceipt {
    let (held, unanswered) = match at {
        HeldAt::Read(passing) => {
            let hold = WriterReadHoldGate::arm_after(state_root, passing).expect("read hold");
            let unanswered = asked(host, operation);
            (hold.wait_held(Duration::ZERO), unanswered)
        }
        HeldAt::Hook(hook) => {
            let held = hold_next_read(hook, state_root);
            let unanswered = asked(host, operation);
            (held.load(Ordering::SeqCst), unanswered)
        }
    };
    assert!(held, "the writer is held in the read: {unanswered:?}");
    assert_unanswered(&unanswered, read_at);
    assert_running(host, read_at);
    let again = asked(host, operation);
    assert_eq!(
        again.state(),
        RuntimeReceiptState::Completed,
        "asked again: {again:?}"
    );
    assert_running(host, read_at);
    again
}

/// H16, H17, H18: `receipt` fails its request with the host's fatal `code` at the read `read_at`
/// names, and the Runtime is stopped by it.
fn assert_stopped_by(host: &RuntimeHost, receipt: &RuntimeReceipt, code: &str, read_at: &str) {
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    let outcome = receipt.outcome();
    assert_eq!(outcome.code().as_str(), code, "{receipt:?}");
    assert_eq!(
        outcome.value("operation"),
        Some(&serde_json::json!(read_at)),
        "{receipt:?}"
    );
    assert!(
        receipt
            .error_projection()
            .expect("the request's failure")
            .fatal,
        "{receipt:?}"
    );
    assert!(
        host.is_shutdown_requested().expect("shutdown flag"),
        "the latch stops the Runtime: {receipt:?}"
    );
}

/// H16, H18: `receipt` names the ledger's own code as its failure's cause: the writer that ended.
fn assert_names_the_ended_writer(receipt: &RuntimeReceipt) {
    assert!(
        receipt
            .outcome()
            .causes()
            .iter()
            .any(|link| link.outcome().code().as_str() == LedgerCode::WriterUnavailable.as_str()),
        "the failure names the ledger's code: {receipt:?}"
    );
}

/// The ledger's writer, sealed since the probe judged it, ends once the read that held it does.
fn wait_for_the_writers_end(host: &RuntimeHost) {
    wait_until(GATE_WAIT, || {
        host.ledger_writer_ended_for_test()
            .expect("the host's ledger")
    });
}

/// H17, H18: what the ledger's writer, judged stuck in a read of another thread, is by the time a
/// request sends its own read.
#[derive(Clone, Copy)]
enum Judged {
    /// Held in that other read still: it answers nobody.
    StillHeld,
    /// Ended, that other read over.
    Ended,
}

/// The receipt of `operation`, asked of a Runtime whose ledger's writer is judged stuck once the
/// request reaches `hook`, right before one of its reads: that read meets a writer that is `judged`.
fn asked_of_a_judged_writer(
    host: &RuntimeHost,
    state_root: &Path,
    controls: LedgerControls,
    hook: &'static LocalKey<AroundReadForTest>,
    judged: Judged,
    operation: &RuntimeOperation,
) -> RuntimeReceipt {
    let (reaches, reached) = mpsc::channel();
    let (goes_on, going_on) = mpsc::channel();
    hook.with(|around| {
        *around.borrow_mut() = Some(Box::new(move || -> Box<dyn std::any::Any> {
            let _ = reaches.send(());
            // Ends at once when the other thread failed; its panic is the test's.
            let _: Result<(), _> = going_on.recv_timeout(GATE_WAIT);
            Box::new(())
        }));
    });
    thread::scope(|scope| {
        let judging = scope.spawn(move || {
            reached
                .recv_timeout(GATE_WAIT)
                .expect("the request reaches its read");
            let hold = WriterReadHoldGate::arm(state_root).expect("read hold");
            scope.spawn(move || host.query_persisted_events_for_test(EventQuery::default()));
            assert!(
                hold.wait_held(GATE_WAIT),
                "the writer is held in the other read"
            );
            controls.clock.store(STALL_MS + 1, Ordering::SeqCst);
            for told in [&controls.stalls, &controls.stops] {
                assert_stuck_in_a_read(
                    &told
                        .recv_timeout(GATE_WAIT)
                        .expect("the verdict, and the stop of the Runtime"),
                );
            }
            let still_held = match judged {
                Judged::StillHeld => Some(hold),
                Judged::Ended => {
                    hold.release();
                    wait_for_the_writers_end(host);
                    None
                }
            };
            let _ = goes_on.send(());
            still_held
        });
        let receipt = asked(host, operation);
        drop(judging.join().expect("the writer is judged"));
        receipt
    })
}

/// H13, H17: a root, its host as `configure` changes its configuration, whose direct run ended, and
/// a client's cancel of that run.
fn ended_direct_run(
    configure: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> (TempDir, RuntimeHost, RuntimeOperation) {
    const ALIAS: &str = "neutral.instance";
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let package = direct_run_package(&root, &state);
    let host = RuntimeHost::start(
        configure(
            config(&root)
                .with_runtime_clock(Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0)))
                .with_frame_cleaner_held_for_test()
                .with_ledger_reply_timeout(REPLY_TIMEOUT),
        ),
        Arc::new(FakeProvider::one(ALIAS, instance_id(), state)),
    )
    .expect("runtime host");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &ids,
        RuntimeOperation::run_contained_task(
            ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package).expect("task request"),
        ),
    );
    let ended = host
        .process_request_for_test(&run, ConnectionId::new(2).expect("connection"))
        .expect("the run's receipt");
    assert!(
        matches!(
            ended.result(),
            Some(RuntimeResult::ContainedTaskCompleted { .. })
        ),
        "the run ended: {ended:?}"
    );
    let cancel = RuntimeOperation::CancelContainedTask {
        task_request_id: run.request_id(),
    };
    (root, host, cancel)
}

#[test]
fn i1227_h13_a_cancel_whose_lease_read_is_not_answered_in_time_fails_alone() {
    let (root, host, cancel) = ended_direct_run(std::convert::identity);
    let cancelled = unanswered_then_asked_again(
        &host,
        root.path(),
        &cancel,
        HeldAt::Hook(&AROUND_CANCEL_LEASE_READ),
        HostLocation::QueryContainedTaskLeaseTerminal.as_str(),
    );
    assert!(
        matches!(
            cancelled.result(),
            Some(RuntimeResult::ContainedTaskCancellation {
                status: ContainedTaskCancellationStatus::Terminal { .. },
                ..
            })
        ),
        "{cancelled:?}"
    );
    host.close().expect("close host");
}

/// H14, H18: a root, its host as `configure` changes its configuration, and a client's projection at
/// a position before the last record: its facts are read from the ledger, the head, then the records.
fn an_earlier_projection(
    configure: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> (Fixture, RuntimeHost, RuntimeOperation) {
    let fixture = Fixture::new();
    let host = fixture
        .try_start_with(POLICY_NOW_UNIX_MS, configure)
        .expect("runtime host");
    host.activate_policy_catalog(&sources())
        .expect("activate the catalog");
    dispatch_each(&host, POLICY_NOW_UNIX_MS);
    let page = |cursor| {
        ProjectInterfaceRequest::current()
            .with_decision_page(ProjectDecisionPageRequest::new(1, cursor).expect("page request"))
            .expect("a paged project request")
    };
    let first = project_snapshot(&host, page(None));
    let cursor = first.decision_page.next_cursor().cloned();
    assert!(cursor.is_some(), "the first page has a next one: {first:?}");
    // The live fact store follows this record past the first page's position, so the next page reads
    // the facts at that position from the ledger.
    append_approval(&host).expect("a record after the first page");
    let next = RuntimeOperation::ProjectInterface {
        request: page(cursor),
    };
    (fixture, host, next)
}

#[test]
fn i1227_h14_a_projection_whose_fact_read_is_not_answered_in_time_fails_alone() {
    let (fixture, host, next) = an_earlier_projection(std::convert::identity);
    for read in [
        &AROUND_FACT_HISTORY_HEAD_READ,
        &AROUND_FACT_HISTORY_RECORDS_READ,
    ] {
        let projected = unanswered_then_asked_again(
            &host,
            fixture.root.path(),
            &next,
            HeldAt::Hook(read),
            HostLocation::ProjectFactHistory.as_str(),
        );
        assert!(
            matches!(
                projected.result(),
                Some(RuntimeResult::ProjectInterface { .. })
            ),
            "{projected:?}"
        );
    }
    host.close().expect("close host");
}

/// H15, H16: a client's assessment of a trend the ledger holds nothing of.
fn assessment() -> RuntimeOperation {
    RuntimeOperation::AssessPredictiveMaintenance {
        query: Box::new(
            RuntimeMaintenanceQuery::new(
                POLICY_INSTANCE_ALIAS,
                "fixture.observe",
                FactScope::Instance {
                    instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
                },
                "resource.primary",
                1,
                POLICY_NOW_UNIX_MS,
                RuntimePlanningDocument::encode(
                    RuntimePlanningDocumentKind::MaintenanceTrendPolicy,
                    &MaintenanceTrendPolicy::default(),
                )
                .expect("the trend policy"),
            )
            .expect("maintenance query"),
        ),
    }
}

#[test]
fn i1227_h15_an_assessment_whose_read_is_not_answered_in_time_fails_alone() {
    let Driven {
        host, stops, root, ..
    } = driven();
    // Its reads are of the head and of the records.
    for passing in [0, 1] {
        let assessed = unanswered_then_asked_again(
            &host,
            root.path(),
            &assessment(),
            HeldAt::Read(passing),
            ContractLocation::AssessPredictiveMaintenance.as_str(),
        );
        assert!(
            matches!(
                assessed.result(),
                Some(RuntimeResult::PredictiveMaintenanceAssessed { .. })
            ),
            "{assessed:?}"
        );
    }
    assert!(stops.try_recv().is_err(), "the ledger stops nothing");
    host.close().expect("close host");
}

#[test]
fn i1227_h16_a_client_request_read_of_a_stuck_writer_stops_the_runtime() {
    let Driven {
        host,
        clock,
        stalls,
        stops,
        root,
        ..
    } = driven();
    let hold = WriterReadHoldGate::arm_after(root.path(), 1).expect("read hold");
    let unanswered = asked(&host, &assessment());
    let held = hold.wait_held(Duration::ZERO);
    let early = stalls.try_recv();
    clock.store(STALL_MS + 1, Ordering::SeqCst);
    let stall = stalls.recv_timeout(GATE_WAIT);
    hold.release();
    let stop = stops.recv_timeout(GATE_WAIT);
    wait_for_the_writers_end(&host);
    let refused = asked(&host, &assessment());
    assert!(held, "the writer is held in the assessment's read");
    assert_unanswered(
        &unanswered,
        ContractLocation::AssessPredictiveMaintenance.as_str(),
    );
    assert!(
        early.is_err(),
        "a read not answered in time is no stuck writer: {early:?}"
    );
    for told in [stall, stop] {
        assert_stuck_in_a_read(&told.expect("the verdict, and the stop of the Runtime"));
    }
    assert_stopped_by(
        &host,
        &refused,
        HostCode::MaintenanceLedgerPositionQueryFailed.as_str(),
        ContractLocation::AssessPredictiveMaintenance.as_str(),
    );
    assert_names_the_ended_writer(&refused);
    host.close()
        .expect_err("the Runtime ended with its ledger failure");
}

#[test]
fn i1227_h17_a_cancel_whose_lease_read_meets_a_judged_writer_stops_the_runtime() {
    let (controls, configure) = driven_ledger();
    let (root, host, cancel) = ended_direct_run(configure);
    let refused = asked_of_a_judged_writer(
        &host,
        root.path(),
        controls,
        &AROUND_CANCEL_LEASE_READ,
        Judged::StillHeld,
        &cancel,
    );
    assert_stopped_by(
        &host,
        &refused,
        "ledger_failure",
        HostLocation::QueryContainedTaskLeaseTerminal.as_str(),
    );
    host.close()
        .expect_err("the Runtime ended with its ledger failure");
}

#[test]
fn i1227_h18_a_projection_whose_fact_read_meets_an_ended_writer_stops_the_runtime() {
    for read in [
        &AROUND_FACT_HISTORY_HEAD_READ,
        &AROUND_FACT_HISTORY_RECORDS_READ,
    ] {
        let (controls, configure) = driven_ledger();
        let (fixture, host, next) = an_earlier_projection(configure);
        let refused = asked_of_a_judged_writer(
            &host,
            fixture.root.path(),
            controls,
            read,
            Judged::Ended,
            &next,
        );
        assert_stopped_by(
            &host,
            &refused,
            HostCode::FactStoreQueryFailed.as_str(),
            HostLocation::ProjectFactHistory.as_str(),
        );
        assert_names_the_ended_writer(&refused);
        host.close()
            .expect_err("the Runtime ended with its ledger failure");
    }
}
