// SPDX-License-Identifier: AGPL-3.0-only

//! The three classes of a gesture's end (the coordinator's rulings of 12-06, 7, after the iOS
//! handset's): known to have pressed nothing, pressed and known to have been lifted, and not known.
//! Only the exit statuses and the words the module's usage guide names are classed
//! ([`InputBridgeExit`], [`InputBridgeTouchWord`]); any other is an answer that cannot be read,
//! which the caller classes by what it had sent. The host's accounting is unchanged: a handset's
//! failed input is still recorded as of unknown effect (the coordinator's rulings of 12-06, 8).
//!
//! Workflow #437 InputBridge S1a (the coordinator's rulings of 12-06, 24): in a session the class
//! follows how far the gesture's requests went ([`InputBridgeStep`]) (S0's [`InputBridgeExit`] is
//! `inputbridge-ctl`'s and stays). Workflow #515 ACIPB-T1A: what a failing answer did is its
//! `request_disposition`'s, never a prefix of its text, and a `code` that is none of the module's
//! words is an outcome not known:
//!
//! - **Before the `down` request was written** (no hello in time, a hello that cannot be read,
//!   does not speak version 2 or says input is not available, a handshake refused, the session's
//!   `capabilities` refused or unreadable, a screen of another size or rotation than the frame's,
//!   the child ended, an answer past its wait): pressed nothing.
//! - **The `down` itself**: `REJECTED_NOT_EXECUTED` pressed nothing; `CANCELLED_CLEANED` pressed
//!   and lifted; `UNKNOWN`, a word not known, an answer unreadable or past its wait, the session
//!   ended: not known.
//! - **After the `down` was answered done** (its moves, its holds, its `up`): `CANCELLED_CLEANED`
//!   pressed and lifted; anything else not known.
//!
//! A gesture not known is never asked again. Workflow #515 ACIPB-T1A's fix (the coordinator's work
//! order of 12-16 on its review: without a new frame nothing is pressed again): nor is one that
//! pressed nothing, but for the session's transport before its screen was read
//! ([`InputBridgeTouchProblem::asks_again`]). Each failure is one closed cause
//! ([`InputBridgeTouchProblem`]) beside the device's words when a failing answer gave them
//! ([`InputBridgeFailure`]) and the runner's own cause when the runner gave it
//! ([`InputBridgeProblem`]); no text of the device is in any of them. A session's own exit status
//! is one of four ([`InputBridgeSessionExit`]); any other is not known.

use super::answer::{InputBridgeDisposition, InputBridgeFailure, InputBridgeFailureWord};
use super::run::InputBridgeProblem;

/// What the end of a gesture is known to have done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeTouchClass {
    /// Known to have pressed nothing: a handshake that is not right, a refused `capabilities`,
    /// refused arguments, a stale layout, a touch another party holds. Workflow #515 ACIPB-T1A's
    /// fix: that alone does not make it asked again; only a cause of the session's transport
    /// before its screen was read is ([`InputBridgeTouchProblem::asks_again`]), each ask a new
    /// session. After any
    /// other the screen may no longer be the frame's: the layer above takes a new frame and judges
    /// again.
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
    /// Before the `down` request was written: the child's start, the hello, the handshake, the
    /// session's `capabilities` and the frame's size and rotation.
    BeforeDown,
    /// The `down` request, written and not answered done.
    Down,
    /// After the `down` was answered done: the moves, the holds and the `up`.
    AfterDown,
}

impl InputBridgeStep {
    /// The class of a gesture that failed at this step: `answered` is the failing answer the
    /// Runtime read there, `None` when it read none (an answer unreadable or past its wait, the
    /// session or the child ended). Workflow #515 ACIPB-T1A: by the answer's disposition, and only
    /// when its `code` is one of the module's words: at the `down`, `REJECTED_NOT_EXECUTED` pressed
    /// nothing; at or after it, `CANCELLED_CLEANED` pressed and lifted; anything else from the
    /// `down` on is not known.
    pub const fn class(self, answered: Option<InputBridgeFailure>) -> InputBridgeTouchClass {
        match (self, answered) {
            (Self::BeforeDown, _)
            | (
                Self::Down,
                Some(InputBridgeFailure {
                    word: Some(_),
                    disposition: InputBridgeDisposition::RejectedNotExecuted,
                    ..
                }),
            ) => InputBridgeTouchClass::PressedNothing,
            (
                Self::Down | Self::AfterDown,
                Some(InputBridgeFailure {
                    word: Some(_),
                    disposition: InputBridgeDisposition::CancelledCleaned,
                    ..
                }),
            ) => InputBridgeTouchClass::Lifted,
            (Self::Down | Self::AfterDown, _) => InputBridgeTouchClass::Unknown,
        }
    }
}

/// S1a: why a gesture failed, one closed cause each (the coordinator's rulings of 12-06, 24, 25, 27
/// and 30; Workflow #515 ACIPB-T1A for protocol version 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeTouchProblem {
    /// adb could not be started as the session needs it (its readers, its input), nothing sent.
    NotStarted,
    /// No hello came within its wait; the child was ended. Another party may hold the session.
    NoHelloInTime,
    /// ACIPB-T1A: the hello does not list protocol version 2 among the versions it supports: no
    /// handshake was tried, nothing sent.
    VersionUnsupported,
    /// ACIPB-T1A: the handshake answered `BUSY`: another writer holds the phone's one writer seat.
    /// Nothing was pressed; the module ended the session. ACIPB-T1A's fix: so is a session that
    /// ended after its hello, before the handshake's answer, with exit 2 (as the module ends while
    /// another writer holds the seat), the runner's cause beside. Never asked again.
    TouchOwnerBusy,
    /// ACIPB-T1A: the handshake was refused with another word, its words beside. ACIPB-T1A's fix:
    /// or the handshake was not done otherwise: the session ended after its hello, before the
    /// handshake's answer, with another exit than 2 or none read, or the ping's answer did not
    /// come within its wait or could not be read; the runner's cause beside. Never asked again.
    HandshakeRefused,
    /// The session's first line is not a hello the Runtime reads (another protocol among them).
    HelloUnreadable,
    /// The hello says that input is not available (the phone sleeps): not asked again; the Runtime
    /// wakes no phone. Workflow #515 ACIPB-KEEP (the coordinator's rulings of 12-20 on the kept
    /// session, 3): so is a session's `capabilities` or `down` refused, not executed, because the
    /// display takes no touch (`DISPLAY_NOT_INTERACTIVE`), its word beside: nothing was pressed.
    InputUnavailable,
    /// Workflow #515 FREE-TOUCH: the session's `capabilities` were refused by a failing answer, its
    /// words beside: no screen to check the gesture against, nothing sent, never asked again.
    CapabilitiesRefused,
    /// The width and height of the screen the session's `capabilities` answered (Workflow #515
    /// FREE-TOUCH; a bind's before it) are not the frame's the input rests on: nothing sent.
    /// Workflow #515 ACIPB-WIRE: nor its rotation, when the frame carries one.
    FrameStale,
    /// A point of the gesture lies outside the frame: no session started.
    PointOutside,
    /// The gesture's plan is not one press, its moves and holds, and one lift: no session started.
    /// Workflow #515 ACIPB-WIRE: or a gap between two of its frames is not under the session's
    /// idle time less one second: nothing sent, the session closed.
    PlanUnusable,
    /// A frame was refused, not executed, its word beside (`REJECTED_L3`, a point outside the
    /// screen, among them).
    TouchRejected,
    /// Workflow #515 FREE-TOUCH (ACIPB-T1A's binding lost before it): a frame was refused, not
    /// executed, because the screen's layout or its touch device changed
    /// (`LAYOUT_OR_DEVICE_CHANGED`), its word beside. Never asked again (the word itself says the
    /// frame is stale).
    LayoutChanged,
    /// The gesture was cancelled and the phone lifted its contacts (`CANCELLED_CLEANED`), its word
    /// beside.
    GestureCancelled,
    /// ACIPB-T1A: an answer whose outcome is not known: `UNKNOWN` (the module's own client lost
    /// its transport), or a `code` that is none of the module's words.
    OutcomeUnknown,
    /// The `up` was answered done with a contact still down.
    StillPressed,
    /// An answer the Runtime cannot read: not of the samples' shape, another word, another `id`,
    /// its output or the child's state unreadable.
    AnswerUnreadable,
    /// An answer did not come within its wait; the child was ended.
    NoAnswerInTime,
    /// The session ended, or its input took no request, before the answer came (a child that
    /// ended before its hello among them).
    SessionEnded,
    /// The child was ended and its end could not be confirmed: its resources are unconfirmed.
    NotEnded,
}

impl InputBridgeTouchProblem {
    /// Every cause, in declaration order.
    pub const ALL: [Self; 20] = [
        Self::NotStarted,
        Self::NoHelloInTime,
        Self::VersionUnsupported,
        Self::TouchOwnerBusy,
        Self::HandshakeRefused,
        Self::HelloUnreadable,
        Self::InputUnavailable,
        Self::CapabilitiesRefused,
        Self::FrameStale,
        Self::PointOutside,
        Self::PlanUnusable,
        Self::TouchRejected,
        Self::LayoutChanged,
        Self::GestureCancelled,
        Self::OutcomeUnknown,
        Self::StillPressed,
        Self::AnswerUnreadable,
        Self::NoAnswerInTime,
        Self::SessionEnded,
        Self::NotEnded,
    ];

    /// Whether an ask that pressed nothing with this cause, after a hello the Runtime read, may be
    /// asked again (the coordinator's rulings of 12-06, 25). Workflow #515 ACIPB-T1A's fix (the
    /// coordinator's work order of 12-16 on its review: without a new frame nothing is pressed
    /// again): only what the session's transport did before its screen was read (Workflow #515
    /// FREE-TOUCH: the `capabilities` that took a bind's place), when no answer of the module was
    /// read: the session ended before the `capabilities`' answer came (`SessionEnded`), that answer
    /// did not come within its wait (`NoAnswerInTime`) or could not be read (`AnswerUnreadable`).
    /// At the handshake each of these is the handshake's own cause (`TouchOwnerBusy` for an end
    /// with exit 2, `HandshakeRefused` else), never asked again. Never an answer the module gave:
    /// `capabilities` refused, or a layout or device changed at the `down`, says the screen may no
    /// longer be the frame's, and the layer above takes a new frame and judges again. Nor a
    /// handshake refused, busy or ended (another writer's seat is not taken again and again), a
    /// hello whose input is not available (the phone sleeps, and the layer above holds it), a
    /// screen of another size or rotation, a point outside the frame or a plan that is none,
    /// `REJECTED_L3`, an outcome not known, a child whose end is not confirmed, or any of the
    /// causes that come without a hello.
    pub const fn asks_again(self) -> bool {
        match self {
            Self::AnswerUnreadable | Self::NoAnswerInTime | Self::SessionEnded => true,
            Self::NotStarted
            | Self::NoHelloInTime
            | Self::VersionUnsupported
            | Self::TouchOwnerBusy
            | Self::HandshakeRefused
            | Self::HelloUnreadable
            | Self::InputUnavailable
            | Self::CapabilitiesRefused
            | Self::FrameStale
            | Self::PointOutside
            | Self::PlanUnusable
            | Self::TouchRejected
            | Self::LayoutChanged
            | Self::GestureCancelled
            | Self::OutcomeUnknown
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

    /// The failing answer `failure` read at `step`. Workflow #515 ACIPB-T1A: an outcome not known
    /// (`UNKNOWN`, or a word that is none of the module's) is `OutcomeUnknown` at any step; else
    /// before the `down` it can only be the `capabilities`' (Workflow #515 FREE-TOUCH:
    /// `CapabilitiesRefused`); from the `down` on, `CANCELLED_CLEANED` is `GestureCancelled`, and
    /// `REJECTED_NOT_EXECUTED` is `LayoutChanged` when its word says the layout or the device
    /// changed, `TouchRejected` otherwise. Workflow #515 ACIPB-KEEP (the coordinator's rulings of
    /// 12-20 on the kept session, 3): before the press and at it, `REJECTED_NOT_EXECUTED` with
    /// `DISPLAY_NOT_INTERACTIVE` is `InputUnavailable` (the phone sleeps); after the press it stays
    /// as it was, the press standing.
    pub const fn answered(step: InputBridgeStep, failure: InputBridgeFailure) -> Self {
        let problem = match (step, failure.word, failure.disposition) {
            (_, None, _)
            | (_, _, InputBridgeDisposition::Unknown | InputBridgeDisposition::Executed) => {
                InputBridgeTouchProblem::OutcomeUnknown
            }
            (
                InputBridgeStep::BeforeDown | InputBridgeStep::Down,
                Some(InputBridgeFailureWord::DisplayNotInteractive),
                InputBridgeDisposition::RejectedNotExecuted,
            ) => InputBridgeTouchProblem::InputUnavailable,
            (InputBridgeStep::BeforeDown, Some(_), _) => {
                InputBridgeTouchProblem::CapabilitiesRefused
            }
            (_, Some(_), InputBridgeDisposition::CancelledCleaned) => {
                InputBridgeTouchProblem::GestureCancelled
            }
            (_, Some(word), InputBridgeDisposition::RejectedNotExecuted) => {
                if word.changes_layout() {
                    InputBridgeTouchProblem::LayoutChanged
                } else {
                    InputBridgeTouchProblem::TouchRejected
                }
            }
        };
        Self {
            class: step.class(Some(failure)),
            problem,
            answered: Some(failure),
            runner: None,
        }
    }

    /// ACIPB-T1A: the handshake refused with `failure`: `TouchOwnerBusy` when its word is `BUSY`
    /// (Workflow #515 FREE-TOUCH: or `BUSY_USE_RO_SOCKET`), `HandshakeRefused` otherwise; nothing
    /// was pressed.
    pub const fn handshake(failure: InputBridgeFailure) -> Self {
        let problem = match failure.word {
            Some(word) if word.seat_taken() => InputBridgeTouchProblem::TouchOwnerBusy,
            _ => InputBridgeTouchProblem::HandshakeRefused,
        };
        Self {
            class: InputBridgeTouchClass::PressedNothing,
            problem,
            answered: Some(failure),
            runner: None,
        }
    }
}

/// Workflow #515 ACIPB-T1A: a session's own exit status, read from its marker once it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBridgeSessionExit {
    /// 0: every request of the session was answered done.
    Done,
    /// 2: a refusal that kept the connection alive was answered (`REJECTED_NOT_EXECUTED`,
    /// `CANCELLED_CLEANED`), or another writer held the seat at the handshake.
    Refused,
    /// 3: a fatal word ended the session (a protocol, dispatch or cleanup failure).
    Fatal,
    /// 4: the module's own client lost its transport after a request: its outcome not known.
    TransportUnknown,
    /// Any other status: what it says is not known.
    Other,
}

impl InputBridgeSessionExit {
    /// The exit status `status`; any but 0, 2, 3 and 4 is [`Self::Other`].
    pub const fn of(status: i32) -> Self {
        match status {
            0 => Self::Done,
            2 => Self::Refused,
            3 => Self::Fatal,
            4 => Self::TransportUnknown,
            _ => Self::Other,
        }
    }

    /// Its number; `None` for [`Self::Other`].
    pub const fn status(self) -> Option<i32> {
        match self {
            Self::Done => Some(0),
            Self::Refused => Some(2),
            Self::Fatal => Some(3),
            Self::TransportUnknown => Some(4),
            Self::Other => None,
        }
    }

    /// The exit a session ends with after `failure` said its connection is closing: `BUSY` (Workflow
    /// #515 FREE-TOUCH: or `BUSY_USE_RO_SOCKET`) is a refusal, an outcome the module's client does
    /// not know (`UNKNOWN`, `TRANSPORT_UNKNOWN_OUTCOME`) is its transport's, and any other word is
    /// fatal.
    pub const fn closed_by(failure: InputBridgeFailure) -> Self {
        match (failure.word, failure.disposition) {
            (Some(word), _) if word.seat_taken() => Self::Refused,
            (Some(InputBridgeFailureWord::TransportUnknownOutcome), _)
            | (_, InputBridgeDisposition::Unknown) => Self::TransportUnknown,
            _ => Self::Fatal,
        }
    }
}
