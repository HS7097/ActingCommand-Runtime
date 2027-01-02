// SPDX-License-Identifier: AGPL-3.0-only

//! A realtime takeover handed over (`runtime-client` 44, since 0.12.196; the owner's direction of
//! 12-27 that an application handed back while its battle still runs is resumed and marked as being
//! operated; the coordinator's rulings of 12-27 on it; contracts/scheduling-pause.md, "A battle that
//! runs out"), through the host's own request entry on the harness of `gate_realtime_s2` and the
//! screens of `gate_realtime_s3`: A held by a tool's hold and declared realtime, each capture 100 ms on
//! the manual Runtime clock. The set `field` resumes with a tap at (10, 2), at most once a judgement.
//! The lease sweep runs on its own; a look comes once a test moved the clock its 20 s on, and is waited
//! for by what it leaves (`instance_workers::wait_until`).
//!
//! - a: a paused battle is resumed and seen running: A's hold is replaced by the pause
//!   `takeover.running_out`, 20 minutes ahead, quiet at once, its row of `host.realtime_holds` the same
//!   eight members with the new reason and deadline; nobody holds the takeover any more, by neither
//!   reason.
//! - b: a running battle is not pressed, and another page after the resume's press is taken for one
//!   that stands before the battle: the hold is replaced in both.
//! - c: no battle on: nothing is pressed or replaced, and the hold is released as before.
//! - d: under a normal takeover the action answers `normal` and changes nothing; under none, and under
//!   a hold still handing the device back, it is refused before anything is looked at.
//! - e: a resume not pressed, not confirmed, or followed by a failed capture replaces the hold all the
//!   same: completed, `realtime_hand_over_unresumed` the cause, caused by the shortfall, and since
//!   0.12.205 one record of the ledger with the same outcome; a, whose battle ran, has none.
//! - f: no frame before any press: the request fails with the capture's own code and the hold stands.
//! - g: a reader of the pauses never finds A without one while its hold is replaced.
//! - h: two looks one after another outside the battle end the pause, with one `realtime_battle_left`; one
//!   alone does not, nor two with the battle, an unknown screen or a failed look between them.
//! - i: a battle that runs on until the deadline: the pause ends as every one with a deadline does.
//! - j: after a restart the pause has its deadline and the looks go on, pressing nothing.
//! - k: three rounds press the resume of a battle that stays paused, the hand-over's own among them, and
//!   none after them.
//! - l: a battle once seen running is never resumed again.
//! - m: the holds of both applications of one device are replaced together and end together.
//! - n: a hold gone while the resume is judged replaces nothing, and the request says that it pressed.
//! - o: a person's pause takes the place of the pause, and nothing looks at the battle any more.
//! - p: a person's pause of the other application of the device is neither replaced nor lifted.
//! - q: under the global pause nothing looks at the battle, and neither pause ends the other: the
//!   global one lifted leaves A's, the deadline of A's leaves the global one.
//! - r: a look that finds the device in use is none: the count stands, and it comes once the device is
//!   free.
//! - s: after a look that pressed the resume the next one comes in the set's own 1500 ms.
//! - t: a row that cannot be written: completed, `realtime_hand_over_unwatched` the cause and a line of
//!   the daemon's log; nothing looks at the battle, and the pause ends with its deadline.
//! - u: a terminal record that cannot be written: completed, `realtime_hand_over_unrecorded` the cause
//!   and a line of the daemon's log; the looks go on. Where nothing was replaced the request fails.
//!
//! Every game, server, package, page and target is made up. Since 0.12.197 `gate_realtime_deadline`
//! builds on these screens and readings.

use super::gate_realtime_press::{at_capture, causes, fail_capture};
use super::gate_realtime_s2::{
    A, C, HOLD, MINUTE_MS, Realtime, answered, assert_refused, declare, normal, value,
};
use super::gate_realtime_s3::{
    RESUME_TAP, Screen, act, assert_let_go, assert_own_failure, declared, fell_short, field,
    inputs, judgement, one_set, pause_box, show,
};
use super::instance_workers::{all_events, phases, wait_until};
use super::*;
use crate::codes::{HostCode, RealtimeCode};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    FactScalar, InstancePauseStage, InstancePauseState, RealtimeAction, RealtimeControlAnswer,
    RealtimeMode, RealtimePress, RealtimeVerdict, RuntimeLifecyclePhase, SchedulingPauseMode,
    SchedulingPauseReason, SchedulingPauseScope, SchedulingPauseState,
    TAKEOVER_RUNNING_OUT_PAUSE_REASON,
};
use actingcommand_scheduler::ClaimGate;
use serde_json::json;

/// The reason of the pause under which a battle runs out.
pub(super) const OUT: &str = TAKEOVER_RUNNING_OUT_PAUSE_REASON;
/// The defaults of `scheduling.realtime`.
pub(super) const RUN_OUT_MS: u64 = 20 * MINUTE_MS;
pub(super) const LOOK_MS: u64 = 20_000;
/// The set `field`'s `confirm_within_ms`.
const CONFIRM_MS: u64 = 1_500;

/// A paused battle that runs once it is resumed.
pub(super) const RUNS_ONCE_RESUMED: Screen = |_, inputs| {
    if inputs == 0 {
        vec!["battle_paused"]
    } else {
        vec!["battle_field"]
    }
};
pub(super) const PAUSED: Screen = |_, _| vec!["battle_paused"];
pub(super) const RUNNING: Screen = |_, _| vec!["battle_field"];
pub(super) const OUTSIDE: Screen = |_, _| vec!["result"];
pub(super) const UNKNOWN: Screen = |_, _| Vec::new();

/// A's takeover declared realtime, its set pressing once a judgement.
fn taken_over() -> Realtime {
    declared(&one_set(field(pause_box(), 1, 0)))
}

/// The pause of `alias` as the status answers it.
pub(super) fn pause_of(held: &Realtime, alias: &str) -> Option<InstancePauseState> {
    let receipt = held.send(RuntimeOperation::status());
    let Some(RuntimeResult::Status { status }) = receipt.result() else {
        panic!("a status: {receipt:?}");
    };
    status
        .instances()
        .iter()
        .find(|instance| instance.instance_alias() == alias)
        .and_then(|instance| instance.pause().cloned())
}

/// The answer of a hand-over that replaced A's hold, checked against A's pause in the status, and the
/// deadline of that pause.
#[track_caller]
fn assert_replaced(held: &Realtime, receipt: &RuntimeReceipt) -> (RealtimeControlAnswer, u64) {
    let answer = answered(receipt);
    let run_out = answer.run_out.clone().expect("the pause in their place");
    assert_eq!(run_out.pause_reason.as_str(), OUT);
    let due = run_out.expires_at_unix_ms;
    let pause = pause_of(held, A).expect("A is paused");
    assert_eq!(pause.pause_reason.as_str(), OUT);
    assert_eq!(pause.expires_at_unix_ms, Some(due));
    assert_eq!(pause.stage, InstancePauseStage::Released);
    assert_let_go(held);
    (answer, due)
}

/// A's battle handed over while `screen` shows it, and the deadline of its pause.
fn handed_over(screen: Screen) -> (Realtime, u64) {
    let held = taken_over();
    show(&held, screen);
    let (_, due) = assert_replaced(&held, &act(&held, RealtimeAction::HandOver));
    (held, due)
}

/// The rounds left to press the resume in and the looks one after another outside the battle, as the
/// watch of A's battle has them; `None` once its pause ended.
pub(super) fn watched(held: &Realtime) -> Option<(u32, u32)> {
    held.host
        .run_out_watch_for_test(A)
        .expect("the watch of A's battle")
        .map(|(rounds_left, clear_looks, _)| (rounds_left, clear_looks))
}

/// The clock moved on to the next look at A's battle while `screen` shows it, that look waited for, and
/// what the watch then has.
pub(super) fn look(held: &Realtime, screen: Screen) -> Option<(u32, u32)> {
    show(held, screen);
    looked(held)
}

/// [`look`] at the screens already scripted.
fn looked(held: &Realtime) -> Option<(u32, u32)> {
    let before = captures(held);
    held.clock.advance(LOOK_MS);
    look_after(held, before)
}

/// How many frames of A were captured.
pub(super) fn captures(held: &Realtime) -> usize {
    held.states[A].capture_count.load(Ordering::Acquire)
}

/// A look at A's battle after its `before`-th capture waited for, and what the watch then has.
fn look_after(held: &Realtime, before: usize) -> Option<(u32, u32)> {
    wait_until("the look at A's battle", || {
        captures(held) > before
            && held
                .host
                .run_out_watch_for_test(A)
                .expect("the watch of A's battle")
                .is_none_or(|(_, _, in_flight)| !in_flight)
    });
    watched(held)
}

/// When the next look at A's battle is due.
fn next_look(held: &Realtime) -> Option<u64> {
    held.host
        .run_out_next_look_for_test(A)
        .expect("the watch of A's battle")
}

/// One tick of the looks, beside the lease sweep's own.
pub(super) fn tick(held: &Realtime) {
    held.host
        .run_out_look_tick_for_test()
        .expect("one tick of the looks");
}

/// The clock moved on to the next look at A's battle and one tick of the looks run: none comes, what the
/// watch has stands, and the look stays due.
#[track_caller]
fn assert_no_look(held: &Realtime) {
    let before = (next_look(held), watched(held), captures(held));
    held.clock.advance(LOOK_MS);
    tick(held);
    assert_eq!((next_look(held), watched(held), captures(held)), before);
}

/// The global pause as the pauses hold it.
pub(super) fn global_pause(held: &Realtime) -> Option<SchedulingPauseState> {
    let (global, _) = held
        .host
        .scheduling_pauses_for_test()
        .expect("the held pauses");
    global
}

/// A person's global pause, as the pauses then hold it.
pub(super) fn pause_globally(held: &Realtime) -> Option<SchedulingPauseState> {
    let paused = held.send(RuntimeOperation::PauseScheduling {
        scope: SchedulingPauseScope::Global,
        pause_reason: SchedulingPauseReason::new("person.stop").expect("a pause reason"),
        drain_timeout_ms: 1_000,
        pause_mode: SchedulingPauseMode::Stand,
        expires_at_unix_ms: None,
    });
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let global = global_pause(held);
    assert!(global.is_some(), "the global pause holds");
    global
}

/// The one warning of a completed hand-over: `code`, with A and the deadline `due` of its pause, and
/// `below` the codes linked below it.
#[track_caller]
fn assert_warned(receipt: &RuntimeReceipt, code: &str, due: u64, below: &[&str]) {
    let [warning] = receipt.outcome().causes() else {
        panic!("one cause: {receipt:?}");
    };
    let warning = warning.outcome();
    assert_eq!(warning.code().as_str(), code);
    assert_eq!(warning.value("alias"), Some(&json!(A)));
    assert_eq!(warning.value("due_at_unix_ms"), Some(&json!(due)));
    let linked = warning
        .causes()
        .iter()
        .map(|link| link.outcome().code().as_str())
        .collect::<Vec<_>>();
    assert_eq!(linked, below);
}

/// The outcomes with `code` the pauses' lifts recorded.
pub(super) fn moments(held: &Realtime, code: &str) -> Vec<Outcome> {
    let events = all_events(&held.host);
    phases(&events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::DeviceStateObserved { outcome, .. }
                if outcome.code().as_str() == code =>
            {
                Some(outcome)
            }
            _ => None,
        })
        .collect()
}

/// The pause of `alias` ends, and its instance is back with the scheduler.
pub(super) fn await_lifted(held: &Realtime, alias: &str) {
    wait_until("the pause ends", || pause_of(held, alias).is_none());
    wait_until("the application is back with the scheduler", || {
        held.host
            .routine_gate_for_test(alias)
            .expect("the routine gate")
            == ClaimGate::Open
    });
}

/// The one record of `code` the lifts of `count` pauses that ended at `due` at the latest wrote each.
#[track_caller]
fn assert_ended(held: &Realtime, code: &str, due: u64, count: usize) {
    // The table changes before the record is written, both under the persist gate, which this reader
    // does not take.
    wait_until("the records of the lifts", || {
        moments(held, code).len() >= count
    });
    let ended = moments(held, code);
    assert_eq!(ended.len(), count, "one for each pause: {ended:?}");
    for moment in ended {
        assert_eq!(moment.value("pause_reason"), Some(&json!(OUT)));
        assert_eq!(moment.value("due_at_unix_ms"), Some(&json!(due)));
        assert_eq!(moment.value("pause_stage"), Some(&json!("released")));
    }
}

#[test]
fn hand_over_a_a_paused_battle_is_resumed_and_its_hold_replaced_until_a_deadline() {
    let held = taken_over();
    show(&held, RUNS_ONCE_RESUMED);
    let from = held.now();
    let receipt = act(&held, RealtimeAction::HandOver);
    let to = held.now();
    assert!(receipt.terminal().is_some(), "{receipt:?}");
    assert!(receipt.outcome().causes().is_empty(), "{receipt:?}");
    let (answer, due) = assert_replaced(&held, &receipt);
    assert_eq!(judgement(&answer).press, RealtimePress::Resume);
    assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Resumed));
    assert_eq!(judgement(&answer).presses, 1);
    assert_eq!(answer.run_out.expect("replaced").instance_aliases, [A]);
    assert!((from + RUN_OUT_MS..=to + RUN_OUT_MS).contains(&due));
    assert!(
        moments(&held, RealtimeCode::HandOverUnresumed.as_str()).is_empty(),
        "nothing fell short"
    );
    assert_eq!(inputs(&held), [RESUME_TAP]);
    assert_eq!(
        held.host
            .routine_gate_for_test(A)
            .expect("the routine gate"),
        ClaimGate::RoutineHeld,
        "nothing is dispatched to A"
    );
    // The row keeps its eight members: a build of before still reads it.
    let rows = held.rows().expect("host.realtime_holds");
    let [row] = rows.as_slice() else {
        panic!("one row: {rows:?}");
    };
    assert_eq!(row.len(), 8, "{row:?}");
    assert_eq!(
        row.get("hold_reason"),
        Some(&FactScalar::String(OUT.to_owned()))
    );
    assert_eq!(
        row.get("hold_due_unix_ms"),
        Some(&FactScalar::TimestampMs(due))
    );
    // Seen running: no round is left.
    assert_eq!(watched(&held), Some((0, 0)));
    // Nobody holds the takeover any more: not by its own reason, and not by the Runtime's.
    for reason in [HOLD, OUT] {
        for action in [
            RealtimeAction::HandOver,
            RealtimeAction::Resume,
            declare(RealtimeMode::Normal),
        ] {
            let refused = held.control(A, reason, action);
            assert_refused(&refused, RealtimeCode::HoldMissing.as_str());
            assert_eq!(value(&refused, "pause_reason"), Some(json!(OUT)));
            assert_eq!(value(&refused, "due_at_unix_ms"), Some(json!(due)));
        }
    }
    assert_eq!(inputs(&held), [RESUME_TAP], "nothing more is pressed");
    held.close();
}

#[test]
fn hand_over_b_a_running_battle_is_not_pressed_and_a_page_after_the_press_is_waited_out() {
    let stands_before: Screen = |_, inputs| {
        if inputs == 0 {
            vec!["battle_paused"]
        } else {
            vec!["result"]
        }
    };
    for (screen, verdict, sent, rounds_left) in [
        (RUNNING, RealtimeVerdict::AlreadyRunning, vec![], 0),
        (
            stands_before,
            RealtimeVerdict::NotInBattle,
            vec![RESUME_TAP],
            2,
        ),
    ] {
        let held = taken_over();
        show(&held, screen);
        let receipt = act(&held, RealtimeAction::HandOver);
        assert!(receipt.outcome().causes().is_empty(), "{receipt:?}");
        let (answer, _) = assert_replaced(&held, &receipt);
        assert_eq!(judgement(&answer).verdict, Some(verdict));
        assert_eq!(inputs(&held), sent);
        assert_eq!(watched(&held), Some((rounds_left, 0)));
        held.close();
    }
}

#[test]
fn hand_over_c_with_no_battle_on_nothing_changes_and_the_hold_is_released_as_before() {
    let held = taken_over();
    show(&held, OUTSIDE);
    let (pause, rows) = (pause_of(&held, A), held.rows());
    let receipt = act(&held, RealtimeAction::HandOver);
    let answer = answered(&receipt);
    assert_eq!(
        judgement(&answer).verdict,
        Some(RealtimeVerdict::NotInBattle)
    );
    assert_eq!(judgement(&answer).presses, 0);
    assert_eq!(answer.run_out, None);
    assert_eq!(pause_of(&held, A), pause, "the hold stands");
    assert_eq!(held.rows(), rows);
    assert_eq!(watched(&held), None, "nothing looks at A");
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_let_go(&held);
    held.resume(A);
    assert_eq!(pause_of(&held, A), None, "released as before");
    held.close();
}

#[test]
fn hand_over_d_under_a_normal_takeover_or_none_and_before_the_hold_is_quiet_nothing_is_looked_at() {
    let held = Realtime::start();
    show(&held, PAUSED);
    let captures = held.states[A].capture_count.load(Ordering::Acquire);
    // Nobody took A over.
    assert_refused(
        &act(&held, RealtimeAction::HandOver),
        RealtimeCode::HoldMissing.as_str(),
    );
    // Taken over, and not declared realtime: nothing is different from before.
    held.hold(A, held.now() + 10 * MINUTE_MS);
    let pause = pause_of(&held, A);
    let receipt = act(&held, RealtimeAction::HandOver);
    assert_eq!(answered(&receipt), normal(A));
    assert!(receipt.terminal().is_none(), "nothing is recorded");
    assert_eq!(pause_of(&held, A), pause);
    assert_eq!(held.rows(), None);
    assert_eq!(
        held.states[A].capture_count.load(Ordering::Acquire),
        captures,
        "no frame is captured"
    );
    held.close();
    // Declared realtime, its hold not quiet yet: refused as its resume is.
    let held = taken_over();
    show(&held, PAUSED);
    let captures = held.states[A].capture_count.load(Ordering::Acquire);
    for (stage, code) in [
        (
            InstancePauseStage::Draining,
            HostCode::SchedulingPauseDraining,
        ),
        (
            InstancePauseStage::Paused,
            HostCode::SchedulingPauseReleasing,
        ),
    ] {
        assert!(
            held.host
                .set_instance_pause_stage_for_test(A, stage)
                .expect("the stage of A's hold")
        );
        assert_refused(&act(&held, RealtimeAction::HandOver), code.as_str());
    }
    assert_eq!(
        held.states[A].capture_count.load(Ordering::Acquire),
        captures,
        "no frame is captured"
    );
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    held.close();
}

#[test]
fn hand_over_e_a_resume_that_falls_short_replaces_the_hold_and_says_so() {
    // The screen, whether the capture after the press fails (and fatally), the shortfall, what was
    // pressed and the rounds left.
    let cases = [
        (UNKNOWN, None, RealtimeCode::NotPressed, vec![], 3),
        (PAUSED, None, RealtimeCode::Unconfirmed, vec![RESUME_TAP], 2),
        (
            PAUSED,
            Some(false),
            RealtimeCode::Unconfirmed,
            vec![RESUME_TAP],
            2,
        ),
        (
            PAUSED,
            Some(true),
            RealtimeCode::Unconfirmed,
            vec![RESUME_TAP],
            2,
        ),
    ];
    for (screen, capture_fails, shortfall, sent, rounds_left) in cases {
        let held = taken_over();
        show(&held, screen);
        if let Some(fatal) = capture_fails {
            fail_capture(&held, 2, fatal);
        }
        let receipt = act(&held, RealtimeAction::HandOver);
        assert!(receipt.terminal().is_some(), "{receipt:?}");
        let (answer, due) = assert_replaced(&held, &receipt);
        assert!(judgement(&answer).fell_short(), "{answer:?}");
        assert!(answer.handed_over_unresumed(), "{answer:?}");
        let [warning] = receipt.outcome().causes() else {
            panic!("one cause: {receipt:?}");
        };
        let warning = warning.outcome();
        assert_eq!(
            warning.code().as_str(),
            RealtimeCode::HandOverUnresumed.as_str()
        );
        assert_eq!(warning.value("alias"), Some(&json!(A)));
        assert_eq!(warning.value("due_at_unix_ms"), Some(&json!(due)));
        let [why] = warning.causes() else {
            panic!("why the battle was not seen running: {warning:?}");
        };
        assert_eq!(why.outcome().code().as_str(), shortfall.as_str());
        assert_eq!(
            why.outcome().causes().is_empty(),
            capture_fails.is_none(),
            "the failed capture: {warning:?}"
        );
        // Since 0.12.205 a record of the ledger says it too, once, as one says it at a deadline.
        let said = moments(&held, RealtimeCode::HandOverUnresumed.as_str());
        let [said] = said.as_slice() else {
            panic!("one record: {said:?}");
        };
        assert_eq!(said.value("alias"), Some(&json!(A)));
        assert_eq!(said.value("due_at_unix_ms"), Some(&json!(due)));
        let [why] = said.causes() else {
            panic!("the shortfall: {said:?}");
        };
        assert_eq!(why.outcome().code().as_str(), shortfall.as_str());
        assert_eq!(inputs(&held), sent);
        assert_eq!(watched(&held), Some((rounds_left, 0)));
        held.close();
    }
}

#[test]
fn hand_over_f_without_a_frame_the_request_fails_and_the_hold_stands() {
    for fatal in [false, true] {
        let held = taken_over();
        show(&held, PAUSED);
        let (pause, rows) = (pause_of(&held, A), held.rows());
        fail_capture(&held, 1, fatal);
        assert_own_failure(&act(&held, RealtimeAction::HandOver));
        assert_eq!(pause_of(&held, A), pause, "the hold stands");
        assert_eq!(held.rows(), rows);
        assert_eq!(watched(&held), None, "nothing looks at A");
        assert!(inputs(&held).is_empty(), "nothing is pressed");
        assert_let_go(&held);
        // The takeover goes on: the next hand-over sees the battle.
        show(&held, RUNS_ONCE_RESUMED);
        assert_replaced(&held, &act(&held, RealtimeAction::HandOver));
        held.close();
    }
}

/// `operation` sent on `connection`.
pub(super) fn send_on(
    held: &Realtime,
    connection: ConnectionId,
    operation: RuntimeOperation,
) -> RuntimeReceipt {
    held.host
        .process_request_for_test(&Realtime::request(operation), connection)
        .expect("the request's receipt")
}

/// A person's lease of A, on `connection`.
pub(super) fn person_lease(held: &Realtime, connection: ConnectionId) -> LeaseToken {
    let holder = IdentifierIssuer::new()
        .expect("issuer")
        .mint_holder_id()
        .expect("holder");
    let leased = send_on(held, connection, RuntimeOperation::acquire_lease(A, holder));
    let Some(RuntimeResult::LeaseGranted { token }) = leased.result() else {
        panic!("a person's lease of A: {leased:?}");
    };
    token.clone()
}

/// The lease of `token`, taken on `connection`, let go.
pub(super) fn end_lease(held: &Realtime, connection: ConnectionId, token: LeaseToken) {
    let released = send_on(held, connection, RuntimeOperation::ReleaseLease { token });
    assert_eq!(
        released.state(),
        RuntimeReceiptState::Completed,
        "{released:?}"
    );
}

/// Ends the watcher of a test however the test ends.
pub(super) struct Done<'a>(pub(super) &'a AtomicBool);

impl Drop for Done<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

#[test]
fn hand_over_g_no_reader_finds_the_application_without_a_pause_while_its_hold_is_replaced() {
    let held = taken_over();
    show(&held, RUNNING);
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
                assert!(pauses.contains_key(A), "A is paused at every read");
                assert_eq!(
                    held.host
                        .routine_gate_for_test(A)
                        .expect("the routine gate"),
                    ClaimGate::RoutineHeld,
                    "nothing is dispatched to A"
                );
                if ended {
                    break;
                }
            }
        });
        let ending = Done(&done);
        reading.wait();
        assert_replaced(&held, &act(&held, RealtimeAction::HandOver));
        drop(ending);
        watcher.join().expect("every read found the pause");
    });
    held.close();
}

#[test]
fn hand_over_h_two_looks_one_after_another_outside_the_battle_end_the_pause_and_one_does_not() {
    let (held, due) = handed_over(RUNNING);
    assert_eq!(look(&held, RUNNING), Some((0, 0)));
    // One look outside, and then the battle, an unknown screen or a look that failed.
    for between in [RUNNING, UNKNOWN] {
        assert_eq!(look(&held, OUTSIDE), Some((0, 1)));
        assert_eq!(look(&held, between), Some((0, 0)), "the count starts again");
    }
    assert_eq!(look(&held, OUTSIDE), Some((0, 1)));
    fail_capture(&held, 1, false);
    assert_eq!(looked(&held), Some((0, 0)), "the count starts again");
    let pause = pause_of(&held, A).expect("A is still paused");
    assert_eq!(pause.expires_at_unix_ms, Some(due));
    assert!(
        moments(&held, RealtimeCode::BattleLeft.as_str()).is_empty(),
        "nothing ended yet"
    );
    // Two one after another.
    assert_eq!(look(&held, OUTSIDE), Some((0, 1)));
    look(&held, OUTSIDE);
    await_lifted(&held, A);
    assert!(held.now() < due, "before its deadline");
    assert_ended(&held, RealtimeCode::BattleLeft.as_str(), due, 1);
    assert!(
        moments(&held, HostCode::SchedulingPauseExpired.as_str()).is_empty(),
        "no deadline came"
    );
    assert!(inputs(&held).is_empty(), "nothing was pressed");
    held.close();
}

#[test]
fn hand_over_i_a_battle_that_runs_on_ends_with_the_deadline() {
    let (held, due) = handed_over(RUNNING);
    assert_eq!(look(&held, RUNNING), Some((0, 0)));
    held.clock.advance(due.saturating_sub(held.now()));
    await_lifted(&held, A);
    assert_ended(&held, HostCode::SchedulingPauseExpired.as_str(), due, 1);
    assert!(
        moments(&held, RealtimeCode::BattleLeft.as_str()).is_empty(),
        "the battle was never seen over"
    );
    held.close();
}

#[test]
fn hand_over_j_after_a_restart_the_deadline_stands_and_the_looks_press_nothing() {
    // The resume did not take: two rounds are left.
    let (held, due) = handed_over(PAUSED);
    assert_eq!(watched(&held), Some((2, 0)));
    let rows = held.rows();
    let held = held.restart();
    let pause = pause_of(&held, A).expect("the pause comes back");
    assert_eq!(pause.pause_reason.as_str(), OUT);
    assert_eq!(pause.expires_at_unix_ms, Some(due), "counted on");
    assert_eq!(held.rows(), rows, "the row reads back");
    wait_until("A's battle is watched again", || watched(&held).is_some());
    // The package is loaded again, and the paused battle left alone: whether it ran is not known.
    assert_eq!(look(&held, PAUSED), Some((0, 0)));
    assert_eq!(inputs(&held), [RESUME_TAP], "the hand-over's own press");
    assert_eq!(look(&held, OUTSIDE), Some((0, 1)));
    look(&held, OUTSIDE);
    await_lifted(&held, A);
    assert_ended(&held, RealtimeCode::BattleLeft.as_str(), due, 1);
    held.close();
    // A battle that runs on after the restart ends with the same deadline.
    let (held, due) = handed_over(RUNNING);
    let held = held.restart();
    held.clock.advance(due.saturating_sub(held.now()));
    await_lifted(&held, A);
    assert_ended(&held, HostCode::SchedulingPauseExpired.as_str(), due, 1);
    held.close();
}

#[test]
fn hand_over_k_three_rounds_press_the_resume_of_a_battle_that_stays_paused_and_none_after() {
    let (held, _) = handed_over(PAUSED);
    assert_eq!(inputs(&held).len(), 1, "the hand-over's own round");
    for (rounds_left, presses) in [(1, 2), (0, 3), (0, 3), (0, 3)] {
        assert_eq!(look(&held, PAUSED), Some((rounds_left, 0)));
        assert_eq!(inputs(&held).len(), presses);
    }
    assert!(
        inputs(&held).iter().all(|input| *input == RESUME_TAP),
        "the resume alone"
    );
    held.close();
}

#[test]
fn hand_over_l_a_battle_once_seen_running_is_never_resumed_again() {
    // Seen running by the hand-over itself.
    let (held, _) = handed_over(RUNNING);
    assert_eq!(look(&held, PAUSED), Some((0, 0)));
    assert!(inputs(&held).is_empty(), "a person paused it");
    held.close();
    // Not seen by the hand-over; a look resumed it, and the next one saw it run.
    let (held, _) = handed_over(UNKNOWN);
    assert_eq!(watched(&held), Some((3, 0)), "nothing was pressed yet");
    assert_eq!(look(&held, PAUSED), Some((2, 0)));
    assert_eq!(inputs(&held), [RESUME_TAP]);
    assert_eq!(look(&held, RUNNING), Some((0, 0)));
    assert_eq!(look(&held, PAUSED), Some((0, 0)));
    assert_eq!(inputs(&held), [RESUME_TAP], "a person paused it");
    held.close();
}

#[test]
fn hand_over_m_both_applications_of_one_device_are_held_until_the_battle_is_over() {
    let held = Realtime::start_on(true);
    held.declare_file(&one_set(field(pause_box(), 1, 0)));
    let taken_until = held.now() + 10 * MINUTE_MS;
    held.hold(A, taken_until);
    held.hold(C, taken_until);
    answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    show(&held, RUNS_ONCE_RESUMED);
    let (answer, due) = assert_replaced(&held, &act(&held, RealtimeAction::HandOver));
    assert_eq!(answer.run_out.expect("replaced").instance_aliases, [A, C]);
    let beside = pause_of(&held, C).expect("C is paused");
    assert_eq!(beside.pause_reason.as_str(), OUT);
    assert_eq!(beside.expires_at_unix_ms, Some(due));
    let captures = held.states[C].capture_count.load(Ordering::Acquire);
    assert_eq!(look(&held, OUTSIDE), Some((0, 1)));
    assert!(pause_of(&held, C).is_some(), "C waits with it");
    assert_eq!(
        held.states[C].capture_count.load(Ordering::Acquire),
        captures,
        "C has no battle to look at"
    );
    look(&held, OUTSIDE);
    await_lifted(&held, A);
    await_lifted(&held, C);
    assert_ended(&held, RealtimeCode::BattleLeft.as_str(), due, 2);
    held.close();
}

#[test]
fn hand_over_n_a_hold_gone_while_the_resume_is_judged_replaces_nothing_and_says_what_was_pressed() {
    let held = taken_over();
    show(&held, RUNS_ONCE_RESUMED);
    let lift = held.host.pause_lift_for_test(A).expect("the pause's lift");
    // The second capture shows the battle resumed: the hold ends there.
    at_capture(&held, 2, lift);
    let receipt = act(&held, RealtimeAction::HandOver);
    let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
    assert_eq!(judgement(&answer).presses, 1);
    assert_eq!(answer.run_out, None);
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("resume")));
    assert_eq!(causes(&receipt), [RealtimeCode::HoldMissing.as_str()]);
    assert_eq!(pause_of(&held, A), None, "nothing took its place");
    assert_eq!(watched(&held), None);
    assert_let_go(&held);
    held.close();
}

#[test]
fn hand_over_o_a_persons_pause_takes_its_place_and_nothing_looks_at_the_battle_any_more() {
    let (held, due) = handed_over(RUNNING);
    held.person_pause(A);
    let pause = pause_of(&held, A).expect("the person's pause");
    assert_ne!(pause.pause_reason.as_str(), OUT);
    assert_eq!(pause.expires_at_unix_ms, None);
    wait_until("the watch is forgotten", || watched(&held).is_none());
    assert_ended(&held, HostCode::SchedulingPauseDisplaced.as_str(), due, 1);
    held.close();
}

#[test]
fn hand_over_p_a_persons_pause_of_the_other_application_is_neither_replaced_nor_lifted() {
    let held = Realtime::start_on(true);
    held.declare_file(&one_set(field(pause_box(), 1, 0)));
    held.person_pause(C);
    wait_until("the person's pause is quiet", || {
        pause_of(&held, C).is_some_and(|pause| pause.stage == InstancePauseStage::Released)
    });
    let beside = pause_of(&held, C);
    held.hold(A, held.now() + 10 * MINUTE_MS);
    answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    show(&held, RUNNING);
    let (answer, due) = assert_replaced(&held, &act(&held, RealtimeAction::HandOver));
    assert_eq!(answer.run_out.expect("replaced").instance_aliases, [A]);
    assert_eq!(pause_of(&held, C), beside, "the person's pause stands");
    assert_eq!(look(&held, OUTSIDE), Some((0, 1)));
    look(&held, OUTSIDE);
    await_lifted(&held, A);
    assert_ended(&held, RealtimeCode::BattleLeft.as_str(), due, 1);
    assert_eq!(pause_of(&held, C), beside, "the person's pause stands");
    held.close();
}

#[test]
fn hand_over_q_under_the_global_pause_nothing_looks_and_neither_pause_ends_the_other() {
    let held = taken_over();
    let global = pause_globally(&held);
    show(&held, PAUSED);
    let (_, due) = assert_replaced(&held, &act(&held, RealtimeAction::HandOver));
    assert_eq!(global_pause(&held), global, "the global pause stands");
    assert_eq!(watched(&held), Some((2, 0)));
    assert_no_look(&held);
    assert_eq!(inputs(&held), [RESUME_TAP], "the hand-over's own press");
    // The global pause lifted: A's own stands, and the look that stayed due comes with no more time.
    let before = captures(&held);
    let lifted = held.send(RuntimeOperation::ResumeScheduling {
        scope: SchedulingPauseScope::Global,
        expected: None,
        person_dealt_with: false,
    });
    assert_eq!(lifted.state(), RuntimeReceiptState::Completed, "{lifted:?}");
    assert_eq!(look_after(&held, before), Some((1, 0)));
    assert_eq!(inputs(&held), [RESUME_TAP, RESUME_TAP]);
    let pause = pause_of(&held, A).expect("A is still paused");
    assert_eq!(pause.expires_at_unix_ms, Some(due));
    // The global pause again: the deadline of A's own ends that one alone.
    let global = pause_globally(&held);
    held.clock.advance(due.saturating_sub(held.now()));
    wait_until("A's own pause ends", || pause_of(&held, A).is_none());
    assert_ended(&held, HostCode::SchedulingPauseExpired.as_str(), due, 1);
    assert_eq!(global_pause(&held), global, "the global pause stands");
    assert_eq!(
        held.host
            .routine_gate_for_test(A)
            .expect("the routine gate"),
        ClaimGate::RoutineHeld,
        "nothing is dispatched to A"
    );
    held.close();
}

#[test]
fn hand_over_r_a_look_that_finds_the_device_in_use_is_none_and_comes_once_it_is_free() {
    let (held, due) = handed_over(RUNNING);
    assert_eq!(look(&held, OUTSIDE), Some((0, 1)));
    let connection = ConnectionId::new(7_000).expect("a test connection");
    let token = person_lease(&held, connection);
    assert_no_look(&held);
    assert_eq!(watched(&held), Some((0, 1)), "the look before still counts");
    end_lease(&held, connection, token);
    // It comes with no more time, the second one after another outside the battle.
    await_lifted(&held, A);
    assert!(held.now() < due, "before its deadline");
    assert_ended(&held, RealtimeCode::BattleLeft.as_str(), due, 1);
    held.close();
}

#[test]
fn hand_over_s_the_look_after_a_press_comes_in_the_sets_own_time_to_confirm_it() {
    let (held, _) = handed_over(UNKNOWN);
    assert_eq!(look(&held, PAUSED), Some((2, 0)));
    assert_eq!(inputs(&held), [RESUME_TAP]);
    show(&held, RUNNING);
    let before = captures(&held);
    held.clock.advance(CONFIRM_MS);
    assert_eq!(look_after(&held, before), Some((0, 0)), "seen running");
    // One that pressed nothing is followed an interval later.
    let now = held.clock.sample().expect("the clock").monotonic_ms;
    assert!(next_look(&held).is_some_and(|next| next > now + CONFIRM_MS));
    assert_eq!(look(&held, PAUSED), Some((0, 0)));
    assert_eq!(inputs(&held), [RESUME_TAP], "a person paused it");
    held.close();
}

#[test]
fn hand_over_t_a_row_that_is_not_written_leaves_the_battle_to_its_deadline_and_says_so() {
    let refused = SharedCode::CapacityAdmissionRefused.as_str();
    let unwatched = RealtimeCode::HandOverUnwatched.as_str();
    let held = taken_over();
    let rows = held.rows();
    show(&held, RUNS_ONCE_RESUMED);
    held.host
        .refuse_realtime_row_for_test()
        .expect("the row's refusal");
    let receipt = act(&held, RealtimeAction::HandOver);
    assert!(receipt.terminal().is_some(), "{receipt:?}");
    let (answer, due) = assert_replaced(&held, &receipt);
    assert!(answer.handed_over_unwatched(), "{answer:?}");
    assert_warned(&receipt, unwatched, due, &[refused]);
    assert_eq!(held.log.warned(unwatched).len(), 1, "the daemon's log");
    assert_eq!(
        held.rows(),
        rows,
        "the row as it was, for a hold that ended"
    );
    // Nothing looks at the battle, though it is over.
    show(&held, OUTSIDE);
    let before = captures(&held);
    tick(&held);
    for _ in 0..2 {
        held.clock.advance(LOOK_MS);
        tick(&held);
    }
    assert_eq!(
        held.host
            .run_out_watch_for_test(A)
            .expect("the watch of A's battle"),
        Some((0, 0, false))
    );
    assert_eq!(captures(&held), before, "no frame is captured");
    held.clock.advance(due.saturating_sub(held.now()));
    await_lifted(&held, A);
    assert_ended(&held, HostCode::SchedulingPauseExpired.as_str(), due, 1);
    assert!(
        moments(&held, RealtimeCode::BattleLeft.as_str()).is_empty(),
        "nothing ended it sooner"
    );
    held.close();
    // The battle was not seen running either: that leads.
    let held = taken_over();
    show(&held, PAUSED);
    held.host
        .refuse_realtime_row_for_test()
        .expect("the row's refusal");
    let receipt = act(&held, RealtimeAction::HandOver);
    let (answer, due) = assert_replaced(&held, &receipt);
    assert!(answer.handed_over_unresumed(), "{answer:?}");
    assert!(answer.handed_over_unwatched(), "{answer:?}");
    assert_warned(
        &receipt,
        RealtimeCode::HandOverUnresumed.as_str(),
        due,
        &[RealtimeCode::Unconfirmed.as_str(), unwatched],
    );
    held.close();
}

#[test]
fn hand_over_u_a_terminal_record_that_is_not_written_is_a_warning_and_the_looks_go_on() {
    let refused = SharedCode::CapacityAdmissionRefused.as_str();
    let unrecorded = RealtimeCode::HandOverUnrecorded.as_str();
    let held = taken_over();
    show(&held, RUNS_ONCE_RESUMED);
    held.host
        .refuse_realtime_record_for_test()
        .expect("the record's refusal");
    let receipt = act(&held, RealtimeAction::HandOver);
    assert!(receipt.terminal().is_none(), "{receipt:?}");
    let (answer, due) = assert_replaced(&held, &receipt);
    assert!(!answer.handed_over_unwatched(), "{answer:?}");
    assert_warned(&receipt, unrecorded, due, &[refused]);
    assert_eq!(held.log.warned(unrecorded).len(), 1, "the daemon's log");
    assert_eq!(look(&held, OUTSIDE), Some((0, 1)));
    look(&held, OUTSIDE);
    await_lifted(&held, A);
    assert_ended(&held, RealtimeCode::BattleLeft.as_str(), due, 1);
    held.close();
    // Neither the row nor the record.
    let held = taken_over();
    show(&held, RUNNING);
    held.host
        .refuse_realtime_row_for_test()
        .expect("the row's refusal");
    held.host
        .refuse_realtime_record_for_test()
        .expect("the record's refusal");
    let receipt = act(&held, RealtimeAction::HandOver);
    let (_, due) = assert_replaced(&held, &receipt);
    assert_warned(
        &receipt,
        RealtimeCode::HandOverUnwatched.as_str(),
        due,
        &[refused, unrecorded],
    );
    held.close();
    // No battle on, nothing replaced: that failure itself, and the hold stands.
    let held = taken_over();
    show(&held, OUTSIDE);
    let pause = pause_of(&held, A);
    held.host
        .refuse_realtime_record_for_test()
        .expect("the record's refusal");
    let receipt = act(&held, RealtimeAction::HandOver);
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert_eq!(assert_own_failure(&receipt), refused);
    assert_eq!(pause_of(&held, A), pause, "the hold stands");
    assert!(held.log.warned(unrecorded).is_empty(), "no warning of it");
    held.close();
}
