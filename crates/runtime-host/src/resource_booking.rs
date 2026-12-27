// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B2 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
//! `contracts/resource-readings.md`, "Bookings"): what one event does to an instance's resource
//! book `session.book` (B1's record): a run's end, by its package's `resource_bookings`, and an
//! event outside a run that stops the book (a start, a takeover, an input no run sent). The plan is
//! pure: the host reads the book and each key's active record in one hold of the fact write gate
//! and publishes what the plan wrote (`host/resource_book.rs`). No reading key is ever written by
//! it. Only an instance whose switch `scheduling.resource_book.enabled` is on has its book read by an
//! evaluation (Workflow #522 BOOK-B4a-3), row by row as [`row_state`] says.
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
//! - **Regenerated** (Workflow #522 BOOK-B4b-2; the coordinator's rulings of 12-26 on B4b, question 6).
//!   Of a key one rule of regeneration of exactly the instance's scope reads ([`RunBooking::rules`]),
//!   what came back since the row was last set (on a row no run booked on yet, the run's own new one or
//!   one the head of its chain opened, since its reading) is booked
//!   before each change and up to the run's end ([`booked`]): the whole periods of each stretch, up to
//!   the capacity and no further, what is left of a period dropped, and none from before the capacity's
//!   fact held that capacity. So a row never holds more than the key does while the catalog's rule
//!   stands. A key of any other rule books its changes alone.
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
//! - **Turns not counted** (Workflow #522 BOOK-B4b-1; the coordinator's rulings of 12-26 on B4b,
//!   question 5). The run succeeded on a listed outcome, but how many turns it made cannot be told
//!   from what a booking of the key counts ([`CountedTurns`]): it books nothing on the key, never one
//!   turn, and a row it ends, or an ended one it writes on its own reading, says `turns_uncounted`.
//! - **Not confirmed** (Workflow #522 BOOK-B4b-4a, since 0.12.198). A press may take effect though no
//!   page confirms it. The run succeeded on a listed outcome, but went on from a press no page had
//!   confirmed: it pressed again for the same step, or went round `again` ([`RunPresses`]). What that
//!   press took is in no confirmation, so of each key it may have changed
//!   ([`RunPresses::uncounted_keys`]) the row the run would have booked on ends, saying what it says of
//!   turns that cannot be counted (`turns_uncounted`), its sums as they were. A row no run had booked on
//!   (the run's own new one, or one the head of its chain opened) ends as the run's one, with what the
//!   run did confirm: ended with no run on it, it would say nothing of the key, and the record it rests
//!   on would be taken for what there is. A press the run ended on, on an ending page, is not one of
//!   these: the package's `on_outcomes` says what that end books.
//! - **Blocked** (the coordinator's rulings of 12-20, the second fix round's ruling 11). A key the
//!   run did not book whose trail starts on the run's own reading, when the run may have changed
//!   the key after that reading (it books the key, its catalog task changes it, it adjusts it, or
//!   it is a run of no catalog task), gets an ended row (`run_unbooked`) on the run's last record
//!   of the key, so no other run opens a row on that reading. A recognition maintenance package's
//!   reading is none of these and opens rows as before.
//! - **Handed on** (Workflow #522 BOOK-B4b, the chain's head; the coordinator's rulings of 12-26 on B4b,
//!   supplement F). A key the run's catalog task changes, that its package does not book and that the
//!   run, the head of a chain, only hands on to the steps after it ([`RunBooking::hands_on`]), took
//!   nothing yet: its row is neither booked on nor stopped, and the run's own reading of it is not
//!   blocked. With no row on the key's record the run opens one, of no run yet, on the reading a run
//!   that books the key could open one on, since the step after it no longer can: the head's own begin
//!   came after that reading. That its package books nothing does not say that it took nothing, so a
//!   run hands nothing on that did not succeed or completed a designated effect, nor one whose package
//!   is not of one turn ([`always_one_turn`]), nor where a step after it does not book what the
//!   catalog says it changes ([`chain_step`]). Workflow #522 BOOK-B4b-4a: which row it left or opened is
//!   told beside the plan ([`HandedOn`]), for the memory of who may have changed the key while a row stood
//!   (`crate::book_proof`).
//! - **Read back** (Workflow #522 BOOK-RB; the coordinator's rulings of 12-27 on B4b, supplement I). A
//!   package that takes an unknown amount of a key and shows the balance after books nothing: it leaves
//!   the key to its own later reading ([`read_back_keys`]). The end of a scheduled run of it that
//!   succeeded opens a new row on the run's last reading of the key, one run counted and no change booked,
//!   whatever its catalog task changes and however many turns it made. **Only when that reading was taken
//!   after the last press of every operation that changes the key** ([`ReadBack`]), confirmed or not: a
//!   press that took effect and was never confirmed would leave an earlier reading too high. Which came
//!   first is told by places in the order the run handed its frames to recognition, never by a clock. A
//!   run that pressed none of them opens it too: the balance never moved. **Nor on an outcome its package
//!   marks `busy`**, however few it pressed ([`RunBooking::busy`]): the activity still went on where the
//!   run ended, and takes more after the reading. Where any of it does not hold, the run's end is as
//!   without this rule, and so it is while the instance's switch is off.
//!
//! - **A stopped row and its record** (Workflow #522 BOOK-B4a-1, the coordinator's rulings of 12-26,
//!   ruling 3). An adjustment writes its key whether the key's row is in force or not, and that
//!   write holds none of what was booked: a row this run stops, and one already stopped, rests on
//!   the run's last write of the key when that write replaced the record the row rested on, its sums
//!   as they were ([`written_over`]). A row that ended `drift` rests on a real reading and one that says
//!   nothing its record does not ([`row_counts`]) holds nothing: neither follows a write.
//! - **A row of no run yet, stopped** (Workflow #522 BOOK-B4b-4b, since 0.12.198). A chain's head that read
//!   the key on its way leaves a row no run booked on, resting on that reading, and the step that takes
//!   the key comes after it. Ended with no run on it the row would say nothing, and the reading, from
//!   before the step, would be taken for what there is: no dispatch is counted against it, the head's
//!   own came before the reading. So a run that ends such a row, whatever way it ends (a failure, an
//!   outcome not listed, a step out of range, an end without a terminal), ends it as its own, one run
//!   counted and nothing of it booked ([`counted_as`]), and one that something outside the runs ended (a
//!   start, a takeover, an outside input) counts as it is, since a step may have been under way: the key
//!   is not known until it is read.
//! - **Cleared** (Workflow #522 BOOK-B4a-3). A timeline reset of the key takes its reading out of
//!   every evaluation while the store still holds the record, and a run may change the key before
//!   the next reading. What the row holds is of before the reset, so nothing is booked on it, nor on
//!   a new row based before it ([`RunBooking::cleared`]): the row ends `run_unbooked` as for any key a
//!   run changed and did not book, and no step of it is an `underflow`.
//!
//! A run the host starts itself (a startup package, a return home, a ladder's rung) never comes
//! here (the second fix round's ruling 12): it books nothing and stops nothing.
//!
//! The declared numbers (an amount, `max_runs`) are never stored: a row holds what was booked.
//!
//! Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, rulings 20 to 26;
//! `contracts/resource-readings.md`, "Reconciliation"), before any of the above for the key:
//!
//! - **Compared.** The run's first record of a key is a real reading that replaced the record the
//!   key's row in force rests on ([`BookReading`]). It is expected to hold the row's value with,
//!   when the run books the key, each change of its bookings confirmed on or before the reading's
//!   frame ([`expected_changes`]; one confirmed after it is booked on the row the reading opens, as
//!   above). A key no pool that regenerates reads must read exactly that; a key one rule of
//!   regeneration of exactly the instance's scope reads lies in a range walked forward change by
//!   change ([`expected_range`], the coordinator's rulings of 12-20 on B3, ruling 28; Workflow #522
//!   BOOK-B4b-2: what the row booked of regeneration counted once in it), and how wide it is says
//!   which packages a match proves ([`match_width`], `crate::book_proof`); a key of any
//!   other rule ([`key_regeneration`]) is not compared: its row is replaced as by any reading. Nor
//!   is a key a timeline reset cleared between the row's base and the reading (Workflow #522
//!   BOOK-B4a-1, the coordinator's rulings of 12-26, ruling 6; [`RunBooking::resets`]): the row's
//!   value is of before the reset, so the reading neither drifts from it nor matches it. Nor is a key
//!   the run leaves to its own reading, once an operation that changes it was pressed before that reading
//!   (Workflow #522 BOOK-RB, "Read back" above): by how much it changed is what nobody knows. Nor, for the
//!   same reason, one that a press no page confirmed may have changed before that reading (Workflow #522
//!   BOOK-B4b-4a, "Not confirmed" above).
//! - **Drifted.** A reading outside its expectation ends the row (`drift`), resting on the reading,
//!   so no row opens on it; the run's end tells how far outside it lay ([`BookDrift`]), never the
//!   reading or the expectation. A later reading of the key in the same run is the next real
//!   reading: the run's end goes on with it as above. A reading that matches is booked on as above,
//!   unchanged.

use actingcommand_contract::{
    FactContent, FactRecord, FactValue, ResourceAdjustmentDeclaration, ResourceAdjustmentDirection,
    ResourceBook, ResourceBookEndReason, ResourceBookRow, ResourceBookRowEnd, ResourceBookState,
    ResourceBookWrite, ResourceBookingDeclaration,
};
use actingcommand_execution_kernel::{PackageTurns, TurnUse};
use actingcommand_policy::{
    ChainStep, CompiledCatalog, EvaluationTime, GivenBookState, ObservationRef, ObservedFact,
    PoolProjection, PoolSpec, PoolValueSource, RegenProjection, ScopeSelector, pool_capacity_with,
};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

/// Workflow #522 BOOK-B4b-1 (the coordinator's rulings of 12-26 on B4b, question 5;
/// `contracts/resource-readings.md`, "Bookings", *Counting*): what of the turns a run made its
/// bookings count.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum CountedTurns {
    /// The run made one turn: every booking counts it.
    #[default]
    Every,
    /// Fix round 1: it made one turn, in which it may have done an operation several times, up to a
    /// constant cap ([`PackageTurns::repeats`]): a booking counted on any operation counts what was
    /// done, each time confirmed; one of the run does not.
    Confirmed,
    /// It may have made several, one after another: a booking counted on one of these operations,
    /// which each turn finishes once, counts them; no other does.
    By(BTreeSet<String>),
    /// How many it made cannot be told.
    Unknown,
}

impl CountedTurns {
    /// What the bookings of a run count whose package makes its turns as `package` says, `one_turn`
    /// whether the run was told to make one ([`told_one_turn`]).
    pub(crate) fn of(package: &PackageTurns, one_turn: bool) -> Self {
        let one_run = if package.repeats {
            Self::Confirmed
        } else {
            Self::Every
        };
        match &package.turns {
            TurnUse::OneRun => one_run,
            _ if one_turn && !package.told_elsewhere => one_run,
            TurnUse::OneByOne { operations } => Self::By(operations.clone()),
            TurnUse::OnOnePage => Self::Unknown,
        }
    }

    /// Whether `booking` counts every turn the run made.
    fn counts(&self, booking: &ResourceBookingDeclaration) -> bool {
        match self {
            Self::Every => true,
            Self::Confirmed => booking.operation_id().is_some(),
            Self::By(operations) => booking
                .operation_id()
                .is_some_and(|counted| operations.contains(counted)),
            Self::Unknown => false,
        }
    }
}

/// Workflow #522 BOOK-B4b-1: whether a policy dispatch whose schedule values are `schedule` told its
/// run to make one turn: its `run_cap` is 1, or it carries none and does not say that nothing bounds
/// the run's spending (`spend_bounded` false), the one run its evaluation judged.
pub(crate) fn told_one_turn(schedule: &[(String, FactValue)]) -> bool {
    let told = |name: &str| {
        schedule
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    };
    match told("run_cap") {
        Some(run_cap) => *run_cap == FactValue::Integer(1),
        None => told("spend_bounded") != Some(&FactValue::Boolean(false)),
    }
}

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
    catalog_book_changes(catalog, task_id, alias)
        .into_iter()
        .map(|(fact_key, _)| fact_key)
        .collect()
}

/// Workflow #522 BOOK-B4b, the chain's head: a fact key and a way it changes.
pub(crate) type KeyChange = (String, ResourceAdjustmentDirection);

/// Workflow #522 BOOK-B4b, the chain's head: the keys [`catalog_book_keys`] names, each with the way the
/// task changes it by the catalog: `Consume` for a pool it consumes, `Gain` for one it produces.
pub(crate) fn catalog_book_changes(
    catalog: &CompiledCatalog,
    task_id: &str,
    alias: &str,
) -> Vec<KeyChange> {
    let Some(task) = catalog.dispatch_task(task_id) else {
        return Vec::new();
    };
    let pools = &catalog.catalog().pools.pools;
    let consumed = task
        .consumes
        .iter()
        .map(|effect| (effect, ResourceAdjustmentDirection::Consume));
    let produced = task
        .produces
        .iter()
        .map(|effect| (effect, ResourceAdjustmentDirection::Gain));
    consumed
        .chain(produced)
        .filter_map(|(effect, direction)| {
            let pool = pools.iter().find(|pool| pool.id == effect.pool_id)?;
            let ScopeSelector::Instance { instance_id } = &pool.scope else {
                return None;
            };
            let ObservationRef::Fact { fact_key } = &pool.observation else {
                return None;
            };
            (instance_id == alias
                && matches!(pool.value_source, PoolValueSource::LedgerFact { .. }))
            .then(|| (fact_key.clone(), direction))
        })
        .collect()
}

/// Workflow #522 BOOK-B4b, the chain's head: whether every run of a package that makes its turns as
/// `package` says is one turn, whatever its dispatch or a fact says, with no operation it may do
/// again (row 1 of the table under *Counting*). Only such a package may be a head that hands a key on.
/// Of any other, that it books nothing does not say that it takes nothing: a package that chooses how
/// many at once may declare no booking at all.
pub(crate) fn always_one_turn(package: &PackageTurns) -> bool {
    package.turns == TurnUse::OneRun && !package.told_elsewhere && !package.repeats
}

/// Workflow #522 BOOK-B4b, the chain's head: what the task `task_id` of `catalog`, a step after the head
/// of a chain, does to the key `fact_key` of the instance `alias`, which the head's catalog entry
/// changes the way `direction`; `booked` is what its package books (`None` when it could not be
/// read). A step whose own catalog entry changes the key must book it each way the entry says, or it
/// may change it unbooked, as a step nothing is known of may. Any other books it when it books it the
/// head's way; one that books it the other way alone, a claim after a head that consumes, does not
/// stand for what the head declares, and one that says nothing of the key changes nothing by all that
/// is known of it.
pub(crate) fn chain_step(
    catalog: &CompiledCatalog,
    task_id: &str,
    alias: &str,
    (fact_key, direction): (&str, ResourceAdjustmentDirection),
    booked: Option<&[KeyChange]>,
) -> ChainStep {
    let Some(booked) = booked else {
        return ChainStep::Unbooked;
    };
    let books = |way: ResourceAdjustmentDirection| {
        booked
            .iter()
            .any(|(booked_key, booked_way)| booked_key == fact_key && *booked_way == way)
    };
    let unbooked = catalog_book_changes(catalog, task_id, alias)
        .iter()
        .any(|(changed, way)| changed == fact_key && !books(*way));
    if unbooked {
        ChainStep::Unbooked
    } else if books(direction) {
        ChainStep::Books
    } else {
        ChainStep::Untouched
    }
}

/// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 22): what the pools of a
/// catalog say of how the key `fact_key` of the instance `alias` regenerates, among the
/// `ledger_fact` pools that read it: B2's reading of the catalog ([`catalog_book_keys`]), a pool of
/// another instance left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyRegeneration<'a> {
    /// No pool that regenerates reads the key: a reading must be the expected value.
    Never,
    /// Every pool that regenerates and reads the key is of exactly the instance's scope and of one
    /// rule, `pool`'s: its `projection` and its capacity.
    By {
        pool: &'a PoolSpec,
        projection: &'a RegenProjection,
    },
    /// Pools of different rules regenerate the key, or one of a scope wider than the instance (a
    /// server's or a game's): the key is not compared.
    Unknown,
}

/// [`KeyRegeneration`] of the key `fact_key` of the instance `alias` by `pools`, a catalog's.
pub(crate) fn key_regeneration<'a>(
    pools: &'a [PoolSpec],
    alias: &str,
    fact_key: &str,
) -> KeyRegeneration<'a> {
    let mut found: Option<(&PoolSpec, &RegenProjection)> = None;
    for pool in pools {
        let ObservationRef::Fact { fact_key: observed } = &pool.observation else {
            continue;
        };
        let PoolProjection::Regenerating(projection) = &pool.projection else {
            continue;
        };
        if observed != fact_key || !matches!(pool.value_source, PoolValueSource::LedgerFact { .. })
        {
            continue;
        }
        match &pool.scope {
            ScopeSelector::Instance { instance_id } if instance_id != alias => continue,
            ScopeSelector::Instance { .. } => {}
            ScopeSelector::Server { .. } | ScopeSelector::Game { .. } => {
                return KeyRegeneration::Unknown;
            }
        }
        match found {
            None => found = Some((pool, projection)),
            Some((first, rule)) if rule == projection && first.capacity == pool.capacity => {}
            Some(_) => return KeyRegeneration::Unknown,
        }
    }
    found.map_or(KeyRegeneration::Never, |(pool, projection)| {
        KeyRegeneration::By { pool, projection }
    })
}

/// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, rulings 22 and 29): the capacity
/// at `time` of `pool`, whose capacity the catalog reads from a fact, as an evaluation reads it
/// (`actingcommand_policy::pool_capacity_with`, the evaluation's `pool_bound`): `record` is the
/// store's active record of that fact in the pool's own scope, if any. `None` when the fact gives
/// no capacity (none, another key's, an artifact, too low a confidence, expired, no integer, or no
/// positive capacity with the offset): the key is then not compared.
pub(crate) fn fact_capacity(
    pool: &PoolSpec,
    record: Option<&FactRecord>,
    time: EvaluationTime,
) -> Option<u64> {
    let fact = record.and_then(|record| match &record.content {
        FactContent::Inline { value } => Some(ObservedFact {
            scope: pool.scope.clone(),
            fact_key: record.key.clone(),
            value: crate::fact_store::policy_value(value),
            observed_at_unix_ms: record.observed_at_unix_ms,
            expires_at_unix_ms: record.expires_at_unix_ms,
            confidence_milli: record.confidence_milli,
        }),
        FactContent::Artifact { .. } => None,
    });
    pool_capacity_with(pool, fact, time)
}

/// Workflow #522 BOOK-B3 (ruling 22): how a reading of a key is compared with its expected value.
/// Workflow #522 BOOK-B4b-2: and what of the key comes back while its row stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BookRule {
    /// The reading must be the expected value.
    Exact,
    /// The key regenerates `amount` every `per_ms` up to `capacity`, as the catalog in force says
    /// and its capacity reads now: the reading must lie in [`expected_range`].
    Regenerating {
        amount: u64,
        per_ms: NonZeroU64,
        capacity: u64,
        /// Since when the capacity's fact has held it, as far as the store followed it; 0 for one
        /// the catalog writes. Before that a smaller one may have held the key back.
        capacity_since_unix_ms: u64,
    },
}

impl BookRule {
    /// `value` once `periods` periods ended: up to the capacity and no further; a value at or above it
    /// stays.
    fn after(self, value: i128, periods: u64) -> i128 {
        let Self::Regenerating {
            amount, capacity, ..
        } = self
        else {
            return value;
        };
        let capacity = i128::from(capacity);
        if value >= capacity {
            return value;
        }
        value
            .saturating_add(i128::from(periods).saturating_mul(i128::from(amount)))
            .min(capacity)
    }

    /// Workflow #522 BOOK-B4b-2: what a key that held `value` at `from` holds at `to`, no change
    /// counted between the two: the least it can hold (whole periods), or with `most` the most (periods
    /// rounded up). When in its run a change happened is not known, only that it was after the run
    /// began (`began`) and by the frame that confirmed it, and a key at its capacity regenerates
    /// nothing. So from `began` on it regenerates as if the run's changes still to be counted that take
    /// the bound further out (`owed`: for the least its gains, for the most its losses, negative) had
    /// happened already. The least counts nothing before the capacity's fact held this capacity: under
    /// a smaller one the key may have been full, and what that held back never comes.
    fn over(self, value: i128, from: u64, to: u64, began: u64, owed: i128, most: bool) -> i128 {
        let Self::Regenerating {
            per_ms,
            capacity_since_unix_ms,
            ..
        } = self
        else {
            return value;
        };
        let from = if most {
            from
        } else {
            from.max(capacity_since_unix_ms)
        };
        let to = to.max(from);
        let split = began.clamp(from, to);
        let (before, during) = if most {
            let all = (to - from).div_ceil(per_ms.get());
            let during = (to - split).div_ceil(per_ms.get()).min(all);
            (all - during, during)
        } else {
            let before = (split - from) / per_ms;
            (before, (to - from) / per_ms - before)
        };
        self.after(self.after(value, before).saturating_add(owed), during)
            .saturating_sub(owed)
    }
}

/// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 20): the run's first
/// record of a key, a real reading that replaced the record the key held when the run's end began
/// to publish, while the key's row was in force; compared at the run's end with the row that rests
/// on the record it replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BookReading {
    /// The `fact.published` event of the record the reading replaced, its text.
    pub(crate) replaced: String,
    /// The reading's own `fact.published` event, its text.
    pub(crate) event: String,
    /// What it read: `None` for anything but an integer of 0 or more (never compared).
    pub(crate) value: Option<i64>,
    /// Its frame's capture instant.
    pub(crate) observed_at_unix_ms: u64,
    /// A later reading of the key in the same run replaced it.
    pub(crate) superseded: bool,
}

/// What a successful run's end notes of the records it publishes, in memory only, for its book:
/// each key's trail (Workflow #522 BOOK-B2) and the readings to compare (BOOK-B3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RunTrails {
    /// Each key's trail.
    pub(crate) keys: BTreeMap<String, KeyTrail>,
    /// Each key the run is about to read whose row is in force on its instance's book, with the
    /// event of the key's record then, its text: what the run's first record of the key replaces.
    /// Read once, before the first record is published; empty where no row of those keys is in
    /// force.
    pub(crate) in_force: BTreeMap<String, String>,
    /// Each key of `in_force` whose first record of the run is a reading.
    pub(crate) readings: BTreeMap<String, BookReading>,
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

    /// Notes the record, published as `event` (its event's text), on its key's trail. Workflow #522
    /// BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 20): a reading that is the run's
    /// first record of a key of `trails.in_force` is kept to be compared at the run's end; a later
    /// reading of the key supersedes it. An adjustment's write is never compared.
    pub(crate) fn note(self, trails: &mut RunTrails, event: String) {
        match self {
            Self::Reading {
                fact_key,
                value,
                observed_at_unix_ms,
            } => {
                let first = !trails.keys.contains_key(&fact_key);
                if first && let Some(replaced) = trails.in_force.get(&fact_key) {
                    trails.readings.insert(
                        fact_key.clone(),
                        BookReading {
                            replaced: replaced.clone(),
                            event: event.clone(),
                            value,
                            observed_at_unix_ms,
                            superseded: false,
                        },
                    );
                } else if !first && let Some(reading) = trails.readings.get_mut(&fact_key) {
                    reading.superseded = true;
                }
                KeyTrail::note_reading(
                    &mut trails.keys,
                    &fact_key,
                    event,
                    value,
                    observed_at_unix_ms,
                );
            }
            Self::Adjustment {
                fact_key,
                pre_run,
                change,
            } => KeyTrail::note_adjustment(&mut trails.keys, &fact_key, pre_run, change, event),
        }
    }
}

/// Workflow #522 BOOK-RB (the coordinator's rulings of 12-27 on B4b, supplement I): the keys a package
/// leaves to its own later reading, by each operation that changes them: every adjustment of such a key
/// names no amount and no booking counts it. None for a package with an external step (`external`): what
/// its runner took is not in the package.
pub(crate) fn read_back_keys(
    adjustments: &[ResourceAdjustmentDeclaration],
    bookings: &[ResourceBookingDeclaration],
    external: bool,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut left = BTreeMap::<String, BTreeSet<String>>::new();
    if external {
        return left;
    }
    for adjustment in adjustments {
        let fact_key = &adjustment.fact_key;
        let unread = adjustments
            .iter()
            .filter(|other| other.fact_key == *fact_key)
            .all(|other| other.amount.is_none());
        let unbooked = bookings.iter().all(|booking| booking.fact_key != *fact_key);
        if unread && unbooked {
            left.entry(adjustment.operation_id.clone())
                .or_default()
                .insert(fact_key.clone());
        }
    }
    left
}

/// Workflow #522 BOOK-RB: what a run noted of one key it leaves to its own later reading
/// ([`read_back_keys`]). A place is a frame's in the order the run handed its frames to recognition; a
/// press stands at how many frames had been handed over when it was made. The host is told of both, one
/// at a time, by the one thread that makes them, and a frame is handed over right after it was taken:
/// a frame at a press's place or a later one was taken after that press. No clock is read for it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ReadBack {
    /// Where an operation that changes the key was first pressed and where one last was, confirmed or
    /// not; `None` while none was.
    presses: Option<(usize, usize)>,
    /// Each frame that gave a reading of the key: its place, and its capture instant in Unix ms, which
    /// the reading's record carries.
    readings: Vec<(usize, u64)>,
}

impl ReadBack {
    /// An operation that changes the key was pressed, `handed_over` frames handed over before.
    pub(crate) fn press(&mut self, handed_over: usize) {
        let first = self.presses.map_or(handed_over, |(first, _)| first);
        self.presses = Some((first, handed_over));
    }

    /// The frame at `place`, captured at `observed_at_unix_ms`, gave a reading of the key.
    pub(crate) fn read(&mut self, place: usize, observed_at_unix_ms: u64) {
        self.readings.push((place, observed_at_unix_ms));
    }

    /// Whether `holds` of the place of the reading observed at `observed_at_unix_ms`: of each, should
    /// several frames carry that instant. Of a reading the run did not note, nothing holds.
    fn placed(&self, observed_at_unix_ms: u64, holds: impl Fn(usize) -> bool) -> bool {
        let mut places = self
            .readings
            .iter()
            .filter(|(_, at)| *at == observed_at_unix_ms)
            .map(|(place, _)| *place)
            .peekable();
        places.peek().is_some() && places.all(holds)
    }

    /// Whether the reading observed at `observed_at_unix_ms` was taken after every press, or none was
    /// made.
    fn after_every_press(&self, observed_at_unix_ms: u64) -> bool {
        let last = self.presses.map_or(0, |(_, last)| last);
        self.placed(observed_at_unix_ms, |place| place >= last)
    }

    /// Whether it was taken before any press, or none was made.
    fn before_any_press(&self, observed_at_unix_ms: u64) -> bool {
        self.presses
            .is_none_or(|(first, _)| self.placed(observed_at_unix_ms, |place| place < first))
    }
}

/// Workflow #522 BOOK-B4b-4a (`contracts/resource-readings.md`, "Bookings", *Not confirmed*): what a run
/// noted of the attempts of its own package's steps, so that its end can tell a press no page confirmed
/// that the run went on from. The kernel tells the host each attempt as it starts (one more of the same
/// step under the same step index), each completed press, each confirmation of an operation a booking
/// counts or an adjustment names, right after its step finished, and each round of `again` that did not
/// take. A layer's steps are not told here: a layer books nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RunPresses {
    /// The attempt started last.
    last: Option<Attempt>,
    /// The run's first press, as [`Attempt::pressed_after_unix_ms`] says one.
    first_unix_ms: Option<u64>,
    /// By operation, the first press of it that the run went on from with no confirmation, as
    /// [`Attempt::pressed_after_unix_ms`] says one.
    unconfirmed: BTreeMap<String, u64>,
    /// A round of `again` did not take: what any step of it changed is not known, those confirmed on the
    /// way included, and which steps the round had is not told.
    went_again: bool,
}

/// One attempt of a step of the run's own package.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Attempt {
    step_index: u32,
    operation_id: String,
    /// The capture instant, in Unix ms, of the last frame before its first press (0 where it has none):
    /// a reading observed by then was taken before the press. `None` while it pressed nothing.
    pressed_after_unix_ms: Option<u64>,
    /// Its operation's confirmation is told (a booking counts it, or an adjustment reads what it moved),
    /// and was not yet.
    awaits: bool,
}

impl RunPresses {
    /// Nothing noted yet (a constant function, as the cell that holds it is made by one).
    pub(crate) const fn new() -> Self {
        Self {
            last: None,
            first_unix_ms: None,
            unconfirmed: BTreeMap::new(),
            went_again: false,
        }
    }

    /// An attempt of the step `step_index`, of the operation `operation_id`, started; `told` whether that
    /// operation's confirmation is told. One of the same step after a press, or any after a press whose
    /// confirmation should have been told and was not, goes on from a press no page confirmed.
    pub(crate) fn start(&mut self, step_index: u32, operation_id: &str, told: bool) {
        let before = self.last.replace(Attempt {
            step_index,
            operation_id: operation_id.to_owned(),
            pressed_after_unix_ms: None,
            awaits: told,
        });
        if let Some(before) = before
            && (before.awaits || before.step_index == step_index)
            && let Some(after_unix_ms) = before.pressed_after_unix_ms
        {
            self.unconfirmed
                .entry(before.operation_id)
                .or_insert(after_unix_ms);
        }
    }

    /// The attempt that goes on pressed, the last frame before the press captured at `after_unix_ms`.
    pub(crate) fn press(&mut self, after_unix_ms: u64) {
        self.first_unix_ms = self.first_unix_ms.or(Some(after_unix_ms));
        if let Some(attempt) = &mut self.last {
            attempt.pressed_after_unix_ms = attempt.pressed_after_unix_ms.or(Some(after_unix_ms));
        }
    }

    /// The operation `operation_id`, whose attempt finished last, was confirmed.
    pub(crate) fn confirm(&mut self, operation_id: &str) {
        if let Some(attempt) = &mut self.last
            && attempt.operation_id == operation_id
        {
            attempt.awaits = false;
        }
    }

    /// A round of `again` did not take, and the run goes round once more.
    pub(crate) fn go_again(&mut self) {
        self.went_again = true;
    }

    /// Of a package with `bookings` and `adjustments`, each key that a press no page confirmed may have
    /// changed, with the earliest such press as [`Attempt::pressed_after_unix_ms`] says one: a key
    /// booked per confirmation, or adjusted by the amount shown, after such a press of that operation; a
    /// key booked per run after any, since which operation changes it is not said; and every one of them
    /// once the run went round `again`. A key an adjustment leaves to a later reading is not among them:
    /// that reading is the balance, whatever was pressed before it (*Read back*).
    pub(crate) fn uncounted_keys(
        &self,
        bookings: &[ResourceBookingDeclaration],
        adjustments: &[ResourceAdjustmentDeclaration],
    ) -> BTreeMap<String, u64> {
        let any = if self.went_again {
            self.first_unix_ms
        } else {
            self.unconfirmed.values().min().copied()
        };
        let of = |operation_id: Option<&str>| match operation_id {
            Some(operation_id) if !self.went_again => self.unconfirmed.get(operation_id).copied(),
            _ => any,
        };
        let booked = bookings
            .iter()
            .map(|booking| (&booking.fact_key, of(booking.operation_id())));
        let adjusted = adjustments
            .iter()
            .filter(|adjustment| adjustment.amount.is_some())
            .map(|adjustment| {
                (
                    &adjustment.fact_key,
                    of(Some(adjustment.operation_id.as_str())),
                )
            });
        let mut keys = BTreeMap::<String, u64>::new();
        for (fact_key, pressed_after_unix_ms) in booked.chain(adjusted) {
            if let Some(after_unix_ms) = pressed_after_unix_ms {
                keys.entry(fact_key.clone())
                    .and_modify(|earliest| *earliest = (*earliest).min(after_unix_ms))
                    .or_insert(after_unix_ms);
            }
        }
        keys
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
    /// Workflow #522 BOOK-B4b-1: what of the turns the run made its bookings count.
    pub(crate) turns: CountedTurns,
    /// Workflow #522 BOOK-B4b-4a: the keys a press no page confirmed may have changed, the run going on
    /// from it ([`RunPresses::uncounted_keys`]): each with the capture instant, in Unix ms, of the last
    /// frame before the first such press. Empty where the instance's switch is off as the run ends.
    pub(crate) unconfirmed: BTreeMap<String, u64>,
    /// Workflow #522 BOOK-B4b-4a: its package has a select step, which may choose how many at once
    /// (`PreparedContainedTask::chooses`). Only told on ([`RunProof`]): it books as any package.
    pub(crate) chooses: bool,
    /// Workflow #522 BOOK-B4b-4a: the hash of the catalog in force the run's end was judged by; `None`
    /// where none was, or not one alone. Only told on ([`RunProof`]).
    pub(crate) catalog_hash: Option<String>,
    /// The keys whose records the run published at its end (its readings and adjustment writes).
    pub(crate) trails: BTreeMap<String, KeyTrail>,
    /// The keys its package's adjustments change, written back or not.
    pub(crate) adjusts: BTreeSet<String>,
    /// Ruling 12: the keys of the instance's pools its dispatch's catalog task consumes or
    /// produces (a scheduled run on an instance that holds a book), by the catalog its dispatch was
    /// judged by and by the one in force at its end (Workflow #522 BOOK-B4b-1).
    pub(crate) catalog: BTreeSet<String>,
    /// Workflow #522 BOOK-B4b, the chain's head: the keys of `catalog` the run neither books nor
    /// adjusts and only hands on to the steps after it, which book them
    /// (`actingcommand_policy::chain_head_hands_on`); none for a run that did not succeed, for one that
    /// completed a designated effect and for a package not of one turn ([`always_one_turn`]).
    pub(crate) hands_on: BTreeSet<String>,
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
    /// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 20): each key whose
    /// first record the run published at its end is a real reading of a key whose row was in force.
    pub(crate) readings: BTreeMap<String, BookReading>,
    /// Workflow #522 BOOK-B3 (ruling 22): how each key of `readings` is compared, as the catalog in
    /// force says; a key not here is not compared. Workflow #522 BOOK-B4b-2: and how each key the run
    /// books or adjusts regenerates on its row; one not here books its changes alone.
    pub(crate) rules: BTreeMap<String, BookRule>,
    /// Workflow #522 BOOK-B4b-2: when the run began, on the Runtime clock: no change of it happened
    /// before. 0 where that is not known.
    pub(crate) began_unix_ms: u64,
    /// Workflow #522 BOOK-B4a-1 (the coordinator's rulings of 12-26, ruling 6): when a timeline reset
    /// of the catalog in force last cleared each key of `readings`, at or before its reading's
    /// frame; a key not here was cleared by none. A row whose base was observed at or before that
    /// instant is not compared.
    pub(crate) resets: BTreeMap<String, u64>,
    /// Workflow #522 BOOK-B4a-3: when a timeline reset of the catalog in force last cleared each key
    /// the run books or adjusts, by the run's end; a key not here was cleared by none. A reading
    /// observed at or before that instant holds nothing the run can book on, as an evaluation takes
    /// it as gone.
    pub(crate) cleared: BTreeMap<String, u64>,
    /// Workflow #522 BOOK-RB: what the run noted of each key its package leaves to its own later reading
    /// ([`read_back_keys`]) that it pressed for or read; empty while the instance's switch is off.
    pub(crate) read_back: BTreeMap<String, ReadBack>,
    /// Workflow #522 BOOK-RB: the run succeeded on an outcome its package marks `busy`: an activity still
    /// went on where it ended, one of an earlier run's too, and may take more of any key after the run
    /// read it. Known once its terminal selected its outcome; false until then.
    pub(crate) busy: bool,
}

impl RunBooking {
    /// Workflow #522 BOOK-RB: whether the run's last record of `fact_key`, by the records its end
    /// published (`trails`), is its own reading taken after everything it did to the key, so that a row
    /// may open on it with no change booked: a dispatch of a catalog task, a trail that starts on a
    /// reading of an amount and holds no write after it (a key dropped because its change was not read
    /// has no trail), and no press of an operation that changes the key after that reading's frame. Never
    /// of a run that ended `busy`.
    pub(crate) fn reads_back(&self, fact_key: &str, trails: &BTreeMap<String, KeyTrail>) -> bool {
        let (Some(noted), Some(trail)) = (self.read_back.get(fact_key), trails.get(fact_key))
        else {
            return false;
        };
        let TrailRoot::Reading {
            value: Some(_),
            observed_at_unix_ms,
        } = trail.root
        else {
            return false;
        };
        !self.any_key
            && !self.busy
            && trail.changes.is_empty()
            && noted.after_every_press(observed_at_unix_ms)
    }

    /// Workflow #522 BOOK-RB: whether it does so of any key ([`Self::reads_back`]).
    pub(crate) fn reads_any_back(&self, trails: &BTreeMap<String, KeyTrail>) -> bool {
        self.read_back
            .keys()
            .any(|fact_key| self.reads_back(fact_key, trails))
    }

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
    /// The write's word in its snapshot id: `booked` when a run booked a key, else what it did to the
    /// first other row it changed (the reason it stopped it, or, Workflow #522 BOOK-B4b, the chain's
    /// head, `opened`), else (Workflow #522 BOOK-B4a-1) the reason of the first row stopped before it
    /// that it moved to its own write of the key; `None` when no row changed (only `unwritten` is to
    /// be told).
    pub(crate) write: Option<ResourceBookWrite>,
    /// The keys whose row ended `underflow`, each with the runs its row had booked: a Warning
    /// `resource_book_underflow` each.
    pub(crate) underflows: Vec<(String, u32)>,
    /// The keys whose row the format could not take: a Warning `resource_book_unwritten` each.
    pub(crate) unwritten: Vec<String>,
    /// Workflow #522 BOOK-B3: the keys whose reading did not match their row: a Warning
    /// `resource_book_drift` each, under the run's links.
    pub(crate) drifts: Vec<BookDrift>,
}

/// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 23): what the Warning
/// `resource_book_drift` of one key names: the key, the runs its row had booked, its base's and
/// its `as_of` instants, its first and latest runs, and how far the reading lay outside its
/// expectation. Never the reading itself, nor the expected value or range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BookDrift {
    pub(crate) fact_key: String,
    pub(crate) runs: u32,
    pub(crate) base_observed_at_unix_ms: u64,
    pub(crate) as_of_unix_ms: u64,
    pub(crate) first_run: Option<String>,
    pub(crate) last_run: Option<String>,
    /// How far the reading lay above the expectation's upper bound (positive) or below its lower
    /// bound (negative); never 0.
    pub(crate) by: i64,
}

/// Workflow #522 BOOK-B4b-1 (the coordinator's rulings of 12-26 on B4b, question 4;
/// `contracts/resource-readings.md`, "Reconciliation", *Proved*): what a run's end found and booked,
/// key by key, for the host's memory of which packages' bookings a real reading matched
/// ([`crate::book_proof::BookProofs`]). Nothing of it is written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RunProof {
    /// Workflow #522 BOOK-B4b-4a: [`RunBooking::chooses`] and [`RunBooking::catalog_hash`] of the run.
    pub(crate) chooses: bool,
    pub(crate) catalog_hash: Option<String>,
    /// Each key whose reading of the run was compared with the row in force. One that was not
    /// compared is not here: it is no match.
    pub(crate) compared: Vec<(String, ComparedRow)>,
    /// Each key the run booked on.
    pub(crate) booked: Vec<(String, BookedRun)>,
    /// Workflow #522 BOOK-B4b-4a: each key the run, the head of a chain, handed on on a row in force.
    pub(crate) handed_on: Vec<(String, HandedOn)>,
}

impl RunProof {
    /// Whether it says anything of any key.
    pub(crate) fn is_empty(&self) -> bool {
        self.compared.is_empty() && self.booked.is_empty() && self.handed_on.is_empty()
    }
}

/// Workflow #522 BOOK-B4b-4a: the row a chain's head left for the steps after it. It booked nothing,
/// and that it took nothing is not shown until a real reading matches the row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HandedOn {
    /// The first run that booked on the row; `None` while none did.
    pub(crate) first_run: Option<String>,
    /// The head opened the row; else it stood before it.
    pub(crate) opened: bool,
}

/// A row a real reading was compared with. The first run that booked on a row names it here and in
/// [`BookedRun`]: a run opens at most one row of a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ComparedRow {
    pub(crate) first_run: Option<String>,
    pub(crate) found: Compared,
}

/// What a comparison found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Compared {
    /// The reading matched; `own`: the smallest change of the reading's own run in what was expected
    /// of it, `None` when it held none. Workflow #522 BOOK-B4b-2: `width` how far from what the row
    /// holds the key could have been and the reading still have matched ([`match_width`]): what a
    /// package booked is shown right only where it booked nothing that small.
    Matched { width: u64, own: Option<u64> },
    /// It did not (`drift`).
    Drifted,
}

/// A run booked on a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BookedRun {
    pub(crate) first_run: Option<String>,
    /// Workflow #522 BOOK-B4b-4a: the run itself, the latest that booked on the row (`last_run`).
    pub(crate) run: String,
    /// The run is the first that booked on the row: it opened it, or the head of its chain did.
    pub(crate) opened: bool,
    /// Workflow #522 BOOK-B4b-4a: of those two, the head of its chain did.
    pub(crate) after_head: bool,
    /// Workflow #522 BOOK-B4b-4a: the run opened the row by reading the key back ("Read back" above): its
    /// base is the run's own reading after everything it did to the key. Said here and never read off
    /// the row: a run that books and confirmed nothing leaves the same row, on a reading taken before
    /// what it did.
    pub(crate) read_back: bool,
    /// The smallest change it booked; `None` for a run that counted and changed nothing.
    pub(crate) least: Option<u64>,
    /// Workflow #522 BOOK-B4b-4b: the fewest `max_runs` of its bookings of the key, past which its next run
    /// ends the row; `None` for a run that declares none (it adjusted the key or read it back).
    pub(crate) max_runs: Option<u32>,
}

/// What one run's end does ([`book_run`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RunPlan {
    /// What it writes and tells; `None` when it does neither.
    pub(crate) write: Option<BookWrite>,
    /// What it found and booked, whether it writes or not.
    pub(crate) proof: RunProof,
}

/// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 21): the changes the
/// book expects a reading of a key observed at `read_at_unix_ms` to hold besides its row's value:
/// when the run books the key (`declared`), each change of its bookings confirmed on or before the
/// reading's frame, at that confirmation's frame, in the order they were confirmed. A booking of
/// the run is booked at its end, after every reading; a change confirmed after the frame is not in
/// the reading and goes on the row the reading opens. `None` when a confirmation of the run could
/// not be counted: what the reading holds is not known then, and nothing is compared. Workflow #522
/// BOOK-B4b-1: nor is it known when the run may have made turns before the frame that a booking of the
/// key does not count: one counted per run, or on an operation confirmed on or before the frame.
pub(crate) fn expected_changes(
    run: &RunBooking,
    declared: &[&ResourceBookingDeclaration],
    read_at_unix_ms: u64,
) -> Option<Vec<BookChange>> {
    if run.uncounted && !declared.is_empty() {
        return None;
    }
    let turns_unread = |booking: &ResourceBookingDeclaration| {
        !run.turns.counts(booking)
            && booking.operation_id().is_none_or(|counted| {
                run.confirmations.iter().any(|(at_unix_ms, operation_id)| {
                    *at_unix_ms <= read_at_unix_ms && operation_id == counted
                })
            })
    };
    if declared.iter().copied().any(turns_unread) {
        return None;
    }
    let mut changes = Vec::new();
    for (at_unix_ms, operation_id) in &run.confirmations {
        if *at_unix_ms > read_at_unix_ms {
            continue;
        }
        for booking in declared
            .iter()
            .filter(|booking| booking.operation_id() == Some(operation_id.as_str()))
        {
            changes.push(BookChange {
                at_unix_ms: *at_unix_ms,
                direction: booking.direction,
                amount: booking.amount,
            });
        }
    }
    // A stable sort: changes of one frame keep their order.
    changes.sort_by_key(|change| change.at_unix_ms);
    Some(changes)
}

/// One change taken as a signed number: a gain added, a loss taken.
fn signed(change: &BookChange) -> i128 {
    let amount = i128::from(change.amount);
    match change.direction {
        ResourceAdjustmentDirection::Gain => amount,
        ResourceAdjustmentDirection::Consume => -amount,
    }
}

/// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, rulings 22 and 28): the range,
/// lower and upper bound, a reading of a key observed at `read_at_unix_ms` must lie in, for `row`'s
/// value `V` and the run's `changes` before the reading ([`expected_changes`]), by `rule`, the run
/// begun at `began_unix_ms`. Wide rather than a false drift.
///
/// - **Exact:** `V` with every change, both bounds.
/// - **Regenerating** (`amount` every `per_ms` up to the capacity `C`): each bound walks forward
///   from the row's `as_of` through each change at its frame's instant to the reading's frame. On
///   each stretch, a value below `C` regenerates up to `C` and no further (a value at or above it
///   does not), then the change is added: a change is never held to `C` ([`BookRule::over`]). The
///   lower bound starts at `V`, never above what the key held then ([`booked`]), and counts whole
///   periods of each stretch, none before the capacity's fact held `C`; the upper bound starts at `V`
///   without what the row booked of regeneration, with the most that could have regenerated between
///   the row's base and `as_of` (whole periods rounded up) and one more period, not held to `C` (the
///   row holds only sums, so a gain may have taken the value past `C` after it regenerated), and
///   counts each stretch's periods rounded up. Workflow #522 BOOK-B4b-2: what the row booked is so
///   counted once, and what it dropped of its stretches is what the two starts lie apart. It starts
///   at `V` at least: a catalog whose rule became a slower one since may have it booked more than the
///   rule now gives.
pub(crate) fn expected_range(
    row: &ResourceBookRow,
    changes: &[BookChange],
    rule: BookRule,
    began_unix_ms: u64,
    read_at_unix_ms: u64,
) -> (i128, i128) {
    let value = i128::from(row.value);
    let BookRule::Regenerating { amount, per_ms, .. } = rule else {
        let expected = with_changes(value, changes);
        return (expected, expected);
    };
    let walk = |start: i128, most: bool| {
        // The changes still to come that take the bound further out: the losses for the most, the
        // gains for the least.
        let mut owed = changes
            .iter()
            .map(signed)
            .filter(|change| (*change < 0) == most)
            .sum::<i128>();
        let mut value = start;
        let mut at = row.as_of_unix_ms;
        for change in changes {
            let to = change.at_unix_ms.max(at);
            value = rule.over(value, at, to, began_unix_ms, owed, most);
            at = to;
            let change = signed(change);
            if (change < 0) == most {
                owed -= change;
            }
            value = value.saturating_add(change);
        }
        rule.over(value, at, read_at_unix_ms, began_unix_ms, owed, most)
    };
    let before_as_of = row
        .as_of_unix_ms
        .saturating_sub(row.base_observed_at_unix_ms)
        .div_ceil(per_ms.get());
    let upper_start = value
        .saturating_sub(i128::from(row.regenerated))
        .saturating_add(i128::from(before_as_of).saturating_mul(i128::from(amount)))
        .saturating_add(i128::from(amount))
        .max(value);
    (walk(value, false), walk(upper_start, true))
}

/// `value` with each of `changes`, nothing regenerated.
fn with_changes(value: i128, changes: &[BookChange]) -> i128 {
    changes
        .iter()
        .fold(value, |value, change| value.saturating_add(signed(change)))
}

/// Workflow #522 BOOK-B4b-2 (the coordinator's rulings of 12-26 on B4b, 21:12, G;
/// `contracts/resource-readings.md`, "Reconciliation", *Proved*): by how much what `row` holds could be
/// wrong and a reading that matches [`expected_range`] (of the same arguments) not show it: the range's
/// width, 0 of a key that does not regenerate. Where the capacity held a regeneration back, the range is
/// narrow because the key is full, whatever was spent before: then the width is everything that may
/// have regenerated on top of the row's value, as without a capacity.
pub(crate) fn match_width(
    row: &ResourceBookRow,
    changes: &[BookChange],
    rule: BookRule,
    began_unix_ms: u64,
    read_at_unix_ms: u64,
) -> u64 {
    let BookRule::Regenerating {
        amount,
        per_ms,
        capacity,
        capacity_since_unix_ms,
    } = rule
    else {
        return 0;
    };
    let range = |rule: BookRule| expected_range(row, changes, rule, began_unix_ms, read_at_unix_ms);
    let (lower, upper) = range(rule);
    let (_, unheld) = range(BookRule::Regenerating {
        amount,
        per_ms,
        capacity: u64::MAX,
        capacity_since_unix_ms,
    });
    let width = if unheld == upper && upper < i128::from(capacity) {
        upper.saturating_sub(lower)
    } else {
        unheld.saturating_sub(with_changes(i128::from(row.value), changes))
    };
    u64::try_from(width).unwrap_or(u64::MAX)
}

/// Workflow #522 BOOK-B3 (ruling 23): how far `reading` lies outside `range`: above its upper bound
/// (positive) or below its lower bound (negative); `None` within it.
pub(crate) fn drift_of(reading: i64, (lower, upper): (i128, i128)) -> Option<i64> {
    let reading = i128::from(reading);
    let by = if reading > upper {
        reading - upper
    } else if reading < lower {
        reading - lower
    } else {
        return None;
    };
    Some(i64::try_from(by).unwrap_or(if by > 0 { i64::MAX } else { i64::MIN }))
}

/// Workflow #522 BOOK-B4b-1: what comparing a run's reading with its key's row found
/// ([`reconciled`]).
enum Reconciled {
    /// It matched ([`Compared::Matched`]).
    Matched {
        width: u64,
        own: Option<u64>,
    },
    Drifted(Box<DriftedRow>),
}

/// A row a run's reading did not match.
struct DriftedRow {
    /// The row ended `drift`, resting on the reading.
    row: ResourceBookRow,
    drift: BookDrift,
    /// A later reading of the run superseded the one that drifted.
    superseded: bool,
}

/// Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, rulings 20 to 24): the run's
/// reading of `fact_key` compared with the stored row `row`, when it is in force and rests on the
/// record the reading replaced: on a mismatch, the row ended `drift` (by the run) resting on the
/// reading, so no row opens on it, what the warning names, and whether a later reading of the run
/// superseded it. `None` when it is not compared, which is told apart from a match (Workflow #522
/// BOOK-B4b-1): no such reading or row, a timeline reset of the key between the row's base and the
/// reading (Workflow #522 BOOK-B4a-1; as an evaluation judges it, a base observed at the reset's very
/// millisecond is before it), no rule of the key, a reading that is no integer, or what the run
/// changed before it not known ([`expected_changes`]; Workflow #522 BOOK-RB: or, of a key it leaves to
/// its own reading, any press of an operation that changes it before that reading, [`ReadBack`];
/// Workflow #522 BOOK-B4b-4a: or a press no page confirmed before it, [`RunPresses`]).
fn reconciled(
    run: &RunBooking,
    fact_key: &str,
    declared: &[&ResourceBookingDeclaration],
    row: Option<&ResourceBookRow>,
) -> Option<Reconciled> {
    let reading = run.readings.get(fact_key)?;
    let row = row.filter(|row| {
        row.state == ResourceBookState::InForce && row.base_event == reading.replaced
    })?;
    if run
        .resets
        .get(fact_key)
        .is_some_and(|reset| row.base_observed_at_unix_ms <= *reset)
    {
        return None;
    }
    if run
        .read_back
        .get(fact_key)
        .is_some_and(|noted| !noted.before_any_press(reading.observed_at_unix_ms))
    {
        return None;
    }
    // Workflow #522 BOOK-B4b-4a: nor what a press no page confirmed took by then.
    if run
        .unconfirmed
        .get(fact_key)
        .is_some_and(|pressed_after| reading.observed_at_unix_ms > *pressed_after)
    {
        return None;
    }
    let rule = *run.rules.get(fact_key)?;
    let value = reading.value?;
    let changes = expected_changes(run, declared, reading.observed_at_unix_ms)?;
    let (began, read_at) = (run.began_unix_ms, reading.observed_at_unix_ms);
    let Some(by) = drift_of(value, expected_range(row, &changes, rule, began, read_at)) else {
        return Some(Reconciled::Matched {
            width: match_width(row, &changes, rule, began, read_at),
            own: least_change(&changes),
        });
    };
    let drifted = ended(
        &ResourceBookRow {
            base_event: reading.event.clone(),
            ..row.clone()
        },
        ResourceBookEndReason::Drift,
        Some(run.run.as_str()),
    );
    let drift = BookDrift {
        fact_key: fact_key.to_owned(),
        runs: row.runs,
        base_observed_at_unix_ms: row.base_observed_at_unix_ms,
        as_of_unix_ms: row.as_of_unix_ms,
        first_run: row.first_run.clone(),
        last_run: row.last_run.clone(),
        by,
    };
    Some(Reconciled::Drifted(Box::new(DriftedRow {
        row: drifted,
        drift,
        superseded: reading.superseded,
    })))
}

/// Workflow #522 BOOK-B4b-2: the smallest of `changes` that changes anything; `None` without one: a
/// run may count and book none.
fn least_change(changes: &[BookChange]) -> Option<u64> {
    changes
        .iter()
        .map(|change| change.amount)
        .filter(|amount| *amount > 0)
        .min()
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

/// Workflow #522 BOOK-B4b-4b: `row` with the run `run` counted on it when no run was: a row of no run yet
/// that the run ends, having booked nothing on it though it may have changed the key, says of its key
/// only what a reading from before the run said ("A row of no run yet, stopped" above). Its sums and
/// when its value was last set stay; any other row stays as it is, and so does one whose run has no text.
fn counted_as(row: &ResourceBookRow, run: Option<&str>) -> ResourceBookRow {
    match run {
        Some(run) if row.runs == 0 => ResourceBookRow {
            runs: 1,
            first_run: Some(run.to_owned()),
            last_run: Some(run.to_owned()),
            ..row.clone()
        },
        _ => row.clone(),
    }
}

/// Workflow #522 BOOK-B4a-1 (the coordinator's rulings of 12-26, ruling 3): the event of the run's
/// last write of the key (`trail`) when the run's adjustments wrote over the record `row` rests on,
/// which a stopped row then rests on: that record holds nothing of what was booked on the row. `None`
/// when the run wrote nothing over it (no write, a reading of its own, a write on another record, a
/// write whose event has no text), and for a row that says nothing its record does not
/// ([`row_counts`]): one that ended `drift` rests on a real reading, and the record of one no run booked
/// on is good as it is.
fn written_over<'a>(row: &ResourceBookRow, trail: Option<&'a KeyTrail>) -> Option<&'a str> {
    let trail = trail?;
    let TrailRoot::PreRun(replaced) = &trail.root else {
        return None;
    };
    (*replaced == row.base_event && row_counts(row) && !trail.last_event.is_empty())
        .then_some(trail.last_event.as_str())
}

/// [`ended`] by the run `by`, resting on the run's last write of the key when that replaced the
/// record the row rested on ([`written_over`]). Workflow #522 BOOK-B4b-4b: a row of no run yet ends as
/// that run's ([`counted_as`]).
fn ended_by_run(
    row: &ResourceBookRow,
    trail: Option<&KeyTrail>,
    reason: ResourceBookEndReason,
    by: Option<&str>,
) -> ResourceBookRow {
    let row = counted_as(row, by);
    let mut ended = ended(&row, reason, by);
    if let Some(event) = written_over(&row, trail) {
        ended.base_event = event.to_owned();
    }
    ended
}

/// A new row in force of no run yet: it rests on `base_event` and its base is the reading of
/// `value` observed at `observed_at_unix_ms`.
fn opened(base_event: &str, value: i64, observed_at_unix_ms: u64, now: u64) -> ResourceBookRow {
    ResourceBookRow {
        state: ResourceBookState::InForce,
        base_event: base_event.to_owned(),
        base_value: value,
        base_observed_at_unix_ms: observed_at_unix_ms,
        regenerated: 0,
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

/// What a row holds once a run is booked on it: its value and its sums.
struct Booked {
    value: i64,
    regenerated: i64,
    gains: i64,
    losses: i64,
}

impl Booked {
    /// Workflow #522 BOOK-B4b-2: books what brings the value to `value`, no less than it is.
    fn regenerate_to(&mut self, value: i128) -> Option<()> {
        let value = i64::try_from(value).ok()?;
        self.regenerated = self
            .regenerated
            .checked_add(value.checked_sub(self.value)?)?;
        self.value = value;
        Some(())
    }
}

/// `run`'s `changes` booked step by step on what `row` holds, gains and losses apart: the new value
/// and the sums, or `None` when a step leaves the range (below 0, or past the largest integer).
///
/// Workflow #522 BOOK-B4b-2 (`contracts/resource-readings.md`, "Bookings", *Booking*): of a key
/// that regenerates by `rule`, what it did since `from_unix_ms` (when the row was last set, or its
/// reading was observed for a row no run booked on yet) is booked before each change and up to
/// `now_unix_ms`, the least of it ([`BookRule::over`]): each stretch's whole periods, none before the
/// capacity's fact held the capacity of `rule`, so that what the row holds is never more than the key
/// does while the catalog's rule is what it was over the stretch. A change is counted at its frame's
/// instant, never after `now_unix_ms`.
fn booked(
    row: &ResourceBookRow,
    run: &RunBooking,
    changes: &[BookChange],
    rule: BookRule,
    from_unix_ms: u64,
    now_unix_ms: u64,
) -> Option<Booked> {
    let mut booked = Booked {
        value: row.value,
        regenerated: row.regenerated,
        gains: row.gains,
        losses: row.losses,
    };
    let began = run.began_unix_ms;
    // The run's gains still to be booked: any of them may have come since the run began.
    let mut owed = changes
        .iter()
        .map(signed)
        .filter(|change| *change > 0)
        .sum::<i128>();
    let mut at = from_unix_ms;
    for change in changes {
        let to = change.at_unix_ms.min(now_unix_ms).max(at);
        booked.regenerate_to(rule.over(booked.value.into(), at, to, began, owed, false))?;
        at = to;
        let amount = i64::try_from(change.amount).ok()?;
        match change.direction {
            ResourceAdjustmentDirection::Gain => {
                owed -= i128::from(amount);
                booked.value = booked.value.checked_add(amount)?;
                booked.gains = booked.gains.checked_add(amount)?;
            }
            ResourceAdjustmentDirection::Consume => {
                booked.value = booked
                    .value
                    .checked_sub(amount)
                    .filter(|value| *value >= 0)?;
                booked.losses = booked.losses.checked_add(amount)?;
            }
        }
    }
    booked.regenerate_to(rule.over(booked.value.into(), at, now_unix_ms, began, owed, false))?;
    Some(booked)
}

/// One key's new row after the run.
enum KeyOutcome {
    /// Workflow #522 BOOK-B4b-1: with whether the run is the first on the row, and the smallest change it
    /// booked on it; BOOK-B4b-4a: and which way it came to the row ([`BookedRun`]).
    Booked {
        row: ResourceBookRow,
        opened: bool,
        after_head: bool,
        read_back: bool,
        least: Option<u64>,
        max_runs: Option<u32>,
    },
    /// Workflow #522 BOOK-B4b, the chain's head: a row of no run yet, opened for the steps after the
    /// run.
    Opened(ResourceBookRow),
    /// Workflow #522 BOOK-B4b-4a: the row in force on the key's record, which the head of a chain leaves
    /// to the steps after it as it is: nothing is written of it. The first run that booked on it.
    Left(Option<String>),
    Stopped(ResourceBookRow, ResourceBookEndReason),
    Underflow(ResourceBookRow, u32),
    /// Workflow #522 BOOK-B4a-1: a row stopped before the run, for the reason it names, moved to the
    /// run's last write of the key ([`written_over`]); nothing else of it changed.
    Followed(ResourceBookRow, ResourceBookEndReason),
}

/// Workflow #522 BOOK-B4b-1: what a run's end plans of one key ([`plan_key`]).
struct KeyPlan {
    /// What it does to the key's row; `None` leaves it as it is.
    outcome: Option<KeyOutcome>,
    drift: Option<BookDrift>,
    compared: Option<ComparedRow>,
}

/// Plans a run's end on `book` (see the module documentation), with `bases` the active record of
/// each of the run's keys and of each key of the book, `now_unix_ms` the Runtime clock, and
/// `unreadable` when the stored book could not be read (no row opens then: what was held is not
/// known). Its write is `None` when nothing is to be written or told; what it found, booked and
/// (BOOK-B4b-4a) handed on is answered beside it either way (Workflow #522 BOOK-B4b-1).
pub(crate) fn book_run(
    book: &mut ResourceBook,
    run: &RunBooking,
    bases: &BTreeMap<String, BookBase>,
    now_unix_ms: u64,
    unreadable: bool,
) -> RunPlan {
    if run.at_entry {
        return RunPlan::default();
    }
    let mut write = None;
    let mut followed = None;
    let mut underflows = Vec::new();
    let mut unwritten = Vec::new();
    let mut drifts = Vec::new();
    let mut proof = RunProof {
        chooses: run.chooses,
        catalog_hash: run.catalog_hash.clone(),
        ..RunProof::default()
    };
    for fact_key in run.keys(book) {
        let KeyPlan {
            outcome,
            drift,
            compared,
        } = plan_key(book, run, &fact_key, bases, now_unix_ms, unreadable);
        drifts.extend(drift);
        proof
            .compared
            .extend(compared.map(|row| (fact_key.clone(), row)));
        let Some(outcome) = outcome else {
            continue;
        };
        // What of it the memory of the proofs is told, once the book took the row.
        let mut booked = None;
        let mut opened_by_head = false;
        let (row, word) = match outcome {
            KeyOutcome::Booked {
                row,
                opened,
                after_head,
                read_back,
                least,
                max_runs,
            } => {
                booked = Some(BookedRun {
                    first_run: row.first_run.clone(),
                    run: run.run.clone(),
                    opened,
                    after_head,
                    read_back,
                    least,
                    max_runs,
                });
                (row, ResourceBookWrite::Booked)
            }
            KeyOutcome::Opened(row) => {
                opened_by_head = true;
                (row, ResourceBookWrite::Opened)
            }
            KeyOutcome::Left(first_run) => {
                let left = HandedOn {
                    first_run,
                    opened: false,
                };
                proof.handed_on.push((fact_key, left));
                continue;
            }
            KeyOutcome::Stopped(row, reason) => (row, ResourceBookWrite::Stopped(reason)),
            KeyOutcome::Underflow(row, runs) => {
                underflows.push((fact_key.clone(), runs));
                (
                    row,
                    ResourceBookWrite::Stopped(ResourceBookEndReason::Underflow),
                )
            }
            KeyOutcome::Followed(row, reason) => {
                if book.set_row(&fact_key, row).is_ok() {
                    followed = followed.or(Some(ResourceBookWrite::Stopped(reason)));
                } else {
                    unwritten.push(fact_key);
                }
                continue;
            }
        };
        if book.set_row(&fact_key, row).is_err() {
            unwritten.push(fact_key);
            continue;
        }
        if opened_by_head {
            let opened = HandedOn {
                first_run: None,
                opened: true,
            };
            proof.handed_on.push((fact_key.clone(), opened));
        }
        proof.booked.extend(booked.map(|run| (fact_key, run)));
        write = match (write, word) {
            (Some(ResourceBookWrite::Booked), _) | (_, ResourceBookWrite::Booked) => {
                Some(ResourceBookWrite::Booked)
            }
            (None, stopped) => Some(stopped),
            (kept, _) => kept,
        };
    }
    // A write that only moved stopped rows is named by the reason of the first of them.
    let write = write.or(followed);
    let write =
        (write.is_some() || !unwritten.is_empty() || !drifts.is_empty()).then_some(BookWrite {
            write,
            underflows,
            unwritten,
            drifts,
        });
    RunPlan { write, proof }
}

/// What the run's end does to one key, and what its reading showed. Workflow #522 BOOK-B3 (the
/// coordinator's rulings of 12-20 on B3, rulings 20 to 25): the run's reading of the key is compared
/// first ([`reconciled`]). A reading that drifted, and that no later reading of the run superseded,
/// ends the row on it and the run books nothing more of the key (ruling 24). One a later reading
/// superseded leaves its ended row in place of the stored one, and the run's end goes on with the
/// later reading ([`book_key`]): that row stays where the run's end writes nothing else. A reading
/// that matches, or that is not compared, leaves the stored row to the run's end as before.
fn plan_key(
    book: &ResourceBook,
    run: &RunBooking,
    fact_key: &str,
    bases: &BTreeMap<String, BookBase>,
    now_unix_ms: u64,
    unreadable: bool,
) -> KeyPlan {
    let declared = run
        .bookings
        .iter()
        .filter(|booking| booking.fact_key == fact_key)
        .collect::<Vec<_>>();
    let stored = if unreadable { None } else { book.row(fact_key) };
    let book_on = |row: Option<&ResourceBookRow>| {
        book_key(row, run, fact_key, bases, now_unix_ms, unreadable)
    };
    let compared = |row: Option<&ResourceBookRow>, found| {
        Some(ComparedRow {
            first_run: row.and_then(|row| row.first_run.clone()),
            found,
        })
    };
    match reconciled(run, fact_key, &declared, stored) {
        None => KeyPlan {
            outcome: book_on(stored),
            drift: None,
            compared: None,
        },
        Some(Reconciled::Matched { width, own }) => KeyPlan {
            outcome: book_on(stored),
            drift: None,
            compared: compared(stored, Compared::Matched { width, own }),
        },
        Some(Reconciled::Drifted(drifted)) => {
            let DriftedRow {
                row,
                drift,
                superseded,
            } = *drifted;
            let later = if superseded {
                book_on(Some(&row))
            } else {
                None
            };
            let compared = compared(Some(&row), Compared::Drifted);
            let outcome = later.unwrap_or(KeyOutcome::Stopped(row, ResourceBookEndReason::Drift));
            KeyPlan {
                outcome: Some(outcome),
                drift: Some(drift),
                compared,
            }
        }
    }
}

/// What the run's end does to one key whose row is `row` (the stored one, or none where the stored
/// book could not be read); `None` leaves it as it is.
fn book_key(
    row: Option<&ResourceBookRow>,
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
    // Workflow #522 BOOK-B4a-3: a reading a timeline reset cleared since holds nothing to book on.
    let cleared = |observed_at_unix_ms: u64| {
        run.cleared
            .get(fact_key)
            .is_some_and(|reset| observed_at_unix_ms <= *reset)
    };
    let adjusted = trail.is_some_and(|trail| !trail.changes.is_empty());
    // Workflow #522 BOOK-RB: the run's own reading after its last press of the key is the balance,
    // whatever it spent: no booking names such a key.
    let read_back = declared.is_empty() && run.reads_back(fact_key, &run.trails);
    let succeeded = current
        && run.outcome_key.as_deref().is_some_and(|outcome_key| {
            if declared.is_empty() {
                // Rulings 1 and 5: an adjustment's change goes into the row in force too; ruling
                // 12 (a key its catalog task changes) and ruling 3 (a run of no catalog task) stop
                // the row instead.
                read_back || (adjusted && !run.any_key && !run.catalog.contains(fact_key))
            } else {
                !run.uncounted && declared.iter().all(|booking| booking.books_on(outcome_key))
            }
        });
    // Workflow #522 BOOK-B4b-1: turns a booking of the key does not count are booked as none, never as
    // one, and what the run ends for it says so.
    let uncounted_turns = succeeded && declared.iter().any(|booking| !run.turns.counts(booking));
    let books = succeeded && !uncounted_turns;
    // Workflow #522 BOOK-B4b-4a: nor is what a press no page confirmed may have changed counted, the run
    // having gone on from it: the row the run would have booked on ends (below), and says so too.
    let unconfirmed = succeeded && run.unconfirmed.contains_key(fact_key);
    let unbooked = if uncounted_turns || unconfirmed {
        ResourceBookEndReason::TurnsUncounted
    } else {
        ResourceBookEndReason::RunUnbooked
    };
    if books && !unreadable {
        // The row the run books on, and whether it is new; the confirmations it books after.
        let on = match (trail.map(|trail| &trail.root), row) {
            // The run's own reading always wins (ruling 2): a new row on it, of a key it books or
            // (BOOK-RB) read back.
            (
                Some(TrailRoot::Reading {
                    value,
                    observed_at_unix_ms,
                }),
                _,
            ) => value
                .filter(|_| {
                    (!declared.is_empty() || read_back)
                        && !cleared(*observed_at_unix_ms)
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
            (_, Some(row)) if rests(row) => {
                (!cleared(row.base_observed_at_unix_ms)).then(|| (row.clone(), false, None))
            }
            // A new row on the key's record from before the run (rulings 2 and 6): a real reading
            // nothing moved after, not expired, no row resting on it yet, and no write of the run.
            (None, row) if !declared.is_empty() => base
                .filter(|base| {
                    base.reading
                        && !cleared(base.observed_at_unix_ms)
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
            if unconfirmed && row.runs > 0 {
                return Some(KeyOutcome::Stopped(
                    ended_by_run(&row, trail, unbooked, by),
                    unbooked,
                ));
            }
            // Workflow #522 BOOK-B4b-4a: a row of no run yet that the run did not open is a chain's head's.
            let after_head = !new && row.runs == 0;
            let changes = changes(run, &declared, trail, after, now_unix_ms);
            let most_runs = declared.iter().map(|booking| booking.max_runs).min();
            let runs = row.runs.saturating_add(1);
            if !new && most_runs.is_some_and(|most| runs > most) {
                return Some(KeyOutcome::Stopped(
                    ended_by_run(&row, trail, ResourceBookEndReason::MaxRuns, by),
                    ResourceBookEndReason::MaxRuns,
                ));
            }
            // Workflow #522 BOOK-B4b-2: since when what the key regenerated is not on the row yet. One no
            // run booked on, new or opened by the head of a chain before this run, says when it was
            // opened, not when its reading was observed: nothing of the time between is on it, and
            // nothing changed the key in it, or no row would have opened on that reading.
            let from_unix_ms = if row.runs == 0 {
                row.base_observed_at_unix_ms
            } else {
                row.as_of_unix_ms
            };
            let rule = run.rules.get(fact_key).copied().unwrap_or(BookRule::Exact);
            let Some(Booked {
                value,
                regenerated,
                gains,
                losses,
            }) = booked(&row, run, &changes, rule, from_unix_ms, now_unix_ms)
            else {
                let runs = row.runs;
                return Some(KeyOutcome::Underflow(
                    ended_by_run(&row, trail, ResourceBookEndReason::Underflow, by),
                    runs,
                ));
            };
            let row = ResourceBookRow {
                state: ResourceBookState::InForce,
                // The row rests on the key's record now: its write of the run, or its base.
                base_event: trail
                    .map_or_else(|| row.base_event.clone(), |trail| trail.last_event.clone()),
                value,
                regenerated,
                gains,
                losses,
                runs,
                first_run: row.first_run.clone().or_else(|| by.map(str::to_owned)),
                last_run: by.map(str::to_owned),
                as_of_unix_ms: now_unix_ms,
                end: None,
                ..row
            };
            if unconfirmed {
                // No run had booked on the row. One that ended so says nothing of its key, whose record
                // would stand for what there is: the run's own reading from before it spent, or one no
                // dispatch is counted against. So it ends as the run's, with what the run did confirm,
                // and the key waits for a reading.
                return Some(KeyOutcome::Stopped(ended(&row, unbooked, by), unbooked));
            }
            return Some(KeyOutcome::Booked {
                row,
                opened: runs == 1,
                after_head,
                read_back,
                least: least_change(&changes),
                max_runs: most_runs,
            });
        }
    }
    // Workflow #522 BOOK-B4b, the chain's head: the run took nothing of the key, a step after it does.
    // The row stays as it is, and with none on the key's record one opens there for that step, by the
    // rules a run that books the key opens one.
    if run.hands_on.contains(fact_key) && !run.any_key {
        if let Some(row) = row
            && rests(row)
        {
            return Some(KeyOutcome::Left(row.first_run.clone()));
        }
        let quiet_since_unix_ms = if trail.is_some() {
            run.own_quiet_since_unix_ms
        } else {
            run.quiet_since_unix_ms
        };
        let base = base.filter(|base| {
            !unreadable
                && current
                && base.reading
                && !cleared(base.observed_at_unix_ms)
                && row.is_none_or(|row| row.base_event != base.event)
                && opens(
                    Some(base),
                    base.observed_at_unix_ms,
                    quiet_since_unix_ms,
                    now_unix_ms,
                )
        })?;
        return base.value.map(|value| {
            KeyOutcome::Opened(opened(
                &base.event,
                value,
                base.observed_at_unix_ms,
                now_unix_ms,
            ))
        });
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
                unbooked,
                by,
            ),
            unbooked,
        ));
    }
    // Not booked: the row in force on the record the key held before the run ends; a run of no
    // catalog task ends every row in force of a key it does not book (ruling 3).
    let row = row?;
    if rests(row) || (run.any_key && declared.is_empty() && row.state == ResourceBookState::InForce)
    {
        return Some(KeyOutcome::Stopped(
            ended_by_run(row, trail, unbooked, by),
            unbooked,
        ));
    }
    // Workflow #522 BOOK-B4a-1: a row stopped before the run goes where the run's writes took the
    // record it rests on, whatever the run's end.
    let end = row
        .end
        .as_ref()
        .filter(|_| row.state == ResourceBookState::Ended)?;
    let base_event = written_over(row, trail)?.to_owned();
    Some(KeyOutcome::Followed(
        ResourceBookRow {
            base_event,
            ..row.clone()
        },
        end.reason,
    ))
}

/// Workflow #522 BOOK-B4a-3 (the coordinator's rulings of 12-26; `contracts/instance-fact-store.md`,
/// "Resource book facts"): what the row `row` of a key says of `record`, the key's active record, to
/// an evaluation of an instance whose books are in use. `None` reads the record as without a book:
///
/// - the row rests on another record: a newer reading, or a write it does not follow;
/// - no run booked on it (it only keeps other runs from opening a row on the record, or a chain's head
///   opened it for the step after it, which has not come), or it is `held`: the record is good as it is.
///   Workflow #522 BOOK-B4b-4b: but not once something outside its runs ended a row a chain's head opened
///   ([`row_counts`]);
/// - it ended `drift`: it rests on the real reading that did not match it.
///
/// A row in force gives its booked value; one that ended for any other reason, and one whose numbers
/// are no amounts, give a key whose amount is not known. A row what it holds of cannot be trusted is
/// not asked ([`awaits_reading`]).
pub(crate) fn row_state(row: &ResourceBookRow, record: &BookBase) -> Option<GivenBookState> {
    if !row_counts(row) || row.base_event != record.event {
        return None;
    }
    let stopped = GivenBookState::Stopped {
        as_of_unix_ms: row.as_of_unix_ms,
    };
    if row.state != ResourceBookState::InForce {
        return Some(stopped);
    }
    let amount = |value: i64| u64::try_from(value).ok();
    // Workflow #522 BOOK-B4b-2: what the row booked of regeneration came back whatever the record says,
    // an adjustment's write of it included, which holds none of it: a spending gate may count on it as
    // on the reading, so it is on both.
    let with_regenerated = |value: i64| amount(value)?.checked_add(amount(row.regenerated)?);
    let numbers = (
        record.value.and_then(with_regenerated),
        with_regenerated(row.base_value),
        amount(row.losses),
        amount(row.value),
    );
    Some(match numbers {
        (Some(held), Some(base), Some(losses), Some(value)) => {
            GivenBookState::in_force(held, base, losses, value, row.as_of_unix_ms)
        }
        _ => stopped,
    })
}

/// Workflow #522 BOOK-B4a-3: whether the key of `row` still waits for a reading at `now_unix_ms`
/// because neither the row nor `record`, the key's active record, can be taken as it stands since
/// `since_unix_ms`: a write of the book failed then, or the instance's switch was turned off. It
/// waits when runs had booked on the row on a reading observed by then. It does not once a real
/// reading replaced the record the row rests on, nor once the record expired (it is unknown as it
/// is). A record that is no real reading and that the row does not rest on is a run's write the row
/// did not follow, or has yet to: it holds no more of what was booked than the one before. Workflow #522
/// BOOK-B4b-4b: a row in force a chain's head opened, no run on it yet, waits too: what could not be
/// written, or was left out, may be the end of the step that took the key.
pub(crate) fn awaits_reading(
    row: &ResourceBookRow,
    record: &BookBase,
    since_unix_ms: u64,
    now_unix_ms: u64,
) -> bool {
    (row_counts(row) || row.state == ResourceBookState::InForce)
        && row.base_observed_at_unix_ms <= since_unix_ms
        && record
            .expires_at_unix_ms
            .is_none_or(|expires_at| now_unix_ms <= expires_at)
        && (row.base_event == record.event || !record.reading)
}

/// Whether `row` can say anything its record does not: a run booked on it, and it is neither `held`
/// nor ended `drift` ([`row_state`]). Workflow #522 BOOK-B4b-4b: or it was in force with no run on it, as a
/// chain's head opens one, when a start, a takeover or an outside input ended it: no run is named by
/// those, and what a step after the head had done by then is not known. A run that keeps others from
/// opening a row on its own reading leaves none of these three.
fn row_counts(row: &ResourceBookRow) -> bool {
    let ended_for = row.end.as_ref().map(|end| end.reason);
    let counts = row.runs > 0
        || matches!(
            ended_for,
            Some(
                ResourceBookEndReason::Restart
                    | ResourceBookEndReason::Takeover
                    | ResourceBookEndReason::OutsideInput
            )
        );
    counts
        && row.state != ResourceBookState::Held
        && ended_for != Some(ResourceBookEndReason::Drift)
}

/// Plans an event outside a run that stops the book: each row in force ends with `reason` (by
/// `by`). Workflow #522 BOOK-B4b-4b: at the end of a run without a terminal (`run_unbooked`, by that run),
/// a row of no run yet ends as that run's ([`counted_as`]). Whether a row changed, and the keys whose row
/// the format could not take.
pub(crate) fn stop_book(
    book: &mut ResourceBook,
    reason: ResourceBookEndReason,
    by: Option<&str>,
) -> (bool, Vec<String>) {
    let run = by.filter(|_| reason == ResourceBookEndReason::RunUnbooked);
    let in_force = book
        .rows()
        .filter(|(_, row)| row.state == ResourceBookState::InForce)
        .map(|(fact_key, row)| (fact_key.to_owned(), row.clone()))
        .collect::<Vec<_>>();
    let mut changed = false;
    let mut unwritten = Vec::new();
    for (fact_key, row) in in_force {
        let ended = ended(&counted_as(&row, run), reason, by);
        if book.set_row(&fact_key, ended).is_ok() {
            changed = true;
        } else {
            unwritten.push(fact_key);
        }
    }
    (changed, unwritten)
}
