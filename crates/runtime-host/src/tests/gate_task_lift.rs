// SPDX-License-Identifier: AGPL-3.0-only

// A pause lifted by hand (0.12.183; the owner's direction of 12-20 that a paused task a person
// checked may be lifted; the coordinator's rulings of 12-20 on lifting a pause by hand, items 1 to
// 13; contracts/policy-suspension.md, "Lifting (R19)"): `LiftTaskPause` names a pair (task,
// application) and, optionally, the dispatch whose pause it lifts, with a closed word of why. The
// Runtime writes the lift once as a `goal_missed` planning signal
// `signal:task_pause:released:<hex>` (the `<hex>` of the pause's `signal:task_pause:held:`
// record), with `policy_task_pause_released` (info: `task_id`, `instance_id` the alias,
// `decision_id`, `pause_cause`, `failure_code`, `lift_reason`) and one line of the daemon's log,
// no `runtime.failed`; the pause is then lifted as one whose package changed is. The pair's value
// record is not touched, so the same failure afterwards is judged by the pair's own rule.
//
// - l1: each of the seven `pause_cause` words is lifted on a connection bound to `ui`, the answer
//   naming the paused dispatch, its word, its failure's code and the lift's word; exactly one
//   record and one line of the daemon's log; an evaluation after it dispatches the pair and names
//   no `policy_task_paused`.
// - l2: a pause settled without its PAUSE-LOUD record, lifted: the root's next start (it seeds) and
//   the one after it (it loads) dispatch the pair and tell nothing of the pause, the value records
//   as a replay of the history gives them; `actingd suspended` on the closed root lists the pair
//   under `lifted` (`lifted_by` `manual`, the word) and not under `suspended`.
// - l3: a lift asked twice writes one record and answers the first lift's word; the same failure
//   after the lift pauses the pair again at once by the streak's own rule, under a new dispatch,
//   told once more; the old lift lifts nothing of it and naming the old dispatch is refused.
// - l4: the refusals: a pair no pause holds, the fact refresh, another dispatch than the one that
//   holds the pair; nothing written, nothing in the daemon's log.
// - l5 (since 0.12.198; `runtime-client` 45): a client that asks a `ScheduleExplanation` for the
//   paused tasks reads what `actingd suspended` lists, on a start that evaluated nothing yet; one that
//   does not ask gets no such member; a pause lifted by hand leaves the list.
// - l6 (the same revision): each row says whether the catalog in use still has the task its pause
//   holds, on gate_372k5's generations of a catalog: gone, kept, renamed, another application's.
//
// The budget fixture's one task `fixture.observe` runs on `fixture-instance-a`, as gate_469_h2 and
// gate_pause_loud run it: a run is a fresh start of the host on the root at its time (the root's
// first start activates and approves the catalog), the pair's dispatch evaluated and admitted, the
// Runtime clock moved on by the run's runtime, then settled with the run's input; the runs are 10
// minutes apart. An evaluation after a lift is a day later, past the window whose runtime budget a
// run over its budget used up. No real clock, no sleep.

use super::gate_372k2::{Slots, at};
use super::gate_372k5 as k5;
use super::gate_386_sr2b1::{admit, failure_of};
use super::*;
use crate::codes::{HostCode, PauseCause};
use crate::failure_identity::{FailureIdentity, IdentityFrame, IdentityPackage};
use crate::host::SETTLE_UNTOLD_FOR_TEST;
use crate::policy_control::PolicyValueRecord;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{
    PolicyPlanningSignalKind, RuntimeChannel, RuntimePayload, RuntimeScheduleExplanation,
    SchedulePausedTask, SchedulePausedTasks, StartReportTaggedState, TaskPauseLift,
    TaskPauseLiftReason,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const TASK: &str = "fixture.observe";
const BETWEEN_RUNS_MS: u64 = 600_000;
const DAY_MS: u64 = 86_400_000;
// A run's runtime, within the budget fixture's 300 s runtime budget.
const RUN_MS: u64 = 75_000;
// A run's runtime above that budget.
const OVER_BUDGET_MS: u64 = 400_000;
const BACKOFF_MS: u64 = 30_000;
const HELD_PREFIX: &str = "signal:task_pause:held:";
const RELEASED_PREFIX: &str = "signal:task_pause:released:";
const RELEASED: &str = "policy_task_pause_released";
const HELD: &str = "policy_task_pause_held";

// ---- The fixture.

// The daemon's log as actingd's reporter writes it: the outcomes the host hands it.
#[derive(Default)]
struct DaemonLog {
    lines: std::sync::Mutex<Vec<Outcome>>,
}

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, outcome: &Outcome) {
        self.lines.lock().expect("daemon log").push(outcome.clone());
    }
}

impl DaemonLog {
    // The lines of `code` handed to the log so far, in order.
    fn of(&self, code: &str) -> Vec<Outcome> {
        self.lines
            .lock()
            .expect("daemon log")
            .iter()
            .filter(|outcome| outcome.code().as_str() == code)
            .cloned()
            .collect()
    }
}

// A host on `root` for the fixture instance `registered`, its Runtime clock a manual one at `at`
// and `log` its daemon's log.
fn start(
    root: &TempDir,
    registered: InstanceId,
    at: u64,
    log: &Arc<DaemonLog>,
) -> (RuntimeHost, Arc<ManualRuntimeClock>) {
    let clock = Arc::new(ManualRuntimeClock::new(at, 0));
    let host = RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_daemon_reporter(log.clone()),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            registered,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    (host, clock)
}

// The budget fixture with its one task changed by `mutate`.
fn sources_with(mutate: impl FnOnce(&mut Value)) -> CatalogSources {
    let mut sources = budget_policy_sources(1);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("the task fixture");
    mutate(&mut tasks["tasks"][0]);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    sources
}

// The rule that pauses at the second same failure, retries left.
fn repeated_rule() -> CatalogSources {
    sources_with(|task| {
        task["on_failure"] = json!({
            "action": "continue",
            "retry_limit": 3,
            "retry_backoff_ms": BACKOFF_MS,
            "escalation_threshold": 2
        });
    })
}

// A failure identity whose base is `code` (its main package not measured, no frame).
fn identity(code: Code) -> String {
    FailureIdentity {
        base: code.as_str().to_owned(),
        key: "0".repeat(12),
        main: IdentityPackage {
            id_hash: "0a1b2c3d".to_owned(),
            hash: "x".to_owned(),
        },
        layers: Vec::new(),
        frame: IdentityFrame::None,
    }
    .encode()
}

fn capture_failed() -> Code {
    RuntimeErrorCode::CaptureFailed.code()
}

fn unrecorded_screen() -> Code {
    actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskLinearUnrecordedScreen.code()
}

// A failed run with `code`, `identity` and `class`.
fn failed(code: Code, identity: Option<String>, class: PolicyFailureClass) -> PolicyExecutionInput {
    PolicyExecutionInput::Failed {
        outcome: Outcome::new(code),
        failure_identity: identity,
        class,
    }
}

// The same recoverable capture failure, of one identity.
fn recoverable() -> PolicyExecutionInput {
    failed(
        capture_failed(),
        Some(identity(capture_failed())),
        PolicyFailureClass::Recoverable,
    )
}

// A linear step on a screen its package never recorded, during its break-in (class severe), with
// the values the kernel always gives the code.
fn unrecorded() -> PolicyExecutionInput {
    PolicyExecutionInput::Failed {
        outcome: Outcome::new(unrecorded_screen())
            .pack_operation_id("open")
            .page_ids(["neutral/list", "neutral/home"])
            .attempts(1_u32),
        failure_identity: Some(identity(unrecorded_screen())),
        class: PolicyFailureClass::Severe,
    }
}

// One way to pause the pair: the catalog, each run's input and runtime (the last one pauses), the
// word and the code the pause names, and how a person lifts it.
struct Case {
    word: PauseCause,
    sources: CatalogSources,
    runs: Vec<(PolicyExecutionInput, u64)>,
    failure_code: Code,
    reason: TaskPauseLiftReason,
}

// The pair paused by `case`'s runs on `root`, each on a fresh host 10 minutes after the one before;
// the last host stays open. Returns it, its clock and the record that paused the pair.
fn paused_by(
    case: &Case,
    root: &TempDir,
    registered: InstanceId,
    log: &Arc<DaemonLog>,
) -> (
    RuntimeHost,
    Arc<ManualRuntimeClock>,
    actingcommand_contract::PolicyExecutionEventData,
) {
    let mut at = POLICY_NOW_UNIX_MS;
    let last = case.runs.len() - 1;
    for (index, ((input, runtime_ms), seed)) in case.runs.iter().zip(100_u64..).enumerate() {
        let (host, clock) = start(root, registered, at, log);
        if index == 0 {
            host.activate_policy_catalog(&case.sources)
                .expect("activate the catalog");
        }
        let (intent, _) = admit(&host, at, seed, index == 0);
        clock.advance(*runtime_ms);
        let settled = host
            .record_policy_dispatch_outcome(&intent.decision_id, input)
            .expect("the settlement");
        assert!(host.fatal_error().expect("runtime health").is_none());
        if index == last {
            assert_eq!(
                failure_of(&settled).disposition,
                PolicyFailureDisposition::PausedTask,
                "{}",
                case.word.as_str()
            );
            return (host, clock, settled);
        }
        host.close().expect("close the host");
        at += BETWEEN_RUNS_MS;
    }
    panic!("a case has runs")
}

// A connection bound to `ui` by its `BindChannel`.
fn ui_client(host: &RuntimeHost) -> TestClient {
    let mut client = TestClient::connect(host);
    let bind = client.request(RuntimeOperation::BindChannel {
        channel: RuntimeChannel::Ui,
        via: None,
        initiator: None,
    });
    assert_eq!(
        client.send(&bind).state(),
        RuntimeReceiptState::Completed,
        "bound to ui"
    );
    client
}

// The `LiftTaskPause` of the pair on `client`'s connection, naming `decision_id` when given.
fn lift(
    client: &mut TestClient,
    task_id: &str,
    decision_id: Option<&str>,
    reason: TaskPauseLiftReason,
) -> RuntimeReceipt {
    let request = client.request(RuntimeOperation::LiftTaskPause {
        instance_alias: POLICY_INSTANCE_ALIAS.to_owned(),
        task_id: task_id.to_owned(),
        decision_id: decision_id.map(str::to_owned),
        reason,
    });
    client.send(&request)
}

// The answer of a completed lift.
#[track_caller]
fn lifted(receipt: &RuntimeReceipt) -> TaskPauseLift {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(
        receipt.outcome().code().as_str(),
        "request_lift_task_pause_completed"
    );
    let Some(RuntimeResult::TaskPauseLifted { lifted }) = receipt.result() else {
        panic!("expected the lift: {receipt:?}");
    };
    lifted.clone()
}

// A refused lift's code and its `decision_id` value, nothing else answered.
#[track_caller]
fn refused(receipt: &RuntimeReceipt) -> (String, Option<Value>) {
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert!(receipt.result().is_none(), "{receipt:?}");
    let outcome = receipt.outcome();
    (
        outcome.code().as_str().to_owned(),
        outcome.value("decision_id").cloned(),
    )
}

// A `goal_missed` planning signal of the ledger.
#[derive(Debug, Clone, PartialEq)]
struct Signal {
    signal_id: String,
    task_id: Option<String>,
    instance_id: String,
    kind: PolicyPlanningSignalKind,
    outcome: Outcome,
    observed_at_unix_ms: u64,
}

// The planning signals whose `signal_id` starts with `prefix`, in ledger order.
fn signals(host: &RuntimeHost, prefix: &str) -> Vec<Signal> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::PolicyPlanningSignalObserved),
        ..EventQuery::default()
    })
    .expect("the planning signals")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload))
            if payload.signal_id().starts_with(prefix) =>
        {
            Some(Signal {
                signal_id: payload.signal_id().to_owned(),
                task_id: payload.task_id().map(str::to_owned),
                instance_id: payload.instance_id().to_owned(),
                kind: payload.kind(),
                outcome: payload.outcome().clone(),
                observed_at_unix_ms: payload.observed_at_unix_ms(),
            })
        }
        _ => None,
    })
    .collect()
}

// The `runtime.failed` records of the codes of a pair's pause, their codes in ledger order.
fn failed_records(host: &RuntimeHost) -> Vec<String> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::RuntimeFailed),
        ..EventQuery::default()
    })
    .expect("the runtime failures")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Runtime(RuntimePayload::Failed(payload))
            if payload
                .outcome()
                .code()
                .as_str()
                .starts_with("policy_task_pause_") =>
        {
            Some(payload.outcome().code().as_str().to_owned())
        }
        _ => None,
    })
    .collect()
}

// The `signal_id` of the lift of the pair's pause by `decision_id`.
fn released_id(task_id: &str, decision_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(task_id.as_bytes());
    hasher.update([0_u8]);
    hasher.update(POLICY_INSTANCE_ALIAS.as_bytes());
    hasher.update([0_u8]);
    hasher.update(decision_id.as_bytes());
    format!("{RELEASED_PREFIX}{:x}", hasher.finalize())
}

// The values of the lift of the pair's pause by `decision_id`.
fn released_values(
    decision_id: &str,
    cause: PauseCause,
    failure_code: Code,
    reason: TaskPauseLiftReason,
) -> Value {
    json!({
        "task_id": TASK,
        "instance_id": POLICY_INSTANCE_ALIAS,
        "decision_id": decision_id,
        "pause_cause": cause.as_str(),
        "failure_code": failure_code.as_str(),
        "lift_reason": reason.as_str(),
    })
}

// `signal` is the lift of the pair's pause by `decision_id`, with `values`, at `at`.
#[track_caller]
fn assert_released(signal: &Signal, decision_id: &str, values: &Value, at: u64) {
    assert_eq!(
        signal.signal_id,
        released_id(TASK, decision_id),
        "{signal:?}"
    );
    assert_eq!(signal.task_id.as_deref(), Some(TASK), "{signal:?}");
    assert_eq!(signal.instance_id, POLICY_INSTANCE_ALIAS, "{signal:?}");
    assert_eq!(
        signal.kind,
        PolicyPlanningSignalKind::GoalMissed,
        "{signal:?}"
    );
    assert_eq!(signal.outcome.code().as_str(), RELEASED, "{signal:?}");
    assert_eq!(
        &Value::Object(signal.outcome.values().clone()),
        values,
        "{signal:?}"
    );
    assert_eq!(signal.observed_at_unix_ms, at, "{signal:?}");
}

// How this start of the host restored the decision memory, as its start report says.
fn tagged_start(host: &RuntimeHost) -> Option<StartReportTaggedState> {
    let mut client = TestClient::connect(host);
    let request = client.request(RuntimeOperation::start_report());
    let receipt = client.send(&request);
    let Some(RuntimeResult::StartReport { report }) = receipt.result() else {
        panic!("expected the start report: {receipt:?}");
    };
    report.tagged_state
}

// Whether a decision of the pair in `evaluation` names `policy_task_paused`.
fn names_pause(evaluation: &actingcommand_policy::PolicyEvaluation) -> bool {
    evaluation
        .decisions
        .iter()
        .filter(|decision| {
            decision.task_id == TASK
                && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
        })
        .flat_map(|decision| decision.reasons.iter())
        .any(|reason| reason.outcome.is(HostCode::PolicyTaskPaused))
}

// An evaluation at `at` (the Runtime clock moved there first) finds the pair due and paused: not
// dispatched, its reasons naming `policy_task_paused`.
#[track_caller]
fn assert_paused_at(host: &RuntimeHost, clock: &ManualRuntimeClock, at: u64, seed: u64) {
    advance_manual_clock_to(clock, at);
    let evaluation = host
        .evaluate_policy_cycle_with_test_inputs(
            &policy_facts(),
            &policy_resources(),
            EvaluationTime {
                unix_ms: at,
                monotonic_ms: at,
            },
            seed,
            PolicyTrigger::FactsChanged,
        )
        .expect("evaluate the policy")
        .evaluation
        .expect("an evaluation");
    assert!(
        !evaluation
            .dispatch_intents
            .iter()
            .any(|intent| intent.task_id == TASK),
        "the pair is not dispatched: {evaluation:#?}"
    );
    assert!(names_pause(&evaluation), "the pause holds the pair");
}

// An evaluation at `at` (the Runtime clock moved there first) dispatches the pair and names no
// `policy_task_paused`; its intent and reasons.
#[track_caller]
fn assert_dispatched_at(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    at: u64,
    seed: u64,
) -> (DispatchIntent, DecisionReasonChain) {
    advance_manual_clock_to(clock, at);
    let (cycle, intent, reasons) =
        evaluated_policy_dispatch_at(host, PolicyTrigger::FactsChanged, at, seed);
    assert_eq!(intent.task_id, TASK);
    let evaluation = cycle.evaluation.as_ref().expect("an evaluation");
    assert!(!names_pause(evaluation), "no pause holds the pair");
    (intent, reasons)
}

// ---- The tests.

// l1: each of the seven words of `pause_cause`, lifted on a connection bound to `ui` (the UI list
// takes the request), every other one naming its dispatch: the answer names the paused dispatch,
// the word, the failure's code and the lift's word, recorded now; the ledger holds exactly one
// lift with those values at the lift's time, the daemon's log one line of it, and no
// `runtime.failed` of it; an evaluation a day later dispatches the pair and names no pause.
#[test]
fn task_lift_l1_each_pause_cause_is_lifted_once_and_the_pair_is_admitted() {
    let interrupted = SharedCode::PolicySettlementInterrupted.code();
    let cases = [
        Case {
            word: PauseCause::SevereFailure,
            sources: budget_policy_sources(1),
            runs: vec![(
                failed(
                    capture_failed(),
                    Some(identity(capture_failed())),
                    PolicyFailureClass::Severe,
                ),
                RUN_MS,
            )],
            failure_code: capture_failed(),
            reason: TaskPauseLiftReason::Checked,
        },
        Case {
            word: PauseCause::UnrecordedScreen,
            sources: budget_policy_sources(1),
            runs: vec![(unrecorded(), RUN_MS)],
            failure_code: unrecorded_screen(),
            reason: TaskPauseLiftReason::ScreenPassed,
        },
        Case {
            word: PauseCause::RuntimeBudgetExceeded,
            sources: budget_policy_sources(1),
            runs: vec![(recoverable(), OVER_BUDGET_MS)],
            failure_code: actingcommand_contract::POLICY_RUNTIME_BUDGET_EXCEEDED,
            reason: TaskPauseLiftReason::RepairedElsewhere,
        },
        Case {
            word: PauseCause::InterruptedAgain,
            sources: budget_policy_sources(1),
            runs: vec![
                (
                    failed(interrupted, None, PolicyFailureClass::Severe),
                    RUN_MS,
                ),
                (
                    failed(interrupted, None, PolicyFailureClass::Severe),
                    RUN_MS,
                ),
            ],
            failure_code: interrupted,
            reason: TaskPauseLiftReason::PersonDealtWith,
        },
        Case {
            word: PauseCause::SensitiveTask,
            sources: sources_with(|task| task["sensitive"] = json!(true)),
            runs: vec![(recoverable(), RUN_MS)],
            failure_code: capture_failed(),
            reason: TaskPauseLiftReason::Checked,
        },
        Case {
            word: PauseCause::RepeatedFailure,
            sources: repeated_rule(),
            runs: vec![(recoverable(), RUN_MS), (recoverable(), RUN_MS)],
            failure_code: capture_failed(),
            reason: TaskPauseLiftReason::RepairedElsewhere,
        },
        Case {
            word: PauseCause::RetriesExhausted,
            sources: sources_with(|task| {
                task["on_failure"] = json!({
                    "action": "pause",
                    "retry_limit": 0,
                    "retry_backoff_ms": BACKOFF_MS,
                    "escalation_threshold": 3
                });
            }),
            runs: vec![(recoverable(), RUN_MS)],
            failure_code: capture_failed(),
            reason: TaskPauseLiftReason::ScreenPassed,
        },
    ];
    for (index, case) in cases.iter().enumerate() {
        let word = case.word.as_str();
        let root = TempDir::new().expect("tempdir");
        let registered = instance_id();
        let log = Arc::new(DaemonLog::default());
        let (host, clock, settled) = paused_by(case, &root, registered, &log);
        let lift_at = settled.observed_at_unix_ms + 1_000;
        assert_paused_at(&host, &clock, lift_at, 300);

        let named = (index % 2 == 1).then_some(settled.decision_id.as_str());
        let mut client = ui_client(&host);
        let answer = lifted(&lift(&mut client, TASK, named, case.reason));
        assert_eq!(
            answer,
            TaskPauseLift {
                instance_alias: POLICY_INSTANCE_ALIAS.to_owned(),
                task_id: TASK.to_owned(),
                decision_id: settled.decision_id.clone(),
                pause_cause: word.to_owned(),
                failure_code: Some(case.failure_code.into()),
                lift_reason: case.reason,
                recorded: true,
            },
            "{word}"
        );
        let released = signals(&host, RELEASED_PREFIX);
        let [record] = released.as_slice() else {
            panic!("{word}: one lift: {released:#?}");
        };
        let values = released_values(
            &settled.decision_id,
            case.word,
            case.failure_code,
            case.reason,
        );
        assert_released(record, &settled.decision_id, &values, lift_at);
        let lines = log.of(RELEASED);
        let [line] = lines.as_slice() else {
            panic!("{word}: one line of the daemon's log: {lines:?}");
        };
        assert_eq!(&Value::Object(line.values().clone()), &values, "{word}");
        assert!(
            !failed_records(&host).iter().any(|code| code == RELEASED),
            "{word}: a lift is no failure"
        );

        let (intent, reasons) = assert_dispatched_at(&host, &clock, lift_at + DAY_MS, 301);
        let PolicyDispatchAdmission::Granted { .. } = host
            .admit_policy_dispatch(&intent, &reasons, &policy_context(&host, &intent))
            .expect("the lifted pair's admission")
        else {
            panic!("{word}: expected a granted dispatch")
        };
        assert!(
            host.fatal_error().expect("runtime health").is_none(),
            "{word}"
        );
        host.close().expect("close the host");
    }
}

// l2: a pause settled as a build before PAUSE-LOUD settled it (no record of it, nothing told) is
// lifted with `person_dealt_with`. The root's next start seeds (it replays the history) and the one
// after it loads (the pair's streak from its value record): each finds the lift, dispatches the
// pair, writes and tells nothing of the pause (no `signal:task_pause:held:` record, no line, no
// `runtime.failed`), and holds the value records a replay of the history gives. `actingd
// suspended` on the closed root lists the pair under `lifted`, `lifted_by` `manual`, `effective`
// `next_evaluation`, its word and its paused dispatch, and nothing under `suspended`.
#[test]
fn task_lift_l2_both_starts_and_the_offline_report_take_the_pair_as_lifted() {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let log = Arc::new(DaemonLog::default());
    let sources = budget_policy_sources(1);
    let case = Case {
        word: PauseCause::UnrecordedScreen,
        sources: sources.clone(),
        runs: vec![(unrecorded(), RUN_MS)],
        failure_code: unrecorded_screen(),
        reason: TaskPauseLiftReason::PersonDealtWith,
    };
    SETTLE_UNTOLD_FOR_TEST.with(|untold| untold.set(true));
    let (host, clock, settled) = paused_by(&case, &root, registered, &log);
    SETTLE_UNTOLD_FOR_TEST.with(|untold| untold.set(false));
    assert!(signals(&host, HELD_PREFIX).is_empty());
    let lift_at = settled.observed_at_unix_ms + 1_000;
    advance_manual_clock_to(&clock, lift_at);
    let mut client = TestClient::connect(&host);
    let answer = lifted(&lift(&mut client, TASK, None, case.reason));
    assert!(answer.recorded);
    assert_eq!(answer.decision_id, settled.decision_id);
    let released = signals(&host, RELEASED_PREFIX);
    assert_eq!(released.len(), 1, "{released:#?}");
    host.close().expect("close the first host");

    for (index, tagged) in [StartReportTaggedState::Seed, StartReportTaggedState::Load]
        .into_iter()
        .enumerate()
    {
        let at = lift_at + DAY_MS * (index as u64 + 1);
        let (host, clock) = start(&root, registered, at, &log);
        assert_eq!(tagged_start(&host), Some(tagged), "start {index}");
        assert_eq!(signals(&host, RELEASED_PREFIX), released, "start {index}");
        assert!(
            signals(&host, HELD_PREFIX).is_empty(),
            "start {index}: a lifted pause is not told"
        );
        assert!(log.of(HELD).is_empty(), "start {index}");
        assert!(failed_records(&host).is_empty(), "start {index}");
        assert_dispatched_at(&host, &clock, at, 400 + index as u64);
        // The lift touched no value record: the pair's is the replay's, paused by its dispatch.
        let (held, replayed, _) = host
            .decision_memory_for_test()
            .expect("the decision memory");
        let key = format!("decision_memory/{POLICY_INSTANCE_ALIAS}/{TASK}");
        assert_eq!(held.get(&key), replayed.get(&key), "start {index}");
        let Some(PolicyValueRecord::Control(record)) = held.get(&key) else {
            panic!("start {index}: the pair's value record: {held:?}");
        };
        let streak = record.failure_streak.as_ref().expect("the pair's streak");
        assert_eq!(
            (streak.disposition, streak.decision_id.as_str()),
            (
                PolicyFailureDisposition::PausedTask,
                settled.decision_id.as_str()
            ),
            "start {index}"
        );
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the restarted host");
    }

    let report = crate::suspension_report(&SuspensionReportRequest {
        config_path: Path::new("actingd.config.json"),
        config_modified_unix_ms: None,
        host: &config(&root),
        catalog: &sources,
    })
    .unwrap_or_else(|error| panic!("actingd suspended: {error}"));
    assert_eq!(report["suspended"], json!([]), "{report:#}");
    let rows = report["lifted"].as_array().expect("the lifted rows");
    let [row] = rows.as_slice() else {
        panic!("one lifted row: {report:#}");
    };
    assert_eq!(row["task_id"], TASK, "{row:#}");
    assert_eq!(row["instance_id"], POLICY_INSTANCE_ALIAS, "{row:#}");
    assert_eq!(row["lifted_by"], "manual", "{row:#}");
    assert_eq!(row["effective"], "next_evaluation", "{row:#}");
    assert_eq!(row["lift_reason"], "person_dealt_with", "{row:#}");
    assert_eq!(
        row["paused"]["decision_id"],
        json!(settled.decision_id),
        "{row:#}"
    );
}

// l3: the rule that pauses at the second same failure. The pause is lifted with `checked`; asked
// again with another word and no dispatch it writes nothing and answers the first lift's word. A
// day later the pair runs and fails the same way: the streak's own rule pauses it again at once
// (three in a row), under a new dispatch, whose pause is recorded and told once more. The old lift
// lifts nothing of it (the next evaluation finds it paused), and a lift naming the old dispatch is
// refused `policy_task_pause_decision_mismatch` with the new one, nothing written; a lift naming
// the new one writes its own record.
#[test]
fn task_lift_l3_the_same_failure_after_a_lift_pauses_again_under_a_new_dispatch() {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let log = Arc::new(DaemonLog::default());
    let case = Case {
        word: PauseCause::RepeatedFailure,
        sources: repeated_rule(),
        runs: vec![(recoverable(), RUN_MS), (recoverable(), RUN_MS)],
        failure_code: capture_failed(),
        reason: TaskPauseLiftReason::Checked,
    };
    let (host, clock, first) = paused_by(&case, &root, registered, &log);
    let lift_at = first.observed_at_unix_ms + 1_000;
    advance_manual_clock_to(&clock, lift_at);
    let mut client = TestClient::connect(&host);
    let answer = lifted(&lift(&mut client, TASK, None, TaskPauseLiftReason::Checked));
    assert!(answer.recorded);
    let again = lifted(&lift(
        &mut client,
        TASK,
        None,
        TaskPauseLiftReason::ScreenPassed,
    ));
    assert_eq!(
        again,
        TaskPauseLift {
            recorded: false,
            ..answer.clone()
        },
        "the second request writes nothing and answers the first lift's word"
    );
    assert_eq!(signals(&host, RELEASED_PREFIX).len(), 1);
    assert_eq!(log.of(RELEASED).len(), 1);

    let (intent, reasons) = assert_dispatched_at(&host, &clock, lift_at + DAY_MS, 500);
    let PolicyDispatchAdmission::Granted { .. } = host
        .admit_policy_dispatch(&intent, &reasons, &policy_context(&host, &intent))
        .expect("the lifted pair's admission")
    else {
        panic!("expected a granted dispatch")
    };
    clock.advance(RUN_MS);
    let second = host
        .record_policy_dispatch_outcome(&intent.decision_id, &recoverable())
        .expect("the same failure again");
    let failure = failure_of(&second);
    assert_eq!(failure.disposition, PolicyFailureDisposition::PausedTask);
    assert_eq!(
        (failure.consecutive_same_error, failure.escalation_streak),
        (3, 3),
        "the streak counts on: the lift changed no value record"
    );
    assert_ne!(second.decision_id, first.decision_id);
    let held = signals(&host, HELD_PREFIX);
    assert_eq!(held.len(), 2, "the new pause is recorded: {held:#?}");
    assert_eq!(log.of(HELD).len(), 2, "and told once more");

    let later = second.observed_at_unix_ms + BETWEEN_RUNS_MS;
    assert_paused_at(&host, &clock, later, 501);
    let (code, current) = refused(&lift(
        &mut client,
        TASK,
        Some(first.decision_id.as_str()),
        TaskPauseLiftReason::Checked,
    ));
    assert_eq!(code, "policy_task_pause_decision_mismatch");
    assert_eq!(current, Some(json!(second.decision_id)));
    assert_eq!(signals(&host, RELEASED_PREFIX).len(), 1, "nothing written");

    let renewed = lifted(&lift(
        &mut client,
        TASK,
        Some(second.decision_id.as_str()),
        TaskPauseLiftReason::RepairedElsewhere,
    ));
    assert!(renewed.recorded);
    assert_eq!(renewed.decision_id, second.decision_id);
    let released = signals(&host, RELEASED_PREFIX);
    assert_eq!(released.len(), 2, "{released:#?}");
    assert_eq!(
        released[1].signal_id,
        released_id(TASK, &second.decision_id)
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// l4: the refusals, each Denied with its own code and nothing written: a pair no pause holds
// (`policy_task_pause_not_held`, before any run), the fact refresh (`policy_task_pause_fact_refresh`)
// and, once a severe failure paused the pair, a dispatch that is not the one that holds it
// (`policy_task_pause_decision_mismatch`, `decision_id` the one that does). No lift record, no line
// of the daemon's log; the pair stays paused.
#[test]
fn task_lift_l4_a_pair_not_held_the_fact_refresh_and_another_dispatch_are_refused() {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let log = Arc::new(DaemonLog::default());
    let (host, _clock) = start(&root, registered, POLICY_NOW_UNIX_MS, &log);
    host.activate_policy_catalog(&budget_policy_sources(1))
        .expect("activate the catalog");
    let mut client = TestClient::connect(&host);
    let (code, decision) = refused(&lift(&mut client, TASK, None, TaskPauseLiftReason::Checked));
    assert_eq!(code, "policy_task_pause_not_held");
    assert_eq!(decision, None);
    let (code, decision) = refused(&lift(
        &mut client,
        actingcommand_policy::FACT_REFRESH_TASK_ID,
        None,
        TaskPauseLiftReason::Checked,
    ));
    assert_eq!(code, "policy_task_pause_fact_refresh");
    assert_eq!(decision, None);
    drop(client);
    host.close().expect("close the first host");

    let case = Case {
        word: PauseCause::SevereFailure,
        sources: budget_policy_sources(1),
        runs: vec![(
            failed(
                capture_failed(),
                Some(identity(capture_failed())),
                PolicyFailureClass::Severe,
            ),
            RUN_MS,
        )],
        failure_code: capture_failed(),
        reason: TaskPauseLiftReason::Checked,
    };
    let second_root = TempDir::new().expect("tempdir");
    let (host, clock, settled) = paused_by(&case, &second_root, registered, &log);
    let mut client = TestClient::connect(&host);
    let (code, decision) = refused(&lift(
        &mut client,
        TASK,
        Some("decision-not-the-pause"),
        case.reason,
    ));
    assert_eq!(code, "policy_task_pause_decision_mismatch");
    assert_eq!(decision, Some(json!(settled.decision_id)));
    assert!(
        signals(&host, RELEASED_PREFIX).is_empty(),
        "nothing written"
    );
    assert!(log.of(RELEASED).is_empty());
    assert_paused_at(&host, &clock, settled.observed_at_unix_ms + 1_000, 600);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// The answer of a `ScheduleExplanation` of every instance on `client`'s connection, without the
// candidate rows, asking for the paused tasks when `with_paused_tasks`.
fn explained(client: &mut TestClient, with_paused_tasks: bool) -> RuntimeScheduleExplanation {
    let request = client.request(RuntimeOperation::ScheduleExplanation {
        instance: None,
        candidates: false,
        with_paused_tasks,
    });
    let receipt = client.send(&request);
    let Some(RuntimeResult::ScheduleExplanation { explanation }) = receipt.result() else {
        panic!("a schedule explanation: {receipt:?}");
    };
    (**explanation).clone()
}

// l5 (since 0.12.198; `runtime-client` 45; contracts/policy-suspension.md, "What a client reads"):
// the pair paused on a screen its package never recorded, the host closed: `actingd suspended` lists
// it. On the root's next start, which evaluated nothing yet, a client bound to `ui` that asks for the
// paused tasks reads the pair as that row has it: its dispatch, its word, its failure's code and the
// settlement's time, one row of one. A request that does not ask gets no such member. Once a person
// lifted the pause, the list is there and empty.
#[test]
fn task_lift_l5_a_client_reads_the_paused_tasks_the_report_lists_before_any_evaluation() {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let log = Arc::new(DaemonLog::default());
    let case = Case {
        word: PauseCause::UnrecordedScreen,
        sources: budget_policy_sources(1),
        runs: vec![(unrecorded(), RUN_MS)],
        failure_code: unrecorded_screen(),
        reason: TaskPauseLiftReason::Checked,
    };
    let (host, _, settled) = paused_by(&case, &root, registered, &log);
    host.close().expect("close the first host");
    let report = crate::suspension_report(&SuspensionReportRequest {
        config_path: Path::new("actingd.config.json"),
        config_modified_unix_ms: None,
        host: &config(&root),
        catalog: &case.sources,
    })
    .unwrap_or_else(|error| panic!("actingd suspended: {error}"));
    let rows = report["suspended"].as_array().expect("the suspended rows");
    let [row] = rows.as_slice() else {
        panic!("one suspended row: {report:#}");
    };

    let later = settled.observed_at_unix_ms + BETWEEN_RUNS_MS;
    let (host, _) = start(&root, registered, later, &log);
    let mut client = ui_client(&host);
    let asked = explained(&mut client, true);
    assert_eq!(asked.evaluated_at_unix_ms, None, "nothing evaluated yet");
    assert!(asked.instances.is_empty(), "{asked:?}");
    assert_eq!(
        asked.paused_tasks,
        Some(SchedulePausedTasks {
            tasks: vec![SchedulePausedTask {
                instance_alias: POLICY_INSTANCE_ALIAS.to_owned(),
                task_id: TASK.to_owned(),
                in_catalog: true,
                decision_id: settled.decision_id.clone(),
                pause_cause: Some(case.word.as_str().to_owned()),
                failure_code: Some(case.failure_code.into()),
                since_unix_ms: Some(settled.observed_at_unix_ms),
            }],
            tasks_total: 1,
        })
    );
    assert_eq!(
        json!([
            row["instance_id"],
            row["task_id"],
            row["paused"]["decision_id"],
            row["pause_cause"],
            row["paused"]["observed_at_unix_ms"],
        ]),
        json!([
            POLICY_INSTANCE_ALIAS,
            TASK,
            settled.decision_id,
            case.word.as_str(),
            settled.observed_at_unix_ms,
        ]),
        "the report's row: {row:#}"
    );
    assert_eq!(explained(&mut client, false).paused_tasks, None);

    assert!(lifted(&lift(&mut client, TASK, None, case.reason)).recorded);
    assert_eq!(
        explained(&mut client, true).paused_tasks,
        Some(SchedulePausedTasks {
            tasks: Vec::new(),
            tasks_total: 0,
        })
    );
    drop(client);
    host.close().expect("close the second host");
}

// l6 (since 0.12.198; `runtime-client` 45; contracts/policy-suspension.md, "What a client reads"):
// four tasks of one application, each paused by one severe failure under generation 1, are each
// `in_catalog`. Generation 2 has no `fixture.a`, keeps `fixture.b`, has `fixture.e` continue
// `fixture.c`, which that pause holds, and gives `fixture.f` to another application: the four pauses
// are still listed, and only the rows of `fixture.b` and `fixture.c` are `in_catalog`.
#[test]
fn task_lift_l6_a_row_says_whether_the_catalog_in_use_still_has_its_task() {
    let ids = [k5::TASK_A, k5::TASK_B, k5::TASK_C, k5::TASK_F];
    let tasks = ids
        .into_iter()
        .zip([130, 120, 110, 100])
        .map(|(id, priority)| {
            let mut task = k5::task(id, k5::unclocked(), 1);
            task.priority = priority;
            task
        })
        .collect::<Vec<_>>();
    let first = k5::generation(1, &tasks, &[]);
    let mut slots = Slots::start_without_no_progress_guard(&first, at(1, 6, 0));
    for (task_id, minute) in ids.into_iter().zip([0, 10, 20, 30]) {
        // Each run on a fresh start, as this gate's other runs.
        slots = slots.restart(at(1, 6, minute + 1));
        k5::run(
            &mut slots,
            at(1, 6, minute + 5),
            task_id,
            Some(PolicyFailureClass::Severe),
        );
    }
    let rows = |slots: &Slots| {
        let mut client = ui_client(&slots.host);
        let paused = explained(&mut client, true)
            .paused_tasks
            .expect("the paused tasks");
        assert_eq!(paused.tasks_total, 4, "{paused:?}");
        paused
            .tasks
            .into_iter()
            .map(|row| {
                assert_eq!(row.instance_alias, POLICY_INSTANCE_ALIAS);
                (row.task_id, row.in_catalog)
            })
            .collect::<Vec<_>>()
    };
    let expected = |held: [bool; 4]| {
        ids.into_iter()
            .map(str::to_owned)
            .zip(held)
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(&slots), expected([true; 4]), "generation 1");

    let second = k5::generation(
        2,
        &[
            k5::task(k5::TASK_B, k5::unclocked(), 1),
            k5::task(k5::TASK_E, k5::unclocked(), 1),
            k5::task(k5::TASK_F, k5::unclocked(), 1),
        ],
        &[
            (k5::TASK_E, "continues_from", json!([k5::TASK_C])),
            (
                k5::TASK_F,
                "scope",
                json!({"kind": "instance", "instance_id": POLICY_INSTANCE_ALIAS_B}),
            ),
        ],
    );
    let slots = k5::switch(slots, at(1, 7, 0), &second);
    assert_eq!(
        rows(&slots),
        expected([false, true, true, false]),
        "generation 2"
    );
    slots.close();
}
