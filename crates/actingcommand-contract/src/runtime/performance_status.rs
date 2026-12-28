// SPDX-License-Identifier: AGPL-3.0-only

//! `RuntimeOperation::PerformanceStatus` (Workflow #385 P-m, frozen model PERF v1.4.2 §4.6;
//! register §1.61 W15): what the shadow measurement holds now, one host row and one row per
//! registered instance. Both views are read from the same input: the normal view is the curve in
//! effect, the learning view caps it (§4.5.2). The read is answered from memory; it reads and
//! records nothing in the ledger, and it changes no dispatch (`mode` `observe` acts on nothing).

use super::{RuntimeContractError, RuntimeContractResult};
use crate::codes::RuntimeContractCode;
use crate::outcome::{Category, Outcome};
use crate::{
    MAX_RESPONSIVENESS_BP, MIN_PACING_FACTOR_MILLI, PerformanceMonitorHealth,
    PerformancePacingMode, PerformancePacingPhase, PerformancePacingStage,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The most instance rows one status answers.
pub const MAX_PERFORMANCE_STATUS_INSTANCES: usize = 256;
/// The most warnings one status carries.
pub const MAX_PERFORMANCE_STATUS_WARNINGS: usize = 64;
/// A full dispatch share, in thousandths.
const FULL_SHARE_MILLI: u16 = 1_000;

/// The time a view spent in each stage, in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerformanceStageDwell {
    pub s0_ms: u64,
    pub s1_ms: u64,
    pub s2_ms: u64,
    pub s3_ms: u64,
    pub s4_ms: u64,
}

impl PerformanceStageDwell {
    /// Adds `elapsed_ms` to `stage`'s time.
    pub fn add(&mut self, stage: PerformancePacingStage, elapsed_ms: u64) {
        let slot = match stage {
            PerformancePacingStage::S0 => &mut self.s0_ms,
            PerformancePacingStage::S1 => &mut self.s1_ms,
            PerformancePacingStage::S2 => &mut self.s2_ms,
            PerformancePacingStage::S3 => &mut self.s3_ms,
            PerformancePacingStage::S4 => &mut self.s4_ms,
        };
        *slot = slot.saturating_add(elapsed_ms);
    }

    /// The sum of this and `other`, stage by stage.
    pub fn plus(self, other: Self) -> Self {
        Self {
            s0_ms: self.s0_ms.saturating_add(other.s0_ms),
            s1_ms: self.s1_ms.saturating_add(other.s1_ms),
            s2_ms: self.s2_ms.saturating_add(other.s2_ms),
            s3_ms: self.s3_ms.saturating_add(other.s3_ms),
            s4_ms: self.s4_ms.saturating_add(other.s4_ms),
        }
    }
}

/// One view of a row (PERF §4.6): the stage and the dispatch share it gives now, the time it
/// spent in each stage over the last 24 h and since the Runtime started, and how often it would
/// have stopped work: for the host, its `allowed` falling to 0; for an instance, its share
/// falling to 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerformanceViewStatus {
    pub pacing_stage: PerformancePacingStage,
    pub share_milli: u16,
    pub dwell_24h: PerformanceStageDwell,
    pub dwell_total: PerformanceStageDwell,
    pub stops_24h: u32,
    pub stops_total: u32,
}

impl PerformanceViewStatus {
    fn valid(&self) -> bool {
        self.share_milli <= FULL_SHARE_MILLI
            && self.stops_24h <= self.stops_total
            && (self.share_milli == 0) == (self.pacing_stage == PerformancePacingStage::S4)
    }
}

/// The host row (PERF §4.6): the host's own responsiveness (`R_host`, absent while no host signal
/// is known) and the tracked value the curve reads (`responsiveness_bp`), the curve's stage and
/// factor there, both views with the number of instances each would let take a new run
/// (`allowed`, §6.1), and the stage and factor that take effect (`mode` `observe`: S0 and 1000).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimePerformanceHostStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_responsiveness_bp: Option<u16>,
    pub responsiveness_bp: u16,
    pub pacing_stage: PerformancePacingStage,
    pub factor_milli: u32,
    pub learning_view: PerformanceViewStatus,
    pub learning_view_allowed: u32,
    pub normal_view: PerformanceViewStatus,
    pub normal_view_allowed: u32,
    pub effective_stage: PerformancePacingStage,
    pub effective_factor_milli: u32,
}

/// One instance's row (PERF §4.6): its emulator responsiveness (`R_emu(i)`, absent while unknown)
/// and the tracked value of `R(i) = min(R_host, R_emu(i))`, the curve's stage and factor there,
/// both views with whether the instance is among those each view lets take a new run, and the
/// stage and factor that take effect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimePerformanceInstanceStatus {
    pub instance_alias: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emulator_responsiveness_bp: Option<u16>,
    pub responsiveness_bp: u16,
    pub pacing_stage: PerformancePacingStage,
    pub factor_milli: u32,
    pub learning_view: PerformanceViewStatus,
    pub learning_view_allowed: bool,
    pub normal_view: PerformanceViewStatus,
    pub normal_view_allowed: bool,
    pub effective_stage: PerformancePacingStage,
    pub effective_factor_milli: u32,
}

/// #422 W1-8 (P29; since 0.12.25): the view pages the ledger's reader pool read since the
/// Runtime started, read from memory: how many (`pages`), their summed time (`total_ms`, so
/// `total_ms / pages` is the mean), the longest one (`longest_ms`) and the last one (`last_ms`), in
/// milliseconds. A page the pool answered without reading it is not counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReadPagesStatus {
    pub pages: u64,
    pub total_ms: u64,
    pub longest_ms: u64,
    pub last_ms: u64,
}

impl LedgerReadPagesStatus {
    /// No page yet is all zero; a page's time is within the longest, the longest within the sum.
    fn valid(&self) -> bool {
        if self.pages == 0 {
            return *self == Self::default();
        }
        self.last_ms <= self.longest_ms && self.longest_ms <= self.total_ms
    }
}

/// Since 0.12.196 (`runtime-client` 43; `contracts/ledger-observer.md` §15): what the ledger's
/// background check does now, in the answer's `ledger_check` and in its own records (vocabulary
/// `ledger_check_phase`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerCheckPhase {
    /// The ledger was just opened, and the check looks for its newest record of itself among the
    /// ledger's health records: what it had read before is not known yet. In the status and the
    /// daemon's log alone; no record of the ledger says it.
    Searching,
    /// A pass reads the records one by one.
    Rows,
    /// The pass has read every record; the check of the whole database file runs, or starts next.
    WholeFile,
    /// Nothing is under way: the next pass reads from the first record.
    Waiting,
}

/// Since 0.12.196: what ended a check of the whole database file before it had read all of it
/// (vocabulary `ledger_check_interruption`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerCheckInterruption {
    /// The write-ahead log passed the limit it has while a table is read
    /// (`ledger_observer.scrub_whole_file_check_wal_limit_bytes`; until 0.12.200
    /// `ledger_observer.wal_limit_bytes`), or was not copied back before the next table.
    LogOverLimit,
    /// The Runtime ended while the check ran; the next one found it so as it opened the ledger.
    RuntimeEnded,
}

/// Since 0.12.196: the latest interruption of a whole-file check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerCheckInterrupted {
    pub at_unix_ms: u64,
    pub by: LedgerCheckInterruption,
}

/// Since 0.12.196 (`runtime-client` 43; `contracts/ledger-observer.md` §15): how far the ledger's
/// background check is, from memory. A round is a pass over every record and the check of the whole
/// database file at its end. `checked_at_unix_ms` is the end of the latest round that found the
/// ledger sound; while none has ended, `unchecked_since_unix_ms` is when the first Runtime that
/// keeps these times opened the ledger. Of the two exactly one is there, and none in the phase
/// `searching`, which does not know them yet. `rows_checked` of `rows_total` records are read by the
/// pass under way, or by the latest one while none is; 0 while `searching`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerCheckStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unchecked_since_unix_ms: Option<u64>,
    pub phase: LedgerCheckPhase,
    pub rows_checked: u64,
    pub rows_total: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted: Option<LedgerCheckInterrupted>,
}

impl LedgerCheckStatus {
    fn valid(&self) -> bool {
        let times = usize::from(self.checked_at_unix_ms.is_some())
            + usize::from(self.unchecked_since_unix_ms.is_some());
        times == usize::from(self.phase != LedgerCheckPhase::Searching)
            && self.rows_checked <= self.rows_total
    }
}

/// #407 PERF-READ (register §1.280; since 0.12.41): the most vision models one status lists, in
/// `memory.vision_models` and in `vision` each.
pub const MAX_PERFORMANCE_STATUS_VISION_MODELS: usize = 256;
/// The longest `model_ref` a vision row carries (the kernel's own bound).
const MAX_VISION_MODEL_REF_BYTES: usize = 4_096;

/// #407 PERF-READ: the Runtime process's own memory counters, in bytes (on Windows
/// `GetProcessMemoryInfo` on itself): private bytes, working set and peak working set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessMemoryStatus {
    pub private_bytes: u64,
    pub working_set_bytes: u64,
    pub peak_working_set_bytes: u64,
}

/// #407 PERF-READ: the capture frame stores alive now (one per run, read-only observation, Lab
/// observation and monitor probe that holds one): how many, the bytes and frames they hold in
/// memory, summed, and the resident bytes of the largest one. Each store's own accounting.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameStoresMemoryStatus {
    pub stores: u64,
    pub resident_bytes: u64,
    pub resident_frames: u64,
    pub largest_resident_bytes: u64,
}

impl FrameStoresMemoryStatus {
    /// No store holds nothing; the largest store is within the sum.
    fn valid(&self) -> bool {
        if self.stores == 0 {
            return *self == Self::default();
        }
        self.largest_resident_bytes <= self.resident_bytes
    }
}

/// #407 PERF-READ: the kind of a vision model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisionModelKind {
    Ocr,
    Nn,
}

/// #407 PERF-READ: one vision model loaded now: its `model_ref`, its kind and the growth of the
/// process's private bytes across its load (after less before, so an allocation of another
/// thread meanwhile counts too), absent when either sample failed or the engine was built before
/// the provider (not loaded by it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisionModelMemoryStatus {
    pub model_ref: String,
    pub kind: VisionModelKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_private_bytes: Option<u64>,
}

/// #407 PERF-READ: the ledger's capture queue now: the bytes and the records of its memory
/// segment (the records' measured size, as its watermarks count them).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerCaptureMemoryStatus {
    pub bytes: u64,
    pub entries: u64,
}

/// #407 PERF-READ: the runs running now whose preparation measured their main package, and the
/// bytes those packages hold in memory, summed (each the task timing's `package_load_bytes`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackagesMemoryStatus {
    pub runs: u64,
    pub resident_bytes: u64,
}

impl PackagesMemoryStatus {
    fn valid(&self) -> bool {
        self.runs > 0 || self.resident_bytes == 0
    }
}

/// #407 PERF-READ: the entries of the two fact stores now: the instance facts active and the
/// Runtime's own facts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactStoresMemoryStatus {
    pub instance_facts: u64,
    pub runtime_facts: u64,
}

/// #407 PERF-READ (register §1.280; since 0.12.41): the Runtime process's memory and the parts
/// its owners hold, all read from memory. `process` is absent, never zero, when its sample
/// failed or when the parts would claim more than it (the status then carries the warning
/// `perf_memory_unavailable`). With `process`, the parts' bytes
/// (frame stores, vision model loads, the capture queue, packages) never exceed its private
/// bytes. Fact stores are counted in entries, not bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeMemoryStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<ProcessMemoryStatus>,
    pub frame_stores: FrameStoresMemoryStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vision_models: Vec<VisionModelMemoryStatus>,
    pub ledger_capture: LedgerCaptureMemoryStatus,
    pub packages: PackagesMemoryStatus,
    pub facts: FactStoresMemoryStatus,
}

impl RuntimeMemoryStatus {
    /// The bytes the named parts claim: the frame stores' resident bytes, each loaded vision
    /// model's load growth, the capture queue's bytes and the running packages' bytes; `None` on
    /// overflow.
    pub fn parts_bytes(&self) -> Option<u64> {
        self.vision_models
            .iter()
            .filter_map(|model| model.load_private_bytes)
            .try_fold(
                self.frame_stores
                    .resident_bytes
                    .checked_add(self.ledger_capture.bytes)?
                    .checked_add(self.packages.resident_bytes)?,
                u64::checked_add,
            )
    }

    fn valid(&self) -> bool {
        let process_valid = self.process.is_none_or(|process| {
            process.working_set_bytes <= process.peak_working_set_bytes
                && self
                    .parts_bytes()
                    .is_some_and(|parts| parts <= process.private_bytes)
        });
        let mut models = BTreeSet::new();
        process_valid
            && self.parts_bytes().is_some()
            && self.frame_stores.valid()
            && self.packages.valid()
            && self.vision_models.len() <= MAX_PERFORMANCE_STATUS_VISION_MODELS
            && self.vision_models.iter().all(|model| {
                valid_model_ref(&model.model_ref)
                    && models.insert((model.kind, model.model_ref.as_str()))
            })
    }
}

/// #407 PERF-READ (register §1.280; since 0.12.41): one vision model's requests since the
/// Runtime started, from memory: the requests that waited for its lock, the inferences its engine
/// ran, and, in microseconds, the time they waited for its lock and the time its engine took,
/// summed and the longest. A load is neither: it is counted in neither time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisionModelTimingStatus {
    pub model_ref: String,
    pub kind: VisionModelKind,
    pub requests: u64,
    pub inferences: u64,
    pub lock_wait_total_us: u64,
    pub lock_wait_longest_us: u64,
    pub inference_total_us: u64,
    pub inference_longest_us: u64,
}

impl VisionModelTimingStatus {
    /// An inference followed a request; a longest time is within its sum; no request, no time.
    fn valid(&self) -> bool {
        valid_model_ref(&self.model_ref)
            && self.inferences <= self.requests
            && self.lock_wait_longest_us <= self.lock_wait_total_us
            && self.inference_longest_us <= self.inference_total_us
            && (self.requests > 0 || self.lock_wait_total_us == 0)
            && (self.inferences > 0 || self.inference_total_us == 0)
    }
}

/// A vision row's `model_ref`: a bounded logical name, never a host path.
fn valid_model_ref(model_ref: &str) -> bool {
    !model_ref.trim().is_empty()
        && model_ref.len() <= MAX_VISION_MODEL_REF_BYTES
        && !model_ref.contains(['/', '\\', ':'])
        && !model_ref.chars().any(char::is_control)
}

/// The answer of `PerformanceStatus`: the mode in effect and, for `full`, the phase; whether the
/// learning view caps the normal one; the monitor's health; the host row; one row per registered
/// instance; and the measurement's warnings now (`perf_probe_unavailable` for a host probe that
/// could not run, `perf_baseline_clamped` for a baseline held at its bound). #422 W1-8 (P29):
/// `ledger_read_pages`, the ledger reader pool's pages and their times, absent when the Runtime's
/// ledger has no reader pool. #407 PERF-READ (§1.280, since 0.12.41; `runtime-client` 6):
/// `memory`, the process's memory and the parts its owners hold, and `vision`, each vision
/// model's lock waits and inference times since the start (absent while no model was asked);
/// `perf_memory_unavailable` among the warnings when `memory.process` is absent. Since 0.12.196
/// (`runtime-client` 43): `ledger_check`, only in the answer to a request that asks for it
/// (`PerformanceStatus.with_ledger_check`), absent when the Runtime's ledger has no background
/// check and until that check has opened the ledger; its phase is `searching` while it looks for
/// where the one before it stood.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimePerformanceStatus {
    pub observed_at_unix_ms: u64,
    pub pacing_mode: PerformancePacingMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pacing_phase: Option<PerformancePacingPhase>,
    pub learning: bool,
    pub monitor_health: PerformanceMonitorHealth,
    pub host: RuntimePerformanceHostStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<RuntimePerformanceInstanceStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Outcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger_read_pages: Option<LedgerReadPagesStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger_check: Option<LedgerCheckStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<RuntimeMemoryStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vision: Vec<VisionModelTimingStatus>,
}

impl RuntimePerformanceStatus {
    /// The shape rules: responsiveness within 10 000 basis points, shares within 1 000, factors
    /// never below 1 000, a share of 0 exactly at S4, a phase only under `full`, each instance
    /// once by a valid alias, every warning a warning, the bounds above, (#422 W1-8) the
    /// ledger's page times in order, its check's rows within their total, and (#407 PERF-READ) the memory parts within the process's
    /// private bytes, each vision model once per kind with its times in order.
    pub fn validate(&self) -> RuntimeContractResult<()> {
        let invalid = || RuntimeContractError::new(RuntimeContractCode::InvalidPerformanceStatus);
        let host = &self.host;
        let responsiveness_valid =
            |value: Option<u16>| value.is_none_or(|value| value <= MAX_RESPONSIVENESS_BP);
        let mut timed = BTreeSet::new();
        if self.observed_at_unix_ms == 0
            || self.ledger_read_pages.is_some_and(|pages| !pages.valid())
            || self.ledger_check.is_some_and(|check| !check.valid())
            || self.memory.as_ref().is_some_and(|memory| !memory.valid())
            || self.vision.len() > MAX_PERFORMANCE_STATUS_VISION_MODELS
            || !self
                .vision
                .iter()
                .all(|model| model.valid() && timed.insert((model.kind, model.model_ref.as_str())))
            || self.pacing_phase.is_some() && self.pacing_mode != PerformancePacingMode::Full
            || !responsiveness_valid(host.host_responsiveness_bp)
            || !responsiveness_valid(Some(host.responsiveness_bp))
            || host.factor_milli < MIN_PACING_FACTOR_MILLI
            || host.effective_factor_milli < MIN_PACING_FACTOR_MILLI
            || !host.learning_view.valid()
            || !host.normal_view.valid()
            || self.instances.len() > MAX_PERFORMANCE_STATUS_INSTANCES
            || self.warnings.len() > MAX_PERFORMANCE_STATUS_WARNINGS
            || self
                .warnings
                .iter()
                .any(|warning| warning.category() != Category::Warning)
        {
            return Err(invalid());
        }
        let allowed_bound = u32::try_from(self.instances.len()).map_err(|_| invalid())?;
        if host.learning_view_allowed > allowed_bound || host.normal_view_allowed > allowed_bound {
            return Err(invalid());
        }
        let mut aliases = BTreeSet::new();
        for row in &self.instances {
            if crate::validate_instance_alias(&row.instance_alias).is_err()
                || !aliases.insert(row.instance_alias.as_str())
                || !responsiveness_valid(row.emulator_responsiveness_bp)
                || !responsiveness_valid(Some(row.responsiveness_bp))
                || row.factor_milli < MIN_PACING_FACTOR_MILLI
                || row.effective_factor_milli < MIN_PACING_FACTOR_MILLI
                || !row.learning_view.valid()
                || !row.normal_view.valid()
            {
                return Err(invalid());
            }
        }
        Ok(())
    }
}
