// SPDX-License-Identifier: AGPL-3.0-only

//! Explicit control of one device window (`runtime-client` 48). The connection and the window
//! stay the same; the server keeps the device lease. A control id identifies the request that
//! started the takeover, not a transferable grant.
//!
//! Since `runtime-client` 57 a takeover is of one of two kinds, for good: one on the pictures its
//! holder refreshes (`TakeOver`), or one on the window's live video (`TakeOverVideo`), whose holder
//! presses on a frame the window showed (`Press`) and says that somebody is there (`Presence`).

use super::{
    ActionId, FrameId, RequestId, RuntimeReceipt, RuntimeReceiptState, RuntimeResult,
    validate_duration,
};
use serde::{Deserialize, Serialize};

/// A single gesture in the pixels of the refreshed image, or of the video's frame a press names,
/// before the Runtime maps them to the device. There is no generic key, text, reset or direct
/// device-coordinate input here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LiveViewGesture {
    Tap {
        x: u32,
        y: u32,
    },
    LongTap {
        x: u32,
        y: u32,
        duration_ms: u64,
    },
    Swipe {
        from_x: u32,
        from_y: u32,
        to_x: u32,
        to_y: u32,
        duration_ms: u64,
    },
    Back {},
}

impl LiveViewGesture {
    /// Only the Runtime knows the image bounds and the backend's capabilities.
    fn is_well_formed(self) -> bool {
        let point = |x: u32, y: u32| i32::try_from(x).is_ok() && i32::try_from(y).is_ok();
        match self {
            Self::Tap { x, y } => point(x, y),
            Self::LongTap { x, y, duration_ms } => {
                point(x, y) && validate_duration(duration_ms).is_ok()
            }
            Self::Swipe {
                from_x,
                from_y,
                to_x,
                to_y,
                duration_ms,
            } => {
                point(from_x, from_y) && point(to_x, to_y) && validate_duration(duration_ms).is_ok()
            }
            Self::Back {} => true,
        }
    }
}

/// One instruction for a window opened with `window_for`. Only `TakeOver` and `TakeOverVideo` start
/// a control; `Poll` observes that same attempt. `Input` consumes one authoritative `Refresh` frame;
/// `Press` names a frame of the window's video, as often as it is current.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LiveViewControlAction {
    TakeOver {},
    TakeOverVideo {},
    Poll {
        control_id: RequestId,
    },
    Refresh {
        control_id: RequestId,
    },
    Input {
        control_id: RequestId,
        frame_id: FrameId,
        frame_seq: u64,
        geometry_seq: u64,
        gesture: LiveViewGesture,
    },
    Press {
        control_id: RequestId,
        frame_seq: u64,
        geometry_seq: u64,
        gesture: LiveViewGesture,
    },
    Presence {
        control_id: RequestId,
    },
    Release {
        control_id: RequestId,
    },
}

impl LiveViewControlAction {
    /// The takeover this action names, absent only for the initial request.
    pub const fn control_id(&self) -> Option<RequestId> {
        match self {
            Self::TakeOver {} | Self::TakeOverVideo {} => None,
            Self::Poll { control_id }
            | Self::Refresh { control_id }
            | Self::Input { control_id, .. }
            | Self::Press { control_id, .. }
            | Self::Presence { control_id }
            | Self::Release { control_id } => Some(*control_id),
        }
    }

    pub(super) fn is_well_formed(&self) -> bool {
        match self {
            Self::Input {
                frame_seq,
                geometry_seq,
                gesture,
                ..
            }
            | Self::Press {
                frame_seq,
                geometry_seq,
                gesture,
                ..
            } => *frame_seq != 0 && *geometry_seq != 0 && gesture.is_well_formed(),
            _ => true,
        }
    }
}

/// What the Runtime has established for the held device and its input backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewControlCapabilities {
    pub tap: bool,
    pub long_tap: bool,
    pub swipe: bool,
    pub back: bool,
}

/// Why the press that was made has no picture of the screen it was made on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveViewPressUnpictured {
    /// The window no longer had a picture of that frame, nor of one near it.
    NotKept,
    /// As many pictures as may wait to be stored were waiting.
    Busy,
    /// The Runtime takes no new material for now.
    Capacity,
}

/// The evidence of the screen a press was made on. It never holds the press back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LiveViewPressPicture {
    /// The input's intent names `frame_id`, whose picture is being stored. `frame_seq` is the frame
    /// it is of: the one the press named, or the nearest the window still had.
    Bound {
        frame_id: FrameId,
        frame_seq: u64,
    },
    None {
        reason: LiveViewPressUnpictured,
    },
}

/// A completed control call. `Waiting` grants no input. Expiry is that of the queue entry,
/// the hold or the single-use frame respectively. An input instead answers `InputCommitted`
/// with the original action id and terminal event; a press answers `Pressed`, whose receipt has
/// that same terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LiveViewControlAnswer {
    Waiting {
        view_id: u64,
        control_id: RequestId,
        expires_at_unix_ms: u64,
    },
    Held {
        view_id: u64,
        control_id: RequestId,
        expires_at_unix_ms: u64,
        capabilities: LiveViewControlCapabilities,
    },
    Refreshed {
        view_id: u64,
        control_id: RequestId,
        frame_id: FrameId,
        frame_seq: u64,
        geometry_seq: u64,
        expires_at_unix_ms: u64,
    },
    Pressed {
        view_id: u64,
        control_id: RequestId,
        action_id: ActionId,
        expires_at_unix_ms: u64,
        picture: LiveViewPressPicture,
    },
    /// `renewed`: whether this call moved the hold's end. It does not while half of the hold is left,
    /// nor once presence alone has kept it for as long as it may.
    Present {
        view_id: u64,
        control_id: RequestId,
        expires_at_unix_ms: u64,
        renewed: bool,
    },
    Released {
        view_id: u64,
        control_id: RequestId,
    },
}

impl LiveViewControlAnswer {
    pub const fn view_id(&self) -> u64 {
        match self {
            Self::Waiting { view_id, .. }
            | Self::Held { view_id, .. }
            | Self::Refreshed { view_id, .. }
            | Self::Pressed { view_id, .. }
            | Self::Present { view_id, .. }
            | Self::Released { view_id, .. } => *view_id,
        }
    }

    pub const fn control_id(&self) -> RequestId {
        match self {
            Self::Waiting { control_id, .. }
            | Self::Held { control_id, .. }
            | Self::Refreshed { control_id, .. }
            | Self::Pressed { control_id, .. }
            | Self::Present { control_id, .. }
            | Self::Released { control_id, .. } => *control_id,
        }
    }

    pub(super) fn is_well_formed(&self) -> bool {
        self.view_id() != 0
            && match *self {
                Self::Waiting {
                    expires_at_unix_ms, ..
                }
                | Self::Present {
                    expires_at_unix_ms, ..
                } => expires_at_unix_ms != 0,
                Self::Held {
                    expires_at_unix_ms,
                    capabilities,
                    ..
                } => {
                    expires_at_unix_ms != 0
                        && (capabilities.tap
                            || capabilities.long_tap
                            || capabilities.swipe
                            || capabilities.back)
                }
                Self::Refreshed {
                    frame_seq,
                    geometry_seq,
                    expires_at_unix_ms,
                    ..
                } => frame_seq != 0 && geometry_seq != 0 && expires_at_unix_ms != 0,
                Self::Pressed {
                    expires_at_unix_ms,
                    picture,
                    ..
                } => {
                    expires_at_unix_ms != 0
                        && !matches!(picture, LiveViewPressPicture::Bound { frame_seq: 0, .. })
                }
                Self::Released { .. } => true,
            }
    }
}

impl RuntimeReceipt {
    /// Check a validated, successful reply against the actual request. An initial takeover's
    /// control id must be this request's id; no other action may change it.
    pub fn matches_live_view_control(&self, view_id: u64, action: &LiveViewControlAction) -> bool {
        use LiveViewControlAction as Action;
        use LiveViewControlAnswer as Answer;

        if self.state() != RuntimeReceiptState::Completed {
            return false;
        }
        match self.result() {
            Some(RuntimeResult::InputCommitted { .. }) => {
                matches!(action, Action::Input { .. }) && self.terminal().is_some()
            }
            Some(RuntimeResult::LiveViewControlled { answer }) => {
                answer.view_id() == view_id
                    && answer.control_id() == action.control_id().unwrap_or(self.request_id())
                    && match (action, answer) {
                        (
                            Action::TakeOver {} | Action::TakeOverVideo {} | Action::Poll { .. },
                            Answer::Waiting { .. } | Answer::Held { .. },
                        )
                        | (Action::Refresh { .. }, Answer::Refreshed { .. })
                        | (Action::Presence { .. }, Answer::Present { .. })
                        | (Action::Release { .. }, Answer::Released { .. }) => true,
                        // A press is an input: its receipt names the input's own end.
                        (Action::Press { .. }, Answer::Pressed { .. }) => self.terminal().is_some(),
                        _ => false,
                    }
            }
            _ => false,
        }
    }
}
