// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #479 IOS-RUN (`contracts/device-binding.md`, "An iOS handset", "The input"): an iOS
//! handset's input through `acib`, one child per input (`apps/acib/README.md`, "Touching the
//! screen"), started through the launcher, from the program and under the salt its frames are taken
//! with (the registration's [`AcibCaptureSource`]).
//!
//! - **The open** runs one read-only `acib hid-probe`: the display service and the HID service
//!   answer and the HID service lists the main touchscreen. Nothing touches the screen. Its report
//!   names [`ACIB_TOUCH_BACKEND`] with its input check passed.
//! - **A tap, a long tap, a swipe and a drag** (the drags of a prepared plan: the vertical brake,
//!   the pause and the brake, the path) are each one `acib tap`, `long-tap`, `swipe` or `drag`
//!   with `--frame <W>x<H> --orientation <o>`: the frame and the interface orientation the host
//!   read with `acib orientation` for this very input ([`AcibTouchState`]; until 0.12.196 with
//!   `acib front`), which is taken once; an input with no such reading sends nothing
//!   (`ios_front_unread`), and neither does a point outside the frame or a gesture longer than
//!   `acib` takes.
//! - **The reset** is one `acib release`: the stream started and stopped, every contact lifted at
//!   the centre of the screen. It presses nothing.
//! - **A key and a text** are refused before anything is sent: `acib` has no command for either,
//!   and its library's buttons, keyboard and edge gestures are never called (the power and lock
//!   buttons lock the phone, which the owner forbids at all times).
//!
//! **The child's time.** `acib`'s own deadline (`--timeout-ms`) is the gesture's planned length
//! and [`ACIB_TOUCH_SETUP_MS`] and the [`ACIB_TOUCH_RESERVE_MS`] it keeps to end what it started;
//! the Runtime waits [`ACIB_TOUCH_WAIT_MARGIN_MS`] longer. **The Runtime never ends a touching
//! child before its wait has passed**, whatever its streams do: `acib` lifts its press and stops
//! its stream by its own deadline, so a child still running past the wait is past its own
//! gesture's end, and only then is it ended.
//!
//! **A press whose end is not known.** A child that ended without an answer saying that it pressed
//! nothing or lifted its press (killed, crashed, ended past the wait, an answer that cannot be read,
//! `release_failed`) leaves the input's result unknown and the phone perhaps holding a finger down:
//! [`AcibTouchState`] then refuses every coordinate input of the handset (`ios_press_unsettled`,
//! nothing sent) until its application was stopped and launched again (a restart, or a stop then a
//! launch). An `acib release` does not lift it: on a phone it stopped the stream and left the press.
//! Fix round 2: such a gesture is followed by one bounded `acib release`, which stops the stream a
//! killed child left on the phone; it changes nothing of the above, and its failure is kept beside
//! the input's own. None follows while the gesture's child may still run (its end not confirmed).
//! A drag goes through up to 32 points, every drag the Runtime prepares.
//!
//! **An ask that pressed nothing is asked again** (Workflow #479 IOS-INPUT, the coordinator's
//! rulings of 12-05). A gesture whose child answered that it failed before its press (a step before
//! the press named by its word, its line naming no `gesture` or one whose `pressed` is false), or
//! whose child the system could not start, is asked again by a new child within the same input, on
//! the same reading of its frame: three asks at most, [`ACIB_TOUCH_ASK_WAITS`] apart, and not once
//! the input has used more than [`ACIB_TOUCH_ASK_AGAIN_WITHIN`]. Fix round 1 (the coordinator's
//! rulings of 12-05, 6 and 7): the reading was the host's for that input, so before each ask again
//! the interface's orientation is read once more as the host reads it (since 0.12.196 the
//! orientation alone, not what is in front), and leaves no reading for another input; only an
//! interface still in the reading's orientation is asked again, and any other answer, or any mishap
//! of the read, ends the input with its last ask's failure. A gesture of a person's window (since
//! 0.12.205) buys one ask, over USB alone. The open's probe asks again only
//! when it built its tunnel and a service in it did not answer (`ios_touch_service_failed` with no
//! `acib` word), and not once it has used more than [`ACIB_PROBE_ASK_AGAIN_WITHIN`]. Each ask again
//! is one warning (`input_ios_retried`, where the source's warnings go); the kernel and the host
//! see one input and one result. A press not known to have ended is never asked again.

use super::front::{IosFrameOrientation, IosOrientation, USB_ONLY, ask_acib_orientation};
use super::{
    ACIB_ANSWER_LINE_LIMIT_BYTES, ACIB_KEY_SALT_VARIABLE, ACIB_POLL, AcibCaptureSource,
    AcibCommand, AcibLauncher, ChildEnded, ChildProblem, ChildRefused, Readers, StreamRead,
    end_with, run_child,
};
use crate::codes::IosInputCode;
use crate::{
    AcibProblem, DeviceCloseAuthority, DeviceError, DeviceResourceCloseOutcome,
    DeviceResourceQuiescence, DeviceResult, InputBackend, InputExecutionContext, IosInputFailure,
    IosInputProblem, PreparedSegmentedSwipePlan, SegmentedDragAction,
};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ACIB_TOUCH_BACKEND, BackendObservationStatus, BackendOpenEntry, BackendOpenReport,
    BackendOpenSource, FencedWrite,
};
use serde::Deserialize;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

// Workflow #479 IOS-RUN: the device crate's gate of this slice (exec gate map row "#479 IOS-RUN").
#[cfg(test)]
mod gate_479_ios_run;

/// The time the Runtime gives `acib` before a gesture's press: the device, the tunnel, the display
/// service, the stream's start and its 300 ms settle, and the HID service (0.7 to 0.9 s a whole tap
/// on the phone tried).
pub const ACIB_TOUCH_SETUP_MS: u64 = 6_000;
/// The same of a gesture of a person's window (since 0.12.205; `contracts/live-view.md`, "An
/// iPhone's window"), which presses on the picture the person saw: that picture ages while `acib`
/// gets ready, so it gets less. A gesture not pressed by then presses nothing (`ios_no_time_left`).
pub const ACIB_WINDOW_SETUP_MS: u64 = 3_000;
/// What `acib`'s touch commands keep of their deadline to end what they started: the lift by the
/// deadline less 2000 ms, the stream's stop by the deadline less 250 (`apps/acib/README.md`,
/// "Deadlines").
pub const ACIB_TOUCH_RESERVE_MS: u64 = 3_000;
/// How much longer than `acib`'s own deadline the Runtime waits for a touching child.
pub const ACIB_TOUCH_WAIT_MARGIN_MS: u64 = 2_000;
/// The longest gesture `acib` takes, in all.
pub const ACIB_GESTURE_LIMIT_MS: u64 = 60_000;
/// `acib`'s own deadline for the open's `hid-probe`, and each of its three steps' wait.
pub const ACIB_PROBE_DEADLINE_MS: u64 = 10_000;
const ACIB_PROBE_STEP_WAIT_MS: u64 = 4_000;
/// How long the Runtime waits for the open's `hid-probe`, which only reads.
pub const ACIB_PROBE_WAIT_MS: u64 = 12_000;
/// The press of `acib tap`, its library's own (50 ms).
pub const ACIB_TAP_PRESS_MS: u64 = 50;
/// How much of [`ACIB_TOUCH_RESERVE_MS`] `acib` keeps for after the lift (the stream's stop and the
/// line): a gesture is lifted by the deadline less this (`apps/acib/README.md`, "Deadlines").
const ACIB_AFTER_LIFT_MS: u64 = 2_000;
/// Fix round 2: the most points `acib drag` goes through (`apps/acib`, `MAX_DRAG_POINTS`), so
/// every drag the Runtime prepares, a path drag of up to `MAX_PATH_DRAG_POINTS` among them, is one
/// `acib drag`.
const ACIB_DRAG_POINTS: usize = 32;

const _: () = assert!(actingcommand_contract::MAX_PATH_DRAG_POINTS <= ACIB_DRAG_POINTS);

/// `acib`'s own deadline for a gesture planned to take `planned_ms`: the setup, the gesture and the
/// reserve `acib` keeps to end it.
pub const fn acib_touch_deadline_ms(planned_ms: u64) -> u64 {
    ACIB_TOUCH_SETUP_MS + ACIB_TOUCH_RESERVE_MS + planned_ms
}

/// How long the Runtime waits for a touching child of a gesture planned to take `planned_ms`:
/// longer than its own deadline, so the Runtime ends no gesture `acib` is still within.
pub const fn acib_touch_wait_ms(planned_ms: u64) -> u64 {
    acib_touch_deadline_ms(planned_ms) + ACIB_TOUCH_WAIT_MARGIN_MS
}

/// `acib`'s own deadline for a gesture planned to take `planned_ms`, of a person's `window` or not.
const fn gesture_deadline_ms(window: bool, planned_ms: u64) -> u64 {
    if window {
        ACIB_WINDOW_SETUP_MS + ACIB_TOUCH_RESERVE_MS + planned_ms
    } else {
        acib_touch_deadline_ms(planned_ms)
    }
}

/// The latest a gesture of a person's window planned to take `planned_ms` is lifted, from the start
/// of its child: what comes before the press, the gesture and the time `acib` gives its lift.
/// Nothing of the Runtime's reaches the child in between, so a permission that must cover the whole
/// contact covers this.
pub const fn acib_window_lift_ms(planned_ms: u64) -> u64 {
    gesture_deadline_ms(true, planned_ms) - ACIB_AFTER_LIFT_MS
}

const _: () = assert!(ACIB_AFTER_LIFT_MS < ACIB_TOUCH_RESERVE_MS);
// The Runtime's wait is always past `acib`'s own deadline.
const _: () = assert!(acib_touch_wait_ms(0) > acib_touch_deadline_ms(0));
const _: () = assert!(ACIB_PROBE_WAIT_MS > ACIB_PROBE_DEADLINE_MS);

/// Workflow #479 IOS-INPUT: the waits before the second and the third ask of one input (or of the
/// open's probe) whose ask failed before anything was pressed, on the launcher's time
/// ([`AcibLauncher::pause`]): three asks at most. Constants of this build, not configuration.
const ACIB_TOUCH_ASK_WAITS: [Duration; 2] =
    [Duration::from_millis(200), Duration::from_millis(400)];
/// Workflow #479 IOS-INPUT: an input that has used more than this when an ask fails asks no more:
/// the wait of a gesture of no length (11 s). `acib` answers a tap by its own deadline (9.05 s),
/// within it, so a tap's first ask that pressed nothing is asked again. Fix round 1: it is judged
/// before the orientation is read again, and that read's time is the input's; so a tap with its
/// asks ends within 32.45 s (this, the 400 ms wait, the wait of the `acib orientation` read again
/// before the last ask, 10 s, and the last ask's own wait, 11.05 s), and the release after a last
/// ask whose press is not known adds its own wait (11 s) as before: 43.45 s, after the host's own
/// read (10 s), far within a client's wait for a tap (125 s with its defaults).
const ACIB_TOUCH_ASK_AGAIN_WITHIN: Duration = Duration::from_millis(acib_touch_wait_ms(0));
/// Workflow #479 IOS-INPUT: the open's probe that has used more than this when it fails asks no
/// more, so that a handset's preparation, its probe with its asks again and its first frame with
/// theirs, ends within the bound a client waits for it (`CONNECTION_PREPARATION_WAIT_MS`).
const ACIB_PROBE_ASK_AGAIN_WITHIN: Duration = Duration::from_secs(3);

const _: () = assert!(
    ACIB_PROBE_ASK_AGAIN_WITHIN.as_millis()
        + ACIB_TOUCH_ASK_WAITS[1].as_millis()
        + ACIB_PROBE_WAIT_MS as u128
        + super::ACIB_SCREENSHOT_ASK_AGAIN_WITHIN.as_millis()
        + super::ACIB_SCREENSHOT_ASK_WAITS[1].as_millis()
        + super::ACIB_SCREENSHOT_WAIT_MS as u128
        <= actingcommand_contract::CONNECTION_PREPARATION_WAIT_MS as u128
);

/// The frame of one coordinate input and the interface orientation `acib orientation` read for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OrientationReading {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) orientation: IosOrientation,
}

impl OrientationReading {
    /// Whether the pixel `(x, y)` lies in the frame.
    fn holds(&self, (x, y): (i32, i32)) -> bool {
        u32::try_from(x).is_ok_and(|x| x < self.width)
            && u32::try_from(y).is_ok_and(|y| y < self.height)
    }
}

/// Whether the last gesture's press is known to have ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum PressState {
    /// Every gesture's press is known to have ended.
    #[default]
    Settled,
    /// A gesture ended without an answer that says its press ended.
    Unsettled,
    /// Since then the application was stopped; its launch settles the press.
    Stopped,
}

#[derive(Debug, Default)]
struct TouchState {
    /// The reading for the next coordinate input.
    reading: Option<OrientationReading>,
    press: PressState,
}

/// Workflow #479 IOS-RUN: what the reads of an iOS handset's screen, its input and its application
/// commands share, the registration's own, in memory: the reading of `acib orientation` for the next
/// coordinate input, and whether a gesture's press is not known to have ended.
#[derive(Debug, Default)]
pub struct AcibTouchState {
    state: Mutex<TouchState>,
}

impl AcibTouchState {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, TouchState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a gesture's press is not known to have ended: coordinate inputs are refused until
    /// the application was stopped and launched again.
    pub fn press_unsettled(&self) -> bool {
        self.lock().press != PressState::Settled
    }

    /// A gesture ended without an answer that says its press ended.
    fn mark_unsettled(&self) {
        let mut state = self.lock();
        state.press = PressState::Unsettled;
        state.reading = None;
    }

    /// The application was stopped: after a press not known to have ended, its next launch
    /// settles it. Nothing else changes.
    pub fn application_stopped(&self) {
        let mut state = self.lock();
        if state.press == PressState::Unsettled {
            state.press = PressState::Stopped;
        }
    }

    /// The application was launched: after a press not known to have ended and a stop since, the
    /// press is settled. A launch without that stop settles nothing.
    pub fn application_launched(&self) {
        let mut state = self.lock();
        if state.press == PressState::Stopped {
            state.press = PressState::Settled;
        }
    }

    /// The host's reading for the next coordinate input.
    pub(super) fn note_reading(&self, reading: OrientationReading) {
        self.lock().reading = Some(reading);
    }

    pub(super) fn forget_reading(&self) {
        self.lock().reading = None;
    }

    /// The reading for this coordinate input, taken once.
    fn take_reading(&self) -> Option<OrientationReading> {
        self.lock().reading.take()
    }
}

/// The bounds of the touch commands beside their deadline and wait (`acib_touch_deadline_ms`,
/// `acib_touch_wait_ms`): the cap on the answer's line and the time between two looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TouchBounds {
    line_limit: usize,
    poll: Duration,
}

impl TouchBounds {
    const fn runtime() -> Self {
        Self {
            line_limit: ACIB_ANSWER_LINE_LIMIT_BYTES,
            poll: ACIB_POLL,
        }
    }
}

/// One gesture, in the frame's pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Gesture {
    Tap {
        at: (i32, i32),
    },
    LongTap {
        at: (i32, i32),
        hold_ms: u64,
    },
    Swipe {
        from: (i32, i32),
        to: (i32, i32),
        duration_ms: u64,
    },
    /// One press through `points`; segment `i` takes `segments_ms[i]`, then the touch pauses
    /// `pauses_ms[i]` where it arrived.
    Drag {
        points: Vec<(i32, i32)>,
        segments_ms: Vec<u64>,
        pauses_ms: Vec<u64>,
    },
}

fn point((x, y): (i32, i32)) -> String {
    format!("{x},{y}")
}

fn joined(values: &[u64]) -> String {
    values
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

impl Gesture {
    /// A drag of a prepared plan, as `acib drag` takes it (`apps/acib/README.md`, "Touching the
    /// screen"): the vertical brake's three points, its two segments and its corner hold at the
    /// corner; the pause and the brake's three points (two without a brake), its segments and its
    /// pause at the second point; the path's points, its segments and its corner hold at every
    /// inner point.
    fn drag_of(action: &SegmentedDragAction) -> Self {
        match action {
            SegmentedDragAction::VerticalBrake(action) => Self::Drag {
                points: action.points.to_vec(),
                segments_ms: vec![action.horizontal_duration_ms, action.brake_duration_ms],
                pauses_ms: vec![action.corner_hold_ms, 0],
            },
            SegmentedDragAction::PauseAndBrake(action) if action.brake_duration_ms > 0 => {
                Self::Drag {
                    points: action.points.to_vec(),
                    segments_ms: vec![action.drag_duration_ms, action.brake_duration_ms],
                    pauses_ms: vec![action.pause_ms, 0],
                }
            }
            SegmentedDragAction::PauseAndBrake(action) => Self::Drag {
                points: action.points[..2].to_vec(),
                segments_ms: vec![action.drag_duration_ms],
                pauses_ms: vec![action.pause_ms],
            },
            SegmentedDragAction::PathDrag(action) => {
                let inner = action.points.len().saturating_sub(2);
                let mut pauses_ms = vec![action.corner_hold_ms; inner];
                pauses_ms.push(0);
                Self::Drag {
                    points: action.points.clone(),
                    segments_ms: action.segment_duration_ms.clone(),
                    pauses_ms,
                }
            }
        }
    }

    /// The command's verb.
    const fn verb(&self) -> &'static str {
        match self {
            Self::Tap { .. } => "tap",
            Self::LongTap { .. } => "long-tap",
            Self::Swipe { .. } => "swipe",
            Self::Drag { .. } => "drag",
        }
    }

    /// The points the touch passes.
    fn points(&self) -> Vec<(i32, i32)> {
        match self {
            Self::Tap { at } | Self::LongTap { at, .. } => vec![*at],
            Self::Swipe { from, to, .. } => vec![*from, *to],
            Self::Drag { points, .. } => points.clone(),
        }
    }

    /// How long the gesture takes, its press to its lift.
    fn planned_ms(&self) -> u64 {
        match self {
            Self::Tap { .. } => ACIB_TAP_PRESS_MS,
            Self::LongTap { hold_ms, .. } => *hold_ms,
            Self::Swipe { duration_ms, .. } => *duration_ms,
            Self::Drag {
                segments_ms,
                pauses_ms,
                ..
            } => segments_ms
                .iter()
                .chain(pauses_ms)
                .fold(0_u64, |total, ms| total.saturating_add(*ms)),
        }
    }

    /// The gesture's own flags, after the frame and the orientation.
    fn flags(&self) -> Vec<String> {
        match self {
            Self::Tap { at } => vec!["--at".to_owned(), point(*at)],
            Self::LongTap { at, hold_ms } => vec![
                "--at".to_owned(),
                point(*at),
                "--hold-ms".to_owned(),
                hold_ms.to_string(),
            ],
            Self::Swipe {
                from,
                to,
                duration_ms,
            } => vec![
                "--from".to_owned(),
                point(*from),
                "--to".to_owned(),
                point(*to),
                "--duration-ms".to_owned(),
                duration_ms.to_string(),
            ],
            Self::Drag {
                points,
                segments_ms,
                pauses_ms,
            } => vec![
                "--points".to_owned(),
                points
                    .iter()
                    .map(|at| point(*at))
                    .collect::<Vec<_>>()
                    .join(";"),
                "--segment-ms".to_owned(),
                joined(segments_ms),
                "--pauses-ms".to_owned(),
                joined(pauses_ms),
            ],
        }
    }
}

/// Workflow #479 IOS-RUN: the input backend of the iOS handset bound by `device_key`, opened from
/// `source` after one read-only `acib hid-probe` that found the touchscreen; `touch` is its
/// registration's shared state. A probe that fails is the open's failure, its report failed.
pub fn open_acib_touch(
    source: &AcibCaptureSource,
    device_key: &str,
    touch: Arc<AcibTouchState>,
) -> DeviceResult<crate::OpenedBackend<Box<dyn InputBackend>>> {
    let mut report = BackendOpenReport::unobserved(BackendOpenEntry::Input);
    report.source = BackendOpenSource::Native;
    report.requested = ACIB_TOUCH_BACKEND.into();
    if let Err(error) = probe(source, device_key) {
        return Err(crate::observe_open_failure(report, error));
    }
    report.selected = Some(ACIB_TOUCH_BACKEND.into());
    report.status = BackendObservationStatus::Passed;
    report.connection = BackendObservationStatus::Passed;
    report.input_check = BackendObservationStatus::Passed;
    Ok(crate::OpenedBackend::new(
        Box::new(AcibInputBackend {
            source: source.clone(),
            device_key: device_key.to_owned(),
            touch,
            bounds: TouchBounds::runtime(),
        }) as Box<dyn InputBackend>,
        report,
    ))
}

/// The base of a command of the phone whose key is `device_key`: the verb, the key on the command
/// line, the salt in the child's environment alone.
pub(super) fn command_base(
    source: &AcibCaptureSource,
    program: &Path,
    verb: &str,
    device_key: &str,
) -> AcibCommand {
    AcibCommand {
        program: program.to_path_buf(),
        arguments: [
            verb,
            "--device-key",
            device_key,
            "--key-salt-env",
            ACIB_KEY_SALT_VARIABLE,
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
        environment: vec![(ACIB_KEY_SALT_VARIABLE, source.key_salt.clone())],
    }
}

/// The device error of `failure` of the command `verb`: a fixed text naming the cause and `acib`'s
/// word, never its error text, its standard error, the command line or the salt; not fatal, unless
/// what of the child could not be confirmed (`unconfirmed`) makes it so.
fn failed(verb: &str, failure: IosInputFailure, unconfirmed: Option<DeviceError>) -> DeviceError {
    let message = match failure.acib_problem {
        Some(word) => format!(
            "acib {verb} failed: {} (acib: {})",
            failure.problem.as_str(),
            word.as_str()
        ),
        None => format!("acib {verb} failed: {}", failure.problem.as_str()),
    };
    let error = DeviceError::transient(message).with_ios_input_failure(failure);
    match unconfirmed {
        Some(cleanup) => error.merge_resource_cleanup(cleanup),
        None => error,
    }
}

/// An input refused before any child, nothing sent.
fn refused(verb: &str, problem: IosInputProblem) -> DeviceError {
    failed(verb, IosInputFailure::of(problem), None)
}

/// `error`, of a gesture known to have pressed nothing: under a person's `window` the refusal of an
/// input nothing was sent of, as the window's own check refuses one; of any other input as it is.
fn unpressed(window: Option<&InputExecutionContext>, error: DeviceError) -> DeviceError {
    match window {
        Some(_) => error.with_input_unsupported(),
        None => error,
    }
}

/// The verb of a release (`acib release`), the reset's and the one after a gesture whose press is
/// not known to have ended.
const RELEASE_VERB: &str = "release";

/// Fix round 2: `error`, the failure of a gesture whose press is not known to have ended, with the
/// end of the `acib release` that followed it: that release's failure kept beside the gesture's own
/// (`DeviceError::with_ios_input_release_failure`), and what of its child could not be confirmed
/// merged in (the instance's resources are then unconfirmed). A release that was done adds
/// nothing.
fn with_follow_up(error: DeviceError, follow_up: TouchEnd) -> DeviceError {
    let error = match follow_up.failure {
        Some(failure) => error.with_ios_input_release_failure(failure),
        None => error,
    };
    match follow_up.unconfirmed {
        Some(cleanup) => error.merge_resource_cleanup(cleanup),
        None => error,
    }
}

/// The input's cause of what the Runtime saw of a child.
const fn input_cause_of(problem: ChildProblem) -> IosInputProblem {
    match problem {
        ChildProblem::NotStarted => IosInputProblem::AcibNotStarted,
        ChildProblem::ReadersNotStarted => IosInputProblem::AcibReadersNotStarted,
        ChildProblem::AnswerUnreadable => IosInputProblem::AcibAnswerUnreadable,
        ChildProblem::ErrorsUnreadable => IosInputProblem::AcibErrorsUnreadable,
        ChildProblem::AnswerTooLong => IosInputProblem::AcibAnswerTooLong,
        ChildProblem::StateUnreadable => IosInputProblem::AcibStateUnreadable,
        ChildProblem::NoAnswerInTime => IosInputProblem::AcibNoAnswerInTime,
        ChildProblem::AnswerIncomplete => IosInputProblem::AcibAnswerIncomplete,
        ChildProblem::NotEnded => IosInputProblem::AcibNotEnded,
    }
}

/// The cause the step of `acib`'s word `word` of the device or the tunnel names, or of the display
/// or HID services; `None` for a word only a screenshot or the instruments server answers.
const fn shared_cause_of(word: AcibProblem) -> Option<IosInputProblem> {
    match word {
        AcibProblem::DeviceKeyUnknown | AcibProblem::DeviceNotListed => {
            Some(IosInputProblem::IosDeviceNotListed)
        }
        AcibProblem::UsbmuxdUnreachable
        | AcibProblem::UsbmuxdListFailed
        | AcibProblem::PairRecordUnreadable => Some(IosInputProblem::IosDeviceServiceUnreachable),
        AcibProblem::NotPaired => Some(IosInputProblem::IosNotPaired),
        AcibProblem::LockdownUnreachable
        | AcibProblem::LockdownReadFailed
        | AcibProblem::LockdownValueUnexpected
        | AcibProblem::SessionRefused
        | AcibProblem::ServiceRefused
        | AcibProblem::TunnelFailed
        | AcibProblem::RsdUnreachable
        | AcibProblem::RsdHandshakeFailed => Some(IosInputProblem::IosTunnelFailed),
        AcibProblem::ServiceNotListed
        | AcibProblem::ServiceUnreachable
        | AcibProblem::ServiceHandshakeFailed => Some(IosInputProblem::IosTouchServiceFailed),
        AcibProblem::DeadlinePassed => Some(IosInputProblem::AcibDeadlinePassed),
        AcibProblem::CommandLineInvalid
        | AcibProblem::AsyncRuntimeFailed
        | AcibProblem::KeySaltUnusable => Some(IosInputProblem::AcibCallRefused),
        AcibProblem::ChannelRefused
        | AcibProblem::ScreenshotFailed
        | AcibProblem::PictureHeaderTruncated
        | AcibProblem::PictureHeaderUnknown => None,
    }
}

/// `acib`'s word `word` of a touch command as its cause: a word of the touch's own steps is a cause
/// of its own, a word of the device, the tunnel or a service maps to its step's cause and is kept
/// beside it. `None` for a word of none of the touch commands' answers.
fn touch_problem_of(word: &str) -> Option<IosInputFailure> {
    let own = match word {
        "touchscreen_not_listed" => Some(IosInputProblem::IosTouchscreenNotListed),
        // The two refusals of a command asked for USB alone, before anything is connected.
        "usb_device_missing" => Some(IosInputProblem::IosDeviceNotListed),
        "usb_device_ambiguous" => Some(IosInputProblem::IosDeviceServiceUnreachable),
        "stream_start_failed" | "stream_start_unanswered" => {
            Some(IosInputProblem::IosStreamStartFailed)
        }
        "hid_surfaces_failed" => Some(IosInputProblem::IosHidSurfacesFailed),
        "release_all_failed" => Some(IosInputProblem::IosClearingFailed),
        "no_time_left" => Some(IosInputProblem::IosNoTimeLeft),
        "touch_send_failed" | "gesture_deadline_reached" => Some(IosInputProblem::IosGestureCut),
        "release_failed" => Some(IosInputProblem::IosReleaseFailed),
        "stream_stop_failed" | "stream_stop_unanswered" => {
            Some(IosInputProblem::IosStreamStopFailed)
        }
        _ => None,
    };
    if let Some(problem) = own {
        return Some(IosInputFailure::of(problem));
    }
    let acib_problem = AcibProblem::ALL
        .iter()
        .copied()
        .find(|known| known.as_str() == word)?;
    Some(IosInputFailure {
        problem: shared_cause_of(acib_problem)?,
        acib_problem: Some(acib_problem),
        acib_probe_part: None,
    })
}

/// The one line of `output`, its line feed the last byte: the line, or the cause of an output
/// that is not one line.
fn one_line(output: &[u8], line_limit: usize) -> Result<&[u8], IosInputProblem> {
    let Some(end) = output
        .iter()
        .take(line_limit.saturating_add(1))
        .position(|byte| *byte == b'\n')
    else {
        return Err(if output.len() > line_limit {
            IosInputProblem::AcibAnswerTooLong
        } else {
            IosInputProblem::AcibAnswerIncomplete
        });
    };
    if end.saturating_add(1) != output.len() {
        return Err(IosInputProblem::AcibAnswerUnreadable);
    }
    Ok(&output[..end])
}

/// The members of `acib hid-probe`'s line the Runtime reads; every other member is left unread.
/// Workflow #479 IOS-PROBE (0.12.118): whether the main touchscreen is listed is a member of the
/// line's `hid_surfaces` part, beside its surfaces (`apps/acib/README.md`, "Touching the screen";
/// `acib`'s `Surfaces`), not of the line itself: read there. Until 0.12.117 it was read at the top
/// of the line, where `acib` never wrote it, so no open of a real phone passed.
#[derive(Deserialize)]
struct AcibProbeLine {
    problem: Option<String>,
    hid_surfaces: Option<AcibProbeSurfaces>,
}

/// The `hid_surfaces` part of `acib hid-probe`'s line: whether the main touchscreen is among the
/// surfaces the HID service lists (absent when the list was not read).
#[derive(Deserialize)]
struct AcibProbeSurfaces {
    touchscreen: Option<bool>,
}

/// Workflow #479 IOS-INPUT: the warning of an ask again, `input_ios_retried`: the number of the ask
/// it starts (`attempts`) and the failed ask's cause with `acib`'s word and the probe's part where
/// it had them; never a key, `acib`'s error text, its standard error, the command line or the salt.
fn retried(attempts: u32, failure: IosInputFailure) -> Outcome {
    let warning = Outcome::new(IosInputCode::InputIosRetried)
        .attempts(attempts)
        .ios_input_problem(failure.problem);
    let warning = match failure.acib_problem {
        Some(word) => warning.acib_problem(word),
        None => warning,
    };
    match failure.acib_probe_part {
        Some(part) => warning.acib_probe_part(part.token()),
        None => warning,
    }
}

/// The verb of the open's probe.
const PROBE_VERB: &str = "hid-probe";

/// One read-only `acib hid-probe` of the phone whose key is `device_key`: it passes when it was
/// answered whole and the HID service lists the main touchscreen. Workflow #479 IOS-INPUT (the
/// coordinator's rulings of 12-05, 3): a probe that built its tunnel and found a service in it not
/// answering ([`probe_asks_again`]) is asked again by a new child, after the waits of
/// [`ACIB_TOUCH_ASK_WAITS`] on the launcher's time, three asks at most, unless the open has by then
/// used more than [`ACIB_PROBE_ASK_AGAIN_WITHIN`]; each ask again is one warning
/// (`input_ios_retried`). Any other end of an ask ends the open; one that still fails ends with its
/// last ask's cause.
fn probe(source: &AcibCaptureSource, device_key: &str) -> DeviceResult<()> {
    let Some(program) = source.program().filter(|program| program.is_file()) else {
        return Err(refused(PROBE_VERB, IosInputProblem::AcibMissing));
    };
    let mut command = command_base(source, program, PROBE_VERB, device_key);
    command.arguments.extend([
        "--wait-ms".to_owned(),
        ACIB_PROBE_STEP_WAIT_MS.to_string(),
        "--timeout-ms".to_owned(),
        ACIB_PROBE_DEADLINE_MS.to_string(),
    ]);
    let launcher = &*source.launcher;
    let started = launcher.now();
    let mut waits = ACIB_TOUCH_ASK_WAITS.iter();
    let mut asks = 1_u32;
    loop {
        let (failure, unconfirmed) = match ask_probe(launcher, &command) {
            Ok(()) => return Ok(()),
            Err(refused) => refused,
        };
        let again = unconfirmed.is_none()
            && probe_asks_again(failure)
            && launcher.now().saturating_sub(started) <= ACIB_PROBE_ASK_AGAIN_WITHIN;
        match waits.next() {
            Some(wait) if again => {
                asks += 1;
                source.warn(&retried(asks, failure));
                launcher.pause(*wait);
            }
            _ => {
                return Err(failed(
                    PROBE_VERB,
                    failure,
                    unconfirmed.map(|cleanup| *cleanup),
                ));
            }
        }
    }
}

/// Workflow #479 IOS-INPUT (the coordinator's rulings of 12-05, 3): whether a probe that failed so
/// is asked again: its tunnel was built and a service in it did not answer, the line naming no
/// problem of `acib`'s (`ios_touch_service_failed` with no `acib_problem`). The probe presses
/// nothing either way; every other failure of it ends the open as before.
fn probe_asks_again(failure: IosInputFailure) -> bool {
    failure.problem == IosInputProblem::IosTouchServiceFailed && failure.acib_problem.is_none()
}

/// One `acib hid-probe` child of `command`: done, or its failure and what of the child could not
/// be confirmed.
fn ask_probe(
    launcher: &dyn AcibLauncher,
    command: &AcibCommand,
) -> Result<(), (IosInputFailure, Option<Box<DeviceError>>)> {
    let ended = run_child(
        launcher,
        command,
        Duration::from_millis(ACIB_PROBE_WAIT_MS),
        ACIB_POLL,
        ACIB_ANSWER_LINE_LIMIT_BYTES.saturating_add(1),
    )
    .map_err(|refused| {
        (
            IosInputFailure::of(input_cause_of(refused.problem)),
            refused.unconfirmed,
        )
    })?;
    read_probe(ended).map_err(|failure| (failure, None))
}

/// Workflow #437 GROUP-PROBE: the parts of `acib hid-probe`'s line, in the order `acib` asks them
/// (`apps/acib/README.md`, "Touching the screen").
const PROBE_PARTS: [&str; 3] = ["media_support", "stream_status", "hid_surfaces"];
/// `acib`'s word for a part that was answered.
const PART_ANSWERED: &str = "answered";
/// `acib`'s other words for how a part ended (`apps/acib/src/answer.rs`, `PartOutcome`).
const PART_OUTCOMES: [&str; 6] = [
    "service_not_listed",
    "service_unreachable",
    "handshake_failed",
    "failed",
    "no_answer",
    "not_asked",
];
/// `acib`'s words for the kind of a part's error (`apps/acib/src/answer.rs`, `ErrorKind`).
const PART_ERROR_KINDS: [&str; 5] = [
    "device_refused",
    "answer_unreadable",
    "connection_failed",
    "xpc_failed",
    "other",
];

/// `value`'s text when it is one of `words`.
fn acib_word(words: &[&'static str], value: &serde_json::Value) -> Option<&'static str> {
    let text = value.as_str()?;
    words.iter().copied().find(|word| *word == text)
}

/// Workflow #437 GROUP-PROBE (the coordinator's rulings of 12-05): the first of `line`'s three
/// parts, in `acib`'s order, whose `outcome` is not `answered`, with `acib`'s words for how it
/// ended ([`crate::AcibProbePart`]). `None` when every part the line holds was answered, or when
/// that part's words are not words `acib` answers: the Runtime carries no word it does not know.
/// It only reads; whether the probe passed is decided as before.
fn first_unanswered_part(line: &serde_json::Value) -> Option<crate::AcibProbePart> {
    let (part, words) = PROBE_PARTS.iter().find_map(|part| {
        let words = line.get(*part)?;
        let outcome = words.get("outcome")?.as_str()?;
        (outcome != PART_ANSWERED).then_some((*part, words))
    })?;
    let outcome = acib_word(&PART_OUTCOMES, words.get("outcome")?)?;
    let error_kind = match words.get("error_kind") {
        Some(kind) => Some(acib_word(&PART_ERROR_KINDS, kind)?),
        None => None,
    };
    Some(crate::AcibProbePart {
        part,
        outcome,
        error_kind,
    })
}

/// Whether `acib hid-probe`'s answer says the touch can be used. Workflow #437 GROUP-PROBE: a
/// failure of a line with no `problem` carries the first part that was not answered
/// ([`first_unanswered_part`]), read from the same line apart from the members the verdict reads;
/// its cause is the one it was without it.
fn read_probe(ended: ChildEnded) -> Result<(), IosInputFailure> {
    let of = IosInputFailure::of;
    let ChildEnded { output, success } = ended;
    let text = one_line(&output, ACIB_ANSWER_LINE_LIMIT_BYTES).map_err(of)?;
    let line = serde_json::from_slice::<AcibProbeLine>(text)
        .map_err(|_| of(IosInputProblem::AcibAnswerUnreadable))?;
    if let Some(word) = line.problem.as_deref() {
        return Err(
            touch_problem_of(word).unwrap_or_else(|| of(IosInputProblem::AcibAnswerUnreadable))
        );
    }
    let touchscreen = line.hid_surfaces.and_then(|surfaces| surfaces.touchscreen);
    let verdict = match (success, touchscreen) {
        (true, Some(true)) => Ok(()),
        (_, Some(false)) => Err(of(IosInputProblem::IosTouchscreenNotListed)),
        (false, _) => Err(of(IosInputProblem::IosTouchServiceFailed)),
        (true, None) => Err(of(IosInputProblem::AcibAnswerUnreadable)),
    };
    verdict.map_err(|failure| IosInputFailure {
        acib_probe_part: serde_json::from_slice::<serde_json::Value>(text)
            .ok()
            .as_ref()
            .and_then(first_unanswered_part),
        ..failure
    })
}

/// Workflow #479 IOS-RUN: one touching `acib` child (a gesture or a release), started through
/// `launcher` and read to its end. **It is never ended before `wait` has passed**: not for its
/// streams, not when whether it ended cannot be read, not when its readers could not be started.
/// Past the wait it is ended and its end confirmed, as the capture's runner ends a child
/// (`acib_no_answer_in_time`, or `acib_not_ended`; fix round 2: `acib_state_unreadable` when the
/// last look before the wait passed could not read whether it ended). What the Runtime saw of a
/// child that gave no answer is a [`ChildRefused`].
fn run_touch_child(
    launcher: &dyn AcibLauncher,
    command: &AcibCommand,
    wait: Duration,
    poll: Duration,
    output_limit: usize,
) -> Result<ChildEnded, ChildRefused> {
    let mut process = launcher
        .launch(command)
        .map_err(|_| ChildRefused::of(ChildProblem::NotStarted))?;
    let (mut readers, unread) = match (process.output(), process.errors()) {
        (Some(output), Some(errors)) => match Readers::start(output, errors, output_limit) {
            Ok(readers) => (Some(readers), None),
            Err(_) => (None, Some(ChildProblem::ReadersNotStarted)),
        },
        _ => (None, Some(ChildProblem::AnswerUnreadable)),
    };
    let success = loop {
        if let Some(readers) = readers.as_mut() {
            readers.poll();
        }
        // Fix round 2: whether the last look could read the child's state, which names the cause
        // when the wait passes.
        let state_read = match process.ended() {
            Ok(Some(success)) => break success,
            Ok(None) => true,
            Err(_) => false,
        };
        if process.elapsed() >= wait {
            // Past `acib`'s own deadline, which is below the wait: its gesture has ended by its own
            // schedule, so ending it now ends no gesture in progress.
            let problem = if state_read {
                ChildProblem::NoAnswerInTime
            } else {
                ChildProblem::StateUnreadable
            };
            return Err(end_with(
                &mut *process,
                readers.as_mut(),
                ChildRefused::of(problem),
            ));
        }
        if process.pause(poll).is_err() {
            thread::sleep(poll);
        }
    };
    if let Some(problem) = unread {
        return Err(ChildRefused::of(problem));
    }
    let Some(mut readers) = readers else {
        return Err(ChildRefused::of(ChildProblem::AnswerUnreadable));
    };
    if !readers.settle(super::ACIB_END_WAIT) {
        let mut refused = ChildRefused::of(ChildProblem::AnswerIncomplete);
        refused.unconfirmed = Some(Box::new(super::readers_unconfirmed()));
        return Err(refused);
    }
    if let Some(problem) = readers.stream_problem() {
        return Err(ChildRefused::of(problem));
    }
    match readers.output.take() {
        Some(StreamRead::Ended(output)) => Ok(ChildEnded { output, success }),
        _ => Err(ChildRefused::of(ChildProblem::AnswerUnreadable)),
    }
}

/// The members of a gesture's line the Runtime reads; every other member is left unread.
#[derive(Deserialize)]
struct AcibGestureLine {
    problem: Option<String>,
    gesture: Option<AcibGesture>,
}

/// What a gesture's line says of its press.
#[derive(Deserialize)]
struct AcibGesture {
    pressed: Option<bool>,
    released: Option<bool>,
}

/// How one touching child ended: its failure (`None` when it is done), whether its press is not
/// known to have ended, and what of the child could not be confirmed. Workflow #479 IOS-INPUT:
/// whether it is known to have pressed nothing at all (`pressed_nothing`).
struct TouchEnd {
    failure: Option<IosInputFailure>,
    unsettled: bool,
    unconfirmed: Option<DeviceError>,
    pressed_nothing: bool,
}

impl TouchEnd {
    const fn done() -> Self {
        Self {
            failure: None,
            unsettled: false,
            unconfirmed: None,
            pressed_nothing: false,
        }
    }

    const fn failed(problem: IosInputProblem, unsettled: bool) -> Self {
        Self {
            failure: Some(IosInputFailure::of(problem)),
            unsettled,
            unconfirmed: None,
            pressed_nothing: false,
        }
    }

    /// A child that gave no answer: its press is not known to have ended, unless it never started
    /// (Workflow #479 IOS-INPUT: then it is known to have pressed nothing).
    fn refused(refused: ChildRefused) -> Self {
        let never_started = refused.problem == ChildProblem::NotStarted;
        Self {
            failure: Some(IosInputFailure::of(input_cause_of(refused.problem))),
            unsettled: !never_started,
            unconfirmed: refused.unconfirmed.map(|cleanup| *cleanup),
            pressed_nothing: never_started,
        }
    }

    /// Workflow #479 IOS-INPUT (the coordinator's rulings of 12-05, 1 and 2): whether the input asks
    /// again after this end: it failed, it is known to have pressed nothing, its press is settled
    /// and nothing of its child is left unconfirmed. Every end whose press is not known never is.
    fn asks_again(&self) -> bool {
        self.failure.is_some()
            && self.pressed_nothing
            && !self.unsettled
            && self.unconfirmed.is_none()
    }
}

/// Workflow #479 IOS-INPUT (the coordinator's rulings of 12-05, 1): whether `acib`'s answer of a
/// gesture with the cause `problem` says that nothing was pressed: a word of the device or the
/// tunnel (`acib` refused the command before it started anything), of the display or the HID
/// service, of the stream's start, of the list of surfaces, of the clearing (which lifts and
/// presses nothing) or of the time left before the press (`apps/acib/README.md`, "Touching the
/// screen", "Lines and problems" and "Deadlines": a `deadline_passed` of a touch comes only from the
/// steps before the stream). A touch tried (`ios_gesture_cut`), a lift not sent, a stop after a
/// whole gesture and every cause of the Runtime's own (what it saw of the child, or a refusal
/// before any child) do not.
const fn answered_before_the_press(problem: IosInputProblem) -> bool {
    match problem {
        IosInputProblem::IosDeviceNotListed
        | IosInputProblem::IosDeviceServiceUnreachable
        | IosInputProblem::IosNotPaired
        | IosInputProblem::IosTunnelFailed
        | IosInputProblem::IosTouchServiceFailed
        | IosInputProblem::IosTouchscreenNotListed
        | IosInputProblem::IosStreamStartFailed
        | IosInputProblem::IosHidSurfacesFailed
        | IosInputProblem::IosClearingFailed
        | IosInputProblem::IosNoTimeLeft
        | IosInputProblem::AcibDeadlinePassed
        | IosInputProblem::AcibCallRefused => true,
        IosInputProblem::IosGestureCut
        | IosInputProblem::IosReleaseFailed
        | IosInputProblem::IosStreamStopFailed
        | IosInputProblem::IosPressUnsettled
        | IosInputProblem::IosFrontUnread
        | IosInputProblem::IosGestureTooLong
        | IosInputProblem::IosPointOutsideFrame
        | IosInputProblem::AcibNoAnswerInTime
        | IosInputProblem::AcibAnswerIncomplete
        | IosInputProblem::AcibAnswerUnreadable
        | IosInputProblem::AcibErrorsUnreadable
        | IosInputProblem::AcibAnswerTooLong
        | IosInputProblem::AcibStateUnreadable
        | IosInputProblem::AcibNotEnded
        | IosInputProblem::AcibMissing
        | IosInputProblem::AcibNotStarted
        | IosInputProblem::AcibReadersNotStarted => false,
    }
}

/// A gesture's answer: done when it ended with status 0, its press made and lifted. Its press is
/// settled only when the answer says it pressed nothing or lifted its press, or names a refusal of
/// a known word before any gesture (no `gesture` member: nothing was pressed). Workflow #479
/// IOS-INPUT: it pressed nothing at all when its word is of a step before the press
/// ([`answered_before_the_press`]) and its line names no `gesture` or one whose `pressed` is false.
fn read_gesture(ended: ChildEnded, line_limit: usize) -> TouchEnd {
    let ChildEnded { output, success } = ended;
    let line = match one_line(&output, line_limit) {
        Ok(line) => line,
        Err(problem) => return TouchEnd::failed(problem, true),
    };
    let Ok(answer) = serde_json::from_slice::<AcibGestureLine>(line) else {
        return TouchEnd::failed(IosInputProblem::AcibAnswerUnreadable, true);
    };
    let pressed = answer.gesture.as_ref().and_then(|gesture| gesture.pressed);
    let released = answer.gesture.as_ref().and_then(|gesture| gesture.released);
    let lifted = pressed == Some(false) || released == Some(true);
    if let Some(word) = answer.problem.as_deref() {
        return match touch_problem_of(word) {
            Some(failure) => TouchEnd {
                failure: Some(failure),
                unsettled: !(lifted || answer.gesture.is_none()),
                unconfirmed: None,
                pressed_nothing: answered_before_the_press(failure.problem)
                    && (answer.gesture.is_none() || pressed == Some(false)),
            },
            None => TouchEnd::failed(IosInputProblem::AcibAnswerUnreadable, !lifted),
        };
    }
    if !success {
        return TouchEnd::failed(IosInputProblem::AcibAnswerIncomplete, !lifted);
    }
    if pressed == Some(true) && released == Some(true) {
        TouchEnd::done()
    } else {
        TouchEnd::failed(IosInputProblem::AcibAnswerUnreadable, !lifted)
    }
}

/// The members of `acib release`'s line the Runtime reads.
#[derive(Deserialize)]
struct AcibReleaseLine {
    problem: Option<String>,
    cleared: Option<bool>,
}

/// `acib release`'s answer: done when it ended with status 0 and the clearing was sent. A release
/// presses nothing, so its end never leaves a press unsettled.
fn read_release(ended: ChildEnded, line_limit: usize) -> TouchEnd {
    let ChildEnded { output, success } = ended;
    let line = match one_line(&output, line_limit) {
        Ok(line) => line,
        Err(problem) => return TouchEnd::failed(problem, false),
    };
    let Ok(answer) = serde_json::from_slice::<AcibReleaseLine>(line) else {
        return TouchEnd::failed(IosInputProblem::AcibAnswerUnreadable, false);
    };
    if let Some(word) = answer.problem.as_deref() {
        return TouchEnd {
            failure: Some(
                touch_problem_of(word)
                    .unwrap_or(IosInputFailure::of(IosInputProblem::AcibAnswerUnreadable)),
            ),
            unsettled: false,
            unconfirmed: None,
            pressed_nothing: false,
        };
    }
    match (success, answer.cleared) {
        (true, Some(true)) => TouchEnd::done(),
        (false, _) => TouchEnd::failed(IosInputProblem::AcibAnswerIncomplete, false),
        (true, _) => TouchEnd::failed(IosInputProblem::AcibAnswerUnreadable, false),
    }
}

/// Workflow #479 IOS-RUN: an iOS handset's input, one `acib` child per input.
pub struct AcibInputBackend {
    source: AcibCaptureSource,
    device_key: String,
    touch: Arc<AcibTouchState>,
    bounds: TouchBounds,
}

impl AcibInputBackend {
    /// One gesture on the frame the host read the orientation for. Workflow #479 IOS-INPUT (the
    /// coordinator's rulings of 12-05, 1 and 2): an ask that is known to have pressed nothing
    /// ([`TouchEnd::asks_again`]) is asked again by a new child of the same command, on the same
    /// reading of the frame, after the waits of [`ACIB_TOUCH_ASK_WAITS`] on the launcher's time,
    /// three asks at most, unless the input has by then used more than
    /// [`ACIB_TOUCH_ASK_AGAIN_WITHIN`]; each ask again is one warning (`input_ios_retried`). The
    /// last ask's end is the input's, handled as before: an ask whose press is not known to have
    /// ended is the last one. Fix round 1 (the coordinator's rulings of 12-05, 6, 7 and 9): after
    /// that judgement and the wait, and before the warning and the ask again, the interface's
    /// orientation is read once more ([`Self::still_turned_so`]); an answer other than the reading's
    /// orientation, or any mishap of that read, makes the ask that failed the last one, with nothing
    /// more given; a read whose child's end could not be confirmed leaves its resources unconfirmed
    /// beside that ask's failure. Since 0.12.205 a gesture under a person's window (`window`, the
    /// window's check of its one picture and its control) buys one ask, over USB alone and with
    /// less time before its press ([`ACIB_WINDOW_SETUP_MS`]): nothing takes a permission back once
    /// its child started, so the check is asked right before that, for the time until the latest the
    /// gesture is lifted ([`acib_window_lift_ms`]); refused there, no child is started. One that is
    /// known to have pressed nothing is the window's refusal of it ([`unpressed`]), which costs the
    /// person the picture and not the control.
    fn gesture(
        &mut self,
        gesture: &Gesture,
        window: Option<&InputExecutionContext>,
    ) -> DeviceResult<()> {
        let verb = gesture.verb();
        let (command, reading) = self
            .gesture_command(gesture, window.is_some())
            .map_err(|error| unpressed(window, error))?;
        let planned_ms = gesture.planned_ms();
        let wait = Duration::from_millis(
            gesture_deadline_ms(window.is_some(), planned_ms) + ACIB_TOUCH_WAIT_MARGIN_MS,
        );
        if let Some(window) = window {
            window
                .check
                .before_press(Some(Duration::from_millis(acib_window_lift_ms(planned_ms))))?;
        }
        let launcher = &*self.source.launcher;
        let started = launcher.now();
        let mut waits = ACIB_TOUCH_ASK_WAITS.iter();
        let mut asks = 1_u32;
        let (end, child_running) = loop {
            let (end, child_running) = self.ask_gesture(&command, wait);
            let again = window.is_none()
                && end.asks_again()
                && launcher.now().saturating_sub(started) <= ACIB_TOUCH_ASK_AGAIN_WITHIN;
            match (waits.next(), end.failure) {
                (Some(wait), Some(failure)) if again => {
                    launcher.pause(*wait);
                    match self.still_turned_so(reading) {
                        Ok(true) => {
                            asks += 1;
                            self.source.warn(&retried(asks, failure));
                        }
                        Ok(false) => break (end, child_running),
                        Err(unconfirmed) => {
                            let end = TouchEnd {
                                unconfirmed: Some(unconfirmed),
                                ..end
                            };
                            break (end, child_running);
                        }
                    }
                }
                _ => break (end, child_running),
            }
        };
        // Fix round 2 (the coordinator's ruling): a gesture whose press is not known to have ended
        // may have left the screen's media stream on the phone too (seen when a child was killed in
        // a gesture), so one bounded `acib release` follows to stop it. Neither its success nor its
        // failure changes the input's result or lifts the unsettled press; its failure is kept
        // beside the input's own (`with_ios_input_release_failure`). None is sent while the
        // gesture's child may still run (its end not confirmed): two children would touch at once.
        let follows = end.unsettled && !child_running;
        let pressed_nothing = end.pressed_nothing && end.unconfirmed.is_none();
        let result = self.finish(verb, end);
        if pressed_nothing {
            return result.map_err(|error| unpressed(window, error));
        }
        if !follows {
            return result;
        }
        let follow_up = self.release_end();
        result.map_err(|error| with_follow_up(error, follow_up))
    }

    /// The command of `gesture` on the frame the host read the orientation for, and that reading,
    /// taken with it; for a person's window over USB alone, within its own time. Refused before any
    /// child: a press not known to have ended, no reading, a gesture too long or a point outside the
    /// frame, and no `acib`.
    fn gesture_command(
        &self,
        gesture: &Gesture,
        window: bool,
    ) -> DeviceResult<(AcibCommand, OrientationReading)> {
        let verb = gesture.verb();
        if self.touch.press_unsettled() {
            return Err(refused(verb, IosInputProblem::IosPressUnsettled));
        }
        let Some(reading) = self.touch.take_reading() else {
            return Err(refused(verb, IosInputProblem::IosFrontUnread));
        };
        let planned_ms = gesture.planned_ms();
        if planned_ms > ACIB_GESTURE_LIMIT_MS {
            return Err(refused(verb, IosInputProblem::IosGestureTooLong));
        }
        if !gesture.points().into_iter().all(|at| reading.holds(at)) {
            return Err(refused(verb, IosInputProblem::IosPointOutsideFrame));
        }
        let Some(program) = self.source.program().filter(|program| program.is_file()) else {
            return Err(refused(verb, IosInputProblem::AcibMissing));
        };
        let mut command = command_base(&self.source, program, verb, &self.device_key);
        if window {
            command.arguments.push(USB_ONLY.to_owned());
        }
        command.arguments.extend([
            "--frame".to_owned(),
            format!("{}x{}", reading.width, reading.height),
            "--orientation".to_owned(),
            reading.orientation.as_str().to_owned(),
        ]);
        command.arguments.extend(gesture.flags());
        command.arguments.extend([
            "--timeout-ms".to_owned(),
            gesture_deadline_ms(window, planned_ms).to_string(),
        ]);
        Ok((command, reading))
    }

    /// One child of the gesture `command`, waited for `wait`, run to its end: how it ended, and
    /// whether the child may still run (its end not confirmed).
    fn ask_gesture(&self, command: &AcibCommand, wait: Duration) -> (TouchEnd, bool) {
        match run_touch_child(
            &*self.source.launcher,
            command,
            wait,
            self.bounds.poll,
            self.bounds.line_limit.saturating_add(1),
        ) {
            Ok(ended) => (read_gesture(ended, self.bounds.line_limit), false),
            Err(refused) => {
                let running = refused.problem == ChildProblem::NotEnded;
                (TouchEnd::refused(refused), running)
            }
        }
    }

    /// Workflow #479 IOS-INPUT fix round 1 (the coordinator's rulings of 12-05, 6): before an ask
    /// again, one read as the host makes one for an input ([`ask_acib_orientation`], since 0.12.196
    /// the orientation alone), of the shape of the frame of the input's reading `reading`; it leaves
    /// no reading for another input. `Ok(true)` only when it answers the reading's orientation;
    /// `Ok(false)` for every other answer (the other shape, the other side, not read) and every
    /// error of the read itself; the read's error when its child's end could not be confirmed,
    /// which carries its unconfirmed resources (the fence of the host's own read).
    fn still_turned_so(&self, reading: OrientationReading) -> Result<bool, DeviceError> {
        let landscape = reading.width > reading.height;
        // Only an input outside a window is asked again, so this one is not for USB alone.
        match ask_acib_orientation(
            &self.source,
            &self.device_key,
            landscape,
            &self.touch,
            false,
        ) {
            Ok(answer) => Ok(answer == IosFrameOrientation::Fits(reading.orientation)),
            Err(error)
                if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) =>
            {
                Err(error)
            }
            Err(_) => Ok(false),
        }
    }

    /// One `acib release`: every contact lifted and the stream stopped, nothing pressed.
    fn release(&mut self) -> DeviceResult<()> {
        let end = self.release_end();
        self.finish(RELEASE_VERB, end)
    }

    /// One `acib release` run to its end, as its answer says it ended. A release presses nothing,
    /// so no way it ends leaves a press unsettled.
    fn release_end(&self) -> TouchEnd {
        let Some(program) = self.source.program().filter(|program| program.is_file()) else {
            return TouchEnd::failed(IosInputProblem::AcibMissing, false);
        };
        let mut command = command_base(&self.source, program, RELEASE_VERB, &self.device_key);
        command.arguments.extend([
            "--timeout-ms".to_owned(),
            acib_touch_deadline_ms(0).to_string(),
        ]);
        match run_touch_child(
            &*self.source.launcher,
            &command,
            Duration::from_millis(acib_touch_wait_ms(0)),
            self.bounds.poll,
            self.bounds.line_limit.saturating_add(1),
        ) {
            Ok(ended) => read_release(ended, self.bounds.line_limit),
            // A release presses nothing: a child that gave no answer leaves no press unsettled.
            Err(refused) => TouchEnd {
                unsettled: false,
                ..TouchEnd::refused(refused)
            },
        }
    }

    fn finish(&self, verb: &str, end: TouchEnd) -> DeviceResult<()> {
        if end.unsettled {
            self.touch.mark_unsettled();
        }
        match end.failure {
            None => Ok(()),
            Some(failure) => Err(failed(verb, failure, end.unconfirmed)),
        }
    }

    /// A key or a text: no command of `acib` sends one; refused before anything is sent.
    fn unsupported(what: &str) -> DeviceError {
        DeviceError::transient(format!("acib sends no {what}: refused, nothing sent"))
            .with_input_unsupported()
    }
}

impl InputBackend for AcibInputBackend {
    fn tap(&mut self, _witness: &FencedWrite, x: i32, y: i32) -> DeviceResult<()> {
        self.gesture(&Gesture::Tap { at: (x, y) }, None)
    }

    fn tap_in_frame(
        &mut self,
        _witness: &FencedWrite,
        x: i32,
        y: i32,
        window: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.gesture(&Gesture::Tap { at: (x, y) }, Some(window))
    }

    fn long_tap(
        &mut self,
        _witness: &FencedWrite,
        x: i32,
        y: i32,
        duration_ms: u64,
    ) -> DeviceResult<()> {
        self.gesture(
            &Gesture::LongTap {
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
        window: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.gesture(
            &Gesture::LongTap {
                at: (x, y),
                hold_ms: duration_ms,
            },
            Some(window),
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
            &Gesture::Swipe {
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
        window: &InputExecutionContext,
    ) -> DeviceResult<()> {
        self.gesture(
            &Gesture::Swipe {
                from,
                to,
                duration_ms,
            },
            Some(window),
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
        self.gesture(&Gesture::drag_of(&plan.action()), None)
    }

    fn key(&mut self, _witness: &FencedWrite, _key: &str) -> DeviceResult<()> {
        Err(Self::unsupported("key"))
    }

    fn text(&mut self, _witness: &FencedWrite, _text: &str) -> DeviceResult<()> {
        Err(Self::unsupported("text"))
    }

    fn reset(&mut self, _witness: &FencedWrite) -> DeviceResult<()> {
        self.release()
    }

    fn close_once(
        &mut self,
        _authority: DeviceCloseAuthority,
    ) -> DeviceResult<DeviceResourceCloseOutcome> {
        // It holds nothing between two inputs.
        Ok(DeviceResourceCloseOutcome::confirmed(0))
    }
}
