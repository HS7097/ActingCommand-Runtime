// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 S2b (contracts/device-binding.md, "The ACIPB backends"): what the host knows of an
// Android handset's monotonic clock. The first three tests give the clock its moments themselves,
// on a host's time and a phone's time made up here, so what a frame's true time is is known; the
// last goes through a touch session over S1a's scripted adb (`super`), whose answers are the
// samples. No clock is read but for one instant to count from, and nothing sleeps.

use super::super::answer::{InputBridgeRequest, read_inputbridge_phone_time};
use super::super::clock::InputBridgePhoneClock;
use super::super::gesture::InputBridgeGesture;
use super::{
    FRAME, HELLO_AT, Reply, Script, ScriptedLauncher, Start, gesture_on, ms, samples, source,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How far the phone's clock is ahead of the host's time counted from the gate's one instant.
const PHONE_AHEAD: Duration = Duration::from_secs(435);

/// The host's instant `after` the gate's one.
fn host(after: Duration) -> Instant {
    samples::counted_from() + after
}

/// The phone's clock at the host's `after`.
fn phone(after: Duration) -> u64 {
    nanos(after + PHONE_AHEAD)
}

fn nanos(span: Duration) -> u64 {
    u64::try_from(span.as_nanos()).expect("a short time")
}

/// A clock nothing is known of, on a host's time that never moves: the tests give every moment
/// themselves.
fn unknown() -> InputBridgePhoneClock {
    InputBridgePhoneClock::on(Box::new(samples::counted_from))
}

/// The touch asked at the host's `asked`, and the phone answered `way` later on its way.
fn touched(clock: &InputBridgePhoneClock, asked: Duration, way: Duration) {
    clock.touch_answered(host(asked), phone(asked + way));
}

/// The time told of a frame the phone's clock dates `captured_ns`, counted from the gate's instant.
fn told(clock: &InputBridgePhoneClock, captured_ns: u64) -> Option<Duration> {
    clock
        .captured_no_earlier_than(captured_ns)
        .map(|at| at.saturating_duration_since(samples::counted_from()))
}

/// A frame's time is told early and never late. Four answers of a touch came by ways of 180, 40, 12
/// and 90 ms: whether the frame was taken before them, between them or long after, it is told at
/// its true time less the shortest way, 12 ms, and less one part in ten thousand of the time
/// between that answer and the frame. Nothing known tells nothing.
#[test]
fn s2b_1_a_frames_time_is_told_early_by_the_shortest_way_and_never_late() {
    let clock = unknown();
    assert_eq!(told(&clock, phone(ms(1_000))), None);
    for (asked, way) in [(1_000, 180), (2_000, 40), (3_000, 12), (4_000, 90)] {
        touched(&clock, ms(asked), ms(way));
    }
    let closest = ms(3_012);
    for taken in [ms(500), ms(2_999), closest, ms(10_000), ms(100_000)] {
        let drift = Duration::from_nanos(nanos(taken.abs_diff(closest)).div_ceil(10_000));
        let time = told(&clock, phone(taken)).expect("told");
        assert_eq!(time, taken - ms(12) - drift, "{taken:?}");
        assert!(time < taken, "{taken:?}");
    }
}

/// An old answer gives way with its age: one that came by a way of 2 ms still tells the later time
/// 100 s on, against a new one by 15 ms, and no longer 200 s on. On a phone whose clock gains one
/// part in ten thousand, a frame taken 100 s after the answer is told no later than it was taken,
/// where the same difference with nothing given away would tell it 10 ms late.
#[test]
fn s2b_2_an_old_answer_gives_away_its_drift() {
    let clock = unknown();
    touched(&clock, Duration::ZERO, ms(2));
    let early = |taken: Duration, answered: Duration, way: Duration| {
        taken - way - Duration::from_nanos(nanos(taken - answered).div_ceil(10_000))
    };
    touched(&clock, ms(100_000), ms(15));
    assert_eq!(
        told(&clock, phone(ms(101_000))),
        Some(early(ms(101_000), ms(2), ms(2)))
    );
    touched(&clock, ms(200_000), ms(15));
    assert_eq!(
        told(&clock, phone(ms(201_000))),
        Some(early(ms(201_000), ms(200_015), ms(15)))
    );

    let clock = unknown();
    clock.touch_answered(host(Duration::ZERO), nanos(PHONE_AHEAD));
    let taken = ms(100_000);
    let gained = ms(10);
    let time = told(&clock, phone(taken + gained)).expect("told");
    assert!(time <= taken, "{time:?}");
    assert!(taken - time < ms(1), "{time:?}");
}

/// Two bounds that contradict each other: a touch's answer that tells a frame's capture later than
/// the frame arrived is not of the frames' clock. It is dropped, whether it came before the frame
/// or after it, that is said once, no other is taken while the stream runs, and the stream's own
/// sample alone tells the time: its first frame was taken no earlier than its adb was started. The
/// stream's next start takes the touch's answers again. A touch on the frames' clock keeps telling
/// it. A phone that started again (its clock from zero) makes the older answer tell a time long
/// past, which contradicts nothing and is never the one that counts.
#[test]
fn s2b_3_a_touch_of_another_clock_is_dropped_and_the_streams_own_start_tells_the_time() {
    // The frames' clock is 10 s ahead of the touch's: the phone slept, and one of the two went on.
    let slept = ms(10_000);
    let frame = |clock: &InputBridgePhoneClock, taken: Duration, ahead: Duration| {
        clock.frame_arrived(phone(taken + ahead), host(taken + ms(350)));
    };

    let clock = unknown();
    touched(&clock, ms(1_000), ms(10));
    clock.stream_started(host(ms(2_000)));
    frame(&clock, ms(2_500), Duration::ZERO);
    assert_eq!(
        told(&clock, phone(ms(2_500))),
        Some(ms(2_490) - ns(149_000))
    );
    assert!(!clock.take_disagreed(), "one clock");

    let own = |taken: Duration| ms(2_000) + (taken - ms(2_500)) - (taken - ms(2_500)) / 10_000;
    let clock = unknown();
    touched(&clock, ms(1_000), ms(10));
    clock.stream_started(host(ms(2_000)));
    frame(&clock, ms(2_500), slept);
    assert_eq!(told(&clock, phone(ms(2_500) + slept)), Some(ms(2_000)));
    assert!(clock.take_disagreed());
    assert!(!clock.take_disagreed(), "said once");
    touched(&clock, ms(3_000), ms(10));
    frame(&clock, ms(3_200), slept);
    assert_eq!(
        told(&clock, phone(ms(3_200) + slept)),
        Some(own(ms(3_200))),
        "no touch is taken while the stream runs"
    );
    assert!(!clock.take_disagreed());

    clock.stream_started(host(ms(20_000)));
    frame(&clock, ms(20_500), slept);
    assert!(!clock.take_disagreed(), "no touch answered yet");
    touched(&clock, ms(21_000), ms(10));
    assert!(clock.take_disagreed(), "against a frame that came before");
    assert_eq!(told(&clock, phone(ms(20_500) + slept)), Some(ms(20_000)));

    let clock = unknown();
    touched(&clock, ms(1_000), ms(10));
    clock.stream_started(host(ms(40_000)));
    let restarted = nanos(ms(7_000));
    clock.frame_arrived(restarted, host(ms(40_850)));
    assert_eq!(told(&clock, restarted), Some(ms(40_000)));
    assert!(!clock.take_disagreed());
}

const fn ns(nanos: u64) -> Duration {
    Duration::from_nanos(nanos)
}

/// `sample` with its members of the phone's time under names nobody reads.
fn untimed(sample: &str) -> String {
    sample
        .replace("\"now_ns\"", "\"neutral_now\"")
        .replace("\"kernel_dispatch_completed_ns\"", "\"neutral_completed\"")
}

/// Through a touch session: the phone's time is read of the ping's `now_ns` and of the down's, the
/// move's and the up's `kernel_dispatch_completed_ns`, each with the host's time read before its
/// own request was written (one second after the last here). An answer without one, or with one the
/// Runtime cannot read, is as good: the gesture is done, and there is only no sample of it.
#[test]
fn s2b_4_the_touchs_answers_tell_the_phones_time_and_one_without_it_is_as_good() {
    let swipe = InputBridgeGesture::Swipe {
        from: (300, 540),
        to: (800, 540),
        duration_ms: 16,
    };
    let (ping, down, moved, up) = (
        435_200_123_456,
        435_120_290_000,
        435_136_240_000,
        435_160_250_000,
    );
    for (timed, at, asked) in [
        ([true, true, true, true], up, Some(5)),
        ([true, true, true, false], moved, Some(4)),
        ([true, true, false, false], down, Some(3)),
        ([true, false, false, false], ping, Some(1)),
        ([false, false, false, false], up, None),
    ] {
        let answered = |timed: bool, sample: &str| {
            if timed {
                Reply::done(sample)
            } else {
                Reply::done(&untimed(sample))
            }
        };
        let launcher = ScriptedLauncher::with(vec![Script {
            replies: vec![
                answered(timed[0], samples::PONG),
                Reply::done(samples::SCREEN),
                answered(timed[1], samples::DOWN_DONE),
                answered(timed[2], samples::MOVE_DONE),
                answered(timed[3], samples::UP_DONE),
            ],
            ..Script::starting(Start::Hello {
                at: HELLO_AT,
                line: samples::HELLO.to_owned(),
            })
        }]);
        let reads = AtomicU64::new(0);
        let clock = Arc::new(InputBridgePhoneClock::on(Box::new(move || {
            host(Duration::from_secs(reads.fetch_add(1, Ordering::AcqRel)))
        })));
        let source = source(&launcher).with_clock(Arc::clone(&clock));
        let end = gesture_on(&source, FRAME, &swipe);
        assert_eq!(end.result, Ok(()), "{timed:?}");
        assert_eq!(
            told(&clock, at),
            asked.map(Duration::from_secs),
            "{timed:?}"
        );
    }

    let read = |line: &str| read_inputbridge_phone_time(line.as_bytes(), &InputBridgeRequest::Ping);
    assert_eq!(read(samples::PONG), Some(ping));
    assert_eq!(read(&untimed(samples::PONG)), None);
    assert_eq!(read(r#"{"now_ns":435200123456}"#), None);
    assert_eq!(read(r#"{"now_ns":"-1"}"#), None);
    assert_eq!(read("neutral"), None);
}
