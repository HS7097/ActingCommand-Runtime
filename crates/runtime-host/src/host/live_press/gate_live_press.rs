// SPDX-License-Identifier: AGPL-3.0-only

//! What a press on a window's video goes by (since 0.12.206), on the memory of one window alone: no
//! host, no device, no thread and no clock. The stream is a script: what came, when and how late, on
//! the test's own milliseconds; the window writes the newest picture when the test says so.
//! - lp_h1: on a screen that stands still the frame is never too old, for a tap or for the longest
//!   hold.
//! - lp_h2: a picture later than the limit is refused, and so is one whose lag and time since it was
//!   replaced pass it together, the larger named; the lag is asked for in the settings' window; the
//!   last picture of a queue is good again once the stream was quiet for as long as it was late.
//! - lp_h3: a picture the window never wrote has changed the screen too, from its own arrival; a
//!   screen that changed during a hold allows it up to the limit and not past it, before the window
//!   wrote the change and after; the limits are the settings'.
//! - lp_h4: a frame of a stream that was replaced counts from the new one's first picture, or from its
//!   own arrival where that is not known any more; a stream that ended with none after it says so; a
//!   frame the window does not know is too old; the same picture written again has changed nothing.
//! - lp_h5: the pictures kept: one a step, close together in the last moments and further apart before,
//!   each asked frame answered by the nearest before it, else after it, by its own number; one that
//!   stood long and was just replaced is there; a time of 0 keeps the newest alone.
//! - lp_h6: handing back frees every picture but the newest, the end every one, though another holder
//!   has the memory.
//! - lp_h7: a pixel of a frame is the device pixel it was sampled from, scaled, cropped, upright and
//!   turned; outside the frame, and on one nothing places, there is none.

use super::*;
use actingcommand_contract::{CaptureExtent, CaptureFrameCrop};
use actingcommand_device::{LiveStreamArrival, LiveStreamEnded, LiveStreamSource};
use std::collections::BTreeSet;
use std::sync::Weak;
use std::time::UNIX_EPOCH;

const SIZE: (u32, u32) = (16, 9);

#[derive(Default)]
struct ScriptState {
    now_ms: u64,
    /// When each picture came and how late, the first one's first.
    came: Vec<(u64, u64)>,
    /// The pictures up to this number are not known any more.
    forgotten: u64,
    ended: bool,
    /// The window a lag was asked for in last.
    window: Option<Duration>,
}

#[derive(Default)]
struct Script(Mutex<ScriptState>);

impl Script {
    fn state(&self) -> MutexGuard<'_, ScriptState> {
        self.0.lock().expect("the scripted stream")
    }
}

impl LiveStreamSource for Script {
    fn wait_newer(&self, after_sequence: u64, _timeout: Duration) -> LiveStreamWait {
        let state = self.state();
        let newest = state.came.len() as u64;
        if state.ended {
            LiveStreamWait::Ended
        } else if newest > after_sequence {
            let pixels = vec![0; (SIZE.0 * SIZE.1 * 3) as usize];
            LiveStreamWait::Picture(
                LiveStreamPicture::from_rgb8(newest, SIZE.0, SIZE.1, pixels, UNIX_EPOCH, None)
                    .expect("a picture of its size"),
            )
        } else {
            LiveStreamWait::Unchanged
        }
    }

    fn video_size(&self) -> Result<Option<CaptureExtent>, LiveStreamEnded> {
        Ok(CaptureExtent::new(SIZE.0, SIZE.1))
    }

    fn arrival(
        &self,
        sequence: u64,
        lag_window: Duration,
        _at: Instant,
    ) -> Option<LiveStreamArrival> {
        let mut state = self.state();
        state.window = Some(lag_window);
        if sequence <= state.forgotten {
            return None;
        }
        let index = usize::try_from(sequence).ok()?.checked_sub(1)?;
        let (came_ms, lag_ms) = *state.came.get(index)?;
        Some(LiveStreamArrival {
            ago: Duration::from_millis(state.now_ms - came_ms),
            lag: Duration::from_millis(lag_ms),
        })
    }
}

/// A window on a scripted stream.
struct Window {
    script: Arc<Script>,
    stream: LiveStream,
    frames: Arc<PressFrames>,
    written: u64,
}

impl Window {
    fn open(settings: PressSettings) -> Self {
        let (script, stream) = Self::stream();
        Self {
            script,
            stream,
            frames: Arc::new(PressFrames::new(settings)),
            written: 0,
        }
    }

    fn stream() -> (Arc<Script>, LiveStream) {
        let script = Arc::new(Script::default());
        let source: Arc<dyn LiveStreamSource> = Arc::clone(&script) as _;
        (script, LiveStream::new(source))
    }

    /// The stream ends and the window follows another one.
    fn change_stream(&mut self) {
        self.script.state().ended = true;
        (self.script, self.stream) = Self::stream();
    }

    /// It is `now_ms`.
    fn at(&self, now_ms: u64) {
        self.script.state().now_ms = now_ms;
    }

    /// It is `now_ms` and a picture comes, late by `lag_ms`.
    fn comes(&self, now_ms: u64, lag_ms: u64) {
        let mut state = self.script.state();
        state.now_ms = now_ms;
        state.came.push((now_ms, lag_ms));
    }

    /// The window writes the newest picture; its frame's number.
    fn writes(&mut self) -> u64 {
        let LiveStreamWait::Picture(picture) = self.stream.wait_newer(0, Duration::ZERO) else {
            panic!("the stream has a picture");
        };
        let now_ms = self.script.state().now_ms;
        let came = self.frames.came(&self.stream, picture.sequence(), now_ms);
        self.written += 1;
        self.frames
            .wrote(&self.stream, picture, (self.written, 1), SIZE, came);
        self.written
    }

    /// A picture comes at `now_ms`, in time, and the window writes it.
    fn shows(&mut self, now_ms: u64) -> u64 {
        self.comes(now_ms, 0);
        self.writes()
    }

    /// Whether a gesture of `gesture_ms` on `frame` that is over now may be played: for how long the
    /// frame had been replaced as it began.
    fn judge(&self, frame: u64, gesture_ms: u64) -> Result<Option<u64>, VideoRefusal> {
        let now_ms = self.script.state().now_ms;
        self.frames
            .judge(frame, gesture_ms, now_ms)
            .map(|fresh| fresh.superseded_ms)
    }

    /// The number of the frame whose picture answers for `frame`.
    fn pictured(&self, frame: u64) -> Option<u64> {
        self.frames.picture(frame).map(|(number, _)| number)
    }

    fn picture(&self, frame: u64) -> Weak<LiveStreamPicture> {
        let (number, picture) = self.frames.picture(frame).expect("the frame's picture");
        assert_eq!(number, frame);
        Arc::downgrade(&picture)
    }
}

fn late<T>(cause: LateCause, late_ms: u64, limit_ms: u64) -> Result<T, VideoRefusal> {
    Err(VideoRefusal::TooLate(TooLate {
        cause,
        late_ms: Some(late_ms),
        limit_ms,
    }))
}

/// A frame the window does not know (any more).
fn unknown<T>() -> Result<T, VideoRefusal> {
    Err(VideoRefusal::TooLate(TooLate {
        cause: LateCause::Superseded,
        late_ms: None,
        limit_ms: 3_000,
    }))
}

#[test]
fn lp_h1_a_frame_the_screen_stands_still_on_is_never_too_old() {
    let mut window = Window::open(PressSettings::default());
    let frame = window.shows(1_000);
    for now_ms in [1_000, 4_001, 3_600_000] {
        window.at(now_ms);
        assert_eq!(window.judge(frame, 0), Ok(None), "a tap at {now_ms}");
        assert_eq!(window.judge(frame, 60_000), Ok(None), "a hold at {now_ms}");
    }
    let fresh = window
        .frames
        .judge(frame, 0, 3_600_000)
        .expect("a frame in time");
    assert_eq!((fresh.frame.stream_seq, fresh.stream_seq), (1, 1));
    assert_eq!(fresh.frame.arrived_at_ms, 1_000);
    assert_eq!(window.frames.newest(), Some(fresh.frame));
}

#[test]
fn lp_h2_a_picture_that_came_too_late_is_refused_until_its_queue_is_over() {
    let mut window = Window::open(PressSettings::default());
    window.frames.keep();
    window.comes(10_000, 3_000);
    let on_the_limit = window.writes();
    assert_eq!(window.judge(on_the_limit, 0), Ok(None));
    assert_eq!(
        window.script.state().window,
        Some(Duration::from_millis(600_000)),
        "the settings' window"
    );
    window.comes(10_020, 3_001);
    let behind = window.writes();
    assert_eq!(
        window.judge(behind, 0),
        late(LateCause::Behind, 3_001, 3_000)
    );

    // Nothing more comes. What was late for three seconds would have been followed by now.
    window.at(13_020);
    assert_eq!(
        window.judge(behind, 0),
        late(LateCause::Behind, 3_001, 3_000)
    );
    window.at(13_021);
    assert_eq!(window.judge(behind, 0), Ok(None));
    assert_eq!(window.judge(behind, 60_000), Ok(None));
    // The next change finds it caught up: it was good to the moment it was replaced.
    window.shows(13_500);
    window.at(13_600);
    assert_eq!(window.judge(behind, 0), Ok(Some(100)));

    // The lag and the time since it was replaced count together, and the larger is named.
    for (lag_ms, cause) in [(1_000, LateCause::Superseded), (2_000, LateCause::Behind)] {
        let start_ms = 20_000 + lag_ms * 10;
        window.comes(start_ms, lag_ms);
        let frame = window.writes();
        window.shows(start_ms + 100);
        let replaced_ms = 3_000 - lag_ms;
        window.at(start_ms + 100 + replaced_ms);
        assert_eq!(window.judge(frame, 0), Ok(Some(replaced_ms)));
        window.at(start_ms + 101 + replaced_ms);
        assert_eq!(window.judge(frame, 0), late(cause, 3_001, 3_000));
    }
}

#[test]
fn lp_h3_a_change_the_window_did_not_write_counts_and_a_hold_over_one_has_a_limit() {
    let mut window = Window::open(PressSettings::default());
    window.frames.keep();
    let frame = window.shows(1_000);
    // Three come while the cap holds the window back.
    for now_ms in [5_000, 5_010, 5_020] {
        window.comes(now_ms, 0);
    }
    window.at(5_030);
    let fresh = window.frames.judge(frame, 0, 5_030).expect("just replaced");
    assert_eq!(
        (fresh.superseded_ms, fresh.stream_seq),
        (Some(30), 4),
        "from the first of them, not from the newest"
    );
    // A hold that began as the screen changed, and one that began before it did.
    window.at(8_000);
    assert_eq!(window.judge(frame, 3_000), Ok(Some(0)));
    assert_eq!(
        window.judge(frame, 3_001),
        late(LateCause::Gesture, 3_001, 3_000)
    );
    window.at(8_001);
    assert_eq!(
        window.judge(frame, 0),
        late(LateCause::Superseded, 3_001, 3_000)
    );

    // Once the window wrote the newest, the change is still as old as its first picture.
    window.at(8_100);
    let changed = window.writes();
    window.at(8_200);
    assert_eq!(window.judge(frame, 3_000), Ok(Some(200)));
    assert_eq!(
        window.judge(frame, 7_200),
        late(LateCause::Gesture, 7_200, 3_000)
    );
    assert_eq!(window.judge(changed, 7_200), Ok(None), "nothing since");

    // Another window, other limits.
    let mut window = Window::open(PressSettings {
        video_max_lag_ms: 200,
        changed_gesture_max_ms: 0,
        ..PressSettings::default()
    });
    let frame = window.shows(1_000);
    window.comes(2_000, 0);
    window.at(2_200);
    assert_eq!(window.judge(frame, 0), Ok(Some(200)));
    assert_eq!(window.judge(frame, 1), late(LateCause::Gesture, 1, 0));
    window.at(2_201);
    assert_eq!(
        window.judge(frame, 0),
        late(LateCause::Superseded, 201, 200)
    );
}

#[test]
fn lp_h4_a_frame_of_another_stream_and_one_the_window_does_not_know() {
    let mut window = Window::open(PressSettings::default());
    window.frames.keep();
    assert_eq!(window.judge(1, 0), unknown(), "no frame was written");
    let first = window.shows(1_000);
    assert_eq!(window.judge(first + 1, 0), unknown());

    // The stream is lost for a moment: its picture is written once more, and the screen is as it was.
    window.at(1_500);
    let again = window.writes();
    window.at(3_000);
    assert_eq!(window.judge(first, 60_000), Ok(None));
    assert_eq!(window.judge(again, 60_000), Ok(None));

    // It ends, and until the window shows another one nothing tells whether the screen changed.
    window.script.state().ended = true;
    assert_eq!(window.judge(again, 0), Err(VideoRefusal::StreamEnded));
    window.change_stream();
    window.comes(5_000, 0);
    window.comes(5_500, 0);
    window.at(5_600);
    let other = window.writes();
    window.at(6_000);
    for frame in [first, again] {
        assert_eq!(window.judge(frame, 0), Ok(Some(1_000)), "frame {frame}");
    }
    assert_eq!(window.judge(other, 0), Ok(None));

    // A third one, that ran for long before: the frame can have been replaced as it came at most.
    window.change_stream();
    window.comes(100, 0);
    window.comes(6_100, 0);
    window.script.state().forgotten = 1;
    window.at(6_200);
    window.writes();
    window.at(6_500);
    assert_eq!(window.judge(other, 0), Ok(Some(1_000)), "since 5 500");

    // A number is known for as long as the longest gesture on its frame could still be in time.
    window.at(6_200 + 63_000);
    window.writes();
    assert_ne!(window.judge(other, 0), unknown());
    window.at(6_200 + 63_001);
    window.writes();
    assert_eq!(window.judge(other, 0), unknown());
}

#[test]
fn lp_h5_the_pictures_kept_thin_out_with_time_and_the_nearest_answers_by_its_own_number() {
    const STEP_MS: u64 = 16;
    const COUNT: u64 = 300;

    let mut window = Window::open(PressSettings::default());
    window.frames.keep();
    let first = window.shows(10_000);
    // It stood for a minute and has just been replaced: it was on the screen a moment ago.
    let start_ms = 70_000;
    window.shows(start_ms);
    assert_eq!(window.pictured(first), Some(first));

    let came_ms = |frame: u64| start_ms + (frame - first - 1) * STEP_MS;
    for step in 1..COUNT {
        window.shows(start_ms + step * STEP_MS);
    }
    let newest = first + COUNT;
    let now_ms = came_ms(newest);
    assert_eq!(window.pictured(newest), Some(newest));
    let mut kept = BTreeSet::new();
    for frame in first..=newest {
        let number = window.pictured(frame).expect("a picture near it");
        kept.insert(number);
        let age_ms = now_ms.saturating_sub(came_ms(frame.max(first + 1)));
        // Past these the nearest before may just have gone the way of an older one.
        let apart_ms = match age_ms {
            0..550 => 50,
            550..2_800 => 200,
            _ => continue,
        };
        assert!(
            number <= frame && came_ms(frame) - came_ms(number) < apart_ms,
            "frame {frame} of {age_ms} ms ago is answered by {number}"
        );
    }
    assert!((24..=28).contains(&kept.len()), "{kept:?}");
    let oldest = *kept.first().expect("the kept pictures");
    assert!(now_ms - came_ms(oldest) <= 3_000 + STEP_MS, "{kept:?}");
    assert_eq!(window.pictured(first), Some(oldest), "the nearest after it");

    // A time of 0 keeps the newest alone.
    let mut window = Window::open(PressSettings {
        picture_keep_ms: 0,
        ..PressSettings::default()
    });
    window.frames.keep();
    for now_ms in [1_000, 1_100, 1_200] {
        window.shows(now_ms);
    }
    assert_eq!([1, 2, 3].map(|frame| window.pictured(frame)), [Some(3); 3]);
}

#[test]
fn lp_h6_handing_back_frees_all_but_the_newest_picture_and_the_end_frees_it_too() {
    let mut window = Window::open(PressSettings::default());
    // Nobody has the window: the newest alone.
    let before = window.shows(1_000);
    let gone = window.picture(before);
    let first = window.shows(1_100);
    assert!(gone.upgrade().is_none(), "no control, no frames kept");

    // A control takes it: the frame it shows is the first one kept.
    let on_its_way = Arc::clone(&window.frames);
    window.frames.keep();
    let mut pictures = vec![window.picture(first)];
    for now_ms in [1_200, 1_300] {
        let frame = window.shows(now_ms);
        pictures.push(window.picture(frame));
    }
    assert!(pictures.iter().all(|picture| picture.upgrade().is_some()));

    window.frames.hand_back();
    let left = pictures
        .iter()
        .map(|picture| picture.upgrade().is_some())
        .collect::<Vec<_>>();
    assert_eq!(left, [false, false, true]);
    assert_eq!(on_its_way.newest().map(|frame| frame.frame_seq), Some(4));
    assert_eq!(window.judge(first, 0), unknown());

    // The next control begins on the frame that stood there all along.
    window.frames.keep();
    window.at(30_000);
    assert_eq!(window.judge(4, 0), Ok(None));
    assert_eq!(window.pictured(4), Some(4));
    let last = window.shows(30_100);
    pictures.push(window.picture(last));

    window.frames.clear();
    assert!(pictures.iter().all(|picture| picture.upgrade().is_none()));
    assert!(on_its_way.newest().is_none());
    assert!(on_its_way.picture(last).is_none());
    assert_eq!(window.judge(last, 0), unknown());
}

/// A frame of `image` pixels of a `video` picture, which is `transform` of `display`.
fn frame_of(
    image: (u32, u32),
    video: (u32, u32),
    display: (u32, u32),
    transform: CaptureFrameTransform,
) -> ShownFrame {
    ShownFrame {
        frame_seq: 1,
        geometry_seq: 1,
        stream_seq: 1,
        arrived_at_ms: 0,
        lag_ms: 0,
        image,
        video,
        placed: Some(LiveStreamGeometry {
            logical_display: CaptureExtent::new(display.0, display.1).expect("a display"),
            transform,
        }),
    }
}

const fn crop(x: u32, y: u32, width: u32, height: u32) -> CaptureFrameTransform {
    CaptureFrameTransform::Crop(CaptureFrameCrop {
        x,
        y,
        width,
        height,
    })
}

#[test]
fn lp_h7_a_frames_pixel_is_the_device_pixel_it_was_sampled_from() {
    // A display whose long side is no multiple of 8: the stream leaves two rows out at either end.
    let upright = frame_of(
        (592, 1_280),
        (1_080, 2_336),
        (1_080, 2_340),
        crop(0, 2, 1_080, 2_336),
    );
    assert_eq!(upright.device_point(0, 0), Ok((0, 2)));
    assert_eq!(upright.device_point(591, 1_279), Ok((1_078, 2_336)));
    for (x, y) in [(592, 0), (0, 1_280)] {
        assert_eq!(upright.device_point(x, y), Err(PointRefusal::Outside));
    }
    // The same display turned: the columns are left out now.
    let turned = frame_of(
        (1_280, 592),
        (2_336, 1_080),
        (2_340, 1_080),
        crop(2, 0, 2_336, 1_080),
    );
    assert_eq!(turned.device_point(0, 0), Ok((2, 0)));
    assert_eq!(turned.device_point(1_279, 591), Ok((2_336, 1_078)));
    assert_eq!(
        turned.device_point(591, 1_279),
        Err(PointRefusal::Outside),
        "a point of the upright frame"
    );
    // The whole display at its own size.
    let whole = frame_of(
        (1_280, 720),
        (1_280, 720),
        (1_280, 720),
        CaptureFrameTransform::Identity,
    );
    assert_eq!(whole.device_point(1_279, 719), Ok((1_279, 719)));

    // What the picture is of the display is not known, or is not what the stream says.
    let unplaced = ShownFrame {
        placed: None,
        ..whole
    };
    let other_size = frame_of(
        (1_280, 720),
        (1_280, 720),
        (1_920, 1_080),
        CaptureFrameTransform::Identity,
    );
    let other_crop = frame_of((16, 8), (16, 8), (20, 10), crop(2, 1, 8, 8));
    for frame in [unplaced, other_size, other_crop] {
        assert_eq!(frame.device_point(1, 1), Err(PointRefusal::NotPlaced));
    }

    // Every pixel, against a picture whose pixels say where they are, as the surface is written.
    let (width, height) = (16_u32, 8_u32);
    let pixels = (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [x as u8, y as u8, 0]))
        .collect::<Vec<_>>();
    let picture = LiveStreamPicture::from_rgb8(1, width, height, pixels, UNIX_EPOCH, None)
        .expect("a picture of its size");
    let image = (7_u32, 3_u32);
    let mut written = vec![0; (image.0 * image.1 * 4) as usize];
    assert!(picture.write_rgba8(image.0, image.1, &mut written));
    let (left, top) = (3, 5);
    let frame = frame_of(
        image,
        (width, height),
        (width + 2 * left, height + 2 * top),
        crop(left, top, width, height),
    );
    for y in 0..image.1 {
        for x in 0..image.0 {
            let at = ((y * image.0 + x) * 4) as usize;
            let sampled = (
                i32::from(written[at]) + left as i32,
                i32::from(written[at + 1]) + top as i32,
            );
            assert_eq!(frame.device_point(x, y), Ok(sampled), "pixel {x}, {y}");
        }
    }
}
