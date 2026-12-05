// SPDX-License-Identifier: AGPL-3.0-only

// #503 REFRESH-MISS (0.12.136; the coordinator's rulings of 12-05; contracts/scheduling/README.md,
// "Fact refresh", "A key a reading left unknown"), the host's half. On gate_384_d2s4's chain
// fixture (the instance binds the recognition maintenance package and the catalog's task reads a
// key the instance never had, so every evaluation requests the reading), a manual Runtime clock
// and a fake device, the reading is dispatched, admitted and settled as a success that publishes
// nothing, so the key stays unknown. The host hands the scheduler the reading's settled runs from
// its dispatch journal: each one's admission, its end and the keys its recorded reasons requested.
//
// - h1 (rules 1, 2 and 4): after the first such run the key waits the minimum interval from the
//   run's end, not from its dispatch: a millisecond before, the reading is not dispatched and the
//   task waits under `fact_refresh_pending` naming `task_cooldown_active` and that end; at the end
//   it is dispatched again. After the second run in a row the key waits twice the minimum interval
//   from that run's end: the reading's own minimum interval has ended and still nothing is
//   dispatched before it.
// - h2 (rule 3): after two such runs a check of the scheduler workbench that finds a game in use's
//   package files changed starts the count again: the reading is dispatched at its own minimum
//   interval's end, where the two runs would still hold the key back.
//
// No clock is read in this file.

use super::gate_384_d2s4::{
    BUSINESS_TASK, READ_KEY, chain_sources, intent_of, recognition_package,
};
use super::*;
use actingcommand_policy::{FACT_REFRESH_TASK_ID, PolicyEvaluation};
use serde_json::json;

/// The reading's runtime.
const RUN_MS: u64 = 75_000;
/// `scheduling.fact_refresh.min_interval_ms`, shipped.
const MIN_INTERVAL_MS: u64 = 300_000;
const COOLDOWN: &str = "task_cooldown_active";
const PENDING: &str = "fact_refresh_pending";

// ---- The fixture.

/// A host on `root` for the registered instance `registered`, its Runtime clock a manual one at
/// `at`, the instance binding the recognition maintenance package the root holds, the chain
/// catalog active.
fn start(
    root: &TempDir,
    registered: InstanceId,
    at: u64,
) -> (RuntimeHost, Arc<ManualRuntimeClock>) {
    let package = root.path().join("recognition.zip");
    fs::write(&package, recognition_package(false)).expect("write the recognition package");
    let clock = Arc::new(ManualRuntimeClock::new(at, 0));
    let host = RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_recognition_packages(BTreeMap::from([(
                POLICY_INSTANCE_ALIAS.to_owned(),
                package,
            )]))
            .with_config_manifest(day_boundary_off_manifest(&registered)),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            registered,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&chain_sources())
        .expect("activate the chain catalog");
    (host, clock)
}

/// One full policy cycle at `at`, the Runtime clock moved there first.
fn evaluate_at(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    at: u64,
    seed: u64,
) -> PolicyEvaluation {
    advance_manual_clock_to(clock, at);
    host.evaluate_policy_cycle_with_test_inputs(
        &policy_facts(),
        &policy_resources(),
        EvaluationTime {
            unix_ms: at,
            monotonic_ms: at,
        },
        seed,
        PolicyTrigger::Recovery,
    )
    .expect("policy cycle")
    .evaluation
    .expect("a full evaluation")
}

/// Whether `evaluation` dispatches the reading.
fn reads(evaluation: &PolicyEvaluation) -> bool {
    evaluation
        .dispatch_intents
        .iter()
        .any(|intent| intent.task_id == FACT_REFRESH_TASK_ID)
}

/// The reading `evaluation` selected, admitted (the catalog approved first when `approve`) and
/// settled `RUN_MS` later as a success that publishes nothing; its settlement's instant, the run's
/// end.
fn read_nothing(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    evaluation: &PolicyEvaluation,
    approve: bool,
) -> u64 {
    let (refresh, chain) = intent_of(evaluation, FACT_REFRESH_TASK_ID);
    if approve {
        record_policy_approval(host, &refresh);
    }
    let admission = host
        .admit_policy_dispatch(&refresh, &chain, &policy_context(host, &refresh))
        .expect("the reading's admission");
    assert!(
        matches!(admission, PolicyDispatchAdmission::Granted { .. }),
        "the reading is admitted"
    );
    clock.advance(RUN_MS);
    let settled = host
        .record_policy_dispatch_outcome(&refresh.decision_id, &PolicyExecutionInput::Succeeded)
        .expect("the settlement");
    assert!(
        matches!(settled.outcome, PolicyExecutionOutcome::Succeeded { .. }),
        "{settled:?}"
    );
    settled.observed_at_unix_ms
}

/// The value `name` of the `fact_refresh_pending` the catalog's task waits under.
fn pending_value<'a>(
    evaluation: &'a PolicyEvaluation,
    name: &str,
) -> Option<&'a serde_json::Value> {
    evaluation
        .decisions
        .iter()
        .filter(|decision| decision.task_id == BUSINESS_TASK)
        .flat_map(|decision| decision.reasons.iter())
        .find(|reason| reason.outcome.code().as_str() == PENDING)
        .unwrap_or_else(|| panic!("the task waits for the reading: {evaluation:#?}"))
        .outcome
        .value(name)
}

// ---- The tests.

// h1: the key a successful reading left unknown waits the minimum interval from that run's end,
// and twice it after the second such run.
#[test]
fn refresh_miss_h1_a_reading_that_leaves_its_key_unknown_waits_longer_after_each_run() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS);

    let first = evaluate_at(&host, &clock, POLICY_NOW_UNIX_MS, 51);
    let first_end = read_nothing(&host, &clock, &first, true);
    let first_wait = first_end + MIN_INTERVAL_MS;
    let evaluation = evaluate_at(&host, &clock, first_wait - 1, 52);
    assert!(
        !reads(&evaluation),
        "a millisecond before the wait's end: {evaluation:#?}"
    );
    assert_eq!(
        pending_value(&evaluation, "fact_key"),
        Some(&json!(READ_KEY))
    );
    assert_eq!(
        pending_value(&evaluation, "gate_code"),
        Some(&json!(COOLDOWN))
    );
    assert_eq!(
        pending_value(&evaluation, "next_eligible_unix_ms"),
        Some(&json!(first_wait))
    );
    assert_eq!(pending_value(&evaluation, "failure_code"), None);

    let second = evaluate_at(&host, &clock, first_wait, 53);
    let second_end = read_nothing(&host, &clock, &second, false);
    let second_wait = second_end + 2 * MIN_INTERVAL_MS;
    let evaluation = evaluate_at(&host, &clock, second_end + MIN_INTERVAL_MS, 54);
    assert!(
        !reads(&evaluation),
        "past the reading's own minimum interval, inside the key's wait: {evaluation:#?}"
    );
    assert_eq!(
        pending_value(&evaluation, "next_eligible_unix_ms"),
        Some(&json!(second_wait))
    );
    let evaluation = evaluate_at(&host, &clock, second_wait, 55);
    assert!(reads(&evaluation), "at the wait's end: {evaluation:#?}");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// h2: a check that finds the package files changed ends the count of the runs before it.
#[test]
fn refresh_miss_h2_a_check_that_finds_the_package_files_changed_starts_the_count_again() {
    let root = TempDir::new().expect("tempdir");
    let (host, clock) = start(&root, instance_id(), POLICY_NOW_UNIX_MS);

    let first = evaluate_at(&host, &clock, POLICY_NOW_UNIX_MS, 61);
    let first_end = read_nothing(&host, &clock, &first, true);
    let second = evaluate_at(&host, &clock, first_end + MIN_INTERVAL_MS, 62);
    let second_end = read_nothing(&host, &clock, &second, false);
    let evaluation = evaluate_at(&host, &clock, second_end + MIN_INTERVAL_MS, 63);
    assert!(
        !reads(&evaluation),
        "two runs in a row hold the key back: {evaluation:#?}"
    );

    host.note_package_files_changed_for_test()
        .expect("the check's note");
    let evaluation = evaluate_at(&host, &clock, second_end + MIN_INTERVAL_MS + 1, 64);
    assert!(
        reads(&evaluation),
        "the runs before the change count no more: {evaluation:#?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}
