// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #515 S2b (since 0.12.193): what the Runtime knows of an Android handset's monotonic
//! clock, so that the capture time a frame's header gives ([`super::frame`]) can be told on the
//! host's clock. In memory only. Made to be one per application, shared by its touch and its stream
//! of frames; Workflow #515 S2d: the capture keeps one of its own instead, which only its stream's
//! start tells, for the touch's samples stand on two premises nobody measured yet:
//!
//! - **One clock.** The touch's answers and the frames' headers are on one clock of the phone. The
//!   check below catches two that differ by more than the shortest way of a frame alone.
//! - **The header's time is the picture's.** It is at most the stream's margin (50 ms) later than the
//!   moment the picture was taken. A header stamped once its picture was encoded, a quarter of a
//!   second and more later, would pass a frame of before an input for one of after it, and the check
//!   would not see it. The stream's own sample does not need this: its first frame is as late as
//!   the others.
//!
//! - **Never late.** A frame's time told too late would pass a frame of before an input for one of
//!   after it, so every time told here is the earliest the frame can have been taken at, never an
//!   estimate of when it was. The host asks at its own time `s` and the phone answers with its time
//!   `p`: `p` is no earlier than `s`, whatever the way there and back took. So a frame taken at the
//!   phone's `c` was taken no earlier than the host's `s + (c - p)`. The smallest difference between
//!   a frame's arrival and its capture, the scrcpy backend's estimate, is no such bound: it holds
//!   the encoding and the way of the frame, a third of a second and more here, and would tell the
//!   frame that much too late.
//! - **The touch's samples** are the answers that carry the phone's time
//!   ([`super::answer::read_inputbridge_phone_time`]): the handshake's `ping` and each frame of a
//!   gesture. Of all of them the one that tells the latest time is kept: every one is a bound, so
//!   the latest is the closest.
//! - **The stream's own sample** needs no touch: its first frame was taken after its adb was
//!   started. It is the closer of the two only until the touch answered; it tells a time some half
//!   a second early, the time the module takes to start.
//! - **Drift.** The two clocks do not run alike: each bound gives away one part in ten thousand of
//!   the time between its moment and the frame's.
//! - **The check.** A frame was taken before it arrived, so each arrival bounds the same clock from
//!   the other side. A touch's sample that tells a frame's capture later than the frame arrived is
//!   not of the frames' clock (a phone that slept or started again between the two, or two clocks
//!   that never were one): the touch's samples are dropped, none is taken until the stream starts
//!   again, and the stream's own alone tells the time. That it happened is kept for the record of
//!   the stream's next open ([`InputBridgePhoneClock::take_disagreed`]).

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Workflow #515 S2b: a bound gives away one part in this many of the time between its moment and
/// the frame's, for the drift of the two clocks. A constant of this build.
const DRIFT_ONE_IN: u128 = 10_000;

/// Where the host's time is read: its monotonic clock, or a test's own.
type HostNow = Box<dyn Fn() -> Instant + Send + Sync>;

/// One moment told on both clocks, in nanoseconds: the phone's, and a bound of the host's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Moment {
    host: i128,
    phone: i128,
}

impl Moment {
    /// The host's time at the phone's `at`, were the two clocks to run alike.
    fn alike(self, at: i128) -> i128 {
        self.host.saturating_add(at.saturating_sub(self.phone))
    }

    /// The most the two clocks can have drifted apart between this moment and the phone's `at`.
    fn drift(self, at: i128) -> i128 {
        let span = at.saturating_sub(self.phone).unsigned_abs();
        i128::try_from(span.div_ceil(DRIFT_ONE_IN)).unwrap_or(i128::MAX)
    }

    /// Of a moment the host's time was no later at: the earliest the host's time can have been at
    /// the phone's `at`.
    fn earliest(self, at: i128) -> i128 {
        self.alike(at).saturating_sub(self.drift(at))
    }

    /// Of a moment the host's time was no earlier at: the latest the host's time can have been at
    /// the phone's `at`.
    fn latest(self, at: i128) -> i128 {
        self.alike(at).saturating_add(self.drift(at))
    }
}

/// What the clock holds.
#[derive(Debug, Default)]
struct Readings {
    /// The touch's sample that tells the latest time.
    touch: Option<Moment>,
    /// Whether the touch's samples were found of another clock since the stream started.
    touch_refused: bool,
    /// When the stream's adb was started, until its first frame came.
    launched: Option<i128>,
    /// The stream's own sample.
    stream: Option<Moment>,
    /// The stream's arrival that bounds the clock closest from the other side.
    arrival: Option<Moment>,
    /// Whether the touch's samples were dropped since that was last asked.
    disagreed: bool,
}

impl Readings {
    /// The check: a touch's sample that tells the capture of the frame `arrival` is of later than
    /// that frame arrived is dropped, and no other is taken until the stream starts again.
    fn check(&mut self) {
        let (Some(touch), Some(arrival)) = (self.touch, self.arrival) else {
            return;
        };
        if touch.earliest(arrival.phone) > arrival.host {
            self.touch = None;
            self.touch_refused = true;
            self.disagreed = true;
        }
    }
}

/// Workflow #515 S2b: an Android handset's monotonic clock as the host can tell it.
pub struct InputBridgePhoneClock {
    now: HostNow,
    /// What the host's times are counted from.
    epoch: Instant,
    readings: Mutex<Readings>,
}

impl Default for InputBridgePhoneClock {
    fn default() -> Self {
        Self::new()
    }
}

impl InputBridgePhoneClock {
    /// Nothing known yet, the host's time its monotonic clock's.
    pub fn new() -> Self {
        Self::on(Box::new(Instant::now))
    }

    /// The same, the host's time read from `now` (a test's own clock).
    pub fn on(now: HostNow) -> Self {
        let epoch = now();
        Self {
            now,
            epoch,
            readings: Mutex::default(),
        }
    }

    /// The host's time.
    pub fn now(&self) -> Instant {
        (self.now)()
    }

    /// Nothing under the lock can panic, so a poisoned one still holds whole readings.
    fn lock(&self) -> MutexGuard<'_, Readings> {
        self.readings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `at` in nanoseconds since the epoch, negative before it.
    fn host(&self, at: Instant) -> i128 {
        let nanos = |span: Duration| i128::try_from(span.as_nanos()).unwrap_or(i128::MAX);
        match at.checked_duration_since(self.epoch) {
            Some(since) => nanos(since),
            None => -nanos(self.epoch.saturating_duration_since(at)),
        }
    }

    /// The instant `host` nanoseconds from the epoch, `None` when the host's clock has none.
    fn instant(&self, host: i128) -> Option<Instant> {
        let span = Duration::from_nanos(u64::try_from(host.unsigned_abs()).ok()?);
        if host < 0 {
            self.epoch.checked_sub(span)
        } else {
            self.epoch.checked_add(span)
        }
    }

    /// The touch asked something at `asked_at`, read before the request was written, and the
    /// phone's answer carried its own time `phone_ns`.
    pub fn touch_answered(&self, asked_at: Instant, phone_ns: u64) {
        let sample = Moment {
            host: self.host(asked_at),
            phone: i128::from(phone_ns),
        };
        let mut readings = self.lock();
        if readings.touch_refused {
            return;
        }
        if readings
            .touch
            .is_none_or(|held| held.earliest(sample.phone) <= sample.host)
        {
            readings.touch = Some(sample);
        }
        readings.check();
    }

    /// A stream of frames starts: `launched_at` is read before its adb is started. What an earlier
    /// stream told is forgotten, and the touch's samples are taken again.
    pub fn stream_started(&self, launched_at: Instant) {
        let launched = self.host(launched_at);
        let mut readings = self.lock();
        readings.launched = Some(launched);
        readings.stream = None;
        readings.arrival = None;
        readings.touch_refused = false;
    }

    /// A frame of the stream whose header gives the capture time `captured_ns` was whole at
    /// `arrived_at`.
    pub fn frame_arrived(&self, captured_ns: u64, arrived_at: Instant) {
        let phone = i128::from(captured_ns);
        let arrival = Moment {
            host: self.host(arrived_at),
            phone,
        };
        let mut readings = self.lock();
        if let Some(host) = readings.launched.take() {
            readings.stream = Some(Moment { host, phone });
        }
        if readings
            .arrival
            .is_none_or(|held| arrival.host <= held.latest(phone))
        {
            readings.arrival = Some(arrival);
        }
        readings.check();
    }

    /// The earliest the host's time can have been when the frame whose header gives `captured_ns`
    /// was taken; `None` while nothing tells it, or when that is before the host's clock began.
    pub fn captured_no_earlier_than(&self, captured_ns: u64) -> Option<Instant> {
        let at = i128::from(captured_ns);
        let earliest = {
            let readings = self.lock();
            [readings.touch, readings.stream]
                .into_iter()
                .flatten()
                .map(|bound| bound.earliest(at))
                .max()?
        };
        self.instant(earliest)
    }

    /// Whether the touch's samples were dropped, being of another clock than the frames', since
    /// this was last asked.
    pub fn take_disagreed(&self) -> bool {
        std::mem::take(&mut self.lock().disagreed)
    }
}
