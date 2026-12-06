// SPDX-License-Identifier: AGPL-3.0-only

//! The three classes of a gesture's end (the coordinator's rulings of 12-06, 7, after the iOS
//! handset's): known to have pressed nothing, pressed and known to have been lifted, and not known.
//! Only the exit statuses and the words the module's usage guide names are classed
//! ([`InputBridgeExit`], [`InputBridgeTouchWord`]); any other is an answer that cannot be read,
//! which the caller classes by what it had sent. The host's accounting is unchanged: a handset's
//! failed input is still recorded as of unknown effect (the coordinator's rulings of 12-06, 8).
//!
//! Workflow #437 InputBridge S1a (the coordinator's rulings of 12-06, 24): in a session the class
//! follows how far the gesture's requests went ([`InputBridgeStep`]), and the exit status of a
//! session that failed is always 1 (S0's [`InputBridgeExit`] is `inputbridge-ctl`'s and stays):
//!
//! - **Before the `down` request was written** (no hello in time, a hello that cannot be read or
//!   says input is not available, a bind refused or unreadable, a frame of another size, the child
//!   ended, an answer past its wait): pressed nothing.
//! - **The `down` itself**: `REJECTED_L3` pressed nothing; `CANCELLED` pressed and lifted;
//!   `REQUEST_FAILED`, another word, an answer unreadable or past its wait, the session ended: not
//!   known.
//! - **After the `down` was answered done** (its moves, its holds, its `up`): `CANCELLED` pressed
//!   and lifted; anything else not known.
//!
//! Each failure is one closed cause ([`InputBridgeTouchProblem`]) beside the device's words when a
//! failing answer gave them ([`InputBridgeFailure`]) and the runner's own cause when the runner gave
//! it ([`InputBridgeProblem`]); no text of the device is in any of them.

use super::answer::{InputBridgeFailure, InputBridgeFailureWord};
use super::run::InputBridgeProblem;

/// What the end of a gesture is known to have done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeTouchClass {
    /// Known to have pressed nothing: a handshake that is not right, a refused bind, refused
    /// arguments, a stale layout, a touch another party holds. It may be asked again as an iOS
    /// handset's input is, each ask a new session.
    PressedNothing,
    /// Pressed, and known to have been lifted: a gesture cancelled on its way. Not asked again;
    /// the backend's operation failed.
    Lifted,
    /// Not known whether anything was pressed or lifted: a child killed or past its wait, an
    /// answer that cannot be read, a gesture quarantined on its way. Not asked again; handled as
    /// a child whose end cannot be confirmed.
    Unknown,
}

impl InputBridgeTouchClass {
    /// The class of an answer to a request made after the gesture's press: a refusal of that
    /// request cannot say that nothing was pressed, since the press stands until an answer says it
    /// was lifted.
    pub const fn after_press(self) -> Self {
        match self {
            Self::PressedNothing | Self::Unknown => Self::Unknown,
            Self::Lifted => Self::Lifted,
        }
    }
}

/// The exit statuses the module's usage guide names for a touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeExit {
    /// 0: dispatched and checked.
    Done,
    /// 2: arguments refused at the front (`REJECTED_L3`).
    Rejected,
    /// 75: the layout or its generation is stale (`ESTALE_LAYOUT`).
    StaleLayout,
    /// 76: the gesture was cancelled on its way (`ECANCELED`).
    Cancelled,
}

impl InputBridgeExit {
    /// Every exit status the guide names, in declaration order.
    pub const ALL: [Self; 4] = [
        Self::Done,
        Self::Rejected,
        Self::StaleLayout,
        Self::Cancelled,
    ];

    /// Its number.
    pub const fn status(self) -> i32 {
        match self {
            Self::Done => 0,
            Self::Rejected => 2,
            Self::StaleLayout => 75,
            Self::Cancelled => 76,
        }
    }

    /// The exit status numbered `status`, if the guide names it.
    pub fn of(status: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|exit| exit.status() == status)
    }

    /// The class of a gesture that ended with it; `None` for [`Self::Done`], which failed nothing.
    pub const fn class(self) -> Option<InputBridgeTouchClass> {
        match self {
            Self::Done => None,
            Self::Rejected | Self::StaleLayout => Some(InputBridgeTouchClass::PressedNothing),
            Self::Cancelled => Some(InputBridgeTouchClass::Lifted),
        }
    }
}

/// The words the module's usage guide names for a touch that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeTouchWord {
    /// `REJECTED_L3`: arguments refused at the front.
    RejectedL3,
    /// `ERANGE_COORD`: a point outside the screen.
    ErangeCoord,
    /// `EINVAL_SLOT`: a slot outside 0 to 9.
    EinvalSlot,
    /// `ESTALE_LAYOUT`: the screen turned, or is not calibrated.
    EstaleLayout,
    /// `CANCELLED`: the gesture was cancelled on its way.
    Cancelled,
    /// `FOCUS_CHANGED`: cancelled, the application lost its focus.
    FocusChanged,
    /// `LAYOUT_CHANGED`: cancelled, the screen turned.
    LayoutChanged,
    /// `ECANCELED`: cancelled (the exit status 76).
    Ecanceled,
    /// `QUARANTINED_L4`: the kernel's injector is quarantined.
    QuarantinedL4,
    /// `EUCLEAN`: the quarantine's error.
    Euclean,
}

impl InputBridgeTouchWord {
    /// Every word the guide names, in declaration order.
    pub const ALL: [Self; 10] = [
        Self::RejectedL3,
        Self::ErangeCoord,
        Self::EinvalSlot,
        Self::EstaleLayout,
        Self::Cancelled,
        Self::FocusChanged,
        Self::LayoutChanged,
        Self::Ecanceled,
        Self::QuarantinedL4,
        Self::Euclean,
    ];

    /// The module's own spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RejectedL3 => "REJECTED_L3",
            Self::ErangeCoord => "ERANGE_COORD",
            Self::EinvalSlot => "EINVAL_SLOT",
            Self::EstaleLayout => "ESTALE_LAYOUT",
            Self::Cancelled => "CANCELLED",
            Self::FocusChanged => "FOCUS_CHANGED",
            Self::LayoutChanged => "LAYOUT_CHANGED",
            Self::Ecanceled => "ECANCELED",
            Self::QuarantinedL4 => "QUARANTINED_L4",
            Self::Euclean => "EUCLEAN",
        }
    }

    /// The word spelled `word`, if the guide names it; any other spelling is no word.
    pub fn of(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|known| known.as_str() == word)
    }

    /// The class of a gesture refused or cancelled with it. A quarantine is not known to have left
    /// nothing pressed, so it is not known.
    pub const fn class(self) -> InputBridgeTouchClass {
        match self {
            Self::RejectedL3 | Self::ErangeCoord | Self::EinvalSlot | Self::EstaleLayout => {
                InputBridgeTouchClass::PressedNothing
            }
            Self::Cancelled | Self::FocusChanged | Self::LayoutChanged | Self::Ecanceled => {
                InputBridgeTouchClass::Lifted
            }
            Self::QuarantinedL4 | Self::Euclean => InputBridgeTouchClass::Unknown,
        }
    }
}

/// Workflow #437 InputBridge S1a: how far a gesture's requests went in its session (the
/// coordinator's rulings of 12-06, 24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeStep {
    /// Before the `down` request was written: the child's start, the hello, the bind and the
    /// frame's size.
    BeforeDown,
    /// The `down` request, written and not answered done.
    Down,
    /// After the `down` was answered done: the moves, the holds and the `up`.
    AfterDown,
}

impl InputBridgeStep {
    /// The class of a gesture that failed at this step: `answered` is the word of a failing answer
    /// the Runtime read there, `None` when it read none (another word, an answer unreadable or past
    /// its wait, the session or the child ended).
    pub const fn class(self, answered: Option<InputBridgeFailureWord>) -> InputBridgeTouchClass {
        use InputBridgeFailureWord::{Cancelled, RejectedL3, RequestFailed};
        match (self, answered) {
            (Self::BeforeDown, _) | (Self::Down, Some(RejectedL3)) => {
                InputBridgeTouchClass::PressedNothing
            }
            (Self::Down | Self::AfterDown, Some(Cancelled)) => InputBridgeTouchClass::Lifted,
            (Self::Down, Some(RequestFailed) | None)
            | (Self::AfterDown, Some(RequestFailed | RejectedL3) | None) => {
                InputBridgeTouchClass::Unknown
            }
        }
    }
}

/// S1a: why a gesture failed, one closed cause each (the coordinator's rulings of 12-06, 24, 25, 27
/// and 30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeTouchProblem {
    /// adb could not be started as the session needs it (its readers, its input), nothing sent.
    NotStarted,
    /// No hello came within its wait; the child was ended. Another party may hold the session.
    NoHelloInTime,
    /// The child ended by itself with an exit status other than 0 before any hello: another party
    /// holds the phone's one session.
    TouchOwnerBusy,
    /// The session's first line is not a hello the Runtime reads (another protocol among them).
    HelloUnreadable,
    /// The hello says that input is not available.
    InputUnavailable,
    /// The bind was refused by a failing answer, its words beside.
    BindRefused,
    /// The bound screen's width and height are not the frame's the input rests on: nothing sent.
    FrameStale,
    /// A point of the gesture lies outside the frame: no session started.
    PointOutside,
    /// The gesture's plan is not one press, its moves and holds, and one lift: no session started.
    PlanUnusable,
    /// `REJECTED_L3`: a touch's arguments were refused.
    TouchRejected,
    /// `REQUEST_FAILED`: a touch failed.
    RequestFailed,
    /// `CANCELLED`: the gesture was cancelled, its word beside when it is a known one.
    GestureCancelled,
    /// The `up` was answered done with a contact still down.
    StillPressed,
    /// An answer the Runtime cannot read: not of the samples' shape, another word, another `id`,
    /// its output or the child's state unreadable.
    AnswerUnreadable,
    /// An answer did not come within its wait; the child was ended.
    NoAnswerInTime,
    /// The session ended, or its input took no request, before the answer came.
    SessionEnded,
    /// The child was ended and its end could not be confirmed: its resources are unconfirmed.
    NotEnded,
}

impl InputBridgeTouchProblem {
    /// Every cause, in declaration order.
    pub const ALL: [Self; 17] = [
        Self::NotStarted,
        Self::NoHelloInTime,
        Self::TouchOwnerBusy,
        Self::HelloUnreadable,
        Self::InputUnavailable,
        Self::BindRefused,
        Self::FrameStale,
        Self::PointOutside,
        Self::PlanUnusable,
        Self::TouchRejected,
        Self::RequestFailed,
        Self::GestureCancelled,
        Self::StillPressed,
        Self::AnswerUnreadable,
        Self::NoAnswerInTime,
        Self::SessionEnded,
        Self::NotEnded,
    ];

    /// Whether an ask that pressed nothing with this cause, after a hello the Runtime read, may be
    /// asked again (the coordinator's rulings of 12-06, 25): not a frame of another size, not a
    /// point outside it or a plan that is none (each the same again), not `REJECTED_L3`, not a
    /// child whose end is not confirmed, and none of the causes that come without a hello.
    pub const fn asks_again(self) -> bool {
        match self {
            Self::InputUnavailable
            | Self::BindRefused
            | Self::AnswerUnreadable
            | Self::NoAnswerInTime
            | Self::SessionEnded => true,
            Self::NotStarted
            | Self::NoHelloInTime
            | Self::TouchOwnerBusy
            | Self::HelloUnreadable
            | Self::FrameStale
            | Self::PointOutside
            | Self::PlanUnusable
            | Self::TouchRejected
            | Self::RequestFailed
            | Self::GestureCancelled
            | Self::StillPressed
            | Self::NotEnded => false,
        }
    }
}

/// S1a: one gesture's failure: its class, its cause, the words of the failing answer that gave
/// it, and the runner's own cause when the runner gave it. No text of the device is in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputBridgeTouchFailure {
    pub class: InputBridgeTouchClass,
    pub problem: InputBridgeTouchProblem,
    pub answered: Option<InputBridgeFailure>,
    pub runner: Option<InputBridgeProblem>,
}

impl InputBridgeTouchFailure {
    /// A failure at `step` with no failing answer read: `problem`, and the runner's cause.
    pub const fn at(
        step: InputBridgeStep,
        problem: InputBridgeTouchProblem,
        runner: Option<InputBridgeProblem>,
    ) -> Self {
        Self {
            class: step.class(None),
            problem,
            answered: None,
            runner,
        }
    }

    /// The failing answer `failure` read at `step`: before the `down` it can only be the bind's
    /// (`BindRefused`); from the `down` on, its word names the cause.
    pub const fn answered(step: InputBridgeStep, failure: InputBridgeFailure) -> Self {
        let problem = match (step, failure.word) {
            (InputBridgeStep::BeforeDown, _) => InputBridgeTouchProblem::BindRefused,
            (_, InputBridgeFailureWord::RejectedL3) => InputBridgeTouchProblem::TouchRejected,
            (_, InputBridgeFailureWord::RequestFailed) => InputBridgeTouchProblem::RequestFailed,
            (_, InputBridgeFailureWord::Cancelled) => InputBridgeTouchProblem::GestureCancelled,
        };
        Self {
            class: step.class(Some(failure.word)),
            problem,
            answered: Some(failure),
            runner: None,
        }
    }
}
