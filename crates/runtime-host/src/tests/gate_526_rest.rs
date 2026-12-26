// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 rest plan (0.12.180; the coordinator's ruling of 12-20;
//! `contracts/runtime-config.md`,
//! "The `idle` section"): a device group of several whose members all name `idle.action`
//! `return_home` rests by its member in front on a plan that, as a sleeper's, takes no wake from a
//! regenerating pool's next projection step; the evaluator reads the members as `none`. Before,
//! such a step, closer than `idle.return_home_min_gap_ms` at every evaluation, kept the device from
//! ever resting, and nothing said so.
//!
//! The fixture is close to the production shape: three members M1, M2 and M3 of one device group,
//! each an emulator's instance registered with its emulator running (so the idle check acts on it;
//! a capture takes the clock's millisecond, as `gate_ord1c`'s t14 has it), with its own application,
//! the neutral startup package of `gate_ord1c` and `return_home` as its own idle action, on the
//! neutral standard-pack root of `gate_373_nav3a` (game `neutral`, server `test`, every member's
//! policy identity), which declares the server's return-home package. The catalog is the fixture
//! catalog's generic task, declared V2, under its game-wide activity profile (08:00 to 22:00 UTC):
//! one task per member, due at once and cooling down for four hours after its dispatch; on M1 a
//! task whose trigger reads M1's regenerating pool (one unit every six minutes) against a line
//! hours away, false at every evaluation with the pool's next step as its wake; and on M2 a task at
//! a clock time. Every run is the policy's: each round's evaluation picks one member's task for the
//! device, and its dispatch is admitted, run (its switch notes the member in front) and settled.
//! Then the idle stretch: each minute a policy cycle as actingd's driver asks for it, the evaluation
//! and the host's own idle check on the plans it leaves; no plan is given to the check.
//!
//! - r1: the clock task an hour and a half ahead (before any wake the cooldowns or the activity
//!   profile name). The three rounds pick each member once; over a stretch longer than
//!   `idle.return_home_min_gap_ms` every evaluation names the pool's next step, closer than the
//!   threshold, as the pool task's wake, and the member in front rests exactly once by the
//!   return-home package its game declares (`instance_idle_action`, `run_idle_action`,
//!   `return_home`, the clock task's time its next due time); no other member takes anything.
//! - r2 (the control): the clock task due seven minutes after the stretch begins, within the
//!   threshold (and on none of the pool's steps): the device does not rest before it.
//! - r3 (the work order's item 4): no path cancels a queued idle claim while the Runtime runs (the
//!   cancellations of a claim name their own kinds, a removal's door takes routine entries only, and
//!   a shutdown's cancellation ends the planner with it), but a rest's payload can end on its worker
//!   before it tells
//!   the idle planner its end. The first rest's payload is lost so (the device's next host claim
//!   ends with an operation's error instead of its work, #503 ISO-A's injection): the planner is
//!   told the rest ended, so the member is not left resting; with no work the stretch takes no
//!   second rest; once work holds the member in front (its admission guard, as a keyless observe
//!   holds it) the next stretch rests once.
//!
//! A manual Runtime clock moves by the test's own steps and the captures' millisecond. Every wait
//! returns as soon as what it waits for has happened; `GATE_WAIT` only bounds a broken run.
//! Neutral names only.
//!
//! Second round (CI on the first head: r1 waited for a rest that never ended, r3 for one never told
//! the planner, with nothing said of why): the first cycle of each stretch that is to rest is
//! followed by the rest decided (the planner's phase of the member in front, set before the cycle
//! returns) or claimed, or else by the first condition of a rest that does not hold, in the order
//! the idle check reads them (`check_idle`, then the planner's `settled` and `decide`), each
//! failing with every reading: what the cycle hands the plan, the member in front, what that
//! member shows to the check and the planner's phase of it, each member's plan and whether it
//! counts its runs, the device's plan as the check joins them, every member's claims and the
//! cycle's decisions. A rest decided and never ended names the members' claims. The fixture and
//! what r1 and r3 assert of a rest are as before.
//!
//! Third round (CI on the second head: r1 and r3 read every member's next wake one millisecond
//! ahead): each member's task was triggered by a local interval clock of 1 ms, whose next
//! occurrence the evaluator names as the task's wake and keeps while the task cools down (the
//! earlier of it and the cooldown's end), so no member's plan ever left the threshold. Its trigger
//! is now true at every evaluation with no time of its own near: not before a UTC clock time far
//! past the fixture (`FAR_UNIX_MS`), whose wake is that time; while the task cools down its wake is
//! the cooldown's end, four hours ahead. r2's clock task is due seven minutes after the stretch
//! begins, not eight: eight fell on one of the pool's six-minute steps, and a resting member's plan
//! takes no wake that equals a pool's next step, so from the stretch's third cycle on it would no
//! longer have kept the group from resting. What r1, r2 and r3 assert is as before.
//!
//! Idle plan first slice (0.12.181; the coordinator's ruling of 12-20): the plan a rest is decided
//! by is read as a sleeper's in full, on the same fixture varied (`Variant`; r1 to r3 take `PLAIN`).
//! - s1b: each member's round task triggered by a local interval clock of 1 ms, as the third round
//!   found it, while it cools down four hours: its own wake is the clock's next occurrence, a
//!   millisecond away, but it carries its cooldown's end, which is the plan's wake. The member in
//!   front rests once, its next due time the earliest cooldown's end (the clock task five hours
//!   ahead). Before, the occurrence kept the group from ever resting.
//! - s1c: M2's clock task triggered since noon, its package suspended by the admission after start
//!   (`gate_386_sr3`'s refused package, bound to its own procedure): eligible and deferred with no
//!   wake, it is held back with no time for the plan (#486 ASLEEP-3), and the member in front rests
//!   once, its next due time the earliest cooldown's end. Before, it was due and the group never
//!   rested.
//! - s1d: each member alone on its device under `auto` with no startup package, which can only
//!   rest: each is one whose plan a rest is decided by; once its first check has said that `auto`
//!   lacks its startup package, each rests once within the stretch's first two cycles: M1 with its
//!   round task's cooldown's end as its next due time (no wake from its pool task's step), M2 with
//!   its clock task's time. Before, the pool's step kept M1 from resting.
//!
//! Rest undispatchable (0.12.188; the coordinator's ruling of 12-26), on the same fixture:
//! - u1: M2's clock task due as the stretch begins, M2's availability withdrawn just before: the
//!   evaluator blocks that task `instance_unavailable` with no wake of its own, so the plan of M2
//!   counts it due; M3 in front does not read that plan and rests once, its next due time the
//!   earliest cooldown's end. Before, M2 kept the group from resting for as long as it stayed
//!   unavailable. The other cases: `gate_526_rest_undispatchable`.

use super::gate_369_s6c::{claims_after, head};
use super::gate_373_nav3a::{AWAY, MENU, RETURN_HOME, screens};
use super::gate_386_sr3::{refused_package, write_package};
use super::gate_idle2_auto_host::{admitted, idle_outcomes, packs, rest_record};
use super::instance_workers::{all_events, phases, wait_until};
use super::*;
use crate::codes::{HostCode, IdleCode};
use crate::fact_store::POLICY_INSTANCE_AVAILABLE_KEY;
use crate::idle_action::{MemberRest, device_plan};
use crate::pack_admission::PackAdmissionHold;
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::{
    ConfigParameter, ConfigParameterSource, FactScalar, InstanceStuckRecovery,
    RuntimeConfigManifest, RuntimeLifecyclePhase,
};
use actingcommand_policy::{
    EligibilityState, PolicyEvaluation, SchedulingDecisionState, TaskDecision,
};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, instance_key, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};

/// The members of the device group, their applications and their hosts; M1 is the fixture
/// catalog's instance, whose pool regenerates.
const M1: &str = POLICY_INSTANCE_ALIAS;
const M2: &str = POLICY_INSTANCE_ALIAS_B;
const M3: &str = "fixture-instance-c";
const MEMBERS: [&str; 3] = [M1, M2, M3];
const APPLICATIONS: [&str; 3] = ["neutral.member.a", "neutral.member.b", "neutral.member.c"];
const HOSTS: [&str; 3] = ["fixture-host-a", "fixture-host-b", "fixture-host-c"];
const GROUP: &str = "device.rest";
/// The game and the server of every member's policy identity, the standard-pack root's.
const GAME: &str = "neutral";
const SERVER: &str = "test";
/// Each member's task, due at once and cooling down after its dispatch, by priority.
const ROUND_TASKS: [&str; 3] = [
    "fixture.rest-round-a",
    "fixture.rest-round-b",
    "fixture.rest-round-c",
];
const ROUND_PRIORITIES: [u32; 3] = [300, 200, 100];
/// M1's task on its regenerating pool, and the pool's line it waits for (reached at 21:00 UTC:
/// 10 read at the fixture's noon, one unit every six minutes).
const POOL_TASK: &str = "fixture.rest-pool";
const POOL: &str = "fixture-pool-a";
const POOL_LINE: u64 = 100;
/// M2's task at a clock time.
const CLOCK_TASK: &str = "fixture.rest-clock";
/// A UTC clock time far past every evaluation here (2100-01-01), the fixture catalog's own far
/// time: each member's task is triggered while it has not come.
const FAR_UNIX_MS: u64 = 4_102_444_800_000;
const SEED: u64 = 41;
const PACKAGE_ID: &str = "neutral.test.startup";
/// The response deadline of every run, and of the startup package.
const RUN_DEADLINE_MS: u64 = 600_000;
const STARTUP_DEADLINE_MS: u64 = 60_000;
const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;
/// Every task's declared expected duration.
const E_MS: u64 = MINUTE_MS;
/// How long a member's task cools down after its dispatch.
const COOLDOWN_MS: u64 = 4 * HOUR_MS;
/// `idle.return_home_min_gap_ms`'s default.
const HOME_MS: u64 = 10 * MINUTE_MS;
/// The first round, one minute after the fixture's noon.
const T0: u64 = POLICY_NOW_UNIX_MS + MINUTE_MS;
/// The idle stretch's first cycle, after the three rounds.
const STRETCH: u64 = T0 + 3 * MINUTE_MS;
/// How far after the first round r1's and r3's clock task is: past the stretch, before the end of
/// any task's cooldown.
const CLOCK_AHEAD_MS: u64 = 90 * MINUTE_MS;
/// The cycles of r1's stretch after its first, one a minute: eleven minutes, past the threshold.
const STRETCH_CYCLES: u64 = 11;
const GATE_WAIT: Duration = Duration::from_secs(60);
/// s1b's clock task: five hours after the first round, past every member's cooldown and inside the
/// activity profile.
const CLOCK_PAST_COOLDOWNS_MS: u64 = 5 * HOUR_MS;
/// s1c: the procedure M2's clock task runs, bound to the package the admission after start
/// suspends.
const SUSPENDED_PROCEDURE: &str = "procedure.observe-b";
const TASK_COOLDOWN_ACTIVE: &str = "task_cooldown_active";
const PACK_ADMISSION_SUSPENDED: &str = "pack_admission_suspended";
const INSTANCE_UNAVAILABLE: &str = "instance_unavailable";

/// Idle plan first slice: what the group's fixture varies.
#[derive(Debug, Clone, Copy)]
struct Variant {
    /// s1b: each member's round task triggered by a local interval clock of 1 ms (true at every
    /// evaluation, its next occurrence a millisecond away) instead of the far clock.
    short_clock: bool,
    /// s1c: M2's clock task runs [`SUSPENDED_PROCEDURE`], whose package the admission after start
    /// suspends.
    clock_suspended: bool,
    /// s1d: each member alone on its device (a member of a group of several needs its startup
    /// package for the switch before its run), its own idle action `auto` and no startup package,
    /// instead of `return_home`, the neutral startup package and the device group.
    auto_alone: bool,
}

/// r1 to r3's fixture.
const PLAIN: Variant = Variant {
    short_clock: false,
    clock_suspended: false,
    auto_alone: false,
};

// ---- The catalog.

/// `id` on `instance` with `priority` from the fixture catalog's generic task, triggered at every
/// evaluation with no near time of its trigger's own (not before `FAR_UNIX_MS`: true, its wake
/// that time) and cooling down `COOLDOWN_MS` after its dispatch, so that its wake while it cools
/// down is the cooldown's end; declaring `E_MS`, producing nothing.
fn round_task(base: &Value, id: &str, instance: &str, priority: u32) -> Value {
    let mut spec = base.clone();
    spec["id"] = json!(id);
    spec["scope"] = json!({"kind": "instance", "instance_id": instance});
    spec["priority"] = json!(priority);
    spec["trigger"] = json!({"kind": "not", "predicate": utc_clock_at(FAR_UNIX_MS)});
    spec["cooldown_ms"] = json!(COOLDOWN_MS);
    spec["expected_duration_ms"] = json!(E_MS);
    spec["instance_overrides"] = json!([]);
    spec["produces"] = json!([]);
    spec["on_failure"]["escalation_threshold"] = json!(1000);
    spec["loop_budget"] = json!({
        "daily_limit": 48,
        "window_iteration_limit": 48,
        "max_runtime_ms": 1_800_000
    });
    spec
}

/// M1's task triggered once its regenerating pool reaches `POOL_LINE`: false until 21:00 UTC, its
/// wake the pool's next projection step.
fn pool_task(base: &Value) -> Value {
    let mut spec = round_task(base, POOL_TASK, M1, 250);
    spec["trigger"] = json!({
        "kind": "resource_projection",
        "pool_id": POOL,
        "comparison": "greater_than_or_equal",
        "value": POOL_LINE
    });
    spec["cooldown_ms"] = json!(0);
    spec
}

/// A clock predicate at the UTC clock time `at_ms`: false before it, naming that time as its next
/// occurrence.
fn utc_clock_at(at_ms: u64) -> Value {
    json!({
        "kind": "clock",
        "schedule": {
            "kind": "at",
            "clock_source": {
                "kind": "server",
                "timezone_id": "etc/utc",
                "utc_offset_minutes": 0,
                "dst_offset_minutes": 0,
                "maintenance_drift_ms": 0
            },
            "at_ms": at_ms
        }
    })
}

/// M2's task at the UTC clock time `at_ms`: false before it, naming that time.
fn clock_task(base: &Value, at_ms: u64) -> Value {
    let mut spec = round_task(base, CLOCK_TASK, M2, 150);
    spec["trigger"] = utc_clock_at(at_ms);
    spec["cooldown_ms"] = json!(0);
    spec
}

/// s1b: a local interval clock of 1 ms, true at every evaluation, naming its next occurrence a
/// millisecond away.
fn short_clock() -> Value {
    json!({
        "kind": "clock",
        "schedule": {
            "kind": "interval",
            "clock_source": {"kind": "local"},
            "every_ms": 1,
            "anchor_ms": 0
        }
    })
}

/// The fixture catalog declared V2 (each timeline event with its explicit unbounded validity), its
/// tasks the members' tasks, M1's pool task and M2's clock task at `clock_at_ms`, under its
/// game-wide activity profile (08:00 to 22:00 UTC) scoped to `GAME`, with no interval between
/// dispatches; as `variant` varies it (idle plan first slice).
fn sources(clock_at_ms: u64, variant: Variant) -> CatalogSources {
    let mut sources = policy_sources(1);
    for source in [
        &mut sources.tasks,
        &mut sources.pools,
        &mut sources.activity,
        &mut sources.timeline,
    ] {
        let mut document: Value = serde_json::from_slice(&source.bytes).expect("fixture document");
        document["schema_version"] = json!(actingcommand_policy::SCHEDULING_SCHEMA_VERSION_V2);
        if let Some(events) = document.get_mut("events").and_then(Value::as_array_mut) {
            for event in events {
                event["validity"] = json!({"from_unix_ms": 0, "until_unix_ms": null});
            }
        }
        source.bytes = serde_json::to_vec_pretty(&document).expect("V2 fixture bytes");
    }
    let mut document: Value = serde_json::from_slice(&sources.tasks.bytes).expect("fixture tasks");
    let base = document["tasks"][0].clone();
    let mut tasks = MEMBERS
        .into_iter()
        .zip(ROUND_TASKS)
        .zip(ROUND_PRIORITIES)
        .map(|((member, id), priority)| round_task(&base, id, member, priority))
        .collect::<Vec<_>>();
    if variant.short_clock {
        for task in &mut tasks {
            task["trigger"] = short_clock();
        }
    }
    tasks.push(pool_task(&base));
    let mut clock = clock_task(&base, clock_at_ms);
    if variant.clock_suspended {
        clock["procedure_ref"] = json!(SUSPENDED_PROCEDURE);
    }
    tasks.push(clock);
    document["tasks"] = Value::Array(tasks);
    sources.tasks.bytes = serde_json::to_vec_pretty(&document).expect("task bytes");
    let mut activity: Value =
        serde_json::from_slice(&sources.activity.bytes).expect("fixture activity");
    let mut profile = activity["profiles"][1].clone();
    profile["scope"] = json!({"kind": "game", "game_id": GAME});
    profile["daily_budget"] = json!(48);
    profile["max_window_iterations"] = json!(48);
    profile["minimum_interval_ms"] = json!(1);
    profile["maximum_interval_ms"] = json!(1);
    activity["profiles"] = json!([profile]);
    sources.activity.bytes = serde_json::to_vec_pretty(&activity).expect("activity bytes");
    sources
}

// ---- The host.

/// `gate_ord1c`'s neutral startup package (an application entry): from any screen its one step
/// restarts the instance's application, to `home`, which its recognition pack knows by pixel 0, the
/// fake device's first frame (`AWAY` of `gate_373_nav3a`'s screens). Every run here runs it as its
/// task too, and ends at once on that frame. Shared with `gate_526_rest_quiet`.
pub(super) fn startup_package(root: &TempDir) -> PathBuf {
    let space = json!({"width": 16, "height": 9});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": PACKAGE_ID,
        "execution_mode": "navigable_route",
        "game": GAME,
        "server": SERVER,
        "resolution": space.clone(),
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 2
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": GAME,
        "server_scope": [SERVER],
        "coordinate_space": space.clone(),
        "entry_page": "any",
        "target_page": "home",
        "operations": [
            {"id": "start", "from": "any", "to": "home", "application": {"action": "restart"}}
        ]
    });
    let pack = json!({
        "schema_version": "0.7",
        "game": GAME,
        "server": SERVER,
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [{"type": "color", "id": "page/home",
                     "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": AWAY}]
    });
    let pages = json!({"schema_version": "0.3", "pages": [
        {"id": "neutral/home", "required": ["page/home"], "optional": [], "forbidden": []}
    ]});
    let files: [(&str, Value); 6] = [
        ("control.json", control),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", pack),
        ("resources/recognition/neutral.test.pages.json", pages),
        (
            "resources/navigation/neutral.test.navigation.json",
            json!({"navigation": []}),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in files {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("zip content");
    }
    let path = root.path().join("startup.zip");
    fs::write(&path, zip.finish().expect("finish zip").into_inner())
        .expect("write the startup package");
    path
}

/// s1c: the fixture's procedures as `config` binds them, [`SUSPENDED_PROCEDURE`] at the package
/// `refused`, as actingd binds a scheduled procedure.
fn bound_procedures(refused: &Path) -> ProcedureManifest {
    ProcedureManifest::new(
        ["procedure.observe", SUSPENDED_PROCEDURE, "procedure.detect"]
            .into_iter()
            .map(|procedure_ref| {
                let binding = ProcedureBinding::new(
                    procedure_ref,
                    "operation.observe",
                    vec!["after_observation".to_owned()],
                )
                .expect("a procedure binding");
                if procedure_ref == SUSPENDED_PROCEDURE {
                    binding.with_package_path(refused.to_string_lossy())
                } else {
                    binding
                }
            }),
    )
    .expect("the procedure manifest")
}

/// The configuration in effect: the `idle` section's keys as the assembly renders them from the
/// shipped defaults file, and each member's own `idle.action` `action` (`return_home`, or s1d's
/// `auto`; its thresholds the section's).
fn manifest(members: &[InstanceId], action: &str) -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the shipped defaults file parses");
    let section = actingcommand_runtime_config::idle::SECTION;
    let mut parameters =
        render_parameters(&mechanism_rows(), &[], &defaults, &json!({}), &|_| None)
            .expect("every key resolves")
            .into_iter()
            .filter(|row| row.key.split('.').next() == Some(section))
            .collect::<Vec<_>>();
    for member in members {
        parameters.push(ConfigParameter {
            key: instance_key(
                &crate::failure_identity::identifier_text(member),
                actingcommand_runtime_config::idle::ACTION,
            ),
            value: FactScalar::String(action.to_owned()),
            source: ConfigParameterSource::Explicit,
            settable: false,
        });
    }
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The policy's facts: every member an instance of the neutral game and server on its own host.
fn facts() -> EvaluationFacts {
    let mut facts = policy_facts();
    facts.outcomes.clear();
    facts.instances = MEMBERS
        .into_iter()
        .zip(HOSTS)
        .map(|(member, host)| InstanceSnapshot {
            instance_id: member.to_owned(),
            server_id: SERVER.to_owned(),
            game_id: GAME.to_owned(),
            host_id: host.to_owned(),
            available: true,
            capability_operation_ids: vec!["operation.observe".to_owned()],
            preferred_task_ids: Vec::new(),
        })
        .collect();
    facts
}

/// The policy's resources: the fixture's pool and a host for each member.
fn resources() -> EvaluationResources {
    let mut resources = pending_policy_resources();
    let mut host_c = resources.hosts[0].clone();
    host_c.host_id = HOSTS[2].to_owned();
    resources.hosts.push(host_c);
    resources
}

/// A member's device: emulator-controlled from the start (it registers with its emulator
/// running), its foreground its own `application`, its frames `AWAY` and, after an input, `MENU`;
/// each capture takes the clock's millisecond, as a real open takes time.
fn member_state(clock: &Arc<ManualRuntimeClock>, application: &str) -> Arc<FakeState> {
    let state = Arc::new(FakeState::default());
    for flag in [
        &state.emulator_control,
        &state.observed_open,
        &state.physical_task_geometry,
        &state.transition_capture_after_input,
    ] {
        flag.store(true, Ordering::Release);
    }
    *state.application_id.lock().expect("fake application id") = Some(application.to_owned());
    screens(&state, vec![AWAY, MENU]);
    let moved = Arc::clone(clock);
    *state.capture_hook.lock().expect("capture hook") = Some(Box::new(move || moved.advance(1)));
    state
}

/// An operation's failure, as the fact store refuses a record that is not newer (#503 ISO-A's).
fn operation_failure() -> RuntimeHostError {
    RuntimeHostError::request(
        HostCode::FactObservationNotNewer,
        ContractLocation::PublishFact,
        RuntimeErrorCode::InvalidRequest,
    )
}

/// The wake of the decision of `task_id` on `alias` in `cycle`'s evaluation.
fn decision_wake(cycle: &PolicyCycle, task_id: &str, alias: &str) -> Option<u64> {
    cycle
        .evaluation
        .as_ref()
        .expect("an evaluated cycle")
        .decisions
        .iter()
        .find(|decision| {
            decision.task_id == task_id && decision.instance_id.as_deref() == Some(alias)
        })
        .unwrap_or_else(|| panic!("a decision of {task_id} on {alias}"))
        .next_wake_unix_ms
}

/// Idle plan first slice: the decision of `task_id` on `alias` in `cycle`'s evaluation.
fn decision_on<'a>(cycle: &'a PolicyCycle, task_id: &str, alias: &str) -> &'a TaskDecision {
    let evaluation = cycle.evaluation.as_ref().expect("an evaluated cycle");
    evaluation
        .decisions
        .iter()
        .find(|decision| {
            decision.task_id == task_id && decision.instance_id.as_deref() == Some(alias)
        })
        .unwrap_or_else(|| panic!("a decision of {task_id} on {alias}: {evaluation:#?}"))
}

/// Idle plan first slice: each member's round task in `cycle` (evaluated at `at`) is deferred by its
/// cooldown and carries the cooldown's end beside its own wake, four hours after its round; its own
/// wake is that end with the far clock and (`short`) its clock's next occurrence, within the rest's
/// threshold, with the short one. The earliest of their ends.
fn earliest_cooldown_end(cycle: &PolicyCycle, at: u64, short: bool) -> u64 {
    MEMBERS
        .into_iter()
        .zip(ROUND_TASKS)
        .map(|(member, task_id)| {
            let cooling = decision_on(cycle, task_id, member);
            assert_eq!(
                cooling
                    .reasons
                    .last()
                    .map(|reason| reason.outcome.code().as_str()),
                Some(TASK_COOLDOWN_ACTIVE),
                "{task_id} on {member}: {cooling:?}"
            );
            let until = cooling
                .cooldown_until_unix_ms
                .unwrap_or_else(|| panic!("{task_id} on {member} carries its end: {cooling:?}"));
            assert!(
                (T0 + COOLDOWN_MS..STRETCH + COOLDOWN_MS).contains(&until),
                "{task_id} on {member}: four hours after its round: {until}"
            );
            if short {
                assert!(
                    cooling
                        .next_wake_unix_ms
                        .is_some_and(|wake| wake < at + HOME_MS),
                    "{task_id} on {member}: its clock's next occurrence: {cooling:?}"
                );
            } else {
                assert_eq!(
                    cooling.next_wake_unix_ms,
                    Some(until),
                    "{task_id} on {member}: {cooling:?}"
                );
            }
            until
        })
        .min()
        .expect("three members")
}

/// The group's started host and what its rounds are run with.
struct Group {
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    ids: BTreeMap<&'static str, InstanceId>,
    package: PathBuf,
    facts: EvaluationFacts,
    resources: EvaluationResources,
    _root: TempDir,
}

impl Group {
    /// The group's host at the fixture's noon, its catalog active with M2's clock task at
    /// `clock_at_ms`; each member's stuck recovery off.
    fn start(clock_at_ms: u64) -> Self {
        Self::start_with(clock_at_ms, PLAIN)
    }

    /// [`Self::start`] on the fixture as `variant` varies it (idle plan first slice). With
    /// `clock_suspended` the admission after start has finished when this returns: it suspended the
    /// package [`SUSPENDED_PROCEDURE`] is bound to.
    fn start_with(clock_at_ms: u64, variant: Variant) -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let package = startup_package(&root);
        let ids = MEMBERS
            .into_iter()
            .map(|alias| (alias, instance_id()))
            .collect::<BTreeMap<_, _>>();
        let states = MEMBERS
            .into_iter()
            .zip(APPLICATIONS)
            .map(|(alias, application)| (alias, member_state(&clock, application)))
            .collect::<BTreeMap<_, _>>();
        let startup = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
            .and_then(|request| request.with_response_deadline_ms(STARTUP_DEADLINE_MS))
            .expect("startup package request");
        let off = InstanceStuckRecovery {
            enabled: false,
            cooldown_secs: 600,
        };
        let device = ids.values().copied().min().expect("the group's members");
        let (facts, resources) = (facts(), resources());
        let action = if variant.auto_alone {
            "auto"
        } else {
            "return_home"
        };
        let mut config = config(&root)
            .with_policy_inputs(PolicyInputSnapshot::new(facts.clone(), resources.clone()))
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(
                MEMBERS
                    .into_iter()
                    .map(|alias| (alias.to_owned(), off))
                    .collect(),
            )
            .with_standard_packs_root(Some(packs(root.path(), true)))
            .with_config_manifest(manifest(&ids.values().copied().collect::<Vec<_>>(), action));
        if !variant.auto_alone {
            config = config
                .with_startup_packages(
                    MEMBERS
                        .into_iter()
                        .map(|alias| (alias.to_owned(), startup.clone()))
                        .collect(),
                )
                .with_device_keys(ids.values().map(|id| (*id, device)).collect())
                .with_device_group_names(
                    MEMBERS
                        .into_iter()
                        .map(|alias| (alias.to_owned(), GROUP.to_owned()))
                        .collect(),
                );
        }
        let admission = if variant.clock_suspended {
            let refused = root.path().join("rest-refused-package.zip");
            write_package(&refused, &refused_package(100));
            let (hold, release, finished) = PackAdmissionHold::open();
            config = config
                .with_procedure_manifest(bound_procedures(&refused))
                .with_pack_admission_hold_for_test(hold);
            Some((release, finished))
        } else {
            None
        };
        let host = RuntimeHost::start(
            config,
            Arc::new(FakeProvider::from_entries(MEMBERS.into_iter().map(
                |alias| (alias.to_owned(), ids[alias], Arc::clone(&states[alias])),
            ))),
        )
        .expect("the group's host");
        host.activate_policy_catalog(&sources(clock_at_ms, variant))
            .expect("activate the catalog");
        if let Some((release, finished)) = admission {
            release.send(()).expect("release the admission after start");
            finished
                .recv_timeout(GATE_WAIT)
                .expect("the admission after start finishes");
        }
        Self {
            host,
            clock,
            ids,
            package,
            facts,
            resources,
            _root: root,
        }
    }

    fn sample_capacity(&self) {
        let sample = self
            .host
            .capacity_sampler_for_test()
            .expect("capacity owner");
        sample().expect("capacity sample");
    }

    /// The run request of every run: the startup package with `RUN_DEADLINE_MS`.
    fn request(&self) -> ContainedTaskRequest {
        ContainedTaskRequest::new(self.package.to_string_lossy().into_owned())
            .and_then(|request| request.with_response_deadline_ms(RUN_DEADLINE_MS))
            .expect("the run's request")
    }

    /// One evaluation at `unix_ms` on the policy's inputs, the capacity sampled first; no idle
    /// check.
    fn evaluate(&self, unix_ms: u64) -> PolicyEvaluation {
        self.clock.set_unix_ms(unix_ms);
        self.sample_capacity();
        self.host
            .evaluate_policy_cycle_with_test_inputs(
                &self.facts,
                &self.resources,
                EvaluationTime {
                    unix_ms,
                    monotonic_ms: unix_ms,
                },
                SEED,
                PolicyTrigger::Recovery,
            )
            .unwrap_or_else(|error| panic!("evaluate at {unix_ms}: {error}"))
            .evaluation
            .expect("an evaluated cycle")
    }

    /// One round at `unix_ms`: the evaluation's one pick for the device admitted, run and settled
    /// a success; its switch notes the member in front. Returns that member.
    fn dispatch_round(&self, unix_ms: u64) -> String {
        let evaluation = self.evaluate(unix_ms);
        let picks = evaluation
            .dispatch_intents
            .iter()
            .map(|intent| (intent.task_id.clone(), intent.instance_id.clone()))
            .collect::<Vec<_>>();
        let [(task_id, alias)] = picks.as_slice() else {
            panic!("at {unix_ms}: one pick for the device: {picks:?}");
        };
        let intent = evaluation
            .dispatch_intents
            .iter()
            .find(|intent| intent.task_id == *task_id)
            .expect("the pick's intent")
            .clone();
        let chain = evaluation
            .reason_chains
            .iter()
            .find(|chain| chain.id == intent.reason_chain_id)
            .expect("the intent's reason chain")
            .clone();
        record_policy_approval(&self.host, &intent);
        self.sample_capacity();
        let context = match self
            .host
            .admit_scheduled_policy_dispatch(
                &intent,
                &chain,
                &policy_context(&self.host, &intent),
                &self.request(),
            )
            .unwrap_or_else(|error| panic!("admit {task_id}: {error}"))
        {
            PolicyDispatchAdmission::Granted { context } => context,
            other => panic!("{task_id}'s dispatch is granted: {other:?}"),
        };
        let receipt = self
            .host
            .run_scheduled_contained_task(&context, &self.request())
            .unwrap_or_else(|error| panic!("{task_id}'s run succeeds: {error:?}"));
        let (execution, _) = self
            .host
            .complete_scheduled_policy_run(&context, &receipt)
            .expect("the run settles");
        assert!(
            matches!(execution.outcome, PolicyExecutionOutcome::Succeeded { .. }),
            "{:?}",
            execution.outcome
        );
        assert_eq!(
            self.front(alias).as_deref(),
            Some(alias.as_str()),
            "the switch of {alias}'s run noted it in front"
        );
        alias.clone()
    }

    /// The three rounds, one a minute from `T0`: each member's task is picked once. Returns the
    /// member the last switch left in front.
    fn dispatch_rounds(&self) -> String {
        let picked = (0..3_u64)
            .map(|round| self.dispatch_round(T0 + round * MINUTE_MS))
            .collect::<Vec<_>>();
        assert_eq!(
            picked.iter().map(String::as_str).collect::<BTreeSet<_>>(),
            BTreeSet::from(MEMBERS),
            "each member's task picked once, one a round: {picked:?}"
        );
        picked.last().expect("three rounds").clone()
    }

    /// s1d: one round at `unix_ms` on members alone on their devices (an evaluation may pick one
    /// task on each): the first pick admitted, run and settled a success. Returns its task and
    /// instance.
    fn dispatch_first(&self, unix_ms: u64) -> (String, String) {
        let evaluation = self.evaluate(unix_ms);
        let intent = evaluation
            .dispatch_intents
            .first()
            .unwrap_or_else(|| panic!("at {unix_ms}: a pick: {evaluation:#?}"))
            .clone();
        let chain = evaluation
            .reason_chains
            .iter()
            .find(|chain| chain.id == intent.reason_chain_id)
            .expect("the intent's reason chain")
            .clone();
        record_policy_approval(&self.host, &intent);
        self.sample_capacity();
        let context = match self
            .host
            .admit_scheduled_policy_dispatch(
                &intent,
                &chain,
                &policy_context(&self.host, &intent),
                &self.request(),
            )
            .unwrap_or_else(|error| panic!("admit {}: {error}", intent.task_id))
        {
            PolicyDispatchAdmission::Granted { context } => context,
            other => panic!("{}'s dispatch is granted: {other:?}", intent.task_id),
        };
        let receipt = self
            .host
            .run_scheduled_contained_task(&context, &self.request())
            .unwrap_or_else(|error| panic!("{}'s run succeeds: {error:?}", intent.task_id));
        let (execution, _) = self
            .host
            .complete_scheduled_policy_run(&context, &receipt)
            .expect("the run settles");
        assert!(
            matches!(execution.outcome, PolicyExecutionOutcome::Succeeded { .. }),
            "{:?}",
            execution.outcome
        );
        (intent.task_id, intent.instance_id)
    }

    /// s1d: three rounds of members alone on their devices, one a minute from `T0`, each the
    /// first pick of its evaluation: each member's round task runs once (one that ran cools down
    /// and is picked no more).
    fn dispatch_alone(&self) {
        let picked = (0..3_u64)
            .map(|round| self.dispatch_first(T0 + round * MINUTE_MS))
            .collect::<BTreeSet<_>>();
        assert_eq!(
            picked,
            ROUND_TASKS
                .into_iter()
                .zip(MEMBERS)
                .map(|(task_id, alias)| (task_id.to_owned(), alias.to_owned()))
                .collect::<BTreeSet<_>>(),
            "each member's round task once"
        );
    }

    /// The member the host holds in front of `alias`'s device.
    fn front(&self, alias: &str) -> Option<String> {
        self.host
            .device_front_for_test(alias)
            .expect("the member in front")
    }

    /// One cycle at `unix_ms` as actingd's driver asks for it, the capacity sampled first: the
    /// evaluation, then the host's own idle check on the plans it leaves.
    fn cycle(&self, unix_ms: u64) -> PolicyCycle {
        self.clock.set_unix_ms(unix_ms);
        self.sample_capacity();
        let cycle = self
            .host
            .evaluate_policy_cycle(PolicyTrigger::Recovery)
            .unwrap_or_else(|error| panic!("the cycle at {unix_ms}: {error}"));
        assert!(
            cycle.evaluation.is_some(),
            "the cycle at {unix_ms} is evaluated: {:?}",
            cycle.directive
        );
        cycle
    }

    /// The cycle at `unix_ms`, whose evaluation names the pool's next step, closer than the rest's
    /// threshold, as the wake of M1's pool task: the wake that kept the device from resting.
    fn cycle_with_the_pool_step_ahead(&self, unix_ms: u64) -> PolicyCycle {
        let cycle = self.cycle(unix_ms);
        let step = decision_wake(&cycle, POOL_TASK, M1);
        assert!(
            step.is_some_and(|step| step > unix_ms && step < unix_ms + HOME_MS),
            "at {unix_ms} the pool's next step, closer than the threshold: {step:?}"
        );
        cycle
    }

    /// u1: `alias`'s availability withdrawn at `unix_ms` by a publisher that is none of the
    /// Runtime's own, as `gate_469_h1` withdraws one; no device self-check gates a member here, so
    /// nothing publishes it again.
    fn withdraw_availability(&self, alias: &str, unix_ms: u64) {
        self.clock.set_unix_ms(unix_ms);
        self.host
            .publish_fact(FactRecord {
                scope: FactScope::Instance {
                    instance_id: alias.to_owned(),
                },
                key: POLICY_INSTANCE_AVAILABLE_KEY.to_owned(),
                content: FactContent::Inline {
                    value: ContractFactValue::Boolean(false),
                },
                observed_at_unix_ms: unix_ms,
                expires_at_unix_ms: None,
                ttl_policy: None,
                confidence_milli: 1_000,
                source_detector: "neutral.availability-publisher".to_owned(),
                source_snapshot_id: "snapshot:rest-undispatchable".to_owned(),
                schema_version: "fact.v1".to_owned(),
                resource_bundle_hash: "c".repeat(64),
                invalidate_on: Vec::new(),
            })
            .expect("the availability withdrawn");
    }

    fn rested(&self, alias: &str) -> bool {
        self.host
            .idle_rested_for_test(alias)
            .expect("the idle planner")
    }

    /// Every member's claims as the scheduler holds them now: its holder's kind and its waiting
    /// claims' kinds.
    fn claims(&self) -> String {
        MEMBERS
            .map(|alias| {
                let claims = self
                    .host
                    .instance_claims_for_test(alias)
                    .expect("a member's claims");
                format!("{alias}: {claims:?}")
            })
            .join("; ")
    }

    /// The second round: after the cycle `cycle` at `at`, the idle check of `front`, the member in
    /// front, decided its rest (the planner's phase of it resting or rested, set before the cycle
    /// returns) or claimed it (a claim after `before`); otherwise the first condition of a rest
    /// that does not hold fails, in the order the check reads them, with every reading.
    fn assert_rest_claimed(&self, cycle: &PolicyCycle, front: &str, before: u64, at: u64) {
        let state = self
            .host
            .idle_check_state_for_test(front)
            .expect("what the idle check reads of the member in front");
        if matches!(state.phase.as_deref(), Some("Resting" | "Rested"))
            || !claims_after(&self.host, self.ids[front], before).is_empty()
        {
            return;
        }
        let inputs = self
            .host
            .idle_policy_inputs_for_test()
            .expect("what the idle side hands a cycle");
        let in_front = self.front(front);
        let member_rest = self
            .host
            .idle_member_rest_for_test(front)
            .expect("whether the device's rest is the member's own");
        let plans = MEMBERS.map(|alias| {
            let (plan, counted) = self
                .host
                .idle_plan_and_runs_counted_for_test(alias)
                .expect("a member's plan");
            (alias, plan, counted)
        });
        let (device, uncounted) = device_plan(&plans.map(|(_, plan, counted)| (plan, !counted)));
        let decisions = cycle
            .evaluation
            .as_ref()
            .expect("an evaluated cycle")
            .decisions
            .iter()
            .map(|decision| {
                format!(
                    "{} on {:?}: {:?} {:?} wake {:?} {:?}",
                    decision.task_id,
                    decision.instance_id,
                    decision.state,
                    decision.eligibility,
                    decision.next_wake_unix_ms,
                    decision
                        .reasons
                        .iter()
                        .map(|reason| reason.outcome.code().as_str().to_owned())
                        .collect::<Vec<_>>()
                )
            })
            .collect::<Vec<_>>();
        let readings = format!(
            "at {at}, {front} in front\n{inputs:?}\nin front: {in_front:?}, its rest: \
             {member_rest:?}\n{state:#?}\n{plans:#?}\ndevice plan: {device:?}, uncounted: \
             {uncounted}\nclaims: {}\ndecisions: {decisions:#?}",
            self.claims()
        );
        // What the cycle handed the plan of a rest, then in the idle check's order: the member in
        // front (`check_idle`), what it shows (`check_with_due_task`, `settled`), each member's plan
        // and whether it counts its runs, the device's plan (`device_plan`), and `decide`'s work
        // due and threshold.
        assert_eq!(
            inputs.resters,
            BTreeSet::from(MEMBERS.map(str::to_owned)),
            "every member's plan read as one a rest is decided by: {readings}"
        );
        assert_eq!(
            in_front.as_deref(),
            Some(front),
            "the member the last switch noted is still in front: {readings}"
        );
        assert_eq!(
            member_rest,
            Some(MemberRest::InFront),
            "the device's rest is the member in front's own: {readings}"
        );
        let view = state.view;
        assert!(!view.leased, "no claim holds the device: {readings}");
        assert!(!view.queued, "no request waits for the device: {readings}");
        assert!(
            !view.manual,
            "no work holds the admission guard: {readings}"
        );
        assert_eq!(
            state.phase.as_deref(),
            Some("Active"),
            "the member in front is active: {readings}"
        );
        assert!(
            !view.paused,
            "no pause, blackout or person's wait: {readings}"
        );
        assert!(
            view.emulator_on,
            "its emulator runs as the registry holds it: {readings}"
        );
        for (alias, plan, counted) in plans {
            assert!(plan.is_some(), "{alias} has a plan: {readings}");
            assert!(
                counted,
                "{alias}'s plan counts every run dispatched on it: {readings}"
            );
        }
        let device = device.expect("every member has a plan");
        assert!(
            state
                .in_use_at_unix_ms
                .is_none_or(|in_use| in_use <= device.evaluated_at_unix_ms),
            "the device's plan was evaluated after the member in front was last in use: \
             {readings}"
        );
        for (alias, plan, _) in plans {
            let plan = plan.expect("a plan, as above");
            assert!(!plan.due_now, "no task of {alias} is due: {readings}");
            assert!(
                plan.reading_due_unix_ms
                    .is_none_or(|due| due >= at + HOME_MS),
                "no reading of {alias} within the rest's threshold: {readings}"
            );
            assert!(
                plan.next_wake_unix_ms
                    .is_none_or(|wake| wake >= at + HOME_MS),
                "{alias}'s next wake not within the rest's threshold: {readings}"
            );
        }
        panic!("every condition of a rest read here holds, yet {front} claimed none: {readings}");
    }

    /// The `next_occurrence_unix_ms` of each of `alias`'s `instance_idle_action` records after
    /// `after`, in order.
    fn next_due(&self, alias: &str, after: u64) -> Vec<Option<u64>> {
        let events = all_events(&self.host);
        phases(&events)
            .into_iter()
            .filter(|(event, _)| {
                event.sequence() > after && event.links().instance_id() == Some(&self.ids[alias])
            })
            .filter_map(|(_, phase)| match phase {
                RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                    if outcome.is(IdleCode::Taken) =>
                {
                    Some(
                        outcome
                            .value("next_occurrence_unix_ms")
                            .and_then(Value::as_u64),
                    )
                }
                _ => None,
            })
            .collect()
    }

    /// After `before`: `front`'s one claim, its one `instance_idle_action` record of a rest and the
    /// declared return-home package run, `front` rested; nothing on any other member.
    fn assert_rested_once(&self, front: &str, before: u64) {
        for alias in MEMBERS {
            let rest = alias == front;
            assert_eq!(
                claims_after(&self.host, self.ids[alias], before).len(),
                usize::from(rest),
                "{alias}'s claims"
            );
            let records = idle_outcomes(&self.host, self.ids[alias], before);
            if rest {
                assert_eq!(records, [rest_record()], "{alias} rested once");
            } else {
                assert!(records.is_empty(), "{alias}: nothing recorded: {records:?}");
            }
        }
        assert!(
            admitted(&self.host, before, RETURN_HOME),
            "the rest ran the return-home package the game declares"
        );
        assert!(self.rested(front), "{front} rested in this stretch");
    }

    fn close(self) {
        assert!(
            self.host.fatal_error().expect("runtime health").is_none(),
            "the Runtime goes on"
        );
        self.host.close().expect("close the group's host");
    }
}

// r1: the clock task an hour and a half ahead. The rounds pick each member once, a switch each;
// then over a stretch past the threshold every evaluation names the pool's next step as the pool
// task's wake, closer than the threshold, and the member in front rests exactly once, its rest's
// next due time the clock task's time; no other member takes anything.
#[test]
fn rest_r1_a_group_resting_home_rests_its_member_in_front_once_past_a_pools_steps() {
    let clock_at = T0 + CLOCK_AHEAD_MS;
    let group = Group::start(clock_at);
    let front = group.dispatch_rounds();
    let before = head(&group.host);

    let cycle = group.cycle_with_the_pool_step_ahead(STRETCH);
    group.assert_rest_claimed(&cycle, &front, before, STRETCH);
    assert_eq!(
        group.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest ended; the claims: {}",
        group.claims()
    );
    for minute in 1..=STRETCH_CYCLES {
        group.cycle_with_the_pool_step_ahead(STRETCH + minute * MINUTE_MS);
    }
    group.assert_rested_once(&front, before);
    assert_eq!(
        group.next_due(&front, before),
        [Some(clock_at)],
        "the rest's next due time: the clock task's, not the pool's step"
    );
    assert_eq!(
        group.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "one idle claim ended in the stretch"
    );
    group.close();
}

// r2 (the control): the clock task due seven minutes after the stretch begins, within the
// threshold and on none of the pool's six-minute steps (a resting member's plan takes no wake that
// equals one). Every cycle before it names that time as the task's wake, and no member takes a
// claim or records anything.
#[test]
fn rest_r2_a_task_due_within_the_threshold_keeps_the_group_from_resting() {
    let due_at = STRETCH + 7 * MINUTE_MS;
    let group = Group::start(due_at);
    group.dispatch_rounds();
    let before = head(&group.host);

    let mut now = STRETCH;
    while now < due_at {
        let cycle = group.cycle_with_the_pool_step_ahead(now);
        assert_eq!(
            decision_wake(&cycle, CLOCK_TASK, M2),
            Some(due_at),
            "at {now}: the clock task's time"
        );
        now += MINUTE_MS;
    }
    for alias in MEMBERS {
        assert!(
            claims_after(&group.host, group.ids[alias], before).is_empty(),
            "{alias}: no claim"
        );
        assert!(
            idle_outcomes(&group.host, group.ids[alias], before).is_empty(),
            "{alias}: nothing recorded"
        );
        assert!(!group.rested(alias), "{alias}: no rest");
    }
    group.close();
}

// r3 (the work order's item 4): the first rest's payload is lost on its worker (the device's next
// host claim ends with an operation's error instead of its work). The planner is told the rest
// ended: the member is not left resting, and the stretch counts as rested. A cycle with no work
// takes no second claim. Work holds the member in front during a cycle (its admission guard), which
// ends the stretch; the next cycle rests it once, by the declared package.
#[test]
fn rest_r3_a_rest_whose_payload_is_lost_leaves_the_member_to_rest_in_its_next_stretch() {
    let group = Group::start(T0 + CLOCK_AHEAD_MS);
    let front = group.dispatch_rounds();
    let member = group.ids[front.as_str()];
    let before = head(&group.host);
    group
        .host
        .fail_next_host_claim_for_test(&front, operation_failure())
        .expect("arm the loss of the rest's payload");

    let cycle = group.cycle_with_the_pool_step_ahead(STRETCH);
    group.assert_rest_claimed(&cycle, &front, before, STRETCH);
    wait_until("the lost rest's end told to the idle planner", || {
        group.rested(&front)
    });
    assert_eq!(
        claims_after(&group.host, member, before).len(),
        1,
        "the lost rest's claim"
    );
    assert!(
        idle_outcomes(&group.host, member, before).is_empty(),
        "nothing rested"
    );
    assert!(
        !admitted(&group.host, before, RETURN_HOME),
        "no return-home package ran"
    );

    group.cycle_with_the_pool_step_ahead(STRETCH + MINUTE_MS);
    assert_eq!(
        claims_after(&group.host, member, before).len(),
        1,
        "no second claim in the stretch"
    );

    let admission = group
        .host
        .instance_admission_for_test(&front)
        .expect("the member's admission guard");
    {
        let _work = admission.lock().expect("hold the admission guard");
        group.cycle_with_the_pool_step_ahead(STRETCH + 2 * MINUTE_MS);
    }
    assert!(!group.rested(&front), "the work ended the stretch");

    let after_work = head(&group.host);
    let next = STRETCH + 3 * MINUTE_MS;
    let cycle = group.cycle_with_the_pool_step_ahead(next);
    group.assert_rest_claimed(&cycle, &front, after_work, next);
    assert_eq!(
        group.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the next stretch's rest ended; the claims: {}",
        group.claims()
    );
    group.assert_rested_once(&front, after_work);
    group.close();
}

// s1b (idle plan first slice, item 1): each member's round task on a local interval clock of 1 ms
// while it cools down four hours, the clock task five hours ahead. Each round task's own wake is
// its clock's next occurrence, a millisecond away, as the evaluator gives it, and it carries its
// cooldown's end, which is the plan's wake on a member whose rest reads it: the member in front
// rests exactly once, its next due time the earliest cooldown's end.
#[test]
fn rest_s1b_a_short_clock_in_a_long_cooldown_keeps_the_group_from_resting_no_more() {
    let group = Group::start_with(
        T0 + CLOCK_PAST_COOLDOWNS_MS,
        Variant {
            short_clock: true,
            ..PLAIN
        },
    );
    let front = group.dispatch_rounds();
    let before = head(&group.host);

    let cycle = group.cycle_with_the_pool_step_ahead(STRETCH);
    let earliest = earliest_cooldown_end(&cycle, STRETCH, true);
    group.assert_rest_claimed(&cycle, &front, before, STRETCH);
    assert_eq!(
        group.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest ended; the claims: {}",
        group.claims()
    );
    for minute in 1..=2 {
        group.cycle_with_the_pool_step_ahead(STRETCH + minute * MINUTE_MS);
    }
    group.assert_rested_once(&front, before);
    assert_eq!(
        group.next_due(&front, before),
        [Some(earliest)],
        "the rest's next due time: the earliest cooldown's end"
    );
    group.close();
}

// s1c (idle plan first slice, item 3): M2's clock task, triggered since noon and never served, runs
// a package the admission after start suspended: eligible and deferred with no wake of its own, it
// is held back with no time for the plan of a member whose rest reads it (#486 ASLEEP-3), not due.
// The member in front rests exactly once, its next due time the earliest cooldown's end.
#[test]
fn rest_s1c_a_task_its_suspended_package_holds_keeps_the_group_from_resting_no_more() {
    let group = Group::start_with(
        POLICY_NOW_UNIX_MS,
        Variant {
            clock_suspended: true,
            ..PLAIN
        },
    );
    let front = group.dispatch_rounds();
    let before = head(&group.host);

    let cycle = group.cycle_with_the_pool_step_ahead(STRETCH);
    let held = decision_on(&cycle, CLOCK_TASK, M2);
    assert_eq!(held.state, SchedulingDecisionState::Deferred, "{held:?}");
    assert_eq!(held.eligibility, EligibilityState::True, "{held:?}");
    assert_eq!(held.next_wake_unix_ms, None, "no wake of its own: {held:?}");
    assert_eq!(
        held.reasons
            .last()
            .map(|reason| reason.outcome.code().as_str()),
        Some(PACK_ADMISSION_SUSPENDED),
        "held back by its suspended package: {held:?}"
    );
    let earliest = earliest_cooldown_end(&cycle, STRETCH, false);
    group.assert_rest_claimed(&cycle, &front, before, STRETCH);
    assert_eq!(
        group.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest ended; the claims: {}",
        group.claims()
    );
    for minute in 1..=2 {
        group.cycle_with_the_pool_step_ahead(STRETCH + minute * MINUTE_MS);
    }
    group.assert_rested_once(&front, before);
    assert_eq!(
        group.next_due(&front, before),
        [Some(earliest)],
        "the rest's next due time: the earliest cooldown's end"
    );
    group.close();
}

// u1 (rest undispatchable): M2's clock task due as the stretch begins and M2 unavailable by then: the
// evaluation blocks the task at placement, eligible, `instance_unavailable`, no wake of its own.
// The member in front, another, rests exactly once, its next due time the earliest cooldown's end.
#[test]
fn rest_u1_an_unavailable_members_task_due_keeps_the_group_from_resting_no_more() {
    let group = Group::start(STRETCH);
    let front = group.dispatch_rounds();
    assert_ne!(front, M2, "the member in front is another than M2");
    let before = head(&group.host);

    group.withdraw_availability(M2, STRETCH);
    let cycle = group.cycle_with_the_pool_step_ahead(STRETCH);
    let held = decision_on(&cycle, CLOCK_TASK, M2);
    assert_eq!(held.state, SchedulingDecisionState::Blocked, "{held:?}");
    assert_eq!(held.eligibility, EligibilityState::True, "{held:?}");
    assert_eq!(held.next_wake_unix_ms, None, "no wake of its own: {held:?}");
    assert_eq!(
        held.reasons
            .last()
            .map(|reason| reason.outcome.code().as_str()),
        Some(INSTANCE_UNAVAILABLE),
        "blocked for its instance: {held:?}"
    );
    let earliest = earliest_cooldown_end(&cycle, STRETCH, false);
    group.assert_rest_claimed(&cycle, &front, before, STRETCH);
    assert_eq!(
        group.host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest ended; the claims: {}",
        group.claims()
    );
    for minute in 1..=2 {
        group.cycle_with_the_pool_step_ahead(STRETCH + minute * MINUTE_MS);
    }
    group.assert_rested_once(&front, before);
    assert_eq!(
        group.next_due(&front, before),
        [Some(earliest)],
        "the rest's next due time: the earliest cooldown's end"
    );
    group.close();
}

// s1d (idle plan first slice, item 4): each member alone on its device under `auto` with no startup
// package, which can only rest: each is one whose plan a rest is decided by, none a sleeper. Once
// its first check has said that `auto` lacks its startup package, each rests exactly once by the
// declared package within the stretch's first two cycles: M1, whose pool task names the pool's next
// step closer than the threshold, with its round task's cooldown's end as its next due time, M2
// with its clock task's time.
#[test]
fn rest_s1d_auto_without_a_startup_package_rests_as_a_rest_is_decided() {
    let clock_at = T0 + CLOCK_AHEAD_MS;
    let group = Group::start_with(
        clock_at,
        Variant {
            auto_alone: true,
            ..PLAIN
        },
    );
    let inputs = group
        .host
        .idle_policy_inputs_for_test()
        .expect("what the idle side hands a cycle");
    assert!(
        inputs.sleepers.is_empty(),
        "no member can sleep: {inputs:?}"
    );
    assert_eq!(
        inputs.resters,
        BTreeSet::from(MEMBERS.map(str::to_owned)),
        "every member's plan read as one a rest is decided by: {inputs:?}"
    );
    group.dispatch_alone();
    let before = head(&group.host);

    // A member's first check says that `auto` lacks its startup package (the lease sweep's first
    // check may have said it already); a check after it rests the member.
    group.cycle_with_the_pool_step_ahead(STRETCH);
    let cycle = group.cycle_with_the_pool_step_ahead(STRETCH + MINUTE_MS);
    let m1_end = decision_on(&cycle, ROUND_TASKS[0], M1)
        .cooldown_until_unix_ms
        .expect("M1's round task carries its cooldown's end");
    for alias in MEMBERS {
        wait_until("each member's rest told to the idle planner", || {
            group.rested(alias)
        });
    }
    let rest = rest_record();
    for alias in MEMBERS {
        assert_eq!(
            claims_after(&group.host, group.ids[alias], before).len(),
            1,
            "{alias}: its rest's claim"
        );
        let rests = idle_outcomes(&group.host, group.ids[alias], before)
            .iter()
            .filter(|record| **record == rest)
            .count();
        assert_eq!(rests, 1, "{alias} rested once");
    }
    assert!(
        admitted(&group.host, before, RETURN_HOME),
        "the rests ran the return-home package the game declares"
    );
    assert_eq!(
        group.next_due(M1, before),
        [Some(m1_end)],
        "M1's next due time: its round task's cooldown's end, not its pool's step"
    );
    assert_eq!(
        group.next_due(M2, before),
        [Some(clock_at)],
        "M2's next due time: its clock task's"
    );
    group.close();
}
