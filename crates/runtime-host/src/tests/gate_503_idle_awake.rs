// SPDX-License-Identifier: AGPL-3.0-only

//! #503 IDLE-AWAKE (0.12.113; production 0.12.111 on 12-01: an instance asleep after
//! `stop_emulator` had its emulator started by a person through the Runtime; its sleep was not
//! ended, and at its planned wake the startup package ran against the open game as a cold start and
//! failed). An instance asleep after `stop_emulator`, its wake not owed to the start, whose emulator
//! the Runtime knows stopped in this sleep (its own stop done, or a check that read it not running)
//! and which a later check finds running (on, its endpoint bound) is awake: no wake and no startup
//! package are queued, and its next action comes by a plan made after that check, with a wake of
//! its own.
//!
//! The planner, on a manual clock (plain Unix milliseconds the test advances), with neutral
//! instances and the scheduler's plan as fixed inputs:
//! - p1: the stopped emulator found running again ends the sleep, its wake dropped, also under a
//!   pause; nothing at the time it was to wake.
//! - p2: an emulator that stays stopped: the wake at its time, as before.
//! - p3: a wake the start owes (no usable record, or restored woken) keeps its own branch.
//! - p4: a sleep after `close_app` is as before.
//! - p5: awake again, the plan stops it again with a wake of its own.
//! - p6: a sleep a start restored whose emulator no check has read stopped (started outside the
//!   Runtime while it was down) wakes as before; read stopped, then running, it is awake.
//!
//! The host (`gate_idle1p`'s X: `stop_emulator`, its configured emulator start and a startup
//! package, its scripted emulator): h1, a person's start of the stopped emulator leaves its planned
//! wake nothing to queue, and a restart does not bring the sleep back. Every wait returns as soon as
//! what it waits for has happened; `GATE_WAIT` only bounds a broken run.

use super::gate_369_s6c::{claims_after, control, head};
use super::gate_idle1p::{
    NOW_UNIX_MS, WAKE_UNIX_MS, X_ALIAS, emulator_starts, kept_rows, no_plan, start, stops,
    x_plan_at, x_row, x_state,
};
use super::instance_workers::{all_events, phases, wait_until};
use super::*;
use crate::codes::{IdleCode, IdleLocation, IdleWakeCause};
use crate::idle_action::{IdleEnd, IdlePlan, IdlePlanner, IdleStep, IdleView, KeptIdle, WakeWork};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{EmulatorInstanceAction, RuntimeLifecyclePhase};
use actingcommand_runtime_config::{IdleAction, IdleConfig};
use serde_json::json;

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
/// The manual clock's first reading (the planner's tests).
const T0: u64 = 1_800_000_000_000;
const NODE: &str = "node-a";
/// Both wake leads.
const LEAD: u64 = 5 * MINUTE;
/// `stop_emulator` with `idle.min_gap_ms` 30 minutes.
const STOP: IdleConfig = IdleConfig {
    action: IdleAction::StopEmulator,
    min_gap_ms: 30 * MINUTE,
    close_app_wake_lead_ms: LEAD,
    stop_emulator_wake_lead_ms: LEAD,
};
const CLOSE: IdleConfig = IdleConfig {
    action: IdleAction::CloseApp,
    ..STOP
};
/// What a wake after `stop_emulator` queues: the emulator's start, then the startup package.
const STOP_EMULATOR_WAKE: IdleStep = IdleStep::Wake {
    action: IdleAction::StopEmulator,
    work: &[WakeWork::EmulatorStart, WakeWork::StartupPackage],
};
/// What a wake after `close_app` queues: the startup package.
const CLOSE_APP_WAKE: IdleStep = IdleStep::Wake {
    action: IdleAction::CloseApp,
    work: &[WakeWork::StartupPackage],
};
/// Every bounded wait of the host's test (test plan v2.2 §2.1 guard 3); it only bounds a broken
/// run.
const GATE_WAIT: Duration = Duration::from_secs(60);

/// The instance free, its emulator running, both actions able to bring it back.
fn free() -> IdleView {
    IdleView {
        emulator_on: true,
        app_wakeable: true,
        emulator_wakeable: true,
        ..IdleView::default()
    }
}

/// The instance free with its emulator stopped (its endpoint pending).
fn stopped() -> IdleView {
    IdleView {
        emulator_on: false,
        ..free()
    }
}

/// A plan evaluated at `at` with no task due and the instance's next wake `next_wake`.
fn plan(at: u64, next_wake: Option<u64>) -> Option<IdlePlan> {
    Some(IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: false,
        next_wake_unix_ms: next_wake,
        reading_due_unix_ms: None,
    })
}

/// A plan evaluated at `at` with a task of the instance due.
fn due(at: u64) -> Option<IdlePlan> {
    Some(IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: true,
        next_wake_unix_ms: None,
        reading_due_unix_ms: None,
    })
}

/// The step of an instance asleep after `stop_emulator` found awake, its wake `wake` dropped.
const fn awake(wake: Option<u64>) -> IdleStep {
    IdleStep::Awake {
        action: IdleAction::StopEmulator,
        wake_at_unix_ms: wake,
    }
}

/// The planner once `stop_emulator` on `NODE` at `T0`, for its next task at `next_due`, is done.
fn stopped_at_t0(next_due: u64) -> IdlePlanner {
    let mut planner = IdlePlanner::default();
    assert_eq!(
        planner.check(NODE, &STOP, free(), plan(T0, Some(next_due)), T0),
        Some(IdleStep::Act {
            action: IdleAction::StopEmulator,
            next_due_unix_ms: Some(next_due),
            wake_at_unix_ms: Some(next_due - LEAD),
        }),
        "the stop"
    );
    planner.finished(NODE, IdleEnd::Done);
    planner
}

#[test]
fn idle_awake_p1_a_sleep_whose_stopped_emulator_runs_again_ends_with_no_wake() {
    let next_due = T0 + 4 * HOUR;
    let wake = next_due - LEAD;
    // The check that finds the emulator running again: free, or under a pause that holds every
    // automatic start (only the planner's state and the record change; nothing is queued).
    let paused = IdleView {
        paused: true,
        start_held: true,
        ..free()
    };
    for running in [free(), paused] {
        let mut planner = stopped_at_t0(next_due);
        // Asleep, its emulator stopped: as before.
        let asleep = T0 + MINUTE;
        assert_eq!(
            planner.check(NODE, &STOP, stopped(), plan(asleep, Some(next_due)), asleep),
            None,
            "{running:?}: asleep"
        );
        assert_eq!(planner.planned_wake(NODE), Some(wake), "{running:?}");
        assert!(planner.emulator_held_stopped(NODE), "{running:?}");
        // A person starts the emulator through the Runtime; the next check finds it running.
        let started = T0 + 30 * MINUTE;
        assert_eq!(
            planner.check(NODE, &STOP, running, plan(started, Some(next_due)), started),
            Some(awake(Some(wake))),
            "{running:?}: awake, its wake dropped"
        );
        assert!(planner.closed().is_empty(), "{running:?}: no longer kept");
        assert!(!planner.emulator_held_stopped(NODE), "{running:?}");
        assert!(
            planner.owing_wakes().is_empty(),
            "{running:?}: no wake owed"
        );
        assert_eq!(planner.planned_wake(NODE), None, "{running:?}");
        assert_eq!(planner.woken_by(NODE), None, "{running:?}: no wake queued");
        // Once: a later check on a plan made before that check takes nothing.
        assert_eq!(
            planner.check(
                NODE,
                &STOP,
                running,
                plan(started - 1, Some(next_due)),
                started + 1
            ),
            None,
            "{running:?}: the plan predates the check that found it awake"
        );
        // The time it was to wake: no wake, no startup package, and no action (its next task five
        // minutes ahead, inside the minimum gap).
        assert_eq!(
            planner.check(NODE, &STOP, running, plan(wake, Some(next_due)), wake),
            None,
            "{running:?}: nothing at the dropped wake's time"
        );
        assert!(planner.closed().is_empty(), "{running:?}");
    }
}

#[test]
fn idle_awake_p2_a_sleep_whose_emulator_stays_stopped_is_woken_as_before() {
    let next_due = T0 + 4 * HOUR;
    let wake = next_due - LEAD;
    let mut planner = stopped_at_t0(next_due);
    for now in [T0 + MINUTE, T0 + HOUR, wake - 1] {
        assert_eq!(
            planner.check(NODE, &STOP, stopped(), plan(now, Some(next_due)), now),
            None,
            "asleep at {now}"
        );
    }
    assert_eq!(
        planner.check(NODE, &STOP, stopped(), plan(wake, Some(next_due)), wake),
        Some(STOP_EMULATOR_WAKE),
        "woken at its time: the emulator's start, then the startup package"
    );
    assert_eq!(
        planner.woken_by(NODE),
        Some(IdleWakeCause::PlannedTimeReached)
    );
}

#[test]
fn idle_awake_p3_a_wake_owed_to_the_start_keeps_its_own_branch() {
    let far = T0 + 4 * HOUR;
    // No usable record at the start: the wake is owed to it. Read stopped, then running: before
    // the start's first plan nothing; with it the ordinary check's action on the running emulator
    // (#486 ASLEEP-3), not the end of the sleep.
    let mut planner = IdlePlanner::default();
    planner.restore_owed(NODE, IdleAction::StopEmulator, T0);
    assert_eq!(planner.check(NODE, &STOP, stopped(), None, T0), None);
    assert_eq!(
        planner.check(NODE, &STOP, free(), None, T0 + 1),
        None,
        "a wake the start owes waits for its first plan"
    );
    assert_eq!(
        planner.check(NODE, &STOP, free(), plan(T0 + 2, Some(far)), T0 + 2),
        Some(IdleStep::Act {
            action: IdleAction::StopEmulator,
            next_due_unix_ms: Some(far),
            wake_at_unix_ms: Some(far - LEAD),
        }),
        "the ordinary check's action, as before"
    );
    assert!(planner.readings_apart(NODE));

    // Restored woken, its startup package not run: the same, woken for a task due as before.
    let mut woken = IdlePlanner::default();
    woken.restore(
        NODE,
        KeptIdle {
            action: IdleAction::StopEmulator,
            wake_at_unix_ms: Some(T0 - MINUTE),
            woken: true,
            always_on: false,
        },
    );
    assert_eq!(woken.check(NODE, &STOP, stopped(), None, T0), None);
    assert_eq!(
        woken.check(NODE, &STOP, free(), due(T0 + 1), T0 + 1),
        Some(STOP_EMULATOR_WAKE),
        "woken for the task due, as before"
    );
    assert_eq!(woken.woken_by(NODE), Some(IdleWakeCause::TaskDue));
}

#[test]
fn idle_awake_p4_a_sleep_after_close_app_is_as_before() {
    let next_due = T0 + 4 * HOUR;
    let wake = next_due - LEAD;
    let mut planner = IdlePlanner::default();
    assert_eq!(
        planner.check(NODE, &CLOSE, free(), plan(T0, Some(next_due)), T0),
        Some(IdleStep::Act {
            action: IdleAction::CloseApp,
            next_due_unix_ms: Some(next_due),
            wake_at_unix_ms: Some(wake),
        })
    );
    planner.finished(NODE, IdleEnd::Done);
    // Its emulator read stopped, then running: the closed application still owes its wake.
    for (now, view) in [(T0 + MINUTE, stopped()), (T0 + 30 * MINUTE, free())] {
        assert_eq!(
            planner.check(NODE, &CLOSE, view, plan(now, Some(next_due)), now),
            None,
            "{view:?}"
        );
        assert_eq!(planner.planned_wake(NODE), Some(wake), "{view:?}");
    }
    assert_eq!(
        planner.check(NODE, &CLOSE, free(), plan(wake, Some(next_due)), wake),
        Some(CLOSE_APP_WAKE)
    );
}

#[test]
fn idle_awake_p5_awake_again_the_plan_stops_it_again_with_a_wake_of_its_own() {
    let next_due = T0 + 4 * HOUR;
    let wake = next_due - LEAD;
    let mut planner = stopped_at_t0(next_due);
    let asleep = T0 + MINUTE;
    assert_eq!(
        planner.check(NODE, &STOP, stopped(), plan(asleep, Some(next_due)), asleep),
        None
    );
    let started = T0 + 30 * MINUTE;
    assert_eq!(
        planner.check(NODE, &STOP, free(), plan(started, Some(next_due)), started),
        Some(awake(Some(wake)))
    );
    // Awake for its task: nothing at the dropped wake's time, then the task's run holds it.
    assert_eq!(
        planner.check(NODE, &STOP, free(), plan(wake, Some(next_due)), wake),
        None,
        "kept running for its task"
    );
    let busy = IdleView {
        leased: true,
        ..free()
    };
    assert_eq!(
        planner.check(NODE, &STOP, busy, due(next_due), next_due),
        None,
        "the task's run holds it"
    );
    // A plan made after the run puts the next task three hours ahead: stopped again, its wake from
    // that plan.
    let after = next_due + 10 * MINUTE;
    let following = after + 3 * HOUR;
    assert_eq!(
        planner.check(NODE, &STOP, free(), plan(after, Some(following)), after),
        Some(IdleStep::Act {
            action: IdleAction::StopEmulator,
            next_due_unix_ms: Some(following),
            wake_at_unix_ms: Some(following - LEAD),
        }),
        "stopped again with a wake of its own"
    );
    planner.finished(NODE, IdleEnd::Done);
    assert_eq!(
        planner.closed().get(NODE).map(|kept| kept.wake_at_unix_ms),
        Some(Some(following - LEAD)),
        "kept asleep with its new wake"
    );
    // That sleep ends the same way: its own stop left the emulator stopped, so running again is
    // awake.
    let again = after + MINUTE;
    assert_eq!(
        planner.check(NODE, &STOP, free(), plan(again, Some(following)), again),
        Some(awake(Some(following - LEAD)))
    );
}

#[test]
fn idle_awake_p6_a_restored_sleep_ends_only_once_a_check_read_its_emulator_stopped() {
    let wake = T0 + 2 * HOUR;
    let restored = || {
        let mut planner = IdlePlanner::default();
        planner.restore(
            NODE,
            KeptIdle {
                action: IdleAction::StopEmulator,
                wake_at_unix_ms: Some(wake),
                woken: false,
                always_on: false,
            },
        );
        planner
    };
    // The start read the emulator running (started outside the Runtime while it was down) and no
    // check has read it stopped since: the sleep stands and its wake comes as before.
    let mut planner = restored();
    for now in [T0, T0 + HOUR] {
        assert_eq!(
            planner.check(NODE, &STOP, free(), plan(now, Some(wake + LEAD)), now),
            None,
            "asleep at {now}"
        );
    }
    assert_eq!(
        planner.check(NODE, &STOP, free(), plan(wake, Some(wake + LEAD)), wake),
        Some(STOP_EMULATOR_WAKE),
        "woken at its time, as before"
    );
    // 12-01: restored with its emulator stopped, then started through the Runtime: awake.
    let mut planner = restored();
    assert_eq!(
        planner.check(NODE, &STOP, stopped(), plan(T0, Some(wake + LEAD)), T0),
        None
    );
    assert_eq!(
        planner.check(
            NODE,
            &STOP,
            free(),
            plan(T0 + HOUR, Some(wake + LEAD)),
            T0 + HOUR
        ),
        Some(awake(Some(wake)))
    );
    assert!(planner.closed().is_empty());
}

// ---- The host ----

/// X's `instance_idle_action` records after `after`, in order.
fn idle_actions(host: &RuntimeHost, x: InstanceId, after: u64) -> Vec<Outcome> {
    let events = all_events(host);
    phases(&events)
        .into_iter()
        .filter(|(event, _)| event.sequence() > after && event.links().instance_id() == Some(&x))
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                if outcome.code().as_str() == IdleCode::Taken.as_str() =>
            {
                Some(outcome)
            }
            _ => None,
        })
        .collect()
}

/// How many times X's startup package was scheduled after `after` (`startup_package_scheduled`).
fn startups_scheduled(host: &RuntimeHost, x: InstanceId, after: u64) -> usize {
    phases(&all_events(host))
        .into_iter()
        .filter(|(event, phase)| {
            event.sequence() > after
                && matches!(
                    phase,
                    RuntimeLifecyclePhase::StartupPackageScheduled { instance_id }
                        if *instance_id == x
                )
        })
        .count()
}

// X's idle action stops its emulator, its next task four hours away. Half an hour later a person
// starts the emulator through the Runtime (as the Lab's `emu start` or its MCP tool does):
// the next idle check ends X's sleep with one instance_idle_action (check_idle_instances,
// stop_emulator, emulator_running, the dropped wake) and keeps no row in host.idle_state. At the
// wake's time nothing is queued: no wake, no claim, no startup package, no second Start. A restart
// restores nothing asleep and queues nothing at that time either.
#[test]
fn idle_awake_h1_a_persons_start_of_the_stopped_emulator_leaves_its_wake_nothing_to_queue() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let x = instance_id();
    let state = x_state();
    let host = start(&root, &clock, x, &state, false).expect("the start");

    // Asleep after stop_emulator, its wake kept.
    host.check_idle_instances_for_test(&x_plan_at(NOW_UNIX_MS))
        .expect("the idle check");
    assert_eq!(
        host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "X's stop ended"
    );
    assert_eq!(stops(&state), 1, "X's emulator stopped");
    assert_eq!(
        kept_rows(&host),
        Some(vec![x_row(Some(WAKE_UNIX_MS))]),
        "X asleep with its wake"
    );
    let asleep = head(&host);

    // A person's start of X's emulator through the Runtime, and its own startup package.
    clock.set_unix_ms(NOW_UNIX_MS + 30 * MINUTE);
    let started = control(&host, X_ALIAS, EmulatorInstanceAction::Start, 5_301);
    assert_eq!(
        started.state(),
        RuntimeReceiptState::Completed,
        "{started:?}"
    );
    assert_eq!(emulator_starts(&state), 1, "the person's Start");
    wait_until("X free after the person's start", || {
        host.instance_claims_for_test(X_ALIAS).expect("X's claims") == (None, Vec::new())
    });

    // The next idle check (the lease sweep's may be the one that takes it) finds X awake.
    host.check_idle_instances_for_test(&no_plan())
        .expect("the check after the start");
    let records = idle_actions(&host, x, asleep);
    let [record] = &records[..] else {
        panic!("one instance_idle_action after the stop: {records:?}");
    };
    assert_eq!(
        record.value("operation"),
        Some(&json!(IdleLocation::Check.as_str()))
    );
    assert_eq!(
        record.value("idle_action"),
        Some(&json!(IdleAction::StopEmulator.as_str()))
    );
    assert_eq!(
        record.value("idle_wake_cause"),
        Some(&json!(IdleWakeCause::EmulatorRunning.as_str()))
    );
    assert_eq!(
        record.value("at_unix_ms"),
        Some(&json!(WAKE_UNIX_MS)),
        "the wake dropped"
    );
    assert_eq!(
        kept_rows(&host),
        Some(Vec::new()),
        "X is kept asleep no more"
    );
    let awake_from = head(&host);

    // X's planned wake: nothing is queued.
    clock.set_unix_ms(WAKE_UNIX_MS);
    host.check_idle_instances_for_test(&x_plan_at(WAKE_UNIX_MS))
        .expect("the check at the dropped wake");
    assert!(
        idle_actions(&host, x, awake_from).is_empty(),
        "no wake and no action"
    );
    assert!(
        claims_after(&host, x, awake_from).is_empty(),
        "nothing claims X's key"
    );
    assert_eq!(
        startups_scheduled(&host, x, awake_from),
        0,
        "no startup package"
    );
    assert_eq!(emulator_starts(&state), 1, "no second Start");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");

    // A restart: nothing restored asleep, nothing queued at that time.
    let state = x_state();
    let host = start(&root, &clock, x, &state, false).expect("the restart");
    assert_eq!(
        kept_rows(&host),
        Some(Vec::new()),
        "the restart restores nothing asleep"
    );
    let restarted = head(&host);
    host.check_idle_instances_for_test(&x_plan_at(WAKE_UNIX_MS))
        .expect("the restart's check");
    assert!(
        idle_actions(&host, x, restarted).is_empty(),
        "no wake after the restart"
    );
    assert_eq!(
        startups_scheduled(&host, x, restarted),
        0,
        "no startup package after the restart"
    );
    host.close().expect("close the restarted host");
}
