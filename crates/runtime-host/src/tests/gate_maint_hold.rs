// SPDX-License-Identifier: AGPL-3.0-only

//! MAINT-HOLD (0.12.153; `contracts/package-reference.md`, `interrupts.json` `result`;
//! `contracts/instance-fact-store.md`, "Maintenance facts"; `contracts/scheduling-blackout.md`,
//! "Order of the deferrals"; `contracts/policy-suspension.md`, "A game closed for maintenance";
//! `contracts/emulator-control.md`, "A game closed for maintenance"): a shared interrupt page whose
//! entry says `result: maintenance` ends its run with `contained_task_maintenance`, counts the
//! instance's `health.application.maintenance` one higher and stops its application (fix round 1:
//! only where it declares a startup package); every task of the instance waits for
//! `scheduling.unavailable_probe`'s interval for the count, and the run dispatched after it starts
//! the game cold and is the try, which costs its task nothing.
//!
//! The fixture of each test, by its shape:
//!
//! - 1, 2: the policy instance alone on its device on the host's fake provider, its startup package
//!   declared (so its scheduled runs take the switch before a run), the game root's `notice` a
//!   maintenance page with no handler, the catalog's one task due at every evaluation, a manual
//!   Runtime clock. The fake's foreground is the instance's application unless the last command
//!   the device took stopped it.
//! - 10 (fix round 1): the same, its instance declaring no startup package (so its scheduled runs
//!   take no switch).
//! - 3: `gate_mapp2b`'s device group of several (A, B and D on one device), with B's fact counted.
//! - 4: two instances alone on their devices capturing through the Nemu IPC, as
//!   `gate_458_close_isolates`'s, so each closes its session at every lease end; a direct run.
//! - 5: `gate_490_entry_a` K4's ladder fixture (a scheduled run that fails at its entry, its
//!   startup package `away_to_home`), whose block's second climb meets the page.
//! - 6, 9: the policy instance configured (so a start seeds the fact), on a manual clock.
//! - 7: the idle plan of an evaluation's decisions, a table and no host.
//! - 8: settlements at the policy level (a fixture instance, inputs as the live settlement builds
//!   them), and `gate_490_fr1`'s fact refresh fixture for the reading.
//!
//! Neutral names only.

use super::gate_369_s6c::send;
use super::gate_373_nav6::{
    AWAY, BLACK, GameRoot, HOME, Overlay, RED, away_to_home, b43_failed_scheduled_run,
    b43_recorded_failure, clock_now, entry_away_to_home, frame, operation, run_package, script,
};
use super::gate_384_d2s4::{chain_sources, intent_of, recognition_package};
use super::gate_411_a64::nemu_capture;
use super::gate_490_entry_a::COOLDOWN_LEFT_MS;
use super::gate_mapp2b::{A, APP_A, APP_B, B, Bench, TASK_B, dispatches};
use super::instance_workers::{
    admit_ladder_run, all_events, ladder_end_code, ladder_setup_with_package, phases,
    rung_outcomes, wait_until,
};
use super::*;
use crate::codes::{ApplicationSwitchStep, HostCode, MaintenanceCode};
use crate::failure_identity::identifier_text;
use crate::policy_control::PolicyValueRecord;
use crate::schedule_explanation::ScheduleExplanationTable;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    PolicyConditionReruns, PolicyConditionSettlement, PolicyFailureRecord, RecoveryLadderOutcome,
    RecoveryRung, RecoveryRungOutcome, ResourceQuiescence, RuntimeLifecyclePhase,
};
use actingcommand_policy::{
    EligibilityState, FACT_REFRESH_TASK_ID, PolicyCode, PolicyEvaluation, SchedulingDecisionState,
    TaskDecision, TaskTerminalState,
};
use serde_json::{Value, json};

const MAINTENANCE: &str = "contained_task_maintenance";
const PENDING: &str = "maintenance_pending";
const RESERVED: &str = "maintenance_key_reserved";
const KEY: &str = "health.application.maintenance";
const SWITCH_FAILED: &str = "application_switch_failed";
const EXHAUSTED: &str = "policy_rerun_exhausted";
const TASK: &str = "fixture.observe";
/// The application the fake assigns an instance.
const APP: &str = "neutral.application";
/// The first pixel of the run packages' page `home`.
const BLUE: [u8; 3] = [0, 0, 255];
const MINUTE_MS: u64 = 60_000;
const RUN_PREFIX: &str = "maintenance:run:";
/// `gate_mapp2b`'s task of the member A.
const MEMBER_A_TASK: &str = "fixture.member-a";
/// `scheduling.device_group.max_queue_wait_ms`'s default: how long a task of a member waits for the
/// member in front (Workflow #437 ORD-1c).
const ORDER_LIMIT_MS: u64 = 1_800_000;
/// Test 4: two instances alone on their devices, both on the Nemu IPC.
const NEMU_X: &str = "maint.instance.x";
const NEMU_Y: &str = "maint.instance.y";
/// Test 8: the shipped `scheduling.fact_refresh.min_interval_ms`, and a reading's runtime.
const REFRESH_INTERVAL_MS: u64 = 300_000;
const READING_MS: u64 = 75_000;

// ---- The fixture's parts.

/// The shipped `scheduling.unavailable_probe` interval for the count `count`: one minute, doubling,
/// at most thirty.
fn interval_ms(count: u32) -> u64 {
    (MINUTE_MS << count.saturating_sub(1).min(16)).min(30 * MINUTE_MS)
}

/// A game root (`gate_373_nav6`'s) whose `notice` is a maintenance page with no handler; shared
/// with `gate_526_rest_quiet`.
pub(super) fn maintenance_root(base: &Path) -> GameRoot {
    let mut root = GameRoot::new(base);
    root.features().bundle().pages().interrupts(json!([{
        "page": "notice",
        "handlers": [],
        "then": "end_run",
        "max_per_run": 1,
        "result": "maintenance"
    }]));
    root
}

/// From `home` to `away`, with no entry check: the scheduled task of tests 1 and 2.
fn home_to_away() -> Vec<u8> {
    run_package(
        json!({
            "schema_version": "0.6",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": 16, "height": 9},
            "entry_page": "home",
            "target_page": "away",
            "operations": [operation("back", "home", "away")]
        }),
        &[("away", AWAY), ("home", HOME)],
    )
}

/// A startup package whose one step restarts the application and reaches `home`.
fn restart_to_home() -> Vec<u8> {
    run_package(
        json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": 16, "height": 9},
            "entry_page": "any",
            "target_page": "home",
            "operations": [
                {"id": "start", "from": "any", "to": "home", "application": {"action": "restart"}}
            ]
        }),
        &[("away", AWAY), ("home", HOME)],
    )
}

/// The budget fixture's one task (due at every evaluation, no cooldown, an activity window open
/// all day), with room for every run of a test, `sensitive` as given, as the catalog `version`.
fn due_sources(version: u64, sensitive: bool) -> CatalogSources {
    let mut sources = budget_policy_sources(version);
    let mut tasks: Value = serde_json::from_slice(&sources.tasks.bytes).expect("the task fixture");
    tasks["tasks"][0]["loop_budget"] = json!({
        "daily_limit": 48,
        "window_iteration_limit": 48,
        "max_runtime_ms": 300_000
    });
    tasks["tasks"][0]["sensitive"] = json!(sensitive);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("the task bytes");
    let mut activity: Value =
        serde_json::from_slice(&sources.activity.bytes).expect("the activity fixture");
    activity["profiles"][0]["daily_budget"] = json!(48);
    activity["profiles"][0]["max_window_iterations"] = json!(48);
    sources.activity.bytes = serde_json::to_vec_pretty(&activity).expect("the activity bytes");
    sources
}

/// The fake's foreground: the instance's application, unless the last command the device took
/// stopped it.
fn front_unless_stopped(state: &Arc<FakeState>) {
    let device = Arc::downgrade(state);
    *state.foreground_script.lock().expect("foreground script") =
        Some(Arc::new(move |_: usize, _: usize| {
            let stopped = device.upgrade().is_some_and(|state| {
                state
                    .application_actions
                    .lock()
                    .expect("fake application actions")
                    .last()
                    == Some(&ApplicationLifecycleAction::Stop)
            });
            (!stopped).then(|| APP.to_owned())
        }));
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
        PolicyTrigger::Recovery,
    )
    .expect("evaluate the policy")
    .evaluation
    .expect("a full evaluation")
}

/// The decision of `task_id` on `alias` in `evaluation`.
fn decision_of<'a>(
    evaluation: &'a PolicyEvaluation,
    task_id: &str,
    alias: &str,
) -> &'a TaskDecision {
    evaluation
        .decisions
        .iter()
        .find(|decision| {
            decision.task_id == task_id && decision.instance_id.as_deref() == Some(alias)
        })
        .unwrap_or_else(|| panic!("the decision of {task_id} on {alias}: {evaluation:#?}"))
}

/// The `maintenance_pending` reason of `decision`, if it has one.
fn pending_of(decision: &TaskDecision) -> Option<&Outcome> {
    decision
        .reasons
        .iter()
        .map(|reason| &reason.outcome)
        .find(|outcome| outcome.code().as_str() == PENDING)
}

/// The `maintenance_pending` reason of `task_id`'s decisions on `alias` in `evaluation`, and
/// whether one of them names its end as its wake.
fn pending_in<'a>(
    evaluation: &'a PolicyEvaluation,
    task_id: &str,
    alias: &str,
) -> (&'a Outcome, bool) {
    let decisions = evaluation
        .decisions
        .iter()
        .filter(|decision| {
            decision.task_id == task_id && decision.instance_id.as_deref() == Some(alias)
        })
        .collect::<Vec<_>>();
    let pending = decisions
        .iter()
        .copied()
        .find_map(pending_of)
        .unwrap_or_else(|| panic!("the deferral of {task_id} on {alias}: {evaluation:#?}"));
    let end = pending
        .value("next_eligible_unix_ms")
        .and_then(Value::as_u64);
    let wakes = decisions
        .iter()
        .any(|decision| decision.next_wake_unix_ms.is_some() && decision.next_wake_unix_ms == end);
    (pending, wakes)
}

/// `failure` ended by a condition that gave its counts back, the pair's condition terminations
/// `count`, no streak and no retry.
#[track_caller]
fn assert_condition(failure: &PolicyFailureRecord, count: u32, case: &str) {
    assert!(
        matches!(
            failure.condition,
            Some(PolicyConditionSettlement {
                refunded: true,
                count: settled,
                ..
            }) if settled == count
        ),
        "{case}: {failure:?}"
    );
    assert_eq!(failure.consecutive_same_error, 0, "{case}");
    assert_eq!(failure.escalation_streak, 0, "{case}");
    assert_eq!(
        failure.disposition,
        PolicyFailureDisposition::Continue,
        "{case}"
    );
}

/// How many `policy_rerun_exhausted` records the ledger holds.
fn exhausted(host: &RuntimeHost) -> usize {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::PolicyPlanningSignalObserved),
        ..EventQuery::default()
    })
    .expect("the planning signals")
    .iter()
    .filter(|event| {
        matches!(
            event.payload(),
            EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload))
                if payload.outcome().code().as_str() == EXHAUSTED
        )
    })
    .count()
}

/// The pair's decision memory as its value record holds it: its window's counts, whether it has a
/// streak, and the rerun it is owed. The memory a replay of the ledger rebuilds is the same.
fn pair_state(
    host: &RuntimeHost,
    alias: &str,
    task_id: &str,
) -> (u32, bool, Option<PolicyConditionReruns>) {
    let (held, replayed, _) = host
        .decision_memory_for_test()
        .expect("the decision memory");
    assert_eq!(
        held, replayed,
        "a replay rebuilds the memory the settlements left"
    );
    match held.get(&format!("decision_memory/{alias}/{task_id}")) {
        Some(PolicyValueRecord::Control(record)) => (
            record.window_counts,
            record.failure_streak.is_some(),
            record.condition_reruns.clone(),
        ),
        other => panic!("the pair's value record: {other:?}"),
    }
}

/// A person's direct run of the package at `path` on `alias`, on `connection`.
fn direct_run(host: &RuntimeHost, alias: &str, path: &Path, connection: u64) -> RuntimeReceipt {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    send(
        host,
        RuntimeOperation::run_contained_task(
            alias,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(path.to_string_lossy().into_owned())
                .expect("the run's request"),
        ),
        connection,
    )
}

/// Tests 1, 2 and 10: the policy instance alone on its device, its startup package `startup` (test
/// 10: none).
struct Lone {
    host: RuntimeHost,
    state: Arc<FakeState>,
    clock: Arc<ManualRuntimeClock>,
    request: ContainedTaskRequest,
    startup: PathBuf,
    _temp: TempDir,
}

impl Lone {
    fn start(startup_package: &[u8]) -> Self {
        Self::start_with(Some(startup_package))
    }

    /// The fixture, the instance declaring `startup_package` as its startup package when one is
    /// given (written to `startup`), and none otherwise.
    fn start_with(startup_package: Option<&[u8]>) -> Self {
        let temp = TempDir::new().expect("tempdir");
        let root = maintenance_root(temp.path());
        let package = home_to_away();
        let package_path = temp.path().join("scheduled.zip");
        fs::write(&package_path, &package).expect("write the scheduled package");
        let request = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
            .expect("the scheduled request");
        let startup = temp.path().join("startup.zip");
        let state = Arc::new(FakeState::default());
        state.physical_task_geometry.store(true, Ordering::Release);
        front_unless_stopped(&state);
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let mut host_config = config(&temp)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(procedure_manifest_with_primary(
                &package,
                vec!["after_observation".to_owned()],
            ))
            .with_standard_packs_root(Some(root.root.clone()));
        if let Some(startup_package) = startup_package {
            fs::write(&startup, startup_package).expect("write the startup package");
            let startup_request = ContainedTaskRequest::new(startup.to_string_lossy().into_owned())
                .expect("the startup package's request");
            host_config = host_config.with_startup_packages(BTreeMap::from([(
                POLICY_INSTANCE_ALIAS.to_owned(),
                startup_request,
            )]));
        }
        let host = RuntimeHost::start(
            host_config,
            Arc::new(FakeProvider::one(
                POLICY_INSTANCE_ALIAS,
                instance_id(),
                Arc::clone(&state),
            )),
        )
        .expect("runtime host");
        host.activate_policy_catalog(&due_sources(1, false))
            .expect("activate the catalog");
        Self {
            host,
            state,
            clock,
            request,
            startup,
            _temp: temp,
        }
    }

    /// The instance's count, its record's observation and its source.
    fn count(&self) -> (u32, Option<u64>, Option<String>) {
        self.host
            .maintenance_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance fact")
    }

    /// Every application command the device took.
    fn actions(&self) -> Vec<ApplicationLifecycleAction> {
        self.state
            .application_actions
            .lock()
            .expect("fake application actions")
            .clone()
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the host");
    }
}

// ---- Test 1.

/// Test 1 (H2 to H5, H7 points 1 to 4): a scheduled run meets the page at its entry: it ends with
/// the code (`page_id`), the count is 1 from the run, the application is stopped, and the pair ends
/// by a condition. Before the deferral's end the task waits with `maintenance_pending` (count, end)
/// and that end as its wake. Then five tries in a row, each dispatched at its deferral's end (and
/// past the switch's cooldown): the switch's startup package meets the page, the switch fails at
/// `startup_package` with the code, the count goes on (2 to 6), the application is stopped again
/// and the pair ends by the same condition. No `policy_rerun_exhausted`, the counts given back, no
/// streak, the one rerun owed by maintenance alone, no series of failed switches, and a replay
/// rebuilds the same memory.
#[test]
fn maint_hold_1_a_lone_instance_meets_the_page_six_times_and_its_task_spends_nothing() {
    let lone = Lone::start(&away_to_home());
    script(&lone.state, |_, _| frame(RED, Some(Overlay::Notice)));

    let (context, error) = b43_failed_scheduled_run(
        &lone.host,
        &lone.clock,
        &lone.request,
        POLICY_NOW_UNIX_MS,
        7,
    );
    assert_eq!(error.code(), MAINTENANCE, "{error:?}");
    assert_eq!(error.outcome().value("page_id"), Some(&json!("notice")));
    let (count, observed, source) = lone.count();
    assert_eq!(count, 1);
    let observed = observed.expect("the record's observation");
    assert!(
        source
            .as_deref()
            .is_some_and(|source| source.starts_with(RUN_PREFIX)),
        "{source:?}"
    );
    assert_eq!(
        lone.actions(),
        [ApplicationLifecycleAction::Stop],
        "the run stopped the application"
    );
    assert_condition(
        &b43_recorded_failure(&lone.host, context.run_id()),
        1,
        "at the entry",
    );

    let until = observed + interval_ms(1);
    let held = evaluate_at(&lone.host, &lone.clock, observed + 1_000, 8);
    assert!(held.dispatch_intents.is_empty(), "{held:#?}");
    let (pending, wakes) = pending_in(&held, TASK, POLICY_INSTANCE_ALIAS);
    assert!(wakes, "the deferral's end is the wake: {held:#?}");
    assert_eq!(
        (
            pending.value("count"),
            pending.value("next_eligible_unix_ms"),
            pending.value("fact_key"),
            pending.value("instance_id"),
        ),
        (
            Some(&json!(1)),
            Some(&json!(until)),
            Some(&json!(KEY)),
            Some(&json!(POLICY_INSTANCE_ALIAS)),
        )
    );

    for count in 2..=6_u32 {
        let (_, observed, _) = lone.count();
        let until = observed.expect("the record's observation") + interval_ms(count - 1);
        let cooldown = lone
            .host
            .switch_cooldown_remaining_ms_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the switch's cooldown")
            .unwrap_or(0);
        let at = until.max(clock_now(&lone.clock) + cooldown) + 1;
        let (context, error) = b43_failed_scheduled_run(
            &lone.host,
            &lone.clock,
            &lone.request,
            at,
            10 + u64::from(count),
        );
        let case = format!("try {count}");
        assert_eq!(error.code(), SWITCH_FAILED, "{case}: {error:?}");
        let outcome = error.outcome();
        assert_eq!(
            (
                outcome.value("application_switch_step"),
                outcome.value("failure_code"),
            ),
            (
                Some(&json!(ApplicationSwitchStep::StartupPackage.as_str())),
                Some(&json!(MAINTENANCE)),
            ),
            "{case}"
        );
        assert_eq!(lone.count().0, count, "{case}");
        assert_condition(
            &b43_recorded_failure(&lone.host, context.run_id()),
            1,
            &case,
        );
    }
    assert_eq!(exhausted(&lone.host), 0, "never exhausted");
    let (window_counts, streak, owed) = pair_state(&lone.host, POLICY_INSTANCE_ALIAS, TASK);
    assert_eq!(window_counts, 0, "every run's counts were given back");
    assert!(!streak, "no failure in a row");
    let owed = owed.expect("the rerun the tries owe");
    assert_eq!((owed.failure_code.as_str(), owed.count), (MAINTENANCE, 1));
    assert_eq!(
        lone.actions(),
        [ApplicationLifecycleAction::Stop; 6],
        "each run that met the page stopped the application"
    );
    assert_eq!(
        lone.host
            .switch_failing_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the series"),
        None,
        "a planned stop begins no series of failed switches"
    );
    lone.close();
}

// ---- Test 2.

/// Test 2 (H9): after a run met the page (count 1, the application stopped), a person's direct run
/// of the instance's own startup package restarts the application and reaches its home, a success
/// that sets nothing back; then a person stops the application again. At the deferral's end the
/// scheduled try's switch finds no application in front and runs the startup package (scheduled
/// under the try's request), which restarts the application, the second restart, and reaches its
/// home, so the run renews its lease after it (the switch `started`; a success that sets nothing
/// back either), and the task's run succeeds: its terminal sets the count back to 0 from that run.
#[test]
fn maint_hold_2_a_try_that_passes_sets_the_count_back_and_a_startup_run_alone_does_not() {
    let lone = Lone::start(&restart_to_home());
    let phase = Arc::new(AtomicUsize::new(0));
    let marks = Arc::new(std::sync::Mutex::new((0_usize, 0_usize)));
    let device = Arc::downgrade(&lone.state);
    let (shown, at_mark) = (Arc::clone(&phase), Arc::clone(&marks));
    // 0: the maintenance page. Each later phase counts from its marks, the device's inputs and
    // application commands when it began. 1, the person's run of the startup package: a screen no
    // package knows until a restart, then `home`. 2, the try: `away` until the switch's restart,
    // then `home` until the task's tap, then `away`.
    script(&lone.state, move |_, inputs| {
        let commands = device
            .upgrade()
            .map_or(0, |state| state.application_count.load(Ordering::Acquire));
        let (inputs_before, commands_before) = *at_mark.lock().expect("the phase's marks");
        let restarted = commands > commands_before;
        match shown.load(Ordering::Acquire) {
            0 => frame(RED, Some(Overlay::Notice)),
            1 if restarted => frame(BLUE, None),
            1 => frame(BLACK, None),
            _ if restarted && inputs == inputs_before => frame(BLUE, None),
            _ => frame(RED, None),
        }
    });
    let mark = || {
        *marks.lock().expect("the phase's marks") = (
            lone.state.input_count.load(Ordering::Acquire),
            lone.state.application_count.load(Ordering::Acquire),
        );
    };

    let (_, error) = b43_failed_scheduled_run(
        &lone.host,
        &lone.clock,
        &lone.request,
        POLICY_NOW_UNIX_MS,
        7,
    );
    assert_eq!(error.code(), MAINTENANCE, "{error:?}");
    let (count, observed, _) = lone.count();
    assert_eq!(count, 1);
    assert_eq!(lone.actions(), [ApplicationLifecycleAction::Stop]);

    mark();
    phase.store(1, Ordering::Release);
    let receipt = direct_run(&lone.host, POLICY_INSTANCE_ALIAS, &lone.startup, 9201);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(
        lone.count().0,
        1,
        "a run of the instance's own startup package sets nothing back"
    );
    assert_eq!(
        lone.actions(),
        [
            ApplicationLifecycleAction::Stop,
            ApplicationLifecycleAction::Restart
        ],
        "the person's run of the startup package restarted the application"
    );
    // A person stops the application again, so that the try's switch finds none in front.
    let stopped = send(
        &lone.host,
        RuntimeOperation::application_lifecycle(
            POLICY_INSTANCE_ALIAS,
            IdentifierIssuer::new()
                .expect("identifier issuer")
                .mint_holder_id()
                .expect("holder"),
            ApplicationLifecycleAction::Stop,
        ),
        9202,
    );
    assert_eq!(
        stopped.state(),
        RuntimeReceiptState::Completed,
        "{stopped:?}"
    );

    mark();
    phase.store(2, Ordering::Release);
    let head = all_events(&lone.host)
        .last()
        .map_or(0, PersistedEvent::sequence);
    let at = (observed.expect("the record's observation") + interval_ms(1))
        .max(clock_now(&lone.clock))
        + 1;
    advance_manual_clock_to(&lone.clock, at);
    lone.host
        .capacity_sampler_for_test()
        .expect("capacity owner")()
    .expect("capacity sample at the admission time");
    let (_, intent, reasons) =
        evaluated_policy_dispatch_at(&lone.host, PolicyTrigger::FactsChanged, at, 21);
    assert_eq!(intent.task_id, TASK);
    record_policy_approval(&lone.host, &intent);
    let PolicyDispatchAdmission::Granted { context } = lone
        .host
        .admit_scheduled_policy_dispatch(
            &intent,
            &reasons,
            &policy_context(&lone.host, &intent),
            &lone.request,
        )
        .expect("policy admission")
    else {
        panic!("the try is granted")
    };
    let receipt = lone
        .host
        .run_scheduled_contained_task(&context, &lone.request)
        .unwrap_or_else(|error| panic!("the try succeeds: {error:?}"));
    lone.host
        .complete_scheduled_policy_run(&context, &receipt)
        .expect("the try settles");
    let (count, _, source) = lone.count();
    assert_eq!(count, 0, "the task's success sets the count back");
    assert_eq!(
        source,
        Some(format!(
            "{RUN_PREFIX}{}",
            identifier_text(&context.run_id())
        )),
        "written by the task's own run"
    );
    // The switch started the application: its startup package scheduled under the try's request,
    // and, that run having reached its home, the run's lease renewed after it and before the run's
    // own records.
    let events = all_events(&lone.host)
        .into_iter()
        .filter(|event| event.sequence() > head)
        .collect::<Vec<_>>();
    let requested = lone
        .host
        .query_persisted_events_for_test(EventQuery {
            run_id: Some(context.run_id()),
            ..EventQuery::default()
        })
        .expect("the try's records")
        .into_iter()
        .find(|event| event.event_type() == EventType::TaskRequested)
        .expect("the try is requested");
    let scheduled = phases(&events)
        .into_iter()
        .filter(|(_, phase)| matches!(phase, RuntimeLifecyclePhase::StartupPackageScheduled { .. }))
        .map(|(event, _)| event)
        .collect::<Vec<_>>();
    let [scheduled] = scheduled.as_slice() else {
        panic!(
            "one startup package scheduled by the try's switch, not {}",
            scheduled.len()
        );
    };
    assert_eq!(
        scheduled.links().request_id(),
        requested.links().request_id(),
        "under the try's request"
    );
    assert!(
        events.iter().any(|event| {
            event.event_type() == EventType::LeaseRenewed
                && scheduled.sequence() < event.sequence()
                && event.sequence() < requested.sequence()
        }),
        "the switch started the application, so the run renewed its lease after it"
    );
    let actions = lone.actions();
    assert_eq!(
        actions
            .iter()
            .filter(|action| matches!(action, ApplicationLifecycleAction::Restart))
            .count(),
        2,
        "the person's run and the try's switch each restarted the application: {actions:?}"
    );
    assert_eq!(
        actions,
        [
            ApplicationLifecycleAction::Stop,
            ApplicationLifecycleAction::Restart,
            ApplicationLifecycleAction::Stop,
            ApplicationLifecycleAction::Restart
        ],
        "the task's run sent no command"
    );
    lone.close();
}

// ---- Test 10 (fix round 1).

/// Test 10 (H4, fix round 1; tests 1 and 2's fixture, the instance declaring no startup package, so
/// its scheduled runs take no switch): a scheduled run meets the page at its entry and ends with
/// the code by the condition; the count is 1 and no command reaches the device, the application
/// staying as it was, since nothing would start it again. Before the deferral's end the task waits
/// with `maintenance_pending`, that end its wake. Dispatched at the end, the run takes no switch,
/// finds the page left on screen and meets it again: the run's own code (no
/// `application_switch_failed`), the same condition, the count 2, and still no command.
#[test]
fn maint_hold_10_an_instance_without_a_startup_package_keeps_its_application() {
    let lone = Lone::start_with(None);
    script(&lone.state, |_, _| frame(RED, Some(Overlay::Notice)));
    assert!(
        !lone
            .host
            .switches_before_run_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the predicate"),
        "an instance alone that declares no startup package takes no switch"
    );

    let (context, error) = b43_failed_scheduled_run(
        &lone.host,
        &lone.clock,
        &lone.request,
        POLICY_NOW_UNIX_MS,
        7,
    );
    assert_eq!(error.code(), MAINTENANCE, "{error:?}");
    assert_eq!(error.outcome().value("page_id"), Some(&json!("notice")));
    let (count, observed, _) = lone.count();
    assert_eq!(count, 1);
    let observed = observed.expect("the record's observation");
    assert!(
        lone.actions().is_empty(),
        "nothing stopped the application: {:?}",
        lone.actions()
    );
    assert_condition(
        &b43_recorded_failure(&lone.host, context.run_id()),
        1,
        "at the entry",
    );

    let until = observed + interval_ms(1);
    let held = evaluate_at(&lone.host, &lone.clock, observed + 1_000, 8);
    assert!(held.dispatch_intents.is_empty(), "{held:#?}");
    let (pending, wakes) = pending_in(&held, TASK, POLICY_INSTANCE_ALIAS);
    assert!(wakes, "the deferral's end is the wake: {held:#?}");
    assert_eq!(
        (
            pending.value("count"),
            pending.value("next_eligible_unix_ms")
        ),
        (Some(&json!(1)), Some(&json!(until)))
    );

    let (context, error) =
        b43_failed_scheduled_run(&lone.host, &lone.clock, &lone.request, until + 1, 9);
    assert_eq!(
        error.code(),
        MAINTENANCE,
        "no switch: the run itself met the page again: {error:?}"
    );
    assert_eq!(lone.count().0, 2);
    assert!(
        lone.actions().is_empty(),
        "still nothing stopped: {:?}",
        lone.actions()
    );
    assert_condition(
        &b43_recorded_failure(&lone.host, context.run_id()),
        1,
        "the try",
    );
    lone.close();
}

// ---- Test 3.

/// Test 3 (H5, H10; `gate_mapp2b`'s device group of several): B's fact counts 1. B's task, the
/// device's first by rank, waits until the deferral's end; A, another member of the device, is
/// dispatched and runs, waiting for nothing of B's. Past the end B's task waits for maintenance no
/// more; once it has waited for A, in front, by the default limit (ORD-1c, as before) it is
/// dispatched and tried through its switch: A is stopped and B's startup package starts B's
/// application before B's run.
#[test]
fn maint_hold_3_another_member_runs_and_the_waiting_member_tries_through_its_switch() {
    let bench = Bench::standard();
    bench
        .host
        .record_maintenance_for_test(B, "maintenance:test:b")
        .expect("B met the page");
    let (count, observed, _) = bench.host.maintenance_for_test(B).expect("B's fact");
    assert_eq!(count, 1);
    let until = observed.expect("its observation") + interval_ms(1);

    let held = bench.evaluate(POLICY_NOW_UNIX_MS + 1_000);
    assert!(!dispatches(&held, TASK_B), "{held:#?}");
    assert!(
        dispatches(&held, MEMBER_A_TASK),
        "the other member runs: {held:#?}"
    );
    let waiting = decision_of(&held, TASK_B, B);
    assert_eq!(
        pending_of(waiting).and_then(|reason| reason.value("next_eligible_unix_ms")),
        Some(&json!(until)),
        "{waiting:?}"
    );
    let other = decision_of(&held, MEMBER_A_TASK, A);
    assert!(
        other.reasons.iter().all(|reason| {
            !reason.outcome.is(PolicyCode::DeviceGroupWaiting)
                && reason.outcome.code().as_str() != PENDING
        }),
        "{other:?}"
    );
    let context = bench.grant(&held, MEMBER_A_TASK);
    let receipt = bench.run(&context).expect("A's run completes");
    bench
        .host
        .complete_scheduled_policy_run(&context, &receipt)
        .expect("A's run settles");

    // Past the end B's task waits for maintenance no more. A, which ran, is in front, so B's task
    // goes once it has waited for A by the default limit (Workflow #437 ORD-1c).
    let over = bench.evaluate(until + 1_000);
    assert!(
        over.decisions
            .iter()
            .filter(|decision| decision.instance_id.as_deref() == Some(B))
            .all(|decision| pending_of(decision).is_none()),
        "{over:#?}"
    );
    let tried = bench.evaluate(until + 1_000 + ORDER_LIMIT_MS);
    assert!(dispatches(&tried, TASK_B), "{tried:#?}");
    bench.front_until_started(B, APP_A, APP_B);
    let context = bench.grant(&tried, TASK_B);
    let receipt = bench.run(&context).expect("B's try completes");
    bench
        .host
        .complete_scheduled_policy_run(&context, &receipt)
        .expect("B's try settles");
    assert_eq!(
        bench.actions(A),
        [ApplicationLifecycleAction::Stop],
        "B's switch stopped A"
    );
    assert_eq!(
        bench.actions(B),
        [ApplicationLifecycleAction::Restart],
        "B's startup package started B"
    );
    bench.close();
}

// ---- Test 4.

/// Test 4 (H4; `gate_458_close_isolates`'s shape: two instances alone on their devices on the Nemu
/// IPC, each closing its session at every lease end; X declares a startup package, which a direct
/// run does not take, so that the page stops its application): a direct run on X meets the page.
/// The stop reaches X's device inside the run, before the lease end's confirmed close of X's
/// session; Y's device takes nothing, the count is 1 and the Runtime stays healthy.
#[test]
fn maint_hold_4_the_stop_reaches_a_device_whose_session_closes_at_every_lease_end() {
    let temp = TempDir::new().expect("tempdir");
    let root = maintenance_root(temp.path());
    let startup = temp.path().join("startup.zip");
    fs::write(&startup, away_to_home()).expect("write X's startup package");
    let startup = ContainedTaskRequest::new(startup.to_string_lossy().into_owned())
        .expect("X's startup package");
    let (x_id, y_id) = (instance_id(), instance_id());
    let (x_state, y_state) = (
        Arc::new(FakeState::default()),
        Arc::new(FakeState::default()),
    );
    for state in [&x_state, &y_state] {
        state
            .require_fenced_capture_close
            .store(true, Ordering::Release);
        state.physical_task_geometry.store(true, Ordering::Release);
    }
    let provider = FakeProvider::from_entries(vec![
        (NEMU_X.to_owned(), x_id, Arc::clone(&x_state)),
        (NEMU_Y.to_owned(), y_id, Arc::clone(&y_state)),
    ]);
    let x = provider
        .resolve(NEMU_X)
        .expect("X")
        .with_configuration(nemu_capture("TESTSERIAL0001"));
    let y = provider
        .resolve(NEMU_Y)
        .expect("Y")
        .with_configuration(nemu_capture("TESTSERIAL0002"));
    let provider = provider
        .with_resolved_for(NEMU_X, x)
        .with_resolved_for(NEMU_Y, y);
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&temp)
            .with_runtime_clock(clock)
            .with_standard_packs_root(Some(root.root.clone()))
            .with_startup_packages(BTreeMap::from([(NEMU_X.to_owned(), startup)])),
        Arc::new(provider),
    )
    .expect("runtime host");
    script(&x_state, |_, _| frame(RED, Some(Overlay::Notice)));
    let package = temp.path().join("run.zip");
    fs::write(&package, away_to_home()).expect("write the run package");

    let receipt = direct_run(&host, NEMU_X, &package, 9401);
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert_eq!(
        receipt.outcome().code().as_str(),
        MAINTENANCE,
        "{receipt:?}"
    );
    assert_eq!(
        *x_state
            .application_actions
            .lock()
            .expect("fake application actions"),
        [ApplicationLifecycleAction::Stop]
    );
    assert!(
        y_state
            .application_actions
            .lock()
            .expect("fake application actions")
            .is_empty()
    );
    assert_eq!(host.maintenance_for_test(NEMU_X).expect("X's fact").0, 1);
    let events = all_events(&host);
    let stopped = events
        .iter()
        .filter(|event| {
            event.event_type() == EventType::ApplicationCompleted
                && event.links().instance_id() == Some(&x_id)
        })
        .map(PersistedEvent::sequence)
        .max()
        .expect("the stop's completion");
    let closed = phases(&events)
        .into_iter()
        .filter_map(|(event, phase)| match phase {
            RuntimeLifecyclePhase::ResourceQuiescence {
                instance_id,
                quiescence: ResourceQuiescence::Confirmed,
                ..
            } if instance_id == x_id => Some(event.sequence()),
            _ => None,
        })
        .max()
        .expect("the lease end's confirmed close");
    assert!(
        stopped < closed,
        "the stop went out inside the run, before its session closed: {stopped} {closed}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// ---- Test 5.

/// The ends of every recovery ladder in `events`, in order: the record's sequence, the result and
/// the code of its outcome.
fn ladder_ends(events: &[PersistedEvent]) -> Vec<(u64, RecoveryLadderOutcome, Option<String>)> {
    phases(events)
        .into_iter()
        .filter_map(|(event, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderFinished { ladder_result, .. } => Some((
                event.sequence(),
                ladder_result,
                ladder_end_code(event).map(str::to_owned),
            )),
            _ => None,
        })
        .collect()
}

/// Test 5 (H8; `gate_490_entry_a` K4's ladder fixture on a fake device and a manual clock): the
/// scheduled run fails at its entry on a screen no package knows; its own climb (the application's
/// restart, whose startup package knows that screen no better) ends `exhausted`, and the instance
/// is blocked. Then the game shows its maintenance notice; past the cool-down window the sweep's
/// tick takes the block's held recovery up, and its application restart's startup package meets
/// the page: the rung fails with the code, the ladder ends there (`exhausted`,
/// `recovery_ladder_interrupted`), and the block is gone. The count is 1; before the deferral's end
/// the task waits on it (no `instance_entry_blocked`), and later it is dispatched.
#[test]
fn maint_hold_5_a_rung_that_meets_the_page_stops_the_ladder_and_ends_the_entry_block() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = maintenance_root(temp.path());
    let (host_config, bound) = ladder_setup_with_package(temp.path(), &entry_away_to_home(false));
    let request = ContainedTaskRequest::new(bound.package_path().to_owned())
        .expect("scheduled request without a return-home binding");
    let startup_path = temp.path().join("startup-package.zip");
    fs::write(&startup_path, away_to_home()).expect("write the startup package");
    let startup = ContainedTaskRequest::new(startup_path.to_string_lossy().into_owned())
        .expect("the startup package");
    let closed = Arc::new(AtomicBool::new(false));
    let shown = Arc::clone(&closed);
    script(&state, move |_, _| {
        if shown.load(Ordering::Acquire) {
            frame(RED, Some(Overlay::Notice))
        } else {
            frame(BLACK, None)
        }
    });
    state.physical_task_geometry.store(true, Ordering::Release);
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        host_config
            .with_startup_packages(BTreeMap::from([(
                POLICY_INSTANCE_ALIAS.to_owned(),
                startup,
            )]))
            .with_standard_packs_root(Some(root.root.clone()))
            .with_runtime_clock(clock.clone()),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    let settled_ladders = |count: usize| {
        ladder_ends(&all_events(&host)).len() >= count
            && host
                .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
                .expect("instance claims")
                .0
                .is_none()
    };

    let context = admit_ladder_run(&host, &request);
    let error = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails at its entry");
    assert!(!error.is_fatal(), "{}", error.code());
    wait_until("the first climb's end", || settled_ladders(1));
    assert!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block")
            .is_some(),
        "the failed climb blocked the instance"
    );

    closed.store(true, Ordering::Release);
    advance_manual_clock_to(&clock, clock_now(&clock) + 2 * COOLDOWN_LEFT_MS);
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the tick");
    host.entry_block_tick_for_test().expect("the sweep's tick");
    wait_until("the second climb's end", || settled_ladders(2));
    let events = all_events(&host);
    let ends = ladder_ends(&events);
    let (_, result, code) = ends.last().expect("the second climb's end");
    assert_eq!(*result, RecoveryLadderOutcome::Exhausted);
    assert_eq!(code.as_deref(), Some("recovery_ladder_interrupted"));
    assert!(
        rung_outcomes(&events).contains(&(
            RecoveryRung::ApplicationRestart,
            RecoveryRungOutcome::Failed,
            Some(MAINTENANCE.to_owned())
        )),
        "the page ended the rung's run: {:?}",
        rung_outcomes(&events)
    );
    assert!(
        host.entry_block_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance's block")
            .is_none(),
        "the block ended with the page"
    );
    let (count, observed, _) = host
        .maintenance_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance fact");
    assert_eq!(count, 1);
    let observed = observed.expect("the record's observation");

    host.activate_policy_catalog(&due_sources(2, false))
        .expect("activate the due catalog");
    let held = evaluate_at(&host, &clock, observed.max(clock_now(&clock)) + 1_000, 51);
    assert!(!dispatches(&held, TASK), "{held:#?}");
    let (pending, _) = pending_in(&held, TASK, POLICY_INSTANCE_ALIAS);
    assert_eq!(
        pending.value("next_eligible_unix_ms"),
        Some(&json!(observed + interval_ms(1)))
    );
    assert!(
        held.decisions
            .iter()
            .flat_map(|decision| decision.reasons.iter())
            .all(|reason| !reason.outcome.is(HostCode::InstanceEntryBlocked)),
        "the block is over: {held:#?}"
    );
    let later = evaluate_at(&host, &clock, clock_now(&clock) + 2 * COOLDOWN_LEFT_MS, 52);
    assert!(
        later
            .dispatch_intents
            .iter()
            .any(|intent| intent.task_id == TASK),
        "dispatched once the deferral and the pair's wait are over: {later:#?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// ---- Tests 6 and 9: a configured instance.

/// A host on `root` for the configured policy instance `registered` (a start seeds its fact), its
/// Runtime clock a manual one at `at`; the catalog active is the state root's.
fn configured(
    root: &TempDir,
    registered: InstanceId,
    at: u64,
) -> (RuntimeHost, Arc<ManualRuntimeClock>) {
    let clock = Arc::new(ManualRuntimeClock::new(at, 0));
    let host = RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_policy_inputs(PolicyInputSnapshot::new(policy_facts(), policy_resources()))
            .with_procedure_manifest(procedure_manifest_with_primary(
                &home_to_away(),
                vec!["after_observation".to_owned()],
            ))
            .with_config_manifest(day_boundary_off_manifest(&registered)),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            registered,
            Arc::new(FakeState::default()),
        )),
    )
    .expect("runtime host");
    (host, clock)
}

/// Test 6 (H3): a start seeds 0; three runs' writes count 3, the latest observed two seconds after
/// the first. The task waits until that observation plus four minutes (the interval for 3). After
/// a restart the count, its source and the deferral's end are the same (no seed over the record),
/// and at that end the task is dispatched, nothing having acted.
#[test]
fn maint_hold_6_a_restart_keeps_the_count_and_the_same_deferral_end() {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let (host, clock) = configured(&root, registered, POLICY_NOW_UNIX_MS);
    host.activate_policy_catalog(&due_sources(1, false))
        .expect("activate the catalog");
    assert_eq!(
        host.maintenance_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the seed"),
        (0, Some(1), Some("maintenance:seed".to_owned()))
    );
    for count in 1..=3_u64 {
        advance_manual_clock_to(&clock, POLICY_NOW_UNIX_MS + (count - 1) * 1_000);
        host.record_maintenance_for_test(
            POLICY_INSTANCE_ALIAS,
            &format!("maintenance:test:{count}"),
        )
        .expect("a run met the page");
    }
    let (count, observed, _) = host
        .maintenance_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance fact");
    assert_eq!(count, 3);
    let observed = observed.expect("the record's observation");
    let until = observed + interval_ms(3);
    let wake = |evaluation: &PolicyEvaluation| {
        let (pending, wakes) = pending_in(evaluation, TASK, POLICY_INSTANCE_ALIAS);
        (
            wakes,
            pending.value("next_eligible_unix_ms").cloned(),
            pending.value("count").cloned(),
            pending.value("observed_at_unix_ms").cloned(),
        )
    };
    let expected = (
        true,
        Some(json!(until)),
        Some(json!(3)),
        Some(json!(observed)),
    );
    assert_eq!(
        wake(&evaluate_at(&host, &clock, observed + 1_000, 61)),
        expected
    );
    host.close().expect("close the host");

    let (host, clock) = configured(&root, registered, observed + 5_000);
    assert_eq!(
        host.maintenance_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance fact"),
        (3, Some(observed), Some("maintenance:test:3".to_owned())),
        "a restart keeps the record and seeds nothing over it"
    );
    assert_eq!(
        wake(&evaluate_at(&host, &clock, observed + 6_000, 62)),
        expected,
        "the same end after the restart"
    );
    let free = evaluate_at(&host, &clock, until, 63);
    assert!(
        free.dispatch_intents
            .iter()
            .any(|intent| intent.task_id == TASK),
        "the deferral ends by itself: {free:#?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// Test 9 (H1, H3): an agent's `PublishFact` of the key is denied `maintenance_key_reserved` (the
/// key as `fact_key`), as is the Runtime's own ordinary publication path; neither appends anything.
#[test]
fn maint_hold_9_a_client_publication_of_the_key_is_refused() {
    let root = TempDir::new().expect("tempdir");
    let (host, _clock) = configured(&root, instance_id(), POLICY_NOW_UNIX_MS);
    let before = host
        .maintenance_for_test(POLICY_INSTANCE_ALIAS)
        .expect("the instance fact");
    let record = stored_fact(
        FactScope::Instance {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        },
        KEY,
        ContractFactValue::Integer(0),
        "snapshot:maint-client",
        Vec::new(),
    );
    let mut client = TestClient::connect(&host);
    let request = client.agent_request(RuntimeOperation::PublishFact {
        record: record.clone(),
    });
    let receipt = client.send(&request);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(receipt.outcome().code().as_str(), RESERVED, "{receipt:?}");
    assert_eq!(receipt.outcome().value("fact_key"), Some(&json!(KEY)));
    let error = host
        .publish_fact(record)
        .expect_err("only the Runtime's own write takes the key");
    assert_eq!(error.code(), RESERVED, "{error:?}");
    assert!(!error.is_fatal(), "{error:?}");
    assert_eq!(
        host.maintenance_for_test(POLICY_INSTANCE_ALIAS)
            .expect("the instance fact"),
        before,
        "nothing is appended"
    );
    drop(client);
    host.close().expect("close the host");
}

// ---- Test 7.

/// A decision of the instance `node-a` for `task_id`, deferred by `reasons`, with `wake`.
fn idle_decision(task_id: &str, reasons: Vec<Outcome>, wake: Option<u64>) -> TaskDecision {
    TaskDecision {
        task_id: task_id.to_owned(),
        instance_id: Some("node-a".to_owned()),
        eligibility: EligibilityState::True,
        state: SchedulingDecisionState::Deferred,
        rank: None,
        detection_suggestions: Vec::new(),
        reasons: reasons
            .into_iter()
            .map(|outcome| actingcommand_policy::DecisionReason {
                outcome,
                detail: String::new(),
            })
            .collect(),
        next_wake_unix_ms: wake,
        cooldown_until_unix_ms: None,
    }
}

/// The idle plan of `node-a` from an evaluation of `decisions` at `at`.
fn idle_plan(decisions: Vec<TaskDecision>, at: u64) -> crate::idle_action::IdlePlan {
    let mut table = ScheduleExplanationTable::default();
    table.record(
        &PolicyEvaluation {
            decisions,
            next_wake_unix_ms: None,
            preload_hint: None,
            dispatch_intents: Vec::new(),
            reason_chains: Vec::new(),
        },
        "sha256:maint-hold",
        at,
        &|_: &str, _: &str| -> Option<(u64, String)> { None },
    );
    table.idle_plan("node-a").expect("an evaluated plan")
}

/// Test 7 (H5, the idle plan; a table and no host): a task the deferral held is due at its end, as
/// one a blackout or a closed activity window holds back, so the idle check may act meanwhile and
/// its wake comes at that end: one the closure deferred (the end its wake), one the round settled
/// before the closure (the end in its reason, no wake of its own), and the fact refresh that names
/// the deferral as its gate (no reading due). The same decisions without the deferral are due at
/// once.
#[test]
fn maint_hold_7_the_idle_plan_counts_a_held_task_due_at_the_deferral_end() {
    let at = POLICY_NOW_UNIX_MS;
    let until = at + 4 * MINUTE_MS;
    let pending = || {
        Outcome::new(MaintenanceCode::Pending)
            .instance_id("node-a")
            .fact_key(KEY)
            .count(3_u32)
            .observed_at_unix_ms(at - MINUTE_MS)
            .next_eligible_unix_ms(until)
    };
    let asked = || idle_decision("task.asked", vec![pending()], Some(until));
    let settled = || idle_decision("task.settled", vec![pending()], None);
    let reading = || {
        idle_decision(
            FACT_REFRESH_TASK_ID,
            vec![
                Outcome::new(PolicyCode::FactRefreshPending)
                    .instance_id("node-a")
                    .fact_key("resource.primary")
                    .gate_code(MaintenanceCode::Pending.code()),
            ],
            None,
        )
    };
    for (case, decisions) in [
        ("asked of the closure", vec![asked()]),
        ("settled before the closure", vec![settled()]),
        ("with the reading", vec![asked(), settled(), reading()]),
    ] {
        let plan = idle_plan(decisions, at);
        assert!(!plan.due_now, "{case}: {plan:?}");
        assert_eq!(plan.next_wake_unix_ms, Some(until), "{case}: {plan:?}");
        assert_eq!(plan.reading_due_unix_ms, None, "{case}: {plan:?}");
    }
    let free = idle_decision(
        "task.settled",
        vec![Outcome::new(HostCode::DispatchInstanceHeld)],
        None,
    );
    assert!(
        idle_plan(vec![free], at).due_now,
        "a deferral with no wake and no maintenance is due"
    );
}

// ---- Test 8.

/// Test 8's settlement input of a run a maintenance page ended.
fn met_the_page() -> PolicyExecutionInput {
    PolicyExecutionInput::Failed {
        outcome: Outcome::new(MaintenanceCode::RunEnded).page_id("notice"),
        failure_identity: None,
        class: PolicyFailureClass::Recoverable,
    }
}

/// Test 8's settlement input of a run whose switch failed at its startup package on the page.
fn switch_met_the_page() -> PolicyExecutionInput {
    PolicyExecutionInput::Failed {
        outcome: Outcome::new(HostCode::ApplicationSwitchFailed)
            .alias(POLICY_INSTANCE_ALIAS)
            .application_switch_step(ApplicationSwitchStep::StartupPackage)
            .failure_code(MaintenanceCode::RunEnded.code())
            .application_id(APP),
        failure_identity: None,
        class: PolicyFailureClass::Recoverable,
    }
}

/// Evaluates at `at`, admits `task_id`'s dispatch, settles it as `input` (its main package
/// started when `started`) and ends its lease; the failure its record settled.
fn settle(
    host: &RuntimeHost,
    clock: &ManualRuntimeClock,
    at: u64,
    input: &PolicyExecutionInput,
    started: bool,
) -> PolicyFailureRecord {
    let evaluation = evaluate_at(host, clock, at, 81);
    let (intent, chain) = intent_of(&evaluation, TASK);
    record_policy_approval(host, &intent);
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_policy_dispatch(&intent, &chain, &policy_context(host, &intent))
        .expect("the admission")
    else {
        panic!("the dispatch is granted")
    };
    if started {
        host.settle_next_policy_run_past_its_entry_for_test()
            .expect("arm the settlement");
    }
    let settled = host
        .record_policy_dispatch_outcome(&intent.decision_id, input)
        .expect("the settlement");
    host.release_policy_dispatch_lease_for_test(&context)
        .expect("end the dispatch's lease");
    match settled.outcome {
        PolicyExecutionOutcome::Failed { failure } => failure,
        other => panic!("a failure: {other:?}"),
    }
}

/// Test 8 (H7 point 6; settlements at the policy level, a fixture instance): a sensitive task's run
/// that met the page before its main package started, and one whose switch failed on it, each end
/// by the condition; one that met it after its main package started is an ordinary failure, as
/// every sensitive task's failure is (no condition, its streak 1, the pair paused).
#[test]
fn maint_hold_8_a_sensitive_task_settles_by_the_condition_only_before_its_own_steps() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(procedure_manifest_with_primary(
                &home_to_away(),
                vec!["after_observation".to_owned()],
            )),
        Arc::new(
            FakeProvider::one(
                POLICY_INSTANCE_ALIAS,
                instance_id(),
                Arc::new(FakeState::default()),
            )
            .fixture_simulation(),
        ),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&due_sources(1, true))
        .expect("activate the sensitive catalog");

    let entry = settle(&host, &clock, POLICY_NOW_UNIX_MS, &met_the_page(), false);
    assert_condition(&entry, 1, "at its entry");
    assert!(!entry.sensitive, "nothing sensitive was begun: {entry:?}");
    let switch = settle(
        &host,
        &clock,
        POLICY_NOW_UNIX_MS + 10_000,
        &switch_met_the_page(),
        true,
    );
    assert_condition(&switch, 1, "in its switch");
    assert!(!switch.sensitive, "{switch:?}");
    let steps = settle(
        &host,
        &clock,
        POLICY_NOW_UNIX_MS + 20_000,
        &met_the_page(),
        true,
    );
    assert_eq!(steps.condition, None, "after its own steps: {steps:?}");
    assert_eq!(steps.consecutive_same_error, 1, "{steps:?}");
    assert_eq!(
        steps.disposition,
        PolicyFailureDisposition::PausedTask,
        "{steps:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

/// Test 8 (H7 point 5; `gate_490_fr1`'s fact refresh fixture): the reading's run meets the page,
/// then, past its minimum interval (and well within the failure backoff an ordinary failure would
/// have started), its run's switch fails on it: each ends by the condition, and its snapshot shows
/// no failed terminal and no failure in a row, so neither the backoff nor the rest begins and the
/// second reading is dispatched.
#[test]
fn maint_hold_8_a_reading_that_meets_the_page_counts_no_failure_and_starts_no_backoff() {
    let root = TempDir::new().expect("tempdir");
    let registered = instance_id();
    let package = root.path().join("recognition.zip");
    fs::write(&package, recognition_package(false)).expect("write the recognition package");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&root)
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

    for (at, input, seed) in [
        (POLICY_NOW_UNIX_MS, met_the_page(), 71),
        (
            POLICY_NOW_UNIX_MS + REFRESH_INTERVAL_MS + 1_000,
            switch_met_the_page(),
            72,
        ),
    ] {
        let evaluation = evaluate_at(&host, &clock, at, seed);
        let (refresh, chain) = intent_of(&evaluation, FACT_REFRESH_TASK_ID);
        record_policy_approval(&host, &refresh);
        let admission = host
            .admit_policy_dispatch(&refresh, &chain, &policy_context(&host, &refresh))
            .expect("the reading's admission");
        assert!(
            matches!(admission, PolicyDispatchAdmission::Granted { .. }),
            "the reading is admitted at {at}"
        );
        clock.advance(READING_MS);
        let settled = host
            .record_policy_dispatch_outcome(&refresh.decision_id, &input)
            .expect("the settlement");
        let PolicyExecutionOutcome::Failed { failure } = &settled.outcome else {
            panic!("a failure: {settled:?}");
        };
        assert!(failure.condition.is_some(), "{failure:?}");
        let snapshot = host
            .policy_task_snapshots_for_test(settled.observed_at_unix_ms)
            .expect("the task snapshots")
            .into_iter()
            .find(|snapshot| {
                snapshot.task_id == FACT_REFRESH_TASK_ID
                    && snapshot.instance_id == POLICY_INSTANCE_ALIAS
            })
            .expect("the reading's snapshot");
        assert_ne!(
            snapshot.terminal_state,
            Some(TaskTerminalState::Failed),
            "no failed terminal starts the backoff: {snapshot:?}"
        );
        assert_eq!(
            snapshot.failure_streak.unwrap_or(0),
            0,
            "no failure in a row: {snapshot:?}"
        );
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}
