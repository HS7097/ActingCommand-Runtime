// SPDX-License-Identifier: AGPL-3.0-only

// A scheduled run whose failure carries no task failure evidence commits its terminal (0.12.147;
// the coordinator's ruling of 12-09; contracts/policy-suspension.md, "A failure without task
// evidence"). Through the host, on the ladder fixture's physical instance with its startup package
// taken off (so no switch reads the foreground before the run) and a fake device:
// - 1: the foreground gate refuses the run's first tap (`application_not_foreground`). The run's one
//   `task.failed` carries the gate's code; its lease is released once, by the run's end, and handed
//   to no ladder; its settlement records the gate's code with the class `recoverable`, as a run
//   without a terminal was settled; and with a task-stage trigger item that names the code, no
//   ladder starts and none is suppressed (a ladder hold is noted only beside one of the two): the
//   terminal is no ladder trigger.
// - 3: a bound handset's start gate finds a keyguard that waits for a person (`device_locked`, of
//   the ladder class `planned_stop`). The run's one `task.failed` carries it at warning, a row of the
//   run's page in the Errors view; the run has no recovery group, so the view counts no failure of
//   it; its settlement records the code with the class `recoverable`.
// The other two rows are `instance_workers`' (2: a run whose lease lapsed first still has no
// terminal and the Runtime goes on; 4: a restart settles such a terminal as a failure and starts no
// ladder). Every alias, id, serial and package is neutral; nothing sleeps but a bounded wait for
// the start to let go of the instance.

use super::gate_387_d1c::ladder_manifest;
use super::gate_398_rd1b::{bound, resolved_handset};
use super::instance_workers::{admit_ladder_run, all_events, ladder_setup, phases, wait_until};
use super::*;
use actingcommand_contract::{
    LeasePayload, LedgerView, RuntimeConfigManifest, RuntimeLifecyclePhase,
};
use actingcommand_device::codes::DeviceStateCode;
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use actingcommand_scheduler::ClaimKind;
use serde_json::json;

/// The foreground gate's refusal of an input while another application is in front.
const NOT_FOREGROUND: &str = "application_not_foreground";
/// The application the fake device reports in front instead of the instance's own.
const OTHER_APPLICATION: &str = "neutral.other_application";
/// The task-stage trigger item that names the gate's code.
const GATE_RULE: &str = "gate_code_at_task";
/// The handset's made-up serial, distinct from the other test modules'.
const SERIAL: &str = "TESTSERIAL0612";
/// The device-state sampler's interval and its facts' TTL: an hour, so the sampler stays quiet.
const QUIET_MS: u64 = 3_600_000;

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

/// Row 1's run: the instance's first frame is the package's home, and the device reports another
/// application in front at every read, so the gate refuses the run's first tap. The configuration
/// names the gate's code in a task-stage trigger item.
fn refused_by_the_foreground_gate() -> Failed {
    let root = TempDir::new().expect("tempdir");
    let (host_config, request) = ladder_setup(root.path());
    let host_config = host_config
        .with_startup_packages(BTreeMap::new())
        .with_config_manifest(ladder_manifest(json!({"triggers": [
            {"id": GATE_RULE, "stages": ["task"], "codes": [NOT_FOREGROUND]}
        ]})));
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state.foreground_script.lock().expect("foreground script") =
        Some(Arc::new(|_: usize, _: usize| {
            Some(OTHER_APPLICATION.to_owned())
        }));
    let host = RuntimeHost::start(
        host_config,
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    let run = fail_scheduled_run(host, &request, root, || {});
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        0,
        "no input reached the device"
    );
    run
}

/// A configuration manifest whose `device_state` section samples once an hour, every other key the
/// shipped default, as actingd assembles it.
fn quiet_device_state_manifest() -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({"device_state": {"sample_interval_ms": QUIET_MS, "fact_ttl_ms": QUIET_MS}}),
        &|_| None,
    )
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
    let registered = instance_id();
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    state.observed_open.store(true, Ordering::Release);
    let handset = Arc::new(FakeHandset::default());
    let host = RuntimeHost::start(
        host_config
            .with_startup_packages(BTreeMap::new())
            .with_config_manifest(quiet_device_state_manifest()),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, registered, Arc::clone(&state))
                .with_resolved_for(
                    POLICY_INSTANCE_ALIAS,
                    resolved_handset(
                        POLICY_INSTANCE_ALIAS,
                        registered,
                        bound(POLICY_INSTANCE_ALIAS, SERIAL),
                    ),
                )
                .with_handset(POLICY_INSTANCE_ALIAS, Arc::clone(&handset)),
        ),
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

/// The code and the original class of the run's one settlement, a failure.
fn settled_failure(events: &[PersistedEvent], run_id: RunId) -> (String, PolicyFailureClass) {
    let settled = events
        .iter()
        .filter(|event| event.links().run_id() == Some(&run_id))
        .filter_map(|event| match event.payload() {
            EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) => {
                Some(payload.policy_result())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let [PolicyExecutionOutcome::Failed { failure }] = settled.as_slice() else {
        panic!("one failed settlement of the run: {settled:?}");
    };
    (
        failure.outcome.code().as_str().to_owned(),
        failure.original_class,
    )
}

// Row 1: a scheduled run the foreground gate refused commits its terminal with the gate's code, its
// lease ends as a failed run's, it settles as before, and its terminal starts no ladder although a
// task-stage item names the code.
#[test]
fn sched_terminal_1_a_foreground_gate_refusal_commits_its_terminal_and_starts_no_ladder() {
    let run = refused_by_the_foreground_gate();
    assert_eq!(run.code, NOT_FOREGROUND);
    let events = all_events(&run.host);
    let terminal = terminal_of(&events, run.run_id);
    assert_eq!(code_of(terminal), Some(NOT_FOREGROUND));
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
        (NOT_FOREGROUND.to_owned(), PolicyFailureClass::Recoverable),
        "the code and the class a run without a terminal was settled with"
    );
    let ladders = ladder_records(&events);
    assert!(ladders.is_empty(), "no ladder: {ladders:?}");
    assert!(run.host.fatal_error().expect("runtime health").is_none());
    run.host.close().expect("close host");
}

// Row 3: a scheduled run a handset's start gate held (`device_locked`, `planned_stop`) commits its
// terminal at warning, the Errors view lists it and groups no failure of the run, and it settles as
// before.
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
    assert!(run.host.fatal_error().expect("runtime health").is_none());
    run.host.close().expect("close host");
}
