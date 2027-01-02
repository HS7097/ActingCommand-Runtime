// SPDX-License-Identifier: AGPL-3.0-only

//! What a segment takes from outside itself: the time, the machine's counters, the check's clocks
//! and the way to be ended. A gate test puts its own in place of each.

use crate::error::StressError;
use actingcommand_host_metrics::{CapacityTarget, sample_capacity};
use actingcommand_ledger::LedgerScrubClock;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What a segment prints for the process that started it, to be ended right away.
pub const END_REQUEST: &str = "ledger-stress: end this process now";

/// The time a segment is paced on.
pub trait Pace: Send + Sync {
    /// Milliseconds on a clock that only goes on.
    fn now_ms(&self) -> u64;
    fn unix_ms(&self) -> u64;
    fn sleep_until(&self, at_ms: u64);
    /// How long to block for an answer that may come before `at_ms`.
    fn patience_until(&self, at_ms: u64) -> Duration;
}

pub struct SystemPace {
    origin: Instant,
}

impl SystemPace {
    pub fn start() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Pace for SystemPace {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn unix_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            })
    }

    fn sleep_until(&self, at_ms: u64) {
        thread::sleep(self.patience_until(at_ms));
    }

    fn patience_until(&self, at_ms: u64) -> Duration {
        Duration::from_millis(at_ms.saturating_sub(self.now_ms()))
    }
}

/// The machine's memory, the free space of the copy's volume and this process's own counters, read
/// once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    pub available_memory_bytes: u64,
    pub free_disk_bytes: u64,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    /// What the process read and wrote since it started, from the disk or from the system's cache.
    pub read_bytes: u64,
    pub write_bytes: u64,
}

pub trait Meter: Send {
    fn read(&mut self) -> Result<Reading, StressError>;
}

pub struct SystemMeter {
    /// The state root whose volume's free space is read.
    root: PathBuf,
}

impl SystemMeter {
    pub fn of(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    fn free_disk_bytes(&self) -> Result<u64, StressError> {
        let target = CapacityTarget {
            path: self.root.clone(),
        };
        match sample_capacity(&[target]).into_iter().next() {
            Some(sample) => sample.available_bytes.map_err(StressError::FreeDisk),
            None => Err(StressError::CountersSystem(io::ErrorKind::NotFound.into())),
        }
    }
}

impl Meter for SystemMeter {
    fn read(&mut self) -> Result<Reading, StressError> {
        let physical =
            actingcommand_host_metrics::sample_physical_memory().map_err(StressError::Counters)?;
        let own = actingcommand_host_metrics::sample_own_process_memory()
            .map_err(StressError::Counters)?;
        let (read_bytes, write_bytes) = own_transfers().map_err(StressError::CountersSystem)?;
        Ok(Reading {
            available_memory_bytes: physical.available_bytes,
            free_disk_bytes: self.free_disk_bytes()?,
            working_set_bytes: own.working_set_bytes,
            private_bytes: own.private_bytes,
            read_bytes,
            write_bytes,
        })
    }
}

/// The bytes this process has read and written.
#[cfg(windows)]
fn own_transfers() -> io::Result<(u64, u64)> {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS,
    };
    let mut counters = IO_COUNTERS::default();
    // SAFETY: the pseudo handle of the calling process needs no closing, and `counters` is a
    // writable IO_COUNTERS that lives through the call.
    if unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut counters) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((counters.ReadTransferCount, counters.WriteTransferCount))
}

#[cfg(not(windows))]
fn own_transfers() -> io::Result<(u64, u64)> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Everything a segment takes from outside.
pub struct Surroundings {
    pub pace: Arc<dyn Pace>,
    pub meter: Box<dyn Meter>,
    pub scrub_clock: Arc<dyn LedgerScrubClock>,
    /// The clock of the log's background copy; `None` is the process's own.
    pub log_clock: Option<Arc<dyn LedgerScrubClock>>,
    /// Asks to be ended now, as by a power cut. The segment goes on until it is.
    pub ask_to_be_ended: Box<dyn FnMut() -> io::Result<()>>,
    /// Raised once the process that started this one is gone.
    pub parent_gone: Arc<AtomicBool>,
}

impl Surroundings {
    /// Those of a segment that [`crate::supervise`] started on the copy `root`: it is ended through
    /// its output and learns from its input that it is alone.
    pub fn of_child_process(root: &Path) -> io::Result<Self> {
        let parent_gone = Arc::new(AtomicBool::new(false));
        let raised = Arc::clone(&parent_gone);
        thread::Builder::new()
            .name("ledger-stress-parent".to_owned())
            .spawn(move || {
                // The end of the input and an input that cannot be read both mean nobody is there.
                let _ended = io::copy(&mut io::stdin().lock(), &mut io::sink());
                raised.store(true, Ordering::Relaxed);
            })?;
        Ok(Self {
            pace: Arc::new(SystemPace::start()),
            meter: Box::new(SystemMeter::of(root)),
            scrub_clock: Arc::new(crate::writer::ProcessClock::start()),
            log_clock: None,
            ask_to_be_ended: Box::new(|| {
                let mut output = io::stdout().lock();
                writeln!(output, "{END_REQUEST}")?;
                output.flush()
            }),
            parent_gone,
        })
    }
}
