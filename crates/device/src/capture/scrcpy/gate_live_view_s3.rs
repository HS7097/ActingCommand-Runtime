// SPDX-License-Identifier: AGPL-3.0-only

//! The console's live view, slice S3 (since 0.12.182; the coordinator's rulings of 12-20 on S3,
//! items 1, 2, 9 and 10): a stream's handle read with no device, no socket and no real wait. The
//! slot is a real stream's slot, its pictures published as the reader thread publishes them; the
//! handle reads it through a clock the test moves (a wait jumps to its bound), and one instant
//! taken once is the origin every time here is counted from.
//! - s3_d1: pictures published one by one and several at a time: the handle reads each newer one
//!   once, the newest when several came, its sequence only growing, never one again; each with the
//!   geometry its size gives with the display and the crop.
//! - s3_d2: with no newer picture a wait runs to its bound and answers unchanged.
//! - s3_d3: a slot that ended, a backend closed and a backend dropped: the handle answers ended at
//!   once, its video size too, and the closed backend hands no handle any more.
//! - s3_d4: a YUV picture written at its own size is `to_rgb8`'s picture made opaque, pixel by
//!   pixel, in both conversions; written smaller it is that picture sampled nearest neighbour; an
//!   RGB picture likewise; a size that does not fit writes nothing.

use super::h264::Yuv420Picture;
// The instant every time here is counted from: the module's tests' own (`tests::counted_from`),
// taken once and never used to measure anything; this gate reads no clock of its own.
use super::tests::counted_from as origin;
use super::*;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// A clock only the test moves: a wait publishes nothing and jumps to its bound.
struct StepClock {
    now: Mutex<Instant>,
}

impl StepClock {
    fn at(now: Instant) -> Self {
        Self {
            now: Mutex::new(now),
        }
    }
}

impl SlotClock for StepClock {
    fn now(&self) -> Instant {
        *self.now.lock().expect("the step clock")
    }

    fn wait<'a>(
        &self,
        _ready: &Condvar,
        state: MutexGuard<'a, SlotState>,
        deadline: Instant,
    ) -> Result<MutexGuard<'a, SlotState>, FreshWaitFailure> {
        *self.now.lock().expect("the step clock") = deadline;
        Ok(state)
    }
}

/// A display of 12 × 22 whose stream is aligned to 8: the server encodes the centred 8 × 16.
const NATURAL: (u32, u32) = (12, 22);
const ALIGNMENT: u32 = 8;

/// The slot of a stream that started its first session at the size `video`, and its handle read
/// through `clock`.
fn stream_of(
    video: (u32, u32),
    clock: StepClock,
) -> (Arc<FrameSlot>, Arc<SlotLiveSource<StepClock>>, LiveStream) {
    let slot = Arc::new(FrameSlot::new(origin(), ms(10_000)));
    slot.update(|state| state.session(video.0, video.1));
    let source = Arc::new(SlotLiveSource {
        slot: Arc::clone(&slot),
        natural: NATURAL,
        natural_crop: aligned_crop(NATURAL.0, NATURAL.1, ALIGNMENT),
        clock,
    });
    let stream = LiveStream::new(Arc::clone(&source) as Arc<dyn LiveStreamSource>);
    (slot, source, stream)
}

/// Publishes a `size` picture whose bytes are all `value`, arrived `at_ms` after the origin.
fn publish(slot: &FrameSlot, size: (u32, u32), value: u8, at_ms: u64) -> u64 {
    let mut sequence = 0;
    slot.update(|state| {
        sequence = state.publish(
            StreamPicture::rgb8(
                size.0,
                size.1,
                vec![value; size.0 as usize * size.1 as usize * 3],
            ),
            at_ms * 1_000,
            origin() + ms(at_ms),
        );
    });
    sequence
}

/// The picture a wait got.
fn picture(waited: LiveStreamWait) -> LiveStreamPicture {
    match waited {
        LiveStreamWait::Picture(picture) => picture,
        other => panic!("a picture: {other:?}"),
    }
}

/// The opaque RGBA8 of the RGB8 `rgb`.
fn opaque(rgb: &[u8]) -> Vec<u8> {
    rgb.as_chunks::<3>()
        .0
        .iter()
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], u8::MAX])
        .collect()
}

/// `rgba` (`width` × `height`) sampled nearest neighbour to `to_width` × `to_height`, the rule
/// written out the plain way: column `x × width / to_width`, row `y × height / to_height`.
fn nearest(rgba: &[u8], width: usize, height: usize, to_width: usize, to_height: usize) -> Vec<u8> {
    let mut sampled = Vec::new();
    for y in 0..to_height {
        for x in 0..to_width {
            let at = ((y * height / to_height) * width + x * width / to_width) * 4;
            sampled.extend_from_slice(&rgba[at..at + 4]);
        }
    }
    sampled
}

#[test]
fn s3_d1_the_handle_reads_each_newer_picture_once_the_newest_when_several_came() {
    let upright = (8, 16);
    let (slot, _source, stream) = stream_of(upright, StepClock::at(origin()));
    assert_eq!(
        stream.video_size(),
        Ok(CaptureExtent::new(upright.0, upright.1))
    );
    let first = publish(&slot, upright, 1, 10);
    let read = picture(stream.wait_newer(0, Duration::ZERO));
    assert_eq!((read.sequence(), read.size()), (first, upright));
    // The crop of the natural display, upright: logical display 12 × 22, the region at (2, 3).
    assert_eq!(
        read.geometry(),
        Some(LiveStreamGeometry {
            logical_display: CaptureExtent::new(12, 22).expect("display"),
            transform: CaptureFrameTransform::Crop(CaptureFrameCrop {
                x: 2,
                y: 3,
                width: 8,
                height: 16
            }),
        })
    );
    // Nothing newer: the same picture is never read again.
    assert!(matches!(
        stream.wait_newer(first, Duration::ZERO),
        LiveStreamWait::Unchanged
    ));

    // Three come before the reader looks: it reads the newest, and only it.
    let mut last = first;
    for (value, at) in [(2, 20), (3, 30), (4, 40)] {
        last = publish(&slot, upright, value, at);
    }
    let newest = picture(stream.wait_newer(first, Duration::ZERO));
    assert_eq!(newest.sequence(), last);
    assert!(newest.sequence() > first);
    let mut pixels = vec![0; 8 * 16 * 4];
    assert!(newest.write_rgba8(8, 16, &mut pixels));
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [4, 4, 4, 255])
    );
    assert!(matches!(
        stream.wait_newer(last, Duration::ZERO),
        LiveStreamWait::Unchanged
    ));

    // A quarter turn: the next session is 16 × 8, the crop transposed on the turned display.
    let turned = (16, 8);
    slot.update(|state| state.session(turned.0, turned.1));
    assert_eq!(
        stream.video_size(),
        Ok(CaptureExtent::new(turned.0, turned.1))
    );
    let after_turn = publish(&slot, turned, 5, 50);
    let read = picture(stream.wait_newer(last, Duration::ZERO));
    assert_eq!((read.sequence(), read.size()), (after_turn, turned));
    assert_eq!(
        read.geometry(),
        Some(LiveStreamGeometry {
            logical_display: CaptureExtent::new(22, 12).expect("display"),
            transform: CaptureFrameTransform::Crop(CaptureFrameCrop {
                x: 3,
                y: 2,
                width: 16,
                height: 8
            }),
        })
    );
    // A size that is neither the crop nor its turn carries no geometry.
    assert_eq!(
        stream_geometry(NATURAL, aligned_crop(12, 22, 8), (10, 10)),
        None
    );
    // No crop: the display itself, upright or turned.
    assert_eq!(
        stream_geometry((8, 16), None, (16, 8)),
        Some(LiveStreamGeometry {
            logical_display: CaptureExtent::new(16, 8).expect("display"),
            transform: CaptureFrameTransform::Identity,
        })
    );
}

#[test]
fn s3_d2_with_no_newer_picture_a_wait_runs_to_its_bound_and_answers_unchanged() {
    let start = origin() + ms(1_000);
    let (slot, source, stream) = stream_of((8, 16), StepClock::at(start));
    let first = publish(&slot, (8, 16), 1, 100);
    assert!(matches!(
        stream.wait_newer(first, ms(250)),
        LiveStreamWait::Unchanged
    ));
    assert_eq!(source.clock.now(), start + ms(250), "it waited its bound");
    // A picture there already is answered at once, the clock not moved.
    let second = publish(&slot, (8, 16), 2, 1_300);
    assert_eq!(
        picture(stream.wait_newer(first, ms(250))).sequence(),
        second
    );
    assert_eq!(source.clock.now(), start + ms(250));
}

/// A backend with no device and no socket whose stream is `slot`, read through a clock at the
/// origin.
fn backend_on(slot: &Arc<FrameSlot>) -> ScrcpyBackend {
    let natural_crop = aligned_crop(NATURAL.0, NATURAL.1, ALIGNMENT);
    ScrcpyBackend {
        adb_config: AdbConfig::default(),
        config: ScrcpyConfig::default(),
        target: DeviceTarget::default(),
        crop: natural_crop,
        scid: 0,
        forward_port: None,
        views_forward: false,
        child: None,
        stream: None,
        control: None,
        live: Some(LiveHandle {
            slot: Arc::clone(slot),
            stream: LiveStream::new(Arc::new(SlotLiveSource {
                slot: Arc::clone(slot),
                natural: NATURAL,
                natural_crop,
                clock: StepClock::at(origin()),
            })),
        }),
        close_result: None,
    }
}

#[test]
fn s3_d3_an_ended_slot_a_closed_backend_and_a_dropped_backend_answer_ended_at_once() {
    // The slot ended (the reader thread met the stream's end).
    let clock_start = origin() + ms(2_000);
    let (slot, source, stream) = stream_of((8, 16), StepClock::at(clock_start));
    publish(&slot, (8, 16), 1, 10);
    slot.update(|state| state.end(StreamEnd::DecodeFailed));
    assert!(matches!(
        stream.wait_newer(0, ms(250)),
        LiveStreamWait::Ended
    ));
    assert_eq!(source.clock.now(), clock_start, "no wait at all");
    assert_eq!(stream.video_size(), Err(LiveStreamEnded));

    // The backend closed: its handle answers ended, and it hands none any more.
    let slot = Arc::new(FrameSlot::new(origin(), ms(10_000)));
    slot.update(|state| state.session(8, 16));
    publish(&slot, (8, 16), 1, 10);
    let mut backend = backend_on(&slot);
    let handed = backend
        .live_stream()
        .expect("an open backend hands its stream");
    assert!(
        handed.same_stream(&backend.live_stream().expect("the same stream")),
        "every call hands the same stream"
    );
    assert!(matches!(
        handed.wait_newer(0, Duration::ZERO),
        LiveStreamWait::Picture(_)
    ));
    backend
        .close_once(DeviceCloseAuthority::LocalOnly)
        .expect("a close with nothing on the device");
    assert!(matches!(
        handed.wait_newer(0, ms(250)),
        LiveStreamWait::Ended
    ));
    assert_eq!(handed.video_size(), Err(LiveStreamEnded));
    assert!(
        backend.live_stream().is_none(),
        "a closed backend hands none"
    );

    // The backend dropped without a close of its own.
    let slot = Arc::new(FrameSlot::new(origin(), ms(10_000)));
    slot.update(|state| state.session(8, 16));
    publish(&slot, (8, 16), 1, 10);
    let backend = backend_on(&slot);
    let handed = backend
        .live_stream()
        .expect("an open backend hands its stream");
    drop(backend);
    assert!(matches!(
        handed.wait_newer(0, ms(250)),
        LiveStreamWait::Ended
    ));
    assert_eq!(handed.video_size(), Err(LiveStreamEnded));
}

#[test]
fn s3_d4_a_picture_is_written_as_to_rgb8_gives_it_opaque_and_sampled_nearest() {
    for full_range in [false, true] {
        let (width, height) = (7_u32, 5_u32);
        let reference = opaque(&Yuv420Picture::patterned(width, height, full_range).to_rgb8());
        let slot = Arc::new(FrameSlot::new(origin(), ms(10_000)));
        slot.update(|state| state.session(width, height));
        slot.update(|state| {
            state.publish(
                StreamPicture::yuv420(Yuv420Picture::patterned(width, height, full_range)),
                0,
                origin(),
            );
        });
        let source = SlotLiveSource {
            slot: Arc::clone(&slot),
            natural: (width, height),
            natural_crop: None,
            clock: StepClock::at(origin()),
        };
        let read = picture(source.wait_newer(0, Duration::ZERO));
        // Its own size: every pixel `to_rgb8` gives, opaque.
        let mut whole = vec![0; reference.len()];
        assert!(read.write_rgba8(width, height, &mut whole));
        assert_eq!(whole, reference, "full range {full_range}");
        // Smaller: that picture sampled nearest neighbour.
        for (to_width, to_height) in [(3, 2), (4, 5), (1, 1), (7, 3)] {
            let mut sampled = vec![0; to_width as usize * to_height as usize * 4];
            assert!(read.write_rgba8(to_width, to_height, &mut sampled));
            assert_eq!(
                sampled,
                nearest(
                    &reference,
                    width as usize,
                    height as usize,
                    to_width as usize,
                    to_height as usize
                ),
                "{to_width} × {to_height}, full range {full_range}"
            );
        }
        // A buffer of another size, or a side of 0: nothing written.
        let mut short = vec![7; 3 * 2 * 4 - 1];
        assert!(!read.write_rgba8(3, 2, &mut short));
        assert!(short.iter().all(|byte| *byte == 7));
        assert!(!read.write_rgba8(0, 2, &mut []));
    }

    // An RGB picture, as a source that decodes nothing of its own gives it.
    let (width, height) = (5_u32, 4_u32);
    let rgb = (0..width * height * 3)
        .map(|index| (index * 11 % 256) as u8)
        .collect::<Vec<_>>();
    let reference = opaque(&rgb);
    let read = LiveStreamPicture::from_rgb8(9, width, height, rgb, SystemTime::UNIX_EPOCH, None)
        .expect("an RGB picture of its size");
    assert_eq!((read.sequence(), read.size()), (9, (width, height)));
    assert_eq!(read.captured_at(), SystemTime::UNIX_EPOCH);
    let mut whole = vec![0; reference.len()];
    assert!(read.write_rgba8(width, height, &mut whole));
    assert_eq!(whole, reference);
    let mut sampled = vec![0; 2 * 3 * 4];
    assert!(read.write_rgba8(2, 3, &mut sampled));
    assert_eq!(sampled, nearest(&reference, 5, 4, 2, 3));
    assert!(
        LiveStreamPicture::from_rgb8(1, 2, 2, vec![0; 11], SystemTime::UNIX_EPOCH, None).is_none(),
        "the bytes must fit the size"
    );
    // Its Debug shows numbers and no pixel.
    let shown = format!("{read:?}");
    assert!(shown.contains("sequence: 9"), "{shown}");
    assert!(!shown.contains("pixels"), "{shown}");
}
