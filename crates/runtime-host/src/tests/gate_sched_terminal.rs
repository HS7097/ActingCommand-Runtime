// SPDX-License-Identifier: AGPL-3.0-only

// A scheduled run whose failure carries no task failure evidence commits its terminal (0.12.147;
// the coordinator's ruling of 12-09; contracts/policy-suspension.md, "A failure without task
// evidence"). Through the host, on the ladder fixture's instance as a bound handset with its startup
// package taken off (so no switch runs before the run) and a fake device:
// - 1: the handset's start gate cannot read its screen (`device_state_unreadable`, of the ladder
//   class `environment_fault`; until 0.12.185 the row's failure was the foreground gate's refusal of
//   the run's first tap, which no input has any more). The run's one
//   `task.failed` carries the gate's code; its lease is released once, by the run's end, and handed
//   to no ladder; its settlement records the gate's code with the class `recoverable`, as a run
//   without a terminal was settled: a failure identity whose base is the gate's code, the effective
//   class `recoverable`, and the first retry one backoff later, as the fixture's `on_failure`
//   gives it; and with a task-stage trigger item that names the code, no ladder starts and none is
//   suppressed (a ladder hold is noted only beside one of the two): the terminal is no ladder
//   trigger.
// - 3: a bound handset's start gate finds a keyguard that waits for a person (`device_locked`, of
//   the ladder class `planned_stop`). The run's one `task.failed` carries it at warning, a row of the
//   run's page in the Errors view; the run has no recovery group, so the view counts no failure of
//   it; its settlement records the code with the class `recoverable`; the routine summary counts it
//   as an interruption, not a failure.
// - 5: the terminal is no second failure toward a burst. With `stability_burst` at two failures
//   within ten minutes, on a manual Runtime clock: one run ended as row 1's registers no burst and
//   starts no ladder, its terminal written; a second one a minute later (past the fixture rule's
//   retry backoff) registers it, one ladder at the stage `stability_warnings` whose burst runs from
//   the first run's failure to the second's, with the gate's code.
// - 6 (0.12.196): on an iOS handset the interface's orientation cannot be read before a step's tap
//   (`input_ios_failed`, `ios_front_unread`). The step has started and has no end: its tap is refused
//   before its intent (one `command.rejected`, effect `not_performed`), nothing is sent and nothing is
//   tried again. The run ends there and settles as row 1's: one `task.failed` of the refusal's own
//   outcome, the class `recoverable`, the fixture rule's first retry, no ladder although a task-stage
//   item names the code. The handset is not fenced; the run is one failure of the class
//   `environment_fault` toward a burst, though the refusal and the terminal both carry the code. (Until
//   0.12.196 the refusal's code was `application_foreground_unknown`, which is always severe: such a run
//   had no terminal.)
// The other two rows are `instance_workers`' (2: a run whose lease lapsed first still has no
// terminal and the Runtime goes on; 4: a restart settles such a terminal as a failure and starts no
// ladder). Every alias, id, serial and package is neutral; nothing sleeps but bounded waits for the
// start to let go of the instance and for the sweep to admit a burst.

use super::gate_369_s6c::instance_status;
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_479_f3a::bound_ios;
use super::instance_workers::{
    admit_ladder_run, all_events, ladder_setup, phases, wait_until, wait_until_or,
};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::{
    LeasePayload, LedgerView, PolicyFailureRecord, RecoveryTriggerMatch, RecoveryTriggerStage,
    RoutineSummaryGranularity, RuntimeConfigManifest, RuntimeLifecyclePhase,
};
use actingcommand_device::codes::DeviceStateCode;
use actingcommand_device::{IosFrameOrientation, IosFrontProblem, IosFrontUnknown};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use actingcommand_scheduler::ClaimKind;
use serde_json::json;

/// The end of a run whose handset's start gate cannot read the screen.
pub(super) const UNREADABLE: &str = "device_state_unreadable";
/// The task-stage trigger item that names the gate's code.
const GATE_RULE: &str = "gate_code_at_task";
/// The handset's made-up serial, distinct from the other test modules'.
const SERIAL: &str = "TESTSERIAL0612";
/// The device-state sampler's interval and its facts' TTL: an hour, so the sampler stays quiet.
const QUIET_MS: u64 = 3_600_000;
/// Row 5's direction-one item, two failures of one instance within ten minutes.
const BURST_RULE: &str = "stability_burst";
const BURST_COUNT: u32 = 2;
const BURST_WINDOW_MS: u64 = 600_000;
/// Row 5: how far the Runtime clock moves on between the two runs: past the fixture rule's retry
/// backoff (30 s), well inside the burst's window.
const BETWEEN_RUNS_MS: u64 = 60_000;
/// How far a manual Runtime clock moves on once the start let go of the instance.
pub(super) const START_SETTLE_MS: u64 = 1_000;

/// One failed scheduled run: its host (still open), the code it ended with, its run and its
/// lease, and the root the host runs on (dropped after the host).
struct Failed {
    host: RuntimeHost,
    code: String,
    run_id: RunId,
    run_lease: LeaseId,
    _root: TempDir,
}

/// Admits the ladder fixture's scheduled run on `host` once nothing holds or waits for its
/// instance, then sets the device as `before_run` says, runs the run and returns its failure; the
/// failure is not fatal.
fn fail_scheduled_run(
    host: RuntimeHost,
    request: &ContainedTaskRequest,
    root: TempDir,
    before_run: impl FnOnce(),
) -> Failed {
    wait_until("the start to let go of the instance", || {
        let (holder, queued) = host
            .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
            .expect("instance claims");
        holder.is_none() && queued.is_empty()
    });
    let context = admit_ladder_run(&host, request);
    before_run();
    let error = host
        .run_scheduled_contained_task(&context, request)
        .expect_err("the scheduled run fails");
    assert!(!error.is_fatal(), "{}", error.code());
    Failed {
        host,
        code: error.code().to_owned(),
        run_id: context.run_id(),
        run_lease: context.lease_token().lease_id(),
        _root: root,
    }
}

/// The fake device's state of the ladder fixture's instance as a bound handset: its opens pass the
/// start's self-check.
pub(super) fn handset_state() -> Arc<FakeState> {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    state.observed_open.store(true, Ordering::Release);
    state
}

/// The provider of the ladder fixture's instance `registered` as a handset bound to `SERIAL`, its
/// device `state` and its device state `handset`'s.
pub(super) fn handset_provider(
    registered: InstanceId,
    state: &Arc<FakeState>,
    handset: &Arc<FakeHandset>,
) -> FakeProvider {
    FakeProvider::one(POLICY_INSTANCE_ALIAS, registered, Arc::clone(state))
        .with_resolved_for(
            POLICY_INSTANCE_ALIAS,
            resolved_handset(
                POLICY_INSTANCE_ALIAS,
                registered,
                bound(POLICY_INSTANCE_ALIAS, SERIAL),
            ),
        )
        .with_handset(POLICY_INSTANCE_ALIAS, Arc::clone(handset))
}

/// From now on the handset answers a wakefulness the device layer does not know, so a run's start
/// gate cannot read its screen and ends the run ([`UNREADABLE`]) before its first step.
pub(super) fn make_the_screen_unreadable(handset: &FakeHandset) {
    handset.script(|device| device.screen = "Unreadable");
}

/// Row 1's run: the handset's screen cannot be read once the run is admitted, so its start gate ends
/// the run. The configuration names the gate's code in a task-stage trigger item.
fn ended_by_an_unreadable_screen() -> Failed {
    let root = TempDir::new().expect("tempdir");
    let (host_config, request) = ladder_setup(root.path());
    let state = handset_state();
    let handset = Arc::new(FakeHandset::default());
    let host = RuntimeHost::start(
        host_config
            .with_startup_packages(BTreeMap::new())
            .with_config_manifest(quiet_device_state_manifest(Some(json!({"triggers": [
                {"id": GATE_RULE, "stages": ["task"], "codes": [UNREADABLE]}
            ]})))),
        Arc::new(handset_provider(instance_id(), &state, &handset)),
    )
    .expect("runtime host with a handset");
    let run = fail_scheduled_run(host, &request, root, || {
        make_the_screen_unreadable(&handset);
    });
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        0,
        "no input reached the device"
    );
    run
}

/// A configuration manifest whose `device_state` section samples once an hour and whose
/// `recovery_ladder` section is `ladder` when one is given, every other key the shipped default, as
/// actingd assembles it.
pub(super) fn quiet_device_state_manifest(
    ladder: Option<serde_json::Value>,
) -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut file =
        json!({"device_state": {"sample_interval_ms": QUIET_MS, "fact_ttl_ms": QUIET_MS}});
    if let Some(section) = ladder {
        file["recovery_ladder"] = section;
    }
    let mut parameters = render_parameters(&mechanism_rows(), &[], &defaults, &file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// Row 3's run: the instance is a handset bound to `SERIAL` whose keyguard, once the run is
/// admitted, waits for a person, so its start gate ends the run before its first step.
fn held_by_the_handset_start_gate() -> Failed {
    let root = TempDir::new().expect("tempdir");
    let (host_config, request) = ladder_setup(root.path());
    let state = handset_state();
    let handset = Arc::new(FakeHandset::default());
    let host = RuntimeHost::start(
        host_config
            .with_startup_packages(BTreeMap::new())
            .with_config_manifest(quiet_device_state_manifest(None)),
        Arc::new(handset_provider(instance_id(), &state, &handset)),
    )
    .expect("runtime host with a handset");
    let run = fail_scheduled_run(host, &request, root, || {
        handset.script(|device| {
            device.keyguard_showing = true;
            device.keyguard_secure = true;
        });
    });
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        0,
        "no input reached the device"
    );
    run
}

/// The run's one task terminal, its `task.failed`.
fn terminal_of(events: &[PersistedEvent], run_id: RunId) -> &PersistedEvent {
    let terminals = events
        .iter()
        .filter(|event| {
            matches!(
                event.event_type(),
                EventType::TaskCompleted | EventType::TaskFailed | EventType::TaskCancelled
            ) && event.links().run_id() == Some(&run_id)
        })
        .collect::<Vec<_>>();
    let [terminal] = terminals.as_slice() else {
        panic!("one terminal of the run: {terminals:?}");
    };
    assert_eq!(terminal.event_type(), EventType::TaskFailed);
    terminal
}

/// The code of the outcome `event` carries.
fn code_of(event: &PersistedEvent) -> Option<&str> {
    event
        .payload()
        .outcome()
        .map(|outcome| outcome.code().as_str())
}

/// The run's lease ends: its run-linked `lease.released` records.
fn run_releases(events: &[PersistedEvent], run_id: RunId) -> usize {
    events
        .iter()
        .filter(|event| {
            event.event_type() == EventType::LeaseReleased
                && event.links().run_id() == Some(&run_id)
        })
        .count()
}

/// Whether the run's lease end handed its key to a ladder: a transfer from the run's lease.
fn handed_to_a_ladder(events: &[PersistedEvent], run_lease: LeaseId) -> bool {
    events.iter().any(|event| {
        matches!(
            event.payload(),
            EventPayload::Lease(LeasePayload::Transferred(transfer))
                if transfer.from_lease_id() == run_lease
        )
    })
}

/// Every ladder that started, was suppressed or ended.
fn ladder_records(events: &[PersistedEvent]) -> Vec<RuntimeLifecyclePhase> {
    phases(events)
        .into_iter()
        .map(|(_, phase)| phase)
        .filter(|phase| {
            matches!(
                phase,
                RuntimeLifecyclePhase::RecoveryLadderStarted { .. }
                    | RuntimeLifecyclePhase::RecoveryLadderSuppressed { .. }
                    | RuntimeLifecyclePhase::RecoveryLadderFinished { .. }
            )
        })
        .collect()
}

/// The run's one settlement, a failure: when it was observed and what it records.
pub(super) fn settlement_of(
    events: &[PersistedEvent],
    run_id: RunId,
) -> (u64, PolicyFailureRecord) {
    let settled = events
        .iter()
        .filter(|event| event.links().run_id() == Some(&run_id))
        .filter_map(|event| match event.payload() {
            EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) => {
                Some((payload.observed_at_unix_ms(), payload.policy_result()))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let [(observed_at_unix_ms, PolicyExecutionOutcome::Failed { failure })] = settled.as_slice()
    else {
        panic!("one failed settlement of the run: {settled:?}");
    };
    (*observed_at_unix_ms, failure.clone())
}

/// The code and the original class of the run's one settlement, a failure.
fn settled_failure(events: &[PersistedEvent], run_id: RunId) -> (String, PolicyFailureClass) {
    let (_, failure) = settlement_of(events, run_id);
    (
        failure.outcome.code().as_str().to_owned(),
        failure.original_class,
    )
}

/// What the fixture catalog's failure rule (`policy_sources`' `on_failure`) gives the first
/// recoverable failure of its task settled at `observed_at_unix_ms`: its first retry, one backoff
/// later (`retry_backoff_ms` times 1), while its `retry_limit` allows one. The disposition, the
/// retry attempt and the retry time.
pub(super) fn first_retry_by_the_rule(
    observed_at_unix_ms: u64,
) -> (PolicyFailureDisposition, u16, Option<u64>) {
    let tasks: serde_json::Value =
        serde_json::from_slice(&policy_sources(1).tasks.bytes).expect("fixture tasks");
    let on_failure = &tasks["tasks"][0]["on_failure"];
    assert!(
        on_failure["retry_limit"]
            .as_u64()
            .expect("the rule's retry limit")
            >= 1,
        "{on_failure}"
    );
    let backoff_ms = on_failure["retry_backoff_ms"]
        .as_u64()
        .expect("the rule's retry backoff");
    (
        PolicyFailureDisposition::RetryScheduled,
        1,
        Some(observed_at_unix_ms + backoff_ms),
    )
}

/// The base segment of the failure identity `failure` records.
fn identity_base(failure: &PolicyFailureRecord) -> Option<String> {
    failure
        .failure_identity
        .as_deref()
        .and_then(crate::failure_identity::FailureIdentity::parse)
        .map(|identity| identity.base)
}

/// The day's routine summary of the instance: its successes, failures and interruptions, summed
/// over its buckets and tasks.
fn routine_totals(client: &mut TestClient) -> (u32, usize, u32) {
    let request = client.request(RuntimeOperation::RoutineSummary {
        instance: Some(POLICY_INSTANCE_ALIAS.to_owned()),
        granularity: RoutineSummaryGranularity::Day,
        since_revision: None,
    });
    let receipt = client.send(&request);
    let Some(RuntimeResult::RoutineSummary { summary }) = receipt.result() else {
        panic!("a routine summary: {receipt:?}");
    };
    let tasks = summary
        .instances
        .iter()
        .flat_map(|instance| instance.buckets.iter())
        .flat_map(|bucket| bucket.tasks.iter())
        .collect::<Vec<_>>();
    (
        tasks.iter().map(|task| task.successes).sum(),
        tasks.iter().map(|task| task.failures.len()).sum(),
        tasks.iter().map(|task| task.interruptions).sum(),
    )
}

// Row 1: a scheduled run whose handset's start gate could not read the screen commits its terminal
// with the gate's code, its lease ends as a failed run's, it settles as before (the gate's code, the
// class `recoverable`, a failure identity of the gate's code, the fixture rule's first retry), and
// its terminal starts no ladder although a task-stage item names the code.
#[test]
fn sched_terminal_1_an_unreadable_start_gate_commits_its_terminal_and_starts_no_ladder() {
    let run = ended_by_an_unreadable_screen();
    assert_eq!(run.code, UNREADABLE);
    let events = all_events(&run.host);
    let terminal = terminal_of(&events, run.run_id);
    assert_eq!(code_of(terminal), Some(UNREADABLE));
    assert_eq!(run_releases(&events, run.run_id), 1, "one release");
    assert!(
        !handed_to_a_ladder(&events, run.run_lease),
        "the run's lease end hands its key to no ladder"
    );
    let (holder, queued) = run
        .host
        .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
        .expect("instance claims");
    assert_ne!(holder, Some(ClaimKind::Ladder));
    assert!(!queued.contains(&ClaimKind::Ladder), "{queued:?}");
    assert_eq!(
        settled_failure(&events, run.run_id),
        (UNREADABLE.to_owned(), PolicyFailureClass::Recoverable),
        "the code and the class a run without a terminal was settled with"
    );
    let (observed_at_unix_ms, failure) = settlement_of(&events, run.run_id);
    assert_eq!(
        identity_base(&failure).as_deref(),
        Some(UNREADABLE),
        "the failure identity's base: {:?}",
        failure.failure_identity
    );
    assert_eq!(failure.effective_class, PolicyFailureClass::Recoverable);
    let (disposition, retry_attempt, retry_at_unix_ms) =
        first_retry_by_the_rule(observed_at_unix_ms);
    assert_eq!(failure.disposition, disposition);
    assert_eq!(failure.retry_attempt, retry_attempt);
    assert_eq!(failure.retry_at_unix_ms, retry_at_unix_ms);
    let ladders = ladder_records(&events);
    assert!(ladders.is_empty(), "no ladder: {ladders:?}");
    assert!(run.host.fatal_error().expect("runtime health").is_none());
    run.host.close().expect("close host");
}

// Row 3: a scheduled run a handset's start gate held (`device_locked`, `planned_stop`) commits its
// terminal at warning, the Errors view lists it and groups no failure of the run, it settles as
// before, and the routine summary counts it as an interruption, no failure.
#[test]
fn sched_terminal_3_a_handset_start_gate_hold_commits_its_terminal_and_is_no_failure_of_its_run() {
    let locked = DeviceStateCode::DeviceLocked.as_str();
    let run = held_by_the_handset_start_gate();
    assert_eq!(run.code, locked);
    let events = all_events(&run.host);
    let terminal = terminal_of(&events, run.run_id);
    assert_eq!(code_of(terminal), Some(locked));
    assert_eq!(terminal.severity(), EventSeverity::Warning);
    assert_eq!(run_releases(&events, run.run_id), 1, "one release");
    assert_eq!(
        settled_failure(&events, run.run_id),
        (locked.to_owned(), PolicyFailureClass::Recoverable),
        "the code and the class a run without a terminal was settled with"
    );
    let ladders = ladder_records(&events);
    assert!(ladders.is_empty(), "no ladder: {ladders:?}");

    let mut client = TestClient::connect(&run.host);
    let query = client.request(RuntimeOperation::QueryEvents {
        query: EventQuery {
            run_id: Some(run.run_id),
            ..EventQuery::default()
        },
        profile: ProjectionProfile::Ui,
        page: RuntimeEventQueryPageRequest::default(),
    });
    let receipt = client.send(&query);
    let Some(RuntimeResult::EventPage { page }) = receipt.result() else {
        panic!("the run's page: {receipt:?}");
    };
    assert!(
        page.run_recovery().is_empty(),
        "no failure of the run: {:?}",
        page.run_recovery()
    );
    let row = page
        .events()
        .iter()
        .find(|row| row.event_id == *terminal.event_id())
        .expect("the terminal is a row of the run's page");
    assert!(row.views.contains(&LedgerView::Errors), "{:?}", row.views);
    // The routine summary counts the run, by its terminal's code of the class `planned_stop`, as
    // an interruption, not a failure.
    assert_eq!(
        routine_totals(&mut client),
        (0, 0, 1),
        "(successes, failures, interruptions)"
    );
    assert!(run.host.fatal_error().expect("runtime health").is_none());
    drop(client);
    run.host.close().expect("close host");
}

/// Row 5's catalog: the fixture catalog's task due at every evaluation (a local interval clock of
/// 1 ms) and every activity profile's interval 1 ms, so a second dispatch follows the first one's
/// retry backoff; its failure rule (`on_failure`) is the fixture's.
fn every_evaluation_sources() -> CatalogSources {
    let mut sources = policy_sources(1);
    let mut tasks: serde_json::Value =
        serde_json::from_slice(&sources.tasks.bytes).expect("fixture tasks");
    tasks["tasks"][0]["trigger"] = json!({
        "kind": "clock",
        "schedule": {"kind": "interval", "clock_source": {"kind": "local"},
                     "every_ms": 1, "anchor_ms": 0}
    });
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("task bytes");
    let mut activity: serde_json::Value =
        serde_json::from_slice(&sources.activity.bytes).expect("fixture activity");
    for profile in activity["profiles"]
        .as_array_mut()
        .expect("the activity profiles")
    {
        profile["minimum_interval_ms"] = json!(1);
        profile["maximum_interval_ms"] = json!(1);
    }
    sources.activity.bytes = serde_json::to_vec_pretty(&activity).expect("activity bytes");
    sources
}

/// Row 5: evaluates the catalog at the Runtime clock's reading, admits the dispatch once nothing
/// holds or waits for the instance, and runs it; its handset's start gate cannot read the screen and
/// ends it. The run and the reading it was evaluated and admitted at.
fn ended_run_now(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    request: &ContainedTaskRequest,
    seed: u64,
) -> (RunId, u64) {
    wait_until("nothing to hold or wait for the instance", || {
        let (holder, queued) = host
            .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
            .expect("instance claims");
        holder.is_none() && queued.is_empty()
    });
    let at = clock.sample().expect("the Runtime clock").unix_ms;
    let sample_capacity = host.capacity_sampler_for_test().expect("capacity owner");
    sample_capacity().expect("a capacity sample");
    let (_, intent, reasons) =
        evaluated_policy_dispatch_at(host, PolicyTrigger::FactsChanged, at, seed);
    record_policy_approval(host, &intent);
    sample_capacity().expect("a capacity sample");
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &reasons, &policy_context(host, &intent), request)
        .expect("policy admission")
    else {
        panic!("a granted dispatch at {at}");
    };
    let error = host
        .run_scheduled_contained_task(&context, request)
        .expect_err("the scheduled run fails");
    assert!(!error.is_fatal(), "{}", error.code());
    assert_eq!(error.code(), UNREADABLE);
    (context.run_id(), at)
}

// Row 5: the terminal is no second failure toward a burst. `stability_burst` counts two failures
// of the instance within ten minutes. The first run its start gate ended writes its terminal and its
// settlement, one failure: no burst, no ladder. The second, a minute later, registers the
// burst: one ladder, started at the stage `stability_warnings` by the item, with the gate's code,
// its burst from the first run's failure to the second's.
#[test]
fn sched_terminal_5_a_run_its_start_gate_ended_counts_once_toward_a_burst() {
    let root = TempDir::new().expect("tempdir");
    let (host_config, request) = ladder_setup(root.path());
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host_config = host_config
        .with_startup_packages(BTreeMap::new())
        .with_runtime_clock(clock.clone())
        .with_config_manifest(quiet_device_state_manifest(Some(json!({"triggers": [{
            "id": BURST_RULE,
            "stages": ["stability_warnings"],
            "classes": ["stability_warning", "environment_fault"],
            "count": BURST_COUNT,
            "window_ms": BURST_WINDOW_MS
        }]}))));
    let state = handset_state();
    let handset = Arc::new(FakeHandset::default());
    let host = RuntimeHost::start(
        host_config,
        Arc::new(handset_provider(instance_id(), &state, &handset)),
    )
    .expect("runtime host with a handset");
    host.activate_policy_catalog(&every_evaluation_sources())
        .expect("activate the catalog");
    // The screen unreadable only once the start let go of the instance, so nothing but the two runs
    // meets it (the sampler's first sample is an hour away). The start's records of the instance's
    // availability may lie a few milliseconds ahead of a clock that did not move; it moves past them
    // first.
    wait_until("the start to let go of the instance", || {
        let (holder, queued) = host
            .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
            .expect("instance claims");
        holder.is_none() && queued.is_empty()
    });
    make_the_screen_unreadable(&handset);
    clock.advance(START_SETTLE_MS);

    let (first, first_at) = ended_run_now(&host, &clock, &request, 7);
    let events = all_events(&host);
    assert_eq!(code_of(terminal_of(&events, first)), Some(UNREADABLE));
    let ladders = ladder_records(&events);
    assert!(ladders.is_empty(), "one run starts no ladder: {ladders:?}");
    let (holder, queued) = host
        .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
        .expect("instance claims");
    assert_ne!(holder, Some(ClaimKind::Ladder));
    assert!(!queued.contains(&ClaimKind::Ladder), "{queued:?}");

    clock.advance(BETWEEN_RUNS_MS);
    let (second, second_at) = ended_run_now(&host, &clock, &request, 8);
    wait_until_or(
        "the burst's ladder",
        || !ladder_records(&all_events(&host)).is_empty(),
        || format!("ladders: {:?}", ladder_records(&all_events(&host))),
    );
    let events = all_events(&host);
    assert_eq!(code_of(terminal_of(&events, second)), Some(UNREADABLE));
    let ladders = ladder_records(&events)
        .into_iter()
        .filter(|phase| !matches!(phase, RuntimeLifecyclePhase::RecoveryLadderFinished { .. }))
        .collect::<Vec<_>>();
    let [RuntimeLifecyclePhase::RecoveryLadderStarted { trigger, .. }] = ladders.as_slice() else {
        panic!("one ladder, started: {ladders:?}");
    };
    assert_eq!(trigger.stage, RecoveryTriggerStage::StabilityWarnings);
    assert_eq!(trigger.rule.as_deref(), Some(BURST_RULE));
    assert_eq!(trigger.failure_code.as_str(), UNREADABLE);
    let Some(RecoveryTriggerMatch::WarningBurst {
        count,
        window_ms,
        first_unix_ms,
        last_unix_ms,
    }) = trigger.matched
    else {
        panic!("a warning burst: {trigger:?}");
    };
    assert_eq!((count, window_ms), (BURST_COUNT, BURST_WINDOW_MS));
    assert!(
        (first_at..second_at).contains(&first_unix_ms),
        "the burst's first failure is the first run's: {first_unix_ms} in [{first_at}, {second_at})"
    );
    assert!(
        last_unix_ms >= second_at,
        "the burst's last failure is the second run's: {last_unix_ms} >= {second_at}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Row 6's run: the instance is an iOS handset, its application in front, so the switch before the run
/// starts nothing; the orientation of its interface is not read before the run's first tap, which is
/// refused so. The configuration names the refusal's code in a task-stage trigger item, beside the
/// shipped burst (three failures within ten minutes).
fn refused_before_a_steps_tap() -> (Failed, Arc<FakeState>) {
    let root = TempDir::new().expect("tempdir");
    let (host_config, request) = ladder_setup(root.path());
    let state = handset_state();
    *state.ios_orientation.lock().expect("iOS orientation") = Some(IosFrameOrientation::Unread(
        IosFrontUnknown::of(IosFrontProblem::IosOrientationUnread),
    ));
    let registered = instance_id();
    let triggers = json!([
        {"id": GATE_RULE, "stages": ["task"], "codes": [HostCode::InputIosFailed.as_str()]},
        {
            "id": BURST_RULE,
            "stages": ["stability_warnings"],
            "classes": ["stability_warning", "environment_fault"],
            "count": 3,
            "window_ms": BURST_WINDOW_MS
        }
    ]);
    let host = RuntimeHost::start(
        host_config
            .with_startup_packages(BTreeMap::new())
            .with_config_manifest(quiet_device_state_manifest(Some(
                json!({"triggers": triggers}),
            ))),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, registered, Arc::clone(&state))
                .with_resolved_for(
                    POLICY_INSTANCE_ALIAS,
                    resolved_handset(POLICY_INSTANCE_ALIAS, registered, bound_ios()),
                ),
        ),
    )
    .expect("runtime host with an iOS handset");
    let run = fail_scheduled_run(host, &request, root, || {});
    (run, state)
}

// Row 6: what a scheduled run is settled as whose step's tap is refused because the orientation of an
// iOS handset's interface could not be read before it: the step, the run, and what counts it.
#[test]
fn sched_terminal_6_a_steps_tap_refused_for_an_unread_orientation_is_one_recoverable_failure() {
    let refused = HostCode::InputIosFailed.as_str();
    let (run, state) = refused_before_a_steps_tap();
    assert_eq!(run.code, refused);

    // The step: started, its tap refused once before its intent, no end of its own.
    assert_eq!(
        state.ios_orientation_reads.load(Ordering::Acquire),
        1,
        "one read, not made again"
    );
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "nothing sent");
    let events = all_events(&run.host);
    let of_the_run = events
        .iter()
        .filter(|event| event.links().run_id() == Some(&run.run_id))
        .collect::<Vec<_>>();
    let step = of_the_run
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::StepStarted { .. } => Some("started"),
                TaskSemanticFact::EffectCompleted { .. } => Some("effect completed"),
                TaskSemanticFact::StepFinished { .. } => Some("finished"),
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(step, ["started"]);
    assert_eq!(
        of_the_run
            .iter()
            .filter(|event| event.event_type() == EventType::CommandRejected)
            .map(|event| event.payload().effect_disposition())
            .collect::<Vec<_>>(),
        [Some(EffectDisposition::NotPerformed)]
    );
    assert!(
        !of_the_run.iter().any(|event| matches!(
            event.event_type(),
            EventType::InputIntent | EventType::InputCommitted | EventType::InputFailed
        )),
        "no record of an input"
    );

    // The run: its terminal carries the refusal's own outcome, and it settles as a recoverable failure
    // with the fixture rule's first retry.
    let terminal = terminal_of(&events, run.run_id);
    let outcome = terminal.payload().outcome().expect("the refusal's outcome");
    assert_eq!(outcome.code().as_str(), refused);
    assert_eq!(terminal.severity(), EventSeverity::Error);
    for (key, value) in [
        ("ios_input_problem", "ios_front_unread"),
        ("ios_front_problem", "ios_orientation_unread"),
    ] {
        assert_eq!(outcome.value(key), Some(&json!(value)), "{key}");
    }
    assert_eq!(run_releases(&events, run.run_id), 1, "one release");
    let (observed_at_unix_ms, failure) = settlement_of(&events, run.run_id);
    assert_eq!(failure.outcome.code().as_str(), refused);
    assert_eq!(identity_base(&failure).as_deref(), Some(refused));
    assert_eq!(failure.original_class, PolicyFailureClass::Recoverable);
    assert_eq!(failure.effective_class, PolicyFailureClass::Recoverable);
    assert_eq!(
        (
            failure.disposition,
            failure.retry_attempt,
            failure.retry_at_unix_ms
        ),
        first_retry_by_the_rule(observed_at_unix_ms)
    );

    // The device: not fenced and not blocked. No ladder starts, and the run is one failure toward a
    // burst.
    assert!(
        instance_status(&run.host, POLICY_INSTANCE_ALIAS)
            .resource_fence()
            .is_none(),
        "the handset is not fenced"
    );
    assert!(
        run.host
            .entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block")
            .is_none(),
        "the handset is not blocked"
    );
    assert!(
        !handed_to_a_ladder(&events, run.run_lease),
        "the run's lease end hands its key to no ladder"
    );
    let ladders = ladder_records(&events);
    assert!(ladders.is_empty(), "no ladder: {ladders:?}");
    let (window, bursts) = run
        .host
        .stability_window_for_test(POLICY_INSTANCE_ALIAS, BURST_RULE)
        .expect("the counter's window");
    assert_eq!(
        (window.len(), bursts),
        (1, 0),
        "one failure in the window, no burst: {window:?}"
    );
    assert!(run.host.fatal_error().expect("runtime health").is_none());
    run.host.close().expect("close host");
}
