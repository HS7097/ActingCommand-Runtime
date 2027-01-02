// SPDX-License-Identifier: AGPL-3.0-only

//! LN-9 (#422, LEAN-L model §6; Alice's ruling 57): the paced background scrub of the Runtime's
//! writer. Since LN-8 a start verifies the authenticated head and the tail only, so damage in an
//! old row that nobody reads is found here, within one pass (about 40 minutes on the production
//! ledger).
//!
//! - **Its own connection.** Each pass opens a read-only connection of its own
//!   (`RuntimeDatabase::read_snapshot_connection`). It never takes the shared connection the
//!   writer commits on, and in WAL mode a reader never blocks a commit, so the writer's flush does
//!   not wait for it.
//! - **Chunked transactions.** In one read transaction the pass authenticates the keyed meta row
//!   (the head and the head hash it walks to) and checks `MAX(sequence)` against the head. It then
//!   reads the rows `1..=head` in chunks of `ledger_observer.scrub_chunk_rows`, each chunk in a
//!   read transaction of its own, so no snapshot is held from one chunk to the next. Every row is
//!   authenticated on its own as a history read authenticates it (`RowReader`: decode, stored
//!   sequence, hash, keyed tag, predecessor link, link and artifact rows; event ids unique within
//!   a chunk, across chunks by the `event_id` unique index), chained to the row before it across
//!   chunks by its computed hash; the last row's hash is the meta row's head hash.
//! - **The whole-file check** (since 0.12.193; the production stop of 2026-12-27) has a pace of its
//!   own: it runs on the pass's connection at the end of the first pass that ends at least
//!   `ledger_observer.scrub_whole_file_check_interval_ms` after the writer opened, and after the
//!   one before it started. Since 0.12.200 it reads the file table by table, each table with its
//!   indexes in one `PRAGMA quick_check(<table>)`: until then the whole file was one statement that
//!   held one read snapshot to its end, 41 minutes on the production file, while the write-ahead log
//!   grew. The snapshot now ends with each table, and the next table begins once the log is copied
//!   back ([`wait_for_log`]). A table found sound is not read again in its round, over restarts
//!   either. The tables' own table is one of them and brings the list of the free pages with it.
//!   Three things are not found: a page that two tables use, a page in the list of the free pages
//!   that a table uses all the same, and a page that nothing uses.
//! - **The read budget** estimates the bytes read by the check from page cache misses on this
//!   connection, not from VM steps. It is shared across tables. Low memory or an unavailable
//!   budget ends this attempt, leaving unfinished tables in place until a later pass.
//! - **The estimate** ([`forecast`], since 0.12.205, off by default): before a table is read, whether
//!   the log stays within its limit (below) until the table is. One for which it does not is not
//!   begun, which is said as `ledger_check_table_not_begun` (info) with what was estimated; the others
//!   are read, and that one is estimated again at the end of the next pass. Only a check corrects an
//!   estimate, so a table that was not begun for it as often in a row as the warning below waits for is
//!   begun in its next turn whatever is estimated, within the log's limit as ever. An estimate that
//!   fails is `ledger_check_estimate_failed` (warning), and its table is begun as without one.
//! - **A table put off again and again** (since 0.12.205), for the log, for a resource or not begun, is
//!   `ledger_check_table_deferred` (warning) at each `ledger_observer.scrub_table_check_deferrals_warn`
//!   times in a row, over restarts, until it is found sound.
//! - **The log's limit** while a table is read is
//!   `ledger_observer.scrub_whole_file_check_wal_limit_bytes`. A log past
//!   `ledger_observer.wal_limit_bytes` within it is said once for the table, as
//!   `ledger_check_progress` (info). One past it ends the table's statement: it found nothing then,
//!   which is said as `ledger_whole_file_check_stopped` (info). The check goes on with the other
//!   tables, and that one is read again at the end of the next pass.
//! - **From one open to the next** (since 0.12.196, [`progress`]). A scrub whose policy says so
//!   ([`LedgerScrubPolicy::with_progress`], the Runtime's) records in the ledger how far it is. The
//!   next open goes on after the last row the pass had authenticated, once that row is read and
//!   authenticated again, and counts the whole-file check's interval from the end of the latest
//!   one that found the file sound; no check begins in the first ten minutes of an open. A scrub
//!   without it starts each open at the first row and counts from the open.
//! - **The pace.** A chunk starts no earlier than the previous chunk's start plus that chunk's rows
//!   at `ledger_observer.scrub_rows_per_second`. The rate in effect is read after each chunk (the
//!   key is settable), so the rows read since a pass began never exceed the rate by more than one
//!   chunk. A pass starts at most once every `ledger_observer.scrub_pass_interval_ms`, the first
//!   when the writer opens.
//! - **The frame index** (#422 LN-7c R). For every row it authenticates inside the extent of
//!   `ledger_frame_refs` (read with the head), a chunk compares the record's frame index rows with
//!   the ones its payload gives (`frame_refs::frame_refs`), in the chunk's read transaction. The
//!   table is derived, so what the scrub finds there never stops the Runtime: a difference, or an
//!   extent it cannot read, is a non-fatal finding (`ledger_index_mismatch` of
//!   `verify_ledger_frame_refs`, [`ScrubThread::frame_refs_finding`]). The scrub marks the extent
//!   untrusted (`frame_refs::mark_untrusted`, one statement on the shared connection, the only one
//!   the scrub writes with itself: the records of its progress go through the capture queue), stops
//!   checking the index for the rest of the pass and goes on with the chain; the next writer open
//!   rebuilds the index by its backfill.
//! - **The run index** (Workflow #468 S2b, `contracts/ledger-observer.md` §11.9). In the same read
//!   transaction, after a chunk authenticated its records, the chunk reads the head and the extent
//!   of `ledger_run_facts` (the batches and the run index's fill move it all the time, so it is
//!   read anew in each chunk) and compares the rows of the records inside it with the ones
//!   `run_facts::run_fact`, the writer's own derivation, gives them (`run_facts::check_chunk`).
//!   Records outside the extent are not compared. A difference, or an extent it cannot read or
//!   trust, is a non-fatal finding (`ledger_index_mismatch` of `verify_ledger_run_facts`, its
//!   sequence, `after_sequence=` and `phase=scrub` in its detail), handed with a reset to the run
//!   index's fill (`RunFactsShared::scrub_found`): the finding goes to actingd with the fill's
//!   reports, and the fill resets and rebuilds the index (not after a read of the database that
//!   failed, `ledger_sqlite_failed`: the next pass checks again). The scrub writes nothing to the
//!   run index and never waits for the writer's shared connection for it while it holds its read
//!   transaction. It stops checking the run index for the rest of the pass (one finding a pass at
//!   most) and goes on with the chain.
//! - **Reclaimed records** (Workflow #285 R2, `contracts/ledger-observer.md` §11.12). A sequence
//!   without its row is `sequence_discontinuity` unless the ledger records it as reclaimed, and one
//!   recorded so whose row is there is `ledger_index_mismatch`. A row of that record the pass cannot
//!   trust is `ledger_reclaimed_segment_unreadable` (warning), once a pass, and no finding.
//! - **A finding** is the failure a full verification (`ledger-maintenance verify --full`, and the open
//!   before LN-8) gives for the same damage, with its code and operation (`ledger_record_mismatch`,
//!   `ledger_index_mismatch`, `sequence_discontinuity`, `ledger_meta_mismatch`, ...;
//!   `state_database_corrupt` from `quick_check`), and `phase=scrub` in its detail. The scrub
//!   stops at it; the host reads it (`GlobalLedger::scrub_finding`) and latches it as a Global
//!   failure. Every other failure of the scrub (its connection, a statement, a panic) is reported
//!   the same way: a scrub that cannot check fails loud.
//! - **The stop.** The close raises the stop, ends the scrub's wait and interrupts its statement in
//!   progress, so it is delayed by one chunk at most.
//!
//! Nothing the scrub keeps grows with the ledger: its position is the last row it read and that
//! row's hash.

mod budget;
mod forecast;
mod progress;

pub use budget::LedgerTableCheckLimits;
pub use progress::LedgerScrubProgressPolicy;

use budget::{Before, Budget, HookFailure, Pressure};
use forecast::{Forecast, Forecasts, Judged};
use progress::{Deferrals, Progress, Turn};

use super::reclaimed::UnreadableSegment;
use super::run_facts::{self, DerivedFact, RunFactsShared};
use super::wal_checkpoint::{LedgerStorageReport, LedgerWalPolicy, WalOverLimit, WalShared};
use super::{
    RowReader, append_detail, authenticated_head, decode, failure, frame_refs, read_rows,
    refuse_unsupported_format, sql_error, views,
};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::fact::{LedgerEventMetadata, LedgerEventRead};
use crate::global::capture::{self, CaptureQueue};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::outcome::{Category, Outcome};
use actingcommand_contract::{LedgerCheckPhase, LedgerCheckStatus};
use actingcommand_runtime_database::{RuntimeDatabase, RuntimeDatabaseError};
use rusqlite::{Connection, InterruptHandle, TransactionBehavior, types::Value as SqlValue};
use std::ffi::c_int;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The largest `ledger_observer.scrub_rows_per_second`.
const MAX_ROWS_PER_SECOND: u64 = 100_000;
/// The largest `ledger_observer.scrub_chunk_rows`.
const MAX_CHUNK_ROWS: usize = 4_096;
/// The whole-file check's interval of a policy that names none, the default of
/// `ledger_observer.scrub_whole_file_check_interval_ms`: a day.
const DEFAULT_WHOLE_FILE_CHECK_INTERVAL_MS: u64 = 86_400_000;
/// Maximum progress-handler interval for stop, log and budget checks. SQLite VM steps
/// are not a byte count; some page reads occur between calls to the handler.
const WHOLE_FILE_CHECK_STEPS: c_int = 1_000;
/// How often in a row a table is put off before that is said, of a policy that names none, the
/// default of `ledger_observer.scrub_table_check_deferrals_warn`.
const DEFAULT_DEFERRALS_WARN: u64 = 3;
/// A long pass may have used its entire start interval. A resource refusal must not then
/// send the next pass straight back into the same table.
const RESOURCE_RETRY_MS: u64 = 60_000;

/// LN-9: the scrub of the Runtime's writer (`ledger_observer.scrub_rows_per_second`,
/// `scrub_chunk_rows`, `scrub_pass_interval_ms`) and the clock it is paced on. Since 0.12.193 also
/// the whole-file check's own interval, and the background copy of the write-ahead log of the same
/// writer (`wal_checkpoint.rs`), whose limit the whole-file check keeps.
#[derive(Clone)]
pub struct LedgerScrubPolicy {
    rows_per_second: u64,
    chunk_rows: usize,
    pass_interval_ms: u64,
    whole_file_check_interval_ms: u64,
    table_check: LedgerTableCheckLimits,
    deferrals_warn: u64,
    wal: Option<LedgerWalPolicy>,
    progress: Option<LedgerScrubProgressPolicy>,
    clock: Arc<dyn LedgerScrubClock>,
}

impl fmt::Debug for LedgerScrubPolicy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LedgerScrubPolicy")
            .field("rows_per_second", &self.rows_per_second)
            .field("chunk_rows", &self.chunk_rows)
            .field("pass_interval_ms", &self.pass_interval_ms)
            .field(
                "whole_file_check_interval_ms",
                &self.whole_file_check_interval_ms,
            )
            .field("table_check", &self.table_check)
            .field("deferrals_warn", &self.deferrals_warn)
            .field("wal", &self.wal)
            .field("progress", &self.progress)
            .finish()
    }
}

impl LedgerScrubPolicy {
    /// `rows_per_second` within `1..=100000`, `chunk_rows` within `1..=4096` and
    /// `pass_interval_ms` at least 1, paced on the process's monotonic clock; any other value is
    /// `invalid_ledger_config`.
    pub fn new(
        rows_per_second: u64,
        chunk_rows: usize,
        pass_interval_ms: u64,
    ) -> GlobalLedgerResult<Self> {
        if !valid_rate(rows_per_second)
            || !(1..=MAX_CHUNK_ROWS).contains(&chunk_rows)
            || pass_interval_ms == 0
        {
            return Err(invalid_config());
        }
        Ok(Self {
            rows_per_second,
            chunk_rows,
            pass_interval_ms,
            whole_file_check_interval_ms: DEFAULT_WHOLE_FILE_CHECK_INTERVAL_MS,
            table_check: LedgerTableCheckLimits::default(),
            deferrals_warn: DEFAULT_DEFERRALS_WARN,
            wal: None,
            progress: None,
            clock: Arc::new(ProcessScrubClock {
                origin: Instant::now(),
            }),
        })
    }

    /// The least time between the starts of two whole-file checks, and before the first
    /// (`ledger_observer.scrub_whole_file_check_interval_ms`; a day unless set), at least 1; a 0 is
    /// `invalid_ledger_config`.
    pub fn with_whole_file_check_interval_ms(
        mut self,
        interval_ms: u64,
    ) -> GlobalLedgerResult<Self> {
        if interval_ms == 0 {
            return Err(invalid_config());
        }
        self.whole_file_check_interval_ms = interval_ms;
        Ok(self)
    }

    /// Since 0.12.205: how fast the check of a table reads and when low memory makes it yield
    /// (`ledger_observer.scrub_table_check_*`); limits no check can go on within are
    /// `invalid_ledger_config`.
    pub fn with_table_check_limits(
        mut self,
        limits: LedgerTableCheckLimits,
    ) -> GlobalLedgerResult<Self> {
        if !limits.hold_together() {
            return Err(invalid_config());
        }
        self.table_check = limits;
        Ok(self)
    }

    /// Since 0.12.205: a table put off or not begun this often in a row is said
    /// (`ledger_observer.scrub_table_check_deferrals_warn`), and again each time as often once more;
    /// and one not begun this often in a row for its estimate is begun in its next turn. At least 2,
    /// for it is not said each time. Any less is `invalid_ledger_config`.
    pub fn with_deferrals_warn(mut self, times: u64) -> GlobalLedgerResult<Self> {
        if times < 2 {
            return Err(invalid_config());
        }
        self.deferrals_warn = times;
        Ok(self)
    }

    /// The writer copies its write-ahead log back in the background (`wal_checkpoint.rs`); without
    /// it its commits copy the log, as SQLite does by default, and the whole-file check runs to its
    /// end.
    pub fn with_wal_checkpoint(mut self, wal: LedgerWalPolicy) -> Self {
        self.wal = Some(wal);
        self
    }

    /// Since 0.12.196: the scrub records in the ledger how far it is, goes on from there at the
    /// next open and says a round that is missing for too long.
    pub fn with_progress(mut self, progress: LedgerScrubProgressPolicy) -> Self {
        self.progress = Some(progress);
        self
    }

    pub(in crate::global) fn wal_checkpoint(&self) -> Option<&LedgerWalPolicy> {
        self.wal.as_ref()
    }

    /// The clock the scrub is paced on (a test drives its own).
    pub fn with_clock(mut self, clock: Arc<dyn LedgerScrubClock>) -> Self {
        self.clock = clock;
        self
    }

    /// Workflow #468 S2a: the rate the run index's background fill starts at
    /// (`scrub_rows_per_second`).
    pub(super) fn rows_per_second(&self) -> u64 {
        self.rows_per_second
    }

    /// Workflow #468 S2a: the longest wait of the run index's fill before it tries a failed page
    /// again (`scrub_pass_interval_ms`).
    pub(super) fn pass_interval_ms(&self) -> u64 {
        self.pass_interval_ms
    }
}

/// Workflow #468 S2a: a clock of the process for another paced thread of the writer (the run
/// index's fill), its own milliseconds since now.
pub(super) fn process_clock() -> Arc<dyn LedgerScrubClock> {
    Arc::new(ProcessScrubClock {
        origin: Instant::now(),
    })
}

/// LN-9: the scrub's time in milliseconds and its waits. The Runtime's is the process's monotonic
/// clock; a test drives its own (`SteppingScrubClock`, test hooks). One scrub per clock.
pub trait LedgerScrubClock: Send + Sync {
    /// Now, in milliseconds.
    fn now_ms(&self) -> u64;
    /// Since 0.12.196: now, in milliseconds since the Unix epoch: the time the scrub records, which
    /// the next open reads.
    fn now_unix_ms(&self) -> u64 {
        capture::now_unix_ms()
    }
    /// Waits until `due_ms`, or less once `stop` is raised.
    fn wait_until(&self, due_ms: u64, stop: &LedgerScrubStop);
    /// The scrub's stop was raised: a wait that does not watch the stop ends now.
    fn wake(&self) {}
    /// Called inside each chunk's read transaction, after its rows were read.
    fn chunk_read(&self) {}
    /// Since 0.12.200: the whole-file check is about to read `table`.
    fn whole_file_check_table(&self, _table: &str) {}
    /// Called inside the whole-file check's statement of a table, before each of its looks at its
    /// stop and at the log's length.
    fn whole_file_check_step(&self) {}
    /// Test clocks may supply total and available physical bytes instead of the system's.
    fn whole_file_memory(&self) -> Option<std::io::Result<(u64, u64)>> {
        None
    }
    /// Test clocks may supply the connection's cumulative page cache misses.
    fn whole_file_misses(&self) -> Option<std::io::Result<u64>> {
        None
    }
    /// Called once, when the scrub's thread ends.
    fn ended(&self) {}
    /// Workflow #468 S2a: the run index's fill is about to take the writer's shared connection,
    /// which it waits for behind a batch in progress.
    fn shared_connection(&self) {}
}

/// LN-9: the stop of one scrub, which the ledger's close raises.
pub struct LedgerScrubStop {
    raised: Mutex<bool>,
    changed: Condvar,
}

impl LedgerScrubStop {
    pub(super) fn new() -> Self {
        Self {
            raised: Mutex::new(false),
            changed: Condvar::new(),
        }
    }

    pub(super) fn raise(&self) {
        *lock(&self.raised) = true;
        self.changed.notify_all();
    }

    /// Whether the stop is raised.
    pub fn is_raised(&self) -> bool {
        *lock(&self.raised)
    }

    /// Waits at most `timeout` for the stop; whether it is raised.
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let raised = lock(&self.raised);
        let (raised, _) = self
            .changed
            .wait_timeout_while(raised, timeout, |raised| !*raised)
            .unwrap_or_else(PoisonError::into_inner);
        *raised
    }
}

/// The Runtime's scrub clock: milliseconds since the policy was made.
struct ProcessScrubClock {
    origin: Instant,
}

impl LedgerScrubClock for ProcessScrubClock {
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

/// A finding stays readable. Only a poll returning that finding acknowledges it;
/// the last poll before shutdown may have seen nothing.
#[derive(Default)]
struct ScrubFinding {
    failure: Option<GlobalLedgerError>,
    delivered: bool,
}

/// What the scrub thread and the ledger share.
struct ScrubShared {
    stop: LedgerScrubStop,
    /// `ledger_observer.scrub_rows_per_second` in effect.
    rows_per_second: AtomicU64,
    finding: Mutex<ScrubFinding>,
    /// #422 LN-7c R: the first non-fatal finding of the derived frame index.
    frame_refs_finding: Mutex<Option<GlobalLedgerError>>,
    /// Workflow #468 S2b: the run index's fill, which takes the scrub's findings about the run
    /// index and resets it.
    run_facts: Option<Arc<RunFactsShared>>,
    /// `ledger_observer.scrub_whole_file_check_interval_ms`.
    whole_file_check_interval_ms: u64,
    /// Since 0.12.205: `ledger_observer.scrub_table_check_*`.
    table_check: LedgerTableCheckLimits,
    deferrals_warn: u64,
    /// The write-ahead log's length and limit, which the whole-file check watches; `None` for a
    /// writer that copies its log at its commits.
    wal: Option<Arc<WalShared>>,
    /// The tables whose whole-file check gave its snapshot back, and since 0.12.196 where the scrub
    /// stood at the open, its rounds and a round missing for too long, for actingd; since 0.12.200
    /// also each table found sound.
    reports: Mutex<Vec<LedgerStorageReport>>,
    /// Since 0.12.196: whether the scrub records its progress, through the capture queue, and how
    /// far it is now, for the Runtime's status (`None` until its thread has read the ledger's head).
    progress: Option<LedgerScrubProgressPolicy>,
    queue: Arc<CaptureQueue>,
    status: Mutex<Option<LedgerCheckStatus>>,
    /// The interrupt of the pass's connection while a pass runs.
    interrupt: Mutex<Option<InterruptHandle>>,
    clock: Arc<dyn LedgerScrubClock>,
}

impl ScrubShared {
    /// When what follows `rows` rows read from `started_ms` on may be read, at the rate in effect.
    fn next_rows_due(&self, started_ms: u64, rows: u64) -> u64 {
        let rows_per_second = self.rows_per_second.load(Ordering::Relaxed).max(1);
        started_ms.saturating_add(rows.saturating_mul(1_000).div_ceil(rows_per_second))
    }
}

/// LN-9: the scrub's thread, which starts and stops with the Runtime's writer (`global.rs`).
pub(in crate::global) struct ScrubThread {
    shared: Arc<ScrubShared>,
    thread: JoinHandle<()>,
}

impl ScrubThread {
    /// Workflow #468 S2b: `run_facts` is the writer's run index fill, which takes what the scrub
    /// finds wrong with the run index. `wal` is what the writer's background copy of its log shares,
    /// `queue` the writer's capture queue, which takes the records of the scrub's progress.
    pub(in crate::global) fn start(
        database: Arc<RuntimeDatabase>,
        policy: LedgerScrubPolicy,
        run_facts: Option<Arc<RunFactsShared>>,
        wal: Option<Arc<WalShared>>,
        queue: Arc<CaptureQueue>,
    ) -> GlobalLedgerResult<Self> {
        let shared = Arc::new(ScrubShared {
            stop: LedgerScrubStop::new(),
            rows_per_second: AtomicU64::new(policy.rows_per_second),
            finding: Mutex::default(),
            frame_refs_finding: Mutex::new(None),
            run_facts,
            whole_file_check_interval_ms: policy.whole_file_check_interval_ms,
            table_check: policy.table_check,
            deferrals_warn: policy.deferrals_warn,
            wal,
            reports: Mutex::new(Vec::new()),
            progress: policy.progress,
            queue,
            status: Mutex::new(None),
            interrupt: Mutex::new(None),
            clock: policy.clock,
        });
        let scrub = Arc::clone(&shared);
        let (chunk_rows, pass_interval_ms) = (policy.chunk_rows, policy.pass_interval_ms);
        let thread = thread::Builder::new()
            .name("actingcommand-ledger-scrub".to_string())
            .spawn(move || run(&scrub, &database, chunk_rows, pass_interval_ms))
            .map_err(|error| {
                GlobalLedgerError::io(
                    LedgerCode::WriterSpawnFailed.code(),
                    LedgerLocation::LedgerScrub.location(),
                    &error,
                )
            })?;
        Ok(Self { shared, thread })
    }

    /// What the scrub found, once it found it.
    pub(in crate::global) fn finding(&self) -> Option<GlobalLedgerError> {
        let mut finding = lock(&self.shared.finding);
        let failure = finding.failure.clone()?;
        finding.delivered = true;
        Some(failure)
    }

    /// #422 LN-7c R: the first thing the scrub found wrong with the derived frame index, once it
    /// found it: non-fatal, the extent marked untrusted.
    pub(in crate::global) fn frame_refs_finding(&self) -> Option<GlobalLedgerError> {
        lock(&self.shared.frame_refs_finding).clone()
    }

    /// Since 0.12.196: how far the scrub is; `None` for one that keeps no progress, and until its
    /// thread has read the ledger's head. While it looks for where the one before this open stood, its
    /// phase says that.
    pub(in crate::global) fn status(&self) -> Option<LedgerCheckStatus> {
        *lock(&self.shared.status)
    }

    /// The whole-file checks that gave their snapshot back since the previous call, and what the
    /// scrub said of its progress, oldest first.
    pub(in crate::global) fn take_reports(&self) -> Vec<LedgerStorageReport> {
        std::mem::take(&mut lock(&self.shared.reports))
    }

    /// The rate from the next chunk on.
    pub(in crate::global) fn set_rows_per_second(&self, rows_per_second: u64) {
        self.shared
            .rows_per_second
            .store(rows_per_second, Ordering::Relaxed);
    }

    /// Raises the stop, ends the wait, interrupts the statement in progress and joins the thread.
    pub(in crate::global) fn finish(
        self,
        reports: &mut Vec<LedgerStorageReport>,
    ) -> GlobalLedgerResult<()> {
        self.shared.stop.raise();
        self.shared.clock.wake();
        if let Some(interrupt) = lock(&self.shared.interrupt).as_ref() {
            interrupt.interrupt();
        }
        let joined = self.thread.join();
        // Include warnings from the last statement's cleanup, even if the host polled
        // just before the stop. Reports it already took are no longer in the queue.
        reports.extend(
            std::mem::take(&mut *lock(&self.shared.reports))
                .into_iter()
                .filter(|report| report.outcome.category() == Category::Warning),
        );
        let panic = joined.err().map(|_| {
            GlobalLedgerError::fatal(
                LedgerCode::WriterPanicked.code(),
                LedgerLocation::LedgerScrub.location(),
            )
        });
        let mut finding = lock(&self.shared.finding);
        if let Some(failure) = finding.failure.take() {
            // ScrubEnd may already have published the panic that join reports.
            // A distinct panic on the way out must not erase a real finding.
            if !finding.delivered {
                return Err(match panic {
                    Some(other) if other != failure => failure.with_close_result(Err(other)),
                    _ => failure,
                });
            }
            if panic.as_ref() == Some(&failure) {
                return Ok(());
            }
        }
        panic.map_or(Ok(()), Err)
    }
}

/// Whether `rows_per_second` is a rate the scrub takes (`1..=100000`).
pub(in crate::global) fn valid_rate(rows_per_second: u64) -> bool {
    (1..=MAX_ROWS_PER_SECOND).contains(&rows_per_second)
}

pub(in crate::global) fn invalid_config() -> GlobalLedgerError {
    GlobalLedgerError::fatal(
        LedgerCode::InvalidLedgerConfig.code(),
        LedgerLocation::LedgerScrub.location(),
    )
}

/// The thread: passes until the stop or a finding. The structural check classifies its own
/// interrupts before handing any actual failure to the host.
fn run(shared: &Arc<ScrubShared>, database: &RuntimeDatabase, chunk_rows: usize, interval_ms: u64) {
    let end = ScrubEnd(shared);
    if let Err(failure) = passes(shared, database, chunk_rows, interval_ms) {
        end.found(failure);
    }
}

/// The end of the scrub's thread, also when the thread unwinds from a panic: the panic is the
/// finding `writer_panicked` (of `ledger_scrub`), and the clock learns that the thread ended.
struct ScrubEnd<'a>(&'a ScrubShared);

impl ScrubEnd<'_> {
    /// `failure` is the finding unless the stop was raised before it.
    fn found(&self, failure: GlobalLedgerError) {
        if !self.0.stop.is_raised() {
            lock(&self.0.finding).failure.get_or_insert(failure);
        }
    }
}

impl Drop for ScrubEnd<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.found(GlobalLedgerError::fatal(
                LedgerCode::WriterPanicked.code(),
                LedgerLocation::LedgerScrub.location(),
            ));
        }
        self.0.clock.ended();
    }
}

fn passes(
    shared: &Arc<ScrubShared>,
    database: &RuntimeDatabase,
    chunk_rows: usize,
    interval_ms: u64,
) -> GlobalLedgerResult<()> {
    let clock = &*shared.clock;
    let opened = clock.now_ms();
    let mut due = opened;
    let mut progress = match shared.progress {
        Some(policy) => Progress::open(shared, database, policy)?,
        None => None,
    };
    let mut whole_file = WholeFileCheck {
        due: progress.as_ref().map_or_else(
            || due.saturating_add(shared.whole_file_check_interval_ms),
            |progress| progress.whole_file_check_due(shared),
        ),
        left: progress
            .as_ref()
            .map_or_else(Vec::new, Progress::tables_left),
        deferrals: progress
            .as_ref()
            .map_or_else(Deferrals::default, Progress::deferrals),
        long_log_said: Vec::new(),
        failed_estimate_said: Vec::new(),
        budget: Budget::new(shared.table_check),
        forecasts: Forecasts::default(),
    };
    loop {
        wait_for_pass(shared, progress.as_mut(), due);
        if shared.stop.is_raised() {
            return Ok(());
        }
        let started = clock.now_ms();
        let mut connection = database
            .read_snapshot_connection(LedgerLocation::LedgerScrub.location())
            .map_err(|error| in_scrub(error.into()))?;
        *lock(&shared.interrupt) = Some(connection.get_interrupt_handle());
        let walked = walk(
            shared,
            database,
            &mut connection,
            chunk_rows,
            progress.as_mut(),
        )
        .and_then(|()| {
            let check_due = clock.now_ms() >= whole_file.due;
            if let Some(progress) = &mut progress
                && !shared.stop.is_raised()
            {
                progress.pass_ended(shared, opened, check_due);
            }
            if !check_due {
                return Ok(());
            }
            whole_file_check(shared, &connection, &mut whole_file, progress.as_mut()).inspect_err(
                |failure| {
                    // A stop can interrupt the statement, but cannot undo damage it returned.
                    lock(&shared.finding).failure = Some(failure.clone());
                },
            )
        });
        *lock(&shared.interrupt) = None;
        walked?;
        due = started.saturating_add(interval_ms);
    }
}

/// Waits until the next pass is `due`, or less once the stop is raised. Since 0.12.196: on the way
/// the scrub records its progress and says a missing round, each when it is due.
fn wait_for_pass(shared: &ScrubShared, progress: Option<&mut Progress>, due: u64) {
    let clock = &*shared.clock;
    let Some(progress) = progress else {
        clock.wait_until(due, &shared.stop);
        return;
    };
    loop {
        clock.wait_until(due.min(progress.wakes_at(shared)), &shared.stop);
        if shared.stop.is_raised() {
            return;
        }
        progress.on_the_way(shared);
        if clock.now_ms() >= due {
            return;
        }
    }
}

/// Where one pass stands: the head and head hash its first read authenticated, and the last row
/// it authenticated with that row's computed hash. #422 LN-7c R: and the extent of the frame
/// index that read found (`from_sequence`, `through_sequence`).
struct ScrubCursor {
    head: u64,
    head_hash: Option<String>,
    read: u64,
    last: Option<(u64, String)>,
    frame_refs: Option<(u64, u64)>,
    /// The extent could not be read at the pass's start.
    frame_refs_error: Option<GlobalLedgerError>,
    /// Workflow #468 S2b: the pass still checks the run index (no finding about it yet).
    run_facts: bool,
    /// Workflow #285 R2: the latest segment whose row of `ledger_reclaimed` this pass said is
    /// unreadable.
    reclaimed_said: Option<u64>,
}

/// One pass on `connection`; returns early, without a finding, once the stop is raised. Since
/// 0.12.196 it starts where `progress` says, whose first row is authenticated on its own, against its
/// predecessor's stored hash, as every first row of a read is.
fn walk(
    shared: &ScrubShared,
    database: &RuntimeDatabase,
    connection: &mut Connection,
    chunk_rows: usize,
    mut progress: Option<&mut Progress>,
) -> GlobalLedgerResult<()> {
    let clock = &*shared.clock;
    let mut cursor = in_read(connection, |read| begin(database, read)).map_err(in_scrub)?;
    if let Some(progress) = &mut progress {
        cursor.read = progress.pass_started(shared, cursor.head);
    }
    if let Some(error) = cursor.frame_refs_error.take() {
        frame_refs_found(shared, database, error, 0);
    }
    let mut due = clock.now_ms();
    while cursor.read < cursor.head {
        clock.wait_until(due, &shared.stop);
        if shared.stop.is_raised() {
            return Ok(());
        }
        let started = clock.now_ms();
        let rows = in_read(connection, |read| {
            let rows = chunk(shared, database, read, &mut cursor, chunk_rows)?;
            clock.chunk_read();
            Ok(rows)
        })
        .map_err(in_scrub)?;
        due = shared.next_rows_due(started, rows);
        // The pass's last chunk is its end's to say, once the head is compared.
        if let Some(progress) = &mut progress
            && cursor.read < cursor.head
        {
            progress.rows_read(shared, cursor.read);
        }
    }
    if shared.stop.is_raised() {
        return Ok(());
    }
    end(&cursor).map_err(in_scrub)
}

/// `read` in one read transaction of `connection`.
fn in_read<T>(
    connection: &mut Connection,
    read: impl FnOnce(&Connection) -> GlobalLedgerResult<T>,
) -> GlobalLedgerResult<T> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    let value = read(&transaction)?;
    transaction
        .commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;
    Ok(value)
}

/// The pass's first read: the format, the views, the keyed meta row, and the stored head at the
/// meta row's head (rows past it or missing at its end are `ledger_meta_mismatch`, as the full
/// read reports them).
fn begin(database: &RuntimeDatabase, connection: &Connection) -> GlobalLedgerResult<ScrubCursor> {
    refuse_unsupported_format(connection)?;
    views::installed(connection)?;
    let (head, head_hash) = authenticated_head(database, connection)?;
    let rows = read_rows(
        connection,
        "SELECT MAX(sequence) FROM ledger_events",
        None,
        &mut 0,
        false,
    )?;
    let last = match rows.as_slice() {
        [row] => match row.as_slice() {
            [SqlValue::Null] => Some(0),
            [SqlValue::Integer(last)] => Some(decode(*last)),
            _ => None,
        },
        _ => None,
    };
    if last != Some(head) {
        return Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        ));
    }
    let (frame_refs, frame_refs_error) = match frame_refs::read_extent(connection) {
        Ok(extent) => (extent, None),
        Err(error) => (None, Some(error)),
    };
    Ok(ScrubCursor {
        head,
        head_hash,
        read: 0,
        last: None,
        frame_refs,
        frame_refs_error,
        run_facts: true,
        reclaimed_said: None,
    })
}

/// The next `chunk_rows` sequences of the pass, or those left: their rows, each authenticated on its
/// own and chained to the row before it, and the frame index rows of those inside its extent (#422
/// LN-7c R) and the run index rows of those inside its extent (Workflow #468 S2b); returns how many
/// sequences it saw. Workflow #285 R2: a reclaimed record is one of them without a row, so a pass
/// goes through a stretch of them, and the pace counts them as it counts rows.
fn chunk(
    shared: &ScrubShared,
    database: &RuntimeDatabase,
    connection: &Connection,
    cursor: &mut ScrubCursor,
    chunk_rows: usize,
) -> GlobalLedgerResult<u64> {
    let after = cursor.read;
    let through = cursor
        .head
        .min(after.saturating_add(u64::try_from(chunk_rows).unwrap_or(u64::MAX)));
    let extent = cursor.frame_refs;
    let mut expected = Vec::new();
    let mut derived = None;
    // Workflow #468 S2b: the run index rows the records give, by the writer's derivation.
    let check_run_facts = cursor.run_facts && shared.run_facts.is_some();
    let mut facts: Vec<DerivedFact> = Vec::new();
    let mut reader = RowReader::new(database, connection, None);
    reader.noted = false;
    reader.last = cursor.last.take();
    let read = reader.read_chunks(
        &[],
        after,
        through,
        true,
        &mut |event: LedgerEventMetadata| -> GlobalLedgerResult<bool> {
            if extent.is_some_and(|(from, to)| (from..=to).contains(&event.sequence())) {
                match frame_refs::frame_refs(&event) {
                    Ok(refs) => expected.push((event.sequence(), refs)),
                    Err(error) => {
                        derived.get_or_insert(error);
                    }
                }
            }
            if check_run_facts && let Some(fact) = run_facts::run_fact(&event).transpose() {
                facts.push((event.sequence(), fact));
            }
            Ok(!shared.stop.is_raised())
        },
    );
    for unreadable in reader.reclaimed.take_unreadable() {
        if cursor.reclaimed_said != Some(unreadable.segment) {
            cursor.reclaimed_said = Some(unreadable.segment);
            say_reclaimed_unreadable(shared, unreadable);
        }
    }
    let read = read.map_err(|mut error| {
        append_detail(&mut error, &format!("after_sequence={after}"));
        error
    })?;
    // #422 LN-7c R: the derived index's rows of the chunk; a difference is a non-fatal finding.
    if let Some(extent) = extent {
        let checked = match derived {
            Some(error) => Err(error),
            None => frame_refs::check_chunk(connection, extent, (after, read), &expected),
        };
        if let Err(error) = checked {
            frame_refs_found(shared, database, error, after);
            cursor.frame_refs = None;
        }
    }
    // Workflow #468 S2b: the run index's rows of the chunk inside its extent, both read in this
    // transaction; a difference is a non-fatal finding, and the run index is not checked again
    // in this pass.
    if check_run_facts
        && !shared.stop.is_raised()
        && let Err(error) =
            run_facts::check_chunk(database.root(), connection, (after, read), &facts)
    {
        run_facts_found(shared, &error, after);
        cursor.run_facts = false;
    }
    cursor.last = reader.last.take();
    cursor.read = read;
    Ok(read - after)
}

/// `ledger_reclaimed_segment_unreadable` (Workflow #285 R2, `contracts/ledger-observer.md` §11.12): the
/// row of `ledger_reclaimed` for a segment cannot be trusted, so a record missing there cannot be told
/// from a reclaimed one. It is said once a pass and stops nothing: the records the segment still has are
/// checked as ever, and the ledger takes new ones.
fn say_reclaimed_unreadable(shared: &ScrubShared, unreadable: UnreadableSegment) {
    let (first, last) = unreadable.sequences();
    let outcome = Outcome::new(LedgerCode::LedgerReclaimedSegmentUnreadable)
        .operation(LedgerLocation::LedgerScrub)
        .ledger_sequence(first)
        .count(last.saturating_add(1).saturating_sub(first));
    let developer = format!(
        "table=ledger_reclaimed segment={} check={} first_sequence={first} last_sequence={last}",
        unreadable.segment, unreadable.check
    );
    if shared.progress.is_some() {
        shared.queue.capture_finding(outcome.clone());
    }
    lock(&shared.reports).push(LedgerStorageReport { outcome, developer });
}

/// Workflow #468 S2b: what the scrub found wrong with the run index goes to its fill, which says
/// it with its reports and resets the index; the scrub writes nothing to it and takes no lock but
/// the fill's own. A read of the database that failed (`ledger_sqlite_failed`) says nothing about
/// the index, as the fill reads it: it is said, the index is not reset, and the next pass checks
/// again. A failure met after the stop was raised is the stop's and is not a finding.
fn run_facts_found(shared: &ScrubShared, error: &GlobalLedgerError, after: u64) {
    if shared.stop.is_raised() {
        return;
    }
    if let Some(fill) = &shared.run_facts {
        let reset = error.code() != LedgerCode::LedgerSqliteFailed.as_str();
        fill.scrub_found(run_facts::scrub_finding(error, after), reset);
    }
}

/// #422 LN-7c R: what the scrub found wrong with the derived frame index (a difference, an extent
/// it cannot read): the extent is marked untrusted, and the first finding is kept, non-fatal.
fn frame_refs_found(
    shared: &ScrubShared,
    database: &RuntimeDatabase,
    error: GlobalLedgerError,
    after: u64,
) {
    let marked = frame_refs::mark_untrusted(database);
    let finding = frame_refs::untrusted_finding(
        &error,
        &marked,
        &format!("after_sequence={after}; phase=scrub"),
    );
    lock(&shared.frame_refs_finding).get_or_insert(finding);
}

/// The pass's end: the last row read is the head with the meta row's head hash.
fn end(cursor: &ScrubCursor) -> GlobalLedgerResult<()> {
    if cursor.last.as_ref().map(|(_, hash)| hash) != cursor.head_hash.as_ref() {
        return Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        ));
    }
    Ok(())
}

/// The whole-file check between two passes: when it is due, on the scrub's clock, and what its round
/// still has to read.
struct WholeFileCheck {
    due: u64,
    /// The tables of the round that are not yet found sound, the next to be read first; empty before
    /// the round's first table and after its last.
    left: Vec<String>,
    /// Since 0.12.205: how often in a row each of them was put off or not begun, over restarts too.
    deferrals: Deferrals,
    /// Those of them of which a log past its ordinary limit was said in this round.
    long_log_said: Vec<String>,
    /// Since 0.12.205: those of them of which a failed estimate was said in this round.
    failed_estimate_said: Vec<String>,
    /// Owned by this scrub alone. Neither a new table nor its fresh connection mints a burst.
    budget: Budget,
    /// Since 0.12.205: what is known of how long the tables take to read.
    forecasts: Forecasts,
}

impl WholeFileCheck {
    /// `table`, whose `turn` came so far, is put off or not begun once more: how often in a row it is
    /// now, which the next record of the scrub's progress carries.
    fn put_off(&mut self, table: &str, turn: Turn, progress: Option<&mut Progress>) -> u64 {
        let times = self.deferrals.put_off(table, turn);
        if let Some(progress) = progress {
            progress.keep_deferrals(&self.deferrals);
        }
        times
    }

    /// The first of the tables left is found sound.
    fn found_sound(&mut self, table: &str, progress: Option<&mut Progress>) {
        self.left.remove(0);
        self.deferrals.found_sound(table);
        if let Some(progress) = progress {
            progress.keep_deferrals(&self.deferrals);
        }
    }
}

/// The whole-file check on the pass's connection, when it is due: the tables its round has left (all
/// of them when it begins), each once, in a statement and a read snapshot of its own
/// ([`check_table`]). Before each it waits until the log is copied back ([`wait_for_log`]). A table
/// the log stopped goes behind the others, which are read all the same, and stays for the next
/// pass's end; a log that is not copied back leaves all that remain to it, in the order they have.
/// So only a table whose statement began goes behind the others, and each comes to be the first,
/// whichever of them the log stops at every pass. Since 0.12.205 one that is not begun for what the log
/// would become goes behind them too, and keeps none from its turn ([`forecast`]); once it was not as
/// often in a row as `ledger_observer.scrub_table_check_deferrals_warn` says, it is begun all the same,
/// for only its check corrects its estimate. The round has ended
/// once no table is left, and the next is due an interval after this part of it began. A table dropped
/// since the round began is left out, and one created since is read from the next round on. Since
/// 0.12.196 `progress` records how far it is.
fn whole_file_check(
    shared: &Arc<ScrubShared>,
    connection: &Connection,
    check: &mut WholeFileCheck,
    mut progress: Option<&mut Progress>,
) -> GlobalLedgerResult<()> {
    let clock = &*shared.clock;
    let started = clock.now_ms();
    if shared.stop.is_raised() {
        return Ok(());
    }
    let tables = match RuntimeDatabase::tables(connection, LedgerLocation::LedgerScrub.location()) {
        Ok(tables) => tables,
        Err(error) if error.is_sqlite_interrupt() && shared.stop.is_raised() => return Ok(()),
        Err(error) => return Err(in_scrub(error.into())),
    };
    if check.left.is_empty() {
        check.left = tables;
    } else {
        check.left.retain(|table| tables.contains(table));
        check.deferrals.keep(&check.left);
    }
    check.forecasts.begin();
    for others in (0..check.left.len()).rev() {
        let waited_from = clock.now_ms();
        let not_copied_back = wait_for_log(shared);
        if shared.stop.is_raised() {
            return Ok(());
        }
        let table = check.left[0].clone();
        if let Some(log) = not_copied_back {
            // The first of them did not begin, so it stays the first.
            let times = check.put_off(&table, Turn::Kept, progress.as_deref_mut());
            let why = put_off(
                shared,
                &check.left,
                &table,
                log,
                waited_from,
                false,
                progress,
            );
            say_deferrals(shared, &check.left, &table, times, why);
            return Ok(());
        }
        // Since 0.12.205: a table the log does not hold out for is not begun, and so holds no
        // snapshot; the others have their turn. An estimate only spares a read, so one that fails is
        // no finding: the table is begun, and its own check says what is wrong with it.
        let judged = match check.forecasts.of(shared, connection, &table) {
            Ok(judged) => judged,
            Err(error) if error.is_sqlite_interrupt() && shared.stop.is_raised() => return Ok(()),
            Err(error) => {
                if !check.failed_estimate_said.contains(&table) {
                    check.failed_estimate_said.push(table.clone());
                    say_failed_estimate(shared, &check.left, &table, &error);
                }
                Judged::Unknown {
                    developer: format!("error={error}"),
                }
            }
        };
        let mut all_the_same_after = None;
        if let Judged::Known(forecast) = &judged
            && !forecast.holds_out()
        {
            let turns = check.deferrals.not_begun(&table);
            if turns < shared.deferrals_warn {
                check.left.rotate_left(1);
                let times = check.put_off(&table, Turn::NotBegun, progress.as_deref_mut());
                let why = not_begun(
                    shared,
                    &check.left,
                    &table,
                    forecast,
                    others > 0,
                    progress.as_deref_mut(),
                );
                say_deferrals(shared, &check.left, &table, times, why);
                continue;
            }
            all_the_same_after = Some(turns);
        }
        say_forecast(
            shared,
            &check.left,
            &table,
            &judged,
            all_the_same_after,
            progress.as_deref(),
        );
        if let Some(progress) = progress.as_deref_mut() {
            progress.table_begins(shared, &check.left);
        }
        let began = clock.now_ms();
        let read_before = check.budget.read_bytes();
        let (read, warnings) = check_table(shared, connection, check, progress.as_deref());
        let yield_now = warnings.iter().any(Option::is_some);
        let goes_on = others > 0 && !yield_now;
        let elapsed_ms = clock.now_ms().saturating_sub(began);
        if let Ok(ended @ (TableRead::Sound | TableRead::Log { started: true, .. })) = &read {
            let read_bytes = check.budget.read_bytes().saturating_sub(read_before);
            let to_its_end = matches!(ended, TableRead::Sound);
            check
                .forecasts
                .table_read(&table, read_bytes, elapsed_ms, to_its_end);
        }
        // How often in a row the table is put off now, if it is, and what put it off.
        let (mut times, mut why) = (None, None);
        match &read {
            Ok(TableRead::Sound) => {
                check.found_sound(&table, progress.as_deref_mut());
                if let Some(progress) = progress.as_deref_mut() {
                    progress.table_ended(shared, &table, &check.left, goes_on, elapsed_ms);
                }
            }
            Ok(TableRead::Log { log, started }) => {
                if *started {
                    check.left.rotate_left(1);
                }
                let turn = if *started { Turn::Begun } else { Turn::Kept };
                times = Some(check.put_off(&table, turn, progress.as_deref_mut()));
                why = Some(put_off(
                    shared,
                    &check.left,
                    &table,
                    *log,
                    began,
                    *started && goes_on,
                    progress.as_deref_mut(),
                ));
            }
            Ok(TableRead::Pressure { started }) => {
                let turn = if *started { Turn::Begun } else { Turn::Kept };
                times = Some(check.put_off(&table, turn, progress.as_deref_mut()));
            }
            Ok(TableRead::Closing) | Err(_) => {}
        }
        // The snapshot has ended. A late accounting or priority failure is separate
        // from the result: preserve a verified table as well as any actual SQL failure.
        if yield_now {
            check.due = clock.now_ms().saturating_add(RESOURCE_RETRY_MS);
            if matches!(read, Ok(TableRead::Pressure { .. } | TableRead::Log { .. }))
                && let Some(progress) = progress.as_deref_mut()
            {
                progress.tables_waiting(shared);
            }
            for warning in warnings.into_iter().flatten() {
                let said = report_pressure(shared, &check.left, &table, elapsed_ms, warning);
                why.get_or_insert(said);
            }
        }
        if let (Some(times), Some(why)) = (times, why) {
            say_deferrals(shared, &check.left, &table, times, why);
        }
        if matches!(
            read?,
            TableRead::Closing | TableRead::Log { started: false, .. }
        ) {
            return Ok(());
        }
        if yield_now {
            break;
        }
    }
    if check.left.is_empty() {
        check.long_log_said.clear();
        check.failed_estimate_said.clear();
        check.due = check
            .due
            .max(started.saturating_add(shared.whole_file_check_interval_ms));
        if let Some(progress) = progress {
            progress.round_ended(shared, started);
        }
    }
    Ok(())
}

/// Waits until the log is copied back (`WalShared::not_copied_back`), so that a table's snapshot does
/// not begin with what the one before it held there. It looks once a round of the copy, and for
/// `ledger_observer.wal_over_limit_ms` at most: another reader may hold the log for longer. The log
/// as it is then; `None`: it is copied back, or the stop was raised.
fn wait_for_log(shared: &ScrubShared) -> Option<WalOverLimit> {
    let wal = shared.wal.as_ref()?;
    let clock = &*shared.clock;
    let until = clock.now_ms().saturating_add(wal.over_limit_ms());
    loop {
        let log = wal.not_copied_back()?;
        if shared.stop.is_raised() {
            return None;
        }
        let now = clock.now_ms();
        if now >= until {
            return Some(log);
        }
        let next_round = now.saturating_add(wal.checkpoint_interval_ms());
        clock.wait_until(next_round.min(until), &shared.stop);
    }
}

/// How the turn of a table ended that was to be read; `started`: its statement ran.
enum TableRead {
    Sound,
    Log { log: WalOverLimit, started: bool },
    Pressure { started: bool },
    Closing,
}

/// A look before the statement may stop it, but cannot say it held back the log.
#[derive(Default)]
struct LogSeen {
    reading: bool,
    over: Option<WalOverLimit>,
    long: bool,
}

/// Reads the first of the tables left, with its indexes. The statement holds one read snapshot to its
/// end, so it looks at the write-ahead log's length while it runs: a log past the check's own limit
/// ends it, which is no finding and is returned; one past its ordinary limit is said
/// ([`LongLog`]). A table that does not check, or a statement that fails for any other cause, is the
/// scrub's finding, as every failure of it is, and names the table; one that ended because the stop
/// was raised is the stop's.
fn check_table(
    shared: &Arc<ScrubShared>,
    connection: &Connection,
    check: &mut WholeFileCheck,
    progress: Option<&Progress>,
) -> (GlobalLedgerResult<TableRead>, [Option<Pressure>; 2]) {
    let location = LedgerLocation::LedgerScrub.location();
    let table = &check.left[0];
    let mut long_log =
        (!check.long_log_said.contains(table)).then(|| LongLog::new(table, &check.left, progress));
    let seen: Arc<Mutex<LogSeen>> = Arc::default();
    let watch = {
        let shared = Arc::clone(shared);
        let seen = Arc::clone(&seen);
        move || {
            if shared.stop.is_raised() {
                return true;
            }
            let Some(wal) = &shared.wal else {
                return false;
            };
            if let Some(log) = wal.over_check_limit() {
                lock(&seen).over = Some(log);
                return true;
            }
            let reading = lock(&seen).reading;
            if reading
                && let Some(log) = wal.over_limit()
                && let Some(long_log) = long_log.take()
            {
                long_log.say(&shared, log);
                lock(&seen).long = true;
            }
            false
        }
    };
    let run = || {
        shared.clock.whole_file_check_table(table);
        lock(&seen).reading = true;
        if let Some(wal) = &shared.wal {
            wal.set_check_reads(true);
        }
        let checked = RuntimeDatabase::quick_check_table(connection, table, location);
        if let Some(wal) = &shared.wal {
            wal.set_check_reads(false);
        }
        lock(&seen).reading = false;
        checked
    };
    let observed = check.budget.check(connection, shared, watch, run);
    let (over, long) = {
        let seen = lock(&seen);
        (seen.over, seen.long)
    };
    if long {
        check.long_log_said.push(table.clone());
    }
    let failed = |mut error: GlobalLedgerError| {
        // Preserve a concurrent log limit without declaring a successful deferral.
        if let Some(log) = over {
            append_detail(&mut error, &log_text(log));
        }
        append_detail(&mut error, &format!("table={table}"));
        Err(in_scrub(error))
    };
    match observed {
        Err(Before::Stopped) => {
            let read = match over {
                Some(log) => TableRead::Log {
                    log,
                    started: false,
                },
                None => TableRead::Closing,
            };
            (Ok(read), [None, None])
        }
        Err(Before::Sql { error, after }) => {
            let read = if shared.stop.is_raised()
                && error
                    .sqlite_error()
                    .is_some_and(|error| error.extended_code == rusqlite::ffi::SQLITE_INTERRUPT)
            {
                Ok(TableRead::Closing)
            } else {
                failed(sql_error(error, location))
            };
            (read, [None, after])
        }
        Err(Before::Pressure(why)) => (
            Ok(TableRead::Pressure { started: false }),
            [Some(why), None],
        ),
        Ok((checked, pressure, after, hook)) => {
            let read = match (checked, hook) {
                (Err(error), hook) if !error.is_sqlite_interrupt() => {
                    let mut failure = GlobalLedgerError::from(error);
                    if let Some(hook) = hook {
                        append_detail(&mut failure, &format!("progress_handler={hook:?}"));
                    }
                    failed(failure)
                }
                (_, Some(hook)) => failed(hook_failure(hook)),
                (Ok(()), None) => Ok(TableRead::Sound),
                (Err(error), None) => match over {
                    Some(log) => Ok(TableRead::Log { log, started: true }),
                    None if pressure.is_some() => Ok(TableRead::Pressure { started: true }),
                    None if shared.stop.is_raised() => Ok(TableRead::Closing),
                    None => failed(error.into()),
                },
            };
            (read, [pressure, after])
        }
    }
}

/// Neither a callback panic caught by SQLite's wrapper nor a failed removal permits
/// another statement on this connection. Keep both if removal also failed.
fn hook_failure(hook: HookFailure) -> GlobalLedgerError {
    let location = LedgerLocation::LedgerScrub.location();
    match hook {
        HookFailure::Sql(error) => sql_error(error, location),
        HookFailure::Panicked { uninstall } => {
            let mut failure = GlobalLedgerError::fatal(LedgerCode::WriterPanicked.code(), location);
            append_detail(&mut failure, "progress_handler panicked");
            if let Some(error) = uninstall {
                append_detail(&mut failure, &format!("uninstall={error}"));
            }
            failure
        }
    }
}

/// Resource warnings describe this attempt alone. Only progress records carry resume state.
/// The warning it said.
fn report_pressure(
    shared: &ScrubShared,
    left: &[String],
    table: &str,
    elapsed_ms: u64,
    pressure: Pressure,
) -> Outcome {
    let (outcome, detail) = match pressure {
        Pressure::MemoryLow {
            actual_bytes,
            limit_bytes,
        } => (
            Outcome::new(LedgerCode::LedgerCheckMemoryLow)
                .actual_bytes(actual_bytes)
                .limit_bytes(limit_bytes),
            format!("actual_bytes={actual_bytes} limit_bytes={limit_bytes}"),
        ),
        Pressure::Unavailable { developer } => (
            Outcome::new(LedgerCode::LedgerCheckBudgetUnavailable),
            developer,
        ),
    };
    let outcome = outcome
        .operation(LedgerLocation::LedgerScrub)
        .elapsed_ms(elapsed_ms)
        .check_tables_left(left.iter().map(String::as_str));
    if shared.progress.is_some() {
        shared.queue.capture_finding(outcome.clone());
    }
    let developer = format!(
        "{detail} elapsed_ms={elapsed_ms} table={table} tables_left={}",
        left.join(",")
    );
    lock(&shared.reports).push(LedgerStorageReport {
        outcome: outcome.clone(),
        developer,
    });
    outcome
}

/// `ledger_check_table_deferred`, once `table` was put off or not begun as often in a row as
/// `ledger_observer.scrub_table_check_deferrals_warn` says and each time as often once more, with
/// `why` it was the latest time. Each deferral has a word of its own; this one says that they do not
/// end. It carries no progress of the scrub, as no warning about a resource does.
fn say_deferrals(shared: &ScrubShared, left: &[String], table: &str, times: u64, why: Outcome) {
    if !times.is_multiple_of(shared.deferrals_warn) {
        return;
    }
    let developer = format!(
        "table={table} deferrals={times} warn_after={} cause={} tables_left={}",
        shared.deferrals_warn,
        why.code(),
        left.join(",")
    );
    let outcome = Outcome::new(LedgerCode::LedgerCheckTableDeferred)
        .operation(LedgerLocation::LedgerScrub)
        .check_table(table)
        .count(times)
        .limit_count(shared.deferrals_warn)
        .check_tables_left(left.iter().map(String::as_str))
        .caused_by(why);
    if shared.progress.is_some() {
        shared.queue.capture_finding(outcome.clone());
    }
    lock(&shared.reports).push(LedgerStorageReport { outcome, developer });
}

/// `ledger_check_table_not_begun`: `table` is not read now, for the log is expected to pass the
/// check's limit before it would be. It is the last of the tables `left`. Nothing was read of it, and
/// that is no interruption: none had begun. It is a record of the scrub's progress as
/// [`put_off`]'s is, and returned.
fn not_begun(
    shared: &ScrubShared,
    left: &[String],
    table: &str,
    forecast: &Forecast,
    goes_on: bool,
    progress: Option<&mut Progress>,
) -> Outcome {
    let outcome = forecast
        .stamp(Outcome::new(LedgerCode::LedgerCheckTableNotBegun))
        .operation(LedgerLocation::LedgerScrub)
        .check_table(table);
    let outcome = match progress {
        Some(progress) => progress.table_put_off(shared, left, goes_on, false, outcome),
        None => outcome.check_tables_left(left.iter().map(String::as_str)),
    };
    let developer = format!(
        "table={table} {} tables_left={}",
        forecast.text(),
        left.join(",")
    );
    lock(&shared.reports).push(LedgerStorageReport {
        outcome: outcome.clone(),
        developer,
    });
    outcome
}

/// `ledger_check_estimate_failed`: a statement of the estimate before `table` failed, with its
/// `error`, which is said once in a round of the table. The estimate is no part of the check and says
/// nothing about the file, so this is no finding of the scrub: the table is begun as without an
/// estimate. It carries no progress of the scrub, as no warning about a resource does.
fn say_failed_estimate(
    shared: &ScrubShared,
    left: &[String],
    table: &str,
    error: &RuntimeDatabaseError,
) {
    let developer = format!("table={table} error={error} tables_left={}", left.join(","));
    let outcome = Outcome::new(LedgerCode::LedgerCheckEstimateFailed)
        .operation(LedgerLocation::LedgerScrub)
        .check_table(table)
        .caused_by(Outcome::new(error.code()).operation(error.operation()));
    if shared.progress.is_some() {
        shared.queue.capture_finding(outcome.clone());
    }
    lock(&shared.reports).push(LedgerStorageReport { outcome, developer });
}

/// A line for the daemon's log about a table that is begun: what was estimated of it, to be held
/// against the time it then takes (`at=table`), or what of that is not known. None without an
/// estimate. `all_the_same_after`: the log is not expected to hold out, and the table is begun because
/// it was not for so many turns in a row.
fn say_forecast(
    shared: &ScrubShared,
    left: &[String],
    table: &str,
    judged: &Judged,
    all_the_same_after: Option<u64>,
    progress: Option<&Progress>,
) {
    let mut estimate = match judged {
        Judged::Off => return,
        Judged::Unknown { developer } => format!("estimate=unknown {developer}"),
        Judged::Known(forecast) => forecast.text(),
    };
    if let Some(turns) = all_the_same_after {
        estimate.push_str(&format!(" not_begun={turns}"));
    }
    let outcome = progress_outcome(left, progress);
    let developer = format!("at=estimate table={table} {estimate}");
    lock(&shared.reports).push(LedgerStorageReport { outcome, developer });
}

/// `ledger_check_progress` while the tables `left` are checked.
fn progress_outcome(left: &[String], progress: Option<&Progress>) -> Outcome {
    progress.map_or_else(
        || {
            Outcome::new(LedgerCode::LedgerCheckProgress)
                .operation(LedgerLocation::LedgerScrub)
                .check_position(0_u64)
                .check_phase(LedgerCheckPhase::WholeFile)
                .check_tables_left(left.iter().map(String::as_str))
        },
        Progress::outcome,
    )
}

/// What is said once in a round of a table during whose check the log passes its ordinary limit and
/// not the check's own: `ledger_check_progress`, an info, with the log's length and that ordinary
/// limit. It is no alarm: the log is copied back once the table is read. A scrub that keeps its
/// progress records it too.
struct LongLog {
    table: String,
    outcome: Outcome,
    recorded: bool,
}

impl LongLog {
    fn new(table: &str, left: &[String], progress: Option<&Progress>) -> Self {
        Self {
            table: table.to_owned(),
            outcome: progress_outcome(left, progress),
            recorded: progress.is_some(),
        }
    }

    fn say(self, shared: &ScrubShared, log: WalOverLimit) {
        let mut outcome = self.outcome.limit_bytes(log.limit);
        if let Some(bytes) = log.bytes {
            outcome = outcome.actual_bytes(bytes);
        }
        if self.recorded {
            shared.queue.capture_finding(outcome.clone());
        }
        let developer = format!("at=log table={} {}", self.table, log_text(log));
        lock(&shared.reports).push(LedgerStorageReport { outcome, developer });
    }
}

/// `ledger_whole_file_check_stopped`: `table` is not found sound, because of the `log` it met. It is
/// one of the tables `left`, which are in the order they are read next: the last when the log ended
/// its statement, the first when that did not begin. It says how long the log was (left out when its
/// length could not be read), the limit it was watched against, and for how long, since `began`, the
/// table was read or waited for. Since 0.12.196 a scrub that keeps its progress records it too.
/// `goes_on`: the check reads the next of the tables now; otherwise it is over until the next pass's
/// end. What it said is returned.
fn put_off(
    shared: &ScrubShared,
    left: &[String],
    table: &str,
    log: WalOverLimit,
    began: u64,
    goes_on: bool,
    progress: Option<&mut Progress>,
) -> Outcome {
    let elapsed_ms = shared.clock.now_ms().saturating_sub(began);
    let mut outcome = Outcome::new(LedgerCode::LedgerWholeFileCheckStopped)
        .operation(LedgerLocation::LedgerScrub)
        .limit_bytes(log.limit)
        .elapsed_ms(elapsed_ms);
    if let Some(bytes) = log.bytes {
        outcome = outcome.actual_bytes(bytes);
    }
    outcome = match progress {
        Some(progress) => progress.table_put_off(shared, left, goes_on, true, outcome),
        None => outcome.check_tables_left(left.iter().map(String::as_str)),
    };
    let developer = format!(
        "{} elapsed_ms={elapsed_ms} table={table} tables_left={}",
        log_text(log),
        left.join(",")
    );
    lock(&shared.reports).push(LedgerStorageReport {
        outcome: outcome.clone(),
        developer,
    });
    outcome
}

/// The developer text of the log's length and the limit it was watched against.
fn log_text(log: WalOverLimit) -> String {
    let bytes = log
        .bytes
        .map_or_else(|| "unknown".to_owned(), |bytes| bytes.to_string());
    format!("wal_bytes={bytes} limit_bytes={}", log.limit)
}

fn in_scrub(mut error: GlobalLedgerError) -> GlobalLedgerError {
    append_detail(&mut error, "phase=scrub");
    error
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// LN-9, tests: a scrub clock the test drives; nothing waits on the wall clock. It stands at 0
/// and parks every wait until the test lets it run up to a limit ([`Self::run_until`]): a wait
/// due at or before the limit then returns at once with the clock at its due time, and a wait due
/// after it parks the scrub until the limit rises. The test can also hold the scrub inside a
/// chunk's read transaction ([`Self::hold_chunks`]). One scrub per clock.
#[cfg(any(test, feature = "test-hooks"))]
pub struct SteppingScrubClock {
    state: Mutex<Stepping>,
    changed: Condvar,
}

#[cfg(any(test, feature = "test-hooks"))]
impl Default for SteppingScrubClock {
    fn default() -> Self {
        Self {
            state: Mutex::new(Stepping {
                whole_file_misses: Some(Ok(0)),
                ..Stepping::default()
            }),
            changed: Condvar::new(),
        }
    }
}

#[cfg(any(test, feature = "test-hooks"))]
#[derive(Default)]
struct Stepping {
    now_ms: u64,
    /// Since 0.12.196: the Unix time at the clock's 0.
    unix_at_zero_ms: u64,
    /// Waits due at or before it return at once; `None` until the test lets the clock run.
    limit_ms: Option<u64>,
    /// The scrub waits for a time after the limit.
    parked: bool,
    hold_chunks: bool,
    /// The scrub is held inside a chunk's read transaction.
    held: bool,
    /// Since 0.12.193: the whole-file check is to be held inside its statement, and is.
    hold_whole_file_check: bool,
    whole_file_check_held: bool,
    /// Since 0.12.200: it is to be held while it reads this table alone.
    hold_table: Option<String>,
    /// Since 0.12.200: every table the whole-file checks began to read, in order.
    checked_tables: Vec<String>,
    /// The looks the whole-file checks have taken.
    whole_file_check_steps: u64,
    whole_file_memory: Option<Result<(u64, u64), i32>>,
    whole_file_misses: Option<Result<u64, i32>>,
    woken: bool,
    ended: bool,
    /// Every due time the scrub waited for, in order.
    waits: Vec<u64>,
    /// Workflow #468 S2a: the times the run index's fill went to take the writer's shared
    /// connection.
    shared_connection_takes: usize,
}

#[cfg(any(test, feature = "test-hooks"))]
impl Stepping {
    /// Whether the whole-file check is to be held at its look now.
    fn holds_whole_file_check(&self) -> bool {
        self.hold_whole_file_check
            || (self.hold_table.is_some() && self.hold_table.as_ref() == self.checked_tables.last())
    }
}

#[cfg(any(test, feature = "test-hooks"))]
impl SteppingScrubClock {
    /// A clock at 0 that parks every wait.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Since 0.12.196: such a clock whose 0 is `unix_ms`: a start of the Runtime at that time.
    pub fn starting_at(unix_ms: u64) -> Arc<Self> {
        let clock = Self::default();
        lock(&clock.state).unix_at_zero_ms = unix_ms;
        Arc::new(clock)
    }

    /// Lets every wait due at or before `limit_ms` return at once.
    pub fn run_until(&self, limit_ms: u64) {
        let mut state = lock(&self.state);
        state.limit_ms = Some(limit_ms);
        state.parked = false;
        self.changed.notify_all();
    }

    /// Waits at most `wait` until the scrub is parked after the limit or its thread has ended;
    /// whether it is.
    pub fn wait_idle(&self, wait: Duration) -> bool {
        let state = lock(&self.state);
        let (state, _) = self
            .changed
            .wait_timeout_while(state, wait, |state| !state.parked && !state.ended)
            .unwrap_or_else(PoisonError::into_inner);
        state.parked || state.ended
    }

    /// Holds the scrub inside each chunk's read transaction from now on, or lets it go on.
    pub fn hold_chunks(&self, hold: bool) {
        lock(&self.state).hold_chunks = hold;
        self.changed.notify_all();
    }

    /// Waits at most `wait` until the scrub is held inside a chunk; whether it is.
    pub fn wait_held(&self, wait: Duration) -> bool {
        let state = lock(&self.state);
        let (state, _) = self
            .changed
            .wait_timeout_while(state, wait, |state| !state.held)
            .unwrap_or_else(PoisonError::into_inner);
        state.held
    }

    /// Holds the whole-file check inside its statement, with its read snapshot, at its next look
    /// from now on, or lets it go on.
    pub fn hold_whole_file_check(&self, hold: bool) {
        lock(&self.state).hold_whole_file_check = hold;
        self.changed.notify_all();
    }

    /// Since 0.12.200: holds the whole-file check in the same way while it reads `table`, and at no
    /// other table, from now on; `None` lets it go on.
    pub fn hold_whole_file_check_at(&self, table: Option<&str>) {
        lock(&self.state).hold_table = table.map(str::to_owned);
        self.changed.notify_all();
    }

    /// Since 0.12.200: every table the whole-file checks began to read, in order.
    pub fn checked_tables(&self) -> Vec<String> {
        lock(&self.state).checked_tables.clone()
    }

    /// Waits at most `wait` until the whole-file check is held inside its statement; whether it
    /// is.
    pub fn wait_whole_file_check_held(&self, wait: Duration) -> bool {
        let state = lock(&self.state);
        let (state, _) = self
            .changed
            .wait_timeout_while(state, wait, |state| !state.whole_file_check_held)
            .unwrap_or_else(PoisonError::into_inner);
        state.whole_file_check_held
    }

    /// How many looks the whole-file checks have taken: more than before once another check ran.
    pub fn whole_file_check_steps(&self) -> u64 {
        lock(&self.state).whole_file_check_steps
    }

    /// Total and available physical bytes, or a system error. Only this clock is affected.
    pub fn set_whole_file_memory(&self, sample: Result<(u64, u64), i32>) {
        lock(&self.state).whole_file_memory = Some(sample);
    }

    /// A synthetic cumulative miss count (zero by default); none uses SQLite's own counter.
    pub fn set_whole_file_misses(&self, sample: Option<Result<u64, i32>>) {
        lock(&self.state).whole_file_misses = sample;
    }

    /// The clock's time.
    pub fn now(&self) -> u64 {
        lock(&self.state).now_ms
    }

    /// Every due time the scrub waited for, in order.
    pub fn waits(&self) -> Vec<u64> {
        lock(&self.state).waits.clone()
    }

    /// Whether the scrub's thread has ended.
    pub fn has_ended(&self) -> bool {
        lock(&self.state).ended
    }

    /// Workflow #468 S2a: how many times the run index's fill went to take the writer's shared
    /// connection.
    pub fn shared_connection_takes(&self) -> usize {
        lock(&self.state).shared_connection_takes
    }

    /// Workflow #468 S2a: waits at most `wait` until the run index's fill went to take the
    /// writer's shared connection `takes` times; whether it has.
    pub fn wait_shared_connection(&self, takes: usize, wait: Duration) -> bool {
        let state = lock(&self.state);
        let (state, _) = self
            .changed
            .wait_timeout_while(state, wait, |state| state.shared_connection_takes < takes)
            .unwrap_or_else(PoisonError::into_inner);
        state.shared_connection_takes >= takes
    }
}

#[cfg(any(test, feature = "test-hooks"))]
impl LedgerScrubClock for SteppingScrubClock {
    fn now_ms(&self) -> u64 {
        self.now()
    }

    fn now_unix_ms(&self) -> u64 {
        let state = lock(&self.state);
        state.unix_at_zero_ms.saturating_add(state.now_ms)
    }

    fn wait_until(&self, due_ms: u64, _stop: &LedgerScrubStop) {
        let mut state = lock(&self.state);
        state.waits.push(due_ms);
        loop {
            if state.woken {
                return;
            }
            if state.limit_ms.is_some_and(|limit| due_ms <= limit) {
                state.now_ms = state.now_ms.max(due_ms);
                return;
            }
            if !state.parked {
                state.parked = true;
                self.changed.notify_all();
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn wake(&self) {
        lock(&self.state).woken = true;
        self.changed.notify_all();
    }

    fn chunk_read(&self) {
        let mut state = lock(&self.state);
        if !state.hold_chunks {
            return;
        }
        state.held = true;
        self.changed.notify_all();
        while state.hold_chunks && !state.woken {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.held = false;
    }

    fn whole_file_check_table(&self, table: &str) {
        lock(&self.state).checked_tables.push(table.to_owned());
    }

    fn whole_file_memory(&self) -> Option<std::io::Result<(u64, u64)>> {
        let sample = lock(&self.state)
            .whole_file_memory
            .unwrap_or(Ok((16_u64 << 30, 8_u64 << 30)));
        Some(sample.map_err(std::io::Error::from_raw_os_error))
    }

    fn whole_file_misses(&self) -> Option<std::io::Result<u64>> {
        lock(&self.state)
            .whole_file_misses
            .map(|sample| sample.map_err(std::io::Error::from_raw_os_error))
    }

    fn whole_file_check_step(&self) {
        let mut state = lock(&self.state);
        state.whole_file_check_steps += 1;
        if !state.holds_whole_file_check() {
            return;
        }
        state.whole_file_check_held = true;
        self.changed.notify_all();
        while state.holds_whole_file_check() && !state.woken {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.whole_file_check_held = false;
    }

    fn ended(&self) {
        lock(&self.state).ended = true;
        self.changed.notify_all();
    }

    fn shared_connection(&self) {
        lock(&self.state).shared_connection_takes += 1;
        self.changed.notify_all();
    }
}
