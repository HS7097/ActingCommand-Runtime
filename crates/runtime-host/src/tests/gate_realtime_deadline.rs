// SPDX-License-Identifier: AGPL-3.0-only

//! A realtime takeover's deadline (since 0.12.197; the owner's direction of 12-27 that a takeover whose
//! deadline comes with nobody at it is treated as one handed over; the coordinator's rulings of 12-28 on
//! it; contracts/scheduling-pause.md, "A takeover's deadline in a battle"), on the harness of
//! `gate_realtime_s2` with the screens and readings of `gate_realtime_hand_over`: A held by a tool's hold
//! ten minutes long and declared realtime, the manual Runtime clock moved to its deadline, the lease
//! sweep's own ticks waited for by what they leave.
//!
//! - a: a paused battle is resumed and seen running: A's hold is replaced by `takeover.running_out`, its
//!   row rewritten, one `realtime_hand_over_at_deadline`; then the battle is watched as after a hand-over.
//! - b: a running battle is not pressed, and neither is one that runs at the second look.
//! - c: outside the battle one look leaves the hold past its deadline, nothing dispatched and nothing
//!   looked at before the next is due; the second ends it with `scheduling_pause_expired`, as before.
//! - d: a resume not pressed or not confirmed, no frame (passing or fatal) and a package that is not the
//!   row's any more each replace the hold, with `realtime_hand_over_unresumed` below the record and in the
//!   daemon's log.
//! - e: no reader finds an application of the device without a pause while the holds are replaced, and
//!   both applications' are, each with its record.
//! - f: the other application's hold is not lifted before the battle was seen over by both looks.
//! - g: an agent takes an application over again under `takeover.running_out`: the pause gives way, the
//!   looks end, the other application stays paused until it is taken too, and the row is the new
//!   takeover's; a tool's pause without a deadline and one over the new takeover's hold are refused.
//! - h: a person resumes the battle's application, or pauses it: the pause kept beside it ends too, with
//!   one `realtime_battle_let_go`; a person's pause of that other application stands.
//! - i: the deadline comes while a hand-over has judged and not replaced yet: the claim replaces the holds,
//!   and the request answers that pause.
//! - j: the hand-over holds the gate when the claim has looked: the request replaces the holds, and the
//!   claim does nothing.
//! - k: a normal takeover ends at its deadline as before, whatever its screen shows; so does one declared
//!   normal again.
//! - l: a restart between the two looks brings both holds back past their deadline, and two looks end
//!   them.
//! - m: a deadline that comes while no Runtime runs: the start brings the hold back and the battle is
//!   resumed; one that came so long ago that the pause in its place would be over is not restored.
//! - n: under the global pause the deadline does the same, and that pause stands.
//! - o: a device in use at the second look keeps it away; it comes once the device is free.
//! - p: so does a blackout of A alone, C's hold waiting with A's, but only while the pause that would have
//!   taken the hold's place would last: past that C's hold ends at once and A's after the blackout, neither
//!   looked at.
//! - q: a hand-over while the look holds the device is `lease_busy`, the hold still the takeover's; one
//!   after it finds the pause the look put in its place, or judges a battle that is over as ever.
//! - r: of two applications declared realtime under one takeover, two looks outside the battle of the one
//!   declared last end both holds: nothing looks for the other's battle.
//! - s: a new takeover that cannot hold the device gives the battle its pause back in the same step, the
//!   pause as it was and its row too; the looks go on and press nothing.
//!
//! Every game, server, package, page and target is made up.

use super::gate_realtime_hand_over::{
    Done, LOOK_MS, OUT, OUTSIDE, PAUSED, RUN_OUT_MS, RUNNING, RUNS_ONCE_RESUMED, UNKNOWN,
    await_lifted, captures, end_lease, global_pause, look, moments, pause_globally, pause_of,
    person_lease, send_on, tick, watched,
};
use super::gate_realtime_press::fail_capture;
use super::gate_realtime_s2::{
    A, C, DUEL_PACK, HOLD, MINUTE_MS, Realtime, SERVER, Setup, answered, assert_refused,
    declaration, declare, entry, icon, value,
};
use super::gate_realtime_s3::{
    RESUME_TAP, act, assert_let_go, declared, field, inputs, judgement, one_set, pause_box, show,
};
use super::instance_workers::wait_until;
use super::*;
use crate::codes::{HostCode, RealtimeCode};
use crate::host::HandOverMoment;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    FactScalar, InstancePauseState, RealtimeAction, RealtimeMode, RealtimeVerdict,
    SchedulingPauseMode, SchedulingPauseReason, SchedulingPauseScope,
};
use actingcommand_scheduler::{ClaimGate, DEFAULT_MAXIMUM_QUEUE_TIMEOUT_MS};
use serde_json::json;

/// Test plan v2.2 §2.1 guard 3: the one bound of a cross-thread wait in this file.
const GATE_WAIT: Duration = Duration::from_secs(60);

/// The deadline of the pause of `alias`.
#[track_caller]
fn deadline_of(held: &Realtime, alias: &str) -> u64 {
    pause_of(held, alias)
        .and_then(|pause| pause.expires_at_unix_ms)
        .expect("a pause with a deadline")
}

/// A's takeover declared realtime, its set pressing once a judgement, and its deadline.
fn taken_over() -> (Realtime, u64) {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    let due = deadline_of(&held, A);
    (held, due)
}

/// A and C on one device under one takeover, A's declared realtime, and its deadline.
fn both_taken_over() -> (Realtime, u64) {
    both_taken_over_in(Setup {
        one_device: true,
        ..Setup::default()
    })
}

/// [`both_taken_over`] on the harness of `setup`.
fn both_taken_over_in(setup: Setup) -> (Realtime, u64) {
    let held = Realtime::start_with(setup);
    held.declare_file(&one_set(field(pause_box(), 1, 0)));
    let due = held.now() + 10 * MINUTE_MS;
    held.hold(A, due);
    held.hold(C, due);
    answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    (held, due)
}

/// The clock moved on to `at_unix_ms`.
fn move_to(held: &Realtime, at_unix_ms: u64) {
    held.clock.advance(at_unix_ms.saturating_sub(held.now()));
}

/// No claim holds A's device or waits for it: the run of the last one ended.
fn await_idle(held: &Realtime) {
    wait_until("the claim's run ends", || {
        let (holder, waiting) = held
            .host
            .instance_claims_for_test(A)
            .expect("the device's claims");
        holder.is_none() && waiting.is_empty()
    });
}

/// The clock moved on to the deadline `due` of A's hold, the pause in its place waited for, and its
/// deadline.
fn run_out_from(held: &Realtime, due: u64) -> u64 {
    move_to(held, due);
    wait_until("A's hold is replaced", || {
        pause_of(held, A).is_some_and(|pause| pause.pause_reason.as_str() == OUT)
    });
    await_idle(held);
    deadline_of(held, A)
}

/// A look at A's battle after its `before`-th capture waited for, on the claim of a lift.
fn await_look(held: &Realtime, before: usize) {
    wait_until("the look at the deadline", || captures(held) > before);
    await_idle(held);
}

/// The first look at A's battle at the deadline `due` of its hold, on a screen outside it.
fn look_once_outside(held: &Realtime, due: u64) {
    show(held, OUTSIDE);
    let before = captures(held);
    move_to(held, due);
    await_look(held, before);
}

/// Three ticks of the lifts and of the looks, beside the lease sweep's own.
fn ticks(held: &Realtime) {
    for _ in 0..3 {
        held.host
            .pause_expiry_tick_for_test()
            .expect("one tick of the lifts");
        tick(held);
    }
}

/// The records of `code` the pauses' ends wrote, `count` of them, each of the pause of `reason` that was
/// due at `due`.
#[track_caller]
fn recorded(held: &Realtime, code: &str, (reason, due): (&str, u64), count: usize) -> Vec<Outcome> {
    // The table changes before the record is written, both under the persist gate, which this reader
    // does not take.
    wait_until("the records of the pauses' ends", || {
        moments(held, code).len() >= count
    });
    let written = moments(held, code);
    assert_eq!(written.len(), count, "{code}: {written:?}");
    for moment in &written {
        assert_eq!(moment.value("pause_reason"), Some(&json!(reason)));
        assert_eq!(moment.value("due_at_unix_ms"), Some(&json!(due)));
    }
    written
}

/// The one record that A's hold, due at `due`, was replaced at its deadline, its resume pressed
/// `presses` times.
#[track_caller]
fn replaced_at_deadline(held: &Realtime, due: u64, presses: u64) -> Outcome {
    let code = RealtimeCode::HandOverAtDeadline.as_str();
    let [moment] = <[Outcome; 1]>::try_from(recorded(held, code, (HOLD, due), 1))
        .expect("one record of A's hold");
    assert_eq!(moment.value("presses"), Some(&json!(presses)));
    assert!(
        moments(held, HostCode::SchedulingPauseExpired.as_str()).is_empty(),
        "nothing was lifted"
    );
    moment
}

/// A tool's pause of `alias` for `reason`, until `expires_at_unix_ms` where it has a deadline.
fn tools_pause(
    held: &Realtime,
    alias: &str,
    reason: &str,
    expires_at_unix_ms: Option<u64>,
) -> RuntimeReceipt {
    held.send(RuntimeOperation::PauseScheduling {
        scope: SchedulingPauseScope::Instance {
            instance_alias: alias.to_owned(),
        },
        pause_reason: SchedulingPauseReason::new(reason).expect("a pause reason"),
        drain_timeout_ms: 1_000,
        pause_mode: SchedulingPauseMode::QuietOrLift,
        expires_at_unix_ms,
    })
}

/// The routine gate of `alias`: whether anything is dispatched to it.
fn gate(held: &Realtime, alias: &str) -> ClaimGate {
    held.host
        .routine_gate_for_test(alias)
        .expect("the routine gate")
}

#[test]
fn deadline_a_a_paused_battle_is_resumed_and_its_hold_replaced() {
    let (held, due) = taken_over();
    show(&held, RUNS_ONCE_RESUMED);
    let out = run_out_from(&held, due);
    assert!((due + RUN_OUT_MS..=held.now() + RUN_OUT_MS).contains(&out));
    assert_eq!(inputs(&held), [RESUME_TAP]);
    assert_eq!(gate(&held, A), ClaimGate::RoutineHeld);
    let moment = replaced_at_deadline(&held, due, 1);
    assert!(moment.causes().is_empty(), "nothing fell short: {moment:?}");
    assert!(
        held.log
            .warned(RealtimeCode::HandOverUnresumed.as_str())
            .is_empty()
    );
    let rows = held.rows().expect("host.realtime_holds");
    let [row] = rows.as_slice() else {
        panic!("one row: {rows:?}");
    };
    assert_eq!(
        row.get("hold_reason"),
        Some(&FactScalar::String(OUT.to_owned()))
    );
    assert_eq!(
        row.get("hold_due_unix_ms"),
        Some(&FactScalar::TimestampMs(out))
    );
    // Seen running: no round is left. The battle is watched as after a hand-over.
    assert_eq!(watched(&held), Some((0, 0)));
    assert_eq!(look(&held, OUTSIDE), Some((0, 1)));
    look(&held, OUTSIDE);
    await_lifted(&held, A);
    recorded(&held, RealtimeCode::BattleLeft.as_str(), (OUT, out), 1);
    held.close();
}

#[test]
fn deadline_b_a_running_battle_is_not_pressed_at_the_first_look_or_the_second() {
    let (held, due) = taken_over();
    show(&held, RUNNING);
    run_out_from(&held, due);
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_eq!(watched(&held), Some((0, 0)));
    let moment = replaced_at_deadline(&held, due, 0);
    assert!(moment.causes().is_empty(), "nothing fell short: {moment:?}");
    held.close();
    // Outside the battle at the first look, in it at the second.
    let (held, due) = taken_over();
    show(&held, OUTSIDE);
    let before = captures(&held);
    move_to(&held, due);
    await_look(&held, before);
    assert_eq!(deadline_of(&held, A), due, "the hold stands");
    show(&held, RUNNING);
    run_out_from(&held, held.now() + LOOK_MS);
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    replaced_at_deadline(&held, due, 0);
    held.close();
}

#[test]
fn deadline_c_one_look_outside_the_battle_leaves_the_hold_and_the_second_ends_it_as_before() {
    let (held, due) = taken_over();
    show(&held, OUTSIDE);
    let hold = pause_of(&held, A);
    let before = captures(&held);
    move_to(&held, due);
    await_look(&held, before);
    ticks(&held);
    assert_eq!(
        pause_of(&held, A),
        hold,
        "past its deadline the hold stands"
    );
    assert_eq!(gate(&held, A), ClaimGate::RoutineHeld);
    assert_eq!(
        captures(&held),
        before + 1,
        "one look until the next is due"
    );
    assert_let_go(&held);
    held.clock.advance(LOOK_MS);
    await_lifted(&held, A);
    let expired = HostCode::SchedulingPauseExpired.as_str();
    let ended = recorded(&held, expired, (HOLD, due), 1);
    assert_eq!(ended[0].value("pause_stage"), Some(&json!("released")));
    assert!(
        moments(&held, RealtimeCode::HandOverAtDeadline.as_str()).is_empty(),
        "nothing took its place"
    );
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    held.close();
}

/// Checks that A's hold, due at `due`, was replaced with nothing seen running, that the record and the
/// daemon's log say so, and answers why.
#[track_caller]
fn unresumed(held: &Realtime, due: u64, out: u64, presses: u64) -> Outcome {
    let code = RealtimeCode::HandOverUnresumed.as_str();
    let moment = replaced_at_deadline(held, due, presses);
    let [warning] = moment.causes() else {
        panic!("one warning: {moment:?}");
    };
    let warning = warning.outcome();
    assert_eq!(warning.code().as_str(), code);
    assert_eq!(warning.value("alias"), Some(&json!(A)));
    assert_eq!(warning.value("due_at_unix_ms"), Some(&json!(out)));
    assert_eq!(held.log.warned(code).len(), 1, "the daemon's log");
    let [why] = warning.causes() else {
        panic!("why the battle was not seen running: {warning:?}");
    };
    why.outcome().clone()
}

#[test]
fn deadline_d_whatever_keeps_the_battle_from_being_seen_running_replaces_the_hold_and_says_why() {
    // The screen, whether its first capture fails (and fatally), what was pressed, the rounds left and
    // the code of why, where it is the judgement's.
    let cases = [
        (UNKNOWN, None, 0, 3, Some(RealtimeCode::NotPressed)),
        (PAUSED, None, 1, 2, Some(RealtimeCode::Unconfirmed)),
        (PAUSED, Some(false), 0, 3, None),
        (PAUSED, Some(true), 0, 3, None),
    ];
    for (screen, capture_fails, presses, rounds_left, shortfall) in cases {
        let (held, due) = taken_over();
        show(&held, screen);
        if let Some(fatal) = capture_fails {
            fail_capture(&held, 1, fatal);
        }
        let out = run_out_from(&held, due);
        let why = unresumed(&held, due, out, presses);
        match shortfall {
            Some(shortfall) => assert_eq!(why.code().as_str(), shortfall.as_str()),
            None => assert!(
                !why.code().as_str().starts_with("realtime_"),
                "the capture's own failure: {why:?}"
            ),
        }
        assert_eq!(inputs(&held).len(), usize::from(presses > 0));
        assert_eq!(watched(&held), Some((rounds_left, 0)));
        held.close();
    }
    // After a restart the package is read again, and the root names another one.
    let (held, due) = taken_over();
    let held = held.restart();
    held.declare_file(&declaration(vec![entry(
        SERVER,
        DUEL_PACK,
        field(pause_box(), 1, 0),
    )]));
    let before = captures(&held);
    let out = run_out_from(&held, due);
    let why = unresumed(&held, due, out, 0);
    assert_eq!(
        why.code().as_str(),
        RealtimeCode::DeclarationInvalid.as_str()
    );
    assert_eq!(captures(&held), before, "no frame is captured");
    held.close();
}

/// `during` run while another thread reads the pauses of A and C: no read finds either without one, or
/// open to the scheduler.
fn paused_throughout<T>(held: &Realtime, during: impl FnOnce() -> T) -> T {
    let (done, reading) = (AtomicBool::new(false), Barrier::new(2));
    thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            reading.wait();
            loop {
                let ended = done.load(Ordering::Acquire);
                let (_, pauses) = held
                    .host
                    .scheduling_pauses_for_test()
                    .expect("the held pauses");
                for alias in [A, C] {
                    assert!(
                        pauses.contains_key(alias),
                        "{alias} is paused at every read"
                    );
                    assert_eq!(
                        gate(held, alias),
                        ClaimGate::RoutineHeld,
                        "nothing is dispatched to {alias}"
                    );
                }
                if ended {
                    break;
                }
            }
        });
        let ending = Done(&done);
        reading.wait();
        let answer = during();
        drop(ending);
        watcher.join().expect("every read found both pauses");
        answer
    })
}

#[test]
fn deadline_e_no_reader_finds_an_application_without_a_pause_while_both_holds_are_replaced() {
    let (held, due) = both_taken_over();
    show(&held, RUNNING);
    let out = paused_throughout(&held, || run_out_from(&held, due));
    let beside = pause_of(&held, C).expect("C is paused");
    assert_eq!(beside.pause_reason.as_str(), OUT);
    assert_eq!(
        beside.expires_at_unix_ms,
        Some(out),
        "one deadline for both"
    );
    let code = RealtimeCode::HandOverAtDeadline.as_str();
    let written = recorded(&held, code, (HOLD, due), 2);
    let of_the_battle = written
        .iter()
        .filter(|moment| moment.value("presses").is_some())
        .count();
    assert_eq!(of_the_battle, 1, "C had no battle: {written:?}");
    held.close();
}

#[test]
fn deadline_f_no_other_hold_of_the_device_ends_before_the_battle_was_seen_over() {
    let (held, due) = both_taken_over();
    show(&held, OUTSIDE);
    let holds = (pause_of(&held, A), pause_of(&held, C));
    let before = captures(&held);
    move_to(&held, due);
    await_look(&held, before);
    // A's battle may still be on: C waits with it, however often the sweep comes by.
    ticks(&held);
    assert_let_go(&held);
    assert_eq!((pause_of(&held, A), pause_of(&held, C)), holds);
    assert_eq!(gate(&held, C), ClaimGate::RoutineHeld);
    held.clock.advance(LOOK_MS);
    await_lifted(&held, A);
    await_lifted(&held, C);
    let expired = HostCode::SchedulingPauseExpired.as_str();
    recorded(&held, expired, (HOLD, due), 2);
    held.close();
}

#[test]
fn deadline_g_an_agent_takes_the_application_over_again_and_the_looks_end() {
    let (held, due) = both_taken_over();
    show(&held, RUNNING);
    let out = run_out_from(&held, due);
    // Only a takeover, a tool's hold with a deadline, takes its place.
    let refused = tools_pause(&held, A, "neutral.tool", None);
    let held_until = SharedCode::SchedulingPauseHeldUntilDeadline.as_str();
    assert_refused(&refused, held_until);
    assert_eq!(deadline_of(&held, A), out);
    let next = held.now() + 10 * MINUTE_MS;
    held.hold(A, next);
    let pause = pause_of(&held, A).expect("the new takeover's hold");
    assert_eq!(pause.pause_reason.as_str(), HOLD);
    assert_eq!(pause.expires_at_unix_ms, Some(next));
    let displaced = HostCode::SchedulingPauseDisplaced.as_str();
    recorded(&held, displaced, (OUT, out), 1);
    // Nothing looks at the battle any more, and C waits for the agent to take it too.
    wait_until("the watch is forgotten", || watched(&held).is_none());
    let before = captures(&held);
    held.clock.advance(LOOK_MS);
    ticks(&held);
    assert_eq!(captures(&held), before, "no look");
    assert_eq!(deadline_of(&held, C), out, "C stays paused beside it");
    held.hold(C, next);
    recorded(&held, displaced, (OUT, out), 2);
    // Declared realtime again, the row is the new takeover's.
    show(&held, PAUSED);
    answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    let rows = held.rows().expect("host.realtime_holds");
    let [row] = rows.as_slice() else {
        panic!("one row: {rows:?}");
    };
    assert_eq!(
        row.get("hold_due_unix_ms"),
        Some(&FactScalar::TimestampMs(next))
    );
    // Every other pause with a deadline keeps out a takeover as before.
    let refused = tools_pause(&held, A, "neutral.second", Some(next + MINUTE_MS));
    assert_refused(&refused, held_until);
    assert_eq!(deadline_of(&held, A), next);
    held.close();
}

#[test]
fn deadline_h_the_pause_kept_beside_a_battle_a_person_let_go_ends_with_it() {
    let let_go = RealtimeCode::BattleLetGo.as_str();
    // The battle's application resumed, or paused, by a person.
    for paused in [false, true] {
        let (held, due) = both_taken_over();
        show(&held, RUNNING);
        let out = run_out_from(&held, due);
        if paused {
            held.person_pause(A);
        } else {
            held.resume(A);
        }
        await_lifted(&held, C);
        assert!(held.now() < out, "before its deadline");
        let ended = recorded(&held, let_go, (OUT, out), 1);
        assert_eq!(ended[0].value("pause_stage"), Some(&json!("released")));
        ticks(&held);
        let of_a = pause_of(&held, A).map(|pause| pause.expires_at_unix_ms);
        assert_eq!(of_a, paused.then_some(None), "a person's pause stands");
        held.close();
    }
    // The other application paused by a person: that pause is nobody else's to end.
    let (held, due) = both_taken_over();
    show(&held, RUNNING);
    run_out_from(&held, due);
    held.person_pause(C);
    held.resume(A);
    ticks(&held);
    let beside = pause_of(&held, C).expect("the person's pause of C");
    assert_ne!(beside.pause_reason.as_str(), OUT);
    assert!(moments(&held, let_go).is_empty(), "nothing followed");
    held.close();
}

/// What a test runs at a moment of a hand-over.
type Hook = Box<dyn FnOnce() + Send>;

/// A hook that says on the first channel that it was reached and holds its thread until the test lets it
/// go on the second, at most [`GATE_WAIT`].
fn hold_there() -> (Hook, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (reached_tx, reached_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let hook: Hook = Box::new(move || {
        let _ = reached_tx.send(());
        let _ = go_rx.recv_timeout(GATE_WAIT);
    });
    (hook, reached_rx, go_tx)
}

/// A's takeover handed over, `meanwhile` run while its request is held at `moment`: the receipt and what
/// `meanwhile` answered.
fn hand_over_held_at<T>(
    held: &Realtime,
    moment: HandOverMoment,
    meanwhile: impl FnOnce() -> T,
) -> (RuntimeReceipt, T) {
    let (hook, reached, go) = hold_there();
    held.host
        .run_in_hand_over_for_test(moment, hook)
        .expect("the hand-over's hook");
    thread::scope(|scope| {
        let handing = scope.spawn(|| act(held, RealtimeAction::HandOver));
        reached
            .recv_timeout(GATE_WAIT)
            .expect("the hand-over judged its battle");
        let answered = meanwhile();
        go.send(()).expect("the hand-over goes on");
        (handing.join().expect("the hand-over's thread"), answered)
    })
}

#[test]
fn deadline_i_a_hand_over_the_deadline_came_before_answers_the_pause_it_finds() {
    let (held, due) = taken_over();
    show(&held, RUNS_ONCE_RESUMED);
    let (receipt, out) = hand_over_held_at(&held, HandOverMoment::LeaseLetGo, || {
        run_out_from(&held, due)
    });
    assert!(receipt.outcome().causes().is_empty(), "{receipt:?}");
    let run_out = answered(&receipt).run_out.expect("it was handed over");
    assert_eq!(run_out.pause_reason.as_str(), OUT);
    assert_eq!(run_out.expires_at_unix_ms, out);
    assert_eq!(run_out.instance_aliases, [A]);
    assert!(run_out.watched);
    assert_eq!(deadline_of(&held, A), out, "replaced once");
    assert_eq!(inputs(&held), [RESUME_TAP], "the request's own press");
    replaced_at_deadline(&held, due, 0);
    held.close();
}

#[test]
fn deadline_j_a_deadline_the_hand_over_came_before_does_nothing() {
    let (held, due) = taken_over();
    show(&held, RUNS_ONCE_RESUMED);
    let (receipt, ()) = hand_over_held_at(&held, HandOverMoment::GateTaken, || {
        let before = captures(&held);
        move_to(&held, due);
        wait_until("the look at the deadline", || captures(&held) > before);
    });
    assert!(receipt.outcome().causes().is_empty(), "{receipt:?}");
    let run_out = answered(&receipt).run_out.expect("handed over");
    await_idle(&held);
    ticks(&held);
    let pause = pause_of(&held, A).expect("A is paused");
    assert_eq!(pause.pause_reason.as_str(), OUT);
    assert_eq!(pause.expires_at_unix_ms, Some(run_out.expires_at_unix_ms));
    assert_eq!(inputs(&held), [RESUME_TAP], "the request's own press");
    for code in [
        RealtimeCode::HandOverAtDeadline.as_str(),
        HostCode::SchedulingPauseExpired.as_str(),
    ] {
        assert!(moments(&held, code).is_empty(), "nothing by the deadline");
    }
    held.close();
}

#[test]
fn deadline_k_a_normal_takeover_ends_at_its_deadline_as_before() {
    for declared_before in [false, true] {
        let held = if declared_before {
            let (held, _) = taken_over();
            answered(&act(&held, declare(RealtimeMode::Normal)));
            held
        } else {
            let held = Realtime::start();
            held.hold(A, held.now() + 10 * MINUTE_MS);
            held
        };
        let due = deadline_of(&held, A);
        show(&held, PAUSED);
        move_to(&held, due);
        await_lifted(&held, A);
        let expired = HostCode::SchedulingPauseExpired.as_str();
        recorded(&held, expired, (HOLD, due), 1);
        assert!(moments(&held, RealtimeCode::HandOverAtDeadline.as_str()).is_empty());
        assert!(inputs(&held).is_empty(), "nothing is pressed");
        held.close();
    }
}

#[test]
fn deadline_l_a_restart_between_the_looks_brings_the_holds_back_and_two_more_looks_end_them() {
    let (held, due) = both_taken_over();
    show(&held, OUTSIDE);
    let before = captures(&held);
    move_to(&held, due);
    await_look(&held, before);
    let before = captures(&held);
    let held = held.restart();
    for alias in [A, C] {
        let pause = pause_of(&held, alias).expect("the hold comes back");
        assert_eq!(pause.pause_reason.as_str(), HOLD);
        assert_eq!(pause.expires_at_unix_ms, Some(due));
    }
    // The look before the restart counts no more: one leaves both holds, the second ends them.
    await_look(&held, before);
    ticks(&held);
    assert_let_go(&held);
    assert_eq!(deadline_of(&held, A), due);
    assert_eq!(deadline_of(&held, C), due);
    held.clock.advance(LOOK_MS);
    await_lifted(&held, A);
    await_lifted(&held, C);
    let expired = HostCode::SchedulingPauseExpired.as_str();
    recorded(&held, expired, (HOLD, due), 2);
    held.close();
}

#[test]
fn deadline_m_a_deadline_that_came_while_no_runtime_ran_is_met_at_the_start() {
    let (held, due) = taken_over();
    show(&held, RUNS_ONCE_RESUMED);
    let down = due.saturating_sub(held.now());
    let held = held.restart_after(down);
    run_out_from(&held, due);
    assert_eq!(inputs(&held), [RESUME_TAP]);
    replaced_at_deadline(&held, due, 1);
    held.close();
    // The pause in its place would be over too: the hold is not restored, as before.
    let (held, due) = taken_over();
    show(&held, PAUSED);
    let down = due.saturating_sub(held.now()) + RUN_OUT_MS;
    let held = held.restart_after(down);
    assert_eq!(pause_of(&held, A), None);
    let lines = held.host.scheduling_pause_restore();
    assert!(
        lines
            .iter()
            .any(|line| line.is(HostCode::SchedulingPauseExpired)
                && line.value("alias") == Some(&json!(A))),
        "{lines:?}"
    );
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    held.close();
}

#[test]
fn deadline_n_under_the_global_pause_the_battle_is_handed_over_all_the_same() {
    let (held, due) = taken_over();
    let global = pause_globally(&held);
    show(&held, RUNS_ONCE_RESUMED);
    run_out_from(&held, due);
    assert_eq!(inputs(&held), [RESUME_TAP]);
    replaced_at_deadline(&held, due, 1);
    assert_eq!(global_pause(&held), global, "the global pause stands");
    held.close();
}

#[test]
fn deadline_o_a_device_in_use_keeps_the_second_look_away_until_it_is_free() {
    let (held, due) = taken_over();
    look_once_outside(&held, due);
    let connection = ConnectionId::new(7_000).expect("a test connection");
    let token = person_lease(&held, connection);
    show(&held, RUNNING);
    let before = captures(&held);
    held.clock.advance(LOOK_MS);
    ticks(&held);
    assert_eq!(deadline_of(&held, A), due, "the hold stands");
    assert_eq!(captures(&held), before, "no look while a person uses A");
    // It comes with no more time, and finds the battle running.
    end_lease(&held, connection, token);
    run_out_from(&held, due);
    replaced_at_deadline(&held, due, 0);
    held.close();
}

#[test]
fn deadline_p_a_blackout_keeps_the_second_look_away_and_no_hold_waits_past_the_battles_own_time() {
    // How long A's blackout lasts after the deadline: less than the battle's own time, and more.
    for quiet_ms in [5 * MINUTE_MS, RUN_OUT_MS + 5 * MINUTE_MS] {
        let (held, due) = both_taken_over_in(Setup {
            one_device: true,
            settings: true,
            ..Setup::default()
        });
        look_once_outside(&held, due);
        let (quiet_until, waited_until) = (due + quiet_ms, due + RUN_OUT_MS);
        held.set_blackout(A, quiet_until);
        show(&held, RUNNING);
        let (holds, before) = ((pause_of(&held, A), pause_of(&held, C)), captures(&held));
        move_to(&held, quiet_until.min(waited_until) - 1);
        ticks(&held);
        assert_eq!(
            (pause_of(&held, A), pause_of(&held, C)),
            holds,
            "C waits with A"
        );
        assert_eq!(captures(&held), before, "no look in the blackout");
        let replaced = RealtimeCode::HandOverAtDeadline.as_str();
        if quiet_until < waited_until {
            // The second look comes after it, and finds the battle running.
            run_out_from(&held, quiet_until);
            recorded(&held, replaced, (HOLD, due), 2);
        } else {
            move_to(&held, waited_until);
            await_lifted(&held, C);
            // C's lift reconnects it on the same claim after its pause is gone. Moved on before that claim
            // ends, the clock would lapse its lease, and the lift of A, refused by the lapsed lease,
            // would rest on a clock nobody moves any more.
            await_idle(&held);
            assert_eq!(deadline_of(&held, A), due, "A waits for its blackout alone");
            move_to(&held, quiet_until);
            await_lifted(&held, A);
            let expired = HostCode::SchedulingPauseExpired.as_str();
            recorded(&held, expired, (HOLD, due), 2);
            assert!(
                moments(&held, replaced).is_empty(),
                "nothing looked at the battle any more"
            );
        }
        held.close();
    }
}

#[test]
fn deadline_q_a_hand_over_during_the_look_is_refused_and_one_after_it_finds_what_the_look_did() {
    for (screen, battle) in [(RUNNING, true), (OUTSIDE, false)] {
        let (held, due) = taken_over();
        show(&held, screen);
        let (hook, looked, go) = hold_there();
        held.host
            .run_in_hand_over_for_test(HandOverMoment::LookedAtDeadline, hook)
            .expect("the look's hook");
        move_to(&held, due);
        looked
            .recv_timeout(GATE_WAIT)
            .expect("the look at the deadline");
        // Nothing tells the request that the deadline is being settled but that the device is in use.
        let refused = act(&held, RealtimeAction::HandOver);
        assert_refused(&refused, RuntimeErrorCode::LeaseBusy.as_str());
        let pause = pause_of(&held, A).expect("the takeover's hold");
        assert_eq!(pause.pause_reason.as_str(), HOLD);
        assert_eq!(pause.expires_at_unix_ms, Some(due));
        go.send(()).expect("the look goes on");
        if battle {
            let out = run_out_from(&held, due);
            let after = act(&held, RealtimeAction::HandOver);
            assert_refused(&after, RealtimeCode::HoldMissing.as_str());
            assert_eq!(value(&after, "pause_reason"), Some(json!(OUT)));
            assert_eq!(value(&after, "due_at_unix_ms"), Some(json!(out)));
            replaced_at_deadline(&held, due, 0);
        } else {
            await_idle(&held);
            let answer = answered(&act(&held, RealtimeAction::HandOver));
            assert_eq!(
                judgement(&answer).verdict,
                Some(RealtimeVerdict::NotInBattle)
            );
            assert_eq!(answer.run_out, None);
            assert_eq!(
                deadline_of(&held, A),
                due,
                "the hold is the caller's to end"
            );
            held.resume(A);
        }
        assert!(inputs(&held).is_empty(), "nothing is pressed");
        held.close();
    }
}

#[test]
fn deadline_r_two_looks_outside_the_battle_played_last_settle_the_other_one_declared_realtime() {
    let held = Realtime::start_with(Setup {
        one_device: true,
        c_plays: true,
        ..Setup::default()
    });
    held.declare_file(&one_set(field(pause_box(), 1, 0)));
    let due = held.now() + 10 * MINUTE_MS;
    held.hold(A, due);
    held.hold(C, due);
    // The agent played C first and A last.
    for alias in [C, A] {
        answered(&held.control(alias, HOLD, declare(RealtimeMode::Realtime)));
        held.clock.advance(1_000);
    }
    assert_eq!(held.rows().map(|rows| rows.len()), Some(2));
    // A's game is at the front: a look at C would find no page of C's package.
    *held.states[C].pixel_script.lock().expect("pixel script") = Some(Arc::new(
        |_capture: usize, _inputs: usize| -> Vec<(usize, [u8; 3])> {
            let mut pixels = icon(false);
            pixels.extend([(0, [0, 0, 0]), (1, [0, 0, 0])]);
            pixels
        },
    ));
    look_once_outside(&held, due);
    ticks(&held);
    assert_let_go(&held);
    assert_eq!(deadline_of(&held, A), due);
    assert_eq!(deadline_of(&held, C), due);
    held.clock.advance(LOOK_MS);
    await_lifted(&held, A);
    await_lifted(&held, C);
    let expired = HostCode::SchedulingPauseExpired.as_str();
    recorded(&held, expired, (HOLD, due), 2);
    assert!(
        moments(&held, RealtimeCode::HandOverAtDeadline.as_str()).is_empty(),
        "nothing looked for C's battle"
    );
    held.close();
}

#[test]
fn deadline_s_a_takeover_that_does_not_get_the_device_gives_the_battle_its_pause_back() {
    let (held, due) = both_taken_over();
    show(&held, PAUSED);
    let out = run_out_from(&held, due);
    assert_eq!(watched(&held), Some((2, 0)), "two rounds are left");
    // The pause of A but for its revision, the recorded pauses and the battles' rows.
    let read = || {
        let pause = pause_of(&held, A).map(|pause| InstancePauseState {
            revision: 0,
            ..pause
        });
        (
            pause,
            held.record_list("host.scheduling_pause"),
            held.rows(),
        )
    };
    let before = read();
    // A person uses A and another client waits behind: a hold of A fails at its first check.
    let person = ConnectionId::new(7_000).expect("a test connection");
    let token = person_lease(&held, person);
    let waiting = ConnectionId::new(7_001).expect("a test connection");
    let holder = IdentifierIssuer::new()
        .expect("issuer")
        .mint_holder_id()
        .expect("holder");
    let policy = LeaseQueuePolicy::new(LeasePriority::Normal, DEFAULT_MAXIMUM_QUEUE_TIMEOUT_MS)
        .expect("queue policy");
    let queued = send_on(
        &held,
        waiting,
        RuntimeOperation::queue_lease(A, holder, policy),
    );
    assert_eq!(queued.state(), RuntimeReceiptState::Queued, "{queued:?}");
    let next = held.now() + 10 * MINUTE_MS;
    let failed = paused_throughout(&held, || tools_pause(&held, A, HOLD, Some(next)));
    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    recorded(
        &held,
        HostCode::SchedulingPauseDisplaced.as_str(),
        (OUT, out),
        1,
    );
    let lifted = moments(&held, HostCode::SchedulingPauseLiftedNotQuiet.as_str());
    assert_eq!(lifted.len(), 1, "the new hold ended: {lifted:?}");
    assert_eq!(read(), before, "the battle has its pause back");
    assert_eq!(deadline_of(&held, C), out, "C stays paused beside it");
    held.host
        .end_connection_for_test(waiting)
        .expect("the waiting client goes");
    end_lease(&held, person, token);
    // The looks go on, count anew and press nothing: the agent may have played meanwhile.
    wait_until("A's battle is watched again", || {
        watched(&held) == Some((0, 0))
    });
    assert_eq!(look(&held, PAUSED), Some((0, 0)));
    assert_eq!(inputs(&held), [RESUME_TAP], "the look at the deadline's");
    assert_eq!(look(&held, OUTSIDE), Some((0, 1)));
    look(&held, OUTSIDE);
    await_lifted(&held, A);
    await_lifted(&held, C);
    recorded(&held, RealtimeCode::BattleLeft.as_str(), (OUT, out), 2);
    held.close();
}
