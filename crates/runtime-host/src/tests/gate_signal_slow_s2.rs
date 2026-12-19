// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.179 (`actingd-config` 60; `contracts/performance-control.md`, "Responsiveness input"
// and "Slow judgment"): a signal the slow judgment holds slow on an emulator instance scores no
// host responsiveness for the controller until it recovers; every other span scores as before.
//
// A bench drives the performance monitor and the controller as the host's performance tick does,
// on a fake clock. Every 2 000 ms the instances hand over what they did since the last tick (the
// emulator instance A a tap and a frame, the emulator instance B a tap, and A a recognition when a
// case asks for one) and the host timer probe one oversleep; then the shadow measurement
// evaluates, the monitor takes a calm host sample at the tick's time, and the controller reads its
// observation (two samples a level up, three down, a 4 s cooldown, no workload). Every expected
// value follows the shipped defaults. A tap scores 10 000 at 60 000 us and 1 000 at 1 000 000 us, a
// frame 10 000 at 12 000 us and 4 166 at 600 000 us, a recognition 2 941 at 3 400 ms. The slow
// judgment's window holds 16 samples, its median the 8th smallest, its limit for taps 300 000 us;
// its sustain is 600 000 ms, its recovery 120 000 ms. 150 quick ticks come first (to P); from P on
// A's taps are slow, so the window at P + 18 000 is the first slow one (9 slow, 7 quick) and the
// judgment comes at JUDGED, P + 618 000. Meanwhile A's taps raise the controller one level every
// 4 000 ms, from P + 4 000 to ShutdownRequested at P + 24 000; once they score nothing it comes
// down one level every 6 000 ms, from JUDGED + 4 000 to Normal at JUDGED + 34 000.

use crate::codes::ProbeKind;
use crate::performance::{
    PacingBackendRole, PacingSample, PacingSampleSource, PerformanceMonitor,
    PerformanceMonitorConfig, PerformanceSemanticEvent, PipelineEventObservation,
};
use crate::performance_control::{PerformanceBalanceController, PerformanceControlConfig};
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    EventType, IdentifierIssuer, PerformanceControlEventData, PerformanceControlLevel,
    PerformanceControlReason,
};
use actingcommand_host_metrics::{
    HostMetric, HostSample, HostSampler, ProcessLoadThresholds, ProcessMetricCoverage,
};
use actingcommand_runtime_config::EffectiveConfig;
use actingcommand_runtime_config::performance::PerformanceMeasurement;
use std::collections::BTreeMap;

const T0: u64 = 1_760_000_000_000;
/// The emulator instance whose taps turn slow.
const A: &str = "neutral.instance.a";
/// Another emulator instance, quick unless a case says otherwise.
const B: &str = "neutral.instance.b";
/// The backend word every open of both instances names.
const BACKEND: &str = "nemu_ipc";
const TICK_MS: u64 = 2_000;
/// The quick ticks that teach the baselines.
const QUICK_TICKS: u64 = 150;
/// The end of the quick ticks.
const P: u64 = T0 + QUICK_TICKS * TICK_MS;
const QUICK_TAP_US: u64 = 60_000;
const SLOW_TAP_US: u64 = 1_000_000;
const QUICK_FRAME_US: u64 = 12_000;
const SLOW_FRAME_US: u64 = 600_000;
const SLOW_RECOGNITION_MS: u64 = 3_400;
const CALM_TIMER_US: u64 = 16_000;
const SLOW_TIMER_US: u64 = 100_000;
/// The judgment of A's taps: `slow.sustain_ms` after the first slow window, P + 18 000.
const JUDGED: u64 = P + 618_000;
/// The controller back at Normal once A's taps score nothing.
const NORMAL_AGAIN: u64 = JUDGED + 34_000;
/// The score of every quick span.
const FULL_BP: u16 = 10_000;
/// The score of a tap of 1 000 000 us.
const SLOW_TAP_BP: u16 = 1_000;

/// The rise A's slow taps make before the judgment: one level every 4 000 ms.
const RISE: [(u64, PerformanceControlLevel); 6] = [
    (P + 4_000, PerformanceControlLevel::DispatchPaused),
    (P + 8_000, PerformanceControlLevel::Throttled),
    (P + 12_000, PerformanceControlLevel::YieldRequested),
    (P + 16_000, PerformanceControlLevel::QosReduced),
    (P + 20_000, PerformanceControlLevel::Suspended),
    (P + 24_000, PerformanceControlLevel::ShutdownRequested),
];

/// The way back once A's taps score nothing: one level every 6 000 ms.
const FALL: [(u64, PerformanceControlLevel); 6] = [
    (JUDGED + 4_000, PerformanceControlLevel::Suspended),
    (JUDGED + 10_000, PerformanceControlLevel::QosReduced),
    (JUDGED + 16_000, PerformanceControlLevel::YieldRequested),
    (JUDGED + 22_000, PerformanceControlLevel::Throttled),
    (JUDGED + 28_000, PerformanceControlLevel::DispatchPaused),
    (NORMAL_AGAIN, PerformanceControlLevel::Normal),
];

/// What the instances and the host probe hand over at one tick.
#[derive(Debug, Clone, Copy)]
struct Step {
    a_tap_us: u64,
    b_tap_us: u64,
    a_frame_us: u64,
    /// A's recognition, from its request to the tick.
    a_recognition_ms: Option<u64>,
    timer_us: u64,
}

const QUICK: Step = Step {
    a_tap_us: QUICK_TAP_US,
    b_tap_us: QUICK_TAP_US,
    a_frame_us: QUICK_FRAME_US,
    a_recognition_ms: None,
    timer_us: CALM_TIMER_US,
};
const SLOW: Step = Step {
    a_tap_us: SLOW_TAP_US,
    ..QUICK
};

fn settings() -> PerformanceMeasurement {
    EffectiveConfig::default()
        .performance_measurement()
        .expect("the shipped performance section")
}

/// The host's samples: calm, taken at the time the monitor asks for, every process readable.
struct CalmHost;

impl HostSampler for CalmHost {
    fn sample(
        &mut self,
        observed_at_unix_ms: u64,
        _owned_processes: &BTreeMap<u32, String>,
        _top_process_count: usize,
        _thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, Code> {
        Ok(HostSample {
            observed_at_unix_ms,
            cpu_total_basis_points: 1_000,
            cpu_per_core_basis_points: vec![1_000],
            ram_used_basis_points: 4_000,
            disk_queue_depth_milli: Some(500),
            disk_latency_micros: Some(1_000),
            gpu_basis_points: None,
            foreground: None,
            owned_processes: Vec::new(),
            third_party_high_load: Vec::new(),
            process_coverage: ProcessMetricCoverage {
                enumerated_processes: 1,
                sampled_processes: 1,
                audited_protected_processes_excluded: 0,
                unconfirmed_access_denied_processes: 0,
                unexpectedly_inaccessible_processes: 0,
                readable_basis_points: 10_000,
            },
            unavailable_metrics: vec![HostMetric::Gpu, HostMetric::ForegroundProcess],
        })
    }
}

/// A pipeline event of `instance_id` at `observed_at_unix_ms` with nothing else.
fn event(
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

/// The monitor with A and B registered and their backends named, and the controller.
struct Bench {
    monitor: PerformanceMonitor,
    controller: PerformanceBalanceController,
    settings: PerformanceMeasurement,
    instances: Vec<String>,
    /// A is a handset (else an emulator, as B always is).
    a_handset: bool,
    identifiers: IdentifierIssuer,
    now: u64,
    /// Each tick's observation: its time and its responsiveness score.
    scores: Vec<(u64, Option<u16>)>,
    /// Every transition of the controller.
    transitions: Vec<PerformanceControlEventData>,
    /// Every record of the slow judgment: its tick, its code and its signal.
    records: Vec<(u64, String, String)>,
    /// The touch maximum of the latest summary.
    summary_touch_max: Option<u64>,
}

impl Bench {
    fn new(settings: PerformanceMeasurement, a_handset: bool) -> Self {
        let mut monitor = PerformanceMonitor::enabled(
            PerformanceMonitorConfig::default(),
            Ok(Box::new(CalmHost)),
        )
        .expect("the monitor");
        for (alias, emulator) in [(A, !a_handset), (B, true)] {
            monitor.note_pacing_backend(alias, PacingBackendRole::Touch, BACKEND);
            monitor.note_pacing_backend(alias, PacingBackendRole::Capture, BACKEND);
            monitor.note_pacing_emulator(alias, emulator);
        }
        Self {
            monitor,
            controller: PerformanceBalanceController::new(PerformanceControlConfig::default())
                .expect("the controller"),
            settings,
            instances: vec![A.to_owned(), B.to_owned()],
            a_handset,
            identifiers: IdentifierIssuer::new().expect("identifiers"),
            now: T0,
            scores: Vec::new(),
            transitions: Vec::new(),
            records: Vec::new(),
            summary_touch_max: None,
        }
    }

    /// A tap of `alias` at this tick that took `value_us`: the shadow's sample and the pipeline's.
    fn tap(&mut self, alias: &str, handset: bool, value_us: u64) {
        let at = self.now;
        self.monitor.record_pacing_sample(PacingSample {
            observed_at_unix_ms: at,
            source: PacingSampleSource::TouchResponse {
                instance_alias: alias.to_owned(),
                tap: true,
            },
            value_us,
        });
        self.monitor
            .observe_pipeline_event(PipelineEventObservation {
                touch_response_us: Some(value_us),
                tap: true,
                handset,
                ..event(EventType::InputCommitted, alias, at)
            })
            .expect("a tap");
    }

    /// A frame of A at this tick, acquired in `value_us`.
    fn frame(&mut self, value_us: u64) {
        let at = self.now;
        let frame = *self
            .identifiers
            .mint_frame_id()
            .expect("a frame")
            .transport();
        self.monitor.record_pacing_sample(PacingSample {
            observed_at_unix_ms: at,
            source: PacingSampleSource::CaptureAcquire {
                instance_alias: A.to_owned(),
            },
            value_us,
        });
        self.monitor
            .observe_pipeline_event(PipelineEventObservation {
                frame_id: Some(frame),
                ..event(EventType::CaptureRequested, A, at - 50)
            })
            .expect("a capture request");
        self.monitor
            .observe_pipeline_event(PipelineEventObservation {
                frame_id: Some(frame),
                capture_acquire_us: Some(value_us),
                handset: self.a_handset,
                ..event(EventType::CaptureCompleted, A, at)
            })
            .expect("a frame");
    }

    /// A recognition of A that ends at this tick, `latency_ms` after its request.
    fn recognition(&mut self, latency_ms: u64) {
        let at = self.now;
        let frame = *self
            .identifiers
            .mint_frame_id()
            .expect("a frame")
            .transport();
        let recognition = *self
            .identifiers
            .mint_recognition_id()
            .expect("a recognition")
            .transport();
        self.monitor
            .observe_pipeline_event(PipelineEventObservation {
                frame_id: Some(frame),
                recognition_id: Some(recognition),
                ..event(EventType::RecognitionRequested, A, at - latency_ms)
            })
            .expect("a recognition request");
        self.monitor
            .observe_pipeline_event(PipelineEventObservation {
                frame_id: Some(frame),
                recognition_id: Some(recognition),
                handset: self.a_handset,
                ..event(EventType::RecognitionCompleted, A, at)
            })
            .expect("a recognition");
    }

    /// One tick of `step`, 2 000 ms after the last, in the order of the host's performance tick:
    /// the shadow's evaluation, the host sample, the controller's read and its step.
    fn tick(&mut self, step: Step) {
        self.now += TICK_MS;
        self.tap(A, self.a_handset, step.a_tap_us);
        self.tap(B, false, step.b_tap_us);
        self.frame(step.a_frame_us);
        if let Some(latency_ms) = step.a_recognition_ms {
            self.recognition(latency_ms);
        }
        self.monitor.record_pacing_sample(PacingSample {
            observed_at_unix_ms: self.now,
            source: PacingSampleSource::Probe(ProbeKind::Timer),
            value_us: step.timer_us,
        });
        self.monitor
            .evaluate_pacing(self.now, &self.settings, &self.instances)
            .expect("the shadow's evaluation");
        for event in self.monitor.tick(self.now).expect("a host sample").events {
            if let PerformanceSemanticEvent::Summary(data) = event {
                self.summary_touch_max = data.context.max_touch_response_us;
            }
        }
        for record in self.monitor.take_slow_records() {
            assert_eq!(record.instance_alias, A, "{:?}", record.outcome);
            let outcome = serde_json::to_value(record.outcome).expect("the record's outcome");
            self.records.push((
                self.now,
                outcome["code"].as_str().unwrap_or_default().to_owned(),
                outcome["values"]["signal_kind"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            ));
        }
        let observation = self
            .monitor
            .control_observation(self.now)
            .expect("the controller's read")
            .expect("a fresh host sample");
        self.scores
            .push((self.now, observation.host_responsiveness_basis_points));
        self.transitions.extend(
            self.controller
                .observe(observation, &[])
                .expect("the controller"),
        );
    }

    fn run(&mut self, ticks: u64, step: Step) {
        for _ in 0..ticks {
            self.tick(step);
        }
    }

    fn run_until(&mut self, end: u64, step: Step) {
        while self.now < end {
            self.tick(step);
        }
    }

    /// The level now (no instance has its own).
    fn level(&self) -> PerformanceControlLevel {
        self.controller.directive(A).expect("the directive").level
    }

    /// Every transition as (time, level).
    fn levels(&self) -> Vec<(u64, PerformanceControlLevel)> {
        self.transitions
            .iter()
            .map(|event| (event.observed_at_unix_ms, event.level))
            .collect()
    }

    /// The score of the tick at `at`.
    fn score_at(&self, at: u64) -> Option<u16> {
        self.scores
            .iter()
            .find(|(tick, _)| *tick == at)
            .and_then(|(_, score)| *score)
    }

    /// The scores of the ticks from `from` on.
    fn scores_from(&self, from: u64) -> Vec<Option<u16>> {
        self.scores
            .iter()
            .filter(|(tick, _)| *tick >= from)
            .map(|(_, score)| *score)
            .collect()
    }

    /// The records of the slow judgment as (tick, code, signal).
    fn codes(&self) -> Vec<(u64, &str, &str)> {
        self.records
            .iter()
            .map(|(at, code, signal)| (*at, code.as_str(), signal.as_str()))
            .collect()
    }
}

/// The shipped defaults' bench after the quick ticks and A's slow taps up to NORMAL_AGAIN.
fn back_to_normal() -> Bench {
    let mut bench = Bench::new(settings(), false);
    bench.run(QUICK_TICKS, QUICK);
    bench.run_until(NORMAL_AGAIN, SLOW);
    assert_eq!(
        bench.codes(),
        vec![(JUDGED, "perf_signal_slow", "touch_response")]
    );
    assert_eq!(bench.levels(), [RISE, FALL].concat());
    bench
}

// t1: A's taps slow, B's taps, A's frames and the host probe quick. Before the judgment A's taps
// score and raise the controller as before, to ShutdownRequested; from the judgment's own tick
// they score nothing, the controller comes down to Normal and A's slow taps raise nothing more,
// also on through a confirmed emulator start and the perf_signal_slow_unresolved sustain after it.
// Their spans stay in A's context and in the summary's maximum.
#[test]
fn s2_t1_a_tap_judged_slow_scores_nothing_until_it_recovers() {
    let mut bench = Bench::new(settings(), false);
    bench.run(QUICK_TICKS, QUICK);
    assert_eq!(bench.now, P);
    assert!(bench.transitions.is_empty(), "{:?}", bench.transitions);
    assert_eq!(bench.scores_from(T0), vec![Some(FULL_BP); 150]);

    bench.run_until(JUDGED - TICK_MS, SLOW);
    assert!(bench.records.is_empty(), "{:?}", bench.records);
    assert_eq!(bench.levels(), RISE.to_vec());
    for event in &bench.transitions {
        assert_eq!(event.instance_id, None, "{event:?}");
        assert_eq!(
            event.reason,
            PerformanceControlReason::ResponsivenessPressure
        );
        assert_eq!(
            event.host_responsiveness_basis_points,
            Some(SLOW_TAP_BP),
            "{event:?}"
        );
    }
    assert_eq!(bench.scores_from(P + TICK_MS), vec![Some(SLOW_TAP_BP); 308]);

    bench.tick(SLOW);
    assert_eq!(bench.now, JUDGED);
    assert_eq!(
        bench.codes(),
        vec![(JUDGED, "perf_signal_slow", "touch_response")]
    );
    assert_eq!(bench.score_at(JUDGED), Some(FULL_BP));

    bench.run_until(JUDGED + 300_000, SLOW);
    assert_eq!(bench.levels(), [RISE, FALL].concat());
    for event in &bench.transitions[RISE.len()..] {
        assert_eq!(event.instance_id, None, "{event:?}");
        assert!(event.recovery, "{event:?}");
        assert_eq!(event.reason, PerformanceControlReason::Recovery);
        assert_eq!(
            event.host_responsiveness_basis_points,
            Some(FULL_BP),
            "{event:?}"
        );
    }
    assert_eq!(bench.level(), PerformanceControlLevel::Normal);
    assert_eq!(bench.scores_from(JUDGED), vec![Some(FULL_BP); 151]);
    assert_eq!(
        bench
            .monitor
            .context(A, bench.now)
            .expect("A's context")
            .max_touch_response_us,
        Some(SLOW_TAP_US)
    );
    assert_eq!(bench.summary_touch_max, Some(SLOW_TAP_US));

    // A's emulator started 1 000 ms after this tick; the first slow window after it is at
    // JUDGED + 306 000 (its first three taps), the unresolved record sustain after it.
    bench
        .monitor
        .note_pacing_emulator_started(A, bench.now + 1_000);
    bench.run_until(JUDGED + 960_000, SLOW);
    assert_eq!(
        bench.codes(),
        vec![
            (JUDGED, "perf_signal_slow", "touch_response"),
            (
                JUDGED + 906_000,
                "perf_signal_slow_unresolved",
                "touch_response"
            ),
        ]
    );
    assert_eq!(bench.levels(), [RISE, FALL].concat());
    assert_eq!(bench.scores_from(JUDGED), vec![Some(FULL_BP); 481]);
}

// t2: judged and back at Normal, A's taps quick from NORMAL_AGAIN: the window at NORMAL_AGAIN +
// 16 000 is the first normal one, so NORMAL_AGAIN + 136 000 is the recovery
// (perf_signal_recovered). From that tick on A's taps score again: slow from the next tick, they
// score 1 000 there and raise the controller one tick later.
#[test]
fn s2_t2_a_recovered_tap_scores_again() {
    let mut bench = back_to_normal();
    bench.run_until(NORMAL_AGAIN + 136_000, QUICK);
    assert_eq!(
        bench.codes(),
        vec![
            (JUDGED, "perf_signal_slow", "touch_response"),
            (
                NORMAL_AGAIN + 136_000,
                "perf_signal_recovered",
                "touch_response"
            ),
        ]
    );
    assert_eq!(bench.levels(), [RISE, FALL].concat());

    bench.run(2, SLOW);
    assert_eq!(bench.score_at(NORMAL_AGAIN + 138_000), Some(SLOW_TAP_BP));
    let raised = &bench.transitions[RISE.len() + FALL.len()..];
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(
        (
            raised[0].observed_at_unix_ms,
            raised[0].level,
            raised[0].reason,
            raised[0].host_responsiveness_basis_points,
        ),
        (
            NORMAL_AGAIN + 140_000,
            PerformanceControlLevel::DispatchPaused,
            PerformanceControlReason::ResponsivenessPressure,
            Some(SLOW_TAP_BP),
        )
    );
}

// t3: judged and back at Normal, A's taps still slow: every other span still scores with its own
// value and raises the controller two ticks later, at NORMAL_AGAIN + 4 000. A's frames at
// 600 000 us (4 166; only its taps were judged), A's recognition of 3 400 ms (2 941), B's taps at
// 1 000 000 us (1 000; another instance).
#[test]
fn s2_t3_every_other_span_still_scores_and_raises() {
    for (case, step, score) in [
        (
            "A's frames",
            Step {
                a_frame_us: SLOW_FRAME_US,
                ..SLOW
            },
            4_166,
        ),
        (
            "A's recognition",
            Step {
                a_recognition_ms: Some(SLOW_RECOGNITION_MS),
                ..SLOW
            },
            2_941,
        ),
        (
            "B's taps",
            Step {
                b_tap_us: SLOW_TAP_US,
                ..SLOW
            },
            SLOW_TAP_BP,
        ),
    ] {
        let mut bench = back_to_normal();
        bench.run(2, step);
        assert_eq!(
            bench.score_at(NORMAL_AGAIN + TICK_MS),
            Some(score),
            "{case}"
        );
        let raised = &bench.transitions[RISE.len() + FALL.len()..];
        assert_eq!(raised.len(), 1, "{case}: {raised:?}");
        assert_eq!(
            (
                raised[0].observed_at_unix_ms,
                raised[0].level,
                raised[0].reason,
                raised[0].host_responsiveness_basis_points,
            ),
            (
                NORMAL_AGAIN + 4_000,
                PerformanceControlLevel::DispatchPaused,
                PerformanceControlReason::ResponsivenessPressure,
                Some(score),
            ),
            "{case}"
        );
    }
}

// t4: the host's own probe slow too from P on (100 000 us): the slow judgment knows no slow
// window it may judge, records nothing, and A's slow taps raise the controller to
// ShutdownRequested as before and keep it there for twenty minutes, scoring 1 000 at every tick.
#[test]
fn s2_t4_a_slow_host_judges_nothing_and_raises_as_before() {
    let mut bench = Bench::new(settings(), false);
    bench.run(QUICK_TICKS, QUICK);
    bench.run(
        600,
        Step {
            timer_us: SLOW_TIMER_US,
            ..SLOW
        },
    );
    assert_eq!(bench.now, P + 1_200_000);
    assert!(bench.records.is_empty(), "{:?}", bench.records);
    assert_eq!(bench.levels(), RISE.to_vec());
    assert_eq!(bench.level(), PerformanceControlLevel::ShutdownRequested);
    assert_eq!(bench.scores_from(P + TICK_MS), vec![Some(SLOW_TAP_BP); 600]);
}

// t5: with `signals.touch_response.slow.exempt_host_score` false the judgment is made as before
// (perf_signal_slow at JUDGED), and the controller reads, tick by tick, the same scores and makes
// the same transitions as with no slow judgment of the taps at all (`slow.enabled` false): A's
// taps keep it at ShutdownRequested.
#[test]
fn s2_t5_the_switch_off_scores_every_tick_as_before() {
    let mut exempt_off = settings();
    exempt_off
        .responsiveness
        .touch_response_slow
        .exempt_host_score = false;
    let mut judgment_off = settings();
    judgment_off.responsiveness.touch_response_slow.enabled = false;
    let [switched_off, unjudged] = [exempt_off, judgment_off].map(|measured| {
        let mut bench = Bench::new(measured, false);
        bench.run(QUICK_TICKS, QUICK);
        bench.run_until(JUDGED + 300_000, SLOW);
        bench
    });
    assert_eq!(
        switched_off.codes(),
        vec![(JUDGED, "perf_signal_slow", "touch_response")]
    );
    assert!(unjudged.records.is_empty(), "{:?}", unjudged.records);
    assert_eq!(switched_off.scores, unjudged.scores);
    assert_eq!(switched_off.transitions, unjudged.transitions);
    assert_eq!(switched_off.levels(), RISE.to_vec());
    assert_eq!(
        switched_off.scores_from(JUDGED),
        vec![Some(SLOW_TAP_BP); 151]
    );
}

// t6: A a handset, whose taps and frames never score, its taps slow as in t1: nothing is judged,
// nothing is raised, and every tick scores B's quick tap, with the switch on as with it off.
#[test]
fn s2_t6_a_handset_is_not_affected() {
    let mut exempt_off = settings();
    exempt_off
        .responsiveness
        .touch_response_slow
        .exempt_host_score = false;
    for measured in [settings(), exempt_off] {
        let mut bench = Bench::new(measured, true);
        bench.run(QUICK_TICKS, QUICK);
        bench.run_until(JUDGED + 300_000, SLOW);
        assert!(bench.records.is_empty(), "{:?}", bench.records);
        assert!(bench.transitions.is_empty(), "{:?}", bench.transitions);
        assert_eq!(bench.scores_from(T0), vec![Some(FULL_BP); 609]);
    }
}
