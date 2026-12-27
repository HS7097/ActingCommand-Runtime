// SPDX-License-Identifier: AGPL-3.0-only

//! The closed disk capacity gate as the policy reads it (since 0.12.198;
//! `contracts/capacity-admission.md`, "While the gate is closed";
//! `contracts/scheduling-blackout.md`, "Order of the deferrals", position 2a).
//!
//! - While the gate is closed a due task waits with the admission's own code, no wake and no dispatch
//!   intent, the schedule explanation says so, and however many rounds are evaluated the ledger gets
//!   nothing of them.
//! - The sample that closes the gate and the one that opens it are each one summary and one record of
//!   the pressure that wake the policy driver once; the samples between them wake nothing; the round
//!   after the opening dispatches the task.
//! - The same for a threshold raised above the free space by instruction and cleared again.
//! - A gate that closes or opens because another volume stands behind the paths is recorded and wakes
//!   the driver inside the floor of the material changes too, which a change of the volume alone
//!   still waits for.
//!
//! Each host's performance loop is held and its Runtime clock is manual; the test says how much space
//! is free and takes each sample as the loop's step takes it. The task is `gate_372k2`'s clock slot,
//! due from 10:00 on. Nothing sleeps. An asleep instance under the closed gate is
//! `gate_486_asleep/capacity_closed.rs`.

use super::gate_372k2::{SLOT_TASK, at, slot_sources, slot_task};
use super::gate_513_hot2::{MIB, Volumes, manifest, pair, recorded, set, set_pair};
use super::instance_workers::all_events;
use super::*;
use crate::codes::HostLocation;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::{CapacityState, CapacityThresholds, RuntimeScheduleExplanation};
use actingcommand_host_metrics::{
    CapacitySample, CapacityTarget, HostSample, HostSampler, ProcessLoadThresholds,
};
use actingcommand_policy::{EligibilityState, PolicyEvaluation, SchedulingDecisionState};
use actingcommand_runtime_config::capacity_thresholds::{HARD_BYTES, SOFT_BYTES};
use serde_json::json;

/// The configuration file's thresholds, 4 MiB and 8 MiB.
const FILE: CapacityThresholds = pair(4, 8);
/// Above the soft threshold.
const SUFFICIENT: u64 = 16 * MIB;
/// Between the two: under pressure, the gate open.
const SOFT: u64 = 6 * MIB;

/// One host on a manual Runtime clock with the slot task active, and the free space of its volumes.
struct Disk {
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    free: Arc<AtomicU64>,
    _root: TempDir,
}

impl Disk {
    /// Started at 10:00 of day 0 with [`SUFFICIENT`] free.
    fn start() -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = Arc::new(ManualRuntimeClock::new(at(0, 10, 0), 0));
        let mut facts = policy_facts();
        facts.outcomes.clear();
        let host = RuntimeHost::start(
            config(&root)
                .with_policy_inputs(PolicyInputSnapshot::new(facts, policy_resources()))
                .with_runtime_clock(clock.clone())
                .with_capacity_thresholds(FILE)
                .with_performance_ticks_held_for_test()
                .with_config_manifest(manifest(FILE)),
            Arc::new(FakeProvider::one(
                POLICY_INSTANCE_ALIAS,
                instance_id(),
                Arc::new(FakeState::default()),
            )),
        )
        .expect("runtime host");
        host.activate_policy_catalog(&slot_sources(1, &[slot_task(&[600], 1)], None))
            .expect("activate the slot catalog");
        let free = Arc::new(AtomicU64::new(SUFFICIENT));
        host.replace_capacity_sampler_for_test(Box::new(Volumes(Arc::clone(&free))))
            .expect("the volumes' free space");
        Self {
            host,
            clock,
            free,
            _root: root,
        }
    }

    /// The performance loop's capacity sample at `unix_ms`, with `free` bytes on every volume.
    fn sample(&self, unix_ms: u64, free: u64) {
        self.free.store(free, Ordering::Release);
        self.sample_now(unix_ms);
    }

    fn sample_now(&self, unix_ms: u64) {
        self.clock.set_unix_ms(unix_ms);
        self.host
            .capacity_sampler_for_test()
            .expect("the capacity owner")()
        .expect("a capacity sample");
    }

    /// One evaluated round at `unix_ms`, with no sample taken for it.
    fn evaluate(&self, unix_ms: u64) -> PolicyEvaluation {
        self.clock.set_unix_ms(unix_ms);
        let mut facts = policy_facts();
        facts.outcomes.clear();
        self.host
            .evaluate_policy_cycle_with_test_inputs(
                &facts,
                &policy_resources(),
                EvaluationTime {
                    unix_ms,
                    monotonic_ms: unix_ms,
                },
                7,
                PolicyTrigger::Recovery,
            )
            .unwrap_or_else(|error| panic!("evaluate at {unix_ms}: {error}"))
            .evaluation
            .expect("an evaluated round")
    }

    /// A round at `unix_ms` that dispatches the slot task: its intent and reasons.
    fn selected(&self, unix_ms: u64) -> (DispatchIntent, DecisionReasonChain) {
        let evaluation = self.evaluate(unix_ms);
        let [intent] = evaluation.dispatch_intents.as_slice() else {
            panic!("the slot task is dispatched: {evaluation:#?}");
        };
        assert_eq!(intent.task_id, SLOT_TASK);
        let reasons = evaluation
            .reason_chains
            .iter()
            .find(|chain| chain.id == intent.reason_chain_id)
            .expect("the intent's reason chain");
        (intent.clone(), reasons.clone())
    }

    /// A round at `unix_ms` that holds the due slot task for the closed gate: no intent, no wake.
    fn held(&self, unix_ms: u64) {
        let evaluation = self.evaluate(unix_ms);
        assert!(evaluation.dispatch_intents.is_empty(), "{evaluation:#?}");
        let decision = evaluation
            .decisions
            .iter()
            .find(|decision| decision.task_id == SLOT_TASK)
            .unwrap_or_else(|| panic!("the slot task's decision: {evaluation:#?}"));
        assert_eq!(
            (decision.state, decision.eligibility),
            (SchedulingDecisionState::Deferred, EligibilityState::True),
            "{decision:#?}"
        );
        assert_eq!(decision.next_wake_unix_ms, None, "{decision:#?}");
        let reason = &decision.reasons.last().expect("a reason").outcome;
        assert!(
            reason.is(SharedCode::CapacityAdmissionRefused),
            "{decision:#?}"
        );
        assert_eq!(
            reason.value("operation"),
            Some(&json!(HostLocation::EvaluatePolicyCycle.as_str())),
            "{decision:#?}"
        );
    }

    /// What the schedule explanation says of the slot task: its why, and since when it holds.
    fn why(&self) -> (String, u64) {
        let mut client = TestClient::connect(&self.host);
        let request = client.request(RuntimeOperation::ScheduleExplanation {
            instance: Some(POLICY_INSTANCE_ALIAS.to_owned()),
            candidates: true,
        });
        let receipt = client.send(&request);
        let Some(RuntimeResult::ScheduleExplanation { explanation }) = receipt.result() else {
            panic!("a schedule explanation: {receipt:?}");
        };
        let explanation: &RuntimeScheduleExplanation = explanation;
        let [entry] = explanation.instances.as_slice() else {
            panic!("one instance entry: {explanation:#?}");
        };
        let row = entry
            .candidates
            .iter()
            .find(|row| row.task_id == SLOT_TASK)
            .unwrap_or_else(|| panic!("the slot task's row: {entry:#?}"));
        assert_eq!(entry.not_running.why, row.why, "{entry:#?}");
        (row.why.code().as_str().to_owned(), row.since_unix_ms)
    }

    /// The sequence of the last record.
    fn head(&self) -> u64 {
        all_events(&self.host)
            .last()
            .expect("the ledger holds the start")
            .sequence()
    }

    /// Every record after `head` of the policy, of a failure or of severity error.
    fn written_after(&self, head: u64) -> Vec<(EventType, EventSeverity)> {
        all_events(&self.host)
            .iter()
            .filter(|event| event.sequence() > head)
            .map(|event| (event.event_type(), event.severity()))
            .filter(|(event_type, severity)| {
                *severity == EventSeverity::Error
                    || matches!(
                        event_type,
                        EventType::PolicyDispatchIntent
                            | EventType::PolicyDispatchAdmitted
                            | EventType::PolicyDispatchRejected
                            | EventType::PolicyPlanningSignalObserved
                            | EventType::RuntimeFailed
                            | EventType::PerformanceSummary
                    )
            })
            .collect()
    }

    /// The severities of the records of `event_type`, in ledger order.
    fn severities(&self, event_type: EventType) -> Vec<EventSeverity> {
        all_events(&self.host)
            .iter()
            .filter(|event| event.event_type() == event_type)
            .map(PersistedEvent::severity)
            .collect()
    }

    /// Whether each recorded capacity sample closes the gate, a run of the same answer once.
    fn gate_history(&self) -> Vec<bool> {
        let mut history = recorded(&self.host)
            .iter()
            .map(|sample| {
                sample.volumes.iter().any(|volume| {
                    matches!(
                        volume.state,
                        CapacityState::HardPressure | CapacityState::Unknown
                    )
                })
            })
            .collect::<Vec<_>>();
        history.dedup();
        history
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close host");
    }
}

/// What a sample that changes the gate wakes the driver for, with the records counted.
fn woken_by(records: &[EventType]) -> (Vec<PolicyTrigger>, Vec<(EventType, u64)>) {
    (
        vec![PolicyTrigger::ResourcesChanged],
        records.iter().map(|event_type| (*event_type, 1)).collect(),
    )
}

#[test]
fn capacity_closed_a_due_task_waits_with_its_reason_and_no_round_writes_a_record() {
    let disk = Disk::start();
    disk.selected(at(0, 10, 1));

    let first = at(0, 10, 2);
    disk.sample(first, 0);
    let closed = disk.head();
    // The later rounds run minutes after the sample: a round neither judges its age nor takes one.
    for unix_ms in [first, at(0, 10, 3), at(0, 10, 9)] {
        disk.held(unix_ms);
        assert_eq!(
            disk.why(),
            (
                SharedCode::CapacityAdmissionRefused.as_str().to_owned(),
                first
            ),
            "at {unix_ms}"
        );
    }
    let written = disk.written_after(closed);
    assert!(written.is_empty(), "{written:?}");
    disk.close();
}

#[test]
fn capacity_closed_the_opening_wakes_the_policy_once_and_the_next_round_dispatches() {
    let disk = Disk::start();
    let wakes = disk.host.open_policy_wakes().expect("the policy's wakes");

    disk.sample(at(0, 10, 1), 0);
    assert_eq!(
        wakes.take_counted(Duration::ZERO),
        woken_by(&[
            EventType::PerformanceSummary,
            EventType::PerformancePressureStarted
        ])
    );
    // A sample a minute, each recorded by the summary's interval, and a round after each.
    for minute in 2..=4 {
        disk.sample(at(0, 10, minute), 0);
        assert_eq!(
            wakes.take_counted(Duration::ZERO),
            (Vec::new(), Vec::new()),
            "still closed at minute {minute}"
        );
        disk.held(at(0, 10, minute));
        wakes.take(Duration::ZERO);
    }

    let opened = at(0, 10, 4) + 2_000;
    disk.sample(opened, SUFFICIENT);
    assert_eq!(
        wakes.take_counted(Duration::ZERO),
        woken_by(&[
            EventType::PerformanceSummary,
            EventType::PerformancePressureEnded
        ])
    );
    let (intent, reasons) = disk.selected(opened);
    record_policy_approval(&disk.host, &intent);
    let PolicyDispatchAdmission::Granted { context } = disk
        .host
        .admit_policy_dispatch(&intent, &reasons, &policy_context(&disk.host, &intent))
        .expect("the open gate admits the dispatch")
    else {
        panic!("the dispatch is granted");
    };
    disk.host
        .complete_policy_dispatch(&intent.decision_id)
        .expect("complete the dispatch");
    disk.host
        .release_policy_dispatch_lease_for_test(&context)
        .expect("end the dispatch's lease");

    // Each record's severity is its event type's category (`record_severity`): none of them carries
    // an outcome, so none is an error, however little space is free.
    assert_eq!(disk.gate_history(), [false, true, false]);
    assert!(
        disk.severities(EventType::PerformanceSummary)
            .iter()
            .all(|severity| *severity == EventSeverity::Info)
    );
    assert_eq!(
        disk.severities(EventType::PerformancePressureStarted),
        [EventSeverity::Warning]
    );
    assert_eq!(
        disk.severities(EventType::PerformancePressureEnded),
        [EventSeverity::Info]
    );
    assert!(
        disk.severities(EventType::PolicyDispatchRejected)
            .is_empty()
    );
    disk.close();
}

#[test]
fn capacity_closed_a_threshold_above_the_free_space_holds_the_due_task_until_it_is_cleared() {
    let disk = Disk::start();
    disk.sample(at(0, 10, 1), SOFT);
    disk.selected(at(0, 10, 1));

    let mut client = TestClient::connect(&disk.host);
    set_pair(&mut client, pair(7, 16));
    let closed = disk.head();
    for minute in [1, 2, 3] {
        disk.held(at(0, 10, minute));
    }
    let written = disk.written_after(closed);
    assert!(written.is_empty(), "{written:?}");

    let wakes = disk.host.open_policy_wakes().expect("the policy's wakes");
    set(&mut client, &[(HARD_BYTES, None), (SOFT_BYTES, None)]);
    assert!(
        wakes
            .take(Duration::ZERO)
            .contains(&PolicyTrigger::ResourcesChanged),
        "the cleared threshold opens the gate and wakes the policy"
    );
    disk.selected(at(0, 10, 3));
    assert_eq!(disk.gate_history(), [false, true, false]);
    drop(client);
    disk.close();
}

/// One made-up volume behind every path: which one it is, and its free bytes.
struct OneVolume {
    volume: Arc<AtomicU64>,
    free: Arc<AtomicU64>,
}

impl HostSampler for OneVolume {
    fn sample_capacity(&mut self, targets: &[CapacityTarget]) -> Vec<CapacitySample> {
        vec![CapacitySample {
            targets: (0..targets.len()).collect(),
            volume_id: Some(format!("volume-{}", self.volume.load(Ordering::Acquire))),
            available_bytes: Ok(self.free.load(Ordering::Acquire)),
        }]
    }

    fn sample(
        &mut self,
        _observed_at_unix_ms: u64,
        _owned_processes: &BTreeMap<u32, String>,
        _top_process_count: usize,
        _thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, actingcommand_contract::outcome::Code> {
        panic!("a capacity-only host enables no performance counters")
    }
}

#[test]
fn capacity_closed_another_volume_that_closes_or_opens_the_gate_is_recorded_and_wakes_at_once() {
    let disk = Disk::start();
    let volume = Arc::new(AtomicU64::new(1));
    disk.clock.set_unix_ms(at(0, 10, 1));
    disk.host
        .replace_capacity_sampler_for_test(Box::new(OneVolume {
            volume: Arc::clone(&volume),
            free: Arc::clone(&disk.free),
        }))
        .expect("the made-up volume");
    let wakes = disk.host.open_policy_wakes().expect("the policy's wakes");
    let before = recorded(&disk.host).len();
    let sample = |seconds: u64, name: u64, free: u64| {
        volume.store(name, Ordering::Release);
        disk.sample(at(0, 10, 1) + seconds * 1_000, free);
        recorded(&disk.host).len() - before
    };

    // Another volume with room as well: a material change, which waits for the floor.
    assert_eq!(sample(2, 2, SUFFICIENT), 0);
    assert!(wakes.take(Duration::ZERO).is_empty());
    // A full one, then the first again: the gate closes and opens, each at once.
    assert_eq!(sample(4, 3, 0), 1);
    assert_eq!(
        wakes.take(Duration::ZERO),
        [PolicyTrigger::ResourcesChanged]
    );
    disk.held(at(0, 10, 1) + 4_000);
    wakes.take(Duration::ZERO);
    assert_eq!(sample(6, 1, SOFT), 2);
    assert_eq!(
        wakes.take(Duration::ZERO),
        [PolicyTrigger::ResourcesChanged]
    );
    disk.selected(at(0, 10, 1) + 6_000);
    disk.close();
}
