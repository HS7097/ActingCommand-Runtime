// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 ACIPB-WIRE: the touch backend `acipb` over S1a's scripted adb (`super`; the gate of
// the capture `acipb` is Workflow #515 S2d's, on S2c's stage): each child keeps its own time, moved
// only by the Runtime's waits for a line and its pauses, so no clock is read and nothing sleeps; its
// lines are the samples of protocol version 2 with their identifiers replaced (`super::samples`). No
// device is reached; the serial is a neutral fake and no phone is named. Workflow #515 ACIPB-KEEP:
// the touch keeps its open's session, so a gesture's lines follow the open's on the fourth child,
// and the kept session answers them.

use super::super::acipb::{AcipbTouchOpened, acipb_gesture_refusal, open_acipb_touch};
use super::super::command::InputBridgeCommand;
use super::super::gesture::InputBridgeGesture;
use super::{
    ALIAS, HELLO_AT, Reply, SERIAL, Script, ScriptedLauncher, Start, busy_session,
    capabilities_line, down_line, frame_line, marker, ping_line, samples, serial, source, up_line,
};
use crate::{
    AcipbLanding, AcipbProblem, AdbConfig, CaptureRotation, DeviceError, DeviceKey, DeviceResult,
    InputBackend, InputFrameShape, SegmentedSwipeEvent, TouchBackendChoice, handset_label,
};
use actingcommand_contract::{
    BackendInputGeometryObservation, BackendObservationStatus, FencedWrite,
};
use std::sync::Arc;

/// Handset 1's three status answers, each a one-shot child that passes the self-check.
fn self_check() -> Vec<Script> {
    samples::HANDSETS[0]
        .iter()
        .map(|status| Script::once(format!("{status}{}", marker(0))))
        .collect()
}

/// The self-check's children, then the open's session: its handshake's ping answered done, then
/// the capabilities' sample (2412 x 1080, rotation 1), then (Workflow #515 ACIPB-KEEP) `replies`,
/// the kept session's answers to the gestures that follow.
fn opening_with(replies: Vec<Reply>) -> Vec<Script> {
    let mut scripts = self_check();
    let mut answered = vec![Reply::done(samples::CAPABILITIES)];
    answered.extend(replies);
    scripts.push(Script::session(answered));
    scripts
}

/// The self-check's children, then the open's session, which answers nothing after its handshake.
fn opening() -> Vec<Script> {
    opening_with(Vec::new())
}

/// The touch of `launcher`'s phone opened by its handshake, with its hello's idle time (Workflow
/// #515 FREE-TOUCH: given no application, which it binds no more).
fn open(launcher: &Arc<ScriptedLauncher>) -> DeviceResult<AcipbTouchOpened> {
    open_acipb_touch(source(launcher), AdbConfig::default())
}

/// The touch opened, Workflow #515 ACIPB-KEEP: its kept session answering `replies` to its inputs.
fn opened(replies: Vec<Reply>) -> (Arc<ScriptedLauncher>, Box<dyn InputBackend>) {
    let launcher = ScriptedLauncher::with(opening_with(replies));
    let Ok(touch) = open(&launcher) else {
        panic!("the handshake passes");
    };
    (launcher, touch.opened.backend)
}

/// The open's failure, which a handshake not done is.
fn open_failure(scripts: Vec<Script>) -> (Arc<ScriptedLauncher>, DeviceError) {
    let launcher = ScriptedLauncher::with(scripts);
    let Err(error) = open(&launcher) else {
        panic!("the open fails");
    };
    (launcher, error)
}

/// A scheduler-shaped step witness, test-only like the device crate's other gates' own.
#[cfg(test)]
fn witness() -> FencedWrite {
    let issuer = actingcommand_contract::IdentifierIssuer::new().expect("ids");
    actingcommand_contract::issue_fenced_write(
        actingcommand_contract::LeaseToken::new(
            *issuer.mint_owner_epoch().expect("epoch").transport(),
            *issuer.mint_lease_id().expect("lease").transport(),
            *issuer.mint_instance_id().expect("instance").transport(),
            *issuer.mint_holder_id().expect("holder").transport(),
            100,
        )
        .expect("test step token"),
        1,
        std::num::NonZeroU64::new(1).expect("step"),
        actingcommand_contract::FencedWritePurpose::Business,
    )
}

/// The frame the samples' `SCREEN` answers (Workflow #515 FREE-TOUCH; the bind's before): 2400 x
/// 1080, turned a quarter (rotation 1).
fn frame() -> Option<InputFrameShape> {
    Some(InputFrameShape {
        width: 2400,
        height: 1080,
        rotation: Some(CaptureRotation::R90),
    })
}

/// The cause and the label an ACIPB failure carries.
fn cause(error: &DeviceError) -> Option<(AcipbProblem, String)> {
    error
        .acipb_failure()
        .map(|failure| (failure.problem, failure.device_label.clone()))
}

/// The open's handshake (the self-check, then one session's hello, ping and capabilities) opens the
/// touch: its report names `acipb`, its input check passed, the screen its capabilities answered
/// (natural 1080 x 2412, turned 90 degrees), and nothing of the phone's own text or its serial.
/// Fix round 1: a self-check that noted nothing leaves the report without a warning (the protocol
/// it spoke is none), and the open hands back its hello's idle time (10 s), which the admission of
/// each gesture compares its plan with. The children are the three status commands, then the
/// session, whose only requests are the ping and the capabilities; nothing reads a property of
/// the phone.
#[test]
fn acipb_wire_1_the_touchs_open_is_its_handshake_and_records_its_screen() {
    let launcher = ScriptedLauncher::with(opening());
    let Ok(touch) = open(&launcher) else {
        panic!("the handshake passes");
    };
    assert_eq!(touch.idle_timeout, std::time::Duration::from_millis(10_000));
    let report = &touch.opened.observation.report;
    assert_eq!(report.requested, "acipb");
    assert_eq!(report.selected.as_deref(), Some("acipb"));
    assert_eq!(report.status, BackendObservationStatus::Passed);
    assert_eq!(report.connection, BackendObservationStatus::Passed);
    assert_eq!(report.input_check, BackendObservationStatus::Passed);
    assert_eq!(report.capture_check, BackendObservationStatus::Unknown);
    assert_eq!(
        report.input_geometry,
        Some(BackendInputGeometryObservation {
            natural_max_x: 1080,
            natural_max_y: 2412,
            rotation_degrees: 90,
        })
    );
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(report.dropped_warnings, 0);
    let shown = format!("{report:?}");
    for text in [SERIAL, "neutral_touch", "system_server", "CLOCK_MONOTONIC"] {
        assert!(!shown.contains(text), "the report holds {text}");
    }
    assert_eq!(launcher.launches(), 4);
    let serial = serial();
    for (index, command) in [
        InputBridgeCommand::PolicyStatus,
        InputBridgeCommand::AdbRootStatus,
        InputBridgeCommand::TouchStatus,
        InputBridgeCommand::Session,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(launcher.arguments(index), command.adb_arguments(&serial));
    }
    assert_eq!(
        launcher.lines(3),
        [ping_line("r1"), capabilities_line("r2")]
    );
}

/// Every handshake not done is the open's failure with one cause, the handset's label beside it
/// and its report failed: another writer's seat (`writer_busy`, landing on `device_in_use`, one
/// session and never another), a hello that says input is not available (`input_unavailable`,
/// landing on `device_asleep`: nothing more sent), a hello without version 2, a first line that is
/// no hello, no hello at all, a session that ended before its hello (each landing on the open's own
/// code), and a quarantine the self-check reads (no session started).
#[test]
fn acipb_wire_2_a_handshake_not_done_is_the_opens_failure_with_its_cause() {
    let hello = |line: String| Script::starting(Start::Hello { at: HELLO_AT, line });
    let with = |session: Script| {
        let mut scripts = self_check();
        scripts.push(session);
        scripts
    };
    let quarantined = vec![Script::once(format!(
        "{}{}",
        samples::HANDSETS[0][0].replace("\"state\":\"ACTIVE\"", "\"state\":\"FAILED_QUARANTINED\""),
        marker(0)
    ))];
    let cases = [
        (with(busy_session()), AcipbProblem::WriterBusy, 4),
        (
            with(hello(samples::HELLO.replace(
                "\"input_available\":true",
                "\"input_available\":false",
            ))),
            AcipbProblem::InputUnavailable,
            4,
        ),
        (
            with(hello(samples::HELLO.replace(
                "\"supported_protocol_versions\":[2]",
                "\"supported_protocol_versions\":[1]",
            ))),
            AcipbProblem::VersionUnsupported,
            4,
        ),
        (
            with(hello(samples::PONG.to_owned())),
            AcipbProblem::NotHello,
            4,
        ),
        (
            with(Script::starting(Start::Silent)),
            AcipbProblem::NoHello,
            4,
        ),
        (
            with(Script::starting(Start::End {
                at: HELLO_AT,
                exit: 1,
            })),
            AcipbProblem::EndedBeforeHello,
            4,
        ),
        (quarantined, AcipbProblem::PolicyQuarantined, 1),
    ];
    for (scripts, problem, launches) in cases {
        let (launcher, error) = open_failure(scripts);
        assert_eq!(
            cause(&error),
            Some((problem, handset_label(ALIAS))),
            "{problem}"
        );
        assert_eq!(launcher.launches(), launches, "{problem}: asked once");
        assert_eq!(
            error.acipb_failure().expect("open cause").no_press,
            matches!(
                problem,
                AcipbProblem::WriterBusy
                    | AcipbProblem::InputUnavailable
                    | AcipbProblem::VersionUnsupported
                    | AcipbProblem::PolicyQuarantined
            )
            .then_some(crate::AcipbNoPress::Opening),
            "{problem}: only an observed refusal"
        );
        let observations = error.backend_open_observations();
        let [observation] = observations else {
            panic!("{problem}: one open report: {observations:?}");
        };
        assert_eq!(observation.report.requested, "acipb", "{problem}");
        assert_eq!(
            observation.report.status,
            BackendObservationStatus::Failed,
            "{problem}"
        );
        assert!(
            !format!("{:?}", observation.report).contains(SERIAL),
            "{problem}"
        );
        if launches == 4 {
            // The session wrote at most the handshake's ping: nothing else, no hello of its own.
            assert!(
                launcher
                    .lines(3)
                    .iter()
                    .all(|line| *line == ping_line("r1")),
                "{problem}: {:?}",
                launcher.lines(3)
            );
        }
    }
    // The same seat word is not a definite refusal without its disposition
    // and a confirmed close. A lost capabilities reply is not a refusal either.
    let unknown = Script {
        replies: vec![Reply::closing(
            &samples::BUSY.replace("REJECTED_NOT_EXECUTED", "UNKNOWN"),
            2,
        )],
        ..hello(samples::HELLO.to_owned())
    };
    let unconfirmed = Script {
        replies: vec![Reply::done(samples::BUSY)],
        on_close: None,
        ..hello(samples::HELLO.to_owned())
    }
    .unconfirmed();
    for (script, problem, known, pending) in [
        (unknown, AcipbProblem::WriterBusy, false, false),
        (unconfirmed, AcipbProblem::WriterBusy, false, true),
        (
            Script::session(vec![Reply::Silent]),
            AcipbProblem::CapabilitiesUnanswered,
            false,
            false,
        ),
        (
            Script::session(vec![Reply::done(samples::UNKNOWN_COMMAND)]),
            AcipbProblem::CapabilitiesUnanswered,
            true,
            false,
        ),
    ] {
        let (launcher, error) = open_failure(with(script));
        let detail = error.acipb_failure().expect("handshake failure");
        assert_eq!(
            (detail.problem, detail.no_press),
            (problem, known.then_some(crate::AcipbNoPress::Opening))
        );
        assert_eq!(
            error.resource_quiescence() == Some(crate::DeviceResourceQuiescence::Unconfirmed),
            pending
        );
        assert_eq!(launcher.launches(), 4);
        assert!(launcher.lines(3).len() <= 2);
    }
    assert_eq!(AcipbProblem::WriterBusy.landing(), AcipbLanding::InUse);
    assert_eq!(
        AcipbProblem::InputUnavailable.landing(),
        AcipbLanding::Asleep
    );
    for problem in [
        AcipbProblem::VersionUnsupported,
        AcipbProblem::NotHello,
        AcipbProblem::NoHello,
        AcipbProblem::EndedBeforeHello,
        AcipbProblem::PolicyQuarantined,
    ] {
        assert_eq!(problem.landing(), AcipbLanding::Kept, "{problem}");
    }
}

/// A tap and a swipe each go through one session: (Workflow #515 ACIPB-KEEP) the one the open's
/// handshake made and the touch kept, after its ping and its capabilities. Each asks the session's
/// `capabilities` once (Workflow #515 FREE-TOUCH: in the bind's place), then sends the gesture's
/// frames (the down, the swipe's moves, the up), each on the gesture's id (the tap g1, the swipe
/// g2) and no binding's generation, on the frame the input rests on. No other child starts.
#[test]
fn acipb_wire_3_a_tap_and_a_swipe_each_go_through_one_session() {
    let moves = crate::input::linear_swipe_events((300, 540), (800, 540), 80)
        .iter()
        .filter(|event| matches!(event, SegmentedSwipeEvent::Move { .. }))
        .count();
    let mut replies = vec![
        Reply::done(samples::SCREEN),
        Reply::done(samples::DOWN_DONE),
        Reply::done(samples::UP_DONE),
        Reply::done(samples::SCREEN),
        Reply::done(samples::DOWN_DONE),
    ];
    replies.extend((0..moves).map(|_| Reply::done(samples::MOVE_DONE)));
    replies.push(Reply::done(samples::UP_DONE));
    let (launcher, mut backend) = opened(replies);
    backend.rest_on(frame());
    backend.tap(&witness(), 1200, 540).expect("the tap");
    assert_eq!(
        launcher.lines(3),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            capabilities_line("r3"),
            down_line("r4", (1200, 540)),
            up_line("r5", (1200, 540)),
        ]
    );
    backend.rest_on(frame());
    backend
        .swipe(&witness(), 300, 540, 800, 540, 80)
        .expect("the swipe");
    let lines = launcher.lines(3);
    assert_eq!(lines.len(), 8 + moves, "{lines:?}");
    assert_eq!(
        lines[5..7],
        [
            capabilities_line("r6"),
            frame_line("r7", "down", "g2", true, (300, 540), 1),
        ]
    );
    assert_eq!(
        lines.last(),
        Some(&frame_line(
            &format!("r{}", 8 + moves),
            "up",
            "g2",
            true,
            (800, 540),
            0
        ))
    );
    assert!(lines[7..7 + moves].iter().all(|line| {
        line.contains("\"cmd\":\"move\"") && line.contains("\"gesture_id\":\"g2\"")
    }));
    assert_eq!(launcher.launches(), 4);
}

/// Workflow #515 FREE-TOUCH: a screen the session's `capabilities` answer of another size or
/// rotation than the frame the input rests on, and an input with no frame, press nothing: no down
/// is written, and the cause lands where the code says (the frame no longer the screen); without a
/// frame no session starts at all. The `capabilities` refused before the press are
/// `capabilities_unanswered`, as at the open. Nothing of a package or a user is checked any more.
/// Workflow #515 ACIPB-KEEP: each on the kept session, no other child started.
#[test]
fn acipb_wire_4_another_size_or_rotation_or_no_frame_presses_nothing() {
    let cases = [
        (
            Reply::done(samples::SCREEN),
            Some(InputFrameShape {
                rotation: Some(CaptureRotation::R0),
                ..frame().expect("a frame")
            }),
            AcipbProblem::FrameStale,
        ),
        (
            Reply::done(samples::SCREEN),
            Some(InputFrameShape {
                width: 1080,
                height: 2400,
                rotation: None,
            }),
            AcipbProblem::FrameStale,
        ),
        (
            Reply::done(samples::UNKNOWN_COMMAND),
            frame(),
            AcipbProblem::CapabilitiesUnanswered,
        ),
    ];
    for (reply, rests_on, problem) in cases {
        let (launcher, mut backend) = opened(vec![reply]);
        backend.rest_on(rests_on);
        let error = backend
            .tap(&witness(), 100, 100)
            .expect_err("nothing pressed");
        assert_eq!(
            cause(&error),
            Some((problem, handset_label(ALIAS))),
            "{problem}"
        );
        assert_eq!(
            launcher.lines(3),
            [
                ping_line("r1"),
                capabilities_line("r2"),
                capabilities_line("r3")
            ],
            "{problem}: no down"
        );
        assert_eq!(launcher.launches(), 4, "{problem}: on the kept session");
    }
    assert_eq!(AcipbProblem::FrameStale.landing(), AcipbLanding::FrameStale);

    let (launcher, mut backend) = opened(Vec::new());
    let error = backend.tap(&witness(), 100, 100).expect_err("no frame");
    assert_eq!(
        cause(&error).map(|(problem, _)| problem),
        Some(AcipbProblem::FrameMissing)
    );
    assert_eq!(launcher.launches(), 4, "no session without a frame");
    // Fix round 1: an input with no frame lands on the frame's own refusal, of no ladder class.
    assert_eq!(
        AcipbProblem::FrameMissing.landing(),
        AcipbLanding::FrameRequired
    );
}

/// A down whose outcome the module's client does not know (`TRANSPORT_UNKNOWN_OUTCOME`, its
/// disposition `UNKNOWN`) is never asked again: one session (Workflow #515 ACIPB-KEEP: the kept
/// one), no frame after it, the input failing with its outcome not known.
#[test]
fn acipb_wire_5_an_outcome_not_known_is_never_asked_again() {
    let (launcher, mut backend) = opened(vec![
        Reply::done(samples::SCREEN),
        Reply::closing(&samples::closing("TRANSPORT_UNKNOWN_OUTCOME"), 4),
    ]);
    backend.rest_on(frame());
    let error = backend.tap(&witness(), 1200, 540).expect_err("not known");
    assert_eq!(
        cause(&error).map(|(problem, _)| problem),
        Some(AcipbProblem::OutcomeUnknown)
    );
    assert_eq!(launcher.launches(), 4, "one session, never asked again");
    assert_eq!(
        launcher.lines(3),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            capabilities_line("r3"),
            down_line("r4", (1200, 540))
        ]
    );
    assert_eq!(AcipbProblem::OutcomeUnknown.landing(), AcipbLanding::Kept);
}

/// The back key is the one key sent (the host refuses every other before anything is sent, and the
/// backend does too); a text is refused; the reset sends nothing. None of them starts a child.
/// Fix round 1: the key and the text refused carry their causes (`key_unsupported`,
/// `text_unsupported`), which land on the code of an input this touch does not perform.
#[test]
fn acipb_wire_6_the_back_key_alone_no_text_and_a_reset_that_sends_nothing() {
    assert!(DeviceKey::sent_alone_by(TouchBackendChoice::Acipb));
    assert_eq!(DeviceKey::named("back"), Some(DeviceKey::Back));
    let (launcher, mut backend) = opened(Vec::new());
    let key = backend.key(&witness(), "home").expect_err("another key");
    assert!(key.input_unsupported());
    let text = backend.text(&witness(), "neutral").expect_err("a text");
    assert!(text.input_unsupported());
    for (error, problem) in [
        (&key, AcipbProblem::KeyUnsupported),
        (&text, AcipbProblem::TextUnsupported),
    ] {
        assert_eq!(
            cause(error),
            Some((problem, handset_label(ALIAS))),
            "{problem}"
        );
        assert_eq!(problem.landing(), AcipbLanding::Unsupported, "{problem}");
    }
    backend.reset(&witness()).expect("the reset");
    assert_eq!(launcher.launches(), 4, "nothing reached the phone");
}

/// A plan whose longest gap between two frames is not under the hello's idle time less one second
/// (10 s less 1 s: a long tap held 9.5 s) presses nothing after its session's `capabilities`
/// (Workflow #515 FREE-TOUCH; the bind before) (`plan_unusable`; Workflow #515 ACIPB-KEEP: the
/// session kept); one held 8 s presses, on the same session. Fix round 1: the admission's
/// judgement, before any
/// session, on the idle time the open handed back, refuses the same plan (`plan_unusable`) and a
/// point outside the frame (`point_outside`), each of the code of an input this touch does not
/// perform; without an idle time it leaves the gap to the session.
#[test]
fn acipb_wire_7_a_gap_past_the_idle_time_less_a_second_presses_nothing() {
    let idle = Some(std::time::Duration::from_millis(10_000));
    let held = |hold_ms| InputBridgeGesture::LongTap {
        at: (1200, 540),
        hold_ms,
    };
    assert_eq!(
        acipb_gesture_refusal(&held(9_500), 2400, 1080, idle),
        Some(AcipbProblem::PlanUnusable)
    );
    assert_eq!(acipb_gesture_refusal(&held(8_000), 2400, 1080, idle), None);
    assert_eq!(acipb_gesture_refusal(&held(9_500), 2400, 1080, None), None);
    assert_eq!(
        acipb_gesture_refusal(
            &InputBridgeGesture::Tap { at: (2400, 540) },
            2400,
            1080,
            idle
        ),
        Some(AcipbProblem::PointOutside)
    );
    for problem in [AcipbProblem::PlanUnusable, AcipbProblem::PointOutside] {
        assert_eq!(problem.landing(), AcipbLanding::Unsupported, "{problem}");
    }

    let (launcher, mut backend) = opened(vec![
        Reply::done(samples::SCREEN),
        Reply::done(samples::SCREEN),
        Reply::done(samples::DOWN_DONE),
        Reply::done(samples::UP_DONE),
    ]);
    backend.rest_on(frame());
    let error = backend
        .long_tap(&witness(), 1200, 540, 9_500)
        .expect_err("past the idle time");
    assert_eq!(
        cause(&error).map(|(problem, _)| problem),
        Some(AcipbProblem::PlanUnusable)
    );
    assert_eq!(
        launcher.lines(3),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            capabilities_line("r3")
        ]
    );
    backend.rest_on(frame());
    backend
        .long_tap(&witness(), 1200, 540, 8_000)
        .expect("within the idle time");
    assert_eq!(launcher.lines(3).len(), 6);
    assert_eq!(launcher.launches(), 4);
}
