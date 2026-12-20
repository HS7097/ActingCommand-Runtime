// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B2 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
//! `contracts/resource-readings.md`, "Bookings"): what one event does to an instance's resource
//! book `session.book` (B1's record): a run's end, by its package's `resource_bookings`, and an
//! event outside a run that stops the book (a start, a takeover, an input no run sent). The plan is
//! pure: the host reads the book and each key's active record in one hold of the fact write gate
//! and publishes what the plan wrote (`host/resource_book.rs`). Only booked, never used: no reader
//! of an evaluation reads the book in this slice, and no reading key is ever written by it.
//!
//! A run's end, key by key (every key it books, every key its end published, every key its
//! adjustments or its dispatch's catalog task may change, and, for a run of no catalog task, every
//! key of the book):
//!
//! - **Booked.** The run succeeded on an outcome every booking of the key lists, or, with no
//!   booking of the key, its adjustments wrote the key (rulings 1 and 5: an adjustment is written
//!   back to the key as before and its change booked beside it). Its changes, in the order they
//!   were confirmed (a booking of the run at the run's end, an adjustment's change at its
//!   confirmation), are booked on the row in force that rests on the record the key held before
//!   the run; the row then rests on the run's last write of the key, the real reading it opened on
//!   kept as its base value. A run counts once even with no change. Past the fewest `max_runs` of
//!   the key's bookings the row ends (`max_runs`); a step out of range (below 0, or past the
//!   largest integer) books nothing and ends the row (`underflow`).
//! - **Opened** (rulings 2 and 6). With no such row, a run that books the key opens a new row only
//!   on a real reading (a reading mark's record, never an adjustment's write or a client's
//!   publication) that has not expired: the run's own reading of the key (only the changes
//!   confirmed after it are booked), or a reading observed after everything else that moved on
//!   the instance (this start, the begin of every other activity on it, the last takeover and the
//!   last input no run sent) while no takeover holds it. Otherwise the run books nothing.
//! - **Stopped.** Every other end (a failure, a cancellation, an end by a condition, a reading the
//!   store refused, an outcome a booking does not list, a key the run changes with no booking of
//!   it, a confirmation that could not be counted) ends the row in force that rests on the record
//!   the key held before the run (`run_unbooked`); a run of no catalog task ends every row in force
//!   of a key it does not book (ruling 3). A run that failed at its entry (it checked its entry and
//!   its main package never started) changes nothing.
//! - **Blocked** (the coordinator's rulings of 12-20, the second fix round's ruling 11). A key the
//!   run did not book whose trail starts on the run's own reading, when the run may have changed
//!   the key after that reading (it books the key, its catalog task changes it, it adjusts it, or
//!   it is a run of no catalog task), gets an ended row (`run_unbooked`) on the run's last record
//!   of the key, so no other run opens a row on that reading. A recognition maintenance package's
//!   reading is none of these and opens rows as before.
//!
//! A run the host starts itself (a startup package, a return home, a ladder's rung) never comes
//! here (the second fix round's ruling 12): it books nothing and stops nothing.
//!
//! The declared numbers (an amount, `max_runs`) are never stored: a row holds what was booked.

use actingcommand_contract::{
    FactContent, FactRecord, FactValue, ResourceAdjustmentDirection, ResourceBook,
    ResourceBookEndReason, ResourceBookRow, ResourceBookRowEnd, ResourceBookState,
    ResourceBookWrite, ResourceBookingDeclaration,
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

/// A key's active record as a book write reads it, in the hold of the gate it writes in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BookBase {
    /// The record's `fact.published` event, its identifier's text.
    pub(crate) event: String,
    /// What it holds: `None` for anything but an integer of 0 or more.
    pub(crate) value: Option<i64>,
    pub(crate) observed_at_unix_ms: u64,
    pub(crate) expires_at_unix_ms: Option<u64>,
    /// A real reading (ruling 6): a reading mark's record, a package's or a recognition
    /// maintenance package's (`resource_reading:` its detector); an adjustment's write and a
    /// client's publication are none.
    pub(crate) reading: bool,
}

/// One change a run made to a key: when it was confirmed (the Runtime-clock or device capture
/// instant in Unix ms), a gain or a loss, and how much.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BookChange {
    pub(crate) at_unix_ms: u64,
    pub(crate) direction: ResourceAdjustmentDirection,
    pub(crate) amount: u64,
}

/// What the records one key's run published at its end rest on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TrailRoot {
    /// The key's record from before the run, which the run's first adjustment write of the key
    /// adjusted: its event's text.
    PreRun(String),
    /// A reading of the key the run published itself (the trail's first record): what it read
    /// (`None` for anything but an integer of 0 or more) and when it was observed.
    Reading {
        value: Option<i64>,
        observed_at_unix_ms: u64,
    },
}

/// The records of one key a successful run published in its end's second stage, in publication
/// order: what the first rests on, the changes of the adjustment writes after it and the last
/// record's event. Kept in memory from the publication to the run's book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyTrail {
    pub(crate) root: TrailRoot,
    pub(crate) changes: Vec<BookChange>,
    /// The `fact.published` event of the last record the run published of the key, its text.
    pub(crate) last_event: String,
}

impl KeyTrail {
    /// The run published a reading of `fact_key` (`event`, holding `value`, observed at
    /// `observed_at_unix_ms`): the key's trail starts again on it, its own reading winning.
    pub(crate) fn note_reading(
        trails: &mut BTreeMap<String, Self>,
        fact_key: &str,
        event: String,
        value: Option<i64>,
        observed_at_unix_ms: u64,
    ) {
        trails.insert(
            fact_key.to_owned(),
            Self {
                root: TrailRoot::Reading {
                    value,
                    observed_at_unix_ms,
                },
                changes: Vec::new(),
                last_event: event,
            },
        );
    }

    /// The run published an adjustment write of `fact_key` (`event`) with `change`, adjusting the
    /// key's record from before the run (`pre_run`, its event's text) or the run's own last record
    /// of the key (`None`).
    pub(crate) fn note_adjustment(
        trails: &mut BTreeMap<String, Self>,
        fact_key: &str,
        pre_run: Option<String>,
        change: BookChange,
        event: String,
    ) {
        if pre_run.is_none()
            && let Some(trail) = trails.get_mut(fact_key)
        {
            trail.changes.push(change);
            trail.last_event = event;
            return;
        }
        trails.insert(
            fact_key.to_owned(),
            Self {
                // A write on a record of the run that left no trail rests on nothing the book
                // knows: an empty event matches no row.
                root: TrailRoot::PreRun(pre_run.unwrap_or_default()),
                changes: vec![change],
                last_event: event,
            },
        );
    }
}

/// One record a successful run is publishing at its end, as its key's trail notes it once the
/// store took it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TrailNote {
    /// A reading of `fact_key` holding `value` (`None` for anything but an integer of 0 or more),
    /// observed at `observed_at_unix_ms`.
    Reading {
        fact_key: String,
        value: Option<i64>,
        observed_at_unix_ms: u64,
    },
    /// An adjustment write of `fact_key` with `change`, adjusting the key's record from before the
    /// run (`pre_run`, its event's text) or the run's own last record of the key (`None`).
    Adjustment {
        fact_key: String,
        pre_run: Option<String>,
        change: BookChange,
    },
}

impl TrailNote {
    /// The note of the reading `record`.
    pub(crate) fn reading(record: &FactRecord) -> Self {
        Self::Reading {
            fact_key: record.key.clone(),
            value: match &record.content {
                FactContent::Inline {
                    value: FactValue::Integer(value),
                } if *value >= 0 => Some(*value),
                _ => None,
            },
            observed_at_unix_ms: record.observed_at_unix_ms,
        }
    }

    /// Notes the record, published as `event` (its event's text), on its key's trail.
    pub(crate) fn note(self, trails: &mut BTreeMap<String, KeyTrail>, event: String) {
        match self {
            Self::Reading {
                fact_key,
                value,
                observed_at_unix_ms,
            } => KeyTrail::note_reading(trails, &fact_key, event, value, observed_at_unix_ms),
            Self::Adjustment {
                fact_key,
                pre_run,
                change,
            } => KeyTrail::note_adjustment(trails, &fact_key, pre_run, change, event),
        }
    }
}

/// What one run's end gives its instance's book.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RunBooking {
    /// The run's identifier's text (`first_run`, `last_run`, `end_by`).
    pub(crate) run: String,
    /// The outcome key the run's committed terminal selected; `None` unless it succeeded.
    pub(crate) outcome_key: Option<String>,
    /// The run failed at its entry: it checked its entry and its main package never started.
    pub(crate) at_entry: bool,
    /// Its package's bookings.
    pub(crate) bookings: Vec<ResourceBookingDeclaration>,
    /// Each confirmation of an operation a booking counts, in order: its frame's capture instant
    /// in Unix ms and the operation.
    pub(crate) confirmations: Vec<(u64, String)>,
    /// A confirmation of the run could not be counted (the review's 4(c)): nothing of its own
    /// bookings is booked and their rows stop.
    pub(crate) uncounted: bool,
    /// The keys whose records the run published at its end (its readings and adjustment writes).
    pub(crate) trails: BTreeMap<String, KeyTrail>,
    /// The keys its package's adjustments change, written back or not.
    pub(crate) adjusts: BTreeSet<String>,
    /// Ruling 12: the keys of the instance's pools its dispatch's catalog task consumes or
    /// produces (a scheduled run on an instance that holds a book).
    pub(crate) catalog: BTreeSet<String>,
    /// Ruling 3: the run is no dispatch of a catalog task (a client's or the Lab's run submitted
    /// from outside; the second fix round's ruling 12: never the host's own, which books nothing),
    /// so it may have changed any key.
    pub(crate) any_key: bool,
    /// Rulings 2 and 6: a reading the run did not take opens a row only when observed after this
    /// instant (`u64::MAX`: none does, a takeover holds the instance).
    pub(crate) quiet_since_unix_ms: u64,
    /// Ruling 2: the run's own reading opens a row only when observed after this instant (this
    /// start, and anything that moved on the instance after the run began).
    pub(crate) own_quiet_since_unix_ms: u64,
}

impl RunBooking {
    /// Every key the run's end reads and may write on `book`.
    pub(crate) fn keys(&self, book: &ResourceBook) -> BTreeSet<String> {
        let mut keys = self
            .bookings
            .iter()
            .map(|booking| booking.fact_key.clone())
            .chain(self.trails.keys().cloned())
            .chain(self.adjusts.iter().cloned())
            .chain(self.catalog.iter().cloned())
            .collect::<BTreeSet<_>>();
        if self.any_key {
            keys.extend(book.rows().map(|(fact_key, _)| fact_key.to_owned()));
        }
        keys
    }

    /// The keys whose active record the run's end reads besides the book's own: what it books,
    /// what it published and what it may have changed.
    pub(crate) fn read_keys(&self) -> BTreeSet<String> {
        self.keys(&ResourceBook::default())
    }
}

/// What one run's end writes on its book, and what the host records beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BookWrite {
    /// The write's word in its snapshot id: `booked` when a run booked a key, else the reason of
    /// the first row it stopped; `None` when no row changed (only `unwritten` is to be told).
    pub(crate) write: Option<ResourceBookWrite>,
    /// The keys whose row ended `underflow`, each with the runs its row had booked: a Warning
    /// `resource_book_underflow` each.
    pub(crate) underflows: Vec<(String, u32)>,
    /// The keys whose row the format could not take: a Warning `resource_book_unwritten` each.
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

/// A new row in force of no run yet: it rests on `base_event` and its base is the reading of
/// `value` observed at `observed_at_unix_ms`.
fn opened(base_event: &str, value: i64, observed_at_unix_ms: u64, now: u64) -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::InForce,
        base_event: base_event.to_owned(),
        base_value: value,
        base_observed_at_unix_ms: observed_at_unix_ms,
        gains: 0,
        losses: 0,
        value,
        runs: 0,
        first_run: None,
        last_run: None,
        as_of_unix_ms: now,
        end: None,
    }
}

/// Rulings 2 and 6: whether a reading observed at `observed_at_unix_ms` may open a row: observed
/// after `quiet_since_unix_ms`, and the key's record now (the reading, or the run's write on it,
/// which keeps its expiry) not expired at `now`.
fn opens(
    record: Option<&BookBase>,
    observed_at_unix_ms: u64,
    quiet_since_unix_ms: u64,
    now: u64,
) -> bool {
    observed_at_unix_ms > quiet_since_unix_ms
        && record.is_some_and(|record| {
            record
                .expires_at_unix_ms
                .is_none_or(|expires_at| now < expires_at)
        })
}

/// The run's changes of one key, in the order they were confirmed: each confirmation of an
/// operation a booking of the key counts (bookings in declaration order) observed after `after`,
/// each change of the run's adjustment writes of the key, and each booking of the run at the run's
/// end (`end_unix_ms`).
fn changes(
    run: &RunBooking,
    declared: &[&ResourceBookingDeclaration],
    trail: Option<&KeyTrail>,
    after: Option<u64>,
    end_unix_ms: u64,
) -> Vec<BookChange> {
    let mut changes = Vec::new();
    for (at_unix_ms, operation_id) in &run.confirmations {
        if after.is_some_and(|after| *at_unix_ms <= after) {
            continue;
        }
        for booking in declared {
            if booking.operation_id() == Some(operation_id.as_str()) {
                changes.push(BookChange {
                    at_unix_ms: *at_unix_ms,
                    direction: booking.direction,
                    amount: booking.amount,
                });
            }
        }
    }
    changes.extend(
        trail
            .into_iter()
            .flat_map(|trail| trail.changes.iter().copied()),
    );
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
/// and the sums, or `None` when a step leaves the range (below 0, or past the largest integer).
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

/// One key's new row after the run.
enum KeyOutcome {
    Booked(ResourceBookRow),
    Stopped(ResourceBookRow, ResourceBookEndReason),
    Underflow(ResourceBookRow, u32),
}

/// Plans a run's end on `book` (see the module documentation), with `bases` the active record of
/// each of the run's keys and of each key of the book, `now_unix_ms` the Runtime clock, and
/// `unreadable` when the stored book could not be read (no row opens then: what was held is not
/// known). `None` when nothing is to be written or told.
pub(crate) fn book_run(
    book: &mut ResourceBook,
    run: &RunBooking,
    bases: &BTreeMap<String, BookBase>,
    now_unix_ms: u64,
    unreadable: bool,
) -> Option<BookWrite> {
    if run.at_entry {
        return None;
    }
    let mut write = None;
    let mut underflows = Vec::new();
    let mut unwritten = Vec::new();
    for fact_key in run.keys(book) {
        let Some(outcome) = book_key(book, run, &fact_key, bases, now_unix_ms, unreadable) else {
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
    (write.is_some() || !unwritten.is_empty()).then_some(BookWrite {
        write,
        underflows,
        unwritten,
    })
}

/// What the run's end does to one key; `None` leaves it as it is.
fn book_key(
    book: &ResourceBook,
    run: &RunBooking,
    fact_key: &str,
    bases: &BTreeMap<String, BookBase>,
    now_unix_ms: u64,
    unreadable: bool,
) -> Option<KeyOutcome> {
    let declared = run
        .bookings
        .iter()
        .filter(|booking| booking.fact_key == fact_key)
        .collect::<Vec<_>>();
    let base = bases.get(fact_key);
    let row = if unreadable { None } else { book.row(fact_key) };
    let trail = run.trails.get(fact_key);
    let by = Some(run.run.as_str());
    // The run's last record of the key is still the key's record (nothing wrote it since).
    let current = trail.is_none_or(|trail| base.is_some_and(|base| base.event == trail.last_event));
    // The record the key held before the run, where the run's own reading does not replace it.
    let before = match trail.map(|trail| &trail.root) {
        None => base.map(|base| base.event.as_str()),
        Some(TrailRoot::PreRun(event)) => Some(event.as_str()),
        Some(TrailRoot::Reading { .. }) => None,
    };
    let rests = |row: &ResourceBookRow| {
        row.state == ResourceBookState::InForce && before == Some(row.base_event.as_str())
    };
    let adjusted = trail.is_some_and(|trail| !trail.changes.is_empty());
    let books = current
        && run.outcome_key.as_deref().is_some_and(|outcome_key| {
            if declared.is_empty() {
                // Rulings 1 and 5: an adjustment's change goes into the row in force too; ruling
                // 12 (a key its catalog task changes) and ruling 3 (a run of no catalog task) stop
                // the row instead.
                adjusted && !run.any_key && !run.catalog.contains(fact_key)
            } else {
                !run.uncounted && declared.iter().all(|booking| booking.books_on(outcome_key))
            }
        });
    if books && !unreadable {
        // The row the run books on, and whether it is new; the confirmations it books after.
        let on = match (trail.map(|trail| &trail.root), row) {
            // The run's own reading always wins (ruling 2): a new row on it, of a key it books.
            (
                Some(TrailRoot::Reading {
                    value,
                    observed_at_unix_ms,
                }),
                _,
            ) => value
                .filter(|_| {
                    !declared.is_empty()
                        && opens(
                            base,
                            *observed_at_unix_ms,
                            run.own_quiet_since_unix_ms,
                            now_unix_ms,
                        )
                })
                .and_then(|value| {
                    trail.map(|trail| {
                        (
                            opened(&trail.last_event, value, *observed_at_unix_ms, now_unix_ms),
                            true,
                            Some(*observed_at_unix_ms),
                        )
                    })
                }),
            (_, Some(row)) if rests(row) => Some((row.clone(), false, None)),
            // A new row on the key's record from before the run (rulings 2 and 6): a real reading
            // nothing moved after, not expired, no row resting on it yet, and no write of the run.
            (None, row) if !declared.is_empty() => base
                .filter(|base| {
                    base.reading
                        && row.is_none_or(|row| row.base_event != base.event)
                        && opens(
                            Some(base),
                            base.observed_at_unix_ms,
                            run.quiet_since_unix_ms,
                            now_unix_ms,
                        )
                })
                .and_then(|base| {
                    base.value.map(|value| {
                        (
                            opened(&base.event, value, base.observed_at_unix_ms, now_unix_ms),
                            true,
                            None,
                        )
                    })
                }),
            _ => None,
        };
        if let Some((row, new, after)) = on {
            let changes = changes(run, &declared, trail, after, now_unix_ms);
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
                // The row rests on the key's record now: its write of the run, or its base.
                base_event: trail
                    .map_or_else(|| row.base_event.clone(), |trail| trail.last_event.clone()),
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
    // The second fix round's ruling 11: not booked, the key's trail starts on the run's own
    // reading, still the key's last record, and the run may have changed the key after it: an
    // ended row on the run's last record of the key keeps any other run from opening a row on that
    // reading.
    if current
        && let Some(KeyTrail {
            root:
                TrailRoot::Reading {
                    value: Some(value),
                    observed_at_unix_ms,
                },
            last_event,
            ..
        }) = trail
        && (run.any_key
            || !declared.is_empty()
            || run.adjusts.contains(fact_key)
            || run.catalog.contains(fact_key))
    {
        return Some(KeyOutcome::Stopped(
            ended(
                &opened(last_event, *value, *observed_at_unix_ms, now_unix_ms),
                ResourceBookEndReason::RunUnbooked,
                by,
            ),
            ResourceBookEndReason::RunUnbooked,
        ));
    }
    // Not booked: the row in force on the record the key held before the run ends; a run of no
    // catalog task ends every row in force of a key it does not book (ruling 3).
    let ends = row.filter(|row| {
        rests(row)
            || (run.any_key && declared.is_empty() && row.state == ResourceBookState::InForce)
    })?;
    Some(KeyOutcome::Stopped(
        ended(ends, ResourceBookEndReason::RunUnbooked, by),
        ResourceBookEndReason::RunUnbooked,
    ))
}

/// Plans an event outside a run that stops the book: each row in force ends with `reason` (by
/// `by`). Whether a row changed, and the keys whose row the format could not take.
pub(crate) fn stop_book(
    book: &mut ResourceBook,
    reason: ResourceBookEndReason,
    by: Option<&str>,
) -> (bool, Vec<String>) {
    let in_force = book
        .rows()
        .filter(|(_, row)| row.state == ResourceBookState::InForce)
        .map(|(fact_key, row)| (fact_key.to_owned(), row.clone()))
        .collect::<Vec<_>>();
    let mut changed = false;
    let mut unwritten = Vec::new();
    for (fact_key, row) in in_force {
        if book.set_row(&fact_key, ended(&row, reason, by)).is_ok() {
            changed = true;
        } else {
            unwritten.push(fact_key);
        }
    }
    (changed, unwritten)
}
