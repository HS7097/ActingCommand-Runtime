// SPDX-License-Identifier: AGPL-3.0-only

// External runners R3 (`contracts/scheduling-blackout.md`, "Order of the deferrals", position 5b;
// `contracts/runtime-config.md`, "External runners", *One copy, one application*): what a runner's
// attachment decides before a dispatch. A task whose package has an external step is not dispatched
// on an application none of whose runners is of the kind the step names; nothing fails over it, and
// the first evaluation after one is attached dispatches it.
//
// The configurations have the production's shape: two applications and a registration written before
// the attachment was, with none of its three members (`runner`). The host runs the policy fixture's
// two instances on a manual clock, each task of the catalog one both have, and each procedure bound to
// a package of its own, which the evaluation's metadata-only scan reads: NEEDS runs `external_package`,
// whose second step names the kind `ONE`, and every other task `direct_run_package`, which has no
// external step. No run is started, no program and no device is reached, no test reads a clock or
// sleeps. What a sleeping application is woken for is `gate_486_asleep::external_runner`'s.

use super::super::super::gate_369_s6c::pause;
use super::*;
use actingcommand_contract::outcome::Category;
use actingcommand_policy::{EligibilityState, SchedulingDecisionState, TaskDecision};
use actingcommand_runtime_config::ConfigCode;

/// The two applications, the policy fixture's instances.
const FIRST: &str = POLICY_INSTANCE_ALIAS;
const SECOND: &str = POLICY_INSTANCE_ALIAS_B;
/// The task whose package needs a runner of the kind `ONE`, and those whose package needs none.
const NEEDS: &str = "fixture.needs_runner";
const PLAIN: &str = "fixture.needs_none";
const PLAIN_TOO: &str = "fixture.needs_none_too";
const PLAIN_LATER: &str = "fixture.needs_none_later";
const NEEDS_PROCEDURE: &str = "procedure.needs_runner";
const PLAIN_PROCEDURE: &str = "procedure.needs_none";
const MINUTE_MS: u64 = 60_000;

/// `minutes` after the start of every host here, inside the fixture's activity window.
const fn after(minutes: u64) -> u64 {
    POLICY_NOW_UNIX_MS + minutes * MINUTE_MS
}

/// The two applications as the evaluation reads them.
fn applications() -> EvaluationFacts {
    let mut facts = pending_policy_facts();
    facts.outcomes.clear();
    facts
}

/// A trigger that is always true.
fn always() -> Value {
    json!({
        "kind": "clock",
        "schedule": {"kind": "interval", "clock_source": {"kind": "local"}, "every_ms": 1,
                     "anchor_ms": 0}
    })
}

/// A trigger that turns true at `at_ms`.
fn once_at(at_ms: u64) -> Value {
    json!({
        "kind": "clock",
        "schedule": {
            "kind": "at",
            "clock_source": {"kind": "server", "timezone_id": "etc/utc", "utc_offset_minutes": 0,
                             "dst_offset_minutes": 0, "maintenance_drift_ms": 0},
            "at_ms": at_ms
        }
    })
}

/// The catalog of `tasks`, each its id, its procedure, its priority and its trigger: a task of the two
/// applications' game, which its first failure would pause.
fn catalog_of(tasks: &[(&str, &str, u32, Value)]) -> CatalogSources {
    let mut catalog = policy_sources(1);
    let mut document: Value =
        serde_json::from_slice(&catalog.tasks.bytes).expect("the task fixture");
    let template = document["tasks"][0].clone();
    document["tasks"] = tasks
        .iter()
        .map(|(id, procedure_ref, priority, trigger)| {
            let mut task = template.clone();
            task["id"] = json!(id);
            task["scope"] = json!({"kind": "game", "game_id": GAME});
            task["procedure_ref"] = json!(procedure_ref);
            task["priority"] = json!(priority);
            task["trigger"] = trigger.clone();
            task["produces"] = json!([]);
            task["instance_overrides"] = json!([]);
            task["on_failure"]["escalation_threshold"] = json!(1);
            task
        })
        .collect::<Vec<_>>()
        .into();
    catalog.tasks.bytes = serde_json::to_vec_pretty(&document).expect("the task bytes");
    catalog
}

/// The file of the two applications with the section `section`, or without it.
fn file(ids: [InstanceId; 2], section: Option<&Value>) -> RuntimeConfigManifest {
    let without = manifest(&ids);
    match section {
        Some(section) => with_runners(without, section),
        None => without,
    }
}

/// A copy of a runner's program in the folder `folder` of `programs`, attached to `alias`.
fn copy_in(programs: &TempDir, folder: &str, alias: &str) -> Value {
    let home = programs.path().join(folder);
    json!({
        "home": home,
        "instance": alias,
        "program": home.join("runner.bin"),
        "max_ms": 1000,
        "device_access": "lent"
    })
}

/// A host of the two applications on its manual clock, with the reader of its file.
struct Applications {
    bench: RunnersBench,
    clock: Arc<ManualRuntimeClock>,
    ids: [InstanceId; 2],
}

impl Applications {
    /// A start of `root` on the file with the section `section`, `procedures` each bound to the
    /// package at its path, or to none, and `catalog` active.
    fn start(
        root: &TempDir,
        section: Option<&Value>,
        procedures: &[(&str, Option<String>)],
        catalog: &CatalogSources,
    ) -> Self {
        let ids = [instance_id(), instance_id()];
        let clock = Arc::new(ManualRuntimeClock::new(after(0), 0));
        let bound = procedures.iter().map(|(procedure_ref, package)| {
            let binding = ProcedureBinding::new(
                *procedure_ref,
                "operation.observe",
                vec!["after_observation".to_owned()],
            )
            .expect("the procedure's binding");
            match package {
                Some(package) => binding.with_package_path(package.as_str()),
                None => binding,
            }
        });
        let settings = config(root)
            .with_policy_inputs(PolicyInputSnapshot::new(
                applications(),
                pending_policy_resources(),
            ))
            .with_procedure_manifest(ProcedureManifest::new(bound).expect("the procedures"))
            .with_runtime_clock(clock.clone())
            .with_config_selection(selection(IN_USE));
        let provider = FakeProvider::from_entries(
            [FIRST, SECOND]
                .into_iter()
                .zip(ids)
                .map(|(alias, id)| (alias.to_owned(), id, Arc::new(FakeState::default()))),
        );
        let bench = start_file(root, provider, settings, file(ids, section));
        bench
            .host
            .activate_policy_catalog(catalog)
            .expect("activate the catalog");
        Self { bench, clock, ids }
    }

    /// One evaluation at `unix_ms`, the Runtime clock moved there.
    fn evaluate(&self, unix_ms: u64) -> PolicyEvaluation {
        let host = &self.bench.host;
        self.clock.set_unix_ms(unix_ms);
        let sample_capacity = host.capacity_sampler_for_test().expect("capacity owner");
        sample_capacity().expect("capacity sample");
        host.evaluate_policy_cycle_with_test_inputs(
            &applications(),
            &pending_policy_resources(),
            EvaluationTime {
                unix_ms,
                monotonic_ms: unix_ms,
            },
            7,
            PolicyTrigger::Recovery,
        )
        .expect("the policy cycle")
        .evaluation
        .expect("an evaluated cycle")
    }

    /// The apply, while the host runs, of the file with the section `section`, in which the runners
    /// `changed` differ. It wakes the policy driver.
    #[track_caller]
    fn change(&self, section: &Value, changed: &[&str]) {
        let host = &self.bench.host;
        let wakes = host.open_policy_wakes().expect("the policy driver's wakes");
        self.bench
            .reader
            .answer(file(self.ids, Some(section)), changed);
        let (receipt, _, _) = apply(host, CHANGED, None);
        assert_changed(&receipt, changed, false);
        assert!(
            wakes
                .take(Duration::ZERO)
                .contains(&PolicyTrigger::FactsChanged),
            "the change wakes the evaluation"
        );
    }

    fn close(self) {
        let host = self.bench.host;
        assert!(host.fatal_error().expect("runtime health").is_none());
        host.close().expect("close the host");
    }
}

/// The decision `evaluation` made of `task_id` on `alias`.
#[track_caller]
fn decision_of<'a>(
    evaluation: &'a PolicyEvaluation,
    task_id: &str,
    alias: &str,
) -> &'a TaskDecision {
    evaluation
        .decisions
        .iter()
        .find(|made| made.task_id == task_id && made.instance_id.as_deref() == Some(alias))
        .unwrap_or_else(|| panic!("the decision of {task_id} on {alias}: {evaluation:#?}"))
}

/// The tasks `evaluation` dispatches on `alias`.
fn dispatched_on<'a>(evaluation: &'a PolicyEvaluation, alias: &str) -> Vec<&'a str> {
    evaluation
        .dispatch_intents
        .iter()
        .filter(|intent| intent.instance_id == alias)
        .map(|intent| intent.task_id.as_str())
        .collect()
}

/// NEEDS waits on `alias` for a runner of the kind `ONE`: eligible and deferred with no wake of its
/// own, its reason the info that names the application, the task, the package and the kind, and
/// nothing else.
#[track_caller]
fn assert_waits_for_its_runner(evaluation: &PolicyEvaluation, alias: &str) {
    let made = decision_of(evaluation, NEEDS, alias);
    assert_eq!(made.state, SchedulingDecisionState::Deferred, "{made:#?}");
    assert_eq!(made.eligibility, EligibilityState::True, "{made:#?}");
    assert_eq!(made.next_wake_unix_ms, None, "no wake of its own");
    let reason = &made.reasons.last().expect("why it waits").outcome;
    assert!(
        reason.is(ConfigCode::ExternalRunnerNotAttached),
        "{made:#?}"
    );
    assert_eq!(reason.category(), Category::Info);
    assert_eq!(
        Value::Object(reason.values().clone()),
        json!({
            "instance_id": alias,
            "task_id": NEEDS,
            "package_id": "neutral.e1.external",
            "external_runner": ONE
        })
    );
    assert!(
        !dispatched_on(evaluation, alias).contains(&NEEDS),
        "{evaluation:#?}"
    );
}

// (1) With the registration of before, attached to nothing, NEEDS, the first in rank, waits on both
// applications for four hours, and the task behind it is dispatched on each; no pair of it counts a
// failure and no planning signal, a pause's or a held task's, names it. A copy attached to FIRST by an
// applied file: the next evaluation dispatches NEEDS there, and on SECOND, which that copy is not
// attached to, it waits on. Its run is the first the day's budget counts. A second copy of the kind,
// under an identifier of its own, attached to SECOND: the next evaluation dispatches it there too. No
// start in between.
#[test]
fn r3_1_a_task_waits_until_the_runner_its_package_needs_is_attached_to_its_own_application() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let of_before = json!({ONE: runner(&programs, "one.bin", "lent")});
    let running = Applications::start(
        &root,
        Some(&of_before),
        &[
            (NEEDS_PROCEDURE, Some(external_package(&root))),
            (
                PLAIN_PROCEDURE,
                Some(direct_run_package(&root, &FakeState::default())),
            ),
        ],
        &catalog_of(&[
            (NEEDS, NEEDS_PROCEDURE, 200, always()),
            (PLAIN, PLAIN_PROCEDURE, 100, always()),
        ]),
    );
    let host = &running.bench.host;
    for minutes in [1, 30, 60, 240] {
        let evaluation = running.evaluate(after(minutes));
        for alias in [FIRST, SECOND] {
            assert_waits_for_its_runner(&evaluation, alias);
            assert_eq!(dispatched_on(&evaluation, alias), [PLAIN], "{minutes}");
        }
    }
    for alias in [FIRST, SECOND] {
        let failures = host
            .failure_pair_for_test(alias, NEEDS)
            .expect("the pair of the task");
        assert_eq!(failures, None, "{alias}: nothing failed");
    }
    let named = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::PolicyPlanningSignalObserved),
            ..EventQuery::default()
        })
        .expect("the planning signals")
        .iter()
        .filter(|event| {
            matches!(
                event.payload(),
                EventPayload::Policy(PolicyPayload::PlanningSignalObserved(signal))
                    if signal.task_id() == Some(NEEDS)
            )
        })
        .count();
    assert_eq!(named, 0, "no pause and no hold is recorded of it");

    let on_first = copy_in(&programs, "on-first", FIRST);
    running.change(&json!({ONE: on_first}), &[ONE]);
    let evaluation = running.evaluate(after(241));
    assert_eq!(
        dispatched_on(&evaluation, FIRST),
        [NEEDS],
        "{evaluation:#?}"
    );
    assert_waits_for_its_runner(&evaluation, SECOND);
    assert_eq!(dispatched_on(&evaluation, SECOND), [PLAIN]);
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == NEEDS)
        .expect("the dispatch");
    let reasons = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("the dispatch's reason chain");
    record_policy_approval(host, intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_policy_dispatch(intent, reasons, &policy_context(host, intent))
        .expect("the admission")
    else {
        panic!("the dispatch is granted");
    };
    assert_eq!(
        context.admission().budget.task_daily_used,
        Some(1),
        "the hours it waited took none of the day's runs"
    );
    host.complete_policy_dispatch(&intent.decision_id)
        .expect("complete the dispatch");
    host.release_policy_dispatch_lease_for_test(&context)
        .expect("end the dispatch's lease");

    let mut on_second = copy_in(&programs, "on-second", SECOND);
    on_second["kind"] = json!(ONE);
    running.change(&json!({ONE: on_first, TWO: on_second}), &[TWO]);
    let evaluation = running.evaluate(after(243));
    assert_eq!(
        dispatched_on(&evaluation, SECOND),
        [NEEDS],
        "{evaluation:#?}"
    );
    running.close();
}

// (2) FIRST is paused, and NEEDS, the one task, is due behind the pause, whose reason its decision
// names. The idle plan counts it neither due nor a wake with the registration of before, nor with a
// copy attached to SECOND; with one attached to FIRST it counts it due.
#[test]
fn r3_2_behind_a_pause_the_idle_plan_counts_no_task_whose_runner_is_not_attached() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let of_before = json!({ONE: runner(&programs, "one.bin", "lent")});
    let running = Applications::start(
        &root,
        Some(&of_before),
        &[(NEEDS_PROCEDURE, Some(external_package(&root)))],
        &catalog_of(&[(NEEDS, NEEDS_PROCEDURE, 100, always())]),
    );
    let host = &running.bench.host;
    let paused = pause(host, instance_scope(FIRST), 5193);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let plan_after = |minutes: u64| {
        let evaluation = running.evaluate(after(minutes));
        let made = decision_of(&evaluation, NEEDS, FIRST);
        assert!(
            made.reasons
                .last()
                .is_some_and(|reason| reason.outcome.is(HostCode::DispatchPausedInstance)),
            "{made:#?}"
        );
        let (plan, _) = host
            .idle_plan_and_runs_counted_for_test(FIRST)
            .expect("the idle plan");
        plan.expect("an evaluated plan")
    };
    let nothing = plan_after(1);
    assert_eq!(
        (nothing.due_now, nothing.next_wake_unix_ms),
        (false, None),
        "attached to nothing: {nothing:?}"
    );
    running.change(&json!({ONE: copy_in(&programs, "one", SECOND)}), &[ONE]);
    let elsewhere = plan_after(2);
    assert_eq!(
        (elsewhere.due_now, elsewhere.next_wake_unix_ms),
        (false, None),
        "attached to the other application: {elsewhere:?}"
    );
    running.change(&json!({ONE: copy_in(&programs, "one", FIRST)}), &[ONE]);
    let here = plan_after(3);
    assert!(here.due_now, "attached to this one: {here:?}");
    running.close();
}

/// Every decision of `evaluation` as it is but for the developer's text of its reasons.
fn decided(evaluation: &PolicyEvaluation) -> Vec<TaskDecision> {
    let mut decisions = evaluation.decisions.clone();
    for reason in decisions
        .iter_mut()
        .flat_map(|decision| decision.reasons.iter_mut())
    {
        reason.detail.clear();
    }
    decisions
}

// (3) Three tasks that need no runner, one dispatched, one behind it and one whose time comes later,
// are decided alike, decision by decision, whether the file names no runner, holds the registration of
// before or a copy attached to one of the two applications, and as on a host whose procedure names no
// package at all, of which the scan can say nothing: what was decided before there was a position 5b.
#[test]
fn r3_3_tasks_that_need_no_runner_are_decided_as_before_whatever_is_registered() {
    let programs = TempDir::new().expect("tempdir");
    let of_before = json!({ONE: runner(&programs, "one.bin", "lent")});
    let attached = json!({ONE: copy_in(&programs, "one", SECOND)});
    let catalog = catalog_of(&[
        (PLAIN, PLAIN_PROCEDURE, 100, always()),
        (PLAIN_TOO, PLAIN_PROCEDURE, 90, always()),
        (PLAIN_LATER, PLAIN_PROCEDURE, 80, once_at(after(20))),
    ]);
    let decide = |section: Option<&Value>, bound: bool| {
        let root = TempDir::new().expect("tempdir");
        let package = bound.then(|| direct_run_package(&root, &FakeState::default()));
        let running = Applications::start(&root, section, &[(PLAIN_PROCEDURE, package)], &catalog);
        let evaluations = [1, 30].map(|minutes| running.evaluate(after(minutes)));
        for evaluation in &evaluations {
            for alias in [FIRST, SECOND] {
                assert_eq!(dispatched_on(evaluation, alias), [PLAIN], "{evaluation:#?}");
            }
        }
        running.close();
        evaluations.map(|evaluation| decided(&evaluation))
    };
    let before = decide(None, false);
    for decisions in &before {
        assert_eq!(
            decisions
                .iter()
                .filter(|made| made.task_id.starts_with("fixture."))
                .count(),
            6,
            "three tasks on two applications: {decisions:#?}"
        );
    }
    for (label, section) in [
        ("no runner in the file", None),
        ("the registration of before", Some(&of_before)),
        ("a copy attached to one application", Some(&attached)),
    ] {
        assert_eq!(decide(section, true), before, "{label}");
    }
}

// (4) The package of NEEDS is a file no reader takes, so nothing says what its steps need: with no
// runner attached to either application it is dispatched on both, as before. Its run would end over
// the package itself.
#[test]
fn r3_4_a_task_whose_package_cannot_be_read_is_let_through() {
    let root = TempDir::new().expect("tempdir");
    let programs = TempDir::new().expect("tempdir");
    let of_before = json!({ONE: runner(&programs, "one.bin", "lent")});
    let unreadable = root.path().join("no-package.zip");
    fs::write(&unreadable, b"no package").expect("the file");
    let running = Applications::start(
        &root,
        Some(&of_before),
        &[(NEEDS_PROCEDURE, Some(unreadable.display().to_string()))],
        &catalog_of(&[(NEEDS, NEEDS_PROCEDURE, 100, always())]),
    );
    let evaluation = running.evaluate(after(1));
    for alias in [FIRST, SECOND] {
        assert_eq!(
            dispatched_on(&evaluation, alias),
            [NEEDS],
            "{evaluation:#?}"
        );
    }
    running.close();
}
