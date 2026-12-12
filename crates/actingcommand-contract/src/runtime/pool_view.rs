// SPDX-License-Identifier: AGPL-3.0-only

//! POOL-VIEW (`runtime-client` revision 23; `contracts/runtime-interface.md`, "The pools of an
//! application"): what `PoolView` answers, one row for each pool of the active catalog an
//! application uses, read when the request is answered from the catalog in force, the fact store
//! and the readings the Runtime computes of the pools read from rows of a list. The request itself
//! stores, records and publishes nothing; the projection it reads synchronizes the fact store as
//! every policy read does. A row names the pool as the game root's files write it (a
//! composed copy without `@<alias>`), says where its reading comes from (`source`, `fact_key`), the
//! reading itself as it stands at the read (a `ledger_fact` pool's projected by its regeneration
//! rule, any other as observed) with when it was observed and until when it is fresh, or why there
//! is none (`pending`); the capacity, written as a number or read from a fact (`capacity`); the
//! regeneration rule of a pool that regenerates; and the names the game root's files give the pool,
//! copied as written: the valuation's `name` and `unit`, and a `goal-tables.json` item's names.
//! No line of the pool is in the answer. The answer is bounded: rows past
//! [`MAX_POOL_VIEW_POOLS_BYTES`] are cut ([`cut_pool_view_rows`]) and `pools_total` counts every
//! row. The answer holds an account's numbers: only the answer carries them, never an outcome.

use crate::{GoalPageText, ResourceTargetPendingReason};
use serde::{Deserialize, Serialize};

/// The most bytes the rows of one answer take as JSON, each with one separator: past them the
/// rows are cut, in the catalog's order, and `pools_total` still counts every row. A catalog holds
/// at most 1024 pools; the bound keeps an answer well within one frame.
pub const MAX_POOL_VIEW_POOLS_BYTES: usize = 256 * 1024;

/// Where a pool's reading comes from: one fact (`fact`), rows of a list reading (`list_rows`), or
/// a task's outcome (`outcome`), which is no reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolReadingSource {
    Fact,
    ListRows,
    Outcome,
}

/// Why a pool has no reading, or a capacity read from a fact has no number: the four words of a
/// resource target's pending observation, and `not_observable` for a pool observed through a
/// task's outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolReadingPending {
    Missing,
    Expired,
    LowConfidence,
    InvalidValue,
    NotObservable,
}

impl From<ResourceTargetPendingReason> for PoolReadingPending {
    fn from(reason: ResourceTargetPendingReason) -> Self {
        match reason {
            ResourceTargetPendingReason::Missing => Self::Missing,
            ResourceTargetPendingReason::Expired => Self::Expired,
            ResourceTargetPendingReason::LowConfidence => Self::LowConfidence,
            ResourceTargetPendingReason::InvalidValue => Self::InvalidValue,
        }
    }
}

/// Where a pool's capacity comes from: a number the catalog writes (`constant`), or the fact a
/// capacity reference reads, plus its offset (`fact`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolCapacitySource {
    Constant,
    Fact,
}

/// A pool's capacity: where it comes from (`source`), the fact a capacity read from a fact reads
/// (`fact_key`, only then), and the number (`value`), or, for a capacity read from a fact that
/// gives none, why (`pending`: `missing`, `expired`, `low_confidence` or `invalid_value`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolViewCapacity {
    pub source: PoolCapacitySource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<PoolReadingPending>,
}

impl PoolViewCapacity {
    /// Whether the capacity holds together: a constant is a number alone; one read from a fact
    /// names its fact and holds exactly one of a number and a reason, never `not_observable`.
    pub fn is_well_formed(&self) -> bool {
        match self.source {
            PoolCapacitySource::Constant => {
                self.fact_key.is_none() && self.value.is_some() && self.pending.is_none()
            }
            PoolCapacitySource::Fact => {
                self.fact_key.as_deref().is_some_and(|key| !key.is_empty())
                    && self.value.is_some() != self.pending.is_some()
                    && self.pending != Some(PoolReadingPending::NotObservable)
            }
        }
    }
}

/// A pool's regeneration rule: `amount` for each complete period of `per_ms` milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolViewRegeneration {
    pub amount: u64,
    pub per_ms: u64,
}

/// One pool of the application, as the Runtime reads it at the request.
///
/// - `pool`: the pool's id as the game root's files write it (a composed copy's without
///   `@<alias>`).
/// - `source` and `fact_key`: where the reading comes from; `fact_key` the fact, or the list
///   reading's key, absent for a pool observed through an outcome.
/// - `current`, `observed_at_unix_ms`, `fresh_until_unix_ms`: the reading at the read (a
///   `ledger_fact` pool's projected by its regeneration rule up to its capacity, a reading above
///   its capacity as read and projected no further, any other as observed), when it was observed
///   and the earliest end of the freshness of what it was read from (the record's or the list's,
///   and a capacity fact's), when one ends; or `pending`, why there is none. A pool that does not
///   regenerate whose capacity fact gives no capacity still has its reading, fresh as its record
///   or list alone. A `ledger_fact` pool that regenerates cannot be projected without its
///   capacity: its `pending` is then the capacity fact's word, the same as its
///   `capacity.pending`, which tells it from a reading of its own that is missing, expired or
///   below its confidence.
/// - `capacity`: [`PoolViewCapacity`].
/// - `regenerating`: the regeneration rule, only for a pool that regenerates.
/// - `valuation_name`, `valuation_unit`: the pool valuation's `name` and `unit`, copied as
///   written; `names`: the names a `goal-tables.json` item that names the pool has, in every
///   language the file writes them in. Without either, the pool is shown by its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolViewRow {
    pub pool: String,
    pub source: PoolReadingSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fact_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_at_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fresh_until_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<PoolReadingPending>,
    pub capacity: PoolViewCapacity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regenerating: Option<PoolViewRegeneration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valuation_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valuation_unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<GoalPageText>,
}

impl PoolViewRow {
    /// Whether the row holds together: a pool id without `@`; a fact key exactly when the reading
    /// comes from a fact or a list; a reading with its observation time and no reason, or a reason
    /// with neither (`not_observable` exactly for a pool observed through an outcome); a capacity
    /// that holds together.
    pub fn is_well_formed(&self) -> bool {
        let observed_through_outcome = self.source == PoolReadingSource::Outcome;
        let reading = match (self.current, self.pending) {
            (Some(_), None) => !observed_through_outcome && self.observed_at_unix_ms.is_some(),
            (None, Some(pending)) => {
                self.observed_at_unix_ms.is_none()
                    && self.fresh_until_unix_ms.is_none()
                    && (pending == PoolReadingPending::NotObservable) == observed_through_outcome
            }
            _ => false,
        };
        !self.pool.is_empty()
            && !self.pool.contains('@')
            && self.fact_key.is_some() != observed_through_outcome
            && reading
            && self.capacity.is_well_formed()
    }
}

/// `PoolView`'s answer (`RuntimeResult::PoolViewed`): the instance, the Runtime's clock at the read
/// (`read_at_unix_ms`), the ledger position of the projection the rows were read from
/// (`as_of_ledger_position`), the active catalog's hash (absent, with no row, when none is
/// active), the rows in the catalog's order, cut at [`MAX_POOL_VIEW_POOLS_BYTES`], and how many
/// rows there are in all (`pools_total`; more than the rows given exactly when they were cut).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolView {
    pub instance_alias: String,
    pub read_at_unix_ms: u64,
    pub as_of_ledger_position: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_hash: Option<String>,
    pub pools: Vec<PoolViewRow>,
    pub pools_total: u32,
}

impl PoolView {
    /// Whether the answer holds together: a valid alias, a read time, no row and no total without
    /// a catalog, no more rows than the total, each row well formed and each pool once.
    pub fn is_well_formed(&self) -> bool {
        let mut seen = std::collections::BTreeSet::new();
        crate::validate_instance_alias(&self.instance_alias).is_ok()
            && self.read_at_unix_ms > 0
            && (self.catalog_hash.is_some() || (self.pools.is_empty() && self.pools_total == 0))
            && u32::try_from(self.pools.len()).is_ok_and(|given| given <= self.pools_total)
            && self
                .pools
                .iter()
                .all(|row| row.is_well_formed() && seen.insert(row.pool.as_str()))
    }
}

/// The first rows of `rows`, in their order, whose JSON with one separator each takes at most
/// `max_bytes` (the answer stops at the first row that does not fit, never skips one), and how
/// many rows `rows` holds. Nothing is dropped unsaid: the count is every row.
pub fn cut_pool_view_rows(rows: Vec<PoolViewRow>, max_bytes: usize) -> (Vec<PoolViewRow>, u32) {
    let total = u32::try_from(rows.len()).unwrap_or(u32::MAX);
    let mut taken = 0_usize;
    let mut kept = Vec::new();
    for row in rows {
        let bytes = serde_json::to_vec(&row)
            .map_or(usize::MAX, |encoded| encoded.len())
            .saturating_add(1);
        if taken.saturating_add(bytes) > max_bytes {
            break;
        }
        taken = taken.saturating_add(bytes);
        kept.push(row);
    }
    (kept, total)
}
