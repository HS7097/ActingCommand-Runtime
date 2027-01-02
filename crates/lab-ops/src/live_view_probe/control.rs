// SPDX-License-Identifier: AGPL-3.0-only

//! The Lab's probe of a device window's control (since 0.12.205; `contracts/lab-two-entries.md` §9.3,
//! "A probe of a window's control"; `contracts/live-view.md`, "Window control"). The debugging row
//! `live-view control <instance> <x> <y> [--wait-seconds <n>]` (`ac_live_view_control`) does once, where
//! no console runs, what a person does in a console's device window: it opens the window, takes
//! control, refreshes the picture, taps the one point it was given, and hands the device back. It
//! answers numbers, ids and end states, never an image.
//!
//! - **The point is the caller's.** `x` and `y` are required and have no default: the device's pixels,
//!   as a frame of the device shows them. The row looks at no picture and chooses no point. It only
//!   converts the point to the picture of the window ([`image_pixel`]), since a window's tap names a
//!   pixel of its picture, and answers both. A point outside the device goes on as one outside the
//!   picture, for the Runtime to refuse (`live_view_control_point_outside`).
//! - **The video comes first.** The device is asked for only once the window's surface shows `live`,
//!   waited for [`LIVE_WITHIN_MS`] at most. On a discovered emulator the Runtime checks the emulator's
//!   name and port as it opens the video, one check of a device at a time, and the first refresh of a
//!   takeover needs a check of its own: while the first one runs that refresh is refused
//!   (`live_view_control_unavailable`). A window that ended, or was not live in time, is
//!   `lab_live_view_tap_not_sent` and nothing was asked of the device; `video` says what it showed.
//! - **The device is asked for, never taken.** One takeover enters the Runtime's own queue at the
//!   ordinary priority. While it waits, the row polls that same takeover each [`POLL_EVERY_MS`], for
//!   `wait_seconds` at most, which is 0 unless the caller gives more: after another's work the screen
//!   is one the caller has not seen. Work that runs is left to run. Whatever the Runtime refuses ends
//!   the row with the Runtime's code; a wait that ends first is `lab_live_view_tap_not_sent`. Nothing
//!   is refreshed or tapped then, and no other way to the device is tried.
//! - **At most one tap.** One `input` at most, sent once. Of one that is not `completed` or `denied`
//!   nobody knows here whether it was pressed, `failed` and `unknown` (no receipt came) alike: neither
//!   is sent again, and `request_id` finds its records.
//! - **At most two refreshes**, both before the tap. One the Runtime refuses for the age of its frame
//!   (`live_view_control_frame_stale`), as where the capture starts cold, leaves the takeover as it
//!   was and is sent once more; `refreshes` counts them.
//! - **The hand-back is the close.** Every end after the open closes the window with one
//!   `CloseLiveView`, which cancels a takeover that waits and returns a device that is held;
//!   `handed_back` says whether the Runtime confirmed it. A connection that lost a receipt sends
//!   nothing more, the close included: it ends with the row, and the Runtime then returns the device
//!   by itself (`contracts/live-view.md`, "Taking and returning control").
//! - **What it sends**, on one connection of its own: one `Status`, one `OpenLiveView` with
//!   `window_for` and the longest lease, `RenewLiveView` each third of that lease while it waits and
//!   once before each refresh, which may open a backend, the `LiveViewControl`s and the
//!   `CloseLiveView`. Each control instruction and the tap are recorded as a console's are.
//!
//! Since 0.12.206 `--on-video` acts on the window's live video instead ([`video`]), which shares the
//! window, the wait for its video, the takeover's wait and the hand-back with this. Without it every
//! request and the answer are what they were.

pub mod video;

use super::surface::Surface;
use super::{
    Failure, FrameBeat, HeaderBeat, MAX_BEAT_MS, MS_PER_SECOND, ProbeClock, Shown, encoded,
    resolved, served_from, unreadable,
};
use crate::cli_line;
use crate::codes::{ActingctlCode, LiveViewTapStop};
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    ActionId, FrameId, LiveViewClosed, LiveViewControlAction as Action,
    LiveViewControlAnswer as Answer, LiveViewEnd, LiveViewGesture, LiveViewOpened, LiveViewPause,
    LiveViewRequest, LiveViewState, MAX_LIVE_VIEW_TTL_MS, RequestId, RuntimeReceipt,
    RuntimeReceiptState, RuntimeResult,
};
use actingcommand_runtime_client::{ClientCode, RuntimeClient, RuntimeClientError};
use serde::Serialize;
use serde_json::{Map, Value};
use std::path::Path;

/// The row.
pub const ROW: &str = "live-view control";
/// The `runtime-client` revision from which a Runtime takes `LiveViewControl`.
pub const CONTROL_REVISION: u64 = 48;
/// The largest coordinate a window's gesture takes.
pub const MAX_COORDINATE: u32 = i32::MAX.unsigned_abs();
/// How long the row waits for its window to show `live`: twice what the Runtime gives a stream's
/// server to start and show its first frame (`contracts/live-view.md`, "The managed stream"), so that
/// the emulator's check before it fits too.
pub const LIVE_WITHIN_MS: u64 = 20_000;
/// `wait_seconds`: the most and the default. 0 asks once. The most is the longest the Runtime's queue
/// keeps the takeover. Only the caller asks for a wait: the point was chosen on the screen before it.
pub const MAX_WAIT_SECONDS: u64 = 60;
pub const DEFAULT_WAIT_SECONDS: u64 = 0;
/// How often the row polls a takeover that waits; each poll is a recorded instruction.
pub const POLL_EVERY_MS: u64 = 1_000;
/// How often the row renews the window while it waits for its video or for the device: a third of the
/// lease it asks for.
pub const RENEW_EVERY_MS: u64 = MAX_LIVE_VIEW_TTL_MS / 3;
/// How often the surface is read for the refreshed frame, and the pause between two reads. The
/// Runtime writes the frame before it answers, so one read is enough but where the read is torn.
const FRAME_READS: u32 = 20;
const FRAME_BEAT_MS: u64 = 5;

/// What the row was asked: the one point, in the device's pixels, and how long its takeover may wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked {
    pub x: u32,
    pub y: u32,
    pub wait_seconds: u64,
}

/// Whether the Runtime of the install root `root` takes a window's control (`served_from`,
/// [`CONTROL_REVISION`]).
pub fn served(root: Option<&Path>) -> Result<(), Failure> {
    served_from(
        root,
        CONTROL_REVISION,
        ContractLocation::LiveViewControl,
        "the install root's Runtime does not declare runtime-client 48 or later, which gives a \
         device window control: update the Runtime",
    )
}

/// `live-view control` on `client`, a connection of its own (the module's description): the
/// application `selector` names, `asked` the point and the wait, by `clock`. The answer: `{instance,
/// view_id, point, video?, takeover, refreshes, frame?, press?, taps_sent, handed_back, closed? or
/// close_failed?}`; a failure after the open carries what there is of it beside its outcome.
pub fn control(
    client: &RuntimeClient,
    selector: &str,
    asked: Asked,
    clock: &dyn ProbeClock,
) -> Result<Map<String, Value>, Failure> {
    let (alias, opened) = opened(client, selector)?;
    let mut report = Report::new(&alias, opened.view_id, asked);
    let window = Window {
        client,
        alias: &alias,
        view_id: opened.view_id,
        surface: &opened.surface.name,
        clock,
    };
    let stopped = window.tap_once(asked, &mut report);
    // Whatever came of the steps, the window is closed: that is the hand-back.
    let closed = client.close_device_window(opened.view_id);
    report.handed_back = closed.is_ok();
    (report.closed, report.close_failed) = closing(&closed);
    let answer = encoded(&report);
    match (stopped, closed) {
        (Ok(()), Ok(_)) => answer,
        (Ok(()), Err(error)) => Err(Failure {
            answer: answer.ok(),
            ..Failure::runtime(&error)
        }),
        (Err(failure), _) => Err(Failure {
            answer: answer.ok(),
            ..failure
        }),
    }
}

/// The application `selector` names, after one `Status` read, and a device window of it, opened with
/// the longest lease.
fn opened(client: &RuntimeClient, selector: &str) -> Result<(String, LiveViewOpened), Failure> {
    let (alias, instance) = resolved(client, selector)?;
    let request = LiveViewRequest {
        ttl_ms: MAX_LIVE_VIEW_TTL_MS,
        window_for: Some(instance),
        ..LiveViewRequest::default()
    };
    let opened = client
        .open_live_view(&alias, request)
        .map_err(|error| Failure::runtime(&error))?;
    Ok((alias, opened))
}

/// What the close of a window, the hand-back, answered: its counts, or the outcome it failed with.
fn closing(closed: &Result<LiveViewClosed, RuntimeClientError>) -> (Option<Counts>, Option<Value>) {
    match closed {
        Ok(closed) => {
            let counts = Counts {
                frames_delivered: closed.frames_delivered,
                frames_dropped: closed.frames_dropped,
            };
            (Some(counts), None)
        }
        Err(error) => (None, Some(shown_outcome(&error.outcome()))),
    }
}

/// An outcome as a member of the answer.
fn shown_outcome(outcome: &Outcome) -> Value {
    cli_line::outcome_value(outcome, cli_line::detail().unwrap_or(Detail::Full))
}

/// The window the row opened: its connection, the application named, the view and its surface.
struct Window<'a> {
    client: &'a RuntimeClient,
    alias: &'a str,
    view_id: u64,
    surface: &'a str,
    clock: &'a dyn ProbeClock,
}

/// A takeover that holds the device: its id, and until when, in the Runtime's Unix time.
struct Held {
    control_id: RequestId,
    expires_at_unix_ms: u64,
}

impl Window<'_> {
    /// The steps between the open and the close, each one's end in `report`. The surface is mapped
    /// first: without it no refreshed frame can be known, so the device is not asked for either.
    fn tap_once(&self, asked: Asked, report: &mut Report) -> Result<(), Failure> {
        let surface =
            Surface::open(self.surface).map_err(|failed| unreadable(self.alias, failed))?;
        self.wait_live(&surface, LIVE_WITHIN_MS, &mut report.video)?;
        let control_id = self
            .take_over(
                Action::TakeOver {},
                asked.wait_seconds,
                &mut report.takeover,
            )?
            .control_id;
        let frame = self.refresh(control_id, &surface, &mut report.refreshes)?;
        report.frame = Some(frame);
        self.tap(control_id, asked, frame, report)
    }

    /// Reads the surface's header until it shows the window `live`, for `within_ms` at most, the
    /// window renewed meanwhile; what it showed last in `seen`. By then the Runtime is done with the
    /// check of the emulator it opens a window's video with (the module's description). Nothing is
    /// asked of the device here.
    fn wait_live(
        &self,
        surface: &Surface,
        within_ms: u64,
        seen: &mut Option<Video>,
    ) -> Result<(), Failure> {
        let began = self.clock.now_ms();
        let deadline = began.saturating_add(within_ms);
        let mut renew_at = began.saturating_add(RENEW_EVERY_MS);
        loop {
            let read = surface
                .header()
                .map_err(|failed| unreadable(self.alias, failed))?;
            let now = self.clock.now_ms();
            if let HeaderBeat::Read(header) = read {
                let shown = header.shown;
                *seen = Some(Video::of(shown, now.saturating_sub(began)));
                if shown.state == LiveViewState::Live {
                    return Ok(());
                }
                if shown.end.is_some() {
                    return Err(self.not_sent(LiveViewTapStop::WindowNotLive));
                }
            }
            if now >= deadline {
                return Err(self.not_sent(LiveViewTapStop::WindowNotLive));
            }
            if now >= renew_at {
                self.renew()?;
                renew_at = now.saturating_add(RENEW_EVERY_MS);
            }
            self.clock.pause(MAX_BEAT_MS.min(deadline - now));
        }
    }

    /// Asks for the device once, by `first`, a takeover of one of the two kinds, and polls that
    /// takeover until it is held, the Runtime refuses it or `wait_seconds` are over.
    fn take_over(
        &self,
        first: Action,
        wait_seconds: u64,
        seen: &mut Takeover,
    ) -> Result<Held, Failure> {
        let began = self.clock.now_ms();
        let deadline = began.saturating_add(wait_seconds.saturating_mul(MS_PER_SECOND));
        let mut renew_at = began.saturating_add(RENEW_EVERY_MS);
        let mut action = first;
        loop {
            let answered = self.command(action);
            let now = self.clock.now_ms();
            seen.waited_ms = now.saturating_sub(began);
            let control_id = match answered {
                Ok(Some(Answer::Held {
                    control_id,
                    expires_at_unix_ms,
                    capabilities,
                    ..
                })) => {
                    seen.state = TakeoverState::Held;
                    seen.control_id = Some(control_id);
                    return if capabilities.tap {
                        Ok(Held {
                            control_id,
                            expires_at_unix_ms,
                        })
                    } else {
                        Err(self.not_sent(LiveViewTapStop::TapNotOffered))
                    };
                }
                Ok(Some(Answer::Waiting { control_id, .. })) => {
                    seen.state = TakeoverState::Waiting;
                    seen.control_id = Some(control_id);
                    control_id
                }
                Ok(_) => {
                    seen.state = TakeoverState::Unknown;
                    return Err(unexpected());
                }
                Err(error) => {
                    seen.state = match error.received_receipt() {
                        Some(_) => TakeoverState::Refused,
                        None => TakeoverState::Unknown,
                    };
                    return Err(Failure::runtime(&error));
                }
            };
            if now >= deadline {
                return Err(self.not_sent(LiveViewTapStop::ControlWaiting));
            }
            if now >= renew_at {
                self.renew()?;
                renew_at = now.saturating_add(RENEW_EVERY_MS);
            }
            self.clock.pause(POLL_EVERY_MS.min(deadline - now));
            action = Action::Poll { control_id };
            seen.polls += 1;
        }
    }

    /// The frame a refresh under the takeover `control_id` answered, as the surface shows it. A refresh
    /// refused for the age of its frame is sent once more: the capture that was slow to start is open
    /// by then, the takeover stands, and no tap was sent yet. The refreshes sent are counted in `sent`.
    fn refresh(
        &self,
        control_id: RequestId,
        surface: &Surface,
        sent: &mut u64,
    ) -> Result<FrameTaken, Failure> {
        let answered = match self.refreshed(control_id, sent) {
            Err(error) if frame_stale(&error) => self.refreshed(control_id, sent),
            first => first,
        }
        .map_err(|error| Failure::runtime(&error))?;
        let Some(Answer::Refreshed {
            frame_id,
            frame_seq,
            geometry_seq,
            ..
        }) = answered
        else {
            return Err(unexpected());
        };
        for _ in 0..FRAME_READS {
            let latest = surface
                .latest()
                .map_err(|failed| unreadable(self.alias, failed))?;
            if let FrameBeat::Read(frame) = latest
                && frame.frame_id == Some(frame_id)
                && frame.frame_seq == frame_seq
                && frame.geometry_seq == geometry_seq
            {
                return Ok(FrameTaken {
                    frame_id,
                    frame_seq,
                    geometry_seq,
                    width: frame.width,
                    height: frame.height,
                    device_width: frame.device_width,
                    device_height: frame.device_height,
                });
            }
            self.clock.pause(FRAME_BEAT_MS);
        }
        Err(self.not_sent(LiveViewTapStop::FrameNotShown))
    }

    /// One refresh, counted in `sent`. The window is renewed first: the capture may open a backend, and
    /// nothing else goes on this connection meanwhile.
    fn refreshed(
        &self,
        control_id: RequestId,
        sent: &mut u64,
    ) -> Result<Option<Answer>, RuntimeClientError> {
        self.client.renew_live_view(self.view_id)?;
        *sent += 1;
        self.command(Action::Refresh { control_id })
    }

    /// The one tap, at the point asked, on `frame`: sent once, whatever comes of it.
    fn tap(
        &self,
        control_id: RequestId,
        asked: Asked,
        frame: FrameTaken,
        report: &mut Report,
    ) -> Result<(), Failure> {
        let image = Point {
            x: image_pixel(asked.x, frame.width, frame.device_width),
            y: image_pixel(asked.y, frame.height, frame.device_height),
        };
        let inside = image.x < frame.width && image.y < frame.height;
        let device = inside.then(|| Point {
            x: device_pixel(image.x, frame.width, frame.device_width),
            y: device_pixel(image.y, frame.height, frame.device_height),
        });
        report.taps_sent += 1;
        let sent = self.client.live_view_control(
            self.alias,
            self.view_id,
            Action::Input {
                control_id,
                frame_id: frame.frame_id,
                frame_seq: frame.frame_seq,
                geometry_seq: frame.geometry_seq,
                gesture: LiveViewGesture::Tap {
                    x: image.x,
                    y: image.y,
                },
            },
        );
        report.press = Some(Press::of(&sent, image, device));
        sent.map(drop).map_err(|error| Failure::runtime(&error))
    }

    /// One control instruction that is no input: the window's answer. The client has checked that it
    /// is this window's, this takeover's and of the action's kind; `None` would be a defect of it.
    fn command(&self, action: Action) -> Result<Option<Answer>, RuntimeClientError> {
        let receipt = self
            .client
            .live_view_control(self.alias, self.view_id, action)?;
        Ok(match receipt.result() {
            Some(RuntimeResult::LiveViewControlled { answer }) => Some(*answer),
            _ => None,
        })
    }

    fn renew(&self) -> Result<(), Failure> {
        self.client
            .renew_live_view(self.view_id)
            .map(drop)
            .map_err(|error| Failure::runtime(&error))
    }

    /// The Runtime refused nothing and was sent no tap: why.
    fn not_sent(&self, stop: LiveViewTapStop) -> Failure {
        let text = match stop {
            LiveViewTapStop::WindowNotLive => {
                "the window ended, or showed no live video in the time the row waits for it; the \
                 device was not asked for, and nothing was tapped"
            }
            LiveViewTapStop::ControlWaiting => {
                "the takeover still waited for the device when the row's wait ended; nothing was \
                 taken from who has it, and nothing was tapped"
            }
            LiveViewTapStop::TapNotOffered => {
                "the Runtime gave the window the device without a tap; nothing was tapped"
            }
            LiveViewTapStop::FrameNotShown => {
                "the surface did not show the frame the refresh answered; nothing was tapped"
            }
            LiveViewTapStop::PictureNotGiven => {
                "the point was given without the size of the picture it is a pixel of; nothing was \
                 tapped"
            }
            LiveViewTapStop::PictureDiffers => {
                "the point was given for a picture of another size than the window's; nothing was \
                 tapped"
            }
            LiveViewTapStop::PictureNotPlaced => {
                "the window's frame does not say which part of the device's screen it shows, so where \
                 a tap would land is not known; nothing was tapped"
            }
        };
        Failure {
            outcome: Outcome::new(ActingctlCode::LabLiveViewTapNotSent)
                .live_view_tap_stop(stop)
                .alias(self.alias),
            text: Some(text.to_owned()),
            answer: None,
        }
    }
}

/// An answer of another kind than the instruction's, which the client refuses before it returns one.
fn unexpected() -> Failure {
    Failure {
        outcome: Outcome::new(ClientCode::RuntimeResultUnexpected)
            .operation(ContractLocation::LiveViewControl.location()),
        text: Some("the Runtime answered another instruction than the one sent".to_owned()),
        answer: None,
    }
}

/// Whether `error` is the Runtime's refusal of a refresh whose frame had no right to be used any more,
/// its age above all (`live_view_control_frame_stale`, a code of the Runtime host, which lab-ops does
/// not depend on: this one function spells it). Denied: the takeover stands.
fn frame_stale(error: &RuntimeClientError) -> bool {
    error
        .received_receipt()
        .is_some_and(|receipt| receipt.state() == RuntimeReceiptState::Denied)
        && error
            .receipt_outcome()
            .is_some_and(|outcome| outcome.code().as_str() == "live_view_control_frame_stale")
}

/// The pixel of a picture `image` pixels long whose place on a device `device` pixels long is nearest
/// to `at`, by the Runtime's own rule ([`device_pixel`]). A picture of the device's own size gives
/// `at` itself. Past the device's edge it is a pixel past the picture's, which the Runtime refuses.
pub fn image_pixel(at: u32, image: u32, device: u32) -> u32 {
    let below = scaled(at, device, image);
    let above = below.saturating_add(1);
    let off = |pixel: u32| device_pixel(pixel, image, device).abs_diff(at);
    if above < image && off(above) < off(below) {
        above
    } else {
        below
    }
}

/// The device's pixel the Runtime presses for `pixel` of the picture (`contracts/live-view.md`,
/// "Gestures"): `floor(pixel * device / image)`.
pub fn device_pixel(pixel: u32, image: u32, device: u32) -> u32 {
    scaled(pixel, image, device)
}

/// `floor(at * to / from)`, the largest number where it does not fit; `from` 0 counts as 1.
fn scaled(at: u32, from: u32, to: u32) -> u32 {
    let scaled = u64::from(at) * u64::from(to) / u64::from(from.max(1));
    u32::try_from(scaled).unwrap_or(u32::MAX)
}

/// A point, in the pixels of the device or of the window's picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct Point {
    x: u32,
    y: u32,
}

/// The row's answer: numbers, ids and end states.
#[derive(Debug, Serialize)]
struct Report {
    instance: String,
    view_id: u64,
    /// The point the caller gave, in the device's pixels.
    point: Point,
    /// What the window showed last before the device was asked for, once its surface was read.
    #[serde(skip_serializing_if = "Option::is_none")]
    video: Option<Video>,
    takeover: Takeover,
    /// The refreshes sent to the Runtime: 0, 1 or 2.
    refreshes: u64,
    /// The frame the refresh took, once it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    frame: Option<FrameTaken>,
    /// The tap, once it was sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    press: Option<Press>,
    /// The taps sent to the Runtime: 0 or 1.
    taps_sent: u64,
    /// Whether the Runtime confirmed that the window is closed and holds or waits for nothing.
    handed_back: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    closed: Option<Counts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    close_failed: Option<Value>,
}

impl Report {
    fn new(alias: &str, view_id: u64, asked: Asked) -> Self {
        Self {
            instance: alias.to_owned(),
            view_id,
            point: Point {
                x: asked.x,
                y: asked.y,
            },
            video: None,
            takeover: Takeover::not_asked(),
            refreshes: 0,
            frame: None,
            press: None,
            taps_sent: 0,
            handed_back: false,
            closed: None,
            close_failed: None,
        }
    }
}

/// What the window's surface showed when the row last read it before it asked for the device.
#[derive(Debug, Serialize)]
struct Video {
    state: LiveViewState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pause: Option<LiveViewPause>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end: Option<LiveViewEnd>,
    /// From the row's first look at the surface to that read, by the row's clock.
    waited_ms: u64,
}

impl Video {
    fn of(shown: Shown, waited_ms: u64) -> Self {
        Self {
            state: shown.state,
            pause: shown.pause,
            end: shown.end,
            waited_ms,
        }
    }
}

/// How the takeover stood when the row last heard of it.
#[derive(Debug, Serialize)]
struct Takeover {
    state: TakeoverState,
    #[serde(skip_serializing_if = "Option::is_none")]
    control_id: Option<RequestId>,
    /// From the takeover's request to its last answer, by the row's clock.
    waited_ms: u64,
    polls: u64,
}

impl Takeover {
    const fn not_asked() -> Self {
        Self {
            state: TakeoverState::NotAsked,
            control_id: None,
            waited_ms: 0,
            polls: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum TakeoverState {
    /// Nothing was asked of the device: the surface could not be mapped, or the window was not live.
    NotAsked,
    /// The window held the device.
    Held,
    /// The takeover was in the Runtime's queue, or the work before it was not settled.
    Waiting,
    /// The Runtime refused it, or ended it; the outcome says why.
    Refused,
    /// No receipt came.
    Unknown,
}

/// The frame of the one refresh, as the answer and the surface both name it.
#[derive(Debug, Clone, Copy, Serialize)]
struct FrameTaken {
    frame_id: FrameId,
    frame_seq: u64,
    geometry_seq: u64,
    /// The size of the window's picture, and of the device's frame it was made from.
    width: u32,
    height: u32,
    device_width: u32,
    device_height: u32,
}

/// The one tap and its receipt.
#[derive(Debug, Serialize)]
struct Press {
    state: PressState,
    /// The pixel of the picture sent.
    image: Point,
    /// The device's pixel the Runtime presses for it; absent for a point outside.
    #[serde(skip_serializing_if = "Option::is_none")]
    device: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<RequestId>,
    /// The action and the ledger position of its committed record, when the tap completed.
    #[serde(skip_serializing_if = "Option::is_none")]
    action_id: Option<ActionId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    terminal_sequence: Option<u64>,
}

impl Press {
    fn of(
        sent: &Result<RuntimeReceipt, RuntimeClientError>,
        image: Point,
        device: Option<Point>,
    ) -> Self {
        let ended = Ended::of(sent);
        Self {
            state: ended.state,
            image,
            device,
            request_id: ended.request_id,
            action_id: sent
                .as_ref()
                .ok()
                .and_then(|receipt| match receipt.result() {
                    Some(RuntimeResult::InputCommitted { action_id }) => Some(*action_id),
                    _ => None,
                }),
            terminal_sequence: ended.terminal_sequence,
        }
    }
}

/// How a tap ended, as its receipt says it or the want of one.
struct Ended {
    state: PressState,
    request_id: Option<RequestId>,
    terminal_sequence: Option<u64>,
}

impl Ended {
    fn of(sent: &Result<RuntimeReceipt, RuntimeClientError>) -> Self {
        let receipt = match sent {
            Ok(receipt) => Some(receipt),
            Err(error) => error.received_receipt(),
        };
        // A receipt that did not come still names the request by which its records are found.
        let unanswered = match sent {
            Ok(_) => None,
            Err(error) => error
                .receipt_header_io()
                .and_then(|header| header.request_id().copied()),
        };
        Self {
            state: match receipt.map(RuntimeReceipt::state) {
                Some(RuntimeReceiptState::Completed) => PressState::Completed,
                Some(RuntimeReceiptState::Denied) => PressState::Denied,
                Some(_) => PressState::Failed,
                None => PressState::Unknown,
            },
            request_id: receipt.map(RuntimeReceipt::request_id).or(unanswered),
            terminal_sequence: receipt
                .and_then(RuntimeReceipt::terminal)
                .map(|terminal| terminal.sequence),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum PressState {
    /// The Runtime committed the tap.
    Completed,
    /// The Runtime refused it: nothing was pressed.
    Denied,
    /// The Runtime took it and it failed: it may have been pressed, as the input's own record says.
    Failed,
    /// No receipt came: it may have been pressed.
    Unknown,
}

/// The close's counts.
#[derive(Debug, Serialize)]
struct Counts {
    frames_delivered: u64,
    frames_dropped: u64,
}
