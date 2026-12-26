// SPDX-License-Identifier: AGPL-3.0-only

//! POOL-VIEW (`runtime-client` 23; `contracts/runtime-interface.md`, "The pools of an
//! application"): `PoolView`, one application's pools as the Runtime reads them at the request. The
//! read takes:
//!
//! - from memory, before the gates, as the goal page does: the instance's game from the policy
//!   inputs (an alias they do not configure is `resource_target_view_instance_unconfigured`) and,
//!   of that game's root alone, the accepted `goal-tables.json` the scheduler workbench keeps (one
//!   shared copy), whose item names are the pools' names in every language the file writes;
//! - under the policy outcome gate, the policy and the fact write gate, in that order, the locks
//!   `ResourceTargetView` reads under: the authoritative projection with the readings of the pools
//!   read from rows of a list, and the active catalog, whose pools the policy crate's
//!   `pool_view_rows` reads at the Runtime's clock;
//!
//! then copies each pool's names, cuts the rows at `MAX_POOL_VIEW_POOLS_BYTES` and answers. Nothing
//! is appended here, and nothing is published, stored or written for the request; the
//! projection's own fact-store synchronization is that of every policy read (it may append a
//! pending `fact.invalidated` and wake the scheduler). The numbers are in the answer alone, and a
//! refusal names its code and place, never a reading.

use super::planning::planning_request_failure;
use super::request_timing::lock_for_read;
use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::{
    GoalPageText, MAX_POOL_VIEW_POOLS_BYTES, PoolView, PoolViewRow, StandardPackGoalTables,
    cut_pool_view_rows,
};
use actingcommand_policy::{PolicyEvaluationError, pool_view_rows};

const OPERATION: HostLocation = HostLocation::PoolView;

impl HostShared {
    /// `PoolView` (POOL-VIEW): see the module's description. An alias no instance has is Denied
    /// `instance_unknown`; every refusal is Denied and records nothing.
    pub(super) fn pool_view(
        &self,
        instance_alias: &str,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.resolve_instance(instance_alias)?;
        self.pool_view_read(instance_alias)
            .map(|view| OperationSuccess {
                state: RuntimeReceiptState::Completed,
                terminal: None,
                result: RuntimeResult::PoolViewed {
                    view: Box::new(view),
                },
                failure_outcome: None,
            })
            .map_err(planning_request_failure)
    }

    /// The view of `instance_alias`. The clock is sampled before any lock; the tables of the
    /// instance's game root alone are read from memory before the policy (the workbench's check
    /// holds its state while it locks the policy), its state released before the policy is
    /// locked; then the gates of `ResourceTargetView`, released before the names are copied and
    /// the rows cut.
    fn pool_view_read(&self, instance_alias: &str) -> RuntimeHostResult<PoolView> {
        let sample = self.runtime_clock_sample()?;
        let time = EvaluationTime {
            unix_ms: sample.unix_ms,
            monotonic_ms: sample.monotonic_ms,
        };
        let game_id = self.page_game(instance_alias, OPERATION)?;
        let tables = self.standard_pack_goal_tables(&game_id)?;
        let (as_of_ledger_position, catalog_hash, rows) = {
            let _outcome_gate = lock_for_read(&self.policy_outcome_gate, OPERATION)?;
            let mut policy = lock_for_read(self.policy()?, OPERATION)?;
            let outcome_keys = policy.outcome_key_snapshot()?;
            let _fact_gate = lock_for_read(&self.fact_write_gate, OPERATION)?;
            let (facts, _, readings) = self.project_authoritative_policy_inputs_under_gate(
                &mut policy,
                OPERATION,
                &outcome_keys,
                None,
            )?;
            let instance = facts
                .instances
                .iter()
                .find(|instance| instance.instance_id == instance_alias)
                .ok_or_else(|| {
                    RuntimeHostError::request(
                        HostCode::ResourceTargetViewInstanceUnconfigured,
                        OPERATION,
                        RuntimeErrorCode::InstanceUnknown,
                    )
                })?;
            let catalog = policy.active_loaded();
            let (catalog_hash, rows) = match catalog.as_ref() {
                Some(catalog) => {
                    let compiled = catalog.compiled();
                    let rows = pool_view_rows(compiled, &facts, &readings, instance, time)
                        .map_err(|error| pool_view_refused(&error))?;
                    (Some(compiled.catalog_hash().to_owned()), rows)
                }
                None => (None, Vec::new()),
            };
            (facts.ledger_position, catalog_hash, rows)
        };
        let rows = with_goal_table_names(rows, tables.as_deref());
        let (pools, pools_total) = cut_pool_view_rows(rows, MAX_POOL_VIEW_POOLS_BYTES);
        Ok(PoolView {
            instance_alias: instance_alias.to_owned(),
            read_at_unix_ms: time.unix_ms,
            as_of_ledger_position,
            catalog_hash,
            pools,
            pools_total,
        })
    }
}

/// A read the policy crate refused (the catalog's timeline cannot be projected at the read):
/// `policy_evaluation_rejected`, caused by the policy's own code. No text of the error rides on
/// it, so that nothing the read saw reaches an outcome.
fn pool_view_refused(error: &PolicyEvaluationError) -> RuntimeHostError {
    let cause = error.code();
    RuntimeHostError::request(
        HostCode::PolicyEvaluationRejected,
        OPERATION,
        RuntimeErrorCode::InvalidRequest,
    )
    .with_outcome_values(move |outcome| {
        outcome.caused_by(actingcommand_contract::outcome::Outcome::new(cause))
    })
}

/// POOL-VIEW (ruling P3): the names the game root's accepted `goal-tables.json` (`tables`) gives
/// the pool `pool`: those the file's `names.items` gives the item that names the pool, in every
/// language the file writes them in, as written. An accepted file names a pool by one item at most
/// (its reader refuses a second, `table_pool_duplicate`). `None` when no item names the pool or
/// that item has no names. The Runtime makes no name and translates none.
pub(crate) fn goal_table_names(
    tables: &StandardPackGoalTables,
    pool: &str,
) -> Option<GoalPageText> {
    tables
        .items
        .iter()
        .find(|item| item.pool.as_deref() == Some(pool))
        .and_then(|item| tables.names.item(&item.name))
        .map(|text| GoalPageText(text.clone()))
}

/// POOL-VIEW: `rows`, each with the names `tables` gives its pool ([`goal_table_names`]); as they
/// are without tables (a configured catalog, a game root without an accepted `goal-tables.json`).
pub(crate) fn with_goal_table_names(
    mut rows: Vec<PoolViewRow>,
    tables: Option<&StandardPackGoalTables>,
) -> Vec<PoolViewRow> {
    if let Some(tables) = tables {
        for row in &mut rows {
            row.names = goal_table_names(tables, &row.pool);
        }
    }
    rows
}
