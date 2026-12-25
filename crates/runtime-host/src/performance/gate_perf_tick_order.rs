// SPDX-License-Identifier: AGPL-3.0-only

//! PERF-TICK-ORDER (the coordinator's ruling; `contracts/performance-control.md`, "A tick's
//! time"), the monitor's half: a tick's time is never before the newest sample the monitor holds,
//! and records that two threads hand over in the other order than their times are all kept, the
//! later time deciding, with no clock ever stepping back. Every time is an explicit unix ms; no
//! clock is read.

use super::gate_503_perf_gate::{UnreadableProcesses, event, input, monitor_of};
use super::*;
use actingcommand_contract::IdentifierIssuer;

/// Two instances (fixtures: no handset registration).
const FIRST: &str = "fixture-instance";
const SECOND: &str = "fixture-second";

/// The tick's time is the clock's while no sample is later, else the newest system or pipeline
/// sample's; the controller's read at it takes that sample and does not fail.
#[test]
fn tick_order_2_a_ticks_time_is_never_before_the_newest_sample_the_monitor_holds() {
    let mut monitor = monitor_of(UnreadableProcesses);
    assert_eq!(monitor.tick_time(5_000), 5_000, "no sample yet");
    monitor.tick(10_000).expect("a host sample");
    assert_eq!(monitor.tick_time(9_999), 10_000, "the system sample");
    monitor
        .observe_pipeline_event(input(FIRST, 10_500, 200_000, true, false))
        .expect("a tap");
    assert_eq!(monitor.tick_time(10_499), 10_500, "the pipeline sample");
    assert_eq!(monitor.tick_time(12_000), 12_000, "the clock");

    let at = monitor.tick_time(10_499);
    let observation = monitor
        .control_observation(at)
        .expect("the controller's read")
        .expect("a fresh score");
    assert_eq!(observation.observed_at_unix_ms, 10_500);
    assert_eq!(observation.host_responsiveness_basis_points, Some(5_000));
}

/// Two instances' taps, the later one handed over first: the earlier one is not refused, it is
/// kept at the later one's time with its span as measured, and the controller reads its score.
#[test]
fn tick_order_3_a_record_handed_over_after_a_later_one_is_kept_at_the_later_time() {
    let mut monitor = monitor_of(UnreadableProcesses);
    for tap in [
        input(FIRST, 2_000, 50_000, true, false),
        input(SECOND, 1_999, 200_000, true, false),
        input(FIRST, 2_100, 60_000, true, false),
    ] {
        assert!(
            monitor
                .observe_pipeline_event(tap)
                .expect("a tap in any order")
                .is_empty()
        );
    }
    assert_eq!(
        monitor
            .pipeline_samples
            .iter()
            .map(|sample| {
                (
                    sample.instance_id.as_str(),
                    sample.observed_at_unix_ms,
                    sample.touch_response_us,
                )
            })
            .collect::<Vec<_>>(),
        vec![
            (FIRST, 2_000, Some(50_000)),
            (SECOND, 2_000, Some(200_000)),
            (FIRST, 2_100, Some(60_000)),
        ]
    );
    assert_eq!(
        monitor
            .control_observation(2_100)
            .expect("the controller's read")
            .expect("a fresh score")
            .host_responsiveness_basis_points,
        Some(5_000)
    );
}

/// A run's frame and an observer's frame of one instance, the later completion handed over first,
/// then two completions at one time: each frame is kept with its own latency, one that completes
/// no later than the instance's newest completion has no gap, and the next gap counts from the
/// newest completion.
#[test]
fn tick_order_4_frames_of_one_instance_completing_out_of_order_are_all_kept() {
    let identifiers = IdentifierIssuer::new().expect("identifiers");
    let mut monitor = monitor_of(UnreadableProcesses);
    let frames = [
        (800, 900),
        (1_050, 1_201),
        (1_000, 1_200),
        (1_300, 1_500),
        (1_350, 1_500),
    ]
    .map(|(requested, completed)| {
        (
            *identifiers.mint_frame_id().expect("frame").transport(),
            requested,
            completed,
        )
    });
    for (frame, requested, _) in frames {
        monitor
            .observe_pipeline_event(PipelineEventObservation {
                frame_id: Some(frame),
                ..event(EventType::CaptureRequested, FIRST, requested)
            })
            .expect("a capture request");
    }
    for (frame, _, completed) in frames {
        assert!(
            monitor
                .observe_pipeline_event(PipelineEventObservation {
                    frame_id: Some(frame),
                    ..event(EventType::CaptureCompleted, FIRST, completed)
                })
                .expect("a completion in any order")
                .is_empty()
        );
    }
    assert_eq!(
        monitor
            .pipeline_samples
            .iter()
            .map(|sample| {
                (
                    sample.observed_at_unix_ms,
                    sample.frame_gap_ms,
                    sample.capture_latency_ms,
                )
            })
            .collect::<Vec<_>>(),
        vec![
            (900, None, Some(100)),
            (1_201, Some(301), Some(151)),
            (1_201, None, Some(200)),
            (1_500, Some(299), Some(200)),
            (1_500, None, Some(150)),
        ]
    );
}
