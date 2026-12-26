// SPDX-License-Identifier: AGPL-3.0-only

//! The line of the requests' times (since 0.12.189; the coordinator's rulings of 12-26;
//! `contracts/scheduling/README.md`, "The line of the requests' times"): one line of the daemon's
//! log a minute, saying by request kind how many requests the Runtime handled and how long they
//! took, and, for the reads that wait behind a policy cycle, how much of it was waiting for a lock
//! and how much the read's own work. A minute without a request writes no line; nothing is written
//! to the ledger, and nothing of a request but its kind and its times is kept.
//!
//! A connection's requests are handled one after another on the connection's own thread, so what a
//! request waited for its locks is summed on that thread ([`lock_for_read`]) and taken when the
//! request's handling ends ([`take_lock_waited`]). The sums' lock is a leaf: nothing is taken and
//! nothing is written while it is held.

use super::policy_dispatch::lock_waited;
use super::requests::ConnectionTiming;
use super::*;
use crate::codes::HostLocation;
use actingcommand_contract::RuntimeOperationKind;
use std::cell::Cell;
use std::sync::PoisonError;

/// The least time between two lines.
const LINE_INTERVAL_MS: u64 = 60_000;

thread_local! {
    /// What this thread waited for the locks [`lock_for_read`] took since it was last asked, in
    /// microseconds.
    static LOCK_WAITED_MICROS: Cell<u64> = const { Cell::new(0) };
}

/// `lock` for one of the locks a read of [`lock_waits_timed`] can wait for behind a policy cycle,
/// another read or a run's record: the scheduler workbench's state, the policy outcome gate, the
/// policy, the fact write gate and, where it is taken without that gate, the fact store. The lock
/// is taken where `lock` took it and its guard is the caller's; the wait for it is added to this
/// thread's.
pub(super) fn lock_for_read<T>(
    mutex: &Mutex<T>,
    operation: HostLocation,
) -> RuntimeHostResult<MutexGuard<'_, T>> {
    #[cfg(test)]
    run_at_read_lock_for_test();
    let mut waited = 0;
    let guard = lock_waited(mutex, operation, &mut waited)?;
    LOCK_WAITED_MICROS.set(LOCK_WAITED_MICROS.get().saturating_add(waited));
    Ok(guard)
}

/// What this thread waited for its reads' locks since the last call, in microseconds.
pub(super) fn take_lock_waited() -> u64 {
    LOCK_WAITED_MICROS.take()
}

/// Whether a request of `kind` takes every lock it can wait long for through [`lock_for_read`], so
/// that its line tells the waits from its own work. Every other kind's line gives its whole time
/// alone: `EditGoal` reads the goal page as `GoalView` does, and its write's own wait is not timed.
const fn lock_waits_timed(kind: RuntimeOperationKind) -> bool {
    matches!(
        kind,
        RuntimeOperationKind::ScheduleExplanation
            | RuntimeOperationKind::PackScheduleView
            | RuntimeOperationKind::GoalView
            | RuntimeOperationKind::GoalPageView
            | RuntimeOperationKind::PoolView
    )
}

/// Microseconds as milliseconds with three decimals.
fn milliseconds(micros: u64) -> String {
    format!("{}.{:03}", micros / 1_000, micros % 1_000)
}

/// A time of a kind's requests: their sum and the longest.
#[derive(Debug, Default)]
struct Spent {
    micros: u64,
    max_micros: u64,
}

impl Spent {
    fn add(&mut self, micros: u64) {
        self.micros = self.micros.saturating_add(micros);
        self.max_micros = self.max_micros.max(micros);
    }
}

/// The requests of one kind since the last line.
#[derive(Debug, Default)]
struct KindSums {
    count: u64,
    lock_wait: Spent,
    own: Spent,
    total: Spent,
}

impl KindSums {
    /// The kind's part of the line.
    fn entry(&self, kind: RuntimeOperationKind) -> String {
        let count = self.count;
        let total_max = milliseconds(self.total.max_micros);
        if lock_waits_timed(kind) {
            format!(
                "{kind:?}=count:{count},lock_wait_ms:{},lock_wait_max_ms:{},own_ms:{},\
                 own_max_ms:{},total_max_ms:{total_max}",
                milliseconds(self.lock_wait.micros),
                milliseconds(self.lock_wait.max_micros),
                milliseconds(self.own.micros),
                milliseconds(self.own.max_micros),
            )
        } else {
            format!(
                "{kind:?}=count:{count},total_ms:{},total_max_ms:{total_max}",
                milliseconds(self.total.micros),
            )
        }
    }
}

/// The requests handled since the last line, by kind: at most one entry per kind of
/// `RuntimeOperationKind`. Its times are milliseconds of one monotonic clock.
#[derive(Debug, Default)]
pub(crate) struct RequestTimingLines {
    window_started_ms: u64,
    kinds: BTreeMap<RuntimeOperationKind, KindSums>,
}

impl RequestTimingLines {
    /// One handled request of `kind`: its whole time and what of it waited for its locks.
    pub(crate) fn record(
        &mut self,
        kind: RuntimeOperationKind,
        total_micros: u64,
        lock_waited_micros: u64,
    ) {
        let sums = self.kinds.entry(kind).or_default();
        sums.count = sums.count.saturating_add(1);
        sums.lock_wait.add(lock_waited_micros);
        sums.own
            .add(total_micros.saturating_sub(lock_waited_micros));
        sums.total.add(total_micros);
    }

    /// The line of the window that ends at `now_ms`, a minute or more after it began, and the next
    /// window begins; none while the minute has not passed, and none for a window without a
    /// request.
    pub(crate) fn flush(&mut self, now_ms: u64) -> Option<String> {
        let window_ms = now_ms.saturating_sub(self.window_started_ms);
        if window_ms < LINE_INTERVAL_MS {
            return None;
        }
        self.window_started_ms = now_ms;
        let kinds = std::mem::take(&mut self.kinds);
        if kinds.is_empty() {
            return None;
        }
        let entries = kinds
            .iter()
            .map(|(kind, sums)| sums.entry(*kind))
            .collect::<Vec<_>>()
            .join(" ");
        Some(format!(
            "actingd request_timing window_ms={window_ms} {entries}"
        ))
    }
}

/// The host's sums, and the start their milliseconds count from (memory only).
pub(super) struct RequestTimings {
    started: Instant,
    lines: Mutex<RequestTimingLines>,
}

impl RequestTimings {
    pub(super) fn new() -> Self {
        Self {
            started: Instant::now(),
            lines: Mutex::new(RequestTimingLines::default()),
        }
    }

    /// Counts the request of `kind` its connection just handled. A request the Runtime did not
    /// begin to handle (refused before it, or answered again from the connection's cache) has no
    /// time and is not counted.
    pub(super) fn note(&self, kind: RuntimeOperationKind, timing: &ConnectionTiming) {
        if let Some(total_micros) = timing.dispatch_micros() {
            self.lines()
                .record(kind, total_micros, timing.lock_waited_micros());
        }
    }

    fn line_at(&self, now_ms: u64) -> Option<String> {
        self.lines().flush(now_ms)
    }

    fn lines(&self) -> MutexGuard<'_, RequestTimingLines> {
        self.lines.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl HostShared {
    /// Writes the line of the requests' times when a minute has passed since the last one. The
    /// daemon's monitor calls it with each look at the host's health, holding no lock. Like the
    /// line of a policy cycle, a failed write does not stop the daemon.
    pub(super) fn report_request_timing(&self) {
        let timings = &self.request_timings;
        let now_ms = u64::try_from(timings.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        if let Some(line) = timings.line_at(now_ms) {
            let _ = writeln!(std::io::stdout(), "{line}");
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: what this thread runs as a read reaches one of its locks, before the wait for it
    /// begins.
    static AT_READ_LOCK_FOR_TEST: RefCell<Option<Box<dyn FnMut()>>> =
        const { RefCell::new(None) };
}

#[cfg(test)]
fn run_at_read_lock_for_test() {
    AT_READ_LOCK_FOR_TEST.with_borrow_mut(|step| {
        if let Some(step) = step {
            step();
        }
    });
}

/// Tests: `step` runs on this thread each time a read reaches one of its locks, before the wait for
/// it begins; `None` ends it.
#[cfg(test)]
pub(crate) fn set_at_read_lock_for_test(step: Option<Box<dyn FnMut()>>) {
    AT_READ_LOCK_FOR_TEST.set(step);
}

#[cfg(test)]
impl RuntimeHost {
    /// `request` handled and counted on this thread as its connection's thread handles and counts
    /// it.
    pub(crate) fn process_request_timed_for_test(
        &self,
        request: &RuntimeRequest,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<RuntimeReceipt> {
        let shared =
            self.shared_ref(crate::codes::test_spellings::TestLocation::ProcessTestRequest)?;
        let mut timing = ConnectionTiming::default();
        let receipt =
            shared.process_request_observed(request, connection_id, Some(&mut timing), None);
        shared
            .request_timings
            .note(request.operation().kind(), &timing);
        receipt
    }

    /// The line of the requests' times as the daemon would write it `now_ms` after the start.
    pub(crate) fn request_timing_line_for_test(
        &self,
        now_ms: u64,
    ) -> RuntimeHostResult<Option<String>> {
        Ok(self
            .shared_ref(crate::codes::test_spellings::TestLocation::ProcessTestRequest)?
            .request_timings
            .line_at(now_ms))
    }

    /// `read` run on this thread while another holds the policy lock, which it lets go only once
    /// the read has reached its first lock; this thread's lap clock passes `delay` in that lock's
    /// wait. The bound ends only a test whose read never reaches a timed lock.
    pub(crate) fn read_behind_held_policy_for_test<T>(
        &self,
        delay: Duration,
        read: impl FnOnce() -> T,
    ) -> RuntimeHostResult<T> {
        let policy = self
            .shared_ref(crate::codes::test_spellings::TestLocation::ProcessTestRequest)?
            .policy()?;
        let (held, is_held) = std::sync::mpsc::channel();
        let (reached, is_reached) = std::sync::mpsc::channel();
        thread::scope(|scope| {
            scope.spawn(move || {
                let _policy = policy.lock().expect("the policy lock");
                held.send(())
                    .expect("the reading thread waits for the hold");
                let _ = is_reached.recv_timeout(Duration::from_secs(30));
            });
            is_held.recv().expect("the policy lock is held");
            set_at_read_lock_for_test(Some(Box::new(move || {
                let _ = reached.send(());
                crate::policy_host::plan_cycle_stretch_delay_for_test(
                    crate::policy_host::CycleStretch::GatesWait,
                    delay,
                );
            })));
            let read = read();
            set_at_read_lock_for_test(None);
            Ok(read)
        })
    }
}
