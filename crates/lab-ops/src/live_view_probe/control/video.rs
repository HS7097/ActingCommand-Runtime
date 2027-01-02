// SPDX-License-Identifier: AGPL-3.0-only

//! The same row on the window's live video (since 0.12.206; `contracts/lab-two-entries.md` §9.3, "A
//! probe of a window's control", "On the live video"; `contracts/live-view.md`, "Control on the live
//! video"): `live-view control <instance> <x> <y> --picture <width>x<height> --on-video`, or
//! `--on-video --corners` in place of the point. It is how a person or an agent sees, where no console
//! runs, that a tap on the video lands where the picture shows it: what each tap was made on, where the
//! Runtime took it, and the two pictures the Runtime stored of it are in the answer. That a tap was made
//! proves nothing of where it landed: the pictures do, on a screen that keeps a mark of a tap.
//!
//! - **The console's own way.** One `take_over_video`, polled while it waits; then, for each tap, the
//!   frame the surface shows now and one `press` that names it, at a pixel of that picture. The
//!   Runtime judges, maps, presses and records each as a console's: there is no other way in here. The
//!   row converts no point; `x` and `y` are the picture's pixels, which the surface's `width` and
//!   `height` bound.
//! - **A point comes with the size of its picture** ([`Taps::At`]). Many of the device's pixels are on
//!   the smaller picture too: given by mistake they would be pressed elsewhere without a word. So
//!   a point without that size, or with another than the window's picture has, is not sent
//!   (`lab_live_view_tap_not_sent`, `picture_not_given` or `picture_differs`, with the size there is).
//!   That is found before the device is asked for and, since the screen can turn meanwhile, looked at
//!   again on the frame the tap is to name.
//! - **A plan** ([`Asked::plan`]) opens the window, says where each tap would land on the device
//!   ([`Plan`]), and closes it: nothing is asked of the device, which another work can have meanwhile.
//!   The Runtime says where a tap goes only once it makes one, so the row works it out by the contract's
//!   rule, from what the frame says of itself: it shows a point in the wrong pixels, not a wrong rule.
//! - **Unlike a console** it taps whatever the window's state is, with the frame that stands on the
//!   surface, so that the Runtime's refusal while the video is gone can be seen; each tap says what
//!   the window showed.
//! - **The corners** ([`Spot`]) are five taps: the four corners, [`Settings::inset_percent`] of the
//!   picture's width and height inside, and the centre, each worked out on the frame it names. Only
//!   the caller asks for them.
//! - **The first tap that is not made ends the row**, and nothing is sent again or another way: the
//!   spots left are not tapped. After one the Runtime denied, a poll reads how long the hold still is.
//! - **Somebody is there.** While the row pauses between taps it says `presence` by the contract's
//!   rule: only when less than half of the hold is left, not again once the Runtime no longer renews
//!   by it, until the next tap ([`Hold`]). The time is the Runtime's own, read off the surface's
//!   heartbeat.
//! - **The hand-back is the close**, as without the switch, whatever came. A hand-back the Runtime did
//!   not confirm is in the outcome too, as its `cleanup`, and fails the row that was good until then.
//!   The row keeps nothing but its connection: ended from outside (Ctrl+C), it sends nothing more, and
//!   the Runtime returns the device as the connection closes.
//! - **The records** of each tap are read from the ledger under the tap's own request once the device
//!   is back, until both pictures are stored or known to be none, for [`Settings::records_seconds`] at
//!   most. They are read, never waited for by the device.

use super::{
    Counts, Ended, FRAME_BEAT_MS, FRAME_READS, Point, PressState, RENEW_EVERY_MS, Takeover, Video,
    Window, closing, device_pixel, opened, shown_outcome, unexpected,
};
use crate::codes::{ActingctlCode, LiveViewTapStop};
use crate::live_view_probe::surface::Surface;
use crate::live_view_probe::{
    Failure, FrameBeat, FrameSeen, HeaderBeat, HeaderSeen, MAX_BEAT_MS, MS_PER_SECOND, ProbeClock,
    encoded, served_from, unreadable,
};
use crate::material_export::material_ref;
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::outcome::{CauseRelation, Outcome};
use actingcommand_contract::{
    ActionId, EventPayload, EventQuery, EventType, FrameId, InputPayload,
    LiveViewControlAction as Action, LiveViewControlAnswer as Answer, LiveViewEnd, LiveViewGesture,
    LiveViewPause, LiveViewPressUnpictured, LiveViewState, ProjectedEvent, ProjectionPayload,
    ProjectionProfile, RequestId, RuntimeReceipt, RuntimeResult,
};
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::Path;

/// The `runtime-client` revision from which a Runtime takes control on a window's live video.
pub const VIDEO_REVISION: u64 = 57;
/// The bounds of the row's settings ([`Settings`]).
pub const MAX_LIVE_SECONDS: u64 = 120;
pub const MAX_PAUSE_MS: u64 = 60_000;
pub const MAX_INSET_PERCENT: u64 = 49;
pub const MAX_RECORDS_SECONDS: u64 = 60;
/// How often the ledger is read again for what is not stored yet.
const RECORDS_EVERY_MS: u64 = 250;
/// The Runtime works out the end of a hold anew for every answer, from two of its clocks: what moved
/// it by less than this is no renewal. One moves it by half of the hold at least, half a minute.
const SAME_END_MS: u64 = 1_000;
/// The record of what a tap was made on, and the one that says why it has no later picture, are known
/// by a value no other record of the tap's request has.
const POINTS: &str = "press_points";
const NO_LATER_PICTURE: &str = "live_view_picture_absence";

/// The row's times and the corners' inset, each a parameter of the row; these are what it goes by when
/// the caller gives none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// How long the row waits for its window to show `live`.
    pub live_seconds: u64,
    /// The pause after each tap, the last one too: what the tap does is on the screen by then, and the
    /// Runtime took its later picture at its own time and not at the hand-back.
    pub pause_ms: u64,
    /// How far inside the picture's edges the corners are, in hundredths of its width and height.
    pub inset_percent: u64,
    /// How long the row reads on for the pictures that are not stored yet, once the device is back.
    pub records_seconds: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            live_seconds: 20,
            pause_ms: 2_000,
            inset_percent: 10,
            records_seconds: 10,
        }
    }
}

/// Where the row taps: the one point given, a pixel of the window's picture, or the corners.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taps {
    At {
        x: u32,
        y: u32,
        /// The width and height of the picture the caller read the point on. `None` where they did not
        /// say it: nothing is tapped then, and the failure says the size of the window's.
        picture: Option<(u32, u32)>,
    },
    Corners,
}

/// What the row was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked {
    pub taps: Taps,
    /// Only where the taps would land: nothing is asked of the device.
    pub plan: bool,
    pub wait_seconds: u64,
    pub settings: Settings,
}

/// The places of the corners, in the order they are tapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Spot {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
    Center,
}

impl Spot {
    pub const ALL: [Self; 5] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomRight,
        Self::BottomLeft,
        Self::Center,
    ];

    /// The pixel of a picture of `width` × `height` this spot is, the corners `inset_percent` inside.
    pub fn on(self, (width, height): (u32, u32), inset_percent: u64) -> (u32, u32) {
        let near = |length: u32| {
            let inset = u64::from(length) * inset_percent.min(MAX_INSET_PERCENT) / 100;
            u32::try_from(inset).unwrap_or(length)
        };
        let far = |length: u32| length.saturating_sub(1).saturating_sub(near(length));
        match self {
            Self::TopLeft => (near(width), near(height)),
            Self::TopRight => (far(width), near(height)),
            Self::BottomRight => (far(width), far(height)),
            Self::BottomLeft => (near(width), far(height)),
            Self::Center => (width / 2, height / 2),
        }
    }
}

/// Where one tap goes: the point the caller gave, with the size of the picture they say it is on, or a
/// spot, its corners so many hundredths inside.
#[derive(Debug, Clone, Copy)]
enum Place {
    Given(Point, Option<(u32, u32)>),
    Inside(Spot, u64),
}

impl Place {
    /// The pixel of the picture of `frame`, and which spot it is; a point that was not given for a
    /// picture of that size is none of it.
    fn on(self, frame: &FrameSeen) -> Result<(Option<Spot>, Point), LiveViewTapStop> {
        let size = (frame.width, frame.height);
        match self {
            Self::Given(_, None) => Err(LiveViewTapStop::PictureNotGiven),
            Self::Given(_, Some(picture)) if picture != size => {
                Err(LiveViewTapStop::PictureDiffers)
            }
            Self::Given(point, Some(_)) => Ok((None, point)),
            Self::Inside(spot, inset_percent) => {
                let (x, y) = spot.on(size, inset_percent);
                Ok((Some(spot), Point { x, y }))
            }
        }
    }
}

/// Whether the Runtime of the install root `root` takes control on a window's live video
/// (`served_from`, [`VIDEO_REVISION`]).
pub fn served(root: Option<&Path>) -> Result<(), Failure> {
    served_from(
        root,
        VIDEO_REVISION,
        ContractLocation::LiveViewControl,
        "the install root's Runtime does not declare runtime-client 57 or later, which takes control \
         on a window's live video: update the Runtime, or tap without --on-video",
    )
}

/// `live-view control --on-video` on `client`, a connection of its own (the module's description): the
/// application `selector` names, `asked` the taps and the times, by `clock`. The answer is [`Report`];
/// a failure after the open carries what there is of it beside its outcome.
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
    let stopped = window.tap_on_video(asked, &mut report);
    // Whatever came of the steps, the window is closed: that is the hand-back.
    let closed = client.close_device_window(opened.view_id);
    report.handed_back = closed.is_ok();
    (report.closed, report.close_failed) = closing(&closed);
    let unread = read_records(client, clock, asked.settings, &mut report);
    let answer = encoded(&report);
    let failure = match (stopped, closed) {
        (Ok(()), Ok(_)) => match unread {
            None => return answer,
            Some(error) => Failure {
                text: Some(format!(
                    "the taps were made and the device is back; their records could not be read: \
                     {error}"
                )),
                ..Failure::runtime(&error)
            },
        },
        (Ok(()), Err(error)) => Failure {
            text: Some(if asked.plan {
                format!(
                    "the plan is made, and nothing was asked of the device; that the window is closed \
                     was not confirmed ({error})"
                )
            } else {
                not_handed_back("the taps were made", &error)
            }),
            ..Failure::runtime(&error)
        },
        (Err(failure), Ok(_)) => failure,
        (Err(failure), Err(error)) => Failure {
            text: Some(not_handed_back(
                failure.text.as_deref().unwrap_or("the row ended early"),
                &error,
            )),
            outcome: failure
                .outcome
                .joined(CauseRelation::Cleanup, error.outcome()),
            answer: None,
        },
    };
    Err(Failure {
        answer: answer.ok(),
        ..failure
    })
}

/// The developer's line of a hand-back that was not confirmed, after `said`.
fn not_handed_back(said: &str, error: &RuntimeClientError) -> String {
    format!(
        "{said}; AND THE HAND-BACK WAS NOT CONFIRMED ({error}): the Runtime returns the device when \
         this connection ends, read its status before anything else is sent to the device"
    )
}

/// The hold of the device, as the Runtime's answers and the time on the surface tell it.
struct Hold {
    expires_at_unix_ms: u64,
    /// How long it was when it was given or renewed last.
    full_ms: u64,
    /// Presence keeps it no more, until the next tap.
    presence_over: bool,
}

impl Hold {
    fn given(expires_at_unix_ms: u64, now_unix_ms: u64) -> Self {
        Self {
            expires_at_unix_ms,
            full_ms: expires_at_unix_ms.saturating_sub(now_unix_ms),
            presence_over: false,
        }
    }

    /// Whether the end an answer named is a later one than the known one.
    fn moved(&self, expires_at_unix_ms: u64) -> bool {
        expires_at_unix_ms > self.expires_at_unix_ms.saturating_add(SAME_END_MS)
    }

    /// The end an answer named at `now_unix_ms`; whether the hold was renewed since the last one.
    fn ends(&mut self, expires_at_unix_ms: u64, now_unix_ms: u64) -> bool {
        let moved = self.moved(expires_at_unix_ms);
        if moved {
            *self = Self {
                presence_over: self.presence_over,
                ..Self::given(expires_at_unix_ms, now_unix_ms)
            };
        }
        moved
    }

    /// Whether `presence` is due: less than half of the hold is left, and it may still renew it.
    fn wants_presence(&self, now_unix_ms: u64) -> bool {
        !self.presence_over
            && self.expires_at_unix_ms.saturating_sub(now_unix_ms) < self.full_ms / 2
    }
}

impl Window<'_> {
    /// The steps between the open and the close, each one's end in `report`.
    fn tap_on_video(&self, asked: Asked, report: &mut Report) -> Result<(), Failure> {
        let settings = asked.settings;
        let surface =
            Surface::open(self.surface).map_err(|failed| unreadable(self.alias, failed))?;
        let live_within_ms = settings.live_seconds.saturating_mul(MS_PER_SECOND);
        let live_by = self.clock.now_ms().saturating_add(live_within_ms);
        self.wait_live(&surface, live_within_ms, &mut report.video)?;
        let first = self.first_frame(&surface, live_by)?;
        report.picture = Some(Size {
            width: first.width,
            height: first.height,
        });
        let places = match asked.taps {
            Taps::At { x, y, picture } => vec![Place::Given(Point { x, y }, picture)],
            Taps::Corners => Spot::ALL
                .map(|spot| Place::Inside(spot, settings.inset_percent))
                .to_vec(),
        };
        // A point of another picture ends the row here, before the device is asked for.
        let points = places
            .iter()
            .map(|place| self.aimed(*place, &first))
            .collect::<Result<Vec<_>, _>>()?;
        if asked.plan {
            report.plan = Some(self.planned(&first, points)?);
            return Ok(());
        }
        // The Runtime may open the touch before it answers, and nothing renews the window meanwhile.
        self.renew()?;
        let held = self.take_over(
            Action::TakeOverVideo {},
            asked.wait_seconds,
            &mut report.takeover,
        )?;
        report.held_until_unix_ms = Some(held.expires_at_unix_ms);
        let now_unix_ms = self.header(&surface)?.heartbeat_unix_ms;
        let mut hold = Hold::given(held.expires_at_unix_ms, now_unix_ms);
        for place in places {
            self.tap_on_frame(&surface, held.control_id, place, &mut hold, report)?;
            self.rest(
                &surface,
                held.control_id,
                settings.pause_ms,
                &mut hold,
                report,
            )?;
        }
        Ok(())
    }

    /// The first whole frame of the window, which shows `live` a moment before its picture is there:
    /// read until `deadline`, the window renewed meanwhile.
    fn first_frame(&self, surface: &Surface, deadline: u64) -> Result<FrameSeen, Failure> {
        let mut renew_at = self.clock.now_ms().saturating_add(RENEW_EVERY_MS);
        loop {
            let latest = surface
                .latest()
                .map_err(|failed| unreadable(self.alias, failed))?;
            if let FrameBeat::Read(frame) = latest {
                return Ok(frame);
            }
            let now = self.clock.now_ms();
            if now >= deadline {
                return Err(self.no_frame());
            }
            if now >= renew_at {
                self.renew()?;
                renew_at = now.saturating_add(RENEW_EVERY_MS);
            }
            self.clock.pause(MAX_BEAT_MS.min(deadline - now));
        }
    }

    /// The pixel a tap at `place` names on `frame`, and which spot it is. A point that is none of its
    /// picture is not sent, and the failure says the size of the picture there is.
    fn aimed(&self, place: Place, frame: &FrameSeen) -> Result<(Option<Spot>, Point), Failure> {
        place.on(frame).map_err(|stop| {
            let (width, height) = (frame.width, frame.height);
            let Failure {
                outcome,
                text,
                answer,
            } = self.not_sent(stop);
            Failure {
                outcome: outcome.image_width(width).image_height(height),
                text: text.map(|said| {
                    format!(
                        "{said}; the window's picture is {width}x{height} now: give x and y in its \
                         pixels, not in the device's, and its size beside them (--picture \
                         {width}x{height})"
                    )
                }),
                answer,
            }
        })
    }

    /// Where taps at `points` of the picture of `frame` would land, by the rule the Runtime takes a
    /// press to the device by (`contracts/live-view.md`, "Where it lands"): the pixel of the video's
    /// picture the frame's was sampled from, and as far into the screen as that picture begins.
    fn planned(
        &self,
        frame: &FrameSeen,
        points: Vec<(Option<Spot>, Point)>,
    ) -> Result<Plan, Failure> {
        let Some(placed) = frame.placed else {
            return Err(self.not_sent(LiveViewTapStop::PictureNotPlaced));
        };
        let (left, top) = placed.from;
        let (width, height) = placed.screen;
        let points = points
            .into_iter()
            .map(|(spot, image)| Landing {
                spot,
                image,
                device: Point {
                    x: device_pixel(image.x, frame.width, frame.device_width).saturating_add(left),
                    y: device_pixel(image.y, frame.height, frame.device_height).saturating_add(top),
                },
            })
            .collect();
        Ok(Plan {
            screen: Size { width, height },
            points,
        })
    }

    /// One tap at `place` on the frame the surface shows now: sent once, whatever comes of it, and in
    /// `report` with its end. Where the picture was turned under a point given, none is sent.
    fn tap_on_frame(
        &self,
        surface: &Surface,
        control_id: RequestId,
        place: Place,
        hold: &mut Hold,
        report: &mut Report,
    ) -> Result<(), Failure> {
        // The Runtime may have to open the touch again before it answers.
        self.renew()?;
        let window = self.header(surface)?.shown;
        let frame = self.frame(surface)?;
        let (spot, image) = self.aimed(place, &frame)?;
        let began = self.clock.now_ms();
        report.taps_sent += 1;
        let sent = self.client.live_view_control(
            self.alias,
            self.view_id,
            Action::Press {
                control_id,
                frame_seq: frame.frame_seq,
                geometry_seq: frame.geometry_seq,
                gesture: LiveViewGesture::Tap {
                    x: image.x,
                    y: image.y,
                },
            },
        );
        let ended = Ended::of(&sent);
        let mut tap = Tap {
            spot,
            window: WindowSeen {
                state: window.state,
                pause: window.pause,
                end: window.end,
            },
            frame: FrameNamed::of(&frame),
            image,
            state: ended.state,
            answered_ms: self.clock.now_ms().saturating_sub(began),
            request_id: ended.request_id,
            action_id: None,
            terminal_sequence: ended.terminal_sequence,
            expires_at_unix_ms: None,
            renewed: None,
            outcome: None,
            hold_unread: None,
            made_on: None,
            before: None,
            after: None,
        };
        let made = match &sent {
            Ok(receipt) => self.made(surface, receipt, hold, &mut tap),
            Err(error) => {
                self.not_made(control_id, error, hold, &mut tap);
                Err(Failure::runtime(error))
            }
        };
        report.taps.push(tap);
        made
    }

    /// What the answer of a tap that was made says of it and of the hold.
    fn made(
        &self,
        surface: &Surface,
        receipt: &RuntimeReceipt,
        hold: &mut Hold,
        tap: &mut Tap,
    ) -> Result<(), Failure> {
        let Some(RuntimeResult::LiveViewControlled {
            answer:
                Answer::Pressed {
                    action_id,
                    expires_at_unix_ms,
                    ..
                },
        }) = receipt.result()
        else {
            return Err(unexpected());
        };
        tap.action_id = Some(*action_id);
        tap.expires_at_unix_ms = Some(*expires_at_unix_ms);
        tap.renewed = Some(hold.moved(*expires_at_unix_ms));
        hold.ends(*expires_at_unix_ms, self.header(surface)?.heartbeat_unix_ms);
        // Presence counts anew from a tap.
        hold.presence_over = false;
        Ok(())
    }

    /// What became of a tap that was not made, or of which nobody knows here. A refusal says nothing
    /// of the hold, which a tap refused just before the finger had renewed: after one the Runtime
    /// denied, which leaves the window the device more often than not, a poll reads it. It renews
    /// nothing itself.
    fn not_made(
        &self,
        control_id: RequestId,
        error: &RuntimeClientError,
        hold: &Hold,
        tap: &mut Tap,
    ) {
        tap.outcome = Some(shown_outcome(&error.outcome()));
        if tap.state != PressState::Denied {
            return;
        }
        match self.command(Action::Poll { control_id }) {
            Ok(Some(
                Answer::Held {
                    expires_at_unix_ms, ..
                }
                | Answer::Waiting {
                    expires_at_unix_ms, ..
                },
            )) => {
                tap.expires_at_unix_ms = Some(expires_at_unix_ms);
                tap.renewed = Some(hold.moved(expires_at_unix_ms));
            }
            Ok(_) => tap.hold_unread = Some(shown_outcome(&unexpected().outcome)),
            Err(unread) => tap.hold_unread = Some(shown_outcome(&unread.outcome())),
        }
    }

    /// `pause_ms` of the row's clock, the window renewed and the hold kept by `presence` meanwhile, as
    /// a console with somebody at it keeps both.
    fn rest(
        &self,
        surface: &Surface,
        control_id: RequestId,
        pause_ms: u64,
        hold: &mut Hold,
        report: &mut Report,
    ) -> Result<(), Failure> {
        let began = self.clock.now_ms();
        let over = began.saturating_add(pause_ms);
        let mut renew_at = began.saturating_add(RENEW_EVERY_MS);
        loop {
            let now = self.clock.now_ms();
            if now >= over {
                return Ok(());
            }
            if now >= renew_at {
                self.renew()?;
                renew_at = now.saturating_add(RENEW_EVERY_MS);
            }
            let now_unix_ms = self.header(surface)?.heartbeat_unix_ms;
            if hold.wants_presence(now_unix_ms) {
                let answered = self
                    .command(Action::Presence { control_id })
                    .map_err(|error| Failure::runtime(&error))?;
                let Some(Answer::Present {
                    expires_at_unix_ms,
                    renewed,
                    ..
                }) = answered
                else {
                    return Err(unexpected());
                };
                report.presences.push(Presence {
                    renewed,
                    expires_at_unix_ms,
                });
                // Not renewed and the end where it was: that it keeps the device is over. An end that
                // moved by something else is gone by instead.
                let moved = hold.ends(expires_at_unix_ms, now_unix_ms);
                hold.presence_over = !renewed && !moved;
            }
            self.clock.pause(MAX_BEAT_MS.min(over - now));
        }
    }

    /// The surface's header, whole.
    fn header(&self, surface: &Surface) -> Result<HeaderSeen, Failure> {
        for _ in 0..FRAME_READS {
            let read = surface
                .header()
                .map_err(|failed| unreadable(self.alias, failed))?;
            if let HeaderBeat::Read(header) = read {
                return Ok(header);
            }
            self.clock.pause(FRAME_BEAT_MS);
        }
        Err(self.no_frame())
    }

    /// The members of the frame the surface shows now, whole.
    fn frame(&self, surface: &Surface) -> Result<FrameSeen, Failure> {
        for _ in 0..FRAME_READS {
            let latest = surface
                .latest()
                .map_err(|failed| unreadable(self.alias, failed))?;
            if let FrameBeat::Read(frame) = latest {
                return Ok(frame);
            }
            self.clock.pause(FRAME_BEAT_MS);
        }
        Err(self.no_frame())
    }

    fn no_frame(&self) -> Failure {
        Failure {
            outcome: Outcome::new(ActingctlCode::LabLiveViewTapNotSent)
                .live_view_tap_stop(LiveViewTapStop::FrameNotShown)
                .alias(self.alias),
            text: Some(
                "the window's surface could not be read whole, so no frame is known to tap on; no \
                 more taps were sent"
                    .to_owned(),
            ),
            answer: None,
        }
    }
}

/// Reads the records of every tap sent, each under its own request, until nothing of them is still to
/// come or the settings' time is over, by `clock`. The failure of a read ends it: what was read before
/// stays in `report`, the failure beside it.
fn read_records(
    client: &RuntimeClient,
    clock: &dyn ProbeClock,
    settings: Settings,
    report: &mut Report,
) -> Option<RuntimeClientError> {
    let within_ms = settings.records_seconds.saturating_mul(MS_PER_SECOND);
    let over = clock.now_ms().saturating_add(within_ms);
    loop {
        let read = report
            .taps
            .iter()
            .map(|tap| Recorded::of(client, tap))
            .collect::<Result<Vec<_>, _>>();
        let recorded = match read {
            Ok(recorded) => recorded,
            Err(error) => {
                report.records_unread = Some(shown_outcome(&error.outcome()));
                return Some(error);
            }
        };
        // Taps on one frame share its picture, which is recorded under the first of them alone.
        let pictures = recorded
            .iter()
            .flat_map(|recorded| recorded.pictures.iter().cloned())
            .collect::<Vec<_>>();
        for (tap, recorded) in report.taps.iter_mut().zip(recorded) {
            tap.recorded(recorded, &pictures);
        }
        let now = clock.now_ms();
        if now >= over || report.taps.iter().all(Tap::settled) {
            return None;
        }
        clock.pause(RECORDS_EVERY_MS.min(over - now));
    }
}

/// A picture of the frame a tap was made on, known by the frame's id.
type FramePicture = (FrameId, Picture);

/// What the ledger holds of one tap so far.
#[derive(Default)]
struct Recorded {
    made_on: Option<Map<String, Value>>,
    /// The picture the tap's intent names.
    before: Option<FrameId>,
    after: Option<Picture>,
    pictures: Vec<FramePicture>,
}

impl Recorded {
    fn of(client: &RuntimeClient, tap: &Tap) -> Result<Self, RuntimeClientError> {
        let Some(request_id) = tap.request_id else {
            return Ok(Self::default());
        };
        let query = EventQuery {
            request_id: Some(request_id),
            event_types: vec![
                EventType::InputIntent,
                EventType::RuntimeLifecycleObserved,
                EventType::ArtifactVerified,
                EventType::CaptureFailed,
            ],
            ..EventQuery::default()
        };
        let mut recorded = Self::default();
        for event in client.query_events(query, ProjectionProfile::Forensic)? {
            recorded.take(&event, tap.action_id.as_ref());
        }
        Ok(recorded)
    }

    /// One record. The later picture's name the tap's action, those of the frame tapped on do not.
    fn take(&mut self, event: &ProjectedEvent, action: Option<&ActionId>) {
        let later = action.is_some() && event.links.action_id() == action;
        if event.event_type == EventType::ArtifactVerified {
            for artifact in &event.artifacts {
                let named = artifact
                    .frame_id
                    .or_else(|| event.links.frame_id().copied());
                let Some(frame_id) = named else {
                    continue;
                };
                let stored = Picture::Stored {
                    reference: material_ref(event, artifact),
                    frame_id,
                };
                if later {
                    self.after = Some(stored);
                } else {
                    self.pictures.push((frame_id, stored));
                }
            }
            return;
        }
        let ProjectionPayload::Full(payload) = &event.payload else {
            return;
        };
        if let EventPayload::Input(InputPayload::Intent(intent)) = payload.as_ref() {
            self.before = intent
                .provenance()
                .and_then(|provenance| provenance.before_frame_id);
            return;
        }
        let Some(outcome) = payload.outcome() else {
            return;
        };
        if event.event_type == EventType::CaptureFailed {
            // That the later picture failed is told by the record of why there is none.
            if let Some(frame_id) = event.links.frame_id()
                && !later
            {
                let failed = Picture::Failed {
                    outcome: shown_outcome(outcome),
                };
                self.pictures.push((*frame_id, failed));
            }
        } else if outcome.value(POINTS).is_some() {
            self.made_on = Some(outcome.values().clone());
        } else if outcome.value(NO_LATER_PICTURE).is_some() {
            self.after = Some(Picture::Absent {
                outcome: shown_outcome(outcome),
            });
        }
    }
}

/// One of the two pictures of a tap. `reference` is what the row `material` takes.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Picture {
    Stored {
        #[serde(rename = "ref")]
        reference: String,
        frame_id: FrameId,
    },
    /// The tap was made without one of the frame, and why.
    #[serde(rename = "none")]
    Unpictured {
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<LiveViewPressUnpictured>,
    },
    /// The Runtime's record of why there is none after the tap: that nothing changed is usual.
    Absent { outcome: Value },
    /// It was taken and could not be stored.
    Failed { outcome: Value },
    /// The ledger said nothing of it in the time the row read on.
    NotRecorded,
}

/// What the record of a tap says it was made on, as the Runtime wrote it, and where on its two
/// pictures the tap is.
#[derive(Debug, Serialize)]
struct MadeOn {
    /// The pixel of the stored pictures that was tapped: they are the video's own frames, which begin
    /// `crop_left` and `crop_top` into the device's screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    on_pictures: Option<Pixel>,
    #[serde(flatten)]
    record: Map<String, Value>,
}

impl MadeOn {
    fn of(record: Map<String, Value>) -> Self {
        /// The part of the record a place on the pictures takes.
        #[derive(Deserialize)]
        struct Placed {
            crop_left: i64,
            crop_top: i64,
            press_points: Vec<OnDevice>,
        }
        #[derive(Deserialize)]
        struct OnDevice {
            device_x: i64,
            device_y: i64,
        }

        let placed = serde_json::from_value::<Placed>(Value::Object(record.clone())).ok();
        let on_pictures = placed.and_then(|placed| {
            let at = placed.press_points.first()?;
            Some(Pixel {
                x: at.device_x - placed.crop_left,
                y: at.device_y - placed.crop_top,
            })
        });
        Self {
            on_pictures,
            record,
        }
    }

    /// Why no picture was taken of the frame, where the record says one of those words.
    fn unpictured(&self) -> Option<LiveViewPressUnpictured> {
        let word = self.record.get("live_view_press_picture")?;
        serde_json::from_value(word.clone()).ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct Pixel {
    x: i64,
    y: i64,
}

/// The row's answer with `--on-video`: numbers, ids, words and the references of pictures.
#[derive(Debug, Serialize)]
struct Report {
    instance: String,
    view_id: u64,
    on_video: bool,
    /// The point the caller gave, in the picture's pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    point: Option<Point>,
    /// The corners' inset, when they were asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    inset_percent: Option<u64>,
    /// What the window showed last before the device was asked for, once its surface was read.
    #[serde(skip_serializing_if = "Option::is_none")]
    video: Option<Video>,
    /// The size of the picture it showed then, whose pixels a point is given in.
    #[serde(skip_serializing_if = "Option::is_none")]
    picture: Option<Size>,
    /// Where the taps would land, when only that was asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    plan: Option<Plan>,
    takeover: Takeover,
    /// The end of the hold as it was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    held_until_unix_ms: Option<u64>,
    /// What each `presence` answered.
    presences: Vec<Presence>,
    taps: Vec<Tap>,
    /// The taps sent to the Runtime.
    taps_sent: u64,
    /// Whether the Runtime confirmed that the window is closed and holds or waits for nothing.
    handed_back: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    closed: Option<Counts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    close_failed: Option<Value>,
    /// Why the records of the taps were not read, or not to their end.
    #[serde(skip_serializing_if = "Option::is_none")]
    records_unread: Option<Value>,
}

impl Report {
    fn new(alias: &str, view_id: u64, asked: Asked) -> Self {
        let (point, inset_percent) = match asked.taps {
            Taps::At { x, y, .. } => (Some(Point { x, y }), None),
            Taps::Corners => (None, Some(asked.settings.inset_percent)),
        };
        Self {
            instance: alias.to_owned(),
            view_id,
            on_video: true,
            point,
            inset_percent,
            video: None,
            picture: None,
            plan: None,
            takeover: Takeover::not_asked(),
            held_until_unix_ms: None,
            presences: Vec::new(),
            taps: Vec::new(),
            taps_sent: 0,
            handed_back: false,
            closed: None,
            close_failed: None,
            records_unread: None,
        }
    }
}

#[derive(Debug, Serialize)]
struct Size {
    width: u32,
    height: u32,
}

/// Where the taps would land on the device, as the frame the window showed first tells it.
#[derive(Debug, Serialize)]
struct Plan {
    /// The device's screen, the way it was turned then.
    screen: Size,
    points: Vec<Landing>,
}

/// One tap of a plan.
#[derive(Debug, Serialize)]
struct Landing {
    #[serde(skip_serializing_if = "Option::is_none")]
    spot: Option<Spot>,
    /// The pixel of the picture, and the device's.
    image: Point,
    device: Point,
}

#[derive(Debug, Serialize)]
struct Presence {
    /// Whether this moved the end of the hold.
    renewed: bool,
    expires_at_unix_ms: u64,
}

/// One tap, from the frame it was made on to what the ledger holds of it.
#[derive(Debug, Serialize)]
struct Tap {
    /// Which of the corners, when they were asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    spot: Option<Spot>,
    /// What the window showed as the frame was read.
    window: WindowSeen,
    frame: FrameNamed,
    /// The pixel of the picture sent.
    image: Point,
    state: PressState,
    /// From the tap's request to its receipt, by the row's clock.
    answered_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<RequestId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    action_id: Option<ActionId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    terminal_sequence: Option<u64>,
    /// The end of the hold after the tap, and whether the tap moved it.
    #[serde(skip_serializing_if = "Option::is_none")]
    expires_at_unix_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    renewed: Option<bool>,
    /// What a tap that was not made, or of which nothing is known, ended with: the Runtime's code and
    /// its values.
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<Value>,
    /// Why the hold could not be read after a refusal: as a rule it is over.
    #[serde(skip_serializing_if = "Option::is_none")]
    hold_unread: Option<Value>,
    /// What the tap was made on and where it went, once it was recorded: never of one that was refused
    /// before anything was written.
    #[serde(skip_serializing_if = "Option::is_none")]
    made_on: Option<MadeOn>,
    /// The picture of the frame tapped on, and the one a moment after the tap.
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<Picture>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<Picture>,
}

impl Tap {
    /// What the ledger holds of it by now; `pictures` are those of the frames of all taps.
    fn recorded(&mut self, recorded: Recorded, pictures: &[FramePicture]) {
        self.made_on = recorded.made_on.map(MadeOn::of);
        self.before = self.made_on.as_ref().map(|made_on| match recorded.before {
            Some(named) => {
                let of_it = || {
                    pictures
                        .iter()
                        .filter(move |(frame_id, _)| *frame_id == named)
                };
                // One that failed may have been stored for a later tap on the frame.
                of_it()
                    .find(|(_, picture)| matches!(picture, Picture::Stored { .. }))
                    .or_else(|| of_it().next())
                    .map_or(Picture::NotRecorded, |(_, picture)| picture.clone())
            }
            None => Picture::Unpictured {
                reason: made_on.unpictured(),
            },
        });
        self.after = (self.state == PressState::Completed)
            .then(|| recorded.after.unwrap_or(Picture::NotRecorded));
    }

    /// Whether the ledger has nothing more to say of it.
    fn settled(&self) -> bool {
        let told = |picture: &Option<Picture>| *picture != Some(Picture::NotRecorded);
        let recorded = self.made_on.is_some() || self.state != PressState::Completed;
        recorded && told(&self.before) && told(&self.after)
    }
}

#[derive(Debug, Serialize)]
struct WindowSeen {
    state: LiveViewState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pause: Option<LiveViewPause>,
    #[serde(skip_serializing_if = "Option::is_none")]
    end: Option<LiveViewEnd>,
}

/// The frame a tap named, as the surface showed it.
#[derive(Debug, Serialize)]
struct FrameNamed {
    frame_seq: u64,
    geometry_seq: u64,
    /// The size of the window's picture, whose pixels the point is in.
    width: u32,
    height: u32,
    orientation: Orientation,
}

impl FrameNamed {
    fn of(frame: &FrameSeen) -> Self {
        Self {
            frame_seq: frame.frame_seq,
            geometry_seq: frame.geometry_seq,
            width: frame.width,
            height: frame.height,
            orientation: match frame.width.cmp(&frame.height) {
                std::cmp::Ordering::Greater => Orientation::Landscape,
                std::cmp::Ordering::Less => Orientation::Portrait,
                std::cmp::Ordering::Equal => Orientation::Square,
            },
        }
    }
}

/// Which way the picture lies. Which of the two landscapes or portraits it is, no frame of a video
/// says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Orientation {
    Landscape,
    Portrait,
    Square,
}
