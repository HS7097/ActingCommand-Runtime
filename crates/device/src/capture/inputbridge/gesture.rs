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
//! - **One ask is one session**: its child started, its hello read, the application bound, the
//!   bound screen's width and height compared with the frame's (another size sends nothing:
//!   `FrameStale`), then the plan's `down`, its moves at their times and its `up`, then its close.
//!   A tap holds its press [`INPUTBRIDGE_TAP_HOLD_MS`] after the `down`'s answer; a long tap holds
//!   it as long as it is given; a move goes at its plan's time after the `down`'s answer, or at once
//!   when that time has passed. Every wait is on the child's own clock. A gesture is done when its
//!   `up` is answered done with no contact down; what its close meets after that changes nothing
//!   of it and is kept apart ([`InputBridgeGestureEnd::closing`]).
//! - **Its failure** is classed by how far its requests went ([`InputBridgeStep`]). A failing
//!   answer is one event with the end the module gives the session after it (its exit marker 1,
//!   then the child's end), which the close reads; only what that close itself meets is a closing
//!   problem. No text of the device is kept.
//! - **Asked again** (ruling 25): an ask known to have pressed nothing whose session gave a hello
//!   the Runtime read is asked again by a new session, which binds again, after the waits of the
//!   bounds (200 and 400 ms), three asks at most, and not once the gesture has used more than the
//!   bounds' `ask_again_within` (its children's own times and the waits). Not asked again: an ask
//!   with no hello read (another party may hold the session: each ask would wait out a hello's
//!   wait again), `REJECTED_L3`, a frame of another size, a point outside it, and an ask whose
//!   child's end could not be confirmed (the next session starts only after the last one ended).
//!   Each ask again is one record beside the result ([`InputBridgeAskedAgain`]), as the iOS
//!   handset's warning `input_ios_retried` carries its number and its cause.

use super::InputBridgeSource;
use super::answer::{
    InputBridgeAnswer, InputBridgeFailure, InputBridgeFailureWord, InputBridgePoint,
    InputBridgePoints, InputBridgeRequest, InputBridgeSlot,
};
use super::class::{
    InputBridgeStep, InputBridgeTouchClass, InputBridgeTouchFailure, InputBridgeTouchProblem,
};
use super::run::{
    InputBridgeChildProblem, InputBridgeProblem, InputBridgeRefused, InputBridgeSession,
};
use crate::{DeviceError, PreparedSegmentedSwipePlan, SegmentedSwipeEvent};
use std::thread;
use std::time::Duration;

/// How long a tap holds its press, from the `down`'s answer to the `up` (the coordinator's rulings
/// of 12-06, 9): a constant of this build; `tap_hold_ms` is not read.
pub const INPUTBRIDGE_TAP_HOLD_MS: u64 = 50;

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
}

/// The frame an input rests on: its width and height in pixels, which the bound screen's must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeFrameSize {
    pub width: u32,
    pub height: u32,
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
    /// The session's own exit status is not the one its end calls for: 0 after a session the
    /// Runtime closed, 1 after a failing answer ended it.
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

/// One request of the plan after the press: when it goes, from the `down`'s answer, and whether it
/// is the lift.
struct Planned {
    after: Duration,
    request: InputBridgeRequest,
    lifts: bool,
}

/// A gesture's requests: its `down`, then the rest at their times.
struct Plan {
    press: InputBridgeRequest,
    rest: Vec<Planned>,
}

/// The requests of `gesture` on `frame`: a point outside the frame is `PointOutside`, events that
/// are not one press, moves and holds, and one lift are `PlanUnusable` (the existing plans never
/// are). The lift is at the last point the touch reached.
fn plan_of(
    gesture: &InputBridgeGesture,
    frame: InputBridgeFrameSize,
) -> Result<Plan, InputBridgeTouchProblem> {
    let events = gesture.events();
    for event in &events {
        if let SegmentedSwipeEvent::Down(point) | SegmentedSwipeEvent::Move { point, .. } = event {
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
                    request: InputBridgeRequest::Move {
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
        request: InputBridgeRequest::Up {
            pointer: slot,
            points: InputBridgePoints::one(InputBridgePoint::lifted(slot, last.0, last.1)),
        },
        lifts: true,
    });
    Ok(Plan {
        press: InputBridgeRequest::Down {
            pointer: slot,
            points: InputBridgePoints::one(InputBridgePoint::pressed(slot, x, y)),
        },
        rest: planned,
    })
}

/// How one ask (one session) of a gesture ended.
struct AskEnd {
    /// `None`: done.
    failure: Option<InputBridgeTouchFailure>,
    /// Whether its session gave a hello the Runtime read.
    hello_read: bool,
    closing: Option<InputBridgeClosing>,
    unconfirmed: Option<Box<DeviceError>>,
    /// Its child's own time, from its start to its end.
    spent: Duration,
}

impl AskEnd {
    /// The session gave no hello the Runtime reads, or one that says input is not available; its
    /// child was ended, or ended by itself (the coordinator's rulings of 12-06, 30).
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
            | InputBridgeProblem::EndedWithoutHello { exit: 0 } => {
                InputBridgeTouchProblem::SessionEnded
            }
            InputBridgeProblem::EndedWithoutHello { .. } => InputBridgeTouchProblem::TouchOwnerBusy,
            InputBridgeProblem::Child(
                Child::AnswerUnreadable
                | Child::ErrorsUnreadable
                | Child::AnswerTooLong
                | Child::StateUnreadable,
            )
            | InputBridgeProblem::Unreadable(_) => InputBridgeTouchProblem::HelloUnreadable,
            InputBridgeProblem::InputUnavailable => InputBridgeTouchProblem::InputUnavailable,
        };
        Self {
            failure: Some(InputBridgeTouchFailure::at(
                InputBridgeStep::BeforeDown,
                problem,
                Some(refused.problem),
            )),
            hello_read: refused.problem == InputBridgeProblem::InputUnavailable,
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
            // Neither comes of a request; read as an answer that cannot be read.
            | InputBridgeProblem::InputUnavailable
            | InputBridgeProblem::EndedWithoutHello { .. } => {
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

    /// The ask ended with `failure` (`None`: done) and its session still running: closed, its
    /// close read. `exit` is the session's own exit status its end calls for: 1 after a failing
    /// answer, which the module follows with the session's end, and 0 after a session the
    /// Runtime closes.
    fn closed(
        session: InputBridgeSession,
        failure: Option<InputBridgeTouchFailure>,
        exit: i32,
    ) -> Self {
        match session.close_timed() {
            Ok((end, spent)) => Self {
                failure,
                hello_read: true,
                closing: (end.exit != exit)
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

    /// A failing answer at `step` ended the ask; the module ends its session.
    fn failed(
        session: InputBridgeSession,
        step: InputBridgeStep,
        failure: InputBridgeFailure,
    ) -> Self {
        Self::closed(
            session,
            Some(InputBridgeTouchFailure::answered(step, failure)),
            FAILED_EXIT,
        )
    }

    /// Whether the gesture asks again after this ask (the coordinator's rulings of 12-06, 25): it
    /// is known to have pressed nothing, its session gave a hello the Runtime read, its cause is
    /// one that may be asked again and not `REJECTED_L3`, and its child's end was confirmed.
    fn asks_again(&self) -> bool {
        self.failure.is_some_and(|failure| {
            failure.class == InputBridgeTouchClass::PressedNothing
                && failure.problem.asks_again()
                && failure
                    .answered
                    .is_none_or(|answered| answered.word != InputBridgeFailureWord::RejectedL3)
        }) && self.hello_read
            && self.unconfirmed.is_none()
    }
}

/// The exit status a session ends with after a failing answer.
const FAILED_EXIT: i32 = 1;
/// The exit status of a session the Runtime closed.
const CLOSED_EXIT: i32 = 0;

/// One ask of `plan`: one session on `source`, binding `package`, on `frame`.
fn ask(
    source: &InputBridgeSource,
    package: &str,
    frame: InputBridgeFrameSize,
    plan: &Plan,
) -> AskEnd {
    let (session, _hello) = match source.open_session() {
        Ok(opened) => opened,
        Err(refused) => return AskEnd::not_opened(refused),
    };
    let (session, bound) = match session.bind(package) {
        Ok(answered) => answered,
        Err(refused) => return AskEnd::unanswered(InputBridgeStep::BeforeDown, refused),
    };
    match bound {
        InputBridgeAnswer::Failed(failure) => {
            return AskEnd::failed(session, InputBridgeStep::BeforeDown, failure);
        }
        InputBridgeAnswer::Done(bound)
            if bound.width != frame.width || bound.height != frame.height =>
        {
            let stale = InputBridgeTouchFailure::at(
                InputBridgeStep::BeforeDown,
                InputBridgeTouchProblem::FrameStale,
                None,
            );
            return AskEnd::closed(session, Some(stale), CLOSED_EXIT);
        }
        InputBridgeAnswer::Done(_) => {}
    }
    let (mut session, pressed) = match session.touch(&plan.press) {
        Ok(answered) => answered,
        Err(refused) => return AskEnd::unanswered(InputBridgeStep::Down, refused),
    };
    if let InputBridgeAnswer::Failed(failure) = pressed {
        return AskEnd::failed(session, InputBridgeStep::Down, failure);
    }
    let pressed_at = session.elapsed();
    for planned in &plan.rest {
        session = match session.hold_until(pressed_at.saturating_add(planned.after)) {
            Ok(session) => session,
            Err(refused) => return AskEnd::unanswered(InputBridgeStep::AfterDown, refused),
        };
        let (next, answer) = match session.touch(&planned.request) {
            Ok(answered) => answered,
            Err(refused) => return AskEnd::unanswered(InputBridgeStep::AfterDown, refused),
        };
        session = next;
        match answer {
            InputBridgeAnswer::Failed(failure) => {
                return AskEnd::failed(session, InputBridgeStep::AfterDown, failure);
            }
            InputBridgeAnswer::Done(dispatch)
                if planned.lifts && dispatch.active_pointer_count != 0 =>
            {
                let pressed = InputBridgeTouchFailure::at(
                    InputBridgeStep::AfterDown,
                    InputBridgeTouchProblem::StillPressed,
                    None,
                );
                return AskEnd::closed(session, Some(pressed), CLOSED_EXIT);
            }
            InputBridgeAnswer::Done(_) => {}
        }
    }
    AskEnd::closed(session, None, CLOSED_EXIT)
}

/// Workflow #437 InputBridge S1a: runs `gesture` once on the phone of `source`, binding the
/// application `package`, on the frame of `frame`'s size the input rests on: done, or the class and
/// the cause of its last ask's failure, with its asks again, what its close met and what of its
/// children could not be confirmed. Whether it asks again is `AskEnd::asks_again`'s; its asks
/// again wait the bounds' `ask_waits` between two sessions, when no child runs.
pub fn inputbridge_gesture(
    source: &InputBridgeSource,
    package: &str,
    frame: InputBridgeFrameSize,
    gesture: &InputBridgeGesture,
) -> InputBridgeGestureEnd {
    let plan = match plan_of(gesture, frame) {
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
    let bounds = source.bounds;
    let mut waits = bounds.ask_waits.into_iter();
    let mut asked_again = Vec::new();
    let mut asks = 1_u32;
    let mut spent = Duration::ZERO;
    loop {
        let end = ask(source, package, frame, &plan);
        spent = spent.saturating_add(end.spent);
        let again = end.asks_again() && spent <= bounds.ask_again_within;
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
