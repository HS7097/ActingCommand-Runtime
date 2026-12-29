// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.200 (`contracts/provider-startup.md`, "An entry the discovery does not resolve"), the
// host's half: an instance registered without an emulator, since the start's discovery refused its
// entry, is the only one the refusal touches. It is prepared by nothing and scheduled by nothing,
// it says why in one error record, in its availability and in the not-run explanation, every
// request on it is refused with that cause before anything of its registration is looked at, and a
// later start that resolves it gives it back. The daemon's half (which refusals leave one entry
// alone out, and what a start that resolves every entry writes) is actingd's
// `config::gate_unresolved_emulator`.
//
// Two policy instances on the fake provider with device endpoints, so both are gated by their
// device self-check, on a manual Runtime clock; the device of each passes its self-check, and its
// first frame moves the clock by a millisecond, as a real open takes time.

use super::gate_369_s6c::{instance_scope, instance_status, pause, resume, send};
use super::gate_398_rd1b::last_availability;
use super::gate_479_f3a::cause_of;
use super::instance_workers::all_events;
use super::*;
use crate::codes::{AvailabilitySource, HostCode};
use actingcommand_contract::codes::DeviceSelfCheckFailure;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    EmulatorInstanceAction, EmulatorRunningState, FactPayload, RuntimePayload,
};
use actingcommand_policy::{PolicyCode, PolicyEvaluation};
use serde_json::{Value, json};

/// The instance whose emulator the start does not resolve, and its task.
const UNRESOLVED: &str = POLICY_INSTANCE_ALIAS;
const UNRESOLVED_TASK: &str = "fixture.observe";
/// The instance beside it, and its task.
const OTHER: &str = POLICY_INSTANCE_ALIAS_B;
const OTHER_TASK: &str = "fixture.observe-b";
/// The code the start refused the entry with, and the source of the withdrawal it is.
const REFUSED: &str = "instance_discovery_no_match";
const SOURCE: &str = "emulator_discovery:instance_discovery_no_match";

/// The refusal of the entry, as the daemon registers the instance with it.
fn refusal() -> Outcome {
    Outcome::relayed(REFUSED)
        .alias(UNRESOLVED)
        .instance_index(7_u16)
}

/// What the start's warnings told the daemon's log.
#[derive(Default)]
struct DaemonLog {
    warnings: std::sync::Mutex<Vec<Outcome>>,
}

impl DaemonLog {
    /// How many of them have the code of the refusal.
    fn refusals(&self) -> usize {
        self.warnings
            .lock()
            .expect("the daemon's log")
            .iter()
            .filter(|outcome| outcome.code().as_str() == REFUSED)
            .count()
    }
}

impl RuntimeDaemonReporter for DaemonLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, outcome: &Outcome) {
        self.warnings
            .lock()
            .expect("the daemon's log")
            .push(outcome.clone());
    }
}

/// A state root and its two instances, started again and again.
struct Fixture {
    root: TempDir,
    unresolved: InstanceId,
    other: InstanceId,
}

/// One start of a [`Fixture`]: the host, its clock, the device of each instance and the daemon's log.
struct Started {
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    unresolved: Arc<FakeState>,
    other: Arc<FakeState>,
    log: Arc<DaemonLog>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            root: TempDir::new().expect("tempdir"),
            unresolved: instance_id(),
            other: instance_id(),
        }
    }

    /// A start with the Runtime clock at `unix_ms`, whose discovery resolves both entries when
    /// `resolved` and every entry but that of [`UNRESOLVED`] otherwise.
    fn start(&self, unix_ms: u64, resolved: bool) -> Started {
        let clock = Arc::new(ManualRuntimeClock::new(unix_ms, 0));
        let device = || {
            let state = Arc::new(FakeState::default());
            state.observed_open.store(true, Ordering::Release);
            let moved = Arc::clone(&clock);
            *state.capture_hook.lock().expect("capture hook") =
                Some(Box::new(move || moved.advance(1)));
            state
        };
        let (unresolved, other) = (device(), device());
        let provider = FakeProvider::from_entries([
            (
                UNRESOLVED.to_owned(),
                self.unresolved,
                Arc::clone(&unresolved),
            ),
            (OTHER.to_owned(), self.other, Arc::clone(&other)),
        ])
        .with_device_endpoints();
        let provider = if resolved {
            provider
        } else {
            provider.with_resolved_for(
                UNRESOLVED,
                ResolvedExecutionInstance::new(self.unresolved, "127.0.0.1:0")
                    .with_unresolved_endpoint(refusal()),
            )
        };
        let log = Arc::new(DaemonLog::default());
        let host = RuntimeHost::start(
            config(&self.root)
                .with_runtime_clock(clock.clone())
                .with_policy_inputs(PolicyInputSnapshot::new(
                    pending_policy_facts(),
                    pending_policy_resources(),
                ))
                .with_daemon_reporter(log.clone()),
            Arc::new(provider),
        )
        .expect("the start goes on");
        assert!(host.fatal_error().expect("runtime health").is_none());
        Started {
            host,
            clock,
            unresolved,
            other,
            log,
        }
    }
}

impl Started {
    /// One policy evaluation at `unix_ms`, both instances available in the configuration.
    fn evaluate(&self, unix_ms: u64) -> PolicyEvaluation {
        self.clock.set_unix_ms(unix_ms);
        let sample_capacity = self
            .host
            .capacity_sampler_for_test()
            .expect("capacity owner");
        sample_capacity().expect("a capacity sample");
        self.host
            .evaluate_policy_cycle_with_test_inputs(
                &pending_policy_facts(),
                &pending_policy_resources(),
                EvaluationTime {
                    unix_ms,
                    monotonic_ms: unix_ms,
                },
                7,
                PolicyTrigger::Recovery,
            )
            .expect("a policy cycle")
            .evaluation
            .expect("an evaluated cycle")
    }

    /// Nothing opened, controlled or drove the device of the instance without an emulator.
    fn assert_untouched(&self) {
        let device = &self.unresolved;
        assert_eq!(device.open_count.load(Ordering::Acquire), 0);
        assert_eq!(device.capture_open_count.load(Ordering::Acquire), 0);
        assert_eq!(device.application_count.load(Ordering::Acquire), 0);
        assert_eq!(device.foreground_reads.load(Ordering::Acquire), 0);
        assert!(
            device
                .emulator_actions
                .lock()
                .expect("fake emulator actions")
                .is_empty()
        );
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close host");
    }
}

/// The instances `evaluation` dispatches a task on.
fn dispatched(evaluation: &PolicyEvaluation) -> BTreeSet<(&str, &str)> {
    evaluation
        .dispatch_intents
        .iter()
        .map(|intent| (intent.instance_id.as_str(), intent.task_id.as_str()))
        .collect()
}

/// Every `runtime.failed` of `instance` in `events`.
fn failures(events: &[PersistedEvent], instance: InstanceId) -> Vec<(&PersistedEvent, &Outcome)> {
    events
        .iter()
        .filter(|event| event.links().instance_id() == Some(&instance))
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record)) => {
                Some((event, record.outcome()))
            }
            _ => None,
        })
        .collect()
}

/// The aliases of the `runtime.instance_bound` records in `events`.
fn bound(events: &[PersistedEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::InstanceBound(record)) => {
                Some(record.instance_alias())
            }
            _ => None,
        })
        .collect()
}

// The start: the instance without an emulator is not bound, not opened and not available; its one
// record is an error under it with the refusal's code and values, told to the daemon's log once, and
// its emulator's state is not known. The other instance is bound, opened and available. The next
// evaluation dispatches the other instance's task and none on this one, whose
// `instance_unavailable` says `emulator_unresolved` and the code, in the decision and in the not-run
// explanation Lab reads.
#[test]
fn unresolved_emulator_only_its_instance_is_unavailable_and_it_says_why() {
    let fixture = Fixture::new();
    let started = fixture.start(POLICY_NOW_UNIX_MS, false);
    let events = all_events(&started.host);

    let failures = failures(&events, fixture.unresolved);
    let [(record, outcome)] = failures.as_slice() else {
        panic!("one record of the instance: {failures:#?}");
    };
    assert_eq!(record.severity(), EventSeverity::Error);
    assert_eq!(outcome.code().as_str(), REFUSED);
    assert_eq!(outcome.values(), refusal().values());
    assert_eq!(started.log.refusals(), 1, "told to the daemon's log once");
    assert_eq!(bound(&events), [OTHER]);
    assert_eq!(
        last_availability(&events, UNRESOLVED),
        (false, SOURCE.to_owned())
    );
    assert!(last_availability(&events, OTHER).0);
    assert_eq!(
        instance_status(&started.host, UNRESOLVED).emulator_state(),
        EmulatorRunningState::Unknown
    );
    started.assert_untouched();
    assert!(started.other.open_count.load(Ordering::Acquire) > 0);

    started
        .host
        .activate_policy_catalog(&pending_policy_sources(1))
        .expect("activate the two-instance catalog");
    let evaluation = started.evaluate(POLICY_NOW_UNIX_MS + 1_000);
    assert_eq!(
        dispatched(&evaluation),
        BTreeSet::from([(OTHER, OTHER_TASK)])
    );
    let why = json!({
        "availability_source": AvailabilitySource::EmulatorUnresolved.as_str(),
        "failure_code": REFUSED,
    });
    let decision = evaluation
        .decisions
        .iter()
        .find(|decision| {
            decision.task_id == UNRESOLVED_TASK
                && decision.instance_id.as_deref() == Some(UNRESOLVED)
        })
        .unwrap_or_else(|| panic!("the task's decision: {evaluation:#?}"));
    let unavailable = decision
        .reasons
        .iter()
        .filter(|reason| reason.outcome.is(PolicyCode::InstanceUnavailable))
        .map(|reason| Value::Object(reason.outcome.values().clone()))
        .collect::<Vec<_>>();
    assert_eq!(unavailable, vec![why.clone()], "{decision:#?}");

    let receipt = send(
        &started.host,
        RuntimeOperation::ScheduleExplanation {
            instance: Some(UNRESOLVED.to_owned()),
            candidates: true,
            with_paused_tasks: false,
        },
        5_200,
    );
    let Some(RuntimeResult::ScheduleExplanation { explanation }) = receipt.result() else {
        panic!("a schedule explanation: {receipt:?}");
    };
    let [entry] = explanation.instances.as_slice() else {
        panic!("one instance entry: {explanation:#?}");
    };
    assert!(
        entry.not_running.why.is(PolicyCode::InstanceUnavailable),
        "{entry:#?}"
    );
    assert_eq!(
        Value::Object(entry.not_running.why.values().clone()),
        why,
        "{entry:#?}"
    );
    started.assert_untouched();
    started.close();
}

// The records the start writes of the other instance are the same, one by one, whether the first
// one's emulator was resolved or not.
#[test]
fn unresolved_emulator_the_other_instance_starts_as_it_does_without_it() {
    let records = |resolved: bool| {
        let fixture = Fixture::new();
        let started = fixture.start(POLICY_NOW_UNIX_MS, resolved);
        let records = all_events(&started.host)
            .iter()
            .filter(|event| event.links().instance_id() == Some(&fixture.other))
            .map(|event| (event.event_type(), event.severity()))
            .collect::<Vec<_>>();
        started.close();
        records
    };
    let beside_a_resolved_one = records(true);
    assert!(!beside_a_resolved_one.is_empty());
    assert_eq!(records(false), beside_a_resolved_one);
}

// Every request a person or a client sends for the instance ends with the start's refusal as its
// cause and reaches nothing of its registration: an emulator control, a self-check, an observation
// and a lease are denied; a resume lifts its pause, and its reconnect says `instance_not_running`.
// It stays unavailable for the same reason.
#[test]
fn unresolved_emulator_every_request_on_its_instance_is_refused_with_the_cause() {
    let fixture = Fixture::new();
    let started = fixture.start(POLICY_NOW_UNIX_MS, false);
    let host = &started.host;
    let refused = |receipt: &RuntimeReceipt, code: &str| {
        assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
        assert_eq!(receipt.outcome().code().as_str(), code, "{receipt:?}");
        let cause = cause_of(receipt, REFUSED).unwrap_or_else(|| panic!("the cause: {receipt:?}"));
        assert_eq!(cause.value("alias"), Some(&json!(UNRESOLVED)));
    };
    for (action, connection) in [
        (EmulatorInstanceAction::Start, 5_201),
        (EmulatorInstanceAction::Stop, 5_202),
        (EmulatorInstanceAction::Restart, 5_203),
    ] {
        let receipt = send(
            host,
            RuntimeOperation::ControlEmulatorInstance {
                instance_alias: UNRESOLVED.to_owned(),
                action,
            },
            connection,
        );
        refused(&receipt, HostCode::EmulatorControlUnavailable.as_str());
    }
    let receipt = send(
        host,
        RuntimeOperation::SelfCheckInstance {
            instance_alias: UNRESOLVED.to_owned(),
            accept_name: None,
        },
        5_204,
    );
    refused(
        &receipt,
        DeviceSelfCheckFailure::InputBackendOpenFailed.as_str(),
    );
    let receipt = send(
        host,
        RuntimeOperation::ObserveReadonly {
            instance_alias: UNRESOLVED.to_owned(),
        },
        5_205,
    );
    refused(&receipt, HostCode::InstanceNotRunning.as_str());
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let receipt = send(
        host,
        RuntimeOperation::acquire_lease(UNRESOLVED, ids.mint_holder_id().expect("holder id")),
        5_206,
    );
    refused(&receipt, HostCode::InstanceNotRunning.as_str());

    let paused = pause(host, instance_scope(UNRESOLVED), 5_207);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let resumed = resume(host, instance_scope(UNRESOLVED), 5_208);
    let Some(RuntimeResult::SchedulingResumed {
        selfcheck: Some(selfcheck),
        ..
    }) = resumed.result()
    else {
        panic!("a resume that tried to reconnect: {resumed:?}");
    };
    assert_eq!(
        selfcheck.failure_code.as_deref(),
        Some(HostCode::InstanceNotRunning.as_str())
    );

    started.assert_untouched();
    assert_eq!(
        last_availability(&all_events(host), UNRESOLVED),
        (false, SOURCE.to_owned())
    );
    started.close();
}

// The next starts on the same state root: one that does not resolve the entry either keeps the
// withdrawal in effect as it is and records its refusal again, under its own start; one that does
// binds the instance, prepares it and makes it available, and the evaluation dispatches both.
#[test]
fn unresolved_emulator_a_start_that_resolves_the_entry_gives_its_instance_back() {
    let withdrawals = |events: &[PersistedEvent]| {
        events
            .iter()
            .filter(|event| {
                matches!(
                    event.payload(),
                    EventPayload::Fact(FactPayload::Published(payload))
                        if payload.record().source_snapshot_id == SOURCE
                )
            })
            .count()
    };
    let fixture = Fixture::new();
    let started = fixture.start(POLICY_NOW_UNIX_MS, false);
    started
        .host
        .activate_policy_catalog(&pending_policy_sources(1))
        .expect("activate the two-instance catalog");
    assert_eq!(withdrawals(&all_events(&started.host)), 1);
    started.close();

    let started = fixture.start(POLICY_NOW_UNIX_MS + 60_000, false);
    let events = all_events(&started.host);
    assert_eq!(withdrawals(&events), 1, "the withdrawal in effect stands");
    assert_eq!(failures(&events, fixture.unresolved).len(), 2);
    assert_eq!(started.log.refusals(), 1, "each start tells it once");
    assert!(!last_availability(&events, UNRESOLVED).0);
    started.assert_untouched();
    started.close();

    let started = fixture.start(POLICY_NOW_UNIX_MS + 120_000, true);
    let events = all_events(&started.host);
    assert_eq!(failures(&events, fixture.unresolved).len(), 2);
    assert_eq!(started.log.refusals(), 0);
    assert_eq!(
        bound(&events)
            .into_iter()
            .filter(|alias| *alias == UNRESOLVED)
            .count(),
        1
    );
    assert!(started.unresolved.open_count.load(Ordering::Acquire) > 0);
    assert!(last_availability(&events, UNRESOLVED).0);
    assert!(last_availability(&events, OTHER).0);
    assert_eq!(
        dispatched(&started.evaluate(POLICY_NOW_UNIX_MS + 121_000)),
        BTreeSet::from([(UNRESOLVED, UNRESOLVED_TASK), (OTHER, OTHER_TASK)])
    );
    started.close();
}
