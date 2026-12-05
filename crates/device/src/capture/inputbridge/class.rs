// SPDX-License-Identifier: AGPL-3.0-only

//! The three classes of a gesture's end (the coordinator's rulings of 12-06, 7, after the iOS
//! handset's): known to have pressed nothing, pressed and known to have been lifted, and not known.
//! Only the exit statuses and the words the module's usage guide names are classed
//! ([`InputBridgeExit`], [`InputBridgeTouchWord`]); any other is an answer that cannot be read,
//! which the caller classes by what it had sent. The host's accounting is unchanged: a handset's
//! failed input is still recorded as of unknown effect (the coordinator's rulings of 12-06, 8).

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
