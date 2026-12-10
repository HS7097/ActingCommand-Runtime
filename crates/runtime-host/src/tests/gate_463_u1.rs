// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #463 U1 (register §1.372; contracts/linear-steps.md, "Failure codes";
// contracts/policy-suspension.md, "A failure that pauses at its first occurrence"; coordinator work
// order `rd-1114/brief-463-u1-unrecorded-screen.md`), the host's half: a linear step that meets a
// screen its package never recorded, unknown and still for the whole closing decision, ends the run
// with `contained_task_linear_unrecorded_screen`. The run's terminal and receipt name the frame of its
// `Failure` pin (`artifact_id`). A scheduled run that fails so pauses its pair (catalog task,
// instance) at once, whatever its `on_failure`, with no rerun; a changed package lifts the pause;
// another pair of the instance is dispatched as before; a direct run pauses nothing. Fix round 1:
// a step that declares no retry reaches the code through its closing decision, and the frame of
// the run's `Failure` pin is named the same way. Fix round 2 (`rd-1114/brief-1715-fix2.md`): only
// the closing decision raises the code, after a retry decision too; a run the host starts itself
// (a startup package with an entry page) never raises it; a scheduled run whose admitted runtime
// budget has less time left than the closing bound makes no closing decision, so its failure is
// neither rewritten nor renamed; and the code's class really admits one ladder, the pair staying
// paused.
//
// The package is a `linear_steps` source package of game `neutral`, server `test`, 2 x 1: one tap
// `open` from `home` (first pixel red, as the fake device shows it) to `list` (first pixel blue),
// expected within 200 ms and attempted twice, 10 ms apart; the retry decision and the closing
// decision each wait the step timeout of 600 ms, a frame every 50 ms. After the tap the device
// shows a black first pixel (a
// screen of neither page, unchanged frame after frame), or keeps `home` (the tap swallowed). The
// fixture catalog's one task `fixture.observe` runs it on `fixture-instance-a`, on the test's
// manual clock (test plan E-3: the kernel waits on it, a capture spends no time).

use super::instance_workers::{all_events, phases, wait_for_ladder_end};
use super::*;
use crate::failure_identity::FailureIdentity;
use serde_json::{Value, json};

const UNRECORDED_SCREEN: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskLinearUnrecordedScreen
        .as_str();
const CONFIRMATION_FAILED: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::PageConfirmationFailed.as_str();
// The fixture catalog's one task, its procedure, and the task this file adds beside it.
const TASK: &str = "fixture.observe";
const PROCEDURE: &str = "procedure.observe";
const OTHER_TASK: &str = "fixture.other";
// The trigger's next hourly clock occurrence after the first run (the clock predicate's local
// interval, anchored at 0, has an occurrence at POLICY_NOW_UNIX_MS).
const NEXT_OCCURRENCE_UNIX_MS: u64 = POLICY_NOW_UNIX_MS + 3_600_000;
// The default least time between two lift-check measurements of one package.
const LIFT_INTERVAL_MS: u64 = 60_000;

// What the device shows after the tap.
#[derive(Debug, Clone, Copy)]
enum AfterTap {
    // A black first pixel on every frame: neither `list` nor `home`, unchanged.
    Unrecorded,
    // `home` on every frame: the tap is swallowed.
    OwnPage,
    // Fix round 3: `list` (a blue first pixel) on every frame: the step is confirmed.
    Reached,
}

// Writes the package as a source package directory at `directory`, its taps
// `retry_interval_ms` apart (another value is other content).
fn write_package(directory: &Path, retry_interval_ms: u64) {
    write_package_with(directory, Some(retry_interval_ms));
}

// Fix round 1: the same package, its tap attempted twice `retry_interval_ms` apart, or, without
// one, declaring no retry.
fn write_package_with(directory: &Path, retry_interval_ms: Option<u64>) {
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.u1.open",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 2, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 50,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 1
    });
    let probe = |id: &str, expected: [u8; 3]| {
        json!({"id": id,
               "region": {"mode": "rect", "rect": {"x": 0, "y": 0, "width": 1, "height": 1}},
               "expected": expected})
    };
    let mut operation = json!({
        "id": "open",
        "from": "home",
        "to": "list",
        "click": {"kind": "point", "x": 1, "y": 0},
        "unguarded_trusted_coordinate": true,
        "expect_after": {"page_id": "list", "timeout_ms": 200}
    });
    if let Some(retry_interval_ms) = retry_interval_ms {
        operation["retryable"] = json!(true);
        operation["max_attempts"] = json!(2);
        operation["retry_interval_ms"] = json!(retry_interval_ms);
    }
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "locale": "en-US",
        "goal": "U1 fixture",
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"template_threshold": 0.9, "color_max_distance": 0.0},
        "color_probes": [probe("first_red", [255, 0, 0]), probe("first_blue", [0, 0, 255])],
        "page_rules": {
            "home": {"required": ["first_red"]},
            "list": {"required": ["first_blue"]}
        },
        "entry_page": "home",
        "target_page": "list",
        "max_steps": 1,
        "operations": [operation]
    });
    for (path, value) in [
        ("control.json", control),
        (
            "resources/operations/resources.json",
            json!({"schema_version": "1.0", "resources": [], "resource_count": 0}),
        ),
        ("resources/operations/task/task.json", task),
    ] {
        let path = directory.join(path);
        fs::create_dir_all(path.parent().expect("package file parent")).expect("package dir");
        fs::write(
            path,
            serde_json::to_vec_pretty(&value).expect("package JSON"),
        )
        .expect("write package file");
    }
}

// The fake device: after the tap, the screen `after`.
fn device(after: AfterTap) -> Arc<FakeState> {
    let state = Arc::new(FakeState::default());
    let first_pixel = match after {
        AfterTap::Unrecorded => Some([0_u8, 0, 0]),
        AfterTap::OwnPage => None,
        AfterTap::Reached => Some([0_u8, 0, 255]),
    };
    if let Some(first_pixel) = first_pixel {
        *state.pixel_script.lock().expect("pixel script") =
            Some(Arc::new(move |_: usize, inputs: usize| {
                if inputs == 0 {
                    Vec::<(usize, [u8; 3])>::new()
                } else {
                    vec![(0_usize, first_pixel)]
                }
            }));
    }
    state
}

// The fixture manifest with the task's procedure bound at `package`, as actingd binds a scheduled
// procedure (`scheduled_execution.package_path`), so a lift check can measure it.
fn manifest_at(package: &Path) -> ProcedureManifest {
    ProcedureManifest::new([PROCEDURE, "procedure.observe-b", "procedure.detect"].map(
        |procedure_ref| {
            let binding = ProcedureBinding::new(
                procedure_ref,
                "operation.observe",
                vec!["after_observation".to_owned()],
            )
            .expect("procedure binding");
            if procedure_ref == PROCEDURE {
                binding.with_package_path(package.to_string_lossy())
            } else {
                binding
            }
        },
    ))
    .expect("procedure manifest")
}

// A host on the test's clock with the task's procedure bound at `package` and the instance's
// fake device `state`, a fixture simulation for a scheduled run.
fn start(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    package: &Path,
    state: &Arc<FakeState>,
) -> RuntimeHost {
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(manifest_at(package)),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::clone(state))
                .fixture_simulation(),
        ),
    )
    .expect("runtime host")
}

// The recommended `on_failure` of a linear task (contracts/policy-suspension.md, "Catalog").
fn recommended() -> Value {
    json!({"action": "pause", "retry_limit": 1, "retry_backoff_ms": 0, "escalation_threshold": 2})
}

// `on_failure` `continue` with no retry.
fn continue_without_retry() -> Value {
    json!({"action": "continue", "retry_limit": 0, "retry_backoff_ms": 0, "escalation_threshold": 3})
}

// The fixture catalog, its task's `on_failure` replaced by `on_failure` when given, and, with
// `other`, a second task of the same instance whose priority is lower, bound to the procedure no
// package is located for.
fn sources(on_failure: Option<Value>, other: bool) -> CatalogSources {
    let mut sources = policy_sources(1);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("policy tasks");
    if let Some(on_failure) = on_failure {
        tasks["tasks"][0]["on_failure"] = on_failure;
    }
    if other {
        let mut second = tasks["tasks"][0].clone();
        second["id"] = json!(OTHER_TASK);
        second["procedure_ref"] = json!("procedure.observe-b");
        second["priority"] = json!(50);
        second["produces"] = json!([]);
        second["instance_overrides"] = json!([]);
        tasks["tasks"]
            .as_array_mut()
            .expect("the tasks array")
            .push(second);
    }
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("policy task bytes");
    sources
}

// Evaluates at `at` (the Runtime clock moved there first), admits the task's dispatch and runs it
// as a scheduled run that fails without poisoning the Runtime.
fn failed_scheduled_run(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    request: &ContainedTaskRequest,
    at: u64,
    seed: u64,
) -> (Box<PolicyRunContext>, RuntimeHostError) {
    advance_manual_clock_to(clock, at);
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the admission time");
    let (_, intent, reasons) =
        evaluated_policy_dispatch_at(host, PolicyTrigger::FactsChanged, at, seed);
    assert_eq!(intent.task_id, TASK);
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
    (context, error)
}

// The failure the policy execution record of `run_id` settled.
fn recorded_failure(
    host: &RuntimeHost,
    run_id: RunId,
) -> actingcommand_contract::PolicyFailureRecord {
    let mut client = TestClient::connect(host);
    let events = projected_events(
        &mut client,
        EventQuery {
            run_id: Some(run_id),
            ..EventQuery::default()
        },
    );
    drop(client);
    events
        .iter()
        .find_map(|event| match &event.payload {
            ProjectionPayload::Full(payload) => match payload.as_ref() {
                EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload)) => {
                    match payload.policy_result() {
                        PolicyExecutionOutcome::Failed { failure } => Some(failure.clone()),
                        PolicyExecutionOutcome::Succeeded { .. }
                        | PolicyExecutionOutcome::Stopped { .. } => None,
                    }
                }
                _ => None,
            },
            _ => None,
        })
        .expect("the failed execution record")
}

// What one evaluation decided: the tasks it dispatched on the instance, and whether a pause kept
// the task's pair.
struct Evaluated {
    dispatched: Vec<String>,
    paused: bool,
}

// Whether a pause kept the task's pair in `cycle`.
fn task_paused(cycle: &PolicyCycle) -> bool {
    cycle
        .evaluation
        .as_ref()
        .expect("an evaluation")
        .decisions
        .iter()
        .filter(|decision| {
            decision.task_id == TASK
                && decision.instance_id.as_deref() == Some(POLICY_INSTANCE_ALIAS)
        })
        .flat_map(|decision| decision.reasons.iter())
        .any(|reason| reason.outcome.code().as_str() == "policy_task_paused")
}

// Evaluates at `at` (the Runtime clock moved there first).
fn evaluate(host: &RuntimeHost, clock: &ManualRuntimeClock, at: u64, seed: u64) -> Evaluated {
    advance_manual_clock_to(clock, at);
    let cycle = host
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
        .expect("evaluate the policy");
    let paused = task_paused(&cycle);
    let dispatched = cycle
        .evaluation
        .as_ref()
        .expect("an evaluation")
        .dispatch_intents
        .iter()
        .filter(|intent| intent.instance_id == POLICY_INSTANCE_ALIAS)
        .map(|intent| intent.task_id.clone())
        .collect();
    Evaluated { dispatched, paused }
}

// Pauses its pair at once: under `on_failure` `continue` with no retry and under the recommended
// value, the run that meets the unrecorded screen fails with the new code, and its settlement
// pauses the pair (`paused_task`, class severe) with no retry time, writing a failure identity as
// an accumulating failure does (its error frame, not its decision); the pair is kept paused when it
// is due again. The swallowed tap in the same fixture fails with `page_confirmation_failed` and
// follows `on_failure` as before: `continue` with no retry, a retry scheduled under the
// recommended value.
#[test]
fn u1_a_scheduled_run_on_an_unrecorded_screen_pauses_its_pair_at_once() {
    for (case, on_failure, own_page_disposition) in [
        (
            "continue without retry",
            continue_without_retry(),
            PolicyFailureDisposition::Continue,
        ),
        (
            "the recommended value",
            recommended(),
            PolicyFailureDisposition::RetryScheduled,
        ),
    ] {
        let root = TempDir::new().expect("tempdir");
        let package = root.path().join("u1-open");
        write_package(&package, 10);
        let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
            .expect("contained task request");

        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let state = device(AfterTap::Unrecorded);
        let host = start(&root, &clock, &package, &state);
        host.activate_policy_catalog(&sources(Some(on_failure.clone()), false))
            .expect("activate policy catalog");
        let (context, error) = failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);
        assert_eq!(error.code(), UNRECORDED_SCREEN, "{case}");
        assert_eq!(state.input_count.load(Ordering::Acquire), 1, "{case}");
        let failure = recorded_failure(&host, context.run_id());
        assert_eq!(
            failure.disposition,
            PolicyFailureDisposition::PausedTask,
            "{case}"
        );
        assert_eq!(failure.retry_at_unix_ms, None, "{case}: no rerun");
        assert_eq!(failure.consecutive_same_error, 1, "{case}");
        assert_eq!(failure.original_class, PolicyFailureClass::Severe, "{case}");
        assert_eq!(
            failure.effective_class,
            PolicyFailureClass::Severe,
            "{case}"
        );
        let identity = failure
            .failure_identity
            .as_deref()
            .and_then(FailureIdentity::parse)
            .unwrap_or_else(|| panic!("{case}: a failure identity: {failure:?}"));
        assert_eq!(identity.base, UNRECORDED_SCREEN, "{case}");
        assert!(identity.accumulates(), "{case}: {identity:?}");
        let due = evaluate(&host, &clock, NEXT_OCCURRENCE_UNIX_MS, 31);
        assert!(due.paused, "{case}: the pause keeps the pair");
        assert!(due.dispatched.is_empty(), "{case}: {:?}", due.dispatched);
        host.close().expect("close runtime host");

        let root = TempDir::new().expect("tempdir");
        let package = root.path().join("u1-open");
        write_package(&package, 10);
        let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
            .expect("contained task request");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let state = device(AfterTap::OwnPage);
        let host = start(&root, &clock, &package, &state);
        host.activate_policy_catalog(&sources(Some(on_failure), false))
            .expect("activate policy catalog");
        let (context, error) = failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);
        assert_eq!(error.code(), CONFIRMATION_FAILED, "{case}");
        assert_eq!(state.input_count.load(Ordering::Acquire), 2, "{case}");
        let failure = recorded_failure(&host, context.run_id());
        assert_eq!(failure.disposition, own_page_disposition, "{case}");
        assert_eq!(
            failure.original_class,
            PolicyFailureClass::Recoverable,
            "{case}"
        );
        assert_eq!(failure.consecutive_same_error, 1, "{case}");
        host.close().expect("close runtime host");
    }
}

// Nothing else is affected: with a second task of the same instance in the catalog (its priority
// lower, so the first run is the paused task's), the first due evaluation after the pause keeps
// the paused pair and dispatches the other task on the instance, whose admission the instance
// grants (it is neither paused nor fenced) and which then settles; the next due evaluation keeps
// the pair paused and dispatches the other task again.
#[test]
fn u1_another_pair_of_the_instance_is_dispatched_while_the_pair_is_paused() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open");
    write_package(&package, 10);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let state = device(AfterTap::Unrecorded);
    let host = start(&root, &clock, &package, &state);
    host.activate_policy_catalog(&sources(None, true))
        .expect("activate policy catalog");
    let (context, error) = failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);
    assert_eq!(error.code(), UNRECORDED_SCREEN);
    assert_eq!(
        recorded_failure(&host, context.run_id()).disposition,
        PolicyFailureDisposition::PausedTask
    );

    advance_manual_clock_to(&clock, NEXT_OCCURRENCE_UNIX_MS);
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the admission time");
    let (cycle, intent, reasons) = evaluated_policy_dispatch_at(
        &host,
        PolicyTrigger::FactsChanged,
        NEXT_OCCURRENCE_UNIX_MS,
        41,
    );
    assert!(task_paused(&cycle), "the pause keeps the pair");
    assert_eq!(intent.task_id, OTHER_TASK);
    assert_eq!(intent.instance_id, POLICY_INSTANCE_ALIAS);
    let PolicyDispatchAdmission::Granted { .. } = host
        .admit_policy_dispatch(&intent, &reasons, &policy_context(&host, &intent))
        .expect("the other task's admission")
    else {
        panic!("the instance grants the other task's dispatch")
    };
    host.complete_policy_dispatch(&intent.decision_id)
        .expect("the other task's dispatch settles");

    let next = evaluate(&host, &clock, NEXT_OCCURRENCE_UNIX_MS + 3_600_000, 42);
    assert!(next.paused, "the pause still keeps the pair");
    assert_eq!(next.dispatched, [OTHER_TASK]);
    host.close().expect("close runtime host");
}

// Lift: the pause keeps the pair when it is due again, and the package changed in place lifts it
// at the first due evaluation after the lift check's interval.
#[test]
fn u1_a_changed_package_lifts_the_pause() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open");
    write_package(&package, 10);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let state = device(AfterTap::Unrecorded);
    let host = start(&root, &clock, &package, &state);
    host.activate_policy_catalog(&sources(Some(recommended()), false))
        .expect("activate policy catalog");
    let (_, error) = failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);
    assert_eq!(error.code(), UNRECORDED_SCREEN);

    let unchanged = evaluate(&host, &clock, NEXT_OCCURRENCE_UNIX_MS, 51);
    assert!(unchanged.paused, "the package is unchanged");
    assert!(
        unchanged.dispatched.is_empty(),
        "{:?}",
        unchanged.dispatched
    );
    write_package(&package, 20);
    let changed = evaluate(
        &host,
        &clock,
        NEXT_OCCURRENCE_UNIX_MS + LIFT_INTERVAL_MS + 2_000,
        52,
    );
    assert!(!changed.paused, "the package changed");
    assert_eq!(changed.dispatched, [TASK]);
    host.close().expect("close runtime host");
}

// Raised, and a direct run: the run of the package on the instance, sent as `actingctl task-run`
// sends it, ends Failed with the new code after one tap. Its terminal and its receipt carry the
// kernel's values (the operation, the pages its retry decision awaited, the gate first and the
// step's own page last, its attempts) and `artifact_id`, the frame of the run's one `Failure` pin.
// The direct run pauses nothing: the task bound to the package is dispatched at its next due
// evaluation.
#[test]
fn u1_a_direct_run_names_the_pinned_frame_and_pauses_nothing() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open");
    write_package(&package, 10);
    let state = device(AfterTap::Unrecorded);
    // A direct run needs a device instance whose display is observed (Workflow #392 DA-A).
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(manifest_at(&package)),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &ids,
        RuntimeOperation::run_contained_task(
            POLICY_INSTANCE_ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.to_string_lossy().into_owned())
                .expect("task request"),
        ),
    );
    let receipt = host
        .process_request_for_test(&run, ConnectionId::new(463).expect("connection"))
        .expect("run receipt");
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        1,
        "no input after the decision"
    );

    let events = all_events(&host);
    let failure_frames = events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Capture(CapturePayload::SummaryCommitted(summary)) => Some(summary),
            _ => None,
        })
        .flat_map(|summary| summary.summary().pinned())
        .filter(|pin| pin.reason() == PinnedFrameReason::Failure)
        .filter_map(|pin| pin.artifact())
        .map(|artifact| serde_json::to_value(artifact.artifact_id).expect("artifact id"))
        .collect::<Vec<_>>();
    let [failure_frame] = failure_frames.as_slice() else {
        panic!("one Failure pin with its frame: {failure_frames:?}");
    };
    let terminals = events
        .iter()
        .filter(|event| event.event_type() == EventType::TaskFailed)
        .filter_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::TerminalCommitted {
                    outcome: Some(outcome),
                    ..
                } => Some(outcome.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();
    let [terminal] = terminals.as_slice() else {
        panic!("one failed terminal with its outcome: {terminals:?}");
    };
    for (carrier, outcome) in [("terminal", terminal), ("receipt", receipt.outcome())] {
        assert_eq!(outcome.code().as_str(), UNRECORDED_SCREEN, "{carrier}");
        let value = |key: &str| outcome.value(key).cloned();
        assert_eq!(value("pack_operation_id"), Some(json!("open")), "{carrier}");
        assert_eq!(
            value("page_ids"),
            Some(json!(["neutral/list", "neutral/home"])),
            "{carrier}"
        );
        assert_eq!(value("attempts"), Some(json!(1)), "{carrier}");
        assert_eq!(
            value("artifact_id").as_ref(),
            Some(failure_frame),
            "{carrier}"
        );
    }
    assert!(
        !events
            .iter()
            .any(|event| event.event_type() == EventType::PolicyExecutionRecorded),
        "a direct run settles no policy execution"
    );

    host.activate_policy_catalog(&sources(Some(recommended()), false))
        .expect("activate policy catalog");
    let due = evaluate(&host, &clock, NEXT_OCCURRENCE_UNIX_MS, 61);
    assert!(!due.paused, "nothing pauses the pair");
    assert_eq!(due.dispatched, [TASK]);
    host.close().expect("close runtime host");
}

// Fix round 1 (the coordinator's ruling on board #463; contracts/linear-steps.md, "Retries"): the
// same package whose tap declares no retry, run directly on the device instance. After the tap
// the device shows the screen of neither page; the arrival runs out and the step's closing
// decision, on `list` and then `home`, sees neither page on a settled screen: the run ends Failed
// with the new code after one tap, and its terminal and its receipt carry the kernel's values (the
// operation, the pages the closing decision awaited, the arrival's page first and the step's own
// page last, one attempt) and `artifact_id`, the frame of the run's one `Failure` pin.
#[test]
fn u1_a_step_without_a_retry_names_the_pinned_frame_of_its_closing_decision() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open-once");
    write_package_with(&package, None);
    let state = device(AfterTap::Unrecorded);
    // A direct run needs a device instance whose display is observed (Workflow #392 DA-A).
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock)
            .with_procedure_manifest(manifest_at(&package)),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &ids,
        RuntimeOperation::run_contained_task(
            POLICY_INSTANCE_ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.to_string_lossy().into_owned())
                .expect("task request"),
        ),
    );
    let receipt = host
        .process_request_for_test(&run, ConnectionId::new(463).expect("connection"))
        .expect("run receipt");
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        1,
        "the closing decision taps nothing"
    );

    let events = all_events(&host);
    let failure_frames = events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Capture(CapturePayload::SummaryCommitted(summary)) => Some(summary),
            _ => None,
        })
        .flat_map(|summary| summary.summary().pinned())
        .filter(|pin| pin.reason() == PinnedFrameReason::Failure)
        .filter_map(|pin| pin.artifact())
        .map(|artifact| serde_json::to_value(artifact.artifact_id).expect("artifact id"))
        .collect::<Vec<_>>();
    let [failure_frame] = failure_frames.as_slice() else {
        panic!("one Failure pin with its frame: {failure_frames:?}");
    };
    let terminals = events
        .iter()
        .filter(|event| event.event_type() == EventType::TaskFailed)
        .filter_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::TerminalCommitted {
                    outcome: Some(outcome),
                    ..
                } => Some(outcome.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();
    let [terminal] = terminals.as_slice() else {
        panic!("one failed terminal with its outcome: {terminals:?}");
    };
    for (carrier, outcome) in [("terminal", terminal), ("receipt", receipt.outcome())] {
        assert_eq!(outcome.code().as_str(), UNRECORDED_SCREEN, "{carrier}");
        let value = |key: &str| outcome.value(key).cloned();
        assert_eq!(value("pack_operation_id"), Some(json!("open")), "{carrier}");
        assert_eq!(
            value("page_ids"),
            Some(json!(["neutral/list", "neutral/home"])),
            "{carrier}"
        );
        assert_eq!(value("attempts"), Some(json!(1)), "{carrier}");
        assert_eq!(
            value("artifact_id").as_ref(),
            Some(failure_frame),
            "{carrier}"
        );
    }
    host.close().expect("close runtime host");
}

// Fix round 2 (rule 5): the package whose tap declares no retry is the instance's startup package,
// a run the host starts itself; its entry page `home` sends it through the entry check and then
// the kernel's ordinary run. Run on a key the test holds, as a granted startup claim runs it, on
// the screen of neither page after the tap: it fails `page_confirmation_failed`, never the new
// code, after one tap; and nothing is paused: the task bound to the package is dispatched at its
// next due evaluation.
#[test]
fn u1_a_startup_package_with_an_entry_page_never_gets_the_code_and_pauses_nothing() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open-once");
    write_package_with(&package, None);
    let startup =
        ContainedTaskRequest::new(package.to_string_lossy().into_owned()).expect("startup package");
    let state = device(AfterTap::Unrecorded);
    // A run on a device instance whose display is observed (Workflow #392 DA-A).
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(manifest_at(&package))
            .with_startup_packages(std::collections::BTreeMap::from([(
                POLICY_INSTANCE_ALIAS.to_owned(),
                startup,
            )])),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let acquire = runtime_request(
        &ids,
        RuntimeOperation::acquire_lease(
            POLICY_INSTANCE_ALIAS,
            ids.mint_holder_id().expect("holder"),
        ),
    );
    let connection = ConnectionId::new(465).expect("connection");
    let granted = host
        .process_request_for_test(&acquire, connection)
        .expect("the key's receipt");
    let Some(RuntimeResult::LeaseGranted { token }) = granted.result() else {
        panic!("the key: {granted:?}");
    };
    let token = token.clone();
    let ended = host
        .run_startup_package_on_key_for_test(POLICY_INSTANCE_ALIAS, acquire, token, connection)
        .expect("no Runtime failure");
    assert_eq!(ended, Err(CONFIRMATION_FAILED));
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);
    assert!(
        !all_events(&host)
            .iter()
            .any(|event| event.event_type() == EventType::PolicyExecutionRecorded),
        "a startup package settles no policy execution"
    );

    host.activate_policy_catalog(&sources(Some(recommended()), false))
        .expect("activate policy catalog");
    let due = evaluate(&host, &clock, NEXT_OCCURRENCE_UNIX_MS, 81);
    assert!(!due.paused, "nothing pauses the pair");
    assert_eq!(due.dispatched, [TASK]);
    host.close().expect("close runtime host");
}

// Fix round 2 (rule 6): the task's admitted runtime budget is 1 300 ms, its expected duration
// 1 300 ms, so the run may take 1 300 ms of its own time. The scheduled run on the screen of
// neither page spends 200 ms on its arrival, 10 ms on its retry delay and 600 ms on its retry
// decision; the 490 ms its budget has left are less than twice the closing decision's bound of
// 600 ms (fix round 3: 1 200 ms), so no closing decision is made: the run fails
// `page_confirmation_failed` after one tap, and its
// settlement records that code (neither the new code nor `policy_runtime_budget_exceeded`), class
// recoverable, and follows `on_failure` (`continue`).
#[test]
fn u1_a_scheduled_run_whose_budget_ends_before_the_closing_bound_keeps_its_failure() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open");
    write_package(&package, 10);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let state = device(AfterTap::Unrecorded);
    let host = start(&root, &clock, &package, &state);
    let mut catalog = sources(Some(continue_without_retry()), false);
    let mut tasks: Value = serde_json::from_slice(&catalog.tasks.bytes).expect("policy tasks");
    tasks["tasks"][0]["expected_duration_ms"] = json!(1_300);
    tasks["tasks"][0]["loop_budget"]["max_runtime_ms"] = json!(1_300);
    catalog.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("policy task bytes");
    host.activate_policy_catalog(&catalog)
        .expect("activate policy catalog");
    let (context, error) = failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);
    assert_eq!(error.code(), CONFIRMATION_FAILED);
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);
    let failure = recorded_failure(&host, context.run_id());
    assert_eq!(failure.outcome.code().as_str(), CONFIRMATION_FAILED);
    assert_eq!(failure.original_class, PolicyFailureClass::Recoverable);
    assert_eq!(failure.disposition, PolicyFailureDisposition::Continue);
    host.close().expect("close runtime host");
}

// Fix round 3 (item 4; `rd-1114/brief-1715-fix3.md`): a scheduled run that cannot read where its
// admitted runtime budget ends (the fixture task's budget of 300 000 ms, the read made to fail once)
// goes on as it would without that read, poisoned by nothing, and makes no closing decision. With
// `list` after the tap it succeeds after one tap, and its settlement records the success. On the
// screen of neither page, unchanged, where a run that reads its budget's end gets the new code
// (above), it fails `page_confirmation_failed` after one tap, not fatal, unclassified: its
// settlement records that code, class recoverable, disposition `continue`, and pauses nothing.
#[test]
fn u1_a_scheduled_run_whose_budget_end_cannot_be_read_ends_as_without_the_closing_decision() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open");
    write_package(&package, 10);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let state = device(AfterTap::Reached);
    let host = start(&root, &clock, &package, &state);
    host.activate_policy_catalog(&sources(Some(continue_without_retry()), false))
        .expect("activate policy catalog");
    host.fail_next_policy_run_budget_end_for_test()
        .expect("fail the next budget end read");
    advance_manual_clock_to(&clock, POLICY_NOW_UNIX_MS);
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the admission time");
    let (_, intent, reasons) =
        evaluated_policy_dispatch_at(&host, PolicyTrigger::FactsChanged, POLICY_NOW_UNIX_MS, 7);
    assert_eq!(intent.task_id, TASK);
    record_policy_approval(&host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(
            &intent,
            &reasons,
            &policy_context(&host, &intent),
            &request,
        )
        .expect("policy admission")
    else {
        panic!("expected one policy run context")
    };
    let receipt = host
        .run_scheduled_contained_task(&context, &request)
        .expect("the scheduled run succeeds");
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);
    let (settled, _) = host
        .complete_scheduled_policy_run(&context, &receipt)
        .expect("the run settles");
    assert!(
        matches!(settled.outcome, PolicyExecutionOutcome::Succeeded { .. }),
        "{:?}",
        settled.outcome
    );
    host.close().expect("close runtime host");

    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open");
    write_package(&package, 10);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let state = device(AfterTap::Unrecorded);
    let host = start(&root, &clock, &package, &state);
    host.activate_policy_catalog(&sources(Some(continue_without_retry()), false))
        .expect("activate policy catalog");
    host.fail_next_policy_run_budget_end_for_test()
        .expect("fail the next budget end read");
    let (context, error) = failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);
    assert_eq!(error.code(), CONFIRMATION_FAILED);
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);
    let failure = recorded_failure(&host, context.run_id());
    assert_eq!(failure.outcome.code().as_str(), CONFIRMATION_FAILED);
    assert_eq!(failure.original_class, PolicyFailureClass::Recoverable);
    assert_eq!(failure.disposition, PolicyFailureDisposition::Continue);
    host.close().expect("close runtime host");
}

// Fix round 2 (the review: the ladder for the new code had no test): a scheduled run on a device
// instance meets the screen of neither page and fails with the new code. Its class
// `pack_logic_mismatch` admits one ladder at the task stage by the default item `pack_logic`,
// naming the code; the pair is paused at once and, after the ladder's end, is not dispatched at its
// next due evaluation.
#[test]
fn u1_the_new_code_admits_one_ladder_by_its_class_and_the_paused_pair_is_not_dispatched() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open");
    write_package(&package, 10);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let state = device(AfterTap::Unrecorded);
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(manifest_at(&package)),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&sources(Some(recommended()), false))
        .expect("activate policy catalog");
    let (context, error) = failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);
    assert_eq!(error.code(), UNRECORDED_SCREEN);
    // The ladder runs on the instance's worker; its end is waited for as every ladder test does.
    wait_for_ladder_end(&host, POLICY_INSTANCE_ALIAS);
    let events = all_events(&host);
    let triggers = phases(&events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            actingcommand_contract::RuntimeLifecyclePhase::RecoveryLadderStarted {
                trigger,
                ..
            } => Some(trigger),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [trigger] = triggers.as_slice() else {
        panic!("one ladder: {triggers:?}");
    };
    assert_eq!(
        trigger.stage,
        actingcommand_contract::RecoveryTriggerStage::Task
    );
    assert_eq!(trigger.failure_code.as_str(), UNRECORDED_SCREEN);
    assert_eq!(trigger.rule.as_deref(), Some("pack_logic"));
    assert_eq!(
        trigger.matched,
        Some(actingcommand_contract::RecoveryTriggerMatch::Class {
            ladder_class: actingcommand_contract::outcome::LadderClass::PackLogicMismatch
        })
    );
    assert_eq!(
        recorded_failure(&host, context.run_id()).disposition,
        PolicyFailureDisposition::PausedTask
    );
    let due = evaluate(&host, &clock, NEXT_OCCURRENCE_UNIX_MS, 91);
    assert!(
        !due.dispatched.iter().any(|task| task == TASK),
        "the paused pair is not dispatched again: {:?}",
        due.dispatched
    );
    host.close().expect("close runtime host");
}

// REC-CONTENT (the coordinator's ruling of 12-10, C6, test 6): the direct run of
// `u1_a_direct_run_names_the_pinned_frame_and_pauses_nothing`, its linear failure's detail ending
// with a control character (`RuntimeHost::refuse_next_linear_detail_for_test`). The run's terminal
// is written before the detail's record, which the ledger's content check refuses
// (`invalid_lifecycle_native_detail`): the record is dropped, and the run keeps its failure and
// its terminal. The receipt is Failed with the run's own code, not fatal; its one `task.failed`
// carries it; no `runtime.failed` of the run's failure is in the ledger; the Runtime is not
// latched; one breach warning tells the refusal (its `failure_code` the check's code, its
// operation the lifecycle record's append), in the ledger and in the daemon's log.
#[test]
fn rec_content_6_a_linear_detail_the_content_check_refuses_is_dropped() {
    const DETAIL_REFUSED: &str = "invalid_lifecycle_native_detail";
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open");
    write_package(&package, 10);
    let state = device(AfterTap::Unrecorded);
    // A direct run needs a device instance whose display is observed (Workflow #392 DA-A).
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let log = Arc::new(super::gate_run_scope::DaemonLog::default());
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock)
            .with_procedure_manifest(manifest_at(&package))
            .with_daemon_reporter(log.clone()),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    host.refuse_next_linear_detail_for_test()
        .expect("taint the next linear failure detail");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &ids,
        RuntimeOperation::run_contained_task(
            POLICY_INSTANCE_ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.to_string_lossy().into_owned())
                .expect("task request"),
        ),
    );
    let receipt = host
        .process_request_for_test(&run, ConnectionId::new(466).expect("connection"))
        .expect("run receipt");

    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert_eq!(receipt.outcome().code().as_str(), UNRECORDED_SCREEN);
    assert!(
        !receipt.error_projection().expect("the run's failure").fatal,
        "{receipt:?}"
    );
    let events = all_events(&host);
    let terminals = events
        .iter()
        .filter(|event| event.event_type() == EventType::TaskFailed)
        .filter_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::TerminalCommitted {
                    outcome: Some(outcome),
                    ..
                } => Some(outcome.code().as_str().to_owned()),
                _ => None,
            },
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(terminals, [UNRECORDED_SCREEN]);
    let failed = events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(actingcommand_contract::RuntimePayload::Failed(record)) => {
                Some(record.outcome().clone())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        failed
            .iter()
            .all(|outcome| outcome.code().as_str() != UNRECORDED_SCREEN),
        "the refused detail's record is not in the ledger: {failed:?}"
    );
    let warnings = super::gate_run_scope::recorded_breaches(&host);
    let [(_, warning)] = warnings.as_slice() else {
        panic!("one breach warning: {warnings:?}")
    };
    assert_eq!(
        (warning.value("failure_code"), warning.value("operation")),
        (
            Some(&json!(DETAIL_REFUSED)),
            Some(&json!("append_runtime_lifecycle_failure"))
        )
    );
    assert_eq!(log.breaches().len(), 1);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close runtime host");
}

// REC-CONTENT fix round 1 (the coordinator's revision of 12-10): `start`, the host's daemon log
// `log`.
fn start_with_log(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    package: &Path,
    state: &Arc<FakeState>,
    log: &Arc<super::gate_run_scope::DaemonLog>,
) -> RuntimeHost {
    RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(manifest_at(package))
            .with_daemon_reporter(log.clone()),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::clone(state))
                .fixture_simulation(),
        ),
    )
    .expect("runtime host")
}

// REC-CONTENT fix round 1: the code of every `runtime.failed` record in the ledger, in order.
fn runtime_failed_codes(host: &RuntimeHost) -> Vec<String> {
    all_events(host)
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(actingcommand_contract::RuntimePayload::Failed(record)) => {
                Some(record.outcome().code().as_str().to_owned())
            }
            _ => None,
        })
        .collect()
}

// REC-CONTENT fix round 1 (the coordinator's revision of 12-10, W1): test 6 on a scheduled run.
// The fixture task's scheduled run under `on_failure` `continue` with no retry; the tap is
// swallowed, so the run fails `page_confirmation_failed` with its linear detail, which ends with a
// control character (`RuntimeHost::refuse_next_linear_detail_for_test`). The detail's record,
// written after the run's terminal, is refused (`invalid_lifecycle_native_detail`) and dropped,
// and the failure goes on without that detail, marked recorded by its terminal, so the scheduled
// run's own failure record does not meet the text again. The run returns its own failure, not
// fatal; its settlement is made with that code, disposition `continue`; no `runtime.failed` of the
// run's failure is in the ledger; the Runtime is not latched; one breach warning tells the
// refusal, in the ledger and the daemon's log.
#[test]
fn rec_content_6_a_scheduled_run_whose_linear_detail_is_refused_settles_alone() {
    const DETAIL_REFUSED: &str = "invalid_lifecycle_native_detail";
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open");
    write_package(&package, 10);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let state = device(AfterTap::OwnPage);
    let log = Arc::new(super::gate_run_scope::DaemonLog::default());
    let host = start_with_log(&root, &clock, &package, &state, &log);
    host.activate_policy_catalog(&sources(Some(continue_without_retry()), false))
        .expect("activate policy catalog");
    host.refuse_next_linear_detail_for_test()
        .expect("taint the next linear failure detail");

    let (context, error) = failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);

    assert_eq!(error.code(), CONFIRMATION_FAILED);
    assert_eq!(state.input_count.load(Ordering::Acquire), 2);
    let failure = recorded_failure(&host, context.run_id());
    assert_eq!(failure.outcome.code().as_str(), CONFIRMATION_FAILED);
    assert_eq!(failure.disposition, PolicyFailureDisposition::Continue);
    let failed = runtime_failed_codes(&host);
    assert!(
        failed.iter().all(|code| code != CONFIRMATION_FAILED),
        "neither the refused detail's record nor a record of the failure again: {failed:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    let warnings = super::gate_run_scope::recorded_breaches(&host);
    let [(_, warning)] = warnings.as_slice() else {
        panic!("one breach warning: {warnings:?}")
    };
    assert_eq!(
        (warning.value("failure_code"), warning.value("operation")),
        (
            Some(&json!(DETAIL_REFUSED)),
            Some(&json!("append_runtime_lifecycle_failure"))
        )
    );
    assert_eq!(log.breaches().len(), 1);
    host.close().expect("close runtime host");
}

// REC-CONTENT fix round 1 (the coordinator's revision of 12-10, W2): the direct run of
// `rec_content_6_a_linear_detail_the_content_check_refuses_is_dropped`, its detail untouched, so
// its record passes the content check and is written; then the fact store's synchronization after
// that write fails with the content check's own code and operation
// (`invalid_lifecycle_native_detail` at `sanitize_runtime_event`, fatal;
// `RuntimeHost::fail_next_run_failure_detail_sync_for_test`), as a refusal of an invalidation it
// drafts would. A failure after the record's write is the Runtime's, never a refused detail,
// whatever its code: the receipt is Failed and fatal, the Runtime latched with that failure, the
// detail's record is in the ledger, and no breach is told.
#[test]
fn rec_content_6_a_failure_after_the_linear_detail_is_written_stops_the_runtime() {
    const SYNC_REFUSED: &str = "invalid_lifecycle_native_detail";
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open");
    write_package(&package, 10);
    let state = device(AfterTap::Unrecorded);
    // A direct run needs a device instance whose display is observed (Workflow #392 DA-A).
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let log = Arc::new(super::gate_run_scope::DaemonLog::default());
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock)
            .with_procedure_manifest(manifest_at(&package))
            .with_daemon_reporter(log.clone()),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    host.fail_next_run_failure_detail_sync_for_test()
        .expect("fail the synchronization after the next linear failure detail");
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let run = runtime_request(
        &ids,
        RuntimeOperation::run_contained_task(
            POLICY_INSTANCE_ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.to_string_lossy().into_owned())
                .expect("task request"),
        ),
    );
    let receipt = host
        .process_request_for_test(&run, ConnectionId::new(467).expect("connection"))
        .expect("run receipt");

    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert!(
        receipt.error_projection().expect("the run's failure").fatal,
        "{receipt:?}"
    );
    let latched = host
        .fatal_error()
        .expect("runtime health")
        .expect("the whole Runtime ended");
    assert_eq!(
        (latched.code(), latched.operation()),
        (SYNC_REFUSED, "sanitize_runtime_event")
    );
    let failed = runtime_failed_codes(&host);
    assert!(
        failed.iter().any(|code| code == UNRECORDED_SCREEN),
        "the detail's record was written: {failed:?}"
    );
    assert!(
        super::gate_run_scope::recorded_breaches(&host).is_empty(),
        "no breach"
    );
    assert!(log.breaches().is_empty(), "no breach");
    assert!(host.close().is_err(), "the Runtime stopped");
}

// REC-CONTENT fix round 1 (the coordinator's revision of 12-10, W6; the ruling's C1): test 1 on a
// scheduled run. On the run object of the fixture task's scheduled run (`on_failure` `continue`
// with no retry), before its kernel, a frame is captured and a recognition started on it with no
// candidate page, which the ledger's content check refuses (`invalid_task_candidate_pages`): the
// run's breach, poisoning nothing. The run fails alone with that code, not fatal, before its tap;
// its settlement records the code, disposition `continue`; the Runtime is not latched; one breach
// warning, in the ledger and the daemon's log. The fixture task's trigger is an hourly clock, so at
// its next occurrence (no earlier than the dispatch's next eligible time) the same task is
// dispatched on the instance again, its pair not paused.
#[test]
fn rec_content_1_a_scheduled_run_whose_recognition_start_is_refused_settles_and_runs_again() {
    const CANDIDATE_PAGES_REFUSED: &str = "invalid_task_candidate_pages";
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("u1-open");
    write_package(&package, 10);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let state = device(AfterTap::Reached);
    let log = Arc::new(super::gate_run_scope::DaemonLog::default());
    let host = start_with_log(&root, &clock, &package, &state, &log);
    host.activate_policy_catalog(&sources(Some(continue_without_retry()), false))
        .expect("activate policy catalog");
    let answers = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = Arc::clone(&answers);
    host.before_run_kernel_for_test(POLICY_INSTANCE_ALIAS, move |run| {
        *kept.lock().expect("the answers") = vec![
            run.capture(),
            run.record(
                actingcommand_execution_kernel::ContainedTaskTrace::RecognitionStarted {
                    candidate_pages: Vec::new(),
                    width: 2,
                    height: 1,
                },
            ),
        ];
    })
    .expect("the run object hook");

    let (context, error) = failed_scheduled_run(&host, &clock, &request, POLICY_NOW_UNIX_MS, 7);

    let answers = answers.lock().expect("the answers").clone();
    let [captured, refused] = answers.as_slice() else {
        panic!("two answers: {answers:?}")
    };
    assert!(captured.is_ok(), "{captured:?}");
    let refused = refused.clone().expect_err("the refused record");
    assert_eq!(
        (
            refused.code.as_str(),
            refused.poison_runtime,
            refused.breach
        ),
        (CANDIDATE_PAGES_REFUSED, false, true),
        "{refused:?}"
    );
    assert_eq!(error.code(), CANDIDATE_PAGES_REFUSED);
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "no tap");
    let failure = recorded_failure(&host, context.run_id());
    assert_eq!(failure.outcome.code().as_str(), CANDIDATE_PAGES_REFUSED);
    assert_eq!(failure.disposition, PolicyFailureDisposition::Continue);
    assert!(host.fatal_error().expect("runtime health").is_none());
    let warnings = super::gate_run_scope::recorded_breaches(&host);
    let [(_, warning)] = warnings.as_slice() else {
        panic!("one breach warning: {warnings:?}")
    };
    assert_eq!(
        warning.value("failure_code"),
        Some(&json!(CANDIDATE_PAGES_REFUSED))
    );
    assert_eq!(log.breaches().len(), 1);

    let due = evaluate(
        &host,
        &clock,
        NEXT_OCCURRENCE_UNIX_MS.max(context.admission().activity.next_eligible_unix_ms),
        31,
    );
    assert!(!due.paused, "nothing pauses the pair");
    assert_eq!(due.dispatched, [TASK]);
    host.close().expect("close runtime host");
}
