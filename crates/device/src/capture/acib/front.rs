// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #479 IOS-RUN (`contracts/device-binding.md`, "An iOS handset", "The foreground
//! gate"): whether the configured application is in front of an iOS handset for the frame a
//! coordinate input was decided on, read by one read-only `acib front` child
//! (`apps/acib/README.md`, "Is it in front"): `acib front --device-key <key> --key-salt-env <NAME>
//! --bundle <bundle> --expect <shape> --timeout-ms <deadline>`, `<shape>` the frame's (`landscape`
//! when it is wider than it is high, else `portrait`), through the launcher, from the program and
//! under the salt the handset's frames are taken with.
//!
//! Its words are answered as they are: `in_front` with the interface's orientation, which the
//! input on that frame then takes ([`AcibTouchState`]); `not_in_front` with the read that
//! disagrees ([`IosFrontMismatch`]); `unknown`, a refusal of the whole command and every way the
//! child gave no answer, with their cause ([`IosFrontProblem`]). `in_front` upside down is no
//! orientation `acib`'s touch takes, so it is unknown (`ios_orientation_unsupported`). A handset
//! whose press is not known to have ended asks nothing: [`IosFront::PressUnsettled`]. A child whose
//! end cannot be confirmed is the one error: its resources are unconfirmed (the host fences the
//! instance).
//!
//! Workflow #479 G3 (`contracts/device-binding.md`, "An iOS handset", "The application in front"):
//! the same reading answers a question about no frame, whether the application is in front at all
//! (the switch before a run of a device group's member, and every read of the application in front
//! of an iOS handset): [`observe_acib_application_front`] asks about a landscape frame and, only when
//! the phone's interface is of the other shape, once more about a portrait one; it leaves no reading
//! for an input, whose own gate asks again.

use super::input::{AcibTouchState, FrontReading};
use super::{
    ACIB_ANSWER_LINE_LIMIT_BYTES, ACIB_KEY_SALT_VARIABLE, ACIB_POLL, AcibCaptureSource,
    AcibCommand, ChildEnded, ChildProblem, run_child,
};
use crate::{AcibProblem, DeviceError, DeviceResult, IosFrontMismatch, IosFrontProblem};
use serde::Deserialize;
use std::time::Duration;

/// `acib`'s own deadline for one `acib front` (`--timeout-ms`), below the Runtime's wait.
pub const ACIB_FRONT_DEADLINE_MS: u64 = 8_000;
/// How long the Runtime waits for one `acib front` to end with its answer.
pub const ACIB_FRONT_WAIT_MS: u64 = 10_000;

const _: () = assert!(ACIB_FRONT_WAIT_MS > ACIB_FRONT_DEADLINE_MS);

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

/// Workflow #479 IOS-RUN: why `acib front` could not tell, and `acib`'s own word where it answered
/// one of the device or the tunnel.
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

/// Workflow #479 IOS-RUN: what the foreground gate of an iOS handset answers for one frame.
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

/// Workflow #479 IOS-RUN: the foreground gate of the iOS handset whose key is `device_key`, for its
/// application `bundle` and a frame of `width` x `height`, through the `acib` of `source`; an
/// answer `in_front` leaves its reading for that frame's input in `touch`.
pub fn observe_acib_front(
    source: &AcibCaptureSource,
    device_key: &str,
    bundle: &str,
    (width, height): (u32, u32),
    touch: &AcibTouchState,
) -> DeviceResult<IosFront> {
    let answer = ask_acib_front(source, device_key, bundle, width > height, touch)?;
    if let IosFront::InFront(orientation) = answer {
        touch.note_front(
            FrontReading {
                width,
                height,
                orientation,
            },
            bundle,
        );
    }
    Ok(answer)
}

/// Workflow #479 G3 (`contracts/device-binding.md`, "An iOS handset", "The application in front"):
/// whether the application `bundle` is in front of the iOS handset whose key is `device_key`, of
/// either shape, through the `acib` of `source`: one `acib front` asked about a landscape frame and,
/// only when the phone's interface is of the other shape (`not_in_front` with `orientation_differs`),
/// one more asked about a portrait frame, whose answer is the question's. The words are the gate's
/// ([`observe_acib_front`]); no answer leaves a reading for an input.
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

/// One `acib front` for `bundle`, asked about a frame that is landscape when `landscape`: the
/// reading an earlier check left is forgotten first, and none is left; a handset whose press is not
/// known to have ended asks nothing. Workflow #479 IOS-INPUT fix round 1: an input's read again
/// before an ask again is this one, after the input took its own reading.
pub(super) fn ask_acib_front(
    source: &AcibCaptureSource,
    device_key: &str,
    bundle: &str,
    landscape: bool,
    touch: &AcibTouchState,
) -> DeviceResult<IosFront> {
    // A reading is of this check alone.
    touch.forget_front();
    if touch.press_unsettled() {
        return Ok(IosFront::PressUnsettled);
    }
    let unknown = |problem| Ok(IosFront::Unknown(IosFrontUnknown::of(problem)));
    let Some(program) = source.program().filter(|program| program.is_file()) else {
        return unknown(IosFrontProblem::AcibMissing);
    };
    let command = AcibCommand {
        program: program.to_path_buf(),
        arguments: [
            "front",
            "--device-key",
            device_key,
            "--key-salt-env",
            ACIB_KEY_SALT_VARIABLE,
            "--bundle",
            bundle,
            "--expect",
            if landscape { "landscape" } else { "portrait" },
            "--timeout-ms",
        ]
        .into_iter()
        .map(str::to_owned)
        .chain([ACIB_FRONT_DEADLINE_MS.to_string()])
        .collect(),
        environment: vec![(ACIB_KEY_SALT_VARIABLE, source.key_salt.clone())],
    };
    let ended = match run_child(
        &*source.launcher,
        &command,
        Duration::from_millis(ACIB_FRONT_WAIT_MS),
        ACIB_POLL,
        ACIB_ANSWER_LINE_LIMIT_BYTES.saturating_add(1),
    ) {
        Ok(ended) => ended,
        Err(refused) => {
            if let Some(cleanup) = refused.unconfirmed {
                // The child or a stream of it may still run: the instance's resources are
                // unconfirmed, which the host fences.
                return Err(DeviceError::transient(format!(
                    "acib front gave no answer: {}",
                    child_cause_of(refused.problem)
                        .map_or("acib_not_ended", IosFrontProblem::as_str)
                ))
                .merge_resource_cleanup(*cleanup));
            }
            return match child_cause_of(refused.problem) {
                Some(problem) => unknown(problem),
                None => Err(DeviceError::transient(
                    "acib front gave no answer: acib_not_ended",
                )),
            };
        }
    };
    Ok(read_answer(ended, landscape))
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
    let acib_problem = AcibProblem::ALL
        .iter()
        .copied()
        .find(|known| known.as_str() == word)?;
    Some(IosFrontUnknown {
        problem: shared_cause_of(acib_problem)?,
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

/// What `acib front`'s answer `ended` says of a frame that is landscape when `landscape`: exactly
/// one line; a problem word is its cause; otherwise, of a child that ended with status 0, its
/// verdict.
fn read_answer(ended: ChildEnded, landscape: bool) -> IosFront {
    let unknown = |problem| IosFront::Unknown(IosFrontUnknown::of(problem));
    let ChildEnded { output, success } = ended;
    let limit = ACIB_ANSWER_LINE_LIMIT_BYTES;
    let Some(end) = output
        .iter()
        .take(limit.saturating_add(1))
        .position(|byte| *byte == b'\n')
    else {
        return unknown(if output.len() > limit {
            IosFrontProblem::AcibAnswerTooLong
        } else {
            IosFrontProblem::AcibAnswerIncomplete
        });
    };
    if end.saturating_add(1) != output.len() {
        return unknown(IosFrontProblem::AcibAnswerUnreadable);
    }
    let Ok(line) = serde_json::from_slice::<AcibFrontLine>(&output[..end]) else {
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
                word => [
                    IosOrientation::Portrait,
                    IosOrientation::LandscapeRight,
                    IosOrientation::LandscapeLeft,
                ]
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
