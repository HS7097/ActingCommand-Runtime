// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #372 K2: a due clock slot that the policy does not dispatch leaves one trace, a
//! `goal_missed` planning signal whose outcome is its record's code (a refusal records at
//! `warning`, a deferral or an owed slot at `info`). A persistent gate refuses the slot
//! (`clock_slot_refused`); a transient gate defers it (`clock_slot_deferred`): a control gate (an
//! operator pause; Workflow #429 R-7a2: a #403 fence) at first sight, a queue wait or an
//! unavailable instance only once the pair's activity window has closed. A selected dispatch
//! that serves an occurrence from before its window opened is owed (`clock_slot_owed`). A record's
//! identity is its `signal_id`, checked against the planning-signal projection before it is
//! written. Beyond one evaluation only the ids found written are kept, in memory (LATENCY-B,
//! `PolicyHost::clock_slots_recorded`).
//!
//! Workflow #372 K4 adds the slot losses no gate shows: an unserved occurrence whose `missed`
//! grace ran out (`clock_slot_expired`, info) and one a later occurrence absorbed with no other
//! record of it (`clock_slot_superseded`, warning), each written only for a pair with a dispatch
//! history that would have come due (its trigger true with its clocks counted due).
//!
//! Workflow #372 K5: a record of an occurrence counts for a task under any id of its accounting
//! group (the task and the ids it continues), and a task's dispatch history is its group's (its
//! folded snapshot); a new record is written under the task.

use super::{CatalogStore, ClockSlotPreviewCost, matching_activity_profile};
use crate::RuntimeHostResult;
use crate::codes::{HostCode, SchedulingRuleHostCode};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, Outcome, VocabularyToken};
use actingcommand_contract::{
    PolicyBudgetDimension, PolicyDispatchRejection, PolicyPlanningSignalEventData,
    PolicyPlanningSignalKind,
};
use actingcommand_policy::{
    ActivityWindowOccurrence, CandidateEligibility, ClockSlotLapseKind, CompiledCatalog,
    DispatchIntent, EligibilityState, EvaluationFacts, EvaluationResources, EvaluationTime,
    GivenPoolReadings, InstanceSnapshot, PolicyCode, PolicyEvaluation, SchedulingDecisionState,
    TaskRuntimeSnapshot, TaskSpec, activity_window_at, clock_slot_lapses, clock_slot_live,
    clock_slot_view,
};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

/// The closure's deferral of one (task, instance) pair in this evaluation: the gate's code and
/// class.
struct Deferral {
    code: Code,
    class: GateClass,
    next_wake_unix_ms: Option<u64>,
    budget_dimension: Option<PolicyBudgetDimension>,
}

/// The eligibility closure's deferrals, captured at its single return point. Memory only; it
/// lives as long as one evaluation.
#[derive(Default)]
pub(super) struct Deferrals {
    captured: RefCell<BTreeMap<(String, String), Deferral>>,
    budget_dimension: Cell<Option<PolicyBudgetDimension>>,
}

impl Deferrals {
    /// Wraps the eligibility closure: every deferral it returns under a host code is recorded
    /// for its pair (the closure defers only under host codes), and what it returns is passed on
    /// unchanged.
    pub(super) fn capture<E>(
        &self,
        mut eligibility: impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E>,
    ) -> impl FnMut(&DispatchIntent) -> Result<CandidateEligibility, E> {
        move |intent: &DispatchIntent| {
            self.budget_dimension.set(None);
            let result = eligibility(intent);
            if let Ok(CandidateEligibility::Deferred {
                reason,
                next_wake_unix_ms,
            }) = &result
                && let Some((code, class)) = closure_gate(&reason.outcome)
            {
                self.captured.borrow_mut().insert(
                    (intent.task_id.clone(), intent.instance_id.clone()),
                    Deferral {
                        code,
                        class,
                        next_wake_unix_ms: *next_wake_unix_ms,
                        budget_dimension: self.budget_dimension.take(),
                    },
                );
            }
            result
        }
    }

    /// The exhausted budget dimension of an availability denial, kept for the deferral the
    /// closure returns next.
    pub(super) fn note_budget(&self, rejection: &PolicyDispatchRejection) {
        self.budget_dimension
            .set(rejection.budget.as_ref().map(|budget| budget.dimension));
    }
}

/// The record kinds; the word is the `signal_id` segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SlotRecord {
    Refused,
    Deferred,
    Owed,
    /// Workflow #372 K4.
    Expired,
    /// Workflow #372 K4.
    Superseded,
}

impl SlotRecord {
    const fn code(self) -> HostCode {
        match self {
            Self::Refused => HostCode::ClockSlotRefused,
            Self::Deferred => HostCode::ClockSlotDeferred,
            Self::Owed => HostCode::ClockSlotOwed,
            Self::Expired => HostCode::ClockSlotExpired,
            Self::Superseded => HostCode::ClockSlotSuperseded,
        }
    }

    const fn word(self) -> &'static str {
        match self {
            Self::Refused => "refused",
            Self::Deferred => "deferred",
            Self::Owed => "owed",
            Self::Expired => "expired",
            Self::Superseded => "superseded",
        }
    }
}

/// The values of one record. Absent values are left out of its outcome.
#[derive(Debug, Clone, Default)]
pub(crate) struct SlotValues {
    pub(crate) gate_code: Option<Code>,
    pub(crate) budget_dimension: Option<PolicyBudgetDimension>,
    pub(crate) occurrence_unix_ms: u64,
    /// Workflow #372 K4: the grace of an expired occurrence's `missed` rule.
    pub(crate) grace_ms: Option<u64>,
    pub(crate) window_start_unix_ms: Option<u64>,
    pub(crate) window_end_unix_ms: Option<u64>,
    pub(crate) next_eligible_unix_ms: Option<u64>,
    pub(crate) next_occurrence_unix_ms: Option<u64>,
    pub(crate) first_run: bool,
}

/// Workflow #285 R5: how the id of a deferred record begins ([`signal_id`]), which `reclaim-undo` tells the
/// slots held back by a pause by.
pub(crate) const DEFERRED_SIGNAL_PREFIX: &str = "signal:clock_slot:deferred:";

/// LATENCY-B: whether `signal_id` is a clock-slot record's ([`signal_id`]).
pub(super) fn is_record_id(signal_id: &str) -> bool {
    signal_id.starts_with(crate::suspension_report::CLOCK_SLOT_SIGNAL_PREFIX)
}

/// `signal:clock_slot:<kind>:<hex>`, where `<hex>` is the lowercase SHA-256 of the UTF-8 bytes
/// `task \0 alias \0 occurrence`, the occurrence in decimal ASCII.
pub(crate) fn signal_id(
    kind: SlotRecord,
    task_id: &str,
    alias: &str,
    occurrence_unix_ms: u64,
) -> String {
    let mut digest = Sha256::new();
    digest.update(task_id.as_bytes());
    digest.update([0]);
    digest.update(alias.as_bytes());
    digest.update([0]);
    digest.update(occurrence_unix_ms.to_string().as_bytes());
    format!("signal:clock_slot:{}:{:x}", kind.word(), digest.finalize())
}

/// The record's outcome: its code with the task, the alias and each present value (Workflow
/// #378 A2-P); an absent value is left out, and `first_run` is written only when true.
pub(crate) fn slot_outcome(
    kind: SlotRecord,
    task_id: &str,
    alias: &str,
    values: &SlotValues,
) -> Outcome {
    let mut outcome = Outcome::new(kind.code())
        .task_id(task_id)
        .alias(alias)
        .occurrence_unix_ms(values.occurrence_unix_ms);
    if let Some(grace_ms) = values.grace_ms {
        outcome = outcome.grace_ms(grace_ms);
    }
    if let Some(gate_code) = values.gate_code {
        outcome = outcome.gate_code(gate_code);
    }
    if let Some(dimension) = values.budget_dimension {
        outcome = outcome.budget_dimension(BudgetDimensionToken(dimension));
    }
    if let Some(time) = values.window_start_unix_ms {
        outcome = outcome.window_start_unix_ms(time);
    }
    if let Some(time) = values.window_end_unix_ms {
        outcome = outcome.window_end_unix_ms(time);
    }
    if let Some(time) = values.next_eligible_unix_ms {
        outcome = outcome.next_eligible_unix_ms(time);
    }
    if let Some(time) = values.next_occurrence_unix_ms {
        outcome = outcome.next_occurrence_unix_ms(time);
    }
    if values.first_run {
        outcome = outcome.first_run(true);
    }
    outcome
}

/// The `goal_missed` planning signal of one record, observed at the evaluation time.
pub(crate) fn clock_slot_signal(
    kind: SlotRecord,
    task_id: &str,
    alias: &str,
    values: &SlotValues,
    observed_at_unix_ms: u64,
) -> PolicyPlanningSignalEventData {
    PolicyPlanningSignalEventData {
        signal_id: signal_id(kind, task_id, alias, values.occurrence_unix_ms),
        instance_id: alias.to_owned(),
        task_id: Some(task_id.to_owned()),
        kind: PolicyPlanningSignalKind::GoalMissed,
        outcome: slot_outcome(kind, task_id, alias, values),
        observed_at_unix_ms,
        detection_budget: None,
    }
}

/// A budget dimension as a token of the catalog vocabulary `budget_dimension`.
#[derive(Clone, Copy)]
struct BudgetDimensionToken(PolicyBudgetDimension);

impl VocabularyToken for BudgetDimensionToken {
    const VOCABULARY: &'static str = "budget_dimension";

    fn token(self) -> &'static str {
        dimension_token(self.0)
    }
}

/// `PolicyBudgetDimension`'s serde names.
const fn dimension_token(dimension: PolicyBudgetDimension) -> &'static str {
    match dimension {
        PolicyBudgetDimension::TaskDaily => "task_daily",
        PolicyBudgetDimension::TaskWindow => "task_window",
        PolicyBudgetDimension::TaskRuntime => "task_runtime",
        PolicyBudgetDimension::ActivityDaily => "activity_daily",
        PolicyBudgetDimension::ActivityWindow => "activity_window",
        PolicyBudgetDimension::ActivityRuntime => "activity_runtime",
    }
}

/// How a gate that stopped a due slot is traced (model §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateClass {
    /// Refused at first sight.
    Persistent,
    /// Deferred at first sight: a control gate of R-7a §2.6 (Workflow #429 R-7a2; the class was
    /// the operator pause's): the two pauses and, since R-7a2, the #403 fence. The player hold's
    /// code joins with R-7b.
    Control,
    /// Deferred only at an evaluation where the pair's activity window is closed.
    QueueWait,
}

/// Workflow #411 B15 R4 (`scheduling-blackout.md`, "Order of the deferrals"; `scheduling/README.md`,
/// "Remedies"): the remedy codes the closure defers with at position 8a. The three stop codes are
/// persistent gates; a hold is a waiting gate (a slot is deferred only once its window passed).
const REMEDY_GATES: [(PolicyCode, GateClass); 4] = [
    (PolicyCode::PolicyRemedyUnchosen, GateClass::Persistent),
    (PolicyCode::PolicyRemedyUnavailable, GateClass::Persistent),
    (PolicyCode::PolicyRemedyExhausted, GateClass::Persistent),
    (PolicyCode::PolicyRemedyWaiting, GateClass::QueueWait),
];

/// Workflow #411 B15 R4: a remedy reason's gate: its code and class.
fn remedy_gate(reason: &Outcome) -> Option<(Code, GateClass)> {
    REMEDY_GATES
        .iter()
        .find(|(code, _)| reason.is(*code))
        .map(|(code, class)| (code.code(), *class))
}

/// A closure deferral's gate: its host code and class. Any host code not named here is a
/// queue wait (the default rule); a remedy code is classed by [`REMEDY_GATES`]; `None` for a
/// reason that is neither.
fn closure_gate(reason: &Outcome) -> Option<(Code, GateClass)> {
    if let Some(gate) = remedy_gate(reason) {
        return Some(gate);
    }
    // Workflow #386 SR-3 (scheduling model §5.4): a suspended task package is a persistent
    // gate. Its code is one the scheduling rules registered (SR-0), not a `HostCode`.
    if reason.is(SchedulingRuleHostCode::PackAdmissionSuspended) {
        return Some((
            SchedulingRuleHostCode::PackAdmissionSuspended.code(),
            GateClass::Persistent,
        ));
    }
    // Workflow #386 SR-4a2 (`scheduling-blackout.md`, "Order of the deferrals"): a blackout, the
    // quiet before one and the day boundary are waiting gates, each with a wake.
    if let Some(code) = [
        SchedulingRuleHostCode::BlackoutActive,
        SchedulingRuleHostCode::BlackoutApproaching,
        SchedulingRuleHostCode::PolicyDayBoundaryApproaching,
    ]
    .into_iter()
    .find(|code| reason.is(*code))
    {
        return Some((code.code(), GateClass::QueueWait));
    }
    // UPD-1 (`scheduling-blackout.md`, "Order of the deferrals", position 4a): an instance that
    // waits for its client update is a waiting gate, with no wake of its own.
    if reason.is(crate::codes::ApplicationUpdateCode::Pending) {
        return Some((
            crate::codes::ApplicationUpdateCode::Pending.code(),
            GateClass::QueueWait,
        ));
    }
    // #479 PERSON: so is an instance that waits for a person, with no wake of its own.
    if reason.is(crate::codes::PersonRequiredCode::Pending) {
        return Some((
            crate::codes::PersonRequiredCode::Pending.code(),
            GateClass::QueueWait,
        ));
    }
    // MAINT-HOLD: so is an instance a maintenance page defers, with the deferral's end its wake.
    if reason.is(crate::codes::MaintenanceCode::Pending) {
        return Some((
            crate::codes::MaintenanceCode::Pending.code(),
            GateClass::QueueWait,
        ));
    }
    // Since 0.12.198: so is the closed disk capacity gate (position 2a), with no wake of its own;
    // its code is the contract's, shared with the admission.
    if reason.is(SharedCode::CapacityAdmissionRefused) {
        return Some((
            SharedCode::CapacityAdmissionRefused.code(),
            GateClass::QueueWait,
        ));
    }
    let code = HostCode::ALL
        .iter()
        .copied()
        .find(|code| reason.is(*code))?;
    let class = match code {
        HostCode::PolicyBudgetExhausted
        | HostCode::PolicyActivityWindowClosed
        | HostCode::PolicyTaskPaused => GateClass::Persistent,
        HostCode::DispatchPausedGlobal
        | HostCode::DispatchPausedInstance
        | HostCode::DispatchResourceFenced => GateClass::Control,
        _ => GateClass::QueueWait,
    };
    Some((code.code(), class))
}

/// The placement blocks that are traced, with their class; other blocks are not.
const PLACEMENT_GATES: [(PolicyCode, GateClass); 4] = [
    (PolicyCode::InstanceOverrideDisabled, GateClass::Persistent),
    (PolicyCode::CapabilityMissing, GateClass::Persistent),
    (PolicyCode::ActivityProfileMissing, GateClass::Persistent),
    (PolicyCode::InstanceUnavailable, GateClass::QueueWait),
];

/// A placement block's gate: its code and class; `None` for a block that is not traced.
fn placement_gate(reason: &Outcome) -> Option<(Code, GateClass)> {
    PLACEMENT_GATES
        .iter()
        .find(|(code, _)| reason.is(*code))
        .map(|(code, class)| (code.code(), *class))
}

/// The gate that stopped a candidate, as received.
struct Gate {
    code: Code,
    class: GateClass,
    budget_dimension: Option<PolicyBudgetDimension>,
    next_eligible_unix_ms: Option<u64>,
}

struct Preview<'a> {
    store: &'a CatalogStore,
    /// LATENCY-B: the ids known written before this preview, and those this preview found written.
    recorded: &'a BTreeSet<String>,
    found: RefCell<BTreeSet<String>>,
    catalog: &'a CompiledCatalog,
    facts: &'a EvaluationFacts,
    resources: &'a EvaluationResources,
    /// #455 P2: the readings the evaluation was given for the pools read from rows of a list.
    readings: &'a GivenPoolReadings,
    tasks: &'a [TaskRuntimeSnapshot],
    instances: &'a [InstanceSnapshot],
    in_flight: &'a BTreeSet<(&'a str, &'a str)>,
    time: EvaluationTime,
    emitted: BTreeSet<String>,
    signals: Vec<PolicyPlanningSignalEventData>,
    /// #486 ASLEEP-5 (register §1.524, ruling 4): the pairs with a dispatch history read for their
    /// lapsed occurrences, the calls of `clock_slot_live` and the reads of the planning-signal
    /// store, counted for the daemon's line of the cycle.
    pairs: u64,
    live_calls: u64,
    store_reads: Cell<u64>,
}

/// The clock-slot records of one evaluation, in the order they are to be appended: the
/// closure's deferrals, then the placement blocks, then the owed selections; these three read
/// only pairs whose trigger was true at this evaluation. Then (Workflow #372 K4) the expired
/// and superseded occurrences of every pair in `facts.tasks` with a dispatch history. #486
/// ASLEEP-5: with what the preview read (its time is the caller's to set). LATENCY-B: it asks the
/// store nothing about an id in `recorded`, the ids the host knows written, and leaves there the
/// ids it found written; a preview that fails leaves it as it was.
#[allow(clippy::too_many_arguments)]
pub(super) fn preview(
    store: &CatalogStore,
    recorded: &mut BTreeSet<String>,
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
    readings: &GivenPoolReadings,
    evaluation: &PolicyEvaluation,
    pending_dispatch_intents: &[DispatchIntent],
    in_flight: &BTreeSet<(&str, &str)>,
    deferrals: Deferrals,
    time: EvaluationTime,
) -> RuntimeHostResult<(Vec<PolicyPlanningSignalEventData>, ClockSlotPreviewCost)> {
    let mut preview = Preview {
        store,
        recorded,
        found: RefCell::default(),
        catalog,
        facts,
        resources,
        readings,
        tasks: &facts.tasks,
        instances: &facts.instances,
        in_flight,
        time,
        emitted: BTreeSet::new(),
        signals: Vec::new(),
        pairs: 0,
        live_calls: 0,
        store_reads: Cell::new(0),
    };
    for ((task_id, alias), deferral) in deferrals.captured.into_inner() {
        // Workflow #411 B15 R4: a remedy hold that the evaluation turned into its round's stop
        // once the allocation was known (every provider met a persistent gate) is traced as the
        // stop.
        let (code, class) = if deferral.code == PolicyCode::PolicyRemedyWaiting.code() {
            evaluation
                .decisions
                .iter()
                .find(|decision| {
                    decision.task_id == task_id
                        && decision.instance_id.as_deref() == Some(alias.as_str())
                })
                .and_then(|decision| decision.reasons.last())
                .and_then(|reason| remedy_gate(&reason.outcome))
                .unwrap_or((deferral.code, deferral.class))
        } else {
            (deferral.code, deferral.class)
        };
        let gate = Gate {
            code,
            class,
            budget_dimension: deferral.budget_dimension,
            next_eligible_unix_ms: deferral.next_wake_unix_ms,
        };
        preview.stopped(&task_id, &alias, gate)?;
    }
    for decision in &evaluation.decisions {
        if decision.state != SchedulingDecisionState::Blocked
            || decision.eligibility != EligibilityState::True
        {
            continue;
        }
        let (Some(alias), Some(reason)) =
            (decision.instance_id.as_deref(), decision.reasons.last())
        else {
            continue;
        };
        let Some((code, class)) = placement_gate(&reason.outcome) else {
            continue;
        };
        let gate = Gate {
            code,
            class,
            budget_dimension: None,
            next_eligible_unix_ms: None,
        };
        preview.stopped(&decision.task_id, alias, gate)?;
    }
    for intent in pending_dispatch_intents {
        preview.owed(&intent.task_id, &intent.instance_id)?;
    }
    for state in facts
        .tasks
        .iter()
        .filter(|state| state.last_dispatched_unix_ms.is_some())
    {
        preview.pairs = preview.pairs.saturating_add(1);
        preview.lapsed(state)?;
    }
    let cost = ClockSlotPreviewCost {
        micros: 0,
        pairs: preview.pairs,
        live_calls: preview.live_calls,
        store_reads: preview.store_reads.get(),
    };
    let Preview { signals, found, .. } = preview;
    *recorded = found.into_inner();
    Ok((signals, cost))
}

impl<'a> Preview<'a> {
    fn state(&self, task_id: &str, alias: &str) -> Option<&TaskRuntimeSnapshot> {
        self.tasks
            .iter()
            .find(|state| state.task_id == task_id && state.instance_id == alias)
    }

    /// Whether the instance has an activity profile, and the window open at the evaluation
    /// time. The profile is the evaluator's rule, the one an intent pins.
    fn window(&self, alias: &str) -> RuntimeHostResult<(bool, Option<ActivityWindowOccurrence>)> {
        let profile = self
            .instances
            .iter()
            .find(|instance| instance.instance_id == alias)
            .and_then(|instance| {
                matching_activity_profile(&self.catalog.catalog().activity.profiles, instance)
            });
        let Some(profile) = profile else {
            return Ok((false, None));
        };
        Ok((true, activity_window_at(profile, self.time.unix_ms)?))
    }

    /// The catalog's task `task_id`.
    fn task(&self, task_id: &str) -> Option<&'a TaskSpec> {
        self.catalog
            .catalog()
            .tasks
            .tasks
            .iter()
            .find(|task| task.id == task_id)
    }

    /// The pair's due occurrence and next occurrence, when a counted clock has one due.
    fn slot(
        &self,
        task_id: &str,
        state: Option<&TaskRuntimeSnapshot>,
    ) -> RuntimeHostResult<Option<(u64, Option<u64>)>> {
        let Some(task) = self.task(task_id) else {
            return Ok(None);
        };
        Ok(clock_slot_view(task, state, self.time)?.and_then(|view| {
            view.due_occurrence
                .map(|occurrence| (occurrence, view.next_occurrence))
        }))
    }

    /// Whether a record with this id exists: written by this cycle, known written before it
    /// (LATENCY-B), or in the projection. Only an id found is kept: one the projection does not hold
    /// may be written before the next preview, which asks again.
    fn known(&self, signal_id: &str) -> RuntimeHostResult<bool> {
        if self.emitted.contains(signal_id) || self.found.borrow().contains(signal_id) {
            return Ok(true);
        }
        if !self.recorded.contains(signal_id) {
            // #486 ASLEEP-5: each read of the store counted for the daemon's line of the cycle.
            self.store_reads
                .set(self.store_reads.get().saturating_add(1));
            if self.store.load_planning_signal(signal_id)?.is_none() {
                return Ok(false);
            }
        }
        self.found.borrow_mut().insert(signal_id.to_owned());
        Ok(true)
    }

    /// Workflow #372 K5: whether a `kind` record of the occurrence exists for the pair under any
    /// id of the task's accounting group (the task, then the ids it continues).
    fn known_for_group(
        &self,
        kind: SlotRecord,
        task_id: &str,
        alias: &str,
        occurrence: u64,
    ) -> RuntimeHostResult<bool> {
        for id in self.catalog.accounting_ids(task_id) {
            if self.known(&signal_id(kind, id, alias, occurrence))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn emit(&mut self, kind: SlotRecord, task_id: &str, alias: &str, values: &SlotValues) {
        let signal = clock_slot_signal(kind, task_id, alias, values, self.time.unix_ms);
        self.emitted.insert(signal.signal_id.clone());
        self.signals.push(signal);
    }

    /// A due slot stopped by a gate: refused or deferred, once per (pair, occurrence).
    fn stopped(&mut self, task_id: &str, alias: &str, gate: Gate) -> RuntimeHostResult<()> {
        if self.in_flight.contains(&(task_id, alias)) {
            return Ok(());
        }
        let (has_profile, window) = self.window(alias)?;
        // A queue wait is traced only once it outlasted the pair's activity window.
        if gate.class == GateClass::QueueWait && window.is_some() {
            return Ok(());
        }
        let state = self.state(task_id, alias);
        // A pair with no dispatch is traced only while its window is open, or with no profile;
        // its first slot is covered by the owed record of its first run.
        let dispatched = state.is_some_and(|state| state.last_dispatched_unix_ms.is_some());
        if !dispatched && has_profile && window.is_none() {
            return Ok(());
        }
        let Some((occurrence, next_occurrence)) = self.slot(task_id, state)? else {
            return Ok(());
        };
        let kind = match gate.class {
            GateClass::Persistent => SlotRecord::Refused,
            GateClass::Control | GateClass::QueueWait => SlotRecord::Deferred,
        };
        if self.known_for_group(kind, task_id, alias, occurrence)? {
            return Ok(());
        }
        // A refusal stops later deferrals of the same occurrence; a deferral stops only a later
        // refusal because the window closed, which is its consequence.
        let blocking = match kind {
            SlotRecord::Deferred => Some(SlotRecord::Refused),
            SlotRecord::Refused if gate.code == HostCode::PolicyActivityWindowClosed.code() => {
                Some(SlotRecord::Deferred)
            }
            SlotRecord::Refused
            | SlotRecord::Owed
            | SlotRecord::Expired
            | SlotRecord::Superseded => None,
        };
        if let Some(blocking) = blocking
            && self.known_for_group(blocking, task_id, alias, occurrence)?
        {
            return Ok(());
        }
        let values = SlotValues {
            gate_code: Some(gate.code),
            budget_dimension: gate.budget_dimension,
            occurrence_unix_ms: occurrence,
            window_end_unix_ms: window.map(|window| window.until_unix_ms),
            next_eligible_unix_ms: gate.next_eligible_unix_ms,
            next_occurrence_unix_ms: next_occurrence,
            ..SlotValues::default()
        };
        self.emit(kind, task_id, alias, &values);
        Ok(())
    }

    /// A selection that serves an occurrence from before the window it is selected in.
    fn owed(&mut self, task_id: &str, alias: &str) -> RuntimeHostResult<()> {
        if self.in_flight.contains(&(task_id, alias)) {
            return Ok(());
        }
        let (_, Some(window)) = self.window(alias)? else {
            return Ok(());
        };
        let state = self.state(task_id, alias);
        let Some((occurrence, next_occurrence)) = self.slot(task_id, state)? else {
            return Ok(());
        };
        if occurrence >= window.from_unix_ms
            || self.known_for_group(SlotRecord::Owed, task_id, alias, occurrence)?
        {
            return Ok(());
        }
        let values = SlotValues {
            occurrence_unix_ms: occurrence,
            window_start_unix_ms: Some(window.from_unix_ms),
            next_occurrence_unix_ms: next_occurrence,
            first_run: state.is_none_or(|state| state.last_dispatched_unix_ms.is_none()),
            ..SlotValues::default()
        };
        self.emit(SlotRecord::Owed, task_id, alias, &values);
        Ok(())
    }

    /// Workflow #372 K4: the occurrences of a pair with a dispatch history that expired under
    /// their clock's `missed` rule or were superseded, each once. A pair with a dispatch in
    /// flight has served nothing yet and gets none. A superseded occurrence that a refused,
    /// deferred or expired record names already has its trace; an expired one is written even
    /// after a refusal or deferral. The pair's liveness is read only for an occurrence not yet
    /// recorded, once per pair, and a pair that is not live gets no record.
    fn lapsed(&mut self, state: &TaskRuntimeSnapshot) -> RuntimeHostResult<()> {
        let (task_id, alias) = (state.task_id.as_str(), state.instance_id.as_str());
        if self.in_flight.contains(&(task_id, alias)) {
            return Ok(());
        }
        let Some(task) = self.task(task_id) else {
            return Ok(());
        };
        let mut live = None;
        for lapse in clock_slot_lapses(task, Some(state), self.time)? {
            let occurrence = lapse.occurrence_unix_ms;
            let (kind, grace_ms) = match lapse.kind {
                ClockSlotLapseKind::Expired { grace_ms } => (SlotRecord::Expired, Some(grace_ms)),
                ClockSlotLapseKind::Superseded => (SlotRecord::Superseded, None),
            };
            if self.known_for_group(kind, task_id, alias, occurrence)? {
                continue;
            }
            if kind == SlotRecord::Superseded && self.traced(task_id, alias, occurrence)? {
                continue;
            }
            let is_live = match live {
                Some(is_live) => is_live,
                None => {
                    self.live_calls = self.live_calls.saturating_add(1);
                    let is_live = clock_slot_live(
                        self.catalog,
                        task,
                        alias,
                        self.facts,
                        self.resources,
                        self.readings,
                        self.time,
                    )?;
                    live = Some(is_live);
                    is_live
                }
            };
            if !is_live {
                return Ok(());
            }
            let values = SlotValues {
                occurrence_unix_ms: occurrence,
                grace_ms,
                next_occurrence_unix_ms: lapse.next_occurrence_unix_ms,
                ..SlotValues::default()
            };
            self.emit(kind, task_id, alias, &values);
        }
        Ok(())
    }

    /// Whether a refused, deferred or expired record of the pair's occurrence exists (Workflow
    /// #372 K5: under any id of the task's accounting group).
    fn traced(&self, task_id: &str, alias: &str, occurrence: u64) -> RuntimeHostResult<bool> {
        for kind in [
            SlotRecord::Refused,
            SlotRecord::Deferred,
            SlotRecord::Expired,
        ] {
            if self.known_for_group(kind, task_id, alias, occurrence)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
