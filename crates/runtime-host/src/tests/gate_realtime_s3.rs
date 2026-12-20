// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S3 (`runtime-client` 33; the owner's direction that a realtime takeover pauses the
//! battle after every press; the coordinator's rulings of 12-20, items 1, 2, 5, 7, 9, 10 and 13;
//! contracts/runtime-interface.md, `RealtimeControl`), through the host's own request entry on the
//! harness of `gate_realtime_s2`: A held by a tool's hold and declared realtime over a
//! `recognize_only` package whose pages are told by the colour of the frame's first pixel (the set
//! `field`: `battle_field`, `battle_paused`; another page `result`) or second (the set `boss` of
//! the two-set package). Each capture takes 100 ms on the manual Runtime clock (the frame script
//! moves it); nothing sleeps. The set `field` pauses with the box (0, 0, 4, 4), a tap at (2, 2),
//! and resumes with the box (8, 0, 4, 4), a tap at (10, 2); its entry settles within 2000 ms, it
//! confirms within 1500 ms and presses again no sooner than 800 ms after its last press.
//!
//! - a: declaring realtime judges at once (item 2); on a screen that shows no page nothing is
//!   pressed, the frames read until the entry's time passed, and the declaration stands.
//! - b: a paused page: `already_paused`, nothing pressed.
//! - c: a battle page: the pause pressed once on its frame, then its paused page: `paused`.
//! - d: a battle page that stays: `realtime_unconfirmed` (failed, the answer on the receipt) with
//!   the set's two presses at most, the second only on a frame begun 800 ms after the first.
//! - e: no page: `realtime_not_pressed` (`unrecognized`), nothing pressed (item 7).
//! - f: a battle page on which the pause's target does not resolve: `target_missing`, nothing.
//! - g: pages of two sets at once: `ambiguous`, nothing pressed.
//! - h: another page of the package: `not_in_battle`, nothing pressed.
//! - i: another page right after the pause: `not_in_battle` with its one press.
//! - j: a resume's verdicts `resumed`, `already_running`, `not_in_battle`, its
//!   `realtime_not_pressed` and its `realtime_unconfirmed`.
//! - k: a step lets the battle run exactly its time on the manual clock (its pause's first frame
//!   begun early by the time a frame took, item 5), the resume's countdown counted, and from a
//!   battle already running.
//! - l: a step whose battle ended meanwhile is `not_in_battle`; one whose resume did not take is
//!   the resume's `realtime_unconfirmed`.
//! - m: a failed capture and a failed input end the request with their own codes (after the
//!   capture the lease let go and A judged again at once), the Runtime running and another
//!   application served.
//!
//! Every path ends with the device's lease let go. Every game, server, package, page and target is
//! made up.

use super::gate_realtime_s2::{
    A, C, DUEL_PACK, HOLD, MINUTE_MS, REALTIME_PACK, Realtime, SERVER, answered, declaration,
    declare, entry, mark, normal, value,
};
use super::*;
use crate::codes::RealtimeCode;
use actingcommand_contract::{
    RealtimeAction, RealtimeControlAnswer, RealtimeEvidence, RealtimeJudgement, RealtimeMode,
    RealtimePress, RealtimeShortfall, RealtimeVerdict,
};
use serde_json::{Value, json};

/// What one capture takes on the manual Runtime clock.
const CAPTURE_MS: u64 = 100;
/// A pixel that tells no page.
const BLANK: [u8; 3] = [0, 0, 0];
/// The set `field`'s pause tap and resume tap.
const PAUSE_TAP: InputAction = InputAction::Tap { x: 2, y: 2 };
const RESUME_TAP: InputAction = InputAction::Tap { x: 10, y: 2 };
/// A step's time.
const STEP_MS: u64 = 1_000;

/// The pause click of the set `field`: the box (0, 0, 4, 4).
fn pause_box() -> Value {
    json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4})
}

/// The set `field` of the package's first pixel, pausing with `pause`, pressing at most
/// `max_presses` times, its resume's countdown `resume_lead_ms`.
fn field(pause: Value, max_presses: u64, resume_lead_ms: u64) -> Value {
    json!({
        "id": "field",
        "battle_pages": ["battle_field"],
        "paused_pages": ["battle_paused"],
        "pause": pause,
        "resume": {"kind": "rect", "x": 8, "y": 0, "width": 4, "height": 4},
        "confirm_within_ms": 1500,
        "max_presses": max_presses,
        "repress_after_ms": 800,
        "resume_lead_ms": resume_lead_ms,
        "operable_while_paused": false
    })
}

/// A `realtime.json` whose entry of A's server names the one-set package with `set`.
fn one_set(set: Value) -> Value {
    declaration(vec![entry(SERVER, REALTIME_PACK, set)])
}

/// A `realtime.json` whose entry of A's server names the two-set package: `field` and `boss`, the
/// second pixel's.
fn two_sets() -> Value {
    declaration(vec![json!({
        "server": SERVER,
        "package_id": DUEL_PACK,
        "settle_within_ms": 2000,
        "sets": [
            field(pause_box(), 1, 0),
            {
                "id": "boss",
                "battle_pages": ["boss_field"],
                "paused_pages": ["boss_paused"],
                "pause": {"kind": "rect", "x": 0, "y": 4, "width": 4, "height": 4},
                "resume": {"kind": "rect", "x": 8, "y": 4, "width": 4, "height": 4},
                "confirm_within_ms": 1500,
                "max_presses": 1,
                "repress_after_ms": 800,
                "resume_lead_ms": 0,
                "operable_while_paused": true
            }
        ]
    })])
}

/// The harness with `file` as the game root's declaration, A held by a tool's hold and declared
/// realtime on the harness's screen (`result`: judged at once, nothing pressed).
fn declared(file: &Value) -> Realtime {
    let held = Realtime::start();
    held.declare_file(file);
    held.hold(A, held.now() + 10 * MINUTE_MS);
    let declared = answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    assert_eq!(declared.mode, RealtimeMode::Realtime);
    held
}

/// The pages A's `n`-th capture from now shows after `i` inputs from now.
type Screen = fn(usize, usize) -> Vec<&'static str>;

/// A's frames from now on: its `n`-th capture from now after `i` inputs from now shows the pages
/// `pages(n, i)` and nothing else in the two marking pixels; each capture moves the manual clock
/// [`CAPTURE_MS`].
fn show(held: &Realtime, pages: Screen) {
    let state = &held.states[A];
    let captures = state.capture_count.load(Ordering::Acquire);
    let inputs = state.input_count.load(Ordering::Acquire);
    let clock = Arc::clone(&held.clock);
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |capture: usize, input: usize| -> Vec<(usize, [u8; 3])> {
            clock.advance(CAPTURE_MS);
            let mut pixels = vec![(0, BLANK), (1, BLANK)];
            pixels.extend(
                pages(
                    capture.saturating_sub(captures),
                    input.saturating_sub(inputs),
                )
                .into_iter()
                .map(mark),
            );
            pixels
        },
    ));
}

/// Every input A's device took.
fn inputs(held: &Realtime) -> Vec<InputAction> {
    held.states[A]
        .input_actions
        .lock()
        .expect("input actions")
        .clone()
}

/// `action` on A under its hold.
fn act(held: &Realtime, action: RealtimeAction) -> RuntimeReceipt {
    held.control(A, HOLD, action)
}

/// The judgement of `answer`.
#[track_caller]
fn judgement(answer: &RealtimeControlAnswer) -> &RealtimeJudgement {
    answer.judgement.as_deref().expect("a judgement")
}

/// The answer of a receipt the judgement failed: Failed with `code`, the answer on it, the
/// request's terminal record written.
#[track_caller]
fn fell_short(receipt: &RuntimeReceipt, code: &str) -> RealtimeControlAnswer {
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    assert_eq!(receipt.outcome().code().as_str(), code, "{receipt:?}");
    assert!(receipt.terminal().is_some(), "{receipt:?}");
    let Some(RuntimeResult::RealtimeControlled { answer }) = receipt.result() else {
        panic!("the answer on the failed receipt: {receipt:?}");
    };
    assert!(answer.fell_short(), "{answer:?}");
    (**answer).clone()
}

/// The device's lease is let go: no claim holds A's device or waits on it.
#[track_caller]
fn assert_let_go(held: &Realtime) {
    let (holder, waiting) = held
        .host
        .instance_claims_for_test(A)
        .expect("the device's claims");
    assert!(
        holder.is_none() && waiting.is_empty(),
        "the lease is let go: {holder:?} {waiting:?}"
    );
}

/// The pages of each frame of `judged`, each frame's sorted.
fn pages(judged: &RealtimeJudgement) -> Vec<Vec<String>> {
    judged
        .frames
        .iter()
        .map(|frame| {
            let mut pages = frame.pages.clone();
            pages.sort();
            pages
        })
        .collect()
}

// ---- The tests.

#[test]
fn realtime_s3_a_a_declaration_is_judged_at_once_and_stands_on_a_screen_it_does_not_know() {
    let held = Realtime::start();
    held.declare_file(&one_set(field(pause_box(), 1, 0)));
    held.hold(A, held.now() + 10 * MINUTE_MS);
    show(&held, |_, _| Vec::new());
    let declared = answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    assert!(declared.declaration.is_some(), "{declared:?}");
    let judged = judgement(&declared);
    assert_eq!(judged.press, RealtimePress::Pause);
    assert_eq!(judged.verdict, None);
    assert_eq!(
        judged.shortfall,
        Some(RealtimeShortfall::NotPressed {
            evidence: RealtimeEvidence::Unrecognized
        })
    );
    assert_eq!(judged.presses, 0);
    // Frame after frame, the first at once, until the entry's 2000 ms passed.
    assert!(judged.waited_ms >= 2000, "{judged:?}");
    assert!(judged.frames.len() >= 2, "{judged:?}");
    assert!(
        judged
            .frames
            .iter()
            .all(|frame| frame.complete && frame.pages.is_empty() && frame.at_ms < 2000),
        "{judged:?}"
    );
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_eq!(
        held.rows().map(|rows| rows.len()),
        Some(1),
        "the declaration stands"
    );
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_b_a_paused_page_presses_nothing() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, _| vec!["battle_paused"]);
    let answer = answered(&act(&held, RealtimeAction::AfterPress));
    let judged = judgement(&answer);
    assert_eq!(judged.verdict, Some(RealtimeVerdict::AlreadyPaused));
    assert_eq!(judged.set_id.as_deref(), Some("field"));
    assert_eq!(judged.operable_while_paused, Some(false));
    assert_eq!(judged.presses, 0);
    assert_eq!(pages(judged), [vec!["battle_paused".to_owned()]]);
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_c_a_battle_is_paused_by_one_press_and_confirmed() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, inputs| {
        if inputs == 0 {
            vec!["battle_field"]
        } else {
            vec!["battle_paused"]
        }
    });
    let receipt = act(&held, RealtimeAction::AfterPress);
    assert!(receipt.terminal().is_some(), "{receipt:?}");
    let answer = answered(&receipt);
    let judged = judgement(&answer);
    assert_eq!(judged.verdict, Some(RealtimeVerdict::Paused));
    assert_eq!(judged.set_id.as_deref(), Some("field"));
    assert_eq!(judged.presses, 1);
    assert_eq!(
        pages(judged),
        [
            vec!["battle_field".to_owned()],
            vec!["battle_paused".to_owned()]
        ]
    );
    assert_eq!(inputs(&held), [PAUSE_TAP]);
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_d_a_pause_that_does_not_take_is_unconfirmed_within_its_presses_and_never_early() {
    let held = declared(&one_set(field(pause_box(), 2, 0)));
    show(&held, |_, _| vec!["battle_field"]);
    let before = held.states[A].capture_count.load(Ordering::Acquire);
    let receipt = act(&held, RealtimeAction::AfterPress);
    let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
    let judged = judgement(&answer);
    assert_eq!(judged.shortfall, Some(RealtimeShortfall::Unconfirmed));
    assert_eq!(judged.presses, 2, "the set's max_presses, and no more");
    assert_eq!(inputs(&held), [PAUSE_TAP, PAUSE_TAP]);
    // The first press on the request's first frame (its input back at 100 ms); the second only on
    // the first frame begun 800 ms after it, the tenth (begun at 900 ms).
    let pressed_after = held.states[A]
        .inputs_completed
        .lock()
        .expect("completed inputs")
        .iter()
        .map(|(_, captures)| captures - before)
        .collect::<Vec<_>>();
    assert_eq!(pressed_after, [1, 10]);
    // Looked until 1500 ms after the last press.
    assert!(judged.waited_ms >= 2500, "{judged:?}");
    assert_eq!(value(&receipt, "alias"), Some(json!(A)));
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("pause")));
    assert_eq!(value(&receipt, "realtime_set"), Some(json!("field")));
    assert_eq!(value(&receipt, "presses"), Some(json!(2)));
    assert_eq!(
        value(&receipt, "captures"),
        Some(json!(judged.frames.len()))
    );
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_e_a_screen_that_shows_no_page_is_not_pressed() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, _| Vec::new());
    let receipt = act(&held, RealtimeAction::AfterPress);
    let answer = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
    let judged = judgement(&answer);
    assert_eq!(
        judged.shortfall,
        Some(RealtimeShortfall::NotPressed {
            evidence: RealtimeEvidence::Unrecognized
        }),
        "never read as not in battle"
    );
    assert_eq!(judged.presses, 0);
    assert!(judged.waited_ms >= 2000, "{judged:?}");
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("pause")));
    assert_eq!(
        value(&receipt, "realtime_evidence"),
        Some(json!("unrecognized"))
    );
    assert_eq!(
        value(&receipt, "captures"),
        Some(json!(judged.frames.len()))
    );
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_f_a_battle_whose_pause_target_does_not_resolve_is_not_pressed() {
    let pause = json!({"kind": "target", "target_id": "battle_paused_colour"});
    let held = declared(&one_set(field(pause, 1, 0)));
    show(&held, |_, _| vec!["battle_field"]);
    let receipt = act(&held, RealtimeAction::AfterPress);
    let answer = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
    let judged = judgement(&answer);
    assert_eq!(
        judged.shortfall,
        Some(RealtimeShortfall::NotPressed {
            evidence: RealtimeEvidence::TargetMissing
        })
    );
    assert_eq!(judged.set_id.as_deref(), Some("field"));
    assert_eq!(judged.presses, 0);
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_eq!(
        value(&receipt, "realtime_evidence"),
        Some(json!("target_missing"))
    );
    assert_eq!(value(&receipt, "realtime_set"), Some(json!("field")));
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_g_pages_of_two_sets_at_once_are_ambiguous_and_nothing_is_pressed() {
    let held = declared(&two_sets());
    let screens: [Screen; 2] = [
        |_, _| vec!["battle_field", "boss_field"],
        |_, _| vec!["battle_paused", "boss_paused"],
    ];
    for shown in screens {
        show(&held, shown);
        let receipt = act(&held, RealtimeAction::AfterPress);
        let answer = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
        let judged = judgement(&answer);
        assert_eq!(
            judged.shortfall,
            Some(RealtimeShortfall::NotPressed {
                evidence: RealtimeEvidence::Ambiguous
            })
        );
        assert_eq!(judged.frames.len(), 1, "decided on its first frame");
        assert_eq!(judged.frames[0].pages.len(), 2, "{judged:?}");
        assert_eq!(
            value(&receipt, "realtime_evidence"),
            Some(json!("ambiguous"))
        );
        assert_let_go(&held);
    }
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    held.close();
}

#[test]
fn realtime_s3_h_another_page_of_the_package_is_not_in_battle() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, _| vec!["result"]);
    let answer = answered(&act(&held, RealtimeAction::AfterPress));
    let judged = judgement(&answer);
    assert_eq!(judged.verdict, Some(RealtimeVerdict::NotInBattle));
    assert_eq!(judged.presses, 0);
    assert_eq!(pages(judged), [vec!["result".to_owned()]]);
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_i_another_page_right_after_the_pause_is_not_in_battle_with_its_press() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, inputs| {
        if inputs == 0 {
            vec!["battle_field"]
        } else {
            vec!["result"]
        }
    });
    let answer = answered(&act(&held, RealtimeAction::AfterPress));
    let judged = judgement(&answer);
    assert_eq!(judged.verdict, Some(RealtimeVerdict::NotInBattle));
    assert_eq!(judged.presses, 1);
    assert_eq!(inputs(&held), [PAUSE_TAP]);
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_j_a_resume_answers_each_verdict_and_fails_unpressed_or_unconfirmed() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    // Paused, then running once the resume was pressed.
    show(&held, |_, inputs| {
        if inputs == 0 {
            vec!["battle_paused"]
        } else {
            vec!["battle_field"]
        }
    });
    let answer = answered(&act(&held, RealtimeAction::Resume));
    let judged = judgement(&answer);
    assert_eq!(judged.press, RealtimePress::Resume);
    assert_eq!(judged.verdict, Some(RealtimeVerdict::Resumed));
    assert_eq!(judged.presses, 1);
    assert_eq!(inputs(&held), [RESUME_TAP]);
    // Running already, and another page: nothing pressed.
    let screens: [(Screen, RealtimeVerdict); 2] = [
        (|_, _| vec!["battle_field"], RealtimeVerdict::AlreadyRunning),
        (|_, _| vec!["result"], RealtimeVerdict::NotInBattle),
    ];
    for (shown, verdict) in screens {
        show(&held, shown);
        let answer = answered(&act(&held, RealtimeAction::Resume));
        assert_eq!(judgement(&answer).verdict, Some(verdict));
        assert_eq!(judgement(&answer).presses, 0);
    }
    // No page: not pressed.
    show(&held, |_, _| Vec::new());
    let receipt = act(&held, RealtimeAction::Resume);
    let answer = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
    assert_eq!(judgement(&answer).press, RealtimePress::Resume);
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("resume")));
    assert_eq!(inputs(&held), [RESUME_TAP], "nothing more is pressed");
    // Paused and staying paused: pressed once, not confirmed.
    show(&held, |_, _| vec!["battle_paused"]);
    let receipt = act(&held, RealtimeAction::Resume);
    let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
    assert_eq!(judgement(&answer).presses, 1);
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("resume")));
    assert_eq!(value(&receipt, "realtime_set"), Some(json!("field")));
    assert_eq!(inputs(&held), [RESUME_TAP, RESUME_TAP]);
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_k_a_step_lets_the_battle_run_its_time_its_countdown_counted() {
    // Paused; running once resumed; paused once the pause was pressed.
    let script: Screen = |_, inputs| match inputs {
        0 => vec!["battle_paused"],
        1 => vec!["battle_field"],
        _ => vec!["battle_paused"],
    };
    for lead in [0, 300] {
        let held = declared(&one_set(field(pause_box(), 1, lead)));
        show(&held, script);
        let before = held.now();
        let answer = answered(&act(&held, RealtimeAction::Step { run_ms: STEP_MS }));
        let elapsed = held.now() - before;
        let resumed = answer.resumed.as_deref().expect("the step's resume");
        assert_eq!(resumed.verdict, Some(RealtimeVerdict::Resumed), "{lead}");
        assert_eq!(resumed.presses, 1, "{lead}");
        let paused = judgement(&answer);
        assert_eq!(paused.verdict, Some(RealtimeVerdict::Paused), "{lead}");
        assert_eq!(paused.presses, 1, "{lead}");
        // The pause's first frame began one frame's time early, so its press landed at the step's
        // time after the resume's input and its countdown.
        assert_eq!(answer.ran_ms, Some(STEP_MS), "{lead}");
        assert!(elapsed >= lead + STEP_MS, "{lead}: {elapsed}");
        assert_eq!(inputs(&held), [RESUME_TAP, PAUSE_TAP], "{lead}");
        assert_let_go(&held);
        held.close();
    }
    // From a battle already running: nothing resumed, the time counted from the frame that found
    // it running.
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, inputs| {
        if inputs == 0 {
            vec!["battle_field"]
        } else {
            vec!["battle_paused"]
        }
    });
    let answer = answered(&act(&held, RealtimeAction::Step { run_ms: STEP_MS }));
    let resumed = answer.resumed.as_deref().expect("the step's resume");
    assert_eq!(resumed.verdict, Some(RealtimeVerdict::AlreadyRunning));
    assert_eq!(resumed.presses, 0);
    assert_eq!(judgement(&answer).verdict, Some(RealtimeVerdict::Paused));
    assert_eq!(answer.ran_ms, Some(STEP_MS));
    assert_eq!(inputs(&held), [PAUSE_TAP]);
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_l_a_step_ends_not_in_battle_or_on_a_resume_that_did_not_take() {
    // The battle ended during the step: no pause pressed.
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, inputs| {
        if inputs == 0 {
            vec!["battle_paused"]
        } else {
            vec!["result"]
        }
    });
    let answer = answered(&act(&held, RealtimeAction::Step { run_ms: STEP_MS }));
    let ended = judgement(&answer);
    assert_eq!(ended.verdict, Some(RealtimeVerdict::NotInBattle));
    assert_eq!(ended.presses, 0);
    assert_eq!(answer.ran_ms, Some(STEP_MS));
    assert_eq!(inputs(&held), [RESUME_TAP]);
    assert_let_go(&held);
    held.close();
    // The set's paused page still the screen after the resume: the resume did not take.
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, _| vec!["battle_paused"]);
    let receipt = act(&held, RealtimeAction::Step { run_ms: STEP_MS });
    let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
    let resumed = answer.resumed.as_deref().expect("the step's resume");
    assert_eq!(resumed.shortfall, Some(RealtimeShortfall::Unconfirmed));
    assert_eq!(resumed.presses, 1);
    assert_eq!(
        judgement(&answer).verdict,
        Some(RealtimeVerdict::AlreadyPaused)
    );
    assert_eq!(value(&receipt, "realtime_press"), Some(json!("resume")));
    assert_eq!(inputs(&held), [RESUME_TAP], "the pause is not pressed");
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_m_a_failed_capture_or_input_keeps_its_code_lets_the_lease_go_and_the_runtime_runs() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    held.hold(C, held.now() + 10 * MINUTE_MS);
    let state = Arc::clone(&held.states[A]);
    // A capture that fails: the request fails with the capture's own code, the lease let go.
    show(&held, |_, _| vec!["result"]);
    state
        .transient_capture_failure
        .store(true, Ordering::Release);
    state.fail_capture.store(true, Ordering::Release);
    let failed = act(&held, RealtimeAction::AfterPress);
    state.fail_capture.store(false, Ordering::Release);
    assert_own_failure(&failed);
    assert_let_go(&held);
    // A judged again at once.
    let answer = answered(&act(&held, RealtimeAction::AfterPress));
    assert_eq!(
        judgement(&answer).verdict,
        Some(RealtimeVerdict::NotInBattle)
    );
    assert_let_go(&held);
    // An input that fails, on the battle page it was decided on: the input's own code.
    show(&held, |_, _| vec!["battle_field"]);
    *state.input_error_once.lock().expect("input error") =
        Some(DeviceError::transient("injected input failure"));
    let unsent = act(&held, RealtimeAction::AfterPress);
    assert_own_failure(&unsent);
    assert!(
        held.host.fatal_error().expect("runtime health").is_none(),
        "the Runtime keeps running"
    );
    // Another application is served.
    assert_eq!(
        answered(&held.control(C, HOLD, RealtimeAction::AfterPress)),
        normal(C)
    );
    held.close();
}

/// A request a capture or an input failed: not completed, with no answer, under a code of its own.
#[track_caller]
fn assert_own_failure(receipt: &RuntimeReceipt) {
    assert_ne!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(receipt.result().is_none(), "{receipt:?}");
    let code = receipt.outcome().code().as_str();
    assert!(
        ![
            RealtimeCode::NotPressed.as_str(),
            RealtimeCode::Unconfirmed.as_str()
        ]
        .contains(&code),
        "its own code: {receipt:?}"
    );
}
