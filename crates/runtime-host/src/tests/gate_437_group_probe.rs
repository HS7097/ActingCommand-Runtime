// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #437 GROUP-PROBE (0.12.136; the coordinator's rulings of 12-05, 19 as amended;
//! `contracts/scheduling/README.md`, "An unavailable instance is probed again", "A member of a
//! device group of several"): only a claim of the member that its device self-check made
//! unavailable starts its probe's interval again, and its due probe is queued at the first tick
//! that finds the device free.
//!
//! Two fixture instances A and B are one device group of several (`device.one`), each on a bound
//! device endpoint (`with_device_endpoints`), so the backend self-check gates its availability as
//! on `gate_489_avail1`'s host. The host is handed the member → device key map and the group's
//! name as the assembly builds them, and `gate_mapp1b`'s catalog (one task per member, due at
//! every evaluation). B's start preparation passes; A's sees no passed open, then a person's
//! self-check of A fails by its capture open, so A is unavailable and probed. A trip of a member
//! is a Runtime claim of that member (`request_host_claim_for_test`, a direct run's kind), held
//! until the test ends it. A manual Runtime clock that only the test moves; each sweep tick of the
//! probes is run by the test as well as by the lease sweep, so the waits below only bound a broken
//! run. Neutral names only.
//!
//! - h1: B's trip holds the device when A's probe is due: no probe is queued and A's interval does
//!   not start again; at the first tick after the trip's end the probe is queued and takes the key
//!   at once; while it runs an evaluation dispatches nothing, B's task waiting for A's self-check;
//!   it passes and A is available again.
//! - h2: A's own claim holding the device, and A's own claim waiting behind B's trip, each start
//!   A's interval again at the tick, as an instance's own claims do; once neither is left, the
//!   probe runs at its next due tick.
//! - h3: with A's probe due behind B's trip, A keeps no claim waiting, so a tool's hold of A
//!   completes.
//! - h4: while the device is held for B's unconfirmed close (Workflow #437 G1), A's due probe is
//!   not queued, nothing is counted as a failed probe and its interval does not start again.

use super::gate_480_pg2b::instance_pause_as;
use super::gate_mapp1b::{TASK_B, intents, last_reason, sources};
use super::instance_workers::{all_events, phases, wait_until};
use super::*;
use crate::codes::HostCode;
use crate::host::{HostClaimForTest, UnavailableForTest};
use actingcommand_contract::codes::DeviceSelfCheckFailure;
use actingcommand_contract::{
    InstanceStuckRecovery, RecoveryTriggerStage, RuntimeConfigManifest, RuntimeLifecyclePhase,
    RuntimePayload, SchedulingPauseMode, SchedulingResumeSelfCheck,
};
use actingcommand_device::DeviceResourceQuiescence;
use actingcommand_policy::{DeviceGroupWait, PolicyCode};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use actingcommand_scheduler::ClaimKind;
use serde_json::json;

const A: &str = POLICY_INSTANCE_ALIAS;
const B: &str = POLICY_INSTANCE_ALIAS_B;
const GROUP: &str = "device.one";
const SEED: u64 = 11;
/// The probes' first interval; the factor is 2, the cap and the attention far beyond the tests.
const FIRST_MS: u64 = 60_000;
/// Bounds a broken run's wait only; nothing sleeps.
const GATE_WAIT: Duration = Duration::from_secs(120);

/// The configuration manifest of the defaults file with the probes' keys, as actingd assembles it.
fn manifest() -> RuntimeConfigManifest {
    let file = json!({
        "scheduling": {
            "unavailable_probe": {
                "first_interval_ms": FIRST_MS,
                "factor": 2,
                "max_interval_ms": 1_800_000,
                "attention_after_ms": 3_600_000,
            }
        }
    });
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(&mechanism_rows(), &[], &defaults, &file, &|_| None)
        .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The policy's facts of both members (`gate_mapp1b`'s): A as the fixture names it, B beside it.
fn facts() -> EvaluationFacts {
    let mut facts = policy_facts();
    facts.outcomes.clear();
    facts.instances.push(InstanceSnapshot {
        instance_id: B.to_owned(),
        server_id: "fixture-server-b".to_owned(),
        game_id: "fixture-game-a".to_owned(),
        host_id: "fixture-host-b".to_owned(),
        available: true,
        capability_operation_ids: vec!["operation.observe".to_owned()],
        preferred_task_ids: Vec::new(),
    });
    facts
}

/// The capture open fails fatally after closing the one resource it acquired (confirmed).
fn capture_open_failure() -> DeviceError {
    DeviceError::fatal("fixture capture open got no positive connection handle")
        .with_resource_summary(DeviceResourceQuiescence::Confirmed, 1)
}

/// The `runtime.failed` records whose code is `code`.
fn records(host: &RuntimeHost, code: HostCode) -> usize {
    all_events(host)
        .iter()
        .filter(|event| {
            matches!(
                event.payload(),
                EventPayload::Runtime(RuntimePayload::Failed(record))
                    if record.outcome().code().as_str() == code.as_str()
            )
        })
        .count()
}

/// The `instance_preparation_finished` records of the Runtime's own recovery preparation: only a
/// probe makes one here (a person's self-check is a connection preparation, a start's a startup
/// preparation).
fn recovery_preparations(host: &RuntimeHost) -> usize {
    phases(&all_events(host))
        .iter()
        .filter(|(_, phase)| {
            matches!(
                phase,
                RuntimeLifecyclePhase::InstancePreparationFinished {
                    stage: RecoveryTriggerStage::RecoveryPreparation,
                    ..
                }
            )
        })
        .count()
}

/// The host of the group A and B, A unavailable by its failed self-check.
struct Group {
    root: TempDir,
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    /// A's fake device.
    a_state: Arc<FakeState>,
}

impl Group {
    fn start() -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let a = instance_id();
        let b = instance_id();
        let device = a.min(b);
        let a_state = Arc::new(FakeState::default());
        let b_state = Arc::new(FakeState::default());
        // B's start preparation passes; its first frame takes the clock's millisecond, as a real
        // open takes time, so the start's withdrawal and the seed it republishes are not observed
        // at the same instant (`gate_489_avail1`'s `Probed::available`).
        b_state.observed_open.store(true, Ordering::Release);
        let stepped = Arc::clone(&clock);
        *b_state.capture_hook.lock().expect("capture hook") =
            Some(Box::new(move || stepped.advance(1)));
        let stuck_off = |alias: &str| {
            (
                alias.to_owned(),
                InstanceStuckRecovery {
                    enabled: false,
                    cooldown_secs: 600,
                },
            )
        };
        let host = RuntimeHost::start(
            config(&root)
                .with_policy_inputs(PolicyInputSnapshot::new(
                    facts(),
                    pending_policy_resources(),
                ))
                .with_runtime_clock(clock.clone())
                .with_config_manifest(manifest())
                .with_stuck_recovery(BTreeMap::from([stuck_off(A), stuck_off(B)]))
                .with_device_keys(BTreeMap::from([(a, device), (b, device)]))
                .with_device_group_names(BTreeMap::from([
                    (A.to_owned(), GROUP.to_owned()),
                    (B.to_owned(), GROUP.to_owned()),
                ])),
            Arc::new(
                FakeProvider::from_entries([
                    (A.to_owned(), a, Arc::clone(&a_state)),
                    (B.to_owned(), b, b_state),
                ])
                .with_device_endpoints(),
            ),
        )
        .expect("the device group's host");
        host.activate_policy_catalog(&sources(300, 200))
            .expect("activate the catalog");
        let group = Self {
            root,
            host,
            clock,
            a_state,
        };
        group.fail_a();
        group
    }

    /// A person's self-check of A whose capture open fails: it names the open, and A is
    /// unavailable, its first probe one first interval later.
    fn fail_a(&self) {
        self.a_state.observed_open.store(true, Ordering::Release);
        *self
            .a_state
            .capture_open_error
            .lock()
            .expect("capture open error") = Some(capture_open_failure());
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let receipt = self
            .host
            .process_request_for_test(
                &runtime_request(
                    &ids,
                    RuntimeOperation::SelfCheckInstance {
                        instance_alias: A.to_owned(),
                        accept_name: None,
                    },
                ),
                ConnectionId::new(4_370).expect("connection"),
            )
            .expect("self-check receipt");
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
        let Some(RuntimeResult::InstanceSelfChecked {
            selfcheck: SchedulingResumeSelfCheck { failure_code, .. },
            ..
        }) = receipt.result()
        else {
            panic!("a self-check result: {receipt:?}");
        };
        let open_failed = DeviceSelfCheckFailure::CaptureBackendOpenFailed.code();
        assert_eq!(failure_code.as_deref(), Some(open_failed.as_str()));
        let entered = self.probe_state();
        assert_eq!(
            (entered.probes, entered.next_probe_unix_ms),
            (0, Some(self.now_unix_ms() + FIRST_MS)),
            "A is unavailable, its first probe one first interval on"
        );
    }

    /// From now on A's opens pass.
    fn a_passes(&self) {
        *self
            .a_state
            .capture_open_error
            .lock()
            .expect("capture open error") = None;
    }

    /// A as the probes hold it.
    fn probe_state(&self) -> UnavailableForTest {
        self.host
            .unavailable_for_test(A)
            .expect("the probes' state")
            .expect("A is unavailable")
    }

    fn now_unix_ms(&self) -> u64 {
        self.clock.sample().expect("manual clock").unix_ms
    }

    fn tick(&self) {
        self.host
            .unavailable_probe_tick_for_test()
            .expect("sweep tick");
    }

    /// Business capacity sampled at the clock, so that a direct run's claim granted now, at once
    /// or by the queue, reads a fresh sample.
    fn sample_capacity(&self) {
        let sample_capacity = self
            .host
            .capacity_sampler_for_test()
            .expect("capacity owner");
        sample_capacity().expect("capacity sample");
    }

    /// A trip of `alias`: a Runtime claim of a direct run's kind, granted on the free device or
    /// queued in the device's queue.
    fn trip(&self, alias: &str) -> HostClaimForTest {
        self.sample_capacity();
        self.host
            .request_host_claim_for_test(alias, ClaimKind::DirectTaskRun)
            .expect("a claim")
    }

    /// The end of the trip `claim`, which holds `token`; the device's queue grants its next claim.
    fn end(&self, claim: &HostClaimForTest, token: &LeaseToken) {
        self.sample_capacity();
        self.host
            .release_host_claim_for_test(claim, token)
            .expect("the trip's end");
    }

    /// The device's holder and its waiting claims, in the queue's order (whichever member each
    /// serves).
    fn claims(&self) -> (Option<ClaimKind>, Vec<ClaimKind>) {
        self.host
            .instance_claims_for_test(A)
            .expect("the device's claims")
    }

    /// One evaluation at the clock, the capacity sampled there first.
    fn evaluate(&self) -> PolicyCycle {
        let unix_ms = self.now_unix_ms();
        self.sample_capacity();
        self.host
            .evaluate_policy_cycle_with_test_inputs(
                &facts(),
                &pending_policy_resources(),
                EvaluationTime {
                    unix_ms,
                    monotonic_ms: unix_ms,
                },
                SEED,
                PolicyTrigger::Recovery,
            )
            .expect("an evaluation")
    }

    /// A's interval started again at the tick just made: no probe was queued, and the next one is
    /// one first interval from now.
    fn assert_started_again(&self) {
        let state = self.probe_state();
        assert_eq!(
            (state.probes, state.next_probe_unix_ms),
            (0, Some(self.now_unix_ms() + FIRST_MS)),
            "A's own claim starts its interval again"
        );
        assert_eq!(recovery_preparations(&self.host), 0, "no probe ran");
    }

    /// B's trip takes the free device a second before A's probe is due and holds it past that
    /// time; the tick at it queues no probe and does not start A's interval again (its next probe
    /// stays due now), and A keeps no claim waiting in the device's queue. Returns the trip and its
    /// token.
    fn trip_over_due(&self) -> (HostClaimForTest, LeaseToken) {
        let due = self.probe_state().next_probe_unix_ms.expect("a next probe");
        self.clock.advance(FIRST_MS - 1_000);
        let trip = self.trip(B);
        let token = trip
            .granted
            .clone()
            .unwrap_or_else(|| panic!("B's trip holds the free device: {trip:?}"));
        self.clock.advance(1_000);
        assert_eq!(self.now_unix_ms(), due, "A's probe is due now");
        self.tick();
        let state = self.probe_state();
        assert_eq!(
            (state.probes, state.next_probe_unix_ms),
            (0, Some(due)),
            "no probe is queued behind B's trip, and A's interval does not start again"
        );
        assert_eq!(
            self.claims(),
            (Some(ClaimKind::DirectTaskRun), Vec::new()),
            "A keeps no claim waiting behind B's trip"
        );
        assert_eq!(recovery_preparations(&self.host), 0, "no probe ran");
        (trip, token)
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the device group's host");
        drop(self.root);
    }

    /// The close of a host on which an unconfirmed close was met (`gate_437_g1`'s
    /// `close_unchecked`): it keeps that close's owner retained, the fence's own path, not these
    /// tests' subject. The Runtime ran on until then.
    fn close_unchecked(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        let _closed = self.host.close();
        drop(self.root);
    }
}

/// The coordinator's ruling 19 of 12-05, as amended: A's probe falls due while B's trip holds the
/// device: it is not queued behind the trip and A's interval does not start again
/// ([`Group::trip_over_due`]). At the first tick after the trip's end the device is free: the
/// probe is queued and takes the key at once. While it runs (held in its first frame), the device's
/// holder is A's self-check and an evaluation dispatches nothing: B's task waits for it
/// (`device_group_waiting` `held`, A, `self_check`). The probe passes: A is available again and
/// leaves the probes, with no failed probe.
#[test]
fn group_probe_h1_a_members_probe_waits_for_the_free_device_and_runs_before_another_trip() {
    let group = Group::start();
    let host = &group.host;
    let (trip, trip_token) = group.trip_over_due();

    // The probe's first frame waits until the test lets it go on.
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (proceed_tx, proceed) = mpsc::channel::<()>();
    *group.a_state.capture_hook.lock().expect("capture hook") = Some(Box::new(move || {
        let _ = entered_tx.send(());
        let _ = proceed.recv_timeout(GATE_WAIT);
    }));
    group.a_passes();
    group.end(&trip, &trip_token);
    group.tick();
    entered
        .recv_timeout(GATE_WAIT)
        .expect("the probe runs on the free device");
    let running = group.probe_state();
    assert_eq!(
        (running.probes, running.next_probe_unix_ms),
        (1, None),
        "the probe is A's first"
    );
    assert_eq!(
        group.claims(),
        (Some(ClaimKind::SelfCheck), Vec::new()),
        "the probe holds the device, nothing waits"
    );
    let cycle = group.evaluate();
    assert!(intents(&cycle).is_empty(), "{:#?}", intents(&cycle));
    let waits = last_reason(&cycle, TASK_B, B);
    assert!(waits.is(PolicyCode::DeviceGroupWaiting), "{waits:?}");
    assert_eq!(
        (
            waits.value("alias"),
            waits.value("device_group_wait"),
            waits.value("holder_kind"),
        ),
        (
            Some(&json!(A)),
            Some(&json!(DeviceGroupWait::Held.as_str())),
            Some(&json!(ClaimKind::SelfCheck.as_str())),
        ),
        "B's task waits for A's probe: {waits:?}"
    );

    proceed_tx.send(()).expect("the probe goes on");
    wait_until("the passing probe's record", || {
        records(host, HostCode::InstanceUnavailableProbePassed) == 1
    });
    assert_eq!(recovery_preparations(host), 1, "one probe ran");
    assert_eq!(
        host.unavailable_for_test(A).expect("the probes' state"),
        None,
        "A is available again"
    );
    assert_eq!(records(host, HostCode::InstanceUnavailableProbeFailed), 0);
    group.close();
}

/// As for an instance alone (AVAIL-1, unchanged): while a claim of A itself holds the device, or
/// waits for it behind B's trip, A's interval starts again at the tick and no probe is queued. Once
/// neither is left, the probe is queued at its next due tick on the free device and runs; A's opens
/// still fail, so it is A's first failed probe.
#[test]
fn group_probe_h2_only_the_members_own_claim_starts_its_interval_again() {
    let group = Group::start();
    let host = &group.host;
    group.clock.advance(FIRST_MS - 1_000);
    let own = group.trip(A);
    let own_token = own
        .granted
        .clone()
        .unwrap_or_else(|| panic!("A's own claim holds the free device: {own:?}"));
    group.clock.advance(1_000);
    group.tick();
    group.assert_started_again();
    assert_eq!(
        group.claims(),
        (Some(ClaimKind::DirectTaskRun), Vec::new()),
        "no probe's claim"
    );
    group.end(&own, &own_token);

    group.clock.advance(FIRST_MS - 1_000);
    let trip = group.trip(B);
    let trip_token = trip
        .granted
        .clone()
        .unwrap_or_else(|| panic!("B's trip holds the free device: {trip:?}"));
    let waiting = group.trip(A);
    assert!(
        waiting.granted.is_none() && waiting.queued.is_some(),
        "A's own claim waits behind B's trip: {waiting:?}"
    );
    group.clock.advance(1_000);
    group.tick();
    group.assert_started_again();
    assert_eq!(
        group.claims(),
        (
            Some(ClaimKind::DirectTaskRun),
            vec![ClaimKind::DirectTaskRun]
        ),
        "no probe's claim"
    );

    group.end(&trip, &trip_token);
    let waited = waiting
        .wait_for_grant(GATE_WAIT)
        .expect("the grant slot")
        .expect("A's own claim is granted after B's trip");
    group.end(&waiting, &waited);
    let next = group
        .probe_state()
        .next_probe_unix_ms
        .expect("a next probe");
    group
        .clock
        .advance(next.saturating_sub(group.now_unix_ms()));
    group.tick();
    wait_until("the failed probe's record", || {
        records(host, HostCode::InstanceUnavailableProbeFailed) == 1
    });
    assert_eq!(recovery_preparations(host), 1, "the probe ran");
    assert_eq!(group.probe_state().probes, 1);
    group.close();
}

/// The amendment's reason: A's probe falls due while B's trip holds the device, and A keeps no
/// claim waiting in the device's queue ([`Group::trip_over_due`]), so a tool's hold of A
/// (`quiet_or_lift`, as a deployment's) completes; no queued claim of A refuses its hand-back
/// (`TransferNotSafe`). The hold then owns A: at the tick after the trip's end no probe runs.
#[test]
fn group_probe_h3_a_tools_hold_of_the_member_completes_while_its_probe_waits_for_the_device() {
    let group = Group::start();
    let (trip, trip_token) = group.trip_over_due();
    let held = group
        .host
        .process_request_for_test(
            &instance_pause_as(A, SchedulingPauseMode::QuietOrLift),
            ConnectionId::new(4_371).expect("connection"),
        )
        .expect("the hold's receipt");
    assert_eq!(held.state(), RuntimeReceiptState::Completed, "{held:?}");
    group.end(&trip, &trip_token);
    group.tick();
    assert_eq!(group.probe_state().probes, 0, "the hold owns A");
    assert_eq!(recovery_preparations(&group.host), 0, "no probe ran");
    group.close();
}

/// Workflow #437 G1 beside the amendment: while the device is held for B's unconfirmed close, a
/// self-check claim of A would be refused at once (`device_held_for_member_close`). At A's due
/// time no probe is queued, none is counted as failed and A's interval does not start again: its
/// probe stays due for the hold's end.
#[test]
fn group_probe_h4_a_device_held_for_another_members_unconfirmed_close_holds_the_probe() {
    let group = Group::start();
    let host = &group.host;
    let due = group
        .probe_state()
        .next_probe_unix_ms
        .expect("a next probe");
    host.fence_instance_unconfirmed_for_test(B)
        .expect("fence B for an unconfirmed close");
    group.clock.advance(FIRST_MS);
    group.tick();
    let state = group.probe_state();
    assert_eq!(
        (state.probes, state.next_probe_unix_ms),
        (0, Some(due)),
        "no probe is queued, and A's interval does not start again"
    );
    assert_eq!(group.claims(), (None, Vec::new()), "no probe's claim");
    assert_eq!(records(host, HostCode::InstanceUnavailableProbeFailed), 0);
    assert_eq!(recovery_preparations(host), 0);
    group.close_unchecked();
}
