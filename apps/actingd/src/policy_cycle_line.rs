// SPDX-License-Identifier: AGPL-3.0-only

//! #486 ASLEEP-5 (register §1.524, the coordinator's ruling 4): one line of the daemon's log per
//! evaluated policy cycle, saying where its time went and what woke the driver for it. A cycle
//! that did not evaluate writes no line; nothing is written to the ledger and nothing is stored.
//!
//! The line names first what woke the driver since the line before (`wakes`: each type of
//! committed record that raised the host's business notification, and the driver's own wakes,
//! each with its number), then the cycle's number (`seq`, the fact refresh recorder's count of
//! evaluated cycles, which the Lab's `status` shows as `cycle_seq`), the kind of its trigger
//! (`triggers`), and the milliseconds of the projection of the cycle's inputs, the evaluation
//! itself, the clock slots' preview (with the task pairs it read, its calls of `clock_slot_live`
//! and its reads of the planning-signal store), the observation of the holds for the held records,
//! what follows the capped record up to the cycle's end, and the whole cycle.
//!
//! When cycles follow one another faster than one a second, one line a second at most, counted on
//! the driver's monotonic clock: a cycle less than a second after the last line is kept, and the
//! next line (that of a later cycle, or the driver's next look at the clock at least a second after
//! the last line) stands for every cycle kept, with their number (`cycles`) and their summed times
//! and counts. The cycles still kept when the driver ends are written then.
//!
//! #503 CYC-1 (register §1.526, ruling 1): after the whole cycle's time, every other stretch of
//! the host's cycle up to its capped record, in the cycle's order (the waits for its gates and for
//! the evaluation's policy lock apart from the work done under them; the detection preview with
//! its reads of the store), and `unattributed_ms`, the time up to the capped record that none of
//! the named stretches covers. Members are only added; none is renamed or dropped.
//!
//! #503 CYC-2 (register §1.528, ruling 1): last, `evaluation_setup_slowest`, the three calls of
//! the evaluation's setup (`evaluation_setup_ms`) that took longest, each `name:milliseconds` in
//! the form of `wakes`, the slowest first (the waits for the catalog store's memo and its reads of
//! a generation's files named apart from the calls that made them); `none` when no call took any
//! time. For a line of several cycles, the calls' sums.
//!
//! LAT-A: before it, `projection_outcome_reads` and `projection_outcome_reads_ms`, a part of
//! `projection_ms` and no stretch of their own: how many completed runs the projection read from
//! the ledger to confirm them, and what those reads took.

use actingcommand_contract::EventType;
use actingcommand_runtime_host::{
    PolicyCycleStretches, PolicyEvaluationMeasurement, PolicyTrigger,
};
use std::time::Duration;

/// The least time between two lines.
const LINE_INTERVAL_MS: u64 = 1_000;

/// The driver's own wakes, as the line names them beside the host's: a scheduled run that ended
/// (its settlement, its failure or its drop).
pub(crate) const RUN_ENDED_WAKE: &str = "run_ended";
/// A cycle that left intents unattempted or whose run failed, evaluated again at once.
pub(crate) const CYCLE_FOLLOW_UP_WAKE: &str = "cycle_follow_up";
/// The time the last evaluation or the host named for the driver to look again came.
pub(crate) const NEXT_WAKE: &str = "next_wake";
/// The reconciliation's interval came.
pub(crate) const RECONCILIATION_WAKE: &str = "reconciliation";
/// The clock jumped.
pub(crate) const CLOCK_JUMP_WAKE: &str = "clock_jump";
/// Work a cool-down or a debounce deferred came due.
pub(crate) const DEFERRED_WAKE: &str = "deferred";

/// Adds `count` to `key`'s entry of `tally`, in the order each key first came.
pub(crate) fn add_count<K: PartialEq>(tally: &mut Vec<(K, u64)>, key: K, count: u64) {
    match tally.iter_mut().find(|(known, _)| *known == key) {
        Some((_, total)) => *total = total.saturating_add(count),
        None => tally.push((key, count)),
    }
}

/// The spelling of a committed record's type, as the ledger writes it.
pub(crate) fn event_type_token(event_type: EventType) -> String {
    serde_json::to_value(event_type)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{event_type:?}"))
}

/// The word of a trigger's kind on the line.
const fn trigger_word(trigger: PolicyTrigger) -> &'static str {
    match trigger {
        PolicyTrigger::FactsChanged => "facts_changed",
        PolicyTrigger::ResourcesChanged => "resources_changed",
        PolicyTrigger::CatalogChanged => "catalog_changed",
        PolicyTrigger::Reconciliation => "reconciliation",
        PolicyTrigger::Recovery => "recovery",
        PolicyTrigger::ClockObserved { .. } => "clock_observed",
    }
}

/// Microseconds as milliseconds with three decimals.
fn milliseconds(micros: u64) -> String {
    format!("{}.{:03}", micros / 1_000, micros % 1_000)
}

/// What a line stands for: one evaluated cycle, or the sums of several.
#[derive(Debug, Default)]
struct CycleSums {
    first_seq: u64,
    last_seq: u64,
    cycles: u64,
    triggers: Vec<(&'static str, u64)>,
    wakes: Vec<(String, u64)>,
    projection_micros: u64,
    evaluation_micros: u64,
    clock_slots_micros: u64,
    clock_slot_pairs: u64,
    clock_slot_live_calls: u64,
    clock_slot_store_reads: u64,
    held_micros: u64,
    after_capped_micros: u64,
    total_micros: u64,
    /// #503 CYC-1: the stretches the host's measurement names beside the ones above, and what
    /// none of them covers up to the capped record.
    stretches: PolicyCycleStretches,
    unattributed_micros: u64,
}

impl CycleSums {
    fn line(&self) -> String {
        let tally = |entries: Vec<String>| {
            if entries.is_empty() {
                "none".to_owned()
            } else {
                entries.join(",")
            }
        };
        let triggers = tally(
            self.triggers
                .iter()
                .map(|(word, count)| format!("{word}:{count}"))
                .collect(),
        );
        let wakes = tally(
            self.wakes
                .iter()
                .map(|(cause, count)| format!("{cause}:{count}"))
                .collect(),
        );
        let stretches = &self.stretches;
        let setup_slowest = tally(
            stretches
                .evaluation_setup_calls
                .slowest()
                .into_iter()
                .map(|(call, micros)| format!("{}:{}", call.word(), milliseconds(micros)))
                .collect(),
        );
        format!(
            "actingd policy_cycle wakes={wakes} seq={} first_seq={} cycles={} \
             triggers={triggers} projection_ms={} evaluation_ms={} clock_slots_ms={} \
             clock_slot_pairs={} clock_slot_live_calls={} clock_slot_store_reads={} held_ms={} \
             after_capped_ms={} total_ms={} before_gates_ms={} gates_wait_ms={} \
             gates_held_ms={} cycle_inputs_ms={} policy_lock_wait_ms={} evaluation_setup_ms={} \
             no_progress_ms={} detection_preview_ms={} detection_preview_store_reads={} \
             explanation_ms={} after_held_ms={} capped_record_ms={} unattributed_ms={} \
             projection_outcome_reads={} projection_outcome_reads_ms={} \
             evaluation_setup_slowest={setup_slowest}",
            self.last_seq,
            self.first_seq,
            self.cycles,
            milliseconds(self.projection_micros),
            milliseconds(self.evaluation_micros),
            milliseconds(self.clock_slots_micros),
            self.clock_slot_pairs,
            self.clock_slot_live_calls,
            self.clock_slot_store_reads,
            milliseconds(self.held_micros),
            milliseconds(self.after_capped_micros),
            milliseconds(self.total_micros),
            milliseconds(stretches.before_gates_micros),
            milliseconds(stretches.gates_wait_micros),
            milliseconds(stretches.gates_held_micros),
            milliseconds(stretches.cycle_inputs_micros),
            milliseconds(stretches.policy_lock_wait_micros),
            milliseconds(stretches.evaluation_setup_micros),
            milliseconds(stretches.no_progress_micros),
            milliseconds(stretches.detection_preview_micros),
            stretches.detection_preview_store_reads,
            milliseconds(stretches.explanation_micros),
            milliseconds(stretches.after_held_micros),
            milliseconds(stretches.capped_record_micros),
            milliseconds(self.unattributed_micros),
            stretches.projection_outcome_reads,
            milliseconds(stretches.projection_outcome_reads_micros),
        )
    }
}

/// #503 CYC-1 (register §1.526, ruling 1): the time from the host's cycle's start to the end of
/// its capped record that none of the stretches the measurement names covers.
fn unattributed_micros(measurement: &PolicyEvaluationMeasurement) -> u64 {
    let stretches = &measurement.stretches;
    [
        stretches.before_gates_micros,
        stretches.gates_wait_micros,
        stretches.gates_held_micros,
        measurement.projection_micros,
        stretches.cycle_inputs_micros,
        stretches.policy_lock_wait_micros,
        stretches.evaluation_setup_micros,
        measurement.elapsed_micros,
        stretches.no_progress_micros,
        stretches.detection_preview_micros,
        measurement.clock_slots.micros,
        stretches.explanation_micros,
        measurement.held_observe_micros,
        stretches.after_held_micros,
        stretches.capped_record_micros,
    ]
    .into_iter()
    .fold(measurement.until_capped_micros, u64::saturating_sub)
}

/// The driver's lines of its evaluated cycles: what woke it since the last evaluated cycle, and
/// the cycles kept since the last line. Its times are the driver's monotonic milliseconds.
#[derive(Debug, Default)]
pub(crate) struct PolicyCycleLines {
    last_line_ms: Option<u64>,
    pending: Option<CycleSums>,
    wakes: Vec<(String, u64)>,
}

impl PolicyCycleLines {
    /// What woke the driver, each cause with its number; the next evaluated cycle's line names
    /// them.
    pub(crate) fn note_wakes(&mut self, wakes: impl IntoIterator<Item = (String, u64)>) {
        for (cause, count) in wakes {
            add_count(&mut self.wakes, cause, count);
        }
    }

    /// One evaluated cycle at `now_ms`: its trigger, the host's measurement of it and the whole
    /// cycle's time. The line to write now, if one is due.
    pub(crate) fn record(
        &mut self,
        now_ms: u64,
        trigger: PolicyTrigger,
        measurement: &PolicyEvaluationMeasurement,
        total: Duration,
    ) -> Option<String> {
        let total_micros = u64::try_from(total.as_micros()).unwrap_or(u64::MAX);
        let sums = self.pending.get_or_insert_with(|| CycleSums {
            first_seq: measurement.cycle_seq,
            ..CycleSums::default()
        });
        sums.last_seq = measurement.cycle_seq;
        sums.cycles = sums.cycles.saturating_add(1);
        add_count(&mut sums.triggers, trigger_word(trigger), 1);
        for (cause, count) in std::mem::take(&mut self.wakes) {
            add_count(&mut sums.wakes, cause, count);
        }
        let clock_slots = measurement.clock_slots;
        for (sum, value) in [
            (&mut sums.projection_micros, measurement.projection_micros),
            (&mut sums.evaluation_micros, measurement.elapsed_micros),
            (&mut sums.clock_slots_micros, clock_slots.micros),
            (&mut sums.clock_slot_pairs, clock_slots.pairs),
            (&mut sums.clock_slot_live_calls, clock_slots.live_calls),
            (&mut sums.clock_slot_store_reads, clock_slots.store_reads),
            (&mut sums.held_micros, measurement.held_observe_micros),
            (
                &mut sums.after_capped_micros,
                total_micros.saturating_sub(measurement.until_capped_micros),
            ),
            (&mut sums.total_micros, total_micros),
            (
                &mut sums.unattributed_micros,
                unattributed_micros(measurement),
            ),
        ] {
            *sum = sum.saturating_add(value);
        }
        // #503 CYC-1: the named stretches, summed as the members above.
        let stretches = measurement.stretches;
        let summed = &mut sums.stretches;
        for (field, value) in [
            (
                &mut summed.before_gates_micros,
                stretches.before_gates_micros,
            ),
            (&mut summed.gates_wait_micros, stretches.gates_wait_micros),
            (&mut summed.gates_held_micros, stretches.gates_held_micros),
            (
                &mut summed.projection_outcome_reads,
                stretches.projection_outcome_reads,
            ),
            (
                &mut summed.projection_outcome_reads_micros,
                stretches.projection_outcome_reads_micros,
            ),
            (
                &mut summed.cycle_inputs_micros,
                stretches.cycle_inputs_micros,
            ),
            (
                &mut summed.policy_lock_wait_micros,
                stretches.policy_lock_wait_micros,
            ),
            (
                &mut summed.evaluation_setup_micros,
                stretches.evaluation_setup_micros,
            ),
            (&mut summed.no_progress_micros, stretches.no_progress_micros),
            (
                &mut summed.detection_preview_micros,
                stretches.detection_preview_micros,
            ),
            (
                &mut summed.detection_preview_store_reads,
                stretches.detection_preview_store_reads,
            ),
            (&mut summed.explanation_micros, stretches.explanation_micros),
            (&mut summed.after_held_micros, stretches.after_held_micros),
            (
                &mut summed.capped_record_micros,
                stretches.capped_record_micros,
            ),
        ] {
            *field = field.saturating_add(value);
        }
        // #503 CYC-2: the calls of the evaluation's setup, summed call by call.
        summed
            .evaluation_setup_calls
            .add_all(&stretches.evaluation_setup_calls);
        self.flush(now_ms)
    }

    /// The line of the cycles kept, when a second has passed since the last line at `now_ms`;
    /// none when no cycle is kept or the second has not passed.
    pub(crate) fn flush(&mut self, now_ms: u64) -> Option<String> {
        if self
            .last_line_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < LINE_INTERVAL_MS)
        {
            return None;
        }
        let sums = self.pending.take()?;
        self.last_line_ms = Some(now_ms);
        Some(sums.line())
    }

    /// The line of the cycles still kept as the driver ends, whatever the time since the last
    /// line; none when no cycle is kept.
    pub(crate) fn finish(&mut self) -> Option<String> {
        self.pending.take().map(|sums| sums.line())
    }
}
