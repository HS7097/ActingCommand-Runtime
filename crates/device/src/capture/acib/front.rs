// SPDX-License-Identifier: AGPL-3.0-only

//! What the Runtime reads of an iOS handset's screen by one read-only `acib` child, through the
//! launcher, from the program and under the salt the handset's frames are taken with
//! (`contracts/device-binding.md`, "An iOS handset").
//!
//! **Before a coordinate input** (since 0.12.196; the owner's decision of 12-24; the coordinator's
//! rulings of 12-25 on the foreground gate, ruling 2; "The orientation before an input"): the
//! orientation of the interface, by `acib orientation --device-key <key> --key-salt-env <NAME> --via
//! springboard --timeout-ms <deadline>` (`apps/acib/README.md`), the one reader that builds no
//! tunnel. [`observe_acib_orientation`] answers it for the frame the input was decided on: of the
//! frame's shape, it is the input's ([`AcibTouchState`]); of the other shape, the frame is no longer
//! the phone's screen; not read, or upside down, which `acib`'s touch does not take, with its cause
//! ([`IosFrontProblem`]). Which application is in front is not asked.
//!
//! **Which application is in front** (Workflow #479 IOS-RUN; `apps/acib/README.md`, "Is it in
//! front"): `acib front --device-key <key> --key-salt-env <NAME> --bundle <bundle> --expect <shape>
//! --timeout-ms <deadline>`, `<shape>` a frame's (`landscape` when it is wider than it is high, else
//! `portrait`). Its words are answered as they are: `in_front` with the interface's orientation;
//! `not_in_front` with the read that disagrees ([`IosFrontMismatch`]); `unknown`, a refusal of the
//! whole command and every way the child gave no answer, with their cause. Asked for a frame before a
//! press on a screen no page is recognised on ([`observe_acib_front`]), and, Workflow #479 G3 ("The
//! application in front"), about no frame, by the switch before a run of a device group's member and
//! every read of the application in front of an iOS handset: [`observe_acib_application_front`] asks
//! about a landscape frame and, only when the phone's interface is of the other shape, once more
//! about a portrait one. Neither leaves a reading for an input.
//!
//! A handset whose press is not known to have ended is asked nothing of either. A child whose end
//! cannot be confirmed is the one error: its resources are unconfirmed (the host fences the
//! instance).

use super::input::{AcibTouchState, OrientationReading, command_base};
use super::{
    ACIB_ANSWER_LINE_LIMIT_BYTES, ACIB_POLL, AcibCaptureSource, AcibCommand, ChildEnded,
    ChildProblem, run_child,
};
use crate::{AcibProblem, DeviceError, DeviceResult, IosFrontMismatch, IosFrontProblem};
use serde::Deserialize;
use std::time::Duration;

/// `acib`'s own deadline for one `acib front` or `acib orientation` (`--timeout-ms`), below the
/// Runtime's wait.
pub const ACIB_FRONT_DEADLINE_MS: u64 = 8_000;
/// How long the Runtime waits for one `acib front` or `acib orientation` to end with its answer.
pub const ACIB_FRONT_WAIT_MS: u64 = 10_000;

const _: () = assert!(ACIB_FRONT_WAIT_MS > ACIB_FRONT_DEADLINE_MS);

/// The one reader of `acib orientation` the Runtime asks (`--via`): the lockdown service, no tunnel.
const ORIENTATION_READER: &str = "springboard";

/// The flag that keeps a command off a phone reached over the network (`apps/acib/README.md`, "Over
/// USB alone"): what a person's window asks of its phone.
pub(super) const USB_ONLY: &str = "--usb-only";

/// Workflow #479 IOS-RUN: the interface orientations `acib`'s touch takes (`--orientation`), in
/// `acib orientation`'s words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IosOrientation {
    /// The normal vertical way.
    Portrait,
    /// The home button on the right.
    LandscapeRight,
    /// The home button on the left.
    LandscapeLeft,
}

impl IosOrientation {
    /// `acib`'s word.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Portrait => "portrait",
            Self::LandscapeRight => "landscape_right",
            Self::LandscapeLeft => "landscape_left",
        }
    }

    const fn landscape(self) -> bool {
        matches!(self, Self::LandscapeRight | Self::LandscapeLeft)
    }
}

/// Every orientation `acib`'s touch takes.
const TOUCHED_ORIENTATIONS: [IosOrientation; 3] = [
    IosOrientation::Portrait,
    IosOrientation::LandscapeRight,
    IosOrientation::LandscapeLeft,
];

/// Workflow #479 IOS-RUN: why `acib front` could not tell, or (since 0.12.196) why no orientation was
/// read before an input, and `acib`'s own word where it answered one of the device or the tunnel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IosFrontUnknown {
    pub problem: IosFrontProblem,
    pub acib_problem: Option<AcibProblem>,
}

impl IosFrontUnknown {
    pub const fn of(problem: IosFrontProblem) -> Self {
        Self {
            problem,
            acib_problem: None,
        }
    }
}

/// Since 0.12.196: what the read of the interface's orientation before a coordinate input of an iOS
/// handset answers for the frame the input was decided on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IosFrameOrientation {
    /// The interface is in this orientation, of the frame's shape.
    Fits(IosOrientation),
    /// The interface is of the other shape: the frame is no longer the phone's screen.
    Differs,
    /// The orientation was not read, or is one `acib`'s touch does not take.
    Unread(IosFrontUnknown),
    /// An earlier gesture's press is not known to have ended: nothing was asked.
    PressUnsettled,
}

/// Workflow #479 IOS-RUN: what `acib front` answers of an iOS handset for one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IosFront {
    /// The application is in front, the interface in this orientation, of the frame's shape.
    InFront(IosOrientation),
    /// A read disagrees with the application in front.
    NotInFront(IosFrontMismatch),
    /// Nothing read disagrees and something was not read, or the child gave no answer.
    Unknown(IosFrontUnknown),
    /// An earlier gesture's press is not known to have ended: nothing was asked.
    PressUnsettled,
}

/// Since 0.12.196 (`contracts/device-binding.md`, "An iOS handset", "The orientation before an
/// input"): the orientation of the interface of the iOS handset whose key is `device_key`, read for a
/// coordinate input decided on a frame of `width` x `height`, through the `acib` of `source`; one of
/// the frame's shape leaves its reading for that input in `touch`. `usb_only`, for an input of a
/// person's window (since 0.12.205): a phone not listed over USB is not read.
pub fn observe_acib_orientation(
    source: &AcibCaptureSource,
    device_key: &str,
    (width, height): (u32, u32),
    touch: &AcibTouchState,
    usb_only: bool,
) -> DeviceResult<IosFrameOrientation> {
    // A reading is of this check alone.
    touch.forget_reading();
    let answer = ask_acib_orientation(source, device_key, width > height, touch, usb_only)?;
    if let IosFrameOrientation::Fits(orientation) = answer {
        touch.note_reading(OrientationReading {
            width,
            height,
            orientation,
        });
    }
    Ok(answer)
}

/// Workflow #479 IOS-RUN: whether the application `bundle` is in front of the iOS handset whose key
/// is `device_key` for a frame of `width` x `height`, through the `acib` of `source`. Since 0.12.196
/// no input asks it, and it leaves no reading for one.
pub fn observe_acib_front(
    source: &AcibCaptureSource,
    device_key: &str,
    bundle: &str,
    (width, height): (u32, u32),
    touch: &AcibTouchState,
) -> DeviceResult<IosFront> {
    ask_acib_front(source, device_key, bundle, width > height, touch)
}

/// Workflow #479 G3 (`contracts/device-binding.md`, "An iOS handset", "The application in front"):
/// whether the application `bundle` is in front of the iOS handset whose key is `device_key`, of
/// either shape, through the `acib` of `source`: one `acib front` asked about a landscape frame and,
/// only when the phone's interface is of the other shape (`not_in_front` with `orientation_differs`),
/// one more asked about a portrait frame, whose answer is the question's. The words are
/// [`observe_acib_front`]'s; no answer leaves a reading for an input.
pub fn observe_acib_application_front(
    source: &AcibCaptureSource,
    device_key: &str,
    bundle: &str,
    touch: &AcibTouchState,
) -> DeviceResult<IosFront> {
    let landscape = ask_acib_front(source, device_key, bundle, true, touch)?;
    if landscape != IosFront::NotInFront(IosFrontMismatch::IosOrientationDiffers) {
        return Ok(landscape);
    }
    ask_acib_front(source, device_key, bundle, false, touch)
}

/// One `acib front` for `bundle`, asked about a frame that is landscape when `landscape`; a handset
/// whose press is not known to have ended asks nothing.
fn ask_acib_front(
    source: &AcibCaptureSource,
    device_key: &str,
    bundle: &str,
    landscape: bool,
    touch: &AcibTouchState,
) -> DeviceResult<IosFront> {
    if touch.press_unsettled() {
        return Ok(IosFront::PressUnsettled);
    }
    let shape = if landscape { "landscape" } else { "portrait" };
    let own = ["--bundle", bundle, "--expect", shape];
    Ok(match ask(source, device_key, "front", &own)? {
        Ok(ended) => read_answer(ended, landscape),
        Err(problem) => IosFront::Unknown(IosFrontUnknown::of(problem)),
    })
}

/// Since 0.12.196: one `acib orientation` for a frame that is landscape when `landscape`, leaving no
/// reading; a handset whose press is not known to have ended asks nothing. An input's read again
/// before an ask again is this one, after the input took its own reading.
pub(super) fn ask_acib_orientation(
    source: &AcibCaptureSource,
    device_key: &str,
    landscape: bool,
    touch: &AcibTouchState,
    usb_only: bool,
) -> DeviceResult<IosFrameOrientation> {
    if touch.press_unsettled() {
        return Ok(IosFrameOrientation::PressUnsettled);
    }
    let own: &[&str] = if usb_only {
        &["--via", ORIENTATION_READER, USB_ONLY]
    } else {
        &["--via", ORIENTATION_READER]
    };
    Ok(match ask(source, device_key, "orientation", own)? {
        Ok(ended) => read_orientation(ended, landscape),
        Err(problem) => IosFrameOrientation::Unread(IosFrontUnknown::of(problem)),
    })
}

/// One read-only `acib` child of `verb` with its flags `own` for the phone whose key is
/// `device_key`, run to its end ([`run_read`]).
pub(super) fn ask(
    source: &AcibCaptureSource,
    device_key: &str,
    verb: &str,
    own: &[&str],
) -> DeviceResult<Result<ChildEnded, IosFrontProblem>> {
    let Some(program) = source.program().filter(|program| program.is_file()) else {
        return Ok(Err(IosFrontProblem::AcibMissing));
    };
    let mut command = command_base(source, program, verb, device_key);
    command
        .arguments
        .extend(own.iter().map(|argument| (*argument).to_owned()));
    run_read(
        source,
        verb,
        command,
        ACIB_FRONT_DEADLINE_MS,
        ACIB_FRONT_WAIT_MS,
    )
}

/// The read-only `acib` child of `command` (its verb `verb`), given `deadline_ms` of its own and
/// waited for `wait_ms`, run to its end; or, inside, why it gave no answer the Runtime could read.
/// The error is a child whose end could not be confirmed.
pub(super) fn run_read(
    source: &AcibCaptureSource,
    verb: &str,
    mut command: AcibCommand,
    deadline_ms: u64,
    wait_ms: u64,
) -> DeviceResult<Result<ChildEnded, IosFrontProblem>> {
    command
        .arguments
        .extend(["--timeout-ms".to_owned(), deadline_ms.to_string()]);
    let refused = match run_child(
        &*source.launcher,
        &command,
        Duration::from_millis(wait_ms),
        ACIB_POLL,
        ACIB_ANSWER_LINE_LIMIT_BYTES.saturating_add(1),
    ) {
        Ok(ended) => return Ok(Ok(ended)),
        Err(refused) => refused,
    };
    let cause = child_cause_of(refused.problem);
    let not_answered = || {
        DeviceError::transient(format!(
            "acib {verb} gave no answer: {}",
            cause.map_or("acib_not_ended", IosFrontProblem::as_str)
        ))
    };
    match (refused.unconfirmed, cause) {
        // The child or a stream of it may still run: the instance's resources are unconfirmed,
        // which the host fences.
        (Some(cleanup), _) => Err(not_answered().merge_resource_cleanup(*cleanup)),
        (None, Some(problem)) => Ok(Err(problem)),
        (None, None) => Err(not_answered()),
    }
}

/// The foreground's cause of what the Runtime saw of a child; `None` for a child whose end could
/// not be confirmed, which is no answer but the instance's unconfirmed resource.
const fn child_cause_of(problem: ChildProblem) -> Option<IosFrontProblem> {
    match problem {
        ChildProblem::NotStarted => Some(IosFrontProblem::AcibNotStarted),
        ChildProblem::ReadersNotStarted => Some(IosFrontProblem::AcibReadersNotStarted),
        ChildProblem::AnswerUnreadable => Some(IosFrontProblem::AcibAnswerUnreadable),
        ChildProblem::ErrorsUnreadable => Some(IosFrontProblem::AcibErrorsUnreadable),
        ChildProblem::AnswerTooLong => Some(IosFrontProblem::AcibAnswerTooLong),
        ChildProblem::StateUnreadable => Some(IosFrontProblem::AcibStateUnreadable),
        ChildProblem::NoAnswerInTime => Some(IosFrontProblem::AcibNoAnswerInTime),
        ChildProblem::AnswerIncomplete => Some(IosFrontProblem::AcibAnswerIncomplete),
        ChildProblem::NotEnded => None,
    }
}

/// The cause the step of `acib`'s word `word` of the device, the tunnel or the instruments server
/// names; `None` for a word only a screenshot answers.
const fn shared_cause_of(word: AcibProblem) -> Option<IosFrontProblem> {
    match word {
        AcibProblem::DeviceKeyUnknown | AcibProblem::DeviceNotListed => {
            Some(IosFrontProblem::IosDeviceNotListed)
        }
        AcibProblem::UsbmuxdUnreachable
        | AcibProblem::UsbmuxdListFailed
        | AcibProblem::PairRecordUnreadable => Some(IosFrontProblem::IosDeviceServiceUnreachable),
        AcibProblem::NotPaired => Some(IosFrontProblem::IosNotPaired),
        AcibProblem::LockdownUnreachable
        | AcibProblem::LockdownReadFailed
        | AcibProblem::LockdownValueUnexpected
        | AcibProblem::SessionRefused
        | AcibProblem::ServiceRefused
        | AcibProblem::TunnelFailed
        | AcibProblem::RsdUnreachable
        | AcibProblem::RsdHandshakeFailed => Some(IosFrontProblem::IosTunnelFailed),
        AcibProblem::ServiceNotListed
        | AcibProblem::ServiceUnreachable
        | AcibProblem::ServiceHandshakeFailed => Some(IosFrontProblem::IosInstrumentsServerFailed),
        AcibProblem::ChannelRefused => Some(IosFrontProblem::IosStateUnheard),
        AcibProblem::DeadlinePassed => Some(IosFrontProblem::AcibDeadlinePassed),
        AcibProblem::CommandLineInvalid
        | AcibProblem::AsyncRuntimeFailed
        | AcibProblem::KeySaltUnusable => Some(IosFrontProblem::AcibCallRefused),
        AcibProblem::ScreenshotFailed
        | AcibProblem::PictureHeaderTruncated
        | AcibProblem::PictureHeaderUnknown => None,
    }
}

/// `acib front`'s word `word` (of its `unknown`, or of a refusal of the whole command) as its
/// cause; `None` for a word of none of its answers.
fn problem_of(word: &str) -> Option<IosFrontUnknown> {
    let own = match word {
        "application_lookup_failed" | "bundle_path_unreadable" => {
            Some(IosFrontProblem::IosApplicationLookupFailed)
        }
        "process_list_failed" | "process_paths_unreadable" => {
            Some(IosFrontProblem::IosProcessListFailed)
        }
        "state_not_heard"
        | "state_unrecognized"
        | "notifications_enable_failed"
        | "notifications_read_failed" => Some(IosFrontProblem::IosStateUnheard),
        "orientation_failed" | "orientation_unknown" => Some(IosFrontProblem::IosOrientationUnread),
        _ => None,
    };
    if let Some(problem) = own {
        return Some(IosFrontUnknown::of(problem));
    }
    device_problem_of(word)
}

/// `acib`'s word `word` of the device, the tunnel or the instruments server as its cause, the word
/// kept beside it; `None` for any other.
pub(super) fn device_problem_of(word: &str) -> Option<IosFrontUnknown> {
    let acib_problem = shared_word(word)?;
    Some(IosFrontUnknown {
        problem: shared_cause_of(acib_problem)?,
        acib_problem: Some(acib_problem),
    })
}

/// `acib`'s word `word` of the device, the tunnel or a service.
fn shared_word(word: &str) -> Option<AcibProblem> {
    AcibProblem::ALL
        .iter()
        .copied()
        .find(|known| known.as_str() == word)
}

/// `acib orientation`'s word `word` (its one reader's, or of a refusal of the whole command) as its
/// cause; `None` for a word of none of its answers. The service the reader asks is the interface's
/// own, so one that could not be reached is an orientation not read.
fn orientation_problem_of(word: &str) -> Option<IosFrontUnknown> {
    let own = match word {
        "orientation_failed" => Some(IosFrontProblem::IosOrientationUnread),
        // The two refusals of a command asked for USB alone.
        "usb_device_missing" => Some(IosFrontProblem::IosDeviceNotListed),
        "usb_device_ambiguous" => Some(IosFrontProblem::IosDeviceServiceUnreachable),
        _ => None,
    };
    if let Some(problem) = own {
        return Some(IosFrontUnknown::of(problem));
    }
    let acib_problem = shared_word(word)?;
    let problem = match acib_problem {
        AcibProblem::ServiceNotListed
        | AcibProblem::ServiceUnreachable
        | AcibProblem::ServiceHandshakeFailed => IosFrontProblem::IosOrientationUnread,
        AcibProblem::ChannelRefused => return None,
        shared => shared_cause_of(shared)?,
    };
    Some(IosFrontUnknown {
        problem,
        acib_problem: Some(acib_problem),
    })
}

/// The members of `acib front`'s line the Runtime reads; every other member is left unread.
#[derive(Deserialize)]
struct AcibFrontLine {
    problem: Option<String>,
    front: Option<String>,
    mismatch: Option<String>,
    interface: Option<AcibInterface>,
}

#[derive(Deserialize)]
struct AcibInterface {
    orientation: Option<String>,
}

/// The members of `acib orientation`'s line the Runtime reads; every other member is left unread.
#[derive(Deserialize)]
struct AcibOrientationLine {
    problem: Option<String>,
    candidates: Option<Vec<AcibOrientationReader>>,
}

/// What one reader of `acib orientation` answered.
#[derive(Deserialize)]
struct AcibOrientationReader {
    via: Option<String>,
    orientation: Option<String>,
    problem: Option<String>,
}

/// The one line of `output`, its line feed the last byte: the line, or the cause of an output that
/// is not one line.
pub(super) fn line_of(output: &[u8]) -> Result<&[u8], IosFrontProblem> {
    let limit = ACIB_ANSWER_LINE_LIMIT_BYTES;
    let Some(end) = output
        .iter()
        .take(limit.saturating_add(1))
        .position(|byte| *byte == b'\n')
    else {
        return Err(if output.len() > limit {
            IosFrontProblem::AcibAnswerTooLong
        } else {
            IosFrontProblem::AcibAnswerIncomplete
        });
    };
    if end.saturating_add(1) != output.len() {
        return Err(IosFrontProblem::AcibAnswerUnreadable);
    }
    Ok(&output[..end])
}

/// What `acib orientation`'s answer `ended` says of a frame that is landscape when `landscape`:
/// exactly one line, of the one reader asked; a problem word, of the whole command or the reader's,
/// is its cause; otherwise, of a child that ended with status 0, its orientation.
fn read_orientation(ended: ChildEnded, landscape: bool) -> IosFrameOrientation {
    let unread = |problem| IosFrameOrientation::Unread(IosFrontUnknown::of(problem));
    let ChildEnded { output, success } = ended;
    let line = match line_of(&output) {
        Ok(line) => line,
        Err(problem) => return unread(problem),
    };
    let Ok(line) = serde_json::from_slice::<AcibOrientationLine>(line) else {
        return unread(IosFrontProblem::AcibAnswerUnreadable);
    };
    let reader = match line.candidates.as_deref() {
        Some([reader]) if reader.via.as_deref() == Some(ORIENTATION_READER) => Some(reader),
        _ => None,
    };
    let problem = line
        .problem
        .as_deref()
        .or_else(|| reader.and_then(|reader| reader.problem.as_deref()));
    if let Some(word) = problem {
        return orientation_problem_of(word).map_or_else(
            || unread(IosFrontProblem::AcibAnswerUnreadable),
            IosFrameOrientation::Unread,
        );
    }
    if !success {
        // It ended otherwise than with its answer (ended by another party).
        return unread(IosFrontProblem::AcibAnswerIncomplete);
    }
    match reader.and_then(|reader| reader.orientation.as_deref()) {
        Some("unknown") => unread(IosFrontProblem::IosOrientationUnread),
        Some("portrait_upside_down") if landscape => IosFrameOrientation::Differs,
        Some("portrait_upside_down") => unread(IosFrontProblem::IosOrientationUnsupported),
        word => match TOUCHED_ORIENTATIONS
            .into_iter()
            .find(|known| Some(known.as_str()) == word)
        {
            Some(known) if known.landscape() == landscape => IosFrameOrientation::Fits(known),
            Some(_) => IosFrameOrientation::Differs,
            None => unread(IosFrontProblem::AcibAnswerUnreadable),
        },
    }
}

/// What `acib front`'s answer `ended` says of a frame that is landscape when `landscape`: exactly
/// one line; a problem word is its cause; otherwise, of a child that ended with status 0, its
/// verdict.
fn read_answer(ended: ChildEnded, landscape: bool) -> IosFront {
    let unknown = |problem| IosFront::Unknown(IosFrontUnknown::of(problem));
    let ChildEnded { output, success } = ended;
    let line = match line_of(&output) {
        Ok(line) => line,
        Err(problem) => return unknown(problem),
    };
    let Ok(line) = serde_json::from_slice::<AcibFrontLine>(line) else {
        return unknown(IosFrontProblem::AcibAnswerUnreadable);
    };
    if let Some(word) = line.problem.as_deref() {
        return problem_of(word).map_or_else(
            || unknown(IosFrontProblem::AcibAnswerUnreadable),
            IosFront::Unknown,
        );
    }
    if !success {
        // It ended otherwise than with its answer (ended by another party).
        return unknown(IosFrontProblem::AcibAnswerIncomplete);
    }
    match line.front.as_deref() {
        Some("in_front") => {
            let orientation = line
                .interface
                .and_then(|interface| interface.orientation)
                .unwrap_or_default();
            match orientation.as_str() {
                "portrait_upside_down" if !landscape => {
                    unknown(IosFrontProblem::IosOrientationUnsupported)
                }
                word => TOUCHED_ORIENTATIONS
                    .into_iter()
                    .find(|known| known.as_str() == word && known.landscape() == landscape)
                    .map_or_else(
                        || unknown(IosFrontProblem::AcibAnswerUnreadable),
                        IosFront::InFront,
                    ),
            }
        }
        Some("not_in_front") => match line.mismatch.as_deref() {
            Some("not_installed") => IosFront::NotInFront(IosFrontMismatch::IosNotInstalled),
            Some("not_running") => IosFront::NotInFront(IosFrontMismatch::IosNotRunning),
            Some("suspended") => IosFront::NotInFront(IosFrontMismatch::IosSuspended),
            Some("orientation_differs") => {
                IosFront::NotInFront(IosFrontMismatch::IosOrientationDiffers)
            }
            _ => unknown(IosFrontProblem::AcibAnswerUnreadable),
        },
        _ => unknown(IosFrontProblem::AcibAnswerUnreadable),
    }
}
