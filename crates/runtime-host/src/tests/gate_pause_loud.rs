// SPDX-License-Identifier: AGPL-3.0-only

// PAUSE-LOUD (the coordinator's ruling PL1 to PL7 and its tests T1 to T6;
// contracts/policy-suspension.md, "Telling a pause"): a pair (task, instance) a settlement holds
// paused waits for a person, so it is told once, as a remedy stop is (contracts/remedies.md 5.5):
// one `goal_missed` planning signal `signal:task_pause:held:<hex>` (`<hex>` the SHA-256 of
// `task \0 alias \0 decision_id`) with the outcome `policy_task_pause_held` (warning: `task_id`,
// `instance_id` the alias, `decision_id`, `pause_cause`, `failure_code`, `artifact_id` when the
// failure names one), checked against the planning-signal projection first, and where that record
// is new, one Warning `runtime.failed` record of the same outcome under the instance's links and
// the same outcome in the daemon's log. A start writes and tells a pause it restores whose record
// is missing (a ledger written before this build) and tells nothing again of one whose record is
// there; a lift tells nothing, and the pair paused again after it is told again.
//
// Most fixtures run the budget fixture's one task `fixture.observe` on `fixture-instance-a`, as
// gate_469_h2 does: a run is a fresh start of the host on the root at its time (the root's first
// start activates and approves the catalog), the pair's dispatch evaluated and admitted, the
// Runtime clock moved on by the run's runtime, then settled with the run's input; the runs are 10
// minutes apart. Every start has a reporter as the daemon's log. T5 runs on gate_336_pkgs3's
// packages, whose main package changed in place lifts the pause; T6's fact refresh runs on
// gate_490_fr1's chain fixture.

use super::gate_386_sr2b1::{admit, failure_of, whole_day_window_end};
use super::*;
use crate::codes::{HostCode, PauseCause};
use crate::failure_identity::{FailureIdentity, IdentityFrame, IdentityPackage};
use crate::host::SETTLE_UNTOLD_FOR_TEST;
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{
    PolicyConditionSettlement, PolicyPlanningSignalKind, RuntimePayload, StartReportTaggedState,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const TASK: &str = "fixture.observe";
const BETWEEN_RUNS_MS: u64 = 600_000;
// A run's runtime, within the budget fixture's 300 s runtime budget.
const RUN_MS: u64 = 75_000;
const HELD_PREFIX: &str = "signal:task_pause:held:";
const HELD: &str = "policy_task_pause_held";
// The prefix of this slice's two codes.
const PAUSE_CODES: &str = "policy_task_pause_";
// The frame a run's failure names.
const ARTIFACT: &str = "artifact-pause-loud";

// ---- The fixture.

// The daemon's log as actingd's reporter writes it: the warnings the host hands it.
#[derive(Default)]
struct DaemonLog {
    warnings: std::sync::Mutex<Vec<Outcome>>,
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
    // The outcomes of this slice's codes handed to the log so far, in order.
    fn told(&self) -> Vec<Outcome> {
        self.warnings
            .lock()
            .expect("daemon log")
            .iter()
            .filter(|outcome| outcome.code().as_str().starts_with(PAUSE_CODES))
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

// A linear step on a screen its package never recorded, during its break-in (class severe), with
// the values the kernel always gives the code and the frame of its run's failure pin.
fn unrecorded() -> PolicyExecutionInput {
    PolicyExecutionInput::Failed {
        outcome: Outcome::new(unrecorded_screen())
            .pack_operation_id("open")
            .page_ids(["neutral/list", "neutral/home"])
            .attempts(1_u32)
            .artifact_id(ARTIFACT),
        failure_identity: Some(identity(unrecorded_screen())),
        class: PolicyFailureClass::Severe,
    }
}

// One run of the pair on a fresh host at `at` (the catalog `first` activated and approved on the
// root's first start), settled `RUN_MS` later as `input`; the host stays open. Returns the host,
// its clock and the run's execution record.
fn run(
    root: &TempDir,
    registered: InstanceId,
    at: u64,
    seed: u64,
    first: Option<&CatalogSources>,
    log: &Arc<DaemonLog>,
    input: &PolicyExecutionInput,
) -> (
    RuntimeHost,
    Arc<ManualRuntimeClock>,
    actingcommand_contract::PolicyExecutionEventData,
) {
    let (host, clock) = start(root, registered, at, log);
    if let Some(sources) = first {
        host.activate_policy_catalog(sources)
            .expect("activate the catalog");
    }
    let (intent, _) = admit(&host, at, seed, first.is_some());
    clock.advance(RUN_MS);
    let settled = host
        .record_policy_dispatch_outcome(&intent.decision_id, input)
        .expect("the settlement");
    assert!(host.fatal_error().expect("runtime health").is_none());
    (host, clock, settled)
}

// A `signal:task_pause:held:` record of the ledger.
#[derive(Debug, Clone, PartialEq)]
struct Held {
    signal_id: String,
    task_id: Option<String>,
    instance_id: String,
    kind: PolicyPlanningSignalKind,
    outcome: Outcome,
    observed_at_unix_ms: u64,
}

// The `signal:task_pause:held:` records in the ledger, in ledger order.
fn held_records(host: &RuntimeHost) -> Vec<Held> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::PolicyPlanningSignalObserved),
        ..EventQuery::default()
    })
    .expect("the planning signals")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload))
            if payload.signal_id().starts_with(HELD_PREFIX) =>
        {
            Some(Held {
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

// The `runtime.failed` records of this slice's codes, in ledger order, each with its severity, the
// instance it links and its outcome.
fn told_records(host: &RuntimeHost) -> Vec<(EventSeverity, Option<InstanceId>, Outcome)> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::RuntimeFailed),
        ..EventQuery::default()
    })
    .expect("the runtime failures")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Runtime(RuntimePayload::Failed(payload))
            if payload.outcome().code().as_str().starts_with(PAUSE_CODES) =>
        {
            Some((
                event.severity(),
                event.links().instance_id().copied(),
                payload.outcome().clone(),
            ))
        }
        _ => None,
    })
    .collect()
}

// The `signal_id` of the pair's pause by the dispatch `decision_id`.
fn signal_id(decision_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(TASK.as_bytes());
    hasher.update([0_u8]);
    hasher.update(POLICY_INSTANCE_ALIAS.as_bytes());
    hasher.update([0_u8]);
    hasher.update(decision_id.as_bytes());
    format!("{HELD_PREFIX}{:x}", hasher.finalize())
}

// The values of the pair's pause by `decision_id`.
fn held_values(
    decision_id: &str,
    cause: PauseCause,
    failure_code: Code,
    artifact_id: Option<&str>,
) -> Value {
    let mut values = json!({
        "task_id": TASK,
        "instance_id": POLICY_INSTANCE_ALIAS,
        "decision_id": decision_id,
        "pause_cause": cause.as_str(),
        "failure_code": failure_code.as_str(),
    });
    if let Some(artifact_id) = artifact_id {
        values["artifact_id"] = json!(artifact_id);
    }
    values
}

// `held` is the pair's pause by `decision_id`, with `values`, observed at `observed_at_unix_ms`.
#[track_caller]
fn assert_held(held: &Held, decision_id: &str, values: &Value, observed_at_unix_ms: u64) {
    assert_eq!(held.signal_id, signal_id(decision_id), "{held:?}");
    assert_eq!(held.task_id.as_deref(), Some(TASK), "{held:?}");
    assert_eq!(held.instance_id, POLICY_INSTANCE_ALIAS, "{held:?}");
    assert_eq!(held.kind, PolicyPlanningSignalKind::GoalMissed, "{held:?}");
    assert_eq!(held.outcome.code().as_str(), HELD, "{held:?}");
    assert_eq!(
        &Value::Object(held.outcome.values().clone()),
        values,
        "{held:?}"
    );
    assert_eq!(held.observed_at_unix_ms, observed_at_unix_ms, "{held:?}");
}

// Each of `told` told once, in order: a Warning `runtime.failed` record under the instance
// `registered`'s links and a line of the daemon's log `log`, each with its code and values;
// nothing else of this slice's codes is in either.
#[track_caller]
fn assert_told(host: &RuntimeHost, log: &DaemonLog, registered: InstanceId, told: &[&Outcome]) {
    let records = told_records(host);
    let lines = log.told();
    assert_eq!(records.len(), told.len(), "the records: {records:?}");
    assert_eq!(lines.len(), told.len(), "the daemon's log: {lines:?}");
    for ((expected, line), (severity, instance, record)) in told.iter().zip(&lines).zip(&records) {
        assert_eq!(line.code().as_str(), expected.code().as_str());
        assert_eq!(line.values(), expected.values(), "{line:?}");
        assert_eq!(record.code().as_str(), expected.code().as_str());
        assert_eq!(record.values(), expected.values(), "{record:?}");
        assert_eq!(*severity, EventSeverity::Warning);
        assert_eq!(*instance, Some(registered));
    }
}

// How this start of the host restored the decision memory, as its start report says (Workflow
// #422 LN-4): `Load` from the value records, or `Seed` (no marker: the history replayed).
fn tagged_start(host: &RuntimeHost) -> Option<StartReportTaggedState> {
    let mut client = TestClient::connect(host);
    let request = client.request(RuntimeOperation::start_report());
    let receipt = client.send(&request);
    let Some(RuntimeResult::StartReport { report }) = receipt.result() else {
        panic!("expected the start report: {receipt:?}");
    };
    report.tagged_state
}

// An evaluation at `at` (the Runtime clock moved there first) finds the pair due and paused: not
// dispatched, its reasons naming `policy_task_paused`.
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
    assert!(
        evaluation
            .decisions
            .iter()
            .filter(|decision| {
                decision.task_id == TASK
                    && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
            })
            .flat_map(|decision| decision.reasons.iter())
            .any(|reason| reason.outcome.is(HostCode::PolicyTaskPaused)),
        "the pause holds the pair: {evaluation:#?}"
    );
}

// ---- The tests.

// T1: a run that met a screen its package never recorded, during its break-in, pauses its pair at
// once (`unrecorded_screen`). Its settlement writes exactly one pause record (the pair's
// `signal_id`, the code and every value, the frame's `artifact_id` among them, observed at the
// settlement), one Warning `runtime.failed` under the instance's links and one line of the
// daemon's log, both with the record's code and values.
#[test]
fn pause_loud_t1_an_unrecorded_screen_pause_is_recorded_and_told_once() {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let log = Arc::new(DaemonLog::default());
    let sources = budget_policy_sources(1);
    let (host, _clock, settled) = run(
        &root,
        registered,
        POLICY_NOW_UNIX_MS,
        100,
        Some(&sources),
        &log,
        &unrecorded(),
    );
    let failure = failure_of(&settled);
    assert_eq!(failure.disposition, PolicyFailureDisposition::PausedTask);

    let held = held_records(&host);
    let [pause] = held.as_slice() else {
        panic!("one pause record: {held:#?}");
    };
    assert_held(
        pause,
        &settled.decision_id,
        &held_values(
            &settled.decision_id,
            PauseCause::UnrecordedScreen,
            unrecorded_screen(),
            Some(ARTIFACT),
        ),
        settled.observed_at_unix_ms,
    );
    assert_told(&host, &log, registered, &[&pause.outcome]);
    host.close().expect("close the host");
}

// T2: the same recoverable failure twice under an `escalation_threshold` of 2 with retries left:
// the first schedules a retry and writes nothing; the second pauses the pair
// (`repeated_failure`), and that pause is recorded and told once, with no `artifact_id`.
#[test]
fn pause_loud_t2_a_repeated_failure_pause_is_told_with_its_cause() {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let log = Arc::new(DaemonLog::default());
    let sources = sources_with(|task| {
        task["on_failure"] = json!({
            "action": "continue",
            "retry_limit": 3,
            "retry_backoff_ms": 30_000,
            "escalation_threshold": 2
        });
    });
    let repeated = failed(
        capture_failed(),
        Some(identity(capture_failed())),
        PolicyFailureClass::Recoverable,
    );
    let (host, _clock, first) = run(
        &root,
        registered,
        POLICY_NOW_UNIX_MS,
        100,
        Some(&sources),
        &log,
        &repeated,
    );
    assert_eq!(
        failure_of(&first).disposition,
        PolicyFailureDisposition::RetryScheduled
    );
    assert!(held_records(&host).is_empty());
    assert_told(&host, &log, registered, &[]);
    host.close().expect("close the first host");

    let (host, _clock, second) = run(
        &root,
        registered,
        POLICY_NOW_UNIX_MS + BETWEEN_RUNS_MS,
        101,
        None,
        &log,
        &repeated,
    );
    let failure = failure_of(&second);
    assert_eq!(failure.disposition, PolicyFailureDisposition::PausedTask);
    assert_eq!(
        (failure.consecutive_same_error, failure.escalation_streak),
        (2, 2)
    );
    let held = held_records(&host);
    let [pause] = held.as_slice() else {
        panic!("one pause record: {held:#?}");
    };
    assert_held(
        pause,
        &second.decision_id,
        &held_values(
            &second.decision_id,
            PauseCause::RepeatedFailure,
            capture_failed(),
            None,
        ),
        second.observed_at_unix_ms,
    );
    assert_told(&host, &log, registered, &[&pause.outcome]);
    host.close().expect("close the second host");
}

// T3: a pause recorded and told at its settlement; the root's next start (it seeds) and the one
// after it (it loads the pair from its value record) restore the pair paused, find its record and
// write and tell nothing again, and an evaluation on the last finds the pair still paused.
#[test]
fn pause_loud_t3_a_restart_tells_a_recorded_pause_no_more() {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let log = Arc::new(DaemonLog::default());
    let sources = budget_policy_sources(1);
    let (host, _clock, settled) = run(
        &root,
        registered,
        POLICY_NOW_UNIX_MS,
        100,
        Some(&sources),
        &log,
        &failed(
            capture_failed(),
            Some(identity(capture_failed())),
            PolicyFailureClass::Severe,
        ),
    );
    assert_eq!(
        failure_of(&settled).disposition,
        PolicyFailureDisposition::PausedTask
    );
    let held = held_records(&host);
    let [pause] = held.as_slice() else {
        panic!("one pause record: {held:#?}");
    };
    assert_held(
        pause,
        &settled.decision_id,
        &held_values(
            &settled.decision_id,
            PauseCause::SevereFailure,
            capture_failed(),
            None,
        ),
        settled.observed_at_unix_ms,
    );
    assert_told(&host, &log, registered, &[&pause.outcome]);
    host.close().expect("close the first host");

    for (index, tagged) in [StartReportTaggedState::Seed, StartReportTaggedState::Load]
        .into_iter()
        .enumerate()
    {
        let at = POLICY_NOW_UNIX_MS + BETWEEN_RUNS_MS * (index as u64 + 1);
        let (host, clock) = start(&root, registered, at, &log);
        assert_eq!(tagged_start(&host), Some(tagged), "start {index}");
        assert_eq!(held_records(&host), held, "start {index}");
        assert_told(&host, &log, registered, &[&pause.outcome]);
        assert_paused_at(&host, &clock, at, 200 + index as u64);
        assert_told(&host, &log, registered, &[&pause.outcome]);
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the restarted host");
    }
}

// T4: a ledger that holds a paused pair whose record is missing, as one written before this build
// (the settlement on a thread that settles as such a build: no record, nothing told). The root's
// next start (it seeds) restores the pair paused, finds no record, and writes and tells the pause
// once from the paused dispatch's execution record (the same values and time a live settlement
// writes, the frame's `artifact_id` among them); the start after it (it loads) writes and tells
// nothing again.
#[test]
fn pause_loud_t4_a_pause_without_its_record_is_told_once_at_the_next_start() {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let log = Arc::new(DaemonLog::default());
    let sources = budget_policy_sources(1);
    SETTLE_UNTOLD_FOR_TEST.with(|untold| untold.set(true));
    let (host, _clock, settled) = run(
        &root,
        registered,
        POLICY_NOW_UNIX_MS,
        100,
        Some(&sources),
        &log,
        &unrecorded(),
    );
    SETTLE_UNTOLD_FOR_TEST.with(|untold| untold.set(false));
    assert_eq!(
        failure_of(&settled).disposition,
        PolicyFailureDisposition::PausedTask
    );
    assert!(held_records(&host).is_empty());
    assert_told(&host, &log, registered, &[]);
    host.close().expect("close the first host");

    let at = POLICY_NOW_UNIX_MS + BETWEEN_RUNS_MS;
    let (host, clock) = start(&root, registered, at, &log);
    assert_eq!(tagged_start(&host), Some(StartReportTaggedState::Seed));
    let held = held_records(&host);
    let [pause] = held.as_slice() else {
        panic!("one pause record written by the start: {held:#?}");
    };
    assert_held(
        pause,
        &settled.decision_id,
        &held_values(
            &settled.decision_id,
            PauseCause::UnrecordedScreen,
            unrecorded_screen(),
            Some(ARTIFACT),
        ),
        settled.observed_at_unix_ms,
    );
    assert_told(&host, &log, registered, &[&pause.outcome]);
    assert_paused_at(&host, &clock, at, 200);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the seeding host");

    let at = at + BETWEEN_RUNS_MS;
    let (host, _clock) = start(&root, registered, at, &log);
    assert_eq!(tagged_start(&host), Some(StartReportTaggedState::Load));
    assert_eq!(held_records(&host), held);
    assert_told(&host, &log, registered, &[&pause.outcome]);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the loading host");
}

// T5 (gate_336_pkgs3's packages): a severe failure pauses the pair and is told once. The main
// package changed in place lifts the pause at the pair's next due evaluation after the lift
// check's interval: the pair is dispatched, and nothing is written or told of the lift. Its new
// run fails severely again and pauses the pair by another dispatch: a second record, told once
// more.
#[test]
fn pause_loud_t5_a_lift_is_not_told_and_a_pause_after_it_is_told_again() {
    use super::gate_336_pkgs3::{
        FIRST_CHECK_UNIX_MS, LIFT_INTERVAL_MS, Packages, identity as package_identity,
        pause as pause_on_packages, suspension_config, write_package,
    };

    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let log = Arc::new(DaemonLog::default());
    let packages = Packages::new(&root);
    let main_hash = write_package(&packages.main, &neutral_contained_task_package(false));
    let layer_hash = packages.write_layer(false);
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        suspension_config(&root, &clock, &packages).with_daemon_reporter(log.clone()),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            registered,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    pause_on_packages(&host, &clock, package_identity(&main_hash, &layer_hash));
    let held = held_records(&host);
    let [first] = held.as_slice() else {
        panic!("one pause record: {held:#?}");
    };
    let first_decision = first
        .outcome
        .value("decision_id")
        .and_then(Value::as_str)
        .expect("the paused dispatch")
        .to_owned();
    let page_confirmation_failed: Code =
        actingcommand_execution_kernel::ExecutionKernelCode::PageConfirmationFailed.code();
    assert_held(
        first,
        &first_decision,
        &held_values(
            &first_decision,
            PauseCause::SevereFailure,
            page_confirmation_failed,
            None,
        ),
        first.observed_at_unix_ms,
    );
    assert_told(&host, &log, registered, &[&first.outcome]);

    // The lift: the package unchanged at the first check, changed in place, and after the
    // interval the pair is dispatched. Nothing is written or told of it.
    assert_paused_at(&host, &clock, FIRST_CHECK_UNIX_MS, 31);
    let changed_hash = write_package(
        &packages.main,
        &neutral_non_home_start_contained_task_package(false),
    );
    let lifted_at = FIRST_CHECK_UNIX_MS + LIFT_INTERVAL_MS + 2_000;
    advance_manual_clock_to(&clock, lifted_at);
    let (_, intent, reasons) =
        evaluated_policy_dispatch_at(&host, PolicyTrigger::FactsChanged, lifted_at, 33);
    assert_eq!(intent.task_id, TASK);
    assert_eq!(held_records(&host), held, "a lift writes nothing");
    assert_told(&host, &log, registered, &[&first.outcome]);

    // Its new run fails severely again: another dispatch, another record, told once more.
    let PolicyDispatchAdmission::Granted { .. } = host
        .admit_policy_dispatch(&intent, &reasons, &policy_context(&host, &intent))
        .expect("the lifted pair is admitted")
    else {
        panic!("expected a granted dispatch")
    };
    clock.advance(100);
    let settled = host
        .record_policy_dispatch_outcome(
            &intent.decision_id,
            &PolicyExecutionInput::Failed {
                outcome: Outcome::new(page_confirmation_failed),
                failure_identity: Some(package_identity(&changed_hash, &layer_hash)),
                class: PolicyFailureClass::Severe,
            },
        )
        .expect("the second failure is recorded");
    assert_eq!(
        failure_of(&settled).disposition,
        PolicyFailureDisposition::PausedTask
    );
    assert_ne!(intent.decision_id, first_decision);
    let again = held_records(&host);
    let [kept, second] = again.as_slice() else {
        panic!("two pause records: {again:#?}");
    };
    assert_eq!(kept, first);
    assert_held(
        second,
        &intent.decision_id,
        &held_values(
            &intent.decision_id,
            PauseCause::SevereFailure,
            page_confirmation_failed,
            None,
        ),
        settled.observed_at_unix_ms,
    );
    assert_told(&host, &log, registered, &[&first.outcome, &second.outcome]);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// T6: settlements that hold no pair write and tell nothing: a recoverable failure with retries
// left (a retry is scheduled), a failure a condition ended, a stopped run and the first
// interrupted settlement in a row (its record says `paused_task`, which the restart lifts). The
// root's next start, which restores the last as a paused streak, tells nothing of it either.
#[test]
fn pause_loud_t6_a_settlement_that_holds_no_pair_writes_nothing() {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let log = Arc::new(DaemonLog::default());
    let sources = budget_policy_sources(1);
    let recoverable = failed(
        capture_failed(),
        Some(identity(capture_failed())),
        PolicyFailureClass::Recoverable,
    );
    let mut at = POLICY_NOW_UNIX_MS;

    // A recoverable failure with retries left.
    let (host, _clock, settled) = run(
        &root,
        registered,
        at,
        100,
        Some(&sources),
        &log,
        &recoverable,
    );
    assert_eq!(
        failure_of(&settled).disposition,
        PolicyFailureDisposition::RetryScheduled
    );
    host.close().expect("close the host");

    // A failure a condition ended.
    at += BETWEEN_RUNS_MS;
    let (host, clock) = start(&root, registered, at, &log);
    host.settle_next_policy_run_by_condition_for_test(PolicyConditionSettlement {
        refunded: true,
        count: 1,
        expires_at_unix_ms: whole_day_window_end(at),
    })
    .expect("arm the condition");
    let (intent, _) = admit(&host, at, 101, false);
    clock.advance(RUN_MS);
    let settled = host
        .record_policy_dispatch_outcome(&intent.decision_id, &recoverable)
        .expect("the settlement");
    assert!(failure_of(&settled).condition.is_some(), "{settled:?}");
    host.close().expect("close the host");

    // A stopped run.
    at += BETWEEN_RUNS_MS;
    let (host, _clock, settled) = run(
        &root,
        registered,
        at,
        102,
        None,
        &log,
        &PolicyExecutionInput::Stopped {
            outcome: Outcome::new(RuntimeErrorCode::ContainedTaskCancelled),
        },
    );
    assert!(
        matches!(settled.outcome, PolicyExecutionOutcome::Stopped { .. }),
        "{settled:?}"
    );
    host.close().expect("close the host");

    // The first interrupted settlement in a row.
    at += BETWEEN_RUNS_MS;
    let interrupted = actingcommand_contract::codes::SharedCode::PolicySettlementInterrupted.code();
    let (host, _clock, settled) = run(
        &root,
        registered,
        at,
        103,
        None,
        &log,
        &failed(interrupted, None, PolicyFailureClass::Severe),
    );
    let failure = failure_of(&settled);
    assert_eq!(failure.disposition, PolicyFailureDisposition::PausedTask);
    assert_eq!(failure.consecutive_same_error, 1);
    assert!(held_records(&host).is_empty());
    assert_told(&host, &log, registered, &[]);
    host.close().expect("close the host");

    // The next start restores that streak and tells nothing of it.
    at += BETWEEN_RUNS_MS;
    let (host, _clock) = start(&root, registered, at, &log);
    assert!(held_records(&host).is_empty());
    assert_told(&host, &log, registered, &[]);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
}

// T6 (gate_490_fr1's chain fixture): a severe failure of the fact refresh's reading records
// `paused_task`, which holds no pair of the fact refresh: its settlement writes and tells nothing,
// and the root's next start, which restores that streak, tells nothing either.
#[test]
fn pause_loud_t6_a_fact_refresh_pause_writes_nothing() {
    use super::gate_384_d2s4::chain_sources;
    use super::gate_490_fr1::{fail_severely, start as start_reading};

    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let (host, clock) = start_reading(&root, registered, POLICY_NOW_UNIX_MS);
    host.activate_policy_catalog(&chain_sources())
        .expect("activate the chain catalog");
    let settled_at = fail_severely(&host, &clock, POLICY_NOW_UNIX_MS);
    assert!(held_records(&host).is_empty());
    assert!(told_records(&host).is_empty());
    host.close().expect("close the first host");

    let (host, _clock) = start_reading(&root, registered, settled_at + BETWEEN_RUNS_MS);
    assert!(held_records(&host).is_empty());
    assert!(told_records(&host).is_empty());
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the restarted host");
}
