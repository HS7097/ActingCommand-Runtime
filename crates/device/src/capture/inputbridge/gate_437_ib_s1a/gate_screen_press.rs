// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.206 (contracts/device-binding.md, "A press on a named screen"): the touch `acipb` presses
// on the screen its caller names, with no frame, and reads that screen, over S1a's scripted adb
// (`super`) on the kept session of `gate_515_acipb_keep`. Each child keeps its own time, so no clock
// is read and nothing sleeps. No device is reached and no phone is named.

use super::gate_515_acipb_keep::{capabilities_of, down_of, kept, pass, tapped, up_of, witness};
use super::{Reply, gesture_session, lock, ms, ping_line, samples};
use crate::{
    AcipbNoPress, AcipbProblem, CaptureRotation, DeviceCloseAuthority, DeviceResult, InputBackend,
    InputBridgeGesture, InputCheckPhase, InputExecutionContext, InputFrameShape,
    InputOperationCheck, InputScreen, InputScreenChange, InputScreenPart, InputScreenState,
};
use actingcommand_contract::{BackendObservationStatus, InputAction};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const POINT: (i32, i32) = (1200, 540);

/// The screen the samples' `SCREEN` answers: 2400 x 1080, turned a quarter.
const SCREEN: InputScreen = InputScreen {
    width: 2400,
    height: 1080,
    rotation: Some(CaptureRotation::R90),
};

/// What the touch reads of it.
const ANSWERED: InputScreenState = InputScreenState {
    width: 2400,
    height: 1080,
    rotation: Some(CaptureRotation::R90),
    main_display: true,
};

/// A window that lets every press go, and the plans it was asked about.
#[derive(Default)]
struct Window(Mutex<Vec<Option<Duration>>>);

impl InputOperationCheck for Window {
    fn check(&self, _phase: InputCheckPhase) -> DeviceResult<Duration> {
        panic!("a window does not drive the gesture's moves or lift")
    }

    fn before_press(&self, planned: Option<Duration>) -> DeviceResult<()> {
        self.0.lock().expect("plans").push(planned);
        Ok(())
    }
}

/// A window's context with no frame, and the window.
fn window() -> (InputExecutionContext, Arc<Window>) {
    let window = Arc::new(Window::default());
    let context = InputExecutionContext {
        geometry: None,
        check: Arc::clone(&window) as Arc<dyn InputOperationCheck>,
    };
    (context, window)
}

/// A tap at `POINT` on `screen`, with no frame.
fn tap(backend: &mut dyn InputBackend, screen: InputScreen) -> DeviceResult<()> {
    let action = InputAction::Tap {
        x: POINT.0,
        y: POINT.1,
    };
    backend.press_on_screen(&witness(), &action, screen, &window().0)
}

// A tap with no frame goes on the session the open's handshake made: its `capabilities` asked once
// more, then the down and the up. The window is asked once, with the plan's own length, after the
// screen was read. A screen named without a rotation is held by its size alone. The session is kept
// and no other child starts.
#[test]
fn screen_press_acipb_1_a_tap_without_a_frame_goes_on_the_kept_session() {
    let mut replies = tapped();
    replies.extend(tapped());
    let (launcher, mut backend) = kept(replies, Vec::new());
    let (context, window) = window();
    backend
        .press_on_screen(
            &witness(),
            &InputAction::Tap {
                x: POINT.0,
                y: POINT.1,
            },
            SCREEN,
            &context,
        )
        .expect("the tap");
    assert_eq!(
        *window.0.lock().expect("plans"),
        [Some(InputBridgeGesture::Tap { at: POINT }.planned().0)]
    );
    tap(
        backend.as_mut(),
        InputScreen {
            rotation: None,
            ..SCREEN
        },
    )
    .expect("by the size alone");
    assert_eq!(launcher.launches(), 4);
    assert_eq!(
        launcher.lines(3),
        [
            ping_line("r1"),
            capabilities_of(2),
            capabilities_of(3),
            down_of(4, 1, POINT),
            up_of(5, 1, POINT),
            capabilities_of(6),
            down_of(7, 2, POINT),
            up_of(8, 2, POINT),
        ]
    );
    assert!(
        !lock(&launcher.state(3)).input_closed,
        "the session is kept"
    );
}

// A screen turned by half a turn, its size the same, and one of another size press nothing: no down is
// written, the refusal says which part differs and the screen as it was read, its rotation too, and
// nothing is held. The session is kept, and the next tap presses on it, on the screen as it is.
#[test]
fn screen_press_acipb_2_half_a_turn_or_another_size_presses_nothing_and_keeps_the_session() {
    let cases = [
        (
            InputScreen {
                rotation: Some(CaptureRotation::R270),
                ..SCREEN
            },
            InputScreenPart::Rotation,
        ),
        (
            InputScreen {
                height: 1200,
                ..SCREEN
            },
            InputScreenPart::Size,
        ),
        (
            InputScreen {
                width: 1080,
                height: 2400,
                rotation: Some(CaptureRotation::R0),
            },
            InputScreenPart::Size,
        ),
    ];
    for (screen, part) in cases {
        let mut replies = vec![Reply::done(samples::SCREEN)];
        replies.extend(tapped());
        let (launcher, mut backend) = kept(replies, Vec::new());
        // In the frame of every case, so that the screen alone refuses it.
        let action = InputAction::Tap { x: 100, y: 100 };
        let error = backend
            .press_on_screen(&witness(), &action, screen, &window().0)
            .expect_err("another screen");
        assert_eq!(
            error.input_screen_change(),
            Some(InputScreenChange {
                part,
                now: ANSWERED,
            })
        );
        assert!(error.input_unsupported(), "{part:?}");
        assert_eq!(error.resource_quiescence(), None, "{part:?}");
        let failure = error.acipb_failure().expect("the cause");
        assert_eq!(
            (failure.problem, failure.no_press),
            (AcipbProblem::FrameStale, Some(AcipbNoPress::Gesture)),
            "{part:?}"
        );
        assert_eq!(
            launcher.lines(3),
            [ping_line("r1"), capabilities_of(2), capabilities_of(3)],
            "{part:?}: no down"
        );
        assert!(!lock(&launcher.state(3)).input_closed, "{part:?}");

        tap(backend.as_mut(), SCREEN).expect("on the screen as it is");
        assert_eq!(launcher.launches(), 4, "{part:?}: on the same session");
        assert_eq!(
            launcher.lines(3)[3..],
            [capabilities_of(4), down_of(5, 1, POINT), up_of(6, 1, POINT),],
            "{part:?}"
        );
    }
}

// The read asks the session's `capabilities` and presses nothing; the session is kept for the tap that
// follows. Past the idle limit it opens one by its handshake alone, its open told as a gesture's. A
// read that gives no screen closes its session and names its cause; it is no refusal of an input.
#[test]
fn screen_press_acipb_3_the_read_answers_the_screen_and_presses_nothing() {
    let mut replies = vec![Reply::done(samples::SCREEN)];
    replies.extend(tapped());
    let (launcher, mut backend) = kept(replies, Vec::new());
    assert_eq!(backend.read_screen().expect("the screen"), ANSWERED);
    assert_eq!(
        launcher.lines(3),
        [ping_line("r1"), capabilities_of(2), capabilities_of(3)]
    );
    tap(backend.as_mut(), SCREEN).expect("on the same session");
    assert_eq!(launcher.launches(), 4);
    assert!(backend.take_backend_open_observations().is_empty());

    let (launcher, mut backend) = kept(Vec::new(), vec![gesture_session(0)]);
    pass(&launcher, 3, ms(9_000));
    assert_eq!(backend.read_screen().expect("the screen"), ANSWERED);
    assert_eq!(launcher.launches(), 5);
    assert_eq!(launcher.lines(4), [ping_line("r1"), capabilities_of(2)]);
    let statuses = backend
        .take_backend_open_observations()
        .iter()
        .map(|observation| observation.report.status)
        .collect::<Vec<_>>();
    assert_eq!(statuses, [BackendObservationStatus::Passed]);

    let (launcher, mut backend) = kept(vec![Reply::done(samples::UNKNOWN_COMMAND)], Vec::new());
    let error = backend.read_screen().expect_err("no screen");
    assert_eq!(
        error.acipb_failure().map(|failure| failure.problem),
        Some(AcipbProblem::CapabilitiesUnanswered)
    );
    assert!(!error.input_unsupported());
    assert!(lock(&launcher.state(3)).input_closed);
    backend
        .close_once(DeviceCloseAuthority::LocalOnly)
        .expect("nothing held");
}

// Every input but a tap, a long tap and a swipe is refused before anything is sent. Beside the new way
// the one on a frame is as it was: a frame turned by half a turn writes the same lines and fails with
// the same cause, without the new words, and is told to its window alone.
#[test]
fn screen_press_acipb_4_no_other_input_goes_so_and_the_way_on_a_frame_is_as_it_was() {
    let (launcher, mut backend) = kept(Vec::new(), Vec::new());
    for action in [
        InputAction::Key {
            key: "back".to_owned(),
        },
        InputAction::Text {
            text: "neutral".to_owned(),
        },
        InputAction::Reset,
    ] {
        let error = backend
            .press_on_screen(&witness(), &action, SCREEN, &window().0)
            .expect_err("no gesture");
        assert!(error.input_unsupported(), "{action:?}");
        assert_eq!(error.input_screen_change(), None, "{action:?}");
    }
    assert_eq!(launcher.lines(3), [ping_line("r1"), capabilities_of(2)]);

    let (launcher, mut backend) = kept(vec![Reply::done(samples::SCREEN)], Vec::new());
    backend.rest_on(Some(InputFrameShape {
        width: 2400,
        height: 1080,
        rotation: Some(CaptureRotation::R270),
    }));
    let error = backend
        .tap_in_frame(&witness(), POINT.0, POINT.1, &window().0)
        .expect_err("a stale frame");
    let failure = error.acipb_failure().expect("the cause");
    assert_eq!(
        (failure.problem, failure.no_press),
        (AcipbProblem::FrameStale, Some(AcipbNoPress::Gesture))
    );
    assert_eq!(error.input_screen_change(), None);
    assert!(!error.input_unsupported());
    assert_eq!(
        launcher.lines(3),
        [ping_line("r1"), capabilities_of(2), capabilities_of(3)]
    );
    assert!(!lock(&launcher.state(3)).input_closed);
}
