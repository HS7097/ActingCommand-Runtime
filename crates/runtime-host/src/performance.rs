// SPDX-License-Identifier: AGPL-3.0-only

//! Bounded Runtime performance monitoring and failure-context projection.

use crate::codes::{HostCode, HostLocation, PacingSignal};
use crate::performance_control::PerformanceControlObservation;
use crate::{RuntimeHostError, RuntimeHostResult};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Code;
use actingcommand_contract::outcome::Location;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ActionId, AuditInput, EventId, EventSeverity, EventType, FrameId, MAX_LEDGER_SAMPLE_WINDOW_NS,
    PerformanceCapacitySample, PerformanceContext, PerformanceControlEventData,
    PerformanceControlLevel, PerformanceDeadlineDisposition, PerformanceForegroundSummary,
    PerformanceLedgerSample, PerformanceLedgerUnavailable, PerformanceLedgerWindow,
    PerformanceMetric, PerformanceMonitorHealth, PerformanceMonitorStateEventData,
    PerformancePayloadDraft, PerformancePressureEventData, PerformancePressureKind,
    PerformancePressureRecord, PerformancePressureSeverity, PerformancePressureValue,
    PerformanceProcessOwnership, PerformanceProcessSummary, PerformanceStutterEventData,
    PerformanceSummaryEventData, RecognitionId, RuntimeErrorCode,
};
use actingcommand_device::{mumu_installation_root, mumu_instance_images};
use actingcommand_execution_kernel::{
    ExecutionBackendProvenance, ResolvedExecutionInstance, ResolvedInstanceEndpoint,
};
use actingcommand_host_metrics::{
    GpuAggregate, HostMetric, HostSample, HostSampler, OwnedImageSet, OwnedImages,
    ProcessLoadThresholds, ProcessOwnership as HostProcessOwnership,
    ProcessSample as HostProcessSample,
};
use actingcommand_ledger::{
    GlobalLedger, GlobalLedgerCommitObservation, GlobalLedgerCommitSnapshot,
};
use actingcommand_runtime_config::performance::monitor::{
    GpuAggregate as ConfiguredGpuAggregate, MonitorSettings, PressureSeverity, PressureThresholds,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

mod capacity;
pub(crate) use capacity::{CapacityPreflightConfig, CapacityResampler, CapacityRoots, StateVolume};
// Workflow #385 P-m: the shadow measurement (PERF §3, §4, §4.6).
mod pacing;
pub(crate) use pacing::{
    EffectivePacing, PacingBackendRole, PacingSample, PacingSampleSource, PacingShadow, SlowRecord,
    action_gap_drawn, action_gap_fell_back, apply_settled_path, floor_pressure, quantile_of,
};
// #503 NOISE-A (0.12.102; register §1.552): the monitor under owned processes, the images the
// host hands over, and an application step's completion.
#[cfg(test)]
mod gate_503_noise_a;
// #503 PERF-GATE (0.12.133; the coordinator's rulings of 12-05): what scores host responsiveness,
// a fresh sample with no score as a recovery, and the newest pipeline sample's window.
#[cfg(test)]
mod gate_503_perf_gate;
// PERF-TICK-ORDER (the coordinator's ruling): records two threads hand over in the other order than
// their times, and a tick's time, never before the newest sample the monitor holds.
#[cfg(test)]
mod gate_perf_tick_order;

const BASIS_POINTS_MAX: u16 = 10_000;
const DEFAULT_SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
const DEFAULT_CONTEXT_WINDOW: Duration = Duration::from_secs(30);
const DEFAULT_SUMMARY_INTERVAL: Duration = Duration::from_secs(60);
const DEFAULT_MAX_SYSTEM_SAMPLES: usize = 64;
const DEFAULT_MAX_PIPELINE_SAMPLES: usize = 4096;
const DEFAULT_MAX_EVENT_REFERENCES: usize = 512;
const DEFAULT_MAX_CONSECUTIVE_FAILURES: u16 = 3;
const DEFAULT_PRESSURE_START_SAMPLES: u16 = 3;
const DEFAULT_PRESSURE_END_SAMPLES: u16 = 3;
const MAX_PRESSURE_STREAK_SAMPLES: u16 = 30;
const DEFAULT_TOP_PROCESS_COUNT: usize = 5;
const MAX_OWNED_PROCESS_COUNT: usize = 32;
const DEFAULT_CONTROL_FRESHNESS_MULTIPLIER: u64 = 2;
const DEFAULT_PROCESS_COVERAGE_MIN_BASIS_POINTS: u16 = 9_900;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerformanceMonitorConfig {
    sample_interval: Duration,
    context_window: Duration,
    summary_interval: Duration,
    max_system_samples: usize,
    max_pipeline_samples: usize,
    max_event_references: usize,
    max_consecutive_failures: u16,
    pressure_start_samples: u16,
    pressure_end_samples: u16,
    top_process_count: usize,
    owned_processes: BTreeMap<u32, String>,
    thresholds: PerformanceThresholds,
    /// Workflow #385 P-m (`performance.pressure.gpu_aggregate`): how the GPU's engines make
    /// one utilisation.
    gpu_aggregate: GpuAggregate,
    /// Workflow #385 PM-CFG (`performance.monitor.control_freshness_multiplier`): a sample stays
    /// fresh for the controller this many sampling periods.
    control_freshness_multiplier: u64,
    /// Workflow #385 PM-CFG (`performance.monitor.process_coverage_min_bp`): the sampler counts
    /// the process metrics only when at least this share of the processes was readable.
    process_coverage_min_basis_points: u16,
}

impl Default for PerformanceMonitorConfig {
    fn default() -> Self {
        Self {
            sample_interval: DEFAULT_SAMPLE_INTERVAL,
            context_window: DEFAULT_CONTEXT_WINDOW,
            summary_interval: DEFAULT_SUMMARY_INTERVAL,
            max_system_samples: DEFAULT_MAX_SYSTEM_SAMPLES,
            max_pipeline_samples: DEFAULT_MAX_PIPELINE_SAMPLES,
            max_event_references: DEFAULT_MAX_EVENT_REFERENCES,
            max_consecutive_failures: DEFAULT_MAX_CONSECUTIVE_FAILURES,
            pressure_start_samples: DEFAULT_PRESSURE_START_SAMPLES,
            pressure_end_samples: DEFAULT_PRESSURE_END_SAMPLES,
            top_process_count: DEFAULT_TOP_PROCESS_COUNT,
            owned_processes: BTreeMap::new(),
            thresholds: PerformanceThresholds::default(),
            gpu_aggregate: GpuAggregate::default(),
            control_freshness_multiplier: DEFAULT_CONTROL_FRESHNESS_MULTIPLIER,
            process_coverage_min_basis_points: DEFAULT_PROCESS_COVERAGE_MIN_BASIS_POINTS,
        }
    }
}

impl PerformanceMonitorConfig {
    /// Workflow #385 PM-CFG (PERF §10.1; register §5 "Read by P-m"): the monitor's values in
    /// effect. `performance.load.heavy_threshold_milli` is the controller's
    /// (`PerformanceControlConfig::with_heavy_threshold_milli`), which hands it to the policy
    /// evaluator.
    pub fn with_settings(self, settings: &MonitorSettings) -> Self {
        let MonitorSettings {
            sample_interval_ms,
            context_window_ms,
            summary_interval_ms,
            max_pipeline_samples,
            process_coverage_min_bp,
            max_system_samples,
            max_consecutive_failures,
            control_freshness_multiplier,
            stutter_frame_gap_ms,
            heavy_threshold_milli: _,
            pressure_start_samples,
            pressure_end_samples,
            thresholds,
            severity,
            gpu_aggregate,
        } = *settings;
        Self {
            sample_interval: Duration::from_millis(sample_interval_ms),
            context_window: Duration::from_millis(context_window_ms),
            summary_interval: Duration::from_millis(summary_interval_ms),
            max_system_samples,
            max_pipeline_samples,
            max_event_references: self.max_event_references,
            max_consecutive_failures,
            pressure_start_samples,
            pressure_end_samples,
            top_process_count: self.top_process_count,
            owned_processes: self.owned_processes,
            thresholds: PerformanceThresholds::from_settings(
                &thresholds,
                &severity,
                stutter_frame_gap_ms,
            ),
            gpu_aggregate: match gpu_aggregate {
                ConfiguredGpuAggregate::MaxEngineType => GpuAggregate::MaxEngineType,
                ConfiguredGpuAggregate::Sum => GpuAggregate::Sum,
            },
            control_freshness_multiplier,
            process_coverage_min_basis_points: process_coverage_min_bp,
        }
    }

    pub fn with_owned_process(mut self, pid: u32, label: impl Into<String>) -> Self {
        self.owned_processes.insert(pid, label.into());
        self
    }

    /// Consecutive samples above a pressure's start threshold before it is recorded.
    pub fn with_pressure_start_samples(mut self, samples: u16) -> Self {
        self.pressure_start_samples = samples;
        self
    }

    /// Consecutive samples below a pressure's end threshold before it is ended.
    pub fn with_pressure_end_samples(mut self, samples: u16) -> Self {
        self.pressure_end_samples = samples;
        self
    }

    /// Workflow #385 P-m (PERF §3.4): how the GPU's engines make one utilisation.
    pub fn with_gpu_aggregate(mut self, aggregate: GpuAggregate) -> Self {
        self.gpu_aggregate = aggregate;
        self
    }

    /// The effective GPU aggregate (`with_gpu_aggregate`, default by engine type).
    pub const fn gpu_aggregate(&self) -> GpuAggregate {
        self.gpu_aggregate
    }

    pub fn sample_interval(&self) -> Duration {
        self.sample_interval
    }

    /// The effective start streak (`with_pressure_start_samples`, default 3).
    pub const fn pressure_start_samples(&self) -> u16 {
        self.pressure_start_samples
    }

    /// The effective end streak (`with_pressure_end_samples`, default 3).
    pub const fn pressure_end_samples(&self) -> u16 {
        self.pressure_end_samples
    }

    pub fn validate(&self) -> RuntimeHostResult<()> {
        if !(Duration::from_secs(1)..=Duration::from_secs(5)).contains(&self.sample_interval)
            || self.context_window < self.sample_interval
            || self.summary_interval < self.sample_interval
            || self.max_system_samples == 0
            || self.max_pipeline_samples == 0
            || self.max_event_references == 0
            || self.max_consecutive_failures == 0
            || !(1..=MAX_PRESSURE_STREAK_SAMPLES).contains(&self.pressure_start_samples)
            || !(1..=MAX_PRESSURE_STREAK_SAMPLES).contains(&self.pressure_end_samples)
            || self.top_process_count == 0
            || self.top_process_count > 32
            || self.process_coverage_min_basis_points > BASIS_POINTS_MAX
            || duration_ms(self.sample_interval)
                .ok()
                .and_then(|interval| interval.checked_mul(self.control_freshness_multiplier))
                .is_none_or(|freshness| freshness == 0)
            || self.owned_processes.len() > MAX_OWNED_PROCESS_COUNT
            || self
                .owned_processes
                .iter()
                .any(|(pid, label)| !valid_process_label(*pid, label))
        {
            return Err(performance_fatal(
                HostCode::PerformanceConfigInvalid,
                HostLocation::ValidatePerformanceConfig,
            ));
        }
        self.thresholds.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PerformanceThresholds {
    pub(crate) cpu_start_basis_points: u16,
    pub(crate) cpu_end_basis_points: u16,
    pub(crate) ram_start_basis_points: u16,
    pub(crate) ram_end_basis_points: u16,
    pub(crate) gpu_start_basis_points: u16,
    pub(crate) gpu_end_basis_points: u16,
    pub(crate) disk_queue_start_milli: u64,
    pub(crate) disk_queue_end_milli: u64,
    pub(crate) disk_latency_start_micros: u64,
    pub(crate) disk_latency_end_micros: u64,
    pub(crate) process_cpu_start_basis_points: u16,
    pub(crate) process_io_start_bytes_per_second: u64,
    pub(crate) stutter_frame_gap_ms: u64,
    /// Workflow #385 PM-CFG (`performance.pressure.severity` `critical_bp`): a utilisation at or
    /// above it is critical.
    pub(crate) critical_basis_points: u16,
    /// `performance.pressure.severity` `elevated_bp`: a utilisation at or above it, below
    /// critical, is high.
    pub(crate) high_basis_points: u16,
    /// `performance.pressure.severity` `third_party_critical`: `(process count, peak process
    /// CPU)`; other programs' load reaching either is critical.
    pub(crate) third_party_critical: (u16, u16),
    /// `performance.pressure.severity` `third_party_elevated`: the same pair, from which that
    /// load is high.
    pub(crate) third_party_high: (u16, u16),
}

impl Default for PerformanceThresholds {
    fn default() -> Self {
        Self {
            cpu_start_basis_points: 8_500,
            cpu_end_basis_points: 7_000,
            ram_start_basis_points: 9_000,
            ram_end_basis_points: 8_000,
            gpu_start_basis_points: 9_000,
            gpu_end_basis_points: 7_500,
            disk_queue_start_milli: 4_000,
            disk_queue_end_milli: 2_000,
            disk_latency_start_micros: 50_000,
            disk_latency_end_micros: 25_000,
            process_cpu_start_basis_points: 4_000,
            process_io_start_bytes_per_second: 64 * 1024 * 1024,
            stutter_frame_gap_ms: 1_000,
            critical_basis_points: 9_700,
            high_basis_points: 9_200,
            third_party_critical: (3, 8_000),
            third_party_high: (2, 6_000),
        }
    }
}

impl PerformanceThresholds {
    /// Workflow #385 PM-CFG: `performance.pressure.thresholds`, `.severity` and
    /// `performance.monitor.stutter_frame_gap_ms` in effect.
    fn from_settings(
        thresholds: &PressureThresholds,
        severity: &PressureSeverity,
        stutter_frame_gap_ms: u64,
    ) -> Self {
        let PressureThresholds {
            cpu_bp: (cpu_start_basis_points, cpu_end_basis_points),
            ram_bp: (ram_start_basis_points, ram_end_basis_points),
            gpu_bp: (gpu_start_basis_points, gpu_end_basis_points),
            disk_queue_milli: (disk_queue_start_milli, disk_queue_end_milli),
            disk_latency_us: (disk_latency_start_micros, disk_latency_end_micros),
            process_cpu_bp: process_cpu_start_basis_points,
            process_io_bps: process_io_start_bytes_per_second,
        } = *thresholds;
        let PressureSeverity {
            critical_bp: critical_basis_points,
            elevated_bp: high_basis_points,
            third_party_critical,
            third_party_elevated: third_party_high,
        } = *severity;
        Self {
            cpu_start_basis_points,
            cpu_end_basis_points,
            ram_start_basis_points,
            ram_end_basis_points,
            gpu_start_basis_points,
            gpu_end_basis_points,
            disk_queue_start_milli,
            disk_queue_end_milli,
            disk_latency_start_micros,
            disk_latency_end_micros,
            process_cpu_start_basis_points,
            process_io_start_bytes_per_second,
            stutter_frame_gap_ms,
            critical_basis_points,
            high_basis_points,
            third_party_critical,
            third_party_high,
        }
    }

    fn validate(&self) -> RuntimeHostResult<()> {
        if self.cpu_start_basis_points > BASIS_POINTS_MAX
            || self.cpu_end_basis_points >= self.cpu_start_basis_points
            || self.ram_start_basis_points > BASIS_POINTS_MAX
            || self.ram_end_basis_points >= self.ram_start_basis_points
            || self.gpu_start_basis_points > BASIS_POINTS_MAX
            || self.gpu_end_basis_points >= self.gpu_start_basis_points
            || self.disk_queue_start_milli == 0
            || self.disk_queue_end_milli >= self.disk_queue_start_milli
            || self.disk_latency_start_micros == 0
            || self.disk_latency_end_micros >= self.disk_latency_start_micros
            || self.process_cpu_start_basis_points > BASIS_POINTS_MAX
            || self.process_io_start_bytes_per_second == 0
            || self.stutter_frame_gap_ms == 0
            || self.critical_basis_points > BASIS_POINTS_MAX
            || self.high_basis_points > self.critical_basis_points
            || self.third_party_high.0 == 0
            || self.third_party_high.0 > self.third_party_critical.0
            || self.third_party_high.1 > self.third_party_critical.1
            || self.third_party_critical.1 > BASIS_POINTS_MAX
        {
            return Err(performance_fatal(
                HostCode::PerformanceThresholdInvalid,
                HostLocation::ValidatePerformanceConfig,
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelinePerformanceSignal {
    instance_id: String,
    observed_at_unix_ms: u64,
    frame_gap_ms: Option<u64>,
    capture_latency_ms: Option<u64>,
    recognition_latency_ms: Option<u64>,
    action_effect_latency_ms: Option<u64>,
    touch_response_us: Option<u64>,
    capture_acquire_us: Option<u64>,
    /// #503 PERF-GATE (since 0.12.133; the coordinator's rulings of 12-05, 1 and 2): whether
    /// `touch_response_us` scores host responsiveness: a tap's (`input.tap`) on an instance that is
    /// no handset. A gesture's or a handset's stays in the sample all the same.
    touch_response_scores: bool,
    /// #503 PERF-GATE (ruling 2): whether `capture_acquire_us` scores: not on a handset, whose
    /// acquisition is the phone's own time; it stays in the sample all the same.
    capture_acquire_scores: bool,
}

impl PipelinePerformanceSignal {
    pub fn new(
        instance_id: impl Into<String>,
        observed_at_unix_ms: u64,
        frame_gap_ms: u64,
    ) -> RuntimeHostResult<Self> {
        let signal = Self {
            instance_id: instance_id.into(),
            observed_at_unix_ms,
            frame_gap_ms: Some(frame_gap_ms),
            capture_latency_ms: None,
            recognition_latency_ms: None,
            action_effect_latency_ms: None,
            touch_response_us: None,
            capture_acquire_us: None,
            touch_response_scores: true,
            capture_acquire_scores: true,
        };
        signal.validate()?;
        Ok(signal)
    }

    /// A signal built only from typed payload spans; `frame_gap_ms` is never forced.
    /// Recording it without any `with_*` value fails `validate` like every all-`None` signal.
    /// Its spans are an emulator instance's, its touch response a tap's.
    pub fn measured(instance_id: impl Into<String>, observed_at_unix_ms: u64) -> Self {
        Self {
            instance_id: instance_id.into(),
            observed_at_unix_ms,
            frame_gap_ms: None,
            capture_latency_ms: None,
            recognition_latency_ms: None,
            action_effect_latency_ms: None,
            touch_response_us: None,
            capture_acquire_us: None,
            touch_response_scores: true,
            capture_acquire_scores: true,
        }
    }

    /// A tap's touch response (`input.tap`) on an instance that is no handset.
    pub fn with_touch_response(mut self, touch_response_us: u64) -> RuntimeHostResult<Self> {
        self.touch_response_us = Some(touch_response_us);
        self.validate()?;
        Ok(self)
    }

    pub fn with_capture_acquire(mut self, capture_acquire_us: u64) -> RuntimeHostResult<Self> {
        self.capture_acquire_us = Some(capture_acquire_us);
        self.validate()?;
        Ok(self)
    }

    pub fn with_capture_latency(mut self, latency_ms: u64) -> RuntimeHostResult<Self> {
        self.capture_latency_ms = Some(latency_ms);
        self.validate()?;
        Ok(self)
    }

    pub fn with_recognition_latency(mut self, latency_ms: u64) -> RuntimeHostResult<Self> {
        self.recognition_latency_ms = Some(latency_ms);
        self.validate()?;
        Ok(self)
    }

    pub fn with_action_effect_latency(mut self, latency_ms: u64) -> RuntimeHostResult<Self> {
        self.action_effect_latency_ms = Some(latency_ms);
        self.validate()?;
        Ok(self)
    }

    fn validate(&self) -> RuntimeHostResult<()> {
        if actingcommand_contract::validate_instance_alias(&self.instance_id).is_err()
            || self.observed_at_unix_ms == 0
            || self.frame_gap_ms.is_some_and(|value| value == 0)
            || (self.frame_gap_ms.is_none()
                && self.capture_latency_ms.is_none()
                && self.recognition_latency_ms.is_none()
                && self.action_effect_latency_ms.is_none()
                && self.touch_response_us.is_none()
                && self.capture_acquire_us.is_none())
        {
            return Err(performance_fatal(
                HostCode::PerformancePipelineSignalInvalid,
                HostLocation::RecordPerformancePipelineSignal,
            ));
        }
        Ok(())
    }

    fn observed(
        instance_id: String,
        observed_at_unix_ms: u64,
        frame_gap_ms: Option<u64>,
        capture_latency_ms: Option<u64>,
        recognition_latency_ms: Option<u64>,
        action_effect_latency_ms: Option<u64>,
    ) -> RuntimeHostResult<Self> {
        let signal = Self {
            instance_id,
            observed_at_unix_ms,
            frame_gap_ms,
            capture_latency_ms,
            recognition_latency_ms,
            action_effect_latency_ms,
            touch_response_us: None,
            capture_acquire_us: None,
            touch_response_scores: true,
            capture_acquire_scores: true,
        };
        signal.validate()?;
        Ok(signal)
    }
}

pub(crate) struct PipelineEventObservation {
    pub(crate) event_type: EventType,
    pub(crate) instance_id: String,
    pub(crate) observed_at_unix_ms: u64,
    pub(crate) frame_id: Option<FrameId>,
    pub(crate) recognition_id: Option<RecognitionId>,
    pub(crate) action_id: Option<ActionId>,
    /// Typed `input.committed` span in microseconds; `None` when the event carries none.
    pub(crate) touch_response_us: Option<u64>,
    /// Typed `capture.completed` span in microseconds; `None` when the event carries none.
    pub(crate) capture_acquire_us: Option<u64>,
    /// #503 PERF-GATE (the coordinator's rulings of 12-05, 1): the event's action is `input.tap`,
    /// judged as the shadow measurement judges a touch response's.
    pub(crate) tap: bool,
    /// #503 PERF-GATE (ruling 2): the instance is a handset (a phone, of any device system) by its
    /// registration (`RegisteredInstance::handset_system`); an emulator and a fixture are not.
    pub(crate) handset: bool,
}

/// What the pipeline samples say at a tick without a fresh sample (performance-control.md,
/// "Recovery without evidence").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PipelineActivity {
    /// No pipeline sample lies within the control freshness window before the tick.
    pub(crate) quiet: bool,
    /// #503 PERF-GATE (the coordinator's rulings of 12-05, 10): a pipeline sample lies within the
    /// latest `OWNED_WORK_PIPELINE_WINDOW_MS` before the tick; only then do a lease and an admitted
    /// dispatch count as owned work.
    pub(crate) recent: bool,
}

#[derive(Clone)]
struct PendingPipelineMeasurement {
    instance_id: String,
    started_at_unix_ms: u64,
    frame_id: Option<FrameId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawProcessSample {
    pub(crate) pid: u32,
    pub(crate) process_name: String,
    pub(crate) ownership: PerformanceProcessOwnership,
    pub(crate) cpu_basis_points: u16,
    pub(crate) working_set_bytes: u64,
    pub(crate) peak_working_set_bytes: Option<u64>,
    pub(crate) process_created_at_windows_100ns: Option<u64>,
    pub(crate) io_bytes_per_second: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawSystemSample {
    pub(crate) observed_at_unix_ms: u64,
    pub(crate) cpu_total_basis_points: u16,
    pub(crate) cpu_per_core_basis_points: Vec<u16>,
    pub(crate) ram_used_basis_points: u16,
    pub(crate) disk_queue_depth_milli: Option<u32>,
    pub(crate) disk_latency_micros: Option<u64>,
    pub(crate) gpu_basis_points: Option<u16>,
    pub(crate) foreground: Option<PerformanceForegroundSummary>,
    pub(crate) owned_processes: Vec<RawProcessSample>,
    pub(crate) third_party_high_load: Vec<RawProcessSample>,
    pub(crate) unavailable_metrics: Vec<PerformanceMetric>,
}

/// The operating system's sampler; #503 NOISE-A: it reads `owned_images` at each sample.
pub(crate) fn system_performance_sampler(
    gpu: GpuAggregate,
    owned_images: OwnedImages,
) -> Result<Box<dyn HostSampler>, Code> {
    actingcommand_host_metrics::system_sampler(gpu, owned_images)
}

/// #503 NOISE-A (register §1.552): the images of the processes the registered `instances` run
/// beside the Runtime, which the process sampler counts as owned. Of each instance of a device
/// (no fixture simulation): the debug-bridge executables of its input and its capture. Of each
/// emulator instance (no handset) whose installation root is known (configured, or the root its
/// vendor tool, a debug bridge or its capture library lies under, as the device layer reads it
/// from the path): the images the device layer names for that root. Reads nothing from the disk.
pub(crate) fn owned_process_images(instances: &[ResolvedExecutionInstance]) -> OwnedImageSet {
    let mut images = OwnedImageSet::default();
    for instance in instances {
        if instance.provenance() != ExecutionBackendProvenance::PhysicalDevice {
            continue;
        }
        let configuration = instance.configuration();
        let mut tools = Vec::new();
        if let Some(configuration) = configuration {
            for adb in [&configuration.input_adb, &configuration.capture_adb] {
                images = images.with_path(adb);
                tools.push(std::path::PathBuf::from(adb));
            }
            tools.extend(configuration.configured_capture_dll.iter().cloned());
        }
        let endpoint = instance.adb_endpoint();
        if endpoint
            .and_then(ResolvedInstanceEndpoint::bound)
            .is_some_and(|bound| bound.handset().is_some())
        {
            continue;
        }
        if let Some(discovered) = endpoint.and_then(|endpoint| endpoint.discovered_binding()) {
            tools.push(discovered.mumu_manager_path().to_path_buf());
        }
        let mut roots = configuration
            .and_then(|configuration| configuration.configured_mumu_root.clone())
            .into_iter()
            .collect::<Vec<_>>();
        for tool in &tools {
            roots.extend(mumu_installation_root(tool));
        }
        for root in roots {
            let named = mumu_instance_images(&root);
            for path in &named.paths {
                images = images.with_path(&path.to_string_lossy());
            }
            for (directory, rest) in &named.open_level_paths {
                images = images
                    .with_open_level_path(&directory.to_string_lossy(), &rest.to_string_lossy());
            }
            for name in named.names {
                images = images.with_name(name);
            }
        }
    }
    images
}

#[derive(Debug, Clone)]
pub(crate) enum PerformanceSemanticEvent {
    PressureStarted(PerformancePressureEventData),
    PressureEnded(PerformancePressureEventData),
    StutterDetected(PerformanceStutterEventData),
    Summary(Box<PerformanceSummaryEventData>),
    MonitorDegraded(PerformanceMonitorStateEventData),
    MonitorRecovered(PerformanceMonitorStateEventData),
    BalanceChanged(PerformanceControlEventData),
    /// Workflow #385 P-m (register P1): one stage transition of the shadow measurement,
    /// its `perf_stage_changed` outcome.
    PacingChanged {
        observed_at_unix_ms: u64,
        outcome: Outcome,
    },
}

impl PerformanceSemanticEvent {
    pub(crate) fn severity(&self) -> EventSeverity {
        match self {
            Self::PressureStarted(data) => match data.pressure.severity {
                PerformancePressureSeverity::Elevated => EventSeverity::Warning,
                PerformancePressureSeverity::High => EventSeverity::Error,
                PerformancePressureSeverity::Critical => EventSeverity::Error,
            },
            Self::PressureEnded(_) | Self::Summary(_) | Self::MonitorRecovered(_) => {
                EventSeverity::Info
            }
            Self::MonitorDegraded(data) if data.terminal => EventSeverity::Error,
            Self::BalanceChanged(data)
                if data.deadline_disposition
                    == Some(PerformanceDeadlineDisposition::CapacityFailure)
                    || data.level.rank() >= PerformanceControlLevel::QosReduced.rank() =>
            {
                EventSeverity::Error
            }
            Self::BalanceChanged(data)
                if data.recovery || data.level == PerformanceControlLevel::Normal =>
            {
                EventSeverity::Info
            }
            Self::StutterDetected(_) | Self::MonitorDegraded(_) => EventSeverity::Warning,
            Self::BalanceChanged(_) => EventSeverity::Warning,
            // The record's severity is its outcome's category, info.
            Self::PacingChanged { .. } => EventSeverity::Info,
        }
    }

    pub(crate) fn event_type(&self) -> EventType {
        match self {
            Self::PressureStarted(_) => EventType::PerformancePressureStarted,
            Self::PressureEnded(_) => EventType::PerformancePressureEnded,
            Self::StutterDetected(_) => EventType::PerformanceStutterDetected,
            Self::Summary(_) => EventType::PerformanceSummary,
            Self::MonitorDegraded(_) => EventType::PerformanceMonitorDegraded,
            Self::MonitorRecovered(_) => EventType::PerformanceMonitorRecovered,
            Self::BalanceChanged(_) => EventType::PerformanceBalanceChanged,
            Self::PacingChanged { .. } => EventType::PerformancePacingChanged,
        }
    }

    pub(crate) fn observed_at_unix_ms(&self) -> u64 {
        match self {
            Self::PressureStarted(data) | Self::PressureEnded(data) => data.observed_at_unix_ms,
            Self::StutterDetected(data) => data.observed_at_unix_ms,
            Self::Summary(data) => data.context.window_end_unix_ms,
            Self::MonitorDegraded(data) | Self::MonitorRecovered(data) => data.observed_at_unix_ms,
            Self::BalanceChanged(data) => data.observed_at_unix_ms,
            Self::PacingChanged {
                observed_at_unix_ms,
                ..
            } => *observed_at_unix_ms,
        }
    }

    /// The ledger payload of this observation event.
    pub(crate) fn payload(&self) -> PerformancePayloadDraft {
        match self {
            Self::PressureStarted(data) => {
                PerformancePayloadDraft::pressure_started(data.clone(), AuditInput::new())
            }
            Self::PressureEnded(data) => {
                PerformancePayloadDraft::pressure_ended(data.clone(), AuditInput::new())
            }
            Self::StutterDetected(data) => {
                PerformancePayloadDraft::stutter_detected(data.clone(), AuditInput::new())
            }
            Self::Summary(data) => {
                PerformancePayloadDraft::summary(data.as_ref().clone(), AuditInput::new())
            }
            Self::MonitorDegraded(data) => {
                PerformancePayloadDraft::monitor_degraded(data.clone(), AuditInput::new())
            }
            Self::MonitorRecovered(data) => {
                PerformancePayloadDraft::monitor_recovered(data.clone(), AuditInput::new())
            }
            Self::BalanceChanged(data) => {
                PerformancePayloadDraft::balance_changed(data.clone(), AuditInput::new())
            }
            Self::PacingChanged { outcome, .. } => {
                PerformancePayloadDraft::pacing_changed(outcome.clone(), AuditInput::new())
            }
        }
    }
}

pub(crate) struct PerformanceTick {
    pub(crate) events: Vec<PerformanceSemanticEvent>,
    pub(crate) stop_sampling: bool,
}

#[derive(Clone, Copy)]
enum MonitorFailureDomain {
    Sampler,
    Pipeline,
}

#[derive(Clone)]
struct ActivePressure {
    record: PerformancePressureRecord,
    event_id: Option<EventId>,
    /// Consecutive samples that failed the end threshold since the last one that held it.
    below_end_samples: u16,
}

/// A start streak still shorter than the configured sample count; nothing is recorded yet.
#[derive(Clone)]
struct PendingPressure {
    record: PerformancePressureRecord,
    samples: u16,
}

#[derive(Clone)]
struct TimedEventReference {
    observed_at_unix_ms: u64,
    event_id: EventId,
}

pub(crate) struct PerformanceMonitor {
    capacity: Option<capacity::CapacityMonitor>,
    config: Option<PerformanceMonitorConfig>,
    sampler: Option<Box<dyn HostSampler>>,
    sampler_start_error: Option<Code>,
    system_samples: VecDeque<RawSystemSample>,
    pipeline_samples: VecDeque<PipelinePerformanceSignal>,
    active_pressures: BTreeMap<PerformancePressureKind, ActivePressure>,
    pending_pressures: BTreeMap<PerformancePressureKind, PendingPressure>,
    event_references: VecDeque<TimedEventReference>,
    degraded_metrics: BTreeSet<PerformanceMetric>,
    capture_starts: BTreeMap<FrameId, PendingPipelineMeasurement>,
    recognition_starts: BTreeMap<RecognitionId, PendingPipelineMeasurement>,
    action_starts: BTreeMap<ActionId, PendingPipelineMeasurement>,
    last_capture_completed: BTreeMap<String, u64>,
    health: PerformanceMonitorHealth,
    consecutive_sampler_failures: u16,
    consecutive_pipeline_failures: u16,
    sampling_stopped: bool,
    pipeline_stopped: bool,
    last_summary_unix_ms: Option<u64>,
    last_control_sample_unix_ms: Option<u64>,
    previous_ledger_sample: Option<GlobalLedgerCommitSnapshot>,
    /// Workflow #385 P-m: the shadow measurement; it evaluates only while the counters are
    /// enabled and acts on nothing.
    pacing: PacingShadow,
    /// #503 NOISE-A: the handle the system sampler reads its owned images from; the host fills
    /// it once its provider is installed (`hand_over_owned_images`).
    owned_images: OwnedImages,
}

impl PerformanceMonitor {
    #[cfg(test)]
    pub(crate) fn replace_capacity_sampler_for_test(&mut self, sampler: Box<dyn HostSampler>) {
        self.sampler = Some(sampler);
    }

    pub(crate) fn disabled() -> Self {
        Self {
            capacity: None,
            config: None,
            sampler: None,
            sampler_start_error: None,
            system_samples: VecDeque::new(),
            pipeline_samples: VecDeque::new(),
            active_pressures: BTreeMap::new(),
            pending_pressures: BTreeMap::new(),
            event_references: VecDeque::new(),
            degraded_metrics: BTreeSet::new(),
            capture_starts: BTreeMap::new(),
            recognition_starts: BTreeMap::new(),
            action_starts: BTreeMap::new(),
            last_capture_completed: BTreeMap::new(),
            health: PerformanceMonitorHealth::Unavailable,
            consecutive_sampler_failures: 0,
            consecutive_pipeline_failures: 0,
            sampling_stopped: false,
            pipeline_stopped: false,
            last_summary_unix_ms: None,
            last_control_sample_unix_ms: None,
            previous_ledger_sample: None,
            pacing: PacingShadow::default(),
            owned_images: OwnedImages::default(),
        }
    }

    pub(crate) fn enabled(
        mut config: PerformanceMonitorConfig,
        sampler: Result<Box<dyn HostSampler>, Code>,
    ) -> RuntimeHostResult<Self> {
        config
            .owned_processes
            .entry(std::process::id())
            .or_insert_with(|| "actingcommand-runtime".to_owned());
        config.validate()?;
        let (sampler, sampler_start_error) = match sampler {
            Ok(sampler) => (Some(sampler), None),
            Err(error) => (None, Some(error)),
        };
        Ok(Self {
            capacity: None,
            config: Some(config),
            sampler,
            sampler_start_error,
            system_samples: VecDeque::new(),
            pipeline_samples: VecDeque::new(),
            active_pressures: BTreeMap::new(),
            pending_pressures: BTreeMap::new(),
            event_references: VecDeque::new(),
            degraded_metrics: BTreeSet::new(),
            capture_starts: BTreeMap::new(),
            recognition_starts: BTreeMap::new(),
            action_starts: BTreeMap::new(),
            last_capture_completed: BTreeMap::new(),
            health: PerformanceMonitorHealth::Unavailable,
            consecutive_sampler_failures: 0,
            consecutive_pipeline_failures: 0,
            sampling_stopped: false,
            pipeline_stopped: false,
            last_summary_unix_ms: None,
            last_control_sample_unix_ms: None,
            previous_ledger_sample: None,
            pacing: PacingShadow::default(),
            owned_images: OwnedImages::default(),
        })
    }

    /// #503 NOISE-A (register §1.552): hands the system sampler the images of the processes the
    /// provider's instances run (`owned_process_images`), which it counts as owned from its next
    /// sample on. Kept in memory only; a monitor without counters has no sampler to read them.
    pub(crate) fn hand_over_owned_images(&self, images: OwnedImageSet) {
        self.owned_images.replace(images);
    }

    pub(crate) fn sample_interval(&self) -> Option<Duration> {
        self.capacity
            .as_ref()
            .map(|capacity| capacity.interval)
            .or_else(|| self.config.as_ref().map(|config| config.sample_interval))
    }

    /// Workflow #513 (`contracts/performance-control.md`, "The sampling period"): the period the
    /// sleep after this tick lasts, taken before the tick's capacity sample, which stays fresh for
    /// two of it: until the next tick samples, never for a period that is over.
    pub(crate) fn take_capacity_interval(&mut self, interval: Duration) {
        if let Some(capacity) = self.capacity.as_mut() {
            capacity.interval = interval;
        }
    }

    /// Workflow #513: the same period, taken once this tick's samples were judged: the controller's
    /// freshness window looks back over the period that ended at the tick, so it follows the
    /// period in effect from the next tick on.
    pub(crate) fn take_sample_interval(&mut self, interval: Duration) {
        if let Some(config) = self.config.as_mut() {
            config.sample_interval = interval;
        }
    }

    /// Called before the tick's events are appended; its summary belongs to the next window.
    pub(crate) fn attach_ledger_sample(
        &mut self,
        tick: &mut PerformanceTick,
        ledger: &GlobalLedger,
    ) -> RuntimeHostResult<()> {
        for event in &mut tick.events {
            if let PerformanceSemanticEvent::Summary(data) = event {
                let sample = ledger.sample_commit_statistics().map_err(|_| {
                    RuntimeHostError::fatal(
                        RuntimeErrorCode::LedgerFailure,
                        HostLocation::SamplePerformanceLedger,
                        RuntimeErrorCode::LedgerFailure,
                    )
                })?;
                data.ledger_commits = Some(match sample {
                    GlobalLedgerCommitObservation::Available(current) => {
                        let result =
                            ledger_commit_window(self.previous_ledger_sample.as_ref(), &current);
                        self.previous_ledger_sample = Some(current);
                        result
                    }
                    GlobalLedgerCommitObservation::Unavailable(reason) => {
                        self.previous_ledger_sample = None;
                        PerformanceLedgerSample::Unavailable { reason }
                    }
                });
            }
        }
        Ok(())
    }

    pub(crate) fn accepts_pipeline_events(&self) -> bool {
        self.config.is_some() && !self.pipeline_stopped
    }

    /// The one time of a performance tick (`contracts/performance-control.md`, "A tick's time";
    /// the coordinator's ruling), settled while the tick holds the monitor's lock:
    /// `clock_unix_ms`, the clock read under that lock, or the time of the newest system or
    /// pipeline sample the monitor holds, whichever is latest.
    pub(crate) fn tick_time(&self, clock_unix_ms: u64) -> u64 {
        let system = self
            .system_samples
            .back()
            .map(|sample| sample.observed_at_unix_ms);
        let pipeline = self
            .pipeline_samples
            .back()
            .map(|sample| sample.observed_at_unix_ms);
        system
            .into_iter()
            .chain(pipeline)
            .fold(clock_unix_ms, u64::max)
    }

    pub(crate) fn tick(&mut self, observed_at_unix_ms: u64) -> RuntimeHostResult<PerformanceTick> {
        if self.sampling_stopped {
            return Ok(PerformanceTick {
                events: Vec::new(),
                stop_sampling: true,
            });
        }
        let Some(config) = self.config.clone() else {
            return Err(performance_fatal(
                HostCode::PerformanceMonitorDisabled,
                HostLocation::SamplePerformanceMonitor,
            ));
        };
        let sample = if let Some(error) = self.sampler_start_error.take() {
            Err(error)
        } else if let Some(sampler) = self.sampler.as_mut() {
            sampler.sample(
                observed_at_unix_ms,
                &config.owned_processes,
                config.top_process_count,
                ProcessLoadThresholds {
                    cpu_basis_points: config.thresholds.process_cpu_start_basis_points,
                    io_bytes_per_second: config.thresholds.process_io_start_bytes_per_second,
                    min_coverage_basis_points: config.process_coverage_min_basis_points,
                },
            )
        } else {
            Err(HostCode::PerformanceSamplerUnavailable.code())
        };
        match sample {
            Ok(sample) => self.ingest_system_sample(raw_system_sample(sample)),
            Err(code) => self.ingest_monitor_failure(
                observed_at_unix_ms,
                Outcome::new(code),
                host_metrics(),
                MonitorFailureDomain::Sampler,
            ),
        }
    }

    /// Keeps one pipeline sample. A producer hands its record over once its append let go of its
    /// gate, so two threads' records can come here in the other order than their times: the
    /// earlier one is kept at the time of the newest sample before it, its spans as measured, and
    /// the ring stays in time order (the coordinator's ruling).
    pub(crate) fn record_pipeline_signal(
        &mut self,
        mut signal: PipelinePerformanceSignal,
    ) -> RuntimeHostResult<Vec<PerformanceSemanticEvent>> {
        signal.validate()?;
        let Some(config) = self.config.as_ref() else {
            return Err(performance_fatal(
                HostCode::PerformanceMonitorDisabled,
                HostLocation::RecordPerformancePipelineSignal,
            ));
        };
        if self.pipeline_stopped {
            return Err(performance_fatal(
                HostCode::PerformanceMonitorUnavailable,
                HostLocation::RecordPerformancePipelineSignal,
            ));
        }
        if let Some(newest) = self.pipeline_samples.back() {
            signal.observed_at_unix_ms = signal.observed_at_unix_ms.max(newest.observed_at_unix_ms);
        }
        let mut events = Vec::new();
        if signal
            .frame_gap_ms
            .is_some_and(|frame_gap_ms| frame_gap_ms >= config.thresholds.stutter_frame_gap_ms)
        {
            events.push(PerformanceSemanticEvent::StutterDetected(
                PerformanceStutterEventData {
                    instance_id: signal.instance_id.clone(),
                    observed_at_unix_ms: signal.observed_at_unix_ms,
                    frame_gap_ms: signal.frame_gap_ms.ok_or_else(|| {
                        performance_fatal(
                            HostCode::PerformanceFrameGapMissing,
                            HostLocation::RecordPerformancePipelineSignal,
                        )
                    })?,
                    capture_latency_ms: signal.capture_latency_ms,
                    recognition_latency_ms: signal.recognition_latency_ms,
                    action_effect_latency_ms: signal.action_effect_latency_ms,
                },
            ));
        }
        self.pipeline_samples.push_back(signal);
        trim_queue(
            &mut self.pipeline_samples,
            config.max_pipeline_samples,
            |sample| sample.observed_at_unix_ms,
            config.context_window,
        )?;
        Ok(events)
    }

    pub(crate) fn observe_pipeline_event(
        &mut self,
        observation: PipelineEventObservation,
    ) -> RuntimeHostResult<Vec<PerformanceSemanticEvent>> {
        if self.config.is_none() || self.pipeline_stopped {
            return Ok(Vec::new());
        }
        validate_pipeline_observation(&observation)?;
        let maximum = self
            .config
            .as_ref()
            .ok_or_else(|| {
                performance_fatal(
                    HostCode::PerformanceMonitorDisabled,
                    HostLocation::ObservePerformancePipelineEvent,
                )
            })?
            .max_pipeline_samples;
        match observation.event_type {
            EventType::CaptureRequested => {
                let frame_id = required_frame_id(&observation)?;
                insert_pending(
                    &mut self.capture_starts,
                    frame_id,
                    PendingPipelineMeasurement {
                        instance_id: observation.instance_id,
                        started_at_unix_ms: observation.observed_at_unix_ms,
                        frame_id: Some(frame_id),
                    },
                    maximum,
                )?;
                Ok(Vec::new())
            }
            EventType::CaptureCompleted => {
                let frame_id = required_frame_id(&observation)?;
                let pending = take_pending(&mut self.capture_starts, &frame_id)?;
                validate_pending_instance(&pending, &observation.instance_id)?;
                let capture_latency_ms =
                    elapsed_ms(pending.started_at_unix_ms, observation.observed_at_unix_ms)?;
                // A run's frame and an observer's of one instance complete on two threads, so they
                // can come here in the other order than their times, or at one time: the later
                // time stays the instance's newest completion, and a completion not after it has
                // no gap (the coordinator's ruling).
                let completed = observation.observed_at_unix_ms;
                let previous = self
                    .last_capture_completed
                    .get(&observation.instance_id)
                    .copied();
                self.last_capture_completed.insert(
                    observation.instance_id.clone(),
                    previous.map_or(completed, |previous| previous.max(completed)),
                );
                let frame_gap_ms = previous
                    .and_then(|previous| completed.checked_sub(previous))
                    .filter(|gap_ms| *gap_ms > 0);
                if self.last_capture_completed.len() > maximum {
                    return Err(performance_fatal(
                        HostCode::PerformanceInstanceTrackingExhausted,
                        HostLocation::ObservePerformancePipelineEvent,
                    ));
                }
                let mut signal = PipelinePerformanceSignal::observed(
                    observation.instance_id,
                    observation.observed_at_unix_ms,
                    frame_gap_ms,
                    Some(capture_latency_ms),
                    None,
                    None,
                )?;
                signal.capture_acquire_us = observation.capture_acquire_us;
                // #503 PERF-GATE (ruling 2): a handset's acquisition is kept, never scored.
                signal.capture_acquire_scores = !observation.handset;
                self.record_pipeline_signal(signal)
            }
            EventType::CaptureFailed => {
                let frame_id = required_frame_id(&observation)?;
                let pending = take_pending(&mut self.capture_starts, &frame_id)?;
                validate_pending_instance(&pending, &observation.instance_id)?;
                let capture_latency_ms =
                    elapsed_ms(pending.started_at_unix_ms, observation.observed_at_unix_ms)?;
                self.record_pipeline_signal(PipelinePerformanceSignal::observed(
                    observation.instance_id,
                    observation.observed_at_unix_ms,
                    None,
                    Some(capture_latency_ms),
                    None,
                    None,
                )?)
            }
            EventType::RecognitionRequested => {
                let recognition_id = required_recognition_id(&observation)?;
                let frame_id = required_frame_id(&observation)?;
                insert_pending(
                    &mut self.recognition_starts,
                    recognition_id,
                    PendingPipelineMeasurement {
                        instance_id: observation.instance_id,
                        started_at_unix_ms: observation.observed_at_unix_ms,
                        frame_id: Some(frame_id),
                    },
                    maximum,
                )?;
                Ok(Vec::new())
            }
            EventType::RecognitionCompleted => {
                let recognition_id = required_recognition_id(&observation)?;
                let frame_id = required_frame_id(&observation)?;
                let pending = take_pending(&mut self.recognition_starts, &recognition_id)?;
                validate_pending_instance(&pending, &observation.instance_id)?;
                if pending.frame_id != Some(frame_id) {
                    return Err(performance_fatal(
                        HostCode::PerformancePipelineIdentityConflict,
                        HostLocation::ObservePerformancePipelineEvent,
                    ));
                }
                let recognition_latency_ms =
                    elapsed_ms(pending.started_at_unix_ms, observation.observed_at_unix_ms)?;
                self.record_pipeline_signal(PipelinePerformanceSignal::observed(
                    observation.instance_id,
                    observation.observed_at_unix_ms,
                    None,
                    None,
                    Some(recognition_latency_ms),
                    None,
                )?)
            }
            EventType::RecognitionFailed => {
                let recognition_id = required_recognition_id(&observation)?;
                let pending = take_pending(&mut self.recognition_starts, &recognition_id)?;
                validate_pending_instance(&pending, &observation.instance_id)?;
                let recognition_latency_ms =
                    elapsed_ms(pending.started_at_unix_ms, observation.observed_at_unix_ms)?;
                self.record_pipeline_signal(PipelinePerformanceSignal::observed(
                    observation.instance_id,
                    observation.observed_at_unix_ms,
                    None,
                    None,
                    Some(recognition_latency_ms),
                    None,
                )?)
            }
            EventType::TaskEffectIntent => {
                let action_id = required_action_id(&observation)?;
                insert_pending(
                    &mut self.action_starts,
                    action_id,
                    PendingPipelineMeasurement {
                        instance_id: observation.instance_id,
                        started_at_unix_ms: observation.observed_at_unix_ms,
                        frame_id: observation.frame_id,
                    },
                    maximum,
                )?;
                Ok(Vec::new())
            }
            EventType::TaskEffectCompleted => {
                let action_id = required_action_id(&observation)?;
                // #503 NOISE-A (register §1.552): a completion whose action has no pending intent
                // is an effect without an input, the application step's of
                // `contracts/application-lifecycle.md`, which records no `task.effect_intent`. It
                // is not measured and is no pairing failure.
                let Some(pending) = self.action_starts.remove(&action_id) else {
                    return Ok(Vec::new());
                };
                validate_pending_instance(&pending, &observation.instance_id)?;
                let action_effect_latency_ms =
                    elapsed_ms(pending.started_at_unix_ms, observation.observed_at_unix_ms)?;
                self.record_pipeline_signal(PipelinePerformanceSignal::observed(
                    observation.instance_id,
                    observation.observed_at_unix_ms,
                    None,
                    None,
                    None,
                    Some(action_effect_latency_ms),
                )?)
            }
            EventType::InputCommitted => match observation.touch_response_us {
                Some(touch_response_us) => {
                    let mut signal = PipelinePerformanceSignal::measured(
                        observation.instance_id,
                        observation.observed_at_unix_ms,
                    )
                    .with_touch_response(touch_response_us)?;
                    // #503 PERF-GATE (rulings 1 and 2): a gesture's span holds its own declared
                    // duration and a handset's the phone's time; both are kept, only an emulator's
                    // or a fixture's tap scores.
                    signal.touch_response_scores = observation.tap && !observation.handset;
                    self.record_pipeline_signal(signal)
                }
                None => Ok(Vec::new()),
            },
            EventType::TaskStepFinished => {
                if let Some(action_id) = observation.action_id {
                    self.action_starts.remove(&action_id);
                }
                Ok(Vec::new())
            }
            EventType::TaskCompleted | EventType::TaskFailed | EventType::TaskCancelled => {
                self.capture_starts
                    .retain(|_, pending| pending.instance_id != observation.instance_id);
                self.recognition_starts
                    .retain(|_, pending| pending.instance_id != observation.instance_id);
                self.action_starts
                    .retain(|_, pending| pending.instance_id != observation.instance_id);
                Ok(Vec::new())
            }
            _ => Ok(Vec::new()),
        }
    }

    pub(crate) fn context(
        &self,
        instance_id: &str,
        window_end_unix_ms: u64,
    ) -> RuntimeHostResult<PerformanceContext> {
        if instance_id.is_empty() || window_end_unix_ms == 0 {
            return Err(performance_fatal(
                HostCode::PerformanceContextQueryInvalid,
                HostLocation::ReadPerformanceContext,
            ));
        }
        self.context_for(Some(instance_id), window_end_unix_ms)
    }

    /// `None` folds the pipeline samples of every instance alias: the host-level summary.
    fn context_for(
        &self,
        instance_id: Option<&str>,
        window_end_unix_ms: u64,
    ) -> RuntimeHostResult<PerformanceContext> {
        let Some(config) = self.config.as_ref() else {
            return Ok(PerformanceContext::unavailable(window_end_unix_ms));
        };
        let window_ms = duration_ms(config.context_window)?;
        let window_start_unix_ms = window_end_unix_ms.saturating_sub(window_ms).max(1);
        let samples = self
            .system_samples
            .iter()
            .filter(|sample| {
                (window_start_unix_ms..=window_end_unix_ms).contains(&sample.observed_at_unix_ms)
            })
            .collect::<Vec<_>>();
        let pipeline = self
            .pipeline_samples
            .iter()
            .filter(|sample| {
                instance_id.is_none_or(|instance_id| sample.instance_id == instance_id)
                    && (window_start_unix_ms..=window_end_unix_ms)
                        .contains(&sample.observed_at_unix_ms)
            })
            .collect::<Vec<_>>();
        let related_event_ids = self
            .event_references
            .iter()
            .filter(|reference| {
                (window_start_unix_ms..=window_end_unix_ms).contains(&reference.observed_at_unix_ms)
            })
            .map(|reference| reference.event_id)
            .chain(
                self.active_pressures
                    .values()
                    .filter_map(|pressure| pressure.event_id),
            )
            .collect::<BTreeSet<_>>()
            .into_iter()
            .take(128)
            .collect::<Vec<_>>();
        if samples.is_empty() && pipeline.is_empty() && related_event_ids.is_empty() {
            return Ok(PerformanceContext::unavailable(window_end_unix_ms));
        }
        let unavailable_metrics = if samples.is_empty() {
            all_metrics()
        } else {
            samples
                .iter()
                .flat_map(|sample| sample.unavailable_metrics.iter().copied())
                .chain(self.degraded_metrics.iter().copied())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
        };
        let health = match self.health {
            _ if samples.is_empty() => PerformanceMonitorHealth::Unavailable,
            PerformanceMonitorHealth::Degraded => PerformanceMonitorHealth::Degraded,
            _ if unavailable_metrics.is_empty() => PerformanceMonitorHealth::Healthy,
            _ => PerformanceMonitorHealth::Partial,
        };
        let pressures = summarize_pressures(&samples, &config.thresholds)?;
        let mut disk_queues = samples
            .iter()
            .filter_map(|sample| sample.disk_queue_depth_milli)
            .collect::<Vec<_>>();
        let mut disk_latencies = samples
            .iter()
            .filter_map(|sample| sample.disk_latency_micros)
            .collect::<Vec<_>>();
        let context = PerformanceContext {
            window_start_unix_ms,
            window_end_unix_ms,
            health,
            sample_count: u32::try_from(samples.len()).map_err(|_| {
                performance_fatal(
                    HostCode::PerformanceSampleCountOverflow,
                    HostLocation::ReadPerformanceContext,
                )
            })?,
            unavailable_metrics,
            pressures,
            max_cpu_basis_points: samples
                .iter()
                .map(|sample| sample.cpu_total_basis_points)
                .max(),
            max_ram_basis_points: samples
                .iter()
                .map(|sample| sample.ram_used_basis_points)
                .max(),
            disk_queue_depth_p95_milli: percentile_95(&mut disk_queues),
            disk_latency_p95_micros: percentile_95(&mut disk_latencies),
            max_gpu_basis_points: samples
                .iter()
                .filter_map(|sample| sample.gpu_basis_points)
                .max(),
            max_frame_gap_ms: pipeline
                .iter()
                .filter_map(|sample| sample.frame_gap_ms)
                .max(),
            max_capture_latency_ms: pipeline
                .iter()
                .filter_map(|sample| sample.capture_latency_ms)
                .max(),
            max_recognition_latency_ms: pipeline
                .iter()
                .filter_map(|sample| sample.recognition_latency_ms)
                .max(),
            max_action_effect_latency_ms: pipeline
                .iter()
                .filter_map(|sample| sample.action_effect_latency_ms)
                .max(),
            max_touch_response_us: pipeline
                .iter()
                .filter_map(|sample| sample.touch_response_us)
                .max(),
            max_capture_acquire_us: pipeline
                .iter()
                .filter_map(|sample| sample.capture_acquire_us)
                .max(),
            related_event_ids,
        };
        context.validate().map_err(|_| {
            performance_fatal(
                HostCode::PerformanceContextInvalid,
                HostLocation::ReadPerformanceContext,
            )
        })?;
        Ok(context)
    }

    pub(crate) fn control_observation(
        &mut self,
        observed_at_unix_ms: u64,
    ) -> RuntimeHostResult<Option<PerformanceControlObservation>> {
        if observed_at_unix_ms == 0 {
            return Err(performance_fatal(
                HostCode::PerformanceControlTimeInvalid,
                HostLocation::ReadPerformanceControlObservation,
            ));
        }
        let freshness_ms =
            self.control_freshness_ms(HostLocation::ReadPerformanceControlObservation)?;
        if self
            .system_samples
            .back()
            .is_some_and(|sample| sample.observed_at_unix_ms > observed_at_unix_ms)
            || self
                .pipeline_samples
                .back()
                .is_some_and(|sample| sample.observed_at_unix_ms > observed_at_unix_ms)
        {
            return Err(performance_fatal(
                HostCode::PerformanceControlSampleTimeInvalid,
                HostLocation::ReadPerformanceControlObservation,
            ));
        }
        let last_sample = self.last_control_sample_unix_ms;
        // Since 0.12.179 (`actingd-config` 60): a signal the slow judgment holds slow on its
        // instance scores nothing there until it recovers; its spans stay in the samples.
        let exempt = self.pacing.host_score_exemptions();
        let latest_system = self.system_samples.back().filter(|sample| {
            is_fresh_control_sample(
                sample.observed_at_unix_ms,
                observed_at_unix_ms,
                last_sample,
                freshness_ms,
            )
        });
        let pipeline = self
            .pipeline_samples
            .iter()
            .rev()
            .take(64)
            .filter(|sample| {
                is_fresh_control_sample(
                    sample.observed_at_unix_ms,
                    observed_at_unix_ms,
                    last_sample,
                    freshness_ms,
                )
            });
        let responsiveness = pipeline
            .filter_map(|sample| pipeline_responsiveness_basis_points(sample, &exempt))
            .min();
        let third_party_pressure = latest_system.and_then(|sample| {
            let process_metrics_available = !sample.unavailable_metrics.iter().any(|metric| {
                matches!(
                    metric,
                    PerformanceMetric::ProcessCpu | PerformanceMetric::ProcessIo
                )
            });
            process_metrics_available.then(|| third_party_pressure_basis_points(sample))
        });
        // #503 PERF-GATE (since 0.12.133; the coordinator's rulings of 12-05, 7 and 8): a fresh
        // system sample is an observation whether or not its process metrics could be read; with
        // no fresh score it targets Normal. Its unknown pressure stays `None`, never 0.
        if responsiveness.is_none() && latest_system.is_none() {
            return Ok(None);
        }
        let source_sample_unix_ms = latest_system
            .map(|sample| sample.observed_at_unix_ms)
            .into_iter()
            .chain(
                self.pipeline_samples
                    .iter()
                    .rev()
                    .take(64)
                    .filter(|sample| {
                        is_fresh_control_sample(
                            sample.observed_at_unix_ms,
                            observed_at_unix_ms,
                            last_sample,
                            freshness_ms,
                        ) && pipeline_responsiveness_basis_points(sample, &exempt).is_some()
                    })
                    .map(|sample| sample.observed_at_unix_ms),
            )
            .max()
            .ok_or_else(|| {
                performance_fatal(
                    HostCode::PerformanceControlSampleMissing,
                    HostLocation::ReadPerformanceControlObservation,
                )
            })?;
        self.last_control_sample_unix_ms = Some(source_sample_unix_ms);
        Ok(Some(PerformanceControlObservation {
            observed_at_unix_ms: source_sample_unix_ms,
            host_responsiveness_basis_points: responsiveness,
            third_party_pressure_basis_points: third_party_pressure,
            foreground_fullscreen: latest_system
                .and_then(|sample| sample.foreground.as_ref())
                .is_some_and(|foreground| foreground.fullscreen),
        }))
    }

    /// True when no pipeline sample lies within the control freshness window before `now`: the
    /// Runtime drove no measured device work there.
    pub(crate) fn pipeline_quiet(&self, observed_at_unix_ms: u64) -> RuntimeHostResult<bool> {
        let freshness_ms = self.control_freshness_ms(HostLocation::ReadPerformancePipelineQuiet)?;
        // The ring is in time order (`record_pipeline_signal`), so `back` is newest.
        Ok(self.pipeline_samples.back().is_none_or(|sample| {
            observed_at_unix_ms.saturating_sub(sample.observed_at_unix_ms) > freshness_ms
        }))
    }

    /// #503 PERF-GATE (since 0.12.133; the coordinator's rulings of 12-05, 10): what the newest
    /// pipeline sample says at a tick without a fresh sample. The ring only drops from its front
    /// and never its newest sample, so its last entry is the newest the monitor ever took.
    pub(crate) fn pipeline_activity(
        &self,
        observed_at_unix_ms: u64,
    ) -> RuntimeHostResult<PipelineActivity> {
        Ok(PipelineActivity {
            quiet: self.pipeline_quiet(observed_at_unix_ms)?,
            recent: self.pipeline_samples.back().is_some_and(|sample| {
                observed_at_unix_ms.saturating_sub(sample.observed_at_unix_ms)
                    <= crate::performance_control::OWNED_WORK_PIPELINE_WINDOW_MS
            }),
        })
    }

    /// The control freshness window: `control_freshness_multiplier` sample intervals. Workflow #513:
    /// a multiplier that fitted the period of the start may not fit a longer one an instruction
    /// sets; such a window has no end, as its value says, and stops nothing.
    fn control_freshness_ms(&self, operation: impl Into<Location>) -> RuntimeHostResult<u64> {
        let operation: Location = operation.into();
        let config = self
            .config
            .as_ref()
            .ok_or_else(|| performance_fatal(HostCode::PerformanceMonitorDisabled, operation))?;
        Ok(
            duration_ms(config.sample_interval)?
                .saturating_mul(config.control_freshness_multiplier),
        )
    }

    pub(crate) fn record_event_reference(
        &mut self,
        event: &PerformanceSemanticEvent,
        event_id: EventId,
    ) -> RuntimeHostResult<()> {
        let observed_at_unix_ms = event.observed_at_unix_ms();
        self.record_related_event(observed_at_unix_ms, event_id)?;
        if let PerformanceSemanticEvent::PressureStarted(data) = event
            && let Some(active) = self.active_pressures.get_mut(&data.pressure.kind)
        {
            active.event_id = Some(event_id);
        }
        Ok(())
    }

    /// Degrades the pipeline monitor for one failure, `failure` being its outcome.
    pub(crate) fn record_monitor_failure(
        &mut self,
        observed_at_unix_ms: u64,
        failure: Outcome,
        related_event_id: Option<EventId>,
    ) -> RuntimeHostResult<PerformanceTick> {
        if let Some(event_id) = related_event_id {
            self.record_related_event(observed_at_unix_ms, event_id)?;
        }
        self.ingest_monitor_failure(
            observed_at_unix_ms,
            failure,
            pipeline_metrics(),
            MonitorFailureDomain::Pipeline,
        )
    }

    pub(crate) fn record_pipeline_success(
        &mut self,
        observed_at_unix_ms: u64,
    ) -> RuntimeHostResult<Vec<PerformanceSemanticEvent>> {
        if self.pipeline_stopped || self.consecutive_pipeline_failures == 0 {
            return Ok(Vec::new());
        }
        self.consecutive_pipeline_failures = 0;
        for metric in pipeline_metrics() {
            self.degraded_metrics.remove(&metric);
        }
        if self.sampling_stopped
            || self.consecutive_sampler_failures > 0
            || !self.degraded_metrics.is_empty()
        {
            return Ok(Vec::new());
        }
        let Some(sample) = self.system_samples.back() else {
            return Ok(Vec::new());
        };
        self.health = sample_health(sample);
        Ok(vec![PerformanceSemanticEvent::MonitorRecovered(
            PerformanceMonitorStateEventData {
                observed_at_unix_ms,
                health: self.health,
                outcome: None,
                consecutive_failures: 0,
                terminal: false,
                unavailable_metrics: sample.unavailable_metrics.clone(),
            },
        )])
    }

    fn record_related_event(
        &mut self,
        observed_at_unix_ms: u64,
        event_id: EventId,
    ) -> RuntimeHostResult<()> {
        let config = self.config.as_ref().ok_or_else(|| {
            performance_fatal(
                HostCode::PerformanceMonitorDisabled,
                HostLocation::RecordPerformanceEventReference,
            )
        })?;
        self.event_references.push_back(TimedEventReference {
            observed_at_unix_ms,
            event_id,
        });
        while self.event_references.len() > config.max_event_references {
            self.event_references.pop_front();
        }
        Ok(())
    }

    fn ingest_system_sample(
        &mut self,
        sample: RawSystemSample,
    ) -> RuntimeHostResult<PerformanceTick> {
        let config = self.config.clone().ok_or_else(|| {
            performance_fatal(
                HostCode::PerformanceMonitorDisabled,
                HostLocation::IngestPerformanceSample,
            )
        })?;
        validate_raw_sample(&sample, &config)?;
        if self
            .system_samples
            .back()
            .is_some_and(|previous| previous.observed_at_unix_ms >= sample.observed_at_unix_ms)
        {
            return Err(performance_fatal(
                SharedCode::PerformanceSampleTimeInvalid,
                HostLocation::IngestPerformanceSample,
            ));
        }
        let previous_health = self.health;
        self.consecutive_sampler_failures = 0;
        for metric in host_metrics() {
            self.degraded_metrics.remove(&metric);
        }
        self.health = if self.pipeline_stopped
            || self.consecutive_pipeline_failures > 0
            || !self.degraded_metrics.is_empty()
        {
            PerformanceMonitorHealth::Degraded
        } else {
            sample_health(&sample)
        };
        self.system_samples.push_back(sample.clone());
        trim_queue(
            &mut self.system_samples,
            config.max_system_samples,
            |value| value.observed_at_unix_ms,
            config.context_window,
        )?;
        let mut events = self.update_pressures(&sample)?;
        if previous_health == PerformanceMonitorHealth::Degraded
            && self.health != PerformanceMonitorHealth::Degraded
        {
            events.push(PerformanceSemanticEvent::MonitorRecovered(
                PerformanceMonitorStateEventData {
                    observed_at_unix_ms: sample.observed_at_unix_ms,
                    health: self.health,
                    outcome: None,
                    consecutive_failures: 0,
                    terminal: false,
                    unavailable_metrics: sample.unavailable_metrics.clone(),
                },
            ));
        }
        // A capacity owner's tick records the one summary once this sample is ingested.
        if self.capacity.is_none() && self.summary_due(sample.observed_at_unix_ms, None)? {
            events.push(PerformanceSemanticEvent::Summary(Box::new(
                self.summary(sample.observed_at_unix_ms, None)?,
            )));
            self.last_summary_unix_ms = Some(sample.observed_at_unix_ms);
        }
        Ok(PerformanceTick {
            events,
            stop_sampling: false,
        })
    }

    /// The one "is a summary due now" decision fed by the system and the capacity tick:
    /// none recorded yet, the summary interval elapsed, a capacity state change, or a
    /// material capacity change at least `MATERIAL_SUMMARY_MIN_INTERVAL` after the last one.
    /// Since 0.12.198: or a sample that closes or opens the gate new business is admitted by, also
    /// where no volume kept its identity (another volume behind a path), which no state change
    /// tells. So the last recorded sample and the live one never differ in it, and each closing and
    /// opening is one summary that wakes the policy driver.
    fn summary_due(
        &self,
        now_unix_ms: u64,
        capacity: Option<&PerformanceCapacitySample>,
    ) -> RuntimeHostResult<bool> {
        let Some(previous) = self.last_summary_unix_ms else {
            return Ok(true);
        };
        let interval = self
            .config
            .as_ref()
            .map_or(DEFAULT_SUMMARY_INTERVAL, |config| config.summary_interval);
        let elapsed = now_unix_ms.saturating_sub(previous);
        let material_floor = duration_ms(capacity::MATERIAL_SUMMARY_MIN_INTERVAL)?;
        Ok(elapsed >= duration_ms(interval)?
            || capacity.is_some_and(|live| {
                self.capacity
                    .as_ref()
                    .and_then(|owner| owner.recorded.as_ref())
                    .is_none_or(|recorded| {
                        capacity::state_change(recorded, live)
                            || capacity::gate_closed(recorded) != capacity::gate_closed(live)
                            || (elapsed >= material_floor
                                && capacity::material_change(recorded, live))
                    })
            }))
    }

    /// Host-level summary: pipeline maxima fold over every instance alias in the window.
    fn summary(
        &self,
        now_unix_ms: u64,
        capacity: Option<PerformanceCapacitySample>,
    ) -> RuntimeHostResult<PerformanceSummaryEventData> {
        let context = self.context_for(None, now_unix_ms)?;
        let latest = self.system_samples.iter().rev().find(|sample| {
            context.sample_count > 0
                && (context.window_start_unix_ms..=context.window_end_unix_ms)
                    .contains(&sample.observed_at_unix_ms)
        });
        Ok(PerformanceSummaryEventData {
            context,
            foreground: latest.and_then(|sample| sample.foreground.clone()),
            owned_processes: latest.map_or_else(Vec::new, |sample| {
                sample.owned_processes.iter().map(process_summary).collect()
            }),
            third_party_high_load: latest.map_or_else(Vec::new, |sample| {
                sample
                    .third_party_high_load
                    .iter()
                    .map(process_summary)
                    .collect()
            }),
            ledger_commits: None,
            capacity,
            // Workflow #385 P-m (register P4): the last evaluation's pacing members.
            pacing: self.pacing.summary(),
        })
    }

    fn ingest_monitor_failure(
        &mut self,
        observed_at_unix_ms: u64,
        failure: Outcome,
        unavailable_metrics: Vec<PerformanceMetric>,
        domain: MonitorFailureDomain,
    ) -> RuntimeHostResult<PerformanceTick> {
        let config = self.config.as_ref().ok_or_else(|| {
            performance_fatal(
                HostCode::PerformanceMonitorDisabled,
                HostLocation::RecordPerformanceMonitorFailure,
            )
        })?;
        if observed_at_unix_ms == 0
            || unavailable_metrics.is_empty()
            || unavailable_metrics
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .len()
                != unavailable_metrics.len()
        {
            return Err(performance_fatal(
                HostCode::PerformanceMonitorFailureInvalid,
                HostLocation::RecordPerformanceMonitorFailure,
            ));
        }
        let consecutive_failures = match domain {
            MonitorFailureDomain::Sampler => &mut self.consecutive_sampler_failures,
            MonitorFailureDomain::Pipeline => &mut self.consecutive_pipeline_failures,
        };
        let previous_failures = *consecutive_failures;
        // Bounded: failures after the terminal one only count and record nothing.
        *consecutive_failures = previous_failures.saturating_add(1);
        self.health = PerformanceMonitorHealth::Degraded;
        self.degraded_metrics
            .extend(unavailable_metrics.iter().copied());
        let terminal = *consecutive_failures >= config.max_consecutive_failures;
        if terminal {
            match domain {
                MonitorFailureDomain::Sampler => self.sampling_stopped = true,
                MonitorFailureDomain::Pipeline => self.pipeline_stopped = true,
            }
        }
        let entered_terminal = terminal && previous_failures < config.max_consecutive_failures;
        let events = if *consecutive_failures == 1 || entered_terminal {
            vec![PerformanceSemanticEvent::MonitorDegraded(
                PerformanceMonitorStateEventData {
                    observed_at_unix_ms,
                    health: PerformanceMonitorHealth::Degraded,
                    // Ledger revision 3: the failure is the record's outcome.
                    outcome: Some(failure),
                    consecutive_failures: *consecutive_failures,
                    terminal,
                    unavailable_metrics,
                },
            )]
        } else {
            Vec::new()
        };
        Ok(PerformanceTick {
            events,
            stop_sampling: terminal && matches!(domain, MonitorFailureDomain::Sampler),
        })
    }

    fn update_pressures(
        &mut self,
        sample: &RawSystemSample,
    ) -> RuntimeHostResult<Vec<PerformanceSemanticEvent>> {
        let config = self.config.as_ref().ok_or_else(|| {
            performance_fatal(
                HostCode::PerformanceMonitorDisabled,
                HostLocation::UpdatePerformancePressures,
            )
        })?;
        let measurements = pressure_measurements(sample)?;
        let mut events = Vec::new();
        for kind in [
            PerformancePressureKind::Cpu,
            PerformancePressureKind::Ram,
            PerformancePressureKind::DiskIo,
            PerformancePressureKind::Gpu,
            PerformancePressureKind::ThirdParty,
        ] {
            let measurement = measurements.get(&kind);
            if let Some(active) = self.active_pressures.get_mut(&kind) {
                if let Some(value) = measurement
                    && pressure_above_end(kind, value, &config.thresholds)
                {
                    active.record.last_observed_at_unix_ms = sample.observed_at_unix_ms;
                    active.record.severity = pressure_severity(kind, value, &config.thresholds);
                    active.record.peak = peak_value(&active.record.peak, value);
                    active.below_end_samples = 0;
                    continue;
                }
                // A missing measurement counts as below; the record keeps the last sample
                // that still held the end threshold.
                active.below_end_samples = next_streak_sample(active.below_end_samples)?;
                if active.below_end_samples < config.pressure_end_samples {
                    continue;
                }
                if let Some(ended) = self.active_pressures.remove(&kind) {
                    events.push(PerformanceSemanticEvent::PressureEnded(
                        PerformancePressureEventData {
                            observed_at_unix_ms: sample.observed_at_unix_ms,
                            pressure: ended.record,
                        },
                    ));
                }
            }
            let Some(value) =
                measurement.filter(|value| pressure_above_start(kind, value, &config.thresholds))
            else {
                self.pending_pressures.remove(&kind);
                continue;
            };
            let severity = pressure_severity(kind, value, &config.thresholds);
            let pending = match self.pending_pressures.remove(&kind) {
                Some(mut pending) => {
                    pending.record.last_observed_at_unix_ms = sample.observed_at_unix_ms;
                    pending.record.severity = severity;
                    pending.record.peak = peak_value(&pending.record.peak, value);
                    pending.samples = next_streak_sample(pending.samples)?;
                    pending
                }
                None => PendingPressure {
                    record: PerformancePressureRecord {
                        kind,
                        severity,
                        started_at_unix_ms: sample.observed_at_unix_ms,
                        last_observed_at_unix_ms: sample.observed_at_unix_ms,
                        peak: value.clone(),
                    },
                    samples: 1,
                },
            };
            if pending.samples < config.pressure_start_samples {
                self.pending_pressures.insert(kind, pending);
                continue;
            }
            self.active_pressures.insert(
                kind,
                ActivePressure {
                    record: pending.record.clone(),
                    event_id: None,
                    below_end_samples: 0,
                },
            );
            events.push(PerformanceSemanticEvent::PressureStarted(
                PerformancePressureEventData {
                    observed_at_unix_ms: sample.observed_at_unix_ms,
                    pressure: pending.record,
                },
            ));
        }
        Ok(events)
    }
}

/// Workflow #385 P-m: the shadow measurement's entry points (PERF §3, §4.6).
impl PerformanceMonitor {
    /// Workflow #513 B1-3a: what the monitor keeps of `instance_alias`, an instance removed while
    /// the Runtime runs, as a start (with none) holds none: its last frame and its shadow
    /// measurement's scope and backends. The host-wide samples stay.
    pub(crate) fn forget_instance(&mut self, instance_alias: &str) {
        self.last_capture_completed.remove(instance_alias);
        self.pacing.forget_instance(instance_alias);
    }

    /// One evaluation of the shadow measurement at `now` over the registered `instances`, with
    /// the active pressures of the floor's kinds (§3.4); its stage transitions as
    /// `perf.pacing_changed` events. A monitor without counters evaluates nothing.
    pub(crate) fn evaluate_pacing(
        &mut self,
        now: u64,
        settings: &actingcommand_runtime_config::performance::PerformanceMeasurement,
        instances: &[String],
    ) -> RuntimeHostResult<Vec<PerformanceSemanticEvent>> {
        if !self.counters_enabled() {
            return Ok(Vec::new());
        }
        if now == 0 {
            return Err(performance_fatal(
                HostCode::PerformanceControlTimeInvalid,
                HostLocation::EvaluatePerformancePacing,
            ));
        }
        let pressure = floor_pressure(
            self.active_pressures
                .iter()
                .map(|(kind, active)| (*kind, active.record.severity)),
            &settings.pacing.pressure_floor.kinds,
        );
        Ok(self
            .pacing
            .evaluate(now, settings, instances, pressure)
            .into_iter()
            .map(|outcome| PerformanceSemanticEvent::PacingChanged {
                observed_at_unix_ms: now,
                outcome,
            })
            .collect())
    }

    /// One sample for the shadow measurement (§3.2), taken while the counters are enabled.
    pub(crate) fn record_pacing_sample(&mut self, sample: PacingSample) {
        if self.counters_enabled() {
            self.pacing.record(sample);
        }
    }

    /// The backend an instance's open selected (§3.5).
    pub(crate) fn note_pacing_backend(
        &mut self,
        instance_alias: &str,
        role: PacingBackendRole,
        selected: &str,
    ) {
        self.pacing.note_backend(instance_alias, role, selected);
    }

    /// Since 0.12.179: whether the host registered an instance as an emulator, the only one whose
    /// signals the slow judgment reads.
    pub(crate) fn note_pacing_emulator(&mut self, instance_alias: &str, emulator: bool) {
        self.pacing.note_emulator(instance_alias, emulator);
    }

    /// Since 0.12.179: a start of an instance's emulator the host confirmed.
    pub(crate) fn note_pacing_emulator_started(
        &mut self,
        instance_alias: &str,
        started_at_unix_ms: u64,
    ) {
        self.pacing
            .note_emulator_started(instance_alias, started_at_unix_ms);
    }

    /// Since 0.12.179: the slow judgment's records of the evaluations since the last call; none
    /// from a monitor without counters, which evaluates nothing.
    pub(crate) fn take_slow_records(&mut self) -> Vec<SlowRecord> {
        self.pacing.take_slow_records()
    }

    /// A host probe that could not run (§3.2, §11 `perf_probe_unavailable`).
    pub(crate) fn pacing_probe_unavailable(
        &mut self,
        probe: crate::codes::ProbeKind,
        outcome: Outcome,
    ) {
        self.pacing.probe_unavailable(probe, outcome);
    }

    /// The status read (§4.6): the monitor's health beside the shadow's rows; a monitor without
    /// counters is unavailable and has never evaluated.
    pub(crate) fn pacing_status(
        &self,
        now: u64,
        settings: &actingcommand_runtime_config::performance::PerformanceMeasurement,
        instances: &[String],
    ) -> actingcommand_contract::RuntimePerformanceStatus {
        let health = if self.counters_enabled() {
            self.health
        } else {
            PerformanceMonitorHealth::Unavailable
        };
        self.pacing.status(now, settings, instances, health)
    }

    /// #385 P-k (PERF v1.4.2 §5.6 item 2, §5.4): the pacing factor and the extra rounds in
    /// effect for `instance_alias`, read at the start of each step of its contained runs. A
    /// monitor without counters has never evaluated: 1 000 and none.
    pub(crate) fn effective_pacing(&self, instance_alias: &str) -> EffectivePacing {
        if self.counters_enabled() {
            self.pacing.effective_pacing(instance_alias)
        } else {
            EffectivePacing::UNPACED
        }
    }

    /// Workflow #386 SR-2b-2: the pacing stage in effect for `instance_alias`, which gates its
    /// owed reruns. A monitor without counters has never evaluated: S0.
    pub(crate) fn effective_stage(
        &self,
        instance_alias: &str,
    ) -> actingcommand_contract::PerformancePacingStage {
        if self.counters_enabled() {
            self.pacing.effective_stage(instance_alias)
        } else {
            actingcommand_contract::PerformancePacingStage::S0
        }
    }
}

fn next_streak_sample(samples: u16) -> RuntimeHostResult<u16> {
    samples.checked_add(1).ok_or_else(|| {
        performance_fatal(
            HostCode::PerformancePressureStreakOverflow,
            HostLocation::UpdatePerformancePressures,
        )
    })
}

fn validate_pipeline_observation(observation: &PipelineEventObservation) -> RuntimeHostResult<()> {
    if actingcommand_contract::validate_instance_alias(&observation.instance_id).is_err()
        || observation.observed_at_unix_ms == 0
    {
        return Err(performance_fatal(
            HostCode::PerformancePipelineObservationInvalid,
            HostLocation::ObservePerformancePipelineEvent,
        ));
    }
    Ok(())
}

fn sample_health(sample: &RawSystemSample) -> PerformanceMonitorHealth {
    if sample.unavailable_metrics.is_empty() {
        PerformanceMonitorHealth::Healthy
    } else {
        PerformanceMonitorHealth::Partial
    }
}

fn required_frame_id(observation: &PipelineEventObservation) -> RuntimeHostResult<FrameId> {
    observation.frame_id.ok_or_else(|| {
        performance_fatal(
            HostCode::PerformancePipelineFrameMissing,
            HostLocation::ObservePerformancePipelineEvent,
        )
    })
}

fn required_recognition_id(
    observation: &PipelineEventObservation,
) -> RuntimeHostResult<RecognitionId> {
    observation.recognition_id.ok_or_else(|| {
        performance_fatal(
            HostCode::PerformancePipelineRecognitionMissing,
            HostLocation::ObservePerformancePipelineEvent,
        )
    })
}

fn required_action_id(observation: &PipelineEventObservation) -> RuntimeHostResult<ActionId> {
    observation.action_id.ok_or_else(|| {
        performance_fatal(
            HostCode::PerformancePipelineActionMissing,
            HostLocation::ObservePerformancePipelineEvent,
        )
    })
}

fn insert_pending<K: Ord + Copy>(
    pending: &mut BTreeMap<K, PendingPipelineMeasurement>,
    key: K,
    value: PendingPipelineMeasurement,
    maximum: usize,
) -> RuntimeHostResult<()> {
    if pending.contains_key(&key) {
        return Err(performance_fatal(
            HostCode::PerformancePipelineIdentityReused,
            HostLocation::ObservePerformancePipelineEvent,
        ));
    }
    if pending.len() >= maximum {
        return Err(performance_fatal(
            HostCode::PerformancePipelineTrackingExhausted,
            HostLocation::ObservePerformancePipelineEvent,
        ));
    }
    pending.insert(key, value);
    Ok(())
}

fn take_pending<K: Ord>(
    pending: &mut BTreeMap<K, PendingPipelineMeasurement>,
    key: &K,
) -> RuntimeHostResult<PendingPipelineMeasurement> {
    pending.remove(key).ok_or_else(|| {
        performance_fatal(
            HostCode::PerformancePipelineStartMissing,
            HostLocation::ObservePerformancePipelineEvent,
        )
    })
}

fn validate_pending_instance(
    pending: &PendingPipelineMeasurement,
    instance_id: &str,
) -> RuntimeHostResult<()> {
    if pending.instance_id != instance_id {
        return Err(performance_fatal(
            HostCode::PerformancePipelineIdentityConflict,
            HostLocation::ObservePerformancePipelineEvent,
        ));
    }
    Ok(())
}

fn elapsed_ms(started_at_unix_ms: u64, observed_at_unix_ms: u64) -> RuntimeHostResult<u64> {
    observed_at_unix_ms
        .checked_sub(started_at_unix_ms)
        .ok_or_else(|| {
            performance_fatal(
                HostCode::PerformancePipelineTimeInvalid,
                HostLocation::ObservePerformancePipelineEvent,
            )
        })
}

fn summarize_pressures(
    samples: &[&RawSystemSample],
    thresholds: &PerformanceThresholds,
) -> RuntimeHostResult<Vec<PerformancePressureRecord>> {
    let mut pressures = BTreeMap::<PerformancePressureKind, PerformancePressureRecord>::new();
    for sample in samples {
        for (kind, value) in pressure_measurements(sample)? {
            if !pressure_above_start(kind, &value, thresholds) {
                continue;
            }
            pressures
                .entry(kind)
                .and_modify(|record| {
                    record.last_observed_at_unix_ms = sample.observed_at_unix_ms;
                    record.severity = record
                        .severity
                        .max(pressure_severity(kind, &value, thresholds));
                    record.peak = peak_value(&record.peak, &value);
                })
                .or_insert_with(|| PerformancePressureRecord {
                    kind,
                    severity: pressure_severity(kind, &value, thresholds),
                    started_at_unix_ms: sample.observed_at_unix_ms,
                    last_observed_at_unix_ms: sample.observed_at_unix_ms,
                    peak: value,
                });
        }
    }
    Ok(pressures.into_values().collect())
}

fn pressure_measurements(
    sample: &RawSystemSample,
) -> RuntimeHostResult<BTreeMap<PerformancePressureKind, PerformancePressureValue>> {
    let mut values = BTreeMap::from([
        (
            PerformancePressureKind::Cpu,
            PerformancePressureValue::Utilization {
                basis_points: sample.cpu_total_basis_points,
            },
        ),
        (
            PerformancePressureKind::Ram,
            PerformancePressureValue::Utilization {
                basis_points: sample.ram_used_basis_points,
            },
        ),
    ]);
    if sample.disk_queue_depth_milli.is_some() || sample.disk_latency_micros.is_some() {
        values.insert(
            PerformancePressureKind::DiskIo,
            PerformancePressureValue::DiskIo {
                queue_depth_milli: sample.disk_queue_depth_milli.unwrap_or(0),
                latency_micros: sample.disk_latency_micros.unwrap_or(0),
            },
        );
    }
    if let Some(basis_points) = sample.gpu_basis_points {
        values.insert(
            PerformancePressureKind::Gpu,
            PerformancePressureValue::Utilization { basis_points },
        );
    }
    if !sample.third_party_high_load.is_empty() {
        let process_count = u16::try_from(sample.third_party_high_load.len()).map_err(|_| {
            performance_fatal(
                SharedCode::PerformanceProcessCountOverflow,
                HostLocation::MeasurePerformancePressure,
            )
        })?;
        let peak_cpu_basis_points = sample
            .third_party_high_load
            .iter()
            .map(|process| process.cpu_basis_points)
            .max()
            .ok_or_else(|| {
                performance_fatal(
                    HostCode::PerformanceProcessSampleMissing,
                    HostLocation::MeasurePerformancePressure,
                )
            })?;
        let peak_io_bytes_per_second = sample
            .third_party_high_load
            .iter()
            .map(|process| process.io_bytes_per_second)
            .max()
            .ok_or_else(|| {
                performance_fatal(
                    HostCode::PerformanceProcessSampleMissing,
                    HostLocation::MeasurePerformancePressure,
                )
            })?;
        values.insert(
            PerformancePressureKind::ThirdParty,
            PerformancePressureValue::ProcessLoad {
                process_count,
                peak_cpu_basis_points,
                peak_io_bytes_per_second,
            },
        );
    }
    Ok(values)
}

fn pipeline_responsiveness_basis_points(
    signal: &PipelinePerformanceSignal,
    exempt: &pacing::HostScoreExemptions,
) -> Option<u16> {
    // Frame cadence includes declared waits and idle time; only measured execution spans
    // contribute to responsiveness. A cadence-only signal therefore has no score. The
    // event-to-event capture latency includes backend open and reopen, so it stays in stutter
    // events and the context but scores nothing either (Workflow #385 P-0).
    // #503 PERF-GATE (since 0.12.133; the coordinator's rulings of 12-05, 1 to 4): only the
    // host's own work scores. `action_effect_latency_ms` is the game's reaction to an input and
    // the package's declared waits, so it scores on no instance; a gesture's touch response holds
    // its own declared duration, and a handset's touch response and acquisition the phone's
    // time. Every one of them stays in the samples, the context and the summary.
    // Since 0.12.179 (`actingd-config` 60): neither scores the touch response or the acquisition
    // of an instance whose signal the slow judgment holds slow (`exempt`): the instance's own
    // channel, not the host, is slow. It stays in the samples, the context and the summary too.
    let touch_exempt = exempt.exempts(&signal.instance_id, PacingSignal::TouchResponse);
    let capture_exempt = exempt.exempts(&signal.instance_id, PacingSignal::CaptureAcquire);
    [
        signal
            .recognition_latency_ms
            .map(|value| latency_score(value, 1_000)),
        // Typed payload spans in microseconds (`latency_score` only compares like units).
        // Touch response is the host-side input backend call: MaaTouch/Minitouch write+flush,
        // AdbShellInput child exit, plus the host→kernel round-trip until the kernel span lands;
        // 100 ms keeps a shell-input ack healthy while a stalled bridge scores down.
        // Capture acquire is one backend frame acquisition alone (250 ms target).
        signal
            .touch_response_us
            .filter(|_| signal.touch_response_scores && !touch_exempt)
            .map(|value| latency_score(value, 100_000)),
        signal
            .capture_acquire_us
            .filter(|_| signal.capture_acquire_scores && !capture_exempt)
            .map(|value| latency_score(value, 250_000)),
    ]
    .into_iter()
    .flatten()
    .min()
}

fn latency_score(actual_ms: u64, target_ms: u64) -> u16 {
    if actual_ms <= target_ms {
        return BASIS_POINTS_MAX;
    }
    u16::try_from(target_ms.saturating_mul(u64::from(BASIS_POINTS_MAX)) / actual_ms).unwrap_or(0)
}

fn third_party_pressure_basis_points(sample: &RawSystemSample) -> u16 {
    let cpu = sample
        .third_party_high_load
        .iter()
        .map(|process| process.cpu_basis_points)
        .max()
        .unwrap_or(0);
    let io = sample
        .third_party_high_load
        .iter()
        .map(|process| {
            process
                .io_bytes_per_second
                .saturating_mul(u64::from(BASIS_POINTS_MAX))
                / (64 * 1024 * 1024)
        })
        .max()
        .unwrap_or(0)
        .min(u64::from(BASIS_POINTS_MAX));
    cpu.max(u16::try_from(io).unwrap_or(BASIS_POINTS_MAX))
}

fn pressure_above_start(
    kind: PerformancePressureKind,
    value: &PerformancePressureValue,
    thresholds: &PerformanceThresholds,
) -> bool {
    match (kind, value) {
        (PerformancePressureKind::Cpu, PerformancePressureValue::Utilization { basis_points }) => {
            *basis_points >= thresholds.cpu_start_basis_points
        }
        (PerformancePressureKind::Ram, PerformancePressureValue::Utilization { basis_points }) => {
            *basis_points >= thresholds.ram_start_basis_points
        }
        (PerformancePressureKind::Gpu, PerformancePressureValue::Utilization { basis_points }) => {
            *basis_points >= thresholds.gpu_start_basis_points
        }
        (
            PerformancePressureKind::DiskIo,
            PerformancePressureValue::DiskIo {
                queue_depth_milli,
                latency_micros,
            },
        ) => {
            u64::from(*queue_depth_milli) >= thresholds.disk_queue_start_milli
                || *latency_micros >= thresholds.disk_latency_start_micros
        }
        (PerformancePressureKind::ThirdParty, PerformancePressureValue::ProcessLoad { .. }) => true,
        _ => false,
    }
}

fn pressure_above_end(
    kind: PerformancePressureKind,
    value: &PerformancePressureValue,
    thresholds: &PerformanceThresholds,
) -> bool {
    match (kind, value) {
        (PerformancePressureKind::Cpu, PerformancePressureValue::Utilization { basis_points }) => {
            *basis_points >= thresholds.cpu_end_basis_points
        }
        (PerformancePressureKind::Ram, PerformancePressureValue::Utilization { basis_points }) => {
            *basis_points >= thresholds.ram_end_basis_points
        }
        (PerformancePressureKind::Gpu, PerformancePressureValue::Utilization { basis_points }) => {
            *basis_points >= thresholds.gpu_end_basis_points
        }
        (
            PerformancePressureKind::DiskIo,
            PerformancePressureValue::DiskIo {
                queue_depth_milli,
                latency_micros,
            },
        ) => {
            u64::from(*queue_depth_milli) >= thresholds.disk_queue_end_milli
                || *latency_micros >= thresholds.disk_latency_end_micros
        }
        (PerformancePressureKind::ThirdParty, PerformancePressureValue::ProcessLoad { .. }) => true,
        _ => false,
    }
}

fn pressure_severity(
    kind: PerformancePressureKind,
    value: &PerformancePressureValue,
    thresholds: &PerformanceThresholds,
) -> PerformancePressureSeverity {
    let critical = match (kind, value) {
        (
            PerformancePressureKind::Cpu
            | PerformancePressureKind::Ram
            | PerformancePressureKind::Gpu,
            PerformancePressureValue::Utilization { basis_points },
        ) => *basis_points >= thresholds.critical_basis_points,
        (
            PerformancePressureKind::DiskIo,
            PerformancePressureValue::DiskIo {
                queue_depth_milli,
                latency_micros,
            },
        ) => {
            u64::from(*queue_depth_milli) >= thresholds.disk_queue_start_milli.saturating_mul(2)
                || *latency_micros >= thresholds.disk_latency_start_micros.saturating_mul(2)
        }
        (
            PerformancePressureKind::ThirdParty,
            PerformancePressureValue::ProcessLoad {
                process_count,
                peak_cpu_basis_points,
                ..
            },
        ) => {
            *process_count >= thresholds.third_party_critical.0
                || *peak_cpu_basis_points >= thresholds.third_party_critical.1
        }
        // Workflow #383 register X1 (PERF §3.4): a backlog's tier names its severity; the
        // monitor samples no backlog before P-s.
        (
            PerformancePressureKind::LedgerBacklog,
            PerformancePressureValue::LedgerBacklog { tier, .. },
        ) => *tier >= 3,
        _ => false,
    };
    if critical {
        PerformancePressureSeverity::Critical
    } else {
        let high = match value {
            PerformancePressureValue::DiskCapacity {
                available_bytes,
                thresholds,
            } => *available_bytes < thresholds.hard_bytes,
            PerformancePressureValue::Utilization { basis_points } => {
                *basis_points >= thresholds.high_basis_points
            }
            PerformancePressureValue::DiskIo {
                queue_depth_milli,
                latency_micros,
            } => {
                u64::from(*queue_depth_milli)
                    >= thresholds.disk_queue_start_milli.saturating_add(2_000)
                    || *latency_micros
                        >= thresholds.disk_latency_start_micros.saturating_add(25_000)
            }
            PerformancePressureValue::ProcessLoad {
                process_count,
                peak_cpu_basis_points,
                ..
            } => {
                *process_count >= thresholds.third_party_high.0
                    || *peak_cpu_basis_points >= thresholds.third_party_high.1
            }
            PerformancePressureValue::LedgerBacklog { tier, .. } => *tier >= 2,
        };
        if high {
            PerformancePressureSeverity::High
        } else {
            PerformancePressureSeverity::Elevated
        }
    }
}

fn peak_value(
    current: &PerformancePressureValue,
    candidate: &PerformancePressureValue,
) -> PerformancePressureValue {
    match (current, candidate) {
        (
            PerformancePressureValue::Utilization {
                basis_points: current,
            },
            PerformancePressureValue::Utilization {
                basis_points: candidate,
            },
        ) => PerformancePressureValue::Utilization {
            basis_points: (*current).max(*candidate),
        },
        (
            PerformancePressureValue::DiskIo {
                queue_depth_milli: current_queue,
                latency_micros: current_latency,
            },
            PerformancePressureValue::DiskIo {
                queue_depth_milli: candidate_queue,
                latency_micros: candidate_latency,
            },
        ) => PerformancePressureValue::DiskIo {
            queue_depth_milli: (*current_queue).max(*candidate_queue),
            latency_micros: (*current_latency).max(*candidate_latency),
        },
        (
            PerformancePressureValue::ProcessLoad {
                process_count: current_count,
                peak_cpu_basis_points: current_cpu,
                peak_io_bytes_per_second: current_io,
            },
            PerformancePressureValue::ProcessLoad {
                process_count: candidate_count,
                peak_cpu_basis_points: candidate_cpu,
                peak_io_bytes_per_second: candidate_io,
            },
        ) => PerformancePressureValue::ProcessLoad {
            process_count: (*current_count).max(*candidate_count),
            peak_cpu_basis_points: (*current_cpu).max(*candidate_cpu),
            peak_io_bytes_per_second: (*current_io).max(*candidate_io),
        },
        _ => candidate.clone(),
    }
}

fn validate_raw_sample(
    sample: &RawSystemSample,
    config: &PerformanceMonitorConfig,
) -> RuntimeHostResult<()> {
    if sample.observed_at_unix_ms == 0
        || sample.cpu_total_basis_points > BASIS_POINTS_MAX
        || sample.ram_used_basis_points > BASIS_POINTS_MAX
        || sample
            .cpu_per_core_basis_points
            .iter()
            .any(|value| *value > BASIS_POINTS_MAX)
        || sample
            .gpu_basis_points
            .is_some_and(|value| value > BASIS_POINTS_MAX)
        || sample.owned_processes.len() > 32
        || sample.third_party_high_load.len() > config.top_process_count
        || sample
            .owned_processes
            .iter()
            .chain(sample.third_party_high_load.iter())
            .any(|process| {
                !valid_process_label(process.pid, &process.process_name)
                    || process.cpu_basis_points > BASIS_POINTS_MAX
            })
    {
        return Err(performance_fatal(
            HostCode::PerformanceSampleInvalid,
            HostLocation::IngestPerformanceSample,
        ));
    }
    Ok(())
}

fn process_summary(sample: &RawProcessSample) -> PerformanceProcessSummary {
    PerformanceProcessSummary {
        pid: sample.pid,
        process_name: sample.process_name.clone(),
        ownership: sample.ownership,
        cpu_basis_points: sample.cpu_basis_points,
        working_set_bytes: sample.working_set_bytes,
        peak_working_set_bytes: sample.peak_working_set_bytes,
        process_created_at_windows_100ns: sample.process_created_at_windows_100ns,
        io_bytes_per_second: sample.io_bytes_per_second,
    }
}

fn raw_system_sample(sample: HostSample) -> RawSystemSample {
    RawSystemSample {
        observed_at_unix_ms: sample.observed_at_unix_ms,
        cpu_total_basis_points: sample.cpu_total_basis_points,
        cpu_per_core_basis_points: sample.cpu_per_core_basis_points,
        ram_used_basis_points: sample.ram_used_basis_points,
        disk_queue_depth_milli: sample.disk_queue_depth_milli,
        disk_latency_micros: sample.disk_latency_micros,
        gpu_basis_points: sample.gpu_basis_points,
        foreground: sample
            .foreground
            .map(|foreground| PerformanceForegroundSummary {
                process: host_process_summary(foreground.process),
                fullscreen: foreground.fullscreen,
            }),
        owned_processes: sample
            .owned_processes
            .into_iter()
            .map(raw_process_sample)
            .collect(),
        third_party_high_load: sample
            .third_party_high_load
            .into_iter()
            .map(raw_process_sample)
            .collect(),
        unavailable_metrics: sample
            .unavailable_metrics
            .into_iter()
            .map(performance_metric)
            .collect(),
    }
}

fn raw_process_sample(sample: HostProcessSample) -> RawProcessSample {
    RawProcessSample {
        pid: sample.pid,
        process_name: sample.process_name,
        ownership: process_ownership(sample.ownership),
        cpu_basis_points: sample.cpu_basis_points,
        working_set_bytes: sample.working_set_bytes,
        peak_working_set_bytes: sample.peak_working_set_bytes,
        process_created_at_windows_100ns: sample.process_created_at_windows_100ns,
        io_bytes_per_second: sample.io_bytes_per_second,
    }
}

fn host_process_summary(sample: HostProcessSample) -> PerformanceProcessSummary {
    PerformanceProcessSummary {
        pid: sample.pid,
        process_name: sample.process_name,
        ownership: process_ownership(sample.ownership),
        cpu_basis_points: sample.cpu_basis_points,
        working_set_bytes: sample.working_set_bytes,
        peak_working_set_bytes: sample.peak_working_set_bytes,
        process_created_at_windows_100ns: sample.process_created_at_windows_100ns,
        io_bytes_per_second: sample.io_bytes_per_second,
    }
}

const fn process_ownership(value: HostProcessOwnership) -> PerformanceProcessOwnership {
    match value {
        HostProcessOwnership::Runtime => PerformanceProcessOwnership::Runtime,
        HostProcessOwnership::Owned => PerformanceProcessOwnership::Owned,
        HostProcessOwnership::ThirdParty => PerformanceProcessOwnership::ThirdParty,
    }
}

const fn performance_metric(value: HostMetric) -> PerformanceMetric {
    match value {
        HostMetric::CpuPerCore => PerformanceMetric::CpuPerCore,
        HostMetric::DiskQueueDepth => PerformanceMetric::DiskQueueDepth,
        HostMetric::DiskLatency => PerformanceMetric::DiskLatency,
        HostMetric::Gpu => PerformanceMetric::Gpu,
        HostMetric::ProcessCpu => PerformanceMetric::ProcessCpu,
        HostMetric::ProcessRam => PerformanceMetric::ProcessRam,
        HostMetric::ProcessIo => PerformanceMetric::ProcessIo,
        HostMetric::ForegroundProcess => PerformanceMetric::ForegroundProcess,
    }
}

fn trim_queue<T, F>(
    queue: &mut VecDeque<T>,
    maximum: usize,
    timestamp: F,
    window: Duration,
) -> RuntimeHostResult<()>
where
    F: Fn(&T) -> u64,
{
    let Some(latest) = queue.back().map(&timestamp) else {
        return Ok(());
    };
    let window_ms = duration_ms(window)?;
    let oldest = latest.saturating_sub(window_ms);
    while queue.len() > maximum || queue.front().is_some_and(|value| timestamp(value) < oldest) {
        queue.pop_front();
    }
    Ok(())
}

fn percentile_95<T: Ord + Copy>(values: &mut [T]) -> Option<T> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let index = values
        .len()
        .saturating_mul(95)
        .div_ceil(100)
        .saturating_sub(1);
    values.get(index).copied()
}

fn duration_ms(duration: Duration) -> RuntimeHostResult<u64> {
    u64::try_from(duration.as_millis()).map_err(|_| {
        performance_fatal(
            HostCode::PerformanceDurationOverflow,
            HostLocation::ConvertPerformanceDuration,
        )
    })
}

fn is_fresh_control_sample(
    sample_unix_ms: u64,
    observed_at_unix_ms: u64,
    last_sample_unix_ms: Option<u64>,
    freshness_ms: u64,
) -> bool {
    sample_unix_ms <= observed_at_unix_ms
        && last_sample_unix_ms.is_none_or(|last| sample_unix_ms > last)
        && observed_at_unix_ms - sample_unix_ms <= freshness_ms
}

fn valid_process_label(pid: u32, label: &str) -> bool {
    pid > 0 && !label.is_empty() && label.len() <= 260 && !label.chars().any(char::is_control)
}

/// The monitor failure of an observation event the contract rejected (Workflow #378 A2-P;
/// was the spelling `<contract code>.<event type>`): `performance_event_rejected` with the
/// rejected event type, caused by the rejection's own outcome (the contract's sanitization
/// code, for example `invalid_performance_pressure_time`, with its operation).
pub(crate) fn rejected_event_outcome(
    rejection: &RuntimeHostError,
    event_type: EventType,
) -> Outcome {
    Outcome::new(HostCode::PerformanceEventRejected)
        .event_type(event_type)
        .caused_by(rejection.outcome())
}

fn all_metrics() -> Vec<PerformanceMetric> {
    host_metrics()
        .into_iter()
        .chain(pipeline_metrics())
        .collect()
}

fn host_metrics() -> Vec<PerformanceMetric> {
    vec![
        PerformanceMetric::CpuTotal,
        PerformanceMetric::CpuPerCore,
        PerformanceMetric::Ram,
        PerformanceMetric::DiskQueueDepth,
        PerformanceMetric::DiskLatency,
        PerformanceMetric::Gpu,
        PerformanceMetric::ProcessCpu,
        PerformanceMetric::ProcessRam,
        PerformanceMetric::ProcessIo,
        PerformanceMetric::ForegroundProcess,
    ]
}

fn pipeline_metrics() -> Vec<PerformanceMetric> {
    vec![
        PerformanceMetric::FrameGap,
        PerformanceMetric::CaptureLatency,
        PerformanceMetric::RecognitionLatency,
        PerformanceMetric::ActionEffectLatency,
    ]
}

fn performance_fatal(code: impl Into<Code>, operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::fatal(code, operation, RuntimeErrorCode::RuntimeHalted)
}

fn ledger_commit_window(
    previous: Option<&GlobalLedgerCommitSnapshot>,
    current: &GlobalLedgerCommitSnapshot,
) -> PerformanceLedgerSample {
    let projected = (|| {
        let previous = previous.ok_or(PerformanceLedgerUnavailable::NoBaseline)?;
        if previous.writer_id != current.writer_id {
            return Err(PerformanceLedgerUnavailable::WriterChanged);
        }
        let duration = current
            .sampled_at_monotonic_ns
            .checked_sub(previous.sampled_at_monotonic_ns)
            .filter(|duration| *duration > 0)
            .ok_or(PerformanceLedgerUnavailable::NonPositiveWindow)?;
        if duration > MAX_LEDGER_SAMPLE_WINDOW_NS {
            return Err(PerformanceLedgerUnavailable::WindowTooWide);
        }
        let successful_commits = current
            .successful_commits
            .checked_sub(previous.successful_commits)
            .ok_or(PerformanceLedgerUnavailable::CounterReset)?;
        let write_sync_total_ns = current
            .write_sync_total_ns
            .checked_sub(previous.write_sync_total_ns)
            .ok_or(PerformanceLedgerUnavailable::CounterReset)?;
        if current
            .through_sequence
            .checked_sub(previous.through_sequence)
            != Some(successful_commits)
            || current.write_sync_max_ns < previous.write_sync_max_ns
            || (successful_commits == 0 && write_sync_total_ns != 0)
        {
            return Err(PerformanceLedgerUnavailable::CounterReset);
        }
        let (first_sequence, last_sequence) = if successful_commits == 0 {
            (None, None)
        } else {
            (
                Some(
                    previous
                        .through_sequence
                        .checked_add(1)
                        .ok_or(PerformanceLedgerUnavailable::CounterOverflow)?,
                ),
                Some(current.through_sequence),
            )
        };
        let commits_per_second_milli = u64::try_from(
            u128::from(successful_commits) * 1_000_000_000_000 / u128::from(duration),
        )
        .map_err(|_| PerformanceLedgerUnavailable::CounterOverflow)?;
        let window = PerformanceLedgerWindow {
            writer_id: current.writer_id,
            start_monotonic_ns: previous.sampled_at_monotonic_ns,
            end_monotonic_ns: current.sampled_at_monotonic_ns,
            first_sequence,
            last_sequence,
            successful_commits,
            write_sync_total_ns,
            writer_lifetime_write_sync_max_ns: current.write_sync_max_ns,
            commits_per_second_milli,
        };
        window
            .validate()
            .map_err(|_| PerformanceLedgerUnavailable::CounterReset)?;
        Ok(window)
    })();
    match projected {
        Ok(window) => PerformanceLedgerSample::Available { window },
        Err(reason) => PerformanceLedgerSample::Unavailable { reason },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actingcommand_contract::IdentifierIssuer;
    use actingcommand_host_metrics::HostMetricsCode;

    struct SequenceSampler {
        samples: VecDeque<Result<HostSample, Code>>,
    }

    impl HostSampler for SequenceSampler {
        fn sample(
            &mut self,
            _observed_at_unix_ms: u64,
            _owned_processes: &BTreeMap<u32, String>,
            _top_process_count: usize,
            _thresholds: ProcessLoadThresholds,
        ) -> Result<HostSample, Code> {
            self.samples
                .pop_front()
                .expect("test sampler sequence is complete")
        }
    }

    fn sample(at: u64, cpu: u16) -> HostSample {
        HostSample {
            observed_at_unix_ms: at,
            cpu_total_basis_points: cpu,
            cpu_per_core_basis_points: vec![cpu],
            ram_used_basis_points: 4_000,
            disk_queue_depth_milli: Some(500),
            disk_latency_micros: Some(1_000),
            gpu_basis_points: None,
            foreground: None,
            owned_processes: Vec::new(),
            third_party_high_load: Vec::new(),
            process_coverage: actingcommand_host_metrics::ProcessMetricCoverage {
                enumerated_processes: 1,
                sampled_processes: 1,
                audited_protected_processes_excluded: 0,
                unconfirmed_access_denied_processes: 0,
                unexpectedly_inaccessible_processes: 0,
                readable_basis_points: 10_000,
            },
            unavailable_metrics: vec![HostMetric::Gpu, HostMetric::ForegroundProcess],
        }
    }

    fn monitor(samples: Vec<Result<HostSample, Code>>) -> PerformanceMonitor {
        PerformanceMonitor::enabled(
            PerformanceMonitorConfig::default(),
            Ok(Box::new(SequenceSampler {
                samples: samples.into(),
            })),
        )
        .expect("monitor")
    }

    // Specification criterion 1: https://github.com/HS7097/ActingCommand-Workflow/issues/257#issuecomment-5552006104
    #[test]
    fn b3_process_peak_is_os_observation_with_creation_identity() {
        for (peak, created) in [(Some(900), Some(11)), (Some(300), Some(22)), (None, None)] {
            let process = HostProcessSample {
                pid: 7,
                process_name: "neutral-process".to_owned(),
                ownership: HostProcessOwnership::Runtime,
                cpu_basis_points: 100,
                working_set_bytes: 100,
                peak_working_set_bytes: peak,
                process_created_at_windows_100ns: created,
                io_bytes_per_second: 0,
            };
            let mut input = sample(1_000, 100);
            input.owned_processes.push(process.clone());
            input.foreground = Some(actingcommand_host_metrics::ForegroundSample {
                process,
                fullscreen: false,
            });
            let mut monitor = monitor(vec![Ok(input)]);
            let tick = monitor.tick(1_000).expect("neutral sample");
            let data = tick
                .events
                .iter()
                .find_map(|event| match event {
                    PerformanceSemanticEvent::Summary(data) => Some(data.as_ref()),
                    _ => None,
                })
                .expect("periodic summary");
            for value in [
                &data.owned_processes[0],
                &data.foreground.as_ref().expect("foreground").process,
            ] {
                assert_eq!(value.pid, 7);
                assert_eq!(value.working_set_bytes, 100);
                assert_eq!(value.peak_working_set_bytes, peak);
                assert_eq!(value.process_created_at_windows_100ns, created);
                value.validate().expect("paired optional source fields");
                let mut invalid = value.clone();
                invalid.peak_working_set_bytes = Some(99);
                invalid.process_created_at_windows_100ns = Some(11);
                assert!(invalid.validate().is_err());
            }
        }
    }

    // Specification criterion 3: https://github.com/HS7097/ActingCommand-Workflow/issues/257#issuecomment-5552006104
    #[test]
    fn b3_ledger_windows_bound_monotonic_counts_and_reset() {
        let ids = IdentifierIssuer::new().expect("ids");
        let base = GlobalLedgerCommitSnapshot {
            writer_id: *ids
                .mint_correlation_id()
                .expect("writer identity")
                .transport(),
            sampled_at_monotonic_ns: 100,
            successful_commits: 0,
            through_sequence: 41,
            write_sync_total_ns: 0,
            write_sync_max_ns: 0,
        };
        let mut end = base.clone();
        end.sampled_at_monotonic_ns += 1_000_000_000;
        end.successful_commits = 3;
        end.through_sequence = 44;
        end.write_sync_total_ns = 30;
        end.write_sync_max_ns = 20;
        let PerformanceLedgerSample::Available { window } = ledger_commit_window(Some(&base), &end)
        else {
            panic!("observed window");
        };
        assert_eq!(
            (
                window.first_sequence,
                window.last_sequence,
                window.successful_commits
            ),
            (Some(42), Some(44), 3)
        );
        assert_eq!(
            (
                window.commits_per_second_milli,
                window.write_sync_total_ns,
                window.writer_lifetime_write_sync_max_ns
            ),
            (3_000, 30, 20)
        );
        window.validate().expect("public contract");
        let mut invalid = window.clone();
        invalid.commits_per_second_milli = 0;
        assert!(invalid.validate().is_err());
        let mut zero = base.clone();
        zero.sampled_at_monotonic_ns += 1_000_000_000;
        let PerformanceLedgerSample::Available { window } =
            ledger_commit_window(Some(&base), &zero)
        else {
            panic!("true zero commits");
        };
        assert_eq!(
            (
                window.successful_commits,
                window.commits_per_second_milli,
                window.first_sequence,
                window.last_sequence
            ),
            (0, 0, None, None)
        );
        for (previous, current, expected) in [
            (None, end.clone(), PerformanceLedgerUnavailable::NoBaseline),
            (
                Some(base.clone()),
                base.clone(),
                PerformanceLedgerUnavailable::NonPositiveWindow,
            ),
            (
                Some(end.clone()),
                base.clone(),
                PerformanceLedgerUnavailable::NonPositiveWindow,
            ),
        ] {
            assert_eq!(
                ledger_commit_window(previous.as_ref(), &current),
                PerformanceLedgerSample::Unavailable { reason: expected }
            );
        }
        let mut changed = end.clone();
        changed.writer_id = *ids.mint_correlation_id().expect("next writer").transport();
        assert_eq!(
            ledger_commit_window(Some(&base), &changed),
            PerformanceLedgerSample::Unavailable {
                reason: PerformanceLedgerUnavailable::WriterChanged
            }
        );
        let mut wide = end.clone();
        wide.sampled_at_monotonic_ns =
            base.sampled_at_monotonic_ns + MAX_LEDGER_SAMPLE_WINDOW_NS + 1;
        assert_eq!(
            ledger_commit_window(Some(&base), &wide),
            PerformanceLedgerSample::Unavailable {
                reason: PerformanceLedgerUnavailable::WindowTooWide
            }
        );
        let mut reset = end.clone();
        reset.through_sequence = 40;
        assert_eq!(
            ledger_commit_window(Some(&base), &reset),
            PerformanceLedgerSample::Unavailable {
                reason: PerformanceLedgerUnavailable::CounterReset
            }
        );
        let mut overflow_base = base.clone();
        overflow_base.through_sequence = 0;
        let mut overflow = overflow_base.clone();
        overflow.sampled_at_monotonic_ns += 1;
        overflow.successful_commits = u64::MAX;
        overflow.through_sequence = u64::MAX;
        assert_eq!(
            ledger_commit_window(Some(&overflow_base), &overflow),
            PerformanceLedgerSample::Unavailable {
                reason: PerformanceLedgerUnavailable::CounterOverflow
            }
        );
    }

    // Specification criterion 4: https://github.com/HS7097/ActingCommand-Workflow/issues/257#issuecomment-5552006104
    #[test]
    fn b3_summary_samples_before_own_commit_and_reads_legacy() {
        use actingcommand_contract::{
            AuditInput, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventSource,
            OriginModule, PerformancePayloadDraft,
        };
        use actingcommand_ledger::{
            GlobalLedgerError, GlobalLedgerEvidenceConfig, LedgerMaintenance,
            Sha256SecretFingerprinter,
        };
        use std::sync::Arc;
        let temp = tempfile::tempdir().expect("ledger root");
        let database = Arc::new(
            actingcommand_runtime_database::RuntimeDatabase::open_with_initializer::<
                GlobalLedgerError,
            >(
                temp.path(),
                b"sqlite-ledger-contract-seed",
                |_| Ok(()),
                |_| Ok(()),
            )
            .expect("database"),
        );
        let limits = actingcommand_runtime_database::MaintenanceLimits::default();
        let maintenance = LedgerMaintenance::acquire(
            temp.path(),
            true,
            limits,
            limits.deadline().expect("deadline"),
        )
        .expect("maintenance owner");
        maintenance
            .initialize_empty(&database)
            .expect("ready ledger");
        let ledger = maintenance
            .open_writer(database, "neutral-summary-writer".into())
            .expect("ledger");
        let ids = IdentifierIssuer::new().expect("ids");
        let persist = |data: PerformanceSummaryEventData| {
            ledger
                .append(
                    EventDraft::new(
                        ids.mint_event_id().expect("event id"),
                        1_000,
                        EventSeverity::Info,
                        EventOrigin::new(
                            EventSource::Runtime,
                            OriginModule::PerformanceMonitor,
                            EventActor::Runtime,
                        ),
                        EventLinksDraft::default(),
                        PerformancePayloadDraft::summary(data, AuditInput::new()).into(),
                    )
                    .sanitize(
                        &Sha256SecretFingerprinter::new(b"neutral-summary").expect("fingerprinter"),
                    )
                    .expect("sanitized summary"),
                )
                .expect("persist summary")
        };
        let mut monitor = monitor(vec![Ok(sample(1_000, 100)), Ok(sample(61_000, 100))]);
        let mut first = monitor.tick(1_000).expect("first tick");
        monitor
            .attach_ledger_sample(&mut first, &ledger)
            .expect("first statistics");
        let first_data = first
            .events
            .iter()
            .find_map(|event| match event {
                PerformanceSemanticEvent::Summary(data) => Some(data.as_ref().clone()),
                _ => None,
            })
            .expect("first summary");
        assert_eq!(
            first_data.ledger_commits,
            Some(PerformanceLedgerSample::Unavailable {
                reason: PerformanceLedgerUnavailable::NoBaseline
            })
        );
        let first_event = persist(first_data.clone());
        let mut second = monitor.tick(61_000).expect("second tick");
        monitor
            .attach_ledger_sample(&mut second, &ledger)
            .expect("second statistics");
        let second_data = second
            .events
            .iter()
            .find_map(|event| match event {
                PerformanceSemanticEvent::Summary(data) => Some(data.as_ref().clone()),
                _ => None,
            })
            .expect("second summary");
        let Some(PerformanceLedgerSample::Available { window }) = &second_data.ledger_commits
        else {
            panic!("positive consistent window");
        };
        assert_eq!(window.successful_commits, 1);
        assert_eq!(
            (window.first_sequence, window.last_sequence),
            (Some(first_event.sequence()), Some(first_event.sequence()))
        );
        let second_event = persist(second_data);
        let mut legacy = first_data;
        legacy.ledger_commits = None;
        let legacy_event = persist(legacy);
        assert!(
            !serde_json::to_string(&legacy_event)
                .expect("legacy JSON")
                .contains("ledger_commits")
        );
        ledger.close().expect("close writer");
        let snapshot =
            GlobalLedger::open_evidence(GlobalLedgerEvidenceConfig::new(temp.path()), |_| None)
                .expect("read persisted source");
        assert_eq!(
            snapshot.events(),
            &[first_event, second_event, legacy_event]
        );
        assert!(
            snapshot.events()[2]
                .payload()
                .performance_summary()
                .expect("legacy summary")
                .ledger_commits()
                .is_none()
        );
        assert!(snapshot.corrupt_tail().is_none());
    }

    #[test]
    fn deterministic_pressure_counter_starts_and_ends_once() {
        let mut monitor = monitor(vec![
            Ok(sample(1_000, 9_000)),
            Ok(sample(3_000, 9_100)),
            Ok(sample(5_000, 9_000)),
            Ok(sample(7_000, 6_000)),
            Ok(sample(9_000, 6_000)),
            Ok(sample(11_000, 6_000)),
        ]);
        let pressure_events = [1_000, 3_000, 5_000, 7_000, 9_000, 11_000].map(|at| {
            let tick = monitor.tick(at).expect("tick");
            (
                tick.events
                    .iter()
                    .filter(|event| matches!(event, PerformanceSemanticEvent::PressureStarted(_)))
                    .count(),
                tick.events
                    .iter()
                    .filter(|event| matches!(event, PerformanceSemanticEvent::PressureEnded(_)))
                    .count(),
            )
        });
        assert_eq!(
            pressure_events,
            [(0, 0), (0, 0), (1, 0), (0, 0), (0, 0), (0, 1)]
        );
    }

    #[test]
    fn owned_process_registry_includes_runtime_within_the_declared_bound() {
        let mut config = PerformanceMonitorConfig::default();
        for offset in 0..MAX_OWNED_PROCESS_COUNT {
            config = config.with_owned_process(
                u32::MAX - u32::try_from(offset).expect("bounded offset"),
                format!("owned-{offset}"),
            );
        }
        let error = match PerformanceMonitor::enabled(
            config,
            Ok(Box::new(SequenceSampler {
                samples: VecDeque::new(),
            })),
        ) {
            Ok(_) => panic!("runtime PID must not overflow the owned-process registry"),
            Err(error) => error,
        };
        assert_eq!(error.code(), "performance_config_invalid");
    }

    #[test]
    fn pressure_injection_and_pipeline_stutter_enter_failure_context() {
        let mut monitor = monitor(vec![Ok(sample(30_000, 9_500))]);
        let pressure = monitor.tick(30_000).expect("sample");
        let event_id = *IdentifierIssuer::new()
            .expect("identifiers")
            .mint_event_id()
            .expect("event")
            .transport();
        monitor
            .record_event_reference(&pressure.events[0], event_id)
            .expect("event reference");
        let signal = PipelinePerformanceSignal::new("fixture-instance", 31_000, 1_500)
            .expect("signal")
            .with_capture_latency(900)
            .expect("capture")
            .with_recognition_latency(700)
            .expect("recognition")
            .with_action_effect_latency(800)
            .expect("action");
        let events = monitor.record_pipeline_signal(signal).expect("record");
        assert!(matches!(
            events.as_slice(),
            [PerformanceSemanticEvent::StutterDetected(_)]
        ));
        let context = monitor
            .context("fixture-instance", 31_000)
            .expect("context");
        assert!(context.pressure_observed());
        assert_eq!(context.max_frame_gap_ms, Some(1_500));
        assert_eq!(context.max_capture_latency_ms, Some(900));
        assert_eq!(context.max_recognition_latency_ms, Some(700));
        assert_eq!(context.max_action_effect_latency_ms, Some(800));
        assert_eq!(context.related_event_ids, vec![event_id]);
    }

    #[test]
    fn pipeline_probes_synthesize_responsiveness_without_faking_missing_samples() {
        // First red: https://github.com/HS7097/ActingCommand-Workflow/issues/335#issuecomment-5960349709
        let mut empty = monitor(Vec::new());
        assert_eq!(
            empty.control_observation(1_000).expect("empty observation"),
            None
        );
        let events = empty
            .record_pipeline_signal(
                PipelinePerformanceSignal::new("fixture-instance", 1_000, 5_396)
                    .expect("cadence-only signal"),
            )
            .expect("cadence sample");
        assert!(matches!(
            events.as_slice(),
            [PerformanceSemanticEvent::StutterDetected(data)] if data.frame_gap_ms == 5_396
        ));
        assert_eq!(
            empty
                .control_observation(1_000)
                .expect("unmeasured response"),
            None
        );

        let mut host_only = monitor(vec![Ok(sample(1_000, 4_000))]);
        host_only.tick(1_000).expect("host sample");
        host_only
            .record_pipeline_signal(
                PipelinePerformanceSignal::new("fixture-instance", 1_500, 5_396)
                    .expect("cadence-only signal"),
            )
            .expect("cadence sample");
        let host_observation = host_only
            .control_observation(1_500)
            .expect("host observation")
            .expect("measured process pressure");
        assert_eq!(host_observation.observed_at_unix_ms, 1_000);
        assert_eq!(host_observation.host_responsiveness_basis_points, None);
        assert_eq!(host_observation.third_party_pressure_basis_points, Some(0));

        let mut monitor = monitor(vec![Ok(sample(1_000, 4_000))]);
        monitor.tick(1_000).expect("host sample");
        monitor
            .record_pipeline_signal(
                PipelinePerformanceSignal::new("fixture-instance", 1_500, 5_396)
                    .expect("signal")
                    .with_recognition_latency(2_000)
                    .expect("recognition"),
            )
            .expect("pipeline sample");
        let observation = monitor
            .control_observation(1_500)
            .expect("observation")
            .expect("measured observation");
        assert_eq!(observation.observed_at_unix_ms, 1_500);
        assert_eq!(observation.host_responsiveness_basis_points, Some(5_000));
        assert_eq!(observation.third_party_pressure_basis_points, Some(0));
        assert_eq!(
            monitor
                .control_observation(1_600)
                .expect("consumed observation"),
            None
        );

        monitor
            .record_pipeline_signal(
                PipelinePerformanceSignal::new("fixture-instance", 1_700, 60_000)
                    .expect("idle cadence")
                    .with_capture_latency(54)
                    .expect("capture")
                    .with_recognition_latency(300)
                    .expect("recognition")
                    .with_action_effect_latency(200)
                    .expect("action")
                    .with_touch_response(10_000)
                    .expect("touch")
                    .with_capture_acquire(40_000)
                    .expect("acquire"),
            )
            .expect("fast execution after idle");
        let fast = monitor
            .control_observation(1_700)
            .expect("fast observation")
            .expect("measured execution");
        assert_eq!(fast.host_responsiveness_basis_points, Some(10_000));
        assert_eq!(fast.third_party_pressure_basis_points, None);
        assert_eq!(
            monitor
                .context("fixture-instance", 1_700)
                .expect("context")
                .max_frame_gap_ms,
            Some(60_000)
        );
        monitor
            .record_pipeline_signal(
                PipelinePerformanceSignal::new("fixture-instance", 1_800, 60_000)
                    .expect("cadence-only signal"),
            )
            .expect("cadence sample");
        assert_eq!(
            monitor
                .control_observation(1_800)
                .expect("consumed execution"),
            None
        );
        monitor
            .record_pipeline_signal(
                PipelinePerformanceSignal::measured("fixture-instance", 2_000)
                    .with_recognition_latency(2_000)
                    .expect("slow execution"),
            )
            .expect("unconsumed execution");
        assert_eq!(
            monitor
                .control_observation(6_001)
                .expect("expired execution"),
            None
        );
        monitor
            .record_pipeline_signal(
                PipelinePerformanceSignal::new("fixture-instance", 6_002, 5_396)
                    .expect("fresh cadence-only signal"),
            )
            .expect("cadence sample");
        assert_eq!(
            monitor
                .control_observation(6_002)
                .expect("expired execution stays expired"),
            None
        );
    }

    #[test]
    fn incomplete_process_coverage_propagates_unknown_third_party_pressure() {
        let mut denied_heavy = sample(1_000, 4_000);
        denied_heavy.process_coverage = actingcommand_host_metrics::ProcessMetricCoverage {
            enumerated_processes: 100,
            sampled_processes: 1,
            audited_protected_processes_excluded: 0,
            unconfirmed_access_denied_processes: 99,
            unexpectedly_inaccessible_processes: 0,
            readable_basis_points: 100,
        };
        denied_heavy.unavailable_metrics.extend([
            HostMetric::ProcessCpu,
            HostMetric::ProcessRam,
            HostMetric::ProcessIo,
        ]);
        let mut monitor = monitor(vec![Ok(denied_heavy)]);
        monitor.tick(1_000).expect("host sample");
        monitor
            .record_pipeline_signal(
                PipelinePerformanceSignal::new("fixture-instance", 1_500, 2_000)
                    .expect("pipeline signal")
                    .with_recognition_latency(2_000)
                    .expect("measured slow recognition"),
            )
            .expect("pipeline sample");

        let observation = monitor
            .control_observation(1_500)
            .expect("observation")
            .expect("responsiveness observation");
        assert_eq!(observation.host_responsiveness_basis_points, Some(5_000));
        assert_eq!(observation.third_party_pressure_basis_points, None);
    }

    #[test]
    fn sampler_failures_do_not_relabel_old_control_evidence_as_fresh() {
        let mut monitor = monitor(vec![
            Ok(sample(1_000, 4_000)),
            Err(HostMetricsCode::PerformanceSystemTimesFailed.code()),
            Err(HostMetricsCode::PerformanceSystemTimesFailed.code()),
        ]);
        monitor.tick(1_000).expect("host sample");
        monitor
            .record_pipeline_signal(
                PipelinePerformanceSignal::new("fixture-instance", 1_500, 2_000)
                    .expect("pipeline sample")
                    .with_recognition_latency(2_000)
                    .expect("measured slow recognition"),
            )
            .expect("pipeline sample");
        assert_eq!(
            monitor
                .control_observation(1_500)
                .expect("fresh observation")
                .expect("fresh observation")
                .observed_at_unix_ms,
            1_500
        );

        monitor.tick(3_000).expect("first sampler failure");
        assert_eq!(
            monitor
                .control_observation(3_000)
                .expect("first degraded observation"),
            None
        );
        monitor.tick(5_000).expect("second sampler failure");
        assert_eq!(
            monitor
                .control_observation(5_000)
                .expect("second degraded observation"),
            None
        );
    }

    #[test]
    fn typed_pipeline_events_collect_capture_recognition_and_effect_latency() {
        let mut monitor = monitor(Vec::new());
        let identifiers = IdentifierIssuer::new().expect("identifiers");
        let first_frame = *identifiers.mint_frame_id().expect("frame").transport();
        let second_frame = *identifiers.mint_frame_id().expect("frame").transport();
        let recognition_id = *identifiers
            .mint_recognition_id()
            .expect("recognition")
            .transport();
        let action_id = *identifiers.mint_action_id().expect("action").transport();

        for observation in [
            PipelineEventObservation {
                event_type: EventType::CaptureRequested,
                instance_id: "fixture-instance".to_owned(),
                observed_at_unix_ms: 1_000,
                frame_id: Some(first_frame),
                recognition_id: None,
                action_id: None,
                touch_response_us: None,
                capture_acquire_us: None,
                tap: false,
                handset: false,
            },
            PipelineEventObservation {
                event_type: EventType::CaptureCompleted,
                instance_id: "fixture-instance".to_owned(),
                observed_at_unix_ms: 1_100,
                frame_id: Some(first_frame),
                recognition_id: None,
                action_id: None,
                touch_response_us: None,
                capture_acquire_us: None,
                tap: false,
                handset: false,
            },
            PipelineEventObservation {
                event_type: EventType::CaptureRequested,
                instance_id: "fixture-instance".to_owned(),
                observed_at_unix_ms: 1_200,
                frame_id: Some(second_frame),
                recognition_id: None,
                action_id: None,
                touch_response_us: None,
                capture_acquire_us: None,
                tap: false,
                handset: false,
            },
        ] {
            assert!(
                monitor
                    .observe_pipeline_event(observation)
                    .expect("pipeline event")
                    .is_empty()
            );
        }
        let capture_events = monitor
            .observe_pipeline_event(PipelineEventObservation {
                event_type: EventType::CaptureCompleted,
                instance_id: "fixture-instance".to_owned(),
                observed_at_unix_ms: 2_500,
                frame_id: Some(second_frame),
                recognition_id: None,
                action_id: None,
                touch_response_us: None,
                capture_acquire_us: None,
                tap: false,
                handset: false,
            })
            .expect("capture complete");
        assert!(matches!(
            capture_events.as_slice(),
            [PerformanceSemanticEvent::StutterDetected(_)]
        ));

        for observation in [
            PipelineEventObservation {
                event_type: EventType::RecognitionRequested,
                instance_id: "fixture-instance".to_owned(),
                observed_at_unix_ms: 2_600,
                frame_id: Some(second_frame),
                recognition_id: Some(recognition_id),
                action_id: None,
                touch_response_us: None,
                capture_acquire_us: None,
                tap: false,
                handset: false,
            },
            PipelineEventObservation {
                event_type: EventType::RecognitionCompleted,
                instance_id: "fixture-instance".to_owned(),
                observed_at_unix_ms: 3_000,
                frame_id: Some(second_frame),
                recognition_id: Some(recognition_id),
                action_id: None,
                touch_response_us: None,
                capture_acquire_us: None,
                tap: false,
                handset: false,
            },
            PipelineEventObservation {
                event_type: EventType::TaskEffectIntent,
                instance_id: "fixture-instance".to_owned(),
                observed_at_unix_ms: 3_100,
                frame_id: Some(second_frame),
                recognition_id: None,
                action_id: Some(action_id),
                touch_response_us: None,
                capture_acquire_us: None,
                tap: false,
                handset: false,
            },
            PipelineEventObservation {
                event_type: EventType::TaskEffectCompleted,
                instance_id: "fixture-instance".to_owned(),
                observed_at_unix_ms: 3_300,
                frame_id: Some(second_frame),
                recognition_id: None,
                action_id: Some(action_id),
                touch_response_us: None,
                capture_acquire_us: None,
                tap: false,
                handset: false,
            },
        ] {
            assert!(
                monitor
                    .observe_pipeline_event(observation)
                    .expect("pipeline event")
                    .is_empty()
            );
        }

        let context = monitor
            .context("fixture-instance", 3_300)
            .expect("pipeline context");
        assert_eq!(context.health, PerformanceMonitorHealth::Unavailable);
        assert_eq!(context.max_frame_gap_ms, Some(1_400));
        assert_eq!(context.max_capture_latency_ms, Some(1_300));
        assert_eq!(context.max_recognition_latency_ms, Some(400));
        assert_eq!(context.max_action_effect_latency_ms, Some(200));
    }

    #[test]
    fn raw_buffers_never_exceed_declared_bounds() {
        let config = PerformanceMonitorConfig {
            max_system_samples: 3,
            max_pipeline_samples: 2,
            ..PerformanceMonitorConfig::default()
        };
        let samples = (1..=6)
            .map(|index| Ok(sample(index * 1_000, 1_000)))
            .collect::<Vec<_>>();
        let mut monitor = PerformanceMonitor::enabled(
            config,
            Ok(Box::new(SequenceSampler {
                samples: samples.into(),
            })),
        )
        .expect("monitor");
        for index in 1..=6 {
            monitor.tick(index * 1_000).expect("tick");
        }
        for index in 1..=4 {
            monitor
                .record_pipeline_signal(
                    PipelinePerformanceSignal::new("fixture-instance", index * 1_000, 100)
                        .expect("signal"),
                )
                .expect("record");
        }
        assert_eq!(monitor.system_samples.len(), 3);
        assert_eq!(monitor.pipeline_samples.len(), 2);
    }

    /// Adapted and renamed by PERF-TICK-ORDER (the coordinator's ruling; retired name in
    /// `ci/retired-gates.toml`): it pinned that a signal earlier than the newest one is refused.
    #[test]
    fn out_of_order_pipeline_signal_is_kept_at_the_newest_samples_time() {
        let mut monitor = monitor(Vec::new());
        for (at, frame_gap_ms) in [(2_000, 100), (1_000, 200), (3_000, 300)] {
            monitor
                .record_pipeline_signal(
                    PipelinePerformanceSignal::new("fixture-instance", at, frame_gap_ms)
                        .expect("signal"),
                )
                .expect("a signal in any order");
        }
        assert_eq!(
            monitor
                .pipeline_samples
                .iter()
                .map(|sample| (sample.observed_at_unix_ms, sample.frame_gap_ms))
                .collect::<Vec<_>>(),
            vec![(2_000, Some(100)), (2_000, Some(200)), (3_000, Some(300))]
        );
    }

    #[test]
    fn pipeline_monitor_failure_is_explicitly_degraded_and_related_to_the_trigger() {
        let mut monitor = monitor(Vec::new());
        let identifiers = IdentifierIssuer::new().expect("identifiers");
        let frame_id = *identifiers.mint_frame_id().expect("frame").transport();
        let event_id = *identifiers.mint_event_id().expect("event").transport();
        let error = monitor
            .observe_pipeline_event(PipelineEventObservation {
                event_type: EventType::CaptureCompleted,
                instance_id: "fixture-instance".to_owned(),
                observed_at_unix_ms: 2_000,
                frame_id: Some(frame_id),
                recognition_id: None,
                action_id: None,
                touch_response_us: None,
                capture_acquire_us: None,
                tap: false,
                handset: false,
            })
            .expect_err("missing capture start");
        let degraded = monitor
            .record_monitor_failure(2_000, error.outcome(), Some(event_id))
            .expect("degraded monitor");
        assert!(matches!(
            degraded.events.as_slice(),
            [PerformanceSemanticEvent::MonitorDegraded(data)]
                if data.outcome.as_ref().map(|outcome| outcome.code().as_str())
                    == Some("performance_pipeline_start_missing")
                    && data.unavailable_metrics == pipeline_metrics()
        ));
        let context = monitor
            .context("fixture-instance", 2_000)
            .expect("degraded context");
        assert_eq!(context.health, PerformanceMonitorHealth::Unavailable);
        assert_eq!(context.related_event_ids, vec![event_id]);
        assert!(!context.pressure_observed());
    }

    #[test]
    fn pipeline_monitor_recovers_only_after_a_successful_observation() {
        let mut monitor = monitor(vec![Ok(sample(1_000, 2_000))]);
        monitor.tick(1_000).expect("host sample");
        let degraded = monitor
            .record_monitor_failure(
                2_000,
                Outcome::new(HostCode::PerformancePipelineStartMissing),
                None,
            )
            .expect("degraded monitor");
        assert!(matches!(
            degraded.events.as_slice(),
            [PerformanceSemanticEvent::MonitorDegraded(_)]
        ));
        let recovered = monitor
            .record_pipeline_success(2_100)
            .expect("recovered monitor");
        assert!(matches!(
            recovered.as_slice(),
            [PerformanceSemanticEvent::MonitorRecovered(data)]
                if data.health == PerformanceMonitorHealth::Partial
        ));
    }

    #[test]
    fn repeated_sampler_failure_degrades_then_stops_bounded_sampling() {
        let mut monitor = monitor(vec![
            Err(HostMetricsCode::PerformanceSystemTimesFailed.code()),
            Err(HostMetricsCode::PerformanceSystemTimesFailed.code()),
            Err(HostMetricsCode::PerformanceSystemTimesFailed.code()),
        ]);
        let first = monitor.tick(1_000).expect("first");
        let second = monitor.tick(3_000).expect("second");
        let third = monitor.tick(5_000).expect("third");
        assert!(matches!(
            first.events.as_slice(),
            [PerformanceSemanticEvent::MonitorDegraded(_)]
        ));
        assert_eq!(first.events[0].severity(), EventSeverity::Warning);
        assert!(second.events.is_empty());
        assert!(third.stop_sampling);
        assert!(matches!(
            third.events.as_slice(),
            [PerformanceSemanticEvent::MonitorDegraded(data)] if data.terminal
        ));
        assert_eq!(third.events[0].severity(), EventSeverity::Error);
        let stopped = monitor.tick(7_000).expect("stopped monitor");
        assert!(stopped.stop_sampling);
        assert!(stopped.events.is_empty());
        monitor
            .record_pipeline_signal(
                PipelinePerformanceSignal::new("fixture-instance", 7_000, 1_500)
                    .expect("pipeline signal"),
            )
            .expect("pipeline collection remains available");
        let context = monitor.context("fixture-instance", 5_000).expect("context");
        assert_eq!(context.health, PerformanceMonitorHealth::Unavailable);
        assert!(!context.pressure_observed());
        let pipeline_context = monitor
            .context("fixture-instance", 7_000)
            .expect("pipeline context");
        assert_eq!(pipeline_context.max_frame_gap_ms, Some(1_500));
    }
}
