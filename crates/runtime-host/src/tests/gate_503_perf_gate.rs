// SPDX-License-Identifier: AGPL-3.0-only

//! #503 PERF-GATE (0.12.133; the coordinator's rulings of 12-05, 7, 10 and 11), the host's half:
//! an automatic emulator start that waits at its start gate for commit (#503 MEM) holds its
//! instance's key, renewed and with no deadline, and that no longer keeps the global level up once
//! it was raised to ShutdownRequested; back at Normal the other instance's dispatch is let through
//! again, and the start itself still waits.
//!
//! Each host is #503 MEM's (`gate_503_mem::mem_host`: the commit seam, here always 8 GiB available,
//! below the reserve; the Runtime's manual clock, which no test moves, so the waiting key never
//! lapses; internet access; instances emulator-controlled from their start) with no performance
//! monitor, so no loop of its own takes a tick. A test takes each tick's reads from a monitor of
//! its own (host samples scripted at the times it asks for, the pipeline samples it records) and
//! hands them to the host's step of that tick (`performance_tick_for_test`), as the monitor's tick
//! hands its own. Every time is an explicit unix ms before the manual clock's; nothing sleeps.

use super::gate_369_s6c::{GATE_WAIT, stop};
use super::gate_503_mem::{mem_host, scripted_commit};
use super::gate_idle1p::{emulator_starts, x_state};
use super::*;
use crate::codes::HostCode;
use crate::performance::{PerformanceMonitor, PipelineActivity};
use actingcommand_host_metrics::{
    HostMetric, HostSample, HostSampler, ProcessLoadThresholds, ProcessMetricCoverage,
};
use serde_json::json;

/// The instance whose configured start waits at the start gate, its key in hand.
const WAITING: &str = "perf.instance.waiting";
/// Another instance, whose dispatch the level gates.
const OTHER: &str = "perf.instance.other";
const GIB: u64 = 1 << 30;
/// The first of the samples that raise the level.
const RISE_AT: u64 = POLICY_NOW_UNIX_MS - 200_000;
/// Twelve samples scored 960, two a level (the controller's own hysteresis): the last, at
/// `RISE_AT + 22 000`, raises the level to ShutdownRequested.
const RISE_SAMPLES: u64 = 12;
const TICK_MS: u64 = 2_000;

/// The incident's host samples: taken at the time the monitor asks for, their process metrics
/// unreadable, so the third-party pressure stays unknown.
struct UnreadableProcesses;

impl HostSampler for UnreadableProcesses {
    fn sample(
        &mut self,
        observed_at_unix_ms: u64,
        _owned_processes: &BTreeMap<u32, String>,
        _top_process_count: usize,
        _thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, actingcommand_contract::outcome::Code> {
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

/// A sampler no test here asks: its monitor takes no host sample.
struct NoSample;

impl HostSampler for NoSample {
    fn sample(
        &mut self,
        _observed_at_unix_ms: u64,
        _owned_processes: &BTreeMap<u32, String>,
        _top_process_count: usize,
        _thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, actingcommand_contract::outcome::Code> {
        unreachable!("the monitor takes no host sample")
    }
}

/// A host of WAITING and OTHER whose configured start of WAITING holds the start turn and
/// WAITING's key at the start gate (the commit stays short); with WAITING's fake device.
fn waiting_host(root: &TempDir) -> (RuntimeHost, Arc<FakeState>) {
    let (waiting, other) = (instance_id(), instance_id());
    let (waiting_state, other_state) = (x_state(), x_state());
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let commit = scripted_commit(Vec::new(), 8 * GIB);
    let host = mem_host(
        root,
        &[
            (WAITING, waiting, &waiting_state),
            (OTHER, other, &other_state),
        ],
        &[WAITING],
        &clock,
        &commit,
        |config| config,
    );
    stop(&host, WAITING, 5_031);
    assert_eq!(host.enqueue_emulator_autostart().expect("enqueue"), 1);
    host.emulator_autostart_reports()
        .await_lines_for_test(
            |lines| {
                lines.iter().any(|line| {
                    line.is(HostCode::EmulatorAutostartCommitShort)
                        && line.value("alias") == Some(&json!(WAITING))
                })
            },
            GATE_WAIT,
        )
        .expect("the configured start holds its key at the start gate");
    (host, waiting_state)
}

fn directive(host: &RuntimeHost) -> PerformanceControlDirective {
    host.performance_control_directive(OTHER)
        .expect("the other instance's directive")
}

/// Raises the global level to ShutdownRequested as the incident did; the other instance's
/// dispatch is then deferred and its business leases refused.
fn raise_to_shutdown(host: &RuntimeHost) {
    for index in 0..RISE_SAMPLES {
        host.observe_performance_control_for_test(PerformanceControlObservation {
            observed_at_unix_ms: RISE_AT + index * TICK_MS,
            host_responsiveness_basis_points: Some(960),
            third_party_pressure_basis_points: None,
            foreground_fullscreen: false,
        })
        .expect("a low score");
    }
    let raised = directive(host);
    assert_eq!(raised.level, PerformanceControlLevel::ShutdownRequested);
    assert!(raised.suspend_requested && raised.shutdown_requested);
}

/// The other instance's level after each of eighteen ticks that each count as a recovery sample:
/// three a level, the 4 s cooldown passed, one level a transition.
fn stepping_down() -> Vec<PerformanceControlLevel> {
    let steps = [
        PerformanceControlLevel::ShutdownRequested,
        PerformanceControlLevel::Suspended,
        PerformanceControlLevel::QosReduced,
        PerformanceControlLevel::YieldRequested,
        PerformanceControlLevel::Throttled,
        PerformanceControlLevel::DispatchPaused,
        PerformanceControlLevel::Normal,
    ];
    (0..18_usize).map(|index| steps[(index + 1) / 3]).collect()
}

/// Back at Normal: the other instance's dispatch and its leases are let through again, and the
/// configured start still waits for commit, its key in hand (ruling 11).
fn assert_let_through(host: RuntimeHost, waiting_state: &FakeState) {
    let normal = directive(&host);
    assert_eq!(normal.level, PerformanceControlLevel::Normal);
    assert!(!normal.suspend_requested && !normal.shutdown_requested);
    assert_eq!(emulator_starts(waiting_state), 0);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

/// Ruling 10, scenario six (the host's half): no tick has a fresh host sample; WAITING's key is
/// held throughout. While the newest pipeline sample (the last low score's) lies within 60 000 ms
/// the key counts as owned work and no tick moves the level; past it the key no longer counts,
/// and the ticks bring the level back to Normal under the controller's hysteresis.
#[test]
fn perf_gate_6_a_held_key_keeps_the_level_only_while_a_pipeline_sample_is_within_60_000_ms() {
    let root = TempDir::new().expect("tempdir");
    let (host, waiting_state) = waiting_host(&root);
    raise_to_shutdown(&host);
    let newest = RISE_AT + (RISE_SAMPLES - 1) * TICK_MS;
    let mut monitor =
        PerformanceMonitor::enabled(PerformanceMonitorConfig::default(), Ok(Box::new(NoSample)))
            .expect("monitor");
    monitor
        .record_pipeline_signal(
            PipelinePerformanceSignal::new(WAITING, newest, 100).expect("a pipeline sample"),
        )
        .expect("the newest pipeline sample");
    let tick = |monitor: &mut PerformanceMonitor, at: u64| {
        let observation = monitor
            .control_observation(at)
            .expect("the controller's read");
        assert_eq!(observation, None, "no fresh sample at {at}");
        let pipeline: PipelineActivity = monitor
            .pipeline_activity(at)
            .expect("the pipeline's activity");
        host.performance_tick_for_test(at, observation, pipeline)
            .expect("the tick's control step");
    };

    let mut at = newest;
    while at < newest + 60_000 {
        at += TICK_MS;
        tick(&mut monitor, at);
        assert_eq!(
            directive(&host).level,
            PerformanceControlLevel::ShutdownRequested,
            "{} ms after the newest pipeline sample",
            at - newest
        );
    }
    assert_eq!(at, newest + 60_000);
    let mut levels = Vec::new();
    for _ in 0..18 {
        at += TICK_MS;
        tick(&mut monitor, at);
        levels.push(directive(&host).level);
    }
    assert_eq!(levels, stepping_down());
    assert_let_through(host, &waiting_state);
}

/// Rulings 7 and 11, scenario seven: the incident's host. WAITING's key is held at the start gate
/// and the level was raised to ShutdownRequested; every tick then has a fresh host sample whose
/// process metrics could not be read, and no score. Each tick is a recovery sample whatever the
/// held key: the level steps back to Normal, the other instance is let through again, and the
/// configured start still waits.
#[test]
fn perf_gate_7_a_key_held_at_the_start_gate_keeps_no_level_up_and_the_other_is_let_through() {
    let root = TempDir::new().expect("tempdir");
    let (host, waiting_state) = waiting_host(&root);
    raise_to_shutdown(&host);
    let mut monitor = PerformanceMonitor::enabled(
        PerformanceMonitorConfig::default(),
        Ok(Box::new(UnreadableProcesses)),
    )
    .expect("monitor");
    let mut levels = Vec::new();
    for index in 0..18 {
        let at = RISE_AT + (RISE_SAMPLES + index) * TICK_MS;
        monitor.tick(at).expect("a host sample");
        let observation = monitor
            .control_observation(at)
            .expect("the controller's read");
        assert!(
            observation.as_ref().is_some_and(|observation| {
                observation.host_responsiveness_basis_points.is_none()
                    && observation.third_party_pressure_basis_points.is_none()
            }),
            "at {at}: {observation:?}"
        );
        let pipeline = monitor
            .pipeline_activity(at)
            .expect("the pipeline's activity");
        host.performance_tick_for_test(at, observation, pipeline)
            .expect("the tick's control step");
        levels.push(directive(&host).level);
    }
    assert_eq!(levels, stepping_down());
    assert_let_through(host, &waiting_state);
}
