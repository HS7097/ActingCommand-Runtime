// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #526 rest here (`actingd-config` revision 70; `contracts/device-group.md`, "The member the
//! device rests on"): an idle device of several is moved to the member it is told to rest on
//! (`instance.<id>.idle.rest_device_here`). The planner on a manual clock, and the host with three
//! members A, B and C of one group, each a handset bound to one device (one neutral fake serial or one
//! iOS device key, one fake handset answering the device state of all), each with its own application
//! and the neutral startup package of `gate_526_rest`, whose one step restarts the application; the
//! device is told to rest on B. A is noted in front as a switch notes it. What the device answers in
//! front is the test's until B's application was commanded, B's from then on. The sampler's interval
//! and the facts' lifetime are an hour, so it stays quiet; a test samples the device itself.
//!
//! - The planner: neither gap alone moves the device, both do, a rest of its own and a look do not
//!   begin the quiet time anew and work does (p1); a failed move holds the next back by doubling, a
//!   front left down is moved from only after one, and the member in front ends the row (p2); a move
//!   that met a dark or locked screen is held back alike and told once until work (p3).
//! - Through the host: d1 to d7 and d9 of the slice, the key's own check again (k1), an iOS handset's
//!   front (i1), and a device told nothing (n1). d8 is the configuration's gate
//!   (`runtime-config`, `gate_526_standby_here`).
//! - Fix round 1 (the independent review): B opened by somebody is left alone and rested on by nobody
//!   (d3); B waiting for its client's update or a maintenance is not moved to (d11); a locked screen is
//!   tried again by the same holds and recorded once (d12); a pause (k2) and work (k3) that came since
//!   the check keep the device as it is; A, stopped by a move that failed, is started again (d6), and
//!   what keeps it from coming back is said (d13, d14); a handset taken as unlocked by convention is not
//!   asked for its screen (a1). Fix round 2: what shows after the stop is told and started over, by B
//!   (d10) and by A as it comes back (d15). Each asserts what reached the device, not the outcome alone.
//! - Fix round 3 (the second review): A, whose stop a move asked for, is always brought back or said not
//!   to be: after a link restored or work meanwhile (d16), a stop or a close of its session that failed
//!   (d17), a move tried again from the home screen (d19), a person's pause of B's start (d20), and
//!   every hold, which names the member it is of (d13). Three failed moves give the idle stretch up,
//!   with their stops and starts counted over a day (p4, d18). A person's wait or a fence of any member
//!   keeps the device where it is (d21).
//!
//! Every wait returns as soon as what it waits for has happened; `GATE_WAIT` only bounds a broken
//! run. Nothing names a device.

use super::gate_369_s6c::{GATE_WAIT, claims_after, head, send};
use super::gate_373_nav3a::{AWAY, MENU, RETURN_HOME, screens};
use super::gate_373_nav6::clock_now;
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_479_f3a::bound_ios;
use super::gate_515_acipb_wire::{acipb_handset, reads_of};
use super::gate_526_a3a::{A, B};
use super::gate_526_rest::startup_package;
use super::gate_526_rest_undispatchable as plans;
use super::gate_526_standby as standby;
use super::gate_idle2_auto_host::{admitted, idle_outcomes, packs, rest_record};
use super::instance_workers::all_events;
use super::*;
use crate::codes::{HostCode, IdleCode, IdleHold, IdleLocation};
use crate::host::MoveMeetsForTest;
use crate::idle_action::{
    HandsetRest, HereFront, HereSetAside, IdlePlan, IdlePlanner, IdleStep, IdleView,
    MOVES_FAILED_PER_STRETCH, MemberRest, RestHere,
};
use crate::policy_host::DeviceGroupHold;
use actingcommand_contract::{
    InstanceStuckRecovery, RuntimeConfigManifest, StandbyDevice, StandbyMoveSetAside, StandbyPlan,
    StandbyRest,
};
use actingcommand_device::codes::DeviceStateCode;
use actingcommand_device::{DeviceStateAction, DeviceStateRead};
use actingcommand_policy::{
    DeviceGroupWait, EligibilityState, PolicyCode, SchedulingDecisionState,
};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use actingcommand_scheduler::ClaimKind;
use serde_json::{Value, json};

/// The third member; A and B are `gate_526_a3a`'s names.
const C: &str = "here.member.c";
const APP_A: &str = "neutral.member.a";
const APP_B: &str = "neutral.member.b";
const APP_C: &str = "neutral.member.c";
const MEMBERS: [(&str, &str); 3] = [(A, APP_A), (B, APP_B), (C, APP_C)];
const GROUP: &str = "device.here";
const SERIAL: &str = "TESTSERIAL5269";
/// An application of no member, and the fake handset's home screen.
const OUTSIDE: &str = "com.example.other";
const LAUNCHER: &str = "com.example.launcher";
/// A first pixel that shows no page of the startup package.
const NO_PAGE: [u8; 3] = [1, 2, 3];
/// The manual clock's first Unix reading; its monotonic reading starts at 0.
const T0: u64 = 1_800_000_000_000;
const MINUTE_MS: u64 = 60_000;
/// A day, the longest gap the scheduler plans.
const DAY_MS: u64 = 24 * 60 * MINUTE_MS;
/// `idle.return_home_min_gap_ms`'s default, and the first hold of a move set aside.
const HOME_MS: u64 = 10 * MINUTE_MS;
/// `idle.min_gap_ms`'s default.
const CLOSE_MS: u64 = 30 * MINUTE_MS;
/// `device_state.sample_interval_ms` and `device_state.fact_ttl_ms` here: an hour.
const QUIET_MS: u64 = 60 * MINUTE_MS;

// ---- The planner.

/// A plan evaluated at `at`: no task due, the next one `gap` later (none: none planned).
fn plan_at(at: u64, gap: Option<u64>) -> IdlePlan {
    IdlePlan {
        evaluated_at_unix_ms: at,
        due_now: false,
        next_wake_unix_ms: gap.map(|gap| at + gap),
        reading_due_unix_ms: None,
    }
}

/// A free handset member that may rest, whose device's rest is another's.
fn free() -> IdleView {
    IdleView {
        handset: Some(HandsetRest::Ready),
        member: Some(MemberRest::Withheld),
        ..IdleView::default()
    }
}

/// The device told to rest on the member, `front` in front of it, its gaps the defaults, acted on
/// `worked` times, each work.
fn told_here(front: HereFront, worked: u64) -> RestHere {
    RestHere {
        return_home_min_gap_ms: HOME_MS,
        min_gap_ms: CLOSE_MS,
        front,
        worked,
        used: worked,
        resting: false,
    }
}

/// One check of the member at `at` on a plan made then: whether the device is moved to it.
fn moves(planner: &mut IdlePlanner, here: RestHere, view: IdleView, gap: u64, at: u64) -> bool {
    let step = planner.rest_here(B, Some(here), view, Some(plan_at(at, Some(gap))), at);
    match step {
        None => false,
        Some(IdleStep::RestHere {
            from,
            next_due_unix_ms,
            min_gap_ms,
            since_unix_ms,
            worked,
            stopped: _,
        }) => {
            assert_eq!(from, here.front);
            assert_eq!(worked, here.worked);
            assert_eq!(next_due_unix_ms, Some(at + gap));
            assert_eq!(min_gap_ms, CLOSE_MS);
            assert!(at - since_unix_ms >= HOME_MS);
            true
        }
        other => panic!("only a move: {other:?}"),
    }
}

// p1: free for a millisecond less than the one gap with work far away, or for longer with work a
// millisecond closer than the other: no move; both met: a move, at exactly each gap. A lease of a
// rest's own and a look in between leave the quiet time running, and nothing is decided while either
// lasts; a claim, one queued and an act a check missed each begin it anew. Held as it is, itself in
// front, paused, not able to rest or on a plan older than its last work, the member is not moved to.
#[test]
fn here_p1_both_gaps_move_the_device_and_only_work_begins_the_quiet_time_anew() {
    let other = told_here(HereFront::Other, 0);
    let mut planner = IdlePlanner::default();
    assert!(!moves(&mut planner, other, free(), DAY_MS, T0));
    assert!(!moves(
        &mut planner,
        other,
        free(),
        DAY_MS,
        T0 + HOME_MS - 1
    ));
    assert!(!moves(
        &mut planner,
        other,
        free(),
        CLOSE_MS - 1,
        T0 + HOME_MS
    ));
    assert!(moves(&mut planner, other, free(), CLOSE_MS, T0 + HOME_MS));

    let leased = IdleView {
        leased: true,
        ..free()
    };
    let resting = RestHere {
        resting: true,
        ..other
    };
    let looked_at = IdleView {
        manual: true,
        ..free()
    };
    let quiet: [(&str, RestHere, IdleView); 2] = [
        ("a rest's own lease", resting, leased),
        ("a look", other, looked_at),
    ];
    for (what, here, view) in quiet {
        let mut planner = IdlePlanner::default();
        assert!(!moves(&mut planner, other, free(), DAY_MS, T0), "{what}");
        assert!(
            !moves(&mut planner, here, view, DAY_MS, T0 + HOME_MS),
            "{what}: nothing while it lasts"
        );
        assert!(
            moves(&mut planner, other, free(), DAY_MS, T0 + HOME_MS + 1),
            "{what}: the quiet time ran on"
        );
    }

    let queued = IdleView {
        queued: true,
        ..free()
    };
    let acted = told_here(HereFront::Other, 1);
    let work: [(&str, RestHere, IdleView); 3] = [
        ("a claim", other, leased),
        ("a claim queued", other, queued),
        ("an act between two checks", acted, free()),
    ];
    for (what, here, view) in work {
        let mut planner = IdlePlanner::default();
        assert!(!moves(&mut planner, other, free(), DAY_MS, T0), "{what}");
        let at = T0 + HOME_MS;
        assert!(!moves(&mut planner, here, view, DAY_MS, at), "{what}");
        let after = RestHere {
            worked: here.worked,
            ..other
        };
        assert!(
            !moves(&mut planner, after, free(), DAY_MS, at + 1),
            "{what}"
        );
        assert!(
            !moves(&mut planner, after, free(), DAY_MS, at + HOME_MS - 1),
            "{what}: the quiet time began anew"
        );
        assert!(
            moves(&mut planner, after, free(), DAY_MS, at + 1 + HOME_MS),
            "{what}"
        );
    }

    let paused = IdleView {
        paused: true,
        ..free()
    };
    let unready = IdleView {
        handset: Some(HandsetRest::Unready),
        ..free()
    };
    let uncounted = IdleView {
        run_uncounted: true,
        ..free()
    };
    let kept: [(&str, RestHere, IdleView); 6] = [
        ("held", told_here(HereFront::Held, 0), free()),
        ("in front itself", told_here(HereFront::Own, 0), free()),
        ("a front left down", told_here(HereFront::Down, 0), free()),
        ("paused", other, paused),
        ("a dark handset", other, unready),
        ("a plan that misses a run", other, uncounted),
    ];
    for (what, here, view) in kept {
        let mut planner = IdlePlanner::default();
        for at in [T0, T0 + HOME_MS, T0 + 5 * HOME_MS] {
            assert!(!moves(&mut planner, here, view, DAY_MS, at), "{what}");
        }
    }
    let mut planner = IdlePlanner::default();
    let at = T0 + HOME_MS;
    assert!(!moves(&mut planner, other, free(), DAY_MS, T0));
    assert_eq!(
        planner.rest_here(B, Some(other), free(), None, at),
        None,
        "no plan yet"
    );
    let due = IdlePlan {
        due_now: true,
        ..plan_at(at, None)
    };
    assert_eq!(
        planner.rest_here(B, Some(other), free(), Some(due), at),
        None,
        "a task due"
    );
}

// p2: each move in a row that fails holds the next back 10, 20, 40, 80, 120 and 120 minutes from its
// failure, up to and with the hold's end; after it a front its failure left down is moved from, one
// left down otherwise is not. One given up on its key is no failure, and starts the quiet time anew.
// The member in front, the device moved to it and the key cleared each end the row; work between two
// moves, here after each, does not (it begins the stretch's failures anew, p4).
#[test]
fn here_p2_a_failed_move_holds_the_next_back_by_doubling() {
    let other = told_here(HereFront::Other, 0);
    let mut planner = IdlePlanner::default();
    let mut at = T0;
    assert!(!moves(&mut planner, other, free(), DAY_MS, at));
    at += HOME_MS;
    assert!(moves(&mut planner, other, free(), DAY_MS, at));
    planner.here_left(B);
    assert!(!moves(&mut planner, other, free(), DAY_MS, at + 1));
    at += 1 + HOME_MS;
    assert!(moves(&mut planner, other, free(), DAY_MS, at));
    for (failures, hold_minutes) in [
        (1_u32, 10_u64),
        (2, 20),
        (3, 40),
        (4, 80),
        (5, 120),
        (6, 120),
    ] {
        let until = at + hold_minutes * MINUTE_MS;
        assert_eq!(
            planner.here_failed(B, at, None),
            Some(HereSetAside {
                failures,
                left: MOVES_FAILED_PER_STRETCH - 1,
                next_eligible_unix_ms: Some(until),
            })
        );
        assert_eq!(planner.here_failed(B, at, None), None, "told once");
        let down = told_here(HereFront::Down, u64::from(failures));
        for held in [at, until] {
            assert!(
                !moves(&mut planner, down, free(), DAY_MS, held),
                "failure {failures}: held back"
            );
        }
        at = until + 1;
        assert!(
            moves(&mut planner, down, free(), DAY_MS, at),
            "failure {failures}: tried again"
        );
    }
    assert!(planner.closed().is_empty(), "nothing kept");
    assert!(planner.owing_wakes().is_empty(), "no wake owed");

    planner.here_in_front(B);
    let ended_by: [(&str, Option<RestHere>); 3] = [
        ("the device moved to it", Some(other)),
        ("in front", Some(told_here(HereFront::Own, 0))),
        ("the key cleared", None),
    ];
    for (what, here) in ended_by {
        planner.rest_here(B, here, free(), Some(plan_at(at, None)), at);
        assert!(
            !moves(&mut planner, other, free(), DAY_MS, at),
            "{what}: quiet anew"
        );
        at += HOME_MS;
        assert!(moves(&mut planner, other, free(), DAY_MS, at), "{what}");
        assert_eq!(
            planner.here_failed(B, at, None).map(|aside| aside.failures),
            Some(1),
            "{what} ended the row"
        );
    }
}

// p3 (fix round 1): a move that met a dark or locked screen on its key is held back by the holds of a
// failed one, one row with it, and is to be told the first time alone; work on the device lets the next
// one be told again. None under way, nothing is to be told.
#[test]
fn here_p3_a_dark_or_locked_screen_is_held_back_alike_and_told_once_until_work() {
    let other = told_here(HereFront::Other, 0);
    let mut planner = IdlePlanner::default();
    let mut at = T0;
    assert!(!moves(&mut planner, other, free(), DAY_MS, at));
    assert!(!planner.here_unready(B, at), "no move under way");
    at += HOME_MS;
    assert!(moves(&mut planner, other, free(), DAY_MS, at));
    for (told, hold_minutes) in [(true, 10_u64), (false, 20), (false, 40)] {
        assert_eq!(planner.here_unready(B, at), told, "{hold_minutes} minutes");
        let until = at + hold_minutes * MINUTE_MS;
        for held in [at, until] {
            assert!(
                !moves(&mut planner, other, free(), DAY_MS, held),
                "{hold_minutes} minutes: held back"
            );
        }
        at = until + 1;
        assert!(moves(&mut planner, other, free(), DAY_MS, at));
    }
    assert_eq!(
        planner
            .here_failed(B, at, None)
            .map(|aside| (aside.failures, aside.left)),
        Some((4, MOVES_FAILED_PER_STRETCH - 1)),
        "one row with a failed move, and none of the stretch's failures"
    );

    let worked = told_here(HereFront::Other, 1);
    at += 80 * MINUTE_MS + 1;
    assert!(!moves(&mut planner, worked, free(), DAY_MS, at));
    at += HOME_MS;
    assert!(moves(&mut planner, worked, free(), DAY_MS, at));
    assert!(planner.here_unready(B, at), "told again after work");
}

// p4 (fix round 3, the second review's S3 and S4): the third move that fails since work was last on the
// device gives the stretch up: its record names no time, and nothing moves for days after its hold, nor
// once the upkeep of the connection acted on the device. Work begins the count anew, the row going on.
// A check while a move runs, once its startup package noted the member in front, ends neither the count
// nor the row: that run may fail yet. From a front left down a move names the member the last one had
// stopped, one whose claim could not be queued keeping it; a member seen in front since, it names none.
#[test]
fn here_p4_the_third_failed_move_gives_the_stretch_up_until_work() {
    let other = told_here(HereFront::Other, 0);
    let starting = RestHere {
        resting: true,
        ..told_here(HereFront::Own, 0)
    };
    let leased = IdleView {
        leased: true,
        ..free()
    };
    let mut planner = IdlePlanner::default();
    let mut at = T0;
    assert!(!moves(&mut planner, other, free(), DAY_MS, at));
    at += HOME_MS;
    for (left, hold_minutes) in [(2_u32, 10_u64), (1, 20)] {
        assert!(moves(&mut planner, other, free(), DAY_MS, at));
        assert!(!moves(&mut planner, starting, leased, DAY_MS, at));
        let until = at + hold_minutes * MINUTE_MS;
        assert_eq!(
            planner
                .here_failed(B, at, None)
                .map(|aside| (aside.left, aside.next_eligible_unix_ms)),
            Some((left, Some(until)))
        );
        assert!(!moves(&mut planner, other, free(), DAY_MS, at));
        at = until + 1;
    }
    assert!(moves(&mut planner, other, free(), DAY_MS, at));
    assert!(!moves(&mut planner, starting, leased, DAY_MS, at));
    assert_eq!(
        planner.here_failed(B, at, None),
        Some(HereSetAside {
            failures: 3,
            left: 0,
            next_eligible_unix_ms: None,
        }),
        "given up"
    );
    let tended = RestHere { worked: 1, ..other };
    for (here, days) in [(other, 0), (other, 1), (tended, 2), (tended, 3)] {
        assert!(
            !moves(&mut planner, here, free(), DAY_MS, at + days * DAY_MS),
            "given up: day {days}"
        );
    }
    let used = told_here(HereFront::Other, 2);
    at += 4 * DAY_MS;
    assert!(!moves(&mut planner, used, free(), DAY_MS, at));
    at += HOME_MS;
    assert!(moves(&mut planner, used, free(), DAY_MS, at), "after work");
    assert_eq!(
        planner
            .here_failed(B, at, None)
            .map(|aside| (aside.failures, aside.left)),
        Some((4, 2))
    );

    let mut planner = IdlePlanner::default();
    let names = |planner: &mut IdlePlanner, front: HereFront, at: u64| {
        let here = Some(told_here(front, 0));
        match planner.rest_here(B, here, free(), Some(plan_at(at, None)), at) {
            Some(IdleStep::RestHere { stopped, .. }) => Some(stopped),
            _ => None,
        }
    };
    let stopped = Some(instance_id());
    let mut at = T0;
    assert_eq!(names(&mut planner, HereFront::Other, at), None);
    at += HOME_MS;
    assert_eq!(names(&mut planner, HereFront::Other, at), Some(None));
    for reported in [stopped, None] {
        planner.here_failed(B, at, reported).expect("a failed move");
        assert_eq!(names(&mut planner, HereFront::Down, at), None);
        at += 2 * HOME_MS + 1;
        assert_eq!(names(&mut planner, HereFront::Down, at), Some(stopped));
    }
    planner.here_left(B);
    assert_eq!(names(&mut planner, HereFront::Other, at), None);
    at += HOME_MS;
    assert_eq!(names(&mut planner, HereFront::Down, at), Some(None));
}

// r1 (Workflow #526 standby read): a status of any member names the member the device is told to rest
// on. The move is said of that member while it runs; one that failed is said held back up to and with the
// end of its hold, and the third of a stretch with no time, days later still, until the device's next
// work. A device told nothing says nothing.
#[test]
fn here_r1_a_status_is_told_a_move_and_how_long_it_is_held_back() {
    let other = told_here(HereFront::Other, 0);
    let mut planner = IdlePlanner::default();
    let device = |set_aside: Option<StandbyMoveSetAside>| {
        Some(StandbyDevice {
            rests_on: B.to_owned(),
            set_aside,
        })
    };
    let rest = |planner: &IdlePlanner, at: u64| planner.standby_shown(B, Some(B), at).rest;
    let told = |planner: &IdlePlanner, at: u64| {
        let of_b = planner.standby_shown(B, Some(B), at).device;
        assert_eq!(
            planner.standby_shown(A, Some(B), at).device,
            of_b,
            "A's row says the same"
        );
        of_b
    };
    let mut at = T0;
    assert!(!moves(&mut planner, other, free(), DAY_MS, at));
    assert_eq!(rest(&planner, at), StandbyRest::NotResting);
    assert_eq!(told(&planner, at), device(None));
    assert_eq!(planner.standby_shown(B, None, at).device, None);
    at += HOME_MS;
    for (failures, hold_minutes) in [(1_u32, 10_u64), (2, 20)] {
        assert!(moves(&mut planner, other, free(), DAY_MS, at));
        assert_eq!(rest(&planner, at), StandbyRest::Moving);
        assert_eq!(told(&planner, at), device(None), "not held back");
        assert!(planner.here_failed(B, at, None).is_some());
        assert_eq!(rest(&planner, at), StandbyRest::NotResting);
        let until = at + hold_minutes * MINUTE_MS;
        for held in [at, until] {
            assert_eq!(
                told(&planner, held),
                device(Some(StandbyMoveSetAside {
                    failures,
                    until_unix_ms: Some(until),
                }))
            );
        }
        assert_eq!(told(&planner, until + 1), device(None));
        assert!(!moves(&mut planner, other, free(), DAY_MS, at));
        at = until + 1;
    }
    assert!(moves(&mut planner, other, free(), DAY_MS, at));
    assert!(planner.here_failed(B, at, None).is_some());
    let given_up = device(Some(StandbyMoveSetAside {
        failures: 3,
        until_unix_ms: None,
    }));
    for days in [0, 3] {
        assert_eq!(
            told(&planner, at + days * DAY_MS),
            given_up,
            "day {days}: until work"
        );
    }
    at += 3 * DAY_MS;
    let used = told_here(HereFront::Other, 1);
    assert!(!moves(&mut planner, used, free(), DAY_MS, at));
    assert_eq!(told(&planner, at), device(None), "work on the device");
}

// ---- The host.

/// What a host of the fixture is started with.
struct Setup {
    /// The idle actions of A, B and C.
    actions: [&'static str; 3],
    /// Whether the device is told to rest on B.
    here: bool,
    /// The `device_state` section over the quiet hour.
    device_state: Value,
    /// The members the start holds paused.
    paused: Vec<&'static str>,
    ios: bool,
    /// The handset's touch is ACIPB, so it is taken as awake and unlocked.
    acipb: bool,
}

impl Default for Setup {
    /// The device told to rest on B, all under `return_home` but A, in front, under `none`: what
    /// moves is the move alone.
    fn default() -> Self {
        Self {
            actions: ["none", "return_home", "return_home"],
            here: true,
            device_state: json!({}),
            paused: Vec::new(),
            ios: false,
            acipb: false,
        }
    }
}

fn instance_text(instance: InstanceId) -> String {
    match serde_json::to_value(instance).expect("instance id encodes") {
        Value::String(text) => text,
        other => panic!("an instance id is a string: {other}"),
    }
}

/// The configuration actingd assembles over the defaults file for `setup`.
fn manifest(ids: &BTreeMap<&'static str, InstanceId>, setup: &Setup) -> RuntimeConfigManifest {
    let mut device_state = json!({"sample_interval_ms": QUIET_MS, "fact_ttl_ms": QUIET_MS});
    for (key, value) in setup.device_state.as_object().expect("a section object") {
        device_state[key] = value.clone();
    }
    let texts = MEMBERS.map(|(alias, _)| instance_text(ids[alias]));
    let entries = MEMBERS
        .iter()
        .zip(&texts)
        .zip(setup.actions)
        .map(|(((alias, _), id), action)| {
            let mut entry =
                json!({"instance_id": id, "stuck_recovery": false, "idle": {"action": action}});
            if setup.here && *alias == B {
                entry["idle"]["rest_device_here"] = json!(true);
            }
            entry
        })
        .collect::<Vec<_>>();
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &texts,
        &defaults,
        &json!({"device_state": device_state, "instances": entries}),
        &|_| None,
    )
    .expect("the sections resolve");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// The members' policy identities: the neutral game and server.
fn identities() -> BTreeMap<String, (String, String)> {
    MEMBERS
        .iter()
        .map(|(alias, _)| {
            (
                (*alias).to_owned(),
                ("neutral".to_owned(), "test".to_owned()),
            )
        })
        .collect()
}

/// The started host of the group, A noted in front.
struct Bench {
    root: TempDir,
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    handset: Arc<FakeHandset>,
    ids: BTreeMap<&'static str, InstanceId>,
    states: BTreeMap<&'static str, Arc<FakeState>>,
    startup: PathBuf,
    ios: bool,
}

impl Bench {
    fn start(setup: &Setup) -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = Arc::new(ManualRuntimeClock::new(T0, 0));
        let handset = Arc::new(FakeHandset::default());
        let ids = MEMBERS
            .iter()
            .map(|(alias, _)| (*alias, instance_id()))
            .collect::<BTreeMap<_, _>>();
        let states = MEMBERS
            .iter()
            .map(|(alias, application)| {
                let state = Arc::new(FakeState::default());
                state.observed_open.store(true, Ordering::Release);
                state.physical_task_geometry.store(true, Ordering::Release);
                state
                    .transition_capture_after_input
                    .store(true, Ordering::Release);
                *state.application_id.lock().expect("fake application id") =
                    Some((*application).to_owned());
                screens(&state, vec![AWAY, MENU]);
                (*alias, state)
            })
            .collect::<BTreeMap<_, _>>();
        let mut provider = FakeProvider::from_entries(
            MEMBERS
                .iter()
                .map(|(alias, _)| ((*alias).to_owned(), ids[alias], Arc::clone(&states[alias]))),
        )
        .with_device_endpoints();
        for (alias, _) in MEMBERS {
            let resolved = if setup.acipb {
                acipb_handset(alias, ids[alias])
            } else if setup.ios {
                resolved_handset(alias, ids[alias], bound_ios())
            } else {
                resolved_handset(alias, ids[alias], bound(alias, SERIAL))
            };
            provider = provider
                .with_resolved_for(alias, resolved)
                .with_handset(alias, Arc::clone(&handset));
        }
        let startup = startup_package(&root);
        let request = ContainedTaskRequest::new(startup.to_string_lossy().into_owned())
            .and_then(|request| request.with_response_deadline_ms(MINUTE_MS))
            .expect("startup package request");
        let off = InstanceStuckRecovery {
            enabled: false,
            cooldown_secs: 600,
        };
        let device = ids.values().copied().min().expect("three members");
        let host = RuntimeHost::start(
            config(&root)
                .with_runtime_clock(clock.clone())
                .with_stuck_recovery(
                    MEMBERS
                        .iter()
                        .map(|(alias, _)| ((*alias).to_owned(), off))
                        .collect(),
                )
                .with_startup_packages(
                    MEMBERS
                        .iter()
                        .map(|(alias, _)| ((*alias).to_owned(), request.clone()))
                        .collect(),
                )
                .with_standard_packs_root(Some(packs(root.path(), true)))
                .with_config_manifest(manifest(&ids, setup))
                .with_device_keys(ids.values().map(|id| (*id, device)).collect())
                .with_device_group_names(
                    MEMBERS
                        .iter()
                        .map(|(alias, _)| ((*alias).to_owned(), GROUP.to_owned()))
                        .collect(),
                )
                .with_start_paused(setup.paused.iter().map(|alias| ids[alias]).collect()),
            Arc::new(provider),
        )
        .expect("the group's host");
        let bench = Self {
            root,
            host,
            clock,
            handset,
            ids,
            states,
            startup,
            ios: setup.ios,
        };
        bench
            .host
            .spend_idle_sweep_for_test()
            .expect("the sweep's idle check spent");
        bench.host.device_state_sample_for_test().expect("a sample");
        bench
            .host
            .note_device_front_for_test(A)
            .expect("A in front");
        bench.shows(Some(APP_A));
        bench
    }

    fn state(&self, alias: &str) -> &Arc<FakeState> {
        &self.states[alias]
    }

    /// [`Self::shows_then`] with the home screen in front once the member in front was stopped.
    fn shows(&self, front: Option<&'static str>) {
        self.shows_then(front, Some(LAUNCHER));
    }

    /// The device answers `front` in front from now on, until a member's application is commanded:
    /// one started then is in front, and `after` once the member in front was stopped. An iOS handset
    /// names each member's own application alone.
    fn shows_then(&self, front: Option<&'static str>, after: Option<&'static str>) {
        let commanded = MEMBERS.map(|(alias, application)| {
            let state = self.state(alias);
            let before = state.application_count.load(Ordering::Acquire);
            (application, Arc::downgrade(state), before)
        });
        let ios = self.ios;
        for (alias, own) in MEMBERS {
            let commanded = commanded.clone();
            *self
                .state(alias)
                .foreground_script
                .lock()
                .expect("foreground script") = Some(Arc::new(move |_: usize, _: usize| {
                let mut shown = front;
                for (application, state, before) in &commanded {
                    let Some(state) = state.upgrade() else {
                        continue;
                    };
                    if state.application_count.load(Ordering::Acquire) == *before {
                        continue;
                    }
                    let last = state
                        .application_actions
                        .lock()
                        .expect("fake application actions")
                        .last()
                        .copied();
                    if last != Some(STOP) {
                        shown = Some(*application);
                        break;
                    }
                    if shown == Some(*application) {
                        shown = after;
                    }
                }
                shown
                    .filter(|shown| !ios || *shown == own)
                    .map(str::to_owned)
            }));
        }
    }

    /// One idle check at `at` on plans made then, each member's next task `gaps` away, the lease
    /// sweep's own check spent first.
    fn check(&self, at: u64, gaps: [u64; 3]) {
        self.host
            .spend_idle_sweep_for_test()
            .expect("the sweep's idle check spent");
        self.clock.set_unix_ms(at);
        let plans = MEMBERS
            .iter()
            .zip(gaps)
            .map(|((alias, _), gap)| ((*alias).to_owned(), plan_at(at, Some(gap))))
            .collect::<BTreeMap<_, _>>();
        self.host
            .check_idle_instances_with_identities_for_test(&plans, &identities())
            .expect("the idle check");
    }

    /// [`Self::check`] with a day to each member's next task.
    fn check_far(&self, at: u64) {
        self.check(at, [DAY_MS; 3]);
    }

    /// The first idle check a move tried again after `until` may be decided at: the device found quiet
    /// now, then checked once both the gap from now and `until` are over.
    fn check_after(&self, until: u64) {
        let quiet_again = clock_now(&self.clock);
        self.check_far(quiet_again);
        self.check_far(until.max(quiet_again + HOME_MS) + 1);
    }

    /// `alias`'s registration alone answers `front` in front from now on.
    fn tells(&self, alias: &str, front: Option<&'static str>) {
        *self
            .state(alias)
            .foreground_script
            .lock()
            .expect("foreground script") =
            Some(Arc::new(move |_: usize, _: usize| front.map(str::to_owned)));
    }

    /// The `ends`-th idle claim since the start ended.
    fn await_end(&self, ends: u64) {
        assert_eq!(
            self.host.await_idle_action_ends_for_test(ends, GATE_WAIT),
            Some(ends),
            "idle claim {ends} ended"
        );
    }

    /// The application commands that reached each member.
    fn commands(&self) -> [Vec<ApplicationLifecycleAction>; 3] {
        MEMBERS.map(|(alias, _)| {
            self.state(alias)
                .application_actions
                .lock()
                .expect("fake application actions")
                .clone()
        })
    }

    fn inputs(&self) -> usize {
        MEMBERS
            .iter()
            .map(|(alias, _)| self.state(alias).input_count.load(Ordering::Acquire))
            .sum()
    }

    /// Nothing reached the device but reads.
    fn assert_untouched(&self, case: &str) {
        assert_eq!(
            self.commands(),
            NO_COMMAND,
            "{case}: no application stopped or started"
        );
        assert_eq!(self.inputs(), 0, "{case}: nothing pressed");
        assert!(self.handset.actions().is_empty(), "{case}: nothing sent");
    }

    fn outcomes(&self, alias: &str, after: u64) -> Vec<String> {
        idle_outcomes(&self.host, self.ids[alias], after)
    }

    fn claims(&self, alias: &str, after: u64) -> usize {
        claims_after(&self.host, self.ids[alias], after).len()
    }

    fn front(&self) -> Option<String> {
        self.host
            .device_front_for_test(A)
            .expect("the member in front")
    }

    /// No switch of B is held back or counted.
    fn assert_no_switch_kept(&self) {
        assert_eq!(
            self.host
                .switch_cooldown_entries_for_test()
                .expect("the switch cooldowns"),
            0
        );
        assert_eq!(
            self.host
                .switch_failing_for_test(B)
                .expect("the failed switches"),
            None
        );
    }

    /// The words of B's moves that left the device as it was after `after`, with the member each
    /// names.
    fn left(&self, after: u64) -> Vec<(String, Option<String>)> {
        self.left_by(B, after)
    }

    /// [`Self::left`] of the switches to `alias`.
    fn left_by(&self, alias: &str, after: u64) -> Vec<(String, Option<String>)> {
        standby::told(&self.host, self.ids[alias], after, IdleCode::RestWithheld)
            .iter()
            .filter(|outcome| {
                standby::text(outcome, "operation") == Some(IdleLocation::Action.as_str())
            })
            .map(|outcome| {
                (
                    standby::text(outcome, "idle_hold")
                        .expect("its word")
                        .to_owned(),
                    standby::text(outcome, "idle_hold_alias").map(str::to_owned),
                )
            })
            .collect()
    }

    /// What kept A, which a failed move had stopped, from being started again after `after`: the
    /// `idle_hold` of each record that it did not come back, with the member it names; neither for a
    /// start that failed.
    fn not_back(&self, after: u64) -> Vec<(Option<String>, Option<String>)> {
        standby::told(&self.host, self.ids[A], after, IdleCode::RestHereNotBack)
            .iter()
            .map(|outcome| {
                let text = |key: &str| standby::text(outcome, key).map(str::to_owned);
                (text("idle_hold"), text("idle_hold_alias"))
            })
            .collect()
    }

    /// The applications `alias` was started over after `after`, as each record names one.
    fn started_over(&self, alias: &str, after: u64) -> Vec<String> {
        standby::told(
            &self.host,
            self.ids[alias],
            after,
            IdleCode::RestHereTakenMeanwhile,
        )
        .iter()
        .map(|outcome| {
            standby::text(outcome, "application_id")
                .expect("its application")
                .to_owned()
        })
        .collect()
    }

    /// The device answers `front` in front from the move's step `step` on, whatever is commanded.
    fn shows_from_step(&self, step: usize, front: &'static str) {
        let states = MEMBERS.map(|(alias, _)| Arc::clone(self.state(alias)));
        self.host
            .run_at_move_step_for_test(
                step,
                Box::new(move || {
                    for state in &states {
                        *state.foreground_script.lock().expect("foreground script") =
                            Some(Arc::new(move |_: usize, _: usize| Some(front.to_owned())));
                    }
                }),
            )
            .expect("the hook on the move's step");
    }

    /// The failures of B's moves set aside after `after`: how many in a row, how many more the idle
    /// stretch may have, and when the next is tried, none once it is given up.
    fn set_aside(&self, after: u64) -> Vec<(u64, u64, Option<u64>)> {
        standby::told(&self.host, self.ids[B], after, IdleCode::RestHereSetAside)
            .iter()
            .map(|outcome| {
                let number = |key: &str| outcome.value(key).and_then(Value::as_u64);
                (
                    number("attempts").expect("the failures in a row"),
                    number("remaining_count").expect("the failures left"),
                    number("next_eligible_unix_ms"),
                )
            })
            .collect()
    }

    /// The one failure of B's moves set aside after `after`, the first of its row and its stretch:
    /// when the next is tried.
    fn set_aside_once(&self, after: u64) -> u64 {
        let told = self.set_aside(after);
        assert!(
            matches!(told.as_slice(), [(1, 2, Some(_))]),
            "one failed move: {told:?}"
        );
        told[0].2.expect("tried again")
    }

    /// The `failure_code` of each `application_switch_failed` recorded under B after `after`.
    fn switch_failures(&self, after: u64) -> Vec<String> {
        self.switch_failures_of(B, after)
    }

    /// [`Self::switch_failures`] under `alias`.
    fn switch_failures_of(&self, alias: &str, after: u64) -> Vec<String> {
        all_events(&self.host)
            .iter()
            .filter(|event| {
                event.sequence() > after
                    && event.event_type() == EventType::RuntimeFailed
                    && event.links().instance_id() == Some(&self.ids[alias])
            })
            .filter_map(|event| event.payload().outcome())
            .filter(|outcome| outcome.is(HostCode::ApplicationSwitchFailed))
            .filter_map(|outcome| standby::text(outcome, "failure_code").map(str::to_owned))
            .collect()
    }

    /// A direct run of the startup package on `alias`.
    fn direct_run(&self, alias: &str) -> RuntimeReceipt {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        send(
            &self.host,
            RuntimeOperation::run_contained_task(
                alias,
                ids.mint_holder_id().expect("holder"),
                ContainedTaskRequest::new(self.startup.to_string_lossy().into_owned())
                    .and_then(|request| request.with_response_deadline_ms(MINUTE_MS))
                    .expect("the run's request"),
            ),
            5_269,
        )
    }

    /// A person's launch of `alias`'s application.
    fn launch(&self, alias: &str) {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let launched = send(
            &self.host,
            RuntimeOperation::application_lifecycle(
                alias,
                ids.mint_holder_id().expect("holder"),
                LAUNCH,
            ),
            5_270,
        );
        assert_eq!(
            launched.state(),
            RuntimeReceiptState::Completed,
            "{launched:?}"
        );
    }

    /// `alias`'s fence taken off, so that the host closes as any other.
    fn unfence(&self, alias: &str) {
        self.host
            .forget_fence_for_test(alias)
            .expect("the fence taken off");
    }

    fn close(self) {
        assert!(
            self.host.fatal_error().expect("runtime health").is_none(),
            "the Runtime goes on"
        );
        self.host.close().expect("close the group's host");
    }
}

/// `instance_idle_action` of a device moved to the member it is told to rest on, as `idle_outcomes`
/// writes it.
fn here_record() -> String {
    format!(
        "{} {} rest_here",
        IdleCode::Taken.as_str(),
        IdleLocation::Action.as_str()
    )
}

/// `instance_idle_action` of the member a failed move had stopped, started again.
fn back_record() -> String {
    format!("{}_back", here_record())
}

/// What [`Bench::not_back`] reads of a start of A `word` kept from being tried, of `member`.
fn kept(word: IdleHold, member: Option<&str>) -> (Option<String>, Option<String>) {
    (Some(word.as_str().to_owned()), member.map(str::to_owned))
}

/// A change of the fake handset's state.
type HandsetChange = fn(&mut FakeHandsetState);

const STOP: ApplicationLifecycleAction = ApplicationLifecycleAction::Stop;
const LAUNCH: ApplicationLifecycleAction = ApplicationLifecycleAction::Launch;
const RESTART: ApplicationLifecycleAction = ApplicationLifecycleAction::Restart;
/// No application command reached any member.
const NO_COMMAND: [Vec<ApplicationLifecycleAction>; 3] = [Vec::new(), Vec::new(), Vec::new()];

// d1: once the device has been quiet for the one gap and no work is closer than the other, A is
// stopped and B's startup package starts B, on one claim of B, C untouched: B is in front, one record
// says so, no switch cooldown runs and no failed switch is counted. The next check rests B by its own
// standby package, and nothing moves or rests again. A rests by its own action first, or, under
// `none`, never: B is moved to alike, the rest's own run not counted as use of the device.
#[test]
fn here_d1_a_quiet_device_is_moved_to_the_member_and_rests_by_its_package() {
    for front_action in ["return_home", "none"] {
        let bench = Bench::start(&Setup {
            actions: [front_action, "return_home", "return_home"],
            ..Setup::default()
        });
        standby::write_root(bench.root.path(), true, &[standby::STANDBY]);
        bench
            .host
            .give_standby_identities_for_test(identities())
            .expect("the members' game and server");
        let named = standby::name_standby(&bench.host, bench.ids[B], Some(standby::STANDBY));
        assert_eq!(named.state(), RuntimeReceiptState::Completed, "{named:?}");

        let before = head(&bench.host);
        bench.check_far(T0);
        let mut ends = 0;
        if front_action == "return_home" {
            ends += 1;
            bench.await_end(ends);
            assert_eq!(bench.outcomes(A, before), [rest_record()], "A rests first");
        }
        assert_eq!(bench.claims(B, before), 0, "no move yet");

        bench.check_far(T0 + HOME_MS);
        ends += 1;
        bench.await_end(ends);
        assert_eq!(
            bench.commands(),
            [vec![STOP], vec![RESTART], Vec::new()],
            "{front_action}: A stopped, B started"
        );
        assert_eq!(bench.claims(B, before), 1, "on one claim of B");
        assert_eq!(bench.outcomes(B, before), [here_record()]);
        assert_eq!(bench.front().as_deref(), Some(B));
        bench.assert_no_switch_kept();
        assert!(bench.switch_failures(before).is_empty());

        let after = T0 + HOME_MS + MINUTE_MS;
        bench.check_far(after);
        ends += 1;
        bench.await_end(ends);
        assert_eq!(
            bench.outcomes(B, before),
            [here_record(), standby::standby_record()],
            "B rests by its own package"
        );
        assert!(admitted(&bench.host, before, standby::STANDBY));

        let rested = head(&bench.host);
        for at in [after + HOME_MS, after + 3 * HOME_MS] {
            bench.check_far(at);
        }
        for (alias, _) in MEMBERS {
            assert_eq!(bench.claims(alias, rested), 0, "{alias}: nothing more");
        }
        assert!(
            bench.handset.actions().is_empty(),
            "no wake key and no unlock"
        );
        bench.close();
    }
}

// d2: quiet a millisecond short of the gap, and quiet for longer with another member's next work a
// millisecond closer than the other gap: nothing moves, and A keeps resting where it is. A look, held
// over a check, does not begin the quiet time anew; an application command does, and the device is
// moved once it has been quiet for the gap after it.
#[test]
fn here_d2_neither_gap_alone_moves_it_and_work_begins_the_quiet_time_anew() {
    let bench = Bench::start(&Setup {
        actions: ["return_home"; 3],
        ..Setup::default()
    });
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.await_end(1);
    bench.check_far(T0 + HOME_MS - 1);
    bench.check(T0 + 2 * HOME_MS, [DAY_MS, DAY_MS, CLOSE_MS - 1]);
    assert_eq!(bench.claims(B, before), 0, "neither gap alone");
    assert_eq!(bench.outcomes(A, before), [rest_record()], "A rested once");
    assert_eq!(bench.commands(), NO_COMMAND);
    bench.close();

    let bench = Bench::start(&Setup::default());
    let before = head(&bench.host);
    bench.check_far(T0);
    let admission = bench
        .host
        .instance_admission_for_test(A)
        .expect("the device's admission guard");
    {
        let _looking = admission.lock().expect("hold the device");
        bench.check_far(T0 + HOME_MS);
    }
    assert_eq!(bench.claims(B, before), 0, "nothing while it is looked at");
    let launched = T0 + HOME_MS + 1;
    bench.clock.set_unix_ms(launched);
    bench.launch(A);
    bench.check_far(launched + 1);
    bench.check_far(launched + HOME_MS - 1);
    assert_eq!(bench.claims(B, before), 0, "A was used meanwhile");
    bench.check_far(launched + 1 + HOME_MS);
    bench.await_end(1);
    assert_eq!(
        bench.commands(),
        [vec![LAUNCH, STOP], vec![RESTART], vec![]]
    );
    bench.close();

    let bench = Bench::start(&Setup::default());
    bench.check_far(T0);
    let admission = bench
        .host
        .instance_admission_for_test(A)
        .expect("the device's admission guard");
    {
        let _looking = admission.lock().expect("hold the device");
        bench.check_far(T0 + HOME_MS - 1);
    }
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    assert_eq!(
        bench.front().as_deref(),
        Some(B),
        "a look leaves the quiet time running"
    );
    bench.close();
}

// d3: the host holds A in front and the device shows B. The Runtime moved nothing, so somebody opened B
// (fix round 1, the review's M1): nothing is stopped or started and nothing pressed, one record says
// so, and what is in front is not known any more, so B rests by nothing of its own and nothing moves,
// until the device's next work has switched. Only B held in front by the host and shown there is in
// front already: it is never moved to, and rests by its own action.
#[test]
fn here_d3_the_member_already_in_front_is_neither_stopped_nor_started() {
    let bench = Bench::start(&Setup::default());
    bench.shows(Some(APP_B));
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    for at in [T0 + HOME_MS + 1, T0 + HOME_MS + MINUTE_MS, T0 + 4 * HOME_MS] {
        bench.check_far(at);
    }
    bench.assert_untouched("B opened by somebody");
    assert_eq!(
        bench.left(before),
        [(
            IdleHold::OtherInFront.as_str().to_owned(),
            Some(B.to_owned())
        )]
    );
    assert_eq!(bench.front(), None, "not known any more");
    for (alias, claims) in [(A, 0), (B, 1), (C, 0)] {
        assert_eq!(bench.claims(alias, before), claims, "{alias}");
        assert!(bench.outcomes(alias, before).is_empty(), "{alias}: no rest");
    }
    assert!(bench.set_aside(before).is_empty(), "no failure");
    let ran = bench.direct_run(C);
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert_eq!(bench.front().as_deref(), Some(C), "its next work switches");
    bench.close();

    let bench = Bench::start(&Setup::default());
    bench
        .host
        .note_device_front_for_test(B)
        .expect("B in front");
    bench.shows(Some(APP_B));
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.await_end(1);
    for at in [T0 + HOME_MS, T0 + 4 * HOME_MS] {
        bench.check_far(at);
    }
    assert_eq!(bench.outcomes(B, before), [rest_record()]);
    assert_eq!(bench.claims(B, before), 1, "its rest alone");
    assert_eq!(bench.commands(), NO_COMMAND);
    assert!(bench.left(before).is_empty());
    bench.close();
}

// d4: A paused: nothing moves and A does not rest. B paused: nothing moves, A rests where it is. C
// paused: the device is moved. On the scheduler's latest plans, B's instance unavailable: nothing
// moves, A rests; the same task merely not come: the device is moved.
#[test]
fn here_d4_what_holds_the_front_or_the_member_keeps_the_device_where_it_is() {
    for (paused, a_rests, moved) in [(A, false, false), (B, true, false), (C, true, true)] {
        let bench = Bench::start(&Setup {
            actions: ["return_home"; 3],
            paused: vec![paused],
            ..Setup::default()
        });
        let before = head(&bench.host);
        bench.check_far(T0);
        let mut ends = 0;
        if a_rests {
            ends += 1;
            bench.await_end(ends);
        }
        bench.check_far(T0 + HOME_MS);
        if moved {
            bench.await_end(ends + 1);
        }
        assert_eq!(
            bench.outcomes(A, before).len(),
            usize::from(a_rests),
            "{paused} paused: A's rest"
        );
        assert_eq!(
            bench.claims(B, before),
            usize::from(moved),
            "{paused} paused"
        );
        assert_eq!(
            bench.commands()[0].len(),
            usize::from(moved),
            "{paused} paused: A stopped"
        );
        bench.close();
    }

    // B's task names the same time in both, a day away, so its plan alone would let the device move.
    let latest = |at: u64, eligibility: EligibilityState, code: PolicyCode| {
        plans::latest(
            at,
            vec![
                plans::a_far(at),
                plans::decision(
                    B,
                    plans::TASK_B,
                    SchedulingDecisionState::Blocked,
                    eligibility,
                    code.code(),
                    Some(at + DAY_MS),
                ),
            ],
        )
    };
    for (eligibility, code, moved) in [
        (
            EligibilityState::True,
            PolicyCode::InstanceUnavailable,
            false,
        ),
        (EligibilityState::False, PolicyCode::TriggerFalse, true),
    ] {
        let bench = Bench::start(&Setup {
            actions: ["return_home"; 3],
            ..Setup::default()
        });
        let before = head(&bench.host);
        let check = |at: u64| {
            bench
                .host
                .replace_schedule_explanation_for_test(latest(at, eligibility, code))
                .expect("the scheduler's latest plans");
            bench.clock.set_unix_ms(at);
            bench
                .host
                .check_idle_instances_on_latest_plans_for_test(Some(&identities()))
                .expect("the idle check");
        };
        let code = code.as_str();
        check(T0);
        bench.await_end(1);
        check(T0 + HOME_MS);
        if moved {
            bench.await_end(2);
        }
        assert_eq!(
            bench.outcomes(A, before),
            [rest_record()],
            "{code}: A rests where it is"
        );
        assert_eq!(bench.claims(B, before), usize::from(moved), "{code}");
        assert_eq!(
            bench.commands()[0].len(),
            usize::from(moved),
            "{code}: A stopped"
        );
        bench.close();
    }
}

// d5: by the time the device would be moved an application of none of its members is in front, or its
// home screen, or another member than the one the host holds there, or nothing it can tell: no
// application is stopped or started and nothing is sent. One record says which; what is in front is
// not known any more, so no later check moves or rests anything.
#[test]
fn here_d5_a_device_somebody_uses_is_left_alone() {
    let cases: [(Option<&'static str>, IdleHold, Option<&str>); 4] = [
        (Some(OUTSIDE), IdleHold::OutsideInFront, None),
        (Some(LAUNCHER), IdleHold::OutsideInFront, None),
        (Some(APP_C), IdleHold::OtherInFront, Some(C)),
        (None, IdleHold::FrontUnknown, None),
    ];
    for (front, word, member) in cases {
        let case = format!("{front:?} in front");
        let bench = Bench::start(&Setup::default());
        bench.shows(front);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(1);
        for at in [T0 + 2 * HOME_MS, T0 + 4 * HOME_MS] {
            bench.check_far(at);
        }
        bench.assert_untouched(&case);
        assert_eq!(
            bench.left(before),
            [(word.as_str().to_owned(), member.map(str::to_owned))],
            "{case}"
        );
        assert_eq!(bench.claims(B, before), 1, "{case}: asked once");
        assert_eq!(bench.front(), None, "{case}: not known any more");
        assert!(bench.set_aside(before).is_empty(), "{case}: no failure");
        assert!(bench.switch_failures(before).is_empty(), "{case}");
        assert!(
            !all_events(&bench.host).iter().any(|event| {
                event.sequence() > before && format!("{:?}", event.payload()).contains(OUTSIDE)
            }),
            "{case}: the application read is not recorded"
        );
        bench.close();
    }
}

// d6: B's startup package reaches no home: A was stopped and B started. The failed switch is recorded
// with its cause, one record sets the move aside for 10 minutes, and neither a cooldown nor a failed
// switch is counted. Fix round 1: the handset is not left with nothing in front: on one claim of A, B,
// which shows, is stopped and A's startup package run, once: A is in front again, one record says so,
// on an Android and on an iOS handset, with no wake key and no unlock. Up to the hold's end nothing
// moves; after it the device is moved to B from A again. Its next work meanwhile switches as always: a
// run of C before the hold's end completes with C in front.
#[test]
fn here_d6_a_failed_move_is_set_aside_and_the_next_work_switches_as_always() {
    for (ios, work_comes) in [(false, false), (false, true), (true, false)] {
        let bench = Bench::start(&Setup {
            ios,
            ..Setup::default()
        });
        screens(bench.state(B), vec![NO_PAGE]);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(2);
        assert_eq!(
            bench.commands(),
            [vec![STOP, RESTART], vec![RESTART, STOP], Vec::new()],
            "A stopped, B started, B stopped, A started again"
        );
        assert_eq!(bench.switch_failures(before).len(), 1);
        let until = bench.set_aside_once(before);
        // The runs' own waits move the manual clock, so the failure lies between the check and now.
        assert!(
            (T0 + 2 * HOME_MS..=clock_now(&bench.clock) + HOME_MS).contains(&until),
            "ten minutes from the failure: {until}"
        );
        assert!(bench.outcomes(B, before).is_empty(), "nothing taken");
        assert_eq!(bench.outcomes(A, before), [back_record()]);
        assert_eq!(bench.claims(A, before), 1, "tried once");
        assert_eq!(bench.front().as_deref(), Some(A), "A is in front again");
        assert!(bench.not_back(before).is_empty());
        assert!(bench.handset.actions().is_empty(), "no wake, no unlock");
        assert_eq!(bench.inputs(), 0, "nothing pressed");
        bench.assert_no_switch_kept();

        bench.shows(Some(APP_A));
        let held = head(&bench.host);
        if work_comes {
            let ran = bench.direct_run(C);
            assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
            assert_eq!(bench.front().as_deref(), Some(C));
            assert_eq!(bench.commands()[2], [RESTART], "C's own startup package");
            bench.close();
            continue;
        }
        let quiet_again = clock_now(&bench.clock);
        bench.check_far(quiet_again);
        bench.check_far(until);
        assert_eq!(bench.claims(B, held), 0, "held back up to the hold's end");
        screens(bench.state(B), vec![AWAY]);
        bench.check_far(until.max(quiet_again + HOME_MS) + 1);
        bench.await_end(3);
        assert_eq!(
            bench.commands(),
            [
                vec![STOP, RESTART, STOP],
                vec![RESTART, STOP, RESTART],
                Vec::new()
            ],
            "moved from A again"
        );
        assert_eq!(bench.outcomes(B, held), [here_record()]);
        assert_eq!(bench.front().as_deref(), Some(B));
        assert!(bench.set_aside(held).is_empty());
        bench.close();
    }
}

// d7: under `device_state.screen_asleep` `wake` and `keyguard_insecure` `dismiss`. The screen went
// dark, or its keyguard shows, after the reading the move was decided on: the move sends nothing, no
// application is stopped, and A stays in front. It goes dark only after the move looked: A is stopped,
// and B's startup package ends at its start gate `device_asleep` with no wake key, no unlock, no hold
// and no command; fix round 1: nor is A started again on the dark handset, which one record says. The
// same package on the same dark handset, run by a person, wakes it.
#[test]
fn here_d7_the_move_wakes_and_unlocks_no_handset() {
    let start = || {
        Bench::start(&Setup {
            device_state: json!({"screen_asleep": "wake", "keyguard_insecure": "dismiss"}),
            ..Setup::default()
        })
    };
    let changes: [(&str, HandsetChange); 2] = [
        ("dark", |state| state.screen = "Asleep"),
        ("on its keyguard", |state| state.keyguard_showing = true),
    ];
    for (case, change) in changes {
        let bench = start();
        bench.handset.script(change);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(1);
        bench.assert_untouched(case);
        assert_eq!(
            bench.left(before),
            [(IdleHold::HandsetUnready.as_str().to_owned(), None)],
            "{case}"
        );
        assert_eq!(bench.front().as_deref(), Some(A), "{case}");
        bench.close();
    }

    let bench = start();
    bench.handset.script(|state| {
        state.screen = "Asleep";
        state.awake_power_reads = 1;
    });
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(2);
    assert_eq!(
        bench.commands(),
        [vec![STOP], Vec::new(), Vec::new()],
        "B's startup package ended at its start gate"
    );
    assert_eq!(
        bench.not_back(before),
        [kept(IdleHold::HandsetUnready, None)],
        "A is not back"
    );
    assert_eq!(
        bench.switch_failures(before),
        [DeviceStateCode::DeviceAsleep.as_str()]
    );
    assert_eq!(bench.set_aside(before).len(), 1);
    assert!(bench.handset.actions().is_empty(), "no wake, no unlock");
    assert_eq!(bench.inputs(), 0);
    for (alias, _) in MEMBERS {
        assert_eq!(
            bench
                .host
                .device_state_hold_for_test(bench.ids[alias])
                .expect("the device-state machine"),
            None,
            "{alias}: no hold"
        );
    }

    let ran = bench.direct_run(B);
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert_eq!(bench.handset.actions(), [DeviceStateAction::Wake]);
    bench.close();
}

// d9: while the move holds the device, A's work waits behind B's claim, as behind a rest; once it is
// over nothing keeps A from its device, and (fix round 1) a run of A switches back to it and completes.
#[test]
fn here_d9_work_that_comes_during_the_move_waits_for_it() {
    let bench = Bench::start(&Setup::default());
    let on_key = bench
        .host
        .device_group_hold_on_idle_rest_key_for_test(A)
        .expect("the hook on the move's key");
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    assert_eq!(
        on_key
            .recv_timeout(GATE_WAIT)
            .expect("A's hold read on the move's key"),
        Some(DeviceGroupHold {
            wait: DeviceGroupWait::Held,
            alias: B.to_owned(),
            task_id: None,
            holder_kind: Some(ClaimKind::EmulatorControl),
        })
    );
    assert_eq!(bench.front().as_deref(), Some(B), "the move went on");
    assert_eq!(
        bench
            .host
            .device_group_hold_for_test(A)
            .expect("A's hold after the move"),
        None
    );
    let ran = bench.direct_run(A);
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    assert_eq!(bench.front().as_deref(), Some(A), "A has its device back");
    assert_eq!(bench.commands()[1], [RESTART, STOP], "B stopped for it");
    bench.close();
}

// d10 (fix round 1, the review's S2; fix round 2, the coordinator's ruling): A was stopped, and before B
// is started the device shows an application of no member, another member's or A's again, uncovered by
// the stop: B is started over it and is in front, nothing is pressed and that application not stopped;
// one record names it, and nothing failed or was set aside. With the home screen, B's own or nothing in
// front, B is started alike and no such record made.
#[test]
fn here_d10_what_shows_after_the_stop_is_started_over_and_told() {
    let cases: [(Option<&'static str>, bool); 6] = [
        (Some(OUTSIDE), true),
        (Some(APP_C), true),
        (Some(APP_A), true),
        (Some(LAUNCHER), false),
        (Some(APP_B), false),
        (None, false),
    ];
    for (after, told) in cases {
        let bench = Bench::start(&Setup::default());
        bench.shows_then(Some(APP_A), after);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(1);
        assert_eq!(
            bench.commands(),
            [vec![STOP], vec![RESTART], Vec::new()],
            "{after:?}: B started, nothing but A stopped"
        );
        assert_eq!(bench.inputs(), 0, "{after:?}: nothing pressed");
        assert!(
            bench.handset.actions().is_empty(),
            "{after:?}: nothing sent"
        );
        assert_eq!(bench.front().as_deref(), Some(B), "{after:?}");
        assert_eq!(bench.outcomes(B, before), [here_record()], "{after:?}");
        assert_eq!(
            bench.started_over(B, before),
            after
                .filter(|_| told)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
            "{after:?}"
        );
        for (alias, claims) in [(A, 0), (B, 1), (C, 0)] {
            assert_eq!(bench.claims(alias, before), claims, "{after:?}: {alias}");
        }
        assert!(bench.left(before).is_empty(), "{after:?}");
        assert!(bench.set_aside(before).is_empty(), "{after:?}: no failure");
        assert!(bench.switch_failures(before).is_empty(), "{after:?}");
        bench.close();
    }
}

// d11 (fix round 1, the review's S4): B waits for its client's update: nothing is stopped or started,
// and A rests where it is; the update made, the device is moved. The same while a maintenance page B
// met defers its tasks, up to that deferral's end (the first interval, a minute).
#[test]
fn here_d11_a_member_that_waits_for_its_client_is_not_moved_to() {
    let bench = Bench::start(&Setup {
        actions: ["return_home"; 3],
        ..Setup::default()
    });
    let update = |required: bool| {
        bench
            .host
            .record_application_update_for_test(B, required)
            .expect("B's update fact");
    };
    update(true);
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.await_end(1);
    bench.check_far(T0 + HOME_MS);
    bench.check_far(T0 + 2 * HOME_MS);
    assert_eq!(bench.commands(), NO_COMMAND, "B waits for its update");
    assert_eq!(bench.claims(B, before), 0);
    assert_eq!(
        bench.outcomes(A, before),
        [rest_record()],
        "A rests where it is"
    );
    update(false);
    bench.check_far(T0 + 2 * HOME_MS + 1);
    bench.await_end(2);
    assert_eq!(bench.commands(), [vec![STOP], vec![RESTART], Vec::new()]);
    bench.close();

    let bench = Bench::start(&Setup::default());
    let before = head(&bench.host);
    bench.check_far(T0);
    let met = T0 + HOME_MS;
    bench.clock.set_unix_ms(met);
    bench
        .host
        .record_maintenance_for_test(B, "maintenance:test")
        .expect("B met a maintenance page");
    bench.check_far(met);
    bench.check_far(met + MINUTE_MS - 1);
    assert_eq!(bench.commands(), NO_COMMAND, "a maintenance defers B");
    assert_eq!(bench.claims(B, before), 0);
    bench.check_far(met + MINUTE_MS);
    bench.await_end(1);
    assert_eq!(bench.commands(), [vec![STOP], vec![RESTART], Vec::new()]);
    bench.close();
}

// d12 (fix round 1, the review's S5): the screen is on and shows its keyguard, which the check does not
// read and the key does: the move is tried again after 10, 20, 40, 80 and 120 minutes and no sooner,
// each time nothing stopped, started or sent, with A still held in front, and one record is made of it
// all. Work on the device meanwhile, and the next try says so again.
#[test]
fn here_d12_a_locked_screen_is_tried_again_by_the_same_holds_and_recorded_once() {
    let bench = Bench::start(&Setup::default());
    bench.handset.script(|state| state.keyguard_showing = true);
    let before = head(&bench.host);
    let locked: (String, Option<String>) = (IdleHold::HandsetUnready.as_str().to_owned(), None);
    bench.check_far(T0);
    let mut at = T0 + HOME_MS;
    for (tries, hold_minutes) in (1_u64..).zip([10_u64, 20, 40, 80, 120]) {
        bench.check_far(at);
        bench.await_end(tries);
        let until = at + hold_minutes * MINUTE_MS;
        bench.check_far(at + 1);
        bench.check_far(until);
        assert_eq!(
            bench.claims(B, before),
            usize::try_from(tries).expect("a small count"),
            "held back {hold_minutes} minutes"
        );
        at = until + 1;
    }
    bench.assert_untouched("on its keyguard");
    assert_eq!(bench.left(before), std::slice::from_ref(&locked), "once");
    assert!(bench.set_aside(before).is_empty(), "no failed move");
    assert!(bench.switch_failures(before).is_empty());
    assert_eq!(bench.front().as_deref(), Some(A));

    bench.handset.script(|state| state.keyguard_showing = false);
    bench.clock.set_unix_ms(at);
    bench.launch(A);
    bench.handset.script(|state| state.keyguard_showing = true);
    bench.check_far(at);
    bench.check_far(at + HOME_MS);
    bench.await_end(6);
    assert_eq!(bench.left(before), [locked.clone(), locked]);
    assert_eq!(bench.commands(), [vec![LAUNCH], Vec::new(), Vec::new()]);
    bench.close();
}

/// A way the member a failed move had stopped does not come back (d13).
struct NotBack {
    case: &'static str,
    /// What happens before or during its start.
    arrange: fn(&Bench),
    /// The `idle_hold` of the record that it is not back, and the member it names.
    told: (IdleHold, Option<&'static str>),
}

impl NotBack {
    /// `what` happens to `alias` once A's start holds its key.
    fn meets(bench: &Bench, alias: &str, what: MoveMeetsForTest) {
        bench
            .host
            .meet_at_move_step_for_test(2, alias, what)
            .expect("what A's start meets");
    }
}

// d13 (fix round 1): B's startup package failed, and A is not started again. A is paused right before
// B, which shows, would be stopped for it, or the screen has gone dark: nothing is stopped or started,
// and one record says A is not back and why. Fix round 3 (the second review's S6 and S7): so with B on
// a page for a person, named as the one that waits, B or A fenced, C put in front by work meanwhile,
// and a link restored meanwhile while the device tells nothing in front. Each is tried once.
#[test]
fn here_d13_what_keeps_the_stopped_member_from_coming_back_is_told_and_nothing_sent() {
    let cases = [
        NotBack {
            case: "paused",
            arrange: |bench| {
                bench
                    .host
                    .pause_at_move_step_for_test(3, A)
                    .expect("a pause of A");
            },
            told: (IdleHold::Paused, Some(A)),
        },
        NotBack {
            case: "dark",
            arrange: |bench| {
                let handset = Arc::clone(&bench.handset);
                bench
                    .host
                    .run_at_move_step_for_test(
                        2,
                        Box::new(move || handset.script(|state| state.screen = "Asleep")),
                    )
                    .expect("a screen gone dark");
            },
            told: (IdleHold::HandsetUnready, None),
        },
        NotBack {
            case: "B waits for a person",
            arrange: |bench| NotBack::meets(bench, B, MoveMeetsForTest::PersonAwaited),
            told: (IdleHold::PersonWait, Some(B)),
        },
        NotBack {
            case: "B fenced",
            arrange: |bench| NotBack::meets(bench, B, MoveMeetsForTest::Fenced),
            told: (IdleHold::Fenced, Some(B)),
        },
        NotBack {
            case: "A fenced",
            arrange: |bench| NotBack::meets(bench, A, MoveMeetsForTest::Fenced),
            told: (IdleHold::Fenced, Some(A)),
        },
        NotBack {
            case: "C in front by work",
            arrange: |bench| NotBack::meets(bench, C, MoveMeetsForTest::PutInFront),
            told: (IdleHold::OtherInFront, Some(C)),
        },
        NotBack {
            case: "a link restored and nothing told in front",
            arrange: |bench| {
                bench.tells(A, None);
                NotBack::meets(bench, A, MoveMeetsForTest::LinkRestored);
            },
            told: (IdleHold::FrontUnknown, None),
        },
    ];
    for NotBack {
        case,
        arrange,
        told,
    } in cases
    {
        let bench = Bench::start(&Setup::default());
        screens(bench.state(B), vec![NO_PAGE]);
        arrange(&bench);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(2);
        assert_eq!(
            bench.commands(),
            [vec![STOP], vec![RESTART], Vec::new()],
            "{case}: nothing stopped or started for A"
        );
        assert_eq!(bench.inputs(), 0, "{case}");
        assert!(bench.handset.actions().is_empty(), "{case}: nothing sent");
        assert_eq!(bench.claims(A, before), 1, "{case}: once");
        let (word, member) = told;
        assert_eq!(bench.not_back(before), [kept(word, member)], "{case}");
        assert!(bench.left_by(A, before).is_empty(), "{case}");
        assert!(bench.started_over(A, before).is_empty(), "{case}");
        assert!(bench.outcomes(A, before).is_empty(), "{case}");
        assert_eq!(
            bench.front().as_deref(),
            member.filter(|_| word == IdleHold::OtherInFront),
            "{case}"
        );
        assert_eq!(bench.set_aside(before).len(), 1, "{case}: one failed move");
        if word == IdleHold::Fenced {
            bench.unfence(member.expect("the fenced member"));
        }
        bench.close();
    }
}

// d14 (fix round 1): B's startup package fails and A's own after it: A was stopped and started once, its
// failed switch is recorded under A, and one record of its own, not the move's, says A is not back. The
// front is down. Up to the hold's end nothing is tried; after it B is started from the home screen, with
// nothing more to stop.
#[test]
fn here_d14_a_stopped_member_that_fails_to_come_back_is_told_apart_from_the_failed_move() {
    let bench = Bench::start(&Setup::default());
    for alias in [A, B] {
        screens(bench.state(alias), vec![NO_PAGE]);
    }
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(2);
    assert_eq!(
        bench.commands(),
        [vec![STOP, RESTART], vec![RESTART, STOP], Vec::new()]
    );
    assert_eq!(bench.not_back(before), [(None, None)]);
    assert_eq!(bench.switch_failures_of(A, before).len(), 1);
    assert_eq!(bench.switch_failures(before).len(), 1);
    assert!(bench.outcomes(A, before).is_empty());
    let until = bench.set_aside_once(before);
    assert_eq!(
        bench
            .host
            .idle_member_rest_for_test(B)
            .expect("the device's rest"),
        Some(MemberRest::Down)
    );

    bench.shows(Some(LAUNCHER));
    let held = head(&bench.host);
    let quiet_again = clock_now(&bench.clock);
    bench.check_far(quiet_again);
    bench.check_far(until);
    for alias in [A, B] {
        assert_eq!(bench.claims(alias, held), 0, "{alias}: not tried again");
    }
    screens(bench.state(B), vec![AWAY]);
    bench.check_far(until.max(quiet_again + HOME_MS) + 1);
    bench.await_end(3);
    assert_eq!(
        bench.commands(),
        [
            vec![STOP, RESTART],
            vec![RESTART, STOP, RESTART],
            Vec::new()
        ],
        "started from the home screen"
    );
    assert_eq!(bench.outcomes(B, held), [here_record()]);
    assert_eq!(bench.front().as_deref(), Some(B));
    bench.close();
}

// d15 (fix round 2, the coordinator's ruling): B's startup package failed, and by the time A is to be
// started again an application of no member, or another member's, is in front: A is started over it and
// is in front again, that application neither pressed nor stopped, and one record names it.
#[test]
fn here_d15_the_stopped_member_comes_back_over_another_application() {
    for front in [OUTSIDE, APP_C] {
        let bench = Bench::start(&Setup::default());
        screens(bench.state(B), vec![NO_PAGE]);
        bench.shows_from_step(2, front);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(2);
        assert_eq!(
            bench.commands(),
            [vec![STOP, RESTART], vec![RESTART], Vec::new()],
            "{front}: A started, nothing stopped for it"
        );
        assert_eq!(bench.inputs(), 0, "{front}: nothing pressed");
        assert!(bench.handset.actions().is_empty(), "{front}: nothing sent");
        assert_eq!(bench.front().as_deref(), Some(A), "{front}");
        assert_eq!(bench.outcomes(A, before), [back_record()], "{front}");
        assert_eq!(bench.started_over(A, before), [front], "{front}");
        assert!(bench.started_over(B, before).is_empty(), "{front}");
        assert!(bench.left_by(A, before).is_empty(), "{front}");
        assert!(bench.not_back(before).is_empty(), "{front}");
        assert_eq!(bench.set_aside(before).len(), 1, "{front}: B's failed move");
        bench.close();
    }
}

// d16 (fix round 3, the second review's S1): B's startup package failed, and before A is started again
// the handset's link broke and came back, or work came and went that put nothing in front: A comes back
// all the same, over what is in front. With the link back and the read of what is in front failing,
// nothing is sent and one record says A is not back; the front stays down, so after the hold the device
// is moved from the home screen.
#[test]
fn here_d16_what_acts_on_the_device_meanwhile_keeps_the_stopped_member_from_nothing() {
    for link in [true, false] {
        let bench = Bench::start(&Setup::default());
        screens(bench.state(B), vec![NO_PAGE]);
        if link {
            NotBack::meets(&bench, A, MoveMeetsForTest::LinkRestored);
        } else {
            bench
                .host
                .act_at_move_step_for_test(2, C)
                .expect("work meanwhile");
        }
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(2);
        assert_eq!(
            bench.commands(),
            [vec![STOP, RESTART], vec![RESTART, STOP], Vec::new()],
            "link {link}: A started again"
        );
        assert_eq!(bench.outcomes(A, before), [back_record()], "link {link}");
        assert!(bench.not_back(before).is_empty(), "link {link}");
        assert_eq!(bench.front().as_deref(), Some(A), "link {link}");
        assert_eq!(bench.inputs(), 0, "link {link}: nothing pressed");
        assert!(bench.handset.actions().is_empty(), "link {link}");
        bench.close();
    }

    let bench = Bench::start(&Setup::default());
    screens(bench.state(B), vec![NO_PAGE]);
    NotBack::meets(&bench, A, MoveMeetsForTest::LinkRestored);
    *bench
        .state(A)
        .foreground_error_once
        .lock()
        .expect("one-shot foreground error") =
        Some(DeviceError::transient("fixture foreground query failed"));
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(2);
    assert_eq!(
        bench.commands(),
        [vec![STOP], vec![RESTART], Vec::new()],
        "nothing sent for A"
    );
    assert_eq!(bench.not_back(before), [(None, None)]);
    assert_eq!(
        bench.switch_failures_of(A, before),
        [HostCode::ApplicationForegroundUnknown.as_str()]
    );
    let until = bench.set_aside_once(before);
    let held = head(&bench.host);
    bench.shows(Some(LAUNCHER));
    screens(bench.state(B), vec![AWAY]);
    bench.check_after(until);
    bench.await_end(3);
    assert_eq!(
        bench.commands(),
        [vec![STOP], vec![RESTART, RESTART], Vec::new()],
        "moved from the home screen"
    );
    assert_eq!(bench.outcomes(B, held), [here_record()]);
    assert_eq!(bench.front().as_deref(), Some(B));
    bench.close();
}

/// A way the move fails with its stop of A (d17).
struct StopFails {
    case: &'static str,
    arrange: fn(&Bench),
    /// The commands that reached B, whose start then came or not.
    of_b: &'static [ApplicationLifecycleAction],
}

// d17 (fix round 3, the second review's S2): the move asked for A's stop and failed in it or after it:
// the close of A's session failed though A is stopped, the stop itself failed so that nobody knows, or
// the records of the switch did. A is brought back in each, once, and one failed move is set aside;
// after its hold the device is moved from A again. A still in front after a stop that failed is left
// there, nothing started, and told.
#[test]
fn here_d17_a_stop_that_went_wrong_leaves_no_member_stopped_and_unsaid() {
    let cases = [
        StopFails {
            case: "the close of A's session",
            arrange: |bench| {
                bench
                    .host
                    .fail_next_member_close_for_test()
                    .expect("the close of A's session");
            },
            of_b: &[],
        },
        StopFails {
            case: "A's stop",
            arrange: |bench| {
                bench
                    .state(A)
                    .fail_application_on
                    .store(1, Ordering::Release);
            },
            of_b: &[],
        },
        StopFails {
            case: "the switch's own records",
            arrange: |bench| {
                bench
                    .host
                    .fail_next_switch_steps_for_test()
                    .expect("the switch's records");
            },
            of_b: &[RESTART, STOP],
        },
    ];
    for StopFails {
        case,
        arrange,
        of_b,
    } in cases
    {
        let bench = Bench::start(&Setup::default());
        arrange(&bench);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(2);
        assert_eq!(
            bench.commands(),
            [vec![STOP, RESTART], of_b.to_vec(), Vec::new()],
            "{case}: A started again"
        );
        assert_eq!(bench.outcomes(A, before), [back_record()], "{case}");
        assert!(bench.not_back(before).is_empty(), "{case}");
        assert_eq!(bench.claims(A, before), 1, "{case}: once");
        assert_eq!(bench.front().as_deref(), Some(A), "{case}");

        let until = bench.set_aside_once(before);
        bench.check_after(until);
        bench.await_end(3);
        let mut of_b = of_b.to_vec();
        of_b.push(RESTART);
        assert_eq!(
            bench.commands(),
            [vec![STOP, RESTART, STOP], of_b, Vec::new()],
            "{case}: moved from A again"
        );
        assert_eq!(bench.front().as_deref(), Some(B), "{case}");
        bench.close();
    }

    let bench = Bench::start(&Setup::default());
    bench
        .state(A)
        .fail_application_on
        .store(1, Ordering::Release);
    bench.shows_from_step(2, APP_A);
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(2);
    assert_eq!(
        bench.commands(),
        [vec![STOP], Vec::new(), Vec::new()],
        "A in front still: left there"
    );
    assert_eq!(
        bench.left_by(A, before),
        [(
            IdleHold::OtherInFront.as_str().to_owned(),
            Some(A.to_owned())
        )]
    );
    assert!(bench.not_back(before).is_empty());
    bench.close();
}

// d18 (fix round 3, the second review's S3 and S7): B never starts, A always comes back. Three moves
// fail, tried again after 10 and 20 minutes; each record says how many the stretch has left, the last 0
// and no time. Then nothing moves however long the device is idle, a day here, a link restored in it
// included: in the whole stretch at most 6 stops and 6 starts reached the device, 3 of each member's.
// The device's next work begins the count anew.
#[test]
fn here_d18_three_failed_moves_bound_what_an_idle_stretch_sends() {
    let bench = Bench::start(&Setup::default());
    screens(bench.state(B), vec![NO_PAGE]);
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    for failed in 1..=3_u64 {
        bench.await_end(2 * failed);
        let told = bench.set_aside(before);
        let &(row, left, next) = told.last().expect("a failed move");
        assert_eq!((row, left), (failed, 3 - failed), "{told:?}");
        assert_eq!(next.is_some(), failed < 3, "{told:?}");
        assert_eq!(bench.front().as_deref(), Some(A), "A is back");
        if let Some(until) = next {
            bench.check_after(until);
        }
    }

    let given_up = head(&bench.host);
    let quiet = clock_now(&bench.clock);
    for half_hours in 0..=48_u64 {
        if half_hours == 24 {
            bench
                .host
                .link_restored_for_test(A)
                .expect("the link restored");
        }
        bench.check_far(quiet + half_hours * CLOSE_MS);
    }
    for (alias, _) in MEMBERS {
        assert_eq!(bench.claims(alias, given_up), 0, "{alias}: given up");
    }
    let sent = bench.commands().concat();
    let count = |action: ApplicationLifecycleAction| {
        sent.iter().filter(|command| **command == action).count()
    };
    assert!(count(STOP) <= 6, "at most 6 stops: {sent:?}");
    assert!(count(RESTART) <= 6, "at most 6 starts: {sent:?}");
    assert_eq!(
        bench.commands(),
        [[STOP, RESTART].repeat(3), [RESTART, STOP].repeat(3), vec![]]
    );

    let ran = bench.direct_run(A);
    assert_eq!(ran.state(), RuntimeReceiptState::Completed, "{ran:?}");
    let worked = head(&bench.host);
    bench.check_after(clock_now(&bench.clock));
    bench.await_end(8);
    assert_eq!(
        bench.commands()[1],
        [RESTART, STOP].repeat(4),
        "moved after work"
    );
    assert!(
        matches!(bench.set_aside(worked).as_slice(), [(4, 2, Some(_))]),
        "the count anew, the row going on"
    );
    assert_eq!(bench.front().as_deref(), Some(A), "A is back");
    bench.close();
}

// d19 (fix round 3, the second review's S4 and S7): neither B nor A started, and the device is moved
// again from the home screen: B fails once more, and A, which the move before had stopped, is started
// again after it and is in front. Another application in front instead of the home screen by then:
// nothing is stopped or started, one record says so, and nothing more is tried.
#[test]
fn here_d19_a_move_tried_again_from_the_home_screen_brings_the_stopped_member_back_too() {
    for front in [LAUNCHER, OUTSIDE] {
        let bench = Bench::start(&Setup::default());
        for alias in [A, B] {
            screens(bench.state(alias), vec![NO_PAGE]);
        }
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(2);
        assert_eq!(bench.not_back(before), [(None, None)], "{front}");
        let until = bench.set_aside_once(before);

        bench.shows(Some(front));
        screens(bench.state(A), vec![AWAY]);
        let held = head(&bench.host);
        bench.check_after(until);
        if front == OUTSIDE {
            bench.await_end(3);
            bench.check_after(until + DAY_MS);
            assert_eq!(
                bench.commands(),
                [vec![STOP, RESTART], vec![RESTART, STOP], Vec::new()],
                "nothing for {front}"
            );
            assert_eq!(
                bench.left(held),
                [(IdleHold::OutsideInFront.as_str().to_owned(), None)]
            );
            assert_eq!(bench.claims(B, held), 1, "asked once");
            assert_eq!(bench.claims(A, held), 0);
            bench.close();
            continue;
        }
        bench.await_end(4);
        assert_eq!(
            bench.commands(),
            [
                vec![STOP, RESTART, RESTART],
                vec![RESTART, STOP, RESTART, STOP],
                Vec::new()
            ],
            "B started and stopped, A started again"
        );
        assert_eq!(bench.outcomes(A, held), [back_record()]);
        assert!(bench.not_back(held).is_empty());
        assert_eq!(bench.front().as_deref(), Some(A));
        assert!(
            matches!(bench.set_aside(held).as_slice(), [(2, 1, Some(_))]),
            "the second failed move of the stretch"
        );
        bench.close();
    }
}

// d20 (fix round 3, the second review's S7): A was stopped, and a person's pause stops B's startup
// package: no failure and nothing set aside; A is not started again, since somebody is at the device,
// and one record under A says so, naming the pause of B.
#[test]
fn here_d20_a_move_a_persons_pause_stopped_says_what_it_left_stopped() {
    let bench = Bench::start(&Setup::default());
    bench
        .host
        .before_run_kernel_for_test(B, |run| {
            assert!(run.ask_to_pause(), "the pause stops this run");
        })
        .expect("the pause of B's next run");
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    assert_eq!(bench.commands()[0], [STOP], "A stopped, not started again");
    assert_eq!(bench.not_back(before), [kept(IdleHold::Paused, Some(B))]);
    assert_eq!(bench.claims(A, before), 0, "not tried");
    assert_eq!(
        bench.switch_failures(before),
        [RuntimeErrorCode::ContainedTaskPaused.as_str()]
    );
    assert!(bench.set_aside(before).is_empty(), "no failed move");
    bench.close();
}

// d21 (fix round 3, the second review's S6 and S7): while B, or C, waits for a person nothing moves,
// however long; the wait over, the device is moved. Nor does it move with A or B fenced.
#[test]
fn here_d21_a_member_that_waits_for_a_person_or_is_fenced_keeps_the_device() {
    for waiting in [B, C] {
        let bench = Bench::start(&Setup::default());
        let page = |page_id: &str, source: &str| {
            bench
                .host
                .record_person_required_for_test(waiting, page_id, source)
                .expect("the member's page for a person");
        };
        page("notice", "person_required:test:here_waits");
        let before = head(&bench.host);
        for at in [T0, T0 + HOME_MS, T0 + 4 * HOME_MS] {
            bench.check_far(at);
        }
        bench.assert_untouched(waiting);
        assert_eq!(bench.claims(B, before), 0, "{waiting} waits");
        assert_eq!(bench.front().as_deref(), Some(A), "{waiting} waits");
        page("", "person_required:test:here_released");
        bench.check_far(T0 + 5 * HOME_MS);
        bench.await_end(1);
        assert_eq!(
            bench.commands(),
            [vec![STOP], vec![RESTART], Vec::new()],
            "{waiting} waits no more"
        );
        bench.close();
    }

    for fenced in [A, B] {
        let bench = Bench::start(&Setup::default());
        bench
            .host
            .fence_instance_for_test(fenced)
            .expect("the fence");
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.assert_untouched(fenced);
        bench.unfence(fenced);
        bench.close();
    }
}

// k2 (fix round 1, the review's S1 and S7): A is paused between the check and the key, or once the key's
// look is over and right before its stop, or B is paused there: nothing is stopped, started or sent and
// nothing recorded, and A stays held in front; nothing moves while the pause lasts.
#[test]
fn here_k2_a_pause_up_to_the_stop_keeps_the_member_in_front() {
    for (step, paused) in [(0, A), (1, A), (1, B)] {
        let case = format!("{paused} paused at step {step}");
        let bench = Bench::start(&Setup::default());
        bench
            .host
            .pause_at_move_step_for_test(step, paused)
            .expect("a pause meanwhile");
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(1);
        for at in [T0 + HOME_MS + 1, T0 + 2 * HOME_MS + 1, T0 + 4 * HOME_MS] {
            bench.check_far(at);
        }
        bench.assert_untouched(&case);
        assert_eq!(bench.claims(B, before), 1, "{case}");
        assert!(bench.outcomes(B, before).is_empty(), "{case}");
        assert!(bench.left(before).is_empty(), "{case}");
        assert!(bench.set_aside(before).is_empty(), "{case}");
        assert!(bench.switch_failures(before).is_empty(), "{case}");
        assert_eq!(bench.front().as_deref(), Some(A), "{case}");
        bench.close();
    }
}

// k3 (fix round 1, the review's S6): work came and went on the device between the check and the key: the
// quiet time the move was decided on is over, so it is given up there, nothing stopped, started or
// recorded; the device is moved once it has been quiet for the gap again.
#[test]
fn here_k3_work_between_the_check_and_the_key_gives_the_move_up() {
    let bench = Bench::start(&Setup::default());
    bench
        .host
        .act_at_move_step_for_test(0, C)
        .expect("work meanwhile");
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    let quiet_again = T0 + HOME_MS + 1;
    bench.check_far(quiet_again);
    bench.check_far(quiet_again + HOME_MS - 1);
    bench.assert_untouched("work meanwhile");
    assert_eq!(bench.claims(B, before), 1);
    assert!(bench.outcomes(B, before).is_empty());
    assert!(bench.left(before).is_empty());
    assert!(bench.set_aside(before).is_empty());
    assert_eq!(bench.front().as_deref(), Some(A));

    bench.check_far(quiet_again + HOME_MS);
    bench.await_end(2);
    assert_eq!(bench.commands(), [vec![STOP], vec![RESTART], Vec::new()]);
    bench.close();
}

// a1 (fix round 1, the review's S7): a handset whose touch is ACIPB is taken as awake and unlocked: with
// a dark screen and a keyguard in the fake, the move reads neither its power nor its keyguard, still
// reads what is in front, and sends no wake key and no unlock.
#[test]
fn here_a1_a_handset_unlocked_by_convention_is_moved_with_no_read_of_its_screen() {
    let start = || {
        let bench = Bench::start(&Setup {
            acipb: true,
            ..Setup::default()
        });
        bench.handset.script(|state| {
            state.screen = "Asleep";
            state.keyguard_showing = true;
            state.keyguard_secure = true;
        });
        bench
    };
    let screen = [DeviceStateRead::Power, DeviceStateRead::Keyguard];
    let bench = start();
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    assert_eq!(bench.commands(), [vec![STOP], vec![RESTART], Vec::new()]);
    assert_eq!(bench.outcomes(B, before), [here_record()]);
    assert_eq!(bench.front().as_deref(), Some(B));
    assert_eq!(reads_of(&bench.handset, &screen), 0);
    assert!(bench.handset.actions().is_empty(), "no wake, no unlock");
    bench.close();

    let bench = start();
    bench.shows(Some(OUTSIDE));
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    bench.assert_untouched("somebody uses it");
    assert_eq!(
        bench.left(before),
        [(IdleHold::OutsideInFront.as_str().to_owned(), None)]
    );
    bench.close();
}

// k1: A's application was stopped between the check and the key, so the front is not what the move was
// decided on: the move is given up there: nothing is stopped, started or recorded, and no later check
// moves from a front that no move of its own left down.
#[test]
fn here_k1_a_front_that_changed_on_the_key_gives_the_move_up() {
    let bench = Bench::start(&Setup::default());
    bench
        .host
        .front_down_on_idle_rest_key_for_test(A)
        .expect("the stop meanwhile");
    let before = head(&bench.host);
    bench.check_far(T0);
    bench.check_far(T0 + HOME_MS);
    bench.await_end(1);
    bench.shows(Some(LAUNCHER));
    for at in [T0 + 2 * HOME_MS, T0 + 4 * HOME_MS] {
        bench.check_far(at);
    }
    bench.assert_untouched("a front that changed");
    assert_eq!(bench.claims(B, before), 1);
    assert!(bench.outcomes(B, before).is_empty());
    assert!(bench.left(before).is_empty());
    assert!(bench.set_aside(before).is_empty());
    bench.close();
}

// i1: an iOS handset names no application but the one it is asked of. A answers in front: the device
// is moved. A does not, whatever is there: nothing is stopped or started, `front_unknown`.
#[test]
fn here_i1_an_ios_handset_is_moved_only_from_a_member_that_answers_in_front() {
    for (front, moved) in [(Some(APP_A), true), (Some(OUTSIDE), false), (None, false)] {
        let case = format!("{front:?} in front");
        let bench = Bench::start(&Setup {
            ios: true,
            ..Setup::default()
        });
        bench.shows(front);
        let before = head(&bench.host);
        bench.check_far(T0);
        bench.check_far(T0 + HOME_MS);
        bench.await_end(1);
        if moved {
            assert_eq!(
                bench.commands(),
                [vec![STOP], vec![RESTART], Vec::new()],
                "{case}"
            );
            assert_eq!(bench.outcomes(B, before), [here_record()], "{case}");
        } else {
            bench.assert_untouched(&case);
            assert_eq!(
                bench.left(before),
                [(IdleHold::FrontUnknown.as_str().to_owned(), None)],
                "{case}"
            );
        }
        bench.close();
    }
}

// r2 (Workflow #526 standby read), through the host: every member's row of a status names B, the member
// the device is told to rest on, and the earliest next work of the three by the plans the check read.
// While the device is moved to B its row says so; B not started, every row says the move held back until
// the time its record names, and not after it. On a device told nothing no row names a member.
#[test]
fn here_r2_a_status_names_the_member_a_device_rests_on_and_its_move_held_back() {
    let bench = Bench::start(&Setup::default());
    screens(bench.state(B), vec![NO_PAGE]);
    let gaps = [DAY_MS, 3 * CLOSE_MS, 2 * CLOSE_MS];
    let device = |set_aside: Option<StandbyMoveSetAside>| {
        Some(StandbyDevice {
            rests_on: B.to_owned(),
            set_aside,
        })
    };
    let all_say = |told: &Option<StandbyDevice>| {
        let rows = standby::standby_read(&bench.host);
        assert_eq!(rows.len(), MEMBERS.len());
        for (alias, row) in &rows {
            assert_eq!(&row.device, told, "{alias}");
        }
        rows
    };
    let before = head(&bench.host);
    bench.check(T0, gaps);
    for (alias, row) in all_say(&device(None)) {
        assert_eq!(row.rest, StandbyRest::NotResting, "{alias}");
        assert_eq!(
            row.plan,
            Some(StandbyPlan {
                evaluated_at_unix_ms: T0,
                next_work_unix_ms: Some(T0 + 2 * CLOSE_MS),
            }),
            "{alias}: C's work is the device's next"
        );
    }

    let (on_key, reached) = mpsc::channel();
    let (read, go_on) = mpsc::channel::<()>();
    bench
        .host
        .run_on_idle_rest_key_for_test(Box::new(move || {
            on_key.send(()).expect("the test waits for the move");
            go_on.recv_timeout(GATE_WAIT).expect("the status was read");
        }))
        .expect("the hook on the move's key");
    bench.check(T0 + HOME_MS, gaps);
    reached.recv_timeout(GATE_WAIT).expect("the move's key");
    let rows = all_say(&device(None));
    assert_eq!(rows[B].rest, StandbyRest::Moving);
    for alias in [A, C] {
        assert_eq!(rows[alias].rest, StandbyRest::NotResting, "{alias}");
    }
    read.send(()).expect("the move waits for the test");
    bench.await_end(2);
    let until = bench.set_aside_once(before);
    let rows = all_say(&device(Some(StandbyMoveSetAside {
        failures: 1,
        until_unix_ms: Some(until),
    })));
    assert_eq!(rows[B].rest, StandbyRest::NotResting);
    bench.clock.set_unix_ms(until + 1);
    all_say(&device(None));
    bench.close();

    let bench = Bench::start(&Setup {
        here: false,
        ..Setup::default()
    });
    bench.check(T0, gaps);
    for (alias, row) in standby::standby_read(&bench.host) {
        assert_eq!(row.device, None, "{alias}");
        assert!(row.plan.is_some(), "{alias}");
    }
    bench.close();
}

// n1: without the key A rests once where it is and nothing else happens however long the device is
// idle: no claim of another member, no read of what is in front for one, no record. With it, and every
// member under `none`, the plans of all three are read as a rest's.
#[test]
fn here_n1_a_device_told_nothing_rests_as_before() {
    let bench = Bench::start(&Setup {
        actions: ["return_home"; 3],
        here: false,
        ..Setup::default()
    });
    // A move reads what is in front through the member it is for.
    let reads = || [B, C].map(|alias| bench.state(alias).foreground_reads.load(Ordering::Acquire));
    let read_before = reads();
    let before = head(&bench.host);
    for at in [T0, T0 + HOME_MS, T0 + 3 * HOME_MS, T0 + 5 * HOME_MS] {
        bench.check_far(at);
        bench.await_end(1);
    }
    assert_eq!(bench.outcomes(A, before), [rest_record()]);
    assert!(admitted(&bench.host, before, RETURN_HOME));
    for alias in [B, C] {
        assert_eq!(bench.claims(alias, before), 0, "{alias}");
        assert!(bench.outcomes(alias, before).is_empty(), "{alias}");
    }
    assert_eq!(bench.claims(A, before), 1);
    assert!(plans::told(&bench.host, before).is_empty());
    assert_eq!(bench.commands(), NO_COMMAND);
    assert_eq!(reads(), read_before, "nobody asks what is in front");
    assert_eq!(bench.front().as_deref(), Some(A));
    bench.close();

    for here in [false, true] {
        let bench = Bench::start(&Setup {
            actions: ["none"; 3],
            here,
            ..Setup::default()
        });
        let resters = bench
            .host
            .idle_policy_inputs_for_test()
            .expect("what the idle side hands a cycle")
            .resters;
        assert_eq!(resters.len(), if here { 3 } else { 0 }, "{resters:?}");
        bench.close();
    }
}
