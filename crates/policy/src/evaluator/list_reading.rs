// SPDX-License-Identifier: AGPL-3.0-only

//! #455 RR3e ruling 2 (register §1.560; `contracts/scheduling/README.md`, "A pool read from rows
//! of a list", "The list's reader"): the reading a run left owed to the task that reads a list.
//!
//! - **The binding.** The host gives, beside the readings of the pools read from rows of a list,
//!   the catalog task whose scheduled run published each list's record, as it noted it in memory
//!   when that run published it ([`GivenPoolReadings::reader`]); a list another run published has
//!   none.
//! - **Who is held.** On an instance, a candidate waits on a list when its undecided trigger or
//!   feedback stop suggests the list's key, when its net benefit is unknown on a pool read from
//!   the list, when it is held as not positive while a goal that covers it waits on such a pool
//!   (#455 RR3e ruling 1), and (fix round 1, ruling 4) when the pools' lines or the reserve gate
//!   hold it because such a pool's amount is unknown after the runs left it unread
//!   ([`ListWaits`]). Each wait says whether its candidate is due: one whose trigger or feedback
//!   stop is undecided is due as its eligibility says, one whose net benefit is unknown is due,
//!   and (fix round 1, ruling 2) one held as not positive, or held by the lines or the reserve
//!   gate, is not.
//! - **What is owed.** Where such a list has a reader and a pool read from it is unread, the
//!   production or the consumption of runs having left its reading stale (`fact_stale`), the
//!   reader's pair on the instance is owed the reading once in the pool's unread episode: while
//!   no dispatch of that pair was admitted at or after the latest of the dispatches that leave the
//!   pool unread ([`HandedRuns::unread_since`]; fix round 1, ruling 1: a dispatch of the reader
//!   among those that leave the pool unread was that episode's reading). Fix round 1 (ruling 1):
//!   never to a reader pair that is itself among the candidates that wait on the list. It is
//!   treated as triggered (`list_reading_owed`) and passes no gate: not promoted, not past its
//!   cooldown; its limits, its activity window and budget, placement, pauses, one winner per
//!   instance and the Runtime's own gates apply. On an instance the idle action closed, a reading
//!   alone never wakes the game: it is owed only while a candidate that waits on the list is due,
//!   as the fact refresh's reader is held back there (IDLE-1P).
//! - **When the round is judged again** (fix round 1, ruling 3). Only where the override can change
//!   what is dispatched: a reader whose trigger the first judgement already read as true, and one
//!   its own cooldown holds at the evaluation's time (as its task snapshot and its task's
//!   `cooldown_ms` say), are not treated as triggered; their first judgement's decision carries
//!   `list_reading_owed` before its last reason, and the cooled one wakes no later than its
//!   cooldown's end ([`OwedListReadings::note`]).
//!
//! Memory only: nothing is stored and nothing enters a snapshot or a decision identity.

use std::collections::{BTreeMap, BTreeSet};

use actingcommand_contract::outcome::Outcome;

use super::{
    DecisionReason, EligibilityState, EvaluationFacts, GivenPoolReadings, HandedRuns, IdleClosed,
    PoolValues, TaskRuntimeSnapshot, TaskWork, min_wake, pool_record_times, reason_with,
};
use crate::codes::PolicyCode;
use crate::{ObservationRef, PoolSpec, ScopeSelector, TaskSpec};

/// The readings owed in one round, by (task id, instance alias), each with the reason the
/// reader's decision carries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct OwedListReadings {
    /// The pairs treated as triggered: with one, the round is judged again.
    pairs: BTreeMap<(String, String), DecisionReason>,
    /// #455 RR3e fix round 1 (ruling 3): the pairs the override would change nothing for but a
    /// reason, or that their cooldown holds: their decision carries the reason, with the wake.
    noted: BTreeMap<(String, String), NotedReading>,
}

/// #455 RR3e fix round 1 (ruling 3): an owed reading the round is not judged again for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NotedReading {
    reason: DecisionReason,
    /// The end of the reader's cooldown, when the cooldown is what holds it.
    wake_unix_ms: Option<u64>,
}

impl OwedListReadings {
    /// The reason of the reading owed to the pair, if it is treated as triggered.
    pub(super) fn get(&self, task_id: &str, instance_id: &str) -> Option<&DecisionReason> {
        if self.pairs.is_empty() {
            return None;
        }
        self.pairs
            .get(&(task_id.to_owned(), instance_id.to_owned()))
    }

    /// Whether a pair is treated as triggered, so the round is judged again.
    pub(super) fn judges_again(&self) -> bool {
        !self.pairs.is_empty()
    }

    /// #455 RR3e fix round 1 (ruling 3): each noted pair's decision in `work` carries its reason
    /// before its last one, which stays the deciding reason, and wakes no later than its
    /// cooldown's end when that holds it.
    pub(super) fn note(&self, work: &mut [TaskWork]) {
        for ((task_id, instance_id), noted) in &self.noted {
            let Some(entry) = work.iter_mut().find(|entry| {
                entry.task_id == *task_id
                    && entry.instance_id.as_deref() == Some(instance_id.as_str())
            }) else {
                continue;
            };
            let at = entry.reasons.len().saturating_sub(1);
            entry.reasons.insert(at, noted.reason.clone());
            entry.next_wake_unix_ms = min_wake(entry.next_wake_unix_ms, noted.wake_unix_ms);
        }
    }
}

/// #455 RR3e ruling 2 and fix round 1 (rulings 1, 2 and 4): what the candidates a round's first
/// judgement holds wait for, by instance alias and key: whether one of them is due, and the
/// tasks whose candidates wait.
#[derive(Debug, Default)]
pub(super) struct ListWaits {
    keys: BTreeMap<(String, String), Waiting>,
}

/// The candidates that wait for one key on one instance.
#[derive(Debug, Default)]
struct Waiting {
    due: bool,
    tasks: BTreeSet<String>,
}

impl ListWaits {
    /// The candidate of `task_id` on `instance_id` waits for the reading of `fact_key`; `due`
    /// whether it is due (ruling 2: one held as not positive, or by the lines or the reserve gate,
    /// is not).
    pub(super) fn note(&mut self, instance_id: &str, fact_key: &str, task_id: &str, due: bool) {
        let waiting = self
            .keys
            .entry((instance_id.to_owned(), fact_key.to_owned()))
            .or_default();
        waiting.due |= due;
        waiting.tasks.insert(task_id.to_owned());
    }
}

/// #455 RR3e fix round 1 (ruling 4): the key of the list `pool` is read from rows of, when the
/// runs left the pool unread (the evaluation's pool values hold it `fact_stale`, by either side's
/// rule); `None` for any other pool.
pub(super) fn unread_list<'p>(pool: &'p PoolSpec, pool_values: &PoolValues<'_>) -> Option<&'p str> {
    let ObservationRef::ListRows { fact_key, .. } = &pool.observation else {
        return None;
    };
    pool_values
        .unread
        .contains(pool.id.as_str())
        .then_some(fact_key.as_str())
}

/// What [`owed`] reads of a round's first judgement.
pub(super) struct Probe<'a> {
    /// The catalog's tasks, as the handed runs are judged against them.
    pub(super) tasks: &'a [TaskSpec],
    pub(super) pool_specs: &'a BTreeMap<&'a str, &'a PoolSpec>,
    /// The evaluation's pool values: which pools are unread, and the readings as the resets leave
    /// them.
    pub(super) pool_values: &'a PoolValues<'a>,
    pub(super) facts: &'a EvaluationFacts,
    /// The readings as the host gave them, with each list's reader.
    pub(super) bindings: &'a GivenPoolReadings,
    pub(super) handed: &'a HandedRuns,
    /// IDLE-1P (#405): the instances the idle action closed as the cycle starts.
    pub(super) idle_closed: Option<&'a BTreeMap<String, IdleClosed>>,
    /// #455 RR3e fix round 1 (ruling 3): the (task id, instance alias) pairs whose trigger the
    /// first judgement read as true, the Runtime's own overrides included.
    pub(super) triggered: &'a BTreeSet<(String, String)>,
    /// The evaluation's task snapshots, by task id and instance alias.
    pub(super) task_states: &'a BTreeMap<(&'a str, &'a str), &'a TaskRuntimeSnapshot>,
    /// The evaluation's time.
    pub(super) now_unix_ms: u64,
}

/// The readings owed in a round whose first judgement left `work` (each entry's suggestions are
/// its undecided trigger's or feedback stop's) and whose held candidates waited for `waits`
/// (module doc).
pub(super) fn owed(probe: &Probe<'_>, work: &[TaskWork], waits: ListWaits) -> OwedListReadings {
    let mut held = waits.keys;
    for entry in work {
        let Some(instance_id) = entry.instance_id.as_deref() else {
            continue;
        };
        let due = entry.eligibility == EligibilityState::True;
        for suggestion in &entry.suggestions {
            if matches!(&suggestion.scope, ScopeSelector::Instance { instance_id: scoped }
                if scoped == instance_id)
            {
                let waiting = held
                    .entry((instance_id.to_owned(), suggestion.fact_key.clone()))
                    .or_default();
                waiting.due |= due;
                waiting.tasks.insert(entry.task_id.clone());
            }
        }
    }
    let mut owed = OwedListReadings::default();
    for ((instance_id, fact_key), waiting) in held {
        let Some(reader) = probe.bindings.reader(&instance_id, &fact_key) else {
            continue;
        };
        // Fix round 1 (ruling 1): a reader that waits on the list itself is owed nothing; its list
        // waits for its own rule, or for another run's reading.
        if waiting.tasks.contains(reader) {
            continue;
        }
        if !waiting.due
            && probe
                .idle_closed
                .is_some_and(|closed| closed.contains_key(&instance_id))
        {
            continue;
        }
        // Fix round 1 (ruling 3): a reader with no decision on the instance cannot be dispatched
        // there, whatever it is owed.
        if !work.iter().any(|entry| {
            entry.task_id == reader && entry.instance_id.as_deref() == Some(instance_id.as_str())
        }) {
            continue;
        }
        let latest = probe.handed.latest_noted(reader, &instance_id);
        // The first pool read from the list on the instance, by id, that the runs left unread and
        // whose unread episode began after the reader's latest dispatch (fix round 1, ruling 1:
        // strictly after; a dispatch of the reader that leaves the pool unread was its reading).
        let pool = probe.pool_specs.values().copied().find(|pool| {
            listed_on(pool, &instance_id, &fact_key)
                && probe.pool_values.unread.contains(pool.id.as_str())
                && pool_record_times(pool, probe.facts, probe.pool_values.given())
                    .and_then(|(observed_at_unix_ms, _)| {
                        probe
                            .handed
                            .unread_since(probe.tasks, &pool.id, observed_at_unix_ms)
                    })
                    .is_some_and(|since| latest.is_none_or(|own| own < since))
        });
        let Some(pool) = pool else {
            continue;
        };
        let reason = owed_reason(&fact_key, &pool.id);
        let pair = (reader.to_owned(), instance_id);
        // Fix round 1 (ruling 3): judged again only where it can change what is dispatched.
        let cooling = if probe.triggered.contains(&pair) {
            None
        } else {
            cooling_until(probe, &pair.0, &pair.1)
        };
        if probe.triggered.contains(&pair) || cooling.is_some() {
            owed.noted.insert(
                pair,
                NotedReading {
                    reason,
                    wake_unix_ms: cooling,
                },
            );
        } else {
            owed.pairs.insert(pair, reason);
        }
    }
    owed
}

/// #455 RR3e fix round 1 (ruling 3): when the cooldown of `task_id` on `instance_id` ends, while
/// it holds the pair at the evaluation's time, as the evaluation's own cooldown check reads it (the
/// pair's latest dispatch in its task snapshot plus the task's `cooldown_ms`); `None` when it
/// holds nothing, and when that end lies past the integer range (the judgement then reports it).
fn cooling_until(probe: &Probe<'_>, task_id: &str, instance_id: &str) -> Option<u64> {
    let task = probe.tasks.iter().find(|task| task.id == task_id)?;
    let last = probe
        .task_states
        .get(&(task_id, instance_id))?
        .last_dispatched_unix_ms?;
    last.checked_add(task.cooldown_ms)
        .filter(|until| probe.now_unix_ms < *until)
}

/// Whether `pool` is read from rows of the list `fact_key` of the instance `instance_id`.
fn listed_on(pool: &PoolSpec, instance_id: &str, fact_key: &str) -> bool {
    matches!(&pool.observation, ObservationRef::ListRows { fact_key: listed, .. }
        if listed == fact_key)
        && matches!(&pool.scope, ScopeSelector::Instance { instance_id: scoped }
            if scoped == instance_id)
}

/// `list_reading_owed` (info; `fact_key` the list's key, `pool_id` the pool the runs left unread).
fn owed_reason(fact_key: &str, pool_id: &str) -> DecisionReason {
    reason_with(
        Outcome::new(PolicyCode::ListReadingOwed)
            .fact_key(fact_key)
            .pool_id(pool_id),
        format!(
            "fact_key={fact_key} pool_id={pool_id}; the task that reads the list is treated as \
             triggered once in the pool's unread episode"
        ),
    )
}
