// SPDX-License-Identifier: AGPL-3.0-only

//! Realtime S3 (`runtime-client` 35, since 0.12.182; the owner's direction that a realtime takeover
//! pauses the battle after every press; the coordinator's rulings of 12-20, items 1, 2, 5, 7, 9, 10
//! and 13, and on S3, items 1 to 9; contracts/runtime-interface.md, `RealtimeControl`), through the
//! host's own request entry on the harness of `gate_realtime_s2`: A held by a tool's hold and
//! declared realtime over a `recognize_only` package whose pages are told by the colour of the
//! frame's first pixel (the set `field`: `battle_field`, `battle_paused`; another page `result`) or
//! second (the set `boss` of the two-set package), its template target `pause_icon` drawn at
//! (8, 4) only where a screen names it. Each capture takes 100 ms on the manual Runtime clock (the
//! frame script moves it) unless a test says otherwise; nothing sleeps. The set `field` pauses with
//! the box (0, 0, 4, 4), a tap at (2, 2), and resumes with the box (8, 0, 4, 4), a tap at (10, 2);
//! its entry settles within 2000 ms, it confirms within 1500 ms and presses again no sooner than
//! 800 ms after its last press.
//!
//! - a: declaring realtime judges at once (item 2); on a screen that shows no page nothing is
//!   pressed, the frames read until the entry's time passed, and the declaration stands though the
//!   request fails `realtime_not_pressed`, the answer with its declaration on the receipt (S3 item
//!   5).
//! - b: a paused page: `already_paused`, nothing pressed.
//! - c: a battle page: the pause pressed once on its frame, then its paused page: `paused`.
//! - d: a battle page that stays: `realtime_unconfirmed` (failed, the answer on the receipt,
//!   `realtime_limit` `confirm`) with the set's two presses at most, the second only on a frame
//!   begun 800 ms after the first.
//! - e: no page: `realtime_not_pressed` (`unrecognized`, `settle`), nothing pressed (item 7).
//! - f: a battle page on which the pause's template target is not found on that frame (S3 item 8):
//!   `target_missing`, nothing pressed.
//! - g: pages of two sets at once: `ambiguous`, nothing pressed.
//! - h: another page of the package: `not_in_battle`, nothing pressed.
//! - i: another page right after the pause: `not_in_battle` with its one press.
//! - j: a resume's verdicts `resumed`, `already_running`, `not_in_battle`, its
//!   `realtime_not_pressed` and its `realtime_unconfirmed`.
//! - k: a step lets the battle run exactly its time on the manual clock (its pause's first frame
//!   begun early by the time a frame took, item 5), the resume's countdown counted, and from a
//!   battle already running.
//! - l: a step whose battle ended meanwhile is `not_in_battle`; one whose resume did not take is
//!   the resume's `realtime_unconfirmed`, the paused page deciding nothing before the entry's time
//!   (S3 item 9).
//! - m: a failed capture and a failed input before any press end the request with their own codes,
//!   the lease let go after each (S3 item 8), A judged again at once, the Runtime running and
//!   another application served.
//! - n, o: a `target` click presses the box its template matched, an `offset` click the box beside
//!   it (S3 item 8).
//! - p: a capture that fails after a press ends the request `realtime_unconfirmed`, the capture's
//!   own code its `caused_by`, the press on the answer (S3 item 1); the next request does not press
//!   the same click again within the set's `repress_after_ms` (`pressed_recently`, S3 item 2).
//! - q, r: a declaration that fails before any press, with a code of its own, leaves the takeover as
//!   it was: no row for a first declaration, the row before for a declaration again (S3 item 5).
//! - s: after a restart a root whose declaration names another package refuses the judgement
//!   (`realtime_declaration_invalid`, `package_changed`) until the takeover is declared again (S3
//!   item 6).
//! - t: frames that take long end the judgement at the request's bound, `realtime_limit` `total`,
//!   before the set's confirm window ends (S3 item 3).
//! - u: frames that take no time still end at the entry's time, a millisecond apart; the answer
//!   keeps the last 64 and counts them all (S3 item 4).
//! - v: the receipt wait a client gives each action (S3 item 3).
//!
//! Every path ends with the device's lease let go. Every game, server, package, page and target is
//! made up.

use super::gate_realtime_s2::{
    A, C, DUEL_PACK, HOLD, MINUTE_MS, PAUSE_ICON, REALTIME_PACK, Realtime, SERVER, answered,
    declaration, declare, entry, icon, mark, normal, value,
};
use super::*;
use crate::codes::RealtimeCode;
use actingcommand_contract::{
    RealtimeAction, RealtimeControlAnswer, RealtimeEvidence, RealtimeJudgement, RealtimeLimit,
    RealtimeMode, RealtimePress, RealtimeShortfall, RealtimeVerdict, realtime_control_receipt_wait,
};
use serde_json::{Value, json};

/// What one capture takes on the manual Runtime clock.
const CAPTURE_MS: u64 = 100;
/// A pixel that tells no page.
const BLANK: [u8; 3] = [0, 0, 0];
/// The set `field`'s pause tap and resume tap.
pub(super) const PAUSE_TAP: InputAction = InputAction::Tap { x: 2, y: 2 };
pub(super) const RESUME_TAP: InputAction = InputAction::Tap { x: 10, y: 2 };
/// A step's time.
const STEP_MS: u64 = 1_000;

/// The pause click of the set `field`: the box (0, 0, 4, 4).
pub(super) fn pause_box() -> Value {
    json!({"kind": "rect", "x": 0, "y": 0, "width": 4, "height": 4})
}

/// The set `field` of the package's first pixel, pausing with `pause`, pressing at most
/// `max_presses` times, its resume's countdown `resume_lead_ms`.
pub(super) fn field(pause: Value, max_presses: u64, resume_lead_ms: u64) -> Value {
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
pub(super) fn one_set(set: Value) -> Value {
    declaration(vec![entry(SERVER, REALTIME_PACK, set)])
}

/// A `realtime.json` whose entry of A's server names the one-set package with `set`, settling
/// within `settle_within_ms`.
fn one_set_settling(set: Value, settle_within_ms: u64) -> Value {
    let mut file = one_set(set);
    file["servers"][0]["settle_within_ms"] = json!(settle_within_ms);
    file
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
pub(super) fn declared(file: &Value) -> Realtime {
    let held = Realtime::start();
    held.declare_file(file);
    held.hold(A, held.now() + 10 * MINUTE_MS);
    let declared = answered(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    assert_eq!(declared.mode, RealtimeMode::Realtime);
    held
}

/// The pages A's `n`-th capture from now shows after `i` inputs from now; [`PAUSE_ICON`] among
/// them draws the template target's icon.
pub(super) type Screen = fn(usize, usize) -> Vec<&'static str>;

/// A's frames from now on, each capture moving the manual clock [`CAPTURE_MS`] ([`show_timed`]).
pub(super) fn show(held: &Realtime, pages: Screen) {
    show_timed(held, CAPTURE_MS, pages);
}

/// A's frames from now on: its `n`-th capture from now after `i` inputs from now shows the pages
/// `pages(n, i)` and nothing else in the two marking pixels, the icon swapped unless named; each
/// capture moves the manual clock `capture_ms`.
fn show_timed(held: &Realtime, capture_ms: u64, pages: Screen) {
    let state = &held.states[A];
    let captures = state.capture_count.load(Ordering::Acquire);
    let inputs = state.input_count.load(Ordering::Acquire);
    let clock = Arc::clone(&held.clock);
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(
        move |capture: usize, input: usize| -> Vec<(usize, [u8; 3])> {
            clock.advance(capture_ms);
            let mut pixels = vec![(0, BLANK), (1, BLANK)];
            pixels.extend(icon(false));
            for page in pages(
                capture.saturating_sub(captures),
                input.saturating_sub(inputs),
            ) {
                if page == PAUSE_ICON {
                    pixels.extend(icon(true));
                } else {
                    pixels.push(mark(page));
                }
            }
            pixels
        },
    ));
}

/// Every input A's device took.
pub(super) fn inputs(held: &Realtime) -> Vec<InputAction> {
    held.states[A]
        .input_actions
        .lock()
        .expect("input actions")
        .clone()
}

/// `action` on A under its hold.
pub(super) fn act(held: &Realtime, action: RealtimeAction) -> RuntimeReceipt {
    held.control(A, HOLD, action)
}

/// The judgement of `answer`.
#[track_caller]
pub(super) fn judgement(answer: &RealtimeControlAnswer) -> &RealtimeJudgement {
    answer.judgement.as_deref().expect("a judgement")
}

/// The answer of a receipt the judgement failed: Failed with `code`, the answer on it, the
/// request's terminal record written.
#[track_caller]
pub(super) fn fell_short(receipt: &RuntimeReceipt, code: &str) -> RealtimeControlAnswer {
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
pub(super) fn assert_let_go(held: &Realtime) {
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

/// A request a capture or an input failed before anything was pressed: not completed, with no
/// answer, under a code of its own, which it answers.
#[track_caller]
pub(super) fn assert_own_failure(receipt: &RuntimeReceipt) -> String {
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
    code.to_owned()
}

/// The capture of A whose number is the one after the `ahead`-th capture from now fails, as a
/// transient failure of its backend.
pub(super) fn fail_capture_ahead(held: &Realtime, ahead: usize) {
    let state = &held.states[A];
    state
        .transient_capture_failure
        .store(true, Ordering::Release);
    let next = state.capture_count.load(Ordering::Acquire) + ahead;
    state.fail_capture_on.store(next, Ordering::Release);
}

// ---- The tests.

#[test]
fn realtime_s3_a_a_declaration_is_judged_at_once_and_stands_on_a_screen_it_does_not_know() {
    let held = Realtime::start();
    held.declare_file(&one_set(field(pause_box(), 1, 0)));
    held.hold(A, held.now() + 10 * MINUTE_MS);
    show(&held, |_, _| Vec::new());
    let receipt = held.control(A, HOLD, declare(RealtimeMode::Realtime));
    // The coordinator's rulings of 12-20 on S3, item 5: the request fails with the judgement's
    // code, its answer naming the declaration and the mode, and the row stands.
    let declared = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
    assert_eq!(declared.mode, RealtimeMode::Realtime);
    assert!(declared.declaration.is_some(), "{declared:?}");
    let judged = judgement(&declared);
    assert_eq!(judged.press, RealtimePress::Pause);
    assert_eq!(judged.verdict, None);
    assert_eq!(
        judged.shortfall,
        Some(RealtimeShortfall::NotPressed {
            evidence: RealtimeEvidence::Unrecognized,
            limit: Some(RealtimeLimit::Settle),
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
    assert_eq!(judged.captures, 1);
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
    assert_eq!(
        judged.shortfall,
        Some(RealtimeShortfall::Unconfirmed {
            limit: Some(RealtimeLimit::Confirm)
        })
    );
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
    assert_eq!(value(&receipt, "realtime_limit"), Some(json!("confirm")));
    assert_eq!(value(&receipt, "captures"), Some(json!(judged.captures)));
    assert_eq!(
        judged.captures,
        u64::try_from(judged.frames.len()).ok().unwrap_or(0)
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
            evidence: RealtimeEvidence::Unrecognized,
            limit: Some(RealtimeLimit::Settle),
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
    assert_eq!(value(&receipt, "realtime_limit"), Some(json!("settle")));
    assert_eq!(value(&receipt, "captures"), Some(json!(judged.captures)));
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_f_a_battle_whose_pause_target_does_not_resolve_is_not_pressed() {
    // The coordinator's rulings of 12-20 on S3, item 8: a pause that follows the template target,
    // which resolves where its icon is drawn (gate n); here the battle page is shown and the icon
    // is not, on every frame.
    let pause = json!({"kind": "target", "target_id": PAUSE_ICON});
    let held = declared(&one_set(field(pause, 1, 0)));
    show(&held, |_, _| vec!["battle_field"]);
    let receipt = act(&held, RealtimeAction::AfterPress);
    let answer = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
    let judged = judgement(&answer);
    assert_eq!(
        judged.shortfall,
        Some(RealtimeShortfall::NotPressed {
            evidence: RealtimeEvidence::TargetMissing,
            limit: Some(RealtimeLimit::Settle),
        })
    );
    assert_eq!(judged.set_id.as_deref(), Some("field"));
    assert_eq!(judged.presses, 0);
    assert!(
        judged
            .frames
            .iter()
            .all(|frame| frame.pages == ["battle_field"]),
        "the page is recognised on every frame: {judged:?}"
    );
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
                evidence: RealtimeEvidence::Ambiguous,
                limit: None,
            })
        );
        assert_eq!(judged.frames.len(), 1, "decided on its first frame");
        assert_eq!(judged.frames[0].pages.len(), 2, "{judged:?}");
        assert_eq!(
            value(&receipt, "realtime_evidence"),
            Some(json!("ambiguous"))
        );
        assert_eq!(value(&receipt, "realtime_limit"), None);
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
    // The set's paused page still the screen after the resume: it decides nothing until the
    // entry's 2000 ms (the coordinator's rulings of 12-20 on S3, item 9), and then the resume did
    // not take.
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    show(&held, |_, _| vec!["battle_paused"]);
    let receipt = act(&held, RealtimeAction::Step { run_ms: STEP_MS });
    let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
    let resumed = answer.resumed.as_deref().expect("the step's resume");
    assert_eq!(
        resumed.shortfall,
        Some(RealtimeShortfall::Unconfirmed { limit: None })
    );
    assert_eq!(resumed.presses, 1);
    let paused = judgement(&answer);
    assert_eq!(paused.verdict, Some(RealtimeVerdict::AlreadyPaused));
    assert!(paused.frames.len() > 1, "looked on: {paused:?}");
    assert!(paused.waited_ms >= 2000, "{paused:?}");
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
    // An input that fails, on the battle page it was decided on: the input's own code, nothing
    // pressed, and the lease let go (the coordinator's rulings of 12-20 on S3, item 8).
    show(&held, |_, _| vec!["battle_field"]);
    *state.input_error_once.lock().expect("input error") =
        Some(DeviceError::transient("injected input failure"));
    let unsent = act(&held, RealtimeAction::AfterPress);
    assert_own_failure(&unsent);
    assert_let_go(&held);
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

#[test]
fn realtime_s3_n_a_target_click_presses_the_box_its_template_matched() {
    // The icon drawn at (8, 4), 4 a side: its box's centre is (10, 6).
    let pause = json!({"kind": "target", "target_id": PAUSE_ICON});
    let held = declared(&one_set(field(pause, 1, 0)));
    show(&held, |_, inputs| {
        if inputs == 0 {
            vec!["battle_field", PAUSE_ICON]
        } else {
            vec!["battle_paused"]
        }
    });
    let answer = answered(&act(&held, RealtimeAction::AfterPress));
    let judged = judgement(&answer);
    assert_eq!(judged.verdict, Some(RealtimeVerdict::Paused));
    assert_eq!(judged.presses, 1);
    assert_eq!(inputs(&held), [InputAction::Tap { x: 10, y: 6 }]);
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_o_an_offset_click_presses_the_box_beside_its_template() {
    // The box (-4, 0, 2, 2) from the icon's top-left corner at (8, 4): (4, 4, 2, 2), its centre
    // (5, 5).
    let pause = json!({"kind": "offset", "target_id": PAUSE_ICON,
                       "offset": {"x": -4, "y": 0, "width": 2, "height": 2}});
    let held = declared(&one_set(field(pause, 1, 0)));
    show(&held, |_, inputs| {
        if inputs == 0 {
            vec!["battle_field", PAUSE_ICON]
        } else {
            vec!["battle_paused"]
        }
    });
    let answer = answered(&act(&held, RealtimeAction::AfterPress));
    let judged = judgement(&answer);
    assert_eq!(judged.verdict, Some(RealtimeVerdict::Paused));
    assert_eq!(judged.presses, 1);
    assert_eq!(inputs(&held), [InputAction::Tap { x: 5, y: 5 }]);
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_p_a_failure_after_a_press_is_unconfirmed_and_the_next_request_does_not_press_early()
{
    // A set that presses once and again no sooner than 5000 ms after, longer than its entry's
    // 2000 ms.
    let mut set = field(pause_box(), 1, 0);
    set["repress_after_ms"] = json!(5000);
    let held = declared(&one_set(set));
    show(&held, |_, _| vec!["battle_field"]);
    // Before any press a failed capture is the request's own code.
    fail_capture_ahead(&held, 1);
    let own = assert_own_failure(&act(&held, RealtimeAction::AfterPress));
    assert!(inputs(&held).is_empty());
    // The first frame pressed on, the next capture failing: realtime_unconfirmed, the capture's
    // own code its cause, the press and the frame read on the answer (S3 item 1).
    fail_capture_ahead(&held, 2);
    let receipt = act(&held, RealtimeAction::AfterPress);
    let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
    let judged = judgement(&answer);
    assert_eq!(
        judged.shortfall,
        Some(RealtimeShortfall::Unconfirmed { limit: None })
    );
    assert_eq!(judged.presses, 1);
    assert_eq!(pages(judged), [vec!["battle_field".to_owned()]]);
    assert_eq!(inputs(&held), [PAUSE_TAP]);
    assert_eq!(value(&receipt, "presses"), Some(json!(1)));
    assert_eq!(value(&receipt, "realtime_limit"), None);
    let causes = receipt
        .outcome()
        .causes()
        .iter()
        .map(|link| link.outcome().code().as_str().to_owned())
        .collect::<Vec<_>>();
    assert!(causes.contains(&own), "caused by {own}: {receipt:?}");
    assert_let_go(&held);
    // The next request, the battle page still shown: within the set's 5000 ms after that press
    // nothing is pressed again (S3 item 2), and its looking ends at the entry's time.
    let receipt = act(&held, RealtimeAction::AfterPress);
    let answer = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
    assert_eq!(
        judgement(&answer).shortfall,
        Some(RealtimeShortfall::NotPressed {
            evidence: RealtimeEvidence::PressedRecently,
            limit: Some(RealtimeLimit::Settle),
        })
    );
    assert_eq!(
        value(&receipt, "realtime_evidence"),
        Some(json!("pressed_recently"))
    );
    assert_eq!(inputs(&held), [PAUSE_TAP], "nothing pressed again");
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_q_a_first_declaration_that_fails_before_a_press_leaves_no_declaration() {
    let held = Realtime::start();
    held.declare_file(&one_set(field(pause_box(), 1, 0)));
    held.hold(A, held.now() + 10 * MINUTE_MS);
    show(&held, |_, _| vec!["battle_field"]);
    fail_capture_ahead(&held, 1);
    assert_own_failure(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    assert!(inputs(&held).is_empty());
    assert_eq!(
        held.rows().unwrap_or_default(),
        Vec::new(),
        "no row: the takeover was never declared"
    );
    assert_eq!(answered(&act(&held, RealtimeAction::AfterPress)), normal(A));
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_r_a_declaration_again_that_fails_before_a_press_keeps_the_row_before() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    let written = held.rows();
    assert_eq!(written.as_ref().map(Vec::len), Some(1));
    held.clock.advance(MINUTE_MS);
    show(&held, |_, _| vec!["result"]);
    fail_capture_ahead(&held, 1);
    assert_own_failure(&held.control(A, HOLD, declare(RealtimeMode::Realtime)));
    assert_eq!(held.rows(), written, "the row before, as it was");
    let answer = answered(&act(&held, RealtimeAction::AfterPress));
    assert_eq!(answer.mode, RealtimeMode::Realtime);
    assert_eq!(
        judgement(&answer).verdict,
        Some(RealtimeVerdict::NotInBattle)
    );
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_s_a_restart_whose_root_names_another_package_refuses_the_judgement() {
    let held = declared(&one_set(field(pause_box(), 1, 0)));
    // The root placed again: the server's entry names the two-set package now.
    held.declare_file(&two_sets());
    let held = held.restart();
    let refused = act(&held, RealtimeAction::AfterPress);
    assert_eq!(refused.state(), RuntimeReceiptState::Denied, "{refused:?}");
    assert_eq!(
        refused.outcome().code().as_str(),
        RealtimeCode::DeclarationInvalid.as_str()
    );
    assert_eq!(
        value(&refused, "realtime_problem"),
        Some(json!("package_changed"))
    );
    assert_eq!(value(&refused, "package_id"), Some(json!(DUEL_PACK)));
    assert_eq!(
        value(&refused, "json_pointer"),
        Some(json!("/servers/0/package_id"))
    );
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    // Declared again, the takeover judges by the package named now.
    let declared = answered(&act(&held, declare(RealtimeMode::Realtime)));
    assert_eq!(
        declared
            .declaration
            .map(|declaration| declaration.package_id),
        Some(DUEL_PACK.to_owned())
    );
    let answer = answered(&act(&held, RealtimeAction::AfterPress));
    assert_eq!(
        judgement(&answer).verdict,
        Some(RealtimeVerdict::NotInBattle)
    );
    held.close();
}

#[test]
fn realtime_s3_t_a_judgement_past_the_requests_bound_ends_where_it_is() {
    // Each frame takes 3000 ms; the set at the format's bounds: its entry settles within 10 000
    // ms, it confirms within 10 000 ms, presses three times, again no sooner than 9000 ms after.
    // The first two frames show nothing, every later one the battle. Its presses land at 9000,
    // 21 000 and 33 000 ms; its confirm window would end at 43 000, the request's bound (40 000
    // ms) ends it first, after the frame begun at 39 000.
    let mut set = field(pause_box(), 3, 0);
    set["confirm_within_ms"] = json!(10_000);
    set["repress_after_ms"] = json!(9_000);
    let held = declared(&one_set_settling(set, 10_000));
    show_timed(&held, 3_000, |capture, _| {
        if capture < 3 {
            Vec::new()
        } else {
            vec!["battle_field"]
        }
    });
    let receipt = act(&held, RealtimeAction::AfterPress);
    let answer = fell_short(&receipt, RealtimeCode::Unconfirmed.as_str());
    let judged = judgement(&answer);
    assert_eq!(
        judged.shortfall,
        Some(RealtimeShortfall::Unconfirmed {
            limit: Some(RealtimeLimit::Total)
        })
    );
    assert_eq!(judged.presses, 3);
    assert_eq!(inputs(&held), [PAUSE_TAP, PAUSE_TAP, PAUSE_TAP]);
    assert_eq!(judged.captures, 14);
    assert!((40_000..46_000).contains(&judged.waited_ms), "{judged:?}");
    assert_eq!(value(&receipt, "realtime_limit"), Some(json!("total")));
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_u_frames_that_take_no_time_end_at_the_declared_time_and_the_answer_keeps_the_last_64()
 {
    // Frames that take no time on the manual clock: they begin a millisecond apart, so the entry's
    // 100 ms end the looking after 101 frames, of which the answer lists the last 64.
    let held = declared(&one_set_settling(field(pause_box(), 1, 0), 100));
    show_timed(&held, 0, |_, _| Vec::new());
    let receipt = act(&held, RealtimeAction::AfterPress);
    let answer = fell_short(&receipt, RealtimeCode::NotPressed.as_str());
    let judged = judgement(&answer);
    assert_eq!(judged.captures, 101);
    assert_eq!(judged.frames.len(), 64);
    assert_eq!(judged.frames[0].at_ms, 37, "the oldest listed");
    assert_eq!(judged.frames[63].at_ms, 100, "the last read");
    assert_eq!(judged.waited_ms, 100);
    assert_eq!(value(&receipt, "captures"), Some(json!(101)));
    assert_eq!(value(&receipt, "realtime_limit"), Some(json!("settle")));
    assert!(inputs(&held).is_empty(), "nothing is pressed");
    assert_let_go(&held);
    held.close();
}

#[test]
fn realtime_s3_v_the_receipt_wait_is_the_actions_bound_plus_the_io_margin() {
    let io = Duration::from_millis(5_000);
    for (action, bound_ms) in [
        (declare(RealtimeMode::Normal), 0),
        (declare(RealtimeMode::Realtime), 40_000),
        (RealtimeAction::AfterPress, 40_000),
        (RealtimeAction::Resume, 40_000),
        (RealtimeAction::Step { run_ms: 1 }, 55_001),
        (RealtimeAction::Step { run_ms: 10_000 }, 65_000),
    ] {
        assert_eq!(action.judging_bound_ms(), bound_ms, "{action:?}");
        assert_eq!(
            realtime_control_receipt_wait(&action, io),
            Some(Duration::from_millis(bound_ms) + io),
            "{action:?}"
        );
    }
    assert_eq!(
        realtime_control_receipt_wait(&RealtimeAction::AfterPress, Duration::MAX),
        None
    );
}
