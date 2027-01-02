// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S3 (since 0.12.182; the coordinator's rulings of 12-20 on S3,
//! items 1, 2, 9 and 10; `contracts/live-view.md`, "The stream"): the read-only handle of a capture
//! backend's continuous stream ([`super::CaptureBackend::live_stream`]), apart from any session, so
//! that whatever holds one reads the stream as the backend keeps it.
//!
//! A handle does five things and nothing else: it waits, at most as long as its reader says, for a
//! picture newer than the one its reader had; it tells the stream's current video size; it tells how
//! a picture of it came (since 0.12.206: how long ago, and how late); it tells whether the stream
//! waits for its next packet or has one in hand (since 0.12.206), for a stream that brings nothing
//! new may stand still or be stuck; and it answers that the stream ended. Once the backend that
//! handed it closes or is dropped, by whichever path, it answers that the stream ended, at once, and
//! a reader waiting on it is woken.
//!
//! A picture is the stream's own decoded picture, shared and never copied or converted when it is
//! taken. It gives its sequence, its size, its capture time (estimated as a capture of the stream
//! estimates it, from its arrival), the placing parts of its geometry the backend knows without
//! asking the device, and its pixels written straight to RGBA8 at the size its reader asks for:
//! nearest neighbour, the live view hub's own sampling rule, each pixel converted as a capture
//! converts it. Nothing here writes a file or a record; a handle's and a picture's `Debug` show
//! numbers and never a pixel.

use super::scrcpy::StreamPicture;
use super::{CaptureExtent, CaptureFrameTransform};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// What a [`LiveStream`] reads: a backend's stream (the scrcpy backend implements it over its
/// stream's slot), or a test's fake one.
pub trait LiveStreamSource: Send + Sync {
    /// The newest picture once its sequence is above `after_sequence`, waiting at most `timeout`
    /// for one; [`LiveStreamWait::Unchanged`] when none came within it, [`LiveStreamWait::Ended`]
    /// at once when the stream ended. A `timeout` of zero never blocks.
    fn wait_newer(&self, after_sequence: u64, timeout: Duration) -> LiveStreamWait;

    /// The stream's current video size, `None` before its first session; [`LiveStreamEnded`] once
    /// it ended.
    fn video_size(&self) -> Result<Option<CaptureExtent>, LiveStreamEnded>;

    /// How the picture numbered `sequence` came, seen from the instant `at`, its lag counted from
    /// the fastest picture that came within `lag_window` before it or after it. `None` for a
    /// picture the stream has not had yet, and for one it no longer knows: it knows those of the
    /// last seconds alone.
    fn arrival(
        &self,
        sequence: u64,
        lag_window: Duration,
        at: Instant,
    ) -> Option<LiveStreamArrival>;

    /// What the stream's own thread, which takes its packets in, is at, and for how long at the
    /// instant `at`.
    fn intake(&self, at: Instant) -> LiveStreamIntake;
}

/// The longest window a reader can have the fastest picture of a stream looked for in
/// ([`LiveStreamSource::arrival`]), which bounds what the stream keeps for it. A longer one is this
/// one.
pub const MAX_LIVE_STREAM_LAG_WINDOW: Duration = Duration::from_secs(60 * 60);

/// How a picture of a stream came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveStreamArrival {
    /// How long before the instant asked from it came.
    pub ago: Duration,
    /// How much longer it was on its way than the stream's fastest picture of the window: what it
    /// waited in a queue before it was read. The part of the way every picture takes is not in it.
    pub lag: Duration,
}

/// What the thread that takes a stream's packets in is at, and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveStreamIntake {
    /// It waits for the next packet: a picture of everything that reached it is there.
    Waiting(Duration),
    /// It has a packet, which it reads or decodes: a picture no reader can have yet may be in it.
    Busy(Duration),
}

/// The read-only handle of one continuous stream. Its clones are the same stream
/// ([`Self::same_stream`]).
#[derive(Clone)]
pub struct LiveStream {
    source: Arc<dyn LiveStreamSource>,
}

impl LiveStream {
    pub fn new(source: Arc<dyn LiveStreamSource>) -> Self {
        Self { source }
    }

    /// [`LiveStreamSource::wait_newer`].
    pub fn wait_newer(&self, after_sequence: u64, timeout: Duration) -> LiveStreamWait {
        self.source.wait_newer(after_sequence, timeout)
    }

    /// [`LiveStreamSource::video_size`].
    pub fn video_size(&self) -> Result<Option<CaptureExtent>, LiveStreamEnded> {
        self.source.video_size()
    }

    /// [`LiveStreamSource::arrival`].
    pub fn arrival(
        &self,
        sequence: u64,
        lag_window: Duration,
        at: Instant,
    ) -> Option<LiveStreamArrival> {
        self.source.arrival(sequence, lag_window, at)
    }

    /// [`LiveStreamSource::intake`].
    pub fn intake(&self, at: Instant) -> LiveStreamIntake {
        self.source.intake(at)
    }

    /// Whether `other` is a handle of this very stream.
    pub fn same_stream(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.source, &other.source)
    }
}

impl fmt::Debug for LiveStream {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("LiveStream").finish_non_exhaustive()
    }
}

/// The stream ended: its backend closed, was dropped, or its stream stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveStreamEnded;

/// What a wait on a [`LiveStream`] got.
#[derive(Debug)]
pub enum LiveStreamWait {
    /// The newest picture, newer than the reader's.
    Picture(LiveStreamPicture),
    /// No newer picture came within the wait.
    Unchanged,
    /// The stream ended.
    Ended,
}

/// The placing parts of a stream picture's geometry its backend knows without asking the device:
/// the display the picture shows, in its current orientation, and what the picture is of it (the
/// display itself, or the region the stream encodes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveStreamGeometry {
    pub logical_display: CaptureExtent,
    pub transform: CaptureFrameTransform,
}

/// When a picture was taken.
#[derive(Debug, Clone, Copy)]
enum Captured {
    /// The host instant a stream's picture arrived: estimated back from it when asked.
    Arrived(Instant),
    /// A time its source gave.
    At(SystemTime),
}

/// One picture of a [`LiveStream`]: shared with the stream, never copied when taken.
pub struct LiveStreamPicture {
    sequence: u64,
    width: u32,
    height: u32,
    captured: Captured,
    geometry: Option<LiveStreamGeometry>,
    pixels: Arc<StreamPicture>,
}

impl LiveStreamPicture {
    /// The stream's picture `pixels`, numbered `sequence`, which arrived at `received_at`.
    pub(crate) fn of_stream(
        sequence: u64,
        pixels: Arc<StreamPicture>,
        received_at: Instant,
        geometry: Option<LiveStreamGeometry>,
    ) -> Self {
        let (width, height) = pixels.dimensions();
        Self {
            sequence,
            width,
            height,
            captured: Captured::Arrived(received_at),
            geometry,
            pixels,
        }
    }

    /// A picture of RGB8 `pixels` (`width` × `height` × 3 bytes, top row first) taken at
    /// `captured_at`, for a source that decodes nothing of its own, such as a test's fake stream;
    /// `None` when a side is 0 or the bytes do not fit the size.
    pub fn from_rgb8(
        sequence: u64,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        captured_at: SystemTime,
        geometry: Option<LiveStreamGeometry>,
    ) -> Option<Self> {
        let bytes = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(3)?;
        if width == 0 || height == 0 || pixels.len() != bytes {
            return None;
        }
        Some(Self {
            sequence,
            width,
            height,
            captured: Captured::At(captured_at),
            geometry,
            pixels: Arc::new(StreamPicture::rgb8(width, height, pixels)),
        })
    }

    /// The stream's number of the picture: it grows with each picture of one stream.
    pub const fn sequence(&self) -> u64 {
        self.sequence
    }

    /// The picture's width and height, device pixels.
    pub const fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// When the picture was taken. A stream's picture is estimated as a capture of the stream
    /// estimates its frame: now, less the time since the picture arrived.
    pub fn captured_at(&self) -> SystemTime {
        match self.captured {
            Captured::At(at) => at,
            Captured::Arrived(received_at) => {
                let now = SystemTime::now();
                let age = Instant::now().saturating_duration_since(received_at);
                now.checked_sub(age).unwrap_or(now)
            }
        }
    }

    /// The placing parts of the picture's geometry its backend knows without asking the device;
    /// `None` when it knows none.
    pub const fn geometry(&self) -> Option<LiveStreamGeometry> {
        self.geometry
    }

    /// Writes the picture into `out` as a `width` × `height` RGBA8 picture, top row first, opaque:
    /// each pixel the picture's pixel at column `column × picture width / width` and row
    /// `row × picture height / height`, rounded down (nearest neighbour, the hub's rule), converted
    /// as a capture of the stream converts it. The whole picture is never converted first. `false`,
    /// `out` untouched, when a size is 0 or `out` is not `width` × `height` × 4 bytes.
    #[must_use]
    pub fn write_rgba8(&self, width: u32, height: u32, out: &mut [u8]) -> bool {
        self.pixels.write_rgba8(width, height, out)
    }
}

impl fmt::Debug for LiveStreamPicture {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LiveStreamPicture")
            .field("sequence", &self.sequence)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("geometry", &self.geometry)
            .finish_non_exhaustive()
    }
}
