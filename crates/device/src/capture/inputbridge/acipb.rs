// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 ACIPB-WIRE (`contracts/device-binding.md`, "The ACIPB backends";
//! `contracts/backend-open-observation.md`, "ACIPB"): an Android handset's touch and frames through
//! its InputBridge module, the backends an instance selects with `touch_backend: "acipb"` and
//! `capture_backend: "acipb"`: one writer's session kept by the touch (Workflow #515 ACIPB-KEEP) and
//! one stream of frames kept by the capture (Workflow #515 S2d; one single-frame command per frame
//! before), two lives that end apart. Whether the backends are used is their handshake's alone:
//! nothing here reads the phone's model, kernel or properties, and no list of phones is kept.
//!
//! - **The touch's open is its handshake** ([`open_acipb_touch`]): the self-check first, which
//!   holds a phone back only for a quarantine it says in so many words (what it noted goes into
//!   the open's report, one closed word each), then one session: its hello (protocol version 2,
//!   input available), the handshake's `ping`, the session's `capabilities` (the screen's width,
//!   height and rotation, which the report records) and its close. Another writer's seat is
//!   refused (`writer_busy`: not waited for, not taken, not asked again), a hello that says input
//!   is not available is a sleeping phone (`input_unavailable`: nothing is sent to wake it), and
//!   every other handshake not done is one closed cause of its own ([`AcipbProblem`]).
//! - **A gesture** (a tap, a long tap, a swipe, the three drags of a prepared plan): Workflow #515
//!   FREE-TOUCH: it binds nothing (the module's touch is the writer session's once its handshake is
//!   done) and checks that the width, height and rotation of the screen the session's
//!   `capabilities` answer are the frame's the input rests on ([`InputBackend::rest_on`]); an input
//!   with no such frame presses nothing (`frame_missing`). Which window is in front nothing asks
//!   (since 0.12.185 the Runtime does not either). Its time to ask again within is the
//!   input's own ([`input_time_limit`]). Whatever it did is the device layer's class; an outcome
//!   not known is never asked again. Since 0.12.206 a tap, a long tap and a swipe also go on a
//!   screen their caller names, with no frame ([`InputBackend::press_on_screen`]).
//! - **The kept session** (Workflow #515 ACIPB-KEEP; the coordinator's rulings of 12-20 on the kept
//!   session, 1, 2, 3, 5, 11 and 12): the session of the open's handshake is not closed; it is the
//!   touch's first kept session. A gesture asks its `capabilities` once on the kept session and
//!   presses there, when the session may still be used ([`InputBridgeSession::reusable`]); else
//!   that session is closed first, then one opened by its handshake alone (its hello, `ping` and
//!   `capabilities`, the gesture's one screen read; no self-check), its open recorded in the shape
//!   of the open's ([`InputBackend::take_backend_open_observations`]). A failure that pressed
//!   nothing keeps the session while its connection stays alive; one once something may have been
//!   pressed closes it, its outcome as it is, never asked again: the next gesture opens another.
//!   The close closes it and confirms its child's end ([`AcipbInputBackend`]).
//! - **The back key** is the system's `input keyevent KEYCODE_BACK`, as `adb_shell_input` sends
//!   it; every other key and every text are refused before anything is sent; the reset sends
//!   nothing (the kept session holds no contact down).
//! - **A frame** is one of the capture's stream ([`acipb_capture_backend`], [`super::stream`]; its
//!   rules are there): its header and its PNG picture read, its geometry the header's width, height
//!   and rotation (never `wm size` or `dumpsys display`); a picture of another size than its header
//!   names is none (three in a row, in two streams, are `capture_frame_invalid` with both sizes). It
//!   is given only when it is shown to be of after the lower bound the caller names, by the stream's
//!   own start alone: the touch's answers, which would tell its time closer, are not used for it.
//!
//! Every failure carries its cause and the handset's label ([`AcipbFailure`]), never a text the
//! phone answered or its serial.

use super::InputBridgeSource;
use super::answer::{
    InputBridgeAnswer, InputBridgeCapabilities, InputBridgeDisposition, InputBridgeFailure,
};
use super::check::{InputBridgeCheckNote, InputBridgeCheckProblem, inputbridge_self_check};
use super::class::{
    InputBridgeSessionExit, InputBridgeStep, InputBridgeTouchClass, InputBridgeTouchFailure,
    InputBridgeTouchProblem,
};
use super::command::InputBridgeCommand;
use super::frame::InputBridgeFrameFormat;
use super::gesture::{
    AskEnd, INPUTBRIDGE_IDLE_MARGIN_MS, InputBridgeFrameSize, InputBridgeGesture, InputBridgePlan,
    InputBridgeStepFailed, inputbridge_asks, inputbridge_check_screen, inputbridge_close,
    inputbridge_open, inputbridge_read_screen, inputbridge_stroke,
};
use super::run::{InputBridgeChildProblem, InputBridgeProblem, InputBridgeSession};
use super::stream::AcipbFrameStream;
use crate::{
    ANDROID_DEFAULT_DISPLAY, AcipbFailure, AcipbProblem, Adb, AdbConfig, BackendOpenObservation,
    CaptureBackendName, CaptureExtent, CaptureFrameTransform, CaptureGeometry,
    CaptureGeometrySource, CaptureRotation, CaptureRotationObservation, CaptureRotationSource,
    DeviceCloseAuthority, DeviceError, DeviceErrorCategory, DeviceKey, DeviceResourceCloseOutcome,
    DeviceResult, InputBackend, InputExecutionContext, InputFrameShape, InputScreen,
    InputScreenState, PreparedSegmentedSwipePlan,
};
use actingcommand_contract::{
    ACIPB_BACKEND, BackendInputGeometryObservation, BackendObservationStatus, BackendOpenEntry,
    BackendOpenReport, BackendOpenSource, FencedWrite, InputAction, LifecycleNativeDetail,
};
use std::time::Duration;

/// The most notes an open's report keeps; the rest are counted (`dropped_warnings`).
const REPORT_WARNINGS: usize = 8;

/// The screen the open's handshake read: its width, height and rotation (0 to 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Screen {
    width: u32,
    height: u32,
    rotation: u8,
}

impl Screen {
    /// The screen `capabilities` answered.
    const fn of(capabilities: &InputBridgeCapabilities) -> Self {
        Self {
            width: capabilities.width,
            height: capabilities.height,
            rotation: capabilities.rotation,
        }
    }
}

/// What the open's handshake read: Workflow #515 ACIPB-KEEP: its session, kept; the screen; and
/// the idle time its hello gave (`idle_timeout_ms`).
#[derive(Debug)]
struct HandshakeRead {
    session: InputBridgeSession,
    screen: Screen,
    idle_timeout: Duration,
}

/// The error of an ACIPB operation `what` that failed with `problem` on the handset `label`: a
/// fixed text naming the cause, never a text of the phone; what of a child could not be confirmed
/// merged in.
pub(super) fn acipb_error(
    what: &str,
    failure: AcipbFailure,
    unconfirmed: Option<Box<DeviceError>>,
) -> DeviceError {
    let error =
        DeviceError::transient(format!("acipb {what} failed: {}", failure.problem.as_str()))
            .with_acipb_failure(failure);
    match unconfirmed {
        Some(cleanup) => error.merge_resource_cleanup(*cleanup),
        None => error,
    }
}

/// The cause of a gesture's or a handshake's failure `failure`. Workflow #515 FREE-TOUCH: no
/// gesture binds, so none gives `not_in_front`, `bind_refused`, `bound_other_package` or
/// `bound_other_user` any more; the session's `capabilities` refused before a gesture are
/// `capabilities_unanswered`, as at the open.
fn problem_of(failure: &InputBridgeTouchFailure) -> AcipbProblem {
    use InputBridgeTouchProblem as Problem;
    match failure.problem {
        Problem::NotStarted => AcipbProblem::AdbNotStarted,
        Problem::NoHelloInTime => AcipbProblem::NoHello,
        Problem::VersionUnsupported => AcipbProblem::VersionUnsupported,
        Problem::TouchOwnerBusy => AcipbProblem::WriterBusy,
        Problem::HandshakeRefused => AcipbProblem::HandshakeRefused,
        Problem::HelloUnreadable => AcipbProblem::NotHello,
        Problem::InputUnavailable => AcipbProblem::InputUnavailable,
        Problem::CapabilitiesRefused => AcipbProblem::CapabilitiesUnanswered,
        Problem::FrameStale => AcipbProblem::FrameStale,
        Problem::PointOutside => AcipbProblem::PointOutside,
        Problem::PlanUnusable => AcipbProblem::PlanUnusable,
        Problem::TouchRejected => AcipbProblem::TouchRejected,
        Problem::LayoutChanged => AcipbProblem::LayoutChanged,
        Problem::GestureCancelled => AcipbProblem::GestureCancelled,
        Problem::OutcomeUnknown => AcipbProblem::OutcomeUnknown,
        Problem::StillPressed => AcipbProblem::StillPressed,
        Problem::AnswerUnreadable => AcipbProblem::AnswerUnreadable,
        Problem::NoAnswerInTime => AcipbProblem::NoAnswer,
        Problem::SessionEnded
            if matches!(
                failure.runner,
                Some(InputBridgeProblem::EndedWithoutHello { .. })
            ) =>
        {
            AcipbProblem::EndedBeforeHello
        }
        Problem::SessionEnded => AcipbProblem::SessionEnded,
        Problem::NotEnded => AcipbProblem::NotEnded,
    }
}

/// The cause of the open's self-check that did not pass with `problem`.
const fn self_check_problem(problem: InputBridgeCheckProblem) -> AcipbProblem {
    match problem {
        InputBridgeCheckProblem::PolicyQuarantined => AcipbProblem::PolicyQuarantined,
        InputBridgeCheckProblem::TouchQuarantined => AcipbProblem::KernelQuarantined,
        InputBridgeCheckProblem::BrokerQuarantined => AcipbProblem::BrokerQuarantined,
        InputBridgeCheckProblem::Unconfirmed { .. } => AcipbProblem::SelfCheckUnconfirmed,
    }
}

/// The word of a status command of the self-check in a note.
const fn command_word(command: InputBridgeCommand) -> &'static str {
    match command {
        InputBridgeCommand::PolicyStatus => "policy_status",
        InputBridgeCommand::AdbRootStatus => "adb_root_status",
        InputBridgeCommand::TouchStatus => "touch_status",
        InputBridgeCommand::Session => "session",
        InputBridgeCommand::DisplayStatus => "display_status",
        InputBridgeCommand::Stream { .. } => "stream",
    }
}

/// A note of the self-check as the open's report keeps it: closed words of the Runtime's own.
fn note_words(note: &InputBridgeCheckNote) -> String {
    match note {
        InputBridgeCheckNote::PolicyNotActive => "self_check policy_not_active".to_owned(),
        InputBridgeCheckNote::RootNotOff => "self_check root_not_off".to_owned(),
        InputBridgeCheckNote::DisplayNotCalibrated => {
            "self_check display_not_calibrated".to_owned()
        }
        InputBridgeCheckNote::NotOk { command } => {
            format!("self_check not_ok {}", command_word(*command))
        }
        InputBridgeCheckNote::NotClean { command } => {
            format!("self_check not_clean {}", command_word(*command))
        }
        InputBridgeCheckNote::SchemaOther { command } => {
            format!("self_check schema_other {}", command_word(*command))
        }
        InputBridgeCheckNote::Unanswered { command, .. } => {
            format!("self_check unanswered {}", command_word(*command))
        }
    }
}

/// `words` added to `report`'s warnings, the ones past its cap counted.
fn note_into(report: &mut BackendOpenReport, words: String) {
    if report.warnings.len() < REPORT_WARNINGS {
        report
            .warnings
            .push(LifecycleNativeDetail::new(words, false));
    } else {
        report.dropped_warnings = report.dropped_warnings.saturating_add(1);
    }
}

/// The host only consumes this evidence for window input. A failed handshake
/// can have the same cause with and without an explicit rejection.
fn open_error(
    source: &InputBridgeSource,
    problem: AcipbProblem,
    refused: bool,
    unconfirmed: Option<Box<DeviceError>>,
) -> DeviceError {
    let mut detail = AcipbFailure::of(problem, source.serial.label());
    if refused && unconfirmed.is_none() {
        detail = detail.with_open_refusal();
    }
    acipb_error("open", detail, unconfirmed)
}

fn rejected(answer: InputBridgeFailure) -> bool {
    answer.word.is_some() && answer.disposition == InputBridgeDisposition::RejectedNotExecuted
}

/// The open's handshake on `source`: one session, its hello and its handshake's `ping`
/// ([`inputbridge_open`]), and the session's `capabilities`. Workflow #515 ACIPB-KEEP: the session
/// is not closed: with the screen it read and the idle time its hello gave (`idle_timeout_ms`) it
/// is the touch's first kept session. Or the cause it did not, with what of a child could not be
/// confirmed; a session whose `capabilities` were refused is closed, as a handshake not done keeps
/// none.
fn handshake(source: &InputBridgeSource) -> DeviceResult<HandshakeRead> {
    let session = match inputbridge_open(source) {
        Ok(session) => session,
        Err(failed) => {
            let end = failed.end();
            let problem = end
                .failure
                .as_ref()
                .map_or(AcipbProblem::HandshakeRefused, problem_of);
            let refused = end.closing.is_none()
                && end
                    .failure
                    .is_some_and(|failure| match (failure.answered, failure.runner) {
                        (Some(answer), _) => rejected(answer),
                        (
                            _,
                            Some(
                                InputBridgeProblem::InputUnavailable
                                | InputBridgeProblem::VersionUnsupported,
                            ),
                        ) => true,
                        (_, Some(InputBridgeProblem::HandshakeEnded { exit })) => {
                            InputBridgeSessionExit::of(exit) == InputBridgeSessionExit::Refused
                        }
                        _ => false,
                    });
            return Err(open_error(source, problem, refused, end.unconfirmed));
        }
    };
    let idle_timeout = session.idle_timeout();
    let (session, answer) = session.capabilities().map_err(|refused| {
        let problem = match (refused.problem, &refused.unconfirmed) {
            (_, Some(_)) | (InputBridgeProblem::Child(InputBridgeChildProblem::NotEnded), _) => {
                AcipbProblem::NotEnded
            }
            _ => AcipbProblem::CapabilitiesUnanswered,
        };
        open_error(source, problem, false, refused.unconfirmed)
    })?;
    match answer {
        InputBridgeAnswer::Done(capabilities) => Ok(HandshakeRead {
            session,
            screen: Screen::of(&capabilities),
            idle_timeout,
        }),
        InputBridgeAnswer::Failed(answer) => {
            let end = inputbridge_close(session, None);
            let problem = if end.unconfirmed.is_some() {
                AcipbProblem::NotEnded
            } else {
                AcipbProblem::CapabilitiesUnanswered
            };
            Err(open_error(
                source,
                problem,
                end.closing.is_none() && rejected(answer),
                end.unconfirmed,
            ))
        }
    }
}

/// The report of an ACIPB touch's open before it is observed: native, `acipb` requested, its
/// serial configured.
fn touch_report() -> BackendOpenReport {
    let mut report = BackendOpenReport::unobserved(BackendOpenEntry::Input);
    report.source = BackendOpenSource::Native;
    report.requested = ACIPB_BACKEND.into();
    report.serial_configured = Some(true);
    report
}

/// `report` passed: `acipb` selected, its connection and its input check passed, and the screen
/// its handshake read.
fn passed(report: &mut BackendOpenReport, screen: Screen) {
    report.selected = Some(ACIPB_BACKEND.into());
    report.status = BackendObservationStatus::Passed;
    report.connection = BackendObservationStatus::Passed;
    report.input_check = BackendObservationStatus::Passed;
    report.input_geometry = Some(input_geometry(screen));
}

/// The screen `screen` as the open's report records it: its natural (unturned) width and height
/// and its rotation in degrees.
fn input_geometry(screen: Screen) -> BackendInputGeometryObservation {
    let (natural_x, natural_y) = if screen.rotation % 2 == 1 {
        (screen.height, screen.width)
    } else {
        (screen.width, screen.height)
    };
    BackendInputGeometryObservation {
        natural_max_x: i32::try_from(natural_x).unwrap_or(i32::MAX),
        natural_max_y: i32::try_from(natural_y).unwrap_or(i32::MAX),
        rotation_degrees: u16::from(screen.rotation) * 90,
    }
}

/// Workflow #515 ACIPB-WIRE fix round 1: an ACIPB touch opened by its handshake
/// ([`open_acipb_touch`]), and the idle time its hello gave (`idle_timeout_ms`), which the Runtime
/// keeps to refuse, before an input's intent, a gesture whose plan the session would not take
/// ([`acipb_gesture_refusal`]).
pub struct AcipbTouchOpened {
    pub opened: crate::OpenedBackend<Box<dyn InputBackend>>,
    pub idle_timeout: Duration,
}

/// Workflow #515 ACIPB-WIRE: the touch of the Android handset `source` reaches, opened by its
/// handshake: the self-check, then one session's hello, `ping` and `capabilities`. Its report names
/// `acipb`, its input check passed, the handshake's screen (`input_geometry`) and what the
/// self-check noted (`warnings`, closed words; fix round 1: the protocol it spoke is no warning,
/// since an open that passed spoke version 2). A self-check that holds the phone back or a
/// handshake not done is the open's failure, its report failed and its cause on the error
/// ([`AcipbFailure`]). `adb` is the installation's adb, through which the back key goes. Workflow
/// #515 FREE-TOUCH: it binds no application, so it is given none. Workflow #515 ACIPB-KEEP: the
/// handshake's session is not closed: the touch keeps it for its gestures.
pub fn open_acipb_touch(
    source: InputBridgeSource,
    adb: AdbConfig,
) -> DeviceResult<AcipbTouchOpened> {
    let mut report = touch_report();
    let label = source.serial.label().to_owned();
    let notes = match inputbridge_self_check(&source) {
        Ok(ready) => ready.notes,
        Err(not_ready) => {
            for note in &not_ready.notes {
                note_into(&mut report, note_words(note));
            }
            let refused = !matches!(
                not_ready.problem,
                InputBridgeCheckProblem::Unconfirmed { .. }
            );
            return Err(crate::observe_open_failure(
                report,
                open_error(
                    &source,
                    self_check_problem(not_ready.problem),
                    refused,
                    not_ready.unconfirmed,
                ),
            ));
        }
    };
    for note in &notes {
        note_into(&mut report, note_words(note));
    }
    let HandshakeRead {
        session,
        screen,
        idle_timeout,
    } = match handshake(&source) {
        Ok(read) => read,
        Err(error) => {
            // The handshake is the connection's check. The input check stays unknown: a failed
            // open selected no backend, and the record's check reads it of the one selected.
            report.connection = BackendObservationStatus::Failed;
            return Err(crate::observe_open_failure(report, error));
        }
    };
    passed(&mut report, screen);
    Ok(AcipbTouchOpened {
        opened: crate::OpenedBackend::new(
            Box::new(AcipbInputBackend {
                source,
                adb,
                label,
                frame: None,
                session: Some(session),
                reopened: Vec::new(),
            }) as Box<dyn InputBackend>,
            report,
        ),
        idle_timeout,
    })
}

/// Workflow #515 ACIPB-WIRE fix round 1 (`contracts/device-binding.md`, "The ACIPB backends"): the
/// cause an ACIPB touch refuses `gesture` for at the input's admission, before its intent is
/// written or anything is sent, on the frame of `width` x `height` it rests on: a point outside
/// that frame (`point_outside`), or a plan the session does not take, its longest gap between two
/// frames not under `idle_timeout` (the idle time the hello of the touch's last open gave) less
/// [`INPUTBRIDGE_IDLE_MARGIN_MS`] (`plan_unusable`); `None` when the gesture may go on. Without an
/// idle time (no open yet) the gap is left to the session's own check, which refuses it the same
/// way before anything is pressed.
pub fn acipb_gesture_refusal(
    gesture: &InputBridgeGesture,
    width: u32,
    height: u32,
    idle_timeout: Option<Duration>,
) -> Option<AcipbProblem> {
    let frame = InputBridgeFrameSize {
        width,
        height,
        rotation: None,
    };
    let plan = match InputBridgePlan::of(gesture, frame) {
        Ok(plan) => plan,
        Err(InputBridgeTouchProblem::PointOutside) => return Some(AcipbProblem::PointOutside),
        Err(_) => return Some(AcipbProblem::PlanUnusable),
    };
    (plan.longest_gap() >= acipb_hold_limit(idle_timeout?)).then_some(AcipbProblem::PlanUnusable)
}

/// What the longest gap between two frames of a gesture stays under ([`acipb_gesture_refusal`]), a
/// hold's whole length: the touch's `idle_timeout` less [`INPUTBRIDGE_IDLE_MARGIN_MS`].
pub const fn acipb_hold_limit(idle_timeout: Duration) -> Duration {
    idle_timeout.saturating_sub(Duration::from_millis(INPUTBRIDGE_IDLE_MARGIN_MS))
}

/// The input's own time limit for a gesture on `source`: the longest one ask of it takes by its
/// session's own waits (its hello, the handshake's and the `capabilities`' answers, each of its
/// frames' answers, its plan's own length and its close). The gesture asks again only within it.
fn input_time_limit(source: &InputBridgeSource, gesture: &InputBridgeGesture) -> Duration {
    let bounds = source.bounds;
    let (length, frames) = gesture.planned();
    let frames = u32::try_from(frames).unwrap_or(u32::MAX);
    bounds
        .hello_wait
        .saturating_add(bounds.answer_wait.saturating_mul(2))
        .saturating_add(bounds.answer_wait.saturating_mul(frames))
        .saturating_add(length)
        .saturating_add(bounds.close_wait)
}

/// A rotation's number, 0 to 3, as the module's `capabilities` answer it.
const fn rotation_number(rotation: CaptureRotation) -> u8 {
    match rotation {
        CaptureRotation::R0 => 0,
        CaptureRotation::R90 => 1,
        CaptureRotation::R180 => 2,
        CaptureRotation::R270 => 3,
    }
}

/// The rotation the module gives as the number `rotation`, 0 to 3.
const fn numbered_rotation(rotation: u8) -> CaptureRotation {
    match rotation {
        0 => CaptureRotation::R0,
        1 => CaptureRotation::R90,
        2 => CaptureRotation::R180,
        _ => CaptureRotation::R270,
    }
}

/// Since 0.12.206: the screen a session's `capabilities` answered, as a press on a named screen
/// holds it against the one it is for. The answer names the display the module's touches land on
/// (`display_id`): the main one is Android's default display, and an answer that names none the
/// Runtime reads is not taken for it.
const fn screen_state(capabilities: &InputBridgeCapabilities) -> InputScreenState {
    InputScreenState {
        width: capabilities.width,
        height: capabilities.height,
        rotation: Some(numbered_rotation(capabilities.rotation)),
        display_id: capabilities.display_id,
        main_display: matches!(capabilities.display_id, Some(ANDROID_DEFAULT_DISPLAY)),
    }
}

/// A session and the screen its `capabilities` just answered.
type SessionScreen = (InputBridgeSession, InputBridgeCapabilities);

/// The ask that found the kept session not to be used again and could not confirm its child ended
/// at its close (`closed`): no other session starts, the next one starting only after the last one
/// ended; nothing was pressed, and what was not confirmed is named.
fn not_closed(closed: AskEnd) -> AskEnd {
    AskEnd {
        failure: Some(InputBridgeTouchFailure::at(
            InputBridgeStep::BeforeDown,
            InputBridgeTouchProblem::NotEnded,
            None,
        )),
        hello_read: true,
        closing: closed.closing,
        unconfirmed: closed.unconfirmed,
        spent: Duration::ZERO,
    }
}

/// Workflow #515 ACIPB-WIRE: an Android handset's input through ACIPB. Workflow #515 ACIPB-KEEP
/// (the coordinator's rulings of 12-20 on the kept session): it keeps one writer's session between
/// two inputs, the open's handshake's first.
pub struct AcipbInputBackend {
    source: InputBridgeSource,
    adb: AdbConfig,
    label: String,
    /// The frame the next input rests on, taken once by that input.
    frame: Option<InputFrameShape>,
    /// Workflow #515 ACIPB-KEEP: the session kept between two inputs: the open's handshake's, or
    /// the last one opened again; none once it was closed or given up, until a gesture opens one.
    session: Option<InputBridgeSession>,
    /// Workflow #515 ACIPB-KEEP: the opens of the sessions opened again since they were last taken,
    /// each in the shape of the open's.
    reopened: Vec<BackendOpenObservation>,
}

impl AcipbInputBackend {
    /// One gesture on the frame the input rests on: none, and nothing is pressed
    /// (`frame_missing`). Workflow #515 FREE-TOUCH: no application is bound, and the window in
    /// front is not asked. Workflow #515 ACIPB-KEEP: a point outside the
    /// frame or a plan that is none presses nothing and leaves the kept session as it is.
    fn gesture(
        &mut self,
        gesture: &InputBridgeGesture,
        context: Option<&InputExecutionContext>,
    ) -> DeviceResult<()> {
        let Some(frame) = self.frame.take() else {
            return Err(acipb_error(
                "input",
                AcipbFailure::of(AcipbProblem::FrameMissing, self.label.as_str()),
                None,
            ));
        };
        let frame = InputBridgeFrameSize {
            width: frame.width,
            height: frame.height,
            rotation: frame.rotation.map(rotation_number),
        };
        let plan = self.plan(gesture, frame)?;
        let (failure, unconfirmed) = if let Some(context) = context {
            // A control frame buys one ask. The open or screen read can outlive it.
            let (screened, started) = self.screen(frame);
            let end = self.window_stroke(screened, started, &plan, context)?;
            (end.failure, end.unconfirmed)
        } else {
            let bounds = self.source.bounds;
            let within = input_time_limit(&self.source, gesture);
            let end = inputbridge_asks(bounds, within, || {
                let (screened, started) = self.screen(frame);
                self.stroke(screened, started, &plan)
            });
            (end.result.err(), end.unconfirmed)
        };
        self.ended(failure, unconfirmed, context)
    }

    /// Since 0.12.206: one gesture on the screen `screen` names, with no frame behind it, as a
    /// window's on a frame: one ask alone, on the kept session or one opened again. The screen its
    /// `capabilities` answer is held against `screen`, the rotation too when it has one: a screen
    /// turned by half a turn has the same size. Another screen presses nothing, keeps the session
    /// and says what was read. A screen that changed after it was read is the module's to refuse,
    /// at the `down` and with nothing pressed (`layout_changed`): refused the same way, the touch
    /// left open and holding nothing, with no screen read to tell.
    fn gesture_on_screen(
        &mut self,
        gesture: &InputBridgeGesture,
        screen: InputScreen,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        let plan = self.plan(
            gesture,
            InputBridgeFrameSize {
                width: screen.width,
                height: screen.height,
                rotation: screen.rotation.map(rotation_number),
            },
        )?;
        let (asked, started) = self.ask_screen();
        let screened = match asked {
            Ok((session, now)) => {
                if let Some(change) = screen.changed(screen_state(&now)) {
                    self.session = Some(session);
                    let failure = AcipbFailure::of(AcipbProblem::FrameStale, self.label.as_str())
                        .with_pressed_nothing();
                    return Err(
                        acipb_error("input", failure, None).with_input_screen_change(change)
                    );
                }
                Ok(session)
            }
            Err(failed) => Err(failed),
        };
        let end = self.window_stroke(screened, started, &plan, context)?;
        let changed_at_the_down = end.unconfirmed.is_none()
            && end.failure.is_some_and(|failure| {
                failure.class == InputBridgeTouchClass::PressedNothing
                    && failure.problem == InputBridgeTouchProblem::LayoutChanged
            });
        self.ended(end.failure, end.unconfirmed, Some(context))
            .map_err(|error| {
                if changed_at_the_down {
                    error.with_input_unsupported()
                } else {
                    error
                }
            })
    }

    /// The plan of `gesture` on `frame`, or its refusal before any session is used.
    fn plan(
        &self,
        gesture: &InputBridgeGesture,
        frame: InputBridgeFrameSize,
    ) -> DeviceResult<InputBridgePlan> {
        InputBridgePlan::of(gesture, frame).map_err(|problem| {
            let failure = InputBridgeTouchFailure::at(InputBridgeStep::BeforeDown, problem, None);
            acipb_error(
                "input",
                AcipbFailure::of(problem_of(&failure), self.label.as_str()),
                None,
            )
        })
    }

    /// A window's one ask once its screen was checked (`screened`): its check's last word on the
    /// plan, a refusal of which keeps the session, then the stroke.
    fn window_stroke(
        &mut self,
        screened: Result<InputBridgeSession, InputBridgeStepFailed>,
        started: Duration,
        plan: &InputBridgePlan,
        context: &InputExecutionContext,
    ) -> DeviceResult<AskEnd> {
        if screened.is_ok()
            && let Err(error) = context.check.before_press(Some(plan.duration()))
        {
            self.session = screened.ok();
            return Err(error);
        }
        Ok(self.stroke(screened, started, plan))
    }

    /// How a gesture whose last ask gave `failure` and `unconfirmed` ends; with a window's
    /// `context`, whether it is known to have pressed nothing.
    fn ended(
        &self,
        failure: Option<InputBridgeTouchFailure>,
        unconfirmed: Option<Box<DeviceError>>,
        context: Option<&InputExecutionContext>,
    ) -> DeviceResult<()> {
        let problem = match &failure {
            None if unconfirmed.is_none() => return Ok(()),
            // Done, but a child of it could not be confirmed ended: its resources are named.
            None => AcipbProblem::NotEnded,
            Some(failure) => problem_of(failure),
        };
        let mut detail = AcipbFailure::of(problem, self.label.as_str());
        let pressed_nothing = context.is_some()
            && failure.is_some_and(|failed| failed.class == InputBridgeTouchClass::PressedNothing);
        if pressed_nothing {
            detail = detail.with_pressed_nothing();
        }
        let error = acipb_error("input", detail, unconfirmed);
        match context {
            Some(context) if pressed_nothing && problem == AcipbProblem::FrameStale => {
                Err(context.check.stale_frame(error))
            }
            _ => Err(error),
        }
    }

    /// Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept session, 1, 2 and
    /// 12): one ask on `frame`. On the kept session when it may still be used
    /// ([`InputBridgeSession::reusable`]): its `capabilities` asked once, the screen checked, the
    /// gesture. Else that session is closed first, nothing pressed on it, and one opened by its
    /// handshake alone ([`Self::reopen`]); a kept session whose child could not be confirmed ended
    /// at that close opens none ([`not_closed`]). A done gesture, and a failure that pressed
    /// nothing whose connection stays alive, keep their session; a failure once something may have
    /// been pressed was closed in its step, and one whose connection is closing has its end read
    /// here: neither is kept, and the next gesture opens another. What the ask spent is its own
    /// time on the child's clock, from the ask's start.
    fn screen(
        &mut self,
        frame: InputBridgeFrameSize,
    ) -> (Result<InputBridgeSession, InputBridgeStepFailed>, Duration) {
        let (asked, started) = self.ask_screen();
        let screened =
            asked.and_then(|(session, screen)| inputbridge_check_screen(session, screen, frame));
        (screened, started)
    }

    /// The first half of [`Self::screen`]: the session to go on, kept or opened again, its
    /// `capabilities` asked once, with the screen they answered and the ask's start.
    fn ask_screen(&mut self) -> (Result<SessionScreen, InputBridgeStepFailed>, Duration) {
        let reusable = self
            .session
            .as_mut()
            .is_some_and(InputBridgeSession::reusable);
        match self.session.take() {
            Some(kept) if reusable => {
                let started = kept.elapsed();
                (inputbridge_read_screen(kept), started)
            }
            stale => {
                if let Some(stale) = stale {
                    let closed = inputbridge_close(stale, None);
                    if closed.unconfirmed.is_some() {
                        return (
                            Err(InputBridgeStepFailed::Over(Box::new(not_closed(closed)))),
                            Duration::ZERO,
                        );
                    }
                }
                (self.reopen(), Duration::ZERO)
            }
        }
    }

    fn stroke(
        &mut self,
        screened: Result<InputBridgeSession, InputBridgeStepFailed>,
        started: Duration,
        plan: &InputBridgePlan,
    ) -> AskEnd {
        match screened.and_then(|session| inputbridge_stroke(session, plan)) {
            Ok(session) => {
                let spent = session.elapsed().saturating_sub(started);
                self.session = Some(session);
                AskEnd {
                    failure: None,
                    hello_read: true,
                    closing: None,
                    unconfirmed: None,
                    spent,
                }
            }
            Err(InputBridgeStepFailed::Running { session, failure }) if !session.closing() => {
                let spent = session.elapsed().saturating_sub(started);
                self.session = Some(*session);
                AskEnd {
                    failure: Some(failure),
                    hello_read: true,
                    closing: None,
                    unconfirmed: None,
                    spent,
                }
            }
            Err(failed) => {
                let mut end = failed.end();
                end.spent = end.spent.saturating_sub(started);
                end
            }
        }
    }

    /// Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept session, 2): a
    /// session opened again for a gesture, by its handshake alone, as the open's: its hello, its
    /// `ping` and its `capabilities`, never the self-check. Its open is recorded in the open's shape
    /// (passed with the screen read, or failed with its connection). Its `capabilities` are the
    /// gesture's one screen read, its caller's to check (another screen keeps the session,
    /// nothing pressed); a handshake not done keeps no session.
    fn reopen(&mut self) -> Result<SessionScreen, InputBridgeStepFailed> {
        let mut report = touch_report();
        let (session, screen) =
            match inputbridge_open(&self.source).and_then(inputbridge_read_screen) {
                Ok(read) => read,
                Err(failed) => {
                    report.status = BackendObservationStatus::Failed;
                    report.connection = BackendObservationStatus::Failed;
                    self.reopened.push(BackendOpenObservation::new(report));
                    return Err(InputBridgeStepFailed::Over(Box::new(failed.end())));
                }
            };
        passed(&mut report, Screen::of(&screen));
        self.reopened.push(BackendOpenObservation::new(report));
        Ok((session, screen))
    }

    /// A key or a text this backend does not send (`problem`, `key_unsupported` or
    /// `text_unsupported`): refused before anything is sent. Fix round 1: its cause lands on the
    /// code of an input this touch does not perform, as at the input's admission.
    fn unsupported(&self, problem: AcipbProblem) -> DeviceError {
        acipb_error(
            "input",
            AcipbFailure::of(problem, self.label.as_str()),
            None,
        )
        .with_input_unsupported()
    }
}

impl InputBackend for AcipbInputBackend {
    /// Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept session, 2): the
    /// opens of the sessions the inputs opened again, each in the shape of the open's.
    fn take_backend_open_observations(&mut self) -> Vec<BackendOpenObservation> {
        std::mem::take(&mut self.reopened)
    }

    fn rest_on(&mut self, frame: Option<InputFrameShape>) {
        self.frame = frame;
    }

    /// Since 0.12.206: the screen the session's `capabilities` answer now: its size, its rotation
    /// and its display. The session, kept or opened again, is kept for the gestures after it; one
    /// that gave no screen is closed.
    fn read_screen(&mut self) -> DeviceResult<InputScreenState> {
        let (asked, _) = self.ask_screen();
        match asked {
            Ok((session, screen)) => {
                self.session = Some(session);
                Ok(screen_state(&screen))
            }
            Err(failed) => {
                let end = failed.end();
                let problem = end
                    .failure
                    .as_ref()
                    .map_or(AcipbProblem::CapabilitiesUnanswered, problem_of);
                Err(acipb_error(
                    "screen",
                    AcipbFailure::of(problem, self.label.as_str()),
                    end.unconfirmed,
                ))
            }
        }
    }

    /// Since 0.12.206: a gesture on the screen `screen` names ([`Self::gesture_on_screen`]).
    fn press_on_screen(
        &mut self,
        _witness: &FencedWrite,
        action: &InputAction,
        screen: InputScreen,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.frame = None;
        let gesture = match action {
            InputAction::Tap { x, y } => InputBridgeGesture::Tap { at: (*x, *y) },
            InputAction::LongTap { x, y, duration_ms } => InputBridgeGesture::LongTap {
                at: (*x, *y),
                hold_ms: *duration_ms,
            },
            InputAction::Swipe {
                x1,
                y1,
                x2,
                y2,
                duration_ms,
            } => InputBridgeGesture::Swipe {
                from: (*x1, *y1),
                to: (*x2, *y2),
                duration_ms: *duration_ms,
            },
            _ => return Err(crate::screen_press_unsupported()),
        };
        self.gesture_on_screen(&gesture, screen, context)
    }

    fn tap(&mut self, _witness: &FencedWrite, x: i32, y: i32) -> DeviceResult<()> {
        self.gesture(&InputBridgeGesture::Tap { at: (x, y) }, None)
    }

    fn tap_in_frame(
        &mut self,
        _witness: &FencedWrite,
        x: i32,
        y: i32,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.gesture(&InputBridgeGesture::Tap { at: (x, y) }, Some(context))
    }

    fn long_tap(
        &mut self,
        _witness: &FencedWrite,
        x: i32,
        y: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        self.gesture(
            &InputBridgeGesture::LongTap {
                at: (x, y),
                hold_ms: duration_ms,
            },
            None,
        )
    }

    fn long_tap_in_frame(
        &mut self,
        _witness: &FencedWrite,
        x: i32,
        y: i32,
        duration_ms: u64,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.gesture(
            &InputBridgeGesture::LongTap {
                at: (x, y),
                hold_ms: duration_ms,
            },
            Some(context),
        )
    }

    fn swipe(
        &mut self,
        _witness: &FencedWrite,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        self.gesture(
            &InputBridgeGesture::Swipe {
                from: (x1, y1),
                to: (x2, y2),
                duration_ms,
            },
            None,
        )
    }

    fn swipe_in_frame(
        &mut self,
        _witness: &FencedWrite,
        from: (i32, i32),
        to: (i32, i32),
        duration_ms: u64,
        context: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.gesture(
            &InputBridgeGesture::Swipe {
                from,
                to,
                duration_ms,
            },
            Some(context),
        )
    }

    fn supports_segmented_swipe(&self) -> bool {
        true
    }

    fn segmented_swipe_prepared(
        &mut self,
        _witness: &FencedWrite,
        plan: &PreparedSegmentedSwipePlan,
    ) -> DeviceResult<()> {
        self.gesture(&InputBridgeGesture::Drag(plan.clone()), None)
    }

    /// The back key alone, as the system's `input keyevent KEYCODE_BACK` through adb's shell (the
    /// `adb_shell_input` way); any other key is refused before anything is sent.
    fn key(&mut self, witness: &FencedWrite, key: &str) -> DeviceResult<()> {
        self.frame = None;
        let Some(key) = DeviceKey::named(key) else {
            return Err(self.unsupported(AcipbProblem::KeyUnsupported));
        };
        Adb::new(self.adb.clone())
            .shell_input_keyevent(witness, self.source.serial.adb_arg(), key.android_name())
            .map(|_| ())
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        self.frame = None;
        Err(self.unsupported(AcipbProblem::TextUnsupported))
    }

    /// The reset sends nothing. Workflow #515 ACIPB-KEEP: the session kept between two inputs holds
    /// no contact down (a gesture is done only when its `up` left none, and a failure once
    /// something may have been pressed closes its session), so none is left to lift.
    fn reset(&mut self, _witness: &FencedWrite) -> DeviceResult<()> {
        self.frame = None;
        Ok(())
    }

    /// Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept session, 11): the
    /// session kept is closed: its input closed, its exit read and its child's end confirmed, one
    /// resource. A child whose end, or a stream of it whose end, could not be confirmed is the
    /// close's failure, its resources unconfirmed, for the Runtime's fence. Without a session kept
    /// nothing is held.
    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        self.frame = None;
        let Some(session) = self.session.take() else {
            return Ok(DeviceResourceCloseOutcome::confirmed(0));
        };
        match inputbridge_close(session, None).unconfirmed {
            None => Ok(DeviceResourceCloseOutcome::confirmed(1)),
            Some(unconfirmed) => Err(*unconfirmed),
        }
    }
}

/// Workflow #515 S2d: the capture of the Android handset `source` reaches: one stream of its frames,
/// PNG and of the screen's own size, started by the first capture ([`AcipbFrameStream`]). Its open's
/// first frame (the explicit choice's prime) is its handshake.
///
/// `source` keeps a clock of its own ([`InputBridgeSource::new`]), not the one its application's
/// touch tells: whether the touch's answers and the frames' headers are on one clock is not
/// measured, and were they not, a frame of before an input could pass for one of after it. The
/// stream's own start does not need it; it tells every frame's time some half a second early, which
/// is waited longer. Either way a frame of before an input is held back only because the module
/// stamps a header when the picture is taken, not once it is encoded, which was measured on a phone
/// ([`super::clock`]). The way to one shared clock ([`InputBridgeSource::with_clock`]) is there for
/// the day the other is measured too.
pub fn acipb_capture_backend(source: InputBridgeSource) -> AcipbFrameStream {
    AcipbFrameStream::new(source, InputBridgeFrameFormat::Png)
}

/// The geometry of an ACIPB frame of `extent`, its rotation `rotation` (0 to 3) as its header
/// gives it, taken at `sampled_at`: the picture is its display, whole and untransformed.
pub fn acipb_frame_geometry(
    extent: CaptureExtent,
    rotation: u8,
    sampled_at: std::time::SystemTime,
) -> CaptureGeometry {
    let rotation = numbered_rotation(rotation);
    CaptureGeometry {
        backend: CaptureBackendName::Acipb,
        source: CaptureGeometrySource::AcipbFrameHeader,
        logical_display_extent: extent,
        rotation: CaptureRotationObservation::Observed {
            rotation,
            source: CaptureRotationSource::FrameHeader,
        },
        sampled_at,
        frame_transform: Some(CaptureFrameTransform::Identity),
        safe_insets: None,
    }
}

/// The error of a frame whose bytes are no frame, `failure` its cause: a frame of no usable layout
/// (`capture_frame_invalid`).
pub(super) fn acipb_frame_error(failure: AcipbFailure) -> DeviceError {
    acipb_error("frame", failure, None).with_diagnostic(
        DeviceErrorCategory::FrameLayout,
        crate::codes::DeviceStage::CaptureFrameLayout.location(),
    )
}
