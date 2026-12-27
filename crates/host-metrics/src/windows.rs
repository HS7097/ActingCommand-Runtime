// SPDX-License-Identifier: AGPL-3.0-only

//! Windows implementation of the host-counter boundary.

use crate::{
    ConnectivityReason, ForegroundSample, GpuAggregate, HostMetric, HostMetricsCode, HostSample,
    HostSampler, NetworkConnectivity, OwnedImageSet, OwnedImages, ProcessLoadThresholds,
    ProcessMetricCoverage, ProcessOwnership, ProcessSample, gpu_utilization_basis_points,
};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Code;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_MORE_DATA,
    ERROR_NO_MORE_FILES, FILETIME, GetLastError, HANDLE, INVALID_HANDLE_VALUE, NO_ERROR, RECT,
    STILL_ACTIVE, WIN32_ERROR,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::Networking::WinSock as winsock;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE,
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::SystemInformation::{
    COMPUTER_NAME_FORMAT, ComputerNameDnsFullyQualified, ComputerNameDnsHostname,
    GetComputerNameExW, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, GetProcessInformation, GetProcessIoCounters,
    GetProcessTimes, GetSystemTimes, IO_COUNTERS, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_PROTECTION_LEVEL_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    PROTECTION_LEVEL_ANTIMALWARE_LIGHT, PROTECTION_LEVEL_AUTHENTICODE,
    PROTECTION_LEVEL_CODEGEN_LIGHT, PROTECTION_LEVEL_LSA_LIGHT, PROTECTION_LEVEL_PPL_APP,
    PROTECTION_LEVEL_WINDOWS, PROTECTION_LEVEL_WINDOWS_LIGHT, PROTECTION_LEVEL_WINTCB,
    PROTECTION_LEVEL_WINTCB_LIGHT, ProcessProtectionLevelInfo, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
};

const CPU_COUNTER: &str = r"\Processor(*)\% Processor Time";
const DISK_QUEUE_COUNTER: &str = r"\PhysicalDisk(_Total)\Current Disk Queue Length";
const DISK_LATENCY_COUNTER: &str = r"\PhysicalDisk(_Total)\Avg. Disk sec/Transfer";
const GPU_COUNTER: &str = r"\GPU Engine(*)\Utilization Percentage";
/// Mirrors `MAX_PROCESS_NAME_BYTES` of `PerformanceProcessSummary::validate` in
/// `crates/actingcommand-contract/src/performance.rs`.
const MAX_PROCESS_NAME_BYTES: usize = 260;
/// #503 NOISE-A: mirrors `MAX_PROCESS_SUMMARIES` of `crates/actingcommand-contract/src/performance.rs`,
/// the most owned processes a sample lists.
const MAX_OWNED_PROCESSES: usize = 32;

#[cfg(test)]
mod gate_503_noise_a;

#[derive(Clone, Copy)]
struct SystemTimes {
    idle: u64,
    kernel: u64,
    user: u64,
}

#[derive(Clone, Copy)]
struct ProcessCounters {
    cpu_100ns: u64,
    io_bytes: u64,
}

struct ProcessRecord {
    sample: ProcessSample,
    counters: ProcessCounters,
}

struct ProcessScan {
    records: Vec<ProcessRecord>,
    enumerated_processes: usize,
    audited_protected_processes: usize,
    unconfirmed_access_denied_processes: usize,
    inaccessible_processes: usize,
}

enum ProcessRecordOutcome {
    Skipped,
    Sampled(ProcessRecord),
    AuditedProtected,
    UnconfirmedAccessDenied,
    Inaccessible,
}

trait ProcessEnumerator {
    fn current(&self) -> &PROCESSENTRY32W;
    fn advance(&mut self) -> Result<bool, Code>;
}

struct ToolhelpProcessEnumerator {
    snapshot: OwnedHandle,
    entry: PROCESSENTRY32W,
}

impl ToolhelpProcessEnumerator {
    fn open() -> Result<Self, Code> {
        // SAFETY: Toolhelp owns a stable snapshot; PROCESSENTRY32W has the required size.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return Err(HostMetricsCode::PerformanceProcessSnapshotFailed.code());
            }
            let snapshot = OwnedHandle(snapshot);
            let mut entry: PROCESSENTRY32W = zeroed();
            entry.dwSize = u32::try_from(size_of::<PROCESSENTRY32W>())
                .map_err(|_| HostMetricsCode::PerformanceProcessStructureInvalid.code())?;
            if Process32FirstW(snapshot.0, &mut entry) == 0 {
                return Err(HostMetricsCode::PerformanceProcessEnumerationFailed.code());
            }
            Ok(Self { snapshot, entry })
        }
    }
}

impl ProcessEnumerator for ToolhelpProcessEnumerator {
    fn current(&self) -> &PROCESSENTRY32W {
        &self.entry
    }

    fn advance(&mut self) -> Result<bool, Code> {
        // SAFETY: the snapshot and entry remain valid for this enumerator's lifetime.
        if unsafe { Process32NextW(self.snapshot.0, &mut self.entry) } != 0 {
            return Ok(true);
        }
        // GetLastError must be read immediately after Process32NextW reports failure.
        if unsafe { GetLastError() } == ERROR_NO_MORE_FILES {
            Ok(false)
        } else {
            Err(HostMetricsCode::PerformanceProcessEnumerationFailed.code())
        }
    }
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the wrapper is created only for non-null handles returned by Win32 APIs.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct PdhQuery {
    handle: usize,
    cpu: Option<usize>,
    disk_queue: Option<usize>,
    disk_latency: Option<usize>,
    gpu: Option<usize>,
}

impl PdhQuery {
    fn open() -> Result<Self, Code> {
        let mut query: PDH_HQUERY = null_mut();
        // SAFETY: PDH initializes the out handle; the null data source requests live counters.
        if unsafe { PdhOpenQueryW(null(), 0, &mut query) } != 0 || query.is_null() {
            return Err(HostMetricsCode::PerformancePdhOpenFailed.code());
        }
        let mut result = Self {
            handle: query as usize,
            cpu: None,
            disk_queue: None,
            disk_latency: None,
            gpu: None,
        };
        result.cpu = result.add_counter(CPU_COUNTER);
        result.disk_queue = result.add_counter(DISK_QUEUE_COUNTER);
        result.disk_latency = result.add_counter(DISK_LATENCY_COUNTER);
        result.gpu = result.add_counter(GPU_COUNTER);
        // The first collection seeds rate counters; individual unavailable counters remain explicit.
        if unsafe { PdhCollectQueryData(result.query()) } != 0 {
            return Err(HostMetricsCode::PerformancePdhSeedFailed.code());
        }
        Ok(result)
    }

    fn query(&self) -> PDH_HQUERY {
        self.handle as *mut c_void
    }

    fn add_counter(&self, path: &str) -> Option<usize> {
        let path = wide(path);
        let mut counter: PDH_HCOUNTER = null_mut();
        // SAFETY: the path is NUL-terminated and both handles remain valid for this query lifetime.
        let status = unsafe { PdhAddEnglishCounterW(self.query(), path.as_ptr(), 0, &mut counter) };
        (status == 0 && !counter.is_null()).then_some(counter as usize)
    }

    fn collect(&self) -> bool {
        // SAFETY: query is owned by this sampler and not used concurrently.
        unsafe { PdhCollectQueryData(self.query()) == 0 }
    }
}

impl Drop for PdhQuery {
    fn drop(&mut self) {
        // SAFETY: the query handle is owned exactly once by this value.
        unsafe {
            PdhCloseQuery(self.query());
        }
    }
}

pub(crate) struct WindowsHostSampler {
    previous_system: SystemTimes,
    previous_processes: BTreeMap<u32, ProcessCounters>,
    previous_observed_at_unix_ms: Option<u64>,
    pdh: PdhQuery,
    /// Workflow #385 P-m: how the GPU's engines make one utilisation.
    gpu: GpuAggregate,
    /// #503 NOISE-A: the images the host hands over, read at each sample.
    owned_images: OwnedImages,
}

impl WindowsHostSampler {
    pub(crate) fn new(gpu: GpuAggregate, owned_images: OwnedImages) -> Result<Self, Code> {
        Ok(Self {
            previous_system: system_times()?,
            previous_processes: BTreeMap::new(),
            previous_observed_at_unix_ms: None,
            pdh: PdhQuery::open()?,
            gpu,
            owned_images,
        })
    }
}

impl HostSampler for WindowsHostSampler {
    fn sample(
        &mut self,
        observed_at_unix_ms: u64,
        owned_processes: &BTreeMap<u32, String>,
        top_process_count: usize,
        thresholds: ProcessLoadThresholds,
    ) -> Result<HostSample, Code> {
        if self
            .previous_observed_at_unix_ms
            .is_some_and(|previous| previous >= observed_at_unix_ms)
        {
            return Err(SharedCode::PerformanceSampleTimeInvalid.code());
        }
        let current_system = system_times()?;
        let total_delta = current_system
            .kernel
            .saturating_add(current_system.user)
            .saturating_sub(
                self.previous_system
                    .kernel
                    .saturating_add(self.previous_system.user),
            );
        let idle_delta = current_system
            .idle
            .saturating_sub(self.previous_system.idle);
        if total_delta == 0 || idle_delta > total_delta {
            return Err(HostMetricsCode::PerformanceSystemCounterInvalid.code());
        }
        let cpu_total_basis_points = ratio_basis_points(total_delta - idle_delta, total_delta);
        let process_rates_available = self.previous_observed_at_unix_ms.is_some();
        let elapsed_ms = match self.previous_observed_at_unix_ms {
            Some(previous) => observed_at_unix_ms - previous,
            None => 0,
        };
        let owned_images = self.owned_images.current();
        let (process_scan, parents) = process_samples(
            total_delta,
            elapsed_ms,
            &self.previous_processes,
            owned_processes,
            &owned_images,
        )?;
        let process_coverage = process_coverage(&process_scan)?;
        let mut next_processes = BTreeMap::new();
        let mut all_processes = BTreeMap::new();
        for record in process_scan.records {
            next_processes.insert(record.sample.pid, record.counters);
            all_processes.insert(record.sample.pid, record.sample);
        }
        own_runtime_children(std::process::id(), &mut all_processes, &parents);
        let ProcessSplit {
            owned,
            third_party_high_load,
        } = split_processes(&all_processes, thresholds, top_process_count);

        let pdh_collected = self.pdh.collect();
        let mut unavailable = BTreeSet::new();
        let cpu_per_core_basis_points = if pdh_collected {
            self.pdh
                .cpu
                .and_then(formatted_array)
                .map(|mut values| {
                    values.retain(|(name, _)| name != "_Total");
                    values.sort_by(|left, right| left.0.cmp(&right.0));
                    values
                        .into_iter()
                        .map(|(_, value)| percent_to_basis_points(value))
                        .collect::<Vec<_>>()
                })
                .filter(|values| !values.is_empty())
                .unwrap_or_else(|| {
                    unavailable.insert(HostMetric::CpuPerCore);
                    Vec::new()
                })
        } else {
            unavailable.insert(HostMetric::CpuPerCore);
            Vec::new()
        };
        let disk_queue_depth_milli = if pdh_collected {
            self.pdh
                .disk_queue
                .and_then(formatted_value)
                .map(nonnegative_to_u32_milli)
        } else {
            None
        };
        if disk_queue_depth_milli.is_none() {
            unavailable.insert(HostMetric::DiskQueueDepth);
        }
        let disk_latency_micros = if pdh_collected {
            self.pdh
                .disk_latency
                .and_then(formatted_value)
                .map(seconds_to_micros)
        } else {
            None
        };
        if disk_latency_micros.is_none() {
            unavailable.insert(HostMetric::DiskLatency);
        }
        // Workflow #385 P-m (PERF §3.4): by engine type, the busiest type (the default), or
        // every engine summed.
        let gpu_basis_points = if pdh_collected {
            self.pdh
                .gpu
                .and_then(formatted_array)
                .and_then(|values| gpu_utilization_basis_points(&values, self.gpu))
        } else {
            None
        };
        if gpu_basis_points.is_none() {
            unavailable.insert(HostMetric::Gpu);
        }
        let foreground = foreground_summary(&all_processes);
        if foreground.is_none() {
            unavailable.insert(HostMetric::ForegroundProcess);
        }
        if !process_rates_available {
            unavailable.extend([HostMetric::ProcessCpu, HostMetric::ProcessIo]);
        }
        mark_partial_process_metrics(
            &mut unavailable,
            process_coverage,
            thresholds.min_coverage_basis_points,
        );
        if owned_processes
            .keys()
            .any(|pid| !all_processes.contains_key(pid))
        {
            unavailable.extend([
                HostMetric::ProcessCpu,
                HostMetric::ProcessRam,
                HostMetric::ProcessIo,
            ]);
        }
        if owned.is_empty() {
            unavailable.insert(HostMetric::ProcessRam);
            unavailable.extend([HostMetric::ProcessCpu, HostMetric::ProcessIo]);
        }
        let ram_used_basis_points = memory_used_basis_points()?;
        self.previous_system = current_system;
        self.previous_processes = next_processes;
        self.previous_observed_at_unix_ms = Some(observed_at_unix_ms);
        Ok(HostSample {
            observed_at_unix_ms,
            cpu_total_basis_points,
            cpu_per_core_basis_points,
            ram_used_basis_points,
            disk_queue_depth_milli,
            disk_latency_micros,
            gpu_basis_points,
            foreground,
            owned_processes: owned,
            third_party_high_load,
            process_coverage,
            unavailable_metrics: unavailable.into_iter().collect(),
        })
    }
}

fn system_times() -> Result<SystemTimes, Code> {
    // SAFETY: all FILETIME out pointers are valid for the duration of the call.
    unsafe {
        let mut idle = zeroed();
        let mut kernel = zeroed();
        let mut user = zeroed();
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0 {
            return Err(HostMetricsCode::PerformanceSystemTimesFailed.code());
        }
        Ok(SystemTimes {
            idle: filetime(idle),
            kernel: filetime(kernel),
            user: filetime(user),
        })
    }
}

fn memory_used_basis_points() -> Result<u16, Code> {
    let memory = sample_physical_memory()?;
    Ok(ratio_basis_points(
        memory.total_bytes.saturating_sub(memory.available_bytes),
        memory.total_bytes,
    ))
}

pub(super) fn sample_physical_memory() -> Result<super::PhysicalMemorySample, Code> {
    // SAFETY: MEMORYSTATUSEX is initialized with its documented byte size.
    unsafe {
        let mut status: MEMORYSTATUSEX = zeroed();
        status.dwLength = u32::try_from(size_of::<MEMORYSTATUSEX>())
            .map_err(|_| HostMetricsCode::PerformanceMemoryStructureInvalid.code())?;
        if GlobalMemoryStatusEx(&mut status) == 0 || status.ullTotalPhys == 0 {
            return Err(HostMetricsCode::PerformanceMemoryStatusFailed.code());
        }
        Ok(super::PhysicalMemorySample {
            total_bytes: status.ullTotalPhys,
            available_bytes: status.ullAvailPhys,
        })
    }
}

/// #503 MEM: `GlobalMemoryStatusEx`'s `ullTotalPageFile` (the commit limit) and `ullAvailPageFile`
/// (the commit this process may still take); the physical members are [`sample_physical_memory`]'s.
pub(super) fn sample_commit() -> Result<super::CommitSample, Code> {
    // SAFETY: MEMORYSTATUSEX is initialized with its documented byte size.
    unsafe {
        let mut status: MEMORYSTATUSEX = zeroed();
        status.dwLength = u32::try_from(size_of::<MEMORYSTATUSEX>())
            .map_err(|_| HostMetricsCode::PerformanceMemoryStructureInvalid.code())?;
        if GlobalMemoryStatusEx(&mut status) == 0 || status.ullTotalPageFile == 0 {
            return Err(HostMetricsCode::PerformanceMemoryStatusFailed.code());
        }
        Ok(super::CommitSample {
            limit_bytes: status.ullTotalPageFile,
            available_bytes: status.ullAvailPageFile,
        })
    }
}

/// #407 PERF-READ: `GetProcessMemoryInfo` on this process with the extended counters, whose
/// `PrivateUsage` is the process's private bytes.
pub(super) fn sample_own_process_memory() -> Result<super::OwnProcessMemory, Code> {
    let size = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS_EX>())
        .map_err(|_| HostMetricsCode::PerformanceMemoryStructureInvalid.code())?;
    // SAFETY: PROCESS_MEMORY_COUNTERS_EX is initialized with its documented byte size, which
    // `cb` passes, so the API fills the extended counters; the current process's pseudo handle
    // needs no closing.
    unsafe {
        let mut memory: PROCESS_MEMORY_COUNTERS_EX = zeroed();
        memory.cb = size;
        if K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        ) == 0
        {
            return Err(HostMetricsCode::PerformanceMemoryStatusFailed.code());
        }
        Ok(super::OwnProcessMemory {
            private_bytes: memory.PrivateUsage as u64,
            working_set_bytes: memory.WorkingSetSize as u64,
            peak_working_set_bytes: memory.PeakWorkingSetSize as u64,
        })
    }
}

/// `GetNetworkConnectivityHint` (iphlpapi, Windows 10 2004 and later).
type ConnectivityHintQuery =
    unsafe extern "system" fn(*mut winsock::NL_NETWORK_CONNECTIVITY_HINT) -> WIN32_ERROR;
type ConnectivityHintResolution = Result<ConnectivityHintQuery, (ConnectivityReason, Option<u32>)>;

/// Resolves `GetNetworkConnectivityHint` once per process (Workflow #369 S6a, from #361 P3). It
/// is looked up at run time and not imported: an import would keep the whole process from loading
/// on a Windows without it, where the status is reported unknown instead.
fn connectivity_hint_query() -> ConnectivityHintResolution {
    static QUERY: std::sync::OnceLock<ConnectivityHintResolution> = std::sync::OnceLock::new();
    *QUERY.get_or_init(|| {
        let library = wide("iphlpapi.dll");
        // SAFETY: a null-terminated wide name, no file handle and the system directory only;
        // the module stays loaded for the life of the process.
        let module =
            unsafe { LoadLibraryExW(library.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            // SAFETY: reads the calling thread's last error code.
            let os_error = unsafe { GetLastError() };
            return Err((ConnectivityReason::LibraryUnavailable, Some(os_error)));
        }
        // SAFETY: a live module handle and a null-terminated ANSI name.
        let address =
            unsafe { GetProcAddress(module, c"GetNetworkConnectivityHint".as_ptr().cast()) };
        let Some(address) = address else {
            return Err((ConnectivityReason::QueryUnsupported, None));
        };
        // SAFETY: the export's documented signature is
        // `NETIOAPI_API GetNetworkConnectivityHint(NL_NETWORK_CONNECTIVITY_HINT *)`, a
        // WIN32_ERROR-returning system-ABI function taking one out pointer.
        Ok(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, ConnectivityHintQuery>(
                address,
            )
        })
    })
}

/// Reads the operating system's connectivity hint once; a library or query that is not there,
/// or a query that fails, leaves the status unknown with its reason.
pub(super) fn network_connectivity() -> NetworkConnectivity {
    let query = match connectivity_hint_query() {
        Ok(query) => query,
        Err((reason, os_error)) => return NetworkConnectivity::Unknown { reason, os_error },
    };
    let mut hint = winsock::NL_NETWORK_CONNECTIVITY_HINT::default();
    // SAFETY: the out pointer is valid and writable for the call.
    let status = unsafe { query(&mut hint) };
    if status != NO_ERROR {
        return NetworkConnectivity::Unknown {
            reason: ConnectivityReason::QueryFailed,
            os_error: Some(status),
        };
    }
    connectivity_from_level(hint.ConnectivityLevel)
}

/// Internet and constrained internet access count as connected; no network, local access only
/// and a hidden network as not connected; anything else is unknown.
fn connectivity_from_level(
    level: winsock::NL_NETWORK_CONNECTIVITY_LEVEL_HINT,
) -> NetworkConnectivity {
    match level {
        winsock::NetworkConnectivityLevelHintInternetAccess
        | winsock::NetworkConnectivityLevelHintConstrainedInternetAccess => {
            NetworkConnectivity::Internet
        }
        winsock::NetworkConnectivityLevelHintNone
        | winsock::NetworkConnectivityLevelHintLocalAccess
        | winsock::NetworkConnectivityLevelHintHidden => NetworkConnectivity::NoInternet,
        _ => NetworkConnectivity::Unknown {
            reason: ConnectivityReason::LevelUnknown,
            os_error: None,
        },
    }
}

/// FILETIME of 1970-01-01T00:00:00Z in 100 ns intervals since 1601-01-01.
const UNIX_EPOCH_WINDOWS_100NS: u64 = 116_444_736_000_000_000;

/// Only `ERROR_INVALID_PARAMETER` from the limited open means no process has the id; any
/// other refusal, protected processes included, leaves the answer unknown.
pub(super) fn probe_process(pid: u32) -> super::ProcessProbe {
    use super::{ProcessCreationProbe, ProcessProbe};
    match probe_process_creation(pid) {
        // `Running` holds a creation time after the Unix epoch only.
        ProcessCreationProbe::Running {
            created_at_windows_100ns,
        } => ProcessProbe::Running {
            created_at_unix_ms: created_at_windows_100ns.saturating_sub(UNIX_EPOCH_WINDOWS_100NS)
                / 10_000,
        },
        ProcessCreationProbe::NotRunning => ProcessProbe::NotRunning,
        ProcessCreationProbe::Unknown(code) => ProcessProbe::Unknown(code),
    }
}

/// Workflow #71 FLK-10: [`probe_process`]'s query, which answers the creation time as the
/// `FILETIME` the operating system keeps. Only `ERROR_INVALID_PARAMETER` from the limited open
/// means no process has the id; any other refusal, protected processes included, leaves the
/// answer unknown.
pub(super) fn probe_process_creation(pid: u32) -> super::ProcessCreationProbe {
    use super::ProcessCreationProbe;
    if pid == 0 {
        return ProcessCreationProbe::Unknown(HostMetricsCode::ProcessIdReserved.code());
    }
    // SAFETY: OpenProcess takes no pointers; a non-null handle is closed by OwnedHandle.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return match unsafe { GetLastError() } {
            ERROR_INVALID_PARAMETER => ProcessCreationProbe::NotRunning,
            ERROR_ACCESS_DENIED => {
                ProcessCreationProbe::Unknown(HostMetricsCode::ProcessQueryRefused.code())
            }
            _ => ProcessCreationProbe::Unknown(HostMetricsCode::ProcessOpenFailed.code()),
        };
    }
    let handle = OwnedHandle(handle);
    // SAFETY: the handle is live for the call and was opened for a limited query.
    unsafe { creation_of(handle.0) }
}

/// The creation time of the process `handle` stands for, while it runs.
///
/// # Safety
///
/// `handle` is a live process handle opened with at least `PROCESS_QUERY_LIMITED_INFORMATION`.
unsafe fn creation_of(handle: HANDLE) -> super::ProcessCreationProbe {
    use super::ProcessCreationProbe;
    let mut exit_code = 0u32;
    // SAFETY: the caller keeps the handle live and the out pointer is valid for the call.
    if unsafe { GetExitCodeProcess(handle, &mut exit_code) } == 0 {
        return ProcessCreationProbe::Unknown(HostMetricsCode::ProcessExitCodeUnavailable.code());
    }
    // An exited process whose object another handle still holds is not running.
    if exit_code != STILL_ACTIVE as u32 {
        return ProcessCreationProbe::NotRunning;
    }
    let mut creation: FILETIME = unsafe { zeroed() };
    let mut exit: FILETIME = unsafe { zeroed() };
    let mut kernel: FILETIME = unsafe { zeroed() };
    let mut user: FILETIME = unsafe { zeroed() };
    // SAFETY: the caller keeps the handle live and all FILETIME out pointers are valid for the
    // call.
    if unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
        return ProcessCreationProbe::Unknown(HostMetricsCode::ProcessTimesUnavailable.code());
    }
    match filetime(creation) {
        created if created > UNIX_EPOCH_WINDOWS_100NS => ProcessCreationProbe::Running {
            created_at_windows_100ns: created,
        },
        _ => ProcessCreationProbe::Unknown(HostMetricsCode::ProcessCreationTimeInvalid.code()),
    }
}

/// The longest image path `QueryFullProcessImageNameW` is asked for, in UTF-16 units (the
/// extended path limit).
const MAX_IMAGE_PATH_UNITS: usize = 32_768;

/// #503 HALT-1: [`super::processes_named`] on the Toolhelp snapshot the process sampler takes,
/// each match's image path read with a limited query (`process_image_path`).
pub(super) fn processes_named(image_name: &str) -> Result<Vec<super::NamedProcess>, Code> {
    let mut enumerator = ToolhelpProcessEnumerator::open()?;
    let mut found = Vec::new();
    loop {
        let entry = enumerator.current();
        if process_name(&entry.szExeFile).eq_ignore_ascii_case(image_name) {
            found.push(super::NamedProcess {
                pid: entry.th32ProcessID,
                image_path: process_image_path(entry.th32ProcessID),
            });
        }
        if !enumerator.advance()? {
            return Ok(found);
        }
    }
}

/// The full Win32 image path of the process `pid`, when it can be opened for a limited query and
/// its path read; `None` otherwise (an exited, protected or refused process).
fn process_image_path(pid: u32) -> Option<String> {
    // SAFETY: OpenProcess takes no pointers; a non-null handle is closed by OwnedHandle.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let handle = OwnedHandle(handle);
    // SAFETY: the handle is live for the call and was opened for a limited query.
    unsafe { image_path_of(handle.0) }
}

/// Since 0.12.195: [`super::process_image`]: one open for both reads, which keeps the id the same
/// process's meanwhile.
pub(super) fn process_image(pid: u32) -> Option<super::ProcessImage> {
    // SAFETY: OpenProcess takes no pointers; a non-null handle is closed by OwnedHandle.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let handle = OwnedHandle(handle);
    // SAFETY: the handle is live for the call and was opened for a limited query.
    let created = unsafe { creation_of(handle.0) };
    let super::ProcessCreationProbe::Running {
        created_at_windows_100ns,
    } = created
    else {
        return None;
    };
    Some(super::ProcessImage {
        // SAFETY: as above.
        path: unsafe { image_path_of(handle.0) }?,
        created_at_windows_100ns,
    })
}

/// `PROCESSINFOCLASS::ProcessCommandLineInformation` (Windows 8.1 and later).
const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
/// The block a command line is read into, in 8-byte words: the longest command line Windows allows
/// (32,767 UTF-16 units and its NUL) and the `UNICODE_STRING` before it.
const COMMAND_LINE_WORDS: usize = (32_768 * 2 + 16) / 8;

/// `NtQueryInformationProcess(ProcessHandle, ProcessInformationClass, ProcessInformation,
/// ProcessInformationLength, ReturnLength)`, which answers an NTSTATUS.
type NtQueryInformationProcess =
    unsafe extern "system" fn(HANDLE, u32, *mut c_void, u32, *mut u32) -> i32;

/// `UNICODE_STRING`: the header `ProcessCommandLineInformation` writes before its text.
#[repr(C)]
struct UnicodeString {
    length: u16,
    _maximum_length: u16,
    buffer: *const u16,
}

/// ntdll's `NtQueryInformationProcess`, found at run time; `None` where it is not there.
fn nt_query_information_process() -> Option<NtQueryInformationProcess> {
    let library = wide("ntdll.dll");
    // SAFETY: a NUL-terminated wide name; ntdll is loaded in every process and stays loaded.
    let module = unsafe { GetModuleHandleW(library.as_ptr()) };
    if module.is_null() {
        return None;
    }
    // SAFETY: a live module handle and a NUL-terminated ANSI name.
    let address = unsafe { GetProcAddress(module, c"NtQueryInformationProcess".as_ptr().cast()) }?;
    // SAFETY: ntdll's `NtQueryInformationProcess` has this system-ABI signature.
    Some(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, NtQueryInformationProcess>(
            address,
        )
    })
}

/// Since 0.12.198: [`super::process_command_line`], asked of the system and not read out of the
/// process's memory, so the limited query of [`process_image`] is enough for it too.
pub(super) fn process_command_line(pid: u32) -> Option<String> {
    let query = nt_query_information_process()?;
    // SAFETY: OpenProcess takes no pointers; a non-null handle is closed by OwnedHandle.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let handle = OwnedHandle(handle);
    let mut block = vec![0u64; COMMAND_LINE_WORDS];
    let bytes = block.len() * size_of::<u64>();
    let mut written = 0u32;
    // SAFETY: a live handle opened for a limited query, a writable block of `bytes` bytes and a
    // writable length.
    let status = unsafe {
        query(
            handle.0,
            PROCESS_COMMAND_LINE_INFORMATION,
            block.as_mut_ptr().cast::<c_void>(),
            u32::try_from(bytes).ok()?,
            &mut written,
        )
    };
    if status < 0 {
        return None;
    }
    // SAFETY: the call wrote a UNICODE_STRING at the start of the block, whose 8-byte words are
    // aligned for it.
    let header = unsafe { block.as_ptr().cast::<UnicodeString>().read() };
    let units = usize::from(header.length) / size_of::<u16>();
    if units == 0 {
        return Some(String::new());
    }
    let start = block.as_ptr() as usize;
    let text = header.buffer as usize;
    if text < start || text.saturating_add(units * size_of::<u16>()) > start + bytes {
        return None;
    }
    // SAFETY: the text lies inside the block, as just checked, and the block is alive.
    let text = unsafe { std::slice::from_raw_parts(header.buffer, units) };
    Some(String::from_utf16_lossy(text))
}

/// #503 NOISE-A: the full Win32 image path of the process `handle` stands for; `None` when it
/// cannot be read.
///
/// # Safety
///
/// `handle` is a live process handle opened with at least `PROCESS_QUERY_LIMITED_INFORMATION`.
unsafe fn image_path_of(handle: HANDLE) -> Option<String> {
    let mut buffer = vec![0u16; MAX_IMAGE_PATH_UNITS];
    let mut length = u32::try_from(buffer.len()).ok()?;
    // SAFETY: the caller keeps the handle live, the buffer holds `length` units and both out
    // pointers are valid for the call.
    let read = unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut length)
    };
    if read == 0 {
        return None;
    }
    let length = usize::try_from(length).ok()?;
    buffer.get(..length).map(String::from_utf16_lossy)
}

/// Workflow #71 FLK-10: `GetComputerNameExW` with `ComputerNameDnsHostname`, asked once for the
/// length the name needs and once for the name.
pub(super) fn dns_host_name() -> std::io::Result<String> {
    computer_name(ComputerNameDnsHostname)
}

/// Workflow #467 RPT-1 fix round 1: `GetComputerNameExW` with `ComputerNameDnsFullyQualified`,
/// asked as [`dns_host_name`] asks.
pub(super) fn dns_full_name() -> std::io::Result<String> {
    computer_name(ComputerNameDnsFullyQualified)
}

/// `GetComputerNameExW` with `format`, asked once for the length the name needs and once for the
/// name.
fn computer_name(format: COMPUTER_NAME_FORMAT) -> std::io::Result<String> {
    let mut length = 0u32;
    // SAFETY: a null buffer of length zero only asks for the length the name needs, its
    // terminating NUL included.
    if unsafe { GetComputerNameExW(format, null_mut(), &mut length) } != 0 {
        // Nothing was too long for no buffer: the name is empty.
        return Ok(String::new());
    }
    // The thread's last error must be read immediately after the call reports failure.
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() != Some(ERROR_MORE_DATA as i32) {
        return Err(error);
    }
    let mut buffer = vec![0u16; length as usize];
    let mut written = length;
    // SAFETY: the buffer is writable for `written` UTF-16 units, the length the first call
    // asked for.
    if unsafe { GetComputerNameExW(format, buffer.as_mut_ptr(), &mut written) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // On success `written` is the name's length without its terminating NUL.
    buffer.truncate(written as usize);
    String::from_utf16(&buffer)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
}

/// Workflow #71 FLK-10: `BCryptGenRandom` with no algorithm handle and the system-preferred
/// random number generator.
pub(super) fn fill_system_random(buffer: &mut [u8]) -> std::io::Result<()> {
    let length = u32::try_from(buffer.len()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "a random buffer is at most u32::MAX bytes",
        )
    })?;
    // SAFETY: the buffer is writable for `length` bytes; a null algorithm handle is what
    // BCRYPT_USE_SYSTEM_PREFERRED_RNG requires.
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            buffer.as_mut_ptr(),
            length,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    // A negative NTSTATUS is a failure.
    if status < 0 {
        return Err(std::io::Error::other(format!(
            "BCryptGenRandom failed with NTSTATUS 0x{:08x}",
            status as u32
        )));
    }
    Ok(())
}

/// #503 NOISE-A: each enumerated process's Toolhelp parent process id, by its own id.
type ProcessParents = BTreeMap<u32, u32>;

/// One scan of the process list, with each enumerated process's parent (#503 NOISE-A).
fn process_samples(
    total_system_delta: u64,
    elapsed_ms: u64,
    previous: &BTreeMap<u32, ProcessCounters>,
    owned: &BTreeMap<u32, String>,
    owned_images: &OwnedImageSet,
) -> Result<(ProcessScan, ProcessParents), Code> {
    let mut enumerator = ToolhelpProcessEnumerator::open()?;
    let mut parents = ProcessParents::new();
    let scan = scan_processes(&mut enumerator, |entry| {
        parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
        // SAFETY: the entry comes from the live Toolhelp snapshot and is read only here.
        unsafe {
            process_record(
                entry,
                total_system_delta,
                elapsed_ms,
                previous,
                owned,
                owned_images,
            )
        }
    })?;
    Ok((scan, parents))
}

/// The ownership a process's own record gives: the Runtime's process; owned when the pid registry
/// names it or (#503 NOISE-A) it runs an image the host handed over (`image_path` reads its full
/// image path when the name alone does not decide); else third-party. A child of the Runtime is
/// owned after the scan (`own_runtime_children`).
fn record_ownership(
    pid: u32,
    runtime_pid: u32,
    owned: &BTreeMap<u32, String>,
    owned_images: &OwnedImageSet,
    executable_name: &str,
    image_path: impl FnOnce() -> Option<String>,
) -> ProcessOwnership {
    if pid == runtime_pid {
        ProcessOwnership::Runtime
    } else if owned.contains_key(&pid) || owned_images.owns(executable_name, image_path) {
        ProcessOwnership::Owned
    } else {
        ProcessOwnership::ThirdParty
    }
}

/// #503 NOISE-A: a process the Runtime started is owned: one whose Toolhelp parent is the
/// Runtime (`runtime_pid`) and that was created at or after the Runtime, so that a parent id the
/// Runtime took over from an exited process names no child of it. Without the Runtime's own
/// record and its creation time no process is owned by this rule; the Runtime's record missing
/// already makes the process metrics unavailable.
fn own_runtime_children(
    runtime_pid: u32,
    processes: &mut BTreeMap<u32, ProcessSample>,
    parents: &ProcessParents,
) {
    let Some(runtime_created) = processes
        .get(&runtime_pid)
        .and_then(|runtime| runtime.process_created_at_windows_100ns)
    else {
        return;
    };
    for process in processes.values_mut() {
        if process.ownership == ProcessOwnership::ThirdParty
            && parents.get(&process.pid) == Some(&runtime_pid)
            && process
                .process_created_at_windows_100ns
                .is_some_and(|created| created >= runtime_created)
        {
            process.ownership = ProcessOwnership::Owned;
        }
    }
}

/// A sample's two process lists.
struct ProcessSplit {
    owned: Vec<ProcessSample>,
    third_party_high_load: Vec<ProcessSample>,
}

/// The owned processes, at most [`MAX_OWNED_PROCESSES`] (#503 NOISE-A: the Runtime first, then by
/// CPU descending and pid ascending; owned processes beyond the bound are left out and are never
/// third-party), and the third-party processes at or above a threshold, the busiest
/// `top_process_count` of them.
fn split_processes(
    processes: &BTreeMap<u32, ProcessSample>,
    thresholds: ProcessLoadThresholds,
    top_process_count: usize,
) -> ProcessSplit {
    let mut owned = processes
        .values()
        .filter(|process| process.ownership != ProcessOwnership::ThirdParty)
        .cloned()
        .collect::<Vec<_>>();
    owned.sort_by(|left, right| {
        (right.ownership == ProcessOwnership::Runtime)
            .cmp(&(left.ownership == ProcessOwnership::Runtime))
            .then_with(|| right.cpu_basis_points.cmp(&left.cpu_basis_points))
            .then_with(|| left.pid.cmp(&right.pid))
    });
    owned.truncate(MAX_OWNED_PROCESSES);
    let mut third_party_high_load = processes
        .values()
        .filter(|process| {
            process.ownership == ProcessOwnership::ThirdParty
                && (process.cpu_basis_points >= thresholds.cpu_basis_points
                    || process.io_bytes_per_second >= thresholds.io_bytes_per_second)
        })
        .cloned()
        .collect::<Vec<_>>();
    third_party_high_load.sort_by(|left, right| {
        right
            .cpu_basis_points
            .cmp(&left.cpu_basis_points)
            .then_with(|| right.io_bytes_per_second.cmp(&left.io_bytes_per_second))
            .then_with(|| left.pid.cmp(&right.pid))
    });
    third_party_high_load.truncate(top_process_count);
    ProcessSplit {
        owned,
        third_party_high_load,
    }
}

fn scan_processes<E, F>(enumerator: &mut E, mut record: F) -> Result<ProcessScan, Code>
where
    E: ProcessEnumerator,
    F: FnMut(&PROCESSENTRY32W) -> ProcessRecordOutcome,
{
    let mut scan = ProcessScan {
        records: Vec::new(),
        enumerated_processes: 0,
        audited_protected_processes: 0,
        unconfirmed_access_denied_processes: 0,
        inaccessible_processes: 0,
    };
    loop {
        match record(enumerator.current()) {
            ProcessRecordOutcome::Skipped => {}
            ProcessRecordOutcome::Sampled(record) => {
                scan.enumerated_processes = checked_process_count(scan.enumerated_processes)?;
                scan.records.push(record);
            }
            ProcessRecordOutcome::AuditedProtected => {
                scan.enumerated_processes = checked_process_count(scan.enumerated_processes)?;
                scan.audited_protected_processes =
                    checked_process_count(scan.audited_protected_processes)?;
            }
            ProcessRecordOutcome::UnconfirmedAccessDenied => {
                scan.enumerated_processes = checked_process_count(scan.enumerated_processes)?;
                scan.unconfirmed_access_denied_processes =
                    checked_process_count(scan.unconfirmed_access_denied_processes)?;
            }
            ProcessRecordOutcome::Inaccessible => {
                scan.enumerated_processes = checked_process_count(scan.enumerated_processes)?;
                scan.inaccessible_processes = checked_process_count(scan.inaccessible_processes)?;
            }
        }
        if !enumerator.advance()? {
            return Ok(scan);
        }
    }
}

unsafe fn process_record(
    entry: &PROCESSENTRY32W,
    total_system_delta: u64,
    elapsed_ms: u64,
    previous: &BTreeMap<u32, ProcessCounters>,
    owned: &BTreeMap<u32, String>,
    owned_images: &OwnedImageSet,
) -> ProcessRecordOutcome {
    let pid = entry.th32ProcessID;
    if pid == 0 {
        return ProcessRecordOutcome::Skipped;
    }
    let handle =
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid) };
    if handle.is_null() {
        return process_access_failure(entry, unsafe { GetLastError() });
    }
    let _handle = OwnedHandle(handle);
    let mut creation: FILETIME = unsafe { zeroed() };
    let mut exit: FILETIME = unsafe { zeroed() };
    let mut kernel: FILETIME = unsafe { zeroed() };
    let mut user: FILETIME = unsafe { zeroed() };
    let mut memory: PROCESS_MEMORY_COUNTERS = unsafe { zeroed() };
    let Ok(memory_size) = u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS>()) else {
        return ProcessRecordOutcome::Inaccessible;
    };
    memory.cb = memory_size;
    let mut io: IO_COUNTERS = unsafe { zeroed() };
    if unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
        return process_access_failure(entry, unsafe { GetLastError() });
    }
    if unsafe { K32GetProcessMemoryInfo(handle, &mut memory, memory.cb) } == 0 {
        return process_access_failure(entry, unsafe { GetLastError() });
    }
    if unsafe { GetProcessIoCounters(handle, &mut io) } == 0 {
        return process_access_failure(entry, unsafe { GetLastError() });
    }
    let counters = ProcessCounters {
        cpu_100ns: filetime(kernel).saturating_add(filetime(user)),
        io_bytes: io
            .ReadTransferCount
            .saturating_add(io.WriteTransferCount)
            .saturating_add(io.OtherTransferCount),
    };
    let previous = previous.get(&pid);
    let cpu_basis_points = previous
        .map(|value| {
            ratio_basis_points(
                counters.cpu_100ns.saturating_sub(value.cpu_100ns),
                total_system_delta,
            )
        })
        .unwrap_or(0);
    let io_bytes_per_second = previous
        .filter(|_| elapsed_ms > 0)
        .map(|value| {
            counters
                .io_bytes
                .saturating_sub(value.io_bytes)
                .saturating_mul(1_000)
                / elapsed_ms
        })
        .unwrap_or(0);
    // #503 NOISE-A: the image path is read with the handle already open, and only when the
    // executable name is that of an image the host handed over by path.
    let ownership = record_ownership(
        pid,
        std::process::id(),
        owned,
        owned_images,
        &process_name(&entry.szExeFile),
        || {
            // SAFETY: `_handle` keeps the handle, opened for a limited query, live here.
            unsafe { image_path_of(handle) }
        },
    );
    let process_name = owned
        .get(&pid)
        .cloned()
        .unwrap_or_else(|| sampled_process_name(pid, &entry.szExeFile));
    let working_set_bytes = memory.WorkingSetSize as u64;
    // Windows reports a peak below the current working set for some processes, and a zero
    // creation time; the contract pairs the peak with a non-zero creation time.
    let (peak_working_set_bytes, process_created_at_windows_100ns) = match filetime(creation) {
        0 => (None, None),
        created => (
            Some((memory.PeakWorkingSetSize as u64).max(working_set_bytes)),
            Some(created),
        ),
    };
    ProcessRecordOutcome::Sampled(ProcessRecord {
        sample: ProcessSample {
            pid,
            process_name,
            ownership,
            cpu_basis_points,
            working_set_bytes,
            peak_working_set_bytes,
            process_created_at_windows_100ns,
            io_bytes_per_second,
        },
        counters,
    })
}

/// The executable name within the contract's process-name rules: a name with control
/// characters becomes `process-<pid>`, a longer one is cut at a UTF-8 boundary.
fn sampled_process_name(pid: u32, buffer: &[u16]) -> String {
    let mut name = process_name(buffer);
    if name.chars().any(char::is_control) {
        return format!("process-{pid}");
    }
    if name.len() > MAX_PROCESS_NAME_BYTES {
        let mut end = MAX_PROCESS_NAME_BYTES;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
    }
    name
}

fn process_access_failure(entry: &PROCESSENTRY32W, error: u32) -> ProcessRecordOutcome {
    if error != ERROR_ACCESS_DENIED {
        return ProcessRecordOutcome::Inaccessible;
    }
    classify_process_access_failure(error, audited_protected_process(entry))
}

fn classify_process_access_failure(error: u32, audited_protected: bool) -> ProcessRecordOutcome {
    match (error, audited_protected) {
        (ERROR_ACCESS_DENIED, true) => ProcessRecordOutcome::AuditedProtected,
        (ERROR_ACCESS_DENIED, false) => ProcessRecordOutcome::UnconfirmedAccessDenied,
        _ => ProcessRecordOutcome::Inaccessible,
    }
}

fn audited_protected_process(entry: &PROCESSENTRY32W) -> bool {
    if audited_system_process(entry) {
        return true;
    }
    // A denied process is excluded only when a limited query independently confirms PPL state.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID) };
    if handle.is_null() {
        return false;
    }
    let handle = OwnedHandle(handle);
    let mut protection = PROCESS_PROTECTION_LEVEL_INFORMATION::default();
    let Ok(size) = u32::try_from(size_of::<PROCESS_PROTECTION_LEVEL_INFORMATION>()) else {
        return false;
    };
    unsafe {
        GetProcessInformation(
            handle.0,
            ProcessProtectionLevelInfo,
            (&raw mut protection).cast(),
            size,
        ) != 0
            && confirmed_protection_level(protection.ProtectionLevel)
    }
}

fn audited_system_process(entry: &PROCESSENTRY32W) -> bool {
    entry.th32ProcessID == 4 && process_name(&entry.szExeFile).eq_ignore_ascii_case("System")
}

fn confirmed_protection_level(level: u32) -> bool {
    matches!(
        level,
        PROTECTION_LEVEL_WINTCB_LIGHT
            | PROTECTION_LEVEL_WINDOWS
            | PROTECTION_LEVEL_WINDOWS_LIGHT
            | PROTECTION_LEVEL_ANTIMALWARE_LIGHT
            | PROTECTION_LEVEL_LSA_LIGHT
            | PROTECTION_LEVEL_WINTCB
            | PROTECTION_LEVEL_CODEGEN_LIGHT
            | PROTECTION_LEVEL_AUTHENTICODE
            | PROTECTION_LEVEL_PPL_APP
    )
}

fn checked_process_count(value: usize) -> Result<usize, Code> {
    value
        .checked_add(1)
        .ok_or(SharedCode::PerformanceProcessCountOverflow.code())
}

fn process_coverage(scan: &ProcessScan) -> Result<ProcessMetricCoverage, Code> {
    let sampled = scan.records.len();
    let readable_denominator = sampled
        .checked_add(scan.unconfirmed_access_denied_processes)
        .ok_or(SharedCode::PerformanceProcessCountOverflow.code())?
        .checked_add(scan.inaccessible_processes)
        .ok_or(SharedCode::PerformanceProcessCountOverflow.code())?;
    let sampled_processes = process_count_u32(sampled)?;
    let readable_processes = process_count_u32(readable_denominator)?;
    let readable_basis_points = if readable_denominator == 0 {
        0
    } else {
        ratio_basis_points(u64::from(sampled_processes), u64::from(readable_processes))
    };
    Ok(ProcessMetricCoverage {
        enumerated_processes: process_count_u32(scan.enumerated_processes)?,
        sampled_processes,
        audited_protected_processes_excluded: process_count_u32(scan.audited_protected_processes)?,
        unconfirmed_access_denied_processes: process_count_u32(
            scan.unconfirmed_access_denied_processes,
        )?,
        unexpectedly_inaccessible_processes: process_count_u32(scan.inaccessible_processes)?,
        readable_basis_points,
    })
}

fn process_count_u32(value: usize) -> Result<u32, Code> {
    u32::try_from(value).map_err(|_| SharedCode::PerformanceProcessCountOverflow.code())
}

fn mark_partial_process_metrics(
    unavailable: &mut BTreeSet<HostMetric>,
    coverage: ProcessMetricCoverage,
    min_coverage_basis_points: u16,
) {
    // Only independently confirmed Windows system/PPL processes leave the denominator. Ordinary
    // access denials remain unknown and make process-derived pressure unavailable.
    if coverage.unconfirmed_access_denied_processes > 0
        || coverage.sampled_processes == 0
        || coverage.readable_basis_points < min_coverage_basis_points
    {
        unavailable.extend([
            HostMetric::ProcessCpu,
            HostMetric::ProcessRam,
            HostMetric::ProcessIo,
        ]);
    }
}

fn foreground_summary(processes: &BTreeMap<u32, ProcessSample>) -> Option<ForegroundSample> {
    // SAFETY: HWND is read-only and the PID/rect out pointers are valid.
    unsafe {
        let window = GetForegroundWindow();
        if window.is_null() {
            return None;
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(window, &mut pid) == 0 {
            return None;
        }
        let process = processes.get(&pid)?;
        Some(ForegroundSample {
            process: ProcessSample {
                pid: process.pid,
                process_name: process.process_name.clone(),
                ownership: process.ownership,
                cpu_basis_points: process.cpu_basis_points,
                working_set_bytes: process.working_set_bytes,
                peak_working_set_bytes: process.peak_working_set_bytes,
                process_created_at_windows_100ns: process.process_created_at_windows_100ns,
                io_bytes_per_second: process.io_bytes_per_second,
            },
            fullscreen: is_fullscreen(window)?,
        })
    }
}

unsafe fn is_fullscreen(window: *mut c_void) -> Option<bool> {
    let mut window_rect: RECT = unsafe { zeroed() };
    if unsafe { GetWindowRect(window, &mut window_rect) } == 0 {
        return None;
    }
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_null() {
        return None;
    }
    let mut info: MONITORINFO = unsafe { zeroed() };
    info.cbSize = match u32::try_from(size_of::<MONITORINFO>()) {
        Ok(value) => value,
        Err(_) => return None,
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return None;
    }
    Some(
        window_rect.left <= info.rcMonitor.left
            && window_rect.top <= info.rcMonitor.top
            && window_rect.right >= info.rcMonitor.right
            && window_rect.bottom >= info.rcMonitor.bottom,
    )
}

fn formatted_value(counter: usize) -> Option<f64> {
    // SAFETY: the counter handle remains owned by the query for this call.
    unsafe {
        let mut value: PDH_FMT_COUNTERVALUE = zeroed();
        if PdhGetFormattedCounterValue(
            counter as PDH_HCOUNTER,
            PDH_FMT_DOUBLE,
            null_mut(),
            &mut value,
        ) != 0
            || !matches!(value.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA)
        {
            return None;
        }
        let value = value.Anonymous.doubleValue;
        value.is_finite().then_some(value)
    }
}

fn formatted_array(counter: usize) -> Option<Vec<(String, f64)>> {
    // SAFETY: PDH reports the exact buffer size; the aligned u64 allocation remains alive while
    // item pointers and their embedded names are read.
    unsafe {
        let mut bytes = 0;
        let mut count = 0;
        let status = PdhGetFormattedCounterArrayW(
            counter as PDH_HCOUNTER,
            PDH_FMT_DOUBLE,
            &mut bytes,
            &mut count,
            null_mut(),
        );
        if status != PDH_MORE_DATA || bytes == 0 || count == 0 {
            return None;
        }
        let words = usize::try_from(bytes).ok()?.div_ceil(size_of::<u64>());
        let mut buffer = vec![0u64; words];
        let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        if PdhGetFormattedCounterArrayW(
            counter as PDH_HCOUNTER,
            PDH_FMT_DOUBLE,
            &mut bytes,
            &mut count,
            items,
        ) != 0
        {
            return None;
        }
        let mut values = Vec::new();
        for item in std::slice::from_raw_parts(items, usize::try_from(count).ok()?) {
            if !matches!(
                item.FmtValue.CStatus,
                PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
            ) {
                continue;
            }
            let value = item.FmtValue.Anonymous.doubleValue;
            if value.is_finite() && !item.szName.is_null() {
                values.push((wide_string(item.szName), value));
            }
        }
        Some(values)
    }
}

fn ratio_basis_points(numerator: u64, denominator: u64) -> u16 {
    if denominator == 0 {
        return 0;
    }
    let value =
        (u128::from(numerator).saturating_mul(10_000) / u128::from(denominator)).min(10_000);
    value as u16
}

fn percent_to_basis_points(value: f64) -> u16 {
    value.clamp(0.0, 100.0).mul_add(100.0, 0.0).round() as u16
}

fn nonnegative_to_u32_milli(value: f64) -> u32 {
    value
        .clamp(0.0, f64::from(u32::MAX) / 1_000.0)
        .mul_add(1_000.0, 0.0)
        .round() as u32
}

fn seconds_to_micros(value: f64) -> u64 {
    value
        .clamp(0.0, u64::MAX as f64 / 1_000_000.0)
        .mul_add(1_000_000.0, 0.0)
        .round() as u64
}

fn filetime(value: FILETIME) -> u64 {
    u64::from(value.dwLowDateTime) | (u64::from(value.dwHighDateTime) << 32)
}

fn process_name(buffer: &[u16]) -> String {
    let length = buffer
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..length])
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn wide_string(pointer: *const u16) -> String {
    let mut length = 0usize;
    while unsafe { *pointer.add(length) } != 0 && length < 1_024 {
        length += 1;
    }
    // SAFETY: PDH names are NUL-terminated inside the live query result buffer.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(pointer, length) })
}

#[cfg(test)]
mod tests {
    use super::*;

    // The process coverage `performance.monitor.process_coverage_min_bp` defaults to (frozen
    // model PERF v1.4.2 §10.1).
    const MODEL_COVERAGE_MIN_BP: u16 = 9_900;

    struct MidEnumerationFailure {
        entry: PROCESSENTRY32W,
    }

    impl ProcessEnumerator for MidEnumerationFailure {
        fn current(&self) -> &PROCESSENTRY32W {
            &self.entry
        }

        fn advance(&mut self) -> Result<bool, Code> {
            Err(HostMetricsCode::PerformanceProcessEnumerationFailed.code())
        }
    }

    fn process_record_fixture(pid: u32) -> ProcessRecord {
        ProcessRecord {
            sample: ProcessSample {
                pid,
                process_name: format!("process-{pid}"),
                ownership: ProcessOwnership::ThirdParty,
                cpu_basis_points: 0,
                working_set_bytes: 1,
                peak_working_set_bytes: None,
                process_created_at_windows_100ns: None,
                io_bytes_per_second: 0,
            },
            counters: ProcessCounters {
                cpu_100ns: 0,
                io_bytes: 0,
            },
        }
    }

    fn coverage_fixture(
        sampled: usize,
        audited_protected: usize,
        unconfirmed_access_denied: usize,
        inaccessible: usize,
    ) -> ProcessMetricCoverage {
        process_coverage(&ProcessScan {
            records: (1..=sampled)
                .map(|pid| process_record_fixture(u32::try_from(pid).expect("pid")))
                .collect(),
            enumerated_processes: sampled
                + audited_protected
                + unconfirmed_access_denied
                + inaccessible,
            audited_protected_processes: audited_protected,
            unconfirmed_access_denied_processes: unconfirmed_access_denied,
            inaccessible_processes: inaccessible,
        })
        .expect("coverage")
    }

    // The command line of this very test, its program first, as it was started; no process has the id 0.
    #[test]
    fn a_processs_command_line_is_the_one_it_was_started_with() {
        let line = process_command_line(std::process::id()).expect("its command line");
        let program = std::env::current_exe().expect("this program");
        let stem = program.file_stem().expect("its name").to_string_lossy();
        assert!(line.contains(&*stem), "{line}");
        for word in std::env::args().skip(1) {
            assert!(line.contains(&word), "{word}: {line}");
        }
        assert_eq!(process_command_line(0), None);
    }

    #[test]
    fn ratio_basis_points_is_bounded_and_deterministic() {
        assert_eq!(ratio_basis_points(0, 0), 0);
        assert_eq!(ratio_basis_points(1, 4), 2_500);
        assert_eq!(ratio_basis_points(3, 2), 10_000);
    }

    #[test]
    fn counter_unit_conversions_clamp_invalid_ranges() {
        assert_eq!(percent_to_basis_points(-1.0), 0);
        assert_eq!(percent_to_basis_points(42.5), 4_250);
        assert_eq!(percent_to_basis_points(101.0), 10_000);
        assert_eq!(nonnegative_to_u32_milli(-1.0), 0);
        assert_eq!(nonnegative_to_u32_milli(1.25), 1_250);
        assert_eq!(seconds_to_micros(-1.0), 0);
        assert_eq!(seconds_to_micros(0.025), 25_000);
    }

    #[test]
    fn audited_protected_processes_are_excluded_from_coverage() {
        let coverage = coverage_fixture(1, 1, 0, 0);
        assert_eq!(coverage.enumerated_processes, 2);
        assert_eq!(coverage.audited_protected_processes_excluded, 1);
        assert_eq!(coverage.unconfirmed_access_denied_processes, 0);
        assert_eq!(coverage.readable_basis_points, 10_000);

        let mut unavailable = BTreeSet::new();
        mark_partial_process_metrics(&mut unavailable, coverage, MODEL_COVERAGE_MIN_BP);
        assert!(unavailable.is_empty());
    }

    #[test]
    fn ordinary_access_denials_remain_unknown_and_hide_process_pressure() {
        assert!(matches!(
            classify_process_access_failure(ERROR_ACCESS_DENIED, false),
            ProcessRecordOutcome::UnconfirmedAccessDenied
        ));
        let coverage = coverage_fixture(1, 0, 99, 0);
        assert_eq!(coverage.enumerated_processes, 100);
        assert_eq!(coverage.audited_protected_processes_excluded, 0);
        assert_eq!(coverage.unconfirmed_access_denied_processes, 99);
        assert_eq!(coverage.readable_basis_points, 100);

        let mut unavailable = BTreeSet::new();
        mark_partial_process_metrics(&mut unavailable, coverage, MODEL_COVERAGE_MIN_BP);
        assert_eq!(
            unavailable,
            BTreeSet::from([
                HostMetric::ProcessCpu,
                HostMetric::ProcessRam,
                HostMetric::ProcessIo,
            ])
        );

        let mut threshold_boundary = BTreeSet::new();
        let boundary_coverage = coverage_fixture(99, 0, 1, 0);
        assert_eq!(boundary_coverage.readable_basis_points, 9_900);
        mark_partial_process_metrics(
            &mut threshold_boundary,
            boundary_coverage,
            MODEL_COVERAGE_MIN_BP,
        );
        assert!(threshold_boundary.contains(&HostMetric::ProcessCpu));
        assert!(threshold_boundary.contains(&HostMetric::ProcessRam));
        assert!(threshold_boundary.contains(&HostMetric::ProcessIo));
    }

    #[test]
    fn only_access_denied_with_audited_protection_is_excluded() {
        assert!(matches!(
            classify_process_access_failure(ERROR_ACCESS_DENIED, true),
            ProcessRecordOutcome::AuditedProtected
        ));
        assert!(matches!(
            classify_process_access_failure(ERROR_NO_MORE_FILES, true),
            ProcessRecordOutcome::Inaccessible
        ));
        assert!(confirmed_protection_level(PROTECTION_LEVEL_WINDOWS));
        assert!(!confirmed_protection_level(u32::MAX));

        // SAFETY: the zeroed fixture is initialized before the pure identity check.
        let mut system: PROCESSENTRY32W = unsafe { zeroed() };
        system.th32ProcessID = 4;
        for (slot, value) in system.szExeFile.iter_mut().zip("System".encode_utf16()) {
            *slot = value;
        }
        assert!(audited_system_process(&system));
        system.th32ProcessID = 40;
        assert!(!audited_system_process(&system));
    }

    #[test]
    fn insufficient_readable_coverage_makes_process_metrics_partial() {
        let mut unavailable = BTreeSet::new();
        mark_partial_process_metrics(
            &mut unavailable,
            coverage_fixture(98, 0, 0, 2),
            MODEL_COVERAGE_MIN_BP,
        );
        assert_eq!(
            unavailable,
            BTreeSet::from([
                HostMetric::ProcessCpu,
                HostMetric::ProcessRam,
                HostMetric::ProcessIo,
            ])
        );

        let mut complete = BTreeSet::new();
        mark_partial_process_metrics(
            &mut complete,
            coverage_fixture(99, 0, 0, 1),
            MODEL_COVERAGE_MIN_BP,
        );
        assert!(complete.is_empty());
    }

    // Workflow #385 PM-CFG (wave-17 ruling 10; PERF §10.1 `monitor.process_coverage_min_bp`):
    // the process metrics count from the configured share of readable processes. 98 readable
    // processes of 100 are 9 800 bp: below the default 9 900 the process metrics are
    // unavailable; with 9 800 configured they count.
    #[test]
    fn pmcfg_process_metrics_count_from_the_configured_coverage() {
        let coverage = coverage_fixture(98, 0, 0, 2);
        assert_eq!(coverage.readable_basis_points, 9_800);
        let mut by_default = BTreeSet::new();
        mark_partial_process_metrics(&mut by_default, coverage, MODEL_COVERAGE_MIN_BP);
        assert_eq!(
            by_default,
            BTreeSet::from([
                HostMetric::ProcessCpu,
                HostMetric::ProcessRam,
                HostMetric::ProcessIo,
            ])
        );
        let mut configured = BTreeSet::new();
        mark_partial_process_metrics(&mut configured, coverage, 9_800);
        assert!(configured.is_empty());
    }

    #[test]
    fn mid_enumeration_failure_is_not_a_complete_sample() {
        // SAFETY: the zeroed fixture is only read by the injected record closure.
        let mut enumerator = MidEnumerationFailure {
            entry: unsafe { zeroed() },
        };
        let result = scan_processes(&mut enumerator, |_| {
            ProcessRecordOutcome::Sampled(process_record_fixture(1))
        });
        assert_eq!(
            result.err().map(Code::as_str),
            Some("performance_process_enumeration_failed")
        );
    }

    #[test]
    fn live_windows_scan_reports_explicit_coverage() {
        let (scan, _parents) = process_samples(
            1,
            0,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &OwnedImageSet::default(),
        )
        .expect("scan");
        let coverage = process_coverage(&scan).expect("coverage");
        assert!(coverage.enumerated_processes > 0);
        assert!(coverage.sampled_processes > 0);
        assert_eq!(
            coverage.enumerated_processes,
            coverage.sampled_processes
                + coverage.audited_protected_processes_excluded
                + coverage.unconfirmed_access_denied_processes
                + coverage.unexpectedly_inaccessible_processes
        );
    }

    /// Workflow #369 S6a (model 369 v3.1 H-5, from #361 P3): internet and constrained internet
    /// access are connected; no network, local access only and a hidden network are not; an
    /// unknown level is unknown, with no operating-system error.
    #[test]
    fn s6a_each_connectivity_level_maps_to_its_state() {
        for (level, expected) in [
            (
                winsock::NetworkConnectivityLevelHintInternetAccess,
                NetworkConnectivity::Internet,
            ),
            (
                winsock::NetworkConnectivityLevelHintConstrainedInternetAccess,
                NetworkConnectivity::Internet,
            ),
            (
                winsock::NetworkConnectivityLevelHintNone,
                NetworkConnectivity::NoInternet,
            ),
            (
                winsock::NetworkConnectivityLevelHintLocalAccess,
                NetworkConnectivity::NoInternet,
            ),
            (
                winsock::NetworkConnectivityLevelHintHidden,
                NetworkConnectivity::NoInternet,
            ),
            (
                winsock::NetworkConnectivityLevelHintUnknown,
                NetworkConnectivity::Unknown {
                    reason: ConnectivityReason::LevelUnknown,
                    os_error: None,
                },
            ),
        ] {
            assert_eq!(connectivity_from_level(level), expected, "level {level}");
        }
    }
}
