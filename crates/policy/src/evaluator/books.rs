// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B4a-2 (the coordinator's rulings of 12-26; `contracts/scheduling/README.md`,
//! "Fact Refresh", "Task Reserves", "Pool lines"): what the host gives an evaluation of its
//! instances' resource books, beside the readings of the pools read from rows of a list
//! ([`super::GivenPoolReadings::give_books`]), and what a key's row changes of its record's reading.
//!
//! - **In force.** The key reads the row's booked value for every reader that spends nothing: a
//!   `fact` and a `resource_projection` predicate, the ranking, a goal's gap and a need's holding,
//!   the no-progress guard, a selection document's fields. The spending gates (the reserves, the
//!   pools' lines, the lines a person sets, and the spend values a dispatch is told) read the lower
//!   of two amounts: the record's reading less the consumption dispatched since it, as without a
//!   book, and the row's spendable value less the consumption dispatched since the row was last set
//!   (`super::PoolValues::spend`; a reserve counts the other tasks' dispatches alone, so it takes its
//!   own lower one, `super::PoolValues::reserve`). So every gate of a hard line, a reserve or a spend
//!   line reads an amount no higher than without the book. A trigger, a goal's gap and a need's
//!   holding read the booked value, a gain only booked included, so whether a candidate comes up and
//!   how many turns its goal still lacks may differ from what the spendable value would give; what it
//!   spends is still bounded by those gates, each by its own amount. Which candidates pass, their
//!   turns and the total spent may differ from what they would be without the book too (the
//!   contract's "Pool lines", *What a book keeps*).
//! - **Stopped.** The key is unknown, `fact_stale`, for every reader, and its reading is asked for
//!   as an unknown key's is. A candidate whose turns the gap of a goal on such a pool would bound
//!   waits for that reading (`super::hold_unbounded_turns`).
//! - **The record rules.** A row counts only while it rests on the record the evaluation reads, and
//!   only as long as that record does: its expiry, its age and the timeline's resets are the
//!   record's own.
//! - **Covering** (Workflow #522 BOOK-B4b-3, the coordinator's rulings of 12-26 on B4b). A row in force
//!   the host marks so ([`GivenBooks::give_covering`]) holds what every run of its instance that ended
//!   before it was last set took and gave. A run told its turns that the row holds
//!   ([`super::covered`]) no longer leaves the key's pool unread, and a candidate a spending gate holds
//!   that what the row holds ([`super::PoolValues::covering_row`]) would let pass, its record's reading
//!   too low or a gain no reading showed yet all it lacks, asks for the key's reading
//!   ([`LiftingReads`]); it is still held by the lower amount. No row is marked by itself: the host marks
//!   one, where the instance's `scheduling.resource_book.spending` is on (BOOK-B4b-4b).
//!
//! A capacity, a comparand, a line's reference and a consumption read from a fact read the record
//! alone. Without a book given, every reader reads as before, byte for byte.

use std::collections::{BTreeMap, BTreeSet};

use super::{DecisionReason, InstanceSnapshot, ObservedFact, TimelineResets, survives_resets};
use crate::codes::PoolAmountSource;
use crate::{CompiledCatalog, FactValue, ObservationRef, ScopeSelector};

/// What the host gives of its instances' resource books (`session.book`) for one evaluation: the
/// instances whose books are in use, and per key what its row says, for the rows that change
/// anything. Memory only: none of it enters a snapshot or decision identity here. The forward
/// projection, the strategy report and the reading faces are given none, but for a view of the pools
/// that asks what they say (Workflow #522 BOOK-B5-1, [`crate::pool_view_books`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GivenBooks {
    /// The instances whose books are in use, a row given or not: on these a candidate a spending
    /// gate or a selection document holds because a pool's amount is unknown asks for its reading.
    instances: BTreeSet<String>,
    /// By instance alias and then fact key.
    keys: BTreeMap<String, BTreeMap<String, GivenRow>>,
}

/// One key's row as given.
#[derive(Debug, Clone, PartialEq, Eq)]
struct GivenRow {
    book: GivenBook,
    /// Workflow #522 BOOK-B4b-3: the run that last set the row, where the row covers the runs before it
    /// ([`GivenBooks::give_covering`]); `None` on an unmarked row.
    covering_run: Option<String>,
}

/// What one key's row says on the record it rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GivenBook {
    /// When the record the row rests on was observed: the row counts only for a record observed
    /// then, and a timeline reset that removes that record removes it.
    pub record_observed_at_unix_ms: u64,
    pub state: GivenBookState,
}

/// The state of one key's row, as an evaluation reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GivenBookState {
    /// The row books on its record ([`GivenBookState::in_force`]).
    InForce {
        /// The booked value.
        value: u64,
        /// The value with the losses booked and without the gains no reading showed: what the
        /// spending gates may count on.
        spendable: u64,
        /// When the value was last set.
        as_of_unix_ms: u64,
    },
    /// The row stopped after it booked: what the key holds is not known.
    Stopped {
        /// When its value was last set.
        as_of_unix_ms: u64,
    },
}

impl GivenBookState {
    /// The state of a row in force from its numbers: `record_value` what the record it rests on
    /// holds now, `base_value` the reading it opened on, `losses` the sum of the losses booked, and
    /// its booked `value`, last set at `as_of_unix_ms`. A run's adjustment that a page showed is in
    /// the record already, so a gain it read stays spendable (`record_value` above `base_value`)
    /// and a loss it read is not taken twice (below it): the spendable value is
    /// `record_value − losses + max(0, base_value − record_value)`, at least 0.
    pub fn in_force(
        record_value: u64,
        base_value: u64,
        losses: u64,
        value: u64,
        as_of_unix_ms: u64,
    ) -> Self {
        Self::InForce {
            value,
            spendable: record_value.max(base_value).saturating_sub(losses),
            as_of_unix_ms,
        }
    }

    /// Workflow #522 BOOK-B5-1: whether the row's booked value holds a gain no reading showed yet,
    /// which no spending gate counts on: the row is in force and its booked value is above its
    /// spendable one ([`Self::in_force`]).
    pub(crate) fn holds_unconfirmed_gain(self) -> bool {
        match self {
            Self::InForce {
                value, spendable, ..
            } => value > spendable,
            Self::Stopped { .. } => false,
        }
    }

    /// The same state set at `at_least` when it was set before.
    fn set_no_earlier(self, at_least: u64) -> Self {
        match self {
            Self::InForce {
                value,
                spendable,
                as_of_unix_ms,
            } => Self::InForce {
                value,
                spendable,
                as_of_unix_ms: as_of_unix_ms.max(at_least),
            },
            Self::Stopped { as_of_unix_ms } => Self::Stopped {
                as_of_unix_ms: as_of_unix_ms.max(at_least),
            },
        }
    }
}

impl GivenBooks {
    /// The books of the instance `instance_id` (its alias) are in use.
    pub fn use_on(&mut self, instance_id: &str) {
        self.instances.insert(instance_id.to_owned());
    }

    /// Gives what the row of `fact_key` of the instance `instance_id` says; a later one for the
    /// same key replaces it. An instance a row is given for counts as one whose books are in use. A
    /// row is never set before the record it rests on was observed.
    pub fn give(&mut self, instance_id: &str, fact_key: &str, book: GivenBook) {
        self.give_row(instance_id, fact_key, book, None);
    }

    /// Workflow #522 BOOK-B4b-3: [`Self::give`] of a row the host says covers the runs before it: each
    /// run of the instance that ended was booked on it as it did, or stopped it, or does not touch the
    /// key, so what such a run took and gave is in the row once the row was set after it was
    /// dispatched. `last_run` is the run that last set the row, its identifier's text as the row names
    /// it (`last_run` of a `session.book` row): the row tells its own run from another by it
    /// ([`super::HandedRuns::note_dispatch_at`]). Only a row in force covers anything.
    pub fn give_covering(
        &mut self,
        instance_id: &str,
        fact_key: &str,
        book: GivenBook,
        last_run: &str,
    ) {
        self.give_row(instance_id, fact_key, book, Some(last_run.to_owned()));
    }

    fn give_row(
        &mut self,
        instance_id: &str,
        fact_key: &str,
        book: GivenBook,
        covering_run: Option<String>,
    ) {
        self.use_on(instance_id);
        let book = GivenBook {
            state: book.state.set_no_earlier(book.record_observed_at_unix_ms),
            ..book
        };
        self.keys
            .entry(instance_id.to_owned())
            .or_default()
            .insert(fact_key.to_owned(), GivenRow { book, covering_run });
    }

    /// Whether no instance's books are in use.
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// Whether the books of the instance `instance_id` are in use.
    pub(crate) fn used_on(&self, instance_id: &str) -> bool {
        self.instances.contains(instance_id)
    }

    /// What the row of the key `fact` holds says on it: the one of its own instance, while it rests
    /// on this very record and the record holds an integer. `None` reads the record as without a
    /// book.
    pub(crate) fn on(&self, fact: &ObservedFact) -> Option<GivenBookState> {
        self.row_on(fact).map(|row| row.book.state)
    }

    fn row_on(&self, fact: &ObservedFact) -> Option<&GivenRow> {
        let (ScopeSelector::Instance { instance_id }, FactValue::Integer(_)) =
            (&fact.scope, &fact.value)
        else {
            return None;
        };
        self.keys
            .get(instance_id)?
            .get(&fact.fact_key)
            .filter(|row| row.book.record_observed_at_unix_ms == fact.observed_at_unix_ms)
    }

    /// Workflow #522 BOOK-B4b-3: when the row of the key `fact` holds was last set, and by which run,
    /// while it is in force on this record and covers the runs before it ([`Self::give_covering`]).
    pub(super) fn covering_since(&self, fact: &ObservedFact) -> Option<(u64, &str)> {
        let row = self.row_on(fact)?;
        let last_run = row.covering_run.as_deref()?;
        match row.book.state {
            GivenBookState::InForce { as_of_unix_ms, .. } => Some((as_of_unix_ms, last_run)),
            GivenBookState::Stopped { .. } => None,
        }
    }

    /// The booked value of the key `fact` holds and when it was last set, while its row is in force
    /// ([`Self::on`]).
    pub(crate) fn booked(&self, fact: &ObservedFact) -> Option<(i64, u64)> {
        match self.on(fact)? {
            GivenBookState::InForce {
                value,
                as_of_unix_ms,
                ..
            } => Some((i64::try_from(value).ok()?, as_of_unix_ms)),
            GivenBookState::Stopped { .. } => None,
        }
    }

    /// Whether the row of the key `fact` holds stopped ([`Self::on`]).
    pub(crate) fn stopped(&self, fact: &ObservedFact) -> bool {
        matches!(self.on(fact), Some(GivenBookState::Stopped { .. }))
    }

    /// The books as the timeline's `resets` leave them, by the rule a fact obeys, at the time the
    /// record each row rests on was observed; and with every row in force whose value the key
    /// cannot hold read as stopped: one past the constant capacity of a pool read from the key (a
    /// booked gain is not held to it), which would fail the whole evaluation, or past the integer
    /// range.
    pub(super) fn project(
        &mut self,
        catalog: &CompiledCatalog,
        resets: &TimelineResets<'_>,
        instances: &[InstanceSnapshot],
    ) {
        if self.keys.is_empty() {
            return;
        }
        let mut held_to = BTreeMap::<(&str, &str), u64>::new();
        for pool in &catalog.catalog().pools.pools {
            if pool.value_source.is_static() {
                continue;
            }
            if let (
                ScopeSelector::Instance { instance_id },
                ObservationRef::Fact { fact_key },
                Some(capacity),
            ) = (&pool.scope, &pool.observation, pool.capacity.constant())
            {
                held_to
                    .entry((instance_id.as_str(), fact_key.as_str()))
                    .and_modify(|least| *least = capacity.min(*least))
                    .or_insert(capacity);
            }
        }
        for (instance_id, keys) in &mut self.keys {
            let scope = ScopeSelector::Instance {
                instance_id: instance_id.clone(),
            };
            keys.retain(|fact_key, row| {
                survives_resets(
                    resets,
                    instances,
                    &scope,
                    fact_key,
                    row.book.record_observed_at_unix_ms,
                    &mut None,
                )
            });
            for (fact_key, GivenRow { book, .. }) in keys {
                let GivenBookState::InForce {
                    value,
                    spendable,
                    as_of_unix_ms,
                } = book.state
                else {
                    continue;
                };
                let most = value.max(spendable);
                let past = held_to
                    .get(&(instance_id.as_str(), fact_key.as_str()))
                    .is_some_and(|capacity| most > *capacity);
                if past || i64::try_from(most).is_err() {
                    book.state = GivenBookState::Stopped { as_of_unix_ms };
                }
            }
        }
    }
}

/// `reason` with `pool_amount_source` `book` when the pool's amount it names was read from a
/// resource book (`booked`); as it is otherwise.
pub(crate) fn with_amount_source(mut reason: DecisionReason, booked: bool) -> DecisionReason {
    if booked {
        reason.outcome = reason.outcome.pool_amount_source(PoolAmountSource::Book);
        reason.detail.push_str(" pool_amount_source=book");
    }
    reason
}

/// Workflow #522 BOOK-B4b-3 (the coordinator's rulings of 12-26 on B4b, question 3;
/// `contracts/scheduling/README.md`, "Fact Refresh", *A hold its row would lift*): the pools, by id,
/// whose readings a candidate a spending gate holds asks for. The gate read the lower of two amounts and
/// held it; what the covering rows of these pools' keys hold ([`super::PoolValues::covering_row`]) would
/// let it pass. It is held all the same. Empty where they would not, and without a covering row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LiftingReads {
    pub(crate) pools: Vec<String>,
    /// Of these, the pools whose row alone, without the gain no reading showed, is short too: that gain
    /// is what the candidate lacks. Of the others the record's reading alone is short.
    pub(crate) gains: Vec<String>,
}

impl LiftingReads {
    /// The reading of `pool_id` is asked for, for the `gain` its row holds or for its record's reading.
    pub(crate) fn note(&mut self, pool_id: &str, gain: bool) {
        self.pools.push(pool_id.to_owned());
        if gain {
            self.gains.push(pool_id.to_owned());
        }
    }

    pub(crate) fn join(&mut self, other: &Self) {
        self.pools.extend_from_slice(&other.pools);
        self.gains.extend_from_slice(&other.gains);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.pools.is_empty()
    }
}

/// Workflow #522 BOOK-B4b-3: `reason` with `pool_amount_source` `book_gain_unread` when it names one of
/// `pools`, the pools whose gains no reading showed are what the held candidate lacks
/// ([`LiftingReads::gains`]); as it is otherwise.
pub(crate) fn with_gain_unread(mut reason: DecisionReason, pools: &[String]) -> DecisionReason {
    let named = reason
        .outcome
        .value("pool_id")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|named| pools.iter().any(|pool_id| pool_id == named));
    if named {
        let source = PoolAmountSource::BookGainUnread;
        reason.outcome = reason.outcome.pool_amount_source(source);
        reason.detail = reason.detail.replace(" pool_amount_source=book", "");
        reason
            .detail
            .push_str(&format!(" pool_amount_source={}", source.as_str()));
    }
    reason
}

/// `reason` with `fact_keys`, the keys `book_keys` its predicates read at their booked values, each
/// once in key order; as it is without one.
pub(super) fn with_book_keys<'k>(
    mut reason: DecisionReason,
    book_keys: impl IntoIterator<Item = &'k String>,
) -> DecisionReason {
    let keys = book_keys.into_iter().collect::<BTreeSet<_>>();
    if !keys.is_empty() {
        reason.outcome = reason.outcome.fact_keys(keys.into_iter().cloned());
        reason
            .detail
            .push_str("; fact_keys are read from the instance's resource book");
    }
    reason
}
