// SPDX-License-Identifier: AGPL-3.0-only

// A realtime takeover handed over (`runtime-client` 44, since 0.12.196; contracts/runtime-interface.md,
// `RealtimeControl`; the coordinator's rulings of 12-27 on it), the contract's half: the action
// `hand_over`, the answer's member `run_out` and the completed receipt that carries a warning. The
// instance, the pages and the numbers are made up; no Runtime, no clock.

use super::gate_realtime_press::judged;
use super::*;
use crate::IdentifierIssuer;
use crate::outcome::Outcome;
use std::time::Duration;

const A: &str = "fixture-instance-a";
const C: &str = "fixture-instance-c";
const DUE: u64 = 1_200_000;

/// The pause that replaced the holds of `aliases`, its battle looked at.
fn run_out(aliases: &[&str]) -> RealtimeRunOut {
    RealtimeRunOut {
        pause_reason: SchedulingPauseReason::new(TAKEOVER_RUNNING_OUT_PAUSE_REASON)
            .expect("a pause reason"),
        expires_at_unix_ms: DUE,
        instance_aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
        watched: true,
    }
}

/// The answer of a hand-over of A: its resume's judgement and what replaced the holds.
fn answer(resume: RealtimeJudgement, run_out: Option<RealtimeRunOut>) -> RealtimeControlAnswer {
    RealtimeControlAnswer {
        instance_alias: A.to_owned(),
        mode: RealtimeMode::Realtime,
        declaration: None,
        judgement: Some(Box::new(resume)),
        resumed: None,
        ran_ms: None,
        agent_press: None,
        run_out,
    }
}

fn resume(
    verdict: Option<RealtimeVerdict>,
    shortfall: Option<RealtimeShortfall>,
    presses: u64,
) -> RealtimeJudgement {
    judged(RealtimePress::Resume, verdict, shortfall, presses)
}

fn resumed() -> RealtimeJudgement {
    resume(Some(RealtimeVerdict::Resumed), None, 1)
}

fn unconfirmed() -> RealtimeJudgement {
    resume(
        None,
        Some(RealtimeShortfall::Unconfirmed { limit: None }),
        1,
    )
}

// h1. The action's text; it is taken as it is, and judges at most one judgement, which a client's
// receipt wait reads.
#[test]
fn realtime_hand_over_h1_the_action_is_one_word_and_judges_one_judgement() {
    let written = r#"{"kind":"hand_over"}"#;
    let action = RealtimeAction::HandOver;
    assert_eq!(
        serde_json::to_string(&action).expect("an action"),
        written,
        "the action's text"
    );
    let read: RealtimeAction = serde_json::from_str(written).expect("an action reads back");
    assert_eq!(read, action);
    action.validate().expect("it carries nothing to refuse");
    let io = Duration::from_millis(5_000);
    assert_eq!(action.judging_bound_ms(), 40_000);
    assert_eq!(
        realtime_control_receipt_wait(&action, io),
        Some(Duration::from_millis(40_000) + io)
    );
}

// h2. An answer without `run_out` is written as before. With it, the answer holds together only beside
// the one judgement of a resume that did not find the battle over before it pressed, of the reason of
// the Runtime's own pause, the battle's application first and each once; it reads back, and never falls
// short: a resume that did is said by `handed_over_unresumed`, a battle nothing looks at by
// `handed_over_unwatched`.
#[test]
fn realtime_hand_over_h2_an_answer_says_what_replaced_the_holds_and_never_falls_short() {
    let stands = answer(resume(Some(RealtimeVerdict::NotInBattle), None, 0), None);
    stands.validate().expect("the holds stand");
    assert!(!stands.fell_short());
    let text = serde_json::to_string(&stands).expect("an answer");
    assert!(!text.contains("run_out"), "as before: {text}");

    let unpressed = resume(
        None,
        Some(RealtimeShortfall::NotPressed {
            evidence: RealtimeEvidence::Unrecognized,
            limit: Some(RealtimeLimit::Settle),
        }),
        0,
    );
    for (judgement, unresumed) in [
        (resumed(), false),
        (
            resume(Some(RealtimeVerdict::AlreadyRunning), None, 0),
            false,
        ),
        // Another page after the press: the battle may come after it.
        (resume(Some(RealtimeVerdict::NotInBattle), None, 1), false),
        (unpressed, true),
        (unconfirmed(), true),
    ] {
        for watched in [true, false] {
            let run_out = RealtimeRunOut {
                watched,
                ..run_out(&[A, C])
            };
            let replaced = answer(judgement.clone(), Some(run_out));
            replaced.validate().expect("an answer that holds together");
            assert!(!replaced.fell_short(), "{replaced:?}");
            assert_eq!(replaced.handed_over_unresumed(), unresumed, "{replaced:?}");
            assert_eq!(replaced.handed_over_unwatched(), !watched, "{replaced:?}");
            let text = serde_json::to_string(&replaced).expect("an answer");
            let read: RealtimeControlAnswer = serde_json::from_str(&text).expect("it reads back");
            assert_eq!(read, replaced);
        }
    }
    assert!(!stands.handed_over_unwatched(), "nothing was replaced");

    let mut other_reason = run_out(&[A]);
    other_reason.pause_reason = SchedulingPauseReason::new("neutral.hold").expect("a reason");
    let mut no_deadline = run_out(&[A]);
    no_deadline.expires_at_unix_ms = 0;
    let paused = judged(RealtimePress::Pause, Some(RealtimeVerdict::Paused), None, 1);
    let mut normal = answer(resumed(), Some(run_out(&[A])));
    normal.mode = RealtimeMode::Normal;
    normal.judgement = None;
    let mut pressed = answer(resumed(), Some(run_out(&[A])));
    pressed.agent_press = Some(RealtimeAgentPress::Sent);
    for refused in [
        answer(
            resume(Some(RealtimeVerdict::NotInBattle), None, 0),
            Some(run_out(&[A])),
        ),
        answer(paused, Some(run_out(&[A]))),
        answer(resumed(), Some(other_reason)),
        answer(resumed(), Some(no_deadline)),
        answer(resumed(), Some(run_out(&[]))),
        answer(resumed(), Some(run_out(&[C, A]))),
        answer(resumed(), Some(run_out(&[A, C, C]))),
        normal,
        pressed,
    ] {
        assert!(refused.validate().is_err(), "{refused:?}");
    }
}

// h3. The receipt of a hand-over that replaced the holds is completed: with the kind's success code
// alone where the battle was seen running and is looked at, and with the host's warning as that code's
// cause where the resume fell short or nothing looks at the battle, never without it; it may carry one
// its answer does not say (a terminal record not written), which a hand-over that replaced nothing
// may not. A resume that fell short with the holds standing fails its request, as a resume's does.
#[test]
fn realtime_hand_over_h3_a_hand_over_that_fell_short_is_completed_with_its_warning() {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("a request id"),
        ids.mint_correlation_id().expect("a correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        1_000,
        RuntimeOperation::RealtimeControl {
            instance_alias: A.to_owned(),
            holder_id: *ids.mint_holder_id().expect("a holder id").transport(),
            hold_reason: SchedulingPauseReason::new("neutral.hold").expect("a hold reason"),
            action: RealtimeAction::HandOver,
        },
    )
    .expect("a request");
    let receipt =
        |resume: RealtimeJudgement, run_out: Option<RealtimeRunOut>, outcome: Option<Outcome>| {
            RuntimeReceipt::realtime_controlled(
                &request,
                None,
                Box::new(answer(resume, run_out)),
                outcome,
            )
        };
    let controlled = |resume: RealtimeJudgement, replaced: bool, outcome: Option<Outcome>| {
        receipt(resume, replaced.then(|| run_out(&[A])), outcome)
    };
    // Any warning the host makes; the receipt reads none of its values.
    let warning = || Outcome::new(RuntimeErrorCode::RecognitionFailed);
    let completed = "request_realtime_control_completed";

    let seen = controlled(resumed(), true, None).expect("a receipt");
    assert_eq!(seen.state(), RuntimeReceiptState::Completed);
    assert_eq!(seen.outcome().code().as_str(), completed);
    assert!(seen.outcome().causes().is_empty(), "{seen:?}");

    let unwatched = || {
        Some(RealtimeRunOut {
            watched: false,
            ..run_out(&[A])
        })
    };
    for warned in [
        controlled(unconfirmed(), true, Some(warning())),
        receipt(resumed(), unwatched(), Some(warning())),
        // What the answer does not say: a terminal record that was not written.
        controlled(resumed(), true, Some(warning())),
    ] {
        let warned = warned.expect("a receipt");
        assert_eq!(warned.state(), RuntimeReceiptState::Completed);
        assert_eq!(warned.outcome().code().as_str(), completed);
        assert_eq!(
            warned
                .outcome()
                .causes()
                .iter()
                .map(|link| link.outcome().code().as_str().to_owned())
                .collect::<Vec<_>>(),
            [RuntimeErrorCode::RecognitionFailed.as_str()]
        );
    }

    controlled(unconfirmed(), true, None).expect_err("a shortfall nobody says");
    receipt(resumed(), unwatched(), None).expect_err("a battle nothing looks at, and nobody says");
    controlled(
        resume(Some(RealtimeVerdict::NotInBattle), None, 0),
        false,
        Some(warning()),
    )
    .expect_err("a warning of a hand-over that replaced nothing");
    controlled(unconfirmed(), false, None).expect_err("a failure without its code");
    assert_eq!(
        controlled(
            unconfirmed(),
            false,
            Some(
                RuntimeErrorProjection::new(RuntimeErrorCode::RecognitionFailed, false)
                    .receipt_outcome(None, None)
            ),
        )
        .expect("a receipt")
        .state(),
        RuntimeReceiptState::Failed
    );
}
