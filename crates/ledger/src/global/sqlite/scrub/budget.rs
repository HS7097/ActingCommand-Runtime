// SPDX-License-Identifier: AGPL-3.0-only

//! Pacing for the background table checks only. Cache misses estimate logical bytes;
//! neither VM steps nor physical disk traffic are byte counters. SQLite can walk overflow
//! pages between progress callbacks. The next observation charges them, subject to
//! bounded debt, so the target is not a hard limit.

use super::{LedgerScrubClock, ScrubShared, WHOLE_FILE_CHECK_STEPS, lock};
use rusqlite::{Connection, ffi};
use std::ffi::c_int;
use std::io;
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Arc, Mutex};

const MIB: u64 = 1024 * 1024;
const SLICE_MS: u64 = 50;
// A long stretch without callbacks can overshoot the burst. Never pin the snapshot for
// more than two seconds of repayment at a single observation, or carry an unbounded debt.
const MAX_REPAYMENT_MS: u128 = 2_000;

/// What the check of a table may use (`ledger_observer.scrub_table_check_*`, since 0.12.205; the
/// values of [`Self::default`] were fixed until then).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerTableCheckLimits {
    /// The bytes it reads a second, by the estimate of this file.
    pub bytes_per_second: u64,
    /// What it may read at once before it waits.
    pub burst_bytes: u64,
    /// The share of the machine's physical memory, in thousandths, at or below which available
    /// memory makes it yield, and the least and the greatest that line may be.
    pub memory_yield_milli: u64,
    pub memory_yield_min_bytes: u64,
    pub memory_yield_max_bytes: u64,
    /// The share of that line, in thousandths, which available memory must reach before a check that
    /// yielded begins again.
    pub memory_resume_milli: u64,
}

impl Default for LedgerTableCheckLimits {
    fn default() -> Self {
        Self {
            bytes_per_second: 32 * MIB,
            burst_bytes: 4 * MIB,
            memory_yield_milli: 125,
            memory_yield_min_bytes: 512 * MIB,
            memory_yield_max_bytes: 8 * 1024 * MIB,
            memory_resume_milli: 1_250,
        }
    }
}

impl LedgerTableCheckLimits {
    /// Whether a check can go on within them at all: it reads something, and the line it resumes at
    /// is not below the one it yields at.
    pub(super) const fn hold_together(&self) -> bool {
        self.bytes_per_second > 0
            && self.burst_bytes > 0
            && self.memory_yield_min_bytes <= self.memory_yield_max_bytes
            && self.memory_resume_milli >= 1_000
    }

    /// Thousandths of a byte in a millisecond, which is bytes in a second.
    fn rate(&self) -> u128 {
        u128::from(self.bytes_per_second)
    }

    /// In thousandths of a byte, as the balance is kept.
    fn burst(&self) -> u128 {
        u128::from(self.burst_bytes) * 1_000
    }

    fn max_debt(&self) -> u128 {
        self.burst() + self.rate() * MAX_REPAYMENT_MS
    }

    /// The available memory a check needs more than, and once it has yielded at least.
    fn memory_line(&self, total_bytes: u64, recovering: bool) -> u64 {
        let low = thousandths(total_bytes, self.memory_yield_milli)
            .clamp(self.memory_yield_min_bytes, self.memory_yield_max_bytes);
        if recovering {
            thousandths(low, self.memory_resume_milli)
        } else {
            low
        }
    }
}

fn thousandths(value: u64, milli: u64) -> u64 {
    u64::try_from(u128::from(value) * u128::from(milli) / 1_000).unwrap_or(u64::MAX)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Pressure {
    MemoryLow { actual_bytes: u64, limit_bytes: u64 },
    Unavailable { developer: String },
}

fn unavailable(developer: impl Into<String>) -> Pressure {
    Pressure::Unavailable {
        developer: developer.into(),
    }
}

fn io_detail(source: &str, error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(number) => format!("{source} os_error={number}: {error}"),
        None => format!("{source}: {error}"),
    }
}

#[derive(Debug)]
pub(super) enum Before {
    Stopped,
    Pressure(Pressure),
    Sql {
        error: rusqlite::Error,
        after: Option<Pressure>,
    },
}

#[derive(Debug)]
pub(super) enum HookFailure {
    Panicked { uninstall: Option<rusqlite::Error> },
    Sql(rusqlite::Error),
}

type Checked<T> = (T, Option<Pressure>, Option<Pressure>, Option<HookFailure>);

enum Permit {
    Check { native: bool },
    Stopped,
}

/// One scrub thread owns this balance, across tables and passes. Keep thousandths of
/// a byte so rounding the elapsed time never gives a free page per callback.
#[derive(Clone, Copy)]
pub(super) struct Budget {
    limits: LedgerTableCheckLimits,
    used: u128,
    /// All the bytes ever charged.
    read: u128,
    last_ms: u64,
    recovering: bool,
}

impl Budget {
    pub(super) const fn new(limits: LedgerTableCheckLimits) -> Self {
        Self {
            limits,
            used: 0,
            read: 0,
            last_ms: 0,
            recovering: false,
        }
    }

    /// The bytes the checks have read so far, by this estimate.
    pub(super) const fn read_bytes(&self) -> u128 {
        self.read
    }

    fn account(&mut self, now: u64, bytes: u128) -> Result<(), Pressure> {
        let elapsed = now
            .checked_sub(self.last_ms)
            .ok_or_else(|| unavailable("scrub budget clock moved backwards"))?;
        self.last_ms = now;
        self.read += bytes;
        let repaid = self.limits.rate() * u128::from(elapsed);
        self.used = (self.used.saturating_sub(repaid) + bytes * 1_000).min(self.limits.max_debt());
        Ok(())
    }

    fn memory(&mut self, clock: &dyn LedgerScrubClock) -> Result<bool, Pressure> {
        let (sample, native) = match clock.whole_file_memory() {
            Some(sample) => (sample, false),
            #[cfg(windows)]
            None => (physical_memory(), true),
            // There is no Windows memory/priority policy here. The real SQLite
            // read budget, and any deliberately supplied test samples, still apply.
            #[cfg(not(windows))]
            None => return Ok(false),
        };
        let (total, available) =
            sample.map_err(|error| unavailable(io_detail("GlobalMemoryStatusEx", &error)))?;
        if total == 0 || available > total {
            return Err(unavailable(format!(
                "invalid physical memory: total={total} available={available}"
            )));
        }
        let limit = self.limits.memory_line(total, self.recovering);
        self.recovering = if self.recovering {
            available < limit
        } else {
            available <= limit
        };
        if self.recovering {
            return Err(Pressure::MemoryLow {
                actual_bytes: available,
                limit_bytes: limit,
            });
        }
        Ok(native)
    }

    // The caller has just checked the stop and the WAL. Check both again after every
    // slice. Memory pressure always gives the snapshot back, never waits for recovery.
    fn allow(
        &mut self,
        shared: &ScrubShared,
        watch: &mut impl FnMut() -> bool,
    ) -> Result<Permit, Pressure> {
        let clock = shared.clock.as_ref();
        loop {
            let native = self.memory(clock)?;
            let now = clock.now_ms();
            self.account(now, 0)?;
            let over = self.used.saturating_sub(self.limits.burst());
            if over == 0 {
                return Ok(Permit::Check { native });
            }
            let delay = over.div_ceil(self.limits.rate()).min(u128::from(SLICE_MS)) as u64;
            let due = now
                .checked_add(delay)
                .ok_or_else(|| unavailable("scrub budget deadline overflow"))?;
            clock.wait_until(due, &shared.stop);
            if watch() {
                return Ok(Permit::Stopped);
            }
            if clock.now_ms() <= now {
                return Err(unavailable("scrub budget wait returned without advancing"));
            }
        }
    }

    /// The original statement result, a pressure that actually interrupted the callback,
    /// and any later measurement or priority failure are deliberately separate. Only the
    /// caller knows whether the statement itself ended with SQLITE_INTERRUPT.
    pub(super) fn check<T>(
        &mut self,
        connection: &Connection,
        shared: &Arc<ScrubShared>,
        mut watch: impl FnMut() -> bool + Send + 'static,
        run: impl FnOnce() -> T,
    ) -> Result<Checked<T>, Before> {
        if watch() {
            return Err(Before::Stopped);
        }
        let Permit::Check { native } = self.allow(shared, &mut watch).map_err(Before::Pressure)?
        else {
            return Err(Before::Stopped);
        };
        let clock = shared.clock.as_ref();
        let counter = Counter::open(connection)?;
        if watch() {
            return Err(Before::Stopped);
        }
        let previous = counter.samples.misses(clock).map_err(Before::Pressure)?;
        let state = Arc::new(Mutex::new(Some(Meter {
            budget: *self,
            previous,
            stopped: false,
            lost_counter: false,
            interrupted: None,
        })));
        let callback = {
            let samples = Arc::clone(&counter.samples);
            let state = Arc::clone(&state);
            let shared = Arc::clone(shared);
            move || {
                // rusqlite contains a callback panic and returns false. A missing meter
                // then stops the next callback and is a failure even if it was the last.
                // In particular no mutex guard survives the take across a budget wait.
                let current = lock(&state).take();
                let Some(mut meter) = current else {
                    return true;
                };
                let stop = meter.stopped || meter.step(&samples, &shared, &mut watch);
                meter.stopped = stop;
                *lock(&state) = Some(meter);
                stop
            }
        };
        let mut restore = None;
        let priority = if native {
            background(true).map_err(|error| {
                Before::Pressure(unavailable(io_detail(
                    "SetThreadPriority(THREAD_MODE_BACKGROUND_BEGIN)",
                    &error,
                )))
            })?;
            Some(Background(&mut restore))
        } else {
            None
        };
        // Keep sampling frequent for large pages during the tree walk. This is only a
        // scheduling hint: VM operations are never used for accounting.
        let steps = WHOLE_FILE_CHECK_STEPS.min((MIB / counter.samples.page_size) as c_int);
        if let Err(error) = connection.progress_handler(steps, Some(callback)) {
            drop(priority);
            let after = restore
                .as_ref()
                .map(|error| unavailable(restore_detail(error)));
            return Err(Before::Sql { error, after });
        }
        let mut uninstall = None;
        let installed = Installed {
            connection,
            uninstall: &mut uninstall,
        };
        let checked = run();
        drop(installed);
        drop(priority);
        let Some(mut meter) = lock(&state).take() else {
            let after = restore
                .as_ref()
                .map(|error| unavailable(restore_detail(error)));
            return Ok((
                checked,
                None,
                after,
                Some(HookFailure::Panicked { uninstall }),
            ));
        };
        *self = meter.budget;
        // Even a short statement can read pages without one callback. Its tail is owed
        // before the next table, outside this snapshot. Never resample a failed counter.
        let mut after = if meter.lost_counter || uninstall.is_some() {
            None
        } else {
            counter
                .samples
                .delta(clock, &mut meter.previous)
                .and_then(|bytes| self.account(clock.now_ms(), bytes))
                .err()
        };
        if let Some(error) = restore {
            let reason = restore_detail(&error);
            after = Some(match after {
                None => unavailable(reason),
                Some(prior) => unavailable(format!("{prior:?}; {reason}")),
            });
        }
        Ok((
            checked,
            meter.interrupted,
            after,
            uninstall.map(HookFailure::Sql),
        ))
    }
}

/// This state is exclusively in the callback while it runs, otherwise in the caller's slot.
struct Meter {
    budget: Budget,
    previous: u64,
    stopped: bool,
    lost_counter: bool,
    interrupted: Option<Pressure>,
}

impl Meter {
    fn step(
        &mut self,
        samples: &Samples,
        shared: &ScrubShared,
        watch: &mut impl FnMut() -> bool,
    ) -> bool {
        let clock = shared.clock.as_ref();
        clock.whole_file_check_step();
        if watch() {
            return true;
        }
        let bytes = match samples.delta(clock, &mut self.previous) {
            Ok(bytes) => bytes,
            Err(problem) => {
                self.lost_counter = true;
                self.interrupted = Some(problem);
                return true;
            }
        };
        match self
            .budget
            .account(clock.now_ms(), bytes)
            .and_then(|()| self.budget.allow(shared, watch))
        {
            Ok(Permit::Check { .. }) => false,
            Ok(Permit::Stopped) => true,
            Err(problem) => {
                self.interrupted = Some(problem);
                true
            }
        }
    }
}

/// The rusqlite handler owns its captures, never a stack reference. Only the synchronous
/// callback of this connection and the code borrowing it here can use the status handle.
/// Even on an uninstallation failure, revoke the handle before returning the connection.
struct Counter<'a> {
    _connection: &'a Connection,
    samples: Arc<Samples>,
}

struct Samples {
    db: AtomicPtr<ffi::sqlite3>,
    page_size: u64,
}

impl Drop for Counter<'_> {
    fn drop(&mut self) {
        self.samples.db.store(ptr::null_mut(), Ordering::Release);
    }
}

impl<'a> Counter<'a> {
    fn open(connection: &'a Connection) -> Result<Self, Before> {
        // Read the page size before installing a callback. A genuine SQLite error here is
        // a query failure, not evidence of memory pressure.
        let bytes: i64 = connection
            .query_row("PRAGMA main.page_size", [], |row| row.get(0))
            .map_err(|error| Before::Sql { error, after: None })?;
        if !(512..=65_536).contains(&bytes) || !(bytes as u64).is_power_of_two() {
            return Err(Before::Pressure(unavailable(format!(
                "invalid SQLite page_size={bytes}"
            ))));
        }
        // SAFETY: the caller owns this dedicated read connection for the entire check.
        // It cannot be closed or moved while borrowed. Only this thread uses the handle.
        let db = unsafe { connection.handle() };
        Ok(Self {
            _connection: connection,
            samples: Arc::new(Samples {
                db: AtomicPtr::new(db),
                page_size: bytes as u64,
            }),
        })
    }
}

impl Samples {
    fn misses(&self, clock: &dyn LedgerScrubClock) -> Result<u64, Pressure> {
        if let Some(sample) = clock.whole_file_misses() {
            return sample.map_err(|error| {
                unavailable(io_detail("sqlite3_db_status64(CACHE_MISS)", &error))
            });
        }
        let mut current = 0;
        let mut high = 0;
        let db = self.db.load(Ordering::Acquire);
        if db.is_null() {
            return Err(unavailable("SQLite cache counter is no longer attached"));
        }
        // SAFETY: Counter borrows the connection for the entire synchronous check and
        // clears its handle before that borrow ends. There is no concurrent caller; for
        // CACHE_MISS with reset=0 SQLite only reads the pagers' counters. No SQL, reset,
        // or operation that mutates the connection is permitted in the progress callback.
        let rc = unsafe {
            ffi::sqlite3_db_status64(
                db,
                ffi::SQLITE_DBSTATUS_CACHE_MISS,
                &mut current,
                &mut high,
                0,
            )
        };
        if rc != ffi::SQLITE_OK {
            return Err(unavailable(format!(
                "sqlite3_db_status64(CACHE_MISS): rc={rc}"
            )));
        }
        u64::try_from(current)
            .map_err(|_| unavailable(format!("negative SQLite cache misses: {current}")))
    }

    fn delta(&self, clock: &dyn LedgerScrubClock, previous: &mut u64) -> Result<u128, Pressure> {
        let current = self.misses(clock)?;
        // The aggregate is 64 bits, but an underlying pager can still wrap.
        let pages = current.checked_sub(*previous).ok_or_else(|| {
            unavailable(format!(
                "SQLite cache misses moved backwards: previous={previous} current={current}"
            ))
        })?;
        *previous = current;
        Ok(u128::from(pages) * u128::from(self.page_size))
    }
}

struct Installed<'a> {
    connection: &'a Connection,
    uninstall: &'a mut Option<rusqlite::Error>,
}

impl Drop for Installed<'_> {
    fn drop(&mut self) {
        *self.uninstall = self
            .connection
            .progress_handler(0, None::<fn() -> bool>)
            .err();
    }
}

fn restore_detail(error: &io::Error) -> String {
    io_detail("SetThreadPriority(THREAD_MODE_BACKGROUND_END)", error)
}

#[cfg(windows)]
fn physical_memory() -> io::Result<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: a correctly sized writable structure lives through this call.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((status.ullTotalPhys, status.ullAvailPhys))
}

#[cfg(windows)]
fn background(begin: bool) -> io::Result<()> {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        THREAD_MODE_BACKGROUND_END,
    };
    let mode = if begin {
        THREAD_MODE_BACKGROUND_BEGIN
    } else {
        THREAD_MODE_BACKGROUND_END
    };
    // SAFETY: the pseudo-handle refers only to this calling thread and needs no close.
    if unsafe { SetThreadPriority(GetCurrentThread(), mode) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn background(_: bool) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Windows thread priority is unavailable",
    ))
}

/// Constructed only on a successful BEGIN; the same synchronous thread always leaves
/// background mode, including on unwind. A failed END is returned alongside the SQL result.
struct Background<'a>(&'a mut Option<io::Error>);

impl Drop for Background<'_> {
    fn drop(&mut self) {
        *self.0 = background(false).err();
    }
}
