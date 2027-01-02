// SPDX-License-Identifier: AGPL-3.0-only

//! LADDER-RENEW (`contracts/emulator-control.md`, "Rungs"; `contracts/runtime-outcomes.md`,
//! "Failure scope"): a renewal of a recovery ladder's key is never shorter than the scheduler
//! takes, and one the scheduler refuses ends at most that climb. The Runtime does not latch and
//! every other instance goes on.
//!
//! The case it was found in: on a recheck of the settle gate whose frame shows an entry page of
//! the return-home package, the ladder renews its key to `hold.margin_ms` before the rerun. At its
//! default that is the scheduler's heartbeat bound itself (5 000 ms), which the scheduler refuses
//! as a failure of the whole.
//!
//! The fixture: two instances under the scheduler's shipped bounds, the policy fixture's instance
//! X with its ladder and Y with a direct-run package, on a manual Runtime clock that only the test,
//! the fake's captures and the kernel's waits move. X's scheduled run and its return-home run fail
//! on an unknown screen that keeps moving, and the ladder holds; a claim's TTL shorter than the
//! hold's renewal makes the hold renew the key, so it ends with exactly `hold.margin_ms` left. The
//! screen then shows the entry page and still moves; the probe's waits take 1 000 ms of the key and
//! its last capture `spent_ms` more, so the rerun's renewal is due exactly when `spent_ms` is not 0
//! (`host_claims.renewal_slack_ms` is 1 000).

use super::gate_369s5::direct_run_package;
use super::gate_387_d1c::ladder_manifest;
use super::gate_403::status_fence;
use super::gate_419_iso2::{assert_run_completes, assert_running};
use super::gate_480_pg2b::hold_next_rung_step;
use super::instance_workers::{
    all_events, ladder_end_code, ladder_finished, ladder_setup_with_packages, phases,
    rung_outcomes, wait_for_ladder_end, wait_until,
};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::{
    RecoveryLadderOutcome, RecoveryRung, RecoveryRungOutcome, RuntimeLifecyclePhase, RuntimePayload,
};
use actingcommand_scheduler::SchedulerError;
use actingcommand_scheduler::codes::SchedulerCode;
use serde_json::json;

/// Bounds a broken run only.
const GATE_WAIT: Duration = Duration::from_secs(120);
const Y_ALIAS: &str = "renewal.instance.y";
const PROBE_FRAMES: usize = 3;
const PROBE_INTERVAL_MS: u64 = 500;
const RECHECK_MS: u64 = 40_000;
const CLAIM_TTL_MS: u64 = 40_000;
/// `hold.margin_ms` as shipped: the scheduler's heartbeat bound.
const SHIPPED_MARGIN_MS: u64 = DEFAULT_MAX_CLIENT_HEARTBEAT_INTERVAL_MS;
/// A margin above the heartbeat bound, whose renewal the scheduler takes.
const LONGER_MARGIN_MS: u64 = 8_000;

/// X's ladder holds after its first changing verdict.
struct Holding {
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    x: InstanceId,
    x_state: Arc<FakeState>,
    x_package: String,
    y_package: String,
    _root: TempDir,
}

/// The moving part of X's frame: eight pixels of its second row, outside every page's region, white
/// on every odd capture.
fn moving_row(capture: usize) -> Vec<(usize, [u8; 3])> {
    if capture.is_multiple_of(2) {
        return Vec::new();
    }
    (16..24).map(|index| (index, [248, 248, 248])).collect()
}

fn holding(margin_ms: u64) -> Holding {
    let root = TempDir::new().expect("tempdir");
    let package = neutral_contained_task_package(true);
    let (host_config, request) = ladder_setup_with_packages(root.path(), &package, &package);
    let x_state = Arc::new(FakeState::default());
    x_state
        .physical_task_geometry
        .store(true, Ordering::Release);
    *x_state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(|capture: usize, _inputs: usize| {
            moving_row(capture)
        }));
    let y_state = Arc::new(FakeState::default());
    let y_package = direct_run_package(&root, &y_state);
    // The policy's configured identities are the registered aliases; only X is available to it.
    let mut facts = policy_facts();
    let mut other_identity = facts.instances[0].clone();
    other_identity.instance_id = Y_ALIAS.to_owned();
    other_identity.available = false;
    facts.instances.push(other_identity);
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let x = instance_id();
    let host = RuntimeHost::start(
        host_config
            .with_scheduler(SchedulerConfig::default())
            .with_runtime_clock(clock.clone())
            .with_policy_inputs(PolicyInputSnapshot::new(facts.clone(), policy_resources()))
            .with_config_manifest(ladder_manifest(json!({
                "hold": { "claim_ttl_ms": CLAIM_TTL_MS, "margin_ms": margin_ms },
                "busy": {
                    "poll_ms": 100,
                    "screen": {
                        "probe_frames": PROBE_FRAMES,
                        "probe_interval_ms": PROBE_INTERVAL_MS,
                        "recheck_ms": RECHECK_MS,
                        "max_wait_ms": 100_000,
                    },
                },
            }))),
        Arc::new(FakeProvider::from_entries([
            (POLICY_INSTANCE_ALIAS.to_owned(), x, Arc::clone(&x_state)),
            (Y_ALIAS.to_owned(), instance_id(), y_state),
        ])),
    )
    .expect("runtime host with two instances");
    let context = admit_x(&host, &facts, &request);
    x_state.unknown_capture.store(true, Ordering::Release);
    let failed = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("X's scheduled run fails");
    assert!(!failed.is_fatal(), "{}", failed.code());
    // The hold renews the key after it recorded its verdict and before it waits: until then the
    // clock must not move.
    wait_until("the hold's renewal of the key", || {
        let events = all_events(&host);
        let verdict = phases(&events).into_iter().find_map(|(event, phase)| {
            matches!(phase, RuntimeLifecyclePhase::RecoveryRungFinished { .. })
                .then(|| event.sequence())
        });
        verdict.is_some_and(|verdict| {
            events.iter().any(|event| {
                event.sequence() > verdict
                    && event.event_type() == EventType::LeaseRenewed
                    && event.links().instance_id() == Some(&x)
            })
        })
    });
    assert_eq!(rung_outcomes(&all_events(&host)), [changing()]);
    Holding {
        host,
        clock,
        x,
        x_state,
        x_package: root
            .path()
            .join("physical-scheduled-task.zip")
            .display()
            .to_string(),
        y_package,
        _root: root,
    }
}

/// Admits X's scheduled run. LADDER-FRONT: shared with `gate_ladder_front` (`pub(super)`).
pub(super) fn admit_x(
    host: &RuntimeHost,
    facts: &EvaluationFacts,
    request: &ContainedTaskRequest,
) -> Box<PolicyRunContext> {
    host.activate_policy_catalog(&policy_sources(1))
        .expect("activate policy catalog");
    let cycle = host
        .evaluate_policy_cycle_with_test_inputs(
            facts,
            &policy_resources(),
            EvaluationTime {
                unix_ms: POLICY_NOW_UNIX_MS,
                monotonic_ms: POLICY_NOW_UNIX_MS,
            },
            7,
            PolicyTrigger::FactsChanged,
        )
        .expect("evaluate policy dispatch");
    let evaluation = cycle.evaluation.as_ref().expect("policy evaluation");
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.instance_id == POLICY_INSTANCE_ALIAS)
        .expect("X's dispatch intent")
        .clone();
    let reasons = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("dispatch reason chain")
        .clone();
    record_policy_approval(host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &reasons, &policy_context(host, &intent), request)
        .expect("policy admission")
    else {
        panic!("expected a policy run context")
    };
    context
}

impl Holding {
    /// [`Self::end_hold`], then the climb goes to its end.
    fn recheck(&self, spent_ms: u64, refusal: Option<SchedulerError>) {
        self.end_hold(spent_ms, refusal);
        wait_for_ladder_end(&self.host, POLICY_INSTANCE_ALIAS);
    }

    /// The hold ends: the screen shows the entry page and still moves, and the last capture of the
    /// recheck's probe takes `spent_ms` more and sets `refusal`, when given, for the next renewal.
    fn end_hold(&self, spent_ms: u64, refusal: Option<SchedulerError>) {
        let clock = Arc::clone(&self.clock);
        let next_refusal = self
            .host
            .renewal_refusal_for_test()
            .expect("the renewal's refusal");
        let captures = AtomicUsize::new(0);
        *self.x_state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
            move |capture: usize, _inputs: usize| -> Vec<(usize, [u8; 3])> {
                if captures.fetch_add(1, Ordering::AcqRel) + 1 == PROBE_FRAMES {
                    clock.advance(spent_ms);
                    if let Some(refusal) = &refusal {
                        *next_refusal.lock().expect("the renewal's refusal") =
                            Some(refusal.clone());
                    }
                }
                moving_row(capture)
            },
        ));
        self.x_state.unknown_capture.store(false, Ordering::Release);
        self.x_state
            .transition_capture_after_input
            .store(true, Ordering::Release);
        self.clock.advance(RECHECK_MS);
    }

    /// X's records of `event_type`.
    fn count(&self, event_type: EventType) -> usize {
        all_events(&self.host)
            .iter()
            .filter(|event| {
                event.event_type() == event_type && event.links().instance_id() == Some(&self.x)
            })
            .count()
    }

    /// The return-home rung ran again after the one hold and recovered X, with no refused renewal,
    /// no application stop and no fence, and the Runtime did not latch.
    fn assert_rerun_recovered(&self) {
        let events = all_events(&self.host);
        assert_eq!(
            rung_outcomes(&events),
            [
                changing(),
                (
                    RecoveryRung::ReturnHome,
                    RecoveryRungOutcome::Recovered,
                    None
                ),
            ]
        );
        let (_, ladder_result, rungs_tried) = ladder_finished(&events).expect("the ladder's end");
        assert_eq!(
            (ladder_result, rungs_tried),
            (RecoveryLadderOutcome::Recovered, 1)
        );
        assert_eq!(self.count(EventType::LeaseTransitionFailed), 0);
        assert_eq!(
            self.x_state.application_count.load(Ordering::Acquire),
            0,
            "no application stop"
        );
        assert_eq!(status_fence(&self.host, POLICY_INSTANCE_ALIAS), None);
        assert_running(&self.host);
    }
}

/// The first verdict's rung record.
fn changing() -> (RecoveryRung, RecoveryRungOutcome, Option<String>) {
    (
        RecoveryRung::ReturnHome,
        RecoveryRungOutcome::Failed,
        Some(HostCode::RecoveryRungScreenChanging.as_str().to_owned()),
    )
}

/// The code the ladder end's outcome is caused by.
fn end_cause(finished: &PersistedEvent) -> Option<&str> {
    match finished.payload() {
        EventPayload::Runtime(RuntimePayload::LifecycleObserved(value)) => value
            .outcome()
            .and_then(|outcome| outcome.causes().first())
            .map(|link| link.outcome().code().as_str()),
        _ => None,
    }
}

/// LADDER-RENEW 1: one millisecond below what the slack covers, the rerun's renewal is due to the
/// shipped margin, the heartbeat bound itself. It is made to the shortest time the scheduler takes,
/// a millisecond above that bound (read where the ladder is about to run the package again): the
/// return-home rung runs again and recovers the instance, the Runtime does not latch, and a run of
/// the other instance completes.
#[test]
fn ladder_renew_1_a_due_renewal_to_the_heartbeat_bound_is_made_above_it_and_the_rerun_recovers() {
    let held = holding(SHIPPED_MARGIN_MS);
    let (at_rerun, go) = hold_next_rung_step(&held.host);
    held.end_hold(1, None);
    at_rerun
        .recv_timeout(GATE_WAIT)
        .expect("the ladder is about to run the return-home package again");
    let lease_end = held
        .host
        .active_lease_end_for_test(POLICY_INSTANCE_ALIAS)
        .expect("X's lease")
        .expect("the ladder holds X");
    assert_eq!(
        lease_end - held.clock.monotonic_ms(),
        DEFAULT_MAX_CLIENT_HEARTBEAT_INTERVAL_MS + 1,
        "renewed to the shortest time the scheduler takes"
    );
    go.send(()).expect("the ladder waits for the test");
    wait_for_ladder_end(&held.host, POLICY_INSTANCE_ALIAS);
    held.assert_rerun_recovered();
    assert_run_completes(&held.host, Y_ALIAS, &held.y_package, 5_261);
    held.host.close().expect("close host");
}

/// LADDER-RENEW 2: as before the change. With the time the slack covers left, the rerun needs no
/// renewal under the shipped margin; under a margin above the heartbeat bound, a millisecond less
/// left, the key is renewed once more. Either way the return-home rung runs again and recovers.
#[test]
fn ladder_renew_2_a_key_with_time_left_or_a_longer_margin_reruns_return_home_as_before() {
    let mut renewals = Vec::new();
    for (margin_ms, spent_ms) in [(SHIPPED_MARGIN_MS, 0), (LONGER_MARGIN_MS, 1)] {
        let held = holding(margin_ms);
        held.recheck(spent_ms, None);
        held.assert_rerun_recovered();
        renewals.push(held.count(EventType::LeaseRenewed));
        held.host.close().expect("close host");
    }
    assert_eq!(
        renewals[1],
        renewals[0] + 1,
        "only the due renewal is made: {renewals:?}"
    );
}

/// LADDER-RENEW 3: the due renewal before the rerun, refused by the scheduler with one of its
/// failures of the whole, ends the climb: the refusal is recorded once, the return-home rung is
/// recorded failed with its code and the ladder `exhausted` after one rung, interrupted by it, with
/// no application stop. Nothing is fenced and nothing latched, and a run of the other instance,
/// then one of this one, completes.
#[test]
fn ladder_renew_3_a_renewal_the_scheduler_refuses_ends_only_the_climb() {
    let refused = SchedulerCode::LeaseExpiryOverflow.as_str();
    let held = holding(SHIPPED_MARGIN_MS);
    held.recheck(1, Some(SchedulerError::ExpiryOverflow));
    assert_eq!(held.count(EventType::LeaseTransitionFailed), 1);
    let events = all_events(&held.host);
    assert_eq!(
        rung_outcomes(&events),
        [
            changing(),
            (
                RecoveryRung::ReturnHome,
                RecoveryRungOutcome::Failed,
                Some(refused.to_owned()),
            ),
        ]
    );
    let (finished, ladder_result, rungs_tried) =
        ladder_finished(&events).expect("the ladder's end");
    assert_eq!(
        (ladder_result, rungs_tried),
        (RecoveryLadderOutcome::Exhausted, 1)
    );
    assert_eq!(
        (ladder_end_code(finished), end_cause(finished)),
        (
            Some(HostCode::RecoveryLadderInterrupted.as_str()),
            Some(refused)
        )
    );
    assert_eq!(
        held.x_state.application_count.load(Ordering::Acquire),
        0,
        "no application stop"
    );
    assert_eq!(status_fence(&held.host, POLICY_INSTANCE_ALIAS), None);
    assert_running(&held.host);
    assert_run_completes(&held.host, Y_ALIAS, &held.y_package, 5_262);
    assert_run_completes(&held.host, POLICY_INSTANCE_ALIAS, &held.x_package, 5_264);
    assert_running(&held.host);
    held.host.close().expect("close host");
}

/// LADDER-RENEW 4: the same refusal at the renewal right before the rerun's own run fails the
/// return-home rung with its code, and the climb goes on to the next rung: the application is
/// restarted and its startup package recovers the instance. The Runtime does not latch, and a run
/// of the other instance completes.
#[test]
fn ladder_renew_4_a_refused_renewal_of_a_rungs_run_fails_that_rung_and_the_climb_goes_on() {
    let held = holding(SHIPPED_MARGIN_MS);
    held.recheck(0, Some(SchedulerError::ExpiryOverflow));
    let events = all_events(&held.host);
    assert_eq!(
        rung_outcomes(&events),
        [
            changing(),
            (
                RecoveryRung::ReturnHome,
                RecoveryRungOutcome::Failed,
                Some(SchedulerCode::LeaseExpiryOverflow.as_str().to_owned()),
            ),
            (
                RecoveryRung::ApplicationRestart,
                RecoveryRungOutcome::Recovered,
                None
            ),
        ]
    );
    let (_, ladder_result, rungs_tried) = ladder_finished(&events).expect("the ladder's end");
    assert_eq!(
        (ladder_result, rungs_tried),
        (RecoveryLadderOutcome::Recovered, 2)
    );
    assert_eq!(held.count(EventType::LeaseTransitionFailed), 1);
    assert_eq!(status_fence(&held.host, POLICY_INSTANCE_ALIAS), None);
    assert_running(&held.host);
    assert_run_completes(&held.host, Y_ALIAS, &held.y_package, 5_263);
    held.host.close().expect("close host");
}
