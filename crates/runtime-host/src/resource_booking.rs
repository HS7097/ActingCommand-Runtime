// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B2 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
//! `contracts/resource-readings.md`, "Bookings"): what one event does to an instance's resource
//! book `session.book` (B1's record): a run's end, by its package's `resource_bookings`, and an
//! event outside a run that stops the book (a start, a takeover, a client's own input). The plan
//! is pure: the host reads the book and each key's active real record in one hold of the fact write
//! gate and publishes what the plan wrote (`host/resource_book.rs`). Only booked, never used: no
//! reader of an evaluation reads the book in this slice.
//!
//! A run's end, key by key (every key it books, every key its adjustments change, every key its
//! dispatch's task consumes or produces in the instance's pools):
//!
//! - **Booked**: the run succeeded on an outcome every booking of the key lists (or, without a
//!   booking of the key, an adjustment of it went into the book, ruling 10). Its changes, in the
//!   order they were confirmed (a booking of the run at the run's end), are booked on the row in
//!   force whose base is still the key's active record; else on a new row whose base is that record,
//!   when it was observed since this start and no row of the key rests on it already; when the
//!   record is the run's own (a reading or an adjustment the run wrote), only the changes confirmed
//!   after it are booked, on a new row on it. A run that books counts one run even with no change.
//!   A run past the fewest `max_runs` of the key's bookings books nothing and ends the row
//!   (`max_runs`); a change that would take the booked value below 0 at one of its steps, or past
//!   an integer, books nothing and ends the row (`underflow`).
//! - **Not booked** (a failure, a cancellation, an outcome a booking does not list, a key the run
//!   changes with no booking, a run that could not book): a row in force on the active record ends
//!   (`run_unbooked`); otherwise, for a key the book holds or the run books, the active record is
//!   held (`run_unbooked`) so no row opens on it, unless a row of the key rests on it already or it
//!   is the run's own record (the run's reading always wins). A run that failed at its entry (its
//!   main package executed no step) changes nothing.
//!
//! The declared numbers (an amount, `max_runs`) are never stored: a row holds what was booked.

use actingcommand_contract::{
    ResourceAdjustmentDirection, ResourceBook, ResourceBookEndReason, ResourceBookRow,
    ResourceBookRowEnd, ResourceBookState, ResourceBookWrite, ResourceBookingDeclaration,
};
use actingcommand_policy::{CompiledCatalog, ObservationRef, PoolValueSource, ScopeSelector};
use std::collections::{BTreeMap, BTreeSet};

/// Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, ruling 12): the keys a run of the
/// task `task_id` of `catalog` may change on the instance `alias` by what the catalog says of it:
/// the key of each pool it consumes or produces that reads a `ledger_fact` of one key in exactly
/// that instance's scope. A run that books none of them stops their rows. A task the catalog does
/// not hold names none.
pub(crate) fn catalog_book_keys(
    catalog: &CompiledCatalog,
    task_id: &str,
    alias: &str,
) -> BTreeSet<String> {
    let Some(task) = catalog.dispatch_task(task_id) else {
        return BTreeSet::new();
    };
    let pools = &catalog.catalog().pools.pools;
    task.consumes
        .iter()
        .chain(&task.produces)
        .filter_map(|effect| pools.iter().find(|pool| pool.id == effect.pool_id))
        .filter_map(|pool| {
            let ScopeSelector::Instance { instance_id } = &pool.scope else {
                return None;
            };
            let ObservationRef::Fact { fact_key } = &pool.observation else {
                return None;
            };
            (instance_id == alias
                && matches!(pool.value_source, PoolValueSource::LedgerFact { .. }))
            .then(|| fact_key.clone())
        })
        .collect()
}

/// A key's active real record as a book write reads it, in the hold of the gate it writes in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BookBase {
    /// The record's `fact.published` event, its identifier's text.
    pub(crate) event: String,
    /// What it holds: `None` for anything but an integer of 0 or more.
    pub(crate) value: Option<i64>,
    pub(crate) observed_at_unix_ms: u64,
    /// The run being booked wrote it (a reading or an adjustment of its own).
    pub(crate) own: bool,
}

/// One change a run made to a key: when it was confirmed (the Runtime-clock or device capture
/// instant in Unix ms), a gain or a loss, and how much.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BookChange {
    pub(crate) at_unix_ms: u64,
    pub(crate) direction: ResourceAdjustmentDirection,
    pub(crate) amount: u64,
}

/// What one run's end gives its instance's book.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RunBooking {
    /// The run's identifier's text (`first_run`, `last_run`, `end_by`).
    pub(crate) run: String,
    /// The outcome key the run's committed terminal selected; `None` unless it succeeded.
    pub(crate) outcome_key: Option<String>,
    /// The run failed at its entry: its main package executed no step.
    pub(crate) at_entry: bool,
    /// Its package's bookings.
    pub(crate) bookings: Vec<ResourceBookingDeclaration>,
    /// Each confirmation of an operation a booking counts, in order: its frame's capture instant
    /// in Unix ms and the operation.
    pub(crate) confirmations: Vec<(u64, String)>,
    /// Ruling 10: the changes its adjustments read of keys whose row was in force, by key, which
    /// went into the book instead of the key's record.
    pub(crate) diverted: BTreeMap<String, Vec<BookChange>>,
    /// The other keys it may have changed: its adjustments' keys and (a scheduled run) the keys of
    /// the instance's pools its dispatch's task consumes or produces.
    pub(crate) changed: BTreeSet<String>,
}

impl RunBooking {
    /// Every key the run's end reads and may write.
    pub(crate) fn keys(&self) -> BTreeSet<String> {
        self.bookings
            .iter()
            .map(|booking| booking.fact_key.clone())
            .chain(self.diverted.keys().cloned())
            .chain(self.changed.iter().cloned())
            .collect()
    }
}

/// What one write of the book is, and what the host records beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BookWrite {
    /// The write's word in its snapshot id: `booked` when a run booked a key, else the reason of
    /// the first row it stopped.
    pub(crate) write: ResourceBookWrite,
    /// The keys whose row ended `underflow`, each with the runs its row had booked: a Warning
    /// `resource_book_underflow` each.
    pub(crate) underflows: Vec<(String, u32)>,
    /// The keys whose row the format could not take (its bound of keys): a Warning
    /// `resource_book_unwritten` each.
    pub(crate) unwritten: Vec<String>,
}

/// A row ended by `reason` (by `by`): as it was, its state `ended`.
fn ended(
    row: &ResourceBookRow,
    reason: ResourceBookEndReason,
    by: Option<&str>,
) -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::Ended,
        end: Some(ResourceBookRowEnd {
            reason,
            by: by.map(str::to_owned),
        }),
        ..row.clone()
    }
}

/// A row of no run on `base`, in `state` for `reason` (by `by`), at `now`.
fn on_base(
    base: &BookBase,
    value: i64,
    state: ResourceBookState,
    end: Option<(ResourceBookEndReason, Option<&str>)>,
    now_unix_ms: u64,
) -> ResourceBookRow {
    ResourceBookRow {
        state,
        base_event: base.event.clone(),
        base_value: value,
        base_observed_at_unix_ms: base.observed_at_unix_ms,
        gains: 0,
        losses: 0,
        value,
        runs: 0,
        first_run: None,
        last_run: None,
        as_of_unix_ms: now_unix_ms,
        end: end.map(|(reason, by)| ResourceBookRowEnd {
            reason,
            by: by.map(str::to_owned),
        }),
    }
}

/// Whether `row` is in force on `base`: the row books on the key's active record.
fn live(row: Option<&ResourceBookRow>, base: Option<&BookBase>) -> bool {
    matches!((row, base), (Some(row), Some(base))
        if row.state == ResourceBookState::InForce && row.base_event == base.event)
}

/// The run's changes of one key, in the order they were confirmed: each confirmation of an
/// operation a booking of the key counts (bookings in declaration order), each diverted
/// adjustment, and each booking of the run at the run's end (`end_unix_ms`).
fn changes(
    run: &RunBooking,
    declared: &[&ResourceBookingDeclaration],
    fact_key: &str,
    end_unix_ms: u64,
) -> Vec<BookChange> {
    let mut changes = Vec::new();
    for (at_unix_ms, operation) in &run.confirmations {
        for booking in declared {
            if booking.operation_id() == Some(operation.as_str()) {
                changes.push(BookChange {
                    at_unix_ms: *at_unix_ms,
                    direction: booking.direction,
                    amount: booking.amount,
                });
            }
        }
    }
    changes.extend(run.diverted.get(fact_key).into_iter().flatten().copied());
    for booking in declared {
        if booking.operation_id().is_none() {
            changes.push(BookChange {
                at_unix_ms: end_unix_ms,
                direction: booking.direction,
                amount: booking.amount,
            });
        }
    }
    // A stable sort: changes of one instant keep the order above.
    changes.sort_by_key(|change| change.at_unix_ms);
    changes
}

/// `changes` booked step by step on a value of `value`, gains and losses apart: the new value
/// and the sums, or `None` when a step leaves the range (below 0, or past an integer).
fn booked(value: i64, gains: i64, losses: i64, changes: &[BookChange]) -> Option<(i64, i64, i64)> {
    let (mut value, mut gains, mut losses) = (value, gains, losses);
    for change in changes {
        let amount = i64::try_from(change.amount).ok()?;
        match change.direction {
            ResourceAdjustmentDirection::Gain => {
                value = value.checked_add(amount)?;
                gains = gains.checked_add(amount)?;
            }
            ResourceAdjustmentDirection::Consume => {
                value = value.checked_sub(amount).filter(|value| *value >= 0)?;
                losses = losses.checked_add(amount)?;
            }
        }
    }
    Some((value, gains, losses))
}

/// One key's new row after the run, and whether the run booked it; `None` leaves the key as it is.
enum KeyOutcome {
    Booked(ResourceBookRow),
    Stopped(ResourceBookRow, ResourceBookEndReason),
    Underflow(ResourceBookRow, u32),
}

/// Plans a run's end on `book` (see the module documentation), with `bases` the active real record
/// of each of the run's keys, `now_unix_ms` the Runtime clock, `start_unix_ms` the instant this
/// start finished loading the instance facts, and `unreadable` when the stored book could not be
/// read (no row opens then: what was held is not known). `None` when nothing changes.
pub(crate) fn book_run(
    book: &mut ResourceBook,
    run: &RunBooking,
    bases: &BTreeMap<String, BookBase>,
    now_unix_ms: u64,
    start_unix_ms: u64,
    unreadable: bool,
) -> Option<BookWrite> {
    if run.at_entry {
        return None;
    }
    let mut write = None;
    let mut underflows = Vec::new();
    let mut unwritten = Vec::new();
    for fact_key in run.keys() {
        let Some(outcome) = book_key(
            book,
            run,
            &fact_key,
            bases,
            now_unix_ms,
            start_unix_ms,
            unreadable,
        ) else {
            continue;
        };
        let (row, word) = match outcome {
            KeyOutcome::Booked(row) => (row, ResourceBookWrite::Booked),
            KeyOutcome::Stopped(row, reason) => (row, ResourceBookWrite::Stopped(reason)),
            KeyOutcome::Underflow(row, runs) => {
                underflows.push((fact_key.clone(), runs));
                (
                    row,
                    ResourceBookWrite::Stopped(ResourceBookEndReason::Underflow),
                )
            }
        };
        if book.set_row(&fact_key, row).is_err() {
            unwritten.push(fact_key);
            continue;
        }
        write = match (write, word) {
            (Some(ResourceBookWrite::Booked), _) | (_, ResourceBookWrite::Booked) => {
                Some(ResourceBookWrite::Booked)
            }
            (None, stopped) => Some(stopped),
            (kept, _) => kept,
        };
    }
    match write {
        Some(write) => Some(BookWrite {
            write,
            underflows,
            unwritten,
        }),
        None if !unwritten.is_empty() => Some(BookWrite {
            write: ResourceBookWrite::Stopped(ResourceBookEndReason::RunUnbooked),
            underflows,
            unwritten,
        }),
        None => None,
    }
}

/// What the run's end does to one key; `None` leaves it as it is.
fn book_key(
    book: &ResourceBook,
    run: &RunBooking,
    fact_key: &str,
    bases: &BTreeMap<String, BookBase>,
    now_unix_ms: u64,
    start_unix_ms: u64,
    unreadable: bool,
) -> Option<KeyOutcome> {
    let declared = run
        .bookings
        .iter()
        .filter(|booking| booking.fact_key == fact_key)
        .collect::<Vec<_>>();
    let base = bases.get(fact_key);
    let row = if unreadable { None } else { book.row(fact_key) };
    let by = Some(run.run.as_str());
    let books = run.outcome_key.as_deref().is_some_and(|outcome_key| {
        if declared.is_empty() {
            run.diverted.contains_key(fact_key)
        } else {
            declared.iter().all(|booking| booking.books_on(outcome_key))
        }
    });
    if books && !unreadable {
        let mut changes = changes(run, &declared, fact_key, now_unix_ms);
        // The row the run books on: the run's own record, the row in force, or a new row on the
        // active record observed since this start that no row rests on yet.
        let on = match (base, row) {
            (Some(base), _) if base.own => base.value.map(|value| {
                changes.retain(|change| change.at_unix_ms > base.observed_at_unix_ms);
                (
                    on_base(base, value, ResourceBookState::InForce, None, now_unix_ms),
                    true,
                )
            }),
            (Some(_), Some(row)) if live(Some(row), base) => Some((row.clone(), false)),
            (Some(base), row)
                if base.observed_at_unix_ms >= start_unix_ms
                    && row.is_none_or(|row| row.base_event != base.event) =>
            {
                base.value.map(|value| {
                    (
                        on_base(base, value, ResourceBookState::InForce, None, now_unix_ms),
                        true,
                    )
                })
            }
            _ => None,
        };
        if let Some((row, new)) = on {
            let most_runs = declared.iter().map(|booking| booking.max_runs).min();
            let runs = row.runs.saturating_add(1);
            if !new && most_runs.is_some_and(|most| runs > most) {
                return Some(KeyOutcome::Stopped(
                    ended(&row, ResourceBookEndReason::MaxRuns, by),
                    ResourceBookEndReason::MaxRuns,
                ));
            }
            let Some((value, gains, losses)) = booked(row.value, row.gains, row.losses, &changes)
            else {
                let runs = row.runs;
                return Some(KeyOutcome::Underflow(
                    ended(&row, ResourceBookEndReason::Underflow, by),
                    runs,
                ));
            };
            return Some(KeyOutcome::Booked(ResourceBookRow {
                state: ResourceBookState::InForce,
                value,
                gains,
                losses,
                runs,
                first_run: row.first_run.clone().or_else(|| by.map(str::to_owned)),
                last_run: by.map(str::to_owned),
                as_of_unix_ms: now_unix_ms,
                end: None,
                ..row
            }));
        }
    }
    // Not booked: a row in force on the active record ends; otherwise the active record of a key
    // the book holds or the run books is held, unless a row rests on it or the run wrote it.
    if live(row, base) {
        return row.map(|row| {
            KeyOutcome::Stopped(
                ended(row, ResourceBookEndReason::RunUnbooked, by),
                ResourceBookEndReason::RunUnbooked,
            )
        });
    }
    let booked_key = row.is_some() || !declared.is_empty() || unreadable;
    let base = base.filter(|base| !base.own)?;
    let value = base.value?;
    if !booked_key || row.is_some_and(|row| row.base_event == base.event) {
        return None;
    }
    Some(KeyOutcome::Stopped(
        on_base(
            base,
            value,
            ResourceBookState::Held,
            Some((ResourceBookEndReason::RunUnbooked, by)),
            now_unix_ms,
        ),
        ResourceBookEndReason::RunUnbooked,
    ))
}

/// Plans an event outside a run that stops the book: each row in force on its key's active record
/// ends with `reason` (by `by`); with `hold_others` (a takeover, a client's own input) every other
/// row whose key's active record has changed since is held on that record, so no row opens on a
/// record the event may have made untrue. Whether anything changed.
pub(crate) fn stop_book(
    book: &mut ResourceBook,
    reason: ResourceBookEndReason,
    by: Option<&str>,
    hold_others: bool,
    bases: &BTreeMap<String, BookBase>,
    now_unix_ms: u64,
) -> bool {
    let rows = book
        .rows()
        .map(|(fact_key, row)| (fact_key.to_owned(), row.clone()))
        .collect::<Vec<_>>();
    let mut changed = false;
    for (fact_key, row) in rows {
        let base = bases.get(&fact_key);
        let next = if row.state == ResourceBookState::InForce
            && (live(Some(&row), base) || !hold_others)
        {
            Some(ended(&row, reason, by))
        } else if hold_others {
            base.filter(|base| base.event != row.base_event)
                .and_then(|base| {
                    base.value.map(|value| {
                        on_base(
                            base,
                            value,
                            ResourceBookState::Held,
                            Some((reason, by)),
                            now_unix_ms,
                        )
                    })
                })
        } else {
            None
        };
        if let Some(next) = next
            && book.set_row(&fact_key, next).is_ok()
        {
            changed = true;
        }
    }
    changed
}
