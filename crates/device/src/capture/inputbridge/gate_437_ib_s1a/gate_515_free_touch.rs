// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 FREE-TOUCH: the module's free touch (it binds nothing, and a writer's session is
// ACTIVE from its handshake on), over S1a's scripted adb (`super`): each scripted child keeps its
// own time, moved only by the Runtime's waits for a line and its pauses, so no clock is read and
// nothing sleeps; its lines are the samples as the free touch prints them (`super::samples`). The
// serial is a neutral fake and no phone is named.

use super::super::answer::{
    InputBridgeAnswer, InputBridgeCapabilities, InputBridgeDispatch, InputBridgeDisposition,
    InputBridgeFailureWord, InputBridgeRequestId, read_inputbridge_capabilities_answer,
    read_inputbridge_handshake_answer, read_inputbridge_touch_answer,
};
use super::super::class::{
    InputBridgeStep, InputBridgeTouchClass, InputBridgeTouchFailure, InputBridgeTouchProblem,
};
use super::super::gesture::InputBridgeGesture;
use super::{
    FRAME, HELLO_AT, Reply, Script, ScriptedLauncher, Start, answer, busy_session,
    capabilities_line, closed_by, down_line, gesture_on, gesture_session, move_line, ms, ping_line,
    refused, samples, source, tap, up_line,
};

/// The members a frame of a gesture may carry, as the module takes them, and no other.
const FRAME_KEYS: [&str; 9] = [
    "id",
    "cmd",
    "gesture_id",
    "pointer",
    "points",
    "at_ns",
    "x_precision",
    "y_precision",
    "release_at_ns",
];

/// The members of an answer of a binding, which no answer of the free touch carries.
const BINDING_MEMBERS: [&str; 5] = [
    "binding_generation",
    "retired_binding_generation",
    "bound_package",
    "bound_uid",
    "target_uid",
];

fn swipe() -> InputBridgeGesture {
    InputBridgeGesture::Swipe {
        from: (300, 540),
        to: (800, 540),
        duration_ms: 80,
    }
}

/// The JSON object `line` holds.
fn object_of(line: &str) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::from_str::<serde_json::Value>(line) {
        Ok(serde_json::Value::Object(object)) => object,
        _ => panic!("one JSON object: {line}"),
    }
}

/// A tap and a swipe are each done on one session after the handshake: its ping, its
/// `capabilities`, then the gesture's frames. No line written binds or unbinds, and none carries
/// `expected_binding_generation`: the ping and the `capabilities` carry their `id` and `cmd` alone,
/// and every frame of a gesture only the members the module takes.
#[test]
fn free_touch_f1_a_gesture_after_the_handshake_writes_no_bind_unbind_or_binding_generation() {
    let launcher = ScriptedLauncher::with(vec![gesture_session(0), gesture_session(5)]);
    let source = source(&launcher);
    assert_eq!(gesture_on(&source, FRAME, &tap(1200, 540)).result, Ok(()));
    assert_eq!(gesture_on(&source, FRAME, &swipe()).result, Ok(()));
    assert_eq!(
        launcher.lines(0),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            down_line("r3", (1200, 540)),
            up_line("r4", (1200, 540)),
        ]
    );
    for index in 0..2 {
        let lines = launcher.lines(index);
        assert!(lines.len() >= 4, "case {index}: {lines:?}");
        for line in &lines {
            for word in [
                "\"cmd\":\"bind\"",
                "\"cmd\":\"unbind\"",
                "expected_binding_generation",
            ] {
                assert!(!line.contains(word), "case {index}: {word} in {line}");
            }
            let object = object_of(line);
            let cmd = object
                .get("cmd")
                .and_then(serde_json::Value::as_str)
                .expect("its cmd");
            let allowed: &[&str] = match cmd {
                "ping" | "capabilities" => &FRAME_KEYS[..2],
                "down" | "move" | "up" | "cancel" => &FRAME_KEYS[..],
                other => panic!("case {index}: a request the session never sends: {other}"),
            };
            assert!(
                object.keys().all(|key| allowed.contains(&key.as_str())),
                "case {index}: {line}"
            );
        }
    }
    assert_eq!(launcher.launches(), 2);
}

/// An answer is its thirteen members, of which none is a binding's: a refusal of the thirteen
/// alone reads as its words, one done of the thirteen alone as done, and a dispatch and a
/// `capabilities` with their own members beside them as the samples show them.
#[test]
fn free_touch_f2_an_answer_of_its_thirteen_members_reads() {
    let refusal = object_of(samples::DOWN_REJECTED_L3);
    assert_eq!(refusal.len(), 13, "{refusal:?}");
    for sample in [
        samples::DOWN_REJECTED_L3,
        samples::DOWN_DONE,
        samples::SCREEN,
        samples::PONG,
        samples::BUSY,
    ] {
        let object = object_of(sample);
        for member in BINDING_MEMBERS {
            assert!(!object.contains_key(member), "{member} in {sample}");
        }
    }
    let id = InputBridgeRequestId::numbered(3);
    let under = |line: &str| answer(line, "r3");
    assert_eq!(
        read_inputbridge_touch_answer(under(samples::DOWN_REJECTED_L3).as_bytes(), &id),
        Ok(InputBridgeAnswer::Failed(refused(
            Some(InputBridgeFailureWord::RejectedL3),
            InputBridgeDisposition::RejectedNotExecuted
        )))
    );
    let done = samples::DOWN_REJECTED_L3
        .replace("\"ok\":false", "\"ok\":true")
        .replace("\"code\":\"REJECTED_L3\"", "\"code\":\"OK\"")
        .replace("\"REJECTED_NOT_EXECUTED\"", "\"EXECUTED\"");
    assert_eq!(object_of(&done).len(), 13);
    assert_eq!(
        read_inputbridge_handshake_answer(under(&done).as_bytes(), &id),
        Ok(InputBridgeAnswer::Done(()))
    );
    assert_eq!(
        read_inputbridge_touch_answer(under(samples::DOWN_DONE).as_bytes(), &id),
        Ok(InputBridgeAnswer::Done(InputBridgeDispatch {
            active_pointer_count: 1
        }))
    );
    assert_eq!(
        read_inputbridge_capabilities_answer(under(samples::SCREEN).as_bytes(), &id),
        Ok(InputBridgeAnswer::Done(InputBridgeCapabilities {
            width: 2400,
            height: 1080,
            rotation: 1,
            max_pointers: 10,
            display_id: Some(0),
        }))
    );
}

/// A down refused with REJECTED_L3 (not executed, the connection kept alive) pressed nothing: its
/// up is never sent, the session is closed with the exit the refusal calls for (nothing met at the
/// close), and it is never asked again, even by a source that asks again.
#[test]
fn free_touch_f3_a_down_refused_rejected_l3_pressed_nothing() {
    let launcher = ScriptedLauncher::with(vec![Script::session(vec![
        Reply::done(samples::SCREEN),
        Reply::done(samples::DOWN_REJECTED_L3),
    ])]);
    let end = gesture_on(&source(&launcher), FRAME, &tap(1200, 540));
    let expected = InputBridgeTouchFailure::answered(
        InputBridgeStep::Down,
        refused(
            Some(InputBridgeFailureWord::RejectedL3),
            InputBridgeDisposition::RejectedNotExecuted,
        ),
    );
    assert_eq!(end.result, Err(expected));
    assert_eq!(
        (expected.class, expected.problem),
        (
            InputBridgeTouchClass::PressedNothing,
            InputBridgeTouchProblem::TouchRejected
        )
    );
    assert!(end.asked_again.is_empty());
    assert_eq!(end.closing, None);
    assert_eq!(
        launcher.lines(0),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            down_line("r3", (1200, 540))
        ]
    );
    assert_eq!(launcher.launches(), 1);
}

/// A gesture cancelled on its way (CANCELLED_CLEANED: the phone lifted the contact and cleaned up)
/// is known to have been pressed and lifted, whichever of the module's words cancelled it (a
/// cancellation below the module, a display that takes no touch, a policy changed, a layout
/// changed): nothing after the cancelled frame is sent, and it is never asked again.
#[test]
fn free_touch_f4_a_gesture_cancelled_on_its_way_was_lifted_and_nothing_follows() {
    let words = [
        InputBridgeFailureWord::Cancelled,
        InputBridgeFailureWord::DisplayNotInteractive,
        InputBridgeFailureWord::PolicyGenerationChanged,
        InputBridgeFailureWord::LayoutOrDeviceChanged,
    ];
    let cancelled_by = |word: InputBridgeFailureWord| {
        samples::MOVE_LAYOUT_CHANGED.replace(
            "\"code\":\"LAYOUT_OR_DEVICE_CHANGED\"",
            &format!("\"code\":\"{}\"", word.spelling()),
        )
    };
    let launcher = ScriptedLauncher::with(
        words
            .iter()
            .map(|word| {
                Script::session(vec![
                    Reply::done(samples::SCREEN),
                    Reply::done(samples::DOWN_DONE),
                    Reply::done(samples::MOVE_DONE),
                    Reply::done(&cancelled_by(*word)),
                ])
            })
            .collect(),
    );
    let source = source(&launcher);
    for (index, word) in words.into_iter().enumerate() {
        let end = gesture_on(&source, FRAME, &swipe());
        let expected = InputBridgeTouchFailure::answered(
            InputBridgeStep::AfterDown,
            refused(Some(word), InputBridgeDisposition::CancelledCleaned),
        );
        assert_eq!(end.result, Err(expected), "{word:?}");
        assert_eq!(
            (expected.class, expected.problem),
            (
                InputBridgeTouchClass::Lifted,
                InputBridgeTouchProblem::GestureCancelled
            ),
            "{word:?}"
        );
        assert!(end.asked_again.is_empty(), "{word:?}");
        assert_eq!(end.closing, None, "{word:?}");
        assert_eq!(
            launcher.lines(index),
            [
                ping_line("r1"),
                capabilities_line("r2"),
                down_line("r3", (300, 540)),
                move_line("r4", (400, 540)),
                move_line("r5", (500, 540)),
            ],
            "{word:?}"
        );
        assert_eq!(launcher.launches(), index + 1, "{word:?}: one session");
    }
}

/// Another writer holds the phone's one writer seat: the handshake's line under `__v2_init__` says
/// BUSY, or BUSY_USE_RO_SOCKET, and the module ends with exit 2. Either is `TouchOwnerBusy`,
/// nothing pressed and nothing more written than the ping, and the seat is never asked again.
#[test]
fn free_touch_f5_a_busy_seat_at_the_handshake_is_refused_and_never_asked_again() {
    let read_only = Script::starting(Start::Lines {
        lines: vec![
            (HELLO_AT, samples::HELLO.to_owned()),
            (
                HELLO_AT + ms(1),
                samples::BUSY.replace("\"code\":\"BUSY\"", "\"code\":\"BUSY_USE_RO_SOCKET\""),
            ),
        ],
        end: (HELLO_AT + ms(2), 2),
    });
    let launcher = ScriptedLauncher::with(vec![busy_session(), read_only]);
    let source = source(&launcher);
    let rejected = InputBridgeDisposition::RejectedNotExecuted;
    for (index, word) in [
        InputBridgeFailureWord::Busy,
        InputBridgeFailureWord::BusyUseRoSocket,
    ]
    .into_iter()
    .enumerate()
    {
        let end = gesture_on(&source, FRAME, &tap(1200, 540));
        let expected = InputBridgeTouchFailure::handshake(closed_by(Some(word), rejected));
        assert_eq!(end.result, Err(expected), "{word:?}");
        assert_eq!(
            (expected.class, expected.problem),
            (
                InputBridgeTouchClass::PressedNothing,
                InputBridgeTouchProblem::TouchOwnerBusy
            ),
            "{word:?}"
        );
        assert!(end.asked_again.is_empty(), "{word:?}");
        assert_eq!(end.closing, None, "{word:?}");
        assert!(
            launcher
                .lines(index)
                .iter()
                .all(|line| *line == ping_line("r1")),
            "{word:?}"
        );
        assert_eq!(launcher.launches(), index + 1, "{word:?}: one session");
    }
}

/// The module's own client lost its transport after the down was written
/// (TRANSPORT_UNKNOWN_OUTCOME, UNKNOWN, the connection closing, exit 4): whether it pressed is not
/// known, and the gesture is never replayed, even by a source that asks again: one session, its
/// one down written once, nothing after it, the module's end read with the exit it calls for.
#[test]
fn free_touch_f6_a_transport_lost_after_the_write_is_never_replayed() {
    let launcher = ScriptedLauncher::with(vec![Script::session(vec![
        Reply::done(samples::SCREEN),
        Reply::closing(&samples::closing("TRANSPORT_UNKNOWN_OUTCOME"), 4),
    ])]);
    let end = gesture_on(&source(&launcher), FRAME, &tap(1200, 540));
    let expected = InputBridgeTouchFailure::answered(
        InputBridgeStep::Down,
        closed_by(
            Some(InputBridgeFailureWord::TransportUnknownOutcome),
            InputBridgeDisposition::Unknown,
        ),
    );
    assert_eq!(end.result, Err(expected));
    assert_eq!(
        (expected.class, expected.problem),
        (
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::OutcomeUnknown
        )
    );
    assert!(end.asked_again.is_empty());
    assert_eq!(end.closing, None);
    assert_eq!(launcher.launches(), 1, "never replayed");
    assert_eq!(
        launcher.lines(0),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            down_line("r3", (1200, 540))
        ]
    );
}

/// The three words a binding gave (FOCUS_UNAVAILABLE, FOCUS_CHANGED, STALE_BINDING_GENERATION) are
/// none of the module's words any more: a down refused with one of them is an outcome not known,
/// as every code that is none, and is never asked again.
#[test]
fn free_touch_f7_the_words_a_binding_gave_are_codes_not_known() {
    let retired = [
        "FOCUS_UNAVAILABLE",
        "FOCUS_CHANGED",
        "STALE_BINDING_GENERATION",
    ];
    let launcher = ScriptedLauncher::with(
        retired
            .iter()
            .map(|code| {
                Script::session(vec![
                    Reply::done(samples::SCREEN),
                    Reply::done(
                        &samples::DOWN_REJECTED_L3
                            .replace("\"code\":\"REJECTED_L3\"", &format!("\"code\":\"{code}\"")),
                    ),
                ])
            })
            .collect(),
    );
    let source = source(&launcher);
    let expected = InputBridgeTouchFailure::answered(
        InputBridgeStep::Down,
        refused(None, InputBridgeDisposition::RejectedNotExecuted),
    );
    assert_eq!(
        (expected.class, expected.problem),
        (
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::OutcomeUnknown
        )
    );
    for (index, code) in retired.into_iter().enumerate() {
        assert_eq!(InputBridgeFailureWord::of(code), None, "{code}");
        let end = gesture_on(&source, FRAME, &tap(1200, 540));
        assert_eq!(end.result, Err(expected), "{code}");
        assert!(end.asked_again.is_empty(), "{code}");
        assert_eq!(launcher.launches(), index + 1, "{code}: one session");
    }
}
