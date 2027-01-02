// SPDX-License-Identifier: AGPL-3.0-only

//! What a press on a window's video goes by (since 0.12.206): the frames the window showed, whether
//! the one a person pressed on is too old to press on, and where its pixels are on the device. The
//! press itself is `live_video.rs`'s.
//!
//! - **The frames.** Each device window remembers the frame it wrote last, sharing the picture the
//!   stream's own slot holds: a screen that stands still sends no other, so it is the one a press
//!   right after a takeover names. While a control has the window ([`PressFrames::keep`]) it
//!   remembers the frames before it too: their numbers as long as a press could still name them, and
//!   their pictures thinned by time, close together for the last moments and further apart before
//!   ([`PressSettings`]). Handing back leaves the last frame alone, the window's end nothing. Both
//!   empty the memory and not merely one holder's reference, since the window stays told for a while
//!   after its end and a press on its way holds the memory too. Frames of two geometries never stand
//!   in for each other: a point of one is not where it is on the other's picture.
//! - **Too old** ([`PressFrames::judge`]). A picture's age says nothing: a still screen's only
//!   grows. What counts is for how long the device's screen had been another one as the gesture
//!   began. Once there is a newer picture it says so itself: the screen changed when that one left
//!   the device, which is its arrival less its own lag (how much later it came than the stream's
//!   fastest), so neither the lag of the frame pressed on nor a quiet stream before the change says
//!   anything any more. Whether there is a newer one is asked of the stream, since a window writes no
//!   more frames than its cap lets in. While there is none, what is known is how far behind the video
//!   is: the frame's own lag. A gesture is played on the device once it is over, so one during which
//!   the screen changed plays on the changed screen: it may only be short.
//! - **Another stream.** All this is one stream's word. Where the window follows another one by now,
//!   the video was gone in between for as long as it took, and nobody saw when the screen changed: a
//!   frame of before counts from when it came itself, as it does where its own stream no longer knows
//!   what came next. So one the screen had stood on is too old at once, and one that had only just come
//!   is good for as long as any other.
//! - **Another geometry.** A frame is none to press on once the newest picture, written or not, has
//!   another size or shows another part of the display: the screen was turned since.
//! - **A queue that is over.** A picture that came late came through a queue, whose next one follows
//!   at once. The last of it, which the screen stood still on, has no other after it to say that the
//!   video caught up, and would be too old for as long as the screen stands. So once the stream
//!   waited for its next packet for as long as the picture was late, its lag counts no more, and after
//!   [`PressSettings::video_quiet_ms`] at the latest: a device whose clock stood while it slept sends
//!   pictures that seem as late as it slept long. A stream that has a packet in hand is not quiet but
//!   behind, by as long as it has had it: what the packet shows nobody knows yet.
//!
//! Times are the Runtime's monotonic milliseconds. A picture's is counted back from the reading its
//! serve began with, so it may come out a little early, never late: a frame counts as replaced a
//! little sooner than it was.
//!
//! **The lock** is a leaf: a window takes it under its own state lock, and nothing is asked of a
//! stream, or of anything else that locks, while it is held. A press reads it on the device's thread
//! without the window's locks.

use super::live_picture::PressFrame;
use actingcommand_contract::{CaptureFrameTransform, MAX_INPUT_DURATION_MS};
use actingcommand_device::{
    LiveStream, LiveStreamGeometry, LiveStreamIntake, LiveStreamPicture, LiveStreamWait,
    MAX_LIVE_STREAM_LAG_WINDOW,
};
use actingcommand_runtime_config::LiveViewControlSettings;
use actingcommand_runtime_config::live_view::MAX_CONTROL_VIDEO_LAG_WINDOW_MS;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[cfg(test)]
mod gate_live_press;

// A longer one would count as the longest the stream keeps, in silence.
const _: () = assert!(
    MAX_CONTROL_VIDEO_LAG_WINDOW_MS as u128 <= MAX_LIVE_STREAM_LAG_WINDOW.as_millis(),
    "the configuration takes a lag window the stream does not keep"
);

/// What a person at a window can feel of the above, each a length of time in milliseconds:
/// `live_view.control.*` as the window read it when it opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PressSettings {
    /// The fastest picture a lag is counted from is looked for this far back, at most
    /// `actingcommand_device::MAX_LIVE_STREAM_LAG_WINDOW`.
    pub(crate) lag_window_ms: u64,
    /// The longest the device's screen may have been another one as a gesture began, and the furthest
    /// the video may be behind it.
    pub(crate) video_max_lag_ms: u64,
    /// The longest the stream must have waited for its next packet before the lag of a picture the
    /// screen stands still on counts no more; a picture late by less waits only as long as it was
    /// late.
    pub(crate) video_quiet_ms: u64,
    /// The longest gesture played on a screen that changed since the frame it was made on.
    pub(crate) changed_gesture_max_ms: u64,
    /// For how long after it left the window a picture is kept; 0 keeps the newest alone.
    pub(crate) picture_keep_ms: u64,
    /// For how long after it left the window a picture counts to the last moments.
    pub(crate) picture_fine_ms: u64,
    /// One picture is kept in each such step of the last moments.
    pub(crate) picture_fine_step_ms: u64,
    /// One picture is kept in each such step before them.
    pub(crate) picture_coarse_step_ms: u64,
}

impl PressSettings {
    pub(crate) const fn of(control: &LiveViewControlSettings) -> Self {
        Self {
            lag_window_ms: control.video_lag_window_ms,
            video_max_lag_ms: control.video_max_lag_ms,
            video_quiet_ms: control.video_quiet_ms,
            changed_gesture_max_ms: control.changed_gesture_max_ms,
            picture_keep_ms: control.picture_keep_ms,
            picture_fine_ms: control.picture_fine_ms,
            picture_fine_step_ms: control.picture_fine_step_ms,
            picture_coarse_step_ms: control.picture_coarse_step_ms,
        }
    }
}

/// Tests: what the shipped defaults file says.
#[cfg(test)]
impl Default for PressSettings {
    fn default() -> Self {
        Self::of(&super::live_video::shipped_control_settings())
    }
}

/// A frame a window wrote of its stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShownFrame {
    /// Its number and its geometry's on the window's surface.
    pub(crate) frame_seq: u64,
    pub(crate) geometry_seq: u64,
    /// The stream's own number of its picture.
    pub(crate) stream_seq: u64,
    pub(crate) arrived_at_ms: u64,
    /// How late the picture came, `u64::MAX` when the stream no longer knew.
    pub(crate) lag_ms: u64,
    /// The width and height of the frame on the surface, and of the stream's picture.
    pub(crate) image: (u32, u32),
    pub(crate) video: (u32, u32),
    /// What the picture is of the display; `None` when the stream does not know.
    pub(crate) placed: Option<LiveStreamGeometry>,
}

/// Why a point of a frame has no place on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PointRefusal {
    /// It is not on the frame.
    Outside,
    /// What the frame is of the display is not known.
    NotPlaced,
}

/// Where a frame's video picture lies on the device's display, as the stream says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Placed {
    /// The display's width and height, the way it was turned then.
    pub(crate) display: (u32, u32),
    /// The display's column and row the picture's first ones show.
    pub(crate) from: (u32, u32),
}

impl ShownFrame {
    /// Where the frame's picture lies on the display it shows; `None` when the stream does not know,
    /// or says what is not true of a picture of this size.
    pub(crate) fn placed_on(&self) -> Option<Placed> {
        let placed = self.placed?;
        let display = (
            placed.logical_display.width(),
            placed.logical_display.height(),
        );
        let from = match placed.transform {
            CaptureFrameTransform::Identity if display == self.video => (0, 0),
            CaptureFrameTransform::Crop(region) if (region.width, region.height) == self.video => {
                (region.x, region.y)
            }
            _ => return None,
        };
        Some(Placed { display, from })
    }

    /// The device pixel the frame's pixel (`x`, `y`) was sampled from: on each axis by the rule the
    /// surface's frames are written by, rounded down, then moved by the crop the stream encodes. The
    /// display is the one the frame shows, the way it was turned then.
    pub(crate) fn device_point(&self, x: u32, y: u32) -> Result<(i32, i32), PointRefusal> {
        if x >= self.image.0 || y >= self.image.1 {
            return Err(PointRefusal::Outside);
        }
        let (left, top) = self.placed_on().ok_or(PointRefusal::NotPlaced)?.from;
        let axis = |pixel: u32, image: u32, video: u32, from: u32| {
            let sampled = u64::from(pixel) * u64::from(video) / u64::from(image);
            i32::try_from(sampled + u64::from(from)).map_err(|_| PointRefusal::Outside)
        };
        Ok((
            axis(x, self.image.0, self.video.0, left)?,
            axis(y, self.image.1, self.video.1, top)?,
        ))
    }
}

/// When a picture of a stream came, and how late.
#[derive(Debug, Clone, Copy)]
struct Arrival {
    at_ms: u64,
    lag_ms: u64,
}

impl Arrival {
    /// When the picture was on the device's screen, as far as its lag tells.
    const fn shown_at_ms(self) -> u64 {
        self.at_ms.saturating_sub(self.lag_ms)
    }
}

/// The change of the device's screen that made a frame an old one.
#[derive(Debug, Clone, Copy)]
struct Change {
    /// When the screen changed.
    shown_at_ms: u64,
    /// When the picture that says so came.
    arrived_at_ms: u64,
}

impl Change {
    /// The screen changed from `frame` to `newer`, the first picture past it: not before `frame` was
    /// on it itself, which is also the longest ago it can have been where nothing says when it did.
    fn after(frame: &ShownFrame, newer: Option<Arrival>) -> Self {
        let own = Arrival {
            at_ms: frame.arrived_at_ms,
            lag_ms: frame.lag_ms,
        };
        let newer = newer.unwrap_or(own);
        Self {
            shown_at_ms: newer.shown_at_ms().max(own.shown_at_ms()),
            arrived_at_ms: newer.at_ms,
        }
    }
}

/// How the picture a serve is about to write came, asked before the window's state lock is taken.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Came {
    now_ms: u64,
    own: Arrival,
    /// The first picture past the frame the window shows; `None` when the stream no longer knows, or
    /// is another one than that frame's and never did.
    newer: Option<Arrival>,
}

/// Which part of what makes a press too old is the larger, or that the gesture is too long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LateCause {
    /// The video is behind the device: the picture, or the one that replaced it, came late, or the
    /// stream does not get done with a packet.
    Behind,
    /// The picture that replaced it had been there for long as the gesture began.
    Superseded,
    /// The screen changed, and the gesture is longer than may be played on a changed one.
    Gesture,
}

/// A press that is too old.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TooLate {
    pub(crate) cause: LateCause,
    /// By how much it was late, or the gesture's length; `None` for a frame gone for too long to be
    /// known.
    pub(crate) late_ms: Option<u64>,
    /// The setting it passes.
    pub(crate) limit_ms: u64,
}

/// Why a press on a frame is not for the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VideoRefusal {
    TooLate(TooLate),
    /// The stream's newest picture has another size, or shows another part of the display.
    GeometryChanged,
    /// The stream of the window's newest frame ended: nothing says whether the screen changed.
    StreamEnded,
}

/// A frame that may be pressed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fresh {
    pub(crate) frame: ShownFrame,
    /// For how long the device's screen had been another one as the gesture began, the lag of the
    /// picture that says so included; `None` while the screen has not changed.
    pub(crate) superseded_ms: Option<u64>,
    /// The stream's number of its newest picture now.
    pub(crate) stream_seq: u64,
}

/// A frame the memory holds.
struct KeptFrame {
    frame: ShownFrame,
    /// What the first picture of the stream past this one says, set as the window writes it or one
    /// after it.
    change: Option<Change>,
    /// When the window wrote the next frame.
    left_at_ms: Option<u64>,
    /// The picture, with its stream, until it is thinned out.
    picture: Option<PressFrame>,
}

#[derive(Default)]
struct Shown {
    /// The stream the newest frame is of.
    stream: Option<LiveStream>,
    /// Oldest first. The newest alone while no control has the window.
    frames: VecDeque<KeptFrame>,
    keeping: bool,
}

/// The frames of one window (the module's description). The window holds it, and a press on its way.
pub(crate) struct PressFrames {
    settings: PressSettings,
    shown: Mutex<Shown>,
}

fn whole_ms(span: Duration) -> u64 {
    u64::try_from(span.as_millis()).unwrap_or(u64::MAX)
}

impl PressFrames {
    pub(crate) fn new(settings: PressSettings) -> Self {
        Self {
            settings,
            shown: Mutex::default(),
        }
    }

    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    const fn lag_window(&self) -> Duration {
        Duration::from_millis(self.settings.lag_window_ms)
    }

    /// How the picture `sequence` of `stream` came, asked at the instant `at`, which is `now_ms`.
    fn arrival(
        &self,
        stream: &LiveStream,
        sequence: u64,
        at: Instant,
        now_ms: u64,
    ) -> Option<Arrival> {
        let came = stream.arrival(sequence, self.lag_window(), at)?;
        Some(Arrival {
            at_ms: now_ms.saturating_sub(whole_ms(came.ago)),
            lag_ms: whole_ms(came.lag),
        })
    }

    /// How the picture `sequence` of `stream`, just read by a serve that began at `now_ms`, came,
    /// and how the first one past the window's newest frame did, which only that frame's own stream
    /// can tell.
    pub(crate) fn came(&self, stream: &LiveStream, sequence: u64, now_ms: u64) -> Came {
        let shows = {
            let shown = self.shown();
            let same = shown
                .stream
                .as_ref()
                .is_some_and(|last| last.same_stream(stream));
            let newest = shown.frames.back().filter(|_| same);
            newest.map(|kept| kept.frame.stream_seq)
        };
        let at = Instant::now();
        let unknown = Arrival {
            at_ms: now_ms,
            lag_ms: u64::MAX,
        };
        Came {
            now_ms,
            own: self
                .arrival(stream, sequence, at, now_ms)
                .unwrap_or(unknown),
            newer: shows
                .and_then(|shows| self.arrival(stream, shows.saturating_add(1), at, now_ms)),
        }
    }

    /// The window wrote `picture` of `stream`, which came as `came` says, as the frame `numbers` (its
    /// own and its geometry's), `image` pixels wide and high.
    pub(crate) fn wrote(
        &self,
        stream: &LiveStream,
        picture: LiveStreamPicture,
        numbers: (u64, u64),
        image: (u32, u32),
        came: Came,
    ) {
        let frame = ShownFrame {
            frame_seq: numbers.0,
            geometry_seq: numbers.1,
            stream_seq: picture.sequence(),
            arrived_at_ms: came.own.at_ms,
            lag_ms: came.own.lag_ms,
            image,
            video: picture.size(),
            placed: picture.geometry(),
        };
        let mut shown = self.shown();
        let shown = &mut *shown;
        let same = shown
            .stream
            .as_ref()
            .is_some_and(|last| last.same_stream(stream));
        let newest = shown.frames.back_mut();
        // A window that lost its stream for a moment writes the same picture again: the screen has
        // not changed for that.
        let again = same
            && newest
                .as_ref()
                .is_some_and(|last| last.frame.stream_seq == frame.stream_seq);
        if let Some(last) = newest {
            last.left_at_ms = Some(came.now_ms);
        }
        if !again {
            for kept in shown
                .frames
                .iter_mut()
                .rev()
                .take_while(|kept| kept.change.is_none())
            {
                kept.change = Some(Change::after(&kept.frame, came.newer));
            }
        }
        if !same {
            shown.stream = Some(stream.clone());
        }
        shown.frames.push_back(KeptFrame {
            frame,
            change: None,
            left_at_ms: None,
            picture: Some(PressFrame {
                stream: stream.clone(),
                picture: Arc::new(picture),
                frame_seq: frame.frame_seq,
                geometry_seq: frame.geometry_seq,
            }),
        });
        if shown.keeping {
            shown.thin(&self.settings, came.now_ms);
        } else {
            while shown.frames.len() > 1 {
                shown.frames.pop_front();
            }
        }
    }

    /// A control has the window: from its newest frame on, its frames are kept, until
    /// [`Self::hand_back`] or [`Self::clear`]. Said again, it changes nothing.
    pub(crate) fn keep(&self) {
        self.shown().keeping = true;
    }

    /// The control is over: the newest frame alone is left.
    pub(crate) fn hand_back(&self) {
        let before = {
            let mut shown = self.shown();
            shown.keeping = false;
            let newest = shown.frames.pop_back();
            std::mem::replace(&mut shown.frames, newest.into_iter().collect())
        };
        // Freed with the lock let go.
        drop(before);
    }

    /// Nothing is left: the window ended, or it shows another source's frames.
    pub(crate) fn clear(&self) {
        let before = std::mem::take(&mut *self.shown());
        drop(before);
    }

    /// The window's newest frame.
    pub(crate) fn newest(&self) -> Option<ShownFrame> {
        self.shown().frames.back().map(|kept| kept.frame)
    }

    /// The picture of the frame `frame_seq`, else of the nearest frame before it whose picture is
    /// kept, else of the nearest after it, with the number of the frame it is of. Of a frame of its
    /// own geometry in any case; `None` when there is none, or when the window does not know the
    /// frame.
    pub(crate) fn picture(&self, frame_seq: u64) -> Option<PressFrame> {
        let shown = self.shown();
        let asked = shown.known(frame_seq)?.frame;
        let pictured = |kept: &KeptFrame| {
            kept.picture
                .clone()
                .filter(|picture| picture.geometry_seq == asked.geometry_seq)
        };
        let upto = |kept: &&KeptFrame| kept.frame.frame_seq <= frame_seq;
        let before = shown.frames.iter().rev().filter(upto).find_map(pictured);
        before.or_else(|| shown.frames.iter().find_map(pictured))
    }

    /// Whether a gesture of `gesture_ms` (0 for a tap) made on the frame `frame_seq` may be played on
    /// the device at `now_ms`, as it is over. Never waits.
    pub(crate) fn judge(
        &self,
        frame_seq: u64,
        gesture_ms: u64,
        now_ms: u64,
    ) -> Result<Fresh, VideoRefusal> {
        self.judge_on_stream(frame_seq, gesture_ms, now_ms)
            .map(|(fresh, _)| fresh)
    }

    /// [`Self::judge`], with the stream whose newest picture it names.
    pub(crate) fn judge_on_stream(
        &self,
        frame_seq: u64,
        gesture_ms: u64,
        now_ms: u64,
    ) -> Result<(Fresh, LiveStream), VideoRefusal> {
        let gone = VideoRefusal::TooLate(TooLate {
            cause: LateCause::Superseded,
            late_ms: None,
            limit_ms: self.settings.video_max_lag_ms,
        });
        let (frame, change, newest, stream) = {
            let shown = self.shown();
            let newest = shown.frames.back().ok_or(gone)?.frame;
            let stream = shown.stream.clone().ok_or(gone)?;
            let kept = shown.known(frame_seq).ok_or(gone)?;
            (kept.frame, kept.change, newest, stream)
        };
        let waited = stream.wait_newer(newest.stream_seq, Duration::ZERO);
        let (stream_seq, shows, unwritten) = match waited {
            LiveStreamWait::Ended => return Err(VideoRefusal::StreamEnded),
            LiveStreamWait::Unchanged => (newest.stream_seq, (newest.video, newest.placed), None),
            LiveStreamWait::Picture(picture) => {
                let first = newest.stream_seq.saturating_add(1);
                let newer = self.arrival(&stream, first, Instant::now(), now_ms);
                let shows = (picture.size(), picture.geometry());
                let change = Change::after(&frame, newer);
                (picture.sequence(), shows, Some(change))
            }
        };
        if shows != (frame.video, frame.placed) {
            return Err(VideoRefusal::GeometryChanged);
        }
        // Asked after it was seen that there is no newer picture: one that comes in between ends the
        // wait this tells of.
        let screen = match change.or(unwritten) {
            Some(change) => Screen::Changed(change),
            None => Screen::AsShown(stream.intake(Instant::now())),
        };
        let superseded_ms = in_time(&self.settings, &frame, screen, gesture_ms, now_ms)
            .map_err(VideoRefusal::TooLate)?;
        let fresh = Fresh {
            frame,
            superseded_ms,
            stream_seq,
        };
        Ok((fresh, stream))
    }
}

/// What is known of the device's screen since a frame.
#[derive(Debug, Clone, Copy)]
enum Screen {
    /// It changed.
    Changed(Change),
    /// No picture says it did, and this is what the stream is at.
    AsShown(LiveStreamIntake),
}

/// The rule of [`PressFrames::judge`] for `frame`, the screen being `screen` by now: for how long it
/// had been another one as the gesture began, if it is.
fn in_time(
    settings: &PressSettings,
    frame: &ShownFrame,
    screen: Screen,
    gesture_ms: u64,
    now_ms: u64,
) -> Result<Option<u64>, TooLate> {
    // How long ago it changed, and how much of that the picture that says so has been there.
    let (superseded_ms, late_ms, replaced_ms) = match screen {
        Screen::Changed(change) => {
            let began_at_ms = now_ms.saturating_sub(gesture_ms);
            let changed_ms = began_at_ms.saturating_sub(change.shown_at_ms);
            let there_ms = began_at_ms.saturating_sub(change.arrived_at_ms);
            (Some(changed_ms), changed_ms, there_ms.min(changed_ms))
        }
        Screen::AsShown(intake) => {
            let behind_ms = match intake {
                LiveStreamIntake::Waiting(span)
                    if whole_ms(span) >= frame.lag_ms.min(settings.video_quiet_ms) =>
                {
                    0
                }
                LiveStreamIntake::Waiting(_) => frame.lag_ms,
                LiveStreamIntake::Busy(span) => frame.lag_ms.saturating_add(whole_ms(span)),
            };
            (None, behind_ms, 0)
        }
    };
    if late_ms > settings.video_max_lag_ms {
        return Err(TooLate {
            cause: if replaced_ms > late_ms - replaced_ms {
                LateCause::Superseded
            } else {
                LateCause::Behind
            },
            late_ms: Some(late_ms),
            limit_ms: settings.video_max_lag_ms,
        });
    }
    if superseded_ms.is_some() && gesture_ms > settings.changed_gesture_max_ms {
        return Err(TooLate {
            cause: LateCause::Gesture,
            late_ms: Some(gesture_ms),
            limit_ms: settings.changed_gesture_max_ms,
        });
    }
    Ok(superseded_ms)
}

impl Shown {
    /// The frame `frame_seq`, if its number is still known.
    fn known(&self, frame_seq: u64) -> Option<&KeptFrame> {
        let named = |kept: &&KeptFrame| kept.frame.frame_seq == frame_seq;
        self.frames.iter().rev().find(named)
    }

    /// At `now_ms`, lets go the numbers no press can name any more (one made on a frame as it left
    /// the window, its gesture the longest there is, would be too old) and the pictures past the
    /// settings. The steps are the clock's own and not counted from the newest frame, so a picture
    /// kept now is not in the way of another one later. Each geometry has its own.
    fn thin(&mut self, settings: &PressSettings, now_ms: u64) {
        let named_ms = settings
            .video_max_lag_ms
            .saturating_add(MAX_INPUT_DURATION_MS);
        while self.frames.front().is_some_and(|kept| {
            kept.left_at_ms
                .is_some_and(|left| now_ms.saturating_sub(left) > named_ms)
        }) {
            self.frames.pop_front();
        }
        let mut filled = None;
        for kept in &mut self.frames {
            let Some(left_at_ms) = kept.left_at_ms.filter(|_| kept.picture.is_some()) else {
                continue;
            };
            // Counted from when it left: a frame that stood for a minute was on the screen just now.
            let gone_ms = now_ms.saturating_sub(left_at_ms);
            let step_ms = if gone_ms < settings.picture_fine_ms {
                settings.picture_fine_step_ms
            } else {
                settings.picture_coarse_step_ms
            };
            let number = kept.frame.arrived_at_ms / step_ms.max(1);
            let step = Some((step_ms, number, kept.frame.geometry_seq));
            if gone_ms >= settings.picture_keep_ms || filled == step {
                kept.picture = None;
            } else {
                filled = step;
            }
        }
    }
}
