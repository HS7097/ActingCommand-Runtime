// SPDX-License-Identifier: AGPL-3.0-only

//! The background copy of the write-ahead log into the database file (the production stop of
//! 2026-12-27, `contracts/v012-register.md` §1.574; `contracts/ledger-observer.md` §15).
//!
//! SQLite copies the log back after a commit, on the connection that committed. While one read
//! snapshot is held the log is not copied and grows; the first commit after it copied everything
//! that waited, and on 2026-12-27 one such commit took 21 s with the appends behind it waiting. The
//! Runtime's writer therefore copies the log on a thread and a connection of its own:
//!
//! - **The take-over** comes before the writer's store opens, so before the open's first commit.
//!   Once the thread's connection is open, commits on the shared connection copy nothing any more
//!   (`CommitCheckpoint::Never`). What a process that did not close left in the log is therefore
//!   copied beside the start, by the first round. A copy that cannot start leaves the commits
//!   copying as they did, and says so. A thread that ends in a panic hands the copying back to the
//!   commits.
//! - **A round**, every `ledger_observer.wal_checkpoint_interval_ms`: SQLite's passive checkpoint,
//!   which waits for no reader and no writer and makes neither wait, so a commit takes as long
//!   beside it as without it. A round copies again until nothing was added since the copy before,
//!   at most [`MAX_COPIES`] times: a log that is copied whole starts again from its beginning at
//!   the next commit, one that is not grows on.
//! - **What it says.** A copy that fails is `ledger_wal_checkpoint_failed`, from the first failed
//!   round to the first that goes through; a log longer than `ledger_observer.wal_limit_bytes` for
//!   `ledger_observer.wal_over_limit_ms` is `ledger_wal_over_limit`, said again each time the log
//!   is twice as long as when it was last said, until it no longer is over its limit. Each is one
//!   record `ledger.health_observed` and one report for actingd ([`LedgerStorageReport`]); the
//!   Runtime goes on.
//! - **The log's length** after each round is what the scrub's whole-file check watches
//!   ([`WalShared::over_check_limit`]), and whether a round has copied the log back
//!   ([`WalShared::not_copied_back`]) is what it waits for before each table.
//! - **While that check reads a table** (since 0.12.200) its snapshot holds the log, which is no
//!   trouble of the copy: the limit the log is watched against is then the check's own,
//!   `ledger_observer.scrub_whole_file_check_wal_limit_bytes`.
//! - **How fast the log grows** ([`Growth`], since 0.12.205) is measured at each copy when
//!   `ledger_observer.scrub_table_check_estimate_window_ms` names a time, and not at all by default:
//!   what commits added to the log over that time, for the scrub's estimate before each table.
//! - **The close** ends the thread after the writer and gives the shared connection its level back;
//!   the last connection to close copies what is left and removes the log, as before. A thread that
//!   does not end within the close bound (`ledger_observer.close_timeout_ms`) is left behind, and
//!   said (`ledger_close_timeout`): the interrupt ends a copy between two pages, not a read, a write
//!   or a sync its disk does not answer. The log then stays for the next open.
//!
//! What a commit guarantees is unchanged: it returns once its pages are in the log, synced at its
//! level.

use super::scrub::{LedgerScrubClock, LedgerScrubStop, process_clock};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::capture::CaptureQueue;
use crate::global::{CloseBound, GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::LedgerSegmentEdge;
use actingcommand_contract::outcome::{Location, Outcome};
use actingcommand_runtime_database::{
    CommitCheckpoint, RuntimeDatabase, RuntimeDatabaseError, RuntimeDatabaseResult,
    WalCheckpointer, WalCopy,
};
use rusqlite::InterruptHandle;
use std::collections::VecDeque;
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// The copies of one round at most: each one takes what was committed during the one before, and a
/// writer that always commits during it leaves the rest to the next round.
const MAX_COPIES: usize = 8;
/// The log's length was not measured by a round: its file's length stands for it.
const UNMEASURED: u64 = u64::MAX;
/// The times a window of the log's growth is kept at, about.
const GROWTH_POINTS: u64 = 60;

const fn operation() -> Location {
    LedgerLocation::LedgerWalCheckpoint.location()
}

fn invalid_config() -> GlobalLedgerError {
    GlobalLedgerError::fatal(LedgerCode::InvalidLedgerConfig.code(), operation())
}

/// The background copy of the write-ahead log (`ledger_observer.wal_checkpoint_interval_ms`,
/// `wal_limit_bytes`, `wal_over_limit_ms`, since 0.12.200
/// `scrub_whole_file_check_wal_limit_bytes`) and the clock it is paced on.
#[derive(Clone)]
pub struct LedgerWalPolicy {
    checkpoint_interval_ms: u64,
    limit_bytes: u64,
    check_limit_bytes: u64,
    over_limit_ms: u64,
    /// Since 0.12.205: over how long the log's growth is measured; 0: it is not.
    growth_window_ms: u64,
    clock: Arc<dyn LedgerScrubClock>,
}

impl fmt::Debug for LedgerWalPolicy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LedgerWalPolicy")
            .field("checkpoint_interval_ms", &self.checkpoint_interval_ms)
            .field("limit_bytes", &self.limit_bytes)
            .field("check_limit_bytes", &self.check_limit_bytes)
            .field("over_limit_ms", &self.over_limit_ms)
            .field("growth_window_ms", &self.growth_window_ms)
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
            return Err(invalid_config());
        }
        Ok(Self {
            checkpoint_interval_ms,
            limit_bytes,
            check_limit_bytes: limit_bytes,
            over_limit_ms,
            growth_window_ms: 0,
            clock: process_clock(),
        })
    }

    /// Since 0.12.200: the log's limit while the scrub's whole-file check reads a table
    /// (`ledger_observer.scrub_whole_file_check_wal_limit_bytes`; the ordinary limit unless set).
    /// One below the ordinary limit is `invalid_ledger_config`.
    pub fn with_check_limit_bytes(mut self, check_limit_bytes: u64) -> GlobalLedgerResult<Self> {
        if check_limit_bytes < self.limit_bytes {
            return Err(invalid_config());
        }
        self.check_limit_bytes = check_limit_bytes;
        Ok(self)
    }

    /// Since 0.12.205: how fast the log grows is measured over the latest `window_ms`
    /// (`ledger_observer.scrub_table_check_estimate_window_ms`), and the scrub estimates from it
    /// before each table whether the log holds out for it. 0, as without it: neither is done.
    pub fn with_growth_window_ms(mut self, window_ms: u64) -> Self {
        self.growth_window_ms = window_ms;
        self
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

/// The write-ahead log's length (`bytes`; `None`: it could not be read) and the limit it was watched
/// against, for a log that is longer than it or that is not copied back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WalOverLimit {
    pub(super) bytes: Option<u64>,
    pub(super) limit: u64,
}

/// What commits added to the log, and over how long, at least a millisecond.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LogGrowth {
    pub(super) bytes: u64,
    pub(super) over_ms: u64,
}

/// Why nothing is known of the log's growth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum GrowthUnknown {
    /// The copy has not seen the log at two times yet, or does not run.
    Unmeasured,
    /// The log's file could not be read at the latest copy.
    Unreadable { developer: String },
}

impl fmt::Display for GrowthUnknown {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unmeasured => formatter.write_str("unmeasured"),
            Self::Unreadable { developer } => write!(formatter, "unreadable ({developer})"),
        }
    }
}

/// Since 0.12.205: what commits added to the log over the latest `window_ms`, or since the first copy
/// while that is shorter. The log's length alone does not say it: a log that is copied whole starts
/// again at the next commit, so a length is compared with the one before only within one stretch of
/// the log ([`RuntimeDatabase::wal_generation`]), and the first length of a new stretch was all added
/// since. What a process before this one left in the log is not counted.
struct Growth {
    window_ms: u64,
    /// The stretch of the log the latest copy saw, and its length.
    seen: Option<(Option<u32>, u64)>,
    /// All that was added since the first copy.
    added: u64,
    /// `added` at some times of the window, oldest first; the first is from its beginning or before.
    points: VecDeque<(u64, u64)>,
    /// The same at the latest copy.
    latest: Option<(u64, u64)>,
    unreadable: Option<String>,
}

impl Growth {
    const fn new(window_ms: u64) -> Self {
        Self {
            window_ms,
            seen: None,
            added: 0,
            points: VecDeque::new(),
            latest: None,
            unreadable: None,
        }
    }

    /// A copy at `now_ms` left the log of `bytes` in the stretch `generation`. One whose stretch
    /// cannot be read starts the measure anew, for what was added meanwhile is not known.
    fn saw(&mut self, now_ms: u64, generation: &RuntimeDatabaseResult<Option<u32>>, bytes: u64) {
        let generation = match generation {
            Ok(generation) => *generation,
            Err(error) => {
                *self = Self {
                    unreadable: Some(error.to_string()),
                    ..Self::new(self.window_ms)
                };
                return;
            }
        };
        self.unreadable = None;
        let added = match self.seen {
            None => 0,
            Some((before, length)) if before == generation && bytes >= length => bytes - length,
            Some(_) => bytes,
        };
        self.seen = Some((generation, bytes));
        self.added = self.added.saturating_add(added);
        self.latest = Some((now_ms, self.added));
        let step_ms = self.window_ms / GROWTH_POINTS;
        if self
            .points
            .back()
            .is_none_or(|(at, _)| now_ms.saturating_sub(*at) >= step_ms.max(1))
        {
            self.points.push_back((now_ms, self.added));
        }
        while self
            .points
            .get(1)
            .is_some_and(|(at, _)| at.saturating_add(self.window_ms) <= now_ms)
        {
            self.points.pop_front();
        }
    }

    fn rate(&self) -> Result<LogGrowth, GrowthUnknown> {
        if let Some(developer) = &self.unreadable {
            return Err(GrowthUnknown::Unreadable {
                developer: developer.clone(),
            });
        }
        match (self.points.front(), self.latest) {
            (Some((from, before)), Some((until, added))) if until > *from => Ok(LogGrowth {
                bytes: added.saturating_sub(*before),
                over_ms: until - from,
            }),
            _ => Err(GrowthUnknown::Unmeasured),
        }
    }
}

/// What the thread, the scrub and the ledger share.
pub(in crate::global) struct WalShared {
    database: Arc<RuntimeDatabase>,
    policy: LedgerWalPolicy,
    stop: LedgerScrubStop,
    /// The same kind of latch, raised by the thread as the last thing it does.
    ended: LedgerScrubStop,
    /// The log's length after the latest round, 0 for one that the next commit starts again, or
    /// [`UNMEASURED`].
    bytes: AtomicU64,
    /// Since 0.12.200: whether the latest round left the log copied back ([`Self::not_copied_back`]).
    copied_back: AtomicBool,
    /// Since 0.12.200: the scrub's whole-file check reads a table, whose snapshot holds the log.
    check_reads: AtomicBool,
    /// Since 0.12.205: how fast the log grows; `None`: the policy names no window for it.
    growth: Option<Mutex<Growth>>,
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
        let growth =
            (policy.growth_window_ms > 0).then(|| Mutex::new(Growth::new(policy.growth_window_ms)));
        Arc::new(Self {
            database,
            policy,
            growth,
            stop: LedgerScrubStop::new(),
            ended: LedgerScrubStop::new(),
            bytes: AtomicU64::new(UNMEASURED),
            copied_back: AtomicBool::new(false),
            check_reads: AtomicBool::new(false),
            interrupt: Mutex::new(None),
            reports: Mutex::new(Vec::new()),
        })
    }

    /// The log's length as the latest round measured it, 0 once it is copied whole and no commit has
    /// touched it since. Without a round (none has run yet, the thread did not start, or it ended) the
    /// log's file is measured, which is never shorter; `None` when that cannot be read.
    pub(super) fn length(&self) -> Option<u64> {
        match self.bytes.load(Ordering::Relaxed) {
            UNMEASURED => self.database.wal_file_bytes(operation()).ok(),
            bytes => Some(bytes),
        }
    }

    /// Whether the log is longer than `limit`; a length that cannot be read counts as longer.
    fn over(&self, limit: u64) -> Option<WalOverLimit> {
        let bytes = self.length();
        bytes
            .is_none_or(|bytes| bytes > limit)
            .then_some(WalOverLimit { bytes, limit })
    }

    /// Whether the log is longer than `ledger_observer.wal_limit_bytes`, its ordinary limit.
    pub(super) fn over_limit(&self) -> Option<WalOverLimit> {
        self.over(self.policy.limit_bytes)
    }

    /// Whether the log is longer than the whole-file check lets it grow while it reads a table
    /// (`ledger_observer.scrub_whole_file_check_wal_limit_bytes`).
    pub(super) fn over_check_limit(&self) -> Option<WalOverLimit> {
        self.over(self.policy.check_limit_bytes)
    }

    /// Whether what a snapshot held is still in the log: the latest round did not copy it whole, or
    /// the log, copied whole, is longer than its ordinary limit and commits go on adding to it.
    /// Without a round a log's file longer than that limit is taken for it.
    pub(super) fn not_copied_back(&self) -> Option<WalOverLimit> {
        if self.bytes.load(Ordering::Relaxed) == UNMEASURED {
            return self.over_limit();
        }
        (!self.copied_back.load(Ordering::Relaxed)).then(|| WalOverLimit {
            bytes: self.length(),
            limit: self.policy.limit_bytes,
        })
    }

    /// The whole-file check begins (`true`) or has ended a table.
    pub(super) fn set_check_reads(&self, reads: bool) {
        self.check_reads.store(reads, Ordering::Relaxed);
    }

    /// How often the log is copied, and measured (`ledger_observer.wal_checkpoint_interval_ms`).
    pub(super) fn checkpoint_interval_ms(&self) -> u64 {
        self.policy.checkpoint_interval_ms
    }

    /// How long a log over its limit goes unsaid (`ledger_observer.wal_over_limit_ms`).
    pub(super) fn over_limit_ms(&self) -> u64 {
        self.policy.over_limit_ms
    }

    /// The log's limit while the whole-file check reads a table
    /// (`ledger_observer.scrub_whole_file_check_wal_limit_bytes`).
    pub(super) fn check_limit_bytes(&self) -> u64 {
        self.policy.check_limit_bytes
    }

    /// Since 0.12.205: whether the log's growth is measured at all.
    pub(super) fn measures_growth(&self) -> bool {
        self.growth.is_some()
    }

    /// Since 0.12.205: how fast commits lengthened the log lately.
    pub(super) fn growth(&self) -> Result<LogGrowth, GrowthUnknown> {
        self.growth
            .as_ref()
            .map_or(Err(GrowthUnknown::Unmeasured), |growth| lock(growth).rate())
    }

    /// Takes the log as a copy left it into the measure of its growth.
    fn copy_seen(&self, copy: WalCopy) {
        if let Some(growth) = &self.growth {
            let generation = self.database.wal_generation(operation());
            let now_ms = self.policy.clock.now_ms();
            lock(growth).saw(now_ms, &generation, copy.wal_bytes());
        }
    }

    /// Sets whether the shared connection's commits copy the log; waits for that connection.
    fn commits_copy(&self, checkpoint: CommitCheckpoint) -> RuntimeDatabaseResult<()> {
        let connection = self.database.connection(operation())?;
        self.database
            .set_commit_checkpoint(&connection, checkpoint, operation())
    }

    /// One edge of a stretch, or without an edge that it goes on: a record of the ledger and a
    /// report for actingd.
    fn say(
        &self,
        queue: &CaptureQueue,
        outcome: Outcome,
        edge: Option<LedgerSegmentEdge>,
        developer: String,
    ) {
        let mut outcome = outcome.operation(operation());
        if let Some(edge) = edge {
            outcome = outcome.segment_edge(edge);
        }
        queue.capture_stretch(outcome.clone(), edge);
        lock(&self.reports).push(LedgerStorageReport { outcome, developer });
    }

    /// The start of a stretch of failed copies, with its `cause`.
    fn say_failed(&self, queue: &CaptureQueue, cause: Outcome, developer: String) {
        self.say(
            queue,
            Outcome::new(LedgerCode::LedgerWalCheckpointFailed).caused_by(cause),
            Some(LedgerSegmentEdge::Started),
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
            Err(NotTakenOver { cause, developer }) => {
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

    /// The close, after the writer, and the end of an open that failed: raises the stop, ends the
    /// wait, interrupts a copy in progress at its next page and joins the thread (a panic of it was
    /// its report already), within `bound`. A thread that has not ended then is left behind with
    /// its connection: it copies nothing more once it sees the stop, and what the log holds the
    /// next open copies. Then the shared connection copies at its commits again, for whoever still
    /// uses it. A writer the close left behind still holds that connection, and the process ends:
    /// it is not waited for. Returns the reports nobody took, a thread left behind the last.
    pub(in crate::global) fn finish(self, bound: &CloseBound) -> Vec<LedgerStorageReport> {
        let shared = &self.shared;
        shared.stop.raise();
        shared.policy.clock.wake();
        if let Some(interrupt) = lock(&shared.interrupt).as_ref() {
            interrupt.interrupt();
        }
        if let Some(thread) = self.thread {
            match bound.wait(|wait| shared.ended.wait_timeout(wait).then_some(())) {
                Ok(()) => {
                    let _panicked = thread.join();
                }
                Err(spent) => lock(&shared.reports).push(left_behind(spent.timeout)),
            }
        }
        if let Ok(connection) = shared.database.try_connection(operation()) {
            let _unchanged = shared.database.set_commit_checkpoint(
                &connection,
                CommitCheckpoint::Automatic,
                operation(),
            );
        }
        std::mem::take(&mut lock(&shared.reports))
    }
}

/// The report of a thread that did not end within the close bound: `ledger_close_timeout`, its
/// stage this copy.
fn left_behind(timeout: Duration) -> LedgerStorageReport {
    let stage = operation();
    LedgerStorageReport {
        outcome: Outcome::new(LedgerCode::LedgerCloseTimeout)
            .operation(stage)
            .timeout_ms(timeout)
            .stage(stage),
        developer: format!("timeout_ms={} stage={stage}", timeout.as_millis()),
    }
}

/// Why the copy was not taken over from the commits: the cause the report names, and its
/// developer text.
struct NotTakenOver {
    cause: Outcome,
    developer: String,
}

/// Opens the thread's connection, stops the commits' copying and starts the thread. On a failure
/// the commits copy as before, and its cause and developer text are returned.
fn take_over(
    shared: &Arc<WalShared>,
    queue: &Arc<CaptureQueue>,
) -> Result<JoinHandle<()>, NotTakenOver> {
    let checkpointer = shared
        .database
        .wal_checkpointer(operation())
        .map_err(|error| {
            let (cause, developer) = database_cause(&error);
            NotTakenOver { cause, developer }
        })?;
    shared
        .commits_copy(CommitCheckpoint::Never)
        .map_err(|error| {
            let restored = shared.commits_copy(CommitCheckpoint::Automatic);
            let (cause, developer) = database_cause(&error);
            NotTakenOver {
                cause,
                developer: format!("{developer}; {}", restored_text(&restored)),
            }
        })?;
    let (thread_shared, thread_queue) = (Arc::clone(shared), Arc::clone(queue));
    spawn_fault(shared.database.root())
        .and_then(|()| {
            thread::Builder::new()
                .name("actingcommand-ledger-wal".to_owned())
                .spawn(move || run(&thread_shared, &thread_queue, checkpointer))
        })
        .map_err(|error| {
            let restored = shared.commits_copy(CommitCheckpoint::Automatic);
            NotTakenOver {
                cause: Outcome::new(LedgerCode::WriterSpawnFailed).operation(operation()),
                developer: format!(
                    "segment_edge=started cause={} {error}; {}",
                    LedgerCode::WriterSpawnFailed.as_str(),
                    restored_text(&restored)
                ),
            }
        })
}

fn restored_text(restored: &RuntimeDatabaseResult<()>) -> String {
    match restored {
        Ok(()) => "restore=ok".to_owned(),
        Err(error) => format!("restore={error}"),
    }
}

#[cfg(not(test))]
fn spawn_fault(_root: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Tests: whether the operating system refuses the thread of the writer of `root`.
#[cfg(test)]
fn spawn_fault(root: &Path) -> std::io::Result<()> {
    if lock(threadless_roots())
        .iter()
        .any(|refused| refused == root)
    {
        return Err(std::io::Error::other("ledger-wal-fixture"));
    }
    Ok(())
}

/// Tests: the roots whose writers get no thread for the copy.
#[cfg(test)]
fn threadless_roots() -> &'static Mutex<Vec<std::path::PathBuf>> {
    static ROOTS: std::sync::OnceLock<Mutex<Vec<std::path::PathBuf>>> = std::sync::OnceLock::new();
    ROOTS.get_or_init(Default::default)
}

/// Tests: while armed for a state root, the operating system refuses the background copy's thread
/// of a writer opened there.
#[cfg(test)]
pub(in crate::global) struct LedgerWalSpawnFaultGate {
    root: std::path::PathBuf,
}

#[cfg(test)]
impl LedgerWalSpawnFaultGate {
    /// Arms the gate for `state_root`, an existing directory.
    pub(in crate::global) fn arm(state_root: &Path) -> std::io::Result<Self> {
        let root = state_root.canonicalize()?;
        lock(threadless_roots()).push(root.clone());
        Ok(Self { root })
    }
}

#[cfg(test)]
impl Drop for LedgerWalSpawnFaultGate {
    fn drop(&mut self) {
        lock(threadless_roots()).retain(|refused| *refused != self.root);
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
        self.shared.ended.raise();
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
        shared.copy_seen(copy);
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
    /// The log's length when it was last said to be over its limit; `None`: not said.
    said_bytes: Option<u64>,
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
            // Another connection's checkpoint was under way: what was measured before stands. The
            // log's file says its largest use so far, which one long check leaves far over the limit.
            Ok(None) => shared.length(),
            Err(_) => shared.database.wal_file_bytes(operation()).ok(),
        };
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
        // So nothing of such a log is in use, however long it has grown.
        let in_use = if settled { Some(0) } else { bytes };
        shared
            .bytes
            .store(in_use.unwrap_or(UNMEASURED), Ordering::Relaxed);
        let copied_whole =
            matches!(copied, Ok(Some(copy)) if copy.copied_frames() == copy.wal_frames());
        let short = in_use.is_some_and(|bytes| bytes <= shared.policy.limit_bytes);
        shared
            .copied_back
            .store(copied_whole && short, Ordering::Relaxed);
        // While the whole-file check reads a table the log may be as long as that check lets it.
        let limit = if shared.check_reads.load(Ordering::Relaxed) {
            shared.policy.check_limit_bytes
        } else {
            shared.policy.limit_bytes
        };
        // A length that cannot be read neither starts a stretch nor ends one.
        if let Some(bytes) = bytes {
            let over = !settled && bytes > limit;
            self.watch_length(shared, queue, (over, bytes), limit, now_ms);
        }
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
                    Some(LedgerSegmentEdge::Ended),
                    format!("segment_edge=ended elapsed_ms={elapsed_ms}"),
                );
            }
            _ => {}
        }
    }

    /// The stretch starts once the log has been over its limit for the policy's time and ends at
    /// the first round it is not. While it lasts it is said again, without an edge, each time the
    /// log is at least twice as long as when it was last said: a log that goes on growing stays
    /// visible, in as many records as it doubles.
    fn watch_length(
        &mut self,
        shared: &WalShared,
        queue: &CaptureQueue,
        (over, bytes): (bool, u64),
        limit: u64,
        now_ms: u64,
    ) {
        let (edge, since) = if over {
            let since = *self.over_since.get_or_insert(now_ms);
            let edge = match self.said_bytes {
                None if now_ms.saturating_sub(since) >= shared.policy.over_limit_ms => {
                    Some(LedgerSegmentEdge::Started)
                }
                Some(said) if bytes >= said.saturating_mul(2) => None,
                _ => return,
            };
            self.said_bytes = Some(bytes);
            (edge, since)
        } else {
            let since = self.over_since.take().unwrap_or(now_ms);
            if self.said_bytes.take().is_none() {
                return;
            }
            (Some(LedgerSegmentEdge::Ended), since)
        };
        let elapsed_ms = now_ms.saturating_sub(since);
        let word = match edge {
            Some(LedgerSegmentEdge::Started) => "segment_edge=started ",
            Some(LedgerSegmentEdge::Ended) => "segment_edge=ended ",
            None => "",
        };
        shared.say(
            queue,
            Outcome::new(LedgerCode::LedgerWalOverLimit)
                .limit_bytes(limit)
                .elapsed_ms(elapsed_ms)
                .actual_bytes(bytes),
            edge,
            format!("{word}wal_bytes={bytes} limit_bytes={limit} elapsed_ms={elapsed_ms}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One copy a second over a window of a minute, each leaving the log in a stretch and a length.
    struct Copies {
        growth: Growth,
        now_ms: u64,
    }

    impl Copies {
        fn saw(&mut self, stretch: u32, bytes: u64) {
            self.growth.saw(self.now_ms, &Ok(Some(stretch)), bytes);
            self.now_ms += 1_000;
        }

        /// What was added, and over how long.
        fn added(&self) -> (u64, u64) {
            let growth = self.growth.rate().expect("two copies have seen the log");
            (growth.bytes, growth.over_ms)
        }
    }

    #[test]
    fn scrub_f3_the_logs_growth_is_what_commits_added_however_often_it_started_again() {
        let mut copies = Copies {
            growth: Growth::new(60_000),
            now_ms: 0,
        };
        assert_eq!(copies.growth.rate(), Err(GrowthUnknown::Unmeasured));
        // What the log held before the first copy is nobody's growth.
        copies.saw(7, 900);
        assert_eq!(copies.growth.rate(), Err(GrowthUnknown::Unmeasured));
        copies.saw(7, 1_000);
        assert_eq!(copies.added(), (100, 1_000));
        // Started again, it holds only what was added since: shorter than before, unchanged, longer
        // than before and as long as before.
        copies.saw(8, 50);
        copies.saw(8, 50);
        assert_eq!(copies.added(), (150, 3_000));
        copies.saw(9, 200);
        copies.saw(10, 200);
        assert_eq!(copies.added(), (550, 5_000));

        // A quiet minute later nothing of that is recent.
        while copies.now_ms <= 70_000 {
            copies.saw(10, 200);
        }
        assert_eq!(copies.added(), (0, 60_000));

        // A copy whose stretch cannot be read says so, and the measure begins anew after it.
        let directory = tempfile::tempdir().expect("a directory");
        let unreadable = RuntimeDatabase::open_existing(&directory.path().join("none"), true)
            .map(|_| ())
            .expect_err("no database there");
        copies.growth.saw(copies.now_ms, &Err(unreadable), 300);
        assert!(matches!(
            copies.growth.rate(),
            Err(GrowthUnknown::Unreadable { .. })
        ));
        copies.saw(10, 400);
        assert_eq!(copies.growth.rate(), Err(GrowthUnknown::Unmeasured));
        copies.saw(10, 500);
        assert_eq!(copies.added(), (100, 1_000));
    }
}
