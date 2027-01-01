// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #437 InputBridge S1a (the coordinator's rulings of 12-06, 3 to 7, 9, 24 to 28, 30 and
//! 32): one gesture of an Android handset through its InputBridge session, after the iOS handset's
//! input (`capture/acib/input.rs`). Wired into no backend yet: the touch slice (S1b) calls it.
//!
//! - **The gesture** ([`InputBridgeGesture`]): a tap, a long tap, a swipe, or one of the three
//!   drags of a prepared plan. Its points are checked first against the frame the input rests on,
//!   `0 <= x < width` and `0 <= y < height`; a point outside it starts no session
//!   (`PointOutside`). A swipe is the existing plan of a plain swipe ([`crate::input`]'s
//!   `linear_swipe_events`) and a drag its prepared plan's events: no other path and no jitter.
//!   Only contact 0 is used, pressing with 1 and lifting with 0.
//! - **One ask is one session**: its child started, its hello read, its screen read (Workflow #515
//!   FREE-TOUCH: the session's `capabilities`; a bind before), the screen's width and height
//!   compared with the frame's (another size sends nothing: `FrameStale`), then the plan's `down`,
//!   its moves at their times and its `up`, then its close.
//!   A tap holds its press [`INPUTBRIDGE_TAP_HOLD_MS`] after the `down`'s answer; a long tap holds
//!   it as long as it is given; a move goes at its plan's time after the `down`'s answer, or at once
//!   when that time has passed. Every wait is on the child's own clock. A gesture is done when its
//!   `up` is answered done with no contact down; what its close meets after that changes nothing
//!   of it and is kept apart ([`InputBridgeGestureEnd::closing`]).
//! - **Its failure** is classed by how far its requests went ([`InputBridgeStep`]). A failing
//!   answer ends the gesture: no frame after it is sent. Only what the session's close itself
//!   meets is a closing problem. No text of the device is kept.
//! - **Asked again** (ruling 25; narrowed by Workflow #515 ACIPB-T1A's fix, below): an ask known
//!   to have pressed nothing whose session gave a hello the Runtime read is asked again by a new
//!   session, which reads its screen again, after the waits of the
//!   bounds (200 and 400 ms), three asks at most, and not once the gesture has used more than the
//!   bounds' `ask_again_within` (its children's own times and the waits). Not asked again: an ask
//!   with no hello read (another party may hold the session: each ask would wait out a hello's
//!   wait again), `REJECTED_L3`, a frame of another size, a point outside it, and an ask whose
//!   child's end could not be confirmed (the next session starts only after the last one ended).
//!   Each ask again is one record beside the result ([`InputBridgeAskedAgain`]), as the iOS
//!   handset's warning `input_ios_retried` carries its number and its cause.
//!
//! Workflow #515 ACIPB-T1A (the module's protocol version 2, the ACIPB backend): one ask is the
//! four steps of a session, each a function of its own that a later slice calls apart (a session
//! kept for a lease): [`inputbridge_open`] (the child, its hello and the handshake's `ping`),
//! [`inputbridge_screen`] (Workflow #515 FREE-TOUCH: the session's `capabilities` and the screen's
//! check, in a bind's place), [`inputbridge_stroke`] (one gesture's frames) and
//! [`inputbridge_close`]; [`inputbridge_gesture`] only chains them. A step that fails with
//! nothing pressed hands back the session while its child runs
//! ([`InputBridgeStepFailed::Running`]), for its caller to close it, or, while its connection stays
//! alive, to use it again (since the fix, never after the press: below).
//!
//! - **The screen's check** (Workflow #515 FREE-TOUCH): the module binds no application any more,
//!   so nothing of a package, a user or a window focus is checked here (the Runtime's foreground
//!   gate reads the focus before the input); the screen's width, height and rotation, as the
//!   session's `capabilities` answer them, must be the frame's. Another sends no `down`.
//! - **The frames** carry the gesture's `gesture_id`, one for every frame of the gesture (Workflow
//!   #515 FREE-TOUCH: no binding's generation). A frame that failed ends the gesture: its
//!   remaining frames are not sent (the module's client would refuse them anyway).
//! - **Never asked again**, beside ruling 25's: a gesture whose outcome is not known (`UNKNOWN`,
//!   a word that is none of the module's, an answer past its wait or a session that ended after
//!   the `down` was written), a hello whose input is not available (the phone sleeps: the layer
//!   above holds it, and the Runtime wakes no phone), a hello without version 2, a handshake
//!   refused or busy, and any refusal whose connection was closing.
//! - **The close** reads the exit the session's answers call for: 0 when every request was done,
//!   2 after a refusal that kept the connection alive; another is kept apart
//!   ([`InputBridgeClosing::ExitUnexpected`]).
//!
//! Workflow #515 ACIPB-T1A's fix (the coordinator's work order of 12-16 on its review): without a
//! new frame nothing is pressed again. Once an ask failed, the frame it rests on may no longer be
//! the screen: the layer above takes a new frame and judges again; this layer asks again on its
//! own only for the session's transport before its screen was read.
//!
//! - **Asked again** only when no answer of the module was read and the session ended before the
//!   screen's answer came (a bind's before Workflow #515 FREE-TOUCH, the `capabilities`' since),
//!   or that answer did not come within its wait, or could not be read
//!   ([`InputBridgeTouchProblem::asks_again`]); the counts and the waits as before. The
//!   `capabilities` refused, a `down` refused for a layout or device changed (its one `down` is
//!   sent once) and every other answer of the module are never asked again: they end as they are.
//! - **A session that ended at the handshake** (after its hello, before the handshake's answer)
//!   is read by its exit marker: 2, as the module ends while another writer holds the seat, is
//!   `TouchOwnerBusy`; any other exit, or none read, `HandshakeRefused`, as is a ping's answer
//!   past its wait or unreadable. Neither is asked again, so a seat another party holds is not
//!   taken again and again.
//! - **After the press**: a frame that failed once something may have been pressed (from the
//!   `down` on, the gesture lifted or not known) has the step close the session itself, its input
//!   closed so that the phone cancels a contact left down, and hand back the ask's end with the
//!   failure, its class unchanged ([`InputBridgeStepFailed::Over`]), never the session. After an
//!   answer whose connection is closing nothing more is written to a session
//!   ([`InputBridgeSession::closing`]).
//!
//! Workflow #515 ACIPB-WIRE (the touch backend `acipb` calls it; the two checks the fix left for
//! this slice):
//!
//! - **The rotation**: the frame an input rests on carries the screen's rotation its producer read
//!   (an ACIPB frame's header), and the session's screen's must be it (`FrameStale` else, nothing
//!   sent), so a screen turned by half a turn, its size the same, is no longer pressed as the frame
//!   was. A frame whose producer read no rotation is compared by its size alone.
//! - **The idle time**: the session keeps the hello's `idle_timeout_ms`, and a plan whose longest
//!   gap between two of its frames is not under it less [`INPUTBRIDGE_IDLE_MARGIN_MS`] presses
//!   nothing (`PlanUnusable`, its session closed): no `ping` keeps a session alive in a gesture.
//! - **The time it asks again within** is its caller's: the input's own time limit
//!   ([`inputbridge_gesture_within`]); [`inputbridge_gesture`] keeps the bounds' own.
//!
//! Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept session): the touch
//! `acipb` keeps its session between two gestures, so an ask may be one on that session (its
//! screen read once, then the gesture) instead of one session's four steps. The screen's step is
//! split in its two halves ([`inputbridge_read_screen`], [`inputbridge_check_screen`]), so that a
//! session opened again reads its screen once, for its open's record and for the gesture alike;
//! the asks again are [`inputbridge_asks`]'s, whatever an ask is. Nothing else changes: a failure
//! once something may have been pressed still closes its session in the step, its outcome as it
//! is, never asked again.

use super::answer::{
    InputBridgeAnswer, InputBridgeCapabilities, InputBridgePoint, InputBridgePoints,
    InputBridgeSlot, InputBridgeTouch,
};
use super::class::{
    InputBridgeSessionExit, InputBridgeStep, InputBridgeTouchClass, InputBridgeTouchFailure,
    InputBridgeTouchProblem,
};
use super::run::{
    InputBridgeChildProblem, InputBridgeProblem, InputBridgeRefused, InputBridgeSession,
};
use super::{InputBridgeBounds, InputBridgeSource};
use crate::{DeviceError, PreparedSegmentedSwipePlan, SegmentedSwipeEvent};
use std::thread;
use std::time::Duration;

/// How long a tap holds its press, from the `down`'s answer to the `up` (the coordinator's rulings
/// of 12-06, 9): a constant of this build; `tap_hold_ms` is not read.
pub const INPUTBRIDGE_TAP_HOLD_MS: u64 = 50;
/// Workflow #515 ACIPB-WIRE: how far under the hello's `idle_timeout_ms` the longest gap between
/// two frames of a plan must stay, so that the module's idle watchdog never ends a session in a
/// gesture: one second, a constant of this build.
pub const INPUTBRIDGE_IDLE_MARGIN_MS: u64 = 1_000;

/// One gesture, in the frame's pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputBridgeGesture {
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
    /// The vertical brake, the pause and the brake, or the path drag: its prepared plan.
    Drag(PreparedSegmentedSwipePlan),
}

impl InputBridgeGesture {
    /// The gesture as one press, its moves and holds, and one lift.
    fn events(&self) -> Vec<SegmentedSwipeEvent> {
        match self {
            Self::Tap { at } => vec![
                SegmentedSwipeEvent::Down(*at),
                SegmentedSwipeEvent::Hold(INPUTBRIDGE_TAP_HOLD_MS),
                SegmentedSwipeEvent::Up,
            ],
            Self::LongTap { at, hold_ms } => vec![
                SegmentedSwipeEvent::Down(*at),
                SegmentedSwipeEvent::Hold(*hold_ms),
                SegmentedSwipeEvent::Up,
            ],
            Self::Swipe {
                from,
                to,
                duration_ms,
            } => crate::input::linear_swipe_events(*from, *to, *duration_ms),
            Self::Drag(plan) => plan.events().to_vec(),
        }
    }

    /// Workflow #515 ACIPB-WIRE: how long the gesture's plan takes from its press to its lift,
    /// and how many frames it sends: what its caller's own time limit is made of.
    pub fn planned(&self) -> (Duration, usize) {
        let events = self.events();
        let length = events
            .iter()
            .fold(Duration::ZERO, |length, event| match event {
                SegmentedSwipeEvent::Hold(hold_ms) => {
                    length.saturating_add(Duration::from_millis(*hold_ms))
                }
                SegmentedSwipeEvent::Move {
                    delay_before_ms, ..
                } => length.saturating_add(Duration::from_millis(*delay_before_ms)),
                SegmentedSwipeEvent::Down(_) | SegmentedSwipeEvent::Up => length,
            });
        let frames = events
            .iter()
            .filter(|event| !matches!(event, SegmentedSwipeEvent::Hold(_)))
            .count();
        (length, frames)
    }
}

/// The frame an input rests on: its width and height in pixels, which the session's screen's must
/// be (Workflow #515 FREE-TOUCH: as its `capabilities` answer them). Workflow #515 ACIPB-WIRE: and
/// the screen's rotation, 0 to 3, when the frame's producer read one (an ACIPB frame's header),
/// which the session's screen's must be too; `None` compares no rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeFrameSize {
    pub width: u32,
    pub height: u32,
    pub rotation: Option<u8>,
}

impl InputBridgeFrameSize {
    /// The pixel `(x, y)` when it lies in the frame.
    fn holds(self, (x, y): (i32, i32)) -> Result<(u32, u32), InputBridgeTouchProblem> {
        let x = u32::try_from(x).ok().filter(|x| *x < self.width);
        let y = u32::try_from(y).ok().filter(|y| *y < self.height);
        x.zip(y).ok_or(InputBridgeTouchProblem::PointOutside)
    }
}

/// One ask again (the coordinator's rulings of 12-06, 25): the number of the ask it starts, 2 or
/// 3, and the failure of the ask before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeAskedAgain {
    pub attempts: u32,
    pub failure: InputBridgeTouchFailure,
}

/// What the last session's close met beyond the end its gesture calls for. It changes nothing of
/// the gesture's result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeClosing {
    /// The close gave nothing the Runtime reads: the runner's cause (the child past the close
    /// wait and ended, its end not confirmed, output beside the exit marker).
    Refused(InputBridgeProblem),
    /// The session's own exit status is not the one its answers call for
    /// ([`InputBridgeSession::expected_exit`]): Workflow #515 ACIPB-T1A: 0 when every request was
    /// done, 2 after a refusal that kept the connection alive or `BUSY`, 3 after a fatal word, 4
    /// after an outcome its transport lost. Any status but those four is never the one called for.
    ExitUnexpected { exit: i32 },
}

/// How one gesture ended: done (its `up` answered done with no contact down), or the failure of its
/// last ask; the asks again before it; what its last session's close met; and the end of a child
/// or of a stream that could not be confirmed. No text of the device and no standard error of a
/// child is in it.
#[derive(Debug)]
pub struct InputBridgeGestureEnd {
    pub result: Result<(), InputBridgeTouchFailure>,
    pub asked_again: Vec<InputBridgeAskedAgain>,
    pub closing: Option<InputBridgeClosing>,
    pub unconfirmed: Option<Box<DeviceError>>,
}

/// One frame of the plan after the press: when it goes, from the `down`'s answer, and whether it
/// is the lift.
#[derive(Debug, Clone)]
struct Planned {
    after: Duration,
    touch: InputBridgeTouch,
    lifts: bool,
}

/// Workflow #515 ACIPB-T1A: a gesture's frames, made once for all its asks: its `down`, then the
/// rest at their times. The gesture's `gesture_id` is the session's, given as each frame is sent.
#[derive(Debug, Clone)]
pub struct InputBridgePlan {
    press: InputBridgeTouch,
    rest: Vec<Planned>,
}

impl InputBridgePlan {
    /// The frames of `gesture` on `frame`: a point outside the frame is `PointOutside`, events that
    /// are not one press, moves and holds, and one lift are `PlanUnusable` (the existing plans
    /// never are). The lift is at the last point the touch reached.
    pub fn of(
        gesture: &InputBridgeGesture,
        frame: InputBridgeFrameSize,
    ) -> Result<Self, InputBridgeTouchProblem> {
        let events = gesture.events();
        for event in &events {
            if let SegmentedSwipeEvent::Down(point) | SegmentedSwipeEvent::Move { point, .. } =
                event
            {
                frame.holds(*point)?;
            }
        }
        let Some((SegmentedSwipeEvent::Down(press), rest)) = events.split_first() else {
            return Err(InputBridgeTouchProblem::PlanUnusable);
        };
        let Some((SegmentedSwipeEvent::Up, middle)) = rest.split_last() else {
            return Err(InputBridgeTouchProblem::PlanUnusable);
        };
        let (x, y) = frame.holds(*press)?;
        let slot = InputBridgeSlot::FIRST;
        let mut last = (x, y);
        let mut after = Duration::ZERO;
        let mut planned = Vec::with_capacity(middle.len() + 1);
        for event in middle {
            match event {
                SegmentedSwipeEvent::Move {
                    point,
                    delay_before_ms,
                } => {
                    after = after.saturating_add(Duration::from_millis(*delay_before_ms));
                    last = frame.holds(*point)?;
                    planned.push(Planned {
                        after,
                        touch: InputBridgeTouch::Move {
                            points: InputBridgePoints::one(InputBridgePoint::pressed(
                                slot, last.0, last.1,
                            )),
                        },
                        lifts: false,
                    });
                }
                SegmentedSwipeEvent::Hold(hold_ms) => {
                    after = after.saturating_add(Duration::from_millis(*hold_ms));
                }
                SegmentedSwipeEvent::Down(_) | SegmentedSwipeEvent::Up => {
                    return Err(InputBridgeTouchProblem::PlanUnusable);
                }
            }
        }
        planned.push(Planned {
            after,
            touch: InputBridgeTouch::Up {
                pointer: slot,
                points: InputBridgePoints::one(InputBridgePoint::lifted(slot, last.0, last.1)),
            },
            lifts: true,
        });
        Ok(Self {
            press: InputBridgeTouch::Down {
                pointer: slot,
                points: InputBridgePoints::one(InputBridgePoint::pressed(slot, x, y)),
            },
            rest: planned,
        })
    }

    /// The actual plan's time from the press to its mandatory final lift.
    pub(super) fn duration(&self) -> Duration {
        self.rest.last().expect("a gesture ends in a lift").after
    }

    /// Workflow #515 ACIPB-WIRE: the longest time between two frames of the plan the session sends
    /// one after the other (the press and the first after it among them): the longest the session
    /// stays idle in the gesture.
    pub fn longest_gap(&self) -> Duration {
        let mut before = Duration::ZERO;
        let mut longest = Duration::ZERO;
        for planned in &self.rest {
            longest = longest.max(planned.after.saturating_sub(before));
            before = planned.after;
        }
        longest
    }
}

/// How one ask (one session) of a gesture ended.
#[derive(Debug)]
pub struct AskEnd {
    /// `None`: done.
    pub failure: Option<InputBridgeTouchFailure>,
    /// Whether its session gave a hello the Runtime read.
    pub hello_read: bool,
    pub closing: Option<InputBridgeClosing>,
    pub unconfirmed: Option<Box<DeviceError>>,
    /// Its child's own time, from its start to its end. Workflow #515 ACIPB-KEEP: an ask on a
    /// kept session counts from the ask's start.
    pub spent: Duration,
}

impl AskEnd {
    /// The session gave no hello the Runtime reads, or one that says input is not available or
    /// (Workflow #515 ACIPB-T1A) does not speak version 2; its child was ended, or ended by itself
    /// (the coordinator's rulings of 12-06, 30).
    fn not_opened(refused: InputBridgeRefused) -> Self {
        use InputBridgeChildProblem as Child;
        let problem = match refused.problem {
            InputBridgeProblem::Child(
                Child::NotStarted | Child::ReadersNotStarted | Child::RequestNotWritten,
            ) => InputBridgeTouchProblem::NotStarted,
            InputBridgeProblem::Child(Child::NoAnswerInTime) => {
                InputBridgeTouchProblem::NoHelloInTime
            }
            InputBridgeProblem::Child(Child::NotEnded) => InputBridgeTouchProblem::NotEnded,
            InputBridgeProblem::Child(Child::AnswerIncomplete)
            | InputBridgeProblem::EndedWithoutHello { .. } => InputBridgeTouchProblem::SessionEnded,
            InputBridgeProblem::Child(
                Child::AnswerUnreadable
                | Child::ErrorsUnreadable
                | Child::AnswerTooLong
                | Child::StateUnreadable,
            )
            | InputBridgeProblem::Unreadable(_)
            // Not of a hello: read as a hello that cannot be read.
            | InputBridgeProblem::HandshakeRefused { .. }
            | InputBridgeProblem::HandshakeEnded { .. } => {
                InputBridgeTouchProblem::HelloUnreadable
            }
            InputBridgeProblem::InputUnavailable => InputBridgeTouchProblem::InputUnavailable,
            InputBridgeProblem::VersionUnsupported => InputBridgeTouchProblem::VersionUnsupported,
        };
        Self {
            failure: Some(InputBridgeTouchFailure::at(
                InputBridgeStep::BeforeDown,
                problem,
                Some(refused.problem),
            )),
            hello_read: matches!(
                refused.problem,
                InputBridgeProblem::InputUnavailable | InputBridgeProblem::VersionUnsupported
            ),
            closing: None,
            unconfirmed: refused.unconfirmed,
            spent: refused.elapsed,
        }
    }

    /// Workflow #515 ACIPB-T1A: the handshake after a hello the Runtime read did not end done: its
    /// refusal ([`InputBridgeTouchFailure::handshake`]), else as a request before the `down` that
    /// gave no answer the Runtime reads. ACIPB-T1A's fix: a session that ended before the
    /// handshake's answer is read by its exit: 2 (the module's end while another writer holds the
    /// seat) is `TouchOwnerBusy`; any other exit, an end with none read (its output ended, its
    /// input took no ping), and a ping's answer past its wait or unreadable are `HandshakeRefused`:
    /// the handshake not done, the runner's cause beside. Neither is asked again; a child whose
    /// end is not confirmed stays `NotEnded`.
    fn not_shaken(refused: InputBridgeRefused) -> Self {
        use InputBridgeChildProblem as Child;
        let failure = match refused.problem {
            InputBridgeProblem::HandshakeRefused { failure } => {
                InputBridgeTouchFailure::handshake(failure)
            }
            InputBridgeProblem::Child(Child::NotEnded) => {
                return Self::unanswered(InputBridgeStep::BeforeDown, refused);
            }
            InputBridgeProblem::HandshakeEnded { exit }
                if InputBridgeSessionExit::of(exit) == InputBridgeSessionExit::Refused =>
            {
                InputBridgeTouchFailure::at(
                    InputBridgeStep::BeforeDown,
                    InputBridgeTouchProblem::TouchOwnerBusy,
                    Some(refused.problem),
                )
            }
            _ => InputBridgeTouchFailure::at(
                InputBridgeStep::BeforeDown,
                InputBridgeTouchProblem::HandshakeRefused,
                Some(refused.problem),
            ),
        };
        Self {
            failure: Some(failure),
            hello_read: true,
            closing: None,
            unconfirmed: refused.unconfirmed,
            spent: refused.elapsed,
        }
    }

    /// A request at `step` gave no answer the Runtime reads; its child was ended.
    fn unanswered(step: InputBridgeStep, refused: InputBridgeRefused) -> Self {
        use InputBridgeChildProblem as Child;
        let problem = match refused.problem {
            InputBridgeProblem::Child(Child::NoAnswerInTime) => {
                InputBridgeTouchProblem::NoAnswerInTime
            }
            InputBridgeProblem::Child(Child::NotEnded) => InputBridgeTouchProblem::NotEnded,
            InputBridgeProblem::Child(Child::AnswerIncomplete | Child::RequestNotWritten) => {
                InputBridgeTouchProblem::SessionEnded
            }
            InputBridgeProblem::Child(
                Child::NotStarted
                | Child::ReadersNotStarted
                | Child::AnswerUnreadable
                | Child::ErrorsUnreadable
                | Child::AnswerTooLong
                | Child::StateUnreadable,
            )
            | InputBridgeProblem::Unreadable(_)
            // None of these comes of a request after the handshake; read as an answer that cannot
            // be read.
            | InputBridgeProblem::InputUnavailable
            | InputBridgeProblem::EndedWithoutHello { .. }
            | InputBridgeProblem::VersionUnsupported
            | InputBridgeProblem::HandshakeRefused { .. }
            | InputBridgeProblem::HandshakeEnded { .. } => {
                InputBridgeTouchProblem::AnswerUnreadable
            }
        };
        Self {
            failure: Some(InputBridgeTouchFailure::at(
                step,
                problem,
                Some(refused.problem),
            )),
            hello_read: true,
            closing: None,
            unconfirmed: refused.unconfirmed,
            spent: refused.elapsed,
        }
    }

    /// The ask ended with `failure` (`None`: done) and its session's child still running: closed,
    /// its close read. Workflow #515 ACIPB-T1A: the exit the close reads must be the one the
    /// session's answers call for ([`InputBridgeSession::expected_exit`]); another is kept apart.
    fn closed(session: InputBridgeSession, failure: Option<InputBridgeTouchFailure>) -> Self {
        let expected = session.expected_exit();
        match session.close_timed() {
            Ok((end, spent)) => Self {
                failure,
                hello_read: true,
                closing: (InputBridgeSessionExit::of(end.exit) != expected)
                    .then_some(InputBridgeClosing::ExitUnexpected { exit: end.exit }),
                unconfirmed: None,
                spent,
            },
            Err(refused) => Self {
                failure,
                hello_read: true,
                closing: Some(InputBridgeClosing::Refused(refused.problem)),
                unconfirmed: refused.unconfirmed,
                spent: refused.elapsed,
            },
        }
    }

    /// Whether the gesture asks again after this ask (the coordinator's rulings of 12-06, 25): it
    /// is known to have pressed nothing, its session gave a hello the Runtime read, and its child's
    /// end was confirmed. Workflow #515 ACIPB-T1A's fix: and no failing answer of the module was
    /// read, its cause one of the session's transport before its screen was read
    /// ([`InputBridgeTouchProblem::asks_again`]): any answer of the module is the layer above's to
    /// judge on a new frame.
    fn asks_again(&self) -> bool {
        self.failure.is_some_and(|failure| {
            failure.class == InputBridgeTouchClass::PressedNothing
                && failure.answered.is_none()
                && failure.problem.asks_again()
        }) && self.hello_read
            && self.unconfirmed.is_none()
    }
}

/// Workflow #515 ACIPB-T1A: a step of a session that failed.
#[derive(Debug)]
pub enum InputBridgeStepFailed {
    /// The step failed with nothing pressed and the session's child still runs (a failing answer
    /// before the press or a `down` not executed, or a check of the Runtime's own): its caller
    /// closes it ([`inputbridge_close`]), or, while it is not [`InputBridgeSession::closing`], may
    /// use it again. ACIPB-T1A's fix: a frame that failed once something may have been pressed
    /// never hands its session back so.
    Running {
        session: Box<InputBridgeSession>,
        failure: InputBridgeTouchFailure,
    },
    /// The step failed and no session is left: its child was ended, or ended by itself, or
    /// (ACIPB-T1A's fix) a frame failed once something may have been pressed and the step closed
    /// the session itself; the ask's end carries the failure with its class.
    Over(Box<AskEnd>),
}

impl InputBridgeStepFailed {
    fn running(session: InputBridgeSession, failure: InputBridgeTouchFailure) -> Self {
        Self::Running {
            session: Box::new(session),
            failure,
        }
    }

    fn over(end: AskEnd) -> Self {
        Self::Over(Box::new(end))
    }

    /// The failure of the step.
    pub fn failure(&self) -> Option<InputBridgeTouchFailure> {
        match self {
            Self::Running { failure, .. } => Some(*failure),
            Self::Over(end) => end.failure,
        }
    }

    /// The ask's end: a session still running is closed ([`inputbridge_close`]) with the step's
    /// failure.
    pub fn end(self) -> AskEnd {
        match self {
            Self::Running { session, failure } => inputbridge_close(*session, Some(failure)),
            Self::Over(end) => *end,
        }
    }
}

/// Workflow #515 ACIPB-T1A, step 1: opens a session on the phone of `source`: its child, its hello
/// (a hello of version 2 whose input is available) and the handshake's `ping`
/// ([`InputBridgeSession::handshake`]). A failure leaves no session.
pub fn inputbridge_open(
    source: &InputBridgeSource,
) -> Result<InputBridgeSession, InputBridgeStepFailed> {
    let (session, _hello) = source
        .open_session()
        .map_err(|refused| InputBridgeStepFailed::over(AskEnd::not_opened(refused)))?;
    session
        .handshake()
        .map_err(|refused| InputBridgeStepFailed::over(AskEnd::not_shaken(refused)))
}

/// Workflow #515 FREE-TOUCH, step 2 (in the place of ACIPB-T1A's bind): asks `session`'s
/// `capabilities` and checks its screen before any frame: its width and height are `frame`'s, and
/// when `frame` carries its screen's rotation (Workflow #515 ACIPB-WIRE), its rotation is it
/// (`FrameStale` else). A failing answer is `CapabilitiesRefused` (or an outcome not known); each
/// hands the session back running. Nothing of a package, a user or a window focus is checked: the
/// module binds none. Workflow
/// #515 ACIPB-KEEP: [`inputbridge_read_screen`], then [`inputbridge_check_screen`].
pub fn inputbridge_screen(
    session: InputBridgeSession,
    frame: InputBridgeFrameSize,
) -> Result<(InputBridgeSession, InputBridgeCapabilities), InputBridgeStepFailed> {
    let (session, screen) = inputbridge_read_screen(session)?;
    let session = inputbridge_check_screen(session, screen, frame)?;
    Ok((session, screen))
}

/// Workflow #515 ACIPB-KEEP: the first half of [`inputbridge_screen`]: asks `session`'s
/// `capabilities`, the screen they answer, or the failure: a failing answer hands the session back
/// running, an answer that did not come or could not be read ends it.
pub fn inputbridge_read_screen(
    session: InputBridgeSession,
) -> Result<(InputBridgeSession, InputBridgeCapabilities), InputBridgeStepFailed> {
    let before = InputBridgeStep::BeforeDown;
    let (session, answer) = session
        .capabilities()
        .map_err(|refused| InputBridgeStepFailed::over(AskEnd::unanswered(before, refused)))?;
    match answer {
        InputBridgeAnswer::Failed(failure) => Err(InputBridgeStepFailed::running(
            session,
            InputBridgeTouchFailure::answered(before, failure),
        )),
        InputBridgeAnswer::Done(screen) => Ok((session, screen)),
    }
}

/// Workflow #515 ACIPB-KEEP: the second half of [`inputbridge_screen`]: the width and height of
/// `screen`, which `session`'s `capabilities` answered, are `frame`'s and, when `frame` carries
/// one, so is its rotation; else nothing is sent and the session is handed back running
/// (`FrameStale`).
pub fn inputbridge_check_screen(
    session: InputBridgeSession,
    screen: InputBridgeCapabilities,
    frame: InputBridgeFrameSize,
) -> Result<InputBridgeSession, InputBridgeStepFailed> {
    if screen.width != frame.width
        || screen.height != frame.height
        || frame
            .rotation
            .is_some_and(|rotation| rotation != screen.rotation)
    {
        return Err(InputBridgeStepFailed::running(
            session,
            InputBridgeTouchFailure::at(
                InputBridgeStep::BeforeDown,
                InputBridgeTouchProblem::FrameStale,
                None,
            ),
        ));
    }
    Ok(session)
}

/// ACIPB-T1A, step 3: one gesture of `plan` on `session`: the session's next `gesture_id`, then the
/// `down`, the moves at their times and the `up`, each carrying that `gesture_id` (Workflow #515
/// FREE-TOUCH: and no binding's generation). A frame that failed ends the gesture (nothing after
/// it is sent): while nothing was pressed it hands the session back running; ACIPB-T1A's fix:
/// once something may have been pressed it closes the session and hands back the ask's end
/// (`frame_failed`). Done when the `up` is answered done with no contact down. Workflow #515
/// ACIPB-WIRE: first, a plan whose longest gap between two frames is not under the session's idle
/// time less [`INPUTBRIDGE_IDLE_MARGIN_MS`] sends nothing (`PlanUnusable`), the session handed back
/// running.
pub fn inputbridge_stroke(
    mut session: InputBridgeSession,
    plan: &InputBridgePlan,
) -> Result<InputBridgeSession, InputBridgeStepFailed> {
    let idle_limit = session
        .idle_timeout()
        .saturating_sub(Duration::from_millis(INPUTBRIDGE_IDLE_MARGIN_MS));
    if plan.longest_gap() >= idle_limit {
        return Err(InputBridgeStepFailed::running(
            session,
            InputBridgeTouchFailure::at(
                InputBridgeStep::BeforeDown,
                InputBridgeTouchProblem::PlanUnusable,
                None,
            ),
        ));
    }
    let gesture = session.next_gesture();
    let (mut session, pressed) = session.touch(&gesture, &plan.press).map_err(|refused| {
        InputBridgeStepFailed::over(AskEnd::unanswered(InputBridgeStep::Down, refused))
    })?;
    if let InputBridgeAnswer::Failed(failure) = pressed {
        return Err(frame_failed(
            session,
            InputBridgeTouchFailure::answered(InputBridgeStep::Down, failure),
        ));
    }
    let after = InputBridgeStep::AfterDown;
    let unanswered = |refused: InputBridgeRefused| {
        InputBridgeStepFailed::over(AskEnd::unanswered(after, refused))
    };
    let pressed_at = session.elapsed();
    for planned in &plan.rest {
        session = session
            .hold_until(pressed_at.saturating_add(planned.after))
            .map_err(unanswered)?;
        let (next, answer) = session
            .touch(&gesture, &planned.touch)
            .map_err(unanswered)?;
        session = next;
        match answer {
            InputBridgeAnswer::Failed(failure) => {
                return Err(frame_failed(
                    session,
                    InputBridgeTouchFailure::answered(after, failure),
                ));
            }
            InputBridgeAnswer::Done(dispatch)
                if planned.lifts && dispatch.active_pointer_count != 0 =>
            {
                return Err(frame_failed(
                    session,
                    InputBridgeTouchFailure::at(after, InputBridgeTouchProblem::StillPressed, None),
                ));
            }
            InputBridgeAnswer::Done(_) => {}
        }
    }
    Ok(session)
}

/// ACIPB-T1A's fix (the coordinator's work order of 12-16 on its review): a frame of a gesture
/// failed with `failure`. While nothing was pressed (a `down` not executed) the session is handed
/// back running. Once something may have been pressed (the gesture lifted, or not known: from the
/// `down` on) the session is never handed back: it is closed here, its input closed so that the
/// phone cancels a contact left down, and the ask's end handed back with the failure, its class
/// unchanged; no request more is written to it.
fn frame_failed(
    session: InputBridgeSession,
    failure: InputBridgeTouchFailure,
) -> InputBridgeStepFailed {
    if failure.class == InputBridgeTouchClass::PressedNothing {
        InputBridgeStepFailed::running(session, failure)
    } else {
        InputBridgeStepFailed::over(inputbridge_close(session, Some(failure)))
    }
}

/// ACIPB-T1A, step 4: closes `session`, the steps before it ended with `failure` (`None`: done),
/// and reads its end ([`AskEnd`]).
pub fn inputbridge_close(
    session: InputBridgeSession,
    failure: Option<InputBridgeTouchFailure>,
) -> AskEnd {
    AskEnd::closed(session, failure)
}

/// One ask of `plan`: the four steps of one session on `source`, on `frame`.
fn ask(source: &InputBridgeSource, frame: InputBridgeFrameSize, plan: &InputBridgePlan) -> AskEnd {
    let stroked = inputbridge_open(source)
        .and_then(|session| inputbridge_screen(session, frame))
        .and_then(|(session, _screen)| inputbridge_stroke(session, plan));
    match stroked {
        Ok(session) => inputbridge_close(session, None),
        Err(failed) => failed.end(),
    }
}

/// Workflow #437 InputBridge S1a: runs `gesture` once on the phone of `source`, on the frame of
/// `frame`'s size the input rests on: done, or the class and the cause of its last ask's failure,
/// with its asks again, what its close met and what of its children could not be confirmed.
/// Whether it asks again is `AskEnd::asks_again`'s; its asks again wait the bounds' `ask_waits`
/// between two sessions, when no child runs. Workflow #515 FREE-TOUCH: no application is bound.
pub fn inputbridge_gesture(
    source: &InputBridgeSource,
    frame: InputBridgeFrameSize,
    gesture: &InputBridgeGesture,
) -> InputBridgeGestureEnd {
    let within = source.bounds.ask_again_within;
    inputbridge_gesture_within(source, frame, gesture, within)
}

/// Workflow #515 ACIPB-WIRE: [`inputbridge_gesture`], asking no more once the gesture has used
/// more than `within`, its caller's own time limit for the input, in place of the bounds'
/// `ask_again_within`.
pub fn inputbridge_gesture_within(
    source: &InputBridgeSource,
    frame: InputBridgeFrameSize,
    gesture: &InputBridgeGesture,
    within: Duration,
) -> InputBridgeGestureEnd {
    let plan = match InputBridgePlan::of(gesture, frame) {
        Ok(plan) => plan,
        Err(problem) => {
            return InputBridgeGestureEnd {
                result: Err(InputBridgeTouchFailure::at(
                    InputBridgeStep::BeforeDown,
                    problem,
                    None,
                )),
                asked_again: Vec::new(),
                closing: None,
                unconfirmed: None,
            };
        }
    };
    inputbridge_asks(source.bounds, within, || ask(source, frame, &plan))
}

/// Workflow #515 ACIPB-KEEP: the asks of one gesture, each `ask` (one session's, or one on the
/// touch's kept session): done, or the failure of the last, with the asks again before it, what its
/// close met and what of its children could not be confirmed. It asks again as
/// [`inputbridge_gesture_within`] does: only when `AskEnd::asks_again` says so and the asks have
/// used no more than `within`, after the bounds' `ask_waits` (slept when no child runs), three asks
/// at most.
pub fn inputbridge_asks(
    bounds: InputBridgeBounds,
    within: Duration,
    mut ask: impl FnMut() -> AskEnd,
) -> InputBridgeGestureEnd {
    let mut waits = bounds.ask_waits.into_iter();
    let mut asked_again = Vec::new();
    let mut asks = 1_u32;
    let mut spent = Duration::ZERO;
    loop {
        let end = ask();
        spent = spent.saturating_add(end.spent);
        let again = end.asks_again() && spent <= within;
        match (end.failure, waits.next()) {
            (Some(failure), Some(wait)) if again => {
                asks += 1;
                asked_again.push(InputBridgeAskedAgain {
                    attempts: asks,
                    failure,
                });
                if !wait.is_zero() {
                    thread::sleep(wait);
                }
                spent = spent.saturating_add(wait);
            }
            (failure, _) => {
                return InputBridgeGestureEnd {
                    result: match failure {
                        Some(failure) => Err(failure),
                        None => Ok(()),
                    },
                    asked_again,
                    closing: end.closing,
                    unconfirmed: end.unconfirmed,
                };
            }
        }
    }
}
