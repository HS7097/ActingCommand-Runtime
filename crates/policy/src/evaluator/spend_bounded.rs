// SPDX-License-Identifier: AGPL-3.0-only

//! #506 S3 (register §1.565; `contracts/remedies.md` section 4, "Schedule values" and "Spend
//! values"): whether anything of the evaluation bounds what one dispatch of a task may spend. One
//! answer ([`spend_bounds`]) for two readers: SS-6's spend values are computed only where it says
//! the dispatch carries them, and a dispatch of a task that opts in to `dispatch_parameters` is
//! told `spend_bounded`, true where any bound of the list below holds and false only where none
//! does. A wrong true makes a run buy once; a wrong false would let it spend without a bound, so
//! a doubt counts as a bound.
//!
//! The list (register §1.565 tables every mechanism of the evaluation that caps the turns a task
//! is told or what it may take of a pool):
//! - **SS-6's own condition**, under which the spend values are computed: a pool the task consumes
//!   that it reserves (the reserve gate, `spend_allowance`, `run_cap`'s spend term); a pool it
//!   consumes whose lines take part (a judged candidate, a valued pool whose lines in effect are
//!   written: the lines' gate, the capped order's head, `spend_allowance`, `run_cap`); a pool it
//!   produces whose goal's gap is known (`gap_remaining`, `run_cap`'s goal term).
//! - **#455 SL3's line**: a pool it consumes on net that writes `spend_line` and has a line in
//!   effect on the instance (the pressing, and the line's turns among other terms), judged or not.
//! - **In doubt**: a reserve on a pool it does not consume (the reserve gate holds the candidate by
//!   what a run leaves there); a pool it consumes that declares a valuation, whose lines do not take
//!   part (the defaults, the capped order at the cap, a candidate the lines do not constrain: the
//!   evaluation prices each unit and judged one run); a goal that covers a pool it produces whose
//!   gap is not known; the instance's goal record when it cannot be read
//!   ([`InstanceTargets::goal_may_bound`]).
//!
//! Nothing else of the evaluation bounds what one run spends: run counts, windows, cooldowns,
//! budgets and the no-progress guard bound how often a run starts, and a pool none of the above
//! names costs the evaluation nothing.

use super::benefit::{self, LineRead};
use super::{EvaluationFacts, PlacementContext};
use crate::TaskSpec;
use crate::resource_targets::{InstanceTargets, LineView, ReserveView};

/// What bounds the spending of one candidate's dispatch, as the evaluation sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SpendBounds {
    /// SS-6's condition: the dispatch carries spend values, each when it is known.
    spend_values: bool,
    /// Another bound of the list: a line in effect, or a doubt.
    otherwise: bool,
}

impl SpendBounds {
    /// Whether SS-6's spend values are computed for the dispatch (register §1.218): a pool it
    /// consumes that it reserves or whose lines take part, or a pool it produces whose goal's gap is
    /// known. Without one of them every spend value is absent, so nothing is computed.
    pub(super) fn carries_spend_values(self) -> bool {
        self.spend_values
    }

    /// `spend_bounded`: any bound of the list.
    pub(super) fn bounded(self) -> bool {
        self.spend_values || self.otherwise
    }
}

/// The [`SpendBounds`] of a dispatch of `task` on `instance_id`, read from what the spend values
/// read: `views`, the reserve views the reserve gate judged the candidate by; `lines`, the
/// [`LineView`] of each consumed pool whose lines take part; `targets`, the candidate's resolved
/// goals (a left-out candidate's are those of an instance without a record, as its gaps are). The
/// lines in effect and the pools' declarations come from `context`. Nothing fails here: a reading
/// that cannot be made counts as a bound.
pub(super) fn spend_bounds(
    task: &TaskSpec,
    instance_id: &str,
    facts: &EvaluationFacts,
    context: &PlacementContext<'_>,
    views: Option<&[ReserveView]>,
    lines: impl Fn(&str) -> Option<LineView>,
    targets: Option<&InstanceTargets>,
) -> SpendBounds {
    let reserved = |pool_id: &str| {
        views
            .into_iter()
            .flatten()
            .any(|view| view.pool_id == pool_id)
    };
    let spend_values = task.consumes.iter().any(|effect| {
        reserved(effect.pool_id.as_str()) || lines(effect.pool_id.as_str()).is_some()
    }) || task.produces.iter().any(|effect| {
        targets.is_some_and(|targets| targets.goal_gap(task, &effect.pool_id).is_some())
    });
    let otherwise = task
        .reserves
        .as_ref()
        .is_some_and(|reserves| !reserves.is_empty())
        || task.consumes.iter().any(|effect| {
            priced(context, &effect.pool_id)
                || under_line(task, instance_id, facts, context, &effect.pool_id)
        })
        || targets.is_some_and(|targets| targets.goal_may_bound(task));
    SpendBounds {
        spend_values,
        otherwise,
    }
}

/// Whether `pool_id` declares a valuation (or its pending marker): the evaluation prices what a run
/// takes of it.
fn priced(context: &PlacementContext<'_>, pool_id: &str) -> bool {
    context
        .pool_specs
        .get(pool_id)
        .is_some_and(|pool| pool.valuation.is_some())
}

/// #455 SL3 (register §1.559): whether `pool_id` is a pool of the instance that writes
/// `spend_line`, has a line in effect there, and is consumed by `task` on net, read by the one
/// reading the pressing and the line's turns take ([`benefit::line_read`]); a reading that fails,
/// and an instance the snapshot does not hold, count as such a line.
fn under_line(
    task: &TaskSpec,
    instance_id: &str,
    facts: &EvaluationFacts,
    context: &PlacementContext<'_>,
    pool_id: &str,
) -> bool {
    let Some(instance) = facts
        .instances
        .iter()
        .find(|instance| instance.instance_id == instance_id)
    else {
        return true;
    };
    let Some(pool) = benefit::spend_line_pool(pool_id, instance, context) else {
        return false;
    };
    !matches!(
        benefit::line_read(task, instance, context, facts, pool),
        Ok(LineRead::Free)
    )
}
