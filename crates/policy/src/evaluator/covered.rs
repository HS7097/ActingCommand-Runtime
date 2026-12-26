// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B4b-3 (the coordinator's rulings of 12-26 on B4b;
//! `contracts/scheduling/README.md`, "Pool lines", *A run its row covers*): the runs told their turns
//! that the resource book row of a pool's key already holds, so neither of the two rules that leave a
//! pool unread after such a run ([`super::HandedRuns::consumed_unshown`],
//! [`super::HandedRuns::produced_unshown`]) counts them.
//!
//! What that keeps, in two parts:
//!
//! - **No run was told its turns since the reading.** Nothing here is read: every spending gate still
//!   takes the lower of the record's reading and the row's spendable value, so it passes nothing the
//!   reading alone would hold.
//! - **One was, and its row covers it.** Without the row the pool would be unknown until it is read.
//!   With it a spending gate passes only what it would pass had the key been truly read when the row
//!   was last set, provided that each run was booked as what it really took. The host answers for that
//!   when it marks the row ([`super::GivenBooks::give_covering`]).
//!
//! A run is covered by the row of a key when all of this holds:
//!
//! - the row is in force on the very record the pool reads, still current, and the host marked it: a
//!   row that stopped, a pool read from rows of a list and an expired reading cover nothing;
//! - the run was of the key's own instance, its dispatch time is known and it ended;
//! - it was dispatched before the row was last set (strictly: a dispatch at that very instant is one
//!   the gates still take off, [`super::capped::amount_on`]). One lane per instance: whoever set the
//!   row then ended after this run was dispatched;
//! - **its chain.** The head of a chain declares what the whole chain takes, though a later step may be
//!   the one that takes and books it (`contracts/standard-pack-schedule.md`, "A chain is judged once,
//!   at its head"). So the run is covered when the row was set by its own end (last set no later than
//!   it ended), or once every step its success hands the instance over to, directly or further down,
//!   has succeeded in a dispatch of its own since. A row another run moved in between covers nothing
//!   of a chain still on its way; a step that does not run in that round leaves the head uncovered, and
//!   the pool waits for a reading as without the mark.

use std::collections::BTreeSet;

use super::tie_break::required_predecessors;
use super::{
    EvaluationFacts, EvaluationTime, GivenPoolReadings, InstanceSnapshot, TaskRuntimeSnapshot,
    instance_override, pool_fact, scope_matches_instance,
};
use crate::{PoolSpec, ScopeSelector, TaskSpec, TaskTerminalState};

/// When a noted dispatch was admitted, as its pair's task snapshot names it (`None` when the host gave
/// no such time: no row covers it), and when its run ended (`None` while it has not).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NotedRun {
    pub(super) dispatched_at_unix_ms: Option<u64>,
    pub(super) ended_at_unix_ms: Option<u64>,
}

impl NotedRun {
    /// Whether a reading observed at `observed_at_unix_ms` may miss what the run did: it has not
    /// ended, or ended after it.
    pub(super) fn after(self, observed_at_unix_ms: u64) -> bool {
        self.ended_at_unix_ms
            .is_none_or(|ended| ended > observed_at_unix_ms)
    }
}

/// The row of one key that covers runs, with what says how far their chains got.
pub(super) struct CoveringRow<'a> {
    instance: &'a InstanceSnapshot,
    /// When the row was last set.
    as_of_unix_ms: u64,
    tasks: &'a [TaskSpec],
    /// Each pair's latest dispatch, as the inputs hold it: a timeline reset takes no run back.
    runs: &'a [TaskRuntimeSnapshot],
}

impl<'a> CoveringRow<'a> {
    /// The covering row of the key `pool` is read from at `time`, by the catalog's `tasks` and the
    /// inputs' `runs`; `None` for every other pool.
    pub(super) fn of(
        pool: &PoolSpec,
        facts: &'a EvaluationFacts,
        given: &GivenPoolReadings,
        (tasks, runs): (&'a [TaskSpec], &'a [TaskRuntimeSnapshot]),
        time: EvaluationTime,
    ) -> Option<Self> {
        if given.books().is_empty() {
            return None;
        }
        let fact = pool_fact(pool, facts)?;
        let as_of_unix_ms = given.books().covering_since(fact)?;
        let current = fact.observed_at_unix_ms <= time.unix_ms
            && fact
                .expires_at_unix_ms
                .is_none_or(|expiry| time.unix_ms <= expiry);
        let ScopeSelector::Instance { instance_id } = &fact.scope else {
            return None;
        };
        let instance = facts
            .instances
            .iter()
            .find(|instance| instance.instance_id == *instance_id)?;
        current.then_some(Self {
            instance,
            as_of_unix_ms,
            tasks,
            runs,
        })
    }

    /// Whether the row holds what `run`, a dispatch of `task_id` on `instance_id`, took and gave
    /// (module doc).
    pub(super) fn covers(&self, task_id: &str, instance_id: &str, run: NotedRun) -> bool {
        let (Some(dispatched), Some(ended)) = (run.dispatched_at_unix_ms, run.ended_at_unix_ms)
        else {
            return false;
        };
        instance_id == self.instance.instance_id
            && dispatched < self.as_of_unix_ms
            && (self.as_of_unix_ms <= ended || self.handed_over(task_id, dispatched))
    }

    /// Whether every step the success of `task_id` hands the instance over to, by the chain links of
    /// their triggers ([`required_predecessors`]), directly or further down, succeeded in a dispatch
    /// no earlier than `since_unix_ms`. A task that never runs on the instance (its scope leaves it
    /// out, or its instance override disables it there) is no step of it.
    fn handed_over(&self, task_id: &str, since_unix_ms: u64) -> bool {
        let mut reached = BTreeSet::from([task_id]);
        let mut links = vec![task_id];
        while let Some(link) = links.pop() {
            for step in self.tasks {
                if reached.contains(step.id.as_str())
                    || !self.runs_here(step)
                    || !required_predecessors(&step.trigger).contains(&link)
                {
                    continue;
                }
                let gone_by = self.runs.iter().any(|run| {
                    run.task_id == step.id
                        && run.instance_id == self.instance.instance_id
                        && run.terminal_state == Some(TaskTerminalState::Succeeded)
                        && run
                            .last_dispatched_unix_ms
                            .is_some_and(|dispatched| dispatched >= since_unix_ms)
                });
                if !gone_by {
                    return false;
                }
                reached.insert(step.id.as_str());
                links.push(step.id.as_str());
            }
        }
        true
    }

    fn runs_here(&self, task: &TaskSpec) -> bool {
        scope_matches_instance(&task.scope, self.instance)
            && instance_override(task, self.instance).and_then(|value| value.enabled.0)
                != Some(false)
    }
}
