// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 ACIPB-T1A: the touch session of the module's protocol version 2 (the ACIPB
// backend), still wired into no backend. adb is S1a's scripted child (`super`): its own time, moved
// only by the Runtime's waits for a line and its pauses, so no clock is read and nothing sleeps;
// its lines are the samples of version 2 with their identifiers replaced (`super::samples`), each
// answer under the id of the request it answers. The serial is a neutral fake and no phone is named.

use super::super::answer::{
    InputBridgeAnswer, InputBridgeCapabilities, InputBridgeDisposition, InputBridgeFailureWord,
    InputBridgeHello, InputBridgeRequestId, InputBridgeUnreadable,
    read_inputbridge_handshake_answer, read_inputbridge_hello, read_inputbridge_touch_answer,
};
use super::super::class::{
    InputBridgeSessionExit, InputBridgeStep, InputBridgeTouchClass, InputBridgeTouchFailure,
    InputBridgeTouchProblem,
};
use super::super::gesture::{
    InputBridgeClosing, InputBridgeGesture, InputBridgePlan, InputBridgeStepFailed,
    inputbridge_close, inputbridge_open, inputbridge_screen, inputbridge_stroke,
};
use super::super::run::{InputBridgeChildProblem, InputBridgeProblem};
use super::{
    FRAME, HELLO_AT, Reply, Script, ScriptedLauncher, Start, answer, busy_session,
    capabilities_line, child, closed_by, down_line, failure, frame_line, gesture_on,
    gesture_session, lock, move_line, ms, once, ping_line, refused, request_id, samples, source,
    tap, up_line,
};

/// The hello is the module's own first line, read with its `ok` and the versions it supports; the
/// Runtime sends no hello. A hello that does not list version 2 (1 alone, or none) ends the child
/// with nothing sent (`VersionUnsupported`, the runner's cause beside), never asked again; one that
/// lists 2 among others opens the session, its first request the handshake's ping. A hello whose
/// `ok` is not true, without the list, or with a list that is not of whole numbers is unreadable.
#[test]
fn t1a_1_a_hello_without_version_2_ends_the_session_with_nothing_sent() {
    let versions = |list: &str| {
        samples::HELLO.replace(
            "\"supported_protocol_versions\":[2]",
            &format!("\"supported_protocol_versions\":{list}"),
        )
    };
    let hello = |line: String| Script::starting(Start::Hello { at: HELLO_AT, line });
    let launcher = ScriptedLauncher::with(vec![
        hello(versions("[1]")),
        hello(versions("[]")),
        Script {
            start: Start::Hello {
                at: HELLO_AT,
                line: versions("[1,2,3]"),
            },
            ..gesture_session(0)
        },
    ]);
    let source = source(&launcher);
    let unsupported = failure(
        InputBridgeStep::BeforeDown,
        InputBridgeTouchProblem::VersionUnsupported,
        Some(InputBridgeProblem::VersionUnsupported),
    );
    for index in 0..2 {
        let end = gesture_on(&source, FRAME, &tap(1200, 540));
        assert_eq!(end.result, Err(unsupported), "case {index}");
        assert!(end.asked_again.is_empty(), "case {index}");
        assert!(launcher.lines(index).is_empty(), "case {index}");
        assert_eq!(
            launcher.ended_by_runtime(index),
            Some(HELLO_AT),
            "case {index}"
        );
    }
    assert_eq!(launcher.launches(), 2);
    assert_eq!(gesture_on(&source, FRAME, &tap(1200, 540)).result, Ok(()));
    let lines = launcher.lines(2);
    assert_eq!(lines[0], ping_line("r1"));
    assert!(lines.iter().all(|line| !line.contains("\"cmd\":\"hello\"")));

    let read = |line: &str| read_inputbridge_hello(line.as_bytes());
    assert_eq!(
        read(samples::HELLO),
        Ok(InputBridgeHello {
            input_available: true,
            max_pointers: 10,
            idle_timeout_ms: 10_000,
            supports_v2: true,
        })
    );
    assert_eq!(
        read(&versions("[1]")).map(|hello| hello.supports_v2),
        Ok(false)
    );
    let invalid = InputBridgeUnreadable::MemberInvalid {
        member: "supported_protocol_versions",
    };
    for (line, unreadable) in [
        (
            samples::HELLO.replace("\"ok\":true", "\"ok\":false"),
            InputBridgeUnreadable::MemberInvalid { member: "ok" },
        ),
        (
            samples::HELLO.replace("\"supported_protocol_versions\":[2],", ""),
            InputBridgeUnreadable::MemberMissing {
                member: "supported_protocol_versions",
            },
        ),
        (versions("2"), invalid),
        (versions("[\"2\"]"), invalid),
    ] {
        assert_eq!(read(&line), Err(unreadable), "{line}");
    }
}

/// The handshake's ping is answered by the module's handshake when another writer holds the seat:
/// the hello, then its line under `__v2_init__` with `BUSY` and its end with exit 2, read as
/// `TouchOwnerBusy` (pressed nothing, never asked again, its words beside), never as an answer of
/// another id; after it nothing more is sent, even when the module ended before the ping could be
/// written. A handshake refused with another word, or a refusal of the ping itself, is
/// `HandshakeRefused`. Each child ended by itself.
#[test]
fn t1a_2_a_busy_seat_at_the_handshake_is_its_own_cause_and_nothing_follows() {
    let at_once = Script::starting(Start::Lines {
        lines: vec![
            (HELLO_AT, samples::HELLO.to_owned()),
            (HELLO_AT, samples::BUSY.to_owned()),
        ],
        end: (HELLO_AT, 2),
    });
    let violation = Script::starting(Start::Lines {
        lines: vec![
            (HELLO_AT, samples::HELLO.to_owned()),
            (
                HELLO_AT + ms(1),
                samples::BUSY.replace("\"code\":\"BUSY\"", "\"code\":\"PROTOCOL_VIOLATION\""),
            ),
        ],
        end: (HELLO_AT + ms(2), 3),
    });
    let ping_refused = Script {
        replies: vec![Reply::closing(&samples::closing("SESSION_RETIRED"), 3)],
        ..Script::starting(Start::Hello {
            at: HELLO_AT,
            line: samples::HELLO.to_owned(),
        })
    };
    let launcher = ScriptedLauncher::with(vec![busy_session(), at_once, violation, ping_refused]);
    let source = source(&launcher);
    let rejected = InputBridgeDisposition::RejectedNotExecuted;
    let busy = closed_by(Some(InputBridgeFailureWord::Busy), rejected);
    let cases = [
        (busy, InputBridgeTouchProblem::TouchOwnerBusy, 1, ms(701)),
        (busy, InputBridgeTouchProblem::TouchOwnerBusy, 0, HELLO_AT),
        (
            closed_by(Some(InputBridgeFailureWord::ProtocolViolation), rejected),
            InputBridgeTouchProblem::HandshakeRefused,
            1,
            ms(701),
        ),
        (
            closed_by(Some(InputBridgeFailureWord::SessionRetired), rejected),
            InputBridgeTouchProblem::HandshakeRefused,
            1,
            ms(751),
        ),
    ];
    for (index, (words, problem, sent, ended_at)) in cases.into_iter().enumerate() {
        let end = gesture_on(&source, FRAME, &tap(1200, 540));
        let expected = InputBridgeTouchFailure::handshake(words);
        assert_eq!(end.result, Err(expected), "case {index}");
        assert_eq!(
            (expected.class, expected.problem, expected.answered),
            (InputBridgeTouchClass::PressedNothing, problem, Some(words)),
            "case {index}"
        );
        assert!(end.asked_again.is_empty(), "case {index}");
        assert_eq!(end.closing, None, "case {index}");
        assert!(end.unconfirmed.is_none(), "case {index}");
        assert!(!format!("{end:?}").contains("IdMismatch"), "case {index}");
        let lines = launcher.lines(index);
        assert_eq!(lines.len(), sent, "case {index}");
        assert!(lines.iter().all(|line| *line == ping_line("r1")));
        let state = launcher.state(index);
        let state = lock(&state);
        assert_eq!(state.ended_by_runtime, None, "case {index}");
        assert_eq!(state.now, ended_at, "case {index}");
    }
    assert_eq!(launcher.launches(), 4);

    let id = InputBridgeRequestId::numbered(1);
    let handshake = |line: &str| read_inputbridge_handshake_answer(line.as_bytes(), &id);
    assert_eq!(
        handshake(samples::BUSY),
        Ok(InputBridgeAnswer::Failed(busy))
    );
    assert_eq!(
        handshake(&answer(samples::PONG, "r1")),
        Ok(InputBridgeAnswer::Done(()))
    );
    assert_eq!(
        handshake(&answer(samples::PONG, "__v2_init__")),
        Err(InputBridgeUnreadable::OutputUnexpected)
    );
    assert_eq!(
        handshake(&answer(samples::PONG, "r2")),
        Err(InputBridgeUnreadable::IdMismatch)
    );
    assert_eq!(
        read_inputbridge_touch_answer(samples::BUSY.as_bytes(), &id),
        Err(InputBridgeUnreadable::IdMismatch)
    );
}

/// The four steps of a session each run apart, on one session: open (hello and ping), the
/// session's capabilities (the screen's size, its rotation, its display since 0.12.206 and the most
/// contacts read, nothing else), Workflow #515 FREE-TOUCH: the screen's step (the `capabilities`
/// again, its screen the frame's, in the bind's place), two gestures and no unbind, then the close
/// (exit 0, nothing met). Every request's id is once in the session and of 1 to 96 characters; no
/// frame carries a binding's generation; the first gesture's frames share g1, the second's g2.
#[test]
fn t1a_3_the_steps_run_apart_on_one_session_each_id_once_each_gesture_its_own_id() {
    let launcher = ScriptedLauncher::with(vec![Script::session(vec![
        Reply::done(samples::CAPABILITIES),
        Reply::done(samples::SCREEN),
        Reply::done(samples::DOWN_DONE),
        Reply::done(samples::UP_DONE),
        Reply::done(samples::DOWN_DONE),
        Reply::done(samples::MOVE_DONE),
        Reply::done(samples::UP_DONE),
    ])]);
    let source = source(&launcher);
    let session = inputbridge_open(&source).expect("a session");
    let (session, capabilities) = session.capabilities().expect("its capabilities");
    assert_eq!(
        capabilities,
        InputBridgeAnswer::Done(InputBridgeCapabilities {
            width: 2412,
            height: 1080,
            rotation: 1,
            max_pointers: 10,
            display_id: Some(0),
        })
    );
    assert!(!format!("{capabilities:?}").contains("neutral_touch"));
    let (session, screen) = inputbridge_screen(session, FRAME).expect("the frame's screen");
    assert_eq!(
        screen,
        InputBridgeCapabilities {
            width: 2400,
            height: 1080,
            rotation: 1,
            max_pointers: 10,
            display_id: Some(0),
        }
    );
    let tapped = InputBridgePlan::of(&tap(1200, 540), FRAME).expect("a tap");
    let swiped = InputBridgePlan::of(
        &InputBridgeGesture::Swipe {
            from: (300, 540),
            to: (400, 540),
            duration_ms: 16,
        },
        FRAME,
    )
    .expect("a swipe");
    let session = inputbridge_stroke(session, &tapped).expect("tapped");
    let session = inputbridge_stroke(session, &swiped).expect("swiped");
    assert!(!session.closing());
    let end = inputbridge_close(session, None);
    assert_eq!(end.failure, None);
    assert_eq!(end.closing, None);
    assert!(end.unconfirmed.is_none());
    assert_eq!(
        launcher.written(0),
        [
            (ms(699), ping_line("r1")),
            (ms(711), capabilities_line("r2")),
            (ms(723), capabilities_line("r3")),
            (
                ms(735),
                frame_line("r4", "down", "g1", true, (1200, 540), 1)
            ),
            (ms(797), frame_line("r5", "up", "g1", true, (1200, 540), 0)),
            (ms(809), frame_line("r6", "down", "g2", true, (300, 540), 1)),
            (
                ms(837),
                frame_line("r7", "move", "g2", false, (400, 540), 1)
            ),
            (ms(849), frame_line("r8", "up", "g2", true, (400, 540), 0)),
        ]
    );
    let lines = launcher.lines(0);
    let ids = lines
        .iter()
        .map(String::as_str)
        .map(request_id)
        .collect::<Vec<_>>();
    assert!(
        ids.iter()
            .enumerate()
            .all(|(index, id)| (1..=96).contains(&id.len()) && !ids[..index].contains(id))
    );
    assert_eq!(launcher.ended_by_runtime(0), None);
}

/// A refusal whose connection stays alive leaves the session usable: (Workflow #515 FREE-TOUCH)
/// the `capabilities` refused (UNKNOWN_COMMAND) hand the session back running and are asked again
/// on it; a down refused for a layout changed (LAYOUT_OR_DEVICE_CHANGED) pressed nothing, its up
/// never sent; the close reads exit 2, as a session that refused calls for: nothing met.
#[test]
fn t1a_4_a_refusal_that_keeps_the_connection_leaves_the_session_usable_and_no_frame_follows() {
    let launcher = ScriptedLauncher::with(vec![Script::session(vec![
        Reply::done(samples::UNKNOWN_COMMAND),
        Reply::done(samples::SCREEN),
        Reply::done(samples::DOWN_LAYOUT_CHANGED),
    ])]);
    let source = source(&launcher);
    let rejected = InputBridgeDisposition::RejectedNotExecuted;
    let session = inputbridge_open(&source).expect("a session");
    let InputBridgeStepFailed::Running { session, failure } =
        inputbridge_screen(session, FRAME).expect_err("no screen")
    else {
        panic!("the session runs on");
    };
    assert_eq!(
        failure,
        InputBridgeTouchFailure::answered(
            InputBridgeStep::BeforeDown,
            refused(Some(InputBridgeFailureWord::UnknownCommand), rejected),
        )
    );
    assert_eq!(
        (failure.class, failure.problem),
        (
            InputBridgeTouchClass::PressedNothing,
            InputBridgeTouchProblem::CapabilitiesRefused
        )
    );
    assert!(!session.closing());
    let (session, _) = inputbridge_screen(*session, FRAME).expect("the frame's screen");
    let tapped = InputBridgePlan::of(&tap(1200, 540), FRAME).expect("a tap");
    let InputBridgeStepFailed::Running { session, failure } =
        inputbridge_stroke(session, &tapped).expect_err("a layout changed")
    else {
        panic!("the session runs on");
    };
    assert_eq!(
        failure,
        InputBridgeTouchFailure::answered(
            InputBridgeStep::Down,
            refused(
                Some(InputBridgeFailureWord::LayoutOrDeviceChanged),
                rejected
            ),
        )
    );
    assert_eq!(
        (failure.class, failure.problem),
        (
            InputBridgeTouchClass::PressedNothing,
            InputBridgeTouchProblem::LayoutChanged
        )
    );
    assert!(!session.closing());
    assert_eq!(session.expected_exit(), InputBridgeSessionExit::Refused);
    let end = inputbridge_close(*session, Some(failure));
    assert_eq!(end.failure, Some(failure));
    assert_eq!(end.closing, None);
    assert_eq!(
        launcher.lines(0),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            capabilities_line("r3"),
            down_line("r4", (1200, 540)),
        ]
    );
    assert_eq!(launcher.ended_by_runtime(0), None);
}

/// A word that closes the connection (PROTOCOL_VIOLATION, REQUEST_LIMIT_EXCEEDED, CLEANUP_FAILED,
/// DISPATCH_FAILED, SESSION_RETIRED, and BUSY) ends the session: the down refused pressed nothing,
/// the module's own end read with the exit it calls for (3, and 2 for BUSY: nothing met), the
/// child not ended by the Runtime, and the gesture never asked again. At the steps the session says
/// it is closing.
#[test]
fn t1a_5_a_word_that_closes_the_connection_ends_the_session_and_is_never_asked_again() {
    let words = [
        (InputBridgeFailureWord::ProtocolViolation, 3),
        (InputBridgeFailureWord::RequestLimitExceeded, 3),
        (InputBridgeFailureWord::CleanupFailed, 3),
        (InputBridgeFailureWord::DispatchFailed, 3),
        (InputBridgeFailureWord::SessionRetired, 3),
        (InputBridgeFailureWord::Busy, 2),
    ];
    let launcher = ScriptedLauncher::with(
        words
            .iter()
            .map(|(word, exit)| {
                Script::session(vec![
                    Reply::done(samples::SCREEN),
                    Reply::closing(&samples::closing(word.spelling()), *exit),
                ])
            })
            .collect(),
    );
    let gestures = source(&launcher);
    let rejected = InputBridgeDisposition::RejectedNotExecuted;
    for (index, (word, _)) in words.into_iter().enumerate() {
        let end = gesture_on(&gestures, FRAME, &tap(1200, 540));
        let expected = InputBridgeTouchFailure::answered(
            InputBridgeStep::Down,
            closed_by(Some(word), rejected),
        );
        assert_eq!(end.result, Err(expected), "{word:?}");
        assert_eq!(
            (expected.class, expected.problem),
            (
                InputBridgeTouchClass::PressedNothing,
                InputBridgeTouchProblem::TouchRejected
            ),
            "{word:?}"
        );
        assert!(end.asked_again.is_empty(), "{word:?}");
        assert_eq!(end.closing, None, "{word:?}");
        assert_eq!(launcher.launches(), index + 1, "{word:?}");
        assert_eq!(launcher.ended_by_runtime(index), None, "{word:?}");
        assert_eq!(
            launcher.lines(index),
            [
                ping_line("r1"),
                capabilities_line("r2"),
                down_line("r3", (1200, 540))
            ],
            "{word:?}"
        );
    }

    let launcher = ScriptedLauncher::with(vec![Script::session(vec![
        Reply::done(samples::SCREEN),
        Reply::closing(&samples::closing("DISPATCH_FAILED"), 3),
    ])]);
    let session = inputbridge_open(&source(&launcher)).expect("a session");
    let (session, _) = inputbridge_screen(session, FRAME).expect("the frame's screen");
    let tapped = InputBridgePlan::of(&tap(1200, 540), FRAME).expect("a tap");
    let InputBridgeStepFailed::Running { session, failure } =
        inputbridge_stroke(session, &tapped).expect_err("a fatal word")
    else {
        panic!("the child ends by itself");
    };
    assert!(session.closing());
    assert_eq!(session.expected_exit(), InputBridgeSessionExit::Fatal);
    let end = inputbridge_close(*session, Some(failure));
    assert_eq!(end.closing, None);
    assert_eq!(launcher.ended_by_runtime(0), None);
}

/// A gesture whose outcome is not known is never asked again, even by a source that asks again:
/// a down answered TRANSPORT_UNKNOWN_OUTCOME (UNKNOWN; the module ends with exit 4, as it calls
/// for), a session whose output broke after the down was written, a down past its wait, and a move
/// answered TRANSPORT_UNKNOWN_OUTCOME. Nothing after the frame is sent.
#[test]
fn t1a_6_an_outcome_not_known_is_never_asked_again() {
    let transport = samples::closing("TRANSPORT_UNKNOWN_OUTCOME");
    let launcher = ScriptedLauncher::with(vec![
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::closing(&transport, 4),
        ]),
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::Gone { after: ms(30) },
        ]),
        Script::session(vec![Reply::done(samples::SCREEN), Reply::Silent]),
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::done(samples::DOWN_DONE),
            Reply::closing(&transport, 4),
        ]),
    ]);
    let source = source(&launcher);
    let swipe = InputBridgeGesture::Swipe {
        from: (300, 540),
        to: (800, 540),
        duration_ms: 80,
    };
    let unknown = closed_by(
        Some(InputBridgeFailureWord::TransportUnknownOutcome),
        InputBridgeDisposition::Unknown,
    );
    let cases = [
        (
            tap(1200, 540),
            InputBridgeTouchFailure::answered(InputBridgeStep::Down, unknown),
            None,
            3,
        ),
        (
            tap(1200, 540),
            failure(
                InputBridgeStep::Down,
                InputBridgeTouchProblem::SessionEnded,
                child(InputBridgeChildProblem::AnswerIncomplete),
            ),
            Some(ms(753)),
            3,
        ),
        (
            tap(1200, 540),
            failure(
                InputBridgeStep::Down,
                InputBridgeTouchProblem::NoAnswerInTime,
                child(InputBridgeChildProblem::NoAnswerInTime),
            ),
            Some(ms(2_723)),
            3,
        ),
        (
            swipe,
            InputBridgeTouchFailure::answered(InputBridgeStep::AfterDown, unknown),
            None,
            4,
        ),
    ];
    for (index, (gesture, expected, ended_by_runtime, sent)) in cases.into_iter().enumerate() {
        let end = gesture_on(&source, FRAME, &gesture);
        assert_eq!(end.result, Err(expected), "case {index}");
        assert_eq!(
            expected.class,
            InputBridgeTouchClass::Unknown,
            "case {index}"
        );
        assert!(end.asked_again.is_empty(), "case {index}");
        assert_eq!(end.closing, None, "case {index}");
        assert_eq!(launcher.launches(), index + 1, "case {index}");
        assert_eq!(
            launcher.ended_by_runtime(index),
            ended_by_runtime,
            "case {index}"
        );
        assert_eq!(launcher.lines(index).len(), sent, "case {index}");
    }
    assert_eq!(
        InputBridgeTouchFailure::answered(InputBridgeStep::Down, unknown).problem,
        InputBridgeTouchProblem::OutcomeUnknown
    );
}

/// A session's own exit is one of four: 0 every request done, 2 a refusal, 3 a fatal word, 4 an
/// outcome its transport lost; any other is not known (no failure's exit is 1 any more). A close
/// reads the one the session's answers call for without a word: 0 after a gesture done, 2 after a
/// refusal; any other is kept apart (`ExitUnexpected`), the gesture's result unchanged: 2, 4 or 1
/// after a gesture done, 0 or 1 after a refusal, 2 after a fatal word.
#[test]
fn t1a_7_the_sessions_exit_is_read_by_its_four_statuses() {
    for (status, exit) in [
        (0, InputBridgeSessionExit::Done),
        (2, InputBridgeSessionExit::Refused),
        (3, InputBridgeSessionExit::Fatal),
        (4, InputBridgeSessionExit::TransportUnknown),
    ] {
        assert_eq!(InputBridgeSessionExit::of(status), exit);
        assert_eq!(exit.status(), Some(status));
    }
    for status in [1, 5, 75, 76, 127, 255, -1] {
        assert_eq!(
            InputBridgeSessionExit::of(status),
            InputBridgeSessionExit::Other,
            "{status}"
        );
    }
    assert_eq!(InputBridgeSessionExit::Other.status(), None);

    let refused_screen = || Script::session(vec![Reply::done(samples::UNKNOWN_COMMAND)]);
    let fatal = Script::session(vec![
        Reply::done(samples::SCREEN),
        Reply::closing(&samples::closing("CLEANUP_FAILED"), 2),
    ]);
    let launcher = ScriptedLauncher::with(vec![
        gesture_session(0).closing_with(0),
        refused_screen(),
        gesture_session(0).closing_with(2),
        gesture_session(0).closing_with(4),
        gesture_session(0).closing_with(1),
        refused_screen().closing_with(0),
        refused_screen().closing_with(1),
        fatal,
    ]);
    let cases = [
        (true, None),
        (false, None),
        (true, Some(2)),
        (true, Some(4)),
        (true, Some(1)),
        (false, Some(0)),
        (false, Some(1)),
        (false, Some(2)),
    ];
    for (index, (done, unexpected)) in cases.into_iter().enumerate() {
        let end = once(&launcher, &tap(1200, 540));
        assert_eq!(end.result.is_ok(), done, "case {index}");
        assert_eq!(
            end.closing,
            unexpected.map(|exit| InputBridgeClosing::ExitUnexpected { exit }),
            "case {index}"
        );
        assert_eq!(launcher.ended_by_runtime(index), None, "case {index}");
    }
}

/// A `code` that is none of the module's words is an outcome not known whatever the disposition
/// beside it: at the session's `capabilities` (Workflow #515 FREE-TOUCH: in the bind's place;
/// nothing pressed, not asked again), at the down (REJECTED_NOT_EXECUTED beside it: not known) and
/// at a move (CANCELLED_CLEANED beside it: not known). The word is carried nowhere.
#[test]
fn t1a_8_a_code_that_is_none_of_the_modules_words_is_an_outcome_not_known() {
    let unknown = |sample: &str, code: &str| {
        sample.replace(
            &format!("\"code\":\"{code}\""),
            "\"code\":\"NEUTRAL_UNKNOWN_CODE\"",
        )
    };
    let launcher = ScriptedLauncher::with(vec![
        Script::session(vec![Reply::done(&unknown(
            samples::UNKNOWN_COMMAND,
            "UNKNOWN_COMMAND",
        ))]),
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::done(&unknown(samples::DOWN_REJECTED_L3, "REJECTED_L3")),
        ]),
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::done(samples::DOWN_DONE),
            Reply::done(&unknown(
                samples::MOVE_LAYOUT_CHANGED,
                "LAYOUT_OR_DEVICE_CHANGED",
            )),
        ]),
    ]);
    let source = source(&launcher);
    let rejected = InputBridgeDisposition::RejectedNotExecuted;
    let cleaned = InputBridgeDisposition::CancelledCleaned;
    let swipe = InputBridgeGesture::Swipe {
        from: (300, 540),
        to: (800, 540),
        duration_ms: 80,
    };
    for (index, (gesture, expected, class)) in [
        (
            tap(1200, 540),
            InputBridgeTouchFailure::answered(InputBridgeStep::BeforeDown, refused(None, rejected)),
            InputBridgeTouchClass::PressedNothing,
        ),
        (
            tap(1200, 540),
            InputBridgeTouchFailure::answered(InputBridgeStep::Down, refused(None, rejected)),
            InputBridgeTouchClass::Unknown,
        ),
        (
            swipe,
            InputBridgeTouchFailure::answered(InputBridgeStep::AfterDown, refused(None, cleaned)),
            InputBridgeTouchClass::Unknown,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let end = gesture_on(&source, FRAME, &gesture);
        assert_eq!(end.result, Err(expected), "case {index}");
        assert_eq!(
            (expected.class, expected.problem),
            (class, InputBridgeTouchProblem::OutcomeUnknown),
            "case {index}"
        );
        assert!(end.asked_again.is_empty(), "case {index}");
        assert_eq!(end.closing, None, "case {index}");
        assert_eq!(launcher.launches(), index + 1, "case {index}");
        assert!(!format!("{end:?}").contains("NEUTRAL_UNKNOWN_CODE"));
    }
}

/// Workflow #515 ACIPB-T1A's fix (the coordinator's work order of 12-16 on its review): a session
/// that ends after its hello and before the handshake's answer is read by its exit marker, even
/// through a source that asks again. No line after the hello and exit 2 (as the module ends while
/// another writer holds the seat), whether the ping was written or the module had ended before it
/// could be, is `TouchOwnerBusy`; exit 1, an output that ended with no marker (its child then
/// ended by the Runtime) and a ping not answered within 2 s (the child ended) are
/// `HandshakeRefused`, the handshake not done. The runner's cause is beside, nothing was pressed,
/// and none is asked again: one child each, nothing but the ping sent.
#[test]
fn t1a_10_a_session_that_ends_at_the_handshake_is_read_by_its_exit_and_never_asked_again() {
    let hello_then_end = |after_ms: u64, exit: i32| {
        Script::starting(Start::Lines {
            lines: vec![(HELLO_AT, samples::HELLO.to_owned())],
            end: (HELLO_AT + ms(after_ms), exit),
        })
    };
    let ping_answered = |reply: Reply| Script {
        replies: vec![reply],
        ..Script::starting(Start::Hello {
            at: HELLO_AT,
            line: samples::HELLO.to_owned(),
        })
    };
    let launcher = ScriptedLauncher::with(vec![
        hello_then_end(1, 2),
        hello_then_end(0, 2),
        hello_then_end(1, 1),
        ping_answered(Reply::Gone { after: ms(1) }),
        ping_answered(Reply::Silent),
    ]);
    let source = source(&launcher);
    let before = InputBridgeStep::BeforeDown;
    let ended = |exit| Some(InputBridgeProblem::HandshakeEnded { exit });
    let cases = [
        (
            failure(before, InputBridgeTouchProblem::TouchOwnerBusy, ended(2)),
            1,
            None,
        ),
        (
            failure(before, InputBridgeTouchProblem::TouchOwnerBusy, ended(2)),
            0,
            None,
        ),
        (
            failure(before, InputBridgeTouchProblem::HandshakeRefused, ended(1)),
            1,
            None,
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::HandshakeRefused,
                child(InputBridgeChildProblem::AnswerIncomplete),
            ),
            1,
            Some(ms(700)),
        ),
        (
            failure(
                before,
                InputBridgeTouchProblem::HandshakeRefused,
                child(InputBridgeChildProblem::NoAnswerInTime),
            ),
            1,
            Some(ms(2_699)),
        ),
    ];
    for (index, (expected, sent, ended_by_runtime)) in cases.into_iter().enumerate() {
        let end = gesture_on(&source, FRAME, &tap(1200, 540));
        assert_eq!(end.result, Err(expected), "case {index}");
        assert_eq!(
            expected.class,
            InputBridgeTouchClass::PressedNothing,
            "case {index}"
        );
        assert!(end.asked_again.is_empty(), "case {index}");
        assert_eq!(end.closing, None, "case {index}");
        assert!(end.unconfirmed.is_none(), "case {index}");
        assert_eq!(launcher.launches(), index + 1, "case {index}: one child");
        let lines = launcher.lines(index);
        assert_eq!(lines.len(), sent, "case {index}");
        assert!(
            lines.iter().all(|line| *line == ping_line("r1")),
            "case {index}"
        );
        assert_eq!(
            launcher.ended_by_runtime(index),
            ended_by_runtime,
            "case {index}"
        );
    }
}

/// Workflow #515 ACIPB-T1A's fix: once a frame failed after something may have been pressed, the
/// gesture's step closes the session itself and hands back the ask's end, never the session: a
/// move cancelled and cleaned (the gesture lifted), a down answered UNKNOWN
/// (TRANSPORT_UNKNOWN_OUTCOME, its connection closing: not known) and an up done with a contact
/// still down (not known) each end with the failure, its class unchanged. The session's input was
/// closed (so that the phone cancels a contact left down) and its end read with the exit its
/// answers call for (2, 4 and 0: nothing met), the child not ended by the Runtime, and no request
/// was written after the failing frame.
#[test]
fn t1a_11_a_frame_that_failed_after_the_press_closes_its_session_in_the_step() {
    let still_down =
        samples::UP_DONE.replace("\"active_pointer_count\":0", "\"active_pointer_count\":1");
    let launcher = ScriptedLauncher::with(vec![
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::done(samples::DOWN_DONE),
            Reply::done(samples::MOVE_LAYOUT_CHANGED),
        ]),
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::closing(&samples::closing("TRANSPORT_UNKNOWN_OUTCOME"), 4),
        ]),
        Script::session(vec![
            Reply::done(samples::SCREEN),
            Reply::done(samples::DOWN_DONE),
            Reply::done(&still_down),
        ]),
    ]);
    let source = source(&launcher);
    let swipe = InputBridgeGesture::Swipe {
        from: (300, 540),
        to: (800, 540),
        duration_ms: 80,
    };
    let cases = [
        (
            swipe,
            InputBridgeTouchFailure::answered(
                InputBridgeStep::AfterDown,
                refused(
                    Some(InputBridgeFailureWord::LayoutOrDeviceChanged),
                    InputBridgeDisposition::CancelledCleaned,
                ),
            ),
            InputBridgeTouchClass::Lifted,
            vec![
                ping_line("r1"),
                capabilities_line("r2"),
                down_line("r3", (300, 540)),
                move_line("r4", (400, 540)),
            ],
        ),
        (
            tap(1200, 540),
            InputBridgeTouchFailure::answered(
                InputBridgeStep::Down,
                closed_by(
                    Some(InputBridgeFailureWord::TransportUnknownOutcome),
                    InputBridgeDisposition::Unknown,
                ),
            ),
            InputBridgeTouchClass::Unknown,
            vec![
                ping_line("r1"),
                capabilities_line("r2"),
                down_line("r3", (1200, 540)),
            ],
        ),
        (
            tap(1200, 540),
            failure(
                InputBridgeStep::AfterDown,
                InputBridgeTouchProblem::StillPressed,
                None,
            ),
            InputBridgeTouchClass::Unknown,
            vec![
                ping_line("r1"),
                capabilities_line("r2"),
                down_line("r3", (1200, 540)),
                up_line("r4", (1200, 540)),
            ],
        ),
    ];
    for (index, (gesture, expected, class, lines)) in cases.into_iter().enumerate() {
        let session = inputbridge_open(&source).expect("a session");
        let (session, _) = inputbridge_screen(session, FRAME).expect("the frame's screen");
        let plan = InputBridgePlan::of(&gesture, FRAME).expect("a plan");
        let InputBridgeStepFailed::Over(end) =
            inputbridge_stroke(session, &plan).expect_err("a frame failed")
        else {
            panic!("case {index}: the session is closed in the step, never handed back");
        };
        assert_eq!(end.failure, Some(expected), "case {index}");
        assert_eq!(expected.class, class, "case {index}");
        assert_eq!(end.closing, None, "case {index}");
        assert!(end.unconfirmed.is_none(), "case {index}");
        assert_eq!(launcher.lines(index), lines, "case {index}");
        let state = launcher.state(index);
        let state = lock(&state);
        assert!(state.input_closed, "case {index}");
        assert_eq!(state.ended_by_runtime, None, "case {index}");
    }
    assert_eq!(launcher.launches(), 3);
}

/// Workflow #515 ACIPB-T1A's fix: once an answer said the session's connection is closing, nothing
/// more is written to it. A down refused with DISPATCH_FAILED, closing (nothing pressed: the step
/// hands the session back, closing), then `capabilities` asked of it (Workflow #515 FREE-TOUCH: an
/// unbind before) are refused unwritten (`RequestNotWritten`): the module's own end is read (at 40
/// ms after that answer), nothing left unconfirmed, the child not ended by the Runtime, and the
/// session's lines stop at the down.
#[test]
fn t1a_12_nothing_is_written_to_a_session_whose_connection_is_closing() {
    let launcher = ScriptedLauncher::with(vec![Script::session(vec![
        Reply::done(samples::SCREEN),
        Reply::closing(&samples::closing("DISPATCH_FAILED"), 3),
    ])]);
    let session = inputbridge_open(&source(&launcher)).expect("a session");
    let (session, _) = inputbridge_screen(session, FRAME).expect("the frame's screen");
    let tapped = InputBridgePlan::of(&tap(1200, 540), FRAME).expect("a tap");
    let InputBridgeStepFailed::Running { session, failure } =
        inputbridge_stroke(session, &tapped).expect_err("a fatal word")
    else {
        panic!("nothing pressed: the session is handed back");
    };
    assert_eq!(
        failure,
        InputBridgeTouchFailure::answered(
            InputBridgeStep::Down,
            closed_by(
                Some(InputBridgeFailureWord::DispatchFailed),
                InputBridgeDisposition::RejectedNotExecuted,
            ),
        )
    );
    assert_eq!(failure.class, InputBridgeTouchClass::PressedNothing);
    assert!(session.closing());
    let unwritten = (*session)
        .capabilities()
        .expect_err("a closing session takes no request");
    assert_eq!(
        unwritten.problem,
        InputBridgeProblem::Child(InputBridgeChildProblem::RequestNotWritten)
    );
    assert!(unwritten.unconfirmed.is_none());
    assert_eq!(
        launcher.lines(0),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            down_line("r3", (1200, 540))
        ]
    );
    let state = launcher.state(0);
    let state = lock(&state);
    assert!(state.input_closed);
    assert_eq!(state.ended_by_runtime, None);
    assert_eq!(state.now, ms(775));
}
