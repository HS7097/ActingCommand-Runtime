// SPDX-License-Identifier: AGPL-3.0-only

// The press in one action (`runtime-client` 42, since 0.12.195; contracts/runtime-interface.md,
// `RealtimeControl`; the coordinator's rulings of 12-27 on it), the contract's half: the action `press`
// and the answer's member `agent_press`. The instance, the pages and the numbers are made up; no
// Runtime, no clock.

use super::*;
use crate::{
    ArtifactKind, ArtifactProducer, ArtifactRedactionState, IdentifierIssuer,
    ProjectedArtifactReference, RetentionClass,
};
use std::time::Duration;

const TAP: InputAction = InputAction::Tap { x: 5, y: 4 };

fn press(input: InputAction, run_ms: u64) -> RealtimeAction {
    RealtimeAction::Press { input, run_ms }
}

/// The code `action` is refused with by its own check, `None` for one that is taken.
fn refusal(action: &RealtimeAction) -> Option<&'static str> {
    action.validate().err().map(|error| error.code().as_str())
}

/// One frame a judgement read, as a receipt carries it.
fn frame() -> RealtimeFrame {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let artifact_id = *ids.mint_artifact_id().expect("artifact id").transport();
    let artifact_text = serde_json::to_value(artifact_id)
        .expect("an artifact id as JSON")
        .as_str()
        .expect("an artifact id's text")
        .to_owned();
    let sha256 = format!("sha256:{}", "0".repeat(64));
    let artifact = ProjectedArtifactReference {
        artifact_id,
        kind: ArtifactKind::CaptureFrame,
        run_id: None,
        frame_id: Some(*ids.mint_frame_id().expect("frame id").transport()),
        correlation_id: None,
        object_key: Some(format!("artifacts/{}/{artifact_text}.png", &sha256[7..9])),
        media_type: ArtifactKind::CaptureFrame.media_type(),
        byte_count: 13,
        sha256,
        created_at_unix_ms: 1_000,
        producer: ArtifactProducer::CaptureStore,
        retention_class: RetentionClass::DebugFull,
        redaction_state: ArtifactRedactionState::NotRequired,
    };
    RealtimeFrame {
        frame: LabOperationFrame {
            observation: ReadonlyObservation::new(
                16,
                9,
                RecognitionVerdict::FrameDecoded,
                RuntimeCaptureBackend::NemuIpc,
                artifact,
            )
            .expect("a frame"),
            verified: TerminalEvent {
                sequence: 7,
                event_id: *ids.mint_event_id().expect("event id").transport(),
            },
            lease_valid_after_capture: true,
        },
        complete: true,
        pages: vec!["battle_field".to_owned()],
        at_ms: 0,
    }
}

/// A judgement of `click` that ended with `verdict` or `shortfall` after `presses` presses.
pub(super) fn judged(
    click: RealtimePress,
    verdict: Option<RealtimeVerdict>,
    shortfall: Option<RealtimeShortfall>,
    presses: u64,
) -> RealtimeJudgement {
    RealtimeJudgement {
        press: click,
        verdict,
        shortfall,
        set_id: Some("field".to_owned()),
        operable_while_paused: Some(false),
        presses,
        waited_ms: 100,
        captures: 1,
        frames: vec![frame()],
    }
}

/// The answer of a press: its resume, what became of its input and, when `paused`, its pause.
fn answer(
    resumed: Option<RealtimeJudgement>,
    agent_press: Option<RealtimeAgentPress>,
    paused: bool,
) -> RealtimeControlAnswer {
    let pause = judged(RealtimePress::Pause, Some(RealtimeVerdict::Paused), None, 1);
    RealtimeControlAnswer {
        instance_alias: "fixture-instance-a".to_owned(),
        mode: RealtimeMode::Realtime,
        declaration: None,
        ran_ms: (resumed.is_some() && paused).then_some(200),
        judgement: paused.then(|| Box::new(pause)),
        resumed: resumed.map(Box::new),
        agent_press,
        run_out: None,
    }
}

// c1. The action's text, `run_ms` 0 where it is not written; it takes a tap, a long tap, a swipe and
// a key and 0 to 10 000 ms, one more and any other input `invalid_realtime_control`; its input keeps
// every input's own rules, under their own codes.
#[test]
fn realtime_press_c1_the_action_takes_four_inputs_and_zero_to_ten_seconds() {
    let written = r#"{"kind":"press","input":{"kind":"tap","x":5,"y":4},"run_ms":250}"#;
    let action = press(TAP, 250);
    assert_eq!(
        serde_json::to_string(&action).expect("an action"),
        written,
        "the action's text"
    );
    let read: RealtimeAction = serde_json::from_str(written).expect("an action reads back");
    assert_eq!(read, action);
    let short = r#"{"kind":"press","input":{"kind":"tap","x":5,"y":4}}"#;
    let read: RealtimeAction = serde_json::from_str(short).expect("an action reads back");
    assert_eq!(read, press(TAP, 0));

    for input in [
        TAP,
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
        for run_ms in [0, MAX_REALTIME_STEP_MS] {
            assert_eq!(refusal(&press(input.clone(), run_ms)), None, "{input:?}");
        }
        assert_eq!(
            refusal(&press(input.clone(), MAX_REALTIME_STEP_MS + 1)),
            Some("invalid_realtime_control"),
            "{input:?}"
        );
    }
    for input in [
        InputAction::Text {
            text: "neutral".to_owned(),
        },
        InputAction::Reset,
    ] {
        assert_eq!(
            refusal(&press(input.clone(), 0)),
            Some("invalid_realtime_control"),
            "{input:?}"
        );
    }
    assert_eq!(
        refusal(&press(InputAction::Tap { x: -1, y: 4 }, 0)),
        Some("invalid_input_coordinate")
    );
    assert_eq!(
        refusal(&press(
            InputAction::LongTap {
                x: 5,
                y: 4,
                duration_ms: 0,
            },
            0
        )),
        Some("invalid_input_duration")
    );
}

// c2. What the Runtime judges at most, which a client's receipt wait reads: two whole judgements,
// the countdown's bound, the time the input itself takes and `run_ms`.
#[test]
fn realtime_press_c2_its_bound_holds_two_judgements_the_countdown_the_input_and_the_time_asked() {
    let long = InputAction::LongTap {
        x: 5,
        y: 4,
        duration_ms: 60_000,
    };
    let io = Duration::from_millis(5_000);
    for (action, bound_ms) in [
        (press(TAP, 0), 85_000),
        (press(TAP, 10_000), 95_000),
        (press(long, 10_000), 155_000),
    ] {
        assert_eq!(action.judging_bound_ms(), bound_ms, "{action:?}");
        assert_eq!(
            realtime_control_receipt_wait(&action, io),
            Some(Duration::from_millis(bound_ms) + io),
            "{action:?}"
        );
    }
}

// c3. An answer without `agent_press` is written as before. With it, the answer holds together only
// where the judgements beside it allow it, and falls short, which fails its request with the answer
// on the receipt, where the input was not sent though the battle ran, may have been sent, or was sent
// with no judgement of the pause after it.
#[test]
fn realtime_press_c3_an_answer_says_what_became_of_the_input_and_falls_short_by_it() {
    use RealtimeAgentPress::{NotSent, Sent, Uncertain};
    let resume = |verdict, shortfall, presses| {
        Some(judged(RealtimePress::Resume, verdict, shortfall, presses))
    };
    let resumed = || resume(Some(RealtimeVerdict::Resumed), None, 1);
    let running = || resume(Some(RealtimeVerdict::AlreadyRunning), None, 0);
    let elsewhere = || resume(Some(RealtimeVerdict::NotInBattle), None, 0);
    // Another page after the resume was pressed: the battle may run, so a pause may be judged.
    let pressed_elsewhere = || resume(Some(RealtimeVerdict::NotInBattle), None, 1);
    let unconfirmed = || {
        resume(
            None,
            Some(RealtimeShortfall::Unconfirmed { limit: None }),
            1,
        )
    };
    let unpressed = || {
        let shortfall = RealtimeShortfall::NotPressed {
            evidence: RealtimeEvidence::Unrecognized,
            limit: Some(RealtimeLimit::Settle),
        };
        resume(None, Some(shortfall), 0)
    };

    let step = answer(resumed(), None, true);
    step.validate().expect("a step's answer");
    assert!(!step.fell_short());
    let text = serde_json::to_string(&step).expect("an answer");
    assert!(!text.contains("agent_press"), "as before: {text}");

    // The resume, the input, whether the pause was judged, and whether the answer falls short.
    for (resume, press, paused, short) in [
        (resumed(), Sent, true, false),
        (running(), Sent, true, false),
        (resumed(), Sent, false, true),
        (resumed(), NotSent, true, true),
        (running(), NotSent, false, true),
        (resumed(), Uncertain, false, true),
        (elsewhere(), NotSent, false, false),
        (pressed_elsewhere(), NotSent, true, false),
        (unconfirmed(), NotSent, true, true),
        (unconfirmed(), NotSent, false, true),
        (unpressed(), NotSent, false, true),
    ] {
        let answered = answer(resume, Some(press), paused);
        answered.validate().expect("an answer that holds together");
        assert_eq!(answered.fell_short(), short, "{answered:?}");
        let text = serde_json::to_string(&answered).expect("an answer");
        let read: RealtimeControlAnswer = serde_json::from_str(&text).expect("it reads back");
        assert_eq!(read, answered);
    }
    for (resume, press, paused) in [
        (resumed(), Uncertain, true),
        (elsewhere(), Sent, true),
        (elsewhere(), NotSent, true),
        (pressed_elsewhere(), Sent, true),
        (unpressed(), NotSent, true),
        (unconfirmed(), Sent, false),
        (None, Sent, true),
    ] {
        let answered = answer(resume, Some(press), paused);
        assert!(answered.validate().is_err(), "{answered:?}");
    }

    // No judgement is about the agent's own input, and none lacked what only that input can.
    let agent = judged(
        RealtimePress::Agent,
        Some(RealtimeVerdict::NotInBattle),
        None,
        0,
    );
    assert!(!agent.is_well_formed());
    let refused = judged(
        RealtimePress::Pause,
        None,
        Some(RealtimeShortfall::NotPressed {
            evidence: RealtimeEvidence::InputRefused,
            limit: None,
        }),
        0,
    );
    assert!(!refused.is_well_formed());
}
