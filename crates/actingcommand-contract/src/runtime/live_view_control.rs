// SPDX-License-Identifier: AGPL-3.0-only

//! Explicit control of one device window (`runtime-client` 48). The connection and the window
//! stay the same; the server keeps the device lease. A control id identifies the request that
//! started the takeover, not a transferable grant.

use super::{
    FrameId, RequestId, RuntimeReceipt, RuntimeReceiptState, RuntimeResult, validate_duration,
};
use serde::{Deserialize, Serialize};

/// A single gesture in the refreshed image's pixels, before the Runtime maps them to the
/// device. There is no generic key, text, reset or direct device-coordinate input here.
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

/// One instruction for a window opened with `window_for`. Only `TakeOver` starts a control;
/// `Poll` observes that same attempt. `Input` consumes one authoritative `Refresh` frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LiveViewControlAction {
    TakeOver {},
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
    Release {
        control_id: RequestId,
    },
}

impl LiveViewControlAction {
    /// The takeover this action names, absent only for the initial request.
    pub const fn control_id(&self) -> Option<RequestId> {
        match self {
            Self::TakeOver {} => None,
            Self::Poll { control_id }
            | Self::Refresh { control_id }
            | Self::Input { control_id, .. }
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

/// A completed control call. `Waiting` grants no input. Expiry is that of the queue entry,
/// the hold or the single-use frame respectively. An input instead answers `InputCommitted`
/// with the original action id and terminal event.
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
            | Self::Released { view_id, .. } => *view_id,
        }
    }

    pub const fn control_id(&self) -> RequestId {
        match self {
            Self::Waiting { control_id, .. }
            | Self::Held { control_id, .. }
            | Self::Refreshed { control_id, .. }
            | Self::Released { control_id, .. } => *control_id,
        }
    }

    pub(super) fn is_well_formed(&self) -> bool {
        self.view_id() != 0
            && match *self {
                Self::Waiting {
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
                    && matches!(
                        (action, answer),
                        (
                            Action::TakeOver {} | Action::Poll { .. },
                            Answer::Waiting { .. } | Answer::Held { .. }
                        ) | (Action::Refresh { .. }, Answer::Refreshed { .. })
                            | (Action::Release { .. }, Answer::Released { .. })
                    )
            }
            _ => false,
        }
    }
}
