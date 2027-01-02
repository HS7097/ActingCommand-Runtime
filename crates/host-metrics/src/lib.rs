// SPDX-License-Identifier: AGPL-3.0-only

//! Safe host-counter boundary for platform-specific performance APIs.

#![deny(unsafe_op_in_unsafe_fn)]

use actingcommand_contract::outcome::Code;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

mod capacity;
pub mod codes;
// The first Ctrl+C of this process's console, taken as a request to stop (`ledger-maintenance verify
// --structure`).
pub mod console_interrupt;
// RB-2: this process's own memory and I/O priority, set and read back at actingd's start.
pub mod process_priority;
// WD-MT (Workflow #421): this process's own stdout and stderr, made not inheritable at
// actingd's start; #398 DB-3: with its stdin, at the start of the workspace's other programs
// that start a child.
pub mod standard_handles;
// Since 0.12.205: who may open a file, read from one file and given to a new copy of it before the copy
// holds a byte; the Lab's `vision place` keeps its copies of the configuration, which holds a salt, so.
#[cfg(windows)]
pub mod file_access;
// Since 0.12.198: in which external step's job a process is, by which the adb gate tells such a step's
// programs.
#[cfg(windows)]
mod step_job;
// Since 0.12.195 (moved from the device crate): which process listens on a TCP port, and which
// holds the client's end of a connection within this machine.
mod tcp_listener;
// Workflow #382 H-5 (test plan v2.2 §3.6 G20): capacity sampling with an injected volume
// resolver and free-space query.
#[cfg(test)]
mod gate_382_h5;
pub use capacity::{CapacitySample, CapacityTarget, CapacityUnavailable, sample_capacity};
pub use codes::{ConnectivityReason, HostMetricsCode, HostMetricsLocation};
#[cfg(windows)]
pub use step_job::{current_user_sid, sees_step_job, step_job};
pub use tcp_listener::{
    LoopbackListener, connection_owner, listening_ports, listening_process, loopback_listener,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalMemorySample {
    pub total_bytes: u64,
    pub available_bytes: u64,
}

/// Uses the same platform memory observation as the existing host RAM counter.
pub fn sample_physical_memory() -> Result<PhysicalMemorySample, Code> {
    #[cfg(windows)]
    {
        windows::sample_physical_memory()
    }
    #[cfg(not(windows))]
    {
        Err(HostMetricsCode::PerformanceSamplerUnsupported.code())
    }
}

/// #503 MEM (register §1.556): the host's commit as the operating system reports it, in bytes: the
/// commit limit (physical memory and the page files as they are now) and the commit this process
/// may still take, which without a job object is what the system has left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitSample {
    pub limit_bytes: u64,
    pub available_bytes: u64,
}

/// #503 MEM: reads the host's commit once, from the same platform memory observation as
/// [`sample_physical_memory`] (on Windows `GlobalMemoryStatusEx`, its page-file members); a platform
/// without it answers `performance_sampler_unsupported`.
pub fn sample_commit() -> Result<CommitSample, Code> {
    #[cfg(windows)]
    {
        windows::sample_commit()
    }
    #[cfg(not(windows))]
    {
        Err(HostMetricsCode::PerformanceSamplerUnsupported.code())
    }
}

/// #407 PERF-READ: this process's own memory counters, in bytes: its private bytes (the commit
/// charge only it holds), its working set and its peak working set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnProcessMemory {
    pub private_bytes: u64,
    pub working_set_bytes: u64,
    pub peak_working_set_bytes: u64,
}

/// #407 PERF-READ: reads this process's own memory counters (on Windows `GetProcessMemoryInfo` on
/// itself, extended counters); a platform without them answers `performance_sampler_unsupported`.
pub fn sample_own_process_memory() -> Result<OwnProcessMemory, Code> {
    #[cfg(windows)]
    {
        windows::sample_own_process_memory()
    }
    #[cfg(not(windows))]
    {
        Err(HostMetricsCode::PerformanceSamplerUnsupported.code())
    }
}

/// Resolve the current binding without taking another free-space sample.
pub fn capacity_volume(path: &Path) -> Result<String, CapacityUnavailable> {
    capacity::volume(path)
}

/// One process id as the operating system reports it now, read with the same limited
/// query and creation time as the process sampler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessProbe {
    /// A running process has this id; its creation time in Unix milliseconds.
    Running { created_at_unix_ms: u64 },
    /// No running process has this id: none exists, or the one that exists has exited.
    NotRunning,
    /// The operating system did not decide, for example because it refused the query.
    Unknown(Code),
}

pub fn probe_process(pid: u32) -> ProcessProbe {
    #[cfg(windows)]
    {
        windows::probe_process(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        ProcessProbe::Unknown(HostMetricsCode::ProcessProbeUnsupported.code())
    }
}

/// Since 0.12.195 (the adb gate): the program one running process runs and when the process was
/// created, both read through one open of it, so that they are of the same process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessImage {
    /// The full path of its executable file, as the operating system says it.
    pub path: String,
    /// Its creation time in the system's 100 ns units since 1601.
    pub created_at_windows_100ns: u64,
}

/// Reads [`ProcessImage`] of the process `pid` with a limited query; `None` when no running process
/// has the id, when it cannot be opened or one of the two cannot be read (another user's or a
/// protected process), and on an operating system other than Windows.
pub fn process_image(pid: u32) -> Option<ProcessImage> {
    #[cfg(windows)]
    {
        windows::process_image(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// Since 0.12.198 (the adb gate): the command line the process `pid` was started with, read with the
/// limited query of [`process_image`]; `None` when no running process has the id, when it cannot be
/// opened or its command line cannot be read (another user's or a protected process), and on an
/// operating system other than Windows.
pub fn process_command_line(pid: u32) -> Option<String> {
    #[cfg(windows)]
    {
        windows::process_command_line(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// #503 HALT-1 (the watchdog's second process probe, which uses no WMI): one process the operating
/// system's process list shows with a given executable name: its id, and its full image path when
/// a limited query can read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedProcess {
    pub pid: u32,
    pub image_path: Option<String>,
}

/// #503 HALT-1: the processes whose executable name is `image_name`, compared ignoring ASCII case,
/// from the operating system's process list now (on Windows the Toolhelp snapshot the process
/// sampler takes); a process whose path cannot be read keeps none. A list that cannot be taken is
/// its code; an operating system other than Windows answers `process_probe_unsupported`.
pub fn processes_named(image_name: &str) -> Result<Vec<NamedProcess>, Code> {
    #[cfg(windows)]
    {
        windows::processes_named(image_name)
    }
    #[cfg(not(windows))]
    {
        let _ = image_name;
        Err(HostMetricsCode::ProcessProbeUnsupported.code())
    }
}

/// Workflow #71 FLK-10: one process id's creation time exactly as the operating system keeps it,
/// read with the same limited query, the same exit check and the same codes as
/// [`probe_process`]. The Lab's environment-detection lock names its holder's start with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessCreationProbe {
    /// A running process has this id; its creation time as a Windows `FILETIME`, 100 ns
    /// intervals since 1601-01-01T00:00:00Z, after the Unix epoch.
    Running { created_at_windows_100ns: u64 },
    /// No running process has this id: none exists, or the one that exists has exited.
    NotRunning,
    /// The operating system did not decide, for example because it refused the query.
    Unknown(Code),
}

/// Reads one process's creation time; see [`ProcessCreationProbe`]. On an operating system other
/// than Windows the answer is `process_probe_unsupported`.
pub fn probe_process_creation(pid: u32) -> ProcessCreationProbe {
    #[cfg(windows)]
    {
        windows::probe_process_creation(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        ProcessCreationProbe::Unknown(HostMetricsCode::ProcessProbeUnsupported.code())
    }
}

/// Workflow #71 FLK-10: this host's DNS host name, the host-name part of the computer's full DNS
/// name, which `hostname.exe` prints (on Windows `GetComputerNameExW` with
/// `ComputerNameDnsHostname`), read without starting a program. A failed query is the operating
/// system's error; an operating system other than Windows answers `Unsupported`.
pub fn dns_host_name() -> std::io::Result<String> {
    #[cfg(windows)]
    {
        windows::dns_host_name()
    }
    #[cfg(not(windows))]
    {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Workflow #467 RPT-1 fix round 1 (`report export`'s masks): this computer's full DNS name, its
/// DNS host name and its domain (on Windows `GetComputerNameExW` with
/// `ComputerNameDnsFullyQualified`), read without starting a program; empty when the computer
/// has no DNS name. A failed query is the operating system's error; an operating system other
/// than Windows answers `Unsupported`.
pub fn dns_full_name() -> std::io::Result<String> {
    #[cfg(windows)]
    {
        windows::dns_full_name()
    }
    #[cfg(not(windows))]
    {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Workflow #71 FLK-10: fills `buffer` from the operating system's random number generator (on
/// Windows `BCryptGenRandom` with the system-preferred generator), without starting a program. A
/// failed call is an error with its status; an operating system other than Windows answers
/// `Unsupported`.
pub fn fill_system_random(buffer: &mut [u8]) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        windows::fill_system_random(buffer)
    }
    #[cfg(not(windows))]
    {
        let _ = buffer;
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// What the operating system reports about the host's internet connectivity (Workflow #369 S6a,
/// from #361 P3). It is the operating system's own status (on Windows
/// `GetNetworkConnectivityHint`, which its network connectivity status indicator keeps): reading
/// it opens no socket, sends nothing and resolves no name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkConnectivity {
    /// Internet access, constrained internet access (for example behind a captive portal)
    /// included.
    Internet,
    /// No internet access: no network, local access only, or a hidden network.
    NoInternet,
    /// The operating system did not decide: why, with its error code when it gave one.
    Unknown {
        reason: ConnectivityReason,
        os_error: Option<u32>,
    },
}

/// Reads the operating system's connectivity status once; see [`NetworkConnectivity`].
pub fn network_connectivity() -> NetworkConnectivity {
    #[cfg(windows)]
    {
        windows::network_connectivity()
    }
    #[cfg(not(windows))]
    {
        NetworkConnectivity::Unknown {
            reason: ConnectivityReason::UnsupportedOs,
            os_error: None,
        }
    }
}

#[cfg(windows)]
mod windows;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HostMetric {
    CpuPerCore,
    DiskQueueDepth,
    DiskLatency,
    Gpu,
    ProcessCpu,
    ProcessRam,
    ProcessIo,
    ForegroundProcess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessOwnership {
    Runtime,
    Owned,
    ThirdParty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSample {
    pub pid: u32,
    pub process_name: String,
    pub ownership: ProcessOwnership,
    pub cpu_basis_points: u16,
    pub working_set_bytes: u64,
    pub peak_working_set_bytes: Option<u64>,
    pub process_created_at_windows_100ns: Option<u64>,
    pub io_bytes_per_second: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundSample {
    pub process: ProcessSample,
    pub fullscreen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessMetricCoverage {
    pub enumerated_processes: u32,
    pub sampled_processes: u32,
    pub audited_protected_processes_excluded: u32,
    pub unconfirmed_access_denied_processes: u32,
    pub unexpectedly_inaccessible_processes: u32,
    pub readable_basis_points: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostSample {
    pub observed_at_unix_ms: u64,
    pub cpu_total_basis_points: u16,
    pub cpu_per_core_basis_points: Vec<u16>,
    pub ram_used_basis_points: u16,
    pub disk_queue_depth_milli: Option<u32>,
    pub disk_latency_micros: Option<u64>,
    pub gpu_basis_points: Option<u16>,
    pub foreground: Option<ForegroundSample>,
    pub owned_processes: Vec<ProcessSample>,
    pub third_party_high_load: Vec<ProcessSample>,
    pub process_coverage: ProcessMetricCoverage,
    pub unavailable_metrics: Vec<HostMetric>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessLoadThresholds {
    pub cpu_basis_points: u16,
    pub io_bytes_per_second: u64,
    /// Workflow #385 PM-CFG (`performance.monitor.process_coverage_min_bp`): below this share
    /// of readable processes, in basis points, the process metrics are unavailable.
    pub min_coverage_basis_points: u16,
}

/// #503 NOISE-A (register §1.552): the executable images whose processes the Runtime runs or
/// manages beside its own process and the processes it starts, which the process sampler counts
/// as owned. An image is a full path; a path with one directory level left open (a directory,
/// any one directory under it, then the rest of the path); or an executable name, wherever its
/// image lies. Paths and names compare ignoring ASCII case, `/` and `\` are one separator and a
/// leading `\\?\` is no part of a path. An image that no process runs changes nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnedImageSet {
    paths: BTreeSet<String>,
    open_level_paths: BTreeSet<(String, String)>,
    names: BTreeSet<String>,
}

impl OwnedImageSet {
    /// The image at `path`; an empty path names none.
    pub fn with_path(mut self, path: &str) -> Self {
        let key = image_path_key(path);
        if !key.is_empty() {
            self.paths.insert(key);
        }
        self
    }

    /// Every image `<directory>\<any one directory>\<rest>`; an empty directory or rest names
    /// none.
    pub fn with_open_level_path(mut self, directory: &str, rest: &str) -> Self {
        let directory = image_path_key(directory);
        let rest = image_path_key(rest);
        if !directory.is_empty() && !rest.is_empty() {
            self.open_level_paths.insert((directory, rest));
        }
        self
    }

    /// Every image whose executable name is `name`, wherever it lies; an empty name names none.
    pub fn with_name(mut self, name: &str) -> Self {
        if !name.is_empty() {
            self.names.insert(name.to_ascii_lowercase());
        }
        self
    }

    /// Whether the set names no image.
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && self.open_level_paths.is_empty() && self.names.is_empty()
    }

    /// Whether a process whose executable name is `executable_name` runs an image of the set.
    /// `image_path` reads the process's full image path; it is called only when the name alone
    /// does not decide (the name is that of an image the set names by path), and a path it cannot
    /// read (`None`) owns nothing.
    pub fn owns(&self, executable_name: &str, image_path: impl FnOnce() -> Option<String>) -> bool {
        let name = executable_name.to_ascii_lowercase();
        if self.names.contains(&name) {
            return true;
        }
        let named_by_path = self
            .paths
            .iter()
            .chain(self.open_level_paths.iter().map(|(_, rest)| rest))
            .any(|path| last_path_component(path) == name);
        named_by_path && image_path().is_some_and(|path| self.owns_path(&path))
    }

    fn owns_path(&self, path: &str) -> bool {
        let key = image_path_key(path);
        self.paths.contains(&key)
            || self.open_level_paths.iter().any(|(directory, rest)| {
                key.strip_prefix(directory.as_str())
                    .and_then(|below| below.strip_prefix('\\'))
                    .and_then(|below| below.split_once('\\'))
                    .is_some_and(|(level, tail)| !level.is_empty() && tail == rest)
            })
    }
}

/// A path as [`OwnedImageSet`] compares it: `/` read as `\`, a leading `\\?\` (`\\?\UNC\` as
/// `\\`) and trailing separators left out, ASCII lowercase.
fn image_path_key(path: &str) -> String {
    let unified = path.replace('/', "\\");
    let plain = if let Some(share) = unified.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else if let Some(local) = unified.strip_prefix(r"\\?\") {
        local.to_owned()
    } else {
        unified
    };
    plain.trim_end_matches('\\').to_ascii_lowercase()
}

fn last_path_component(key: &str) -> &str {
    key.rsplit('\\').next().unwrap_or(key)
}

/// #503 NOISE-A: where the host puts the [`OwnedImageSet`] once its provider is installed and the
/// process sampler reads it at each sample. Its clones share one set, which only a whole
/// replacement changes; nothing of it is persisted.
#[derive(Debug, Clone, Default)]
pub struct OwnedImages(Arc<Mutex<OwnedImageSet>>);

impl OwnedImages {
    /// Replaces the set every clone reads.
    pub fn replace(&self, images: OwnedImageSet) {
        // A set is only ever replaced whole, so a lock a panic poisoned still holds a whole set.
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = images;
    }

    /// The set as the host last put it; empty before it put one.
    pub fn current(&self) -> OwnedImageSet {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

pub trait HostSampler: Send {
    fn sample_capacity(&mut self, targets: &[CapacityTarget]) -> Vec<CapacitySample> {
        sample_capacity(targets)
    }

    fn sample(
        &mut self,
        observed_at_unix_ms: u64,
        owned_processes: &BTreeMap<u32, String>,
        top_process_count: usize,
        thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, Code>;
}

/// Workflow #385 P-m (PERF §3.4, `performance.pressure.gpu_aggregate`): how the utilisations of
/// the GPU's engines make one value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GpuAggregate {
    /// The engines of each engine type summed, then the busiest type, as the task manager shows
    /// it.
    #[default]
    MaxEngineType,
    /// Every engine summed (the measurement before P-m).
    Sum,
}

/// Workflow #385 P-m (PERF §3.4): one GPU utilisation, in basis points (at most 10 000), from
/// the per-engine percentages of the `GPU Engine` counter, named by their counter instance
/// (`…_engtype_<type>`); `None` without any engine. An instance whose name has no engine type
/// counts as a type of its own kind.
pub fn gpu_utilization_basis_points(
    engines: &[(String, f64)],
    aggregate: GpuAggregate,
) -> Option<u16> {
    if engines.is_empty() {
        return None;
    }
    let percent = match aggregate {
        GpuAggregate::Sum => engines.iter().map(|(_, value)| value.max(0.0)).sum::<f64>(),
        GpuAggregate::MaxEngineType => {
            let mut by_type = BTreeMap::<&str, f64>::new();
            for (instance, value) in engines {
                let engine_type = instance
                    .rsplit_once("engtype_")
                    .map_or("", |(_, engine_type)| engine_type);
                *by_type.entry(engine_type).or_insert(0.0) += value.max(0.0);
            }
            by_type.into_values().fold(0.0, f64::max)
        }
    };
    Some(percent.clamp(0.0, 100.0).mul_add(100.0, 0.0).round() as u16)
}

// Workflow #385 P-m: test row Tm-6.
#[cfg(test)]
mod gate_385_pm;

/// The operating system's sampler; #503 NOISE-A: it reads `owned_images` at each sample.
#[cfg(windows)]
pub fn system_sampler(
    gpu: GpuAggregate,
    owned_images: OwnedImages,
) -> Result<Box<dyn HostSampler>, Code> {
    windows::WindowsHostSampler::new(gpu, owned_images)
        .map(|sampler| Box::new(sampler) as Box<dyn HostSampler>)
}

#[cfg(not(windows))]
pub fn system_sampler(
    _gpu: GpuAggregate,
    _owned_images: OwnedImages,
) -> Result<Box<dyn HostSampler>, Code> {
    Err(HostMetricsCode::PerformanceSamplerUnsupported.code())
}
