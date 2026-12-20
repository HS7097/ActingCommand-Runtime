// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 rest withheld (0.12.181; the coordinator's ruling of 12-20;
//! `contracts/runtime-config.md`, "The `idle` section"): an instance whose idle action rests it,
//! free for `idle.return_home_min_gap_ms` since its idle stretch began, that the idle check did not
//! rest, gets one `instance_idle_rest_withheld` naming what held it (`idle_hold`), once per stretch
//! and again when the word changes; nothing of whether it rests changes. The planner on a manual
//! clock with neutral instances and fixed plans, and the host with the scripted emulator X of
//! `gate_526_a1` and the device group of two handset members A and B of `gate_526_a3a`.
//!
//! - The planner: each word from its own hold, from the threshold on and not before, once (p1);
//!   the same word once per stretch, a new word again, the old one again after it, nothing after a
//!   rest, and a new stretch after work (p2); a member another member speaks for says nothing
//!   (p3); an action that does not rest says nothing whatever holds it (p4); the hold of a failed
//!   idle stop (p5); a rest given up on its key and decided again (p6); a handset that gave its
//!   stretch up on the rest's key (p7); every rest decided as before this slice, the new readings
//!   whatever they are, against the rules written out (p8).
//! - The host: X alone, the record's values, one per word and stretch, the task due named, nothing
//!   after the rest, again after work (h1); the group: none known in front, one record for the
//!   device under its first member (h2); A in front under `none`, B's record naming A (h3); B's
//!   task due, A's record naming B and the task (h4); B held by a player (h5); A paused (h6); what
//!   withholds the device's rest from a member, as the check reads it, a fence included (h7).
//!
//! The lease sweep's own idle check is spent before a host test checks, so the test's checks are
//! the only ones (`spend_idle_sweep_for_test`). Every wait returns as soon as what it waits for has
//! happened; `GATE_WAIT` only bounds a broken run. Nothing reads a clock; nothing names a device.

use super::gate_369_s6c::{GATE_WAIT, head};
use super::gate_526_a1::start_x;
use super::gate_526_a3a::{A, B, Device, NOW_UNIX_MS as GROUP_NOW, start as start_group};
use super::gate_idle1p::{NOW_UNIX_MS, X_ALIAS, x_state};
use super::instance_workers::{all_events, phases};
use super::*;
use crate::codes::{IdleCode, IdleHold};
use crate::idle_action::{
    HandsetRest, IdleEnd, IdlePlan, IdlePlanner, IdleStep, IdleView, MemberRest, RestWithheld,
};
use actingcommand_contract::RuntimeLifecyclePhase;
use actingcommand_runtime_config::{AutoGaps, IdleAction, IdleConfig};
use serde_json::Value;

const NODE: &str = "node-a";
const OTHER: &str = "node-b";
const MINUTE_MS: u64 = 60_000;
/// A day, the longest gap the scheduler plans.
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;
/// The planner's manual clock's first reading.
const T0: u64 = 1_800_000_000_000;
/// `idle.return_home_min_gap_ms`'s default.
const HOME_MS: u64 = 10 * MINUTE_MS;
/// `idle.min_gap_ms`'s default.
const CLOSE_MS: u64 = 30 * MINUTE_MS;
/// The two wake leads' defaults.
const WAKE_LEAD_MS: u64 = 5 * MINUTE_MS;
/// A next task closer than the rest's threshold.
const NEAR_MS: u64 = 5 * MINUTE_MS;
/// Neutral task ids.
const TASK_X: &str = "neutral.task.x";
const TASK_B: &str = "neutral.task.b";

/// A plan by the time of the check that reads it.
type PlanAt = fn(u64) -> Option<IdlePlan>;

// ---- The planner.

/// The idle keys in effect with `action` and the defaults otherwise.
const fn keys(action: IdleAction) -> IdleConfig {
    IdleConfig {
        action,
        min_gap_ms: CLOSE_MS,
        close_app_wake_lead_ms: WAKE_LEAD_MS,
        stop_emulator_wake_lead_ms: WAKE_LEAD_MS,
    }
}

/// `return_home` with the default threshold.
const fn return_home() -> IdleConfig {
    keys(IdleAction::ReturnHome(HOME_MS))
}

/// `auto` with the default thresholds.
const fn auto() -> IdleConfig {
    keys(IdleAction::Auto(AutoGaps {
        return_home_min_gap_ms: HOME_MS,
        stop_emulator_min_gap_ms: 4 * 60 * MINUTE_MS,
    }))
}

/// What every action could bring back, and nothing else.
fn wakeable() -> IdleView {
    IdleView {
        app_wakeable: true,
        emulator_wakeable: true,
        ..IdleView::default()
    }
}

/// An emulator's instance in no one's use, its emulator running, that every action can bring back.
fn free() -> IdleView {
    IdleView {
        emulator_on: true,
        ..wakeable()
    }
}

/// A plan evaluated at `at` with no task due and the next one `gap` away (none: none planned).
fn idle_plan(at: u64, gap: Option<u64>) -> IdlePlan {
    IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: false,
        next_wake_unix_ms: gap.map(|gap| at + gap),
        reading_due_unix_ms: None,
    }
}

/// A plan at `at` with the next task closer than the threshold.
fn near(at: u64) -> Option<IdlePlan> {
    Some(idle_plan(at, Some(NEAR_MS)))
}

/// A plan at `at` with the next task a day away.
fn far(at: u64) -> Option<IdlePlan> {
    Some(idle_plan(at, Some(DAY_MS)))
}

/// A plan at `at` with a task due.
fn due(at: u64) -> Option<IdlePlan> {
    Some(IdlePlan {
        due_now: true,
        ..idle_plan(at, None)
    })
}

/// The plan's next task or reading, the earlier, as the planner reads its next work.
fn next_work(plan: Option<IdlePlan>) -> Option<u64> {
    let plan = plan?;
    match (plan.next_due_unix_ms(), plan.reading_due_unix_ms) {
        (Some(task), Some(reading)) => Some(task.min(reading)),
        (at, None) | (None, at) => at,
    }
}

/// The rest for a next due task at `next_due`, bounded by the threshold.
const fn rest(next_due: Option<u64>) -> IdleStep {
    IdleStep::Rest {
        next_due_unix_ms: next_due,
        within_ms: HOME_MS,
    }
}

/// The record a check makes due: `hold`, the stretch begun at `since`, the next work `next`.
const fn withheld(hold: IdleHold, since: u64, next: Option<u64>) -> RestWithheld {
    RestWithheld {
        hold,
        since_unix_ms: since,
        next_occurrence_unix_ms: next,
    }
}

/// One check of `alias` at `at` under `config`, showing `view`, with `plan`: the step, and the
/// record of a withheld rest it made due.
fn check(
    planner: &mut IdlePlanner,
    alias: &str,
    config: &IdleConfig,
    view: IdleView,
    plan: Option<IdlePlan>,
    at: u64,
) -> (Option<IdleStep>, Option<RestWithheld>) {
    let step = planner.check(alias, config, view, plan, at);
    (step, planner.take_rest_withheld(alias))
}

/// One word's hold: its idle keys, what the instance shows, its plan by the check's time, and
/// whether a check found it in use just before its stretch.
struct Case {
    word: IdleHold,
    config: IdleConfig,
    view: IdleView,
    plan: PlanAt,
    worked_before: bool,
}

impl Case {
    fn new(word: IdleHold, config: IdleConfig, view: IdleView, plan: PlanAt) -> Self {
        Self {
            word,
            config,
            view,
            plan,
            worked_before: false,
        }
    }
}

/// Every word's own hold, one row each (and `auto` with no startup package beside `return_home`):
/// what pauses the instance as the host reads it, a stopped emulator, a member the device's rest is
/// not the own of, as the host reads it, no plan, a run not counted, a plan made before the last
/// work, a task due, a reading due, the next task near, a handset under `auto`, a handset that may
/// not rest.
fn cases() -> Vec<Case> {
    let paused_by = |held_by: Option<IdleHold>| IdleView {
        paused: true,
        held_by,
        ..free()
    };
    let withheld_by = |held_by: Option<IdleHold>| IdleView {
        member: Some(MemberRest::Withheld),
        held_by,
        ..free()
    };
    let handset = |shows: HandsetRest| IdleView {
        handset: Some(shows),
        ..IdleView::default()
    };
    vec![
        Case::new(IdleHold::Paused, return_home(), paused_by(None), far),
        Case::new(
            IdleHold::PlayerHeld,
            return_home(),
            paused_by(Some(IdleHold::PlayerHeld)),
            far,
        ),
        Case::new(
            IdleHold::PersonWait,
            return_home(),
            paused_by(Some(IdleHold::PersonWait)),
            far,
        ),
        Case::new(
            IdleHold::Fenced,
            return_home(),
            paused_by(Some(IdleHold::Fenced)),
            far,
        ),
        Case::new(
            IdleHold::Blackout,
            return_home(),
            paused_by(Some(IdleHold::Blackout)),
            far,
        ),
        Case::new(
            IdleHold::EmulatorOff,
            return_home(),
            IdleView {
                emulator_on: false,
                ..free()
            },
            far,
        ),
        Case::new(
            IdleHold::FrontUnknown,
            return_home(),
            withheld_by(Some(IdleHold::FrontUnknown)),
            far,
        ),
        Case::new(
            IdleHold::OtherInFront,
            return_home(),
            withheld_by(None),
            far,
        ),
        Case::new(IdleHold::NoPlan, return_home(), free(), |_| None),
        Case::new(
            IdleHold::RunUncounted,
            return_home(),
            IdleView {
                run_uncounted: true,
                ..free()
            },
            far,
        ),
        Case {
            worked_before: true,
            ..Case::new(IdleHold::PlanOutdated, return_home(), free(), |_| {
                far(T0 - 2 * MINUTE_MS)
            })
        },
        Case::new(IdleHold::TaskDue, return_home(), free(), due),
        Case::new(IdleHold::ReadingDue, return_home(), free(), |at| {
            Some(IdlePlan {
                reading_due_unix_ms: Some(at),
                ..idle_plan(at, Some(DAY_MS))
            })
        }),
        Case::new(IdleHold::NextWorkClose, return_home(), free(), near),
        Case::new(
            IdleHold::NextWorkClose,
            auto(),
            IdleView {
                emulator_on: true,
                ..IdleView::default()
            },
            near,
        ),
        Case::new(
            IdleHold::DeviceCannotRest,
            auto(),
            handset(HandsetRest::Ready),
            far,
        ),
        Case::new(
            IdleHold::HandsetUnready,
            return_home(),
            handset(HandsetRest::Unready),
            far,
        ),
    ]
}

// p1: each word from its own hold: nothing before the instance has been free for the threshold
// since its stretch began, then one record naming the word, when the stretch began and the plan's
// next work, and nothing more while the word stays; no check of it rests.
#[test]
fn withheld_p1_each_word_once_from_its_own_hold() {
    for case in cases() {
        let word = case.word;
        let mut planner = IdlePlanner::default();
        if case.worked_before {
            let busy = IdleView {
                leased: true,
                ..case.view
            };
            let at = T0 - MINUTE_MS;
            assert_eq!(
                check(&mut planner, NODE, &case.config, busy, (case.plan)(at), at),
                (None, None),
                "{word:?}: the work before the stretch"
            );
        }
        for at in [T0, T0 + HOME_MS - 1] {
            let (step, told) = check(
                &mut planner,
                NODE,
                &case.config,
                case.view,
                (case.plan)(at),
                at,
            );
            assert!(
                !matches!(step, Some(IdleStep::Rest { .. } | IdleStep::Act { .. })),
                "{word:?} at {at}: {step:?}"
            );
            assert_eq!(
                told, None,
                "{word:?} at {at}: not free for the threshold yet"
            );
        }
        let at = T0 + HOME_MS;
        let plan = (case.plan)(at);
        assert_eq!(
            check(&mut planner, NODE, &case.config, case.view, plan, at),
            (None, Some(withheld(word, T0, next_work(plan)))),
            "{word:?}: free for the threshold"
        );
        let at = T0 + HOME_MS + MINUTE_MS;
        assert_eq!(
            check(
                &mut planner,
                NODE,
                &case.config,
                case.view,
                (case.plan)(at),
                at
            ),
            (None, None),
            "{word:?}: the same word, not again"
        );
    }
}

// p2: one stretch: the next task near, told once; a pause, told; the next task near again, told
// again; a rest decided ends the stretch: nothing after it, also past the threshold; work starts
// the next stretch, which is told from its own beginning.
#[test]
fn withheld_p2_once_per_word_and_stretch_a_rest_ends_it_and_work_starts_the_next() {
    let mut planner = IdlePlanner::default();
    let config = return_home();
    let paused = IdleView {
        paused: true,
        ..free()
    };
    let busy = IdleView {
        leased: true,
        ..free()
    };
    let mut checked = |view: IdleView, plan: PlanAt, at: u64| {
        check(&mut planner, NODE, &config, view, plan(at), at)
    };
    let said = |hold: IdleHold, since: u64, at: u64| -> (Option<IdleStep>, Option<RestWithheld>) {
        (None, Some(withheld(hold, since, Some(at + NEAR_MS))))
    };
    assert_eq!(checked(free(), near, T0), (None, None));
    let t1 = T0 + HOME_MS;
    assert_eq!(
        checked(free(), near, t1),
        said(IdleHold::NextWorkClose, T0, t1),
        "free for the threshold"
    );
    let t2 = t1 + MINUTE_MS;
    assert_eq!(checked(free(), near, t2), (None, None), "the same word");
    let t3 = t2 + MINUTE_MS;
    assert_eq!(
        checked(paused, near, t3),
        said(IdleHold::Paused, T0, t3),
        "another word"
    );
    let t4 = t3 + MINUTE_MS;
    assert_eq!(checked(paused, near, t4), (None, None), "the same word");
    let t5 = t4 + MINUTE_MS;
    assert_eq!(
        checked(free(), near, t5),
        said(IdleHold::NextWorkClose, T0, t5),
        "the first word again"
    );
    let t6 = t5 + MINUTE_MS;
    assert_eq!(
        checked(free(), far, t6),
        (Some(rest(Some(t6 + DAY_MS))), None),
        "the rest decided as before"
    );
    planner.finished(NODE, IdleEnd::Done);
    let mut checked = |view: IdleView, plan: PlanAt, at: u64| {
        check(&mut planner, NODE, &config, view, plan(at), at)
    };
    let t7 = t6 + 2 * HOME_MS;
    assert_eq!(
        checked(free(), near, t7),
        (None, None),
        "rested: the stretch is over"
    );
    let t8 = t7 + MINUTE_MS;
    assert_eq!(checked(busy, near, t8), (None, None), "work");
    let t9 = t8 + MINUTE_MS;
    assert_eq!(
        checked(free(), near, t9),
        (None, None),
        "the next stretch begins"
    );
    let t10 = t9 + HOME_MS;
    assert_eq!(
        checked(free(), near, t10),
        said(IdleHold::NextWorkClose, t9, t10),
        "the next stretch, from its own beginning"
    );
}

// p3: two members of one device: the one the host leaves the record to says the device's word,
// the other, whose record another member makes, nothing; so with the member in front known (its
// device's plan near) and with none known in front.
#[test]
fn withheld_p3_one_member_speaks_for_its_device() {
    let config = return_home();
    let views = [
        (
            IdleView {
                member: Some(MemberRest::InFront),
                ..free()
            },
            IdleView {
                member: Some(MemberRest::Withheld),
                held_by: Some(IdleHold::OtherInFront),
                rest_told_by_other: true,
                ..free()
            },
            IdleHold::NextWorkClose,
        ),
        (
            IdleView {
                member: Some(MemberRest::Withheld),
                held_by: Some(IdleHold::FrontUnknown),
                ..free()
            },
            IdleView {
                member: Some(MemberRest::Withheld),
                held_by: Some(IdleHold::FrontUnknown),
                rest_told_by_other: true,
                ..free()
            },
            IdleHold::FrontUnknown,
        ),
    ];
    for (speaks, quiet, word) in views {
        let mut planner = IdlePlanner::default();
        let mut told = Vec::new();
        for at in [T0, T0 + HOME_MS, T0 + 2 * HOME_MS] {
            for (alias, view) in [(NODE, speaks), (OTHER, quiet)] {
                let (step, said) = check(&mut planner, alias, &config, view, near(at), at);
                assert_eq!(step, None, "{alias} at {at}");
                told.extend(said.map(|said| (alias, said)));
            }
        }
        assert_eq!(
            told,
            [(NODE, withheld(word, T0, Some(T0 + HOME_MS + NEAR_MS)))],
            "one record for the device"
        );
    }
}

// p4: an idle action that does not rest the instance (none, close_app, stop_emulator, auto that can
// close the application) says nothing, whatever holds it and however long.
#[test]
fn withheld_p4_an_action_that_does_not_rest_says_nothing() {
    let paused = IdleView {
        paused: true,
        ..free()
    };
    let holds: [(IdleView, PlanAt); 3] = [(paused, far), (free(), near), (free(), |_| None)];
    for config in [
        keys(IdleAction::None),
        keys(IdleAction::CloseApp),
        keys(IdleAction::StopEmulator),
        auto(),
    ] {
        for (view, plan) in holds {
            let mut planner = IdlePlanner::default();
            for at in [T0, T0 + HOME_MS, T0 + 2 * HOME_MS, T0 + DAY_MS] {
                assert_eq!(
                    check(&mut planner, NODE, &config, view, plan(at), at),
                    (None, None),
                    "{:?} {view:?} at {at}",
                    config.action
                );
            }
        }
    }
}

// p5: a failed idle stop under `stop_emulator`, then work, then `return_home` with a threshold of a
// minute: the stop's hold holds the rest back, and once the instance has been free for the
// threshold the record names it.
#[test]
fn withheld_p5_the_hold_of_a_failed_idle_stop() {
    let mut planner = IdlePlanner::default();
    let stop = keys(IdleAction::StopEmulator);
    assert!(matches!(
        check(&mut planner, NODE, &stop, free(), far(T0), T0).0,
        Some(IdleStep::Act {
            action: IdleAction::StopEmulator,
            ..
        })
    ));
    planner.finished_at(NODE, IdleEnd::NotPerformed, T0);
    let busy = IdleView {
        leased: true,
        ..free()
    };
    assert_eq!(
        check(&mut planner, NODE, &stop, busy, far(T0 + 1), T0 + 1),
        (None, None)
    );
    let home = keys(IdleAction::ReturnHome(MINUTE_MS));
    let began = T0 + 2;
    assert_eq!(
        check(&mut planner, NODE, &home, free(), far(began), began),
        (None, None)
    );
    let at = began + MINUTE_MS;
    assert_eq!(
        check(&mut planner, NODE, &home, free(), far(at), at),
        (
            None,
            Some(withheld(IdleHold::FailedStopHold, began, Some(at + DAY_MS)))
        )
    );
}

// p6: a rest decided and given up on its key leaves the stretch open; the next check decides it
// again, as before, and once the instance has been free for the threshold that says so, once.
#[test]
fn withheld_p6_a_rest_given_up_on_its_key_and_decided_again() {
    let mut planner = IdlePlanner::default();
    let config = return_home();
    assert_eq!(
        check(&mut planner, NODE, &config, free(), far(T0), T0),
        (Some(rest(Some(T0 + DAY_MS))), None)
    );
    planner.abandoned(NODE);
    let at = T0 + HOME_MS;
    assert_eq!(
        check(&mut planner, NODE, &config, free(), far(at), at),
        (
            Some(rest(Some(at + DAY_MS))),
            Some(withheld(IdleHold::AbandonedOnKey, T0, Some(at + DAY_MS)))
        ),
        "decided again, as before, and said"
    );
    planner.abandoned(NODE);
    let at = at + MINUTE_MS;
    assert_eq!(
        check(&mut planner, NODE, &config, free(), far(at), at),
        (Some(rest(Some(at + DAY_MS))), None),
        "the same word"
    );
    planner.finished(NODE, IdleEnd::Done);
    let at = at + HOME_MS;
    assert_eq!(
        check(&mut planner, NODE, &config, free(), near(at), at),
        (None, None),
        "rested"
    );
}

// p7: a handset that may rest takes its rest, which is given up on its key (the handset may not
// rest there): the stretch is given up, and once the handset has been free for the threshold the
// record names it, though it may rest again.
#[test]
fn withheld_p7_a_handset_that_gave_its_stretch_up_on_the_rests_key() {
    let mut planner = IdlePlanner::default();
    let config = return_home();
    let ready = IdleView {
        handset: Some(HandsetRest::Ready),
        ..IdleView::default()
    };
    assert_eq!(
        check(&mut planner, NODE, &config, ready, far(T0), T0),
        (Some(rest(Some(T0 + DAY_MS))), None)
    );
    planner.rest_forgone(NODE);
    let at = T0 + HOME_MS - 1;
    assert_eq!(
        check(&mut planner, NODE, &config, ready, far(at), at),
        (None, None)
    );
    let at = T0 + HOME_MS;
    assert_eq!(
        check(&mut planner, NODE, &config, ready, far(at), at),
        (
            None,
            Some(withheld(IdleHold::HandsetUnready, T0, Some(at + DAY_MS)))
        )
    );
}

/// What the planner decided before this slice at a check under `return_home` (the threshold
/// `HOME_MS`) of an instance free and active (`rested`: it rested in its stretch) that shows `view`,
/// with `plan`, at `now`, a check having last found it in use at `in_use_at`: the step, and whether
/// a handset gave its stretch up. The rules of Workflow #526 A1 to A3a as the planner had them
/// (`settled`, then `decide`'s `return_home` branch and `take_rest`), written out, not run.
fn before_slice(
    view: IdleView,
    plan: Option<IdlePlan>,
    in_use_at: Option<u64>,
    rested: bool,
    now: u64,
) -> (Option<IdleStep>, bool) {
    let runs = view.emulator_on || view.handset.is_some();
    if view.paused || !runs || view.member == Some(MemberRest::Withheld) {
        return (None, false);
    }
    let Some(plan) = plan else {
        return (None, false);
    };
    if view.run_uncounted || in_use_at.is_some_and(|at| plan.evaluated_at_unix_ms < at) {
        return (None, false);
    }
    if plan.due_now
        || plan
            .reading_due_unix_ms
            .is_some_and(|at| at <= plan.evaluated_at_unix_ms)
    {
        return (None, false);
    }
    if next_work(Some(plan)).is_some_and(|due| due.saturating_sub(now) < HOME_MS) {
        return (None, false);
    }
    if view.handset == Some(HandsetRest::Unready) {
        return (None, true);
    }
    if rested {
        return (None, false);
    }
    (Some(rest(plan.next_wake_unix_ms)), false)
}

/// Every free view of the grid: paused or not, the emulator on or off, no handset or one that may
/// rest or not, alone or a member in front or withheld, a run counted or not, and the two new
/// readings, what holds it and whether another member speaks for its device, each both ways.
fn grid_views() -> Vec<IdleView> {
    let mut views = Vec::new();
    for paused in [false, true] {
        for emulator_on in [false, true] {
            for handset in [None, Some(HandsetRest::Ready), Some(HandsetRest::Unready)] {
                for member in [None, Some(MemberRest::InFront), Some(MemberRest::Withheld)] {
                    for run_uncounted in [false, true] {
                        for held_by in [None, Some(IdleHold::PersonWait)] {
                            for rest_told_by_other in [false, true] {
                                views.push(IdleView {
                                    paused,
                                    emulator_on,
                                    handset,
                                    member,
                                    run_uncounted,
                                    held_by,
                                    rest_told_by_other,
                                    ..wakeable()
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    views
}

// p8 (the ruling's pin): over a grid of what an instance shows, its plan and its stretch so far,
// every check under `return_home` decides the same step, and leaves the stretch given up or not,
// as the planner did before this slice, whatever the new readings say: no plan, the next task a
// day away, none planned, near, at the threshold, a task due, a reading due, near or far, a plan
// made before the last work; a fresh instance, one in use a minute before, one rested in its
// stretch.
#[test]
fn withheld_p8_every_rest_is_decided_as_before_whatever_the_new_readings() {
    let now = T0;
    let plans: [PlanAt; 10] = [
        |_| None,
        far,
        |at| Some(idle_plan(at, None)),
        near,
        |at| Some(idle_plan(at, Some(HOME_MS))),
        due,
        |at| {
            Some(IdlePlan {
                reading_due_unix_ms: Some(at),
                ..idle_plan(at, Some(DAY_MS))
            })
        },
        |at| {
            Some(IdlePlan {
                reading_due_unix_ms: Some(at + NEAR_MS),
                ..idle_plan(at, Some(DAY_MS))
            })
        },
        |at| {
            Some(IdlePlan {
                reading_due_unix_ms: Some(at + DAY_MS),
                ..idle_plan(at, None)
            })
        },
        |at| far(at - 2 * MINUTE_MS),
    ];
    let setups = [(None, false), (Some(now - MINUTE_MS), false), (None, true)];
    let config = return_home();
    let views = grid_views();
    let mut checked = 0_usize;
    for view in &views {
        for plan in plans {
            for (in_use_at, rested) in setups {
                let mut planner = IdlePlanner::default();
                if let Some(at) = in_use_at {
                    let busy = IdleView {
                        leased: true,
                        ..free()
                    };
                    assert_eq!(planner.check(NODE, &config, busy, far(at), at), None);
                }
                if rested {
                    let at = now - 3 * MINUTE_MS;
                    assert_eq!(
                        planner.check(NODE, &config, free(), far(at), at),
                        Some(rest(Some(at + DAY_MS)))
                    );
                    planner.finished(NODE, IdleEnd::Done);
                    assert!(planner.rested(NODE));
                }
                let plan = plan(now);
                let (expected, gives_up) = before_slice(*view, plan, in_use_at, rested, now);
                let step = planner.check(NODE, &config, *view, plan, now);
                assert_eq!(
                    (step, planner.rested(NODE)),
                    (expected, rested || gives_up),
                    "{view:?} {plan:?}, in use at {in_use_at:?}, rested {rested}"
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 288 * 10 * 3, "the whole grid");
}

// ---- The host.

/// One `instance_idle_rest_withheld` as the ledger holds it: the instance it is recorded under,
/// its `alias`, `idle_action`, `idle_hold`, `idle_hold_alias`, `task_id`, `at_unix_ms` and
/// `next_occurrence_unix_ms`.
#[derive(Debug, PartialEq, Eq)]
struct Told {
    instance: Option<InstanceId>,
    alias: String,
    idle_action: String,
    hold: String,
    member: Option<String>,
    task_id: Option<String>,
    since: Option<u64>,
    next: Option<u64>,
}

/// The record expected under `instance` (`alias`) of a `return_home` rest withheld by `hold`.
fn told_of(
    instance: InstanceId,
    alias: &str,
    hold: IdleHold,
    member: Option<&str>,
    task_id: Option<&str>,
    since: u64,
    next: Option<u64>,
) -> Told {
    Told {
        instance: Some(instance),
        alias: alias.to_owned(),
        idle_action: "return_home".to_owned(),
        hold: hold.as_str().to_owned(),
        member: member.map(str::to_owned),
        task_id: task_id.map(str::to_owned),
        since: Some(since),
        next,
    }
}

/// Every `instance_idle_rest_withheld` after `after`, in ledger order.
fn told(host: &RuntimeHost, after: u64) -> Vec<Told> {
    let events = all_events(host);
    phases(&events)
        .into_iter()
        .filter(|(event, _)| event.sequence() > after)
        .filter_map(|(event, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome }
                if outcome.is(IdleCode::RestWithheld) =>
            {
                let text = |key: &str| {
                    outcome
                        .value(key)
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                };
                let time = |key: &str| outcome.value(key).and_then(Value::as_u64);
                Some(Told {
                    instance: event.links().instance_id().copied(),
                    alias: text("alias").unwrap_or_default(),
                    idle_action: text("idle_action").unwrap_or_default(),
                    hold: text("idle_hold").unwrap_or_default(),
                    member: text("idle_hold_alias"),
                    task_id: text("task_id"),
                    since: time("at_unix_ms"),
                    next: time("next_occurrence_unix_ms"),
                })
            }
            _ => None,
        })
        .collect()
}

/// The given due tasks: `task` of `alias`, or none.
fn due_tasks(alias: &str, task: Option<&str>) -> BTreeMap<String, String> {
    task.map(|task| BTreeMap::from([(alias.to_owned(), task.to_owned())]))
        .unwrap_or_default()
}

// h1: X alone under `return_home`, its next task five minutes away: nothing before the threshold,
// then one record (`check_idle_instances`, `return_home`, `next_work_close`, the stretch's
// beginning, the next task's time); the same word again, nothing; a task due, one record naming
// it; the next task a day away, the rest decided and ended, and nothing after it, past the
// threshold too; work holds X (its admission guard), and the next stretch is told from its own
// beginning.
#[test]
fn withheld_h1_an_instance_alone_is_told_once_per_word_and_stretch() {
    let root = TempDir::new().expect("tempdir");
    let clock = Arc::new(ManualRuntimeClock::new(NOW_UNIX_MS, 0));
    let x = instance_id();
    let state = x_state();
    let host = start_x(&root, &clock, x, &state, "return_home", None);
    host.spend_idle_sweep_for_test()
        .expect("the sweep's idle check spent");
    let before = head(&host);
    let check_x = |at: u64, plan: Option<IdlePlan>, task: Option<&str>| {
        clock.set_unix_ms(at);
        host.check_idle_instances_with_due_tasks_for_test(
            &plan
                .map(|plan| BTreeMap::from([(X_ALIAS.to_owned(), plan)]))
                .unwrap_or_default(),
            &due_tasks(X_ALIAS, task),
        )
        .expect("the idle check");
    };

    let t0 = NOW_UNIX_MS;
    check_x(t0, near(t0), None);
    check_x(t0 + HOME_MS - 1, near(t0 + HOME_MS - 1), None);
    assert!(
        told(&host, before).is_empty(),
        "not free for the threshold yet"
    );
    let t1 = t0 + HOME_MS;
    check_x(t1, near(t1), None);
    check_x(t1 + MINUTE_MS, near(t1 + MINUTE_MS), None);
    let t3 = t1 + 2 * MINUTE_MS;
    check_x(t3, due(t3), Some(TASK_X));
    check_x(t3 + MINUTE_MS, due(t3 + MINUTE_MS), Some(TASK_X));
    let t4 = t3 + 2 * MINUTE_MS;
    check_x(t4, far(t4), None);
    assert_eq!(
        host.await_idle_action_ends_for_test(1, GATE_WAIT),
        Some(1),
        "the rest decided ended"
    );
    let t5 = t4 + 2 * HOME_MS;
    check_x(t5, near(t5), None);

    let admission = host
        .instance_admission_for_test(X_ALIAS)
        .expect("X's admission guard");
    let t6 = t5 + MINUTE_MS;
    {
        let _work = admission.lock().expect("hold X's admission guard");
        check_x(t6, near(t6), None);
    }
    let t7 = t6 + MINUTE_MS;
    check_x(t7, near(t7), None);
    let t8 = t7 + HOME_MS;
    check_x(t8, near(t8), None);

    assert_eq!(
        told(&host, before),
        [
            told_of(
                x,
                X_ALIAS,
                IdleHold::NextWorkClose,
                None,
                None,
                t0,
                Some(t1 + NEAR_MS)
            ),
            told_of(
                x,
                X_ALIAS,
                IdleHold::TaskDue,
                None,
                Some(TASK_X),
                t0,
                Some(t3)
            ),
            told_of(
                x,
                X_ALIAS,
                IdleHold::NextWorkClose,
                None,
                None,
                t7,
                Some(t8 + NEAR_MS)
            ),
        ]
    );
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "the Runtime goes on"
    );
    host.close().expect("close the host");
}

/// The group's checks at `GROUP_NOW`, a threshold later and a minute after that, the lease sweep's
/// idle check spent first, A's plan `a` and B's `b` by the check's time (none: none given), B's
/// task `due_b` due when given: what the group was told.
fn group_told(device: &Device, a: PlanAt, b: PlanAt, due_b: Option<&str>) -> Vec<Told> {
    device
        .host
        .spend_idle_sweep_for_test()
        .expect("the sweep's idle check spent");
    let before = head(&device.host);
    for at in [
        GROUP_NOW,
        GROUP_NOW + HOME_MS,
        GROUP_NOW + HOME_MS + MINUTE_MS,
    ] {
        device.clock.set_unix_ms(at);
        let plans = [(A, a(at)), (B, b(at))]
            .into_iter()
            .filter_map(|(alias, plan)| plan.map(|plan| (alias.to_owned(), plan)))
            .collect::<BTreeMap<_, _>>();
        device
            .host
            .check_idle_instances_with_due_tasks_for_test(&plans, &due_tasks(B, due_b))
            .expect("the idle check");
    }
    told(&device.host, before)
}

// h2: both members under `return_home`, none known in front, a day to each next task: one record
// for the device, under its first member in id order, `front_unknown`, naming no member.
#[test]
fn withheld_h2_with_none_known_in_front_one_record_for_the_device() {
    let device = start_group("return_home", "return_home", &[]);
    device.sample();
    let first = if device.ids[A] < device.ids[B] { A } else { B };
    assert_eq!(
        group_told(&device, far, far, None),
        [told_of(
            device.ids[first],
            first,
            IdleHold::FrontUnknown,
            None,
            None,
            GROUP_NOW,
            Some(GROUP_NOW + HOME_MS + DAY_MS)
        )]
    );
    device.close();
}

// h3: A in front under `none`, B under `return_home`: one record, under B, `other_in_front` naming
// A; nothing under A.
#[test]
fn withheld_h3_a_member_in_front_that_rests_nothing_is_named() {
    let device = start_group("none", "return_home", &[]);
    device.sample();
    device.front(A);
    assert_eq!(
        group_told(&device, far, far, None),
        [told_of(
            device.ids[B],
            B,
            IdleHold::OtherInFront,
            Some(A),
            None,
            GROUP_NOW,
            Some(GROUP_NOW + HOME_MS + DAY_MS)
        )]
    );
    device.close();
}

// h4: both under `return_home`, A in front, B's task due: one record, under A, `task_due` naming B
// and its task, the device's plan's evaluation as the next work; nothing under B.
#[test]
fn withheld_h4_another_members_task_due_is_named_with_its_task() {
    let device = start_group("return_home", "return_home", &[]);
    device.sample();
    device.front(A);
    assert_eq!(
        group_told(&device, far, due, Some(TASK_B)),
        [told_of(
            device.ids[A],
            A,
            IdleHold::TaskDue,
            Some(B),
            Some(TASK_B),
            GROUP_NOW,
            Some(GROUP_NOW + HOME_MS)
        )]
    );
    device.close();
}

// h5: both under `return_home`, A in front, B held by a player: one record, under A, `player_held`
// naming B.
#[test]
fn withheld_h5_a_member_held_by_a_player_is_named() {
    let device = start_group("return_home", "return_home", &[]);
    device.sample();
    device.front(A);
    device
        .host
        .hold_player_for_test(B, true)
        .expect("a player holds B");
    assert_eq!(
        group_told(&device, far, far, None),
        [told_of(
            device.ids[A],
            A,
            IdleHold::PlayerHeld,
            Some(B),
            None,
            GROUP_NOW,
            Some(GROUP_NOW + HOME_MS + DAY_MS)
        )]
    );
    device.close();
}

// h6: both under `return_home`, A in front and held by the start's pause: one record, under A,
// `paused`, naming no member.
#[test]
fn withheld_h6_the_member_in_fronts_own_pause() {
    let device = start_group("return_home", "return_home", &[A]);
    device.sample();
    device.front(A);
    assert_eq!(
        group_told(&device, far, far, None),
        [told_of(
            device.ids[A],
            A,
            IdleHold::Paused,
            None,
            None,
            GROUP_NOW,
            Some(GROUP_NOW + HOME_MS + DAY_MS)
        )]
    );
    device.close();
}

// h7: what withholds the device's rest from a member, as the idle check reads it from memory,
// nothing queued or recorded: none known in front; A noted in front, nothing for A and A named
// for B; B held by a player, B named for A; the hold ended and B fenced, B named for A.
#[test]
fn withheld_h7_what_withholds_a_members_rest_as_the_check_reads_it() {
    let device = start_group("return_home", "return_home", &[]);
    let held = |alias: &str| {
        device
            .host
            .idle_member_held_for_test(alias)
            .expect("what withholds the device's rest")
    };
    assert_eq!(held(A), Some((IdleHold::FrontUnknown, None)));
    device.front(A);
    assert_eq!(held(A), None, "A's own");
    assert_eq!(held(B), Some((IdleHold::OtherInFront, Some(A.to_owned()))));
    device
        .host
        .hold_player_for_test(B, true)
        .expect("a player holds B");
    assert_eq!(held(A), Some((IdleHold::PlayerHeld, Some(B.to_owned()))));
    device
        .host
        .hold_player_for_test(B, false)
        .expect("the player's hold ends");
    device.host.fence_instance_for_test(B).expect("fence B");
    assert_eq!(held(A), Some((IdleHold::Fenced, Some(B.to_owned()))));
    device
        .host
        .forget_fence_for_test(B)
        .expect("B's fence taken off");
    assert_eq!(held(A), None, "A's own again");
    device.close();
}
