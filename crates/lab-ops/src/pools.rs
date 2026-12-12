// SPDX-License-Identifier: AGPL-3.0-only

//! POOL-VIEW (`runtime-client` 23; `contracts/lab-operations.json`, the row `pools`): one
//! application's pools as the Runtime reads them now (`PoolView`), the Lab's answer the view
//! itself. Within a caller's budget (MCP's) the answer is cut, its last pools first, and marked
//! `pools_truncated: true`, `pools_total` still counting every pool. It is never written to a file,
//! as the reads that export write theirs (`budget::exported`): the answer holds an account's
//! numbers, which go nowhere but into the answer (the coordinator's ruling P7).

use crate::budget::Budget;
use actingcommand_contract::PoolView;
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError};
use serde_json::{Value, json};

/// The member that marks an answer cut to the caller's budget.
pub const TRUNCATED: &str = "pools_truncated";
/// The member that holds the pools.
const POOLS: &str = "pools";

/// `pools`: the view of the instance `alias`.
pub fn view(client: &RuntimeClient, alias: &str) -> Result<PoolView, RuntimeClientError> {
    client.pool_view(alias)
}

/// The answer of `pools`: the view as JSON, whole without a budget; with one, cut to it
/// ([`cut_to_fit`]). Nothing is written anywhere; a view that does not encode is the encoder's
/// error.
pub fn within_budget(
    view: &PoolView,
    budget: Option<&Budget<'_>>,
) -> Result<Value, serde_json::Error> {
    let mut answer = serde_json::to_value(view)?;
    if let Some(budget) = budget {
        cut_to_fit(&mut answer, budget.fits);
    }
    Ok(answer)
}

/// Cuts the fewest pools, from the last backwards, after which `fits` takes `answer`, and marks a
/// cut answer `pools_truncated: true`; `pools_total` is left as the Runtime answered it. Nothing
/// else is cut: when `fits` takes no answer, every pool is cut and the answer left so, for the
/// caller to refuse. Cutting a pool more never makes the answer larger (a pool is larger than the
/// mark), so the search halves the range.
pub fn cut_to_fit(answer: &mut Value, fits: impl Fn(&Value) -> bool) {
    if fits(answer) {
        return;
    }
    let rows = answer
        .get(POOLS)
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if rows == 0 {
        return;
    }
    let all_cut = cut(answer, rows);
    if !fits(&all_cut) {
        *answer = all_cut;
        return;
    }
    // Cutting `low - 1` pools does not fit, cutting `high` does.
    let (mut low, mut high) = (1, rows);
    while low < high {
        let middle = usize::midpoint(low, high);
        if fits(&cut(answer, middle)) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    *answer = cut(answer, high);
}

/// `answer` without its last `rows` pools, marked `pools_truncated: true`.
fn cut(answer: &Value, rows: usize) -> Value {
    let mut shortened = answer.clone();
    if let Some(pools) = shortened.get_mut(POOLS).and_then(Value::as_array_mut) {
        let kept = pools.len().saturating_sub(rows);
        pools.truncate(kept);
    }
    if let Some(members) = shortened.as_object_mut() {
        members.insert(TRUNCATED.to_owned(), json!(true));
    }
    shortened
}
