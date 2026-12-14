// SPDX-License-Identifier: AGPL-3.0-only

// LINEAR-AGAIN (contracts/linear-steps.md, "Going again"; contracts/policy-suspension.md, "Immediate
// rerun (R22)", "Which failures accumulate", "A pair whose runs keep failing"; the coordinator's
// rulings A3 and A4 and its test 8, not the owner's words), the host's half: a scheduled run of a
// `linear_steps` package whose every round of `again` comes back to the block's page fails with
// `contained_task_again_rounds_exhausted`. That failure starts no recovery ladder (class `none`),
// does not accumulate toward a pause (its identity's `F` unique), is paced as every failure that
// repeats, and its pair is never rerun at once: three such runs in a row leave the task unpaused and
// dispatched again by its own trigger once its pacing allows, never by `failure_retry_immediate`
// and never held by the no-progress guard. Each round that did not take is a row of the run's task
// diagnostic stream, phase `again`.
//
// The fixture is `gate_373_nav6`'s B43-2 scheduled run (the policy instance alone on the host's
// fake provider, a manual Runtime clock), the provider a fixture simulation as for every scheduled
// run of a `linear_steps` package (`gate_463_u1`, `gate_506_loop`; fix round 1), its package a
// `linear_steps` zip of game `neutral`, server `test`, 2 x 1, the fixture simulation's frame:
// `away` is a red first pixel, which the fake device shows all along, and `home` a blue first pixel
// with a green second one, which it never shows. The one step `go` taps from `away` into `home`
// within 100 ms, the block of `again` (`go` to `go`, at most two rounds, no settle). The catalog is
// the budget fixture's one task (due at every evaluation, no cooldown, an activity window open all
// day) with the recommended `on_failure` of a linear task (a retry, no backoff, an escalation
// threshold of 2). Neutral names only.

use super::gate_373_nav6::{
    B43_TASK, RED, b43_recorded_failure, b43_rerun_time, clock_now, frame, ladder_started, script,
};
use super::*;
use crate::codes::HostCode;
use crate::failure_identity::{FailureIdentity, failure_accumulates};
use actingcommand_contract::outcome::{CodeStr, LadderClass};
use actingcommand_policy::{PolicyCode, PolicyEvaluation};
use serde_json::{Value, json};

const EXHAUSTED: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskAgainRoundsExhausted.as_str();
const NOT_TAKEN: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskAgainRoundNotTaken.as_str();
/// The shipped `scheduling.unavailable_probe.first_interval_ms`: the wait after a second failure
/// in a row.
const FIRST_INTERVAL_MS: u64 = 60_000;

/// The `linear_steps` package of the fixture (above), as a zip.
fn again_package() -> Vec<u8> {
    let space = json!({"width": 2, "height": 1});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.test.again",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 1
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "away",
        "target_page": "home",
        "max_steps": 1,
        "again": {"first": "go", "last": "go", "at_most": 2, "settle_ms": 0},
        "operations": [{
            "id": "go", "from": "away", "to": "home",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "expect_after": {"page_id": "home", "timeout_ms": 100}
        }]
    });
    let colour = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let recognition = json!({
        "schema_version": "0.3",
        "game": "neutral",
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("pixel/first_red", 0, [255, 0, 0]),
            colour("pixel/first_blue", 0, [0, 0, 255]),
            colour("pixel/second_green", 1, [0, 255, 0])
        ]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/away", "required": ["pixel/first_red"], "optional": [],
             "forbidden": []},
            {"id": "neutral/home", "required": ["pixel/first_blue", "pixel/second_green"],
             "optional": [], "forbidden": []}
        ]
    });
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in [
        ("control.json", control),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", recognition),
        ("resources/recognition/neutral.test.pages.json", pages),
    ] {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("zip content");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// The budget fixture's one task with the recommended `on_failure` of a linear task, and room in its
/// budgets for every run of the test.
fn again_sources() -> CatalogSources {
    let mut sources = budget_policy_sources(1);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("the task fixture");
    tasks["tasks"][0]["on_failure"] = json!({
        "action": "pause",
        "retry_limit": 1,
        "retry_backoff_ms": 0,
        "escalation_threshold": 2
    });
    tasks["tasks"][0]["loop_budget"] = json!({
        "daily_limit": 48,
        "window_iteration_limit": 48,
        "max_runtime_ms": 300_000
    });
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    let mut activity: Value =
        serde_json::from_slice(&sources.activity.bytes).expect("the activity fixture");
    activity["profiles"][0]["daily_budget"] = json!(48);
    activity["profiles"][0]["max_window_iterations"] = json!(48);
    sources.activity.bytes = serde_json::to_vec_pretty(&activity).expect("the activity bytes");
    sources
}

/// One full policy cycle at `at`, the Runtime clock moved there first and the capacity sampled
/// there.
fn evaluate_at(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    at: u64,
    seed: u64,
) -> PolicyEvaluation {
    advance_manual_clock_to(clock, at);
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the evaluation time");
    host.evaluate_policy_cycle_with_test_inputs(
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
    .expect("a full evaluation")
}

/// Whether a reason of the task's decisions on the policy instance in `evaluation` has `code`.
fn has_reason(evaluation: &PolicyEvaluation, code: &str) -> bool {
    evaluation
        .decisions
        .iter()
        .filter(|decision| {
            decision.task_id == B43_TASK
                && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
        })
        .flat_map(|decision| decision.reasons.iter())
        .any(|reason| reason.outcome.code().as_str() == code)
}

/// Evaluates at `at` (or at the Runtime clock's time when that is later), admits the task's
/// dispatch and runs it as a scheduled run that fails without poisoning the Runtime, as
/// `gate_373_nav6`'s `b43_failed_scheduled_run` does; with the reason chain the dispatch was
/// admitted on.
fn failed_run(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    request: &ContainedTaskRequest,
    (at, seed): (u64, u64),
) -> (Box<PolicyRunContext>, RuntimeHostError, DecisionReasonChain) {
    let at = at.max(clock_now(clock));
    advance_manual_clock_to(clock, at);
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the admission time");
    let (_, intent, reasons) =
        evaluated_policy_dispatch_at(host, PolicyTrigger::FactsChanged, at, seed);
    assert_eq!(intent.task_id, B43_TASK);
    record_policy_approval(host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &reasons, &policy_context(host, &intent), request)
        .expect("policy admission")
    else {
        panic!("expected one policy run context")
    };
    let error = host
        .run_scheduled_contained_task(&context, request)
        .expect_err("the scheduled run fails");
    assert!(!error.is_fatal(), "{error:?}");
    (context, error, reasons)
}

/// Whether `chain` holds R22's reason, `failure_retry_immediate`.
fn rerun_at_once(chain: &DecisionReasonChain) -> bool {
    chain
        .reasons
        .iter()
        .any(|reason| reason.outcome.is(PolicyCode::FailureRetryImmediate))
}

/// The task diagnostic rows of the phase `again` of the scheduled run `run_id`.
fn again_rows(root: &TempDir, host: &RuntimeHost, run_id: RunId) -> Vec<Value> {
    let mut client = TestClient::connect(host);
    let events = projected_events(
        &mut client,
        EventQuery {
            run_id: Some(run_id),
            ..EventQuery::default()
        },
    );
    let stream = events
        .iter()
        .filter(|event| event.event_type == EventType::ArtifactVerified)
        .flat_map(|event| &event.artifacts)
        .find(|artifact| {
            artifact.kind == ArtifactKind::DiagnosticJson
                && artifact.redaction_state
                    == actingcommand_contract::ArtifactRedactionState::Pending
        })
        .expect("the run's task diagnostic stream");
    let document: Value = serde_json::from_slice(
        &read_projected_verified(root.path(), stream).expect("verified stream bytes"),
    )
    .expect("task diagnostic JSON");
    document["records"]
        .as_array()
        .expect("diagnostic records")
        .iter()
        .filter(|record| record["kind"] == "error" && record["data"]["phase"] == "again")
        .cloned()
        .collect()
}

/// A settled failure of the fixture's run: `contained_task_again_rounds_exhausted`, rerun only (its
/// identity's frame segment the decision's, so no later failure repeats it), the first of its kind
/// in a row, and not pausing the pair.
#[track_caller]
fn assert_rerun_only(failure: &actingcommand_contract::PolicyFailureRecord, case: &str) {
    assert_eq!(
        actingcommand_contract::scheduled_failure_code_str(&failure.outcome).as_str(),
        EXHAUSTED,
        "{case}"
    );
    let identity = failure
        .failure_identity
        .as_deref()
        .and_then(FailureIdentity::parse)
        .unwrap_or_else(|| panic!("{case}: a failure identity: {failure:?}"));
    assert!(!identity.accumulates(), "{case}: rerun only: {identity:?}");
    assert_eq!(failure.consecutive_same_error, 1, "{case}");
    assert_eq!(
        failure.effective_class,
        PolicyFailureClass::Recoverable,
        "{case}"
    );
    assert_eq!(
        failure.disposition,
        PolicyFailureDisposition::RetryScheduled,
        "{case}"
    );
}

// Ruling test 8 (rulings A3 and A4): three scheduled runs in a row whose two rounds of `again` both
// come back to `away` fail with `contained_task_again_rounds_exhausted`, each after one row of the
// phase `again` (`go`, `away`, round 1 of 2). None starts a ladder (class `none`), none accumulates
// toward a pause (each is rerun only, the first of its kind in a row, and the pair is never paused),
// and the pacing counts each one: after the second the pair waits the first interval
// (`instance_task_failure_waiting`, two in a row), after the third it holds three in a row. Neither
// rerun nor the dispatch after the third is R22's (`failure_retry_immediate`): each is the task's
// own trigger, once its backoff and its pacing allow, and none is held by the no-progress guard or
// by a pause.
#[test]
fn again_8_runs_whose_rounds_never_take_start_no_ladder_never_pause_and_are_paced() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    script(&state, |_, _| frame(RED, None));
    let package = again_package();
    let package_path = temp.path().join("again.zip");
    fs::write(&package_path, &package).expect("write the scheduled package");
    let request = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .expect("scheduled request");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&temp)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(procedure_manifest_with_primary(
                &package,
                vec!["after_observation".to_owned()],
            )),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::clone(&state))
                .fixture_simulation(),
        ),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&again_sources())
        .expect("activate the catalog");

    let (first_context, first_error, _) =
        failed_run(&host, &clock, &request, (POLICY_NOW_UNIX_MS, 7));
    assert_eq!(first_error.code(), EXHAUSTED, "{first_error:?}");
    let first = b43_recorded_failure(&host, first_context.run_id());
    assert_rerun_only(&first, "first");
    assert_eq!(
        (
            first.outcome.value("pack_operation_id"),
            first.outcome.value("page_id"),
            first.outcome.value("count"),
            first.outcome.value("limit_count"),
        ),
        (
            Some(&json!("go")),
            Some(&json!("neutral/away")),
            Some(&json!(2)),
            Some(&json!(2)),
        )
    );
    let rows = again_rows(&temp, &host, first_context.run_id());
    let [row] = rows.as_slice() else {
        panic!("one row of the phase again: {rows:?}");
    };
    let outcome = &row["data"]["error"]["outcome"];
    assert_eq!(outcome["code"], NOT_TAKEN, "{row}");
    assert_eq!(
        outcome["values"],
        json!({"pack_operation_id": "go", "page_id": "neutral/away", "count": 1,
               "limit_count": 2}),
        "{row}"
    );

    // Once its backoff has passed, the pair is dispatched by its own trigger, not by R22. The
    // fixture's run is short on the manual clock, and an evaluation inside the policy cadence's
    // cool-down (a second) after the first one is deferred and decides nothing: the second comes a
    // cool-down and a half after the first.
    let second_at = b43_rerun_time(&first, &first_context)
        .max(clock_now(&clock))
        .max(POLICY_NOW_UNIX_MS + 1_500);
    let (second_context, second_error, second_chain) =
        failed_run(&host, &clock, &request, (second_at, 8));
    assert!(!rerun_at_once(&second_chain), "{second_chain:#?}");
    assert_eq!(second_error.code(), EXHAUSTED, "{second_error:?}");
    let second = b43_recorded_failure(&host, second_context.run_id());
    assert_rerun_only(&second, "second");
    assert_ne!(
        second.failure_identity, first.failure_identity,
        "a repeat never carries the first identity"
    );
    let settled = clock_now(&clock);
    let (in_a_row, _, until, set_aside) = host
        .failure_pair_for_test(POLICY_INSTANCE_ALIAS, B43_TASK)
        .expect("the pair")
        .expect("the pair's pacing");
    assert_eq!((in_a_row, set_aside), (2, false));
    // Fix round 1: the wait is the first interval from the second failure's settlement, which came
    // after its admission at `second_at` and by the time its run returned (`settled`); the manual
    // clock moves while the run waits, so no one instant of the two is pinned.
    assert!(
        (second_at + FIRST_INTERVAL_MS..=settled + FIRST_INTERVAL_MS).contains(&until),
        "the first interval's wait from the settlement: {until} not within {} and {}",
        second_at + FIRST_INTERVAL_MS,
        settled + FIRST_INTERVAL_MS
    );
    let waiting = evaluate_at(&host, &clock, settled + 1_000, 9);
    assert!(
        has_reason(&waiting, HostCode::InstanceTaskFailureWaiting.as_str()),
        "the second failure in a row waits: {waiting:#?}"
    );
    assert!(
        !waiting
            .dispatch_intents
            .iter()
            .any(|intent| intent.task_id == B43_TASK),
        "{waiting:#?}"
    );

    let (third_context, third_error, third_chain) =
        failed_run(&host, &clock, &request, (until + 1, 10));
    assert!(!rerun_at_once(&third_chain), "{third_chain:#?}");
    assert_eq!(third_error.code(), EXHAUSTED, "{third_error:?}");
    let third = b43_recorded_failure(&host, third_context.run_id());
    assert_rerun_only(&third, "third");
    let (in_a_row, _, until, set_aside) = host
        .failure_pair_for_test(POLICY_INSTANCE_ALIAS, B43_TASK)
        .expect("the pair")
        .expect("the pair's pacing");
    assert_eq!((in_a_row, set_aside), (3, false));

    // Past the third failure's wait: not paused, not held, dispatched by its own trigger again.
    let after = evaluate_at(&host, &clock, until.max(clock_now(&clock)) + 1, 11);
    for code in [
        "policy_task_paused",
        "policy_no_progress",
        PolicyCode::FailureRetryImmediate.as_str(),
    ] {
        assert!(!has_reason(&after, code), "{code}: {after:#?}");
    }
    assert!(
        after
            .dispatch_intents
            .iter()
            .any(|intent| intent.task_id == B43_TASK
                && intent.instance_id == POLICY_INSTANCE_ALIAS),
        "the pair is dispatched again: {after:#?}"
    );

    let events = host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("ledger events");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");
    assert!(!ladder_started(&events), "no failure starts a ladder");
    assert_eq!(
        actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskAgainRoundsExhausted
            .ladder_class(),
        LadderClass::NotApplicable
    );
    let code = CodeStr::from(
        actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskAgainRoundsExhausted
            .code(),
    );
    for scope in ["prepare", "gate", "pre:0123abcd", "main"] {
        for restart_segment in [false, true] {
            assert!(
                !failure_accumulates(&code, scope, restart_segment),
                "{scope} {restart_segment}"
            );
        }
    }
}
