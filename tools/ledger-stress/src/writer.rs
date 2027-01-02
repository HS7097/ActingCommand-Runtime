// SPDX-License-Identifier: AGPL-3.0-only

//! The ledger's writer on a marked copy, opened as the Runtime opens its own: the same open, the
//! same background check, the same copy of the write-ahead log, with the `ledger_observer` values of
//! the shipped defaults file. The check goes faster only by those keys
//! (`--set ledger_observer.scrub_rows_per_second=20000`), each within the range the configuration
//! gives it; nothing of the check is changed here.
//!
//! [`failure_plan`] follows `ledger_failure_plan` of `crates/runtime-host/src/host.rs`. The two are
//! no one function: only that crate knows both the ledger and the configuration, and this tool does
//! not link the Runtime's host. So **a change of one is a change of the other**, and the gate
//! `tests/gate/same_plan.rs` fails while they hand the writer different values. One thing differs: a
//! dump stays in the copy, never in the folder a Runtime falls back to.

use crate::copy_guard::MarkedCopy;
use crate::error::StressError;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{FactScalar, IdentifierIssuer};
use actingcommand_ledger::{
    GlobalLedger, LedgerCapturePolicy, LedgerFailurePlan, LedgerFailureSink, LedgerMaintenance,
    LedgerOpenTiming, LedgerOwnerReadLine, LedgerReadOverrun, LedgerScrubClock, LedgerScrubPolicy,
    LedgerScrubProgressPolicy, LedgerScrubStop, LedgerTableCheckLimits, LedgerWalPolicy,
    LedgerWritePolicy, WatermarkRatios,
};
use actingcommand_runtime_config::{
    ConfigCode, ConfigFailure, DefaultsFile, LedgerObserverConfig, find_row, ledger_observer,
    member, parse_value,
};
use actingcommand_runtime_database::{MaintenanceLimits, RuntimeDatabase};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The `ledger_observer` section of the shipped defaults file with `settings` in place of its
/// values, each a key of the section with a value of its type and range, checked whole as a start
/// checks it.
pub fn section(settings: &BTreeMap<String, Value>) -> Result<LedgerObserverConfig, StressError> {
    let (_, shipped) = DefaultsFile::shipped().map_err(|_| StressError::Defaults)?;
    let of_section = |key: &str| {
        key.strip_prefix(ledger_observer::SECTION)
            .is_some_and(|rest| rest.starts_with('.'))
    };
    let mut set = BTreeMap::new();
    for (key, value) in settings {
        let (row, _) = find_row(key)
            .filter(|_| of_section(key))
            .ok_or_else(|| ConfigFailure::new(ConfigCode::ConfigKeyUnknown, key.clone()))?;
        set.insert(key.as_str(), parse_value(row, key, value)?);
    }
    Ok(LedgerObserverConfig::parse(
        &|key: &str| -> Option<FactScalar> {
            set.get(key).cloned().or_else(|| {
                let (row, _) = find_row(key)?;
                parse_value(row, key, member(&shipped, key)?).ok()
            })
        },
    )?)
}

/// The Runtime's own clock of the background check: milliseconds since it was made, and waits that
/// end with the check's stop.
pub struct ProcessClock {
    origin: Instant,
}

impl ProcessClock {
    pub fn start() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl LedgerScrubClock for ProcessClock {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn wait_until(&self, due_ms: u64, stop: &LedgerScrubStop) {
        loop {
            let now = self.now_ms();
            if now >= due_ms || stop.wait_timeout(Duration::from_millis(due_ms - now)) {
                return;
            }
        }
    }
}

/// The check's clock, passed on as it is, with the table the check began to read last: the status
/// does not name it.
pub struct WatchedClock {
    clock: Arc<dyn LedgerScrubClock>,
    table: Mutex<Option<String>>,
}

impl WatchedClock {
    pub fn new(clock: Arc<dyn LedgerScrubClock>) -> Self {
        Self {
            clock,
            table: Mutex::new(None),
        }
    }

    pub fn table(&self) -> Option<String> {
        lock(&self.table).clone()
    }
}

impl LedgerScrubClock for WatchedClock {
    fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    fn now_unix_ms(&self) -> u64 {
        self.clock.now_unix_ms()
    }

    fn wait_until(&self, due_ms: u64, stop: &LedgerScrubStop) {
        self.clock.wait_until(due_ms, stop);
    }

    fn wake(&self) {
        self.clock.wake();
    }

    /// A chunk of records: the tables of the pass before are done with.
    fn chunk_read(&self) {
        *lock(&self.table) = None;
        self.clock.chunk_read();
    }

    fn whole_file_check_table(&self, table: &str) {
        *lock(&self.table) = Some(table.to_owned());
        self.clock.whole_file_check_table(table);
    }

    fn whole_file_check_step(&self) {
        self.clock.whole_file_check_step();
    }

    fn whole_file_memory(&self) -> Option<std::io::Result<(u64, u64)>> {
        self.clock.whole_file_memory()
    }

    fn whole_file_misses(&self) -> Option<std::io::Result<u64>> {
        self.clock.whole_file_misses()
    }

    fn ended(&self) {
        self.clock.ended();
    }

    fn shared_connection(&self) {
        self.clock.shared_connection();
    }
}

/// What the writer says of a write it tried again, of itself being stuck, of its stop, and of an open
/// that reads every owner record of the history.
#[derive(Default)]
pub struct WriterSaid {
    lines: Mutex<Vec<(Option<Outcome>, String)>>,
}

impl WriterSaid {
    pub fn take(&self) -> Vec<(Option<Outcome>, String)> {
        std::mem::take(&mut lock(&self.lines))
    }

    fn say(&self, outcome: Option<&Outcome>, text: impl Into<String>) {
        lock(&self.lines).push((outcome.cloned(), text.into()));
    }
}

impl LedgerFailureSink for WriterSaid {
    fn write_retried(&self, outcome: &Outcome) {
        self.say(Some(outcome), "a write was tried again");
    }

    fn stalled(&self, outcome: &Outcome) {
        self.say(Some(outcome), "the writer is stuck");
    }

    fn stop(&self, outcome: &Outcome) {
        self.say(Some(outcome), "the writer stopped");
    }
}

/// The clocks and the listener one writer gets.
#[derive(Clone)]
pub struct WriterParts {
    pub scrub_clock: Arc<WatchedClock>,
    /// The clock of the log's background copy; the process's unless a test drives its own.
    pub log_clock: Option<Arc<dyn LedgerScrubClock>>,
    pub said: Arc<WriterSaid>,
}

/// Opens the writer of `copy`, which is looked at again once the ledger's lock is held.
pub fn open(
    copy: &MarkedCopy,
    section: &LedgerObserverConfig,
    parts: &WriterParts,
    now_unix_ms: u64,
) -> Result<GlobalLedger, StressError> {
    let limits = MaintenanceLimits {
        timeout_seconds: section.open_timeout_ms.div_ceil(1_000),
        ..MaintenanceLimits::default()
    };
    let maintenance = LedgerMaintenance::acquire(copy.root(), false, limits, limits.deadline()?)?;
    copy.check_again().map_err(StressError::RefusedAtTheLock)?;
    let database = Arc::new(RuntimeDatabase::open_existing_for_start(copy.root())?);
    if !maintenance.formal_ready(&database)? {
        return Err(StressError::NotFormal);
    }
    let plan = failure_plan(copy, section, parts, now_unix_ms)?;
    let owner = format!("ledger-stress-{}-{now_unix_ms}", std::process::id());
    let ledger = maintenance.open_writer_timed(
        database,
        owner,
        Some(plan),
        &mut LedgerOpenTiming::default(),
    )?;
    // As a start's reads: a writer still busy with its open makes the answer late, not failed.
    let waiver = ledger.waive_reply_limit();
    let pending = ledger.retention_candidates(None)?.recovery_pending;
    drop(waiver);
    if pending {
        ledger.close()?;
        return Err(StressError::RemovalPending);
    }
    Ok(ledger)
}

/// What the ledger's background check of a table may use, as `table_check_limits` of the host hands
/// it: from `ledger_observer.scrub_table_check_*`.
fn table_check_limits(section: &LedgerObserverConfig) -> LedgerTableCheckLimits {
    LedgerTableCheckLimits {
        bytes_per_second: section.scrub_table_check_bytes_per_second,
        burst_bytes: section.scrub_table_check_burst_bytes,
        memory_yield_milli: section.scrub_table_check_memory_yield_milli,
        memory_yield_min_bytes: section.scrub_table_check_memory_yield_min_bytes,
        memory_yield_max_bytes: section.scrub_table_check_memory_yield_max_bytes,
        memory_resume_milli: section.scrub_table_check_memory_resume_milli,
    }
}

/// What the Runtime hands its writer: change `ledger_failure_plan` of the host with it (above).
fn failure_plan(
    copy: &MarkedCopy,
    section: &LedgerObserverConfig,
    parts: &WriterParts,
    now_unix_ms: u64,
) -> Result<LedgerFailurePlan, StressError> {
    let count = |value: u64| usize::try_from(value).unwrap_or(usize::MAX);
    let steps = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
    let policy = LedgerWritePolicy::new(
        section.write_attempts,
        section.write_retry_backoff_ms.clone(),
        section.flush_attempt_stall_ms,
        section.health_probe_interval_ms,
        section.dump_max_bytes,
    )?;
    let wal = LedgerWalPolicy::new(
        section.wal_checkpoint_interval_ms,
        section.wal_limit_bytes,
        section.wal_over_limit_ms,
    )?
    .with_check_limit_bytes(section.scrub_whole_file_check_wal_limit_bytes)?
    .with_growth_window_ms(section.scrub_table_check_estimate_window_ms);
    let wal = match &parts.log_clock {
        Some(clock) => wal.with_clock(Arc::clone(clock)),
        None => wal,
    };
    let scrub = LedgerScrubPolicy::new(
        section.scrub_rows_per_second,
        count(section.scrub_chunk_rows),
        section.scrub_pass_interval_ms,
    )?
    .with_whole_file_check_interval_ms(section.scrub_whole_file_check_interval_ms)?
    .with_table_check_limits(table_check_limits(section))?
    .with_deferrals_warn(section.scrub_table_check_deferrals_warn)?
    .with_wal_checkpoint(wal)
    .with_progress(LedgerScrubProgressPolicy::new(
        section.scrub_progress_interval_ms,
        section.scrub_overdue_days,
    )?)
    .with_clock(Arc::clone(&parts.scrub_clock) as Arc<dyn LedgerScrubClock>);
    let epoch = *IdentifierIssuer::new()?.mint_owner_epoch()?.transport();
    let said = Arc::clone(&parts.said);
    let said_late = Arc::clone(&parts.said);
    Ok(
        LedgerFailurePlan::new(policy, copy.root(), None, epoch, now_unix_ms)
            .with_sink(Arc::clone(&parts.said) as Arc<dyn LedgerFailureSink>)
            .with_owner_read_report(Arc::new(move |read: &LedgerOwnerReadLine| {
                said.say(None, format!("ledger_open {}", read.line()));
            }))
            .with_read_overrun_report(Arc::new(move |overrun: &LedgerReadOverrun| {
                let (read_ms, budget_ms) = (overrun.elapsed_ms, overrun.budget_ms);
                said_late.say(
                    None,
                    format!("tagged_state going_on read_ms={read_ms} read_budget_ms={budget_ms}"),
                );
            }))
            .with_read_budget(Duration::from_millis(section.read_budget_ms))
            .with_close_timeout(Duration::from_millis(section.close_timeout_ms))
            .with_reply_timeout(Duration::from_millis(section.writer_reply_timeout_ms))
            .with_history_page_rows(count(section.history_page_rows))
            .with_open_verify_tail_records(count(section.open_verify_tail_records))
            .with_read_check_vm_steps(steps(section.read_check_vm_steps))
            .with_history_scan_rows(count(section.history_scan_rows))
            .with_scrub(scrub)
            .with_capture_policy(LedgerCapturePolicy {
                buffer_bytes: section.buffer_bytes,
                buffer_records: section.buffer_records,
                ratios: WatermarkRatios {
                    tier1: section.tiers.tier1_ratio,
                    tier2: section.tiers.tier2_ratio,
                    tier3: section.tiers.tier3_ratio,
                    hysteresis: section.tiers.hysteresis_ratio,
                },
                spill_batch_bytes: section.spill_batch_bytes,
                flush_batch_records: section.flush_batch_records,
                flush_batch_records_busy: section.flush_batch_records_busy,
                request_index_records: section.request_index_records,
                workbench_patterns: section.tag_workbench_patterns.clone(),
            }),
    )
}
