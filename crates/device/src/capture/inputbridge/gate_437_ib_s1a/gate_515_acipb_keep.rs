// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept session, 1, 2, 3, 5, 11
// and 12; contracts/device-binding.md, "The ACIPB backends"): the touch `acipb` keeps the session
// its open's handshake made, over S1a's scripted adb (`super`). Each child keeps its own time,
// moved only by the Runtime's waits for a line and its pauses and, here, by a test that lets time
// pass between two inputs on that child's own clock, so no clock is read and nothing sleeps. No
// device is reached; the serial is a neutral fake and no phone is named.

use super::super::InputBridgeBounds;
use super::super::acipb::open_acipb_touch;
use super::super::answer::{InputBridgeDisposition, InputBridgeFailureWord};
use super::super::class::{
    InputBridgeStep, InputBridgeTouchClass, InputBridgeTouchFailure, InputBridgeTouchProblem,
};
use super::super::command::InputBridgeCommand;
use super::{
    Reply, Script, ScriptedLauncher, answer, bounds, capabilities_line, down_line, frame_line,
    gesture_session, lock, marker, ms, ping_line, refused, samples, serial, source, up_line,
};
use crate::{
    AcipbLanding, AcipbProblem, AdbConfig, CaptureRotation, DeviceCloseAuthority, DeviceError,
    DeviceResourceCloseOutcome, DeviceResourceQuiescence, DeviceResult, InputBackend,
    InputBridgeGesture, InputCheckPhase, InputCheckStop, InputExecutionContext, InputFrameShape,
    InputOperationCheck,
};
use actingcommand_contract::{
    BackendInputGeometryObservation, BackendObservationStatus, FencedWrite,
};
use std::sync::Arc;
use std::time::Duration;

/// Handset 1's three status answers, each a one-shot child that passes the self-check.
fn self_check() -> Vec<Script> {
    samples::HANDSETS[0]
        .iter()
        .map(|status| Script::once(format!("{status}{}", marker(0))))
        .collect()
}

/// The open's session: its handshake's ping answered done, the capabilities' sample (2412 x 1080,
/// rotation 1), then `replies`, the kept session's answers to the gestures that follow.
fn kept_session(replies: Vec<Reply>) -> Script {
    let mut answered = vec![Reply::done(samples::CAPABILITIES)];
    answered.extend(replies);
    Script::session(answered)
}

/// The touch opened within `bounds` on the self-check's children, then `session`, then `then` (the
/// sessions opened again).
fn open_within(
    bounds: InputBridgeBounds,
    session: Script,
    then: Vec<Script>,
) -> (Arc<ScriptedLauncher>, Box<dyn InputBackend>) {
    let mut scripts = self_check();
    scripts.push(session);
    scripts.extend(then);
    let launcher = ScriptedLauncher::with(scripts);
    let Ok(touch) = open_acipb_touch(source(&launcher).with_bounds(bounds), AdbConfig::default())
    else {
        panic!("the handshake passes");
    };
    (launcher, touch.opened.backend)
}

/// The touch opened, its kept session answering `replies`, then the sessions `then`.
pub(super) fn kept(
    replies: Vec<Reply>,
    then: Vec<Script>,
) -> (Arc<ScriptedLauncher>, Box<dyn InputBackend>) {
    open_within(bounds(), kept_session(replies), then)
}

/// A scheduler-shaped step witness, test-only like the device crate's other gates' own.
#[cfg(test)]
pub(super) fn witness() -> FencedWrite {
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

/// A tap at `(x, y)` on the frame the samples' `SCREEN` answers (2400 x 1080, rotation 1).
fn tap(backend: &mut dyn InputBackend, (x, y): (i32, i32)) -> DeviceResult<()> {
    backend.rest_on(Some(InputFrameShape {
        width: 2400,
        height: 1080,
        rotation: Some(CaptureRotation::R90),
    }));
    backend.tap(&witness(), x, y)
}

/// The cause an ACIPB failure carries.
fn cause(error: &DeviceError) -> Option<AcipbProblem> {
    error.acipb_failure().map(|failure| failure.problem)
}

/// The line of the `capabilities` under the id `r<id>`.
pub(super) fn capabilities_of(id: u64) -> String {
    capabilities_line(&format!("r{id}"))
}

/// The down of a tap at `point` under the id `r<id>`, the session's `gesture`-th gesture.
pub(super) fn down_of(id: u64, gesture: u64, point: (i32, i32)) -> String {
    frame_line(
        &format!("r{id}"),
        "down",
        &format!("g{gesture}"),
        true,
        point,
        1,
    )
}

/// The up of a tap at `point` under the id `r<id>`, the session's `gesture`-th gesture.
pub(super) fn up_of(id: u64, gesture: u64, point: (i32, i32)) -> String {
    frame_line(
        &format!("r{id}"),
        "up",
        &format!("g{gesture}"),
        true,
        point,
        0,
    )
}

/// Lets `by` pass on the clock of `launcher`'s `index`-th child, between two inputs.
pub(super) fn pass(launcher: &ScriptedLauncher, index: usize, by: Duration) {
    let state = launcher.state(index);
    lock(&state).now += by;
}

/// The answers of a tap done on the kept session: its screen, its down and its up.
pub(super) fn tapped() -> Vec<Reply> {
    vec![
        Reply::done(samples::SCREEN),
        Reply::done(samples::DOWN_DONE),
        Reply::done(samples::UP_DONE),
    ]
}

/// After a first tap at (1200, 540) on the kept session (the fourth child), a second one at (100,
/// 200) went on a session opened again: nothing more was written to the first, which ended before
/// the fifth child started; the fifth is a session (no status command) whose lines are its
/// handshake's and the tap's, its `capabilities` the tap's one screen read; and one open was
/// recorded, passed.
fn assert_opened_again(launcher: &ScriptedLauncher, backend: &mut dyn InputBackend, case: &str) {
    assert_eq!(launcher.launches(), 5, "{case}");
    assert_eq!(
        launcher.arguments(4),
        InputBridgeCommand::Session.adb_arguments(&serial()),
        "{case}"
    );
    assert_eq!(
        launcher.lines(3),
        [
            ping_line("r1"),
            capabilities_of(2),
            capabilities_of(3),
            down_of(4, 1, (1200, 540)),
            up_of(5, 1, (1200, 540)),
        ],
        "{case}"
    );
    assert!(lock(&launcher.state(3)).input_closed, "{case}");
    assert!(launcher.each_after_the_last_ended(), "{case}");
    assert_eq!(
        launcher.lines(4),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            down_line("r3", (100, 200)),
            up_line("r4", (100, 200)),
        ],
        "{case}"
    );
    let statuses = backend
        .take_backend_open_observations()
        .iter()
        .map(|observation| observation.report.status)
        .collect::<Vec<_>>();
    assert_eq!(statuses, [BackendObservationStatus::Passed], "{case}");
}

/// Two taps start no child beyond the open's session: each goes on the session the open's
/// handshake made, which the touch kept, and before each the session's `capabilities` are asked
/// once (between the first tap's up and the second's down, that one request alone). The session's
/// input stays open, its child is not ended, and no open is recorded beside the open's own.
#[test]
fn acipb_keep_1_two_taps_go_on_the_opens_session_one_screen_read_before_each() {
    let mut replies = tapped();
    replies.extend(tapped());
    let (launcher, mut backend) = kept(replies, Vec::new());
    tap(backend.as_mut(), (1200, 540)).expect("the first tap");
    tap(backend.as_mut(), (100, 200)).expect("the second tap");
    assert_eq!(
        launcher.launches(),
        4,
        "the three status commands and one session"
    );
    assert_eq!(
        launcher.lines(3),
        [
            ping_line("r1"),
            capabilities_of(2),
            capabilities_of(3),
            down_of(4, 1, (1200, 540)),
            up_of(5, 1, (1200, 540)),
            capabilities_of(6),
            down_of(7, 2, (100, 200)),
            up_of(8, 2, (100, 200)),
        ]
    );
    {
        let state = launcher.state(3);
        let state = lock(&state);
        assert!(!state.input_closed, "the session is kept");
        assert_eq!(state.ended_by_runtime, None);
    }
    assert!(backend.take_backend_open_observations().is_empty());
}

/// The hello's idle time is 10 s, less the margin of one second: 8.999 s after the session's last
/// answer, on its child's clock, a tap still goes on the kept session; 9 s after it, the next tap
/// closes that session first (its input closed and its end read, nothing pressed on it) and only
/// then opens one by its handshake alone: no status command runs again, the new session's
/// `capabilities` are the tap's one screen read, and its open is recorded in the open's shape:
/// `acipb` requested and selected, passed, its screen (natural 1080 x 2400, 90 degrees), no note.
#[test]
fn acipb_keep_2_past_the_idle_limit_the_session_is_closed_then_one_opened_by_its_handshake() {
    let (launcher, mut backend) = kept(tapped(), vec![gesture_session(0)]);
    pass(&launcher, 3, ms(8_999));
    tap(backend.as_mut(), (1200, 540)).expect("on the kept session");
    assert_eq!(launcher.launches(), 4);
    assert!(backend.take_backend_open_observations().is_empty());

    pass(&launcher, 3, ms(9_000));
    tap(backend.as_mut(), (100, 200)).expect("on a session opened again");
    assert_eq!(
        lock(&launcher.state(3)).ended_by_runtime,
        None,
        "the kept session closed by its input, its end read"
    );
    assert_eq!(launcher.launches(), 5);
    assert_eq!(
        launcher.arguments(4),
        InputBridgeCommand::Session.adb_arguments(&serial())
    );
    assert_eq!(
        launcher.lines(3),
        [
            ping_line("r1"),
            capabilities_of(2),
            capabilities_of(3),
            down_of(4, 1, (1200, 540)),
            up_of(5, 1, (1200, 540)),
        ],
        "nothing more written to the closed session"
    );
    assert!(lock(&launcher.state(3)).input_closed);
    assert!(launcher.each_after_the_last_ended());
    assert_eq!(
        launcher.lines(4),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            down_line("r3", (100, 200)),
            up_line("r4", (100, 200)),
        ]
    );
    let observations = backend.take_backend_open_observations();
    let [observation] = observations.as_slice() else {
        panic!("one open recorded: {observations:?}");
    };
    let report = &observation.report;
    assert_eq!(report.requested, "acipb");
    assert_eq!(report.selected.as_deref(), Some("acipb"));
    assert_eq!(report.status, BackendObservationStatus::Passed);
    assert_eq!(report.connection, BackendObservationStatus::Passed);
    assert_eq!(report.input_check, BackendObservationStatus::Passed);
    assert_eq!(
        report.input_geometry,
        Some(BackendInputGeometryObservation {
            natural_max_x: 1080,
            natural_max_y: 2400,
            rotation_degrees: 90,
        })
    );
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(report.dropped_warnings, 0);
}

/// Between two taps, the kept session is not used again, closed first and the next tap's session
/// opened by its handshake alone, when its child ended by itself, when a line came that nothing
/// asked for (never read as the next request's answer), and when it took the requests a session
/// takes (5 here: the ping, the open's `capabilities` and the first tap's three). An answer whose
/// connection is closing (a down refused, not executed, DISPATCH_FAILED) presses nothing; the
/// session's end is read then, and the next tap opens another.
#[test]
fn acipb_keep_3_an_ended_child_an_unasked_line_a_closing_answer_or_the_count_opens_again() {
    let (launcher, mut backend) = kept(tapped(), vec![gesture_session(0)]);
    tap(backend.as_mut(), (1200, 540)).expect("the first tap");
    {
        let state = launcher.state(3);
        let mut state = lock(&state);
        let now = state.now;
        state.end_at(now, 0);
    }
    tap(backend.as_mut(), (100, 200)).expect("on a session opened again");
    assert_opened_again(&launcher, backend.as_mut(), "an ended child");

    let (launcher, mut backend) = kept(tapped(), vec![gesture_session(0)]);
    tap(backend.as_mut(), (1200, 540)).expect("the first tap");
    {
        let state = launcher.state(3);
        let mut state = lock(&state);
        let now = state.now;
        state
            .pending
            .push_back((now, answer(samples::PONG, "r99").into_bytes()));
    }
    tap(backend.as_mut(), (100, 200)).expect("on a session opened again");
    assert_opened_again(&launcher, backend.as_mut(), "an unasked line");

    let (launcher, mut backend) = open_within(
        InputBridgeBounds {
            session_requests: 5,
            ..bounds()
        },
        kept_session(tapped()),
        vec![gesture_session(0)],
    );
    tap(backend.as_mut(), (1200, 540)).expect("the first tap");
    tap(backend.as_mut(), (100, 200)).expect("on a session opened again");
    assert_opened_again(&launcher, backend.as_mut(), "the requests' count");

    let (launcher, mut backend) = kept(
        vec![
            Reply::done(samples::SCREEN),
            Reply::closing(&samples::closing("DISPATCH_FAILED"), 3),
        ],
        vec![gesture_session(0)],
    );
    let error = tap(backend.as_mut(), (1200, 540)).expect_err("the down refused");
    assert_eq!(cause(&error), Some(AcipbProblem::TouchRejected));
    {
        let state = launcher.state(3);
        let state = lock(&state);
        assert!(state.input_closed, "its end read");
        assert_eq!(state.ended_by_runtime, None, "the module ended it");
    }
    tap(backend.as_mut(), (100, 200)).expect("on a session opened again");
    assert_eq!(launcher.launches(), 5);
    assert_eq!(
        launcher.lines(3),
        [
            ping_line("r1"),
            capabilities_of(2),
            capabilities_of(3),
            down_of(4, 1, (1200, 540)),
        ]
    );
    assert_eq!(
        launcher.lines(4),
        [
            ping_line("r1"),
            capabilities_line("r2"),
            down_line("r3", (100, 200)),
            up_line("r4", (100, 200)),
        ]
    );
}

/// A failure once something may have been pressed closes the kept session and is never asked
/// again nor replayed: an up whose outcome the module's client does not know
/// (`TRANSPORT_UNKNOWN_OUTCOME`), and a session whose output ended once the down was written. The
/// tap fails with its outcome not known (on the operation's own code), the session's input closed,
/// one down written; the next tap opens a session of its own and sends its own frames alone.
#[test]
fn acipb_keep_4_a_failure_after_the_press_closes_the_session_and_is_never_replayed() {
    // On a window the same refusal of Down and of a later frame has different
    // effects. A veto after the screen read must write no Down at all.
    struct Window(bool);
    impl InputOperationCheck for Window {
        fn check(&self, _: InputCheckPhase) -> DeviceResult<Duration> {
            panic!("a window gate does not drive the gesture's moves or lift")
        }

        fn before_press(&self, planned: Option<Duration>) -> DeviceResult<()> {
            let tap = InputBridgeGesture::Tap { at: (1200, 540) };
            assert_eq!(planned, Some(tap.planned().0));
            if self.0 {
                return Err(DeviceError::input_check_stopped(
                    InputCheckStop::Cancelled,
                    "window ended",
                ));
            }
            Ok(())
        }
    }
    for (blocked, after_down) in [(true, false), (false, false), (false, true)] {
        let mut replies = vec![Reply::done(samples::SCREEN)];
        if after_down {
            replies.push(Reply::done(samples::DOWN_DONE));
        }
        replies.push(Reply::done(samples::DOWN_LAYOUT_CHANGED));
        let (launcher, mut backend) = kept(replies, Vec::new());
        backend.rest_on(Some(InputFrameShape {
            width: 2400,
            height: 1080,
            rotation: Some(CaptureRotation::R90),
        }));
        let context = InputExecutionContext {
            geometry: None,
            check: Arc::new(Window(blocked)),
        };
        let error = backend
            .tap_in_frame(&witness(), 1200, 540, &context)
            .expect_err("the window gesture was refused");
        assert_eq!(launcher.launches(), 4);
        if blocked {
            assert_eq!(error.input_check_stop(), Some(InputCheckStop::Cancelled));
            assert_eq!(launcher.lines(3).len(), 3);
        } else {
            let failure = error.acipb_failure().expect("typed gesture refusal");
            assert_eq!(failure.problem, AcipbProblem::LayoutChanged);
            assert_eq!(
                failure.no_press,
                (!after_down).then_some(crate::AcipbNoPress::Gesture)
            );
            assert_eq!(launcher.lines(3).len(), if after_down { 5 } else { 4 });
            assert_eq!(lock(&launcher.state(3)).input_closed, after_down);
        }
        backend
            .close_once(DeviceCloseAuthority::LocalOnly)
            .expect("window session closed");
    }
    let cases = [
        (
            vec![
                Reply::done(samples::SCREEN),
                Reply::done(samples::DOWN_DONE),
                Reply::closing(&samples::closing("TRANSPORT_UNKNOWN_OUTCOME"), 4),
            ],
            AcipbProblem::OutcomeUnknown,
            5,
        ),
        (
            vec![Reply::done(samples::SCREEN), Reply::Gone { after: ms(5) }],
            AcipbProblem::SessionEnded,
            4,
        ),
    ];
    for (replies, problem, written) in cases {
        let (launcher, mut backend) = kept(replies, vec![gesture_session(0)]);
        let error = tap(backend.as_mut(), (1200, 540)).expect_err("not known");
        assert_eq!(cause(&error), Some(problem), "{problem}");
        assert_eq!(problem.landing(), AcipbLanding::Kept, "{problem}");
        assert_eq!(launcher.launches(), 4, "{problem}: never asked again");
        let lines = launcher.lines(3);
        assert_eq!(lines.len(), written, "{problem}: {lines:?}");
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.contains("\"cmd\":\"down\""))
                .count(),
            1,
            "{problem}"
        );
        assert!(
            lock(&launcher.state(3)).input_closed,
            "{problem}: the session closed"
        );

        tap(backend.as_mut(), (100, 200)).expect("on a session opened again");
        assert_eq!(launcher.launches(), 5, "{problem}");
        assert_eq!(launcher.lines(3).len(), written, "{problem}");
        assert_eq!(
            launcher.lines(4),
            [
                ping_line("r1"),
                capabilities_line("r2"),
                down_line("r3", (100, 200)),
                up_line("r4", (100, 200)),
            ],
            "{problem}: the next tap's own frames, nothing replayed"
        );
    }
}

/// The close closes the kept session: its input closed, its own end read (its child not ended by
/// the Runtime), one resource confirmed; a second close holds nothing. A session whose child does
/// not end once its input is closed, and whose end the Runtime cannot confirm, makes the close fail
/// with its resources unconfirmed.
#[test]
fn acipb_keep_5_the_close_closes_the_kept_session_or_says_it_is_unconfirmed() {
    let (launcher, mut backend) = kept(Vec::new(), Vec::new());
    assert_eq!(
        backend
            .close_once(DeviceCloseAuthority::LocalOnly)
            .expect("closed"),
        DeviceResourceCloseOutcome::confirmed(1)
    );
    {
        let state = launcher.state(3);
        let state = lock(&state);
        assert!(state.input_closed);
        assert!(state.ended());
        assert_eq!(state.ended_by_runtime, None);
    }
    assert_eq!(
        backend
            .close_once(DeviceCloseAuthority::LocalOnly)
            .expect("nothing held"),
        DeviceResourceCloseOutcome::confirmed(0)
    );
    assert_eq!(
        launcher.lines(3),
        [ping_line("r1"), capabilities_line("r2")]
    );

    let stuck = Script {
        on_close: None,
        ..kept_session(Vec::new())
    }
    .unconfirmed();
    let (launcher, mut backend) = open_within(bounds(), stuck, Vec::new());
    let error = backend
        .close_once(DeviceCloseAuthority::LocalOnly)
        .expect_err("not confirmed");
    assert_eq!(
        error.resource_quiescence(),
        Some(DeviceResourceQuiescence::Unconfirmed)
    );
    let state = launcher.state(3);
    let state = lock(&state);
    assert!(state.input_closed);
    assert!(state.end_failed_at.is_some());
}

/// The coordinator's rulings of 12-20 on the kept session, 3: a session's `capabilities` or `down`
/// refused, not executed, because the display takes no touch (DISPLAY_NOT_INTERACTIVE) is a
/// sleeping phone (`input_unavailable`, landing on `device_asleep`): nothing is pressed (no down
/// after the `capabilities`, no up after the down), nothing wakes the phone, and the session is
/// kept; the next tap presses on it. After the press the word stays as it was.
#[test]
fn acipb_keep_6_a_display_that_takes_no_touch_is_a_sleeping_phone_and_nothing_is_pressed() {
    let not_interactive = |sample: &str, code: &str| {
        sample.replace(
            &format!("\"code\":\"{code}\""),
            "\"code\":\"DISPLAY_NOT_INTERACTIVE\"",
        )
    };
    let mut replies = vec![
        Reply::done(&not_interactive(
            samples::UNKNOWN_COMMAND,
            "UNKNOWN_COMMAND",
        )),
        Reply::done(samples::SCREEN),
        Reply::done(&not_interactive(
            samples::DOWN_LAYOUT_CHANGED,
            "LAYOUT_OR_DEVICE_CHANGED",
        )),
    ];
    replies.extend(tapped());
    let (launcher, mut backend) = kept(replies, Vec::new());
    for written in [3, 5] {
        let error = tap(backend.as_mut(), (1200, 540)).expect_err("asleep");
        assert_eq!(cause(&error), Some(AcipbProblem::InputUnavailable));
        assert_eq!(launcher.lines(3).len(), written);
    }
    assert_eq!(
        launcher.lines(3),
        [
            ping_line("r1"),
            capabilities_of(2),
            capabilities_of(3),
            capabilities_of(4),
            down_of(5, 1, (1200, 540)),
        ]
    );
    assert_eq!(
        AcipbProblem::InputUnavailable.landing(),
        AcipbLanding::Asleep
    );
    tap(backend.as_mut(), (1200, 540)).expect("on the same session");
    assert_eq!(launcher.launches(), 4);
    assert_eq!(launcher.lines(3).len(), 8);

    let rejected = InputBridgeDisposition::RejectedNotExecuted;
    let word = Some(InputBridgeFailureWord::DisplayNotInteractive);
    for step in [InputBridgeStep::BeforeDown, InputBridgeStep::Down] {
        let failure = InputBridgeTouchFailure::answered(step, refused(word, rejected));
        assert_eq!(
            (failure.class, failure.problem),
            (
                InputBridgeTouchClass::PressedNothing,
                InputBridgeTouchProblem::InputUnavailable
            ),
            "{step:?}"
        );
    }
    let after =
        InputBridgeTouchFailure::answered(InputBridgeStep::AfterDown, refused(word, rejected));
    assert_eq!(
        (after.class, after.problem),
        (
            InputBridgeTouchClass::Unknown,
            InputBridgeTouchProblem::TouchRejected
        )
    );
}

/// The coordinator's rulings of 12-20 on the kept session, 11: a touch dropped while it keeps its
/// session (no close) has that session's input closed and its child ended.
#[test]
fn acipb_keep_7_a_touch_dropped_with_its_session_ends_the_child() {
    let (launcher, backend) = kept(Vec::new(), Vec::new());
    assert_eq!(launcher.ended_by_runtime(3), None);
    drop(backend);
    assert!(launcher.ended_by_runtime(3).is_some());
    assert!(lock(&launcher.state(3)).input_closed);
}
