// SPDX-License-Identifier: AGPL-3.0-only

//! The background copy of the write-ahead log into the database file (the production stop of
//! 2026-12-27, `contracts/v012-register.md` §1.574; `contracts/ledger-observer.md` §15).
//!
//! SQLite copies the log back after a commit, on the connection that committed. While one read
//! snapshot is held the log is not copied and grows; the first commit after it copied everything
//! that waited, and on 2026-12-27 one such commit took 21 s with the appends behind it waiting. The
//! Runtime's writer therefore copies the log on a thread and a connection of its own:
//!
//! - **The take-over.** Once its connection is open, commits on the shared connection copy nothing
//!   any more (`CommitCheckpoint::Never`). A copy that cannot start leaves the commits copying as
//!   they did, and says so. A thread that ends in a panic hands the copying back to the commits.
//! - **A round**, every `ledger_observer.wal_checkpoint_interval_ms`: SQLite's passive checkpoint,
//!   which waits for no reader and no writer and makes neither wait, so a commit takes as long
//!   beside it as without it. A round copies again until nothing was added since the copy before,
//!   at most [`MAX_COPIES`] times: a log that is copied whole starts again from its beginning at
//!   the next commit, one that is not grows on.
//! - **What it says.** A copy that fails is `ledger_wal_checkpoint_failed`, from the first failed
//!   round to the first that goes through; a log longer than `ledger_observer.wal_limit_bytes` for
//!   `ledger_observer.wal_over_limit_ms` is `ledger_wal_over_limit`, until it no longer is. Each
//!   edge is one record `ledger.health_observed` and one report for actingd
//!   ([`LedgerStorageReport`]); the Runtime goes on.
//! - **The log's length** after each round is what the scrub's whole-file check watches
//!   ([`WalShared::over_limit`]).
//! - **The close** ends the thread after the writer and gives the shared connection its level back;
//!   the last connection to close copies what is left and removes the log, as before.
//!
//! What a commit guarantees is unchanged: it returns once its pages are in the log, synced at its
//! level.

use super::scrub::{LedgerScrubClock, LedgerScrubStop, process_clock};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::capture::CaptureQueue;
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::LedgerSegmentEdge;
use actingcommand_contract::outcome::{Location, Outcome};
use actingcommand_runtime_database::{
    CommitCheckpoint, RuntimeDatabase, RuntimeDatabaseError, RuntimeDatabaseResult,
    WalCheckpointer, WalCopy,
};
use rusqlite::InterruptHandle;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

/// The copies of one round at most: each one takes what was committed during the one before, and a
/// writer that always commits during it leaves the rest to the next round.
const MAX_COPIES: usize = 8;
/// The log's length was not measured by a round: its file's length stands for it.
const UNMEASURED: u64 = u64::MAX;

const fn operation() -> Location {
    LedgerLocation::LedgerWalCheckpoint.location()
}

/// The background copy of the write-ahead log (`ledger_observer.wal_checkpoint_interval_ms`,
/// `wal_limit_bytes`, `wal_over_limit_ms`) and the clock it is paced on.
#[derive(Clone)]
pub struct LedgerWalPolicy {
    checkpoint_interval_ms: u64,
    limit_bytes: u64,
    over_limit_ms: u64,
    clock: Arc<dyn LedgerScrubClock>,
}

impl fmt::Debug for LedgerWalPolicy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LedgerWalPolicy")
            .field("checkpoint_interval_ms", &self.checkpoint_interval_ms)
            .field("limit_bytes", &self.limit_bytes)
            .field("over_limit_ms", &self.over_limit_ms)
            .finish()
    }
}

impl LedgerWalPolicy {
    /// Each value at least 1, paced on the process's monotonic clock; a 0 is
    /// `invalid_ledger_config`.
    pub fn new(
        checkpoint_interval_ms: u64,
        limit_bytes: u64,
        over_limit_ms: u64,
    ) -> GlobalLedgerResult<Self> {
        if checkpoint_interval_ms == 0 || limit_bytes == 0 || over_limit_ms == 0 {
            return Err(GlobalLedgerError::fatal(
                LedgerCode::InvalidLedgerConfig.code(),
                operation(),
            ));
        }
        Ok(Self {
            checkpoint_interval_ms,
            limit_bytes,
            over_limit_ms,
            clock: process_clock(),
        })
    }

    /// The clock the rounds are paced on (a test drives its own, never the scrub's).
    pub fn with_clock(mut self, clock: Arc<dyn LedgerScrubClock>) -> Self {
        self.clock = clock;
        self
    }
}

/// What the ledger's storage threads hand to actingd, oldest first
/// (`GlobalLedger::take_storage_reports`): an outcome with its values, and the developer text of
/// its line.
#[derive(Debug, Clone)]
pub struct LedgerStorageReport {
    pub outcome: Outcome,
    pub developer: String,
}

/// The write-ahead log is longer than `limit` (`bytes`; `None`: its length could not be read).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WalOverLimit {
    pub(super) bytes: Option<u64>,
    pub(super) limit: u64,
}

/// What the thread, the scrub and the ledger share.
pub(in crate::global) struct WalShared {
    database: Arc<RuntimeDatabase>,
    policy: LedgerWalPolicy,
    stop: LedgerScrubStop,
    /// The log's length after the latest round, or [`UNMEASURED`].
    bytes: AtomicU64,
    /// The interrupt of the thread's connection while a round copies.
    interrupt: Mutex<Option<InterruptHandle>>,
    reports: Mutex<Vec<LedgerStorageReport>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl WalShared {
    pub(in crate::global) fn new(
        policy: LedgerWalPolicy,
        database: Arc<RuntimeDatabase>,
    ) -> Arc<Self> {
        Arc::new(Self {
            database,
            policy,
            stop: LedgerScrubStop::new(),
            bytes: AtomicU64::new(UNMEASURED),
            interrupt: Mutex::new(None),
            reports: Mutex::new(Vec::new()),
        })
    }

    /// Whether the log is longer than `ledger_observer.wal_limit_bytes`, as the latest round
    /// measured it. Without a round (the thread did not start, or it ended) the log's file is
    /// measured, which is never shorter; a length that cannot be read counts as over the limit.
    pub(super) fn over_limit(&self) -> Option<WalOverLimit> {
        let bytes = match self.bytes.load(Ordering::Relaxed) {
            UNMEASURED => self.database.wal_file_bytes(operation()).ok(),
            bytes => Some(bytes),
        };
        let limit = self.policy.limit_bytes;
        bytes
            .is_none_or(|bytes| bytes > limit)
            .then_some(WalOverLimit { bytes, limit })
    }

    /// Sets whether the shared connection's commits copy the log; waits for that connection.
    fn commits_copy(&self, checkpoint: CommitCheckpoint) -> RuntimeDatabaseResult<()> {
        let connection = self.database.connection(operation())?;
        self.database
            .set_commit_checkpoint(&connection, checkpoint, operation())
    }

    /// One edge of a stretch: a record of the ledger and a report for actingd.
    fn say(
        &self,
        queue: &CaptureQueue,
        outcome: Outcome,
        edge: LedgerSegmentEdge,
        developer: String,
    ) {
        let outcome = outcome.operation(operation()).segment_edge(edge);
        queue.capture_segment_edge(outcome.clone(), edge);
        lock(&self.reports).push(LedgerStorageReport { outcome, developer });
    }

    /// The start of a stretch of failed copies, with its `cause`.
    fn say_failed(&self, queue: &CaptureQueue, cause: Outcome, developer: String) {
        self.say(
            queue,
            Outcome::new(LedgerCode::LedgerWalCheckpointFailed).caused_by(cause),
            LedgerSegmentEdge::Started,
            developer,
        );
    }
}

/// A database failure as the cause of a failed copy, and its developer text.
fn database_cause(error: &RuntimeDatabaseError) -> (Outcome, String) {
    let mut developer = format!(
        "segment_edge=started cause={} cause_operation={}",
        error.code(),
        error.operation()
    );
    if let Some(detail) = error.detail() {
        developer.push_str(&format!("; {detail}"));
    }
    (
        Outcome::new(error.code()).operation(error.operation()),
        developer,
    )
}

/// The thread that copies the log, which starts and stops with the Runtime's writer (`global.rs`).
pub(in crate::global) struct WalCheckpointThread {
    shared: Arc<WalShared>,
    /// `None` when the copy did not start (its report says why): the commits copy the log.
    thread: Option<JoinHandle<()>>,
}

impl WalCheckpointThread {
    /// Takes the copying over from the commits. It never fails the open: a copy that does not start
    /// is said, and the commits go on copying the log.
    pub(in crate::global) fn start(shared: Arc<WalShared>, queue: &Arc<CaptureQueue>) -> Self {
        let thread = match take_over(&shared, queue) {
            Ok(thread) => Some(thread),
            Err((cause, developer)) => {
                shared.say_failed(queue, cause, developer);
                None
            }
        };
        Self { shared, thread }
    }

    /// The reports since the previous call, oldest first.
    pub(in crate::global) fn take_reports(&self) -> Vec<LedgerStorageReport> {
        std::mem::take(&mut lock(&self.shared.reports))
    }

    /// The close, after the writer: raises the stop, ends the wait, interrupts a copy in progress
    /// at its next page and joins the thread (a panic of it was its report already). Then the
    /// shared connection copies at its commits again, for whoever still uses it. A writer the close
    /// left behind still holds that connection, and the process ends: it is not waited for.
    pub(in crate::global) fn finish(self) {
        let shared = &self.shared;
        shared.stop.raise();
        shared.policy.clock.wake();
        if let Some(interrupt) = lock(&shared.interrupt).as_ref() {
            interrupt.interrupt();
        }
        if let Some(thread) = self.thread {
            let _panicked = thread.join();
        }
        if let Ok(connection) = shared.database.try_connection(operation()) {
            let _unchanged = shared.database.set_commit_checkpoint(
                &connection,
                CommitCheckpoint::Automatic,
                operation(),
            );
        }
    }
}

/// Opens the thread's connection, stops the commits' copying and starts the thread. On a failure
/// the commits copy as before, and its cause and developer text are returned.
fn take_over(
    shared: &Arc<WalShared>,
    queue: &Arc<CaptureQueue>,
) -> Result<JoinHandle<()>, (Outcome, String)> {
    let checkpointer = shared
        .database
        .wal_checkpointer(operation())
        .map_err(|error| database_cause(&error))?;
    shared
        .commits_copy(CommitCheckpoint::Never)
        .map_err(|error| {
            let restored = shared.commits_copy(CommitCheckpoint::Automatic);
            let (cause, developer) = database_cause(&error);
            (cause, format!("{developer}; {}", restored_text(&restored)))
        })?;
    let (thread_shared, thread_queue) = (Arc::clone(shared), Arc::clone(queue));
    thread::Builder::new()
        .name("actingcommand-ledger-wal".to_owned())
        .spawn(move || run(&thread_shared, &thread_queue, checkpointer))
        .map_err(|error| {
            let restored = shared.commits_copy(CommitCheckpoint::Automatic);
            (
                Outcome::new(LedgerCode::WriterSpawnFailed).operation(operation()),
                format!(
                    "segment_edge=started cause={} {error}; {}",
                    LedgerCode::WriterSpawnFailed.as_str(),
                    restored_text(&restored)
                ),
            )
        })
}

fn restored_text(restored: &RuntimeDatabaseResult<()>) -> String {
    match restored {
        Ok(()) => "restore=ok".to_owned(),
        Err(error) => format!("restore={error}"),
    }
}

/// The end of the thread, also when it unwinds from a panic: the log's file is measured from here
/// on, and after a panic the commits copy the log again and the report says so.
struct CheckpointEnd<'a> {
    shared: &'a WalShared,
    queue: &'a CaptureQueue,
}

impl Drop for CheckpointEnd<'_> {
    fn drop(&mut self) {
        self.shared.bytes.store(UNMEASURED, Ordering::Relaxed);
        if thread::panicking() {
            let restored = self.shared.commits_copy(CommitCheckpoint::Automatic);
            self.shared.say_failed(
                self.queue,
                Outcome::new(LedgerCode::WriterPanicked).operation(operation()),
                format!(
                    "segment_edge=started cause={}; {}",
                    LedgerCode::WriterPanicked.as_str(),
                    restored_text(&restored)
                ),
            );
        }
        self.shared.policy.clock.ended();
    }
}

/// The thread: a round, then the wait to the next, until the stop. A round starts no earlier than
/// the one before plus the interval; one that took longer is followed at once.
fn run(shared: &WalShared, queue: &CaptureQueue, checkpointer: WalCheckpointer) {
    let _end = CheckpointEnd { shared, queue };
    let clock = &*shared.policy.clock;
    let mut checkpointer = Some(checkpointer);
    let mut watch = LogWatch::default();
    let mut due = clock.now_ms();
    loop {
        clock.wait_until(due, &shared.stop);
        if shared.stop.is_raised() {
            return;
        }
        let started = clock.now_ms();
        let copied = round(shared, &mut checkpointer);
        // A round met by the stop was interrupted by it, which is no failure.
        if shared.stop.is_raised() {
            return;
        }
        watch.after_round(shared, queue, &copied, clock.now_ms());
        due = started.saturating_add(shared.policy.checkpoint_interval_ms);
    }
}

/// One round on the thread's connection, which a failed round closes: the next opens another.
fn round(
    shared: &WalShared,
    open: &mut Option<WalCheckpointer>,
) -> RuntimeDatabaseResult<Option<WalCopy>> {
    let checkpointer = match open.take() {
        Some(checkpointer) => checkpointer,
        None => shared.database.wal_checkpointer(operation())?,
    };
    *lock(&shared.interrupt) = Some(checkpointer.interrupt_handle());
    let copied = catch_up(shared, &checkpointer);
    *lock(&shared.interrupt) = None;
    let copied = copied?;
    *open = Some(checkpointer);
    Ok(copied)
}

/// Copies until nothing was added to the log since the copy before (the log is copied whole, and
/// the next commit starts it again), until a reader's snapshot holds the rest, or [`MAX_COPIES`]
/// times. The latest copy's answer; `None` when another connection's checkpoint was under way.
fn catch_up(
    shared: &WalShared,
    checkpointer: &WalCheckpointer,
) -> RuntimeDatabaseResult<Option<WalCopy>> {
    let mut latest: Option<WalCopy> = None;
    for _ in 0..MAX_COPIES {
        if shared.stop.is_raised() {
            break;
        }
        let Some(copy) = checkpointer.copy(operation())? else {
            break;
        };
        let nothing_new = latest.is_some_and(|before| copy.wal_frames() <= before.wal_frames());
        latest = Some(copy);
        if nothing_new || copy.copied_frames() < copy.wal_frames() {
            break;
        }
    }
    Ok(latest)
}

/// What the rounds have found so far: since when the copy fails, and since when the log is over its
/// limit.
#[derive(Default)]
struct LogWatch {
    failing_since: Option<u64>,
    /// The log's frames after the round before.
    frames: Option<u64>,
    over_since: Option<u64>,
    over_said: bool,
}

impl LogWatch {
    fn after_round(
        &mut self,
        shared: &WalShared,
        queue: &CaptureQueue,
        copied: &RuntimeDatabaseResult<Option<WalCopy>>,
        now_ms: u64,
    ) {
        let bytes = match copied {
            Ok(Some(copy)) => Some(copy.wal_bytes()),
            Ok(None) | Err(_) => shared.database.wal_file_bytes(operation()).ok(),
        };
        shared
            .bytes
            .store(bytes.unwrap_or(UNMEASURED), Ordering::Relaxed);
        self.watch_failures(shared, queue, copied, now_ms);
        // A log copied whole that no commit has touched since the round before waits for nothing:
        // the next commit starts it again.
        let settled = match copied {
            Ok(Some(copy)) => {
                let still = self.frames == Some(copy.wal_frames());
                self.frames = Some(copy.wal_frames());
                still && copy.copied_frames() == copy.wal_frames()
            }
            Ok(None) | Err(_) => {
                self.frames = None;
                false
            }
        };
        let over = !settled && bytes.is_some_and(|bytes| bytes > shared.policy.limit_bytes);
        self.watch_length(shared, queue, (over, bytes), now_ms);
    }

    /// The first failed round starts the stretch, the first copy that goes through ends it.
    fn watch_failures(
        &mut self,
        shared: &WalShared,
        queue: &CaptureQueue,
        copied: &RuntimeDatabaseResult<Option<WalCopy>>,
        now_ms: u64,
    ) {
        match (copied, self.failing_since) {
            (Err(error), None) => {
                self.failing_since = Some(now_ms);
                let (cause, developer) = database_cause(error);
                shared.say_failed(queue, cause, developer);
            }
            (Ok(Some(_)), Some(since)) => {
                self.failing_since = None;
                let elapsed_ms = now_ms.saturating_sub(since);
                shared.say(
                    queue,
                    Outcome::new(LedgerCode::LedgerWalCheckpointFailed).elapsed_ms(elapsed_ms),
                    LedgerSegmentEdge::Ended,
                    format!("segment_edge=ended elapsed_ms={elapsed_ms}"),
                );
            }
            _ => {}
        }
    }

    /// The stretch starts once the log has been over its limit for the policy's time and ends at
    /// the first round it is not.
    fn watch_length(
        &mut self,
        shared: &WalShared,
        queue: &CaptureQueue,
        (over, bytes): (bool, Option<u64>),
        now_ms: u64,
    ) {
        let (edge, elapsed_ms, word) = if over {
            let since = *self.over_since.get_or_insert(now_ms);
            let elapsed_ms = now_ms.saturating_sub(since);
            if self.over_said || elapsed_ms < shared.policy.over_limit_ms {
                return;
            }
            self.over_said = true;
            (LedgerSegmentEdge::Started, elapsed_ms, "started")
        } else {
            let since = self.over_since.take();
            if !std::mem::take(&mut self.over_said) {
                return;
            }
            let elapsed_ms = now_ms.saturating_sub(since.unwrap_or(now_ms));
            (LedgerSegmentEdge::Ended, elapsed_ms, "ended")
        };
        let limit = shared.policy.limit_bytes;
        let mut outcome = Outcome::new(LedgerCode::LedgerWalOverLimit)
            .limit_bytes(limit)
            .elapsed_ms(elapsed_ms);
        if let Some(bytes) = bytes {
            outcome = outcome.actual_bytes(bytes);
        }
        shared.say(
            queue,
            outcome,
            edge,
            format!(
                "segment_edge={word} wal_bytes={} limit_bytes={limit} elapsed_ms={elapsed_ms}",
                bytes.map_or_else(|| "unknown".to_owned(), |bytes| bytes.to_string())
            ),
        );
    }
}
