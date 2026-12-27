// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B4b, the chain's head (the coordinator's rulings of 12-26 on B4b, supplement F;
//! `contracts/resource-readings.md`, "Bookings", *In a chain*): whether the task a run is a dispatch
//! of only hands a key on to the steps after it. The host asks at the run's end; no evaluation reads
//! it.
//!
//! A chain is judged once, at its head, which declares what the whole chain takes, while a later step
//! takes and books it (`contracts/standard-pack-schedule.md`, "A chain is judged once, at its head").
//! The steps are the ones [`super::covered`] waits for: by the chain links of their triggers
//! ([`required_predecessors`]), directly or further down, among the tasks that run on the instance.
//! Which of several steps will run is not judged: each may.
//!
//! The answer errs toward "it may have spent the key itself", which costs a reading: every step that
//! may change the key books it, and wherever the chain goes from the head it meets a step that books
//! it. So a chain with an end that books nothing, though no step of it says it changes the key, is
//! not one: the head declares that the chain takes the key, and nothing says who does there. A step on
//! the way that says nothing of a key it does change is not seen here: the contract asks its package
//! to book the key or its catalog entry to name it ("A chain's bookings" there).

use std::collections::{BTreeMap, BTreeSet};

use super::tie_break::required_predecessors;
use super::{InstanceSnapshot, instance_override, scope_matches_instance};
use crate::{CompiledCatalog, TaskSpec};

/// What one step of a chain does to a key the chain's head declares, one way (it consumes it, or
/// produces it), by the step's package and its catalog entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainStep {
    /// Its package books the key that way.
    Books,
    /// Nothing says that it changes the key that way; what it says it changes, it books.
    Untouched,
    /// It may change the key and does not book it, or its package is not known.
    Unbooked,
}

/// Whether the task `task_id` of `catalog` is the head of a chain on `instance` that hands a key on to
/// the steps after it (module doc), `step` what each of them does to the key the way the head declares
/// it, asked once a step. The caller asks once for each way the head declares.
pub fn chain_head_hands_on(
    catalog: &CompiledCatalog,
    instance: &InstanceSnapshot,
    task_id: &str,
    mut step: impl FnMut(&TaskSpec) -> ChainStep,
) -> bool {
    let tasks = catalog.catalog().tasks.tasks.as_slice();
    let Some(head) = tasks.iter().find(|task| task.id == task_id) else {
        return false;
    };
    if !heads_its_chain(tasks, head) {
        return false;
    }
    // Every task the chain reaches, each with the steps that follow it, and those that book the key.
    let mut next_of = BTreeMap::<&str, Vec<&str>>::new();
    let mut spent = BTreeSet::new();
    let mut reached = BTreeSet::from([head.id.as_str()]);
    let mut links = vec![head.id.as_str()];
    while let Some(link) = links.pop() {
        let mut next = Vec::new();
        for follower in tasks {
            // A task that names itself is no link of its own.
            if follower.id == link
                || !runs_on(follower, instance)
                || !required_predecessors(&follower.trigger).contains(&link)
            {
                continue;
            }
            next.push(follower.id.as_str());
            if !reached.insert(follower.id.as_str()) {
                continue;
            }
            match step(follower) {
                ChainStep::Books => {
                    spent.insert(follower.id.as_str());
                }
                ChainStep::Untouched => {}
                ChainStep::Unbooked => return false,
            }
            links.push(follower.id.as_str());
        }
        next_of.insert(link, next);
    }
    // From a step that books it on, the key is accounted for; so it is from a task all of whose steps
    // are such. An end of the chain and a ring of steps that never leaves for one are none.
    loop {
        let found = next_of
            .iter()
            .filter(|(link, next)| {
                !spent.contains(*link)
                    && !next.is_empty()
                    && next.iter().all(|follower| spent.contains(follower))
            })
            .map(|(link, _)| *link)
            .collect::<Vec<_>>();
        if found.is_empty() {
            return spent.contains(head.id.as_str());
        }
        spent.extend(found);
    }
}

/// Whether `task` is the head of its chain, the first business task of it: no chain link leads up from
/// it, or it is a business task (`benefit_judged`) and none its links lead up to is one, as a business
/// task that follows a return home is a decision of its own (SS-2e). A step after the head that
/// declares the key again is not: what it does not book stops the key's row at its own end.
fn heads_its_chain(tasks: &[TaskSpec], task: &TaskSpec) -> bool {
    let mut seen = BTreeSet::from([task.id.as_str()]);
    let mut links = vec![task];
    let mut follows = false;
    while let Some(link) = links.pop() {
        for predecessor in required_predecessors(&link.trigger) {
            if !seen.insert(predecessor) {
                continue;
            }
            let Some(above) = tasks.iter().find(|other| other.id == predecessor) else {
                return false;
            };
            if above.is_benefit_judged() {
                return false;
            }
            follows = true;
            links.push(above);
        }
    }
    !follows || task.is_benefit_judged()
}

/// Whether `task` ever runs on `instance`: its scope covers it and its instance override does not
/// disable it there, as [`super::covered`] counts a chain's steps.
fn runs_on(task: &TaskSpec, instance: &InstanceSnapshot) -> bool {
    scope_matches_instance(&task.scope, instance)
        && instance_override(task, instance).and_then(|value| value.enabled.0) != Some(false)
}
