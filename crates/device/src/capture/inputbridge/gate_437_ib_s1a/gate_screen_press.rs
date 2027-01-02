// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.206 (contracts/device-binding.md, "A press on a named screen"): the touch `acipb` presses
// on the screen its caller names, with no frame, and reads that screen, over S1a's scripted adb
// (`super`) on the kept session of `gate_515_acipb_keep`. Each child keeps its own time, so no clock
// is read and nothing sleeps. No device is reached and no phone is named.

use super::gate_515_acipb_keep::{capabilities_of, down_of, kept, pass, tapped, up_of, witness};
use super::{
    ANSWER_AFTER, Reply, Script, frame_line, gesture_session, lock, ms, ping_line, samples,
};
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
    display_id: Some(0),
    main_display: true,
};

/// The samples' `SCREEN` with `display` in the place of the member that names its display.
fn screen_on(display: &str) -> String {
    let answered = samples::SCREEN.replace(r#""display_id":0,"#, display);
    assert_ne!(answered, samples::SCREEN, "the sample names its display");
    answered
}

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

// Another display, one the answer does not name or not as a number, a screen turned by half a turn,
// its size the same, and one of another size press nothing: no down is written, the refusal says which
// part differs and the screen as it was read, its display and its rotation too, and nothing is held.
// The session is kept, and the next tap presses on it, on the screen as it is.
#[test]
fn screen_press_acipb_2_another_display_turn_or_size_presses_nothing_and_keeps_the_session() {
    let elsewhere = |display_id| InputScreenState {
        display_id,
        main_display: false,
        ..ANSWERED
    };
    let sample = || samples::SCREEN.to_owned();
    let cases = [
        (
            sample(),
            InputScreen {
                rotation: Some(CaptureRotation::R270),
                ..SCREEN
            },
            InputScreenPart::Rotation,
            ANSWERED,
        ),
        (
            sample(),
            InputScreen {
                height: 1200,
                ..SCREEN
            },
            InputScreenPart::Size,
            ANSWERED,
        ),
        (
            sample(),
            InputScreen {
                width: 1080,
                height: 2400,
                rotation: Some(CaptureRotation::R0),
            },
            InputScreenPart::Size,
            ANSWERED,
        ),
        (
            screen_on(r#""display_id":2,"#),
            SCREEN,
            InputScreenPart::Display,
            elsewhere(Some(2)),
        ),
        (
            screen_on(""),
            SCREEN,
            InputScreenPart::Display,
            elsewhere(None),
        ),
        (
            screen_on(r#""display_id":"0","#),
            SCREEN,
            InputScreenPart::Display,
            elsewhere(None),
        ),
    ];
    for (answered, screen, part, now) in cases {
        let mut replies = vec![Reply::done(&answered)];
        replies.extend(tapped());
        let (launcher, mut backend) = kept(replies, Vec::new());
        // In the frame of every case, so that the screen alone refuses it.
        let action = InputAction::Tap { x: 100, y: 100 };
        let error = backend
            .press_on_screen(&witness(), &action, screen, &window().0)
            .expect_err("another screen");
        let change = InputScreenChange { part, now };
        assert_eq!(error.input_screen_change(), Some(change));
        assert!(error.input_unsupported(), "{change:?}");
        assert_eq!(error.resource_quiescence(), None, "{change:?}");
        let failure = error.acipb_failure().expect("the cause");
        assert_eq!(
            (failure.problem, failure.no_press),
            (AcipbProblem::FrameStale, Some(AcipbNoPress::Gesture)),
            "{change:?}"
        );
        assert_eq!(
            launcher.lines(3),
            [ping_line("r1"), capabilities_of(2), capabilities_of(3)],
            "{change:?}: no down"
        );
        assert!(!lock(&launcher.state(3)).input_closed, "{change:?}");

        tap(backend.as_mut(), SCREEN).expect("on the screen as it is");
        assert_eq!(launcher.launches(), 4, "{change:?}: on the same session");
        assert_eq!(
            launcher.lines(3)[3..],
            [capabilities_of(4), down_of(5, 1, POINT), up_of(6, 1, POINT)],
            "{change:?}"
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
// the same cause, without the new words, and is told to its window alone; and it presses whatever
// display the session's answer names, or none, which makes no answer unreadable.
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

    for display in [r#""display_id":2,"#, "", r#""display_id":"0","#] {
        let (launcher, mut backend) = kept(
            vec![
                Reply::done(&screen_on(display)),
                Reply::done(samples::DOWN_DONE),
                Reply::done(samples::UP_DONE),
            ],
            Vec::new(),
        );
        rest_on_screen(backend.as_mut());
        backend
            .tap_in_frame(&witness(), POINT.0, POINT.1, &window().0)
            .expect("on its frame");
        assert_eq!(
            launcher.lines(3)[2..],
            [capabilities_of(3), down_of(4, 1, POINT), up_of(5, 1, POINT)],
            "{display}"
        );
    }
}

/// Gives the next input on a frame the one the samples' `SCREEN` shows.
fn rest_on_screen(backend: &mut dyn InputBackend) {
    backend.rest_on(Some(InputFrameShape {
        width: SCREEN.width,
        height: SCREEN.height,
        rotation: SCREEN.rotation,
    }));
}

// The screen changed between its read and the press: the module refuses the down, not executed. That
// is a refusal that holds nothing too, by the module's own cause and with no screen read to tell, and
// the next tap goes on the same session. The same answer once the contact is down, or to an input on a
// frame, is no such refusal.
#[test]
fn screen_press_acipb_5_a_screen_changed_at_the_down_presses_nothing_and_keeps_the_session() {
    let mut replies = vec![
        Reply::done(samples::SCREEN),
        Reply::done(samples::DOWN_LAYOUT_CHANGED),
    ];
    replies.extend(tapped());
    let (launcher, mut backend) = kept(replies, Vec::new());
    let error = tap(backend.as_mut(), SCREEN).expect_err("the screen changed");
    assert!(error.input_unsupported());
    assert_eq!(error.input_screen_change(), None);
    assert_eq!(error.resource_quiescence(), None);
    let failure = error.acipb_failure().expect("the cause");
    assert_eq!(
        (failure.problem, failure.no_press),
        (AcipbProblem::LayoutChanged, Some(AcipbNoPress::Gesture))
    );
    assert_eq!(
        launcher.lines(3)[2..],
        [capabilities_of(3), down_of(4, 1, POINT)],
        "no up"
    );
    assert!(!lock(&launcher.state(3)).input_closed);
    tap(backend.as_mut(), SCREEN).expect("on the same session");
    assert_eq!(launcher.launches(), 4);
    assert_eq!(
        launcher.lines(3)[4..],
        [capabilities_of(5), down_of(6, 2, POINT), up_of(7, 2, POINT)]
    );

    let (launcher, mut backend) = kept(
        vec![
            Reply::done(samples::SCREEN),
            Reply::done(samples::DOWN_DONE),
            Reply::done(samples::DOWN_LAYOUT_CHANGED),
        ],
        Vec::new(),
    );
    let error = tap(backend.as_mut(), SCREEN).expect_err("once the contact is down");
    let failure = error.acipb_failure().expect("the cause");
    assert_eq!(
        (failure.problem, failure.no_press),
        (AcipbProblem::LayoutChanged, None)
    );
    assert!(!error.input_unsupported());
    assert!(lock(&launcher.state(3)).input_closed);

    let (_, mut backend) = kept(
        vec![
            Reply::done(samples::SCREEN),
            Reply::done(samples::DOWN_LAYOUT_CHANGED),
        ],
        Vec::new(),
    );
    rest_on_screen(backend.as_mut());
    let error = backend
        .tap_in_frame(&witness(), POINT.0, POINT.1, &window().0)
        .expect_err("on a frame");
    let failure = error.acipb_failure().expect("the cause");
    assert_eq!(
        (failure.problem, failure.no_press),
        (AcipbProblem::LayoutChanged, Some(AcipbNoPress::Gesture))
    );
    assert!(!error.input_unsupported());
}

// A long tap and a swipe with no frame are the gestures they are on one: the long tap's up comes its
// duration after the down's answer, the swipe's five moves run along its line, the last at its plan's
// end, and each ends in one up at its last point. The window is told each plan's own length.
#[test]
fn screen_press_acipb_6_a_long_tap_and_a_swipe_go_without_a_frame() {
    let mut replies = tapped();
    replies.extend([
        Reply::done(samples::SCREEN),
        Reply::done(samples::DOWN_DONE),
    ]);
    replies.extend((0..5).map(|_| Reply::done(samples::MOVE_DONE)));
    replies.push(Reply::done(samples::UP_DONE));
    let (launcher, mut backend) = kept(replies, Vec::new());
    let (context, window) = window();
    for action in [
        InputAction::LongTap {
            x: POINT.0,
            y: POINT.1,
            duration_ms: 1_500,
        },
        InputAction::Swipe {
            x1: 300,
            y1: 540,
            x2: 800,
            y2: 540,
            duration_ms: 80,
        },
    ] {
        backend
            .press_on_screen(&witness(), &action, SCREEN, &context)
            .expect("the gesture");
    }
    assert_eq!(
        *window.0.lock().expect("plans"),
        [Some(ms(1_500)), Some(ms(80))]
    );
    let moved = |id: u64, x: i32| frame_line(&format!("r{id}"), "move", "g2", false, (x, 540), 1);
    assert_eq!(
        launcher.lines(3)[2..],
        [
            capabilities_of(3),
            down_of(4, 1, POINT),
            up_of(5, 1, POINT),
            capabilities_of(6),
            down_of(7, 2, (300, 540)),
            moved(8, 400),
            moved(9, 500),
            moved(10, 600),
            moved(11, 700),
            moved(12, 800),
            up_of(13, 2, (800, 540)),
        ]
    );
    let written = launcher.written(3);
    let between = |from: usize, to: usize| written[to].0 - written[from].0;
    assert_eq!(between(3, 4), ANSWER_AFTER + ms(1_500), "the long tap held");
    assert_eq!(
        between(6, 11),
        ANSWER_AFTER + ms(80),
        "the swipe's last move"
    );
    assert_eq!(launcher.launches(), 4);
}

// Past the idle limit a tap opens a session first, the old one closed before it, and holds the screen
// that one answers: another screen presses nothing and keeps the new session, which the next tap
// presses on. The open is told as a gesture's. On the screen it names the first tap presses at once.
#[test]
fn screen_press_acipb_7_past_the_idle_limit_a_session_is_opened_its_screen_held_then_pressed_on() {
    let mut replies = vec![Reply::done(samples::SCREEN)];
    replies.extend(tapped());
    let (launcher, mut backend) = kept(Vec::new(), vec![Script::session(replies)]);
    pass(&launcher, 3, ms(9_000));
    let turned = InputScreen {
        rotation: Some(CaptureRotation::R270),
        ..SCREEN
    };
    let error = tap(backend.as_mut(), turned).expect_err("turned by half a turn");
    assert_eq!(
        error.input_screen_change(),
        Some(InputScreenChange {
            part: InputScreenPart::Rotation,
            now: ANSWERED,
        })
    );
    assert!(error.input_unsupported());
    assert_eq!(launcher.launches(), 5);
    assert_eq!(launcher.lines(3), [ping_line("r1"), capabilities_of(2)]);
    assert!(lock(&launcher.state(3)).input_closed, "the old one closed");
    assert!(launcher.each_after_the_last_ended());
    assert_eq!(
        launcher.lines(4),
        [ping_line("r1"), capabilities_of(2)],
        "no down"
    );
    assert!(!lock(&launcher.state(4)).input_closed, "the new one kept");
    let statuses = backend
        .take_backend_open_observations()
        .iter()
        .map(|observation| observation.report.status)
        .collect::<Vec<_>>();
    assert_eq!(statuses, [BackendObservationStatus::Passed]);

    tap(backend.as_mut(), SCREEN).expect("on the session opened again");
    assert_eq!(launcher.launches(), 5);
    assert_eq!(
        launcher.lines(4)[2..],
        [capabilities_of(3), down_of(4, 1, POINT), up_of(5, 1, POINT)]
    );
    assert!(backend.take_backend_open_observations().is_empty());

    let (launcher, mut backend) = kept(Vec::new(), vec![gesture_session(0)]);
    pass(&launcher, 3, ms(9_000));
    tap(backend.as_mut(), SCREEN).expect("on a session opened again");
    assert_eq!(launcher.launches(), 5);
    assert_eq!(launcher.lines(3), [ping_line("r1"), capabilities_of(2)]);
    assert_eq!(
        launcher.lines(4),
        [
            ping_line("r1"),
            capabilities_of(2),
            down_of(3, 1, POINT),
            up_of(4, 1, POINT),
        ]
    );
}
