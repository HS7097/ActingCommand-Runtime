// SPDX-License-Identifier: AGPL-3.0-only

//! The press in one action (`runtime-client` 42, since 0.12.195; the owner's direction that resuming
//! a paused battle, the agent's press and pausing again are one action; the coordinator's rulings of
//! 12-27 on it; contracts/runtime-interface.md, `RealtimeControl`), through the host's own request
//! entry on the harness of `gate_realtime_s2` and the screens of `gate_realtime_s3`: A held by a
//! tool's hold and declared realtime, each capture 100 ms on the manual Runtime clock, nothing
//! sleeping. The set `field` pauses with a tap at (2, 2) and resumes with one at (10, 2); the
//! agent's own tap is at (5, 4).
//!
//! - a: a paused battle is resumed, seen running, pressed once on the frame that showed it and paused
//!   again, all under one lease.
//! - b: a long tap, a swipe and a key go as they were given.
//! - c: a battle running at the start is not resumed; the agent's input is sent and the battle
//!   paused.
//! - d: not in battle at the start: nothing is pressed, the request completes and says so.
//! - e: the resume that is not pressed (no page): the input is not sent, `realtime_not_pressed` of the
//!   resume.
//! - f: the resume pressed and not confirmed: the input is not sent, the pause is judged all the same
//!   (a battle that shows late is paused, a menu that stays is found paused), and the request is the
//!   resume's `realtime_unconfirmed`.
//! - g: the input refused before anything was sent: the battle is paused again, and the request is
//!   `realtime_not_pressed` (`agent`, `input_refused`) with the refusal its `caused_by`.
//! - h: the input that fails at its device, whether the failure passes or is fatal for its work (as
//!   every one of an emulator's input is): `uncertain`, `realtime_unconfirmed` (`agent`) with the
//!   failure its `caused_by`, nothing pressed after it; the Runtime runs on and pauses the battle at
//!   the next request.
//! - i: the battle not paused again: the input is `sent`, and the request is the pause's
//!   `realtime_unconfirmed`, or, where the pause could not be judged (a capture that failed, fatal or
//!   not), the input's own.
//! - j: the time the battle runs on, from 0 to 10 000 ms, one more refused, as an input of another
//!   kind is.
//! - k: the input waits for the set's countdown, this request's resume's or an earlier one's.
//! - l: under a normal takeover, or under none, the press is refused at once, nothing captured.
//! - m: a point outside the frame that showed the battle: refused before it is sent, as in g, and the
//!   battle is paused again; the frame's last pixel is taken.
//! - n: the takeover gone before the input: it is not sent, `realtime_not_pressed` (`agent`) with
//!   `realtime_hold_missing` its `caused_by`, nothing pressed after it; gone right after the input, it
//!   is `sent`.
//! - o: another page after the resume's press: the input is not sent and the request completes,
//!   `resumed` `not_in_battle`; a battle that shows after that page is paused, also where the pause menu
//!   flashes once more between the two, and a page that stays is not in battle once the entry's time
//!   passed.
//! - p: a terminal record that cannot be written: what became of the input stays on the answer; a
//!   press that pressed nothing, and another action, fail with that failure and no answer.
//! - q: the capture after the resume's press fails, fatal or not: the input is not sent, the battle is
//!   paused again, and the request is the resume's `realtime_unconfirmed`.
//!
//! Every path ends with the device's lease let go. Every game, server, package, page and target is
//! made up.

use super::gate_369_s6c::of_request;
use super::gate_realtime_s2::{
    A, HOLD, MINUTE_MS, Realtime, answered, assert_refused, control, value,
};
use super::gate_realtime_s3::{
    PAUSE_TAP, RESUME_TAP, Screen, act, assert_let_go, assert_own_failure, declared,
    fail_capture_ahead, fell_short, field, inputs, judgement, one_set, pause_box, show,
};
use super::*;
use crate::codes::RealtimeCode;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::{
    RealtimeAction, RealtimeAgentPress, RealtimeControlAnswer, RealtimeEvidence, RealtimeJudgement,
    RealtimeLimit, RealtimeShortfall, RealtimeVerdict,
};
use serde_json::json;

/// The agent's own tap.
const TAP: InputAction = InputAction::Tap { x: 5, y: 4 };

/// The agent's `input`, the battle then running `run_ms` more.
fn press(input: InputAction, run_ms: u64) -> RealtimeAction {
    RealtimeAction::Press { input, run_ms }
}

/// A paused battle that runs once it is resumed, runs on after the agent's input and is paused by
/// the input after it.
fn fight(_capture: usize, inputs: usize) -> Vec<&'static str> {
    match inputs {
        1 | 2 => vec!["battle_field"],
        _ => vec!["battle_paused"],
    }
}

/// A paused battle that runs once it is resumed and is paused by the input after it: the agent's own
/// never lands.
fn fight_without_the_agent(_capture: usize, inputs: usize) -> Vec<&'static str> {
    match inputs {
        1 => vec!["battle_field"],
        _ => vec!["battle_paused"],
    }
}

/// The judgement of the resume of `answer`'s press.
#[track_caller]
fn resumed(answer: &RealtimeControlAnswer) -> &RealtimeJudgement {
    answer.resumed.as_deref().expect("the press's resume")
}

/// The codes `receipt`'s outcome was caused by.
pub(super) fn causes(receipt: &RuntimeReceipt) -> Vec<String> {
    receipt
        .outcome()
        .causes()
        .iter()
        .map(|link| link.outcome().code().as_str().to_owned())
        .collect()
}

/// What makes the failure of a device.
type Failure = fn() -> DeviceError;

/// `then` runs while the `ahead`-th capture of A from now is taken.
pub(super) fn at_capture(held: &Realtime, ahead: usize, then: impl Fn() + Send + Sync + 'static) {
    let state = &held.states[A];
    let at = state.capture_count.load(Ordering::Acquire) + ahead;
    let mut script = state.pixel_script.lock().expect("pixel script");
    let shown = script.clone().expect("A's screens are scripted");
    *script = Some(Arc::new(
        move |capture: usize, inputs: usize| -> Vec<(usize, [u8; 3])> {
            if capture == at {
                then();
            }
            shown(capture, inputs)
        },
    ));
}

/// After the `ahead`-th capture of A from now, the next input its device takes fails with what
/// `error` makes, once.
fn fail_input_after_capture(held: &Realtime, ahead: usize, error: Failure) {
    let armed = Arc::downgrade(&held.states[A]);
    at_capture(held, ahead, move || {
        if let Some(state) = armed.upgrade() {
            *state.input_error_once.lock().expect("one-shot input error") = Some(error());
        }
    });
}

/// The capture of A after the `ahead - 1` next ones fails, once: `fatal` for its work, as an
/// emulator's fails, or passing.
pub(super) fn fail_capture(held: &Realtime, ahead: usize, fatal: bool) {
    fail_capture_ahead(held, ahead);
    held.states[A]
        .transient_capture_failure
        .store(!fatal, Ordering::Release);
}

#[test]
fn realtime_press_a_a_paused_battle_is_resumed_pressed_and_paused_under_one_lease() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, fight);
    let before = held.states[A].capture_count.load(Ordering::Acquire);
    let request = Realtime::request(control(A, HOLD, press(TAP, 0)));
    let receipt = held.submit(&request);
    assert!(receipt.terminal().is_some(), "{receipt:?}");
    let answer = answered(&receipt);
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::Sent));
    assert_eq!(resumed(&answer).verdict, Some(RealtimeVerdict::Resumed));
    assert_eq!(resumed(&answer).presses, 1);
    assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Paused));
    assert_eq!(judgement(&answer).presses, 1);
    assert_eq!(inputs(&held), [RESUME_TAP, TAP, PAUSE_TAP]);
    // The resume on the first frame, the agent's tap on the second, which showed the battle, with no
    // capture between, the pause on the third.
    let sent_after = held.states[A]
        .inputs_completed
        .lock()
        .expect("completed inputs")
        .iter()
        .map(|(_, captures)| captures - before)
        .collect::<Vec<_>>();
    assert_eq!(sent_after, [1, 2, 3]);
    // The resume at 100 ms, the pause at 300.
    assert_eq!(answer.ran_ms, Some(200));
    let granted = of_request(&held.host, request.request_id())
        .iter()
        .filter(|event| event.event_type() == EventType::LeaseGranted)
        .count();
    assert_eq!(granted, 1, "one lease, taken once");
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_press_b_a_long_tap_a_swipe_and_a_key_go_as_they_were_given() {
    for input in [
        InputAction::LongTap {
            x: 5,
            y: 4,
            duration_ms: 700,
        },
        InputAction::Swipe {
            x1: 3,
            y1: 4,
            x2: 9,
            y2: 4,
            duration_ms: 300,
        },
        InputAction::Key {
            key: "back".to_owned(),
        },
    ] {
        let held = declared(&one_set(field(pause_box(), 1, 0)));
        show(&held, fight);
        let answer = answered(&act(&held, press(input.clone(), 0)));
        assert_eq!(answer.agent_press, Some(RealtimeAgentPress::Sent));
        assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Paused));
        assert_eq!(inputs(&held), [RESUME_TAP, input, PAUSE_TAP]);
        assert_let_go(&held);
        held.close();
    }
}

#[test]
fn realtime_press_c_a_battle_running_at_the_start_is_not_resumed() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, inputs| {
        if inputs < 2 {
            vec!["battle_field"]
        } else {
            vec!["battle_paused"]
        }
    });
    let answer = answered(&act(&held, press(TAP, 0)));
    assert_eq!(
        resumed(&answer).verdict,
        Some(RealtimeVerdict::AlreadyRunning)
    );
    assert_eq!(resumed(&answer).presses, 0);
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::Sent));
    assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Paused));
    assert_eq!(inputs(&held), [TAP, PAUSE_TAP]);
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_press_d_not_in_battle_presses_nothing_and_says_so() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, _| vec!["result"]);
    let answer = answered(&act(&held, press(TAP, 0)));
    assert_eq!(resumed(&answer).verdict, Some(RealtimeVerdict::NotInBattle));
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::NotSent));
    assert_eq!(answer.judgement, None);
    assert_eq!(answer.ran_ms, None);
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_press_e_a_resume_that_is_not_pressed_sends_nothing() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, _| Vec::new());
    let receipt = act(&held, press(TAP, 0));
    let answer = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
    assert_eq!(
        resumed(&answer).shortfall,
        Some(RealtimeShortfall::NotPressed {
            evidence: RealtimeEvidence::Unrecognized,
            limit: Some(RealtimeLimit::Settle),
        })
    );
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::NotSent));
    assert_eq!(answer.judgement, None);
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("resume")));
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_press_f_a_resume_that_is_not_confirmed_sends_nothing_and_is_paused_again() {
    // The battle shows only after the resume's 1500 ms: never seen running in time, it is paused as
    // soon as it is.
    let late: Screen = |capture, inputs| match inputs {
        0 => vec!["battle_paused"],
        1 if capture < 20 => Vec::new(),
        1 => vec!["battle_field"],
        _ => vec!["battle_paused"],
    };
    // The pause menu stays: the resume did not take.
    let stays: Screen = |_, _| vec!["battle_paused"];
    for (screen, paused, sent) in [
        (late, RealtimeVerdict::Paused, vec![RESUME_TAP, PAUSE_TAP]),
        (stays, RealtimeVerdict::AlreadyPaused, vec![RESUME_TAP]),
    ] {
        let held = declared(&one_set(field(pause_box(), 1, 0)));
        show(&held, screen);
        let receipt = act(&held, press(TAP, 0));
        let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
        assert_eq!(
            resumed(&answer).shortfall,
            Some(RealtimeShortfall::Unconfirmed {
                limit: Some(RealtimeLimit::Confirm)
            })
        );
        assert_eq!(answer.agent_press, Some(RealtimeAgentPress::NotSent));
        assert_eq!(judgement(&answer).verdict, Some(paused));
        assert_eq!(value(&receipt, "realtime_press"), Some(json!("resume")));
        assert_eq!(value(&receipt, "presses"), Some(json!(1)));
        assert_eq!(inputs(&held), sent, "the agent's input is not among them");
        assert_let_go(&held);
        held.close();
    }
}

#[test]
fn realtime_press_g_an_input_refused_unsent_is_not_pressed_and_the_battle_is_paused_again() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, fight_without_the_agent);
    // The second capture shows the battle resumed; the agent's input comes next, and its backend
    // refuses it before it sends anything.
    fail_input_after_capture(&held, 2, || {
        DeviceError::fatal("neutral input it does not perform").with_input_unsupported()
    });
    let receipt = act(&held, press(TAP, 0));
    let answer = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
    assert_eq!(resumed(&answer).verdict, Some(RealtimeVerdict::Resumed));
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::NotSent));
    assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Paused));
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("agent")));
    assert_eq!(
        value(&receipt, "realtime_evidence"),
        Some(json!("input_refused"))
    );
    assert_eq!(value(&receipt, "realtime_set"), Some(json!("field")));
    assert!(
        causes(&receipt).contains(&"nemu_input_capability_unsupported".to_owned()),
        "caused by the refusal: {receipt:?}"
    );
    // The backend was asked for the three; two of them were performed.
    assert_eq!(inputs(&held), [RESUME_TAP, TAP, PAUSE_TAP]);
    assert_eq!(held.states[A].input_count.load(Ordering::Acquire), 2);
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_press_h_an_input_that_fails_at_its_device_is_uncertain_and_nothing_follows() {
    let failures: [Failure; 2] = [
        || DeviceError::transient("injected input failure"),
        || DeviceError::fatal("injected input failure"),
    ];
    for failure in failures {
        let held = declared(&one_set(field(pause_box(), 1, 0)));
        show(&held, fight_without_the_agent);
        fail_input_after_capture(&held, 2, failure);
        let receipt = act(&held, press(TAP, 0));
        let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
        assert_eq!(resumed(&answer).verdict, Some(RealtimeVerdict::Resumed));
        assert_eq!(answer.agent_press, Some(RealtimeAgentPress::Uncertain));
        assert_eq!(answer.judgement, None);
        assert_eq!(answer.ran_ms, None);
        assert_eq!(value(&receipt, "realtime_press"), Some(json!("agent")));
        assert_eq!(value(&receipt, "presses"), Some(json!(0)));
        assert!(!causes(&receipt).is_empty(), "the failure: {receipt:?}");
        assert_eq!(inputs(&held), [RESUME_TAP, TAP], "nothing after it");
        assert_let_go(&held);
        // The Runtime runs on: the next request pauses the battle the failure left running.
        let answer = answered(&act(&held, RealtimeAction::AfterPress));
        assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Paused));
        assert_eq!(inputs(&held), [RESUME_TAP, TAP, PAUSE_TAP]);
        assert_let_go(&held);
        held.close();
    }
}

#[test]
fn realtime_press_i_a_battle_that_is_not_paused_again_says_the_input_was_sent() {
    // The battle runs on whatever is pressed: the pause's own shortfall.
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, inputs| {
        if inputs == 0 {
            vec!["battle_paused"]
        } else {
            vec!["battle_field"]
        }
    });
    let receipt = act(&held, press(TAP, 0));
    let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::Sent));
    assert_eq!(resumed(&answer).verdict, Some(RealtimeVerdict::Resumed));
    assert_eq!(
        judgement(&answer).shortfall,
        Some(RealtimeShortfall::Unconfirmed {
            limit: Some(RealtimeLimit::Confirm)
        })
    );
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("pause")));
    assert_eq!(inputs(&held), [RESUME_TAP, TAP, PAUSE_TAP]);
    assert_let_go(&held);
    held.close();
    // The capture after the agent's input fails, passing or fatal: no pause was judged, and the
    // input's sending is not lost.
    for fatal in [false, true] {
        let held = declared(&one_set(field(pause_box(), 1, 0)));
        fail_capture(&held, 1, false);
        let own = assert_own_failure(&act(&held, RealtimeAction::AfterPress));
        show(&held, fight);
        fail_capture(&held, 3, fatal);
        let receipt = act(&held, press(TAP, 0));
        let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
        assert_eq!(answer.agent_press, Some(RealtimeAgentPress::Sent));
        assert_eq!(answer.judgement, None);
        assert_eq!(answer.ran_ms, None);
        assert_eq!(value(&receipt, "realtime_press"), Some(json!("agent")));
        assert_eq!(value(&receipt, "presses"), Some(json!(1)));
        assert!(
            causes(&receipt).contains(&own),
            "caused by {own}: {receipt:?}"
        );
        assert_eq!(inputs(&held), [RESUME_TAP, TAP]);
        assert_let_go(&held);
        held.close();
    }
}

#[test]
fn realtime_press_j_the_battle_runs_on_for_the_time_asked_within_its_bounds() {
    // The input returned at 200 ms, 100 after the resume; the pause's press lands the time asked
    // after it, or as soon as one frame was read.
    for (run_ms, ran_ms) in [(0, 200), (1_000, 1_100), (10_000, 10_100)] {
        let held = declared(&one_set(field(pause_box(), 1, 0)));
        show(&held, fight);
        let answer = answered(&act(&held, press(TAP, run_ms)));
        assert_eq!(answer.ran_ms, Some(ran_ms), "{run_ms}");
        assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Paused));
        assert_eq!(inputs(&held), [RESUME_TAP, TAP, PAUSE_TAP], "{run_ms}");
        assert_let_go(&held);
        held.close();
    }
    // One more, and an input a press does not take, are refused by the request's own check, sent as
    // a client that skipped it would send them.
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    for action in [
        press(TAP, 10_001),
        press(
            InputAction::Text {
                text: "neutral".to_owned(),
            },
            0,
        ),
    ] {
        let sent = serde_json::to_value(control(A, HOLD, action)).expect("operation JSON");
        assert_refused(&held.send_wire(sent), "invalid_realtime_control");
    }
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    held.close();
}

#[test]
fn realtime_press_k_the_input_waits_for_the_countdown_of_the_last_resume() {
    // This request's resume at 100 ms, the battle seen at 200, its countdown over at 400: the input
    // goes then, and the pause lands one frame later.
    let held = declared(&one_set(field(pause_box(), 1, 300)));
    show(&held, fight);
    let before = held.now();
    let answer = answered(&act(&held, press(TAP, 0)));
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::Sent));
    assert_eq!(answer.ran_ms, Some(100));
    assert!(held.now() - before >= 600, "the countdown was waited out");
    assert_eq!(inputs(&held), [RESUME_TAP, TAP, PAUSE_TAP]);
    assert_let_go(&held);
    held.close();
    // An earlier request's resume at 100 ms, its countdown over at 1100: the battle is found running
    // at 300, and the input still waits.
    let held = declared(&one_set(field(pause_box(), 1, 1_000)));
    show(&held, fight);
    let answer = answered(&act(&held, RealtimeAction::Resume));
    assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Resumed));
    let before = held.now();
    let answer = answered(&act(&held, press(TAP, 0)));
    assert_eq!(
        resumed(&answer).verdict,
        Some(RealtimeVerdict::AlreadyRunning)
    );
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::Sent));
    assert_eq!(answer.ran_ms, Some(100));
    assert!(held.now() - before >= 1_100, "the countdown was waited out");
    assert_eq!(inputs(&held), [RESUME_TAP, TAP, PAUSE_TAP]);
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_press_l_under_a_normal_takeover_or_none_it_is_refused_at_once() {
    let held = Realtime::start();
    let captures = held.states[A].capture_count.load(Ordering::Acquire);
    // Nobody took A over.
    let refused = act(&held, press(TAP, 0));
    assert_refused(&refused, RealtimeCode::HoldMissing.as_str());
    // Taken over, and not declared realtime.
    held.hold(A, held.now() + 10 * MINUTE_MS);
    let refused = act(&held, press(TAP, 0));
    assert_refused(&refused, SharedCode::RealtimeNotDeclared.as_str());
    assert_eq!(value(&refused, "alias"), Some(json!(A)));
    assert_eq!(value(&refused, "hold_reason"), Some(json!(HOLD)));
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_eq!(
        held.states[A].capture_count.load(Ordering::Acquire),
        captures,
        "no frame is captured"
    );
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_press_m_a_point_outside_the_frame_is_refused_unsent_and_the_battle_is_paused_again() {
    // The frames are 16 by 9.
    for input in [
        InputAction::Tap { x: 16, y: 4 },
        InputAction::Tap { x: 5, y: 9 },
        InputAction::LongTap {
            x: 40,
            y: 4,
            duration_ms: 700,
        },
        InputAction::Swipe {
            x1: 3,
            y1: 4,
            x2: 16,
            y2: 4,
            duration_ms: 300,
        },
    ] {
        let held = declared(&one_set(field(pause_box(), 1, 0)));
        show(&held, fight_without_the_agent);
        let receipt = act(&held, press(input.clone(), 0));
        let answer = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
        assert_eq!(resumed(&answer).verdict, Some(RealtimeVerdict::Resumed));
        assert_eq!(answer.agent_press, Some(RealtimeAgentPress::NotSent));
        assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Paused));
        assert_eq!(value(&receipt, "realtime_press"), Some(json!("agent")));
        assert_eq!(
            value(&receipt, "realtime_evidence"),
            Some(json!("input_refused"))
        );
        assert_eq!(causes(&receipt), ["invalid_input_coordinate"], "{input:?}");
        assert_eq!(
            inputs(&held),
            [RESUME_TAP, PAUSE_TAP],
            "the device was not asked for {input:?}"
        );
        assert_let_go(&held);
        held.close();
    }
    let corner = InputAction::Tap { x: 15, y: 8 };
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, fight);
    let answer = answered(&act(&held, press(corner.clone(), 0)));
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::Sent));
    assert_eq!(inputs(&held), [RESUME_TAP, corner, PAUSE_TAP]);
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_press_n_a_takeover_gone_before_the_input_sends_nothing_and_one_gone_after_it_says_sent()
{
    // The second capture shows the battle resumed, its countdown of 300 ms not over: the takeover
    // ends there, before the input.
    let held = declared(&one_set(field(pause_box(), 1, 300)));
    show(&held, fight);
    let lift = held.host.pause_lift_for_test(A).expect("the pause's lift");
    at_capture(&held, 2, lift);
    let receipt = act(&held, press(TAP, 0));
    let answer = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
    assert_eq!(resumed(&answer).verdict, Some(RealtimeVerdict::Resumed));
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::NotSent));
    assert_eq!(answer.judgement, None);
    assert_eq!(answer.ran_ms, None);
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("agent")));
    assert_eq!(
        value(&receipt, "realtime_evidence"),
        Some(json!("input_refused"))
    );
    assert_eq!(causes(&receipt), [RealtimeCode::HoldMissing.as_str()]);
    assert_eq!(inputs(&held), [RESUME_TAP], "nothing under no takeover");
    assert_let_go(&held);
    held.close();
    // It ends while the first frame after the input is taken: the pause is not pressed, and the
    // input's sending is not lost.
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, fight);
    let lift = held.host.pause_lift_for_test(A).expect("the pause's lift");
    at_capture(&held, 3, lift);
    let receipt = act(&held, press(TAP, 0));
    let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::Sent));
    assert_eq!(answer.judgement, None);
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("agent")));
    assert_eq!(value(&receipt, "presses"), Some(json!(1)));
    assert_eq!(causes(&receipt), [RealtimeCode::HoldMissing.as_str()]);
    assert_eq!(inputs(&held), [RESUME_TAP, TAP]);
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_press_o_another_page_after_the_resume_sends_nothing_and_a_battle_after_it_is_paused() {
    // That page stands between the resume and the battle.
    let between: Screen = |capture, inputs| match inputs {
        0 => vec!["battle_paused"],
        1 if capture < 6 => vec!["result"],
        1 => vec!["battle_field"],
        _ => vec!["battle_paused"],
    };
    // The pause menu flashes once more after that page, before the battle: the battle runs all the
    // same, so that frame is no paused battle (the review of the first slice, J1).
    let flashes: Screen = |capture, inputs| match inputs {
        0 => vec!["battle_paused"],
        1 if capture < 3 => vec!["result"],
        1 if capture < 5 => vec!["battle_paused"],
        1 => vec!["battle_field"],
        _ => vec!["battle_paused"],
    };
    // It stays: the battle is over.
    let over: Screen = |_, inputs| match inputs {
        0 => vec!["battle_paused"],
        _ => vec!["result"],
    };
    for (screen, paused, sent) in [
        (
            between,
            RealtimeVerdict::Paused,
            vec![RESUME_TAP, PAUSE_TAP],
        ),
        (
            flashes,
            RealtimeVerdict::Paused,
            vec![RESUME_TAP, PAUSE_TAP],
        ),
        (over, RealtimeVerdict::NotInBattle, vec![RESUME_TAP]),
    ] {
        let held = declared(&one_set(field(pause_box(), 1, 0)));
        show(&held, screen);
        let answer = answered(&act(&held, press(TAP, 0)));
        assert_eq!(resumed(&answer).verdict, Some(RealtimeVerdict::NotInBattle));
        assert_eq!(resumed(&answer).presses, 1);
        assert_eq!(answer.agent_press, Some(RealtimeAgentPress::NotSent));
        assert_eq!(judgement(&answer).verdict, Some(paused));
        assert!(judgement(&answer).captures > 1, "looked on: {answer:?}");
        assert_eq!(inputs(&held), sent, "the agent's input is not among them");
        assert_let_go(&held);
        held.close();
    }
}

/// The answer of a press whose terminal record was not written: Failed with `code`, the answer on it
/// and no record.
#[track_caller]
fn fell_short_unrecorded(receipt: &RuntimeReceipt, code: &str) -> RealtimeControlAnswer {
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert_eq!(receipt.outcome().code().as_str(), code, "{receipt:?}");
    assert!(receipt.terminal().is_none(), "{receipt:?}");
    let Some(RuntimeResult::RealtimeControlled { answer }) = receipt.result() else {
        panic!("the answer on the failed receipt: {receipt:?}");
    };
    (**answer).clone()
}

#[test]
fn realtime_press_p_a_terminal_record_that_is_not_written_keeps_what_became_of_the_input() {
    let refused = SharedCode::CapacityAdmissionRefused.as_str();
    // Sent, and the battle paused: the pause was the last press, ended unconfirmed by that failure.
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, fight);
    held.host
        .refuse_realtime_record_for_test()
        .expect("the record's refusal");
    let receipt = act(&held, press(TAP, 0));
    let answer = fell_short_unrecorded(&receipt, RealtimeCode::Unconfirmed.as_str());
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::Sent));
    assert_eq!(
        judgement(&answer).shortfall,
        Some(RealtimeShortfall::Unconfirmed { limit: None })
    );
    assert_eq!(judgement(&answer).presses, 1);
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("pause")));
    assert_eq!(causes(&receipt), [refused]);
    assert_eq!(inputs(&held), [RESUME_TAP, TAP, PAUSE_TAP]);
    assert_let_go(&held);
    held.close();
    // Not sent: the input's own shortfall stays, that failure beside its cause.
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, fight_without_the_agent);
    held.host
        .refuse_realtime_record_for_test()
        .expect("the record's refusal");
    let outside = InputAction::Tap { x: 16, y: 4 };
    let receipt = act(&held, press(outside, 0));
    let answer = fell_short_unrecorded(&receipt, RealtimeCode::NotPressed.as_str());
    assert_eq!(answer.agent_press, Some(RealtimeAgentPress::NotSent));
    assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Paused));
    assert_eq!(causes(&receipt), ["invalid_input_coordinate", refused]);
    held.close();
    // Nothing pressed, and an action that is no press: that failure itself, Failed, no answer.
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, _| vec!["result"]);
    for action in [press(TAP, 0), RealtimeAction::AfterPress] {
        held.host
            .refuse_realtime_record_for_test()
            .expect("the record's refusal");
        let receipt = act(&held, action);
        assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
        assert_eq!(assert_own_failure(&receipt), refused);
    }
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_press_q_a_capture_that_fails_after_the_resume_sends_nothing_and_the_battle_is_paused_again()
 {
    for fatal in [false, true] {
        let held = declared(&one_set(field(pause_box(), 1, 0)));
        show(&held, fight_without_the_agent);
        fail_capture(&held, 2, fatal);
        let receipt = act(&held, press(TAP, 0));
        let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
        assert_eq!(
            resumed(&answer).shortfall,
            Some(RealtimeShortfall::Unconfirmed { limit: None })
        );
        assert_eq!(answer.agent_press, Some(RealtimeAgentPress::NotSent));
        assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Paused));
        assert_eq!(value(&receipt, "realtime_press"), Some(json!("resume")));
        assert_eq!(value(&receipt, "presses"), Some(json!(1)));
        assert!(!causes(&receipt).is_empty(), "the failure: {receipt:?}");
        assert_eq!(inputs(&held), [RESUME_TAP, PAUSE_TAP]);
        assert_let_go(&held);
        held.close();
    }
}
