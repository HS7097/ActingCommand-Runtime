// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 ACIPB-WIRE (`contracts/device-binding.md`, "The ACIPB backends";
//! `contracts/backend-open-observation.md`, "ACIPB"): an Android handset's touch and frames through
//! its InputBridge module, the backends an instance selects with `touch_backend: "acipb"` and
//! `capture_backend: "acipb"`, in the simplest form that works: one session per gesture and one
//! single-frame command per frame. A session kept for a lease and a kept stream of frames are later
//! slices. Whether the backends are used is their handshake's alone: nothing here reads the
//! phone's model, kernel or properties, and no list of phones is kept.
//!
//! - **The touch's open is its handshake** ([`open_acipb_touch`]): the self-check first, which
//!   holds a phone back only for a quarantine it says in so many words (what it noted goes into
//!   the open's report, one closed word each), then one session: its hello (protocol version 2,
//!   input available), the handshake's `ping`, the session's `capabilities` (the screen's width,
//!   height and rotation, which the report records) and its close. Another writer's seat is
//!   refused (`writer_busy`: not waited for, not taken, not asked again), a hello that says input
//!   is not available is a sleeping phone (`input_unavailable`: nothing is sent to wake it), and
//!   every other handshake not done is one closed cause of its own ([`AcipbProblem`]).
//! - **A gesture** (a tap, a long tap, a swipe, the three drags of a prepared plan) is one session
//!   of [`inputbridge_gesture_within`]: it binds the instance's `application_id` and checks that the
//!   package and the Android user bound are the instance's and that the bound screen's width,
//!   height and rotation are the frame's the input rests on ([`InputBackend::rest_on`]); an input
//!   with no such frame presses nothing (`frame_missing`). Its time to ask again within is the
//!   input's own ([`input_time_limit`]). Whatever it did is the device layer's class; an outcome
//!   not known is never asked again. Workflow #515 NAMED-TAP: a tap that names the package of the
//!   window it is for ([`InputBackend::name_application`]) binds that package for itself alone and
//!   checks the package bound, not its user; the size and rotation are checked as for every gesture.
//! - **The back key** is the system's `input keyevent KEYCODE_BACK`, as `adb_shell_input` sends
//!   it; every other key and every text are refused before anything is sent; the reset sends
//!   nothing.
//! - **A frame** is one single-frame command ([`AcipbCaptureBackend`]): its header and its PNG
//!   picture read, its geometry the header's width, height and rotation (never `wm size` or
//!   `dumpsys display`); a picture of another size than its header names is refused with both
//!   sizes (`capture_frame_invalid`). A snapshot: taken after the call, it meets any lower bound.
//!
//! Every failure carries its cause and the handset's label ([`AcipbFailure`]), never a text the
//! phone answered or its serial.

use super::InputBridgeSource;
use super::answer::{InputBridgeAnswer, InputBridgeFailureWord};
use super::check::{InputBridgeCheckNote, InputBridgeCheckProblem, inputbridge_self_check};
use super::class::{InputBridgeTouchFailure, InputBridgeTouchProblem};
use super::command::InputBridgeCommand;
use super::frame::{InputBridgeFrameProblem, read_inputbridge_frame};
use super::gesture::{
    INPUTBRIDGE_IDLE_MARGIN_MS, InputBridgeFrameSize, InputBridgeGesture, InputBridgePlan,
    inputbridge_close, inputbridge_gesture_within, inputbridge_open,
};
use super::run::{InputBridgeChildProblem, InputBridgeProblem};
use crate::{
    AcipbFailure, AcipbFrameSizes, AcipbProblem, Adb, AdbConfig, CaptureBackend,
    CaptureBackendName, CaptureExtent, CaptureFrameTransform, CaptureGeometry,
    CaptureGeometryObservation, CaptureGeometrySource, CaptureGeometryUnknownReason,
    CaptureRotation, CaptureRotationObservation, CaptureRotationSource, DeviceCloseAuthority,
    DeviceError, DeviceErrorCategory, DeviceKey, DeviceResourceCloseOutcome, DeviceResult, Frame,
    InputBackend, InputFrameShape, PreparedSegmentedSwipePlan,
};
use actingcommand_contract::{
    ACIPB_BACKEND, BackendInputGeometryObservation, BackendObservationStatus, BackendOpenEntry,
    BackendOpenReport, BackendOpenSource, FencedWrite, LifecycleNativeDetail,
};
use std::time::{Duration, Instant};

/// The most notes an open's report keeps; the rest are counted (`dropped_warnings`).
const REPORT_WARNINGS: usize = 8;

/// The instance's application an ACIPB touch binds: its `application_id` and the Android user it
/// is installed for (the entry's `android_user_id`, `0` when it names none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcipbApplication {
    pub package: String,
    pub android_user: u32,
}

/// The screen the open's handshake read: its width, height and rotation (0 to 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Screen {
    width: u32,
    height: u32,
    rotation: u8,
}

/// What the open's handshake read: the screen and the idle time its hello gave
/// (`idle_timeout_ms`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HandshakeRead {
    screen: Screen,
    idle_timeout: Duration,
}

/// The error of an ACIPB operation `what` that failed with `problem` on the handset `label`: a
/// fixed text naming the cause, never a text of the phone; what of a child could not be confirmed
/// merged in.
fn acipb_error(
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

/// The cause of a gesture's or a handshake's failure `failure`.
fn problem_of(failure: &InputBridgeTouchFailure) -> AcipbProblem {
    use InputBridgeTouchProblem as Problem;
    let word = failure.answered.and_then(|answered| answered.word);
    let focus = matches!(
        word,
        Some(InputBridgeFailureWord::FocusUnavailable | InputBridgeFailureWord::FocusChanged)
    );
    match failure.problem {
        Problem::NotStarted => AcipbProblem::AdbNotStarted,
        Problem::NoHelloInTime => AcipbProblem::NoHello,
        Problem::VersionUnsupported => AcipbProblem::VersionUnsupported,
        Problem::TouchOwnerBusy => AcipbProblem::WriterBusy,
        Problem::HandshakeRefused => AcipbProblem::HandshakeRefused,
        Problem::HelloUnreadable => AcipbProblem::NotHello,
        Problem::InputUnavailable => AcipbProblem::InputUnavailable,
        Problem::BindRefused if focus => AcipbProblem::NotInFront,
        Problem::BindRefused => AcipbProblem::BindRefused,
        Problem::BoundOtherPackage => AcipbProblem::BoundOtherPackage,
        Problem::BoundOtherUser => AcipbProblem::BoundOtherUser,
        Problem::FrameStale => AcipbProblem::FrameStale,
        Problem::PointOutside => AcipbProblem::PointOutside,
        Problem::PlanUnusable => AcipbProblem::PlanUnusable,
        Problem::TouchRejected => AcipbProblem::TouchRejected,
        Problem::BindingLost if focus => AcipbProblem::NotInFront,
        Problem::BindingLost => AcipbProblem::LayoutChanged,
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
        InputBridgeCommand::OneFrame => "one_frame",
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

/// The open's handshake on `source`: one session, its hello and its handshake's `ping`
/// ([`inputbridge_open`]), the session's `capabilities` and its close. The screen it read and the
/// idle time its hello gave (`idle_timeout_ms`), or the cause it did not, with what of a child
/// could not be confirmed.
fn handshake(
    source: &InputBridgeSource,
) -> Result<HandshakeRead, (AcipbProblem, Option<Box<DeviceError>>)> {
    let session = match inputbridge_open(source) {
        Ok(session) => session,
        Err(failed) => {
            let end = failed.end();
            let problem = end
                .failure
                .as_ref()
                .map_or(AcipbProblem::HandshakeRefused, problem_of);
            return Err((problem, end.unconfirmed));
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
        (problem, refused.unconfirmed)
    })?;
    let screen = match answer {
        InputBridgeAnswer::Done(capabilities) => Some(Screen {
            width: capabilities.width,
            height: capabilities.height,
            rotation: capabilities.rotation,
        }),
        InputBridgeAnswer::Failed(_) => None,
    };
    let end = inputbridge_close(session, None);
    match (screen, end.unconfirmed) {
        (_, Some(unconfirmed)) => Err((AcipbProblem::NotEnded, Some(unconfirmed))),
        (None, None) => Err((AcipbProblem::CapabilitiesUnanswered, None)),
        (Some(screen), None) => Ok(HandshakeRead {
            screen,
            idle_timeout,
        }),
    }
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

/// Workflow #515 ACIPB-WIRE: the touch of the Android handset `source` reaches, binding
/// `application`, opened by its handshake: the self-check, then one session's hello, `ping` and
/// `capabilities`. Its report names `acipb`, its input check passed, the handshake's screen
/// (`input_geometry`) and what the self-check noted (`warnings`, closed words; fix round 1: the
/// protocol it spoke is no warning, since an open that passed spoke version 2). A self-check that
/// holds the phone back or a handshake not done is the open's failure, its report failed and its
/// cause on the error ([`AcipbFailure`]). `adb` is the installation's adb, through which the back
/// key goes.
pub fn open_acipb_touch(
    source: InputBridgeSource,
    adb: AdbConfig,
    application: AcipbApplication,
) -> DeviceResult<AcipbTouchOpened> {
    let mut report = BackendOpenReport::unobserved(BackendOpenEntry::Input);
    report.source = BackendOpenSource::Native;
    report.requested = ACIPB_BACKEND.into();
    report.serial_configured = Some(true);
    let label = source.serial.label().to_owned();
    let notes = match inputbridge_self_check(&source) {
        Ok(ready) => ready.notes,
        Err(not_ready) => {
            for note in &not_ready.notes {
                note_into(&mut report, note_words(note));
            }
            let failure = AcipbFailure::of(self_check_problem(not_ready.problem), label);
            return Err(crate::observe_open_failure(
                report,
                acipb_error("open", failure, not_ready.unconfirmed),
            ));
        }
    };
    for note in &notes {
        note_into(&mut report, note_words(note));
    }
    let HandshakeRead {
        screen,
        idle_timeout,
    } = match handshake(&source) {
        Ok(read) => read,
        Err((problem, unconfirmed)) => {
            // The handshake is the connection's check. The input check stays unknown: a failed
            // open selected no backend, and the record's check reads it of the one selected.
            report.connection = BackendObservationStatus::Failed;
            let failure = AcipbFailure::of(problem, label);
            return Err(crate::observe_open_failure(
                report,
                acipb_error("open", failure, unconfirmed),
            ));
        }
    };
    report.selected = Some(ACIPB_BACKEND.into());
    report.status = BackendObservationStatus::Passed;
    report.connection = BackendObservationStatus::Passed;
    report.input_check = BackendObservationStatus::Passed;
    report.input_geometry = Some(input_geometry(screen));
    Ok(AcipbTouchOpened {
        opened: crate::OpenedBackend::new(
            Box::new(AcipbInputBackend {
                source,
                adb,
                application,
                label,
                frame: None,
                named: None,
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
    let limit = idle_timeout?.saturating_sub(Duration::from_millis(INPUTBRIDGE_IDLE_MARGIN_MS));
    (plan.longest_gap() >= limit).then_some(AcipbProblem::PlanUnusable)
}

/// The input's own time limit for a gesture on `source`: the longest one ask of it takes by its
/// session's own waits (its hello, the handshake's and the bind's answers, each of its frames'
/// answers, its plan's own length and its close). The gesture asks again only within it.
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

/// A rotation's number, 0 to 3, as the module's bind answers it.
const fn rotation_number(rotation: CaptureRotation) -> u8 {
    match rotation {
        CaptureRotation::R0 => 0,
        CaptureRotation::R90 => 1,
        CaptureRotation::R180 => 2,
        CaptureRotation::R270 => 3,
    }
}

/// Workflow #515 ACIPB-WIRE: an Android handset's input through ACIPB, one session per gesture.
pub struct AcipbInputBackend {
    source: InputBridgeSource,
    adb: AdbConfig,
    application: AcipbApplication,
    label: String,
    /// The frame the next input rests on, taken once by that input.
    frame: Option<InputFrameShape>,
    /// Workflow #515 NAMED-TAP: the package the next input names as the one whose window it is
    /// for, taken once by that input as its frame is.
    named: Option<String>,
}

impl AcipbInputBackend {
    /// One gesture on the frame the input rests on: none, and nothing is pressed
    /// (`frame_missing`). Workflow #515 NAMED-TAP: a gesture that names a package binds that
    /// package and checks the package bound but not its Android user (the session's bind names no
    /// user, and the window the Runtime's gate read already named the package); one that names none
    /// binds the instance's application under its Android user, as before.
    fn gesture(&mut self, gesture: &InputBridgeGesture) -> DeviceResult<()> {
        let named = self.named.take();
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
        let (package, android_user) = match named.as_deref() {
            Some(named) => (named, None),
            None => (
                self.application.package.as_str(),
                Some(self.application.android_user),
            ),
        };
        let within = input_time_limit(&self.source, gesture);
        let end =
            inputbridge_gesture_within(&self.source, package, android_user, frame, gesture, within);
        let problem = match &end.result {
            Ok(()) if end.unconfirmed.is_none() => return Ok(()),
            // Done, but a child of it could not be confirmed ended: its resources are named.
            Ok(()) => AcipbProblem::NotEnded,
            Err(failure) => problem_of(failure),
        };
        Err(acipb_error(
            "input",
            AcipbFailure::of(problem, self.label.as_str()),
            end.unconfirmed,
        ))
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
    fn rest_on(&mut self, frame: Option<InputFrameShape>) {
        self.frame = frame;
    }

    // Workflow #515 NAMED-TAP: the package the next gesture binds in place of the instance's.
    fn name_application(&mut self, package: Option<&str>) {
        self.named = package.map(str::to_owned);
    }

    fn tap(&mut self, _witness: &FencedWrite, x: i32, y: i32) -> DeviceResult<()> {
        self.gesture(&InputBridgeGesture::Tap { at: (x, y) })
    }

    fn long_tap(
        &mut self,
        _witness: &FencedWrite,
        x: i32,
        y: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        self.gesture(&InputBridgeGesture::LongTap {
            at: (x, y),
            hold_ms: duration_ms,
        })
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
        self.gesture(&InputBridgeGesture::Swipe {
            from: (x1, y1),
            to: (x2, y2),
            duration_ms,
        })
    }

    fn supports_segmented_swipe(&self) -> bool {
        true
    }

    fn segmented_swipe_prepared(
        &mut self,
        _witness: &FencedWrite,
        plan: &PreparedSegmentedSwipePlan,
    ) -> DeviceResult<()> {
        self.gesture(&InputBridgeGesture::Drag(plan.clone()))
    }

    /// The back key alone, as the system's `input keyevent KEYCODE_BACK` through adb's shell (the
    /// `adb_shell_input` way); any other key is refused before anything is sent.
    fn key(&mut self, witness: &FencedWrite, key: &str) -> DeviceResult<()> {
        self.frame = None;
        self.named = None;
        let Some(key) = DeviceKey::named(key) else {
            return Err(self.unsupported(AcipbProblem::KeyUnsupported));
        };
        Adb::new(self.adb.clone())
            .shell_input_keyevent(witness, self.source.serial.adb_arg(), key.android_name())
            .map(|_| ())
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        self.frame = None;
        self.named = None;
        Err(self.unsupported(AcipbProblem::TextUnsupported))
    }

    /// The reset sends nothing: no session is kept between two inputs, so no contact is left
    /// down.
    fn reset(&mut self, _witness: &FencedWrite) -> DeviceResult<()> {
        self.frame = None;
        self.named = None;
        Ok(())
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        // It holds nothing between two inputs.
        Ok(DeviceResourceCloseOutcome::confirmed(0))
    }
}

/// Workflow #515 ACIPB-WIRE: the capture of the Android handset `source` reaches, one
/// single-frame command per frame. It holds nothing between two frames; its open's first frame
/// (the explicit choice's prime) is its handshake.
pub fn acipb_capture_backend(source: InputBridgeSource) -> AcipbCaptureBackend {
    let label = source.serial.label().to_owned();
    AcipbCaptureBackend {
        source,
        label,
        last: None,
        close_result: None,
    }
}

/// Workflow #515 ACIPB-WIRE: an Android handset's frames through ACIPB.
pub struct AcipbCaptureBackend {
    source: InputBridgeSource,
    label: String,
    /// The geometry of the last frame taken, its header's.
    last: Option<CaptureGeometry>,
    close_result: Option<DeviceResult<DeviceResourceCloseOutcome>>,
}

/// The geometry of an ACIPB frame of `extent`, its rotation `rotation` (0 to 3) as its header
/// gives it, taken at `sampled_at`: the picture is its display, whole and untransformed.
pub fn acipb_frame_geometry(
    extent: CaptureExtent,
    rotation: u8,
    sampled_at: std::time::SystemTime,
) -> CaptureGeometry {
    let rotation = match rotation {
        0 => CaptureRotation::R0,
        1 => CaptureRotation::R90,
        2 => CaptureRotation::R180,
        _ => CaptureRotation::R270,
    };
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

impl AcipbCaptureBackend {
    /// The error of a frame whose bytes are no frame, `failure` its cause: a frame of no usable
    /// layout (`capture_frame_invalid`).
    fn frame_error(failure: AcipbFailure) -> DeviceError {
        acipb_error("frame", failure, None).with_diagnostic(
            DeviceErrorCategory::FrameLayout,
            crate::codes::DeviceStage::CaptureFrameLayout.location(),
        )
    }

    /// One single-frame command, its header and its picture read into a frame.
    fn take_frame(&mut self) -> DeviceResult<Frame> {
        let output = self
            .source
            .run_once(InputBridgeCommand::OneFrame)
            .map_err(|refused| {
                let problem = match (refused.problem, &refused.unconfirmed) {
                    (_, Some(_))
                    | (InputBridgeProblem::Child(InputBridgeChildProblem::NotEnded), _) => {
                        AcipbProblem::NotEnded
                    }
                    (InputBridgeProblem::Child(InputBridgeChildProblem::NotStarted), _) => {
                        AcipbProblem::AdbNotStarted
                    }
                    (InputBridgeProblem::Child(InputBridgeChildProblem::NoAnswerInTime), _) => {
                        AcipbProblem::NoAnswer
                    }
                    _ => AcipbProblem::AnswerUnreadable,
                };
                acipb_error(
                    "frame",
                    AcipbFailure::of(problem, self.label.as_str()),
                    refused.unconfirmed,
                )
            })?;
        let read = read_inputbridge_frame(&output.output, self.source.bounds.picture_limit)
            .map_err(|problem| {
                let mut failure = AcipbFailure::of(AcipbProblem::FrameUnreadable, &self.label);
                if let InputBridgeFrameProblem::PictureSizeMismatch { header, picture } = problem {
                    failure.problem = AcipbProblem::PictureSizeMismatch;
                    failure.sizes = Some(AcipbFrameSizes {
                        header_width: header.0,
                        header_height: header.1,
                        picture_width: picture.0,
                        picture_height: picture.1,
                    });
                }
                Self::frame_error(failure)
            })?;
        let header = read.header;
        let unreadable =
            || Self::frame_error(AcipbFailure::of(AcipbProblem::FrameUnreadable, &self.label));
        let mut frame = Frame::from_png(read.png.to_vec(), CaptureBackendName::Acipb)
            .map_err(|_| unreadable())?;
        let extent = CaptureExtent::new(header.width, header.height).ok_or_else(unreadable)?;
        let geometry = acipb_frame_geometry(extent, header.rotation, frame.captured_at);
        frame.geometry = CaptureGeometryObservation::Observed(geometry.clone());
        self.last = Some(geometry);
        Ok(frame)
    }
}

impl CaptureBackend for AcipbCaptureBackend {
    fn capture(&mut self) -> DeviceResult<Frame> {
        self.take_frame()
    }

    /// The display's geometry is the last frame's header's, read without another command (never
    /// `wm size` or `dumpsys display`); before any frame it is unknown.
    fn observe_geometry(&mut self, _deadline: Instant) -> DeviceResult<CaptureGeometryObservation> {
        Ok(match &self.last {
            Some(geometry) => CaptureGeometryObservation::Observed(geometry.clone()),
            None => CaptureGeometryObservation::Unknown(
                CaptureGeometryUnknownReason::ProducerObservationAbsent,
            ),
        })
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        if let Some(result) = &self.close_result {
            return result.clone();
        }
        // It holds nothing between two frames.
        let result = Ok(DeviceResourceCloseOutcome::confirmed(0));
        self.close_result = Some(result.clone());
        result
    }
}
