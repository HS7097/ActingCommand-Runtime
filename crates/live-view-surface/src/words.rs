// SPDX-License-Identifier: AGPL-3.0-only

//! The closed words of a surface (`contracts/live-view-surface.md`, "Words"): the state, the pause,
//! the end, the reason of the frame-rate cap, the source of a frame and the pixel format, each with
//! its number in layout v1; and the numbers of a frame's rotation and transform and of the
//! performance level, whose words are the contract's. A number no word has is an [`UnknownWord`]
//! naming its vocabulary, never read as some known word.

use crate::error::{Inconsistency, ReadError};
use actingcommand_contract::{
    CaptureFrameCrop, CaptureFrameTransform, CaptureRotation, PerformanceControlLevel,
};

/// The vocabulary a number was read for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Vocabulary {
    State,
    Pause,
    End,
    FpsCapReason,
    FrameSource,
    PixelFormat,
    Rotation,
    Transform,
    Level,
    /// A member that says whether another one holds a value: 0 or 1.
    Presence,
}

/// A number a surface held where its vocabulary has no word: reported, never read as a known word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownWord {
    pub vocabulary: Vocabulary,
    pub value: u32,
}

/// A closed vocabulary: its words, `ALL` of them, and each word's number in layout v1 both ways.
macro_rules! closed_words {
    (
        $(#[$meta:meta])*
        $name:ident in $vocabulary:ident {
            $($(#[$variant_meta:meta])* $variant:ident = $value:literal),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$variant_meta])* $variant,)+
        }

        impl $name {
            /// Every word, in the order of their numbers.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// The word's number in layout v1.
            pub const fn to_wire(self) -> u32 {
                match self {
                    $(Self::$variant => $value,)+
                }
            }

            /// The word of a number in layout v1; a number no word has is an [`UnknownWord`].
            pub const fn from_wire(value: u32) -> Result<Self, UnknownWord> {
                match value {
                    $($value => Ok(Self::$variant),)+
                    _ => Err(UnknownWord {
                        vocabulary: Vocabulary::$vocabulary,
                        value,
                    }),
                }
            }
        }
    };
}

closed_words! {
    /// A view's state, the header's `state`.
    StateWord in State {
        /// Frames come at the cap.
        Live = 1,
        /// Work holds the device and its backend cannot serve a second reader: frames come only
        /// when the work takes one.
        FollowingWork = 2,
        /// No frames come; the pause word says why.
        Paused = 3,
        /// The view is over; the end word says why. Nothing is written after it.
        Ended = 4,
    }
}

closed_words! {
    /// Why a view is paused, the header's `pause`. A device another application on it holds is no
    /// pause: the view is the device's (the coordinator's rulings of 12-20, 8).
    PauseWord in Pause {
        /// The host's performance level allows no frames.
        HostBusy = 1,
        /// The instance is fenced.
        InstanceFenced = 2,
        /// The device is lent to an outside runner.
        DeviceLent = 3,
        /// The instance's session is closed and nothing opens it for the view.
        SessionClosed = 4,
        /// The backend gives no frames between work's, and none are taken for the view.
        BackendNotStreaming = 5,
        /// Taking a frame for the view failed; `until_unix_ms` is the next try.
        CaptureFailed = 6,
    }
}

closed_words! {
    /// Why a view ended, the header's `end`.
    EndWord in End {
        /// The console closed it.
        Closed = 1,
        /// Its lease ran out unrenewed.
        Expired = 2,
        /// The console's connection closed.
        ConnectionClosed = 3,
        /// Its instance was removed.
        InstanceRemoved = 4,
        /// The Runtime is stopping.
        RuntimeStopping = 5,
        /// The stream it followed failed.
        StreamFailed = 6,
        /// A frame grew larger than the surface holds; the console opens a new view.
        GeometryOutgrew = 7,
        /// The writer failed, or went away without ending the view.
        InternalFailure = 8,
    }
}

closed_words! {
    /// Why the frame-rate cap is what it is, the header's `fps_cap_reason`. A lower cap is no
    /// pause.
    FpsCapReason in FpsCapReason {
        /// The rate the console asked for.
        Requested = 1,
        /// What the backend gives.
        Backend = 2,
        /// The host's performance level.
        PerformanceLevel = 3,
        /// The work's own pace of frames.
        WorkCadence = 4,
    }
}

closed_words! {
    /// Where a frame came from, a slot's `source`.
    FrameSource in FrameSource {
        /// A frame work took, given to the view as well.
        Work = 1,
        /// The newest frame of the backend's stream.
        Stream = 2,
        /// A frame taken for the view while no work held the device.
        Idle = 3,
    }
}

closed_words! {
    /// The pixels of a slot's picture, a slot's `pixel_format`.
    PixelFormat in PixelFormat {
        /// Red, green, blue and alpha, a byte each (the coordinator's rulings of 12-20, 10).
        Rgba8 = 1,
    }
}

/// A view's state with what it carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewState {
    Live,
    /// `until_unix_ms`: the work's host deadline when known. It is an upper bound, the latest the
    /// work may hold the device, never an estimate of when it ends (the coordinator's rulings of
    /// 12-20, 12).
    FollowingWork {
        until_unix_ms: Option<u64>,
    },
    /// `until_unix_ms`: for `capture_failed`, when the next try is due.
    Paused {
        pause: PauseWord,
        until_unix_ms: Option<u64>,
    },
    Ended {
        end: EndWord,
    },
}

impl ViewState {
    /// The state's word.
    pub const fn word(self) -> StateWord {
        match self {
            Self::Live => StateWord::Live,
            Self::FollowingWork { .. } => StateWord::FollowingWork,
            Self::Paused { .. } => StateWord::Paused,
            Self::Ended { .. } => StateWord::Ended,
        }
    }
}

/// What the header says of a view besides its frames: the state, the frame-rate cap with its
/// reason, and the performance level the cap follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewStatus {
    pub state: ViewState,
    /// Frames a second.
    pub fps_cap: u32,
    pub fps_cap_reason: FpsCapReason,
    pub level: PerformanceControlLevel,
}

/// The status members as the header holds them, from `state` to `level`. A time of 0 is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StatusWire {
    pub(crate) state: u32,
    pub(crate) pause: u32,
    pub(crate) end: u32,
    pub(crate) fps_cap: u32,
    pub(crate) until_unix_ms: u64,
    pub(crate) fps_cap_reason: u32,
    pub(crate) level: u32,
}

impl ViewStatus {
    /// The status's members in layout v1.
    pub(crate) fn to_wire(self) -> StatusWire {
        let (pause, end, until_unix_ms) = match self.state {
            ViewState::Live => (0, 0, None),
            ViewState::FollowingWork { until_unix_ms } => (0, 0, until_unix_ms),
            ViewState::Paused {
                pause,
                until_unix_ms,
            } => (pause.to_wire(), 0, until_unix_ms),
            ViewState::Ended { end } => (0, end.to_wire(), None),
        };
        StatusWire {
            state: self.state.word().to_wire(),
            pause,
            end,
            fps_cap: self.fps_cap,
            until_unix_ms: until_unix_ms.unwrap_or(0),
            fps_cap_reason: self.fps_cap_reason.to_wire(),
            level: level_to_wire(self.level),
        }
    }

    /// The status of members read from layout v1: an unknown number is its [`UnknownWord`], and a
    /// pause, an end or a time beside a state that carries none is [`Inconsistency::Status`].
    pub(crate) fn from_wire(wire: StatusWire) -> Result<Self, ReadError> {
        let until_unix_ms = (wire.until_unix_ms != 0).then_some(wire.until_unix_ms);
        let state = match StateWord::from_wire(wire.state)? {
            StateWord::Live if wire.pause == 0 && wire.end == 0 && until_unix_ms.is_none() => {
                ViewState::Live
            }
            StateWord::FollowingWork if wire.pause == 0 && wire.end == 0 => {
                ViewState::FollowingWork { until_unix_ms }
            }
            StateWord::Paused if wire.end == 0 => ViewState::Paused {
                pause: PauseWord::from_wire(wire.pause)?,
                until_unix_ms,
            },
            StateWord::Ended if wire.pause == 0 && until_unix_ms.is_none() => ViewState::Ended {
                end: EndWord::from_wire(wire.end)?,
            },
            _ => return Err(ReadError::Inconsistent(Inconsistency::Status)),
        };
        Ok(Self {
            state,
            fps_cap: wire.fps_cap,
            fps_cap_reason: FpsCapReason::from_wire(wire.fps_cap_reason)?,
            level: level_from_wire(wire.level)?,
        })
    }
}

/// A performance level's number in layout v1: its rank.
pub(crate) const fn level_to_wire(level: PerformanceControlLevel) -> u32 {
    level.rank() as u32
}

/// The performance level of a number in layout v1.
pub(crate) const fn level_from_wire(value: u32) -> Result<PerformanceControlLevel, UnknownWord> {
    match value {
        0 => Ok(PerformanceControlLevel::Normal),
        1 => Ok(PerformanceControlLevel::DispatchPaused),
        2 => Ok(PerformanceControlLevel::Throttled),
        3 => Ok(PerformanceControlLevel::YieldRequested),
        4 => Ok(PerformanceControlLevel::QosReduced),
        5 => Ok(PerformanceControlLevel::Suspended),
        6 => Ok(PerformanceControlLevel::ShutdownRequested),
        _ => Err(UnknownWord {
            vocabulary: Vocabulary::Level,
            value,
        }),
    }
}

/// A presence member's number: 1 present, 0 absent.
pub(crate) const fn presence_to_wire(present: bool) -> u32 {
    present as u32
}

/// Whether a presence member says present; a number other than 0 or 1 is unknown.
pub(crate) const fn presence_from_wire(value: u32) -> Result<bool, UnknownWord> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(UnknownWord {
            vocabulary: Vocabulary::Presence,
            value,
        }),
    }
}

/// A rotation's number: 0 unknown, 1 to 4 for 0, 90, 180 and 270 degrees.
pub(crate) fn rotation_to_wire(rotation: Option<CaptureRotation>) -> u32 {
    match rotation {
        None => 0,
        Some(CaptureRotation::R0) => 1,
        Some(CaptureRotation::R90) => 2,
        Some(CaptureRotation::R180) => 3,
        Some(CaptureRotation::R270) => 4,
    }
}

/// The rotation of a number.
pub(crate) fn rotation_from_wire(value: u32) -> Result<Option<CaptureRotation>, UnknownWord> {
    match value {
        0 => Ok(None),
        1 => Ok(Some(CaptureRotation::R0)),
        2 => Ok(Some(CaptureRotation::R90)),
        3 => Ok(Some(CaptureRotation::R180)),
        4 => Ok(Some(CaptureRotation::R270)),
        _ => Err(UnknownWord {
            vocabulary: Vocabulary::Rotation,
            value,
        }),
    }
}

/// A transform's number and its crop (x, y, width, height; zeros unless it is a crop): 0 none
/// recorded, 1 identity, 2 rotate clockwise 90, 3 rotate counterclockwise 90, 4 flip vertical,
/// 5 crop.
pub(crate) fn transform_to_wire(transform: Option<CaptureFrameTransform>) -> (u32, [u32; 4]) {
    match transform {
        None => (0, [0; 4]),
        Some(CaptureFrameTransform::Identity) => (1, [0; 4]),
        Some(CaptureFrameTransform::RotateClockwise90) => (2, [0; 4]),
        Some(CaptureFrameTransform::RotateCounterclockwise90) => (3, [0; 4]),
        Some(CaptureFrameTransform::FlipVertical) => (4, [0; 4]),
        Some(CaptureFrameTransform::Crop(crop)) => (5, [crop.x, crop.y, crop.width, crop.height]),
    }
}

/// The transform of a number and, for a crop, its four members.
pub(crate) fn transform_from_wire(
    value: u32,
    crop: [u32; 4],
) -> Result<Option<CaptureFrameTransform>, UnknownWord> {
    let [x, y, width, height] = crop;
    match value {
        0 => Ok(None),
        1 => Ok(Some(CaptureFrameTransform::Identity)),
        2 => Ok(Some(CaptureFrameTransform::RotateClockwise90)),
        3 => Ok(Some(CaptureFrameTransform::RotateCounterclockwise90)),
        4 => Ok(Some(CaptureFrameTransform::FlipVertical)),
        5 => Ok(Some(CaptureFrameTransform::Crop(CaptureFrameCrop {
            x,
            y,
            width,
            height,
        }))),
        _ => Err(UnknownWord {
            vocabulary: Vocabulary::Transform,
            value,
        }),
    }
}
