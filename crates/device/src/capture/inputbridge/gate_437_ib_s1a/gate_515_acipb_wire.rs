// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 ACIPB-WIRE: the touch and capture backends `acipb` over S1a's scripted adb
// (`super`): each child keeps its own time, moved only by the Runtime's waits for a line and its
// pauses, so no clock is read and nothing sleeps; its lines are the samples of protocol version 2
// with their identifiers replaced (`super::samples`). No device is reached; the serial is a neutral
// fake and no phone is named.

use super::super::acipb::{
    AcipbApplication, AcipbTouchOpened, acipb_capture_backend, acipb_gesture_refusal,
    open_acipb_touch,
};
use super::super::command::InputBridgeCommand;
use super::super::frame::INPUTBRIDGE_FRAME_MAGIC;
use super::super::gesture::InputBridgeGesture;
use super::{
    ALIAS, HELLO_AT, PACKAGE, Reply, SERIAL, Script, ScriptedLauncher, Start, bind_line,
    busy_session, down_line, gesture_session, marker, ping_line, samples, serial, source, up_line,
};
use crate::{
    AcipbLanding, AcipbProblem, AdbConfig, CaptureBackend, CaptureBackendName, CaptureExtent,
    CaptureFrameTransform, CaptureGeometryObservation, CaptureGeometrySource, CaptureRotation,
    CaptureRotationObservation, CaptureRotationSource, DeviceError, DeviceErrorCategory, DeviceKey,
    DeviceResult, Frame, InputBackend, InputFrameShape, PixelFormat, SegmentedSwipeEvent,
    TouchBackendChoice, handset_label,
};
use actingcommand_contract::{
    BackendInputGeometryObservation, BackendObservationStatus, FencedWrite,
};
use std::sync::Arc;

/// The capabilities' line the open sends after its handshake's ping.
fn capabilities_line(id: &str) -> String {
    format!("{{\"id\":\"{id}\",\"cmd\":\"capabilities\"}}\n")
}

/// Handset 1's three status answers, each a one-shot child that passes the self-check.
fn self_check() -> Vec<Script> {
    samples::HANDSETS[0]
        .iter()
        .map(|status| Script::once(format!("{status}{}", marker(0))))
        .collect()
}

/// The self-check's children, then the open's session: its handshake's ping answered done, then
/// the capabilities' sample (2412 x 1080, rotation 1).
fn opening() -> Vec<Script> {
    let mut scripts = self_check();
    scripts.push(Script::session(vec![Reply::done(samples::CAPABILITIES)]));
    scripts
}

fn application() -> AcipbApplication {
    AcipbApplication {
        package: PACKAGE.to_owned(),
        android_user: 0,
    }
}

/// The touch of `launcher`'s phone opened by its handshake, with its hello's idle time.
fn open(launcher: &Arc<ScriptedLauncher>) -> DeviceResult<AcipbTouchOpened> {
    open_acipb_touch(source(launcher), AdbConfig::default(), application())
}

/// The touch opened, `then` the scripts of its inputs.
fn opened(then: Vec<Script>) -> (Arc<ScriptedLauncher>, Box<dyn InputBackend>) {
    let mut scripts = opening();
    scripts.extend(then);
    let launcher = ScriptedLauncher::with(scripts);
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

/// The frame the samples' bind answers: 2400 x 1080, turned a quarter (rotation 1).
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

/// A tap and a swipe each go through one session of their own: the handshake's ping, the bind of
/// the instance's package, then the gesture's frames (the down, the swipe's moves, the up), each on
/// the binding's generation and the gesture's id, on the frame the input rests on.
#[test]
fn acipb_wire_3_a_tap_and_a_swipe_each_go_through_one_session() {
    let moves = crate::input::linear_swipe_events((300, 540), (800, 540), 80)
        .iter()
        .filter(|event| matches!(event, SegmentedSwipeEvent::Move { .. }))
        .count();
    let (launcher, mut backend) = opened(vec![gesture_session(0), gesture_session(moves)]);
    backend.rest_on(frame());
    backend.tap(&witness(), 1200, 540).expect("the tap");
    assert_eq!(
        launcher.lines(4),
        [
            ping_line("r1"),
            bind_line("r2"),
            down_line("r3", (1200, 540)),
            up_line("r4", (1200, 540)),
        ]
    );
    backend.rest_on(frame());
    backend
        .swipe(&witness(), 300, 540, 800, 540, 80)
        .expect("the swipe");
    let lines = launcher.lines(5);
    assert_eq!(lines.len(), 4 + moves, "{lines:?}");
    assert_eq!(
        lines[..3],
        [
            ping_line("r1"),
            bind_line("r2"),
            down_line("r3", (300, 540))
        ]
    );
    assert_eq!(
        lines.last(),
        Some(&up_line(&format!("r{}", 4 + moves), (800, 540)))
    );
    assert!(
        lines[3..3 + moves]
            .iter()
            .all(|line| line.contains("\"cmd\":\"move\""))
    );
    assert_eq!(launcher.launches(), 6);
}

/// A bind of another package or of the package under another Android user, a bound screen of
/// another size or rotation than the frame the input rests on, and an input with no frame press
/// nothing: no down is written, and the cause lands where the code says (another application in
/// front, or the frame no longer the screen); without a frame no session starts at all.
#[test]
fn acipb_wire_4_another_package_user_size_or_rotation_presses_nothing() {
    let bound = |from: &str, to: &str| {
        Script::session(vec![Reply::done(&samples::BOUND.replace(from, to))])
    };
    let cases = [
        (
            bound(
                "\"bound_package\":\"neutral.application\"",
                "\"bound_package\":\"neutral.other\"",
            ),
            frame(),
            AcipbProblem::BoundOtherPackage,
        ),
        (
            bound("\"bound_uid\":10288", "\"bound_uid\":1010288"),
            frame(),
            AcipbProblem::BoundOtherUser,
        ),
        (
            Script::session(vec![Reply::done(samples::BOUND)]),
            Some(InputFrameShape {
                rotation: Some(CaptureRotation::R0),
                ..frame().expect("a frame")
            }),
            AcipbProblem::FrameStale,
        ),
        (
            Script::session(vec![Reply::done(samples::BOUND)]),
            Some(InputFrameShape {
                width: 1080,
                height: 2400,
                rotation: None,
            }),
            AcipbProblem::FrameStale,
        ),
    ];
    for (session, rests_on, problem) in cases {
        let (launcher, mut backend) = opened(vec![session]);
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
            launcher.lines(4),
            [ping_line("r1"), bind_line("r2")],
            "{problem}: no down"
        );
    }
    assert_eq!(
        AcipbProblem::BoundOtherPackage.landing(),
        AcipbLanding::NotInFront
    );
    assert_eq!(
        AcipbProblem::BoundOtherUser.landing(),
        AcipbLanding::NotInFront
    );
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
/// disposition `UNKNOWN`) is never asked again: one session, no frame after it, the input failing
/// with its outcome not known.
#[test]
fn acipb_wire_5_an_outcome_not_known_is_never_asked_again() {
    let (launcher, mut backend) = opened(vec![Script::session(vec![
        Reply::done(samples::BOUND),
        Reply::closing(&samples::closing("TRANSPORT_UNKNOWN_OUTCOME"), 4),
    ])]);
    backend.rest_on(frame());
    let error = backend.tap(&witness(), 1200, 540).expect_err("not known");
    assert_eq!(
        cause(&error).map(|(problem, _)| problem),
        Some(AcipbProblem::OutcomeUnknown)
    );
    assert_eq!(launcher.launches(), 5, "one session, never asked again");
    assert_eq!(
        launcher.lines(4),
        [
            ping_line("r1"),
            bind_line("r2"),
            down_line("r3", (1200, 540))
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
/// (10 s less 1 s: a long tap held 9.5 s) presses nothing, its session closed after the bind
/// (`plan_unusable`); one held 8 s presses. Fix round 1: the admission's judgement, before any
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
        Script::session(vec![Reply::done(samples::BOUND)]),
        gesture_session(0),
    ]);
    backend.rest_on(frame());
    let error = backend
        .long_tap(&witness(), 1200, 540, 9_500)
        .expect_err("past the idle time");
    assert_eq!(
        cause(&error).map(|(problem, _)| problem),
        Some(AcipbProblem::PlanUnusable)
    );
    assert_eq!(launcher.lines(4), [ping_line("r1"), bind_line("r2")]);
    backend.rest_on(frame());
    backend
        .long_tap(&witness(), 1200, 540, 8_000)
        .expect("within the idle time");
    assert_eq!(launcher.lines(5).len(), 4);
}

/// Workflow #515 NAMED-TAP: the bind line of a gesture that names `package`.
fn named_bind_line(id: &str, package: &str) -> String {
    format!("{{\"id\":\"{id}\",\"cmd\":\"bind\",\"package\":\"{package}\"}}\n")
}

/// Workflow #515 NAMED-TAP (contracts/device-binding.md, "The ACIPB backends"): a tap that names a
/// package (`name_application`) binds that package for itself alone: its bind line names it, the
/// package bound is checked and its Android user is not (a window bound under user 10, of a made-up
/// package, is pressed), and the screen's size and rotation are checked as for every gesture. The
/// next tap, which names none, binds the instance's application again under its user: the named
/// package was taken by the tap that named it. A tap that names a package whose bind answers
/// another package presses nothing (`bound_other_package`).
#[test]
fn named_tap_d1_a_named_tap_binds_its_package_for_itself_alone() {
    const NAMED: &str = "com.example.dialog";
    let bound_named = samples::BOUND
        .replace(
            &format!("\"bound_package\":\"{PACKAGE}\""),
            &format!("\"bound_package\":\"{NAMED}\""),
        )
        .replace("\"bound_uid\":10288", "\"bound_uid\":1010288");
    let named_session = Script::session(vec![
        Reply::done(&bound_named),
        Reply::done(samples::DOWN_DONE),
        Reply::done(samples::UP_DONE),
    ]);
    let (launcher, mut backend) = opened(vec![
        named_session,
        gesture_session(0),
        Script::session(vec![Reply::done(samples::BOUND)]),
    ]);
    backend.rest_on(frame());
    backend.name_application(Some(NAMED));
    backend
        .tap(&witness(), 1200, 540)
        .expect("the named tap, its user not compared");
    assert_eq!(
        launcher.lines(4),
        [
            ping_line("r1"),
            named_bind_line("r2", NAMED),
            down_line("r3", (1200, 540)),
            up_line("r4", (1200, 540)),
        ]
    );

    backend.rest_on(frame());
    backend
        .tap(&witness(), 1200, 540)
        .expect("the instance's own tap");
    assert_eq!(
        launcher.lines(5),
        [
            ping_line("r1"),
            bind_line("r2"),
            down_line("r3", (1200, 540)),
            up_line("r4", (1200, 540)),
        ]
    );

    backend.rest_on(frame());
    backend.name_application(Some(NAMED));
    let error = backend
        .tap(&witness(), 1200, 540)
        .expect_err("the named package not bound");
    assert_eq!(
        cause(&error),
        Some((AcipbProblem::BoundOtherPackage, handset_label(ALIAS)))
    );
    assert_eq!(
        launcher.lines(6),
        [ping_line("r1"), named_bind_line("r2", NAMED)],
        "no down"
    );
    assert_eq!(launcher.launches(), 7);
}

/// A frame of `width` x `height` turned `rotation`, its PNG picture `png`, as the single-frame
/// command prints it.
fn frame_bytes(width: i32, height: i32, rotation: i32, png: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&INPUTBRIDGE_FRAME_MAGIC.to_be_bytes());
    bytes.extend_from_slice(&1_u16.to_be_bytes());
    bytes.extend_from_slice(&2_u16.to_be_bytes());
    bytes.extend_from_slice(&7_u64.to_be_bytes());
    bytes.extend_from_slice(&123_456_789_000_u64.to_be_bytes());
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&rotation.to_be_bytes());
    let length = i32::try_from(png.len()).expect("a small picture");
    bytes.extend_from_slice(&length.to_be_bytes());
    bytes.extend_from_slice(png);
    bytes
}

/// A 4 x 3 PNG picture.
fn picture() -> Vec<u8> {
    Frame::from_pixels(
        4,
        3,
        vec![7_u8; 4 * 3 * 3],
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a frame")
    .encode_png_fast()
    .expect("its picture")
}

/// One capture is one single-frame command: its header and its picture read into a frame whose
/// geometry is the header's width, height and rotation (`acipb_frame_header`, untransformed), and
/// the display's geometry is that frame's; no command reads `wm size` or `dumpsys display`.
#[test]
fn acipb_wire_8_a_frame_is_one_command_its_geometry_the_headers() {
    let png = picture();
    let launcher = ScriptedLauncher::with(vec![Script::once(frame_bytes(4, 3, 1, &png))]);
    let mut capture = acipb_capture_backend(source(&launcher));
    let frame = capture.capture().expect("a frame");
    assert_eq!((frame.width, frame.height), (4, 3));
    assert_eq!(frame.backend_name, CaptureBackendName::Acipb);
    assert_eq!(frame.original_png.as_deref(), Some(png.as_slice()));
    let CaptureGeometryObservation::Observed(geometry) = &frame.geometry else {
        panic!("the frame carries its geometry: {:?}", frame.geometry);
    };
    assert_eq!(geometry.backend, CaptureBackendName::Acipb);
    assert_eq!(geometry.source, CaptureGeometrySource::AcipbFrameHeader);
    assert_eq!(
        geometry.logical_display_extent,
        CaptureExtent::new(4, 3).expect("an extent")
    );
    assert_eq!(
        geometry.rotation,
        CaptureRotationObservation::Observed {
            rotation: CaptureRotation::R90,
            source: CaptureRotationSource::FrameHeader,
        }
    );
    assert_eq!(
        geometry.frame_transform,
        Some(CaptureFrameTransform::Identity)
    );
    let observed = capture
        .observe_geometry(samples::unreached_deadline())
        .expect("the display's geometry");
    assert_eq!(observed, frame.geometry);
    assert_eq!(launcher.launches(), 1);
    let arguments = launcher.arguments(0);
    assert_eq!(
        arguments,
        InputBridgeCommand::OneFrame.adb_arguments(&serial())
    );
    for word in ["wm", "dumpsys", "size"] {
        assert!(
            arguments
                .iter()
                .all(|argument| !argument.split(' ').any(|part| part == word)),
            "{arguments:?}"
        );
    }
}

/// A frame whose PNG picture is not of the size its header names is no frame: the capture fails as
/// a frame of no usable layout (`capture_frame_invalid`) with both sizes, the header's and the
/// picture's.
#[test]
fn acipb_wire_9_a_picture_of_another_size_than_its_header_carries_both_sizes() {
    let png = picture();
    let launcher = ScriptedLauncher::with(vec![Script::once(frame_bytes(3, 4, 0, &png))]);
    let mut capture = acipb_capture_backend(source(&launcher));
    let error = capture.capture().expect_err("no frame");
    let failure = error.acipb_failure().expect("its cause");
    assert_eq!(failure.problem, AcipbProblem::PictureSizeMismatch);
    let sizes = failure.sizes.expect("both sizes");
    assert_eq!(
        (
            sizes.header_width,
            sizes.header_height,
            sizes.picture_width,
            sizes.picture_height
        ),
        (3, 4, 4, 3)
    );
    assert_eq!(
        error.diagnostic().map(|diagnostic| diagnostic.category()),
        Some(DeviceErrorCategory::FrameLayout)
    );
}
