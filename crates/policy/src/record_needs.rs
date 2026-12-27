// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #455 RR3 (register §1.538; `contracts/resource-targets.md`, "Needs computed from the
//! records"; `contracts/standard-pack-goal-tables.md`, "What is computed"): what the characters a
//! person recorded still need, as the host computes it before each evaluation from the stored
//! records, the root's tables, the progress lists and the holdings, and gives it to the evaluator
//! in memory beside the left-out facts ([`crate::LeftOutFacts::give_record_needs`]). Nothing of it
//! is stored.
//!
//! - **What the host reads through here** ([`NeedsProjection`]): the holding of a pool as the
//!   evaluator reads a target's inventory (the same time-validity projection of the facts and of
//!   the readings given to the pools read from rows of a list, and the same observation), and
//!   whether a progress list is still fresh by the rules a list a pool is read from obeys (its own
//!   expiry, the timeline's resets).
//! - **What the host gives** ([`InstanceRecordNeeds`]): for one instance, each pool's need with how
//!   it was reached ([`PoolNeedKind`]), every part that is not applied, not known, or names what is
//!   not counted ([`RecordNeedsNote`]), the tables' sha256, when the records were set and when the
//!   set's freshness ends; its identity covers all of them. Workflow #522 BOOK-B5-3: and, outside
//!   its identity, the pools whose holding it took from the instance's resource book
//!   ([`InstanceRecordNeeds::booked_pools`]).
//! - **What the evaluator does with it**: it stacks it on the stored goals
//!   (`crate::resource_targets::stack_record_needs`), says it in the candidates' reasons
//!   ([`InstanceRecordNeeds::note_reasons`], [`need_reason`]), and hashes its identity into each
//!   candidate's decision identity. #455 RR4b-2 (register §1.562): it hands out, beside the
//!   evaluation, the set and each goal's `goal_records_need` numbers with the tasks whose term
//!   carried them ([`EvaluatedNeeds`]), which the host keeps for the goal page.
//!
//! Nothing here reads a clock, a file, a lock or the ledger.

use std::collections::{BTreeMap, BTreeSet};

use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{GoalProblem, ResourceTargetPendingReason};
use actingcommand_selection_policy::UnknownReason;
use sha2::{Digest, Sha256};

use crate::codes::PolicyCode;
use crate::evaluator::{
    TimelineResets, UnknownReasonToken, produced_unread, project_given_validity,
    project_time_validity, survives_resets, timeline_resets, unknown_token,
};
use crate::resource_targets::{
    TargetObservation, bounded_list, observe_target, pending_name, pool_makers,
    resolve_target_pool, target_pool,
};
use crate::{
    CompiledCatalog, DecisionReason, EvaluationFacts, EvaluationTime, GivenPoolReadings,
    HandedRuns, ListRowsUnknown, PolicyEvaluationResult, ScopeSelector, TaskDecision,
};

/// The version word the identity of a computed set is hashed under.
const IDENTITY_VERSION: &str = "actingcommand.goal-records-needs.v1";

/// The needs computed for every instance that holds stored records, by instance alias; an
/// instance without stored records has none, and its evaluation is as without this slice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordNeeds {
    instances: BTreeMap<String, InstanceRecordNeeds>,
}

impl RecordNeeds {
    /// Gives the instance `instance_id` its computed set; a later one replaces it.
    pub fn give(&mut self, instance_id: impl Into<String>, needs: InstanceRecordNeeds) {
        self.instances.insert(instance_id.into(), needs);
    }

    /// The computed set of the instance `instance_id`.
    pub fn get(&self, instance_id: &str) -> Option<&InstanceRecordNeeds> {
        self.instances.get(instance_id)
    }

    /// Whether no instance has a computed set.
    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    /// Every instance's computed set, by alias.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, &InstanceRecordNeeds)> {
        self.instances.iter()
    }
}

/// How a pool's need was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolNeedKind {
    /// The pool of an item without a recipe: what the characters need of it after taking apart
    /// lands on it.
    Lands,
    /// The pool of an item with a recipe whose holding is known: the part of the item's need its
    /// holding covers (the rest is made, and its recipe's items are needed instead).
    Covered,
    /// The pool of an item with a recipe whose holding is not known: the item's whole need, and
    /// nothing is taken apart below it.
    Unsplit,
    /// #455 MAKE (register §1.558): the pool of an item with a recipe whose holding is known and
    /// below its need, and whose recipe's items in hand pay for `made` of it now (above 0): the
    /// part its holding covers and the made part, a goal asked of the rules that make it alone
    /// ([`InstanceRecordNeeds::making_from`]). What is not covered is made as for
    /// [`PoolNeedKind::Covered`], its recipe's items needed instead.
    Making { made: u64 },
}

/// One pool's computed need, in the pool's own units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolNeed {
    pub need: u64,
    pub kind: PoolNeedKind,
}

/// One stored record, by its entry and key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordRef {
    pub entry: String,
    pub key: String,
}

impl RecordRef {
    /// The record as a reason's detail names it: `<entry>/<key>`.
    fn item(&self) -> String {
        format!("{}/{}", self.entry, self.key)
    }
}

/// Why a progress list gives no reading: the reason a list a pool is read from has for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressListUnknown {
    /// The instance holds no such list, or a timeline reset invalidated it: `fact_missing`.
    FactMissing,
    /// The list is past its expiry: `fact_expired`.
    FactExpired,
    /// The list's confidence is 0: `fact_low_confidence`.
    FactLowConfidence,
    /// The list is no record list, or one of its rows holds no text under the list's key column:
    /// `type_mismatch`.
    TypeMismatch,
}

impl ProgressListUnknown {
    /// Workflow #455 RR4b-1 (register §1.557): the token of the vocabulary `unknown_reason` it is,
    /// the word the note's reason says it with, which the goal page's view carries.
    pub const fn token(self) -> &'static str {
        unknown_token(self.reason())
    }

    /// The fact reading's reason it is.
    const fn reason(self) -> UnknownReason {
        match self {
            Self::FactMissing => UnknownReason::FactMissing,
            Self::FactExpired => UnknownReason::FactExpired,
            Self::FactLowConfidence => UnknownReason::FactLowConfidence,
            Self::TypeMismatch => UnknownReason::TypeMismatch,
        }
    }
}

impl From<ListRowsUnknown> for ProgressListUnknown {
    fn from(unknown: ListRowsUnknown) -> Self {
        match unknown {
            ListRowsUnknown::FactMissing => Self::FactMissing,
            ListRowsUnknown::FactLowConfidence => Self::FactLowConfidence,
            ListRowsUnknown::TypeMismatch => Self::TypeMismatch,
        }
    }
}

/// One part of a computed set that adds nothing, or names what is not counted, each with the
/// code the run says it with (one code, one cause).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordNeedsNote {
    /// `goal_records_not_applied`: a stored record the root in force does not declare (its entry
    /// applies no table of the root's accepted tables, its key is no key of that table, or its
    /// target names a column or a position the key's ladder does not hold; `record` none for a
    /// stored record its reader does not read), with the word a goal edit of it would be refused
    /// with now; or, fix round 1, a record whose table and key an earlier stored record names
    /// already under another entry (`key_repeated`, which no edit refuses: a key is walked once).
    /// The record adds nothing.
    NotApplied {
        record: Option<RecordRef>,
        problem: GoalProblem,
    },
    /// `goal_records_not_held`: the table's `held_by` list, read whole, holds no row of the key:
    /// known, and the record adds nothing.
    NotHeld { record: RecordRef },
    /// `goal_records_progress_unknown`: the list a column of the record reads (`column`), or the
    /// table's `held_by` list (`column` none: the whole record), gives no reading, and why.
    ProgressUnknown {
        record: RecordRef,
        column: Option<String>,
        fact_key: String,
        reason: ProgressListUnknown,
    },
    /// `goal_records_row_missing` (fix round 1, the review: its own cause): the list is known and
    /// holds no row of the key (a list other than the table's `held_by` one): its reading has not
    /// covered the character.
    RowMissing {
        record: RecordRef,
        column: String,
        fact_key: String,
    },
    /// `goal_records_reading_missing`: the list holds the key's row without the column's reading
    /// column `reading`: the package that reads the list does not write it.
    ReadingMissing {
        record: RecordRef,
        column: String,
        fact_key: String,
        reading: String,
    },
    /// `goal_records_position_unknown`: the column's readings form no position of its ladder (a
    /// reading of another kind than a whole number or a truth value, or a tuple equal to no
    /// position).
    PositionUnknown { record: RecordRef, column: String },
    /// `goal_records_holding_unknown`: the holding of an item with a recipe is not known (`reason`
    /// the observation's, none when its pool names no pool of the instance), so nothing below it
    /// is taken apart.
    HoldingUnknown {
        item: String,
        pool_id: String,
        reason: Option<ResourceTargetPendingReason>,
    },
    /// #455 RR3c (register §1.543): `goal_records_holding_unknown` with `unknown_reason`
    /// `fact_stale`: the holding of an item with a recipe is unread, the production told under a
    /// goal's gap on its pool since its reading having reached that gap (#455 RR3d, register
    /// §1.548: summed over the dispatches since the reading; [`NeedHolding::Unread`]), so nothing
    /// below the item is taken apart.
    HoldingUnread { item: String, pool_id: String },
    /// `goal_records_item_unweighed`: an item without a recipe and without a pool: shown with
    /// what the characters need of it, weighing nothing.
    ItemUnweighed { item: String, need: u64 },
    /// `goal_records_condition`: a step the walk takes is asked a condition that is no column's,
    /// which asks for nothing countable.
    Condition {
        record: RecordRef,
        column: String,
        condition: String,
    },
}

/// The length-prefixed parts an identity is hashed from.
struct IdentityWriter(Sha256);

impl IdentityWriter {
    fn text(&mut self, text: &str) {
        self.0.update((text.len() as u64).to_be_bytes());
        self.0.update(text.as_bytes());
    }

    fn number(&mut self, number: u64) {
        self.0.update(number.to_be_bytes());
    }

    fn optional(&mut self, number: Option<u64>) {
        match number {
            None => self.text("none"),
            Some(number) => {
                self.text("some");
                self.number(number);
            }
        }
    }

    fn record(&mut self, record: Option<&RecordRef>) {
        match record {
            None => self.text("none"),
            Some(record) => {
                self.text(&record.entry);
                self.text(&record.key);
            }
        }
    }
}

impl RecordNeedsNote {
    /// #455 RR4b-2 (register §1.562): the token of `unknown_reason` the note's reason carries, as
    /// [`InstanceRecordNeeds::note_reasons`] says it: of a progress list that gives no reading, and
    /// of a holding not known (its observation's; none when the id names no pool) or unread
    /// (`fact_stale`); none for every other note. The goal page's `note` rows read it here.
    pub fn reason_token(&self) -> Option<&'static str> {
        match self {
            Self::ProgressUnknown { reason, .. } => Some(reason.token()),
            Self::HoldingUnknown { reason, .. } => {
                reason.map(|pending| unknown_token(pending_unknown(pending)))
            }
            Self::HoldingUnread { .. } => Some(unknown_token(UnknownReason::FactStale)),
            Self::NotApplied { .. }
            | Self::NotHeld { .. }
            | Self::RowMissing { .. }
            | Self::ReadingMissing { .. }
            | Self::PositionUnknown { .. }
            | Self::ItemUnweighed { .. }
            | Self::Condition { .. } => None,
        }
    }

    /// #455 RR4b-2 fix round 1 (register §1.562): the code the candidates' reason says the note
    /// with, one for each kind of note (a holding unread is said as one not known). The one
    /// mapping: [`InstanceRecordNeeds::note_reasons`] and the goal page's `note` rows both take
    /// the code here.
    pub const fn code(&self) -> PolicyCode {
        match self {
            Self::NotApplied { .. } => PolicyCode::GoalRecordsNotApplied,
            Self::NotHeld { .. } => PolicyCode::GoalRecordsNotHeld,
            Self::ProgressUnknown { .. } => PolicyCode::GoalRecordsProgressUnknown,
            Self::RowMissing { .. } => PolicyCode::GoalRecordsRowMissing,
            Self::ReadingMissing { .. } => PolicyCode::GoalRecordsReadingMissing,
            Self::PositionUnknown { .. } => PolicyCode::GoalRecordsPositionUnknown,
            Self::HoldingUnknown { .. } | Self::HoldingUnread { .. } => {
                PolicyCode::GoalRecordsHoldingUnknown
            }
            Self::ItemUnweighed { .. } => PolicyCode::GoalRecordsItemUnweighed,
            Self::Condition { .. } => PolicyCode::GoalRecordsCondition,
        }
    }

    /// Writes the note into an identity.
    fn write(&self, writer: &mut IdentityWriter) {
        match self {
            Self::NotApplied { record, problem } => {
                writer.text("not_applied");
                writer.record(record.as_ref());
                writer.text(problem.as_str());
            }
            Self::NotHeld { record } => {
                writer.text("not_held");
                writer.record(Some(record));
            }
            Self::ProgressUnknown {
                record,
                column,
                fact_key,
                reason,
            } => {
                writer.text("progress_unknown");
                writer.record(Some(record));
                writer.text(column.as_deref().unwrap_or(""));
                writer.text(fact_key);
                writer.text(unknown_token(reason.reason()));
            }
            Self::RowMissing {
                record,
                column,
                fact_key,
            } => {
                writer.text("row_missing");
                writer.record(Some(record));
                writer.text(column);
                writer.text(fact_key);
            }
            Self::ReadingMissing {
                record,
                column,
                fact_key,
                reading,
            } => {
                writer.text("reading_missing");
                writer.record(Some(record));
                writer.text(column);
                writer.text(fact_key);
                writer.text(reading);
            }
            Self::PositionUnknown { record, column } => {
                writer.text("position_unknown");
                writer.record(Some(record));
                writer.text(column);
            }
            Self::HoldingUnknown {
                item,
                pool_id,
                reason,
            } => {
                writer.text("holding_unknown");
                writer.text(item);
                writer.text(pool_id);
                writer.text(reason.map_or("unresolved", pending_name));
            }
            Self::HoldingUnread { item, pool_id } => {
                writer.text("holding_unknown");
                writer.text(item);
                writer.text(pool_id);
                writer.text("stale");
            }
            Self::ItemUnweighed { item, need } => {
                writer.text("item_unweighed");
                writer.text(item);
                writer.number(*need);
            }
            Self::Condition {
                record,
                column,
                condition,
            } => {
                writer.text("condition");
                writer.record(Some(record));
                writer.text(column);
                writer.text(condition);
            }
        }
    }
}

/// What the host computed for one instance that holds stored records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceRecordNeeds {
    tables_sha256: Option<String>,
    records_observed_at_unix_ms: u64,
    pools: BTreeMap<String, PoolNeed>,
    notes: Vec<RecordNeedsNote>,
    fresh_until_unix_ms: Option<u64>,
    identity: String,
    /// #455 MAKE (register §1.558): for each pool of the kind [`PoolNeedKind::Making`], the pools
    /// of its recipe's `from` items as the root's files write them; not hashed (a function of the
    /// tables, whose sha256 the identity holds).
    making_from: BTreeMap<String, Vec<String>>,
    /// Workflow #522 BOOK-B5-3: the pools ([`Self::booked_pools`]); not hashed: a set that holds the
    /// same numbers is the same set, wherever a holding was read.
    booked_pools: BTreeSet<String>,
}

impl InstanceRecordNeeds {
    /// The set of `pools` (each by the id the root's files write it, with its need) and `notes`,
    /// computed with the tables of the sha256 `tables_sha256` (none: the root holds no accepted
    /// tables file) from the records observed (set) at `records_observed_at_unix_ms`, fresh until
    /// `fresh_until_unix_ms` (the earliest expiry among the lists and holdings it read; none
    /// without one). Its identity hashes every member.
    pub fn new(
        tables_sha256: Option<String>,
        records_observed_at_unix_ms: u64,
        pools: BTreeMap<String, PoolNeed>,
        notes: Vec<RecordNeedsNote>,
        fresh_until_unix_ms: Option<u64>,
    ) -> Self {
        let mut writer = IdentityWriter(Sha256::new());
        writer.text(IDENTITY_VERSION);
        writer.text(tables_sha256.as_deref().unwrap_or(""));
        writer.number(records_observed_at_unix_ms);
        writer.optional(fresh_until_unix_ms);
        writer.number(pools.len() as u64);
        for (pool_id, need) in &pools {
            writer.text(pool_id);
            writer.number(need.need);
            match need.kind {
                PoolNeedKind::Lands => writer.text("lands"),
                PoolNeedKind::Covered => writer.text("covered"),
                PoolNeedKind::Unsplit => writer.text("unsplit"),
                // #455 MAKE (register §1.558): its word and the made part; a set without such a
                // pool hashes as before.
                PoolNeedKind::Making { made } => {
                    writer.text("making");
                    writer.number(made);
                }
            }
        }
        writer.number(notes.len() as u64);
        for note in &notes {
            note.write(&mut writer);
        }
        let identity = format!("{:x}", writer.0.finalize());
        Self {
            tables_sha256,
            records_observed_at_unix_ms,
            pools,
            notes,
            fresh_until_unix_ms,
            identity,
            making_from: BTreeMap::new(),
            booked_pools: BTreeSet::new(),
        }
    }

    /// #455 MAKE (register §1.558): the same set with `making_from`, for each pool of the kind
    /// [`PoolNeedKind::Making`] (by the id the root's files write it), the pools of its recipe's
    /// `from` items as the root's files write them, which say who makes it: a rule that produces
    /// the pool and consumes one of them. Its identity is unchanged: they follow from the tables.
    pub fn with_making_from(mut self, making_from: BTreeMap<String, Vec<String>>) -> Self {
        self.making_from = making_from;
        self
    }

    /// Workflow #522 BOOK-B5-3: the same set with `booked_pools` ([`Self::booked_pools`]). Its
    /// identity is unchanged: it hashes what the needs are, not where a holding was read.
    pub fn with_booked_pools(mut self, booked_pools: BTreeSet<String>) -> Self {
        self.booked_pools = booked_pools;
        self
    }

    /// Each pool's need, by the id the root's files write it.
    pub fn pools(&self) -> &BTreeMap<String, PoolNeed> {
        &self.pools
    }

    /// #455 MAKE (register §1.558): the pools of the recipe's `from` items of the pool `pool_id`
    /// of the kind [`PoolNeedKind::Making`], as the root's files write them; none for any other.
    pub fn making_from(&self, pool_id: &str) -> &[String] {
        self.making_from
            .get(pool_id)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Workflow #522 BOOK-B5-3: the pools whose holding the taking apart of the needs took from the
    /// instance's resource book, by the id the root's files write them: those of the items with a
    /// recipe whose holding covers part of their need, and those of the items a making takes. The
    /// holdings the goals read are said by the goals ([`GoalNeedTaken::held_by_book`]).
    pub fn booked_pools(&self) -> &BTreeSet<String> {
        &self.booked_pools
    }

    /// Every part that adds nothing or names what is not counted, in the order computed.
    pub fn notes(&self) -> &[RecordNeedsNote] {
        &self.notes
    }

    /// The sha256 of the tables file the set was computed with.
    pub fn tables_sha256(&self) -> Option<&str> {
        self.tables_sha256.as_deref()
    }

    /// When the records the set was computed from were set (their record's observation).
    pub fn records_observed_at_unix_ms(&self) -> u64 {
        self.records_observed_at_unix_ms
    }

    /// The earliest expiry among the lists and holdings the set read.
    pub fn fresh_until_unix_ms(&self) -> Option<u64> {
        self.fresh_until_unix_ms
    }

    /// The lowercase hex SHA-256 of the whole set.
    pub fn identity(&self) -> &str {
        &self.identity
    }

    /// The word a stored record without a target of its own shows as its policy's identity in
    /// `resource_weights`: `goal-records:<identity>`.
    pub(crate) fn policy_word(&self) -> String {
        format!("goal-records:{}", self.identity)
    }

    /// The reasons that say the set's notes on every candidate of the instance, at most one for
    /// each code and value: `goal_records_not_applied` (by `goal_problem`), `goal_records_not_held`,
    /// `goal_records_progress_unknown` (by `fact_key` and `unknown_reason`),
    /// `goal_records_row_missing` and `goal_records_reading_missing` (each by `fact_key`),
    /// `goal_records_position_unknown`,
    /// `goal_records_holding_unknown` (one for each pool, `pool_id` and the `unknown_reason` of
    /// its observation; #455 RR3c, `fact_stale` for an unread holding),
    /// `goal_records_item_unweighed` and `goal_records_condition`, in this order;
    /// each lists its records, columns or items in the order computed. #455 RR4b-2 fix round 1
    /// (register §1.562): each reason's code is its notes' ([`RecordNeedsNote::code`]).
    pub(crate) fn note_reasons(&self) -> Vec<DecisionReason> {
        let mut not_applied = BTreeMap::<GoalProblem, Said>::new();
        let mut not_held = None::<Said>;
        let mut progress = BTreeMap::<(&str, &'static str), (UnknownReason, Said)>::new();
        let mut row = BTreeMap::<&str, Said>::new();
        let mut reading = BTreeMap::<&str, Said>::new();
        let mut position = None::<Said>;
        let mut holding = Vec::new();
        let mut unweighed = None::<Said>;
        let mut conditions = None::<Said>;
        for note in &self.notes {
            match note {
                RecordNeedsNote::NotApplied { record, problem } => {
                    not_applied
                        .entry(*problem)
                        .or_insert_with(|| Said::of(note))
                        .items
                        .push(
                            record
                                .as_ref()
                                .map_or_else(|| "record".to_owned(), RecordRef::item),
                        );
                }
                RecordNeedsNote::NotHeld { record } => {
                    Said::onto(&mut not_held, note).push(record.item());
                }
                RecordNeedsNote::ProgressUnknown {
                    record,
                    column,
                    fact_key,
                    reason,
                } => {
                    let unknown = reason.reason();
                    progress
                        .entry((fact_key.as_str(), unknown_token(unknown)))
                        .or_insert_with(|| (unknown, Said::of(note)))
                        .1
                        .items
                        .push(match column {
                            Some(column) => format!("{}/{column}", record.item()),
                            None => record.item(),
                        });
                }
                RecordNeedsNote::RowMissing {
                    record,
                    column,
                    fact_key,
                } => row
                    .entry(fact_key.as_str())
                    .or_insert_with(|| Said::of(note))
                    .items
                    .push(format!("{}/{column}", record.item())),
                RecordNeedsNote::ReadingMissing {
                    record,
                    column,
                    fact_key,
                    reading: missing,
                } => reading
                    .entry(fact_key.as_str())
                    .or_insert_with(|| Said::of(note))
                    .items
                    .push(format!("{}/{column}:{missing}", record.item())),
                RecordNeedsNote::PositionUnknown { record, column } => {
                    Said::onto(&mut position, note).push(format!("{}/{column}", record.item()));
                }
                RecordNeedsNote::HoldingUnknown {
                    item,
                    pool_id,
                    reason,
                } => holding.push((
                    note.code(),
                    item.as_str(),
                    pool_id.as_str(),
                    reason.map(pending_unknown),
                )),
                RecordNeedsNote::HoldingUnread { item, pool_id } => {
                    let stale = Some(UnknownReason::FactStale);
                    holding.push((note.code(), item.as_str(), pool_id.as_str(), stale));
                }
                RecordNeedsNote::ItemUnweighed { item, need } => {
                    Said::onto(&mut unweighed, note).push(format!("{item}:{need}"));
                }
                RecordNeedsNote::Condition {
                    record,
                    column,
                    condition,
                } => Said::onto(&mut conditions, note)
                    .push(format!("{}/{column}:{condition}", record.item())),
            }
        }
        let listed = |said: &Said| bounded_list(String::new(), said.items.as_slice(), ",");
        let mut reasons = Vec::new();
        for (problem, said) in &not_applied {
            reasons.push(DecisionReason {
                outcome: Outcome::new(said.code).goal_problem(*problem),
                detail: listed(said),
            });
        }
        if let Some(said) = &not_held {
            reasons.push(DecisionReason {
                outcome: Outcome::new(said.code),
                detail: listed(said),
            });
        }
        for ((fact_key, _), (unknown, said)) in &progress {
            reasons.push(DecisionReason {
                outcome: Outcome::new(said.code)
                    .fact_key(*fact_key)
                    .unknown_reason(UnknownReasonToken(*unknown)),
                detail: listed(said),
            });
        }
        for (fact_key, said) in &row {
            reasons.push(DecisionReason {
                outcome: Outcome::new(said.code).fact_key(*fact_key),
                detail: listed(said),
            });
        }
        for (fact_key, said) in &reading {
            reasons.push(DecisionReason {
                outcome: Outcome::new(said.code).fact_key(*fact_key),
                detail: listed(said),
            });
        }
        if let Some(said) = &position {
            reasons.push(DecisionReason {
                outcome: Outcome::new(said.code),
                detail: listed(said),
            });
        }
        for (told, item, pool_id, reason) in holding {
            let mut outcome = Outcome::new(told).pool_id(pool_id);
            if let Some(reason) = reason {
                outcome = outcome.unknown_reason(UnknownReasonToken(reason));
            }
            reasons.push(DecisionReason {
                outcome,
                detail: format!("item={item}"),
            });
        }
        for said in [&unweighed, &conditions].into_iter().flatten() {
            reasons.push(DecisionReason {
                outcome: Outcome::new(said.code),
                detail: listed(said),
            });
        }
        reasons
    }
}

/// #455 RR4b-2 fix round 1 (register §1.562): what one reason of
/// [`InstanceRecordNeeds::note_reasons`] gathers of its notes: the code they are said with
/// ([`RecordNeedsNote::code`]) and their records, columns or items, in the order computed.
struct Said {
    code: PolicyCode,
    items: Vec<String>,
}

impl Said {
    /// Nothing gathered yet, under the code of `note`.
    fn of(note: &RecordNeedsNote) -> Self {
        Self {
            code: note.code(),
            items: Vec::new(),
        }
    }

    /// The items `slot` gathers, under the code of its first note, `note` when it is the first.
    fn onto<'a>(slot: &'a mut Option<Self>, note: &RecordNeedsNote) -> &'a mut Vec<String> {
        &mut slot.get_or_insert_with(|| Self::of(note)).items
    }
}

/// The fact reading's reason of a target's pending observation.
const fn pending_unknown(reason: ResourceTargetPendingReason) -> UnknownReason {
    match reason {
        ResourceTargetPendingReason::Missing => UnknownReason::FactMissing,
        ResourceTargetPendingReason::Expired => UnknownReason::FactExpired,
        ResourceTargetPendingReason::LowConfidence => UnknownReason::FactLowConfidence,
        ResourceTargetPendingReason::InvalidValue => UnknownReason::TypeMismatch,
    }
}

/// #455 RR4b-2 (register §1.562): why the evaluation does not know the holding of a goal's pool, so
/// that its `goal_records_need` says `pending`: the pool's observation is pending, with its reason,
/// or the goal's step or importance does not resolve (its `resource_targets` item says which).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeedPending {
    Observation(ResourceTargetPendingReason),
    Unresolved,
}

/// #455 RR4b-2 (register §1.562): the holding of a goal's pool as `goal_records_need` says it: what
/// is held, how much of it goes to the characters (the lesser of the holding and what they need)
/// and the gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NeedHeld {
    pub held: u64,
    pub to_characters: u64,
    pub gap: u64,
}

/// #455 RR4b-2 (register §1.562; `contracts/runtime-interface.md`, "The goal page's needs and
/// lines"): the numbers the `goal_records_need` of one goal says, computed once for the goal by the
/// evaluation and handed out of it as they are: what the characters need of its pool as stacked on
/// the goal (`needed`; #455 MAKE: `made`, the made part, on a goal of a pool of the kind
/// [`PoolNeedKind::Making`]), the stock its stored goal asks (0 without one), and the holding with
/// its parts while the evaluation knows it, else why not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NeedNumbers {
    pub needed: u64,
    pub made: Option<u64>,
    pub stock: u64,
    pub held: Result<NeedHeld, NeedPending>,
}

impl NeedNumbers {
    /// The numbers of the need `need` stacked on a goal whose stored goal asks `stock`, its pool
    /// held as `holding` says (`(held, gap)`) or not known.
    pub(crate) fn new(
        need: PoolNeed,
        stock: u64,
        holding: Result<(u64, u64), NeedPending>,
    ) -> Self {
        Self {
            needed: need.need,
            made: match need.kind {
                PoolNeedKind::Making { made } => Some(made),
                PoolNeedKind::Lands | PoolNeedKind::Covered | PoolNeedKind::Unsplit => None,
            },
            stock,
            held: holding.map(|(held, gap)| NeedHeld {
                held,
                to_characters: held.min(need.need),
                gap,
            }),
        }
    }
}

/// #455 RR4b-2 (register §1.562): one goal's `goal_records_need` as an evaluation gave it: the
/// goal's pool, by the id the root's files write it, the reason's numbers, and the catalogue tasks
/// of the instance whose resource term carried it, in catalogue order (the tasks the goal covers).
/// Workflow #522 BOOK-B5-3: and whether the holding of its numbers, where they have one, came from
/// the instance's resource book (`held_by_book`, the reason's `held_source=book`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalNeedTaken {
    pub pool_id: String,
    pub numbers: NeedNumbers,
    pub held_by_book: bool,
    pub lifted: Vec<String>,
}

/// #455 RR4b-2 (register §1.562): what one evaluation gave of an instance's needs: the set it was
/// given, and the `goal_records_need` of each goal the set was stacked on, in the goals' order, with
/// the tasks it lifted. A v1 or unreadable stored record stacks nothing, so its goals are none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceNeedsTaken {
    pub set: InstanceRecordNeeds,
    pub goals: Vec<GoalNeedTaken>,
}

/// #455 RR4b-2 fix round 1 (register §1.562; `contracts/runtime-interface.md`, "The goal page's
/// needs and lines"): a line in effect on an instance as one evaluation judged it: its amount `L`
/// (the stored target's `at_least`, as the benefit gate read it), and the catalogue tasks whose
/// decision in that evaluation carried `spend_line_pressed` for its pool, in catalogue order (none:
/// nothing was pressed below it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineJudged {
    pub at_least: u64,
    pub pressed: Vec<String>,
}

/// #455 RR4b-2 (register §1.562; `contracts/runtime-interface.md`, "The goal page's needs and
/// lines"): what an evaluation hands out of the needs it was given (`evaluate_with_goal_needs`), by
/// instance alias, for every instance whose set it stacked: nothing of it is computed for the page
/// that the evaluation does not compute for its decisions, nothing of it changes a decision, and
/// nothing of it is stored. Fix round 1: and the lines in effect it judged by, on every instance
/// that has one, by the catalogue pool each is on ([`LineJudged`]), with the tasks it pressed once
/// its decisions stand ([`Self::note_pressed`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EvaluatedNeeds {
    instances: BTreeMap<String, InstanceNeedsTaken>,
    lines: BTreeMap<String, BTreeMap<String, LineJudged>>,
}

impl EvaluatedNeeds {
    /// The instance `instance_id` was given `taken`; a later one replaces it.
    pub(crate) fn give(&mut self, instance_id: &str, taken: InstanceNeedsTaken) {
        self.instances.insert(instance_id.to_owned(), taken);
    }

    /// Fix round 1: the lines in effect the evaluation's benefit gate judges by (`lines`, the
    /// other half of the walk that leaves lines out of what is weighed), each with nothing pressed
    /// yet.
    pub(crate) fn give_lines(&mut self, lines: &crate::resource_targets::StoredSpendLines) {
        self.lines = lines
            .in_effect()
            .iter()
            .map(|(instance_id, pools)| {
                let judged = pools
                    .iter()
                    .map(|(pool_id, at_least)| {
                        let line = LineJudged {
                            at_least: *at_least,
                            pressed: Vec::new(),
                        };
                        (pool_id.clone(), line)
                    })
                    .collect::<BTreeMap<_, _>>();
                (instance_id.clone(), judged)
            })
            .collect();
    }

    /// Fix round 1 (register §1.562): notes on each line the tasks of `catalog` whose decision of
    /// `decisions` (the evaluation's that handed this out, as they stand) carries
    /// `spend_line_pressed` for its pool on its instance, in catalogue order. The gate presses only
    /// below a line in effect, so every such reason is on one of them. It reads the decisions and
    /// changes none.
    pub fn note_pressed(&mut self, catalog: &CompiledCatalog, decisions: &[TaskDecision]) {
        for decision in decisions {
            let Some(instance_id) = decision.instance_id.as_deref() else {
                continue;
            };
            let Some(lines) = self.lines.get_mut(instance_id) else {
                continue;
            };
            for given in &decision.reasons {
                if !given.outcome.is(PolicyCode::SpendLinePressed) {
                    continue;
                }
                let Some(pool_id) = given
                    .outcome
                    .value("pool_id")
                    .and_then(|value| value.as_str())
                else {
                    continue;
                };
                if let Some(line) = lines.get_mut(pool_id) {
                    line.pressed.push(decision.task_id.clone());
                }
            }
        }
        let order = catalog
            .catalog()
            .tasks
            .tasks
            .iter()
            .enumerate()
            .map(|(index, task)| (task.id.as_str(), index))
            .collect::<BTreeMap<_, _>>();
        for line in self.lines.values_mut().flat_map(BTreeMap::values_mut) {
            line.pressed
                .sort_by_key(|task_id| order.get(task_id.as_str()).copied());
        }
    }

    /// What the evaluation gave of the instance `instance_id`'s needs.
    pub fn get(&self, instance_id: &str) -> Option<&InstanceNeedsTaken> {
        self.instances.get(instance_id)
    }

    /// Fix round 1: the lines in effect on the instance `instance_id` the evaluation judged, by
    /// catalogue pool id; none when no line was in effect there.
    pub fn lines(&self, instance_id: &str) -> Option<&BTreeMap<String, LineJudged>> {
        self.lines.get(instance_id)
    }
}

/// Workflow #522 BOOK-B4a-2: how the text of a reason ends whose holding is the booked value of the
/// instance's resource book. BOOK-B5-2: a target's own text ends so too.
pub(crate) const HELD_BY_BOOK: &str = " held_source=book";

/// `goal_records_need` (info) of the pool `pool_id` on a candidate its stacked goal covers: what
/// the characters need of it (`needed`), the stock its stored goal asks (`stock`, 0 without one),
/// its holding (`held`), how much of the holding goes to the characters (`to_characters`, the
/// lesser of the two), the gap (`max(0, needed + stock - held)`) and the tables' sha256; the holding
/// and what follows from it `pending` while the evaluation does not know it. #455 MAKE (register
/// §1.558): on a pool of the kind [`PoolNeedKind::Making`], then `made`, the made part, there only.
/// #455 RR4b-2 (register §1.562): the numbers are the goal's [`NeedNumbers`], the ones the
/// evaluation hands out; the text is as before. Workflow #522 BOOK-B4a-2: last `held_source=book`
/// when the holding comes from the instance's resource book (`held_by_book`), there only.
pub(crate) fn need_reason(
    pool_id: &str,
    numbers: &NeedNumbers,
    tables_sha256: Option<&str>,
    held_by_book: bool,
) -> DecisionReason {
    let (held, to_characters, gap) = match numbers.held {
        Ok(known) => (
            known.held.to_string(),
            known.to_characters.to_string(),
            known.gap.to_string(),
        ),
        Err(_) => (
            "pending".to_owned(),
            "pending".to_owned(),
            "pending".to_owned(),
        ),
    };
    let mut detail = format!(
        "needed={} stock={} held={held} to_characters={to_characters} gap={gap} tables={}",
        numbers.needed,
        numbers.stock,
        tables_sha256.unwrap_or("none")
    );
    if let Some(made) = numbers.made {
        detail.push_str(&format!(" made={made}"));
    }
    if held_by_book && numbers.held.is_ok() {
        detail.push_str(HELD_BY_BOOK);
    }
    DecisionReason {
        outcome: Outcome::new(PolicyCode::GoalRecordsNeed).pool_id(pool_id),
        detail,
    }
}

/// `goal_records_not_stacked` (warning): the instance's stored target record is a v1 policy, on
/// which no computed need is stacked.
pub(crate) fn not_stacked_reason() -> DecisionReason {
    DecisionReason {
        outcome: Outcome::new(PolicyCode::GoalRecordsNotStacked),
        detail: "the instance's stored target record is a v1 policy, which weighs its named tasks \
                 alone; the needs its records compute are not stacked on it"
            .to_owned(),
    }
}

/// What the host reads of one evaluation's inputs to compute the needs (module doc): the facts and
/// the readings given to the pools read from rows of a list as the evaluator projects them at the
/// evaluation's time, and the timeline's resets at that time. #455 RR3c (register §1.543): and the
/// pools the production told under a goal's gap since their reading left unread, judged from the
/// evaluation's handed runs as the evaluator judges them ([`produced_unread`]).
pub struct NeedsProjection<'a> {
    catalog: &'a CompiledCatalog,
    projected: EvaluationFacts,
    given: GivenPoolReadings,
    resets: TimelineResets<'a>,
    time: EvaluationTime,
    unread: BTreeSet<String>,
}

/// The holding of a pool as the evaluator reads a target's inventory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NeedHolding {
    /// Known: the amount held, fresh until the observation's end. Workflow #522 BOOK-B5-3: `booked`
    /// whether the amount is the booked value of the pool's key in the instance's resource book.
    Known {
        held: u64,
        fresh_until_unix_ms: Option<u64>,
        booked: bool,
    },
    /// Not known: the observation's reason, none when the id names no pool of the instance (or
    /// one that is not observable or out of its scope).
    Unknown(Option<ResourceTargetPendingReason>),
    /// #455 RR3c (register §1.543): not known because the runs told under a goal's gap on the pool
    /// since its reading were told enough to close it (#455 RR3d, register §1.548: together),
    /// which would be known otherwise: the evaluation reads the pool as unknown, `fact_stale`,
    /// until it is read after their end. Workflow #522 BOOK-B4a-2: or because its key's resource
    /// book row stopped, until it is read again.
    Unread,
}

impl<'a> NeedsProjection<'a> {
    /// The projection of `facts` and `readings` an evaluation of `catalog` at `time` reads; #455
    /// RR3c: with the handed runs `handed` that evaluation is given.
    pub fn new(
        catalog: &'a CompiledCatalog,
        facts: &EvaluationFacts,
        readings: &GivenPoolReadings,
        time: EvaluationTime,
        handed: &HandedRuns,
    ) -> PolicyEvaluationResult<Self> {
        let projected = project_time_validity(catalog, facts, time)?;
        let given = project_given_validity(catalog, readings, &facts.instances, time)?;
        let bundle = catalog.catalog();
        let unread = produced_unread(
            &bundle.pools.pools,
            &projected,
            &given,
            (&bundle.tasks.tasks, &facts.tasks),
            handed,
            time,
        );
        Ok(Self {
            catalog,
            projected,
            given,
            resets: timeline_resets(catalog, time)?,
            time,
            unread,
        })
    }

    /// The holding on the instance `instance_id` of the pool the root's files write `resource`:
    /// the pool a target of that id names on the instance, observed as a target's inventory is
    /// (`observe_target`), the one reading the evaluator reads; #455 RR3c: unread while a run told
    /// enough turns to close a goal's gap on it left it so (the evaluator's target reads it
    /// pending then).
    pub fn holding(&self, instance_id: &str, resource: &str) -> NeedHolding {
        let Some(instance) = self
            .projected
            .instances
            .iter()
            .find(|instance| instance.instance_id == instance_id)
        else {
            return NeedHolding::Unknown(None);
        };
        let Ok((pool, fact_key)) = resolve_target_pool(self.catalog, resource, instance) else {
            return NeedHolding::Unknown(None);
        };
        match observe_target(
            &self.projected,
            &self.given,
            instance,
            pool,
            &fact_key,
            self.time,
        ) {
            TargetObservation::Known { .. } if self.unread.contains(&pool.id) => {
                NeedHolding::Unread
            }
            TargetObservation::Known {
                current,
                fresh_until_unix_ms,
                booked,
                ..
            } => NeedHolding::Known {
                held: current.unsigned_abs(),
                fresh_until_unix_ms,
                booked,
            },
            TargetObservation::Pending { reason } => NeedHolding::Unknown(Some(reason)),
        }
    }

    /// #455 MAKE fix round 1 (register §1.558): whether the instance `instance_id` has a maker of
    /// the pool the root's files write `resource`, the pool of an item whose recipe's `from` items
    /// are held in the pools `from` (as the root's files write them): the pool a target of that id
    /// names on the instance ([`target_pool`]) and the one function that says who makes it
    /// ([`pool_makers`]), which the evaluation asks too, on the same catalog and the same projected
    /// instance. `false` for an instance or a pool the projection does not hold: without a maker
    /// the host computes no made part.
    pub fn has_maker(&self, instance_id: &str, resource: &str, from: &[String]) -> bool {
        let Some(instance) = self
            .projected
            .instances
            .iter()
            .find(|instance| instance.instance_id == instance_id)
        else {
            return false;
        };
        target_pool(self.catalog, resource, instance)
            .is_some_and(|pool| !pool_makers(self.catalog, instance, pool, from).is_empty())
    }

    /// Whether the instance `instance_id`'s list `fact_key`, observed at `observed_at_unix_ms`
    /// with the expiry `expires_at_unix_ms`, is fresh at the evaluation's time, by the rules a list
    /// a pool is read from obeys: a timeline reset that invalidates it at or after its observation
    /// leaves it missing (`fact_missing`), one still to come bounds its expiry, and past its
    /// expiry it is `fact_expired`. Fresh, its expiry.
    pub fn list_freshness(
        &self,
        instance_id: &str,
        fact_key: &str,
        observed_at_unix_ms: u64,
        expires_at_unix_ms: Option<u64>,
    ) -> Result<Option<u64>, ProgressListUnknown> {
        let mut expiry = expires_at_unix_ms;
        let scope = ScopeSelector::Instance {
            instance_id: instance_id.to_owned(),
        };
        if !survives_resets(
            &self.resets,
            &self.projected.instances,
            &scope,
            fact_key,
            observed_at_unix_ms,
            &mut expiry,
        ) {
            return Err(ProgressListUnknown::FactMissing);
        }
        if expiry.is_some_and(|expires| self.time.unix_ms > expires) {
            return Err(ProgressListUnknown::FactExpired);
        }
        Ok(expiry)
    }
}
