// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.179 (`contracts/performance-control.md`, "Slow judgment"): the shadow measurement's
// slow judgment of an emulator instance's two signals, a tap's touch response and a frame's
// acquisition, each on its own. Every expected value follows the shipped defaults:
// `responsiveness.window_ms` 30 000 and `min_window_samples` 3; `signals.touch_response.slow.*`
// ratio 5 000, floor 300 000 us, the median, sustain 600 000 ms, recover 120 000 ms;
// `signals.capture_acquire.slow.*` the same with a floor of 400 000 us; the judgment's baseline
// learns as the pacing's does (50 samples, the median), from the samples of normal windows only.
//
// A bench drives one instance A through the shadow alone on a fake clock: an evaluation every
// 10 000 ms, and between two of them one sample of each kind it is given every 2 000 ms (the last
// at the evaluation's time), so a window holds 16 samples, its median the 8th smallest. The host
// timer probe's 16 000 us scores 10 000 (the host calm, stage S0); its 100 000 us scores 4 200.
// Thirty quick steps first (5 min, 150 samples) teach the baselines 60 000 us (taps) and
// 12 000 us (frames), so the limits are 300 000 us and 400 000 us. From P, the end of those
// steps, slow samples make the window at P + 10 000 normal (11 quick, 5 slow) and the one at
// P + 20 000 the first slow window (6 quick, 10 slow): the judgment comes at P + 620 000.

use super::*;
use crate::codes::ProbeKind;
use crate::performance::{PacingBackendRole, PacingSample, PacingSampleSource, PacingShadow};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{PerformanceMonitorHealth, PerformancePressureSeverity};
use actingcommand_runtime_config::EffectiveConfig;
use actingcommand_runtime_config::performance::PerformanceMeasurement;
use serde_json::{Value, json};

const T0: u64 = 1_760_000_000_000;
const A: &str = "neutral.instance.a";
/// The backend word both of A's opens name.
const BACKEND: &str = "nemu_ipc";
const STEP_MS: u64 = 10_000;
const SAMPLE_MS: u64 = 2_000;
/// The quick steps that teach the baselines.
const QUICK_STEPS: u64 = 30;
/// The end of the quick steps.
const P: u64 = T0 + QUICK_STEPS * STEP_MS;
const QUICK_TAP_US: u64 = 60_000;
const SLOW_TAP_US: u64 = 1_000_000;
const QUICK_FRAME_US: u64 = 12_000;
const SLOW_FRAME_US: u64 = 600_000;
const CALM_TIMER_US: u64 = 16_000;
const SLOW_TIMER_US: u64 = 100_000;
/// The first slow window after P, and the judgment `slow.sustain_ms` later.
const FIRST_SLOW: u64 = P + 20_000;
const JUDGED: u64 = FIRST_SLOW + 600_000;

/// The taps of one step.
#[derive(Debug, Clone, Copy)]
enum Taps {
    None,
    /// Every tap takes this long.
    Each(u64),
    /// Every tenth tap takes the second value, the others the first.
    OneInTen(u64, u64),
    /// Drags instead of taps, each taking this long.
    Drags(u64),
}

/// What one step hands the shadow, and the pressure its evaluation sees.
#[derive(Debug, Clone, Copy)]
struct Step {
    taps: Taps,
    frame_us: Option<u64>,
    timer_us: Option<u64>,
    pressure: Option<PerformancePressureSeverity>,
}

const QUICK: Step = Step {
    taps: Taps::Each(QUICK_TAP_US),
    frame_us: None,
    timer_us: Some(CALM_TIMER_US),
    pressure: None,
};
const SLOW: Step = Step {
    taps: Taps::Each(SLOW_TAP_US),
    ..QUICK
};
const IDLE: Step = Step {
    taps: Taps::None,
    ..QUICK
};

fn settings() -> PerformanceMeasurement {
    EffectiveConfig::default()
        .performance_measurement()
        .expect("the shipped performance section")
}

fn outcome_json(outcome: &Outcome) -> Value {
    serde_json::to_value(outcome).expect("outcome json")
}

/// One instance A on the fake clock, its two backends named, registered as an emulator or not.
struct Bench {
    shadow: PacingShadow,
    settings: PerformanceMeasurement,
    instances: Vec<String>,
    now: u64,
    taps: u64,
    /// Every record of the slow judgment, with the evaluation that made it.
    records: Vec<(u64, Value)>,
}

impl Bench {
    fn new() -> Self {
        Self::with(settings(), true)
    }

    fn with(settings: PerformanceMeasurement, emulator: bool) -> Self {
        let mut shadow = PacingShadow::default();
        shadow.note_backend(A, PacingBackendRole::Touch, BACKEND);
        shadow.note_backend(A, PacingBackendRole::Capture, BACKEND);
        shadow.note_emulator(A, emulator);
        let mut bench = Self {
            shadow,
            settings,
            instances: vec![A.to_owned()],
            now: T0,
            taps: 0,
            records: Vec::new(),
        };
        bench.evaluate(None);
        bench
    }

    fn evaluate(&mut self, pressure: Option<PerformancePressureSeverity>) {
        self.shadow
            .evaluate(self.now, &self.settings, &self.instances, pressure);
        for record in self.shadow.take_slow_records() {
            assert_eq!(record.instance_alias, A);
            self.records.push((self.now, outcome_json(&record.outcome)));
        }
    }

    fn record(&mut self, at: u64, source: PacingSampleSource, value_us: u64) {
        self.shadow.record(PacingSample {
            observed_at_unix_ms: at,
            source,
            value_us,
        });
    }

    fn touch(&mut self, at: u64, value_us: u64, tap: bool) {
        let source = PacingSampleSource::TouchResponse {
            instance_alias: A.to_owned(),
            tap,
        };
        self.record(at, source, value_us);
    }

    /// `steps` steps of `step`, each ending with its evaluation.
    fn run(&mut self, steps: u64, step: Step) {
        for _ in 0..steps {
            for offset in (SAMPLE_MS..=STEP_MS).step_by(2_000) {
                let at = self.now + offset;
                match step.taps {
                    Taps::None => {}
                    Taps::Each(value_us) => self.touch(at, value_us, true),
                    Taps::OneInTen(quick_us, slow_us) => {
                        self.taps += 1;
                        let value_us = if self.taps.is_multiple_of(10) {
                            slow_us
                        } else {
                            quick_us
                        };
                        self.touch(at, value_us, true);
                    }
                    Taps::Drags(value_us) => self.touch(at, value_us, false),
                }
                if let Some(value_us) = step.frame_us {
                    let source = PacingSampleSource::CaptureAcquire {
                        instance_alias: A.to_owned(),
                    };
                    self.record(at, source, value_us);
                }
                if let Some(value_us) = step.timer_us {
                    self.record(at, PacingSampleSource::Probe(ProbeKind::Timer), value_us);
                }
            }
            self.now += STEP_MS;
            self.evaluate(step.pressure);
        }
    }

    /// The records as (evaluation, code, signal).
    fn codes(&self) -> Vec<(u64, &str, &str)> {
        self.records
            .iter()
            .map(|(at, record)| {
                (
                    *at,
                    record["code"].as_str().unwrap_or_default(),
                    record["values"]["signal_kind"].as_str().unwrap_or_default(),
                )
            })
            .collect()
    }

    /// The status read's warnings of the slow judgment now, as (code, signal).
    fn warnings(&self) -> Vec<(String, String)> {
        let status = self.shadow.status(
            self.now,
            &self.settings,
            &self.instances,
            PerformanceMonitorHealth::Healthy,
        );
        status.validate().expect("a valid status");
        status
            .warnings
            .iter()
            .map(outcome_json)
            .filter(|warning| {
                warning["code"]
                    .as_str()
                    .is_some_and(|code| code.starts_with("perf_signal_"))
            })
            .map(|warning| {
                assert_eq!(warning["values"]["instance_id"], json!(A), "{warning}");
                (
                    warning["code"].as_str().unwrap_or_default().to_owned(),
                    warning["values"]["signal_kind"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                )
            })
            .collect()
    }
}

fn warning(code: &str, signal: &str) -> (String, String) {
    (code.to_owned(), signal.to_owned())
}

/// The values of one record: instance, signal, baseline, limit, observed quantile, samples, span.
fn assert_values(
    record: &Value,
    signal: &str,
    baseline_us: u64,
    limit_us: u64,
    observed_us: u64,
    held_ms: u64,
) {
    assert_eq!(
        record["values"],
        json!({
            "instance_id": A,
            "signal_kind": signal,
            "baseline_us": baseline_us,
            "limit_us": limit_us,
            "observed_us": observed_us,
            "count": 16,
            "held_ms": held_ms,
        }),
        "{record}"
    );
}

// t1: quick taps, then slow ones: one perf_signal_slow (warning) at FIRST_SLOW + sustain, with
// every value, and nothing more in the next ten minutes.
#[test]
fn s1_t1_slow_taps_for_the_sustain_make_one_perf_signal_slow_with_every_value() {
    let mut bench = Bench::new();
    bench.run(QUICK_STEPS, QUICK);
    assert!(bench.records.is_empty(), "{:?}", bench.records);
    bench.run(61, SLOW);
    assert!(
        bench.records.is_empty(),
        "before the sustain: {:?}",
        bench.records
    );
    bench.run(60, SLOW);
    assert_eq!(
        bench.codes(),
        vec![(JUDGED, "perf_signal_slow", "touch_response")]
    );
    let record = &bench.records[0].1;
    assert_eq!(record["category"], json!("warning"));
    assert_values(
        record,
        "touch_response",
        60_000,
        300_000,
        SLOW_TAP_US,
        600_000,
    );
}

// t2: one tap in ten takes 2 s, for twenty minutes: every window's median is quick, nothing is
// recorded.
#[test]
fn s1_t2_one_slow_tap_in_ten_records_nothing() {
    let mut bench = Bench::new();
    bench.run(QUICK_STEPS, QUICK);
    bench.run(
        120,
        Step {
            taps: Taps::OneInTen(QUICK_TAP_US, 2_000_000),
            ..QUICK
        },
    );
    assert!(bench.records.is_empty(), "{:?}", bench.records);
    assert!(bench.warnings().is_empty());
}

// t3: slow taps for one minute, then eight minutes without a tap (the windows go unknown: too
// few samples), then slow taps again: the unknown windows reset nothing, and the judgment comes
// sustain after the first slow window, as without the gap.
#[test]
fn s1_t3_unknown_windows_between_slow_ones_neither_count_nor_reset() {
    let mut bench = Bench::new();
    bench.run(QUICK_STEPS, QUICK);
    bench.run(6, SLOW);
    bench.run(48, IDLE);
    assert!(bench.records.is_empty(), "{:?}", bench.records);
    bench.run(12, SLOW);
    assert_eq!(
        bench.codes(),
        vec![(JUDGED, "perf_signal_slow", "touch_response")]
    );
    assert_values(
        &bench.records[0].1,
        "touch_response",
        60_000,
        300_000,
        SLOW_TAP_US,
        600_000,
    );
}

// t4: five minutes of slow taps, half a minute of quick ones (the windows at P + 320 000 to
// P + 340 000 are normal), then slow taps again: the span starts again at P + 350 000, so nothing
// at JUDGED and one record at P + 950 000.
#[test]
fn s1_t4_a_normal_window_between_starts_the_span_again() {
    let mut bench = Bench::new();
    bench.run(QUICK_STEPS, QUICK);
    bench.run(30, SLOW);
    bench.run(3, QUICK);
    bench.run(70, SLOW);
    assert_eq!(
        bench.codes(),
        vec![(P + 950_000, "perf_signal_slow", "touch_response")]
    );
    assert_values(
        &bench.records[0].1,
        "touch_response",
        60_000,
        300_000,
        SLOW_TAP_US,
        600_000,
    );
}

// t5: slow taps while the host itself is slow (its own probe at 100 000 us: from P + 20 000 its
// smoothed responsiveness is below the curve's S0), while a pressure of the floor is active, or
// while the host's own signal is never known: every window is unknown, nothing is recorded.
#[test]
fn s1_t5_a_slow_host_a_pressure_floor_or_an_unknown_host_records_nothing() {
    let slow_host = Step {
        timer_us: Some(SLOW_TIMER_US),
        ..SLOW
    };
    let pressured = Step {
        pressure: Some(PerformancePressureSeverity::Elevated),
        ..SLOW
    };
    for (case, quick, slow) in [
        ("slow host", QUICK, slow_host),
        ("pressure floor", QUICK, pressured),
        (
            "unknown host",
            Step {
                timer_us: None,
                ..QUICK
            },
            Step {
                timer_us: None,
                ..SLOW
            },
        ),
    ] {
        let mut bench = Bench::new();
        bench.run(QUICK_STEPS, quick);
        bench.run(120, slow);
        assert!(bench.records.is_empty(), "{case}: {:?}", bench.records);
        assert!(bench.warnings().is_empty(), "{case}");
    }
}

// t6: an instance the host did not register as an emulator (a handset, a fixture) records
// nothing, its taps and frames slow; nor do drags alone on an emulator, scored or not.
#[test]
fn s1_t6_a_handset_or_drags_alone_record_nothing() {
    let mut handset = Bench::with(settings(), false);
    handset.run(
        QUICK_STEPS,
        Step {
            frame_us: Some(QUICK_FRAME_US),
            ..QUICK
        },
    );
    handset.run(
        120,
        Step {
            frame_us: Some(SLOW_FRAME_US),
            ..SLOW
        },
    );
    assert!(handset.records.is_empty(), "{:?}", handset.records);
    assert!(handset.warnings().is_empty());

    for score_gestures in [false, true] {
        let mut measured = settings();
        measured.responsiveness.score_gestures = score_gestures;
        let mut drags = Bench::with(measured, true);
        drags.run(
            QUICK_STEPS,
            Step {
                taps: Taps::Drags(QUICK_TAP_US),
                ..QUICK
            },
        );
        drags.run(
            120,
            Step {
                taps: Taps::Drags(SLOW_TAP_US),
                ..QUICK
            },
        );
        assert!(
            drags.records.is_empty(),
            "score_gestures {score_gestures}: {:?}",
            drags.records
        );
    }
}

// t7: taps at 450 000 us for seventy minutes. Were they taught to the judgment's baseline, it
// would climb to its clamp (100 000 us), the limit to 500 000 us and the signal would recover;
// they are not (no slow window teaches it): one perf_signal_slow and no recovery after an hour,
// the status still carrying it with the baseline and limit of the quick taps.
#[test]
fn s1_t7_an_hour_of_slow_taps_keeps_the_baseline_and_the_judgment() {
    let mut bench = Bench::new();
    bench.run(QUICK_STEPS, QUICK);
    bench.run(
        420,
        Step {
            taps: Taps::Each(450_000),
            ..QUICK
        },
    );
    assert_eq!(
        bench.codes(),
        vec![(JUDGED, "perf_signal_slow", "touch_response")]
    );
    assert_values(
        &bench.records[0].1,
        "touch_response",
        60_000,
        300_000,
        450_000,
        600_000,
    );
    assert_eq!(
        bench.warnings(),
        vec![warning("perf_signal_slow", "touch_response")]
    );
}

/// The judgment at JUDGED, then slow taps to P + 700 000, a minute without a tap (the emulator
/// stopping), and the emulator started 1 000 ms after that minute's end.
fn judged_then_restarted() -> (Bench, u64) {
    let mut bench = Bench::new();
    bench.run(QUICK_STEPS, QUICK);
    bench.run(70, SLOW);
    bench.run(6, IDLE);
    let started = bench.now + 1_000;
    bench.shadow.note_emulator_started(A, started);
    (bench, started)
}

// t8: still slow after the emulator's start: the first slow window after it (P + 770 000, its
// samples all after the start) starts the span, and sustain later one
// perf_signal_slow_unresolved; another start and an hour more record nothing else, and the status
// carries the unresolved record in place of the first.
#[test]
fn s1_t8_still_slow_after_an_emulator_restart_is_one_unresolved_only() {
    let (mut bench, started) = judged_then_restarted();
    assert_eq!(started, P + 761_000);
    bench.run(120, SLOW);
    bench.shadow.note_emulator_started(A, bench.now + 1_000);
    bench.run(360, SLOW);
    assert_eq!(
        bench.codes(),
        vec![
            (JUDGED, "perf_signal_slow", "touch_response"),
            (
                P + 1_370_000,
                "perf_signal_slow_unresolved",
                "touch_response"
            ),
        ]
    );
    assert_eq!(bench.records[1].1["category"], json!("warning"));
    assert_values(
        &bench.records[1].1,
        "touch_response",
        60_000,
        300_000,
        SLOW_TAP_US,
        600_000,
    );
    assert_eq!(
        bench.warnings(),
        vec![warning("perf_signal_slow_unresolved", "touch_response")]
    );
}

// t9: quick after the emulator's start: the first window after it is normal (P + 770 000), and
// recover_ms later one perf_signal_recovered; no unresolved record, no warning.
#[test]
fn s1_t9_quick_after_an_emulator_restart_recovers() {
    let (mut bench, _) = judged_then_restarted();
    bench.run(30, QUICK);
    assert_eq!(
        bench.codes(),
        vec![
            (JUDGED, "perf_signal_slow", "touch_response"),
            (P + 890_000, "perf_signal_recovered", "touch_response"),
        ]
    );
    assert_values(
        &bench.records[1].1,
        "touch_response",
        60_000,
        300_000,
        QUICK_TAP_US,
        120_000,
    );
    assert!(bench.warnings().is_empty());
}

// t10: the touch backend opened again every few minutes while the taps stay slow, the emulator
// never started: no unresolved record, however long.
#[test]
fn s1_t10_a_backend_opened_again_without_an_emulator_restart_records_no_unresolved() {
    let mut bench = Bench::new();
    bench.run(QUICK_STEPS, QUICK);
    bench.run(70, SLOW);
    for _ in 0..20 {
        bench
            .shadow
            .note_backend(A, PacingBackendRole::Touch, BACKEND);
        bench.run(10, SLOW);
    }
    assert_eq!(
        bench.codes(),
        vec![(JUDGED, "perf_signal_slow", "touch_response")]
    );
    assert_eq!(
        bench.warnings(),
        vec![warning("perf_signal_slow", "touch_response")]
    );
}

// t11: judged, then quick taps from P + 700 000: the window at P + 720 000 is the first normal
// one, so at P + 830 000 the status still carries perf_signal_slow and at P + 840 000 one
// perf_signal_recovered (info) ends it; the status carries nothing after it.
#[test]
fn s1_t11_back_under_the_limit_for_recover_ms_is_one_recovery_and_the_status_follows() {
    let mut bench = Bench::new();
    bench.run(QUICK_STEPS, QUICK);
    bench.run(70, SLOW);
    assert_eq!(
        bench.warnings(),
        vec![warning("perf_signal_slow", "touch_response")]
    );
    bench.run(13, QUICK);
    assert_eq!(bench.now, P + 830_000);
    assert_eq!(bench.records.len(), 1, "{:?}", bench.records);
    assert_eq!(
        bench.warnings(),
        vec![warning("perf_signal_slow", "touch_response")]
    );
    bench.run(1, QUICK);
    assert!(bench.warnings().is_empty());
    bench.run(30, QUICK);
    assert_eq!(
        bench.codes(),
        vec![
            (JUDGED, "perf_signal_slow", "touch_response"),
            (P + 840_000, "perf_signal_recovered", "touch_response"),
        ]
    );
    assert_eq!(bench.records[1].1["category"], json!("info"));
    assert_values(
        &bench.records[1].1,
        "touch_response",
        60_000,
        300_000,
        QUICK_TAP_US,
        120_000,
    );
}

// t12: with both signals' slow.enabled false, slow taps and frames record nothing and the status
// carries nothing.
#[test]
fn s1_t12_disabled_records_nothing() {
    let mut measured = settings();
    measured.responsiveness.touch_response_slow.enabled = false;
    measured.responsiveness.capture_acquire_slow.enabled = false;
    let mut bench = Bench::with(measured, true);
    bench.run(
        QUICK_STEPS,
        Step {
            frame_us: Some(QUICK_FRAME_US),
            ..QUICK
        },
    );
    bench.run(
        120,
        Step {
            frame_us: Some(SLOW_FRAME_US),
            ..SLOW
        },
    );
    assert!(bench.records.is_empty(), "{:?}", bench.records);
    assert!(bench.warnings().is_empty());
}

// t13: slow taps for one minute (the last slow window at P + 80 000), then no tap for twenty
// minutes: a signal seen slow and then not seen is not known to have stayed slow, so nothing is
// recorded at the sustain's end nor later; the next slow window (P + 1 270 000, five taps), more
// than the sustain after the first, makes the judgment there, its span from the first slow window.
#[test]
fn s1_t13_seen_slow_and_then_not_seen_is_judged_only_when_seen_slow_again() {
    let mut bench = Bench::new();
    bench.run(QUICK_STEPS, QUICK);
    bench.run(6, SLOW);
    bench.run(120, IDLE);
    assert_eq!(bench.now, P + 1_260_000);
    assert!(bench.records.is_empty(), "{:?}", bench.records);
    assert!(bench.warnings().is_empty());
    bench.run(2, SLOW);
    assert_eq!(
        bench.codes(),
        vec![(P + 1_270_000, "perf_signal_slow", "touch_response")]
    );
    let values = &bench.records[0].1["values"];
    assert_eq!(values["held_ms"], json!(1_250_000), "{values}");
    assert_eq!(values["count"], json!(5), "{values}");
    assert_eq!(values["observed_us"], json!(SLOW_TAP_US), "{values}");
    assert_eq!(
        bench.warnings(),
        vec![warning("perf_signal_slow", "touch_response")]
    );
}

// t14: judged, then quick taps for half a minute (the first normal window at P + 720 000, the
// last at P + 750 000) and no tap for ten minutes: a signal seen normal and then not seen has not
// recovered, the status still carries perf_signal_slow; the next normal window (P + 1 340 000),
// more than recover_ms after the first, is the recovery, its span from the first normal window.
#[test]
fn s1_t14_seen_normal_and_then_not_seen_recovers_only_when_seen_normal_again() {
    let mut bench = Bench::new();
    bench.run(QUICK_STEPS, QUICK);
    bench.run(70, SLOW);
    bench.run(3, QUICK);
    bench.run(60, IDLE);
    assert_eq!(bench.now, P + 1_330_000);
    assert_eq!(
        bench.codes(),
        vec![(JUDGED, "perf_signal_slow", "touch_response")]
    );
    assert_eq!(
        bench.warnings(),
        vec![warning("perf_signal_slow", "touch_response")]
    );
    bench.run(2, QUICK);
    assert_eq!(
        bench.codes(),
        vec![
            (JUDGED, "perf_signal_slow", "touch_response"),
            (P + 1_340_000, "perf_signal_recovered", "touch_response"),
        ]
    );
    let values = &bench.records[1].1["values"];
    assert_eq!(values["held_ms"], json!(620_000), "{values}");
    assert_eq!(values["count"], json!(5), "{values}");
    assert_eq!(values["observed_us"], json!(QUICK_TAP_US), "{values}");
    assert!(bench.warnings().is_empty());
}

// c1: no tap at all, frames quick then slow: the frames alone are judged slow, signal
// capture_acquire, against their own baseline and floor.
#[test]
fn s1_c1_frames_alone_slow_for_the_sustain_are_judged_slow() {
    let mut bench = Bench::new();
    bench.run(
        QUICK_STEPS,
        Step {
            frame_us: Some(QUICK_FRAME_US),
            ..IDLE
        },
    );
    bench.run(
        70,
        Step {
            frame_us: Some(SLOW_FRAME_US),
            ..IDLE
        },
    );
    assert_eq!(
        bench.codes(),
        vec![(JUDGED, "perf_signal_slow", "capture_acquire")]
    );
    assert_values(
        &bench.records[0].1,
        "capture_acquire",
        QUICK_FRAME_US,
        400_000,
        SLOW_FRAME_US,
        600_000,
    );
    assert_eq!(
        bench.warnings(),
        vec![warning("perf_signal_slow", "capture_acquire")]
    );
}

// c2: taps slow and frames quick: only the touch response has a record and a warning; then the
// frames slow too (from P + 700 000, their first slow window at P + 720 000): their own record
// sustain later, and the status carries both.
#[test]
fn s1_c2_only_the_slow_signal_has_a_record_and_a_warning() {
    let mut bench = Bench::new();
    bench.run(
        QUICK_STEPS,
        Step {
            frame_us: Some(QUICK_FRAME_US),
            ..QUICK
        },
    );
    bench.run(
        70,
        Step {
            frame_us: Some(QUICK_FRAME_US),
            ..SLOW
        },
    );
    assert_eq!(
        bench.codes(),
        vec![(JUDGED, "perf_signal_slow", "touch_response")]
    );
    assert_eq!(
        bench.warnings(),
        vec![warning("perf_signal_slow", "touch_response")]
    );
    bench.run(
        70,
        Step {
            frame_us: Some(SLOW_FRAME_US),
            ..SLOW
        },
    );
    assert_eq!(
        bench.codes(),
        vec![
            (JUDGED, "perf_signal_slow", "touch_response"),
            (P + 1_320_000, "perf_signal_slow", "capture_acquire"),
        ]
    );
    let mut warnings = bench.warnings();
    warnings.sort();
    assert_eq!(
        warnings,
        vec![
            warning("perf_signal_slow", "capture_acquire"),
            warning("perf_signal_slow", "touch_response"),
        ]
    );
}
