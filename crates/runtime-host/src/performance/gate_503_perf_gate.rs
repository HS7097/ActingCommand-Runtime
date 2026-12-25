// SPDX-License-Identifier: AGPL-3.0-only

//! #503 PERF-GATE (0.12.133; the coordinator's rulings of 12-05), the monitor's and the
//! controller's half. Only the host's own work scores host responsiveness: a recognition on any
//! instance, and a tap's touch response and a frame's acquisition on an instance that is no
//! handset; a gesture's touch response, a handset's spans and every effect latency stay in the
//! samples, the context and the summary and score nothing. A fresh host sample with no fresh
//! score is an observation whether or not its process metrics could be read: it targets Normal,
//! counts as a recovery sample also while work runs, carries no evidence it does not have, and
//! starts a run of low scores again. The newest pipeline sample is recent for 60 000 ms. Every
//! time is an explicit unix ms; host samples are scripted at the times the monitor asks for, and
//! no clock is read.

use super::*;
use crate::performance_control::{
    PerformanceBalanceController, PerformanceControlConfig, PerformanceControlWorkload,
};
use actingcommand_contract::{IdentifierIssuer, PerformanceControlReason};
use actingcommand_host_metrics::ProcessMetricCoverage;
use actingcommand_policy::LoadProfile;

/// An emulator instance (a fixture: no handset registration).
const EMULATOR: &str = "fixture-instance";
/// A handset instance.
const HANDSET: &str = "fixture-handset";
/// The incident's fast tap on an emulator, in microseconds: within the 100 ms target.
const FAST_TAP_US: u64 = 81_019;

/// The incident's host samples: taken at the time the monitor asks for, their process metrics
/// unreadable, so the third-party pressure stays unknown.
pub(super) struct UnreadableProcesses;

impl HostSampler for UnreadableProcesses {
    fn sample(
        &mut self,
        observed_at_unix_ms: u64,
        _owned_processes: &BTreeMap<u32, String>,
        _top_process_count: usize,
        _thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, Code> {
        Ok(HostSample {
            observed_at_unix_ms,
            cpu_total_basis_points: 2_000,
            cpu_per_core_basis_points: vec![2_000],
            ram_used_basis_points: 4_000,
            disk_queue_depth_milli: Some(500),
            disk_latency_micros: Some(1_000),
            gpu_basis_points: None,
            foreground: None,
            owned_processes: Vec::new(),
            third_party_high_load: Vec::new(),
            process_coverage: ProcessMetricCoverage {
                enumerated_processes: 100,
                sampled_processes: 1,
                audited_protected_processes_excluded: 0,
                unconfirmed_access_denied_processes: 99,
                unexpectedly_inaccessible_processes: 0,
                readable_basis_points: 100,
            },
            unavailable_metrics: vec![
                HostMetric::Gpu,
                HostMetric::ForegroundProcess,
                HostMetric::ProcessCpu,
                HostMetric::ProcessRam,
                HostMetric::ProcessIo,
            ],
        })
    }
}

/// A sampler no test here asks: its monitor takes no tick.
struct NoSample;

impl HostSampler for NoSample {
    fn sample(
        &mut self,
        _observed_at_unix_ms: u64,
        _owned_processes: &BTreeMap<u32, String>,
        _top_process_count: usize,
        _thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, Code> {
        unreachable!("the monitor takes no host sample")
    }
}

pub(super) fn monitor_of(sampler: impl HostSampler + 'static) -> PerformanceMonitor {
    PerformanceMonitor::enabled(PerformanceMonitorConfig::default(), Ok(Box::new(sampler)))
        .expect("monitor")
}

/// The controller with its own hysteresis: two samples a level up, three down, a 4 s cooldown.
fn controller() -> PerformanceBalanceController {
    PerformanceBalanceController::new(PerformanceControlConfig::default()).expect("controller")
}

fn level(controller: &PerformanceBalanceController) -> PerformanceControlLevel {
    controller.directive(EMULATOR).expect("directive").level
}

/// A pipeline event of `instance_id` at `observed_at_unix_ms` with nothing else.
pub(super) fn event(
    event_type: EventType,
    instance_id: &str,
    observed_at_unix_ms: u64,
) -> PipelineEventObservation {
    PipelineEventObservation {
        event_type,
        instance_id: instance_id.to_owned(),
        observed_at_unix_ms,
        frame_id: None,
        recognition_id: None,
        action_id: None,
        touch_response_us: None,
        capture_acquire_us: None,
        tap: false,
        handset: false,
    }
}

/// An `input.committed` whose touch response took `touch_response_us`: a tap's or a gesture's,
/// on a handset or not.
pub(super) fn input(
    instance_id: &str,
    observed_at_unix_ms: u64,
    touch_response_us: u64,
    tap: bool,
    handset: bool,
) -> PipelineEventObservation {
    PipelineEventObservation {
        touch_response_us: Some(touch_response_us),
        tap,
        handset,
        ..event(EventType::InputCommitted, instance_id, observed_at_unix_ms)
    }
}

fn scored(observed_at_unix_ms: u64, basis_points: u16) -> PerformanceControlObservation {
    PerformanceControlObservation {
        observed_at_unix_ms,
        host_responsiveness_basis_points: Some(basis_points),
        third_party_pressure_basis_points: None,
        foreground_fullscreen: false,
    }
}

/// Ruling 1, scenario one: on an emulator instance a list scan swipes every tick (1 041 466,
/// 1 044 781 and 624 001 us, the incident's) between taps of 81 019 us. For twenty ticks the
/// controller reads the tap's full score alone, stays at Normal and records no transition; the
/// swipes stay in the samples, the longest the context's touch maximum.
#[test]
fn perf_gate_1_an_emulators_swipes_between_fast_taps_keep_normal_for_twenty_ticks() {
    let mut monitor = monitor_of(UnreadableProcesses);
    let mut controller = controller();
    let mut transitions = Vec::new();
    let mut at = 0;
    for swipe in [1_041_466, 1_044_781, 624_001].into_iter().cycle().take(20) {
        at += 2_000;
        monitor
            .observe_pipeline_event(input(EMULATOR, at - 1_500, swipe, false, false))
            .expect("a swipe");
        monitor
            .observe_pipeline_event(input(EMULATOR, at - 500, FAST_TAP_US, true, false))
            .expect("a tap");
        monitor.tick(at).expect("a host sample");
        let observation = monitor
            .control_observation(at)
            .expect("the controller's read")
            .expect("a fresh observation");
        assert_eq!(
            observation.host_responsiveness_basis_points,
            Some(10_000),
            "at {at}"
        );
        transitions.extend(
            controller
                .observe(observation, &[])
                .expect("the controller"),
        );
        assert_eq!(
            level(&controller),
            PerformanceControlLevel::Normal,
            "at {at}"
        );
    }
    assert_eq!(at, 40_000);
    assert!(transitions.is_empty(), "{transitions:?}");
    assert_eq!(
        monitor
            .context(EMULATOR, at)
            .expect("the context")
            .max_touch_response_us,
        Some(1_044_781)
    );
}

/// Ruling 4, scenario two: on an emulator instance a tap of 1 041 466 us still scores 960 and
/// raises the level, two samples a level, with its score as the evidence.
#[test]
fn perf_gate_2_an_emulators_tap_of_1_041_466_us_scores_960_and_still_escalates() {
    let mut monitor = monitor_of(NoSample);
    let mut controller = controller();
    let mut transitions = Vec::new();
    for at in [1_000, 3_000] {
        monitor
            .observe_pipeline_event(input(EMULATOR, at, 1_041_466, true, false))
            .expect("a slow tap");
        let observation = monitor
            .control_observation(at)
            .expect("the controller's read")
            .expect("a fresh score");
        assert_eq!(observation.host_responsiveness_basis_points, Some(960));
        transitions.extend(
            controller
                .observe(observation, &[])
                .expect("the controller"),
        );
    }
    assert_eq!(transitions.len(), 1, "{transitions:?}");
    assert_eq!(
        transitions[0].level,
        PerformanceControlLevel::DispatchPaused
    );
    assert_eq!(
        transitions[0].reason,
        PerformanceControlReason::ResponsivenessPressure
    );
    assert_eq!(transitions[0].host_responsiveness_basis_points, Some(960));
}

/// Ruling 2, scenario three: on a handset a tap of 1 258 038 us and a frame acquired in
/// 404 257 us score nothing, tick after tick, and raise nothing; both stay in the context. Its
/// recognition of 3 400 ms still scores 2 941.
#[test]
fn perf_gate_3_a_handsets_tap_and_acquisition_score_nothing_and_its_recognition_scores() {
    let identifiers = IdentifierIssuer::new().expect("identifiers");
    let mut monitor = monitor_of(UnreadableProcesses);
    let mut controller = controller();
    let mut transitions = Vec::new();
    for at in [2_000, 4_000] {
        let frame = *identifiers.mint_frame_id().expect("frame").transport();
        monitor
            .observe_pipeline_event(input(HANDSET, at - 1_000, 1_258_038, true, true))
            .expect("the handset's tap");
        monitor
            .observe_pipeline_event(PipelineEventObservation {
                frame_id: Some(frame),
                ..event(EventType::CaptureRequested, HANDSET, at - 900)
            })
            .expect("a capture request");
        monitor
            .observe_pipeline_event(PipelineEventObservation {
                frame_id: Some(frame),
                capture_acquire_us: Some(404_257),
                handset: true,
                ..event(EventType::CaptureCompleted, HANDSET, at - 490)
            })
            .expect("the handset's frame");
        monitor.tick(at).expect("a host sample");
        let observation = monitor
            .control_observation(at)
            .expect("the controller's read")
            .expect("a fresh host sample");
        assert_eq!(
            observation.host_responsiveness_basis_points, None,
            "at {at}"
        );
        transitions.extend(
            controller
                .observe(observation, &[])
                .expect("the controller"),
        );
    }
    assert!(transitions.is_empty(), "{transitions:?}");
    assert_eq!(level(&controller), PerformanceControlLevel::Normal);

    let frame = *identifiers.mint_frame_id().expect("frame").transport();
    let recognition = *identifiers
        .mint_recognition_id()
        .expect("recognition")
        .transport();
    monitor
        .observe_pipeline_event(PipelineEventObservation {
            frame_id: Some(frame),
            recognition_id: Some(recognition),
            ..event(EventType::RecognitionRequested, HANDSET, 4_500)
        })
        .expect("a recognition request");
    monitor
        .observe_pipeline_event(PipelineEventObservation {
            frame_id: Some(frame),
            recognition_id: Some(recognition),
            handset: true,
            ..event(EventType::RecognitionCompleted, HANDSET, 7_900)
        })
        .expect("the handset's recognition");
    monitor.tick(8_000).expect("a host sample");
    assert_eq!(
        monitor
            .control_observation(8_000)
            .expect("the controller's read")
            .expect("a fresh observation")
            .host_responsiveness_basis_points,
        Some(2_941)
    );
    let context = monitor.context(HANDSET, 8_000).expect("the context");
    assert_eq!(context.max_touch_response_us, Some(1_258_038));
    assert_eq!(context.max_capture_acquire_us, Some(404_257));
}

/// Ruling 3, scenario four: an input whose effect came 29 595 ms after its intent (a game's
/// loading or its battle) is the summary's effect maximum and scores nothing: two of them raise
/// no level.
#[test]
fn perf_gate_4_an_effect_of_29_595_ms_is_the_summarys_maximum_and_scores_nothing() {
    let identifiers = IdentifierIssuer::new().expect("identifiers");
    let mut monitor = monitor_of(UnreadableProcesses);
    let mut controller = controller();
    let effects = [1_000, 3_000].map(|at| {
        (
            *identifiers.mint_action_id().expect("action").transport(),
            at,
        )
    });
    for (action, at) in effects {
        monitor
            .observe_pipeline_event(PipelineEventObservation {
                action_id: Some(action),
                ..event(EventType::TaskEffectIntent, EMULATOR, at)
            })
            .expect("an input's intent");
    }
    let mut summaries = Vec::new();
    let mut transitions = Vec::new();
    for (action, at) in effects {
        let completed = at + 29_595;
        monitor
            .observe_pipeline_event(PipelineEventObservation {
                action_id: Some(action),
                ..event(EventType::TaskEffectCompleted, EMULATOR, completed)
            })
            .expect("its effect");
        let tick_at = completed + 405;
        let tick = monitor.tick(tick_at).expect("a host sample");
        summaries.extend(tick.events.into_iter().filter_map(|event| match event {
            PerformanceSemanticEvent::Summary(data) => Some(data),
            _ => None,
        }));
        let observation = monitor
            .control_observation(tick_at)
            .expect("the controller's read")
            .expect("a fresh host sample");
        assert_eq!(
            observation.host_responsiveness_basis_points, None,
            "at {tick_at}"
        );
        transitions.extend(
            controller
                .observe(observation, &[])
                .expect("the controller"),
        );
    }
    assert!(transitions.is_empty(), "{transitions:?}");
    assert_eq!(level(&controller), PerformanceControlLevel::Normal);
    // The first tick's summary (the first is due at once) holds the span as its maximum.
    let [summary] = &summaries[..] else {
        panic!("one summary: {summaries:?}");
    };
    assert_eq!(summary.context.max_action_effect_latency_ms, Some(29_595));
    assert_eq!(
        monitor
            .context(EMULATOR, 33_000)
            .expect("the context")
            .max_action_effect_latency_ms,
        Some(29_595)
    );
}

/// Rulings 7 and 8, scenario five: at ShutdownRequested, with work running on the instance, every
/// tick a fresh host sample whose process metrics could not be read and no score: each is a
/// recovery sample, three a level after the 4 s cooldown, one level a transition, back to Normal.
/// Every recovery event carries neither a responsiveness nor a pressure value.
#[test]
fn perf_gate_5_unreadable_samples_without_a_score_bring_shutdown_back_to_normal_while_work_runs() {
    let mut controller = controller();
    let workloads = [PerformanceControlWorkload {
        instance_id: EMULATOR.to_owned(),
        load_profile: LoadProfile::Heavy,
        arbitration: None,
    }];
    // The incident's rise: twelve samples scored 960, 2 s apart, two a level.
    for at in (0..12).map(|index| 1_000 + index * 2_000) {
        controller
            .observe(scored(at, 960), &workloads)
            .expect("a low score");
    }
    assert_eq!(
        level(&controller),
        PerformanceControlLevel::ShutdownRequested
    );

    let mut monitor = monitor_of(UnreadableProcesses);
    let mut recovery = Vec::new();
    for at in (0..18).map(|index| 25_000 + index * 2_000) {
        monitor.tick(at).expect("a host sample");
        let observation = monitor
            .control_observation(at)
            .expect("the controller's read")
            .expect("a fresh host sample");
        assert_eq!(
            (
                observation.host_responsiveness_basis_points,
                observation.third_party_pressure_basis_points
            ),
            (None, None),
            "at {at}"
        );
        recovery.extend(
            controller
                .observe(observation, &workloads)
                .expect("a sample without a score"),
        );
    }
    let global = recovery
        .iter()
        .filter(|event| event.instance_id.is_none())
        .map(|event| (event.observed_at_unix_ms, event.level))
        .collect::<Vec<_>>();
    assert_eq!(
        global,
        vec![
            (29_000, PerformanceControlLevel::Suspended),
            (35_000, PerformanceControlLevel::QosReduced),
            (41_000, PerformanceControlLevel::YieldRequested),
            (47_000, PerformanceControlLevel::Throttled),
            (53_000, PerformanceControlLevel::DispatchPaused),
            (59_000, PerformanceControlLevel::Normal),
        ]
    );
    for event in &recovery {
        assert!(event.recovery, "{event:?}");
        assert_eq!(event.reason, PerformanceControlReason::Recovery);
        assert_eq!(event.host_responsiveness_basis_points, None, "{event:?}");
        assert_eq!(event.third_party_pressure_basis_points, None, "{event:?}");
    }
    assert_eq!(level(&controller), PerformanceControlLevel::Normal);
}

/// Ruling 9: a sample without a score between two low ones starts the escalation count again,
/// so a level is raised only by two low samples in a row.
#[test]
fn perf_gate_9_a_sample_without_a_score_between_low_scores_starts_the_count_again() {
    let mut controller = controller();
    let unscored = PerformanceControlObservation {
        host_responsiveness_basis_points: None,
        ..scored(3_000, 960)
    };
    let mut transitions = Vec::new();
    for observation in [
        scored(1_000, 960),
        unscored,
        scored(5_000, 960),
        scored(7_000, 960),
    ] {
        let at = observation.observed_at_unix_ms;
        transitions.push((at, controller.observe(observation, &[]).expect("a sample")));
    }
    let raised = transitions
        .iter()
        .filter(|(_, events)| !events.is_empty())
        .map(|(at, events)| (*at, events.len(), events[0].level))
        .collect::<Vec<_>>();
    assert_eq!(
        raised,
        vec![(7_000, 1, PerformanceControlLevel::DispatchPaused)]
    );
}

/// Ruling 10, scenario six (the monitor's half): the newest pipeline sample, whatever it
/// measured, keeps the pipeline recent for 60 000 ms after it, and fresh for the control
/// freshness window (two sampling periods of 2 s).
#[test]
fn perf_gate_6_the_newest_pipeline_sample_is_recent_for_60_000_ms() {
    let mut monitor = monitor_of(NoSample);
    assert_eq!(
        monitor.pipeline_activity(1_000).expect("no sample yet"),
        PipelineActivity {
            quiet: true,
            recent: false,
        }
    );
    monitor
        .record_pipeline_signal(
            PipelinePerformanceSignal::new(EMULATOR, 10_000, 100).expect("a frame's cadence"),
        )
        .expect("the pipeline sample");
    for (at, quiet, recent) in [
        (10_000, false, true),
        (14_000, false, true),
        (14_001, true, true),
        (70_000, true, true),
        (70_001, true, false),
    ] {
        assert_eq!(
            monitor.pipeline_activity(at).expect("the activity"),
            PipelineActivity { quiet, recent },
            "at {at}"
        );
    }
}
