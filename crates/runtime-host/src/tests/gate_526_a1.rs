// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 A1 (`actingd-config` revision 57; `contracts/runtime-config.md`, "The `idle`
//! section"): `idle.action` `return_home`, `auto`'s rest alone, on emulator instances. The planner
//! on a manual clock with neutral instances and the scheduler's plan as fixed inputs, and the host
//! with the scripted emulator of `gate_idle1p` (X: `start_emulator`, a startup package) and the
//! neutral standard-pack root of `gate_373_nav3a` (game `neutral`, server `test`).
//!
//! - (b) Below `idle.return_home_min_gap_ms` nothing; from it a rest, however far the next task is
//!   or with none planned, also without a startup package; one rest per idle stretch, and no higher
//!   tier ever. Through the host a gap of a day rests X once by its game's return-home package,
//!   recorded as `auto`'s rest, nothing stopped or kept, and later checks, a day away or with no
//!   task planned, take no claim.
//! - (c) What the idle side hands the evaluator as a policy cycle starts (the closed instances,
//!   those held stopped or closed, the sleepers) is the same under `return_home` as under `none`,
//!   before and after a rest; under `close_app` the same instance is a sleeper. Since 0.12.180 (the
//!   coordinator's ruling of 12-20) the set the idle plan alone reads as a sleeper's names it under
//!   `return_home` (its rest's plan), and nothing under `close_app`; since 0.12.195 (the owner's ruling
//!   of 12-27, relief's last resort) it names it under `none` too.
//! - (d) Relief stops it last (since 0.12.195, the owner's ruling of 12-27; before, never): of two idle
//!   emulators the one under `stop_emulator` is stopped first though the other comes first by alias,
//!   and with only `return_home` instances on, one after the other is stopped (fix round 1: the first
//!   a whole confirm time after the one that would have stopped another).
//! - (e) A game that declares no return-home package for the server: no run, one
//!   `instance_idle_action_unsupported` (`return_home`, `maintenance`) across two stretches.
//! - (g) The console's `ui` connection sets an instance's `idle.return_home_min_gap_ms`, now
//!   `daily`; the section's key stays hidden and is refused there.
//! - A restart into `return_home` of an instance its first start kept closed under `stop_emulator`:
//!   its kept row is restored, the restart's first check wakes it at once for the switch
//!   (`idle_wake_cause` `action_changed`), not at its planned wake, and the wake's configured start
//!   starts its emulator.
//!
//! Every wait returns as soon as what it waits for has happened; `GATE_WAIT` only bounds a broken
//! run.

use super::emulator_controller::stopped_state;
use super::gate_369_s6c::{GATE_WAIT, claims_after, connectivity, head};
use super::gate_373_nav3a::{AWAY, LEAD, MENU, RETURN_HOME, screens};
use super::gate_503_memr::{
    A, B, CONFIRM_MS, GIB, NOW, commit_at, idle_plan, plans, relief_count, relief_host,
    relief_records, relieve,
};
use super::gate_idle1p::{
    NOW_UNIX_MS, WAKE_UNIX_MS, X_ALIAS, emulator_starts, kept_history, kept_rows, no_plan, stops,
    x_plan_at, x_row, x_state,
};
use super::gate_idle2_auto_host::{admitted, idle_outcomes, packs, rest_record, x_identity};
use super::instance_workers::{all_events, phases};
use super::*;
use crate::codes::{HostCode, IdleCode, IdleLocation, IdleWakeCause};
use crate::host::ui_gate::ui_may_set;
use crate::idle_action::{IdleEnd, IdlePlan, IdlePlanner, IdleStep, IdleView};
use actingcommand_contract::{
    ConfigSettingChange, FactScalar, InstanceStuckRecovery, RuntimeChannel, RuntimeConfigManifest,
    RuntimeLifecyclePhase,
};
use actingcommand_host_metrics::NetworkConnectivity;
use actingcommand_runtime_config::idle::RETURN_HOME_MIN_GAP_MS;
use actingcommand_runtime_config::{
    DefaultsFile, IdleAction, IdleConfig, UiTier, annotate_settable, instance_key, mechanism_rows,
    render_parameters, ui_tier,
};
use serde_json::{Value, json};

const MINUTE_MS: u64 = 60_000;
/// A day, the longest gap the scheduler plans.
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;
/// The planner's manual clock's first reading.
const T0: u64 = 1_800_000_000_000;
const NODE: &str = "node-a";
/// `idle.return_home_min_gap_ms`'s default.
const HOME_MS: u64 = 10 * MINUTE_MS;
/// `idle.min_gap_ms`'s default.
const CLOSE_MS: u64 = 30 * MINUTE_MS;
/// The two wake leads' defaults.
const WAKE_LEAD_MS: u64 = 5 * MINUTE_MS;
/// A gap of 20 min: from the rest's threshold, below `idle.min_gap_ms`.
const REST_GAP_MS: u64 = 20 * MINUTE_MS;

/// The idle keys in effect with `action` and the defaults otherwise.
const fn idle_keys(action: IdleAction) -> IdleConfig {
    IdleConfig {
        action,
        min_gap_ms: CLOSE_MS,
        close_app_wake_lead_ms: WAKE_LEAD_MS,
        stop_emulator_wake_lead_ms: WAKE_LEAD_MS,
    }
}

/// `return_home` with the default threshold.
const fn return_home() -> IdleConfig {
    idle_keys(IdleAction::ReturnHome(HOME_MS))
}

/// An instance in no one's use, its emulator running, that every action can bring back.
fn free() -> IdleView {
    IdleView {
        emulator_on: true,
        app_wakeable: true,
        emulator_wakeable: true,
        ..IdleView::default()
    }
}

/// A plan evaluated at `at` with no due task and the instance's next wake `next_wake`.
const fn plan(at: u64, next_wake: Option<u64>) -> Option<IdlePlan> {
    Some(IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: false,
        next_wake_unix_ms: next_wake,
        reading_due_unix_ms: None,
    })
}

/// The rest for a next due task at `next_due`, bounded by the threshold.
const fn rest(next_due: Option<u64>) -> IdleStep {
    IdleStep::Rest {
        next_due_unix_ms: next_due,
        within_ms: HOME_MS,
    }
}

fn instance_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration actingd assembles for X over the defaults file: X's entry names
/// `start_emulator` and the idle action `action`.
fn manifest(x: InstanceId, action: &str) -> RuntimeConfigManifest {
    let id = instance_text(x);
    let file = json!({"instances": [{
        "instance_id": id,
        "start_emulator": true,
        "idle": {"action": action}
    }]});
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        std::slice::from_ref(&id),
        &defaults,
        &file,
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// A start of the Runtime on `root` with X alone under the idle action `action`, on `clock`, with
/// the standard-pack root `packs` when given; X's stuck recovery off. Workflow #526 rest withheld:
/// shared with `gate_526_rest_withheld`.
pub(super) fn start_x(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    x: InstanceId,
    state: &Arc<FakeState>,
    action: &str,
    packs: Option<PathBuf>,
) -> RuntimeHost {
    let package_path = root.path().join("a1-startup-package.zip");
    fs::write(&package_path, neutral_contained_task_package(true)).expect("write startup package");
    let startup = ContainedTaskRequest::new(package_path.to_string_lossy().into_owned())
        .and_then(|request| request.with_response_deadline_ms(60_000))
        .expect("startup package request");
    let (read, _reads) = connectivity(Vec::new(), NetworkConnectivity::Internet);
    let config = config(root)
        .with_runtime_clock(clock.clone())
        .with_stuck_recovery(BTreeMap::from([(
            X_ALIAS.to_owned(),
            InstanceStuckRecovery {
                enabled: false,
                cooldown_secs: 600,
            },
        )]))
        .with_emulator_autostart(vec![X_ALIAS.to_owned()])
        .with_network_connectivity_for_test(read)
        .with_startup_packages(BTreeMap::from([(X_ALIAS.to_owned(), startup)]))
        .with_standard_packs_root(packs)
        .with_config_manifest(manifest(x, action));
    RuntimeHost::start(
        config,
        Arc::new(FakeProvider::from_entries([(
            X_ALIAS.to_owned(),
            x,
            Arc::clone(state),
        )])),
    )
    .expect("the start")
}

/// X's plan evaluated at `at`: no task due, the next one `gap` away (none: no task planned).
fn x_plan(at: u64, gap: Option<u64>) -> BTreeMap<String, IdlePlan> {
    BTreeMap::from([(
        X_ALIAS.to_owned(),
        IdlePlan {
            evaluated_at_unix_ms: at,
            due_now: false,
            next_wake_unix_ms: gap.map(|gap| at + gap),
            reading_due_unix_ms: None,
        },
    )])
}

// (b) Below the threshold nothing; from it a rest, however far the next task is or with none
// planned, and on an instance that could be brought back from nothing (a rest needs no way back,
// so no warning). One rest per idle stretch: rested, later plans with the next task an hour or a
// day away, or none planned, take nothing; no wake is owed, nothing is kept, closed or stopped.
#[test]
fn a1_p1_from_its_threshold_one_rest_per_stretch_however_far_the_next_task_and_never_more() {
    let unwakeable = IdleView {
        app_wakeable: false,
        emulator_wakeable: false,
        ..free()
    };
    for (view, gap, expected) in [
        (free(), Some(HOME_MS - 1), None),
        (free(), Some(HOME_MS), Some(rest(Some(T0 + HOME_MS)))),
        (free(), Some(CLOSE_MS), Some(rest(Some(T0 + CLOSE_MS)))),
        (free(), Some(DAY_MS), Some(rest(Some(T0 + DAY_MS)))),
        (free(), None, Some(rest(None))),
        (unwakeable, Some(DAY_MS), Some(rest(Some(T0 + DAY_MS)))),
        (unwakeable, None, Some(rest(None))),
    ] {
        let step = IdlePlanner::default().check(
            NODE,
            &return_home(),
            view,
            plan(T0, gap.map(|gap| T0 + gap)),
            T0,
        );
        assert_eq!(step, expected, "gap {gap:?} {view:?}");
    }

    let mut planner = IdlePlanner::default();
    let next_due = T0 + REST_GAP_MS;
    assert_eq!(
        planner.check(NODE, &return_home(), free(), plan(T0, Some(next_due)), T0),
        Some(rest(Some(next_due)))
    );
    planner.finished(NODE, IdleEnd::Done);
    assert!(planner.rested(NODE));
    for (now, next_wake) in [
        (T0 + MINUTE_MS, Some(T0 + 60 * MINUTE_MS)),
        (T0 + 2 * MINUTE_MS, Some(T0 + DAY_MS)),
        (T0 + 3 * MINUTE_MS, None),
    ] {
        assert_eq!(
            planner.check(NODE, &return_home(), free(), plan(now, next_wake), now),
            None,
            "{now}: no second rest and no higher tier in the stretch"
        );
    }
    assert!(planner.rested(NODE));
    assert_eq!(planner.planned_wake(NODE), None, "no wake owed");
    assert!(planner.closed().is_empty(), "nothing kept");
    assert!(!planner.emulator_held_stopped(NODE));
    assert!(planner.applications_held_closed().is_empty());
    assert!(planner.owing_wakes().is_empty());
}

// (b) through the host: a day to X's next task, past every threshold of `auto`, rests X once by
// the return-home package its game declares, recorded as `auto`'s rest (`instance_idle_action`,
// `run_idle_action`, `return_home`); nothing is stopped and nothing kept in `host.idle_state`.
// Later checks, the next task a day away and then none planned, take no claim.
#[test]
fn a1_h1_a_rest_runs_once_however_far_the_next_task_and_nothing_is_stopped_or_kept() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let x = instance_id();
    let state = x_state();
    screens(&state, vec![AWAY, MENU]);
    let host = start_x(
        &root,
        &clock,
        x,
        &state,
        "return_home",
        Some(packs(root.path(), true)),
    );
    let before = head(&host);

    host.check_idle_instances_with_identities_for_test(
        &x_plan(NOW_UNIX_MS, Some(DAY_MS)),
        &x_identity(),
    )
    .expect("the idle check");
    assert_eq!(
        host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "X's rest ended"
    );
    assert_eq!(idle_outcomes(&host, x, before), [rest_record()]);
    assert!(
        admitted(&host, before, RETURN_HOME),
        "the rest ran the return-home package the game declares"
    );
    assert_eq!(stops(&state), 0, "a rest stops nothing");
    assert_eq!(
        kept_rows(&host),
        Some(Vec::new()),
        "a rested instance is not kept in host.idle_state"
    );

    let after_rest = head(&host);
    for (minutes, gap) in [(1, Some(DAY_MS)), (2, None)] {
        let now = NOW_UNIX_MS + minutes * MINUTE_MS;
        clock.set_unix_ms(now);
        host.check_idle_instances_with_identities_for_test(&x_plan(now, gap), &x_identity())
            .expect("a later idle check");
    }
    assert!(
        claims_after(&host, x, after_rest).is_empty(),
        "no second rest and no higher tier in the stretch"
    );
    assert_eq!(stops(&state), 0);
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "the Runtime goes on"
    );
    host.close().expect("close the host");
}

// (c) The same input under `none` and under `return_home`: what the idle side hands the evaluator as
// a policy cycle starts (the closed instances, those whose emulator is held stopped or whose
// application is held closed, and the sleepers of the look ahead) is the same, all empty, at the
// start and after a check that rests X under `return_home` (and takes nothing under `none`). Under
// `close_app`, which may close the application, X is a sleeper. The coordinator's ruling of 12-20
// (0.12.180): the instances whose plan a rest is decided by, which the idle plan alone reads as a
// sleeper's (no wake from a gate without a time or a pool's next step), name X under `return_home`,
// at the start and after the rest, and nothing under `close_app`. Since 0.12.195 (relief's last
// resort) they name X under `none` too: relief alone reads that plan, for the wake of its stop.
#[test]
fn a1_h2_the_scheduler_reads_it_as_none() {
    let inputs_of = |action: &str, ends: u64| {
        let root = TempDir::new().expect("tempdir");
        let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
        let x = instance_id();
        let state = x_state();
        screens(&state, vec![AWAY, MENU]);
        let host = start_x(
            &root,
            &clock,
            x,
            &state,
            action,
            Some(packs(root.path(), true)),
        );
        let at_start = host
            .idle_policy_inputs_for_test()
            .expect("the cycle's idle inputs at the start");
        host.check_idle_instances_with_identities_for_test(
            &x_plan(NOW_UNIX_MS, Some(REST_GAP_MS)),
            &x_identity(),
        )
        .expect("the idle check");
        assert_eq!(
            host.await_idle_action_ends_for_test(ends, GATE_WAIT),
            Some(ends),
            "{action}: the idle actions ended"
        );
        let after = host
            .idle_policy_inputs_for_test()
            .expect("the cycle's idle inputs after the check");
        host.close().expect("close the host");
        (at_start, after)
    };

    let (none_start, none_after) = inputs_of("none", 0);
    let (home_start, home_after) = inputs_of("return_home", 1);
    for (home, none, at) in [
        (&home_start, &none_start, "at the start"),
        (&home_after, &none_after, "after a rest"),
    ] {
        assert_eq!(
            (
                &home.closed,
                &home.held_stopped,
                &home.held_closed,
                &home.sleepers
            ),
            (
                &none.closed,
                &none.held_stopped,
                &none.held_closed,
                &none.sleepers
            ),
            "{at}: the evaluator reads it as none"
        );
        for set in [
            &home.closed,
            &home.held_stopped,
            &home.held_closed,
            &home.sleepers,
        ] {
            assert!(set.is_empty(), "{at}: {home:?} {none:?}");
        }
        assert_eq!(
            home.resters,
            BTreeSet::from([X_ALIAS.to_owned()]),
            "{at}: the coordinator's ruling of 12-20, its rest's plan read as a sleeper's"
        );
        assert_eq!(
            none.resters,
            BTreeSet::from([X_ALIAS.to_owned()]),
            "{at}: under none, the plan relief's last resort reads"
        );
    }
    let (close_start, _) = inputs_of("close_app", 0);
    assert!(close_start.sleepers.contains(X_ALIAS), "{close_start:?}");
    assert!(close_start.resters.is_empty(), "{close_start:?}");
}

// (d) The planner lets relief stop an instance under `return_home` only as its last resort (the same
// view under `stop_emulator` as any other; since 0.12.195, the owner's ruling of 12-27: before,
// never). Through the host, the commit below the relief line for the confirm time: of A
// (`return_home`) and B (`stop_emulator`), both idle alike, A first by alias, B alone is stopped;
// with A and B both under `return_home`, nothing at the confirm time (fix round 1: the last resort
// always waits another), A's is stopped after another, and B's after one more, and nothing is told
// unavailable.
#[test]
fn a1_h3_relief_stops_it_only_once_no_other_is_left() {
    let planner = IdlePlanner::default();
    let at_rest = Some(idle_plan(NOW));
    assert!(!free().may_stop_emulator(return_home().action));
    assert!(!planner.may_relieve(A, &return_home(), free(), at_rest, NOW));
    assert!(planner.may_relieve_always_on(A, &return_home(), free(), at_rest, NOW));
    let stop = idle_keys(IdleAction::StopEmulator);
    assert!(planner.may_relieve(A, &stop, free(), at_rest, NOW));
    assert!(!planner.may_relieve_always_on(A, &stop, free(), at_rest, NOW));

    let both = |at: u64| plans(&[(A, idle_plan(at)), (B, idle_plan(at))]);
    {
        let root = TempDir::new().expect("tempdir");
        let (a, b) = (instance_id(), instance_id());
        let (a_state, b_state) = (x_state(), x_state());
        let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
        let commit = commit_at(4 * GIB);
        let host = relief_host(
            &root,
            &clock,
            &commit,
            &[
                (A, a, &a_state, "return_home"),
                (B, b, &b_state, "stop_emulator"),
            ],
            json!({}),
        );
        relieve(&host, &both(NOW));
        clock.advance(CONFIRM_MS);
        relieve(&host, &both(NOW + CONFIRM_MS));
        assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
        assert_eq!(
            (stops(&a_state), stops(&b_state)),
            (0, 1),
            "B's alone, though A comes first by alias"
        );
        assert!(relief_records(&host, HostCode::EmulatorReliefUnavailable).is_empty());
    }

    let root = TempDir::new().expect("tempdir");
    let (a, b) = (instance_id(), instance_id());
    let (a_state, b_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(NOW, 0));
    let commit = commit_at(4 * GIB);
    let host = relief_host(
        &root,
        &clock,
        &commit,
        &[
            (A, a, &a_state, "return_home"),
            (B, b, &b_state, "return_home"),
        ],
        json!({}),
    );
    relieve(&host, &both(NOW));
    clock.advance(CONFIRM_MS);
    relieve(&host, &both(NOW + CONFIRM_MS));
    assert_eq!(
        (stops(&a_state), stops(&b_state)),
        (0, 0),
        "nothing at the confirm time"
    );
    clock.advance(CONFIRM_MS);
    relieve(&host, &both(NOW + 2 * CONFIRM_MS));
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!((stops(&a_state), stops(&b_state)), (1, 0), "one alone");
    relieve(&host, &both(NOW + 2 * CONFIRM_MS));
    clock.advance(CONFIRM_MS);
    relieve(&host, &both(NOW + 3 * CONFIRM_MS));
    assert_eq!(host.await_idle_action_ends_for_test(2, GATE_WAIT), Some(2));
    assert_eq!((stops(&a_state), stops(&b_state)), (1, 1), "then the other");
    assert!(relief_records(&host, HostCode::EmulatorReliefUnavailable).is_empty());
    assert_eq!(relief_count(&host), 2, "the two stops alone told");
}

// (e) A game root that declares no return-home package for the server: under `return_home` no
// package runs, and one `instance_idle_action_unsupported` (`run_idle_action`, `return_home`,
// `maintenance`) is recorded across two idle stretches of one start, nothing else.
#[test]
fn a1_h4_without_a_declared_return_home_package_no_rest_runs_and_one_warning_says_so() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let x = instance_id();
    let state = x_state();
    screens(&state, vec![AWAY, MENU]);
    let host = start_x(
        &root,
        &clock,
        x,
        &state,
        "return_home",
        Some(packs(root.path(), false)),
    );
    let before = head(&host);

    host.check_idle_instances_with_identities_for_test(
        &x_plan(NOW_UNIX_MS, Some(REST_GAP_MS)),
        &x_identity(),
    )
    .expect("the first stretch's check");
    assert_eq!(host.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));

    // Work holds X (its admission guard, as a keyless observe does), which ends the stretch; a
    // plan made after it asks for a rest again.
    let admission = host
        .instance_admission_for_test(X_ALIAS)
        .expect("X's admission guard");
    let worked = NOW_UNIX_MS + MINUTE_MS;
    clock.set_unix_ms(worked);
    {
        let _work = admission.lock().expect("hold X's admission guard");
        host.check_idle_instances_with_identities_for_test(
            &x_plan(worked, Some(REST_GAP_MS)),
            &x_identity(),
        )
        .expect("the check during the work");
    }
    let settled = worked + MINUTE_MS;
    clock.set_unix_ms(settled);
    host.check_idle_instances_with_identities_for_test(
        &x_plan(settled, Some(REST_GAP_MS)),
        &x_identity(),
    )
    .expect("the second stretch's check");
    assert_eq!(host.await_idle_action_ends_for_test(2, GATE_WAIT), Some(2));

    let warning = format!(
        "{} {} return_home maintenance",
        IdleCode::Unsupported.as_str(),
        IdleLocation::Action.as_str()
    );
    assert_eq!(
        idle_outcomes(&host, x, before),
        [warning],
        "one warning per start and instance, and no rest recorded"
    );
    assert!(
        !admitted(&host, before, LEAD),
        "no package runs for a rest the game does not declare"
    );
    assert_eq!(stops(&state), 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// (g) Each instance's `idle.return_home_min_gap_ms` is `daily`, so the console's `ui` connection
// sets it: completed, the setting in effect reported; the section's key stays hidden and is
// refused there (`channel_request_refused` naming it).
#[test]
fn a1_h5_the_console_sets_each_instance_s_rest_threshold() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let x = instance_id();
    let state = x_state();
    let host = start_x(&root, &clock, x, &state, "return_home", None);
    let own = instance_key(&instance_text(x), RETURN_HOME_MIN_GAP_MS);
    assert_eq!(ui_tier(&own), UiTier::Daily);
    assert!(ui_may_set(&own));
    assert_eq!(ui_tier(RETURN_HOME_MIN_GAP_MS), UiTier::Hidden);
    assert!(!ui_may_set(RETURN_HOME_MIN_GAP_MS));

    let mut ui = TestClient::connect(&host);
    let bind = ui.request(RuntimeOperation::BindChannel {
        channel: RuntimeChannel::Ui,
        via: None,
        initiator: None,
    });
    assert_eq!(ui.send(&bind).state(), RuntimeReceiptState::Completed);
    let set = |key: &str| RuntimeOperation::ConfigureSettings {
        expected_version: None,
        changes: vec![ConfigSettingChange {
            key: key.to_owned(),
            value: Some(json!(900_000)),
        }],
    };

    let own_set = ui.request(set(own.as_str()));
    let receipt = ui.send(&own_set);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert_eq!(receipt.channel(), Some(RuntimeChannel::Ui));
    let Some(RuntimeResult::SettingsConfigured { settings, .. }) = receipt.result() else {
        panic!("a settings receipt: {receipt:?}");
    };
    assert!(
        settings
            .iter()
            .any(|setting| setting.key == own && setting.value == FactScalar::DurationMs(900_000)),
        "{settings:?}"
    );

    let section_set = ui.request(set(RETURN_HOME_MIN_GAP_MS));
    let refused = ui.send(&section_set);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    assert_eq!(refused.outcome().code().as_str(), "channel_request_refused");
    assert_eq!(
        refused.outcome().value("config_key"),
        Some(&json!(RETURN_HOME_MIN_GAP_MS))
    );
    drop(ui);
    host.close().expect("close the host");
}

/// How the configured emulator start a wake queued ends (one report line each).
const START_ENDS: [HostCode; 4] = [
    HostCode::EmulatorAutostartStarted,
    HostCode::EmulatorAutostartPreparationFailed,
    HostCode::EmulatorAutostartFailed,
    HostCode::EmulatorAutostartSkipped,
];

/// X's `instance_idle_action` records after `after`, in order: each one's `operation`,
/// `idle_action` and `idle_wake_cause` (when it has one).
fn idle_wakes(host: &RuntimeHost, x: InstanceId, after: u64) -> Vec<String> {
    let events = all_events(host);
    phases(&events)
        .into_iter()
        .filter(|(event, _)| event.sequence() > after && event.links().instance_id() == Some(&x))
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                if outcome.is(IdleCode::Taken) =>
            {
                let text = |key: &str| {
                    outcome
                        .value(key)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                };
                Some(
                    [
                        text("operation"),
                        text("idle_action"),
                        text("idle_wake_cause"),
                    ]
                    .join(" ")
                    .trim_end()
                    .to_owned(),
                )
            }
            _ => None,
        })
        .collect()
}

// The review's first note: X kept closed by its first start under `stop_emulator` (a gap of 4 h),
// then a restart into `return_home` well before X's planned wake, X's emulator stopped as the
// action left it. The restart restores X's kept row; its first check (the lease sweep's may be the
// one that takes it), before any plan, wakes X at once for the switch (`instance_idle_action`
// `queue_idle_wake`, `stop_emulator`, `idle_wake_cause` `action_changed`), not at the planned wake;
// and the wake's configured start reads X's emulator stopped and starts it.
#[test]
fn a1_h6_a_restart_into_return_home_wakes_an_instance_kept_closed_at_once() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let x = instance_id();
    // The first start: a gap of 4 h stops X's emulator (an unscripted Stop is confirmed).
    let state = x_state();
    let first = start_x(&root, &clock, x, &state, "stop_emulator", None);
    first
        .check_idle_instances_for_test(&x_plan_at(NOW_UNIX_MS))
        .expect("the idle check");
    assert_eq!(first.await_idle_action_ends_for_test(1, GATE_WAIT), Some(1));
    assert_eq!(stops(&state), 1, "stop_emulator stopped X's emulator");
    assert_eq!(
        kept_rows(&first),
        Some(vec![x_row(Some(WAKE_UNIX_MS))]),
        "X is kept closed with its wake"
    );
    let closed = head(&first);
    first.close().expect("close the first host");

    // The restart into `return_home`, well before the wake. X's emulator is stopped (no port, an
    // open on its pending endpoint refused); the wake's configured start reads it so.
    let restarted_at = NOW_UNIX_MS + 30 * MINUTE_MS;
    clock.set_unix_ms(restarted_at);
    let state = x_state();
    state.emulator.rebind(None);
    state.refuse_pending_opens.store(true, Ordering::Release);
    state.emulator.script_read(stopped_state());
    let host = start_x(&root, &clock, x, &state, "return_home", None);
    assert_eq!(
        kept_history(&host)[0],
        vec![x_row(Some(WAKE_UNIX_MS))],
        "the restart restores X's kept row"
    );

    host.check_idle_instances_for_test(&no_plan())
        .expect("the restart's first check");
    assert_eq!(
        idle_wakes(&host, x, closed),
        [format!(
            "{} stop_emulator {}",
            IdleLocation::Wake.as_str(),
            IdleWakeCause::ActionChanged.as_str()
        )],
        "one wake at the restart's first check, for the switch, not at the planned wake"
    );
    let lines = host
        .emulator_autostart_reports()
        .await_lines_for_test(
            |lines| {
                lines
                    .iter()
                    .any(|line| START_ENDS.iter().any(|code| line.is(*code)))
            },
            GATE_WAIT,
        )
        .expect("the wake's configured start ended");
    assert!(
        lines
            .iter()
            .any(|line| line.is(HostCode::EmulatorAutostartStarted)),
        "the wake's configured start started X's emulator: {lines:?}"
    );
    assert_eq!(emulator_starts(&state), 1, "one Start");
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "the Runtime goes on"
    );
    host.close().expect("close the restarted host");
}
