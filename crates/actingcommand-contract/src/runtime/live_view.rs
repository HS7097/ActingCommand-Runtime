// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S0 (since 0.12.181; `runtime-client` 34; the owner's direction
//! that the console shows a device's screen live and in memory only; the coordinator's rulings of
//! 12-20; `contracts/live-view.md`): the four requests of a view, `OpenLiveView`, `RenewLiveView`,
//! `CloseLiveView` and `LiveViewStatus`, their answers and the closed words of a view's state.
//!
//! A view is a device's (the coordinator's rulings of 12-20, item 8): `OpenLiveView` may name any
//! application on the device, and the view shows that device whichever application's session takes
//! a frame. A device another application on it holds is no pause. The pixels go through the shared
//! memory surface of the layout [`LIVE_VIEW_LAYOUT`] (`contracts/live-view-surface.md`), which this
//! crate only names; no request and no answer carries a pixel.
//!
//! S0 built the shapes; since S2 (0.12.182) the Runtime serves the four requests, each answered
//! with its own success code. A request's own check is its shape and the bounds the contract
//! writes ([`MIN_LIVE_VIEW_MAX_EDGE`] to [`MAX_LIVE_VIEW_MAX_EDGE`], 1 to [`MAX_LIVE_VIEW_FPS`],
//! [`MIN_LIVE_VIEW_TTL_MS`] to [`MAX_LIVE_VIEW_TTL_MS`]); a refusal names the member it refuses
//! ([`LiveViewRequestInvalid::member`]) under one code, `invalid_live_view_request`. How many views
//! may be open, how large the original tier may be and the frame rate each performance level allows
//! are the configuration's `live_view` section (S2). Ids are numbers; no game is named here.

use super::{InstanceId, RuntimeCaptureBackend, RuntimeContractError, validate_instance_alias};
use crate::codes::RuntimeContractCode;
use crate::outcome::Code;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;

/// The name of the surface's layout (`contracts/live-view-surface.md`, "Layout v1").
pub const LIVE_VIEW_LAYOUT: &str = "actingcommand.live-view.v1";
/// The slots of a surface of [`LIVE_VIEW_LAYOUT`].
pub const LIVE_VIEW_SLOTS: u32 = 3;
/// The shortest longest edge a scaled view may ask for, in pixels.
pub const MIN_LIVE_VIEW_MAX_EDGE: u32 = 320;
/// The longest longest edge a scaled view may ask for, in pixels, and the edge of a request that
/// names none.
pub const MAX_LIVE_VIEW_MAX_EDGE: u32 = 1280;
/// The most frames a second a view may ask for, and the rate of a request that names none; the
/// fewest is 1.
pub const MAX_LIVE_VIEW_FPS: u32 = 60;
/// The shortest lease of a view, in milliseconds.
pub const MIN_LIVE_VIEW_TTL_MS: u64 = 2_000;
/// The longest lease of a view, in milliseconds.
pub const MAX_LIVE_VIEW_TTL_MS: u64 = 30_000;
/// The lease of a request that names none, in milliseconds.
pub const DEFAULT_LIVE_VIEW_TTL_MS: u64 = 6_000;
/// `runtime-client` 54: the shortest lease of a request with [`LiveViewRequest::ios_window`], in
/// milliseconds. A gesture on an iPhone runs as a program of its own that nothing calls back, so it
/// is sent only while the window's lease covers its latest lift, four seconds and the press itself
/// after its start; a much shorter lease would leave no time to see a picture and press on it.
pub const MIN_IOS_WINDOW_TTL_MS: u64 = 20_000;
/// `runtime-client` 54: the longest the Runtime looks at an iPhone before it answers an open with
/// [`LiveViewRequest::ios_window`], in milliseconds. A client waits this long plus its IO timeout.
pub const IOS_WINDOW_OPEN_WAIT_MS: u64 = 12_000;

/// A live view request the contract refuses (`invalid_live_view_request`), and the member it
/// refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveViewRequestInvalid {
    member: &'static str,
}

impl LiveViewRequestInvalid {
    const fn at(member: &'static str) -> Self {
        Self { member }
    }

    /// The member refused, by its name in [`LiveViewRequest`] (`edge.max_edge` for the edge of a
    /// scaled view, `edge.kind` for a window that asks for an original, `ios_window` for one asked
    /// without `window_for`).
    pub const fn member(self) -> &'static str {
        self.member
    }

    pub const fn code(self) -> Code {
        RuntimeContractCode::InvalidLiveViewRequest.code()
    }
}

impl fmt::Display for LiveViewRequestInvalid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} refused at {}", self.code(), self.member)
    }
}

impl Error for LiveViewRequestInvalid {}

impl From<LiveViewRequestInvalid> for RuntimeContractError {
    fn from(invalid: LiveViewRequestInvalid) -> Self {
        Self::new(invalid.code())
    }
}

/// The size of a view's pictures (`LiveViewRequest.edge`, `kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LiveViewEdge {
    /// The device's frame scaled so that its longest edge is at most `max_edge` pixels
    /// ([`MIN_LIVE_VIEW_MAX_EDGE`] to [`MAX_LIVE_VIEW_MAX_EDGE`]), never scaled up.
    Scaled { max_edge: u32 },
    /// The device's frame at its own size, the surface sized by the latest frame; the largest is
    /// the configuration's `live_view.original_max_edge` (S2). A struct variant without members,
    /// so that a member it does not have is refused as every other structure's is.
    Original {},
}

impl Default for LiveViewEdge {
    fn default() -> Self {
        Self::Scaled {
            max_edge: MAX_LIVE_VIEW_MAX_EDGE,
        }
    }
}

/// What `OpenLiveView` asks for: the size of the pictures, the most frames a second and the lease,
/// which a `RenewLiveView` extends by the same length. A member left out takes its default: the
/// edge [`MAX_LIVE_VIEW_MAX_EDGE`] scaled, [`MAX_LIVE_VIEW_FPS`] frames a second and
/// [`DEFAULT_LIVE_VIEW_TTL_MS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewRequest {
    #[serde(default)]
    pub edge: LiveViewEdge,
    #[serde(default = "default_live_view_fps")]
    pub max_fps: u32,
    #[serde(default = "default_live_view_ttl_ms")]
    pub ttl_ms: u64,
    /// `runtime-client` 47: ask for a read-only video window on the device of this instance.
    /// The alias must still name this id. Omit for an ordinary preview, as before revision 47.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_for: Option<InstanceId>,
    /// `runtime-client` 54, with `window_for` only: the caller can show the window of an iPhone,
    /// which has no video yet: it waits until it is controlled, and then shows one refreshed
    /// picture at a time. Without it an iPhone's window stays `live_view_unsupported`. For any other
    /// device it changes nothing. False is omitted, so every earlier request keeps its bytes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ios_window: bool,
}

impl Default for LiveViewRequest {
    fn default() -> Self {
        Self {
            edge: LiveViewEdge::default(),
            max_fps: MAX_LIVE_VIEW_FPS,
            ttl_ms: DEFAULT_LIVE_VIEW_TTL_MS,
            window_for: None,
            ios_window: false,
        }
    }
}

impl LiveViewRequest {
    /// The request's own bounds: a scaled edge of [`MIN_LIVE_VIEW_MAX_EDGE`] to
    /// [`MAX_LIVE_VIEW_MAX_EDGE`], 1 to [`MAX_LIVE_VIEW_FPS`] frames a second and a lease of
    /// [`MIN_LIVE_VIEW_TTL_MS`] to [`MAX_LIVE_VIEW_TTL_MS`] ([`MIN_IOS_WINDOW_TTL_MS`] at least with
    /// `ios_window`, which needs `window_for`); the first member past its bound is refused.
    pub fn validate(&self) -> Result<(), LiveViewRequestInvalid> {
        let edge_holds = match self.edge {
            LiveViewEdge::Scaled { max_edge } => {
                (MIN_LIVE_VIEW_MAX_EDGE..=MAX_LIVE_VIEW_MAX_EDGE).contains(&max_edge)
            }
            LiveViewEdge::Original {} if self.window_for.is_some() => {
                return Err(LiveViewRequestInvalid::at("edge.kind"));
            }
            LiveViewEdge::Original {} => true,
        };
        if !edge_holds {
            return Err(LiveViewRequestInvalid::at("edge.max_edge"));
        }
        if !(1..=MAX_LIVE_VIEW_FPS).contains(&self.max_fps) {
            return Err(LiveViewRequestInvalid::at("max_fps"));
        }
        if self.ios_window && self.window_for.is_none() {
            return Err(LiveViewRequestInvalid::at("ios_window"));
        }
        let shortest = if self.ios_window {
            MIN_IOS_WINDOW_TTL_MS
        } else {
            MIN_LIVE_VIEW_TTL_MS
        };
        if !(shortest..=MAX_LIVE_VIEW_TTL_MS).contains(&self.ttl_ms) {
            return Err(LiveViewRequestInvalid::at("ttl_ms"));
        }
        Ok(())
    }
}

const fn default_live_view_fps() -> u32 {
    MAX_LIVE_VIEW_FPS
}

const fn default_live_view_ttl_ms() -> u64 {
    DEFAULT_LIVE_VIEW_TTL_MS
}

/// Where a view's frames come from (`source`), the words of a slot's `source` in the surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveViewSource {
    /// The frames work takes on the device, given to the view as well.
    Work,
    /// The newest frame of the backend's stream.
    Stream,
    /// Frames taken for the view while no work holds the device.
    Idle,
}

impl LiveViewSource {
    /// Every word, in the contract's order.
    pub const ALL: [Self; 3] = [Self::Work, Self::Stream, Self::Idle];
}

/// A view's state (`state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveViewState {
    /// Frames come at the cap.
    Live,
    /// Work holds the device and its backend gives no second reader: frames come only when the
    /// work takes one; `until_unix_ms` is the work's host deadline when known.
    FollowingWork,
    /// The view's own source gives no frame; `pause` says why. Only ordinary previews may still
    /// show a frame another reader takes of the device, within the cap.
    Paused,
    /// The view is over; `end` says why. Nothing comes after it.
    Ended,
}

impl LiveViewState {
    /// Every word, in the contract's order.
    pub const ALL: [Self; 4] = [Self::Live, Self::FollowingWork, Self::Paused, Self::Ended];
}

/// Why a view is paused (`pause`). A device another application on it holds is no pause: the view
/// is the device's (the coordinator's rulings of 12-20, item 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveViewPause {
    /// The host's performance level allows no frames.
    HostBusy,
    /// The instance is fenced.
    InstanceFenced,
    /// The device is lent to an outside runner.
    DeviceLent,
    /// The instance's session is closed, and nothing opens it for the view.
    SessionClosed,
    /// A window is waiting for video (an iPhone's, which has none, until it is controlled), or a
    /// preview's backend gives no frames between work's.
    BackendNotStreaming,
    /// Getting frames for the view failed; `until_unix_ms` is the next try.
    CaptureFailed,
}

impl LiveViewPause {
    /// Every word, in the contract's order.
    pub const ALL: [Self; 6] = [
        Self::HostBusy,
        Self::InstanceFenced,
        Self::DeviceLent,
        Self::SessionClosed,
        Self::BackendNotStreaming,
        Self::CaptureFailed,
    ];
}

/// Why a view ended (`end`): in `LiveViewStatus`'s answer and, since `ledger` 20, in the record of
/// the end (`LiveViewEndedPayload`). Both are closed, so a word added here raises `runtime-client`
/// and `ledger` in the same change, and `ledger` is one way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveViewEnd {
    /// The console closed it.
    Closed,
    /// Its lease ran out unrenewed.
    Expired,
    /// The connection that opened it closed.
    ConnectionClosed,
    /// Its instance was removed, or a video window's fixed binding was replaced.
    InstanceRemoved,
    /// The Runtime is stopping.
    RuntimeStopping,
    /// A window could not verify the emulator behind a video source. An ordinary stream
    /// interruption still ends no view.
    StreamFailed,
    /// A frame grew larger than the surface holds; the console opens a new view.
    GeometryOutgrew,
    /// The view's writer failed.
    InternalFailure,
}

impl LiveViewEnd {
    /// Every word, in the contract's order.
    pub const ALL: [Self; 8] = [
        Self::Closed,
        Self::Expired,
        Self::ConnectionClosed,
        Self::InstanceRemoved,
        Self::RuntimeStopping,
        Self::StreamFailed,
        Self::GeometryOutgrew,
        Self::InternalFailure,
    ];
}

/// Why a view's frame-rate cap is what it is (`fps_cap_reason`). A lower cap is no pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveViewFpsCapReason {
    /// The rate the request asked for.
    Requested,
    /// What the backend gives.
    Backend,
    /// The host's performance level.
    PerformanceLevel,
    /// The work's own pace of frames.
    WorkCadence,
}

impl LiveViewFpsCapReason {
    /// Every word, in the contract's order.
    pub const ALL: [Self; 4] = [
        Self::Requested,
        Self::Backend,
        Self::PerformanceLevel,
        Self::WorkCadence,
    ];
}

/// The shared memory surface of an opened view: its name, its size in bytes and the layout's slots
/// and their sizes. The layout itself is `contracts/live-view-surface.md`'s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewSurface {
    pub name: String,
    pub bytes: u64,
    pub slots: u32,
    pub slot_bytes: u64,
    pub header_bytes: u64,
    pub layout: String,
}

impl LiveViewSurface {
    /// Whether the surface holds together: a name without a control character, the layout
    /// [`LIVE_VIEW_LAYOUT`] with its [`LIVE_VIEW_SLOTS`] slots and sizes that are not zero.
    pub fn is_well_formed(&self) -> bool {
        !self.name.is_empty()
            && !self.name.chars().any(char::is_control)
            && self.layout == LIVE_VIEW_LAYOUT
            && self.slots == LIVE_VIEW_SLOTS
            && self.bytes > 0
            && self.slot_bytes > 0
            && self.header_bytes > 0
    }
}

/// `OpenLiveView`'s answer (`RuntimeResult::LiveViewOpened`): the view's id, its surface, where its
/// frames come from as it opens, the capture backend, the frame-rate cap with its reason and when
/// its lease ends unless renewed. A video window answers `stream` and `scrcpy` even while opening;
/// an iPhone's, which has no video, `work` and `acib_screen_capture`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewOpened {
    pub view_id: u64,
    pub surface: LiveViewSurface,
    pub source: LiveViewSource,
    pub capture_backend: RuntimeCaptureBackend,
    pub fps_cap: u32,
    pub fps_cap_reason: LiveViewFpsCapReason,
    pub expires_at_unix_ms: u64,
    /// `runtime-client` 54, an iPhone's window only: the phone was not looked at before this window
    /// opened, since work held it or it is fenced. Whether it is plugged in and its screen is free
    /// is first known from the first refresh of a takeover. False is omitted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phone_unchecked: bool,
}

impl LiveViewOpened {
    /// Whether the answer holds together: its surface does, and its cap is at most
    /// [`MAX_LIVE_VIEW_FPS`].
    pub fn is_well_formed(&self) -> bool {
        self.surface.is_well_formed() && self.fps_cap <= MAX_LIVE_VIEW_FPS
    }

    /// A video window promises a scrcpy stream even before its first picture. An ordinary
    /// preview may instead follow work or use a different capture backend. Only a request with
    /// `ios_window` may be answered a window without video (`runtime-client` 54): an iPhone's, whose
    /// pictures are the `work` of its controller, `acib`'s own, and only that one may say that the
    /// phone was not looked at.
    pub fn matches_request(&self, request: &LiveViewRequest) -> bool {
        let answered = (self.source, self.capture_backend);
        let ios_window = request.ios_window
            && answered
                == (
                    LiveViewSource::Work,
                    RuntimeCaptureBackend::AcibScreenCapture,
                );
        self.is_well_formed()
            && (ios_window
                || (!self.phone_unchecked
                    && (request.window_for.is_none()
                        || answered == (LiveViewSource::Stream, RuntimeCaptureBackend::Scrcpy))))
    }
}

/// `RenewLiveView`'s answer (`RuntimeResult::LiveViewRenewed`): the view and when its lease ends
/// now unless renewed again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewRenewed {
    pub view_id: u64,
    pub expires_at_unix_ms: u64,
}

/// `CloseLiveView`'s answer (`RuntimeResult::LiveViewClosed`): the view and how many frames it
/// wrote and left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewClosed {
    pub view_id: u64,
    pub frames_delivered: u64,
    pub frames_dropped: u64,
}

/// One view of `LiveViewStatus`'s answer: the view, the application its `OpenLiveView` named, its
/// state with its pause or end, `until_unix_ms`, the frame-rate cap with its reason, its counts and
/// how old its latest frame is.
///
/// `until_unix_ms` is an upper bound, never an estimate (the coordinator's rulings of 12-20, item
/// 12): under `following_work` the latest the work may hold the device (its host deadline), under
/// `paused` by `capture_failed` when the next try is due.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewStatusEntry {
    pub view_id: u64,
    pub instance_alias: String,
    pub state: LiveViewState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pause: Option<LiveViewPause>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<LiveViewEnd>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_unix_ms: Option<u64>,
    pub fps_cap: u32,
    pub fps_cap_reason: LiveViewFpsCapReason,
    pub frames_delivered: u64,
    pub frames_dropped: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_frame_age_ms: Option<u64>,
}

impl LiveViewStatusEntry {
    /// Whether the entry holds together: a valid alias; a pause with `paused` alone and always with
    /// it, an end with `ended` alone and always with it, `until_unix_ms` only under
    /// `following_work` or `paused`; a cap of at most [`MAX_LIVE_VIEW_FPS`].
    pub fn is_well_formed(&self) -> bool {
        let words_hold = match self.state {
            LiveViewState::Live => {
                self.pause.is_none() && self.end.is_none() && self.until_unix_ms.is_none()
            }
            LiveViewState::FollowingWork => self.pause.is_none() && self.end.is_none(),
            LiveViewState::Paused => self.pause.is_some() && self.end.is_none(),
            LiveViewState::Ended => {
                self.pause.is_none() && self.end.is_some() && self.until_unix_ms.is_none()
            }
        };
        validate_instance_alias(&self.instance_alias).is_ok()
            && words_hold
            && self.fps_cap <= MAX_LIVE_VIEW_FPS
    }
}

/// `LiveViewStatus`'s answer (`RuntimeResult::LiveViewStatusRead`): the view the request named, or
/// every view the request's connection opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveViewStatusRead {
    pub views: Vec<LiveViewStatusEntry>,
}

impl LiveViewStatusRead {
    /// Whether the answer holds together: every view does, and no view is listed twice.
    pub fn is_well_formed(&self) -> bool {
        let mut seen = BTreeSet::new();
        self.views
            .iter()
            .all(|view| view.is_well_formed() && seen.insert(view.view_id))
    }
}
