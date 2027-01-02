// SPDX-License-Identifier: AGPL-3.0-only

//! A press on a window's video (since 0.12.206): how each picture of a stream came
//! ([`LiveStreamSource::arrival`]), read with no device, no socket and no clock. The slot is a real
//! stream's slot, its pictures published as the reader thread publishes them; every time is counted
//! from one instant taken once, and the device's clock has an origin of its own.
//! - lp_d1: what every picture takes on its way is no lag, a slower one's is the difference; pictures
//!   that wait in a queue for far longer than a capture's own estimate looks back (ten seconds) still
//!   say so; the fastest picture is looked for in the window the reader names, and one slower for
//!   longer than that window (two clocks that drift apart) is no lag any more; what is kept for it
//!   is bounded.
//! - lp_d2: the first picture past the one a reader had is known with its own time, however many came
//!   after it and though none was read; a number the stream has not reached, and one of longer ago
//!   than the last seconds, are not known; a stream that ended still says it.

// The instant every time here is counted from: the module's tests' own (`tests::counted_from`),
// taken once and never used to measure anything; this gate reads no clock of its own.
use super::tests::counted_from as origin;
use super::*;

/// The window a press looks for the fastest picture in, as shipped.
const WINDOW: Duration = Duration::from_secs(600);
/// What the device's clock reads at the origin of the host's.
const DEVICE_ORIGIN_MS: u64 = 5_000_000;
const SIZE: (u32, u32) = (8, 16);

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// A stream with no picture yet, its slot and its handle.
fn stream() -> (Arc<FrameSlot>, LiveStream) {
    let window = ScrcpyConfig::default().offset_window;
    let slot = Arc::new(FrameSlot::new(origin(), window));
    slot.update(|state| state.session(SIZE.0, SIZE.1));
    let stream = LiveStream::new(Arc::new(SlotLiveSource {
        slot: Arc::clone(&slot),
        natural: SIZE,
        natural_crop: None,
        clock: SystemSlotClock,
    }));
    (slot, stream)
}

/// A picture the device encoded at `sent_ms` and the host read at `came_ms`, both counted from the
/// origin; its sequence.
fn publish(slot: &FrameSlot, sent_ms: u64, came_ms: u64) -> u64 {
    let mut sequence = 0;
    slot.update(|state| {
        sequence = state.publish(
            StreamPicture::rgb8(SIZE.0, SIZE.1, vec![0; (SIZE.0 * SIZE.1 * 3) as usize]),
            (DEVICE_ORIGIN_MS + sent_ms) * 1_000,
            origin() + ms(came_ms),
        );
    });
    sequence
}

/// The lag of the picture `sequence`, the fastest looked for in `window`.
fn lag(stream: &LiveStream, sequence: u64, window: Duration) -> Duration {
    stream
        .arrival(sequence, window, origin())
        .expect("a picture that just came")
        .lag
}

#[test]
fn lp_d1_a_picture_that_waited_on_its_way_says_how_long_however_long_the_queue_lasts() {
    let (slot, stream) = stream();
    // Forty milliseconds is what the way takes here.
    for (sent, came, late) in [(0, 40, 0), (1_000, 1_040, 0), (2_000, 2_055, 15)] {
        let sequence = publish(&slot, sent, came);
        assert_eq!(lag(&stream, sequence, WINDOW), ms(late), "sent at {sent}");
    }

    // From now on each picture waits five seconds before it is read, for half a minute.
    let mut queued = 0;
    for second in 3..=33 {
        queued = publish(&slot, second * 1_000, second * 1_000 + 5_040);
        assert_eq!(lag(&stream, queued, WINDOW), ms(5_000), "second {second}");
    }
    // The window is the reader's: one that ends before the queue began sees only the queue.
    assert_eq!(lag(&stream, queued, ms(10_000)), Duration::ZERO);

    // Slower by a tenth of a second for longer than the window: that is the way now.
    let (slot, stream) = self::stream();
    publish(&slot, 0, 40);
    let mut steady = 0;
    for step in 1..=150_u64 {
        steady = publish(&slot, step * 5_000, step * 5_000 + 140);
        if step == 1 {
            assert_eq!(lag(&stream, steady, WINDOW), ms(100));
        }
    }
    assert_eq!(lag(&stream, steady, WINDOW), Duration::ZERO);

    // Two hours of pictures, and what is kept of their fastest is the longest window's alone.
    for step in 151..=1_440_u64 {
        publish(&slot, step * 5_000, step * 5_000 + 140);
    }
    let kept = slot.state.lock().expect("the slot").fastest.len();
    let most = MAX_LIVE_STREAM_LAG_WINDOW.as_secs() / LAG_STRETCH.as_secs() + 2;
    assert!(kept as u64 <= most, "{kept} stretches, at most {most}");
    assert!(kept as u64 >= most - 2, "{kept} stretches of the window");
}

#[test]
fn lp_d2_the_first_picture_past_a_readers_is_known_with_its_own_time_though_none_was_read() {
    let (slot, stream) = stream();
    let first = publish(&slot, 60, 100);
    let ago = |sequence, at_ms| {
        stream
            .arrival(sequence, WINDOW, origin() + ms(at_ms))
            .map(|came| came.ago)
    };
    assert_eq!(ago(first, 350), Some(ms(250)));
    assert_eq!(ago(first + 1, 350), None, "nothing newer came");

    // Still for a minute, then three in a row before the reader looks.
    for came in [60_000, 60_016, 60_033] {
        publish(&slot, came - 40, came);
    }
    assert_eq!(ago(first + 1, 61_000), Some(ms(1_000)));
    assert_eq!(ago(first + 3, 61_000), Some(ms(967)));
    assert_eq!(ago(first + 4, 61_000), None);
    assert_eq!(ago(first, 61_000), None, "a minute ago is not kept");
    assert_eq!(ago(0, 61_000), None, "no picture has this number");

    // What came is known once the stream ended too.
    slot.update(|state| state.end(StreamEnd::SocketClosed));
    assert!(matches!(
        stream.wait_newer(first, Duration::ZERO),
        LiveStreamWait::Ended
    ));
    assert_eq!(ago(first + 1, 61_000), Some(ms(1_000)));
}
