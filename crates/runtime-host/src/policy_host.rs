// SPDX-License-Identifier: AGPL-3.0-only

//! Runtime-owned catalog generations and replayable policy admission state.

// Workflow #386 SR-4a2: the policy side of blackouts (positions 4 and 7, the day boundary, the
// random delay's cut and the admission re-check).
mod blackout;
pub(crate) use blackout::{
    BlackoutContext, BlackoutGate, evaluation_deadline_ms, policy_blackout_entry,
};
// Since 0.12.205: the generation the Runtime uses, read beside it (`actingd suspended`).
mod catalog_in_use;
pub(crate) use catalog_in_use::read_catalog_in_use;
mod catalog_preview;
pub(crate) mod clock_slot;
#[cfg(test)]
pub(crate) use catalog_preview::PREVIEW_BETWEEN_READS_FOR_TEST;
pub use catalog_preview::{
    CatalogPreview, CatalogPreviewPhases, CatalogPreviewRequest, preview_policy_catalog_transition,
};
mod catalog_transaction;
// Workflow #438 HELD-1 (register §1.322 HELD-R5 to HELD-R7): the held records and their ends.
pub(crate) mod held;
pub(crate) use catalog_transaction::catalog_ledger_error;
mod planning_transaction;
// Workflow #386 SR-2b-2: owed reruns are promoted, gated by the pacing stage, and expire.
mod rerun;
use crate::codes::HostLocation;
use actingcommand_contract::codes::{ContractLocation, SharedCode};
use actingcommand_contract::outcome::{Code, Location, Outcome, VocabularyToken};
use planning_transaction::planning_state_error;
pub(crate) use planning_transaction::planning_transaction_error;
pub(crate) use rerun::RerunContext;

use crate::catalog_plan::CatalogLineage;
use crate::codes::HostCode;
use crate::codes::SchedulingRuleHostCode;
use crate::policy_control::{
    ConditionDecision, ConditionRule, PolicyControlState, PolicyExecutionInput,
    PolicyExecutionTiming, PolicyValueRecord, active_activity_window, is_availability_denial,
};
use crate::recovery_read::{RECOVERY_PAGE_EVENTS, read_event_types, read_event_types_after};
use crate::resource_booking::KeyChange;
use crate::suspension_lift::SuspensionLiftView;
use crate::tagged_state::TaggedStart;
use crate::{
    InstanceArbitrationRank, PerformanceControlWorkload, ProcedureManifest, RuntimeHostError,
    RuntimeHostResult,
};
use actingcommand_contract::{
    CatalogPayload, CorrelationId, EventPayload, EventQuery, EventType, InstanceId,
    IssuedCorrelationId, IssuedRunId, IssuedTaskId, LeaseId, LeaseToken, OwnerEpoch,
    PerformanceContext, PolicyAdmissionRecord, PolicyConditionSettlement,
    PolicyDetectionBudgetRecord, PolicyDispatchEventData, PolicyExecutionEventData,
    PolicyExecutionOutcome, PolicyFailureDisposition, PolicyJournalDispatchRecord, PolicyPayload,
    PolicyPlanningSignalEventData, PolicyPlanningSignalKind, PolicyRandomDelay, PolicyReasonRecord,
    ProjectDecisionPageRequest, RequestId, RunId, RuntimeErrorCode, RuntimeRequest, TaskId,
};
use actingcommand_ledger::{GlobalLedger, LedgerIndexRole, PersistedEvent};
use actingcommand_policy::{
    ActivityProfile, CandidateEligibility, CappedMemory, CappedStateProblem, CatalogDocumentSource,
    CatalogSources, CompiledCatalog, CompletedActivityWindow, DecisionReason, DecisionReasonChain,
    DetectionSuggestion, DispatchIntent, DispatchPrerequisites, EligibilityState, EvaluationFacts,
    EvaluationResources, EvaluationTime, FACT_REFRESH_TASK_ID, FactRefreshInputs,
    FactRefreshReader, InstanceSnapshot, KeptEpisode, MAX_EVALUATION_INSTANCES,
    MAX_TASK_FAILURE_STREAK, MAX_TASK_LAST_DURATION_MS, NoProgressMemory, OutcomeKeyReference,
    PolicyEvaluation, REMEDY_JOURNAL_MAX_RUNS, RemedyInputs, RemedyJournal, RemedyPlan, RemedyRun,
    RemedySettlement, RunSlots, SchedulingDecisionState, ScopeSelector, TaskDecision,
    TaskRuntimeSnapshot, TaskTerminalState, activity_window_at, compile_catalog,
    evaluate_with_goal_needs, instance_valued_pool_ids, plan_remedies,
};
use actingcommand_runtime_state::{PlanningQuotaUsage as DetectionQuotaUsage, RuntimeStateStore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const CATALOG_STATE_SCHEMA: &str = "actingcommand.catalog-state.v1";
const LEGACY_CATALOG_POINTER_SCHEMA: &str = "actingcommand.catalog-pointer-file.v1";
const ACTIVE_POINTER_FILE: &str = "active.json";
const ACTIVE_POINTER_STATE_KEY: &str = "policy.catalog.active";
// Workflow #453 S5b fix round 1: the layout of the catalog store is the contract crate's, which the
// rescue module's check after a placement reads by too.
const GENERATIONS_DIR: &str = actingcommand_contract::CATALOG_GENERATIONS_DIRECTORY;
const MAX_POINTER_BYTES: usize = 16 * 1024;
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
// Published generations are immutable, so verified compiled catalogs are memoised by hash.
const MAX_CATALOG_MEMO_GENERATIONS: usize = 8;
/// ROUT-L RL-1b (frozen model v1.0 §3.3): a composed generation's directory holds each game's
/// `schedule.json` as composed under `fragments/`, and the composition record.
const FRAGMENTS_DIR: &str = "fragments";
/// Workflow #477 CV-2 (register §1.508): a composed generation's directory of the
/// `pack-catalog.json` each switched `schedule.json` (one that names `catalog_business`) was
/// composed with, `<game>.json`, so that its game keeps its last good rules with them.
const FRAGMENT_CATALOGS_DIR: &str = "fragment-catalogs";
const COMPOSITION_RECORD_FILE: &str = actingcommand_contract::STANDARD_PACK_COMPOSITION_RECORD_FILE;
const DEFAULT_DEBOUNCE_MS: u64 = 250;
const DEFAULT_COOLDOWN_MS: u64 = 1_000;
const DEFAULT_RECONCILIATION_INTERVAL_MS: u64 = 60_000;
const DEFAULT_CLOCK_JUMP_THRESHOLD_MS: u64 = 5_000;
// One evaluation can reference at most one current activity window per bounded instance.
const MAX_DETECTION_QUOTA_CACHE_WINDOWS: usize = MAX_EVALUATION_INSTANCES;
static NEXT_TEMPORARY_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogGeneration {
    schema_version: String,
    catalog_id: String,
    catalog_version: u64,
    catalog_hash: String,
    sources: Vec<CatalogSourceRecord>,
}

impl CatalogGeneration {
    pub fn catalog_id(&self) -> &str {
        &self.catalog_id
    }

    pub const fn catalog_version(&self) -> u64 {
        self.catalog_version
    }

    pub fn catalog_hash(&self) -> &str {
        &self.catalog_hash
    }

    #[cfg(test)]
    pub(crate) fn for_plan_test(
        catalog_id: &str,
        catalog_version: u64,
        catalog_hash: &str,
    ) -> Self {
        Self {
            schema_version: CATALOG_STATE_SCHEMA.to_owned(),
            catalog_id: catalog_id.to_owned(),
            catalog_version,
            catalog_hash: catalog_hash.to_owned(),
            sources: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogSourceRecord {
    kind: String,
    source_uri: String,
    sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogPointer {
    schema_version: String,
    generation: CatalogGeneration,
}

#[derive(Debug, Clone)]
pub struct PolicyCadence {
    pub debounce_ms: u64,
    pub cooldown_ms: u64,
    pub reconciliation_interval_ms: u64,
    pub clock_jump_threshold_ms: u64,
}

impl Default for PolicyCadence {
    fn default() -> Self {
        Self {
            debounce_ms: DEFAULT_DEBOUNCE_MS,
            cooldown_ms: DEFAULT_COOLDOWN_MS,
            reconciliation_interval_ms: DEFAULT_RECONCILIATION_INTERVAL_MS,
            clock_jump_threshold_ms: DEFAULT_CLOCK_JUMP_THRESHOLD_MS,
        }
    }
}

impl PolicyCadence {
    pub(crate) fn validate(&self) -> RuntimeHostResult<()> {
        if self.debounce_ms == 0
            || self.cooldown_ms < self.debounce_ms
            || self.reconciliation_interval_ms < self.cooldown_ms
            || self.clock_jump_threshold_ms == 0
        {
            return Err(fatal(
                HostCode::InvalidPolicyCadence,
                HostLocation::InitializePolicyRuntime,
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyTrigger {
    FactsChanged,
    ResourcesChanged,
    CatalogChanged,
    Reconciliation,
    Recovery,
    /// The policy driver looked at the clock: a time it waited for came, or (`jumped`) the wall
    /// clock disagreed with the monotonic clock by more than `clock_jump_threshold_ms`, or went
    /// backwards. #503 CYC-1 (register §1.526, ruling 3): the driver judges the jump with both
    /// clocks and the cadence reads its word; the time a cycle took is no jump.
    ClockObserved {
        jumped: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyRecomputeKind {
    Incremental,
    Full,
    Deferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyRecomputeReason {
    Event,
    StartupOrRecovery,
    CatalogActivation,
    ClockJump,
    Reconciliation,
    Debounce,
    Cooldown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyRecomputeDirective {
    pub kind: PolicyRecomputeKind,
    pub reason: PolicyRecomputeReason,
    pub eligible_at_unix_ms: u64,
}

/// Separates cadence requests from the current full scan without changing the pure evaluator API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyEvaluationExecution {
    FullCatalogScan,
}

/// Deterministic input cardinalities used to budget a policy evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyEvaluationCost {
    pub catalog_records: u64,
    pub catalog_tasks: u64,
    pub fact_records: u64,
    pub outcome_records: u64,
    pub task_state_records: u64,
    pub instance_records: u64,
    pub resource_records: u64,
    pub task_instance_pairs: u64,
    pub work_units: u64,
}

/// Runtime-side timing and cost evidence for one non-deferred policy evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyEvaluationMeasurement {
    pub sampled_at_monotonic_ms: u64,
    pub elapsed_micros: u64,
    pub requested_recompute: PolicyRecomputeKind,
    pub execution: PolicyEvaluationExecution,
    pub cost: PolicyEvaluationCost,
    /// #486 ASLEEP-5 (register §1.524, ruling 4): the cycle's number, as the fact refresh's
    /// recorder counts evaluated cycles (`cycle_seq`); the host sets it once the recorder observed
    /// the cycle.
    pub cycle_seq: u64,
    /// #486 ASLEEP-5: the projection of the cycle's inputs, the finished runs' outcomes among
    /// them, in microseconds.
    pub projection_micros: u64,
    /// #486 ASLEEP-5: the clock slots' preview.
    pub clock_slots: ClockSlotPreviewCost,
    /// #486 ASLEEP-5: the observation of the holds for the held records (`held.observe`), in
    /// microseconds.
    pub held_observe_micros: u64,
    /// #486 ASLEEP-5: from the start of the host's cycle to the end of its capped record, in
    /// microseconds; the daemon's line counts what follows it up to the cycle's end.
    pub until_capped_micros: u64,
    /// #503 CYC-1 (register §1.526, ruling 1): every other stretch of that time, so that with the
    /// projection, the evaluation, the clock slots' preview and the held observation they cover
    /// it; what none of them covers is the daemon line's `unattributed_ms`.
    pub stretches: PolicyCycleStretches,
}

/// #503 CYC-1 (register §1.526, ruling 1; `contracts/scheduling/README.md`, "The policy driver's
/// clock and the line of a cycle"): the stretches of the host's cycle beside the four the
/// measurement names itself, in microseconds on the cycle's lap clock (`lap_instant`), each
/// from the end of the stretch before it, in the cycle's order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PolicyCycleStretches {
    /// From the cycle's start to its first gate: the idle action's instances, the scheduler
    /// workbench's check and its tables (a reconciliation's pending settlements first).
    pub before_gates_micros: u64,
    /// The waits to take the detection write gate, the procedure manifest, the outcome gate, the
    /// policy lock the outcome keys are read under and the fact write gate.
    pub gates_wait_micros: u64,
    /// The work done under those gates, the projection apart: the manifest's copy, the entry
    /// blocks, the eligibility and queue-wait verdicts, the outcome keys, the clock sample and the
    /// dispatches the projection counted.
    pub gates_held_micros: u64,
    /// LAT-A: how many completed runs the projection read from the ledger to confirm them, counted
    /// where they are read: one per pair whose latest completed run or its outcome in memory is
    /// not the one confirmed before.
    pub projection_outcome_reads: u64,
    /// LAT-A: what those reads took (each run's outcome and its admission request), a part of the
    /// measurement's `projection_micros` and no stretch of its own.
    pub projection_outcome_reads_micros: u64,
    /// From the gates' release to the wait for the evaluation's policy lock: the left-out lists,
    /// the run limits and the resource overlay, the pauses and fences, the asleep instances, the
    /// queues, device groups and switch cooldowns, the lift view and the configuration in effect.
    pub cycle_inputs_micros: u64,
    /// The wait to take the policy lock the evaluation runs under.
    pub policy_lock_wait_micros: u64,
    /// Under that lock, up to the evaluation proper: the outcome keys' validation, the blackouts,
    /// the handed runs, and the evaluation's own inputs (the remedy table and plan, the fact
    /// refresh's readers, the variable plan, the run slots, the owed reruns, the no-progress
    /// observation).
    pub evaluation_setup_micros: u64,
    /// #503 CYC-2 (register §1.528, ruling 1): that stretch call by call, with the waits for the
    /// catalog store's memo and its reads of a generation's files apart from the calls that made
    /// them; `evaluation_setup_micros` still covers the whole stretch.
    pub evaluation_setup_calls: SetupCallTimes,
    /// From the evaluation's end through the no-progress guards' capture of the new intents.
    pub no_progress_micros: u64,
    /// The detection planning signals' preview.
    pub detection_preview_micros: u64,
    /// That preview's reads of the planning-signal store, its quota windows' among them.
    pub detection_preview_store_reads: u64,
    /// From the clock slots' preview to the held observation: the eligibility ages, the queue
    /// waits, the random delays, the not-run explanation and the idle plan's inputs.
    pub explanation_micros: u64,
    /// From the held observation through the evaluation's last bookkeeping and, under the policy
    /// lock still, the reads that follow it.
    pub after_held_micros: u64,
    /// The capped record (`keep_capped_episodes`).
    pub capped_record_micros: u64,
}

/// #503 CYC-2 (register §1.528, ruling 1; `contracts/scheduling/README.md`, "The policy driver's
/// clock and the line of a cycle"): each call of the evaluation's setup (`evaluation_setup_ms`), in
/// the cycle's order, and the two waits a call of it can make that are timed apart from the call:
/// for the lock of the catalog store's memo of compiled generations, and for a generation read
/// from the catalog store's files when the memo does not hold it. The words are the daemon line's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SetupCall {
    /// The outcome keys' validation against the projection's.
    OutcomeKeys,
    /// The instances a blackout covers.
    Blackouts,
    /// The pairs whose latest dispatch handed its run a cap (#455 RR3c and RR3d: and every dispatch
    /// handed a goal's gap), given to the evaluation; since #455 RR3c the list is read with the
    /// needs, under the gates.
    HandedRuns,
    /// The cadence's judgement of the trigger.
    Cadence,
    /// The instances waiting for a client update, and the remedy table when it is due.
    RemedyTable,
    /// The catalog in effect and the evaluation's cost.
    EvaluationCost,
    /// The random delays no longer kept.
    RandomDelays,
    /// The pairs rerun at once.
    ImmediateRetries,
    /// The fact refresh's readers and holds.
    FactRefreshInputs,
    /// The remedy journal and plan.
    RemedyPlan,
    /// The variable values and the plan's parameters.
    VariablePlan,
    /// The dispatches admitted or running.
    RunSlots,
    /// The owed reruns.
    RerunPlan,
    /// The holds of the instances (update, entry block, switch cooldown, asleep).
    InstanceHolds,
    /// The pack schedules.
    PackSchedule,
    /// The no-progress observation and the capped episodes taken out.
    NoProgress,
    /// The waits for the lock of the catalog store's memo, apart from the call that waited.
    CatalogMemoWait,
    /// The reads of a generation from the catalog store's files, apart from the call that read.
    CatalogReads,
}

/// #503 CYC-2: how many [`SetupCall`]s there are.
const SETUP_CALL_COUNT: usize = 18;

/// #503 CYC-2 (ruling 1): how many of the slowest calls the daemon's line names.
const SLOWEST_SETUP_CALLS: usize = 3;

impl SetupCall {
    /// Every call, in the cycle's order, the two waits last.
    pub const ALL: [Self; SETUP_CALL_COUNT] = [
        Self::OutcomeKeys,
        Self::Blackouts,
        Self::HandedRuns,
        Self::Cadence,
        Self::RemedyTable,
        Self::EvaluationCost,
        Self::RandomDelays,
        Self::ImmediateRetries,
        Self::FactRefreshInputs,
        Self::RemedyPlan,
        Self::VariablePlan,
        Self::RunSlots,
        Self::RerunPlan,
        Self::InstanceHolds,
        Self::PackSchedule,
        Self::NoProgress,
        Self::CatalogMemoWait,
        Self::CatalogReads,
    ];

    /// The call's word on the daemon's line.
    pub const fn word(self) -> &'static str {
        match self {
            Self::OutcomeKeys => "outcome_keys",
            Self::Blackouts => "blackouts",
            Self::HandedRuns => "handed_runs",
            Self::Cadence => "cadence",
            Self::RemedyTable => "remedy_table",
            Self::EvaluationCost => "evaluation_cost",
            Self::RandomDelays => "random_delays",
            Self::ImmediateRetries => "immediate_retries",
            Self::FactRefreshInputs => "fact_refresh_inputs",
            Self::RemedyPlan => "remedy_plan",
            Self::VariablePlan => "variable_plan",
            Self::RunSlots => "run_slots",
            Self::RerunPlan => "rerun_plan",
            Self::InstanceHolds => "instance_holds",
            Self::PackSchedule => "pack_schedule",
            Self::NoProgress => "no_progress",
            Self::CatalogMemoWait => "catalog_memo_wait",
            Self::CatalogReads => "catalog_reads",
        }
    }
}

/// #503 CYC-2 (ruling 1): the microseconds of each [`SetupCall`] of one cycle, or the sums of
/// several.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SetupCallTimes {
    micros: [u64; SETUP_CALL_COUNT],
}

impl SetupCallTimes {
    /// Adds `micros` to `call`'s time.
    pub fn add(&mut self, call: SetupCall, micros: u64) {
        let time = &mut self.micros[call as usize];
        *time = time.saturating_add(micros);
    }

    /// The time of `call`, in microseconds.
    pub const fn micros(&self, call: SetupCall) -> u64 {
        self.micros[call as usize]
    }

    /// Adds every call's time of `other`.
    pub fn add_all(&mut self, other: &Self) {
        for call in SetupCall::ALL {
            self.add(call, other.micros(call));
        }
    }

    /// The three slowest calls with their times, the slowest first, of the ones that took any
    /// time; of two that took as long, the earlier in the cycle's order first.
    pub fn slowest(&self) -> Vec<(SetupCall, u64)> {
        let mut timed = SetupCall::ALL
            .into_iter()
            .map(|call| (call, self.micros(call)))
            .filter(|(_, micros)| *micros > 0)
            .collect::<Vec<_>>();
        timed.sort_by_key(|(_, micros)| std::cmp::Reverse(*micros));
        timed.truncate(SLOWEST_SETUP_CALLS);
        timed
    }
}

/// #503 CYC-2 (ruling 1): what the catalog store's memo waits and generation reads took since the
/// store was opened, in microseconds on the lap clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CatalogCosts {
    memo_wait_micros: u64,
    read_micros: u64,
}

/// #503 CYC-2 (ruling 1): times the calls of the evaluation's setup on the cycle's lap clock, each
/// from the end of the one before; what the catalog store's memo waits and generation reads took
/// meanwhile is counted apart from the call.
pub(crate) struct SetupTimer {
    lapped: Instant,
    costs: CatalogCosts,
    times: SetupCallTimes,
}

impl SetupTimer {
    /// A timer whose first call starts now, the catalog store having taken `costs` so far.
    pub(crate) fn start(costs: CatalogCosts) -> Self {
        Self {
            lapped: lap_instant(),
            costs,
            times: SetupCallTimes::default(),
        }
    }

    /// `call` ends now, the catalog store having taken `costs` so far. Tests: the delay planned
    /// for the call is taken first.
    pub(crate) fn lap(&mut self, call: SetupCall, costs: CatalogCosts) {
        #[cfg(test)]
        delay_cycle_stretch_for_test(CycleStretch::SetupCall(call));
        let now = lap_instant();
        let waited = costs
            .memo_wait_micros
            .saturating_sub(self.costs.memo_wait_micros);
        let read = costs.read_micros.saturating_sub(self.costs.read_micros);
        self.times.add(SetupCall::CatalogMemoWait, waited);
        self.times.add(SetupCall::CatalogReads, read);
        self.times.add(
            call,
            micros_between(self.lapped, now)
                .saturating_sub(waited)
                .saturating_sub(read),
        );
        self.lapped = now;
        self.costs = costs;
    }

    /// The calls timed so far.
    pub(crate) const fn times(&self) -> SetupCallTimes {
        self.times
    }
}

/// #503 CYC-1 (register §1.526, ruling 1): the instant every stretch of a policy cycle is timed
/// by, the process's monotonic clock; in test builds plus what a test added to this thread's lap
/// clock ([`advance_lap_clock_for_test`]), so a gate test puts a delay into a stretch without a
/// sleep and without reading a clock.
pub(crate) fn lap_instant() -> Instant {
    Instant::now() + lap_clock_offset()
}

/// #503 CYC-1: what the lap clock is ahead of the monotonic clock: nothing outside test builds.
#[cfg(not(test))]
const fn lap_clock_offset() -> std::time::Duration {
    std::time::Duration::ZERO
}

/// #503 CYC-1, tests: what this thread's lap clock is ahead of the monotonic clock.
#[cfg(test)]
fn lap_clock_offset() -> std::time::Duration {
    LAP_CLOCK_OFFSET_FOR_TEST.with(std::cell::Cell::get)
}

/// #503 CYC-1: the microseconds from `from` to `to` on the lap clock; none when `to` is not
/// later, a time too long for the type as its largest value.
pub(crate) fn micros_between(from: Instant, to: Instant) -> u64 {
    u64::try_from(to.saturating_duration_since(from).as_micros()).unwrap_or(u64::MAX)
}

#[cfg(test)]
thread_local! {
    /// #503 CYC-1, tests: what this thread's lap clock is ahead of the monotonic clock.
    static LAP_CLOCK_OFFSET_FOR_TEST: std::cell::Cell<std::time::Duration> =
        const { std::cell::Cell::new(std::time::Duration::ZERO) };
    /// #503 CYC-1, tests: the delay each stretch of the next cycle on this thread takes, once.
    static CYCLE_STRETCH_DELAYS_FOR_TEST: std::cell::RefCell<
        BTreeMap<CycleStretch, std::time::Duration>,
    > = const { std::cell::RefCell::new(BTreeMap::new()) };
}

/// #503 CYC-1, tests: the stretches a test puts a delay into where no older hook stands.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CycleStretch {
    GatesWait,
    GatesHeld,
    PolicyLockWait,
    EvaluationSetup,
    NoProgress,
    DetectionPreview,
    Explanation,
    AfterHeld,
    CappedRecord,
    /// #503 CYC-2: one call of the evaluation's setup.
    SetupCall(SetupCall),
    /// #503 CYC-2: a wait for the lock of the catalog store's memo.
    CatalogMemoWait,
    /// #503 CYC-2: a read of a generation from the catalog store's files.
    CatalogRead,
}

/// #503 CYC-1, tests: moves this thread's lap clock forward by `delay`, as if that much time had
/// passed where it is called.
#[cfg(test)]
pub(crate) fn advance_lap_clock_for_test(delay: std::time::Duration) {
    LAP_CLOCK_OFFSET_FOR_TEST.with(|offset| offset.set(offset.get() + delay));
}

/// #503 CYC-1, tests: the next cycle on this thread takes `delay` in `stretch`.
#[cfg(test)]
pub(crate) fn plan_cycle_stretch_delay_for_test(stretch: CycleStretch, delay: std::time::Duration) {
    CYCLE_STRETCH_DELAYS_FOR_TEST.with_borrow_mut(|delays| {
        delays.insert(stretch, delay);
    });
}

/// #503 CYC-1, tests: the delay planned for `stretch`, taken once, on this thread's lap clock.
#[cfg(test)]
pub(crate) fn delay_cycle_stretch_for_test(stretch: CycleStretch) {
    if let Some(delay) =
        CYCLE_STRETCH_DELAYS_FOR_TEST.with_borrow_mut(|delays| delays.remove(&stretch))
    {
        advance_lap_clock_for_test(delay);
    }
}

/// #503 CYC-2, tests: the delay still planned for `stretch` on this thread, taken out; none when
/// the stretch took it.
#[cfg(test)]
pub(crate) fn take_cycle_stretch_delay_for_test(
    stretch: CycleStretch,
) -> Option<std::time::Duration> {
    CYCLE_STRETCH_DELAYS_FOR_TEST.with_borrow_mut(|delays| delays.remove(&stretch))
}

/// #486 ASLEEP-5 (register §1.524, ruling 4): what one evaluation's clock slots' preview cost: its
/// time in microseconds, the task pairs with a dispatch history it read for their lapsed
/// occurrences, its calls of `clock_slot_live`, and its reads of the planning-signal store.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClockSlotPreviewCost {
    pub micros: u64,
    pub pairs: u64,
    pub live_calls: u64,
    pub store_reads: u64,
}

/// #486 ASLEEP-5: the microseconds since `started`, for the daemon's line of a cycle; a time too
/// long for the type reads as its largest value. #503 CYC-1: on the lap clock.
pub(crate) fn micros_since(started: Instant) -> u64 {
    micros_between(started, lap_instant())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyCycle {
    pub directive: PolicyRecomputeDirective,
    pub evaluation: Option<PolicyEvaluation>,
    pub pending_dispatch_intents: Vec<DispatchIntent>,
    pub detection_planning_signals: Vec<PolicyPlanningSignalEventData>,
    /// Workflow #372 K2: the clock-slot records this cycle appends after its detection signals.
    pub clock_slot_signals: Vec<PolicyPlanningSignalEventData>,
    /// Workflow #438 HELD-1 (register §1.322 HELD-R6): the ends of reported holds, then the held
    /// records, this cycle appends after its clock-slot records. No decision reads them.
    pub task_held_signals: Vec<PolicyPlanningSignalEventData>,
    pub measurement: Option<PolicyEvaluationMeasurement>,
    /// Workflow #384 D2-S5 (D2 model §5.1 MP-3): the fact refresh recorder's transitions at this
    /// cycle's yield point, in memory only: actingd writes them as daemon lines, and no
    /// decision reads them. Empty for a deferred cycle.
    pub fact_refresh_transitions: Vec<crate::FactRefreshTransition>,
    /// #486 ASLEEP-5 (register §1.524, ruling 2; `contracts/scheduling/README.md`, "An asleep
    /// instance"): when the policy driver looks again, beside the evaluation's own wake, for the
    /// instances the cycle's idle check left asleep: the earliest time the idle plan of one of
    /// them holds its tasks back to, when it woke none of them for a task due; none while every
    /// such instance is being woken, its action is under way, or what holds it names no time.
    /// The task an asleep instance is woken for names no wake in the evaluation. Set by the host
    /// after the idle check of an evaluated cycle; none for any other cycle.
    pub idle_wake_unix_ms: Option<u64>,
}

pub(crate) struct PolicyEvaluationContext<'a> {
    pub(crate) procedure_manifest: &'a ProcedureManifest,
    pub(crate) time: EvaluationTime,
    pub(crate) seed: u64,
    pub(crate) trigger: PolicyTrigger,
    pub(crate) sampled_at_monotonic_ms: u64,
    /// Workflow #191 ps1, Workflow #429 R-7a2 (R-7a §2.6): the control gates of the instance
    /// alias as the cycle starts (its pauses and its #403 fence, in the one order); the first is
    /// position 1 of the closure (its 1a to 1d).
    pub(crate) control_gates: &'a dyn Fn(&str) -> actingcommand_contract::ControlGates,
    /// Workflow #369 W-1: what the instance's one queue shows as the cycle starts, if anything
    /// keeps a dispatch from it.
    pub(crate) instance_occupancy: &'a dyn Fn(&str) -> Option<InstanceOccupancy>,
    /// Since 0.12.198 (`scheduling-blackout.md`, "Order of the deferrals", position 2a;
    /// `capacity-admission.md`, "While the gate is closed"): whether the disk capacity gate is
    /// closed as the cycle starts; it holds every instance, after its control gates and its queue.
    pub(crate) capacity_closed: bool,
    /// Workflow #336 L6 (§12.7): the configuration a paused pair's suspension is lifted
    /// against, exactly as admission judges it.
    pub(crate) suspension_lift: &'a SuspensionLiftView<'a>,
    /// Workflow #386 SR-3: the task package suspensions, judged with the same lift checks.
    pub(crate) pack_admission: &'a crate::pack_admission::PackAdmission,
    /// Workflow #384 D2-S4: what the scheduler's fact refresh reads from the Runtime.
    pub(crate) fact_refresh: FactRefreshContext<'a>,
    /// Workflow #411 B15 R4: the remedy keys in effect as the cycle starts.
    pub(crate) remedy: &'a crate::remedy::RemedyContext,
    /// Workflow #405 D1: the random delay in effect for each instance of the snapshot, by alias,
    /// as the cycle starts.
    pub(crate) random_delay: &'a BTreeMap<String, actingcommand_runtime_config::RandomDelay>,
    /// Workflow #411 B41: the page each instance rests on as the cycle starts.
    pub(crate) chain_handover: &'a actingcommand_policy::ChainHandoverInputs,
    /// Workflow #386 SR-4a2: the blackout keys in effect as the cycle starts.
    pub(crate) blackout: &'a BlackoutContext,
    /// Workflow #386 SR-4a2 (position 4): the blackout covering each instance as the cycle
    /// starts, by alias ([`PolicyHost::blackout_holds`]).
    pub(crate) blackout_holds: &'a BTreeMap<String, actingcommand_policy::Blackout>,
    /// Workflow #386 SR-2b-2: the `scheduling.rerun` values and each instance's effective pacing
    /// stage as the cycle starts.
    pub(crate) rerun: RerunContext<'a>,
    /// Workflow #429 R-2 (A.1 契约 1): `performance.pacing.max_concurrent_runs` in effect as the
    /// cycle starts; `None` when the configuration does not carry the key, and the limit the host
    /// was started with holds ([`PolicyHost::set_max_concurrent_runs`]).
    pub(crate) max_concurrent_runs: Option<u16>,
    /// SS-4 (register §1.231): `scheduling.no_progress.enabled` in effect for each instance of the
    /// snapshot, by alias, as the cycle starts; an instance it does not name is off.
    pub(crate) no_progress_enabled: &'a BTreeMap<String, bool>,
    /// #428 SCHED-C1e (register §1.299 SC1-12): the lines each instance's
    /// `scheduling.pool_lines` in effect gives its pools as the cycle starts, by alias; an
    /// instance it does not name takes each pool's catalog lines.
    pub(crate) pool_lines: &'a actingcommand_policy::InstancePoolLines,
    /// Workflow #438 HELD-1 (register §1.322 HELD-R8): `scheduling.task_held.*` in effect for each
    /// instance of the snapshot, by alias, as the cycle starts; an instance it does not name writes
    /// no new held record. Read only after the evaluation, by the held records.
    pub(crate) task_held: &'a BTreeMap<String, actingcommand_runtime_config::TaskHeldConfig>,
    /// Workflow #437 MAPP-1 (`contracts/device-group.md`, "One pick per device per round"): the
    /// device each member of a device group of several runs on, by alias; an instance it does
    /// not name is a device of its own.
    pub(crate) device_groups: &'a actingcommand_policy::DeviceGroups,
    /// Workflow #437 ORD-1c (`contracts/scheduling/README.md`, "Order within one device"): the
    /// members of the devices of several that `device_groups` names, by alias, each with whether
    /// the host holds it in front; the evaluation's queue-wait verdicts are staged for them alone.
    /// Empty on a host without a device of several.
    pub(crate) device_queue: &'a DeviceQueue,
    /// Workflow #437 MAPP-1b (`contracts/device-group.md`, "One pick per device per round"):
    /// each member of a device group of several that another member keeps from its device as the
    /// cycle starts (its hold, its fence, or its holder), by alias; read after the member's own
    /// control gates and before its queue. An instance it does not name waits as before.
    pub(crate) device_group_holds: &'a BTreeMap<String, DeviceGroupHold>,
    /// Workflow #437 MAPP-2b (`contracts/device-group.md`, "The member's switch cooldown"): each
    /// member of a device group of several whose switch cooldown still runs as the cycle starts,
    /// by alias, with the Unix instant it ends; its candidates are held at position 2 with
    /// `dispatch_instance_cooldown` and `failure_code` `application_switch_failed`. Empty while no
    /// switch has failed.
    pub(crate) switch_cooldowns: &'a BTreeMap<String, u64>,
    /// IDLE-3 (#447, register §1.332): the policy's own dispatches as the cycle's inputs were
    /// read ([`PolicyHost::idle_dispatches_read`]), kept with the cycle's not-run explanation.
    pub(crate) dispatches_read: IdleDispatchRead,
    /// Workflow #463 V2 fix round 1 (register §1.382): with a composed standard pack, the
    /// variable table the scheduler workbench's last read of each game root judged over the
    /// whole root (`standard_pack_variables`), read from memory as the cycle starts; `None`
    /// without one, where the remedy table's is read.
    pub(crate) standard_pack_variables: Option<&'a actingcommand_policy::VariableTable>,
    /// Workflow #469 H1 (register §1.397): who withdrew the availability of each instance the
    /// cycle's inputs projected unavailable, by alias, as the host read it from the record its
    /// projection resolved; set on the evaluator's own `instance_unavailable` reasons before the
    /// not-run explanation reads them.
    pub(crate) availability_withdrawals: &'a AvailabilityWithdrawals,
    /// #486 ASLEEP-1 (register §1.497): the instances asleep as the cycle's inputs were projected,
    /// by alias (`HostShared::asleep_for_policy`): the evaluation judges each as if it were
    /// available and selects nothing on it (`InstanceHolds::mark_asleep`). #486 ASLEEP-2 (register
    /// §1.506): with them, the instances whose application their idle action closed or is closing,
    /// whose snapshot holds them available; the idle plan counts no candidate of such an instance
    /// due through the look ahead.
    pub(crate) asleep: &'a BTreeSet<String>,
    /// #486 ASLEEP-1 fix round 1 (register §1.497): the instances whose idle action in effect can
    /// stop their emulator (#486 ASLEEP-2, ruling 2: or close their application), by alias
    /// (`HostShared::idle_sleepers_for_policy`): their idle plan takes no wake from a decision a
    /// gate without a time holds. Only the plan reads it.
    pub(crate) idle_sleepers: &'a BTreeSet<String>,
    /// Workflow #526 rest plan (0.12.180, the coordinator's ruling of 12-20): the instances whose
    /// idle
    /// plan a rest is decided by (`HostShared::idle_resters_for_policy`: `return_home`, and every
    /// member of such a member's device of several). Their idle plan, as a sleeper's, takes no wake
    /// from a decision a gate without a time holds nor from one whose wake is only a regenerating
    /// pool's next projection step; the evaluation's `asleep` does not name them. Idle plan first
    /// slice (0.12.181, the coordinator's ruling of 12-20): the look ahead of #486 ASLEEP-3 and
    /// ASLEEP-4 names them beside `idle_sleepers`, for the idle plan alone; nothing else reads it.
    pub(crate) idle_resters: &'a BTreeSet<String>,
    /// Workflow #490 ENTRY-A (`scheduling-blackout.md`, "Order of the deferrals", position 4b):
    /// each instance a scheduled run's failure at its entry blocked, by alias, as the host held them
    /// when the cycle's inputs were read; every candidate of such an instance waits.
    pub(crate) entry_blocked: &'a crate::entry_block::EntryBlockGates,
    /// #503 PACE (`scheduling-blackout.md`, "Order of the deferrals", position 4b, after the
    /// entry's pairs): each pair whose scheduled runs keep failing, by alias and catalog task, as
    /// the host held them when the cycle's inputs were read; such a pair waits or is set aside.
    pub(crate) failure_paced: &'a crate::failure_pacing::FailurePacingGates,
    /// MAINT-HOLD (`scheduling-blackout.md`, "Order of the deferrals", after the person's wait):
    /// `scheduling.unavailable_probe` in effect as the cycle starts, whose interval for an
    /// instance's `health.application.maintenance` count tells how long it waits from that fact's
    /// observation.
    pub(crate) maintenance_probe: actingcommand_runtime_config::UnavailableProbeConfig,
    /// External runners R3 (`scheduling-blackout.md`, "Order of the deferrals", position 5b): the
    /// external runners in effect as the cycle starts, each with the application it is attached to;
    /// a task whose package needs a kind none of its application's is of waits.
    pub(crate) external_runners: &'a actingcommand_runtime_config::ExternalRunners,
}

/// Workflow #469 H1 (register §1.397; the design's place 3): who withdrew an application's
/// availability, the word `availability_source` of `instance_unavailable`, with the handset's
/// `device_link_state` beside `device_link` and its `device_hold` beside `device_state` when the
/// record names one the vocabulary knows, and (since 0.12.200) its `failure_code` beside
/// `emulator_unresolved`, the code the start refused the instance's entry with. The host reads it
/// from the active `session.instance.available` record the projection resolved; it changes no
/// decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AvailabilityWithdrawal {
    pub(crate) source: crate::codes::AvailabilitySource,
    pub(crate) device_link_state: Option<actingcommand_contract::DeviceLinkState>,
    pub(crate) device_hold: Option<crate::codes::DeviceHold>,
    pub(crate) failure_code: Option<actingcommand_contract::outcome::Code>,
}

impl AvailabilityWithdrawal {
    /// `outcome` with the withdrawal's words added to its values.
    fn words_on(self, outcome: Outcome) -> Outcome {
        let outcome = outcome.availability_source(self.source);
        let outcome = match self.device_link_state {
            Some(state) => outcome.device_link_state(state),
            None => outcome,
        };
        let outcome = match self.device_hold {
            Some(hold) => outcome.device_hold(hold),
            None => outcome,
        };
        match self.failure_code {
            Some(code) => outcome.failure_code(code),
            None => outcome,
        }
    }
}

/// Workflow #469 H1: per instance alias the projection found unavailable, who withdrew it.
pub(crate) type AvailabilityWithdrawals = BTreeMap<String, AvailabilityWithdrawal>;

/// Workflow #469 H1 (register §1.397): sets each withdrawal's words on the `instance_unavailable`
/// reasons of its instance's decisions, the evaluator's own reasons, values only: no reason is
/// added or removed, no detail text and no other value changes, and nothing reads them to decide.
fn set_availability_words(
    evaluation: &mut PolicyEvaluation,
    withdrawals: &AvailabilityWithdrawals,
) {
    if withdrawals.is_empty() {
        return;
    }
    for decision in &mut evaluation.decisions {
        let Some(withdrawal) = decision
            .instance_id
            .as_deref()
            .and_then(|alias| withdrawals.get(alias))
        else {
            continue;
        };
        for reason in &mut decision.reasons {
            if reason
                .outcome
                .is(actingcommand_policy::PolicyCode::InstanceUnavailable)
            {
                reason.outcome = withdrawal.words_on(reason.outcome.clone());
            }
        }
    }
}

/// IDLE-3 (#447, register §1.332): the policy's own dispatches as an evaluation read its inputs,
/// under the policy guard it projected them under: the instances, by alias, on which a dispatch was
/// still open (from its intent to its completion or its refusal; a dispatch this start could not
/// settle is not counted, as it is not among the pending settlements), and the ledger position
/// the inputs were read at. A dispatch opened later has its intent after that position (I-W).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IdleDispatchRead {
    open: BTreeSet<String>,
    through: u64,
}

/// Workflow #384 D2-S4 (D2 model §3.1, §3.4): the `scheduling.fact_refresh.*` settings in effect
/// as the cycle starts, the recognition maintenance packages the start kept, and L, when the
/// start finished loading the instance facts.
pub(crate) struct FactRefreshContext<'a> {
    pub(crate) settings: actingcommand_policy::FactRefreshSettings,
    pub(crate) bindings: &'a BTreeMap<String, crate::fact_refresh::FactRefreshBinding>,
    pub(crate) instance_facts_loaded_at_unix_ms: u64,
    /// IDLE-1P (#405): the instances the idle action closed, or is closing, as the cycle starts,
    /// by alias; their fact refresh waits for their next wake unless a candidate needs it now.
    pub(crate) idle_closed: &'a BTreeMap<String, actingcommand_policy::IdleClosed>,
    /// #428 S168-LB1a: the keys the cycle's projection left out for each instance for their
    /// record list's rows; they raise no fact refresh demand there.
    pub(crate) left_out: &'a actingcommand_policy::LeftOutFacts,
}

/// Workflow #369 W-1: what keeps a policy dispatch from an instance as a cycle starts. Policy
/// dispatches only to an instance with no holder, no eligible waiting claim and no takeover
/// cooldown (Q-3 (6)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstanceOccupancy {
    /// A claim holds the instance, or an eligible claim waits for it: `holder_kind` is the
    /// holder, or the waiting claim that receives the key next; `count` is the number of
    /// eligible waiting claims.
    Held {
        holder_kind: actingcommand_scheduler::ClaimKind,
        count: usize,
    },
    /// The instance is free but its takeover cooldown runs until `until_unix_ms`.
    Cooldown { until_unix_ms: u64 },
}

/// Workflow #437 MAPP-1b (`contracts/device-group.md`, "One pick per device per round", "A
/// failure stays where it belongs", "Pause and hold"): what keeps a member of a device group of
/// several from its device because of another member, as a cycle starts or an admission reads
/// it: that member's player hold (`player_hold`), its fence (`fenced`), or its claim or run that
/// holds the device or waits for it first (`held`). A member's own holder or gate keeps its own
/// code, so a member it holds has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeviceGroupHold {
    pub(crate) wait: actingcommand_policy::DeviceGroupWait,
    /// The member that has the device, by alias.
    pub(crate) alias: String,
    /// With `held`, the member's task while its policy run holds the device.
    pub(crate) task_id: Option<String>,
    /// With `held`, the claim kind that holds the device or waits for it first.
    pub(crate) holder_kind: Option<actingcommand_scheduler::ClaimKind>,
}

impl DeviceGroupHold {
    /// `outcome` (`device_group_waiting`'s, or a refusal's of that code) with the hold's values
    /// for the waiting member `instance_id`, named by its alias as the policy's reasons name it.
    pub(crate) fn with_values(&self, outcome: Outcome, instance_id: &str) -> Outcome {
        let outcome = outcome
            .instance_id(instance_id)
            .alias(self.alias.as_str())
            .device_group_wait(self.wait);
        let outcome = match &self.task_id {
            Some(task_id) => outcome.task_id(task_id.as_str()),
            None => outcome,
        };
        match self.holder_kind {
            Some(holder_kind) => outcome.holder_kind(crate::error::ClaimKindToken(holder_kind)),
            None => outcome,
        }
    }

    /// The reason's detail text.
    pub(crate) fn detail(&self) -> String {
        let mut detail = format!(
            "device_group_wait={} alias={}",
            self.wait.as_str(),
            self.alias
        );
        if let Some(task_id) = &self.task_id {
            detail.push_str(" task_id=");
            detail.push_str(task_id);
        }
        if let Some(holder_kind) = self.holder_kind {
            detail.push_str(" holder_kind=");
            detail.push_str(holder_kind.as_str());
        }
        detail.push_str(": another member of the device has it");
        detail
    }
}

/// Correlates an admission request; Runtime rebuilds approval authority and current time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyAdmissionContext {
    pub fact_ledger_position: u64,
    pub fact_snapshot_id: String,
    pub approval_fact_ids: BTreeSet<String>,
    pub fencing_owner_epoch: OwnerEpoch,
    pub now_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDispatchAdmission {
    Granted {
        context: Box<PolicyRunContext>,
    },
    ReplaySuppressed {
        decision_id: String,
        catalog: CatalogGeneration,
        original_intent_sequence: u64,
    },
}

/// Non-forgeable in-process authority for one admitted policy run.
///
/// The scheduler mints this context once and the scheduled contained-task path consumes it
/// without acquiring another lease or reconstructing identity from strings or logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyRunContext {
    request: RuntimeRequest,
    correlation_id: IssuedCorrelationId,
    run_id: IssuedRunId,
    task_id: IssuedTaskId,
    catalog: CatalogGeneration,
    token: LeaseToken,
    admission: PolicyAdmissionRecord,
    intent: DispatchIntent,
    reason_chain: DecisionReasonChain,
}

impl PolicyRunContext {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        request: RuntimeRequest,
        correlation_id: IssuedCorrelationId,
        run_id: IssuedRunId,
        task_id: IssuedTaskId,
        catalog: CatalogGeneration,
        token: LeaseToken,
        admission: PolicyAdmissionRecord,
        intent: DispatchIntent,
        reason_chain: DecisionReasonChain,
    ) -> RuntimeHostResult<Self> {
        if reason_chain.decision_id != intent.decision_id
            || reason_chain.id != intent.reason_chain_id
            || catalog.catalog_hash() != intent.catalog_hash
            || catalog.catalog_version() != intent.catalog_version
        {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunIdentityMismatch,
                HostLocation::BuildPolicyRunContext,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        Ok(Self {
            request,
            correlation_id,
            run_id,
            task_id,
            catalog,
            token,
            admission,
            intent,
            reason_chain,
        })
    }

    pub fn decision_id(&self) -> &str {
        &self.intent.decision_id
    }

    pub const fn run_id(&self) -> RunId {
        *self.run_id.transport()
    }

    pub const fn task_id(&self) -> TaskId {
        *self.task_id.transport()
    }

    pub const fn admission_request_id(&self) -> RequestId {
        self.request.request_id()
    }

    pub const fn correlation_id(&self) -> CorrelationId {
        *self.correlation_id.transport()
    }

    pub fn instance_alias(&self) -> &str {
        &self.intent.instance_id
    }

    pub fn operation_id(&self) -> &str {
        &self.intent.operation_id
    }

    pub(crate) fn catalog_task_id(&self) -> &str {
        &self.intent.task_id
    }

    pub fn procedure_ref(&self) -> &str {
        &self.intent.procedure_ref
    }

    pub fn reason_chain(&self) -> &DecisionReasonChain {
        &self.reason_chain
    }

    pub const fn lease_token(&self) -> &LeaseToken {
        &self.token
    }

    pub const fn admission(&self) -> &PolicyAdmissionRecord {
        &self.admission
    }

    pub const fn catalog(&self) -> &CatalogGeneration {
        &self.catalog
    }

    pub(crate) const fn request(&self) -> &RuntimeRequest {
        &self.request
    }

    pub(crate) const fn issued_correlation_id(&self) -> IssuedCorrelationId {
        self.correlation_id
    }

    pub(crate) const fn issued_run_id(&self) -> IssuedRunId {
        self.run_id
    }

    pub(crate) const fn issued_task_id(&self) -> IssuedTaskId {
        self.task_id
    }
}

pub(crate) enum PolicyExecutionPreparation {
    New(PolicyExecutionEventData),
    Replay(PolicyExecutionEventData),
}

#[derive(Clone)]
pub(crate) struct LoadedCatalog {
    generation: CatalogGeneration,
    /// ROUT-L RL-1b (frozen model v1.0 §3.3): behind an `Arc`, so a copy of a loaded catalog
    /// (`active_loaded`, the memo) is a pointer, not a deep copy of the compiled catalog.
    compiled: Arc<CompiledCatalog>,
    /// The documents as read. ROUT-L RL-1b: `None` for a generation the scheduler workbench
    /// composed: its source bytes are not kept in memory; they stay in its directory.
    sources: Option<Arc<CatalogSources>>,
}

impl LoadedCatalog {
    pub(crate) fn generation(&self) -> &CatalogGeneration {
        &self.generation
    }

    /// The documents as read; `None` for a composed generation (ROUT-L RL-1b).
    pub(crate) fn sources(&self) -> Option<&CatalogSources> {
        self.sources.as_deref()
    }

    pub(crate) fn compiled(&self) -> &CompiledCatalog {
        &self.compiled
    }

    /// ROUT-L RL-1b: the compiled catalog's shared handle, which a test downgrades to see that
    /// an unloaded generation's memory is freed (acceptance A3).
    #[cfg(test)]
    pub(crate) fn compiled_handle(&self) -> &Arc<CompiledCatalog> {
        &self.compiled
    }

    /// ROUT-L RL-1b: the source bytes this catalog keeps in memory (acceptance A3).
    #[cfg(test)]
    fn source_bytes(&self) -> usize {
        self.sources.as_deref().map_or(0, |sources| {
            [
                &sources.tasks,
                &sources.pools,
                &sources.activity,
                &sources.timeline,
            ]
            .into_iter()
            .chain(sources.selection.as_ref())
            .map(|source| source.bytes.len())
            .sum()
        })
    }
}

/// ROUT-L RL-1b (frozen model v1.0 §3.3, acceptance A3): what the catalog memory holds: the
/// generations the memo keeps besides the active one, and the source bytes of both.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CatalogResidency {
    pub(crate) memo_generations: usize,
    pub(crate) source_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SeenDispatch {
    data: PolicyDispatchEventData,
    admission: Option<PolicyAdmissionRecord>,
    execution: Option<PolicyExecutionEventData>,
    completed_run: Option<CompletedPolicyRunIdentity>,
    /// Workflow #522 BOOK-B4b-4b: once completed, the run it was, as its completion event is linked:
    /// of every task, those included whose outcomes no rule names (`completed_run` is `None` there).
    /// `None` for a completion linked to no run.
    run_id: Option<RunId>,
    intent_sequence: u64,
    admitted_sequence: Option<u64>,
    rejected_sequence: Option<u64>,
    completed_sequence: Option<u64>,
    lifecycle: DispatchLifecycle,
    /// Workflow #422 LN-4 (coordinator ruling 2, 10-26): once completed, the consecutive failed
    /// runs of its (task, instance) pair through it, 0 after a success, maintained at each
    /// completion from the pair's previous completed dispatch, never folded over all runs.
    failures: Option<u64>,
    /// SCH-M ED-2 (coordinator ruling 10-24 14:1x): the duration its intent record says it
    /// reserved, when that is not its task spec's declared one; recovery reserves it again.
    expected_duration_ms: Option<u64>,
    /// UNSET-2 (register §1.296, ruling L2): its execution settles its run as interrupted
    /// although an earlier start refused that run's settlement ([`late_settlement_refusal`]), so
    /// it is not a failure of its pair: its failure count is its pair's as it was.
    settled_late: bool,
}

/// UNSET-2 (register §1.296, ruling L1): the order in which a (task, instance) pair's dispatches
/// stand for it: admission order, `(admitted_sequence, intent_sequence)`, as
/// [`fold_settlements_by`] and the task snapshots order them. A pair runs one dispatch at a time,
/// so this is also the order in which they complete, except for a late settlement (a dispatch a
/// start refused to settle and a later start settled), which completes after the pair's later
/// runs.
fn admission_order(dispatch: &SeenDispatch) -> (Option<u64>, u64) {
    (dispatch.admitted_sequence, dispatch.intent_sequence)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompletedPolicyRunIdentity {
    pub(crate) decision_id: String,
    pub(crate) catalog_task_id: String,
    pub(crate) instance_alias: String,
    pub(crate) instance_id: InstanceId,
    pub(crate) admission_request_id: RequestId,
    pub(crate) correlation_id: CorrelationId,
    pub(crate) task_id: TaskId,
    pub(crate) run_id: RunId,
    pub(crate) lease_id: LeaseId,
    pub(crate) execution_outcome: PolicyExecutionOutcome,
    pub(crate) completion_sequence: u64,
    pub(crate) activity_window_id: String,
    /// Workflow #390 OUT-1 (FCM O-04): the outcome keys the run's own catalog referenced for
    /// its task. Admission refuses a key the package does not declare, so the package declared
    /// every one of them.
    pub(crate) referenced_outcome_keys: BTreeSet<String>,
}

/// The outcome keys a catalog names of each of its tasks; a task it names none of is left out.
pub(crate) type TaskOutcomeKeys = BTreeMap<String, BTreeSet<String>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PolicyOutcomeKeySnapshot {
    pub(crate) generation: Option<CatalogGeneration>,
    /// LATENCY-B: the keys the host keeps of the active catalog, shared, not copied.
    pub(crate) keys: Arc<TaskOutcomeKeys>,
    pub(crate) completed_runs: BTreeMap<(String, String), CompletedPolicyRunIdentity>,
}

/// LATENCY-B: the outcome keys as the host last read them out of a catalog, with the generation of
/// that catalog; none before the first read. Another generation's keys are never answered from it
/// ([`PolicyHost::catalog_outcome_keys`]).
#[derive(Default)]
struct OutcomeKeyMemo {
    kept: Option<(CatalogGeneration, Arc<TaskOutcomeKeys>)>,
    /// Tests: how often keys were read out of a catalog.
    #[cfg(test)]
    walks: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PolicyDispatchProjectionState {
    Intent,
    Admitted,
    Rejected,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PolicyDispatchProjection {
    pub(crate) data: PolicyDispatchEventData,
    pub(crate) state: PolicyDispatchProjectionState,
    pub(crate) intent_sequence: u64,
}

pub(crate) struct PolicyDispatchPage {
    pub(crate) dispatches: Vec<PolicyDispatchProjection>,
    pub(crate) snapshot_ledger_position: u64,
    pub(crate) requested_limit: u16,
    pub(crate) has_more: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DispatchLifecycle {
    Intent,
    Admitted,
    Rejected,
    Completed,
}

impl SeenDispatch {
    fn projected_state_at(&self, ledger_position: u64) -> PolicyDispatchProjectionState {
        if self
            .completed_sequence
            .is_some_and(|sequence| sequence <= ledger_position)
        {
            PolicyDispatchProjectionState::Completed
        } else if self
            .rejected_sequence
            .is_some_and(|sequence| sequence <= ledger_position)
        {
            PolicyDispatchProjectionState::Rejected
        } else if self
            .admitted_sequence
            .is_some_and(|sequence| sequence <= ledger_position)
        {
            PolicyDispatchProjectionState::Admitted
        } else {
            PolicyDispatchProjectionState::Intent
        }
    }
}

struct PolicyCadenceState {
    config: PolicyCadence,
    full_recompute_required: bool,
    last_event_unix_ms: Option<u64>,
    last_full_recompute_unix_ms: Option<u64>,
    cooldown_until_unix_ms: u64,
}

impl PolicyCadenceState {
    fn new(config: PolicyCadence) -> RuntimeHostResult<Self> {
        config.validate()?;
        Ok(Self {
            config,
            full_recompute_required: true,
            last_event_unix_ms: None,
            last_full_recompute_unix_ms: None,
            cooldown_until_unix_ms: 0,
        })
    }

    fn catalog_changed(&mut self) {
        self.full_recompute_required = true;
    }

    fn observe(
        &mut self,
        trigger: PolicyTrigger,
        now_unix_ms: u64,
    ) -> RuntimeHostResult<PolicyRecomputeDirective> {
        if now_unix_ms == 0 {
            return Err(request(
                HostCode::InvalidPolicyTime,
                HostLocation::EvaluatePolicyCycle,
            ));
        }
        if self.full_recompute_required || trigger == PolicyTrigger::Recovery {
            return self.full(now_unix_ms, PolicyRecomputeReason::StartupOrRecovery);
        }
        // #503 CYC-1 (register §1.526, ruling 3): a clock jump is the driver's word, judged on its
        // wall and monotonic clocks; until 0.12.84 the wall clock alone, so a cycle that took
        // longer than the threshold made the next observation one.
        if trigger == (PolicyTrigger::ClockObserved { jumped: true }) {
            return self.full(now_unix_ms, PolicyRecomputeReason::ClockJump);
        }
        if trigger == PolicyTrigger::CatalogChanged {
            return self.full(now_unix_ms, PolicyRecomputeReason::CatalogActivation);
        }
        if trigger == PolicyTrigger::Reconciliation {
            let due = self
                .last_full_recompute_unix_ms
                .and_then(|last| last.checked_add(self.config.reconciliation_interval_ms))
                .ok_or_else(|| {
                    fatal(
                        HostCode::PolicyTimeOverflow,
                        HostLocation::EvaluateReconciliationTrigger,
                    )
                })?;
            if now_unix_ms >= due {
                return self.full(now_unix_ms, PolicyRecomputeReason::Reconciliation);
            }
            return Ok(PolicyRecomputeDirective {
                kind: PolicyRecomputeKind::Deferred,
                reason: PolicyRecomputeReason::Reconciliation,
                eligible_at_unix_ms: due,
            });
        }
        if now_unix_ms < self.cooldown_until_unix_ms {
            return Ok(PolicyRecomputeDirective {
                kind: PolicyRecomputeKind::Deferred,
                reason: PolicyRecomputeReason::Cooldown,
                eligible_at_unix_ms: self.cooldown_until_unix_ms,
            });
        }
        let debounce_until = self
            .last_event_unix_ms
            .and_then(|last| last.checked_add(self.config.debounce_ms))
            .unwrap_or(now_unix_ms);
        self.last_event_unix_ms = Some(now_unix_ms);
        if now_unix_ms < debounce_until {
            return Ok(PolicyRecomputeDirective {
                kind: PolicyRecomputeKind::Deferred,
                reason: PolicyRecomputeReason::Debounce,
                eligible_at_unix_ms: debounce_until,
            });
        }
        self.cooldown_until_unix_ms = now_unix_ms
            .checked_add(self.config.cooldown_ms)
            .ok_or_else(|| {
                fatal(
                    HostCode::PolicyTimeOverflow,
                    HostLocation::EvaluatePolicyEvent,
                )
            })?;
        Ok(PolicyRecomputeDirective {
            kind: PolicyRecomputeKind::Incremental,
            reason: PolicyRecomputeReason::Event,
            eligible_at_unix_ms: now_unix_ms,
        })
    }

    fn full(
        &mut self,
        now_unix_ms: u64,
        reason: PolicyRecomputeReason,
    ) -> RuntimeHostResult<PolicyRecomputeDirective> {
        self.full_recompute_required = false;
        self.last_event_unix_ms = Some(now_unix_ms);
        self.last_full_recompute_unix_ms = Some(now_unix_ms);
        self.cooldown_until_unix_ms = now_unix_ms
            .checked_add(self.config.cooldown_ms)
            .ok_or_else(|| {
                fatal(
                    HostCode::PolicyTimeOverflow,
                    HostLocation::EvaluateFullPolicyCycle,
                )
            })?;
        Ok(PolicyRecomputeDirective {
            kind: PolicyRecomputeKind::Full,
            reason,
            eligible_at_unix_ms: now_unix_ms,
        })
    }
}

/// One (task, instance) pair's latest settled policy run as its settlement facts describe it
/// (Workflow #308 slice 5b). Runs of one pair are serialized by the instance lease, so
/// admission order is settlement order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PolicySettlement {
    pub(crate) catalog_task_id: String,
    pub(crate) instance_alias: String,
    /// `runtime_ms` of a success; `observed_at_unix_ms - admitted_at_unix_ms` of a failure,
    /// 0 when a settlement reconciled from ledger timestamps precedes its admission.
    pub(crate) duration_ms: u64,
    pub(crate) succeeded: bool,
    /// Consecutive failed runs ending at this run; 0 after a success.
    pub(crate) failure_streak: u64,
    pub(crate) completed_at_unix_ms: u64,
}

/// How one evaluated decision moves its pair's eligibility age (Workflow #308 slice 5b).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EligibilityVerdict {
    /// Eligible, Selected or `score_deferred`, with no dispatch in flight: keep or start.
    Waiting,
    /// Eligible but deferred for another reason, or waiting with a dispatch in flight: keep
    /// an existing age, start none.
    Retained,
    /// Blocked or not eligible: the age ends.
    Dropped,
}

fn eligibility_verdict(decision: &TaskDecision, in_flight: bool) -> EligibilityVerdict {
    if decision.eligibility != EligibilityState::True
        || decision.state == SchedulingDecisionState::Blocked
    {
        return EligibilityVerdict::Dropped;
    }
    let waiting = match decision.state {
        SchedulingDecisionState::Eligible | SchedulingDecisionState::Selected => true,
        SchedulingDecisionState::Deferred => decision.reasons.iter().any(|reason| {
            reason
                .outcome
                .is(actingcommand_policy::PolicyCode::ScoreDeferred)
        }),
        SchedulingDecisionState::Blocked => false,
    };
    if waiting && !in_flight {
        EligibilityVerdict::Waiting
    } else {
        EligibilityVerdict::Retained
    }
}

/// Memory-only eligibility ages (Workflow #308 slice 5b, iron rule 13): the evaluation instant
/// at which each (task, instance) pair started waiting. Nothing here reaches the ledger; a
/// host starts with an empty map.
#[derive(Debug, Default)]
struct EligibilityAges {
    since: BTreeMap<(String, String), u64>,
    /// The last evaluated cycle's verdicts. They apply when the next evaluation starts, so an
    /// evaluation and the admissions of its intents project the same ages.
    pending: Option<EligibilityVerdicts>,
    /// Whether any cycle's verdicts were applied since the host opened.
    known: bool,
}

#[derive(Debug)]
struct EligibilityVerdicts {
    evaluated_at_unix_ms: u64,
    waiting: BTreeSet<(String, String)>,
    retained: BTreeSet<(String, String)>,
}

impl EligibilityAges {
    fn apply_pending(&mut self) {
        let Some(verdicts) = self.pending.take() else {
            return;
        };
        let mut since = BTreeMap::new();
        for key in verdicts.waiting {
            let started = self
                .since
                .get(&key)
                .copied()
                .unwrap_or(verdicts.evaluated_at_unix_ms);
            since.insert(key, started);
        }
        for key in verdicts.retained {
            if let Some(started) = self.since.get(&key) {
                since.insert(key, *started);
            }
        }
        self.since = since;
        self.known = true;
    }

    fn stage(
        &mut self,
        evaluation: &PolicyEvaluation,
        evaluated_at_unix_ms: u64,
        in_flight: &BTreeSet<(&str, &str)>,
    ) {
        let mut verdicts = EligibilityVerdicts {
            evaluated_at_unix_ms,
            waiting: BTreeSet::new(),
            retained: BTreeSet::new(),
        };
        for decision in &evaluation.decisions {
            let Some(instance_id) = decision.instance_id.as_deref() else {
                continue;
            };
            let key = (decision.task_id.clone(), instance_id.to_owned());
            match eligibility_verdict(
                decision,
                in_flight.contains(&(decision.task_id.as_str(), instance_id)),
            ) {
                EligibilityVerdict::Waiting => {
                    verdicts.waiting.insert(key);
                }
                EligibilityVerdict::Retained => {
                    verdicts.retained.insert(key);
                }
                EligibilityVerdict::Dropped => {}
            }
        }
        self.pending = Some(verdicts);
    }

    fn forget(&mut self, task_id: &str, instance_id: &str) {
        let key = (task_id.to_owned(), instance_id.to_owned());
        self.since.remove(&key);
        if let Some(pending) = &mut self.pending {
            pending.waiting.remove(&key);
            pending.retained.remove(&key);
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Workflow #437 ORD-1c, test builds only: while set on this thread, every entry the slice
    /// adds returns at once, as a build without the slice would: the host passes no order inputs,
    /// keeps no queue wait and notes no member in front. The comparison of a host without a device
    /// of several runs its host beside one with it set.
    pub(crate) static QUEUE_ORDER_OFF_FOR_TEST: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    /// #484 IDLE-W2 fix round 1, test builds only: while set on this thread, the idle plan's look
    /// ahead behind a hold fails before it reads a position, as a position that cannot answer
    /// fails (`policy_evaluation_rejected`, not fatal), so a test sees where that failure goes.
    pub(crate) static LOOK_AHEAD_FAILS_FOR_TEST: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Workflow #437 ORD-1c: whether the order's entries run: always in a build.
#[cfg(not(test))]
pub(crate) const fn queue_order_on() -> bool {
    true
}

/// Workflow #437 ORD-1c: whether the order's entries run: in a test build, unless the thread set
/// `QUEUE_ORDER_OFF_FOR_TEST`.
#[cfg(test)]
pub(crate) fn queue_order_on() -> bool {
    !QUEUE_ORDER_OFF_FOR_TEST.with(std::cell::Cell::get)
}

/// Workflow #437 ORD-1c (`contracts/scheduling/README.md`, "Order within one device"): the members
/// of the host's devices of several as one evaluation reads them, by alias, each with whether the
/// host holds it in front of its device (`HostShared::policy_device_groups`). Empty on a host
/// without a device of several, whose evaluations keep no queue wait.
#[derive(Debug, Default)]
pub(crate) struct DeviceQueue {
    members: BTreeMap<String, bool>,
}

impl DeviceQueue {
    pub(crate) fn new(members: BTreeMap<String, bool>) -> Self {
        Self { members }
    }

    /// Whether a pair of `alias` can wait in its device's queue: `alias` is a member of a device
    /// of several that the host does not hold in front of it (the coordinator's ruling 1).
    fn waits(&self, alias: &str) -> bool {
        self.members.get(alias) == Some(&false)
    }
}

/// The value key of `device_group_waiting`'s vocabulary word, and the order's limit value that
/// tells a waiting contender's row from a held member's (register §1.352, "For the host's slice of
/// the order"; the coordinator's ruling 2).
const DEVICE_GROUP_WAIT: &str = "device_group_wait";
const LIMIT_MS: &str = "limit_ms";

/// Workflow #437 ORD-1c (the coordinator's rulings 1 and 2 on board #437; the design note's 2.2,
/// "Start, or keep, the wait"): whether `decision` keeps its pair queued in its device: due
/// (eligibility `true`, not blocked), with no dispatch of the pair in flight (`in_flight`), and
/// either selected and not yet admitted, or held back by its device's order or by a run, its last
/// reason one of `instance_already_selected`, `device_group_waiting` `held`,
/// `device_group_waiting` `selected` with the order's `limit_ms` (a waiting contender; without
/// it, a member held as the cycle starts, which is no contender), `dispatch_instance_held`,
/// `policy_chain_handover_waiting`, `policy_concurrent_runs_deferred`,
/// `heavy_scene_budget_deferred` or `heavy_scene_budget_exhausted`. Every other decision ends the
/// wait: not due, a person's or a fence's gate, a cooldown, the task's own gates.
fn queued_in_device(decision: &TaskDecision, in_flight: bool) -> bool {
    if in_flight
        || decision.eligibility != EligibilityState::True
        || decision.state == SchedulingDecisionState::Blocked
    {
        return false;
    }
    if decision.state == SchedulingDecisionState::Selected {
        return true;
    }
    let Some(reason) = decision.reasons.last() else {
        return false;
    };
    let outcome = &reason.outcome;
    if outcome.is(actingcommand_policy::PolicyCode::DeviceGroupWaiting) {
        let word = outcome
            .value(DEVICE_GROUP_WAIT)
            .and_then(serde_json::Value::as_str);
        return word == Some(actingcommand_policy::DeviceGroupWait::Held.as_str())
            || (word == Some(actingcommand_policy::DeviceGroupWait::Selected.as_str())
                && outcome.value(LIMIT_MS).is_some());
    }
    [
        actingcommand_policy::PolicyCode::InstanceAlreadySelected,
        actingcommand_policy::PolicyCode::PolicyChainHandoverWaiting,
        actingcommand_policy::PolicyCode::PolicyConcurrentRunsDeferred,
        actingcommand_policy::PolicyCode::HeavySceneBudgetDeferred,
        actingcommand_policy::PolicyCode::HeavySceneBudgetExhausted,
    ]
    .into_iter()
    .any(|code| outcome.is(code))
        || outcome.is(HostCode::DispatchInstanceHeld)
}

/// Workflow #437 ORD-1c (`contracts/scheduling/README.md`, "Order within one device";
/// `contracts/device-group.md`, "The member in front"): memory-only queue waits, the evaluation
/// instant at which each pair (task, member alias) of a member of a device of several began to
/// wait in its device's queue. Staged as the eligibility ages are: an evaluated cycle's verdicts
/// apply when the next evaluation starts, so an evaluation and the admissions of its intents see
/// the same starts. Nothing here reaches the ledger, a fact, a snapshot or a decision identity; a
/// host starts with none, so every wait begins anew after a restart.
///
/// Fix round 1 (the review's race): an evaluation reads the members in front before it stages its
/// verdicts, and a switch may put a member in front between the two. The member's waits are
/// forgotten then ([`Self::forget_member`]), and the evaluation, which read the member as waiting,
/// would stage them again. So the members that took the front since the last apply are kept
/// (`took_front`) and staging skips their pairs; the next apply clears them. That apply comes
/// before the next evaluation reads the members in front, so a later evaluation reads such a
/// member as in front, or, if it lost the front again, waiting anew.
#[derive(Debug, Default)]
struct QueueWaits {
    since: BTreeMap<(String, String), u64>,
    /// The last evaluated cycle's pairs that keep or begin a wait, and its instant.
    pending: Option<QueueWaitVerdicts>,
    /// The members (by alias) that took the front of their device since the last apply.
    took_front: BTreeSet<String>,
}

#[derive(Debug)]
struct QueueWaitVerdicts {
    evaluated_at_unix_ms: u64,
    waiting: BTreeSet<(String, String)>,
}

impl QueueWaits {
    /// The staged verdicts take effect: a pair that waits keeps its start, or begins its wait at
    /// the instant of the evaluation that staged it; every other pair's wait ends. The members
    /// that took the front since the last apply are cleared, with or without verdicts.
    fn apply_pending(&mut self) {
        self.took_front.clear();
        let Some(verdicts) = self.pending.take() else {
            return;
        };
        self.since = verdicts
            .waiting
            .into_iter()
            .map(|key| {
                let started = self
                    .since
                    .get(&key)
                    .copied()
                    .unwrap_or(verdicts.evaluated_at_unix_ms);
                (key, started)
            })
            .collect();
    }

    /// The verdicts of `evaluation` at `evaluated_at_unix_ms`: the pairs of the members `queue`
    /// names that are not in front and stay queued ([`queued_in_device`]), but none of a member
    /// that took the front since the last apply (`took_front`). Nothing is staged on a host
    /// without a device of several.
    fn stage(
        &mut self,
        evaluation: &PolicyEvaluation,
        evaluated_at_unix_ms: u64,
        in_flight: &BTreeSet<(&str, &str)>,
        queue: &DeviceQueue,
    ) {
        if queue.members.is_empty() {
            return;
        }
        let waiting = evaluation
            .decisions
            .iter()
            .filter_map(|decision| {
                let instance_id = decision.instance_id.as_deref()?;
                (queue.waits(instance_id)
                    && !self.took_front.contains(instance_id)
                    && queued_in_device(
                        decision,
                        in_flight.contains(&(decision.task_id.as_str(), instance_id)),
                    ))
                .then(|| (decision.task_id.clone(), instance_id.to_owned()))
            })
            .collect();
        self.pending = Some(QueueWaitVerdicts {
            evaluated_at_unix_ms,
            waiting,
        });
    }

    /// The pair's wait ends: its dispatch was admitted.
    fn forget(&mut self, task_id: &str, instance_id: &str) {
        let key = (task_id.to_owned(), instance_id.to_owned());
        self.since.remove(&key);
        if let Some(pending) = &mut self.pending {
            pending.waiting.remove(&key);
        }
    }

    /// Every wait of `alias`'s pairs ends: the member took the front of its device. An evaluation
    /// that read the member as waiting before this stages none of its pairs (`took_front`).
    fn forget_member(&mut self, alias: &str) {
        self.took_front.insert(alias.to_owned());
        self.since.retain(|(_, member), _| member != alias);
        if let Some(pending) = &mut self.pending {
            pending.waiting.retain(|(_, member)| member != alias);
        }
    }

    /// The start the next evaluation passes for the pair, the staged verdicts applied.
    #[cfg(test)]
    fn start_after_pending(&self, task_id: &str, alias: &str) -> Option<u64> {
        let key = (task_id.to_owned(), alias.to_owned());
        match &self.pending {
            None => self.since.get(&key).copied(),
            Some(pending) => pending.waiting.contains(&key).then(|| {
                self.since
                    .get(&key)
                    .copied()
                    .unwrap_or(pending.evaluated_at_unix_ms)
            }),
        }
    }
}

/// Workflow #405 D1: one (task, instance alias) pair's random delay, drawn at the first
/// evaluation at which the pair passed every other gate of the eligibility closure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RandomDelayEntry {
    due_at_unix_ms: u64,
    delay_ms: u64,
    planned_start_unix_ms: u64,
    /// The latest instant the delay may reach: the earliest of the intent's facts freshness and
    /// the last millisecond of its activity window, when either is known.
    allowed_until_unix_ms: Option<u64>,
}

/// Workflow #405 D1 (`scheduling-blackout.md`, "Order of the deferrals", position 9; register
/// §1.135): the random delays drawn per (task, instance alias) pair. Memory only: a host starts
/// with none, so a pair draws again after a restart (register X14). An entry is kept while an
/// earlier gate defers its pair or the pair waits, and ends when the pair's latest admitted
/// dispatch is at or after its `due_at`, when an evaluation leaves the pair not eligible, when
/// an evaluation passes its allowed period, when its instance's delay is off, and when the active
/// catalog generation changes. A rejected admission does not end it.
#[derive(Debug, Default)]
struct RandomDelayTable {
    /// The active catalog generation the entries were drawn under.
    catalog_hash: Option<String>,
    entries: BTreeMap<(String, String), RandomDelayEntry>,
}

impl RandomDelayTable {
    /// Ends the entries an evaluation at `now_unix_ms` under the catalog `catalog_hash` no
    /// longer keeps, before its eligibility closure reads them: every entry when the generation
    /// changed; an entry whose instance has the delay off (or is not in `delays`), whose pair's
    /// latest admitted dispatch (`tasks`) is at or after its `due_at`, or whose allowed period
    /// ended before `now_unix_ms`.
    fn prune(
        &mut self,
        catalog_hash: &str,
        delays: &BTreeMap<String, actingcommand_runtime_config::RandomDelay>,
        tasks: &[TaskRuntimeSnapshot],
        now_unix_ms: u64,
    ) {
        if self.catalog_hash.as_deref() != Some(catalog_hash) {
            self.entries.clear();
            self.catalog_hash = Some(catalog_hash.to_owned());
        }
        self.entries.retain(|(task_id, alias), entry| {
            let enabled = delays.get(alias).is_some_and(|delay| delay.enabled);
            let dispatched = tasks.iter().any(|state| {
                state.task_id == *task_id
                    && state.instance_id == *alias
                    && state
                        .last_dispatched_unix_ms
                        .is_some_and(|at| at >= entry.due_at_unix_ms)
            });
            let allowed = entry
                .allowed_until_unix_ms
                .is_none_or(|until| now_unix_ms <= until);
            enabled && !dispatched && allowed
        });
    }

    /// Position 9 of the eligibility closure, for a candidate that passed positions 1 to 8:
    /// with the instance's delay off, eligible as before; with it on, the pair's entry, drawn now
    /// when it has none, decides: a planned start after `now_unix_ms` defers the candidate with
    /// `dispatch_random_delay_waiting` and a wake at the planned start (a fact refresh in its
    /// refresh form, the gate named, no limit); a planned start at or before it is eligible.
    /// Workflow #386 SR-4a2: `quiet_point`, the latest start before the next blackout
    /// ([`BlackoutContext::quiet_point`]), joins a new draw's cut.
    #[allow(clippy::too_many_arguments)]
    fn gate(
        &mut self,
        intent: &DispatchIntent,
        delay: Option<&actingcommand_runtime_config::RandomDelay>,
        cycle_seed: u64,
        profiles: &[ActivityProfile],
        now_unix_ms: u64,
        fact_refresh: bool,
        quiet_point: Option<u64>,
    ) -> RuntimeHostResult<CandidateEligibility> {
        let Some(delay) = delay.filter(|delay| delay.enabled) else {
            return Ok(CandidateEligibility::Eligible);
        };
        let key = (intent.task_id.clone(), intent.instance_id.clone());
        let entry = match self.entries.get(&key).copied() {
            Some(entry) => entry,
            None => {
                let entry = draw_random_delay(
                    intent,
                    delay,
                    cycle_seed,
                    profiles,
                    now_unix_ms,
                    quiet_point,
                )?;
                self.entries.insert(key, entry);
                entry
            }
        };
        if entry.planned_start_unix_ms <= now_unix_ms {
            return Ok(CandidateEligibility::Eligible);
        }
        let reason = DecisionReason {
            outcome: Outcome::new(HostCode::DispatchRandomDelayWaiting)
                .instance_id(intent.instance_id.as_str())
                .task_id(intent.task_id.as_str())
                .due_at_unix_ms(entry.due_at_unix_ms)
                .random_delay_ms(entry.delay_ms)
                .next_eligible_unix_ms(entry.planned_start_unix_ms),
            detail: format!(
                "Runtime random delay: due_at_unix_ms={}; random_delay_ms={}; next_eligible_unix_ms={}",
                entry.due_at_unix_ms, entry.delay_ms, entry.planned_start_unix_ms
            ),
        };
        let next_wake_unix_ms = Some(entry.planned_start_unix_ms);
        Ok(if fact_refresh {
            CandidateEligibility::Refresh {
                reason,
                next_wake_unix_ms,
                gate: HostCode::DispatchRandomDelayWaiting.code(),
                limit: None,
            }
        } else {
            CandidateEligibility::Deferred {
                reason,
                next_wake_unix_ms,
            }
        })
    }

    /// After an evaluation: a pair keeps its entry only when the evaluation left it eligible and
    /// not blocked (selected, eligible or deferred by a gate); a false or unknown trigger, a
    /// feedback stop, a placement block or a pair the evaluation no longer decides ends it.
    fn retain_eligible(&mut self, evaluation: &PolicyEvaluation) {
        let eligible = evaluation
            .decisions
            .iter()
            .filter(|decision| {
                decision.eligibility == EligibilityState::True
                    && decision.state != SchedulingDecisionState::Blocked
            })
            .filter_map(|decision| {
                Some((decision.task_id.as_str(), decision.instance_id.as_deref()?))
            })
            .collect::<BTreeSet<_>>();
        self.entries
            .retain(|(task_id, alias), _| eligible.contains(&(task_id.as_str(), alias.as_str())));
    }

    /// The random delay `intent` was dispatched under: its pair's entry, when the intent's
    /// evaluation found its planned start reached.
    fn dispatched(&self, intent: &DispatchIntent) -> Option<PolicyRandomDelay> {
        self.entries
            .get(&(intent.task_id.clone(), intent.instance_id.clone()))
            .filter(|entry| {
                entry.planned_start_unix_ms <= intent.prerequisites.evaluated_at_unix_ms
            })
            .map(|entry| PolicyRandomDelay {
                due_at_unix_ms: entry.due_at_unix_ms,
                planned_start_unix_ms: entry.planned_start_unix_ms,
                delay_ms: entry.delay_ms,
            })
    }
}

/// Workflow #405 D1: the draw of `intent`'s pair at `now_unix_ms`, its `due_at`. The drawn delay
/// is `min_ms` plus a value uniform in `0..=max_ms - min_ms`, from the first eight bytes of the
/// SHA-256 of `cycle seed NUL task NUL alias NUL due_at` (as `sampled_interval` draws an activity
/// interval); it is cut so that the planned start stays at or before the allowed period's end
/// (the earliest of the intent's facts freshness, the last millisecond of the activity window
/// open at `now_unix_ms` and, Workflow #386 SR-4a2, the quiet point before the next blackout),
/// 0 when nothing is left.
fn draw_random_delay(
    intent: &DispatchIntent,
    delay: &actingcommand_runtime_config::RandomDelay,
    cycle_seed: u64,
    profiles: &[ActivityProfile],
    now_unix_ms: u64,
    quiet_point: Option<u64>,
) -> RuntimeHostResult<RandomDelayEntry> {
    let digest = Sha256::digest(
        format!(
            "{cycle_seed}\0{}\0{}\0{now_unix_ms}",
            intent.task_id, intent.instance_id
        )
        .as_bytes(),
    );
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    // The pair is checked whenever the configuration is loaded or changed (`min_ms <= max_ms`).
    let width = delay.max_ms.saturating_sub(delay.min_ms).saturating_add(1);
    let drawn = delay
        .min_ms
        .saturating_add(u64::from_be_bytes(bytes) % width);
    let window = profiles
        .iter()
        .find(|profile| profile.id == intent.prerequisites.activity_profile_id)
        .map(|profile| activity_window_at(profile, now_unix_ms))
        .transpose()
        .map_err(|_| {
            fatal(
                HostCode::PolicyActivityDayOverflow,
                HostLocation::ResolveActivityWindow,
            )
        })?
        .flatten();
    let window_last = window.and_then(|window| window.until_unix_ms.checked_sub(1));
    let allowed_until_unix_ms = [
        intent.prerequisites.facts_fresh_until_unix_ms,
        window_last,
        quiet_point,
    ]
    .into_iter()
    .flatten()
    .min();
    let delay_ms =
        allowed_until_unix_ms.map_or(drawn, |until| drawn.min(until.saturating_sub(now_unix_ms)));
    let planned_start_unix_ms = now_unix_ms.checked_add(delay_ms).ok_or_else(|| {
        fatal(
            HostCode::PolicyTimeOverflow,
            HostLocation::EvaluatePolicyCycle,
        )
    })?;
    Ok(RandomDelayEntry {
        due_at_unix_ms: now_unix_ms,
        delay_ms,
        planned_start_unix_ms,
        allowed_until_unix_ms,
    })
}

/// Workflow #411 B8: the runs the daily budgets still allow a pair after the dispatch `budget`
/// previews (its counts include that dispatch): the fewer of the task's and its activity
/// profile's remaining runs in the activity day. SS-3 (register §1.212): a daily dimension the
/// receipt does not carry gives no count, and with neither there is none.
fn daily_remaining(budget: &actingcommand_contract::PolicyBudgetReceipt) -> Option<u32> {
    let remaining = |used: Option<u32>, limit: Option<u32>| {
        used.zip(limit)
            .map(|(used, limit)| limit.saturating_sub(used))
    };
    let task = remaining(budget.task_daily_used, budget.task_daily_limit);
    let activity = remaining(budget.activity_daily_used, budget.activity_daily_limit);
    [task, activity].into_iter().flatten().min()
}

/// #484 IDLE-W2: the release of a deferral a position after a hold of the instance answers, as the
/// idle plan's look ahead reads it (none: it names none); an eligible answer, which no such
/// position gives, names none either.
fn deferred_wake(eligibility: &CandidateEligibility) -> Option<u64> {
    match eligibility {
        CandidateEligibility::Deferred {
            next_wake_unix_ms, ..
        }
        | CandidateEligibility::Refresh {
            next_wake_unix_ms, ..
        } => *next_wake_unix_ms,
        CandidateEligibility::Eligible
        | CandidateEligibility::EligibleWithDailyRemaining { .. } => None,
    }
}

/// #486 ASLEEP-3 fix round 2 (register §1.512, ruling 2; `runtime-config.md`, "What wakes an idle
/// instance"): of the dispatches the journal holds (`admissions`: each one's instance, task and
/// ledger sequence of its admission, when admitted), the latest admission of a scheduled task's run
/// on `alias`, which answers an idle wake; the fact refresh's reading runs are left out, so the
/// reading an awake instance refreshes answers no wake for a task that was not dispatched. None
/// when there is none.
pub(crate) fn latest_task_admission<'a>(
    admissions: impl IntoIterator<Item = (&'a str, &'a str, Option<u64>)>,
    alias: &str,
) -> Option<u64> {
    admissions
        .into_iter()
        .filter(|&(instance_id, task_id, _)| {
            instance_id == alias && task_id != FACT_REFRESH_TASK_ID
        })
        .filter_map(|(_, _, admitted)| admitted)
        .max()
}

/// #486 ASLEEP-3 (register §1.512, ruling 3; `runtime-config.md`, "What wakes an idle instance"):
/// for the idle plan alone, a task candidate that a later position of the order of the deferrals
/// defers with no time of its own while no hold of its instance defers it (`eligibility`: a
/// suspended package, a closed pack schedule's row with no end, Workflow #500 SV-2's value set on
/// the application that excludes the task's rule or, fix round 1, a rule's value its package
/// refuses, External runners R3's runner not attached, an owed rerun's pacing, a remedy
/// round, a denial with no release) counts as held back by a later
/// position that names no time (`held_ahead`, `None`), as #484's look ahead counts such a candidate
/// behind a hold: not due, no wake of its own. Before, the plan counted an eligible decision with no
/// wake due, and so woke a sleeping instance for a task the next evaluation would hold back again
/// (production v0.12.78 on 11-22: a closed pack schedule) and kept an awake one from its action.
/// Fix round 1 (ruling 3): on every instance whose idle action can put it to sleep
/// (`idle_sleepers`), awake or not, and on every instance asleep (`asleep`); "eligible with no wake
/// is due" stays for a hold of the instance itself (positions 1 and 2). The decision, the not-run
/// explanation and every dispatch are unchanged; a candidate the closure lets through, one a
/// time-bound position defers, the fact refresh and an instance whose idle action is `none` (or one
/// it cannot take) are left as they were. #486 ASLEEP-4 (register §1.520, ruling 1): the judgement
/// is [`names_no_time`] and [`hold_back_with_no_time`], which the look ahead before a candidate's
/// time asks too (`PolicyHost::evaluate`).
fn hold_back_untimed(
    held_ahead: &mut crate::schedule_explanation::IdleHeldAhead,
    sleepers: (&BTreeSet<String>, &BTreeSet<String>),
    intent: &DispatchIntent,
    eligibility: &CandidateEligibility,
) {
    if names_no_time(eligibility) {
        hold_back_with_no_time(held_ahead, sleepers, &intent.task_id, &intent.instance_id);
    }
}

/// #486 ASLEEP-3 (ruling 3) and ASLEEP-4 (register §1.520, ruling 1): whether a position's answer
/// defers the candidate with no time of its own (a fact refresh's deferral, which names its gate,
/// is not such an answer).
fn names_no_time(eligibility: &CandidateEligibility) -> bool {
    matches!(
        eligibility,
        CandidateEligibility::Deferred {
            next_wake_unix_ms: None,
            ..
        }
    )
}

/// #486 ASLEEP-3 fix round 1 (ruling 3) and ASLEEP-4: whether the idle plan of `instance_id` counts a
/// candidate that a later position holds back with no time: an instance asleep (`sleepers.0`) or
/// one whose idle action can put it to sleep (`sleepers.1`; idle plan first slice, the
/// coordinator's ruling of 12-20: or whose plan a rest is decided by).
fn sleeps_for_idle(sleepers: (&BTreeSet<String>, &BTreeSet<String>), instance_id: &str) -> bool {
    let (asleep, idle_sleepers) = sleepers;
    asleep.contains(instance_id) || idle_sleepers.contains(instance_id)
}

/// #486 ASLEEP-3 (ruling 3) and ASLEEP-4 (register §1.520, ruling 1): counts the candidate
/// `task_id` on `instance_id` held back by a later position that names no time
/// (`held_ahead`, `None`) when the instance's idle plan counts one ([`sleeps_for_idle`]); the fact
/// refresh's reading is never counted so.
fn hold_back_with_no_time(
    held_ahead: &mut crate::schedule_explanation::IdleHeldAhead,
    sleepers: (&BTreeSet<String>, &BTreeSet<String>),
    task_id: &str,
    instance_id: &str,
) {
    if task_id != FACT_REFRESH_TASK_ID && sleeps_for_idle(sleepers, instance_id) {
        held_ahead
            .entry(instance_id.to_owned())
            .or_default()
            .insert(task_id.to_owned(), None);
    }
}

/// Workflow #500 SV-2 (register §1.511; `scheduling-blackout.md`, "Order of the deferrals",
/// position 5a; `package-variables.md`, "Carried by the rule", "A value set on the application
/// decides which rules run"): the deferral of a candidate whose task's rule values keep it from
/// running, with no wake of its own. Fix round 1, first: a value the package's declaration in
/// force does not take (`plan`'s `rule_value_refused`, a package replaced since the generation in
/// force was composed): the warning `goal_value_rule_refused` naming the application, the task,
/// the package, the variable and the judgement's word; repairing or replacing the package wakes
/// the next check. Then a value the application holds another value set for (`plan`'s
/// `excluded_by`, the first such variable in declaration order): the info
/// `goal_value_excludes_rule` naming the application, the task and the variable; clearing or
/// changing the set value is a change of facts, which wakes the evaluation. `None` for every other
/// candidate, the fact refresh's included. #486 ASLEEP-4: read for the pair (`task_id` on
/// `instance_id`), so the look ahead before a candidate's time asks it as the closure does.
/// Workflow #455 TK-1 (register §1.532; `package-variables.md`, "A variable a rule gives"), first
/// of all: a variable the package's declaration in force says only a rule gives and the task's
/// rule carries no value for (`plan`'s `rule_value_missing`, a package changed since the
/// generation in force was composed): the warning `goal_value_rule_missing` naming the
/// application, the task, the package and the variable, with no wake of its own; the workbench's
/// next check that reads a mended package or a rule that carries the value lifts it.
pub(crate) fn rule_value_deferral(
    plan: &actingcommand_policy::VariablePlan,
    task_id: &str,
    instance_id: &str,
) -> Option<CandidateEligibility> {
    if let Some(missing) = plan.rule_value_missing(task_id, instance_id) {
        let outcome = Outcome::new(crate::codes::GoalValueCode::RuleMissing)
            .instance_id(instance_id)
            .task_id(task_id)
            .package_id(missing.package_id.as_str())
            .variable_name(missing.variable_name.as_str());
        return Some(CandidateEligibility::Deferred {
            reason: DecisionReason {
                outcome,
                detail: format!(
                    "the declaration in force of the package {} declares {}, which only a rule \
                     gives, and this task's rule carries no value for it",
                    missing.package_id, missing.variable_name
                ),
            },
            next_wake_unix_ms: None,
        });
    }
    if let Some(refused) = plan.rule_value_refused(task_id, instance_id) {
        let mut outcome = Outcome::new(crate::codes::GoalValueCode::RuleRefused)
            .instance_id(instance_id)
            .task_id(task_id)
            .package_id(refused.package_id.as_str())
            .variable_name(refused.variable_name.as_str());
        if let Some(problem) = refused.problem {
            outcome = outcome.variable_problem(problem);
        }
        return Some(CandidateEligibility::Deferred {
            reason: DecisionReason {
                outcome,
                detail: format!(
                    "the declaration in force of the package {} does not take the value this \
                     task's rule carries for {}",
                    refused.package_id, refused.variable_name
                ),
            },
            next_wake_unix_ms: None,
        });
    }
    let variable_name = plan.excluded_by(task_id, instance_id)?;
    let outcome = Outcome::new(crate::codes::GoalValueCode::ExcludesRule)
        .instance_id(instance_id)
        .task_id(task_id)
        .variable_name(variable_name);
    Some(CandidateEligibility::Deferred {
        reason: DecisionReason {
            outcome,
            detail: format!(
                "the value set on the application for {variable_name} is not the one this task's \
                 rule carries"
            ),
        },
        next_wake_unix_ms: None,
    })
}

/// External runners R3 (the owner's direction of 12-27: an external program is only ever attached to
/// a configured application; `scheduling-blackout.md`, "Order of the deferrals", position 5b): the
/// deferral of a candidate whose task's package has an external step of a kind none of the external
/// runners attached to the application is of, with no wake of its own. What the package's steps name
/// is the remedy table's (`table`, [`crate::remedy::BuiltTable::external_runners`]), what the
/// application may use the configuration's in effect (`runners`): a runner attached to another
/// application, or to none, is not there for this one. The info `external_runner_not_attached` names
/// the application, the task, the package and the first such kind in the order of the package's
/// steps. Attaching one is an applied change of the configuration, which wakes the evaluation.
/// `None` for every other candidate, the fact refresh's included, and for a package the table could
/// not read: the run's own question about its runners is behind it. Read for the pair (`task_id` on
/// `instance_id`), so both looks ahead of the idle plan ask it as the closure does.
pub(crate) fn external_runner_deferral(
    runners: &actingcommand_runtime_config::ExternalRunners,
    table: Option<&crate::remedy::BuiltTable>,
    task_id: &str,
    instance_id: &str,
) -> Option<CandidateEligibility> {
    let (package_id, kinds) = table?.external_runners(task_id)?;
    let kind = kinds
        .iter()
        .find(|kind| runners.attached(kind, instance_id).is_none())?;
    let outcome = Outcome::new(actingcommand_runtime_config::ConfigCode::ExternalRunnerNotAttached)
        .instance_id(instance_id)
        .task_id(task_id)
        .package_id(package_id)
        .external_runner(kind.as_str());
    Some(CandidateEligibility::Deferred {
        reason: DecisionReason {
            outcome,
            detail: format!(
                "the package {package_id} has a step for an external runner of the kind {kind}, \
                 and none of that kind is attached to this application"
            ),
        },
        next_wake_unix_ms: None,
    })
}

/// Per instance, the highest `effective_milli` and the longest `aging_ms` over the ranked
/// Eligible or Selected decisions of one evaluation; an instance without one is absent.
fn instance_arbitration_ranks(
    evaluation: &PolicyEvaluation,
) -> BTreeMap<String, InstanceArbitrationRank> {
    let mut ranks = BTreeMap::<String, InstanceArbitrationRank>::new();
    for decision in &evaluation.decisions {
        if !matches!(
            decision.state,
            SchedulingDecisionState::Eligible | SchedulingDecisionState::Selected
        ) {
            continue;
        }
        let (Some(instance_id), Some(rank)) = (&decision.instance_id, &decision.rank) else {
            continue;
        };
        ranks
            .entry(instance_id.clone())
            .and_modify(|entry| {
                entry.utility_milli = entry.utility_milli.max(rank.effective_milli);
                entry.aging_ms = entry.aging_ms.max(rank.aging_ms);
            })
            .or_insert(InstanceArbitrationRank {
                utility_milli: rank.effective_milli,
                aging_ms: rank.aging_ms,
            });
    }
    ranks
}

/// Workflow #463 V2 fix round 1 (register §1.382): what "once" of `goal_value_not_applied` is
/// counted by: the application, the variable's name, its declaration's sha256 and the stored
/// value's sha256, so a person who replaces one value not applied by another is warned again.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct WarnedVariableValue {
    instance_id: String,
    variable_name: String,
    declaration_sha256: String,
    value_sha256: String,
}

/// LAT-A: how many completed runs a policy host's projections read from the ledger to confirm
/// them since it opened ([`PolicyHost::count_completed_run_read`]), confirmed or not, and what
/// those reads took, in microseconds on the lap clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ConfirmedRunReads {
    pub(crate) runs: u64,
    pub(crate) micros: u64,
}

impl ConfirmedRunReads {
    /// What was read after `earlier`, a reading of the same host's.
    pub(crate) const fn since(self, earlier: Self) -> Self {
        Self {
            runs: self.runs.saturating_sub(earlier.runs),
            micros: self.micros.saturating_sub(earlier.micros),
        }
    }
}

/// The policy half of the Runtime host.
///
/// Dispatch projection (Workflow #191 U5-F1):
/// - I-M: once the host is shared, whenever `HostShared.policy` is idle, `seen_dispatches`,
///   `dispatch_order`, `pinned_dispatches` and `control` equal what `recover_dispatches` would
///   rebuild from every policy dispatch event in the ledger. `eligibility`, `arbitration` and
///   `confirmed_runs` are memory-only and not part of it.
/// - I-W: once the host is shared, code that appends a policy dispatch event (intent, admitted,
///   rejected, completed, execution recorded) (a) takes `HostShared.policy` before the append
///   and holds it until the event is applied; (b) applies the appended event with the checks
///   recovery runs, and turns any apply error fatal and marks it before releasing the guard;
///   (c) when the append itself returns an error, so the ledger may or may not hold the event,
///   re-aligns the whole projection with `refresh_dispatches` inside the same guard, and
///   treats a failed refresh as in (b).
/// - Startup reconciliation runs before the host is shared and ends with a full refresh.
/// - Hence a reader that reads ledger position N and then takes the guard sees every policy
///   dispatch event up to N.
pub(crate) struct PolicyHost {
    store: CatalogStore,
    active: Option<LoadedCatalog>,
    /// LATENCY-B: the outcome keys the active catalog names of its tasks, read out of it once
    /// ([`Self::catalog_outcome_keys`]). Memory only; a host starts with none.
    outcome_keys: Mutex<OutcomeKeyMemo>,
    /// Workflow #361 A: every generation that was active, rebuilt from the ledger at open and
    /// extended by each published transition.
    lineage: CatalogLineage,
    cadence: PolicyCadenceState,
    seen_dispatches: BTreeMap<String, SeenDispatch>,
    dispatch_order: BTreeMap<u64, String>,
    pinned_dispatches: BTreeMap<String, CatalogGeneration>,
    detection_quota: DetectionQuotaState,
    /// #503 CYC-1 (register §1.526, ruling 2): the planning-signal store's answer for each signal
    /// id the last detection preview asked about, and for each signal recorded since. Memory only.
    /// The store's planning signals are written by this host alone and never removed, so an answer
    /// that names a signal stays true, and one that names none holds until this host records a
    /// signal of that id ([`Self::note_planning_signal_recorded`]). Each preview replaces it with
    /// the answers it used, so it holds one preview's ids at most.
    detection_signal_answers: BTreeMap<String, Option<PolicyPlanningSignalEventData>>,
    /// LATENCY-B: the ids of the clock-slot records the last clock-slot preview found written, and
    /// of each one written since ([`Self::note_planning_signal_recorded`]). Memory only. A written
    /// record is never removed, so nothing is asked about it again; an id the store did not hold is
    /// not kept, so every preview asks about it. Each preview replaces it with the ids it found, so
    /// it holds one preview's ids at most and what was written since.
    clock_slots_recorded: BTreeSet<String>,
    control: PolicyControlState,
    eligibility: EligibilityAges,
    /// Workflow #437 ORD-1c: the queue waits of the members of a device of several, memory only.
    queue_waits: QueueWaits,
    /// Memory-only arbitration input per instance (Workflow #308 slice 5c): the latest cycle
    /// that had an Eligible or Selected decision for the instance sets its entry.
    arbitration: BTreeMap<String, InstanceArbitrationRank>,
    /// Memory-only confirmation cache (Workflow #313 goal 5, #317 item F; LAT-A: the outcome too):
    /// per pair of the task id a run was dispatched under and its instance, the completed run the
    /// ledger confirmed and the whole outcome it confirmed for it (its terminal sequence in it). A
    /// host starts with none.
    confirmed_runs: BTreeMap<
        (String, String),
        (
            CompletedPolicyRunIdentity,
            actingcommand_contract::AuthoritativeSchedulingOutcome,
        ),
    >,
    /// LAT-A: what the projections read to confirm them. Memory only.
    confirmed_run_reads: ConfirmedRunReads,
    /// Workflow #369 E3 (#670 safety net): the dispatches this start could not settle. They
    /// stay open, out of the pending settlements and the active workloads; a later start that
    /// settles them leaves them out of this set.
    quarantined_dispatches: BTreeSet<String>,
    /// Workflow #411 B15 R4 (model-b15 §7.8, §9.1): the remedy table, the outcome keys of the
    /// runs of tasks that declare a remedy, and the remedy signals recorded. Memory only; the
    /// runs of the remedy journal are `seen_dispatches`.
    remedies: crate::remedy::RemedyState,
    /// Workflow #405 D1: the random delays drawn per pair. Memory only; a host starts with none.
    random_delays: RandomDelayTable,
    /// Workflow #386 SR-6b, MCP-19a (register §1.143 M19A-2): the latest evaluated cycle's
    /// not-run explanation. Memory only; a host starts with none.
    explanation: crate::schedule_explanation::ScheduleExplanationTable,
    /// IDLE-3 (#447, register §1.332): the policy's own dispatches as the latest evaluated cycle
    /// read its inputs, replaced with its explanation ([`Self::idle_runs_counted`]). Memory only;
    /// a host starts with none.
    idle_read: Option<IdleDispatchRead>,
    /// Workflow #427-B: `performance.pacing.max_concurrent_runs` as the host started
    /// (`set_max_concurrent_runs`); `None`, no limit.
    max_concurrent_runs: Option<u16>,
    /// Workflow #422 LN-3 (`contracts/ledger-observer.md` §11.3): per index key of the decision
    /// memory, the value record the ledger holds as its latest. Workflow #422 LN-4: empty on a
    /// start that seeds, so its reconciliation writes one record per key.
    recorded_values: BTreeMap<String, PolicyValueRecord>,
    /// Workflow #422 LN-4: whether `recorded_values` holds the complete decision memory as of
    /// `values_through`, the sequence of the latest value record (loaded, or seeded and written
    /// since), so a re-alignment rebuilds the decision memory from them.
    values_loaded: bool,
    values_through: u64,
    /// Workflow #422 LN-4 (coordinator ruling 2, 10-26): the (task, instance) pairs whose earlier
    /// admitted dispatches the journal no longer holds (pruned, or not loaded), so a projection
    /// at an older position reads the history on demand.
    pruned_pairs: BTreeSet<(String, String)>,
    /// Workflow #386 SR-2b-1: the `policy_rerun_exhausted` records of settled runs not recorded
    /// yet (`take_rerun_signals`). Memory only.
    rerun_signals: Vec<PolicyPlanningSignalEventData>,
    /// PAUSE-LOUD (`contracts/policy-suspension.md`, "Telling a pause"): the pause signals of the
    /// execution records committed since they were last taken (`take_pause_signals`). Memory only.
    pause_signals: Vec<PolicyPlanningSignalEventData>,
    /// Workflow #386 SR-2b-2: the owed reruns' exhaustions, stage watches and recorded
    /// `policy_rerun_*` records. Memory only.
    reruns: rerun::RerunState,
    /// SS-4 (register §1.231): the no-progress guard's captured bases and armed guards, per
    /// (task, instance). Memory only; a host starts with none.
    no_progress: NoProgressMemory,
    /// SS-2h (register §1.289): the capped episodes of the valued pools, per (instance, pool),
    /// with their rounds' frozen orders. SCHED-C1d (register §1.299): a start restores them from
    /// the tagged program fact `host.capped_episodes` ([`Self::restore_capped_episodes`]).
    capped: CappedMemory,
    /// SCHED-C1d: what `host.capped_episodes` holds of `capped`, and the start anchor it is
    /// recorded under.
    capped_kept: CappedKept,
    /// #428 S168-LB1a (`contracts/instance-fact-store.md`, "Left out of the projection"): per fact
    /// identity, the record (the event that published it) whose `policy_fact_rows_exceeded` this
    /// start recorded. Memory only, nothing on disk: a restart warns once more.
    rows_exceeded_warned:
        BTreeMap<(actingcommand_contract::FactScope, String), actingcommand_contract::EventId>,
    /// Workflow #438 HELD-1 (register §1.322 HELD-R6): the holds this start reported and has not
    /// ended. Memory only; a host starts with none, and no decision reads it.
    held: held::HeldMemory,
    /// Workflow #463 V2 (register §1.382): each (instance, variable name, declaration sha256)
    /// whose `goal_value_not_applied` this start wrote; fix round 1: with the stored value's
    /// sha256. Memory only, nothing on disk: a restart writes it once more.
    variable_warned: BTreeSet<WarnedVariableValue>,
    /// Workflow #463 V2 fix round 2: each (instance, package, state of the package's files) whose
    /// `goal_value_package_unreadable` this start wrote. Memory only: a restart writes it once
    /// more.
    unread_variables_warned: BTreeSet<(String, String, String)>,
    /// Workflow #463 V2: the `goal_value_not_applied` warnings (fix round 2: and the
    /// `goal_value_package_unreadable` ones) the last evaluations decided and the cycle's recorder
    /// has not taken yet ([`Self::take_variable_warnings`]).
    variable_warnings: Vec<Outcome>,
    /// #484 IDLE-W2 fix round 1 (review-1845): the failures of the idle plan's look ahead that do
    /// not stop the Runtime, which the evaluations since the last call met and the cycle has not
    /// taken yet ([`Self::take_idle_look_ahead_failures`]); the candidate each was read for was
    /// counted as before, due. Memory only.
    idle_look_ahead_failures: Vec<Outcome>,
    /// Workflow #463 V3 (register §1.383): the remedy parameters the last evaluation's remedy plan
    /// resolved, its `policy_dispatch_parameters` per (task, instance) before the variable values
    /// joined it, which the goal page shows read-only. Memory only; none before an evaluation.
    resolved_parameters: BTreeMap<(String, String), DecisionReason>,
    /// #503 CYC-2 (register §1.528, ruling 2): the end of the activity window each run of the
    /// remedy journal was admitted in, by its decision, read from its own catalog generation the
    /// first time the journal holds it. A run's generation and admission never change, so neither
    /// does the end; the journal's last build keeps the runs it holds. Memory only.
    remedy_window_ends: Mutex<BTreeMap<String, u64>>,
    /// #455 RR3e ruling 2 (register §1.560; `contracts/scheduling/README.md`, "The list's
    /// reader"): by instance alias and list key, the task whose scheduled run published the list's
    /// latest record this start saw published by such a run, with that record's
    /// `source_snapshot_id` ([`Self::note_list_reader`]). Memory only, nothing on disk: after a
    /// start a list has no reader until a scheduled run publishes it again.
    list_readers: BTreeMap<(String, String), NotedListReader>,
    /// #455 RR4b-2 (register §1.562; `contracts/runtime-interface.md`, "The goal page's needs and
    /// lines"): what the latest evaluated cycle's evaluation handed out of the needs it was given,
    /// replaced with its explanation ([`Self::kept_goal_needs`]). Memory only; a host starts with
    /// none.
    goal_needs: Option<crate::goal_page_needs::KeptGoalNeeds>,
    /// #503 REFRESH-MISS (the coordinator's rulings of 12-05, rule 3): the ledger sequence of the
    /// latest admission the dispatch journal held when the scheduler workbench's check last found
    /// a game in use's package files changed ([`Self::note_package_files_changed`]); the fact
    /// refresh runs admitted at or before it are none of the runs a key's wait counts
    /// ([`Self::refresh_runs`]). Memory only; a host starts with none.
    refresh_files_changed_through: Option<u64>,
}

/// #455 RR3e ruling 2: the task a scheduled run of which published a list record, and that
/// record's `source_snapshot_id`, which names the run.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NotedListReader {
    task_id: String,
    source_snapshot_id: String,
}

/// #455 RR3e fix round 1 (register §1.560, ruling 5): what a scheduled run's note of a list's
/// reader replaced, which a refused publication of the list puts back
/// ([`PolicyHost::restore_list_reader`]).
#[derive(Debug)]
pub(crate) struct ListReaderNote {
    /// The list's instance alias and key.
    list: (String, String),
    /// The note the list had before, if any.
    previous: Option<NotedListReader>,
}

/// SCHED-C1d (register §1.299 SC1-11): what the host recorded of the capped episodes as
/// `host.capped_episodes`, so that a cycle that changed none records nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CappedKept {
    /// The start anchor the fact's writer row names: this start's own start event (#405 N-2, as
    /// `host.idle_state`'s); none before the start's restore.
    anchor: Option<u64>,
    /// The episodes the fact holds as this start last recorded, or tried to record, them; `None`
    /// while it holds what an earlier start recorded, which this start records again under its
    /// own anchor. A start that found no fact holds none: `Some` of no episode, so a Runtime that
    /// never has an episode records nothing.
    recorded: Option<Vec<KeptEpisode>>,
}

impl Default for CappedKept {
    fn default() -> Self {
        Self {
            anchor: None,
            recorded: Some(Vec::new()),
        }
    }
}

/// Workflow #522 BOOK-B4a-3 (`contracts/runtime-fact-store.md`, `host.capped_episodes`): whether the
/// recorded episode `recorded` still tells a start what `now` would: it is `now`, or the two differ
/// only in the number, the start and the starting reading of a round whose every member was passed,
/// each by the same gate. Such a round is over: the next evaluation ends it and begins the next one
/// from the amounts then, whichever of the two it goes on from. While a gate refuses every member at
/// every evaluation, each one begins and ends a round so, which is no change worth a record.
fn still_recorded(recorded: &KeptEpisode, now: &KeptEpisode) -> bool {
    if recorded == now {
        return true;
    }
    let (Some(before), Some(again)) = (&recorded.round, &now.round) else {
        return false;
    };
    recorded.instance_id == now.instance_id
        && recorded.pool_id == now.pool_id
        && recorded.number == now.number
        && recorded.consumers == now.consumers
        && before.order == again.order
        && again.order.iter().all(|member| member.passed)
}

/// Workflow #422 LN-4: the dispatch journal while it is rebuilt.
#[derive(Default)]
struct DispatchJournal {
    seen: BTreeMap<String, SeenDispatch>,
    order: BTreeMap<u64, String>,
    pruned: BTreeSet<(String, String)>,
}

impl DispatchJournal {
    /// [`prune_journal`]; `recorded_through` as there.
    fn prune(&mut self, recorded_through: Option<u64>) {
        prune_journal(
            &mut self.seen,
            &mut self.order,
            &mut self.pruned,
            recorded_through,
        );
    }
}

/// Workflow #422 LN-4 (coordinator ruling 2, 10-26; LEAN-L model §3.1 "bounded, none by event
/// count"): what the dispatch journal keeps per (task, instance) pair: every open dispatch, the
/// pair's latest intent (the not-run explanation names its state) and its latest
/// [`REMEDY_JOURNAL_MAX_RUNS`] admitted dispatches, which hold the latest completed one and the
/// remedy journal's runs. The rest is read on demand. A pair that loses an admitted dispatch is
/// noted in `pruned`.
///
/// UNSET-2 (register §1.296): with `recorded_through`, the position of the value records the
/// journal loaded or wrote, a dispatch completed after it is kept too, because the decision
/// memory's re-alignment applies the dispatch records after that position to the dispatches the
/// journal holds (`refresh_dispatch_tail`). Only a late settlement completes outside the bound:
/// one of a task of the remedy journal, whose value record names every admitted run the journal
/// keeps, after more than [`REMEDY_JOURNAL_MAX_RUNS`] later runs of its pair. It is pruned at the
/// first pruning after a value record past its completion.
fn prune_journal(
    seen: &mut BTreeMap<String, SeenDispatch>,
    order: &mut BTreeMap<u64, String>,
    pruned: &mut BTreeSet<(String, String)>,
    recorded_through: Option<u64>,
) {
    let mut pairs = BTreeMap::<(String, String), (Vec<u64>, u64)>::new();
    for dispatch in seen.values() {
        let entry = pairs
            .entry((
                dispatch.data.task_id.clone(),
                dispatch.data.instance_id.clone(),
            ))
            .or_default();
        entry.1 = entry.1.max(dispatch.intent_sequence);
        if let Some(sequence) = dispatch.admitted_sequence {
            entry.0.push(sequence);
        }
    }
    let bounds = pairs
        .into_iter()
        .map(|(pair, (mut runs, latest_intent))| {
            runs.sort_unstable();
            let oldest_kept = runs
                .get(runs.len().saturating_sub(REMEDY_JOURNAL_MAX_RUNS))
                .copied();
            (pair, (oldest_kept, latest_intent))
        })
        .collect::<BTreeMap<_, _>>();
    // Workflow #429 R-6b: a pair whose latest completed run is a stopped one keeps its latest
    // run that settled, which its projections still read.
    let behind_a_stop = settled_behind_a_stop(seen);
    let removed = seen
        .iter()
        .filter(|(_, dispatch)| {
            matches!(
                dispatch.lifecycle,
                DispatchLifecycle::Rejected | DispatchLifecycle::Completed
            )
        })
        .filter_map(|(decision_id, dispatch)| {
            let pair = (
                dispatch.data.task_id.clone(),
                dispatch.data.instance_id.clone(),
            );
            let (oldest_kept, latest_intent) = bounds.get(&pair).copied()?;
            let kept = dispatch.intent_sequence == latest_intent
                || dispatch
                    .admitted_sequence
                    .is_some_and(|sequence| oldest_kept.is_some_and(|oldest| sequence >= oldest))
                || recorded_through.is_some_and(|through| {
                    dispatch
                        .completed_sequence
                        .is_some_and(|completed| completed > through)
                })
                || behind_a_stop.contains(&dispatch.intent_sequence);
            (!kept).then(|| {
                (
                    decision_id.clone(),
                    dispatch.intent_sequence,
                    dispatch.admitted_sequence.is_some(),
                    pair,
                )
            })
        })
        .collect::<Vec<_>>();
    for (decision_id, intent_sequence, admitted, pair) in removed {
        seen.remove(&decision_id);
        order.remove(&intent_sequence);
        if admitted {
            pruned.insert(pair);
        }
    }
}

/// Workflow #422 LN-4 (coordinator ruling 2, 10-26): the consecutive failed runs of the pair of
/// `dispatch` through it as it completes: 0 after a success, otherwise one more than through the
/// pair's previous completed dispatch in `seen` (the journal never prunes a pair's latest
/// completed dispatch). UNSET-2 (register §1.296, rulings L1 and L2): the previous one is the
/// pair's latest other completed dispatch in admission order ([`admission_order`]), and a late
/// settlement (`settled_late`) is not a failure of its pair: it keeps that dispatch's count, as
/// if its run did not exist. Workflow #429 R-6b (register §1.314 R6B-6): neither is a stopped
/// run, which is no success either: it keeps that dispatch's count too, so a later run counts
/// on from the pair's previous success or failure.
fn failures_through(
    seen: &BTreeMap<String, SeenDispatch>,
    decision_id: &str,
    dispatch: &SeenDispatch,
) -> u64 {
    let failed = matches!(
        dispatch
            .execution
            .as_ref()
            .map(|execution| &execution.outcome),
        Some(PolicyExecutionOutcome::Failed { .. })
    );
    // MAINT-HOLD (H7 points 2 and 5): a run a maintenance page ended, settled by a condition, is
    // no failure of its pair in a row either (a fact refresh's rest reads this count): it keeps
    // the previous dispatch's count, as a stopped run does.
    let stopped = is_stopped(dispatch) || settled_by_maintenance(dispatch);
    if !failed && !stopped {
        return 0;
    }
    let previous = seen
        .iter()
        .filter(|(other_id, other)| {
            other_id.as_str() != decision_id
                && other.data.task_id == dispatch.data.task_id
                && other.data.instance_id == dispatch.data.instance_id
                && other.completed_sequence.is_some()
        })
        .max_by_key(|(_, other)| admission_order(other))
        .and_then(|(_, other)| other.failures)
        .unwrap_or(0);
    if dispatch.settled_late || stopped {
        previous
    } else {
        previous.saturating_add(1)
    }
}

/// MAINT-HOLD (H7): whether `dispatch`'s execution record is a failure a maintenance page ended
/// that its settlement settled by a condition (`crate::policy_control::maintenance_end`), read
/// from the record alone.
fn settled_by_maintenance(dispatch: &SeenDispatch) -> bool {
    matches!(
        dispatch
            .execution
            .as_ref()
            .map(|execution| &execution.outcome),
        Some(PolicyExecutionOutcome::Failed { failure })
            if failure.condition.is_some()
                && crate::policy_control::maintenance_end(&failure.outcome)
    )
}

/// Workflow #429 R-6b (register §1.314 R6B-3): whether `dispatch`'s execution record is the
/// `stopped` result of a run a `StopInstanceRun` stopped.
fn is_stopped(dispatch: &SeenDispatch) -> bool {
    matches!(
        dispatch
            .execution
            .as_ref()
            .map(|execution| &execution.outcome),
        Some(PolicyExecutionOutcome::Stopped { .. })
    )
}

/// Workflow #429 R-6b (register §1.314 R6B-6): per (task, instance) pair whose latest completed
/// dispatch in admission order ([`admission_order`]) is a stopped run, the intent sequence of
/// its latest completed dispatch that settled (a success or a failure): the run its task
/// snapshot's `last_duration_ms` and `failure_streak` and its settlement facts still describe,
/// which the journal therefore keeps and the pair's value record names. Empty while the ledger
/// holds no stopped record, so the journal and the value records are as before.
fn settled_behind_a_stop(seen: &BTreeMap<String, SeenDispatch>) -> BTreeSet<u64> {
    let mut latest = BTreeMap::<(&str, &str), &SeenDispatch>::new();
    let mut settled = BTreeMap::<(&str, &str), &SeenDispatch>::new();
    for dispatch in seen.values() {
        if dispatch.completed_sequence.is_none() {
            continue;
        }
        let pair = (
            dispatch.data.task_id.as_str(),
            dispatch.data.instance_id.as_str(),
        );
        let order = admission_order(dispatch);
        if latest
            .get(&pair)
            .is_none_or(|current| admission_order(current) < order)
        {
            latest.insert(pair, dispatch);
        }
        if !is_stopped(dispatch)
            && settled
                .get(&pair)
                .is_none_or(|current| admission_order(current) < order)
        {
            settled.insert(pair, dispatch);
        }
    }
    latest
        .into_iter()
        .filter(|(_, dispatch)| is_stopped(dispatch))
        .filter_map(|(pair, _)| settled.get(&pair).map(|dispatch| dispatch.intent_sequence))
        .collect()
}

/// Workflow #422 LN-4 (register §1.184 LN4-7): per (task, instance), the dispatches its value
/// record names, in intent order: every open one, the latest completed one and, for a task of
/// the remedy journal (`remedy_task`), every admitted one the journal keeps. UNSET-2 (register
/// §1.296, ruling L1): the latest completed one in admission order ([`admission_order`]), so a
/// late settlement never stands for a pair that ran after it.
fn journal_records_of(
    seen: &BTreeMap<String, SeenDispatch>,
    remedy_task: &dyn Fn(&str) -> bool,
) -> BTreeMap<(String, String), Vec<PolicyJournalDispatchRecord>> {
    let mut latest_completed = BTreeMap::<(&str, &str), (Option<u64>, u64)>::new();
    for dispatch in seen.values() {
        if dispatch.completed_sequence.is_none() {
            continue;
        }
        let pair = (
            dispatch.data.task_id.as_str(),
            dispatch.data.instance_id.as_str(),
        );
        let order = admission_order(dispatch);
        if latest_completed
            .get(&pair)
            .is_none_or(|latest| *latest < order)
        {
            latest_completed.insert(pair, order);
        }
    }
    // Workflow #429 R-6b: behind a stopped latest run, the pair's latest run that settled too.
    let behind_a_stop = settled_behind_a_stop(seen);
    let mut records = BTreeMap::<(String, String), Vec<PolicyJournalDispatchRecord>>::new();
    for dispatch in seen.values() {
        let pair = (
            dispatch.data.task_id.as_str(),
            dispatch.data.instance_id.as_str(),
        );
        let named = matches!(
            dispatch.lifecycle,
            DispatchLifecycle::Intent | DispatchLifecycle::Admitted
        ) || latest_completed
            .get(&pair)
            .is_some_and(|(_, intent)| *intent == dispatch.intent_sequence)
            || behind_a_stop.contains(&dispatch.intent_sequence)
            || (dispatch.admitted_sequence.is_some()
                && remedy_task(dispatch.data.task_id.as_str()));
        if !named {
            continue;
        }
        records
            .entry((pair.0.to_owned(), pair.1.to_owned()))
            .or_default()
            .push(PolicyJournalDispatchRecord {
                intent_sequence: dispatch.intent_sequence,
                admitted_sequence: dispatch.admitted_sequence,
                completed_sequence: dispatch.completed_sequence,
                failures: dispatch.completed_sequence.and(dispatch.failures),
            });
    }
    for dispatches in records.values_mut() {
        dispatches.sort_by_key(|dispatch| dispatch.intent_sequence);
    }
    records
}

/// Workflow #422 LN-4: the record of `event_type` at `sequence`, by one point read.
fn read_record_at(
    ledger: &GlobalLedger,
    sequence: u64,
    event_type: EventType,
) -> RuntimeHostResult<PersistedEvent> {
    let mut events = ledger
        .query_page(
            EventQuery {
                from_sequence: Some(sequence),
                to_sequence: Some(sequence),
                event_type: Some(event_type),
                ..EventQuery::default()
            },
            sequence.saturating_sub(1),
            sequence,
            2,
        )
        .map_err(|_| {
            fatal(
                HostCode::PolicyRecoveryFailed,
                HostLocation::RecoverPolicyDispatches,
            )
        })?;
    match (events.pop(), events.is_empty()) {
        (Some(event), true) if event.sequence() == sequence => Ok(event),
        _ => Err(fatal(
            HostCode::PolicyRecoveryFailed,
            HostLocation::RecoverPolicyDispatches,
        )),
    }
}

/// Workflow #422 LN-4 (coordinator ruling 2, 10-26; LEAN-L model §3.2 step 5): the dispatch
/// journal from the dispatches the pairs' value records name. Each dispatch's intent, admission
/// and completion are point reads by the sequences its record names; its execution, which the
/// record does not name, is read among the executions between its admission and its completion
/// (an open dispatch's: through `through`, the records' position; a later one is in the tail
/// the start reads after it). They are applied in ledger order with the checks recovery runs
/// (R1 to R11), and each completed dispatch takes the failure count its record holds. Every pair
/// with a completed dispatch counts as pruned: its earlier history is not read.
fn load_dispatch_journal(
    store: &CatalogStore,
    ledger: &GlobalLedger,
    records: &BTreeMap<String, PolicyValueRecord>,
    through: u64,
) -> RuntimeHostResult<DispatchJournal> {
    let mut events = Vec::new();
    let mut failures = BTreeMap::<u64, u64>::new();
    let mut pruned = BTreeSet::new();
    for record in records.values() {
        let PolicyValueRecord::Control(state) = record else {
            continue;
        };
        for dispatch in &state.dispatches {
            let intent = read_record_at(
                ledger,
                dispatch.intent_sequence,
                EventType::PolicyDispatchIntent,
            )?;
            let EventPayload::Policy(PolicyPayload::DispatchIntent(payload)) = intent.payload()
            else {
                return Err(fatal(
                    HostCode::PolicyRecoveryFailed,
                    HostLocation::RecoverPolicyDispatches,
                ));
            };
            let decision_id = payload.decision_id().to_owned();
            events.push(intent);
            if let Some(admitted) = dispatch.admitted_sequence {
                events.push(read_record_at(
                    ledger,
                    admitted,
                    EventType::PolicyDispatchAdmitted,
                )?);
                let executions_through = dispatch.completed_sequence.unwrap_or(through);
                if executions_through > admitted {
                    events.extend(
                        read_event_types_after(
                            ledger,
                            &[EventType::PolicyExecutionRecorded],
                            admitted,
                            executions_through,
                            RECOVERY_PAGE_EVENTS,
                        )
                        .map_err(|_| {
                            fatal(
                                HostCode::PolicyRecoveryFailed,
                                HostLocation::RecoverPolicyDispatches,
                            )
                        })?
                        .into_iter()
                        .filter(|event| {
                            matches!(
                                event.payload(),
                                EventPayload::Policy(PolicyPayload::ExecutionRecorded(execution))
                                    if execution.decision_id() == decision_id
                            )
                        }),
                    );
                }
            }
            if let Some(completed) = dispatch.completed_sequence {
                // Earlier runs of the pair may precede it; they are not read.
                pruned.insert((state.task_id.clone(), state.instance_id.clone()));
                events.push(read_record_at(
                    ledger,
                    completed,
                    EventType::PolicyDispatchCompleted,
                )?);
                failures.insert(
                    dispatch.intent_sequence,
                    dispatch.failures.ok_or_else(|| {
                        fatal(
                            HostCode::PolicyRecoveryFailed,
                            HostLocation::RecoverPolicyDispatches,
                        )
                    })?,
                );
            }
        }
    }
    events.sort_by_key(PersistedEvent::sequence);
    let mut journal = DispatchJournal::default();
    let mut control = PolicyControlState::default();
    for event in &events {
        apply_dispatch_event(
            store,
            LateReads::Fatal(ledger),
            &mut journal,
            &mut control,
            u64::MAX,
            false,
            event,
        )?;
    }
    for (intent_sequence, count) in failures {
        let dispatch = journal
            .order
            .get(&intent_sequence)
            .and_then(|decision_id| journal.seen.get_mut(decision_id))
            .ok_or_else(|| {
                fatal(
                    HostCode::PolicyRecoveryFailed,
                    HostLocation::RecoverPolicyDispatches,
                )
            })?;
        dispatch.failures = Some(count);
    }
    journal.pruned = pruned;
    Ok(journal)
}

/// The policy dispatch event types the journal replays (Workflow #381 R4a: each on its own index).
const DISPATCH_EVENT_TYPES: [EventType; 5] = [
    EventType::PolicyDispatchIntent,
    EventType::PolicyDispatchAdmitted,
    EventType::PolicyDispatchRejected,
    EventType::PolicyDispatchCompleted,
    EventType::PolicyExecutionRecorded,
];

/// Workflow #422 LN-4: the `state` keys of the decision memory (`contracts/ledger-observer.md`
/// §11.1).
const DECISION_MEMORY_PREFIXES: [&str; 2] = ["decision_memory/", "activity_memory/"];

/// Workflow #422 LN-4: the decision memory as its value records hold it.
struct LoadedDecisionMemory {
    control: PolicyControlState,
    records: BTreeMap<String, PolicyValueRecord>,
    /// The sequence of the latest record.
    through: u64,
}

/// Workflow #422 LN-4 (LEAN-L model §1.2 H-e, §3.2 step 5; `contracts/ledger-observer.md` §11.5):
/// the decision memory from the records the `decision_memory/` and `activity_memory/` rows name,
/// applied in ledger order with the value records' reducer.
fn load_decision_memory(ledger: &GlobalLedger) -> RuntimeHostResult<LoadedDecisionMemory> {
    let rows = crate::tagged_state::index_records(
        ledger,
        LedgerIndexRole::State,
        &DECISION_MEMORY_PREFIXES,
    )?;
    let mut loaded = LoadedDecisionMemory {
        control: PolicyControlState::default(),
        records: BTreeMap::new(),
        through: 0,
    };
    for row in rows.records {
        let record = match row.event.payload() {
            EventPayload::Policy(PolicyPayload::ControlStateRecorded(payload)) => {
                PolicyValueRecord::Control(Box::new(payload.state().clone()))
            }
            EventPayload::Policy(PolicyPayload::ActivityStateRecorded(payload)) => {
                PolicyValueRecord::Activity(payload.state().clone())
            }
            _ => {
                return Err(fatal(
                    HostCode::PolicyRecoveryFailed,
                    HostLocation::RecoverPolicyControl,
                ));
            }
        };
        loaded.control.apply_value_record(&record)?;
        loaded.through = loaded.through.max(row.event.sequence());
        loaded.records.insert(row.key, record);
    }
    Ok(loaded)
}

/// Workflow #463 U1b fix round 2 (`contracts/ledger-observer.md` §11.5, "Without the marker"):
/// each pair's break-in as the latest value record the index names for it holds it, by (task,
/// instance); a pair whose record holds none is left out. A replay of the dispatch records
/// rebuilds no break-in (a success does not name the content it ran), so a start that seeds and a
/// re-alignment before the seeding take it from here, as a loading start loads it.
fn recorded_break_ins(
    ledger: &GlobalLedger,
) -> RuntimeHostResult<BTreeMap<(String, String), actingcommand_contract::PolicyBreakInRecord>> {
    let rows = crate::tagged_state::index_records(
        ledger,
        LedgerIndexRole::State,
        &[DECISION_MEMORY_PREFIXES[0]],
    )?;
    let mut break_ins = BTreeMap::new();
    for row in rows.records {
        let EventPayload::Policy(PolicyPayload::ControlStateRecorded(payload)) =
            row.event.payload()
        else {
            return Err(fatal(
                HostCode::PolicyRecoveryFailed,
                HostLocation::RecoverPolicyControl,
            ));
        };
        let state = payload.state();
        if let Some(break_in) = &state.break_in {
            break_ins.insert(
                (state.task_id.clone(), state.instance_id.clone()),
                break_in.clone(),
            );
        }
    }
    Ok(break_ins)
}

/// PAUSE-LOUD (`contracts/policy-suspension.md`, "Telling a pause"): a pair the decision memory
/// holds paused, as a start reads it to tell its pause ([`PolicyHost::held_pauses`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HeldPause {
    pub(crate) task_id: String,
    /// The instance's alias.
    pub(crate) instance_id: String,
    /// The dispatch whose settlement paused the pair.
    pub(crate) decision_id: String,
    /// The pause's `signal:task_pause:held:` id, from the three above.
    pub(crate) signal_id: String,
    /// The signal the execution record of the paused dispatch makes; `None` when the dispatch
    /// journal holds no such record of the same pair.
    pub(crate) signal: Option<PolicyPlanningSignalEventData>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct DetectionQuotaState {
    windows: BTreeMap<(String, String), DetectionQuotaUsage>,
    recency: VecDeque<(String, String)>,
}

impl PolicyHost {
    /// Workflow #422 LN-4 (LEAN-L model §3.2 step 5, §3.6): `tagged` says whether the decision
    /// memory loads from its value records or is rebuilt from the dispatch history once, for the
    /// start's reconciliation to seed one record per key.
    pub(crate) fn open(
        state_root: &Path,
        state: Arc<RuntimeStateStore>,
        ledger: &GlobalLedger,
        cadence: PolicyCadence,
        events: &crate::events::RuntimeEvents,
        tagged: TaggedStart,
    ) -> RuntimeHostResult<Self> {
        let store = CatalogStore::open(state_root, state)?;
        store.migrate_legacy_active_pointer(ledger, events)?;
        let (active, lineage) = store.load_verified_active(ledger)?;
        let mut host = Self {
            store,
            active,
            outcome_keys: Mutex::new(OutcomeKeyMemo::default()),
            lineage,
            cadence: PolicyCadenceState::new(cadence)?,
            seen_dispatches: BTreeMap::new(),
            dispatch_order: BTreeMap::new(),
            pinned_dispatches: BTreeMap::new(),
            detection_quota: DetectionQuotaState::default(),
            detection_signal_answers: BTreeMap::new(),
            clock_slots_recorded: BTreeSet::new(),
            control: PolicyControlState::default(),
            eligibility: EligibilityAges::default(),
            queue_waits: QueueWaits::default(),
            arbitration: BTreeMap::new(),
            confirmed_runs: BTreeMap::new(),
            confirmed_run_reads: ConfirmedRunReads::default(),
            quarantined_dispatches: BTreeSet::new(),
            remedies: crate::remedy::RemedyState::default(),
            random_delays: RandomDelayTable::default(),
            explanation: crate::schedule_explanation::ScheduleExplanationTable::default(),
            idle_read: None,
            max_concurrent_runs: None,
            recorded_values: BTreeMap::new(),
            values_loaded: false,
            values_through: 0,
            pruned_pairs: BTreeSet::new(),
            rerun_signals: Vec::new(),
            pause_signals: Vec::new(),
            reruns: rerun::RerunState::default(),
            no_progress: NoProgressMemory::default(),
            capped: CappedMemory::default(),
            capped_kept: CappedKept::default(),
            rows_exceeded_warned: BTreeMap::new(),
            held: held::HeldMemory::default(),
            variable_warned: BTreeSet::new(),
            unread_variables_warned: BTreeSet::new(),
            variable_warnings: Vec::new(),
            idle_look_ahead_failures: Vec::new(),
            resolved_parameters: BTreeMap::new(),
            remedy_window_ends: Mutex::new(BTreeMap::new()),
            list_readers: BTreeMap::new(),
            goal_needs: None,
            refresh_files_changed_through: None,
        };
        match tagged {
            // Workflow #422 LN-4 (§11.6): no record counts as written, so the start's
            // reconciliation writes one value record per key of the replayed state.
            TaggedStart::Seed => {
                host.recover_dispatches(ledger, PolicyControlState::default(), 0)?;
                host.recover_planning_signals(ledger)?;
            }
            // Workflow #422 LN-4 (coordinator ruling 2, 10-26): the dispatch journal loads from
            // the dispatches the records name, and only the dispatch records after the records'
            // position are read (`refresh_dispatch_tail`), which rebuilds the decision memory
            // from the records too.
            TaggedStart::Load { marker } => {
                let loaded = load_decision_memory(ledger)?;
                let through = loaded.through.max(marker);
                let journal = load_dispatch_journal(&host.store, ledger, &loaded.records, through)?;
                host.pinned_dispatches = host.pinned_of(&journal.seen)?;
                host.seen_dispatches = journal.seen;
                host.dispatch_order = journal.order;
                host.pruned_pairs = journal.pruned;
                host.control = loaded.control;
                host.recorded_values = loaded.records;
                host.values_loaded = true;
                host.values_through = through;
                host.refresh_dispatch_tail(ledger)?;
                host.recover_planning_signals(ledger)?;
                let current = host.current_value_records()?;
                host.recorded_values
                    .retain(|key, _| current.contains_key(key));
            }
        }
        Ok(host)
    }

    /// Workflow #422 LN-4 (§11.6): the seeding wrote one record of every key the decision memory
    /// holds, so every change through the ledger position `through` is in the records; a
    /// re-alignment rebuilds the decision memory from them from now on.
    pub(crate) fn mark_values_seeded(&mut self, through: u64) -> RuntimeHostResult<()> {
        if !self.changed_value_records()?.is_empty() {
            return Err(fatal(
                HostCode::PolicyRecoveryFailed,
                HostLocation::RecoverPolicyControl,
            ));
        }
        self.values_loaded = true;
        self.values_through = self.values_through.max(through);
        Ok(())
    }

    /// Workflow #422 LN-4: the keys of the decision memory the ledger holds a record of.
    pub(crate) fn recorded_value_count(&self) -> usize {
        self.recorded_values.len()
    }

    /// Workflow #422 LN-4, tests: the complete decision memory as value records, and the size of
    /// the dispatch journal.
    #[cfg(test)]
    pub(crate) fn decision_memory_for_test(
        &self,
    ) -> RuntimeHostResult<(BTreeMap<String, PolicyValueRecord>, usize)> {
        Ok((self.current_value_records()?, self.seen_dispatches.len()))
    }

    /// Workflow #422 LN-3 (`contracts/ledger-observer.md` §11.3): the value record of every key
    /// of the decision memory whose state changed since its latest record, with the key's
    /// complete state, in key order. A key the state no longer holds means a replay lost state
    /// its records hold, which is fatal.
    pub(crate) fn changed_value_records(
        &self,
    ) -> RuntimeHostResult<Vec<(String, PolicyValueRecord)>> {
        let current = self.current_value_records()?;
        if self
            .recorded_values
            .keys()
            .any(|key| !current.contains_key(key))
        {
            return Err(fatal(
                HostCode::PolicyRecoveryFailed,
                HostLocation::RecoverPolicyControl,
            ));
        }
        Ok(current
            .into_iter()
            .filter(|(key, record)| self.recorded_values.get(key) != Some(record))
            .collect())
    }

    /// Workflow #422 LN-3: the ledger took `record` as the latest value record of `key`, at
    /// `sequence`.
    pub(crate) fn note_value_recorded(
        &mut self,
        key: String,
        record: PolicyValueRecord,
        sequence: u64,
    ) {
        self.recorded_values.insert(key, record);
        self.values_through = self.values_through.max(sequence);
    }

    fn current_value_records(&self) -> RuntimeHostResult<BTreeMap<String, PolicyValueRecord>> {
        Ok(self.control.value_records(
            &self.open_dispatch_clocks()?,
            &self.journal_records(&self.seen_dispatches),
        ))
    }

    /// Workflow #422 LN-4 (register §1.184 LN4-7): the dispatches each pair's value record names
    /// of `seen`; a task of the remedy journal (one that declares a remedy or provides a
    /// capability) has its runs named.
    fn journal_records(
        &self,
        seen: &BTreeMap<String, SeenDispatch>,
    ) -> BTreeMap<(String, String), Vec<PolicyJournalDispatchRecord>> {
        let remedy_tasks = self
            .remedies
            .table()
            .map(|table| table.journal_tasks())
            .unwrap_or_default();
        journal_records_of(seen, &|task_id| remedy_tasks.contains(task_id))
    }

    /// Workflow #422 LN-3 (register L7): per (task, instance), the admission time of the pair's
    /// latest admitted dispatch that is not completed yet: its dispatch clock, as the start
    /// recovers it (`recovered_dispatch_clocks`).
    fn open_dispatch_clocks(&self) -> RuntimeHostResult<BTreeMap<(String, String), u64>> {
        dispatch_clocks_of(&self.seen_dispatches)
    }

    /// Workflow #422 LN-4, tests: the decision memory today's replay rebuilds from every
    /// dispatch event, as value records: the reference a loaded decision memory is compared with.
    #[cfg(test)]
    pub(crate) fn replayed_decision_memory_for_test(
        &self,
        ledger: &GlobalLedger,
    ) -> RuntimeHostResult<BTreeMap<String, PolicyValueRecord>> {
        let through = ledger.latest_sequence().map_err(|_| {
            fatal(
                HostCode::PolicyRecoveryFailed,
                HostLocation::RecoverPolicyDispatches,
            )
        })?;
        let events = read_event_types(ledger, &DISPATCH_EVENT_TYPES, through, RECOVERY_PAGE_EVENTS)
            .map_err(|_| {
                fatal(
                    HostCode::PolicyRecoveryFailed,
                    HostLocation::RecoverPolicyDispatches,
                )
            })?;
        let mut journal = DispatchJournal::default();
        let mut control = PolicyControlState::default();
        for event in &events {
            apply_dispatch_event(
                &self.store,
                LateReads::Fatal(ledger),
                &mut journal,
                &mut control,
                0,
                false,
                event,
            )?;
        }
        journal.prune(None);
        Ok(control.value_records(
            &dispatch_clocks_of(&journal.seen)?,
            &self.journal_records(&journal.seen),
        ))
    }

    /// Workflow #422 LN-4, tests: the dispatch journal as the decision ids it holds, each with
    /// its lifecycle and failure count, and the pairs it holds pruned.
    #[cfg(test)]
    pub(crate) fn dispatch_journal_for_test(&self) -> DispatchJournalForTest {
        journal_for_test(&self.seen_dispatches, &self.pruned_pairs)
    }

    /// Workflow #422 LN-4, tests: today's whole-history journal, pruned by the journal's rule.
    #[cfg(test)]
    pub(crate) fn replayed_dispatch_journal_for_test(
        &self,
        ledger: &GlobalLedger,
    ) -> RuntimeHostResult<DispatchJournalForTest> {
        let through = ledger.latest_sequence().map_err(|_| {
            fatal(
                HostCode::PolicyRecoveryFailed,
                HostLocation::RecoverPolicyDispatches,
            )
        })?;
        let mut journal =
            self.rebuilt_journal(ledger, through, HostLocation::RecoverPolicyDispatches, true)?;
        journal.prune(None);
        Ok(journal_for_test(&journal.seen, &journal.pruned))
    }
}

/// Workflow #422 LN-4, tests: a dispatch journal's decision ids with their lifecycle and failure
/// count, and its pruned pairs.
#[cfg(test)]
pub(crate) type DispatchJournalForTest = (
    BTreeMap<String, (String, Option<u64>)>,
    BTreeSet<(String, String)>,
);

#[cfg(test)]
fn journal_for_test(
    seen: &BTreeMap<String, SeenDispatch>,
    pruned: &BTreeSet<(String, String)>,
) -> DispatchJournalForTest {
    (
        seen.iter()
            .map(|(decision_id, dispatch)| {
                (
                    decision_id.clone(),
                    (format!("{:?}", dispatch.lifecycle), dispatch.failures),
                )
            })
            .collect(),
        pruned.clone(),
    )
}

/// Workflow #422 LN-4, tests: the value records the decision memory's rows name.
#[cfg(test)]
pub(crate) fn load_decision_memory_for_test(ledger: &GlobalLedger) -> RuntimeHostResult<usize> {
    Ok(load_decision_memory(ledger)?.records.len())
}

/// Workflow #422 LN-4, tests: the dispatch journal a loading start reads from the dispatches the
/// value records name, as its size.
#[cfg(test)]
pub(crate) fn load_dispatch_journal_for_test(
    state_root: &Path,
    state: Arc<RuntimeStateStore>,
    ledger: &GlobalLedger,
) -> RuntimeHostResult<usize> {
    let loaded = load_decision_memory(ledger)?;
    let store = CatalogStore::open_read_only(state_root, state);
    Ok(
        load_dispatch_journal(&store, ledger, &loaded.records, loaded.through)?
            .seen
            .len(),
    )
}

/// Workflow #422 LN-4, tests ("the journal size stays flat under 10k synthetic dispatches"):
/// `dispatches` synthetic dispatches of one (task, instance) pair, each completed in turn, kept
/// by the journal's rule after each completion; the largest journal seen.
#[cfg(test)]
pub(crate) fn largest_journal_for_synthetic_dispatches_for_test(dispatches: u64) -> usize {
    let mut seen = BTreeMap::new();
    let mut order = BTreeMap::new();
    let mut pruned = BTreeSet::new();
    let mut largest = 0;
    for index in 0..dispatches {
        let decision_id = format!("decision-{index}");
        let intent_sequence = index * 4 + 1;
        let data = PolicyDispatchEventData {
            decision_id: decision_id.clone(),
            task_id: "task-synthetic".to_owned(),
            instance_id: "instance-synthetic".to_owned(),
            operation_id: "operation-synthetic".to_owned(),
            procedure_binding_digest: format!("sha256:{}", "0".repeat(64)),
            reason_chain_id: format!("chain-{index}"),
            reasons: Vec::new(),
            catalog_hash: format!("sha256:{}", "1".repeat(64)),
            catalog_version: 1,
            input_ledger_position: intent_sequence - 1,
            fact_snapshot_id: format!("snapshot-{index}"),
            approval_fact_ids: Vec::new(),
            urgency_milli: 0,
        };
        let dispatch = SeenDispatch {
            execution: Some(PolicyExecutionEventData {
                decision_id: decision_id.clone(),
                task_id: data.task_id.clone(),
                instance_id: data.instance_id.clone(),
                observed_at_unix_ms: intent_sequence,
                outcome: PolicyExecutionOutcome::Succeeded { runtime_ms: 1 },
            }),
            data,
            admission: None,
            completed_run: None,
            run_id: None,
            intent_sequence,
            admitted_sequence: Some(intent_sequence + 1),
            rejected_sequence: None,
            completed_sequence: Some(intent_sequence + 3),
            lifecycle: DispatchLifecycle::Completed,
            failures: None,
            expected_duration_ms: None,
            settled_late: false,
        };
        let failures = failures_through(&seen, &decision_id, &dispatch);
        order.insert(intent_sequence, decision_id.clone());
        seen.insert(
            decision_id,
            SeenDispatch {
                failures: Some(failures),
                ..dispatch
            },
        );
        prune_journal(&mut seen, &mut order, &mut pruned, None);
        largest = largest.max(seen.len()).max(order.len());
    }
    largest
}

/// UNSET-2 (register §1.296, UNSET2-5), tests: one (task, instance) pair's late settlement, a
/// dispatch admitted before [`REMEDY_JOURNAL_MAX_RUNS`] later ones of its pair (each admitted and
/// completed in turn), so outside the journal's bound, and completed after all of them at
/// `late_completed`; the journal pruned once with `recorded_through` ([`prune_journal`], which
/// reads only the dispatches' lifecycles and sequences). Whether the journal keeps the late
/// dispatch, and how many dispatches it keeps.
#[cfg(test)]
pub(crate) fn journal_keeps_a_late_completion_for_test(
    late_completed: u64,
    recorded_through: Option<u64>,
) -> (bool, usize) {
    let later = u64::try_from(REMEDY_JOURNAL_MAX_RUNS).expect("the journal's bound");
    let dispatch = |index: u64, intent_sequence: u64, completed_sequence: u64| {
        let decision_id = format!("decision-{index}");
        let data = PolicyDispatchEventData {
            decision_id: decision_id.clone(),
            task_id: "task-synthetic".to_owned(),
            instance_id: "instance-synthetic".to_owned(),
            operation_id: "operation-synthetic".to_owned(),
            procedure_binding_digest: format!("sha256:{}", "0".repeat(64)),
            reason_chain_id: format!("chain-{index}"),
            reasons: Vec::new(),
            catalog_hash: format!("sha256:{}", "1".repeat(64)),
            catalog_version: 1,
            input_ledger_position: intent_sequence - 1,
            fact_snapshot_id: format!("snapshot-{index}"),
            approval_fact_ids: Vec::new(),
            urgency_milli: 0,
        };
        (
            decision_id,
            SeenDispatch {
                data,
                admission: None,
                execution: None,
                completed_run: None,
                run_id: None,
                intent_sequence,
                admitted_sequence: Some(intent_sequence + 1),
                rejected_sequence: None,
                completed_sequence: Some(completed_sequence),
                lifecycle: DispatchLifecycle::Completed,
                failures: Some(0),
                expected_duration_ms: None,
                settled_late: index == 0,
            },
        )
    };
    let mut dispatches = vec![dispatch(0, 1, late_completed)];
    for index in 1..=later {
        let intent_sequence = index * 4 + 1;
        dispatches.push(dispatch(index, intent_sequence, intent_sequence + 3));
    }
    assert!(
        late_completed > later * 4 + 4,
        "the late dispatch completes after the later ones"
    );
    let mut seen = BTreeMap::new();
    let mut order = BTreeMap::new();
    for (decision_id, dispatch) in dispatches {
        order.insert(dispatch.intent_sequence, decision_id.clone());
        seen.insert(decision_id, dispatch);
    }
    let mut pruned = BTreeSet::new();
    prune_journal(&mut seen, &mut order, &mut pruned, recorded_through);
    (seen.contains_key("decision-0"), seen.len())
}

/// #455 RR3d (register §1.548), tests: one synthetic admitted dispatch of the journal: its pair,
/// its recorded reasons and, once its run ended, the instant its execution was observed with its
/// outcome.
#[cfg(test)]
pub(crate) struct SyntheticHandedDispatch {
    pub(crate) task_id: &'static str,
    pub(crate) instance_id: &'static str,
    pub(crate) reasons: Vec<Outcome>,
    pub(crate) ended: Option<(u64, PolicyExecutionOutcome)>,
}

/// #455 RR3d (register §1.548), tests: the handed runs the host gives at the ledger position
/// `through` ([`handed_runs_of`]) for `dispatches`, admitted one after another in the order given
/// (dispatch `i` its intent at the sequence 4·i + 1, its admission at 4·i + 2 and, when its run
/// ended, its completion at 4·i + 4) and kept by the journal's rule after each one
/// ([`prune_journal`]); their tasks are the ids they name.
#[cfg(test)]
pub(crate) fn synthetic_handed_runs_for_test(
    dispatches: Vec<SyntheticHandedDispatch>,
    through: u64,
) -> actingcommand_policy::HandedRuns {
    let mut seen = BTreeMap::new();
    let mut order = BTreeMap::new();
    let mut pruned = BTreeSet::new();
    for (index, dispatch) in (0_u64..).zip(dispatches) {
        let decision_id = format!("decision-{index}");
        let intent_sequence = index * 4 + 1;
        let data = PolicyDispatchEventData {
            decision_id: decision_id.clone(),
            task_id: dispatch.task_id.to_owned(),
            instance_id: dispatch.instance_id.to_owned(),
            operation_id: "operation-synthetic".to_owned(),
            procedure_binding_digest: format!("sha256:{}", "0".repeat(64)),
            reason_chain_id: format!("chain-{index}"),
            reasons: dispatch
                .reasons
                .into_iter()
                .map(PolicyReasonRecord)
                .collect(),
            catalog_hash: format!("sha256:{}", "1".repeat(64)),
            catalog_version: 1,
            input_ledger_position: intent_sequence - 1,
            fact_snapshot_id: format!("snapshot-{index}"),
            approval_fact_ids: Vec::new(),
            urgency_milli: 0,
        };
        let execution =
            dispatch
                .ended
                .map(|(observed_at_unix_ms, outcome)| PolicyExecutionEventData {
                    decision_id: decision_id.clone(),
                    task_id: data.task_id.clone(),
                    instance_id: data.instance_id.clone(),
                    observed_at_unix_ms,
                    outcome,
                });
        let completed = execution.is_some();
        order.insert(intent_sequence, decision_id.clone());
        seen.insert(
            decision_id,
            SeenDispatch {
                data,
                admission: None,
                execution,
                completed_run: None,
                run_id: None,
                intent_sequence,
                admitted_sequence: Some(intent_sequence + 1),
                rejected_sequence: None,
                completed_sequence: completed.then_some(intent_sequence + 3),
                lifecycle: if completed {
                    DispatchLifecycle::Completed
                } else {
                    DispatchLifecycle::Admitted
                },
                failures: None,
                expected_duration_ms: None,
                settled_late: false,
            },
        );
        prune_journal(&mut seen, &mut order, &mut pruned, None);
    }
    let tasks = seen
        .values()
        .map(|dispatch| dispatch.data.task_id.clone())
        .collect::<BTreeSet<_>>();
    handed_runs_of(seen.values(), through, |task_id| {
        tasks.get(task_id).map(String::as_str)
    })
}

/// Workflow #429 R-6b1, tests (register §1.314 R6B-6): what the projections read of one (task,
/// instance) pair's runs ([`pair_projection_for_test`]): each run's failure count through it,
/// the pair's settlement (the four settlement facts and the task snapshot's `last_duration_ms`
/// and `failure_streak`), the terminal its latest run shows in the task snapshot, and the runs,
/// by index, the pair's value record names and the journal keeps.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PairProjectionForTest {
    pub(crate) failures: Vec<u64>,
    pub(crate) settlement: Option<PolicySettlement>,
    pub(crate) terminal: Option<TaskTerminalState>,
    pub(crate) named: Vec<usize>,
    pub(crate) kept: Vec<usize>,
}

/// Workflow #429 R-6b1, tests: run `index` of [`pair_projection_for_test`] is admitted at this
/// instant plus `index` minutes and its record observed 10 s later.
#[cfg(test)]
pub(crate) const PAIR_PROJECTION_ADMITTED_AT_UNIX_MS: u64 = 1_700_000_000_000;

/// Workflow #429 R-6b1, tests: one (task, instance) pair's runs, each admitted, executed with the
/// record `outcomes` gives it (in order) and completed in turn, with its failure count through
/// it and the journal's pruning at each completion, as [`PolicyHost::complete_dispatch`] keeps
/// them; then what the projections read of them, by the functions they read it with.
#[cfg(test)]
pub(crate) fn pair_projection_for_test(
    outcomes: &[PolicyExecutionOutcome],
) -> PairProjectionForTest {
    let mut seen = BTreeMap::new();
    let mut order = BTreeMap::new();
    let mut pruned = BTreeSet::new();
    let mut failures = Vec::new();
    for (index, outcome) in outcomes.iter().enumerate() {
        let run = u64::try_from(index).expect("a run index");
        let decision_id = format!("decision-{index}");
        let intent_sequence = run * 4 + 1;
        let admitted_at_unix_ms = PAIR_PROJECTION_ADMITTED_AT_UNIX_MS + run * 60_000;
        let data = PolicyDispatchEventData {
            decision_id: decision_id.clone(),
            task_id: "task-synthetic".to_owned(),
            instance_id: "instance-synthetic".to_owned(),
            operation_id: "operation-synthetic".to_owned(),
            procedure_binding_digest: format!("sha256:{}", "0".repeat(64)),
            reason_chain_id: format!("chain-{index}"),
            reasons: Vec::new(),
            catalog_hash: format!("sha256:{}", "1".repeat(64)),
            catalog_version: 1,
            input_ledger_position: intent_sequence - 1,
            fact_snapshot_id: format!("snapshot-{index}"),
            approval_fact_ids: Vec::new(),
            urgency_milli: 0,
        };
        let admission = PolicyAdmissionRecord {
            activity: actingcommand_contract::PolicyActivitySample {
                profile_id: "activity-synthetic".to_owned(),
                local_day: 1,
                window_id: "window-synthetic".to_owned(),
                window_until_unix_ms: None,
                admitted_at_unix_ms,
                seed: 1,
                interval_ms: 1_000,
                next_eligible_unix_ms: admitted_at_unix_ms + 1_000,
            },
            budget: actingcommand_contract::PolicyBudgetReceipt {
                task_daily_used: None,
                task_daily_limit: None,
                task_window_used: None,
                task_window_limit: None,
                task_runtime_reserved_ms: None,
                task_runtime_limit_ms: None,
                activity_daily_used: None,
                activity_daily_limit: None,
                activity_window_used: None,
                activity_window_limit: None,
                activity_runtime_reserved_ms: None,
                activity_runtime_limit_ms: None,
            },
        };
        let dispatch = SeenDispatch {
            execution: Some(PolicyExecutionEventData {
                decision_id: decision_id.clone(),
                task_id: data.task_id.clone(),
                instance_id: data.instance_id.clone(),
                observed_at_unix_ms: admitted_at_unix_ms + 10_000,
                outcome: outcome.clone(),
            }),
            data,
            admission: Some(admission),
            completed_run: None,
            run_id: None,
            intent_sequence,
            admitted_sequence: Some(intent_sequence + 1),
            rejected_sequence: None,
            completed_sequence: Some(intent_sequence + 3),
            lifecycle: DispatchLifecycle::Completed,
            failures: None,
            expected_duration_ms: None,
            settled_late: false,
        };
        let count = failures_through(&seen, &decision_id, &dispatch);
        failures.push(count);
        order.insert(intent_sequence, decision_id.clone());
        seen.insert(
            decision_id,
            SeenDispatch {
                failures: Some(count),
                ..dispatch
            },
        );
        prune_journal(&mut seen, &mut order, &mut pruned, None);
    }
    let index_of =
        |intent_sequence: u64| usize::try_from((intent_sequence - 1) / 4).expect("a run index");
    let settlement = fold_settlements(seen.values())
        .expect("the settlement fold")
        .into_values()
        .next();
    let terminal = seen
        .values()
        .max_by_key(|dispatch| admission_order(dispatch))
        .and_then(|dispatch| dispatch.execution.as_ref())
        .and_then(|execution| snapshot_terminal(execution, None));
    let named = journal_records_of(&seen, &|_: &str| false)
        .into_values()
        .flatten()
        .map(|record| index_of(record.intent_sequence))
        .collect();
    let kept = seen
        .values()
        .map(|dispatch| index_of(dispatch.intent_sequence))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    PairProjectionForTest {
        failures,
        settlement,
        terminal,
        named,
        kept,
    }
}

/// SCH-M ED-2 (§3.4 D-15): the duration an admission's own projection gives an intent's pair:
/// the expected duration E its task state carries, when it carries one, and the configured
/// declared duration of a fact refresh read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AdmissionDuration {
    pub(crate) expected_runtime_ms: Option<u64>,
    pub(crate) refresh_declared_ms: u64,
}

/// One dispatch of `seen` as a decision page shows it at `snapshot_ledger_position`.
fn project_dispatch(
    seen: &BTreeMap<String, SeenDispatch>,
    decision_id: &str,
    snapshot_ledger_position: u64,
) -> RuntimeHostResult<PolicyDispatchProjection> {
    let dispatch = seen.get(decision_id).ok_or_else(|| {
        fatal(
            HostCode::PolicyDispatchOrderCorrupt,
            HostLocation::ProjectPolicyDispatches,
        )
    })?;
    if dispatch.intent_sequence > snapshot_ledger_position {
        return Err(fatal(
            HostCode::PolicyDispatchSnapshotInvalid,
            HostLocation::ProjectPolicyDispatches,
        ));
    }
    Ok(PolicyDispatchProjection {
        data: dispatch.data.clone(),
        state: dispatch.projected_state_at(snapshot_ledger_position),
        intent_sequence: dispatch.intent_sequence,
    })
}

/// Workflow #422 LN-3 (register L7): per (task, instance), the admission time of the pair's
/// latest admitted dispatch of `seen` that is not completed yet: its dispatch clock.
fn dispatch_clocks_of(
    seen: &BTreeMap<String, SeenDispatch>,
) -> RuntimeHostResult<BTreeMap<(String, String), u64>> {
    let mut latest = BTreeMap::<(String, String), (u64, u64)>::new();
    for dispatch in seen.values() {
        if dispatch.lifecycle != DispatchLifecycle::Admitted {
            continue;
        }
        let admitted_at_unix_ms = dispatch
            .admission
            .as_ref()
            .map(|admission| admission.activity.admitted_at_unix_ms)
            .ok_or_else(|| {
                fatal(
                    HostCode::PolicyDispatchAdmissionMissing,
                    HostLocation::RecoverPolicyDispatchClocks,
                )
            })?;
        let pair = (
            dispatch.data.task_id.clone(),
            dispatch.data.instance_id.clone(),
        );
        if latest
            .get(&pair)
            .is_none_or(|(sequence, _)| *sequence < dispatch.intent_sequence)
        {
            latest.insert(pair, (dispatch.intent_sequence, admitted_at_unix_ms));
        }
    }
    Ok(latest
        .into_iter()
        .map(|(pair, (_, admitted_at_unix_ms))| (pair, admitted_at_unix_ms))
        .collect())
}

impl PolicyHost {
    pub(crate) fn stage(&self, sources: &CatalogSources) -> RuntimeHostResult<LoadedCatalog> {
        self.store.stage(sources)
    }

    pub(crate) fn load_generation(&self, hash: &str) -> RuntimeHostResult<LoadedCatalog> {
        self.store
            .load_generation(hash)
            .map(|loaded| LoadedCatalog::clone(&loaded))
    }

    pub(crate) fn active_generation(&self) -> Option<CatalogGeneration> {
        self.active
            .as_ref()
            .map(|catalog| catalog.generation.clone())
    }

    pub(crate) fn active_sources(&self) -> Option<CatalogSources> {
        self.active
            .as_ref()
            .and_then(|catalog| catalog.sources.as_deref().cloned())
    }

    /// ROUT-L RL-1b (frozen model v1.0 §3.3): stages a composed generation: its four documents,
    /// `fragments/<game>.json` (each game's `schedule.json` as composed) and the composition
    /// record beside its manifest. The compiled catalog is the composition's own; no source byte
    /// is kept in memory. Workflow #477 CV-2 (register §1.508): and
    /// `fragment-catalogs/<game>.json`, the `pack-catalog.json` each switched `schedule.json` was
    /// composed with (`catalogs`; the directory only when there is one).
    pub(crate) fn stage_composed(
        &self,
        composition: &actingcommand_policy::StandardPackComposition,
        fragments: &BTreeMap<String, Vec<u8>>,
        catalogs: &BTreeMap<String, Vec<u8>>,
        record: &[u8],
    ) -> RuntimeHostResult<LoadedCatalog> {
        self.store
            .stage_composed(composition, fragments, catalogs, record)
    }

    /// ROUT-L RL-1b: the composition record of the generation `hash`, `None` when it has none
    /// (a configured generation).
    pub(crate) fn composition_record(&self, hash: &str) -> RuntimeHostResult<Option<Vec<u8>>> {
        self.store.read_composed_file(hash, COMPOSITION_RECORD_FILE)
    }

    /// ROUT-L RL-1b (model §3.6): the `schedule.json` of `game` the generation `hash` composed,
    /// `None` when it composed none.
    pub(crate) fn composed_fragment(
        &self,
        hash: &str,
        game: &str,
    ) -> RuntimeHostResult<Option<Vec<u8>>> {
        self.store
            .read_composed_file(hash, &format!("{FRAGMENTS_DIR}/{game}.json"))
    }

    /// Workflow #477 CV-2 (register §1.508): the `pack-catalog.json` the generation `hash`
    /// composed `game`'s switched `schedule.json` with, `None` when it composed none (a file that
    /// does not name `catalog_business`, or no file).
    pub(crate) fn composed_fragment_catalog(
        &self,
        hash: &str,
        game: &str,
    ) -> RuntimeHostResult<Option<Vec<u8>>> {
        self.store
            .read_composed_file(hash, &format!("{FRAGMENT_CATALOGS_DIR}/{game}.json"))
    }

    /// ROUT-L RL-1b (`standard_packs.cached_generations`): the memo keeps the active generation
    /// and at most `cached` older ones.
    pub(crate) fn set_cached_generations(&self, cached: usize) -> RuntimeHostResult<()> {
        self.store.set_memo_capacity(cached.saturating_add(1))
    }

    /// ROUT-L RL-1b (acceptance A3): what the catalog memory holds now.
    #[cfg(test)]
    pub(crate) fn residency(&self) -> RuntimeHostResult<CatalogResidency> {
        let (memo_generations, memo_bytes) = self.store.memo_residency()?;
        Ok(CatalogResidency {
            memo_generations,
            source_bytes: memo_bytes + self.active.as_ref().map_or(0, LoadedCatalog::source_bytes),
        })
    }

    pub(crate) fn active_loaded(&self) -> Option<LoadedCatalog> {
        self.active.clone()
    }

    /// Workflow #429 R-8: the task package each task of the active catalog runs, by task id, as
    /// the remedy table built for that catalog read it; `None` while no evaluation under it built
    /// one (or without an active catalog).
    pub(crate) fn task_packages(&self) -> Option<BTreeMap<String, String>> {
        let active = self.active.as_ref()?;
        // #503 PLACE-R (register §1.569): not a table whose packages' files changed since it was
        // built (Workflow #513 B1-1b: nor one an instance was added since); the next evaluation
        // builds it again.
        self.remedies
            .table()
            .filter(|table| {
                table.catalog_hash() == active.generation.catalog_hash()
                    && !table.changed_since_built()
            })
            .map(|table| table.task_packages().clone())
    }

    /// Workflow #522 BOOK-B4b, the chain's head: the fact keys the package of each task of the active
    /// catalog books, each with the way it books it, by task id, from the same table and `None` where
    /// [`Self::task_packages`] is; a task whose package that table could not read has no entry.
    pub(crate) fn task_booked_keys(&self) -> Option<BTreeMap<String, Vec<KeyChange>>> {
        let active = self.active.as_ref()?;
        self.remedies
            .table()
            .filter(|table| {
                table.catalog_hash() == active.generation.catalog_hash()
                    && !table.changed_since_built()
            })
            .map(|table| table.booked_keys().clone())
    }

    pub(crate) fn active_loaded_at(
        &self,
        ledger: &GlobalLedger,
        ledger_position: u64,
    ) -> RuntimeHostResult<Option<LoadedCatalog>> {
        // #419 LN-WS-F (R1): a read the writer did not answer in time, or stopped at its budget,
        // fails only the request; any other failure stays fatal.
        let latest = ledger.latest_sequence().map_err(|error| {
            crate::host::tolerant_ledger_read_error(
                &error,
                HostLocation::ProjectPolicyCatalog,
                || {
                    fatal(
                        HostCode::CatalogProjectionQueryFailed,
                        HostLocation::ProjectPolicyCatalog,
                    )
                },
            )
        })?;
        if ledger_position == 0 || ledger_position > latest {
            return Err(request(
                HostCode::CatalogProjectionPositionInvalid,
                HostLocation::ProjectPolicyCatalog,
            ));
        }
        self.store.project_catalog_source(ledger, ledger_position)
    }

    /// Workflow #422 LN-4 (coordinator ruling 1, 10-26; LEAN-L model §3.3): a decision page reads
    /// the dispatch history on demand, paged through the ledger's SQLite reads under its read
    /// budget, through the page's snapshot position; the resident journal holds no full history.
    pub(crate) fn project_dispatches(
        &self,
        ledger: &GlobalLedger,
        current_ledger_position: u64,
        page_request: &ProjectDecisionPageRequest,
    ) -> RuntimeHostResult<PolicyDispatchPage> {
        page_request.validate().map_err(|_| {
            request(
                SharedCode::ProjectDecisionPageInvalid,
                HostLocation::ProjectPolicyDispatches,
            )
        })?;
        let snapshot_ledger_position = page_request
            .cursor()
            .map_or(current_ledger_position, |cursor| {
                cursor.snapshot_ledger_position()
            });
        if snapshot_ledger_position == 0 || snapshot_ledger_position > current_ledger_position {
            return Err(request(
                SharedCode::ProjectDecisionCursorInvalid,
                HostLocation::ProjectPolicyDispatches,
            ));
        }
        let journal = self.rebuilt_journal(
            ledger,
            snapshot_ledger_position,
            HostLocation::ProjectPolicyDispatches,
            false,
        )?;
        let limit = usize::from(page_request.limit());
        let mut dispatches = Vec::with_capacity(limit.saturating_add(1));
        if let Some(cursor) = page_request.cursor() {
            if journal
                .order
                .get(&cursor.before_intent_sequence())
                .is_none_or(|decision_id| decision_id != cursor.before_decision_id())
            {
                return Err(request(
                    SharedCode::ProjectDecisionCursorInvalid,
                    HostLocation::ProjectPolicyDispatches,
                ));
            }
            for (_, decision_id) in journal
                .order
                .range(..cursor.before_intent_sequence())
                .rev()
                .take(limit.saturating_add(1))
            {
                dispatches.push(project_dispatch(
                    &journal.seen,
                    decision_id,
                    snapshot_ledger_position,
                )?);
            }
        } else {
            for (_, decision_id) in journal
                .order
                .range(..=snapshot_ledger_position)
                .rev()
                .take(limit.saturating_add(1))
            {
                dispatches.push(project_dispatch(
                    &journal.seen,
                    decision_id,
                    snapshot_ledger_position,
                )?);
            }
        }
        let has_more = dispatches.len() > limit;
        dispatches.truncate(limit);
        Ok(PolicyDispatchPage {
            dispatches,
            snapshot_ledger_position,
            requested_limit: page_request.limit(),
            has_more,
        })
    }

    /// Workflow #422 LN-4: the dispatch journal of every dispatch record through `through`, read
    /// on demand page by page (LN-5's SQLite reads), with the checks recovery runs; the decision
    /// memory is not touched. A read that fails is fatal at `location`. UNSET-2 (register
    /// §1.296): with `failure_counts`, each interrupted settlement is read for whether it is late
    /// ([`LateReads::OnDemand`]), which its pair's failure count depends on; a decision page,
    /// which projects lifecycles only, does not read it ([`LateReads::Skipped`]).
    fn rebuilt_journal(
        &self,
        ledger: &GlobalLedger,
        through: u64,
        location: HostLocation,
        failure_counts: bool,
    ) -> RuntimeHostResult<DispatchJournal> {
        // #419 LN-WS-F (R1): a read the writer did not answer in time, or stopped at its budget,
        // fails only the request that reads the history (a decision page, a strategic report at
        // an earlier position), with the ledger's code; any other failure stays fatal.
        let events = read_event_types(ledger, &DISPATCH_EVENT_TYPES, through, RECOVERY_PAGE_EVENTS)
            .map_err(|error| {
                crate::host::tolerant_ledger_read_error(&error, location, || {
                    fatal(HostCode::PolicyRecoveryFailed, location)
                })
            })?;
        let reads = if failure_counts {
            LateReads::OnDemand(ledger, location)
        } else {
            LateReads::Skipped
        };
        let mut journal = DispatchJournal::default();
        let mut control = PolicyControlState::default();
        for event in &events {
            apply_dispatch_event(
                &self.store,
                reads,
                &mut journal,
                &mut control,
                u64::MAX,
                false,
                event,
            )?;
        }
        Ok(journal)
    }

    pub(crate) fn pending_dispatches(&self) -> Vec<PolicyDispatchProjection> {
        self.seen_dispatches
            .values()
            .filter(|dispatch| dispatch.lifecycle == DispatchLifecycle::Intent)
            .map(|dispatch| PolicyDispatchProjection {
                data: dispatch.data.clone(),
                state: PolicyDispatchProjectionState::Intent,
                intent_sequence: dispatch.intent_sequence,
            })
            .collect()
    }

    /// One snapshot per (task, instance) of the active catalog. The dispatch, terminal and
    /// settlement fields are position-exact: the latest admitted dispatch at or before
    /// `ledger_position`, and `last_duration_ms` / `failure_streak` from the runs completed at
    /// or before it, saturated at the evaluator's input bounds. `eligible_since_unix_ms` is the
    /// memory-only eligibility age (Workflow #308 slice 5b): reported only when
    /// `eligibility_as_of_unix_ms` names the evaluation instant, and only for an age that
    /// started strictly before it (a younger one is zero and reads as absent). A
    /// position-only projection reports none.
    ///
    /// Workflow #422 LN-4 (coordinator ruling 1, 10-26): the resident journal answers a position
    /// at which every pair whose earlier dispatches it no longer holds has a dispatch admitted and
    /// one completed at or before it; any other position reads the dispatch history through it on
    /// demand.
    pub(crate) fn task_runtime_snapshots(
        &self,
        ledger: &GlobalLedger,
        ledger_position: u64,
        eligibility_as_of_unix_ms: Option<u64>,
    ) -> RuntimeHostResult<Vec<TaskRuntimeSnapshot>> {
        if self.journal_answers_at(ledger_position) {
            return self.task_runtime_snapshots_of(
                &self.seen_dispatches,
                ledger_position,
                eligibility_as_of_unix_ms,
            );
        }
        let journal = self.rebuilt_journal(
            ledger,
            ledger_position,
            HostLocation::ProjectPolicyTaskState,
            true,
        )?;
        self.task_runtime_snapshots_of(&journal.seen, ledger_position, eligibility_as_of_unix_ms)
    }

    /// Workflow #422 LN-4: whether the resident journal holds, for each pair it holds pruned, a
    /// dispatch admitted and a dispatch completed at or before `ledger_position`. A pair's pruned
    /// dispatches are older than every admitted one it keeps, so its latest admitted and its
    /// latest completed dispatch at that position are then resident. UNSET-2 (register §1.296): a
    /// late settlement the journal keeps past its bound until a value record follows it
    /// ([`prune_journal`]) was admitted before the pruned ones, but it completed after the
    /// earliest completion among the dispatches the bound keeps, so a position this answers
    /// still has those dispatches' latest admitted and latest completed one resident.
    fn journal_answers_at(&self, ledger_position: u64) -> bool {
        if self.pruned_pairs.is_empty() {
            return true;
        }
        let mut earliest = BTreeMap::<(&str, &str), (Option<u64>, Option<u64>)>::new();
        for dispatch in self.seen_dispatches.values() {
            let entry = earliest
                .entry((
                    dispatch.data.task_id.as_str(),
                    dispatch.data.instance_id.as_str(),
                ))
                .or_default();
            if let Some(admitted) = dispatch.admitted_sequence {
                entry.0 = Some(entry.0.map_or(admitted, |current| current.min(admitted)));
            }
            if let Some(completed) = dispatch.completed_sequence {
                entry.1 = Some(entry.1.map_or(completed, |current| current.min(completed)));
            }
        }
        self.pruned_pairs.iter().all(|(task_id, instance_id)| {
            earliest
                .get(&(task_id.as_str(), instance_id.as_str()))
                .is_some_and(|(admitted, completed)| {
                    admitted.is_some_and(|sequence| sequence <= ledger_position)
                        && completed.is_some_and(|sequence| sequence <= ledger_position)
                })
        })
    }

    fn task_runtime_snapshots_of(
        &self,
        seen: &BTreeMap<String, SeenDispatch>,
        ledger_position: u64,
        eligibility_as_of_unix_ms: Option<u64>,
    ) -> RuntimeHostResult<Vec<TaskRuntimeSnapshot>> {
        let Some(active) = self.active.as_ref() else {
            return Ok(Vec::new());
        };
        // Workflow #384 D2-S4: a fact refresh's clocks are kept like a catalog task's.
        let task_ids = active
            .compiled
            .catalog()
            .tasks
            .tasks
            .iter()
            .map(|task| task.id.as_str())
            .chain([FACT_REFRESH_TASK_ID])
            .collect::<BTreeSet<_>>();
        // Workflow #372 K5: the dispatches of an id a task continues count as that task's, so
        // its snapshot is that of its accounting group's latest run.
        let accounting = accounting_tasks(&active.compiled);
        let accounted = |task_id: &str| {
            task_ids
                .get(task_id)
                .copied()
                .or_else(|| accounting.get(task_id).copied())
        };
        let settlements = fold_settlements_by(
            seen.values().filter(|dispatch| {
                accounted(dispatch.data.task_id.as_str()).is_some()
                    && dispatch
                        .completed_sequence
                        .is_some_and(|sequence| sequence <= ledger_position)
            }),
            &accounting,
        )?;
        let mut latest = BTreeMap::<(&str, &str), (u64, &SeenDispatch)>::new();
        for dispatch in seen.values() {
            let Some(task_id) = accounted(dispatch.data.task_id.as_str()) else {
                continue;
            };
            let Some(sequence) = dispatch
                .admitted_sequence
                .filter(|sequence| *sequence <= ledger_position)
            else {
                continue;
            };
            let key = (task_id, dispatch.data.instance_id.as_str());
            if latest
                .get(&key)
                .is_none_or(|(previous, _)| *previous < sequence)
            {
                latest.insert(key, (sequence, dispatch));
            }
        }
        let mut snapshots = latest
            .into_iter()
            .map(|((task_id, instance_id), (_, dispatch))| {
                let admission = dispatch.admission.as_ref().ok_or_else(|| {
                    fatal(
                        HostCode::PolicyDispatchAdmissionMissing,
                        HostLocation::ProjectPolicyTaskState,
                    )
                })?;
                // #477 CK-2 (register §1.516): whether the latest dispatch left the clock
                // occurrence it answered owed, until the activity day its admission was counted in
                // ends; every other snapshot is as before.
                let clock_owed = clock_owed_through(dispatch, ledger_position)
                    && in_admission_day(&active.compiled, admission, eligibility_as_of_unix_ms)?;
                let (terminal_state, completed_window) = if dispatch
                    .completed_sequence
                    .is_some_and(|sequence| sequence <= ledger_position)
                {
                    let execution = dispatch.execution.as_ref().ok_or_else(|| {
                        fatal(
                            HostCode::PolicyExecutionOutcomeMissing,
                            HostLocation::ProjectPolicyTaskState,
                        )
                    })?;
                    match snapshot_terminal(execution, eligibility_as_of_unix_ms) {
                        None => (None, None),
                        Some(terminal_state) => (
                            Some(terminal_state),
                            Some(CompletedActivityWindow {
                                window_id: admission.activity.window_id.clone(),
                                completed_at_unix_ms: execution.observed_at_unix_ms,
                            }),
                        ),
                    }
                } else {
                    (None, None)
                };
                let settlement = settlements.get(&(task_id.to_owned(), instance_id.to_owned()));
                Ok((
                    (task_id.to_owned(), instance_id.to_owned()),
                    TaskRuntimeSnapshot {
                        task_id: task_id.to_owned(),
                        instance_id: instance_id.to_owned(),
                        last_dispatched_unix_ms: Some(admission.activity.admitted_at_unix_ms),
                        eligible_since_unix_ms: None,
                        terminal_state,
                        completed_window,
                        last_duration_ms: settlement.map(|settlement| {
                            settlement.duration_ms.min(MAX_TASK_LAST_DURATION_MS)
                        }),
                        failure_streak: settlement.map(|settlement| {
                            u16::try_from(settlement.failure_streak)
                                .unwrap_or(u16::MAX)
                                .min(MAX_TASK_FAILURE_STREAK)
                        }),
                        // SCH-M ED-1: filled from the instance's samples by ED-2.
                        expected_runtime_ms: None,
                        expected_runtime_runs: None,
                        clock_owed,
                    },
                ))
            })
            .collect::<RuntimeHostResult<BTreeMap<_, _>>>()?;
        if let Some(as_of_unix_ms) = eligibility_as_of_unix_ms {
            for ((task_id, instance_id), since) in &self.eligibility.since {
                if *since >= as_of_unix_ms || !task_ids.contains(task_id.as_str()) {
                    continue;
                }
                snapshots
                    .entry((task_id.clone(), instance_id.clone()))
                    .or_insert_with(|| TaskRuntimeSnapshot {
                        task_id: task_id.clone(),
                        instance_id: instance_id.clone(),
                        last_dispatched_unix_ms: None,
                        eligible_since_unix_ms: None,
                        terminal_state: None,
                        completed_window: None,
                        last_duration_ms: None,
                        failure_streak: None,
                        expected_runtime_ms: None,
                        expected_runtime_runs: None,
                        clock_owed: false,
                    })
                    .eligible_since_unix_ms = Some(*since);
            }
        }
        Ok(snapshots.into_values().collect())
    }

    /// Applies the previous evaluated cycle's eligibility verdicts (Workflow #308 slice 5b).
    /// Called once when an evaluation starts, before its inputs are projected.
    pub(crate) fn apply_eligibility_verdicts(&mut self) {
        self.eligibility.apply_pending();
    }

    /// Workflow #437 ORD-1c (`contracts/scheduling/README.md`, "Order within one device"): applies
    /// the previous evaluated cycle's queue-wait verdicts, called once when an evaluation starts
    /// with the eligibility ages', and returns the starts this evaluation passes, by (task, member
    /// alias). Empty while the order's entries are off (test builds only).
    pub(crate) fn apply_queue_wait_verdicts(&mut self) -> BTreeMap<(String, String), u64> {
        if !queue_order_on() {
            return BTreeMap::new();
        }
        self.queue_waits.apply_pending();
        self.queue_waits.since.clone()
    }

    /// Workflow #437 ORD-1c (the coordinator's ruling 1 on board #437): the member `alias` took
    /// the front of its device (its switch's own steps ended with its application in front or
    /// started), so every queue wait of its pairs is forgotten, the staged ones included.
    pub(crate) fn forget_queue_waits_of(&mut self, alias: &str) {
        self.queue_waits.forget_member(alias);
    }

    /// Workflow #437 ORD-1c: the start of the queue wait of `task_id` on `alias` that the next
    /// evaluation passes, `None` when the pair has none.
    #[cfg(test)]
    pub(crate) fn queue_wait_start_for_test(&self, task_id: &str, alias: &str) -> Option<u64> {
        self.queue_waits.start_after_pending(task_id, alias)
    }

    /// The pairs the last evaluation started aging while no cycle's verdicts had been applied
    /// since the host opened: their age before this host is unknown. Empty afterwards.
    pub(crate) fn eligibility_unknown_pairs(&self) -> BTreeSet<(String, String)> {
        match (&self.eligibility.pending, self.eligibility.known) {
            (Some(pending), false) => pending.waiting.clone(),
            _ => BTreeSet::new(),
        }
    }

    /// The settlement of one pair's latest executed run, if it has one.
    pub(crate) fn latest_settlement(
        &self,
        task_id: &str,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<PolicySettlement>> {
        Ok(
            fold_settlements(self.seen_dispatches.values().filter(|dispatch| {
                dispatch.data.task_id == task_id && dispatch.data.instance_id == instance_alias
            }))?
            .remove(&(task_id.to_owned(), instance_alias.to_owned())),
        )
    }

    /// The latest settlement of the pair `decision_id` dispatched to, once that dispatch has
    /// an execution outcome. Workflow #429 R-6b (`contracts/runtime-fact-store.md`, the
    /// settlement facts): none for a stopped run, which is no settlement of its pair, so its
    /// settlement records no settlement fact and the four keep the pair's latest success or
    /// failure.
    pub(crate) fn latest_settlement_for_decision(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<Option<PolicySettlement>> {
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            request(
                HostCode::PolicyDispatchUnknown,
                HostLocation::ReadPolicySettlement,
            )
        })?;
        if dispatch.execution.is_none() || is_stopped(dispatch) {
            return Ok(None);
        }
        self.latest_settlement(&dispatch.data.task_id, &dispatch.data.instance_id)
    }

    /// The settlement of every pair's latest executed run.
    pub(crate) fn latest_settlements(&self) -> RuntimeHostResult<Vec<PolicySettlement>> {
        Ok(fold_settlements(self.seen_dispatches.values())?
            .into_values()
            .collect())
    }

    /// Workflow #369 E3 (#670 safety net): leaves a dispatch the start could not settle open,
    /// out of the pending settlements and the active workloads.
    pub(crate) fn quarantine_dispatch(&mut self, decision_id: &str) {
        self.quarantined_dispatches.insert(decision_id.to_owned());
    }

    /// Coordinator ruling on #670: whether a run of the dispatch `decision_id` that ran
    /// `runtime_ms` exceeded its admitted runtime budget, by the policy's own rule.
    pub(crate) fn runtime_budget_exceeded(
        &self,
        decision_id: &str,
        runtime_ms: u64,
    ) -> RuntimeHostResult<bool> {
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchUnknown,
                HostLocation::ReadPolicyRuntimeBudget,
            )
        })?;
        let admission = dispatch.admission.as_ref().ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchAdmissionMissing,
                HostLocation::ReadPolicyRuntimeBudget,
            )
        })?;
        let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
        let intent = control_intent(
            &dispatch.data,
            dispatch.expected_duration_ms,
            &catalog.compiled,
            admission,
        )?;
        crate::policy_control::runtime_budget_exceeded(&intent, admission, runtime_ms)
    }

    /// Workflow #463 U1, fix round 2 (rule 6): the largest runtime of the dispatch
    /// `decision_id`'s run that its admitted runtime budget still admits, by the policy's own rule
    /// ([`Self::runtime_budget_exceeded`]); `None` when its admission carries no runtime budget.
    pub(crate) fn runtime_budget_allowance_ms(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchUnknown,
                HostLocation::ReadPolicyRuntimeBudget,
            )
        })?;
        let admission = dispatch.admission.as_ref().ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchAdmissionMissing,
                HostLocation::ReadPolicyRuntimeBudget,
            )
        })?;
        let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
        let intent = control_intent(
            &dispatch.data,
            dispatch.expected_duration_ms,
            &catalog.compiled,
            admission,
        )?;
        crate::policy_control::runtime_budget_allowance_ms(&intent, admission)
    }

    /// Workflow #463 U1b (`contracts/policy-suspension.md`, "A failure that pauses at its first
    /// occurrence"): the break-in of the pair the dispatch `decision_id` dispatched to, as the
    /// decision memory holds it.
    pub(crate) fn pair_break_in(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<Option<actingcommand_contract::PolicyBreakInRecord>> {
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchUnknown,
                HostLocation::RunScheduledContainedTask,
            )
        })?;
        Ok(self
            .control
            .break_in(&dispatch.data.task_id, &dispatch.data.instance_id)
            .cloned())
    }

    /// Workflow #463 U1b: the run of the dispatch `decision_id`, prepared with the package
    /// content `content`, settled now as a success or a failure, at `settled_at_unix_ms`: its
    /// pair's break-in counts it. The pair's next value record carries the change.
    pub(crate) fn note_break_in_run(
        &mut self,
        decision_id: &str,
        content: &str,
        settled_at_unix_ms: u64,
    ) -> RuntimeHostResult<()> {
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchUnknown,
                HostLocation::RecordPolicyDispatchOutcome,
            )
        })?;
        let (task_id, instance_id) = (
            dispatch.data.task_id.clone(),
            dispatch.data.instance_id.clone(),
        );
        self.control
            .note_break_in_run(&task_id, &instance_id, content, settled_at_unix_ms);
        Ok(())
    }

    pub(crate) fn pending_dispatch_completions(&self) -> Vec<String> {
        self.seen_dispatches
            .iter()
            .filter(|(decision_id, dispatch)| {
                dispatch.lifecycle == DispatchLifecycle::Admitted
                    && dispatch.execution.is_some()
                    && !self.quarantined_dispatches.contains(*decision_id)
            })
            .map(|(decision_id, _)| decision_id.clone())
            .collect()
    }

    /// Workflow #369 E3 (#670 final review): the procedure ref of a dispatch's task in the
    /// catalog generation the dispatch pinned, which a package rebind does not change.
    pub(crate) fn dispatch_procedure_ref(&self, decision_id: &str) -> RuntimeHostResult<String> {
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchUnknown,
                HostLocation::ReadDispatchProcedureRef,
            )
        })?;
        let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
        catalog
            .compiled
            .dispatch_task(&dispatch.data.task_id)
            .map(|task| task.procedure_ref.clone())
            .ok_or_else(|| {
                fatal(
                    HostCode::PolicyTaskMissing,
                    HostLocation::ReadDispatchProcedureRef,
                )
            })
    }

    /// #419 LN-WS-F (R2): the sequence of the intent record of the dispatch `decision_id`, while
    /// the dispatch journal holds it (every open dispatch, and a pair's latest ones).
    pub(crate) fn dispatch_intent_sequence(&self, decision_id: &str) -> Option<u64> {
        self.seen_dispatches
            .get(decision_id)
            .map(|dispatch| dispatch.intent_sequence)
    }

    pub(crate) fn pending_dispatch_outcomes(&self) -> Vec<String> {
        self.seen_dispatches
            .iter()
            .filter(|(decision_id, dispatch)| {
                dispatch.lifecycle == DispatchLifecycle::Admitted
                    && dispatch.execution.is_none()
                    && !self.quarantined_dispatches.contains(*decision_id)
            })
            .map(|(decision_id, _)| decision_id.clone())
            .collect()
    }

    pub(crate) fn prepare_active_transaction(
        &self,
        catalog: &LoadedCatalog,
        expected_active_hash: Option<&str>,
    ) -> Box<dyn actingcommand_ledger::LedgerTransactionWork> {
        Box::new(
            self.store.prepare_transition(
                catalog,
                expected_active_hash,
                self.active
                    .as_ref()
                    .map(|value| value.generation.catalog_hash.as_str())
                    == expected_active_hash,
            ),
        )
    }

    pub(crate) fn publish_active(&mut self, catalog: LoadedCatalog) {
        self.lineage.record(
            &catalog.generation.catalog_id,
            catalog.generation.catalog_version,
            &catalog.generation.catalog_hash,
        );
        self.active = Some(catalog);
        self.cadence.catalog_changed();
    }

    /// Workflow #361 A: every generation that was active in this ledger.
    pub(crate) fn lineage(&self) -> &CatalogLineage {
        &self.lineage
    }

    /// Workflow #405 D1 (register X14): the random delay each of `intents` (a cycle's pending
    /// intents, read right after its evaluation) was dispatched under, by decision id; an
    /// intent of an instance with the delay off has none.
    pub(crate) fn dispatch_random_delays(
        &self,
        intents: &[DispatchIntent],
    ) -> BTreeMap<String, PolicyRandomDelay> {
        intents
            .iter()
            .filter_map(|intent| {
                self.random_delays
                    .dispatched(intent)
                    .map(|delay| (intent.decision_id.clone(), delay))
            })
            .collect()
    }

    /// IDLE-1 (IDLE-1P, #405): the latest evaluation's plan for `alias` as the idle check reads
    /// it (its tasks and its fact-refresh reading apart); none before the first evaluated cycle.
    pub(crate) fn idle_plan(&self, alias: &str) -> Option<crate::idle_action::IdlePlan> {
        self.explanation.idle_plan(alias)
    }

    /// Workflow #526 A3a fix round 1, tests: `table`, a schedule explanation a test recorded as an
    /// evaluated cycle records its own, in place of the latest evaluated cycle's, so that
    /// [`Self::idle_plan`] reads its plans.
    #[cfg(test)]
    pub(crate) fn replace_explanation_for_test(
        &mut self,
        table: crate::schedule_explanation::ScheduleExplanationTable,
    ) {
        self.explanation = table;
    }

    /// #484 IDLE-W2: the task the latest plan for `alias` counts due, which a wake for it names;
    /// none when none is due or before the first evaluated cycle.
    pub(crate) fn idle_due_task(&self, alias: &str) -> Option<String> {
        self.explanation.idle_due_task(alias).map(str::to_owned)
    }

    /// Workflow #526 rest undispatchable (0.12.188): why the latest evaluation dispatched no work
    /// of `alias` ([`crate::schedule_explanation::IdleNotRun`]), read from its decisions. Its
    /// `undispatchable` stands only while that evaluation counts the end of every run the policy
    /// dispatched on the instance ([`Self::idle_runs_counted`]): one that does not says nothing of
    /// what follows that run, so the instance's plan is read as before.
    pub(crate) fn idle_not_run(&self, alias: &str) -> crate::schedule_explanation::IdleNotRun {
        let read = self.explanation.idle_not_run(alias);
        crate::schedule_explanation::IdleNotRun {
            undispatchable: read.undispatchable && self.idle_runs_counted(alias),
            ..read
        }
    }

    /// IDLE-3 (#447, register §1.332): the policy's own dispatches as an evaluation reads its
    /// inputs at the ledger position `through`, under the guard it projects them under: the
    /// instances on which a dispatch is still open, from its intent until its completion (or its
    /// refusal). The completion, not the record of the execution, is what the next task of a chain
    /// reads: its predecessor's terminal state (`task_runtime_snapshots`) and its outcome
    /// (`outcome_key_snapshot`) are projected from completed dispatches only. A dispatch this
    /// start could not settle (`quarantine_dispatch`) is left out, as it is from the pending
    /// settlements: no end of it comes in this start.
    pub(crate) fn idle_dispatches_read(&self, through: u64) -> IdleDispatchRead {
        IdleDispatchRead {
            open: self
                .seen_dispatches
                .iter()
                .filter(|(decision_id, dispatch)| {
                    matches!(
                        dispatch.lifecycle,
                        DispatchLifecycle::Intent | DispatchLifecycle::Admitted
                    ) && !self.quarantined_dispatches.contains(*decision_id)
                })
                .map(|(_, dispatch)| dispatch.data.instance_id.clone())
                .collect(),
            through,
        }
    }

    /// #477 LF-1 (register §1.509; `contracts/scheduling/README.md`, "Pool lines", "At each
    /// evaluation"): the pairs whose latest admitted dispatch at or before the ledger position
    /// `through` carried a `run_cap` on its recorded `policy_dispatch_parameters`, keyed as the
    /// pair's task snapshot is ([`Self::task_runtime_snapshots`]: the task's own id in the active
    /// catalog, else the one its `continues_from` gives, Workflow #372 K5), each with the instant
    /// its run ended (its execution's observation, once completed at or before `through`), or
    /// none while it has not. The evaluation holds a pool such a run's task consumes unknown until
    /// a reading observed at or after that end. Read from the resident journal: a pair whose
    /// latest dispatch it no longer holds is not noted. #455 RR3c (register §1.543): a dispatch
    /// whose recorded `policy_dispatch_parameters` carry `gaps_remaining` is noted too, with the
    /// gaps and its `run_cap` ([`actingcommand_policy::HandedRuns::note_dispatch`]); the same
    /// recorded reasons, no other read. #455 RR3d (register §1.548): every admitted dispatch the
    /// journal holds at `through` is noted, in the order of their admission
    /// ([`handed_runs_of`]), so the production told under a pool's gap adds up over the pair's
    /// dispatches and those of other pairs, and a run that failed at its entry is passed over.
    pub(crate) fn handed_runs(&self, through: u64) -> actingcommand_policy::HandedRuns {
        let Some(active) = self.active.as_ref() else {
            return actingcommand_policy::HandedRuns::default();
        };
        let task_ids = active
            .compiled
            .catalog()
            .tasks
            .tasks
            .iter()
            .map(|task| task.id.as_str())
            .collect::<BTreeSet<_>>();
        let accounting = accounting_tasks(&active.compiled);
        handed_runs_of(self.seen_dispatches.values(), through, |task_id| {
            task_ids
                .get(task_id)
                .copied()
                .or_else(|| accounting.get(task_id).copied())
        })
    }

    /// #455 RR3e ruling 2 (register §1.560; `contracts/scheduling/README.md`, "The list's
    /// reader"): the scheduled run of the dispatch `decision_id` publishes the list `fact_key` of
    /// the instance `instance_alias` as the record whose `source_snapshot_id` is
    /// `source_snapshot_id`: the dispatch's task, as the journal holds it, is noted, in memory, as
    /// that list's reader while the list's record in force is that one. A dispatch the journal no
    /// longer holds notes nothing. Fix round 1 (ruling 5): what the note replaced, for a refused
    /// publication to put back; `None` when nothing was noted.
    pub(crate) fn note_list_reader(
        &mut self,
        decision_id: &str,
        instance_alias: &str,
        fact_key: &str,
        source_snapshot_id: &str,
    ) -> Option<ListReaderNote> {
        let dispatch = self.seen_dispatches.get(decision_id)?;
        let noted = NotedListReader {
            task_id: dispatch.data.task_id.clone(),
            source_snapshot_id: source_snapshot_id.to_owned(),
        };
        let list = (instance_alias.to_owned(), fact_key.to_owned());
        let previous = self.list_readers.insert(list.clone(), noted);
        Some(ListReaderNote { list, previous })
    }

    /// #455 RR3e fix round 1 (register §1.560, ruling 5): a publication of the list that `note`'s
    /// note was made for was refused: the list has the note it had before it again (none, if it had
    /// none), so the record still in force keeps the reader it had.
    pub(crate) fn restore_list_reader(&mut self, note: ListReaderNote) {
        match note.previous {
            Some(previous) => {
                self.list_readers.insert(note.list, previous);
            }
            None => {
                self.list_readers.remove(&note.list);
            }
        }
    }

    /// #455 RR3e ruling 2: the reader of the list `fact_key` of the instance `instance_alias`
    /// whose record in force names `source_snapshot_id`: the task noted for it, keyed as the
    /// pair's task snapshot is (its own id in the active catalog, else the task that continues
    /// it), when that record is the one the task's scheduled run published; `None` for a list
    /// another run published since, for one this start saw no scheduled run publish, and for a
    /// task the active catalog does not hold.
    pub(crate) fn list_reader(
        &self,
        instance_alias: &str,
        fact_key: &str,
        source_snapshot_id: &str,
    ) -> Option<String> {
        let noted = self
            .list_readers
            .get(&(instance_alias.to_owned(), fact_key.to_owned()))?;
        if noted.source_snapshot_id != source_snapshot_id {
            return None;
        }
        let active = self.active.as_ref()?;
        if active
            .compiled
            .catalog()
            .tasks
            .tasks
            .iter()
            .any(|task| task.id == noted.task_id)
        {
            return Some(noted.task_id.clone());
        }
        accounting_tasks(&active.compiled)
            .get(noted.task_id.as_str())
            .map(|task_id| (*task_id).to_owned())
    }

    /// IDLE-3 (#447, register §1.332): whether the latest evaluated cycle's plan for `alias`
    /// ([`Self::idle_plan`]) counts the end of every run the policy dispatched on the instance:
    /// as that evaluation read its inputs no dispatch of the instance was open, and none has been
    /// opened since. A dispatch opened since has its intent after the read position, and the
    /// dispatch journal keeps every open dispatch and each pair's latest intent, so the latest
    /// intent of the instance's dispatches it holds shows it. True before the first evaluated
    /// cycle after a start, which leaves no plan.
    pub(crate) fn idle_runs_counted(&self, alias: &str) -> bool {
        let Some(read) = &self.idle_read else {
            return true;
        };
        let latest_intent = self
            .seen_dispatches
            .values()
            .filter(|dispatch| dispatch.data.instance_id == alias)
            .map(|dispatch| dispatch.intent_sequence)
            .max();
        crate::idle_action::RunsRead {
            open: read.open.contains(alias),
            through: read.through,
        }
        .counts_every_run(latest_intent)
    }

    /// #486 ASLEEP-1 (register §1.497, ruling 6): the ledger sequence of the latest admission of
    /// a scheduled run on `alias` the dispatch journal holds (it keeps every open dispatch and each
    /// pair's latest intent); none when it holds none. The idle check reads one later than a
    /// wake's as that wake answered. #486 ASLEEP-3 fix round 2 (register §1.512, ruling 2): a
    /// scheduled task's run only, never the fact refresh's reading ([`latest_task_admission`]).
    pub(crate) fn idle_latest_admission(&self, alias: &str) -> Option<u64> {
        latest_task_admission(
            self.seen_dispatches.values().map(|dispatch| {
                (
                    dispatch.data.instance_id.as_str(),
                    dispatch.data.task_id.as_str(),
                    dispatch.admitted_sequence,
                )
            }),
            alias,
        )
    }

    /// #455 RR4b-2 (register §1.562; `contracts/runtime-interface.md`, "The goal page's needs and
    /// lines"): what the latest evaluated cycle handed out of `instance_id`'s needs, for the goal
    /// page's parts `needs` and `items`: a copy, read under the policy's lock alone.
    pub(crate) fn kept_goal_needs(&self, instance_id: &str) -> crate::goal_page_needs::KeptNeeds {
        crate::goal_page_needs::KeptNeeds::of(self.goal_needs.as_ref(), instance_id)
    }

    /// #455 RR4b-2 fix round 1 (register §1.562): what the latest evaluated cycle judged of
    /// `instance_id`'s lines in effect and the tasks it pressed below them, for the goal page's part
    /// `lines`: a copy, read under the policy's lock alone.
    pub(crate) fn kept_goal_lines(&self, instance_id: &str) -> crate::goal_page_needs::KeptLines {
        crate::goal_page_needs::KeptLines::of(self.goal_needs.as_ref(), instance_id)
    }

    /// Workflow #386 SR-6b, MCP-19a (register §1.143): the latest evaluated cycle's not-run
    /// explanation for `instance` (every instance when absent), with the selected decision's
    /// dispatch state as the dispatch projection holds it now: `pending` before its intent is
    /// recorded.
    pub(crate) fn schedule_explanation(
        &self,
        instance: Option<&str>,
        candidates: bool,
    ) -> actingcommand_contract::RuntimeScheduleExplanation {
        use actingcommand_contract::ScheduleDispatchState;
        self.explanation
            .answer(instance, candidates, |decision_id| {
                match self
                    .seen_dispatches
                    .get(decision_id)
                    .map(|dispatch| dispatch.lifecycle)
                {
                    None => ScheduleDispatchState::Pending,
                    Some(DispatchLifecycle::Intent) => ScheduleDispatchState::Intent,
                    Some(DispatchLifecycle::Admitted) => ScheduleDispatchState::Admitted,
                    Some(DispatchLifecycle::Rejected) => ScheduleDispatchState::Rejected,
                    Some(DispatchLifecycle::Completed) => ScheduleDispatchState::Completed,
                }
            })
    }

    /// SCHED-C1d (register §1.299 SC1-11; `contracts/scheduling/README.md`, "Episodes survive"):
    /// the start's restore of the capped episodes, before the first evaluation. `kept` are the
    /// episodes the start keeps of `host.capped_episodes` (none when it found no fact, or one it
    /// does not keep), `anchor` this start's anchor, which every later record names, and `found`
    /// whether the start found the fact, which it then records again under that anchor. The
    /// episodes are restored under the active catalog ([`CappedMemory::restore`]); the answer
    /// names the episodes dropped because the catalog does not give their pool a declared
    /// valuation, or the problem that refused them all.
    pub(crate) fn restore_capped_episodes(
        &mut self,
        kept: Vec<KeptEpisode>,
        anchor: Option<u64>,
        found: bool,
    ) -> Result<Vec<(String, String)>, CappedStateProblem> {
        self.capped_kept = CappedKept {
            anchor,
            recorded: (!found).then(Vec::new),
        };
        let catalog = self.active.as_ref().map(|active| active.compiled.as_ref());
        match CappedMemory::restore(kept, catalog) {
            Ok(restored) => {
                self.capped = restored.memory;
                Ok(restored.dropped)
            }
            Err(problem) => {
                self.capped = CappedMemory::default();
                Err(problem)
            }
        }
    }

    /// #428 SCHED-C1e (register §1.299 SC1-12; `contracts/scheduling/README.md`, "Lines for one
    /// instance", *Checks*): the pools the active generation gives the instance `instance_alias`
    /// (of `server_id` and `game_id`) with a declared valuation, each by the id its
    /// `scheduling.pool_lines` names it by; none without an active generation.
    pub(crate) fn instance_valued_pools(
        &self,
        instance_alias: &str,
        server_id: &str,
        game_id: &str,
    ) -> BTreeSet<String> {
        self.active
            .as_ref()
            .map(|active| {
                instance_valued_pool_ids(&active.compiled, instance_alias, server_id, game_id)
            })
            .unwrap_or_default()
    }

    /// #428 S168-LB1a (`contracts/instance-fact-store.md`, "Left out of the projection"): whether
    /// the record `event_id` of (`scope`, `fact_key`), which the projection left out for its rows,
    /// is still to be warned of in this start, noting it as warned. A record of the key published
    /// later is another record and is warned of once more.
    pub(crate) fn note_rows_exceeded_warning(
        &mut self,
        scope: &actingcommand_contract::FactScope,
        fact_key: &str,
        event_id: actingcommand_contract::EventId,
    ) -> bool {
        self.rows_exceeded_warned
            .insert((scope.clone(), fact_key.to_owned()), event_id)
            != Some(event_id)
    }

    /// SCHED-C1d: the capped episodes `host.capped_episodes` does not hold yet, with the anchor
    /// to record them under; `None` when it holds them as they are (a cycle that changed no
    /// episode records nothing), Workflow #522 BOOK-B4a-3: or but for a round refused again whole
    /// ([`still_recorded`]).
    pub(crate) fn unrecorded_capped_episodes(&self) -> Option<(Option<u64>, Vec<KeptEpisode>)> {
        let kept = self.capped.kept();
        let recorded = self.capped_kept.recorded.as_ref().is_some_and(|recorded| {
            recorded.len() == kept.len()
                && recorded
                    .iter()
                    .zip(&kept)
                    .all(|(recorded, now)| still_recorded(recorded, now))
        });
        (!recorded).then_some((self.capped_kept.anchor, kept))
    }

    /// SCHED-C1d: `kept` was recorded as `host.capped_episodes`, or its record was refused: the
    /// next change records the episodes again, and no cycle before it tries.
    pub(crate) fn note_capped_episodes_recorded(&mut self, kept: Vec<KeptEpisode>) {
        self.capped_kept.recorded = Some(kept);
    }

    /// SCHED-C1d, test only: the capped episodes the host holds.
    #[cfg(test)]
    pub(crate) fn capped_episodes_for_test(&self) -> CappedMemory {
        self.capped.clone()
    }

    /// Workflow #427-B: the limit of concurrent policy runs the host started with
    /// (`performance.pacing.max_concurrent_runs`, through `PerformanceControlConfig`). Workflow
    /// #429 R-2: an evaluation applies the configuration's value in effect instead whenever the
    /// configuration carries the key.
    pub(crate) fn set_max_concurrent_runs(&mut self, max_concurrent_runs: Option<u16>) {
        self.max_concurrent_runs = max_concurrent_runs;
    }

    /// Workflow #427-B (`contracts/scheduling/README.md`, "Shared run limits"): what takes the
    /// shared run limits' slots as this evaluation starts: every policy dispatch admitted and not
    /// yet settled, across every instance (the performance controller's workloads, read again
    /// under this evaluation's policy lock), and the limit of concurrent runs: Workflow #429 R-2,
    /// `in_effect`, the configuration's value as the cycle starts, else the one the host started
    /// with.
    fn run_slots(&self, in_effect: Option<u16>) -> RuntimeHostResult<RunSlots> {
        Ok(RunSlots {
            admitted_load_profiles: self
                .active_performance_workloads()?
                .into_iter()
                .map(|workload| workload.load_profile)
                .collect(),
            max_concurrent_runs: in_effect.or(self.max_concurrent_runs),
        })
    }

    pub(crate) fn evaluate(
        &mut self,
        facts: &EvaluationFacts,
        resources: &EvaluationResources,
        context: PolicyEvaluationContext<'_>,
    ) -> RuntimeHostResult<PolicyCycle> {
        // #503 CYC-1 (register §1.526, ruling 1): the evaluation's own inputs are timed from here
        // to its `started`, as part of `evaluation_setup_ms`. #503 CYC-2 (register §1.528, ruling
        // 1): call by call, the catalog store's memo waits and generation reads apart.
        let entered = lap_instant();
        let mut setup = SetupTimer::start(self.store.cost_totals());
        let PolicyEvaluationContext {
            procedure_manifest,
            time,
            seed,
            trigger,
            sampled_at_monotonic_ms,
            control_gates,
            instance_occupancy,
            capacity_closed,
            suspension_lift,
            pack_admission,
            fact_refresh,
            remedy,
            random_delay,
            chain_handover,
            blackout,
            blackout_holds,
            rerun,
            max_concurrent_runs,
            no_progress_enabled,
            pool_lines,
            task_held,
            device_groups,
            device_queue,
            device_group_holds,
            switch_cooldowns,
            dispatches_read,
            standard_pack_variables,
            availability_withdrawals,
            asleep,
            idle_sleepers,
            idle_resters,
            entry_blocked,
            failure_paced,
            maintenance_probe,
            external_runners,
        } = context;
        let directive = self.cadence.observe(trigger, time.unix_ms)?;
        if directive.kind == PolicyRecomputeKind::Deferred {
            // Workflow #438 HELD-1: a deferred cycle leaves the table as it was and writes
            // nothing.
            return Ok(PolicyCycle {
                directive,
                evaluation: None,
                pending_dispatch_intents: Vec::new(),
                detection_planning_signals: Vec::new(),
                clock_slot_signals: Vec::new(),
                task_held_signals: Vec::new(),
                measurement: None,
                fact_refresh_transitions: Vec::new(),
                idle_wake_unix_ms: None,
            });
        }
        setup.lap(SetupCall::Cadence, self.store.cost_totals());
        // UPD-1 (design §4.2, `scheduling-blackout.md` position 4a): the instances whose
        // `health.application.update_required` is true in this evaluation's facts.
        let update_pending = crate::application_update::pending_instances(facts);
        // #479 PERSON (the person's wait, before position 4a): the instances whose
        // `health.application.person_required` names a page in this evaluation's facts.
        let person_pending = crate::person_required::pending_instances(facts);
        // MAINT-HOLD (after the person's wait, before position 4a): the instances whose
        // `health.application.maintenance` count defers them at this evaluation's time, each with
        // the time its deferral ends.
        let maintenance_pending =
            crate::maintenance::pending_instances(facts, time.unix_ms, &maintenance_probe);
        // Workflow #411 B15 R4 (model-b15 §9.1): the remedy table of the active catalog, built at
        // the first evaluation under it, and again at most once per interval while a round is
        // open or a stop is recorded; UPD-1: or while an instance waits for its client update,
        // so a store update package placed in place is known as one at the next interval.
        // REMEDY-FILES: at the interval only when its packages' files differ from those it was
        // built from, or it holds a package it could not read (`RemedyState::table_due`).
        // Workflow #442 REM-1: and at once when the procedure manifest of this evaluation is not
        // the one the table was built from. #503 PLACE-R (register §1.569): and at once after a
        // check of the scheduler workbench found the packages' files changed.
        if let Some(active) = &self.active
            && self.remedies.table_due(
                active.generation.catalog_hash(),
                Some(procedure_manifest.digest().as_str()),
                time.unix_ms,
                remedy.table_interval_ms,
                !update_pending.is_empty(),
            )
        {
            let table = crate::remedy::build_table(
                &active.compiled,
                Some(procedure_manifest),
                &facts.instances,
                time.unix_ms,
            );
            self.remedies.set_table(table);
        }
        setup.lap(SetupCall::RemedyTable, self.store.cost_totals());
        let active = self.active.as_ref().ok_or_else(|| {
            request(
                SharedCode::PolicyCatalogUnavailable,
                HostLocation::EvaluatePolicyCycle,
            )
        })?;
        let cost = policy_evaluation_cost(&active.compiled, facts, resources)?;
        setup.lap(SetupCall::EvaluationCost, self.store.cost_totals());
        // Workflow #405 D1: the random delays this evaluation no longer keeps end before its
        // closure reads them.
        self.random_delays.prune(
            active.generation.catalog_hash(),
            random_delay,
            &facts.tasks,
            time.unix_ms,
        );
        setup.lap(SetupCall::RandomDelays, self.store.cost_totals());
        // Workflow #336 R22: the pairs a failure identity schedules for an immediate rerun. RR-1
        // (register §1.221): only those the admission's own predicate admits on the terms this
        // evaluation gives their intents (profile, expected duration E), so a round whose terms
        // a pair no longer keeps never wins its instance only to be refused.
        let mut immediate_retries =
            self.control
                .offered_immediate_retries(&active.compiled, facts, time.unix_ms)?;
        setup.lap(SetupCall::ImmediateRetries, self.store.cost_totals());
        // Workflow #384 D2-S4: the fact refresh's readers, holds and settings for this cycle.
        let refresh_inputs = self.fact_refresh_inputs(
            &active.compiled,
            facts,
            &fact_refresh,
            control_gates,
            instance_occupancy,
            switch_cooldowns,
            device_group_holds,
            capacity_closed,
            blackout_holds,
            time.unix_ms,
        )?;
        setup.lap(SetupCall::FactRefreshInputs, self.store.cost_totals());
        // Workflow #386 SR-4a2: the instance each candidate is judged on at positions 4 and 7.
        let instances: BTreeMap<&str, &InstanceSnapshot> = facts
            .instances
            .iter()
            .map(|instance| (instance.instance_id.as_str(), instance))
            .collect();
        // Workflow #411 B15 R4 (model-b15 §9.2): the remedy plan of this cycle; empty when no
        // bound package declares a remedy or remedies are off.
        let (remedy_plan, remedy_decisions) =
            self.remedy_plan(&active.compiled, facts, time, remedy)?;
        setup.lap(SetupCall::RemedyPlan, self.store.cost_totals());
        // Workflow #463 V3: the remedy parameters it resolved, for the goal page's read-only list.
        self.resolved_parameters
            .clone_from(&remedy_plan.run_parameters);
        // Workflow #463 V2 (register §1.382; `contracts/package-variables.md`, "The run"): the
        // variable values of every pair whose bound package declares variables, read from this
        // evaluation's facts (the memory store's projection; no ledger read) and the table's
        // variables, judged by game once per table. They join the plan's
        // `policy_dispatch_parameters`, whether remedies are on or off. Fix round 1: with a
        // composed standard pack the table is the scheduler workbench's, judged over each whole
        // game root; without one the remedy table's, as before.
        let variable_plan = match standard_pack_variables {
            Some(table) => {
                actingcommand_policy::plan_variable_values(&active.compiled, facts, table)
            }
            None => self
                .remedies
                .table()
                .map(|table| {
                    actingcommand_policy::plan_variable_values(
                        &active.compiled,
                        facts,
                        table.variables(),
                    )
                })
                .unwrap_or_default(),
        };
        let remedy_plan = remedy_plan.with_variable_values(&variable_plan);
        setup.lap(SetupCall::VariablePlan, self.store.cost_totals());
        // Workflow #427-B: the dispatches admitted or running and the limit of concurrent runs
        // (Workflow #429 R-2: the configuration's value in effect as the cycle starts).
        let run_slots = self.run_slots(max_concurrent_runs)?;
        setup.lap(SetupCall::RunSlots, self.store.cost_totals());
        // Workflow #386 SR-2b-2: the owed reruns let in, their stage gate's waits, and the
        // expiries and first waits to record.
        let store = &self.store;
        let rerun_plan = self.reruns.plan(
            self.control.condition_reruns(),
            &rerun,
            time.unix_ms,
            |signal_id| Ok(store.load_planning_signal(signal_id)?.is_some()),
        )?;
        self.rerun_signals
            .extend(rerun_plan.signals.iter().cloned());
        // SR-2b-2 review M1: a pair that owes a rerun in the occurrence it was exhausted in is
        // not rerun at once by R22 either; it waits for its own trigger and cooldown.
        immediate_retries.retain(|pair| !rerun_plan.exhausted.contains(pair));
        setup.lap(SetupCall::RerunPlan, self.store.cost_totals());
        // UPD-1: the catalog tasks whose bound package declares `store_update`, as the remedy
        // table read them; a package the table could not read is no store task.
        let store_tasks = self
            .remedies
            .table()
            .map(crate::remedy::BuiltTable::store_tasks)
            .unwrap_or_default();
        // UPD-1 fix round 3: position 4a also holds every candidate the round settles before it
        // asks the closure below (behind the store update task that took the instance, the shared
        // run limits or a chain handover), so none of a waiting instance but a store update task's
        // is left eligible and unselected.
        let mut instance_holds =
            crate::application_update::instance_holds(&update_pending, &store_tasks);
        // Workflow #490 ENTRY-A (position 4b): every candidate of an entry-blocked instance the
        // round settles before it asks the closure waits with the block's reason as well; fix
        // round 1: but a store update task's.
        crate::entry_block::hold(
            &mut instance_holds,
            entry_blocked,
            &update_pending,
            &store_tasks,
        );
        // MAINT-HOLD: every candidate of an instance a maintenance page defers the round settles
        // before it asks the closure waits with that reason as well, a store update task's too; it
        // replaces the holds of positions 4a and 4b above, and the person's wait below replaces it.
        crate::maintenance::hold(&mut instance_holds, &maintenance_pending);
        // #479 PERSON: every candidate of an instance that waits for a person the round settles
        // before it asks the closure waits with that reason as well, a store update task's too;
        // it replaces the holds of positions 4a and 4b above.
        crate::person_required::hold(&mut instance_holds, &person_pending);
        // Workflow #437 MAPP-2b (`contracts/device-group.md`, "The member's switch cooldown"): a
        // member in its switch cooldown is held whole at position 2, so every candidate of it the
        // round settles before asking the closure below (behind another member's winner of the
        // device, the shared run limits or a chain handover) waits with the cooldown's reason
        // too; position 2 comes before UPD-1's position 4a, so the cooldown replaces its hold.
        for (alias, until_unix_ms) in switch_cooldowns {
            let (reason, gate) =
                crate::fact_refresh::switch_cooldown_hold(alias, *until_unix_ms).reason_and_gate();
            instance_holds.hold(alias.clone(), reason, gate, BTreeSet::new());
        }
        // #486 ASLEEP-1 (register §1.497; `scheduling/README.md`, "An asleep instance"): each
        // instance asleep is judged as if it were available, and the candidate the round would
        // select there waits as the task the instance is woken for (`instance_asleep_wake_due`).
        for alias in asleep {
            instance_holds.mark_asleep(alias.clone());
        }
        setup.lap(SetupCall::InstanceHolds, self.store.cost_totals());
        // Workflow #429 R-8 (`scheduling-blackout.md`, "Order of the deferrals", position 5;
        // `instance-fact-store.md`, "Pack schedule facts"): each instance's pack schedule as this
        // evaluation's facts hold it, and the package each catalog task runs as the remedy table
        // read it. Without a `session.pack.schedule` record it defers and reports nothing.
        let pack_schedule = crate::pack_schedule::CycleSchedule::new(
            facts,
            self.remedies
                .table()
                .map(crate::remedy::BuiltTable::task_packages),
            time.unix_ms,
        );
        // External runners R3 (`scheduling-blackout.md`, "Order of the deferrals", position 5b): the
        // deferral of a pair whose package needs an external runner of a kind none of its
        // application's is of, by the table's reading of the package and the runners in effect. Its
        // three readers below ask this one: the closure, the look ahead behind a hold and the look
        // ahead before a candidate's time.
        let runner_table = self.remedies.table();
        let runner_missing = |task_id: &str, instance_id: &str| {
            external_runner_deferral(external_runners, runner_table, task_id, instance_id)
        };
        setup.lap(SetupCall::PackSchedule, self.store.cost_totals());
        // SS-4 (register §1.231; `scheduling/README.md`, "No-progress guard"): an instance with
        // the guard off keeps none, and every guard a basis reading of another value released is
        // gone; the armed ones hold their pairs in this evaluation. #455 P2 fix round 1 (register
        // §1.505): with the readings given the pools read from rows of a list, so a list read
        // again with another sum releases a guard whose basis holds its key.
        let no_progress_on = |alias: &str| no_progress_enabled.get(alias).copied().unwrap_or(false);
        self.no_progress.observe_with_readings(
            &active.compiled,
            facts,
            fact_refresh.left_out.pool_readings(),
            time,
            no_progress_on,
        )?;
        let no_progress_guards = self.no_progress.guards();
        // SS-2h (register §1.289; `scheduling/README.md`, "Capped spending order"): the capped
        // episodes the evaluation reads and updates, taken out for the call and put back after it,
        // whatever its result.
        let mut capped = std::mem::take(&mut self.capped);
        let deferrals = clock_slot::Deferrals::default();
        setup.lap(SetupCall::NoProgress, self.store.cost_totals());
        #[cfg(test)]
        delay_cycle_stretch_for_test(CycleStretch::EvaluationSetup);
        let started = lap_instant();
        let evaluation_setup_micros = micros_between(entered, started);
        let evaluation_setup_calls = setup.times();
        // #428 SCHED-C1e (register §1.299 SC1-12): with the lines each instance's
        // `scheduling.pool_lines` in effect gives its pools as the cycle starts; #428 S168-LB1a:
        // with the keys the projection left out for their record list's rows.
        let left_out = fact_refresh.left_out;
        // #484 IDLE-W2 (register §1.488; `runtime-config.md`, "What wakes an idle instance"): for
        // the idle plan alone, what positions 3 to 8 of the order of the deferrals would answer a
        // candidate that a hold of its instance (positions 1 and 2) defers, each position's own
        // reading, read only: no lift check of a suspended package or a paused task, nothing
        // copied, drawn or noted for a clock slot. `Some(through)`: the first later position that would hold the
        // candidate back, with the time it lets it through (none: it names none); `None`: none
        // would, so the candidate could be dispatched once the hold ends. The evaluation, its
        // decisions and the not-run explanation do not read it. Fix round 1 (review-1845): the
        // outcomes of its failures that do not stop the Runtime (`look_ahead_failures`), which the
        // cycle says in the daemon's log.
        let mut held_ahead = crate::schedule_explanation::IdleHeldAhead::new();
        let mut look_ahead_failures = Vec::new();
        // #486 ASLEEP-1 fix round 1 (#486 ASLEEP-2, rulings 2 and 7): the instances whose idle plan
        // takes no wake from a decision a gate without a time holds, nor from one whose wake is
        // only a regenerating pool's next step: those whose idle action can put them to sleep and
        // (Workflow #526 rest plan, 0.12.180) those whose plan a rest is decided by.
        let plan_sleepers = idle_sleepers | idle_resters;
        // #486 ASLEEP-3 (register §1.512, ruling 3; fix round 1): the instances on which a later
        // position that names no time holds a candidate back for the idle plan, outside any hold
        // (`hold_back_untimed`): the asleep ones and every one whose idle action can sleep. Idle
        // plan first slice (0.12.181, the coordinator's ruling of 12-20): and every one whose plan a
        // rest is decided by, so that such a position keeps no rest from coming either (ASLEEP-4's
        // look ahead below reads the same pair); for the idle plan alone.
        let sleepers = (asleep, &plan_sleepers);
        let look_ahead = |intent: &DispatchIntent| -> RuntimeHostResult<Option<Option<u64>>> {
            // Fix round 1, tests: the look ahead fails as a position that cannot answer fails.
            #[cfg(test)]
            if LOOK_AHEAD_FAILS_FOR_TEST.with(std::cell::Cell::get) {
                return Err(request(
                    HostCode::PolicyEvaluationRejected,
                    HostLocation::EvaluatePolicyCycle,
                ));
            }
            // Since 0.12.198, position 2a: while the disk capacity gate is closed, an asleep
            // instance is woken for no task: the wake's startup package would be refused and not
            // queued again, and the task would then meet an application nobody started. It counts
            // as held back with no time; the gate's opening brings the evaluation that wakes it.
            // An awake instance's candidate stays due behind the gate, as behind any hold of
            // positions 1 and 2, so a gate that closes for a moment puts nothing to sleep.
            if capacity_closed && asleep.contains(&intent.instance_id) {
                return Ok(Some(None));
            }
            // Position 3, without its lift check (which may lift, copy or record).
            if pack_admission.suspends(suspension_lift, &intent.procedure_ref)? {
                return Ok(Some(None));
            }
            // Position 4.
            if let Some(covering) = blackout_holds.get(&intent.instance_id) {
                return Ok(Some(deferred_wake(
                    &BlackoutGate::Active(covering.clone()).eligibility(&intent.instance_id, false),
                )));
            }
            // MAINT-HOLD (after the person's wait): let through at the deferral's end.
            if let Some(held) = maintenance_pending.get(&intent.instance_id) {
                return Ok(Some(Some(held.until_unix_ms)));
            }
            // Position 4a.
            if update_pending.contains(&intent.instance_id)
                && !store_tasks.contains(&intent.task_id)
            {
                return Ok(Some(None));
            }
            // Position 4b's pair (Workflow #490 ENTRY-A fix round 4; #486 ASLEEP-1 fix round 2,
            // `scheduling-blackout.md`, "The idle plan behind a hold"): on an instance not blocked,
            // or for a store update task that passes the block, a task that waits after its
            // failures at the entry, or is set aside for its window, is let through at that end.
            // The block itself is not read: a blocked instance's candidate counts due.
            if (entry_blocked.get(&intent.instance_id).is_none()
                || store_tasks.contains(&intent.task_id))
                && let Some(waiting) = entry_blocked.pair_deferral(
                    &intent.instance_id,
                    &intent.task_id,
                    time.unix_ms,
                    false,
                )
            {
                return Ok(Some(deferred_wake(&waiting)));
            }
            // #503 PACE (register §1.545, ruling 6): then, as at position 4b, a task whose
            // scheduled runs keep failing waits from its second failure in a row on, or is set
            // aside for its window, and is let through at that end.
            if (entry_blocked.get(&intent.instance_id).is_none()
                || store_tasks.contains(&intent.task_id))
                && let Some(waiting) = failure_paced.deferral(
                    &intent.instance_id,
                    &intent.task_id,
                    time.unix_ms,
                    false,
                )
            {
                return Ok(Some(deferred_wake(&waiting)));
            }
            // Positions 5 and 6, and between them (Workflow #500 SV-2) position 5a: the package's
            // declaration in force refuses a value the task's rule carries (fix round 1), or a
            // value set on the application excludes the rule, with no time of its own; then (External
            // runners R3) position 5b: no external runner of a kind the package needs is attached to
            // the application, with no time of its own either.
            if let Some(deferral) =
                pack_schedule.deferral(&intent.task_id, &intent.instance_id, false)
            {
                return Ok(Some(deferred_wake(&deferral)));
            }
            if rule_value_deferral(&variable_plan, &intent.task_id, &intent.instance_id).is_some() {
                return Ok(Some(None));
            }
            if runner_missing(&intent.task_id, &intent.instance_id).is_some() {
                return Ok(Some(None));
            }
            if let Some(deferral) = rerun_plan.deferral(&intent.task_id, &intent.instance_id) {
                return Ok(Some(deferred_wake(&deferral)));
            }
            // Position 7.
            let instance = instances
                .get(intent.instance_id.as_str())
                .copied()
                .ok_or_else(|| {
                    request(
                        HostCode::PolicyEvaluationRejected,
                        HostLocation::EvaluatePolicyCycle,
                    )
                })?;
            if let Some(gate) = blackout.quiet_gate(
                &active.compiled,
                instance,
                intent,
                time,
                evaluation_deadline_ms(intent),
            )? {
                return Ok(Some(deferred_wake(
                    &gate.eligibility(&intent.instance_id, false),
                )));
            }
            // Position 8a.
            if let Some(deferral) = remedy_plan.deferral(&intent.task_id, &intent.instance_id) {
                return Ok(Some(deferral.next_wake_unix_ms));
            }
            // Position 8: budgets, the activity window and interval, the backoff, a task pause;
            // the denial's release is its own next eligible time. Without the lift view, whose
            // check measures packages into its memory: a paused task counts as still paused.
            match self.control.preview_admission_lifted(
                &active.compiled,
                intent,
                time.unix_ms,
                None,
            ) {
                Ok(_) => Ok(None),
                Err(error) if is_availability_denial(&error) => {
                    Ok(Some(error.policy_rejection().next_eligible_unix_ms))
                }
                Err(error) => Err(error),
            }
        };
        // Workflow #437 MAPP-1: with one pick per device, each member of a group of several
        // keyed by its device. #455 RR4b-2 (register §1.562): with what it gives of the needs.
        let evaluation = evaluate_with_goal_needs::<RuntimeHostError>(
            &active.compiled,
            facts,
            resources,
            time,
            seed,
            &immediate_retries,
            &refresh_inputs,
            &remedy_plan,
            // Workflow #411 B41: a chain step that hands over on its page goes first; the entry
            // of its package is read only for a candidate that follows its predecessor there.
            chain_handover,
            &run_slots,
            &rerun_plan.owed,
            &instance_holds,
            &no_progress_guards,
            &mut capped,
            pool_lines,
            left_out,
            device_groups,
            |task, _instance_id, page_id| {
                Ok(crate::host::chain_entry_holds_page(
                    procedure_manifest,
                    task,
                    page_id,
                ))
            },
            deferrals.capture(|intent| {
                // Workflow #384 D2-S4: a fact refresh's deferrals name their gate and class.
                let refresh = intent.task_id == FACT_REFRESH_TASK_ID;
                // A control gate (`scheduling-blackout.md`, "Order of the deferrals", positions
                // 1a to 1d: Workflow #191 ps1, #403, #429 R-7a2, in the one order of R-7a §2.6),
                // then a held instance or a takeover cooldown (position 2, #369 W-1). Workflow
                // #437 MAPP-1b: between them, for a member of a device group of several, a wait
                // for another member of its device. Since 0.12.198: after them, on every instance,
                // the closed disk capacity gate (position 2a).
                if let Some(hold) = crate::fact_refresh::member_hold(
                    &intent.instance_id,
                    &control_gates(&intent.instance_id),
                    switch_cooldowns.get(&intent.instance_id).copied(),
                    device_group_holds.get(&intent.instance_id),
                    instance_occupancy(&intent.instance_id),
                    capacity_closed,
                ) {
                    // #484 IDLE-W2: what the later positions would answer, for the idle plan
                    // alone; the decision is the hold's, as before. Fix round 1 (review-1845): a
                    // later position that cannot answer here leaves the candidate counted as
                    // before (due), and its failure is said: one that stops the Runtime ends this
                    // evaluation, as it ends the evaluation that reads that position itself; any
                    // other goes to the cycle, which writes it to the daemon's log as a skipped
                    // background step is written.
                    if !refresh {
                        let answer = match look_ahead(intent) {
                            Ok(answer) => answer,
                            Err(error) if error.halts_runtime() => return Err(error),
                            Err(error) => {
                                look_ahead_failures.push(error.outcome());
                                None
                            }
                        };
                        // #486 ASLEEP-2 (register §1.506, ruling 1; `scheduling/README.md`, "An
                        // asleep instance"): on an instance asleep with its application closed or
                        // closing (named asleep while the projection holds it available), no
                        // candidate is due through the look ahead, which reads no benefit gate, no
                        // pool line and no no-progress guard: one no later position holds back, or
                        // whose later positions cannot answer, counts as held back by a later
                        // position that names no time (not due, no wake of its own). Once the hold
                        // ends, the evaluation judges it, and the candidate it would select there
                        // is the task the instance is woken for.
                        let closed = asleep.contains(&intent.instance_id)
                            && instances
                                .get(intent.instance_id.as_str())
                                .is_some_and(|instance| instance.available);
                        let counted = if answer.is_none() && closed {
                            Some(None)
                        } else {
                            answer
                        };
                        if let Some(through) = counted {
                            held_ahead
                                .entry(intent.instance_id.clone())
                                .or_default()
                                .insert(intent.task_id.clone(), through);
                        }
                    }
                    return Ok(hold.eligibility(refresh));
                }
                // Workflow #386 SR-3 (scheduling model §2.4 item 3; `scheduling-blackout.md`,
                // "Order of the deferrals", position 3): the task package is suspended.
                if let Some(reason) = pack_admission.deferral(suspension_lift, intent, time.unix_ms)?
                {
                    let suspended = CandidateEligibility::Deferred {
                        reason,
                        next_wake_unix_ms: None,
                    };
                    // #486 ASLEEP-3 (register §1.512, ruling 3): on an asleep instance, for the
                    // idle plan alone, held back with no time (`hold_back_untimed`).
                    hold_back_untimed(&mut held_ahead, sleepers, intent, &suspended);
                    return Ok(suspended);
                }
                // Workflow #386 SR-4a2 (`scheduling-blackout.md`, "Order of the deferrals",
                // position 4): a blackout covers the instance; the candidate wakes at its end.
                if let Some(covering) = blackout_holds.get(&intent.instance_id) {
                    return Ok(BlackoutGate::Active(covering.clone())
                        .eligibility(&intent.instance_id, refresh));
                }
                // #479 PERSON (`scheduling-blackout.md`, "Order of the deferrals", the person's
                // wait, before position 4a): the instance waits for a person; every candidate (a
                // store update package's task, an owed rerun, an immediate rerun, a remedy
                // request, the fact refresh) waits with no wake of its own.
                if let Some(wait) = person_pending.get(&intent.instance_id) {
                    return Ok(crate::person_required::deferral(
                        &intent.instance_id,
                        wait,
                        refresh,
                    ));
                }
                // MAINT-HOLD (`scheduling-blackout.md`, "Order of the deferrals", after the
                // person's wait, before position 4a): a run on the instance met a maintenance page
                // lately; every candidate (a store update package's task, an owed rerun, an
                // immediate rerun, a remedy request, the fact refresh) waits until the deferral's
                // end, its wake.
                if let Some(held) = maintenance_pending.get(&intent.instance_id) {
                    return Ok(crate::maintenance::deferral(
                        &intent.instance_id,
                        held,
                        refresh,
                    ));
                }
                // UPD-1 (`scheduling-blackout.md`, "Order of the deferrals", position 4a): the
                // instance waits for its client update; only a store update package's task
                // passes, every other candidate (an owed rerun, an immediate rerun, a remedy
                // request, the fact refresh) waits with no wake of its own.
                if update_pending.contains(&intent.instance_id)
                    && !store_tasks.contains(&intent.task_id)
                {
                    return Ok(crate::application_update::deferral(
                        &intent.instance_id,
                        refresh,
                    ));
                }
                // Workflow #490 ENTRY-A (`scheduling-blackout.md`, "Order of the deferrals",
                // position 4b): a scheduled run's failure at its entry blocked the instance; every
                // candidate (an owed rerun, an immediate rerun, a remedy request, the fact refresh)
                // waits with no wake of its own until a recovery or a run of the instance
                // succeeds, a resume lifts a pause of it, or the Runtime restarts. Fix round 1: a
                // store update package's task passes (as at 4a): an instance whose game asks for
                // an update fails every entry, and only that task can end it.
                if let Some(gate) = entry_blocked.get(&intent.instance_id)
                    && !store_tasks.contains(&intent.task_id)
                {
                    return Ok(crate::entry_block::deferral(
                        &intent.instance_id,
                        gate,
                        refresh,
                    ));
                }
                // Workflow #490 ENTRY-A fix round 4 (rulings 2 and 3; position 4b): the task's
                // scheduled runs keep failing at their entry on the instance: it waits there after
                // each failure, or is set aside until its activity window ends; each wakes at its
                // end. The instance's other tasks are not held.
                if let Some(waiting) = entry_blocked.pair_deferral(
                    &intent.instance_id,
                    &intent.task_id,
                    time.unix_ms,
                    refresh,
                ) {
                    return Ok(waiting);
                }
                // #503 PACE (register §1.545; position 4b, after the entry's pairs): the task's
                // scheduled runs keep failing on the instance: from its second failure in a row on
                // it waits there after each, or is set aside until its activity window ends; each
                // wakes at its end. Every candidate of the pair is held, whatever makes it one;
                // the instance's other tasks are not.
                if let Some(waiting) = failure_paced.deferral(
                    &intent.instance_id,
                    &intent.task_id,
                    time.unix_ms,
                    refresh,
                ) {
                    return Ok(waiting);
                }
                // Workflow #429 R-8 (position 5, after `pack_registry_not_loaded`, which #389 U-3
                // adds): the instance's pack schedule closes the package the candidate's task
                // runs; it wakes when the covering row ends.
                if let Some(closed) =
                    pack_schedule.deferral(&intent.task_id, &intent.instance_id, refresh)
                {
                    // #486 ASLEEP-3 (ruling 3): a row with no end names no time.
                    hold_back_untimed(&mut held_ahead, sleepers, intent, &closed);
                    return Ok(closed);
                }
                // Workflow #500 SV-2 (register §1.511; `scheduling-blackout.md`, "Order of the
                // deferrals", position 5a): the task's rule carries a value the package's
                // declaration in force does not take (fix round 1), or one for a variable the
                // application holds another value set for, which decides which rules run; the
                // candidate waits with no wake of its own and, for the idle plan, is held back with
                // no time as any untimed later position (#486 ASLEEP-3, `hold_back_untimed`).
                if let Some(excluded) =
                    rule_value_deferral(&variable_plan, &intent.task_id, &intent.instance_id)
                {
                    hold_back_untimed(&mut held_ahead, sleepers, intent, &excluded);
                    return Ok(excluded);
                }
                // External runners R3 (`scheduling-blackout.md`, "Order of the deferrals", position
                // 5b): the task's package has a step for an external runner of a kind none attached
                // to the application is of: its run would only end there. Every candidate of the
                // pair waits with no wake of its own, attaching one wakes the evaluation, and for
                // the idle plan it is held back with no time as at position 5a.
                if let Some(waiting) = runner_missing(&intent.task_id, &intent.instance_id) {
                    hold_back_untimed(&mut held_ahead, sleepers, intent, &waiting);
                    return Ok(waiting);
                }
                // Workflow #386 SR-2b-2 (`scheduling-blackout.md`, "Order of the deferrals",
                // position 6): an owed rerun waits for the instance's pacing stage.
                if let Some(waiting) = rerun_plan.deferral(&intent.task_id, &intent.instance_id) {
                    hold_back_untimed(&mut held_ahead, sleepers, intent, &waiting);
                    return Ok(waiting);
                }
                let instance = instances
                    .get(intent.instance_id.as_str())
                    .copied()
                    .ok_or_else(|| {
                        request(
                            HostCode::PolicyEvaluationRejected,
                            HostLocation::EvaluatePolicyCycle,
                        )
                    })?;
                // Workflow #386 SR-4a2 (position 7): the quiet before the next blackout, then the
                // day boundary (SCH-M D-4, D-6).
                let deadline_ms = evaluation_deadline_ms(intent);
                if let Some(gate) =
                    blackout.quiet_gate(&active.compiled, instance, intent, time, deadline_ms)?
                {
                    return Ok(gate.eligibility(&intent.instance_id, refresh));
                }
                // Workflow #411 B15 R4 (`scheduling-blackout.md`, "Order of the deferrals",
                // position 8a): a remedy round holds the task, or stopped it for a person, after
                // positions 1 to 7 and before availability.
                if let Some(deferral) = remedy_plan.deferral(&intent.task_id, &intent.instance_id) {
                    let held = CandidateEligibility::Deferred {
                        reason: deferral.reason.clone(),
                        next_wake_unix_ms: deferral.next_wake_unix_ms,
                    };
                    hold_back_untimed(&mut held_ahead, sleepers, intent, &held);
                    return Ok(held);
                }
                match self.control.preview_admission_lifted(
                    &active.compiled,
                    intent,
                    time.unix_ms,
                    Some(suspension_lift),
                ) {
                    // Workflow #405 D1 (`scheduling-blackout.md`, "Order of the deferrals",
                    // position 9): an instance with the random delay on waits its pair's delay.
                    // Workflow #411 B8: an eligible candidate carries the runs its daily budgets
                    // still allow after this dispatch, as the admission preview counted them.
                    // Workflow #386 SR-4a2: a draw is cut at the quiet point before the next
                    // blackout, so its planned start still passes position 7.
                    Ok(admission) => random_delay
                        .get(&intent.instance_id)
                        .filter(|delay| delay.enabled)
                        .map(|delay| {
                            blackout.quiet_point(
                                &active.compiled,
                                instance,
                                intent,
                                time,
                                delay.max_ms,
                            )
                        })
                        .transpose()
                        .map(Option::flatten)
                        .and_then(|quiet_point| {
                            self.random_delays.gate(
                                intent,
                                random_delay.get(&intent.instance_id),
                                seed,
                                &active.compiled.catalog().activity.profiles,
                                time.unix_ms,
                                refresh,
                                quiet_point,
                            )
                        })
                        .map(|eligibility| match eligibility {
                            // SS-3: without a daily dimension the pair is plainly eligible.
                            CandidateEligibility::Eligible => daily_remaining(&admission.budget)
                                .map_or(CandidateEligibility::Eligible, |daily_remaining| {
                                    CandidateEligibility::EligibleWithDailyRemaining {
                                        daily_remaining,
                                    }
                                }),
                            other => other,
                        }),
                    Err(error) if is_availability_denial(&error) => {
                        let rejection = error.policy_rejection();
                        deferrals.note_budget(&rejection);
                        let reason = DecisionReason {
                            // The denial's own outcome: its host code with its values.
                            outcome: rejection.outcome.clone(),
                            detail: format!(
                                "Runtime control availability: budget={:?}; next_eligible_unix_ms={:?}",
                                rejection.budget, rejection.next_eligible_unix_ms
                            ),
                        };
                        match Code::relayed(error.code()).filter(|_| refresh) {
                            Some(gate) => Ok(crate::fact_refresh::refresh_denial(
                                gate,
                                rejection.budget.as_ref().map(|budget| budget.dimension),
                                reason,
                                rejection.next_eligible_unix_ms,
                            )),
                            None => {
                                // #486 ASLEEP-3 (ruling 3): a denial with no release names no
                                // time (a paused task, a budget with no next eligible time).
                                let denied = CandidateEligibility::Deferred {
                                    reason,
                                    next_wake_unix_ms: rejection.next_eligible_unix_ms,
                                };
                                hold_back_untimed(&mut held_ahead, sleepers, intent, &denied);
                                Ok(denied)
                            }
                        }
                    }
                    Err(error) => Err(error),
                }
            }),
        );
        self.capped = capped;
        // SS-4b (register §1.310; `scheduling/README.md`, "No-progress guard"): a guard the
        // evaluation released because its pair was due for another cause is forgotten, whatever
        // the evaluation's result, so it stays released.
        self.no_progress.forget_released(&no_progress_guards);
        // #484 IDLE-W2 fix round 1: the look ahead's failures are kept for the cycle whatever the
        // evaluation's result, so none is lost behind a failed evaluation.
        self.idle_look_ahead_failures.extend(look_ahead_failures);
        let (mut evaluation, mut taken_needs) = evaluation?;
        procedure_manifest.bind_evaluation(&mut evaluation)?;
        // Workflow #411 B15 R4 (model-b15 §7.5 to §7.7): the stops, lifts and expiries the plan
        // and the evaluation decided, each checked against the planning-signal projection before
        // the cycle's recorder writes it (once per id, across restarts too).
        let mut remedy_signals = Vec::new();
        for signal in remedy_plan.signals_after(&evaluation) {
            if self
                .store
                .load_planning_signal(&signal.signal_id)?
                .is_none()
            {
                remedy_signals.push(crate::remedy::signal_event(signal, time.unix_ms));
            }
        }
        let remedy_active = !remedy_plan.overrides.is_empty()
            || !remedy_plan.deferrals.is_empty()
            || !remedy_signals.is_empty();
        let evaluated = lap_instant();
        let elapsed_micros = u64::try_from(
            evaluated.saturating_duration_since(started).as_micros(),
        )
        .map_err(|_| {
            fatal(
                HostCode::PolicyEvaluationMeasurementOverflow,
                HostLocation::MeasurePolicyEvaluation,
            )
        })?;
        let pending_dispatch_intents: Vec<DispatchIntent> = evaluation
            .dispatch_intents
            .iter()
            .filter(|intent| !self.seen_dispatches.contains_key(&intent.decision_id))
            .cloned()
            .collect();
        // Workflow #463 V2: a value set on an application that a new dispatch does not hand its
        // run is warned once per (instance, name, declaration) since the start, in memory only.
        // Fix round 1: and per stored value, so another value not applied is warned again.
        for intent in &pending_dispatch_intents {
            for value in variable_plan.not_applied(&intent.task_id, &intent.instance_id) {
                let key = WarnedVariableValue {
                    instance_id: intent.instance_id.clone(),
                    variable_name: value.variable_name.clone(),
                    declaration_sha256: value.declaration_sha256.clone(),
                    value_sha256: value.value_sha256.clone(),
                };
                if self.variable_warned.insert(key) {
                    self.variable_warnings.push(
                        Outcome::new(crate::codes::GoalValueCode::NotApplied)
                            .operation(HostLocation::EvaluatePolicyCycle)
                            .instance_id(intent.instance_id.as_str())
                            .task_id(intent.task_id.as_str())
                            .package_id(value.package_id.as_str())
                            .variable_name(value.variable_name.as_str())
                            .declaration_sha256(value.declaration_sha256.as_str())
                            .variable_problem(value.problem),
                    );
                }
            }
            // Fix round 2: a dispatched package the workbench could not read hands its run no
            // value and the run reads the package's defaults; nothing is skipped silently, so it
            // is warned once per (instance, package, state of its files) since the start.
            if let Some(unread) = variable_plan.unread(&intent.task_id, &intent.instance_id)
                && self.unread_variables_warned.insert((
                    intent.instance_id.clone(),
                    unread.package_id.clone(),
                    unread.files_state.clone(),
                ))
            {
                self.variable_warnings.push(
                    Outcome::new(crate::codes::GoalValueCode::PackageUnreadable)
                        .operation(HostLocation::EvaluatePolicyCycle)
                        .instance_id(intent.instance_id.as_str())
                        .task_id(intent.task_id.as_str())
                        .package_id(unread.package_id.as_str()),
                );
            }
        }
        // #503 CYC-1 (register §1.526, ruling 1): read here, before the no-progress capture and
        // the detection preview, which change nothing it reads, so that no untimed stretch is left
        // between the detection preview and the clock slots' preview.
        let in_flight = self
            .seen_dispatches
            .values()
            .filter(|dispatch| {
                matches!(
                    dispatch.lifecycle,
                    DispatchLifecycle::Intent | DispatchLifecycle::Admitted
                )
            })
            .map(|dispatch| {
                (
                    dispatch.data.task_id.as_str(),
                    dispatch.data.instance_id.as_str(),
                )
            })
            .collect::<BTreeSet<_>>();
        // SS-4: the basis of each new intent, as this evaluation read its facts; its admission
        // arms the pair's guard (`commit_admission`). #455 P2 fix round 1: and the readings given
        // the pools read from rows of a list, as this evaluation read them.
        #[cfg(test)]
        delay_cycle_stretch_for_test(CycleStretch::NoProgress);
        self.no_progress.capture_with_readings(
            &active.compiled,
            facts,
            resources,
            left_out.pool_readings(),
            time,
            &pending_dispatch_intents,
            no_progress_on,
        )?;
        // #503 CYC-1 (ruling 1): from the evaluation's end through the capture above, then the
        // detection preview with its reads of the store (ruling 2: none the host already knows the
        // answer to, `preview_detection_planning_signals`).
        let detection_started = lap_instant();
        let no_progress_micros = micros_between(evaluated, detection_started);
        #[cfg(test)]
        delay_cycle_stretch_for_test(CycleStretch::DetectionPreview);
        let (detection_planning_signals, detection_preview_store_reads) =
            preview_detection_planning_signals(
                &self.store,
                &mut self.detection_quota,
                &mut self.detection_signal_answers,
                &active.compiled,
                facts,
                left_out,
                &evaluation,
                &pending_dispatch_intents,
                time.unix_ms,
            )?;
        // #486 ASLEEP-5 (register §1.524, ruling 4): the preview timed and counted for the daemon's
        // line of the cycle.
        let clock_slots_started = lap_instant();
        let detection_preview_micros = micros_between(detection_started, clock_slots_started);
        let (clock_slot_signals, mut clock_slots) = clock_slot::preview(
            &self.store,
            &mut self.clock_slots_recorded,
            &active.compiled,
            facts,
            resources,
            left_out.pool_readings(),
            &evaluation,
            &pending_dispatch_intents,
            &in_flight,
            deferrals,
            time,
        )?;
        let clock_slots_ended = lap_instant();
        clock_slots.micros = micros_between(clock_slots_started, clock_slots_ended);
        #[cfg(test)]
        delay_cycle_stretch_for_test(CycleStretch::Explanation);
        self.eligibility
            .stage(&evaluation, time.unix_ms, &in_flight);
        // Workflow #437 ORD-1c: the queue waits of the members of a device of several, staged as
        // the eligibility ages are; nothing on a host without one.
        if queue_order_on() {
            self.queue_waits
                .stage(&evaluation, time.unix_ms, &in_flight, device_queue);
        }
        self.random_delays.retain_eligible(&evaluation);
        self.arbitration
            .extend(instance_arbitration_ranks(&evaluation));
        // Workflow #469 H1 (register §1.397): who withdrew an unavailable instance's
        // availability, on its decisions' `instance_unavailable` reasons, so the explanation below
        // and its held records carry the word; every step above judged the evaluation without it.
        set_availability_words(&mut evaluation, availability_withdrawals);
        // Workflow #386 SR-6b, MCP-19a (register §1.143): the not-run explanation of this
        // evaluation, before the host adds its notes to the decisions. SCH-M ED-2 (§3.4
        // "Visible"): each row with the duration its dispatch would reserve.
        let mut expected = BTreeMap::<&str, BTreeMap<&str, (u64, u8)>>::new();
        for state in &facts.tasks {
            if let (Some(expected_ms), Some(runs)) =
                (state.expected_runtime_ms, state.expected_runtime_runs)
            {
                expected
                    .entry(state.task_id.as_str())
                    .or_default()
                    .insert(state.instance_id.as_str(), (expected_ms, runs));
            }
        }
        let refresh_declared_ms = fact_refresh.settings.expected_duration_ms;
        let compiled = &active.compiled;
        // IDLE-WG (0.12.27): the instances a blackout or a closed activity window holds back now,
        // whatever gate their candidates' decisions name first, so the idle plan wakes an idle
        // instance only for a task that could be dispatched now.
        let held_back = crate::schedule_explanation::idle_held_back(
            instances.iter().map(|(alias, instance)| {
                (
                    *alias,
                    matching_activity_profile(&compiled.catalog().activity.profiles, instance),
                )
            }),
            blackout_holds,
            time.unix_ms,
        )
        .map_err(|_| {
            fatal(
                HostCode::PolicyActivityDayOverflow,
                HostLocation::ResolveActivityWindow,
            )
        })?;
        // #484 IDLE-W2 fix round 2 (the host test of a restart; production 0.12.74 on 11-19 at
        // 08:36, the deploy's restart, where the first cycle under a restored pause woke an
        // application closed as idle): a start withholds the availability of each instance it
        // prepares until its self-check passes and prepares none whose restored pause released
        // it, which stays unavailable until the resume's reconnect proves it again. The
        // evaluation blocks each candidate of an unavailable instance past its trigger at
        // placement, before the order of the deferrals, so the look ahead above never read it,
        // and the idle plan counted it due (no wake of its own) or took its trigger's next time
        // as its wake. On an instance the idle action closed, while a hold of it (positions 1
        // and 2) holds it too, such a candidate cannot be dispatched before that hold ends and
        // the availability is proven again, a time nothing names: for the idle plan alone it
        // counts as held back by a later position that names no time (not due, no wake of its
        // own). Once no such hold stands the evaluation reads it as before, whether or not the
        // instance is available again; nothing a dispatch decides reads this. Fix round 3: the
        // decision is blocked because the instance is unavailable (its `instance_unavailable`
        // reason, read as `set_availability_words` reads it), so another block the placement
        // gains is not taken for this one.
        for decision in &evaluation.decisions {
            let Some(alias) = decision.instance_id.as_deref() else {
                continue;
            };
            if decision.task_id != FACT_REFRESH_TASK_ID
                && decision.state == SchedulingDecisionState::Blocked
                && decision.eligibility == EligibilityState::True
                && decision.reasons.iter().any(|reason| {
                    reason
                        .outcome
                        .is(actingcommand_policy::PolicyCode::InstanceUnavailable)
                })
                && fact_refresh.idle_closed.contains_key(alias)
                && instances
                    .get(alias)
                    .is_some_and(|instance| !instance.available)
                && crate::fact_refresh::member_hold(
                    alias,
                    &control_gates(alias),
                    switch_cooldowns.get(alias).copied(),
                    device_group_holds.get(alias),
                    instance_occupancy(alias),
                    capacity_closed,
                )
                .is_some()
            {
                held_ahead
                    .entry(alias.to_owned())
                    .or_default()
                    .insert(decision.task_id.clone(), None);
            }
        }
        // #486 ASLEEP-4 (register §1.520, rulings 1 and 2; `scheduling/README.md`, "A later
        // position that names no time"; `runtime-config.md`, "What wakes an idle instance"): for
        // the idle plan alone, a decision whose own wake is a time that has not come (its trigger's
        // next time, a cooldown's end, a time-bound position's release), on an instance asleep or
        // one whose idle action can put it to sleep, counts as held back by a later position that
        // names no time (`held_ahead`, `None`: not due, no wake of its own) when such a position
        // would hold it once that time has come. Production 0.12.81 on 11-23: an instance asleep
        // since 00:07 was woken at 03:34:40 for a reading task due at 03:39:40, which its closed
        // pack schedule then held back; fifteen minutes awake for nothing. The look ahead asks
        // ASLEEP-3's positions for the candidate as if its earlier position had let it through,
        // each through the reader the closure above asks and judged as `hold_back_untimed` judges
        // an eligible candidate (`names_no_time`, `hold_back_with_no_time`): position 3 without its
        // lift check (as #484's look ahead), 5, 5a, 5b, 6 and 8a, all of them, since such a position
        // holds the candidate whatever a time-bound one does before it. It reads nothing the time
        // that has not come decides: not position 8 (the admission preview judges budgets, the
        // activity window and interval, a backoff and a pause on the dispatch the evaluation
        // builds for a candidate, none here), no benefit gate, pool line or no-progress guard. A
        // candidate it cannot tell (no task of the catalog, a reader that fails) keeps its wake,
        // the failure said as the look ahead behind a hold says its own; one that stops the
        // Runtime ends this cycle. A decision already counted (behind a hold, or held back at an
        // untimed position) is left as it is. Its trigger's time stays the evaluation's own wake,
        // so the evaluation at that time judges the candidate again; the decisions and the not-run
        // explanation do not read this.
        let untimed_ahead = |task_id: &str, alias: &str| -> RuntimeHostResult<bool> {
            // Tests: the look ahead fails as a position that cannot answer fails.
            #[cfg(test)]
            if LOOK_AHEAD_FAILS_FOR_TEST.with(std::cell::Cell::get) {
                return Err(request(
                    HostCode::PolicyEvaluationRejected,
                    HostLocation::EvaluatePolicyCycle,
                ));
            }
            let Some(task) = active.compiled.dispatch_task(task_id) else {
                return Ok(false);
            };
            // Since 0.12.198: nor does an asleep instance take a wake from a task's coming time
            // while the disk capacity gate is closed (position 2a, as in the look ahead behind a
            // hold); the evaluation its opening brings plans that wake again.
            if capacity_closed && asleep.contains(alias) {
                return Ok(true);
            }
            if pack_admission.suspends(suspension_lift, &task.procedure_ref)? {
                return Ok(true);
            }
            let remedy_round = remedy_plan.deferral(task_id, alias).map(|deferral| {
                CandidateEligibility::Deferred {
                    reason: deferral.reason.clone(),
                    next_wake_unix_ms: deferral.next_wake_unix_ms,
                }
            });
            Ok([
                pack_schedule.deferral(task_id, alias, false),
                rule_value_deferral(&variable_plan, task_id, alias),
                runner_missing(task_id, alias),
                rerun_plan.deferral(task_id, alias),
                remedy_round,
            ]
            .iter()
            .flatten()
            .any(names_no_time))
        };
        for decision in &evaluation.decisions {
            let Some(alias) = decision.instance_id.as_deref() else {
                continue;
            };
            if decision.task_id == FACT_REFRESH_TASK_ID
                || decision.state == SchedulingDecisionState::Selected
                || decision
                    .next_wake_unix_ms
                    .is_none_or(|wake| wake <= time.unix_ms)
                || !sleeps_for_idle(sleepers, alias)
                || held_ahead
                    .get(alias)
                    .is_some_and(|tasks| tasks.contains_key(&decision.task_id))
            {
                continue;
            }
            match untimed_ahead(&decision.task_id, alias) {
                Ok(true) => {
                    hold_back_with_no_time(&mut held_ahead, sleepers, &decision.task_id, alias);
                }
                Ok(false) => {}
                Err(error) if error.halts_runtime() => return Err(error),
                Err(error) => self.idle_look_ahead_failures.push(error.outcome()),
            }
        }
        // #486 ASLEEP-2 (register §1.506, ruling 7): the next projection step of each regenerating
        // pool this evaluation read, as the evaluator finds them, for the idle plan of those
        // instances; none is read while there is no such instance.
        let pool_steps = if plan_sleepers.is_empty() {
            BTreeSet::new()
        } else {
            // #455 P2 (register §1.505): with the readings the evaluation was given.
            actingcommand_policy::pool_projection_steps(
                &active.compiled,
                facts,
                resources,
                left_out.pool_readings(),
                time,
            )?
        };
        self.explanation.record_stopping(
            &evaluation,
            active.compiled.catalog_hash(),
            time.unix_ms,
            &|task_id: &str, alias: &str| match expected
                .get(task_id)
                .and_then(|instances| instances.get(alias))
            {
                Some((expected_ms, runs)) => Some((
                    compiled
                        .dispatch_task(task_id)
                        .map_or(*expected_ms, |task| task.runtime_capped(*expected_ms)),
                    format!("runs:{runs}"),
                )),
                None if task_id == FACT_REFRESH_TASK_ID => {
                    Some((refresh_declared_ms, "declared".to_owned()))
                }
                None => compiled
                    .dispatch_task(task_id)
                    .map(|task| (task.expected_duration_ms, "declared".to_owned())),
            },
            crate::schedule_explanation::IdleGates {
                held_back: &held_back,
                // #484 IDLE-W2: the candidates a hold of their instance deferred while a later
                // position would hold them back, so the idle plan wakes an idle instance only for
                // a task that can be dispatched now.
                held_ahead: &held_ahead,
                // UPD-1 fix round 1 (review M1): the waiting instances and the store update tasks
                // position 4a judged this evaluation by, so the idle plan wakes a waiting instance
                // only for its store update task.
                update_hold: crate::application_update::IdleUpdateHold {
                    pending: &update_pending,
                    store_tasks: &store_tasks,
                },
            },
            // #486 ASLEEP-1 fix round 1 (#486 ASLEEP-2, rulings 2 and 7; Workflow #526 rest plan):
            // the instances whose idle plan takes no wake from a decision a gate without a time
            // holds, nor from one whose wake is only a regenerating pool's next step.
            crate::schedule_explanation::IdleSleepers {
                instances: &plan_sleepers,
                pool_steps: &pool_steps,
            },
        );
        // IDLE-3 (#447, register §1.332): what this evaluation's inputs counted of the policy's own
        // dispatches, replaced with the explanation it belongs to.
        self.idle_read = Some(dispatches_read);
        // #455 RR4b-2 (register §1.562): what this evaluation handed out of the needs it was given,
        // replaced likewise; the goal page's parts `needs` and `items` read it. Fix round 1: with
        // the tasks pressed below each line in effect it judged by, read from its decisions as they
        // stand (after a second judgement, as the needs are), none of them changed; `lines` reads
        // them.
        taken_needs.note_pressed(&active.compiled, &evaluation.decisions);
        self.goal_needs = Some(crate::goal_page_needs::KeptGoalNeeds {
            evaluated_at_unix_ms: time.unix_ms,
            taken: taken_needs,
        });
        // Workflow #438 HELD-1 (register §1.322 HELD-R6; `scheduling/README.md`, "Held records"):
        // after the evaluation and its explanation, the ends of the holds it found ended, then the
        // held records of the rows held past the threshold, each checked against the
        // planning-signal projection first. Nothing above reads them, and nothing after does
        // either: the cycle's recorder only appends them.
        let projection = &self.store;
        // #486 ASLEEP-5 (ruling 4): timed for the daemon's line of the cycle. #503 CYC-1 (ruling 1):
        // with what precedes it since the clock slots' preview.
        let held_started = lap_instant();
        let explanation_micros = micros_between(clock_slots_ended, held_started);
        let task_held_signals = self.held.observe(
            &self.explanation,
            &evaluation,
            &in_flight,
            &|alias: &str| task_held.get(alias).copied(),
            &|signal_id: &str| -> RuntimeHostResult<bool> {
                Ok(projection.load_planning_signal(signal_id)?.is_some())
            },
            time.unix_ms,
        )?;
        let held_ended = lap_instant();
        let held_observe_micros = micros_between(held_started, held_ended);
        #[cfg(test)]
        delay_cycle_stretch_for_test(CycleStretch::AfterHeld);
        if let Some(decisions) = &remedy_decisions {
            self.remedies.retain_keys(decisions);
        }
        self.remedies
            .finish_evaluation(remedy_active, remedy_signals);
        // Workflow #429 R-8: a row of a package no catalog task uses, and a pack schedule record
        // this evaluation could not read, each reported once (a decision of no instance).
        evaluation.decisions.extend(pack_schedule.into_notes());
        let requested_recompute = directive.kind;
        // #503 CYC-1 (ruling 1): the host adds what follows under the policy lock.
        let after_held_micros = micros_since(held_ended);
        Ok(PolicyCycle {
            directive,
            evaluation: Some(evaluation),
            pending_dispatch_intents,
            detection_planning_signals,
            clock_slot_signals,
            task_held_signals,
            measurement: Some(PolicyEvaluationMeasurement {
                sampled_at_monotonic_ms,
                elapsed_micros,
                requested_recompute,
                execution: PolicyEvaluationExecution::FullCatalogScan,
                cost,
                // #486 ASLEEP-5: the host sets the number, the projection's time and the time up
                // to the capped record once it knows them (`evaluate_policy_cycle_authoritative`).
                cycle_seq: 0,
                projection_micros: 0,
                clock_slots,
                held_observe_micros,
                until_capped_micros: 0,
                // #503 CYC-1: the stretches inside the evaluation; the host sets the others and
                // adds its own parts of `evaluation_setup` and `after_held`.
                stretches: PolicyCycleStretches {
                    evaluation_setup_micros,
                    evaluation_setup_calls,
                    no_progress_micros,
                    detection_preview_micros,
                    detection_preview_store_reads,
                    explanation_micros,
                    after_held_micros,
                    ..PolicyCycleStretches::default()
                },
            }),
            // The yield point adds the transitions (`evaluate_policy_cycle_authoritative`).
            fact_refresh_transitions: Vec::new(),
            // The host sets it after the cycle's idle check (`HostShared::evaluate_policy_cycle`).
            idle_wake_unix_ms: None,
        })
    }

    /// Workflow #384 D2-S4 (D2 model §3.4): the fact refresh inputs of a cycle: the kept
    /// recognition maintenance package of every instance in the snapshot, with the fact refresh
    /// dispatches admitted on it in its current activity day and the code of its latest failure
    /// while no success followed it; the instances the closure's positions 1-2 hold, and
    /// (Workflow #386 SR-4a2) those a blackout covers at position 4; (IDLE-1P, #405) those the
    /// idle action closed; the settings in effect; L.
    #[allow(clippy::too_many_arguments)]
    fn fact_refresh_inputs(
        &self,
        catalog: &CompiledCatalog,
        facts: &EvaluationFacts,
        context: &FactRefreshContext<'_>,
        control_gates: &dyn Fn(&str) -> actingcommand_contract::ControlGates,
        instance_occupancy: &dyn Fn(&str) -> Option<InstanceOccupancy>,
        switch_cooldowns: &BTreeMap<String, u64>,
        device_group_holds: &BTreeMap<String, DeviceGroupHold>,
        capacity_closed: bool,
        blackout_holds: &BTreeMap<String, actingcommand_policy::Blackout>,
        now_unix_ms: u64,
    ) -> RuntimeHostResult<FactRefreshInputs> {
        let profiles = &catalog.catalog().activity.profiles;
        let mut readers = Vec::new();
        let mut instance_holds = BTreeMap::new();
        let mut refresh_runs = self.refresh_runs(facts.ledger_position)?;
        for instance in &facts.instances {
            // Workflow #437 MAPP-1b: a member another member keeps from its device is held too;
            // MAPP-2b: and a member in its switch cooldown (position 2, no fact refresh demand).
            // Since 0.12.198: and every instance while the disk capacity gate is closed (2a).
            if let Some(hold) = crate::fact_refresh::member_hold(
                &instance.instance_id,
                &control_gates(&instance.instance_id),
                switch_cooldowns.get(&instance.instance_id).copied(),
                device_group_holds.get(&instance.instance_id),
                instance_occupancy(&instance.instance_id),
                capacity_closed,
            ) {
                instance_holds.insert(instance.instance_id.clone(), hold.policy_hold());
            } else if let Some(covering) = blackout_holds.get(&instance.instance_id) {
                instance_holds.insert(
                    instance.instance_id.clone(),
                    BlackoutGate::Active(covering.clone()).hold(&instance.instance_id),
                );
            }
            let Some(binding) = context.bindings.get(&instance.instance_id) else {
                continue;
            };
            let window = match matching_activity_profile(profiles, instance) {
                Some(profile) => activity_window_at(profile, now_unix_ms).map_err(|_| {
                    fatal(
                        HostCode::PolicyActivityDayOverflow,
                        HostLocation::ResolveActivityWindow,
                    )
                })?,
                None => None,
            };
            // A binding whose marks the start could not read serves no key.
            let (package_id, marked_keys, problem) = match &binding.marks {
                Some((package_id, keys)) => (package_id.clone(), keys.clone(), None),
                None => (
                    String::new(),
                    BTreeSet::new(),
                    Some(actingcommand_contract::ReaderProblem::PackageUnreadable),
                ),
            };
            readers.push(FactRefreshReader {
                instance_id: instance.instance_id.clone(),
                package_id,
                marked_keys,
                problem,
                dispatched_today: window.map_or(0, |window| {
                    self.control.task_daily_count(
                        FACT_REFRESH_TASK_ID,
                        &instance.instance_id,
                        window.local_day,
                    )
                }),
                last_failure_code: self
                    .control
                    .latest_failure_code(FACT_REFRESH_TASK_ID, &instance.instance_id),
                // #503 REFRESH-MISS: its settled runs, which tell the keys they left unknown.
                runs: refresh_runs
                    .remove(&instance.instance_id)
                    .unwrap_or_default(),
            });
        }
        Ok(FactRefreshInputs {
            settings: context.settings,
            readers,
            instance_facts_loaded_at_unix_ms: Some(context.instance_facts_loaded_at_unix_ms),
            instance_holds,
            idle_closed: context.idle_closed.clone(),
        })
    }

    /// #503 REFRESH-MISS (the coordinator's rulings of 12-05; `contracts/scheduling/README.md`,
    /// "Fact refresh", "A key a reading left unknown"): by instance alias, the settled runs of the
    /// instance's recognition maintenance package the dispatch journal holds at the ledger
    /// position `through` (each pair's latest admitted dispatches), in the order of their admission
    /// ([`admission_order`]): each one's admission instant, its run's end (its execution's
    /// observation), whether it succeeded, and the keys its recorded reasons requested
    /// (`fact_refresh_requested`). A dispatch admitted at or before the latest check of the
    /// scheduler workbench that found a game in use's package files changed
    /// ([`Self::note_package_files_changed`]) ran the files of before and is left out: the keys
    /// such runs left unknown are read again at the reading's own pace. Memory only; nothing is
    /// recorded. A completed dispatch without its admission or execution stops the Runtime, as
    /// the task snapshots' projection does.
    fn refresh_runs(
        &self,
        through: u64,
    ) -> RuntimeHostResult<BTreeMap<String, Vec<actingcommand_policy::RefreshRun>>> {
        let mut settled = self
            .seen_dispatches
            .values()
            .filter(|dispatch| {
                dispatch.data.task_id == FACT_REFRESH_TASK_ID
                    && dispatch
                        .completed_sequence
                        .is_some_and(|sequence| sequence <= through)
                    && dispatch.admitted_sequence.is_some_and(|sequence| {
                        self.refresh_files_changed_through
                            .is_none_or(|changed| sequence > changed)
                    })
            })
            .map(|dispatch| (admission_order(dispatch), dispatch))
            .collect::<Vec<_>>();
        settled.sort_by_key(|(order, _)| *order);
        let mut runs = BTreeMap::<String, Vec<actingcommand_policy::RefreshRun>>::new();
        for (_, dispatch) in settled {
            let admission = dispatch.admission.as_ref().ok_or_else(|| {
                fatal(
                    HostCode::PolicyDispatchAdmissionMissing,
                    HostLocation::ProjectPolicyTaskState,
                )
            })?;
            let execution = dispatch.execution.as_ref().ok_or_else(|| {
                fatal(
                    HostCode::PolicyExecutionOutcomeMissing,
                    HostLocation::ProjectPolicyTaskState,
                )
            })?;
            runs.entry(dispatch.data.instance_id.clone())
                .or_default()
                .push(actingcommand_policy::RefreshRun {
                    dispatched_at_unix_ms: admission.activity.admitted_at_unix_ms,
                    ended_at_unix_ms: execution.observed_at_unix_ms,
                    succeeded: matches!(
                        execution.outcome,
                        PolicyExecutionOutcome::Succeeded { .. }
                    ),
                    requested_keys: crate::fact_refresh::keys_requested(
                        dispatch.data.reasons.iter().map(|reason| &reason.0),
                    ),
                });
        }
        Ok(runs)
    }

    /// Workflow #411 B15 R4 (model-b15 §9.2): the remedy plan at `time` on `facts` (an
    /// evaluation's, or an admission's for its check), and the decisions of the runs its journal
    /// holds, whose outcome keys are kept (`None` with remedies off, which keeps every key). With
    /// remedies off or an empty table the plan is empty, so the evaluation is unchanged.
    fn remedy_plan(
        &self,
        catalog: &CompiledCatalog,
        facts: &EvaluationFacts,
        time: EvaluationTime,
        remedy: &crate::remedy::RemedyContext,
    ) -> RuntimeHostResult<(RemedyPlan, Option<BTreeSet<String>>)> {
        if !remedy.enabled {
            return Ok((RemedyPlan::default(), None));
        }
        let Some(table) = self
            .remedies
            .table()
            .filter(|table| !table.table.is_empty())
        else {
            return Ok((RemedyPlan::default(), Some(BTreeSet::new())));
        };
        let journal = self.remedy_journal(table)?;
        let decisions = journal
            .iter()
            .flat_map(|pair| pair.runs.iter().map(|run| run.decision_id.clone()))
            .collect();
        let inputs = RemedyInputs {
            enabled: remedy.enabled,
            max_per_round: remedy.max_per_round,
            table: table.table.clone(),
            journal,
            stops: self.remedies.stops(),
            signals_seen: self.remedies.seen().clone(),
            configuration: remedy.configuration.clone(),
            persistent_gates: crate::remedy::persistent_gates(),
        };
        Ok((
            plan_remedies(catalog, facts, time, &inputs)?,
            Some(decisions),
        ))
    }

    /// Workflow #411 B15 R4 (model-b15 §7.8): the remedy journal. Per (task, instance) of every
    /// task in `table` (one that declares a remedy or provides a capability), its admitted runs in
    /// ledger order since the pair's latest root blocked run, at most
    /// [`REMEDY_JOURNAL_MAX_RUNS`] (the latest): each with its decision, its admission time, the
    /// end of the activity window it was admitted in, the `policy_remedy_requested` and
    /// `policy_remedy_retry` reasons of its chain, and how it settled (a success with the outcome
    /// key its terminal names, a failure, or not yet). The runs are this projection's, rebuilt in
    /// ledger order at start; the keys are the remedy state's.
    fn remedy_journal(
        &self,
        table: &crate::remedy::BuiltTable,
    ) -> RuntimeHostResult<Vec<RemedyJournal>> {
        let tasks = table.journal_tasks();
        let mut pairs = BTreeMap::<(&str, &str), Vec<(u64, &str, &SeenDispatch)>>::new();
        for (decision_id, dispatch) in &self.seen_dispatches {
            let Some(sequence) = dispatch.admitted_sequence else {
                continue;
            };
            if !tasks.contains(dispatch.data.task_id.as_str()) {
                continue;
            }
            pairs
                .entry((
                    dispatch.data.task_id.as_str(),
                    dispatch.data.instance_id.as_str(),
                ))
                .or_default()
                .push((sequence, decision_id.as_str(), dispatch));
        }
        let mut journals = Vec::with_capacity(pairs.len());
        for ((task_id, instance_id), mut runs) in pairs {
            runs.sort_by_key(|(sequence, _, _)| *sequence);
            let root = runs
                .iter()
                .rposition(|(_, decision_id, dispatch)| {
                    self.is_root_blocked_run(table, task_id, decision_id, dispatch)
                })
                .unwrap_or(0);
            let from = root.max(runs.len().saturating_sub(REMEDY_JOURNAL_MAX_RUNS));
            let runs = runs[from..]
                .iter()
                .map(|(_, decision_id, dispatch)| self.remedy_run(decision_id, dispatch))
                .collect::<RuntimeHostResult<Vec<_>>>()?;
            journals.push(RemedyJournal {
                task_id: task_id.to_owned(),
                instance_id: instance_id.to_owned(),
                runs,
            });
        }
        // #503 CYC-2 (register §1.528, ruling 2): the window ends of the runs the journal no
        // longer holds are dropped.
        let journal_runs = journals
            .iter()
            .flat_map(|journal| journal.runs.iter().map(|run| run.decision_id.as_str()))
            .collect::<BTreeSet<_>>();
        self.lock_remedy_window_ends()?
            .retain(|decision_id, _| journal_runs.contains(decision_id.as_str()));
        Ok(journals)
    }

    /// Workflow #411 B15 R4 (model-b15 §7.1): whether a run is a root blocked run: it succeeded on
    /// a key whose mapping declares a remedy, and its chain names no round.
    fn is_root_blocked_run(
        &self,
        table: &crate::remedy::BuiltTable,
        task_id: &str,
        decision_id: &str,
        dispatch: &SeenDispatch,
    ) -> bool {
        matches!(
            dispatch
                .execution
                .as_ref()
                .map(|execution| &execution.outcome),
            Some(PolicyExecutionOutcome::Succeeded { .. })
        ) && self
            .remedies
            .outcome_key(decision_id)
            .is_some_and(|outcome_key| table.remedy_key(task_id, outcome_key))
            && !dispatch
                .data
                .reasons
                .iter()
                .any(|reason| crate::remedy::is_round_reason(&reason.0))
    }

    /// Workflow #411 B15 R4 (model-b15 §7.8): one admitted run of the remedy journal.
    fn remedy_run(
        &self,
        decision_id: &str,
        dispatch: &SeenDispatch,
    ) -> RuntimeHostResult<RemedyRun> {
        let admission = dispatch.admission.as_ref().ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchAdmissionMissing,
                HostLocation::EvaluatePolicyCycle,
            )
        })?;
        let admitted_at_unix_ms = admission.activity.admitted_at_unix_ms;
        let activity_window_end_unix_ms =
            self.remedy_window_end(decision_id, dispatch, admission)?;
        let settled = remedy_settlement(
            dispatch
                .execution
                .as_ref()
                .map(|execution| &execution.outcome),
            || self.remedies.outcome_key(decision_id).map(str::to_owned),
        );
        Ok(RemedyRun {
            decision_id: decision_id.to_owned(),
            admitted_at_unix_ms,
            activity_window_end_unix_ms,
            remedy_reasons: dispatch
                .data
                .reasons
                .iter()
                .map(|reason| &reason.0)
                .filter(|outcome| crate::remedy::is_round_reason(outcome))
                .cloned()
                .collect(),
            settled,
            settled_at_unix_ms: dispatch
                .execution
                .as_ref()
                .map(|execution| execution.observed_at_unix_ms),
        })
    }

    /// #503 CYC-2 (register §1.528, ruling 2): the end of the activity window the journal's run
    /// `decision_id` was admitted in. Until 0.12.85 it was read from the run's catalog generation
    /// at every evaluation, for every run the journal holds; a generation the catalog store's memo
    /// did not hold (the memo keeps the active one and `standard_packs.cached_generations` more) was
    /// read from its files and compiled again each time. It is read once per run now: the run's
    /// generation and admission never change, so neither does the end. #503 CYC-3 (register
    /// §1.529, ruling 2): the end the run's admission record carries, when it carries one (every
    /// admission since 0.12.86), with nothing read and nothing kept; only a run admitted before
    /// has it read from its generation once and kept.
    fn remedy_window_end(
        &self,
        decision_id: &str,
        dispatch: &SeenDispatch,
        admission: &PolicyAdmissionRecord,
    ) -> RuntimeHostResult<u64> {
        recorded_window_end_or(admission, || {
            let known = self.lock_remedy_window_ends()?.get(decision_id).copied();
            if let Some(end) = known {
                return Ok(end);
            }
            let end = admitted_window_end(&self.store, dispatch, admission)?;
            self.lock_remedy_window_ends()?
                .insert(decision_id.to_owned(), end);
            Ok(end)
        })
    }

    /// #503 CYC-2: the remedy journal's window ends, under their own lock (taken under the policy
    /// lock, and nothing is locked while it is held).
    fn lock_remedy_window_ends(
        &self,
    ) -> RuntimeHostResult<std::sync::MutexGuard<'_, BTreeMap<String, u64>>> {
        self.remedy_window_ends.lock().map_err(|_| {
            fatal(
                HostCode::RuntimeStatePoisoned,
                HostLocation::EvaluatePolicyCycle,
            )
        })
    }

    /// #503 CYC-2, tests: each window end the remedy journal keeps, by its run's decision, beside
    /// the one read from the run's catalog generation now.
    #[cfg(test)]
    pub(crate) fn remedy_window_ends_for_test(&self) -> RuntimeHostResult<Vec<(String, u64, u64)>> {
        let kept = self.lock_remedy_window_ends()?.clone();
        kept.into_iter()
            .map(|(decision_id, end)| {
                let dispatch = self.seen_dispatches.get(&decision_id).ok_or_else(|| {
                    fatal(
                        HostCode::PolicyDispatchUnknown,
                        HostLocation::EvaluatePolicyCycle,
                    )
                })?;
                let admission = dispatch.admission.as_ref().ok_or_else(|| {
                    fatal(
                        HostCode::PolicyDispatchAdmissionMissing,
                        HostLocation::EvaluatePolicyCycle,
                    )
                })?;
                let read = admitted_window_end(&self.store, dispatch, admission)?;
                Ok((decision_id, end, read))
            })
            .collect()
    }

    /// #503 CYC-3, tests: each run of the remedy journal by its decision, in the journal's order,
    /// with the end of the activity window the journal gives it and the end the run's own catalog
    /// generation gives now (read from the generation's files when the memo does not hold it).
    #[cfg(test)]
    pub(crate) fn remedy_journal_window_ends_for_test(
        &self,
    ) -> RuntimeHostResult<Vec<(String, u64, u64)>> {
        let Some(table) = self.remedies.table() else {
            return Ok(Vec::new());
        };
        let journals = self.remedy_journal(table)?;
        let mut ends = Vec::new();
        for run in journals.iter().flat_map(|journal| journal.runs.iter()) {
            let dispatch = self.seen_dispatches.get(&run.decision_id).ok_or_else(|| {
                fatal(
                    HostCode::PolicyDispatchUnknown,
                    HostLocation::EvaluatePolicyCycle,
                )
            })?;
            let admission = dispatch.admission.as_ref().ok_or_else(|| {
                fatal(
                    HostCode::PolicyDispatchAdmissionMissing,
                    HostLocation::EvaluatePolicyCycle,
                )
            })?;
            ends.push((
                run.decision_id.clone(),
                run.activity_window_end_unix_ms,
                admitted_window_end(&self.store, dispatch, admission)?,
            ));
        }
        Ok(ends)
    }

    /// #503 CYC-2, tests: how many catalog generations the catalog store's memo keeps.
    #[cfg(test)]
    pub(crate) fn set_catalog_memo_capacity_for_test(
        &self,
        generations: usize,
    ) -> RuntimeHostResult<()> {
        self.store.set_memo_capacity(generations)
    }

    /// #503 CYC-2 (register §1.528, ruling 1): what the catalog store's memo waits and generation
    /// reads took so far, for the timer of the evaluation's setup.
    pub(crate) fn catalog_costs(&self) -> CatalogCosts {
        self.store.cost_totals()
    }

    /// Workflow #411 B15 R4 (model-b15 §7.9): an intent whose chain names a remedy round
    /// (`policy_remedy_requested`, `policy_remedy_retry`) is admitted only while every round and
    /// layer it names is still open and not yet served: the plan at the admission time, on the
    /// admission's facts, still gives the intent's pair a trigger override with a reason of the
    /// same code, blocked task, round and layer. Otherwise it is refused
    /// `policy_remedy_round_closed`. An intent that names no round is not checked.
    pub(crate) fn validate_remedy_dispatch(
        &self,
        intent: &DispatchIntent,
        reason_chain: &DecisionReasonChain,
        facts: &EvaluationFacts,
        remedy: &crate::remedy::RemedyContext,
        now_unix_ms: u64,
    ) -> RuntimeHostResult<()> {
        let named = reason_chain
            .reasons
            .iter()
            .map(|reason| &reason.outcome)
            .filter(|outcome| crate::remedy::is_round_reason(outcome))
            .collect::<Vec<_>>();
        if named.is_empty() {
            return Ok(());
        }
        let active = self.active.as_ref().ok_or_else(|| {
            request(
                SharedCode::PolicyCatalogUnavailable,
                HostLocation::ValidatePolicyDispatch,
            )
        })?;
        let (plan, _) = self.remedy_plan(
            &active.compiled,
            facts,
            EvaluationTime {
                unix_ms: now_unix_ms,
                monotonic_ms: now_unix_ms,
            },
            remedy,
        )?;
        let current = plan.trigger_override(&intent.task_id, &intent.instance_id);
        for outcome in named {
            let open = current.is_some_and(|current| {
                current
                    .reasons()
                    .iter()
                    .any(|reason| crate::remedy::same_layer(&reason.outcome, outcome))
            });
            if !open {
                return Err(crate::remedy::round_closed(outcome, &intent.instance_id));
            }
        }
        Ok(())
    }

    /// Workflow #411 B15 R4 (model-b15 §9.1, at start): builds the remedy table of the active
    /// catalog from `manifest`'s package locations.
    pub(crate) fn build_remedy_table(
        &mut self,
        manifest: Option<&ProcedureManifest>,
        instances: &[InstanceSnapshot],
        now_unix_ms: u64,
    ) {
        if let Some(active) = &self.active {
            let table =
                crate::remedy::build_table(&active.compiled, manifest, instances, now_unix_ms);
            self.remedies.set_table(table);
        }
    }

    /// #503 PLACE-R (register §1.569, ruling 2): the scheduler workbench's check found the files of
    /// a game in use's packages changed, the catalogue activated or not, so the remedy table is
    /// built again by the next evaluation (`RemedyState::note_package_files_changed`). #503
    /// REFRESH-MISS (rule 3): and every fact refresh run admitted so far ran the files of before,
    /// so no key's wait counts it any more ([`Self::refresh_runs`]).
    pub(crate) fn note_package_files_changed(&mut self) {
        self.remedies.note_package_files_changed();
        self.refresh_files_changed_through = self
            .seen_dispatches
            .values()
            .filter_map(|dispatch| dispatch.admitted_sequence)
            .max()
            .max(self.refresh_files_changed_through);
    }

    /// Workflow #513 B1-1b (the coordinator's ruling): an instance was added while the Runtime
    /// runs and the policy inputs now name `instances`, so the remedy table, with its variable
    /// table, is built again by the next evaluation over them
    /// (`RemedyState::note_instances_changed`).
    pub(crate) fn note_instances_changed(&mut self, instances: &[InstanceSnapshot]) {
        self.remedies.note_instances_changed(instances);
    }

    /// Workflow #411 B15 R4: whether `task_id`'s package declares a remedy, so its settled run's
    /// terminal key is read (model-b15 §7.8).
    pub(crate) fn declares_remedies(&self, task_id: &str) -> bool {
        self.remedies.declares_remedies(task_id)
    }

    /// Workflow #411 B15 R4: whether any bound package declares a remedy.
    pub(crate) fn declares_any_remedy(&self) -> bool {
        self.remedies
            .table()
            .is_some_and(|table| !table.table.remedies.is_empty())
    }

    /// Workflow #411 B15 R4: whether `task_id`'s mapping of `outcome_key` declares a remedy.
    pub(crate) fn remedy_root_key(&self, task_id: &str, outcome_key: &str) -> bool {
        self.remedies
            .table()
            .is_some_and(|table| table.remedy_key(task_id, outcome_key))
    }

    /// Workflow #411 B15 R4: the outcome key the terminal of `decision_id`'s run names.
    pub(crate) fn note_remedy_key(&mut self, decision_id: &str, outcome_key: String) {
        self.remedies.note_key(decision_id, outcome_key);
    }

    /// Workflow #411 B15 R4: a recorded planning signal; a `signal:remedy:` one updates the
    /// remedy state (seen, a stop, a lift).
    pub(crate) fn observe_remedy_signal(
        &mut self,
        signal_id: &str,
        instance_id: &str,
        task_id: Option<&str>,
        outcome: &Outcome,
    ) {
        self.remedies
            .observe_signal(signal_id, instance_id, task_id, outcome);
    }

    /// Workflow #411 B15 R4: the remedy signals the last evaluation decided, for its recorder.
    pub(crate) fn take_remedy_signals(&mut self) -> Vec<PolicyPlanningSignalEventData> {
        self.remedies.take_pending()
    }

    /// Workflow #463 V2: the `goal_value_not_applied` warnings the evaluations since the last call
    /// decided, each once per (instance, variable name, declaration, stored value) since the
    /// start, for the cycle's recorder.
    pub(crate) fn take_variable_warnings(&mut self) -> Vec<Outcome> {
        std::mem::take(&mut self.variable_warnings)
    }

    /// #484 IDLE-W2 fix round 1 (review-1845): the failures of the idle plan's look ahead that the
    /// evaluations since the last call met and that do not stop the Runtime, each as its outcome,
    /// for the cycle, which says them in the daemon's log.
    pub(crate) fn take_idle_look_ahead_failures(&mut self) -> Vec<Outcome> {
        std::mem::take(&mut self.idle_look_ahead_failures)
    }

    /// Workflow #411 B15 R4 (model-b15 §7.8, at start): per pair of a task that declares a
    /// remedy, its admitted runs newest first, at most [`REMEDY_JOURNAL_MAX_RUNS`], each with
    /// whether its terminal is read (a completed success) and whether its chain names a round.
    pub(crate) fn remedy_key_reads(&self) -> Vec<Vec<crate::remedy::RemedyKeyRead>> {
        let Some(table) = self.remedies.table() else {
            return Vec::new();
        };
        let mut pairs = BTreeMap::<(&str, &str), Vec<(u64, &str, &SeenDispatch)>>::new();
        for (decision_id, dispatch) in &self.seen_dispatches {
            let Some(sequence) = dispatch.admitted_sequence else {
                continue;
            };
            if !table.declares_remedies(&dispatch.data.task_id) {
                continue;
            }
            pairs
                .entry((
                    dispatch.data.task_id.as_str(),
                    dispatch.data.instance_id.as_str(),
                ))
                .or_default()
                .push((sequence, decision_id.as_str(), dispatch));
        }
        pairs
            .into_values()
            .map(|mut runs| {
                runs.sort_by_key(|(sequence, _, _)| std::cmp::Reverse(*sequence));
                runs.into_iter()
                    .take(REMEDY_JOURNAL_MAX_RUNS)
                    .map(|(_, decision_id, dispatch)| crate::remedy::RemedyKeyRead {
                        decision_id: decision_id.to_owned(),
                        task_id: dispatch.data.task_id.clone(),
                        read: dispatch.completed_sequence.is_some()
                            && matches!(
                                dispatch
                                    .execution
                                    .as_ref()
                                    .map(|execution| &execution.outcome),
                                Some(PolicyExecutionOutcome::Succeeded { .. })
                            ),
                        round_run: dispatch
                            .data
                            .reasons
                            .iter()
                            .any(|reason| crate::remedy::is_round_reason(&reason.0)),
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Workflow #411 B15 R4 (at start): the run identity of the completed dispatch `decision_id`,
    /// read from its `policy.dispatch_completed` record, by which its terminal is found.
    pub(crate) fn remedy_completed_run(
        &self,
        ledger: &GlobalLedger,
        decision_id: &str,
    ) -> RuntimeHostResult<CompletedPolicyRunIdentity> {
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchUnknown,
                HostLocation::RecoverPolicySchedulingOutcomes,
            )
        })?;
        let (Some(sequence), Some(execution)) =
            (dispatch.completed_sequence, dispatch.execution.as_ref())
        else {
            return Err(fatal(
                HostCode::PolicyDispatchCompletionIncomplete,
                HostLocation::RecoverPolicySchedulingOutcomes,
            ));
        };
        let events = ledger
            .query_page(
                EventQuery {
                    from_sequence: Some(sequence),
                    to_sequence: Some(sequence),
                    event_type: Some(EventType::PolicyDispatchCompleted),
                    ..EventQuery::default()
                },
                sequence.saturating_sub(1),
                sequence,
                2,
            )
            .map_err(|_| {
                fatal(
                    HostCode::PolicyRecoveryFailed,
                    HostLocation::RecoverPolicySchedulingOutcomes,
                )
            })?;
        let [event] = events.as_slice() else {
            return Err(fatal(
                HostCode::PolicyDispatchCompletionIncomplete,
                HostLocation::RecoverPolicySchedulingOutcomes,
            ));
        };
        completed_policy_run_identity(event, &dispatch.data, execution, BTreeSet::new())
    }

    /// Workflow #463 V3: the remedy table in effect (the bound packages with their variables and
    /// what they provide), for the goal page; `None` before the first evaluation under the active
    /// catalog built one.
    pub(crate) fn built_table(&self) -> Option<crate::remedy::BuiltTable> {
        self.remedies.table().cloned()
    }

    /// #455 RR4b-2 fix round 1 (register §1.562): the same table where it is kept, for the goal
    /// page's parts `needs`, `items` and `lines` to judge under the policy's lock whether the page
    /// is in memory, without a copy.
    pub(crate) fn remedy_table(&self) -> Option<&crate::remedy::BuiltTable> {
        self.remedies.table()
    }

    /// Workflow #463 V3: the `policy_dispatch_parameters` the last evaluation's remedy plan gave
    /// the pairs of `instance_id`, by task, before the variable values joined it.
    pub(crate) fn resolved_parameters(
        &self,
        instance_id: &str,
    ) -> BTreeMap<String, DecisionReason> {
        self.resolved_parameters
            .iter()
            .filter(|((_, instance), _)| instance == instance_id)
            .map(|((task_id, _), reason)| (task_id.clone(), reason.clone()))
            .collect()
    }

    /// Workflow #411 B15 R4, test only: the remedy table in effect.
    #[cfg(test)]
    pub(crate) fn remedy_table_for_test(&self) -> Option<crate::remedy::BuiltTable> {
        self.remedies.table().cloned()
    }

    /// REMEDY-FILES, test only: how many remedy tables were built and how many times the interval
    /// had their packages' files compared.
    #[cfg(test)]
    pub(crate) fn remedy_table_counts_for_test(&self) -> crate::remedy::TableCounts {
        self.remedies.table_counts()
    }

    /// REMEDY-FILES, test only: how long each later comparison of the remedy table's packages'
    /// files may take; `None`: what it may in the product.
    #[cfg(test)]
    pub(crate) fn set_remedy_comparison_budget_for_test(
        &mut self,
        budget: Option<std::time::Duration>,
    ) {
        self.remedies.set_comparison_budget(budget);
    }

    pub(crate) fn validate_dispatch(
        &self,
        intent: &DispatchIntent,
        reason_chain: &DecisionReasonChain,
        context: &PolicyAdmissionContext,
        owner_epoch: OwnerEpoch,
        ledger_high_watermark: u64,
        duration: AdmissionDuration,
    ) -> RuntimeHostResult<CatalogGeneration> {
        let active = self.active.as_ref().ok_or_else(|| {
            request(
                SharedCode::PolicyCatalogUnavailable,
                HostLocation::ValidatePolicyDispatch,
            )
        })?;
        if intent.catalog_hash != active.generation.catalog_hash
            || intent.catalog_version != active.generation.catalog_version
        {
            return Err(request(
                HostCode::PolicyCatalogMismatch,
                HostLocation::ValidatePolicyDispatch,
            ));
        }
        // Workflow #384 D2-S4: a fact refresh dispatch is checked against the Runtime-owned spec.
        let task = active
            .compiled
            .dispatch_task(&intent.task_id)
            .ok_or_else(|| {
                request(
                    HostCode::PolicyTaskMissing,
                    HostLocation::ValidatePolicyDispatch,
                )
            })?;
        let descriptor = &active.compiled.catalog().tasks.catalog;
        // SCH-M ED-2 (§3.4 D-15): the duration the admission's own projection gives the pair:
        // its expected duration E, at most the task's runtime ceiling as the evaluation caps it,
        // else the declared one (a fact refresh's configured, a catalog task's own).
        let expected_runtime_ms = duration
            .expected_runtime_ms
            .map(|expected| task.runtime_capped(expected));
        let declared_ms = if intent.task_id == FACT_REFRESH_TASK_ID {
            duration.refresh_declared_ms
        } else {
            task.expected_duration_ms
        };
        if task.entrypoint.operation_id != intent.operation_id
            || task.procedure_ref != intent.procedure_ref
            || (expected_runtime_ms.is_none() && declared_ms != intent.expected_duration_ms)
            || task.yield_points != intent.yield_points
            || task.load_profile != intent.load_profile
            || task.daily_limit() != intent.prerequisites.daily_limit
            || task.window_iteration_limit() != intent.prerequisites.window_iteration_limit
            || task.max_runtime_ms() != intent.prerequisites.max_runtime_ms
            || intent.prerequisites.urgency_milli > 1_000
            || !active
                .compiled
                .catalog()
                .activity
                .profiles
                .iter()
                .any(|profile| profile.id == intent.prerequisites.activity_profile_id)
            || descriptor.approval_refs != intent.approval_refs
            || matches!(
                &task.scope,
                ScopeSelector::Instance { instance_id } if instance_id != &intent.instance_id
            )
        {
            return Err(request(
                HostCode::PolicyIntentCatalogMismatch,
                HostLocation::ValidatePolicyDispatch,
            ));
        }
        if intent.input_ledger_position != context.fact_ledger_position
            || intent.input_ledger_position > ledger_high_watermark
            || intent.fact_snapshot_id != context.fact_snapshot_id
        {
            return Err(request(
                HostCode::PolicyFactPositionMismatch,
                HostLocation::ValidatePolicyDispatch,
            ));
        }
        // SCH-M ED-2 (§3.4 "Identity"): a sample that landed after the evaluation changed the
        // pair's E; the next cycle evaluates again.
        if expected_runtime_ms.is_some_and(|expected| expected != intent.expected_duration_ms) {
            return Err(request(
                HostCode::PolicyFactsStale,
                HostLocation::ValidatePolicyDispatch,
            ));
        }
        if reason_chain.id != intent.reason_chain_id
            || reason_chain.decision_id != intent.decision_id
            || reason_chain.reasons.is_empty()
        {
            return Err(request(
                HostCode::PolicyReasonChainMismatch,
                HostLocation::ValidatePolicyDispatch,
            ));
        }
        if reason_chain.reasons.iter().any(|reason| {
            reason
                .outcome
                .is(actingcommand_policy::PolicyCode::FailureRetryImmediate)
        }) {
            self.control
                .validate_immediate_retry(&active.compiled, intent, context.now_unix_ms)?;
        }
        if intent
            .approval_refs
            .iter()
            .any(|approval| !context.approval_fact_ids.contains(approval))
        {
            return Err(request(
                HostCode::PolicyApprovalFactMissing,
                HostLocation::ValidatePolicyDispatch,
            ));
        }
        if context.fencing_owner_epoch != owner_epoch || !intent.prerequisites.fencing_required {
            return Err(request(
                HostCode::PolicyFencingMismatch,
                HostLocation::ValidatePolicyDispatch,
            ));
        }
        // SS-3 (register §1.212): each loop-budget item the intent carries must be above 0, and
        // the expected duration within a written runtime bound; an item it does not carry is no
        // dimension.
        if intent.prerequisites.daily_limit == Some(0)
            || intent.prerequisites.window_iteration_limit == Some(0)
            || intent.prerequisites.max_runtime_ms == Some(0)
            || intent
                .prerequisites
                .max_runtime_ms
                .is_some_and(|max_runtime_ms| intent.expected_duration_ms > max_runtime_ms)
        {
            return Err(request(
                HostCode::PolicyBudgetExhausted,
                HostLocation::ValidatePolicyDispatch,
            ));
        }
        Ok(active.generation.clone())
    }

    /// The ceiling of `intent`'s facts at the admission's time: `policy_facts_stale` when the
    /// admission precedes the intent's evaluation or passes its `facts_fresh_until_unix_ms`.
    /// Workflow #386 SR-4a2 (`scheduling-blackout.md`, "Admission"): judged after
    /// [`Self::validate_dispatch`] and the blackout re-check ([`Self::blackout_admission`]), so
    /// an intent that crossed into a catalog `maintenance` event, whose start bounds that
    /// ceiling as every timeline boundary does, is refused `blackout_active` as for the other
    /// sources.
    pub(crate) fn validate_dispatch_freshness(
        &self,
        intent: &DispatchIntent,
        context: &PolicyAdmissionContext,
    ) -> RuntimeHostResult<()> {
        if context.now_unix_ms < intent.prerequisites.evaluated_at_unix_ms
            || intent
                .prerequisites
                .facts_fresh_until_unix_ms
                .is_some_and(|expires| context.now_unix_ms > expires)
        {
            return Err(request(
                HostCode::PolicyFactsStale,
                HostLocation::ValidatePolicyDispatch,
            ));
        }
        Ok(())
    }

    /// Workflow #422 LN-4 (coordinator ruling 2, 10-26): a decision the journal no longer holds
    /// is looked up on demand among the intents after its input ledger position, the earliest
    /// place its intent can be at.
    pub(crate) fn replay_admission(
        &self,
        ledger: &GlobalLedger,
        intent: &DispatchIntent,
        reason_chain: &DecisionReasonChain,
    ) -> RuntimeHostResult<Option<PolicyDispatchAdmission>> {
        let (data, intent_sequence, recorded_duration_ms) =
            match self.seen_dispatches.get(&intent.decision_id) {
                Some(seen) => (
                    seen.data.clone(),
                    seen.intent_sequence,
                    seen.expected_duration_ms,
                ),
                None => {
                    // Incident 12-27 (`contracts/ledger-observer.md` §9.1): whether the decision
                    // is recorded already must be known, so a busy writer makes it late, not failed.
                    let _waits = ledger.waive_reply_limit_on_this_thread();
                    let events = ledger
                        .latest_sequence()
                        .and_then(|through| {
                            read_event_types_after(
                                ledger,
                                &[EventType::PolicyDispatchIntent],
                                intent.input_ledger_position,
                                through,
                                RECOVERY_PAGE_EVENTS,
                            )
                        })
                        .map_err(|_| {
                            fatal(
                                HostCode::PolicyRecoveryFailed,
                                HostLocation::ReplayPolicyDispatch,
                            )
                        })?;
                    let recorded = events.iter().find_map(|event| match event.payload() {
                        EventPayload::Policy(PolicyPayload::DispatchIntent(payload))
                            if payload.decision_id() == intent.decision_id =>
                        {
                            Some((payload, event.sequence()))
                        }
                        _ => None,
                    });
                    let Some((payload, sequence)) = recorded else {
                        return Ok(None);
                    };
                    (
                        event_data(payload)?,
                        sequence,
                        payload.expected_duration_ms(),
                    )
                }
            };
        if data != dispatch_event_data(intent, reason_chain)? {
            return Err(fatal(
                HostCode::PolicyDecisionIdentityConflict,
                HostLocation::ReplayPolicyDispatch,
            ));
        }
        let loaded = self.store.load_generation(&data.catalog_hash)?;
        // SCH-M ED-2: the replayed intent reserves what its record says it reserved.
        let recorded_ms = match recorded_duration_ms {
            Some(recorded) => Some(recorded),
            None => loaded
                .compiled
                .dispatch_task(&data.task_id)
                .map(|task| task.expected_duration_ms),
        };
        if recorded_ms.is_some_and(|recorded| recorded != intent.expected_duration_ms) {
            return Err(fatal(
                HostCode::PolicyDecisionIdentityConflict,
                HostLocation::ReplayPolicyDispatch,
            ));
        }
        let catalog = loaded.generation.clone();
        Ok(Some(PolicyDispatchAdmission::ReplaySuppressed {
            decision_id: intent.decision_id.clone(),
            catalog,
            original_intent_sequence: intent_sequence,
        }))
    }

    /// SCH-M ED-2 (coordinator ruling 10-24 14:1x): the declared `expected_duration_ms` of the
    /// task spec a dispatch of `task_id` runs under in the active catalog; an intent whose
    /// duration differs records it. `None` without an active catalog or such a task.
    pub(crate) fn declared_duration_ms(&self, task_id: &str) -> Option<u64> {
        self.active
            .as_ref()
            .and_then(|active| active.compiled.dispatch_task(task_id))
            .map(|task| task.expected_duration_ms)
    }

    pub(crate) fn preview_admission(
        &self,
        intent: &DispatchIntent,
        now_unix_ms: u64,
        suspension_lift: &SuspensionLiftView<'_>,
    ) -> RuntimeHostResult<PolicyAdmissionRecord> {
        let active = self.active.as_ref().ok_or_else(|| {
            request(
                SharedCode::PolicyCatalogUnavailable,
                HostLocation::ReservePolicyBudget,
            )
        })?;
        self.control.preview_admission_lifted(
            &active.compiled,
            intent,
            now_unix_ms,
            Some(suspension_lift),
        )
    }

    /// Workflow #386 SR-4a2 (`scheduling-blackout.md`, "Order of the deferrals", position 4):
    /// the blackout of the active catalog's and the configuration's sources that covers each of
    /// `instances` at `time`, by alias; none without an active catalog (the evaluation then
    /// refuses on its own).
    pub(crate) fn blackout_holds(
        &self,
        blackout: &BlackoutContext,
        instances: &[InstanceSnapshot],
        time: EvaluationTime,
    ) -> RuntimeHostResult<BTreeMap<String, actingcommand_policy::Blackout>> {
        match &self.active {
            Some(active) => blackout.holds(&active.compiled, instances, time),
            None => Ok(BTreeMap::new()),
        }
    }

    /// Workflow #386 SR-4a2 (`scheduling-blackout.md`, "Order of the deferrals"): admission
    /// judges positions 4 and 7 again for `intent` at its own `time` on the instance as
    /// `instances` (the admission's projection) holds it, with the response deadline of the
    /// request it is admitted with, and refuses at Info with the evaluation's code
    /// (`instance_id` names the instance by its opaque identifier). An instance the projection
    /// no longer holds is `policy_facts_stale`.
    pub(crate) fn blackout_admission(
        &self,
        blackout: &BlackoutContext,
        intent: &DispatchIntent,
        instances: &[InstanceSnapshot],
        time: EvaluationTime,
        deadline_ms: u64,
        instance_id: &str,
    ) -> RuntimeHostResult<()> {
        let active = self.active.as_ref().ok_or_else(|| {
            request(
                SharedCode::PolicyCatalogUnavailable,
                HostLocation::AdmitPolicyDispatch,
            )
        })?;
        let instance = instances
            .iter()
            .find(|instance| instance.instance_id == intent.instance_id)
            .ok_or_else(|| {
                request(
                    HostCode::PolicyFactsStale,
                    HostLocation::AdmitPolicyDispatch,
                )
            })?;
        match blackout.admission_gate(&active.compiled, instance, intent, time, deadline_ms)? {
            Some(gate) => Err(gate.admission_error(instance_id)),
            None => Ok(()),
        }
    }

    /// Workflow #336 L6: the failure identity (if it has one) and the dispatch of a pair's
    /// latest failed execution, while no success has followed it.
    /// Workflow #372 K5: under an active catalog, the failure its task's accounting group reads.
    pub(crate) fn latest_failure(
        &self,
        task_id: &str,
        instance_id: &str,
    ) -> Option<(Option<&str>, &str)> {
        match &self.active {
            Some(active) => {
                self.control
                    .group_latest_failure(&active.compiled, task_id, instance_id)
            }
            None => self.control.latest_failure(task_id, instance_id),
        }
    }

    /// Workflow #336 L6 (§12.6 point 4): the execution already recorded for a dispatch, if any.
    pub(crate) fn recorded_execution(
        &self,
        decision_id: &str,
    ) -> Option<&PolicyExecutionEventData> {
        self.seen_dispatches
            .get(decision_id)
            .and_then(|dispatch| dispatch.execution.as_ref())
    }

    pub(crate) fn commit_admission(
        &mut self,
        intent: &DispatchIntent,
        admission: &PolicyAdmissionRecord,
        reason_chain: &DecisionReasonChain,
    ) -> RuntimeHostResult<()> {
        let active = self.active.as_ref().ok_or_else(|| {
            request(
                SharedCode::PolicyCatalogUnavailable,
                HostLocation::CommitPolicyBudget,
            )
        })?;
        self.control.commit_admission(
            &active.compiled,
            intent,
            admission,
            reason_chain.reasons.iter().any(|reason| {
                reason
                    .outcome
                    .is(actingcommand_policy::PolicyCode::FailureRetryImmediate)
            }),
        )?;
        // An admitted dispatch ends its pair's eligibility age (Workflow #308 slice 5b), and
        // (Workflow #437 ORD-1c) its pair's queue wait.
        self.eligibility
            .forget(&intent.task_id, &intent.instance_id);
        self.queue_waits
            .forget(&intent.task_id, &intent.instance_id);
        // SS-4 (register §1.231): the admitted dispatch's basis arms its pair's no-progress
        // guard, at the dispatch time its task state will carry.
        self.no_progress.admit(
            &intent.task_id,
            &intent.instance_id,
            &intent.decision_id,
            admission.activity.admitted_at_unix_ms,
        );
        Ok(())
    }

    /// Workflow #191 U5-F1: applies one admission's intent and its admitted or rejected outcome
    /// right after both were appended, under the same `HostShared.policy` guard, with the
    /// checks `recover_dispatches` runs on them (R1-R6, R11). `admitted` is the receipt the
    /// admission already committed into `control`, so an admitted outcome is compared with it
    /// instead of committing it again; a rejected outcome leaves `control` unchanged, except that
    /// RR-1 (register §1.221) ends the round of an immediate rerun refused with
    /// `policy_retry_round_ended`, as the replay of the refusal does (`apply_dispatch_event`).
    /// Nothing is written unless every check passes.
    pub(crate) fn apply_admission_events(
        &mut self,
        intent: &PersistedEvent,
        outcome: &PersistedEvent,
        admitted: Option<&PolicyAdmissionRecord>,
    ) -> RuntimeHostResult<()> {
        let EventPayload::Policy(PolicyPayload::DispatchIntent(intent_payload)) = intent.payload()
        else {
            return Err(fatal(
                HostCode::PolicyAdmissionEventInvalid,
                HostLocation::ApplyPolicyAdmissionEvents,
            ));
        };
        let (decision_id, mut record) = self.seen_intent(intent, intent_payload)?;
        let (outcome_payload, next) = match (outcome.payload(), admitted) {
            (EventPayload::Policy(PolicyPayload::DispatchAdmitted(payload)), Some(_)) => {
                (payload, DispatchLifecycle::Admitted)
            }
            (EventPayload::Policy(PolicyPayload::DispatchRejected(payload)), None) => {
                (payload, DispatchLifecycle::Rejected)
            }
            _ => {
                return Err(fatal(
                    HostCode::PolicyAdmissionEventInvalid,
                    HostLocation::ApplyPolicyAdmissionEvents,
                ));
            }
        };
        if outcome_payload.decision_id() != decision_id {
            return Err(fatal(
                HostCode::PolicyDispatchIntentMissing,
                HostLocation::ApplyPolicyAdmissionEvents,
            ));
        }
        transition_record(
            &mut record,
            outcome_payload,
            DispatchLifecycle::Intent,
            next,
            outcome.sequence(),
        )?;
        let pinned = match admitted {
            Some(admitted) => {
                let admission = outcome_payload.admission().ok_or_else(|| {
                    fatal(
                        HostCode::PolicyDispatchAdmissionMissing,
                        HostLocation::ApplyPolicyAdmissionEvents,
                    )
                })?;
                if admission != admitted {
                    return Err(fatal(
                        HostCode::PolicyBudgetReceiptMismatch,
                        HostLocation::ApplyPolicyAdmissionEvents,
                    ));
                }
                record.admission = Some(admission.clone());
                Some(
                    self.store
                        .load_generation(&record.data.catalog_hash)?
                        .generation
                        .clone(),
                )
            }
            None => None,
        };
        check_seen_intent(
            &self.seen_dispatches,
            &self.dispatch_order,
            &decision_id,
            intent.sequence(),
        )?;
        if pinned.is_some() && self.pinned_dispatches.contains_key(&decision_id) {
            return Err(fatal(
                HostCode::PolicyAdmissionEventInvalid,
                HostLocation::ApplyPolicyAdmissionEvents,
            ));
        }
        insert_seen_intent(
            &mut self.seen_dispatches,
            &mut self.dispatch_order,
            decision_id.clone(),
            record,
            intent.sequence(),
        )?;
        if let Some(generation) = pinned {
            self.pinned_dispatches.insert(decision_id, generation);
        }
        // RR-1 (register §1.221): the refused immediate rerun's round ends at once, so the next
        // evaluation does not offer the pair again and the instance's other candidates run.
        if next == DispatchLifecycle::Rejected {
            withdraw_refused_immediate_retry(&self.store, &mut self.control, outcome_payload)?;
        }
        // Workflow #422 LN-4 (coordinator ruling 2): a pair's earlier rejected intent leaves.
        // UNSET-2 (register §1.296): a dispatch completed after the value records stays.
        prune_journal(
            &mut self.seen_dispatches,
            &mut self.dispatch_order,
            &mut self.pruned_pairs,
            self.values_loaded.then_some(self.values_through),
        );
        Ok(())
    }

    /// Re-aligns the dispatch projection with the ledger. Since Workflow #191 U5-F1 its callers
    /// are startup reconciliation (`reconcile_policy_dispatches`), an admission whose intent or
    /// outcome append returned an error, and an execution or completion append that returned an
    /// error; each runs it under the guard it appended under. Workflow #422 LN-4: it reads only
    /// the dispatch events after the journal's and the value records' positions
    /// (`refresh_dispatch_tail`), no longer the whole history. Incident 12-27
    /// (`contracts/ledger-observer.md` §9.1): its reads wait for a busy writer: a projection left
    /// apart from the ledger is fatal.
    pub(crate) fn refresh_dispatches(&mut self, ledger: &GlobalLedger) -> RuntimeHostResult<()> {
        let _waits = ledger.waive_reply_limit_on_this_thread();
        self.refresh_dispatch_tail(ledger)
    }

    pub(crate) fn pinned_catalog(&self, decision_id: &str) -> Option<CatalogGeneration> {
        self.pinned_dispatches.get(decision_id).cloned()
    }

    pub(crate) fn validate_run_context(&self, context: &PolicyRunContext) -> RuntimeHostResult<()> {
        let dispatch = self
            .seen_dispatches
            .get(context.decision_id())
            .ok_or_else(|| {
                request(
                    HostCode::PolicyRunDispatchUnknown,
                    HostLocation::ValidatePolicyRunContext,
                )
            })?;
        let expected_data = dispatch_event_data(&context.intent, &context.reason_chain)?;
        let pinned = self.pinned_dispatches.get(context.decision_id());
        if dispatch.data != expected_data || dispatch.admission.as_ref() != Some(&context.admission)
        {
            return Err(fatal(
                HostCode::PolicyRunContextMismatch,
                HostLocation::ValidatePolicyRunContext,
            ));
        }
        if dispatch.lifecycle != DispatchLifecycle::Admitted || pinned != Some(&context.catalog) {
            return Err(request(
                HostCode::PolicyRunNotAdmitted,
                HostLocation::ValidatePolicyRunContext,
            ));
        }
        Ok(())
    }

    pub(crate) fn referenced_outcome_keys(
        &self,
        context: &PolicyRunContext,
    ) -> RuntimeHostResult<BTreeSet<String>> {
        Ok(self
            .outcome_key_references(context)?
            .into_iter()
            .map(|reference| reference.outcome_key)
            .collect())
    }

    /// #503 SPC-1 (register §1.567): every place the catalog pinned for `context`'s dispatch names
    /// an outcome key of its task, by the policy crate's one collector; the dispatch holds them to
    /// what the run's package declares by the one comparison (`undeclared_outcome_keys`).
    pub(crate) fn outcome_key_references(
        &self,
        context: &PolicyRunContext,
    ) -> RuntimeHostResult<Vec<OutcomeKeyReference>> {
        Ok(self
            .dispatched_catalog(context, HostLocation::ReadPolicyOutcomeKeys)?
            .compiled()
            .outcome_key_references(Some(context.catalog_task_id())))
    }

    /// The catalog pinned for `context`'s dispatch, the one it was judged by, whatever catalog is in
    /// force now; `operation` reads it.
    pub(crate) fn dispatched_catalog(
        &self,
        context: &PolicyRunContext,
        operation: impl Into<Location>,
    ) -> RuntimeHostResult<Arc<LoadedCatalog>> {
        self.validate_run_context(context)?;
        let loaded = self.store.load_generation(context.catalog.catalog_hash())?;
        if loaded.generation() != &context.catalog {
            return Err(fatal(HostCode::PolicyRunCatalogIdentityMismatch, operation));
        }
        Ok(loaded)
    }

    pub(crate) fn referenced_outcome_keys_for_completed_run(
        &self,
        context: &PolicyRunContext,
    ) -> RuntimeHostResult<BTreeSet<String>> {
        let dispatch = self
            .seen_dispatches
            .get(context.decision_id())
            .ok_or_else(|| {
                request(
                    HostCode::PolicyRunDispatchUnknown,
                    HostLocation::ReadPolicyOutcomeKeys,
                )
            })?;
        let expected_data = dispatch_event_data(&context.intent, &context.reason_chain)?;
        if dispatch.data != expected_data
            || dispatch.admission.as_ref() != Some(&context.admission)
            || dispatch.lifecycle != DispatchLifecycle::Completed
            || self.pinned_dispatches.contains_key(context.decision_id())
        {
            return Err(fatal(
                HostCode::PolicyRunCompletedContextMismatch,
                HostLocation::ReadPolicyOutcomeKeys,
            ));
        }
        let loaded = self.store.load_generation(context.catalog.catalog_hash())?;
        if loaded.generation() != &context.catalog {
            return Err(fatal(
                HostCode::PolicyRunCatalogIdentityMismatch,
                HostLocation::ReadPolicyOutcomeKeys,
            ));
        }
        Ok(loaded
            .compiled()
            .referenced_outcome_keys(context.catalog_task_id()))
    }

    /// LATENCY-B: the outcome keys the active catalog `active` names of each of its tasks. They
    /// depend on the catalog alone and reading them out walks the whole catalog once per task, so
    /// they are read out once and kept with the catalog's generation; under any other generation
    /// than the kept one they are read out again.
    fn catalog_outcome_keys(
        &self,
        active: &LoadedCatalog,
    ) -> RuntimeHostResult<Arc<TaskOutcomeKeys>> {
        let mut memo = self.lock_outcome_keys()?;
        if let Some((generation, keys)) = &memo.kept
            && *generation == active.generation
        {
            return Ok(Arc::clone(keys));
        }
        let mut keys = TaskOutcomeKeys::new();
        for task in &active.compiled.catalog().tasks.tasks {
            let referenced = active.compiled.referenced_outcome_keys(&task.id);
            if !referenced.is_empty() {
                keys.insert(task.id.clone(), referenced);
            }
        }
        let keys = Arc::new(keys);
        memo.kept = Some((active.generation.clone(), Arc::clone(&keys)));
        #[cfg(test)]
        {
            memo.walks = memo.walks.saturating_add(1);
        }
        Ok(keys)
    }

    /// LATENCY-B: the kept outcome keys, under their own lock (taken under the policy lock, and
    /// nothing is locked while it is held).
    fn lock_outcome_keys(&self) -> RuntimeHostResult<std::sync::MutexGuard<'_, OutcomeKeyMemo>> {
        self.outcome_keys.lock().map_err(|_| {
            fatal(
                HostCode::RuntimeStatePoisoned,
                HostLocation::ReadPolicyOutcomeKeys,
            )
        })
    }

    /// LATENCY-B, tests: how often this host read outcome keys out of a catalog.
    #[cfg(test)]
    pub(crate) fn outcome_key_walks_for_test(&self) -> RuntimeHostResult<u64> {
        Ok(self.lock_outcome_keys()?.walks)
    }

    pub(crate) fn outcome_key_snapshot(&self) -> RuntimeHostResult<PolicyOutcomeKeySnapshot> {
        let Some(active) = &self.active else {
            return Ok(PolicyOutcomeKeySnapshot {
                generation: None,
                keys: Arc::default(),
                completed_runs: BTreeMap::new(),
            });
        };
        let keys = self.catalog_outcome_keys(active)?;
        // Workflow #399: a pair's latest completion alone decides its outcome. A completion
        // carries a run identity only when its own catalog referenced the task's outcome, so a
        // latest completion without one means the current catalog references an outcome the
        // pair has not produced yet: the pair has no usable outcome (the evaluator reads it as
        // `outcome_missing`) until the task completes under a referencing catalog.
        // Workflow #400: the same holds for a latest completion whose outcome key the current
        // catalog no longer lists for the task. That key is known only from the authoritative
        // outcome, so the run stays in `completed_runs` and the projection
        // (`project_authoritative_policy_inputs_with_gaps_under_gate`) leaves the pair out.
        // Workflow #372 K5: the completions of an id a task continues count as that task's, so
        // a pair's entry is keyed by the task and holds its accounting group's latest completed
        // run, whose own identity names the id it ran as.
        // UNSET-2 (register §1.296, ruling L1): the latest in admission order
        // (`admission_order`), as `latest_completed_policy_runs`, which the dispatch's projection
        // checks it against; a late settlement never stands for a pair that ran after it.
        let accounting = accounting_tasks(&active.compiled);
        let mut latest = BTreeMap::<(&str, &str), &SeenDispatch>::new();
        for (_, dispatch) in self.seen_dispatches.values().filter_map(completion_of) {
            let task_id = accounting
                .get(dispatch.data.task_id.as_str())
                .copied()
                .unwrap_or(dispatch.data.task_id.as_str());
            if !keys.contains_key(task_id) {
                continue;
            }
            let key = (task_id, dispatch.data.instance_id.as_str());
            if latest
                .get(&key)
                .is_none_or(|current| admission_order(current) < admission_order(dispatch))
            {
                latest.insert(key, dispatch);
            }
        }
        let completed_runs = latest
            .into_iter()
            .filter_map(|((task_id, instance_id), dispatch)| {
                dispatch
                    .completed_run
                    .clone()
                    .map(|completed| ((task_id.to_owned(), instance_id.to_owned()), completed))
            })
            .collect();
        Ok(PolicyOutcomeKeySnapshot {
            generation: Some(active.generation.clone()),
            keys,
            completed_runs,
        })
    }

    pub(crate) fn validate_outcome_key_snapshot(
        &self,
        snapshot: &PolicyOutcomeKeySnapshot,
    ) -> RuntimeHostResult<()> {
        if &self.outcome_key_snapshot()? != snapshot {
            return Err(request(
                HostCode::PolicyOutcomeSnapshotChanged,
                HostLocation::ValidatePolicyOutcomeKeySnapshot,
            ));
        }
        Ok(())
    }

    /// Whether the ledger confirmed `run` with `outcome` since this host opened (Workflow #313
    /// goal 5, #317 item F; LAT-A): the outcome is the one the ledger projects for the run, and
    /// the run's admission request is its only one through the outcome's terminal. A hit needs the
    /// pair's entry to hold that same run identity and that same outcome, each compared whole: a
    /// newer run of the pair, or an outcome that differs in any member from the one confirmed, is
    /// confirmed again.
    pub(crate) fn completed_run_confirmed(
        &self,
        run: &CompletedPolicyRunIdentity,
        outcome: &actingcommand_contract::AuthoritativeSchedulingOutcome,
    ) -> bool {
        self.confirmed_runs
            .get(&(run.catalog_task_id.clone(), run.instance_alias.clone()))
            .is_some_and(|(confirmed, confirmed_outcome)| {
                confirmed == run && confirmed_outcome == outcome
            })
    }

    /// Records that the ledger confirmed `run` with `outcome`. It replaces the previous entry of
    /// the task id the run was dispatched under and its instance: only a pair's latest completed
    /// run is projected, so the cache holds one entry per such pair.
    pub(crate) fn record_completed_run_confirmed(
        &mut self,
        run: &CompletedPolicyRunIdentity,
        outcome: &actingcommand_contract::AuthoritativeSchedulingOutcome,
    ) {
        self.confirmed_runs.insert(
            (run.catalog_task_id.clone(), run.instance_alias.clone()),
            (run.clone(), outcome.clone()),
        );
    }

    /// LAT-A: gives what `read` gives, the reads of the ledger that confirm one completed run, and
    /// counts that run as read and the time the reads took, whatever they found. The count is made
    /// where the ledger is read, not where the cache is written, so a cycle that reads a run it
    /// had confirmed before says so.
    pub(crate) fn count_completed_run_read<T>(&mut self, read: impl FnOnce() -> T) -> T {
        let started = lap_instant();
        let found = read();
        let reads = &mut self.confirmed_run_reads;
        reads.runs = reads.runs.saturating_add(1);
        reads.micros = reads.micros.saturating_add(micros_since(started));
        found
    }

    /// LAT-A: what this host's projections read from the ledger to confirm completed runs since it
    /// opened.
    pub(crate) const fn confirmed_run_reads(&self) -> ConfirmedRunReads {
        self.confirmed_run_reads
    }

    /// LAT-A, test only: holds the completed run of the dispatch `decision_id` as admitted for
    /// `request_id`, whatever its admission record names, and gives the request it was held with;
    /// `None` without that run.
    #[cfg(test)]
    pub(crate) fn replace_completed_run_request_for_test(
        &mut self,
        decision_id: &str,
        request_id: RequestId,
    ) -> Option<RequestId> {
        let run = self
            .seen_dispatches
            .get_mut(decision_id)?
            .completed_run
            .as_mut()?;
        Some(std::mem::replace(&mut run.admission_request_id, request_id))
    }

    /// Workflow #191 A2 / #330 H1: each (catalog task, instance) pair's latest completed run.
    /// A pair's authoritative outcome is decided by its latest run alone, the same result as the
    /// online commit/clear sequence; the limit counts distinct pairs.
    ///
    /// Workflow #399: the latest completion is taken before its run identity is read. A pair
    /// whose latest completion has none (its catalog did not reference the task's outcome) has
    /// no authoritative outcome and is not counted, so an older run never stands for it.
    ///
    /// UNSET-2 (register §1.296, ruling L1): the pair's latest completed run in admission order
    /// (`admission_order`), as `outcome_key_snapshot`; a late settlement, which completes after
    /// the pair's later runs, never stands for a pair that ran after it.
    pub(crate) fn latest_completed_policy_runs(
        &self,
        limit: usize,
    ) -> RuntimeHostResult<Vec<CompletedPolicyRunIdentity>> {
        let mut latest = BTreeMap::<(&str, &str), &SeenDispatch>::new();
        for (_, dispatch) in self.seen_dispatches.values().filter_map(completion_of) {
            let key = (
                dispatch.data.task_id.as_str(),
                dispatch.data.instance_id.as_str(),
            );
            let order = admission_order(dispatch);
            match latest.get(&key) {
                // An admission order names the dispatch's own intent; equal means corruption.
                Some(existing) if admission_order(existing) == order => {
                    return Err(fatal(
                        HostCode::PolicyOutcomeReplayOrderConflict,
                        HostLocation::RecoverPolicySchedulingOutcomes,
                    ));
                }
                Some(existing) if admission_order(existing) > order => {}
                _ => {
                    latest.insert(key, dispatch);
                }
            }
        }
        let runs = latest
            .into_values()
            .filter_map(|dispatch| dispatch.completed_run.as_ref())
            .collect::<Vec<_>>();
        if runs.len() > limit {
            return Err(fatal(
                HostCode::PolicySchedulingOutcomeCapacityExceeded,
                HostLocation::RecoverPolicySchedulingOutcomes,
            ));
        }
        Ok(runs.into_iter().cloned().collect())
    }

    pub(crate) fn admitted_at(&self, decision_id: &str) -> RuntimeHostResult<u64> {
        self.seen_dispatches
            .get(decision_id)
            .and_then(|dispatch| dispatch.admission.as_ref())
            .map(|admission| admission.activity.admitted_at_unix_ms)
            .ok_or_else(|| {
                request(
                    HostCode::PolicyDispatchAdmissionMissing,
                    HostLocation::ReadPolicyAdmissionTime,
                )
            })
    }

    pub(crate) fn recovered_dispatch_clocks(&self) -> RuntimeHostResult<BTreeMap<String, u64>> {
        self.seen_dispatches
            .iter()
            .filter(|(_, dispatch)| dispatch.lifecycle == DispatchLifecycle::Admitted)
            .map(|(decision_id, dispatch)| {
                let admitted_at_unix_ms = dispatch
                    .admission
                    .as_ref()
                    .map(|admission| admission.activity.admitted_at_unix_ms)
                    .ok_or_else(|| {
                        fatal(
                            HostCode::PolicyDispatchAdmissionMissing,
                            HostLocation::RecoverPolicyDispatchClocks,
                        )
                    })?;
                Ok((decision_id.clone(), admitted_at_unix_ms))
            })
            .collect()
    }

    pub(crate) fn replay_execution(
        &self,
        decision_id: &str,
        input: &PolicyExecutionInput,
    ) -> RuntimeHostResult<Option<PolicyExecutionEventData>> {
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            request(
                HostCode::PolicyDispatchUnknown,
                HostLocation::ReplayPolicyExecutionOutcome,
            )
        })?;
        let Some(existing) = &dispatch.execution else {
            return Ok(None);
        };
        if !execution_input_matches(&existing.outcome, input) {
            return Err(fatal(
                HostCode::PolicyExecutionIdentityConflict,
                HostLocation::ReplayPolicyExecutionOutcome,
            ));
        }
        Ok(Some(existing.clone()))
    }

    pub(crate) fn execution_instance_id(&self, decision_id: &str) -> RuntimeHostResult<&str> {
        self.seen_dispatches
            .get(decision_id)
            .map(|dispatch| dispatch.data.instance_id.as_str())
            .ok_or_else(|| {
                request(
                    HostCode::PolicyDispatchUnknown,
                    HostLocation::ReadPolicyDispatchInstance,
                )
            })
    }

    pub(crate) fn active_performance_workloads(
        &self,
    ) -> RuntimeHostResult<Vec<PerformanceControlWorkload>> {
        let mut workloads = BTreeMap::new();
        for dispatch in self
            .seen_dispatches
            .iter()
            .filter(|(decision_id, dispatch)| {
                dispatch.lifecycle == DispatchLifecycle::Admitted
                    && !self.quarantined_dispatches.contains(*decision_id)
            })
            .map(|(_, dispatch)| dispatch)
        {
            let admission = dispatch.admission.as_ref().ok_or_else(|| {
                fatal(
                    HostCode::PolicyDispatchAdmissionMissing,
                    HostLocation::ReadActivePerformanceWorkloads,
                )
            })?;
            let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
            let intent = control_intent(
                &dispatch.data,
                dispatch.expected_duration_ms,
                &catalog.compiled,
                admission,
            )?;
            let workload = PerformanceControlWorkload {
                arbitration: self.arbitration.get(&intent.instance_id).copied(),
                instance_id: intent.instance_id.clone(),
                load_profile: intent.load_profile,
            };
            if workloads
                .insert(workload.instance_id.clone(), workload)
                .is_some()
            {
                return Err(fatal(
                    HostCode::PolicyInstanceDispatchConflict,
                    HostLocation::ReadActivePerformanceWorkloads,
                ));
            }
        }
        Ok(workloads.into_values().collect())
    }

    pub(crate) fn completion_data(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<(PolicyDispatchEventData, PolicyAdmissionRecord)> {
        if !self.pinned_dispatches.contains_key(decision_id) {
            return Err(request(
                HostCode::PolicyDispatchNotPinned,
                HostLocation::CompletePolicyDispatch,
            ));
        }
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchStateIncomplete,
                HostLocation::CompletePolicyDispatch,
            )
        })?;
        let admission = dispatch.admission.clone().ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchAdmissionMissing,
                HostLocation::CompletePolicyDispatch,
            )
        })?;
        if dispatch.execution.is_none() {
            return Err(request(
                HostCode::PolicyExecutionOutcomeMissing,
                HostLocation::CompletePolicyDispatch,
            ));
        }
        Ok((dispatch.data.clone(), admission))
    }

    pub(crate) fn execution_data(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<PolicyExecutionEventData> {
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchStateIncomplete,
                HostLocation::ReadPolicyExecutionOutcome,
            )
        })?;
        if dispatch.lifecycle != DispatchLifecycle::Admitted {
            return Err(request(
                HostCode::PolicyDispatchNotAdmitted,
                HostLocation::ReadPolicyExecutionOutcome,
            ));
        }
        dispatch.execution.clone().ok_or_else(|| {
            fatal(
                HostCode::PolicyExecutionOutcomeMissing,
                HostLocation::ReadPolicyExecutionOutcome,
            )
        })
    }

    pub(crate) fn complete_dispatch(
        &mut self,
        decision_id: &str,
        completion: &PersistedEvent,
    ) -> RuntimeHostResult<()> {
        // Workflow #422 LN-4 (coordinator ruling 2): the pair's failure count through it.
        let failures = self.seen_dispatches.get(decision_id).map_or(0, |dispatch| {
            failures_through(&self.seen_dispatches, decision_id, dispatch)
        });
        let dispatch = self.seen_dispatches.get_mut(decision_id).ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchStateIncomplete,
                HostLocation::CompletePolicyDispatch,
            )
        })?;
        if dispatch.lifecycle != DispatchLifecycle::Admitted
            || dispatch.execution.is_none()
            || dispatch.completed_sequence.is_some()
        {
            return Err(fatal(
                HostCode::PolicyDispatchCompletionIncomplete,
                HostLocation::CompletePolicyDispatch,
            ));
        }
        if !self.pinned_dispatches.contains_key(decision_id) {
            return Err(request(
                HostCode::PolicyDispatchNotPinned,
                HostLocation::CompletePolicyDispatch,
            ));
        }
        // The completion gets the checks recovery runs on it (R5, R8; Workflow #191 U5-F1)
        // before anything is written.
        let EventPayload::Policy(PolicyPayload::DispatchCompleted(payload)) = completion.payload()
        else {
            return Err(fatal(
                HostCode::PolicyDispatchCompletionIncomplete,
                HostLocation::CompletePolicyDispatch,
            ));
        };
        if payload.decision_id() != decision_id {
            return Err(fatal(
                HostCode::PolicyDispatchCompletionIncomplete,
                HostLocation::CompletePolicyDispatch,
            ));
        }
        if event_data(payload)? != dispatch.data
            || completion.sequence() <= dispatch.intent_sequence
        {
            return Err(fatal(
                HostCode::PolicyDispatchLifecycleInvalid,
                HostLocation::CompletePolicyDispatch,
            ));
        }
        if payload.admission() != dispatch.admission.as_ref() {
            return Err(fatal(
                HostCode::PolicyDispatchCompletionIncomplete,
                HostLocation::CompletePolicyDispatch,
            ));
        }
        let execution = dispatch.execution.as_ref().ok_or_else(|| {
            fatal(
                HostCode::PolicyExecutionOutcomeMissing,
                HostLocation::CompletePolicyDispatch,
            )
        })?;
        let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
        let referenced_outcome_keys = catalog
            .compiled()
            .referenced_outcome_keys(&dispatch.data.task_id);
        let completed_run = if referenced_outcome_keys.is_empty() {
            None
        } else {
            Some(completed_policy_run_identity(
                completion,
                &dispatch.data,
                execution,
                referenced_outcome_keys,
            )?)
        };
        self.pinned_dispatches.remove(decision_id);
        dispatch.completed_run = completed_run;
        dispatch.run_id = completion.links().run_id().copied();
        dispatch.completed_sequence = Some(completion.sequence());
        dispatch.lifecycle = DispatchLifecycle::Completed;
        dispatch.failures = Some(failures);
        // Workflow #422 LN-4 (coordinator ruling 2): the journal keeps only what it bounds.
        // UNSET-2 (register §1.296): and, once the value records are loaded or seeded, every
        // dispatch completed after their position, which the next re-alignment reads.
        prune_journal(
            &mut self.seen_dispatches,
            &mut self.dispatch_order,
            &mut self.pruned_pairs,
            self.values_loaded.then_some(self.values_through),
        );
        Ok(())
    }

    pub(crate) fn dispatch_needs_completion(&self, decision_id: &str) -> RuntimeHostResult<bool> {
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            request(
                HostCode::PolicyDispatchUnknown,
                HostLocation::ReadPolicyDispatchLifecycle,
            )
        })?;
        match dispatch.lifecycle {
            DispatchLifecycle::Admitted => Ok(true),
            DispatchLifecycle::Completed => Ok(false),
            DispatchLifecycle::Intent | DispatchLifecycle::Rejected => Err(request(
                HostCode::PolicyDispatchNotAdmitted,
                HostLocation::ReadPolicyDispatchLifecycle,
            )),
        }
    }

    /// Workflow #386 SR-2b-1: whether the first settlement of `decision_id`'s run, failed as
    /// `input` says, ends it by a condition under `rule` (`PolicyControlState::decide_condition`).
    /// A dispatch that is unknown, not admitted or already has its record decides nothing here:
    /// [`Self::prepare_execution`] refuses the first two and a replay settles by its record.
    pub(crate) fn decide_condition(
        &self,
        decision_id: &str,
        input: &PolicyExecutionInput,
        rule: &ConditionRule,
    ) -> RuntimeHostResult<ConditionDecision> {
        let Some(dispatch) = self.seen_dispatches.get(decision_id) else {
            return Ok(ConditionDecision::Ordinary);
        };
        let (None, DispatchLifecycle::Admitted, Some(admission)) = (
            &dispatch.execution,
            dispatch.lifecycle,
            dispatch.admission.as_ref(),
        ) else {
            return Ok(ConditionDecision::Ordinary);
        };
        let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
        let intent = control_intent(
            &dispatch.data,
            dispatch.expected_duration_ms,
            &catalog.compiled,
            admission,
        )?;
        self.control
            .decide_condition(&catalog.compiled, &intent, admission, input, rule)
    }

    /// Workflow #490 ENTRY-A: the condition the first settlement of `decision_id`'s run settles by
    /// when the run failed at its entry (`PolicyControlState::entry_condition`). A dispatch that is
    /// unknown, not admitted or already has its record settles by nothing here, as
    /// [`Self::decide_condition`].
    pub(crate) fn entry_condition(
        &self,
        decision_id: &str,
        input: &PolicyExecutionInput,
    ) -> RuntimeHostResult<Option<PolicyConditionSettlement>> {
        let Some(dispatch) = self.seen_dispatches.get(decision_id) else {
            return Ok(None);
        };
        let (None, DispatchLifecycle::Admitted, Some(admission)) = (
            &dispatch.execution,
            dispatch.lifecycle,
            dispatch.admission.as_ref(),
        ) else {
            return Ok(None);
        };
        let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
        let intent = control_intent(
            &dispatch.data,
            dispatch.expected_duration_ms,
            &catalog.compiled,
            admission,
        )?;
        self.control
            .entry_condition(&catalog.compiled, &intent, admission, input)
    }

    /// MAINT-HOLD (H7): the condition the first settlement of `decision_id`'s run settles by when
    /// a maintenance page ended it (`PolicyControlState::maintenance_condition`; `main_started`:
    /// the run's main package started). A dispatch that is unknown, not admitted or already has its
    /// record settles by nothing here, as [`Self::decide_condition`].
    pub(crate) fn maintenance_condition(
        &self,
        decision_id: &str,
        input: &PolicyExecutionInput,
        rule: &ConditionRule,
        main_started: bool,
    ) -> RuntimeHostResult<Option<PolicyConditionSettlement>> {
        // Any other run reads nothing more here.
        if !matches!(
            input,
            PolicyExecutionInput::Failed { outcome, .. }
                if crate::policy_control::maintenance_end(outcome)
        ) {
            return Ok(None);
        }
        let Some(dispatch) = self.seen_dispatches.get(decision_id) else {
            return Ok(None);
        };
        let (None, DispatchLifecycle::Admitted, Some(admission)) = (
            &dispatch.execution,
            dispatch.lifecycle,
            dispatch.admission.as_ref(),
        ) else {
            return Ok(None);
        };
        let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
        let intent = control_intent(
            &dispatch.data,
            dispatch.expected_duration_ms,
            &catalog.compiled,
            admission,
        )?;
        self.control.maintenance_condition(
            &catalog.compiled,
            &intent,
            admission,
            input,
            rule,
            main_started,
        )
    }

    /// Workflow #490 ENTRY-A: the end of the activity window `decision_id`'s admission was
    /// committed in (`PolicyControlState::admission_window_end`, the end a condition of its run
    /// expires at), the window of its pair's count of failures at the entry (fix round 4, rulings 2
    /// and 3); `None` for a dispatch that is unknown, not admitted or already has its record, as
    /// [`Self::entry_condition`]. #503 CYC-3 (register §1.529, ruling 2): the end the admission
    /// record carries, when it carries one, with no generation read.
    pub(crate) fn dispatch_window_end(&self, decision_id: &str) -> RuntimeHostResult<Option<u64>> {
        let Some(dispatch) = self.seen_dispatches.get(decision_id) else {
            return Ok(None);
        };
        let (None, DispatchLifecycle::Admitted, Some(admission)) = (
            &dispatch.execution,
            dispatch.lifecycle,
            dispatch.admission.as_ref(),
        ) else {
            return Ok(None);
        };
        recorded_window_end_or(admission, || {
            let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
            let intent = control_intent(
                &dispatch.data,
                dispatch.expected_duration_ms,
                &catalog.compiled,
                admission,
            )?;
            self.control
                .admission_window_end(&catalog.compiled, &intent, admission)
        })
        .map(Some)
    }

    /// Workflow #490 ENTRY-A fix round 4 (ruling 3): the `on_failure.escalation_threshold` of
    /// `decision_id`'s task in the dispatch's catalog generation, the count of failures at the
    /// entry that sets its pair aside for its window; `u16::MAX` for a dispatch this host does not
    /// know or a task the generation does not hold, so nothing is set aside then.
    pub(crate) fn dispatch_escalation_threshold(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<u16> {
        let Some(dispatch) = self.seen_dispatches.get(decision_id) else {
            return Ok(u16::MAX);
        };
        let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
        Ok(catalog
            .compiled
            .dispatch_task(&dispatch.data.task_id)
            .map_or(u16::MAX, |task| task.on_failure.escalation_threshold))
    }

    /// Workflow #490 ENTRY-A fix round 4 (ruling 5): whether `task_id` is a store update package's
    /// task, as UPD-1's remedy table reads it (a table not built holds none).
    pub(crate) fn is_store_task(&self, task_id: &str) -> bool {
        self.remedies
            .table()
            .is_some_and(|table| table.store_tasks().contains(task_id))
    }

    /// Workflow #386 SR-2b-1: after the record of `data` is committed with the decision
    /// `decision`, an exhausted one queues its `policy_rerun_exhausted` record
    /// (`policy.planning_signal_observed`, kind `goal_missed`) for [`Self::take_rerun_signals`].
    /// Its `signal_id` is `signal:policy_rerun:exhausted:<hex>`, `<hex>` the lowercase SHA-256 of
    /// the run's dispatch, so a record of the same run is the same signal.
    pub(crate) fn queue_rerun_signal(
        &mut self,
        data: &PolicyExecutionEventData,
        decision: ConditionDecision,
    ) {
        let ConditionDecision::Exhausted {
            count,
            limit,
            window_end_unix_ms,
        } = decision
        else {
            return;
        };
        // Workflow #386 SR-2b-2 (coordinator decision on review M1): no owed rerun of the pair
        // is promoted again in this occurrence.
        self.reruns
            .note_exhausted(&data.task_id, &data.instance_id, window_end_unix_ms);
        let digest = Sha256::digest(data.decision_id.as_bytes());
        self.rerun_signals.push(PolicyPlanningSignalEventData {
            signal_id: format!("signal:policy_rerun:exhausted:{digest:x}"),
            instance_id: data.instance_id.clone(),
            task_id: Some(data.task_id.clone()),
            kind: PolicyPlanningSignalKind::GoalMissed,
            outcome: Outcome::new(SchedulingRuleHostCode::PolicyRerunExhausted)
                .task_id(data.task_id.as_str())
                .instance_id(data.instance_id.as_str())
                .count(count)
                .limit_count(limit),
            observed_at_unix_ms: data.observed_at_unix_ms,
            detection_budget: None,
        });
    }

    /// Workflow #386 SR-2b-1: the `policy_rerun_exhausted` records queued since the last call,
    /// for their recorder (the start, the live settlement and the policy evaluation).
    pub(crate) fn take_rerun_signals(&mut self) -> Vec<PolicyPlanningSignalEventData> {
        std::mem::take(&mut self.rerun_signals)
    }

    /// The record a dispatch's run settles to, or the one it already has. Workflow #386 SR-2a:
    /// `condition` is how a run that a condition ended settled; SR-2b-1's settlements decide it
    /// first ([`Self::decide_condition`]), and a test may set it. #385 P-k (Tk-10):
    /// `budget_elapsed_ms` is the run's budget time when it had a factor segment above 1000,
    /// which the settlement compares in place of `runtime_ms`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_execution(
        &self,
        decision_id: &str,
        observed_at_unix_ms: u64,
        runtime_ms: u64,
        budget_elapsed_ms: Option<u64>,
        input: &PolicyExecutionInput,
        perf_context: &PerformanceContext,
        condition: Option<PolicyConditionSettlement>,
    ) -> RuntimeHostResult<PolicyExecutionPreparation> {
        let dispatch = self.seen_dispatches.get(decision_id).ok_or_else(|| {
            request(
                HostCode::PolicyDispatchUnknown,
                HostLocation::PreparePolicyExecutionOutcome,
            )
        })?;
        if let Some(existing) = &dispatch.execution {
            if !execution_input_matches(&existing.outcome, input) {
                return Err(fatal(
                    HostCode::PolicyExecutionIdentityConflict,
                    HostLocation::PreparePolicyExecutionOutcome,
                ));
            }
            return Ok(PolicyExecutionPreparation::Replay(existing.clone()));
        }
        if dispatch.lifecycle != DispatchLifecycle::Admitted {
            return Err(request(
                HostCode::PolicyDispatchNotAdmitted,
                HostLocation::PreparePolicyExecutionOutcome,
            ));
        }
        let admission = dispatch.admission.as_ref().ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchAdmissionMissing,
                HostLocation::PreparePolicyExecutionOutcome,
            )
        })?;
        let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
        let intent = control_intent(
            &dispatch.data,
            dispatch.expected_duration_ms,
            &catalog.compiled,
            admission,
        )?;
        self.control
            .preview_paced_settlement(
                &catalog.compiled,
                &intent,
                admission,
                PolicyExecutionTiming {
                    observed_at_unix_ms,
                    runtime_ms,
                },
                budget_elapsed_ms,
                input,
                perf_context,
                condition,
            )
            .map(PolicyExecutionPreparation::New)
    }

    /// Commits the record `data` of a dispatch's run; `budget_elapsed_ms` is the budget time
    /// the record carries (#385 P-k, register P6), which its settlement compared. UNSET-2
    /// (register §1.296): `late` for an interrupted settlement of a run an earlier start refused
    /// to settle ([`late_settlement_refusal`]), which leaves the decision memory as it was and
    /// keeps its pair's failure count (`settled_late`).
    pub(crate) fn commit_execution(
        &mut self,
        data: &PolicyExecutionEventData,
        budget_elapsed_ms: Option<u64>,
        late: bool,
    ) -> RuntimeHostResult<()> {
        let dispatch = self
            .seen_dispatches
            .get_mut(&data.decision_id)
            .ok_or_else(|| {
                fatal(
                    HostCode::PolicyDispatchUnknown,
                    HostLocation::CommitPolicyExecutionOutcome,
                )
            })?;
        if dispatch.execution.is_some() {
            return Err(fatal(
                HostCode::PolicyExecutionDuplicate,
                HostLocation::CommitPolicyExecutionOutcome,
            ));
        }
        // Recovery accepts an execution only on an admitted dispatch (R9, Workflow #191 U5-F1).
        if dispatch.lifecycle != DispatchLifecycle::Admitted {
            return Err(fatal(
                HostCode::PolicyExecutionLifecycleInvalid,
                HostLocation::CommitPolicyExecutionOutcome,
            ));
        }
        let admission = dispatch.admission.as_ref().ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchAdmissionMissing,
                HostLocation::CommitPolicyExecutionOutcome,
            )
        })?;
        let catalog = self.store.load_generation(&dispatch.data.catalog_hash)?;
        let intent = control_intent(
            &dispatch.data,
            dispatch.expected_duration_ms,
            &catalog.compiled,
            admission,
        )?;
        self.control.commit_paced_execution(
            &catalog.compiled,
            &intent,
            admission,
            data,
            budget_elapsed_ms,
            late,
        )?;
        dispatch.execution = Some(data.clone());
        dispatch.settled_late = late;
        // PAUSE-LOUD (`contracts/policy-suspension.md`, "Telling a pause"): a record that holds
        // its pair queues its pause signal for the settlement's recorder; a late settlement
        // changes nothing of the decision memory and holds nothing. A replay never passes here.
        if !late && let Some(signal) = crate::policy_control::pause_held_signal(data) {
            self.pause_signals.push(signal);
        }
        Ok(())
    }

    /// PAUSE-LOUD (`contracts/policy-suspension.md`, "Telling a pause"): the pause signals queued
    /// since the last call ([`Self::commit_execution`]), for their recorder (the start, the live
    /// settlement and the policy evaluation), which tells each one it records anew.
    pub(crate) fn take_pause_signals(&mut self) -> Vec<PolicyPlanningSignalEventData> {
        std::mem::take(&mut self.pause_signals)
    }

    /// PAUSE-LOUD (`contracts/policy-suspension.md`, "Telling a pause"): each pair the decision
    /// memory holds paused ([`PolicyControlState::held_pauses`]), with its pause's `signal_id`
    /// and the signal the execution record of its paused dispatch makes, when the dispatch
    /// journal holds that record and it holds the same pair. What a start tells when the
    /// planning-signal projection lacks the pause's record.
    pub(crate) fn held_pauses(&self) -> Vec<HeldPause> {
        self.control
            .held_pauses()
            .into_iter()
            .map(|(task_id, instance_id, decision_id)| {
                let signal_id = crate::policy_control::pause_held_signal_id(
                    &task_id,
                    &instance_id,
                    &decision_id,
                );
                let signal = self
                    .seen_dispatches
                    .get(&decision_id)
                    .and_then(|dispatch| dispatch.execution.as_ref())
                    .and_then(crate::policy_control::pause_held_signal)
                    .filter(|signal| signal.signal_id == signal_id);
                HeldPause {
                    task_id,
                    instance_id,
                    decision_id,
                    signal_id,
                    signal,
                }
            })
            .collect()
    }

    /// A pause lifted by hand (the coordinator's rulings of 12-20 on lifting a pause by hand): the
    /// pause that holds the pair (`task_id`, `instance_id`) now
    /// ([`PolicyControlState::pair_pause`]).
    pub(crate) fn pair_pause(
        &self,
        task_id: &str,
        instance_id: &str,
    ) -> Option<crate::policy_control::PairPause> {
        self.control.pair_pause(task_id, instance_id)
    }

    /// Since 0.12.198 (`runtime-client` 45; `contracts/policy-suspension.md`, "What a client reads"):
    /// every pair the decision memory holds paused ([`PolicyControlState::held_pauses`]), of the
    /// instance alias `instance` or of every one, by alias, then task: what `actingd suspended` reads
    /// off the same execution records, from the memory admission judges by. A pause's cause and time
    /// are its dispatch's execution record's, absent when the dispatch journal does not hold it. Read,
    /// never judged: no package is measured, so a pause a changed package lifts is named too, until a
    /// run of the pair succeeds or fails again. `instances` are the applications the policy inputs configure, by whose
    /// identities each row says whether the catalog still has its task ([`Self::holds_a_task`]).
    pub(crate) fn paused_tasks(
        &self,
        instance: Option<&str>,
        instances: &[InstanceSnapshot],
    ) -> actingcommand_contract::SchedulePausedTasks {
        let mut tasks = self
            .control
            .held_pauses()
            .into_iter()
            .filter(|(_, instance_alias, _)| {
                instance.is_none_or(|wanted| wanted == instance_alias.as_str())
            })
            .filter_map(|(task_id, instance_alias, decision_id)| {
                let pause = self.control.pair_pause(&task_id, &instance_alias)?;
                let since_unix_ms = self
                    .seen_dispatches
                    .get(&decision_id)
                    .and_then(|dispatch| dispatch.execution.as_ref())
                    .map(|execution| execution.observed_at_unix_ms);
                let in_catalog = instances
                    .iter()
                    .find(|instance| instance.instance_id == instance_alias)
                    .is_some_and(|instance| self.holds_a_task(&task_id, instance));
                Some(actingcommand_contract::SchedulePausedTask {
                    instance_alias,
                    task_id,
                    in_catalog,
                    decision_id,
                    pause_cause: pause.pause_cause.map(|cause| cause.as_str().to_owned()),
                    failure_code: pause.failure_code.registered().map(Into::into),
                    since_unix_ms,
                })
            })
            .collect::<Vec<_>>();
        let tasks_total = u32::try_from(tasks.len()).unwrap_or(u32::MAX);
        tasks.sort_by(|left, right| {
            (&left.instance_alias, &left.task_id).cmp(&(&right.instance_alias, &right.task_id))
        });
        tasks.truncate(actingcommand_contract::MAX_SCHEDULE_EXPLANATION_PAUSED_TASKS);
        actingcommand_contract::SchedulePausedTasks { tasks, tasks_total }
    }

    /// Since 0.12.198: whether the active catalog, the one the evaluation decides by, has the task a
    /// pause recorded under `task_id` holds on `instance`: a task whose scope covers it
    /// ([`crate::remedy::covers`], as the goal page reads a catalog), of that id or (Workflow #372 K5)
    /// one that continues the id and reads its failure state. The scheduler workbench's copies of one
    /// rule may each continue the same id, one per application, so each is looked at. Without an
    /// active catalog there is no task.
    fn holds_a_task(&self, task_id: &str, instance: &InstanceSnapshot) -> bool {
        let Some(active) = &self.active else {
            return false;
        };
        active.compiled.catalog().tasks.tasks.iter().any(|task| {
            let continues = || {
                task.continues_from
                    .as_ref()
                    .is_some_and(|ids| ids.iter().any(|id| id == task_id))
                    && self.control.reads_failure_of(
                        &active.compiled,
                        &task.id,
                        &instance.instance_id,
                        task_id,
                    )
            };
            crate::remedy::covers(&task.scope, instance) && (task.id == task_id || continues())
        })
    }

    /// External runners E4: each pair the decision memory holds paused
    /// ([`PolicyControlState::held_pauses`]) whose paused run ended for want of one of the external
    /// runners `runners` ([`crate::failure_pacing::unusable_runner`] of its execution record in the
    /// dispatch journal), with that runner, in order of task and instance. Read, never judged: a pause
    /// the next lift check would lift is named too. External runners R2: each of `runners` is the
    /// alias of the application it is attached to and the kind that application's packages name it
    /// by, and only that application's pauses over that kind are named.
    pub(crate) fn pauses_over_runners(
        &self,
        runners: &BTreeSet<(String, String)>,
    ) -> Vec<actingcommand_contract::RunnerPausedTask> {
        self.control
            .held_pauses()
            .into_iter()
            .filter_map(|(task_id, instance_alias, decision_id)| {
                let execution = self
                    .seen_dispatches
                    .get(&decision_id)
                    .and_then(|dispatch| dispatch.execution.as_ref())?;
                let PolicyExecutionOutcome::Failed { failure } = &execution.outcome else {
                    return None;
                };
                let runner = crate::failure_pacing::unusable_runner(&failure.outcome)?;
                let of_instance = (instance_alias, runner.to_owned());
                if !runners.contains(&of_instance) {
                    return None;
                }
                let (instance_alias, external_runner) = of_instance;
                Some(actingcommand_contract::RunnerPausedTask {
                    instance_alias,
                    task_id,
                    external_runner,
                })
            })
            .collect()
    }

    /// A pause lifted by hand: the pause of the dispatch `decision_id` is lifted, its record
    /// written or found ([`PolicyControlState::note_pause_lifted`]).
    pub(crate) fn note_pause_lifted(&mut self, decision_id: &str) {
        self.control.note_pause_lifted(decision_id);
    }

    /// A pause lifted by hand (the coordinator's rulings of 12-20 on lifting a pause by hand, item
    /// 8): at a start, each pause the restored decision memory holds whose
    /// `signal:task_pause:released:` record the planning-signal projection holds is lifted again,
    /// the projection read by the record's id, which the pair and its paused dispatch give. The
    /// projection holds every planning signal of the ledger's history (each start recovers it
    /// through the ledger's head first, a loading start and a seeding one alike), so a lift of any
    /// age is found. A read that fails without stopping the Runtime leaves that pause held and is
    /// handed to `skipped`; a fatal one is returned.
    pub(crate) fn restore_lifted_pauses(
        &mut self,
        mut skipped: impl FnMut(RuntimeHostError),
    ) -> RuntimeHostResult<()> {
        let store = &self.store;
        self.control
            .restore_lifted_pauses(|task_id, instance_id, decision_id| {
                let signal_id = crate::policy_control::pause_released_signal_id(
                    task_id,
                    instance_id,
                    decision_id,
                );
                match store.load_planning_signal(&signal_id) {
                    Ok(found) => Ok(found.is_some()),
                    Err(error) if !error.is_fatal() => {
                        skipped(error);
                        Ok(false)
                    }
                    Err(error) => Err(error),
                }
            })
    }

    pub(crate) fn planning_signal(
        &self,
        signal_id: &str,
    ) -> RuntimeHostResult<Option<PolicyPlanningSignalEventData>> {
        self.store
            .load_planning_signal(signal_id)
            .map(|entry| entry.map(|(_, data)| data))
    }

    /// #503 CYC-1 (register §1.526, ruling 2): `signal` is in the planning-signal store, recorded
    /// now or found there by the recorder; an answer of the last detection preview that named no
    /// signal of its id names it now, so the next preview reads it as recorded without asking the
    /// store. The one thing that ends an answer naming no signal. LATENCY-B: a clock-slot record's
    /// id is kept as recorded, so the next clock-slot preview does not ask about it either.
    pub(crate) fn note_planning_signal_recorded(&mut self, signal: &PolicyPlanningSignalEventData) {
        if let Some(answer) = self.detection_signal_answers.get_mut(&signal.signal_id) {
            *answer = Some(signal.clone());
        }
        if clock_slot::is_record_id(&signal.signal_id) {
            self.clock_slots_recorded.insert(signal.signal_id.clone());
        }
    }

    fn stage_planning_signal(
        &self,
        staged_quota: &mut DetectionQuotaState,
        data: &PolicyPlanningSignalEventData,
        prior_quota: Option<(u64, DetectionQuotaUsage)>,
        quota_already_projected: bool,
    ) -> RuntimeHostResult<()> {
        self.validate_planning_signal(data)?;
        if data.detection_budget.is_some()
            && !matches!(
                data.kind,
                PolicyPlanningSignalKind::DetectionReserved
                    | PolicyPlanningSignalKind::DetectionQuotaExhausted
            )
        {
            return Err(fatal(
                SharedCode::PolicyDetectionBudgetUnexpected,
                HostLocation::CommitPolicyDetectionBudget,
            ));
        }
        if let Some(budget) = &data.detection_budget
            && let Some((_, usage)) = prior_quota
        {
            staged_quota
                .cache_usage((data.instance_id.clone(), budget.window_id.clone()), usage)?;
        }
        if !quota_already_projected {
            staged_quota.commit_signal(data)?;
        }
        Ok(())
    }

    pub(crate) fn validate_planning_signal(
        &self,
        data: &PolicyPlanningSignalEventData,
    ) -> RuntimeHostResult<()> {
        let Some(budget) = &data.detection_budget else {
            return Ok(());
        };
        let catalog = self.store.load_generation(&budget.catalog_hash)?;
        let profile = catalog
            .compiled
            .catalog()
            .activity
            .profiles
            .iter()
            .find(|profile| profile.id == budget.profile_id)
            .ok_or_else(|| {
                fatal(
                    HostCode::PolicyDetectionBudgetProfileMismatch,
                    HostLocation::ValidatePolicyDetectionBudget,
                )
            })?;
        let (_, expected_window_id) = active_activity_window(profile, data.observed_at_unix_ms)
            .map_err(|_| {
                fatal(
                    HostCode::PolicyDetectionBudgetWindowMismatch,
                    HostLocation::ValidatePolicyDetectionBudget,
                )
            })?;
        let instance_scope_matches = match &profile.scope {
            ScopeSelector::Instance { instance_id } => instance_id == &data.instance_id,
            ScopeSelector::Server { .. } | ScopeSelector::Game { .. } => true,
        };
        if !instance_scope_matches
            || budget.window_id != expected_window_id
            || budget.dispatch_limit != profile.detection_budget.window_dispatch_limit
            || budget.runtime_limit_ms != profile.detection_budget.window_runtime_ms
            || budget.reservation_ms != profile.detection_budget.expected_duration_ms
        {
            return Err(fatal(
                HostCode::PolicyDetectionBudgetProfileMismatch,
                HostLocation::ValidatePolicyDetectionBudget,
            ));
        }
        Ok(())
    }

    /// One intent event as recovery records it (R1, R2); shared by `recover_dispatches` and
    /// `apply_admission_events` (Workflow #191 U5-F1).
    fn seen_intent(
        &self,
        event: &PersistedEvent,
        payload: &actingcommand_contract::PolicyDispatchPayload,
    ) -> RuntimeHostResult<(String, SeenDispatch)> {
        seen_intent_of(&self.store, event, payload)
    }

    /// Rebuilds the dispatch journal from every policy dispatch event through the latest
    /// sequence, in bounded pages (Workflow #381 R4a). Workflow #422 LN-4: the decision memory
    /// starts from `control` (empty when it is seeded, the loaded value records otherwise) and
    /// takes the effect of each admission and execution after `control_after`, the records'
    /// position; the effects at or before it are in the records already.
    fn recover_dispatches(
        &mut self,
        ledger: &GlobalLedger,
        control: PolicyControlState,
        control_after: u64,
    ) -> RuntimeHostResult<()> {
        let events = ledger
            .latest_sequence()
            .and_then(|through| {
                read_event_types(ledger, &DISPATCH_EVENT_TYPES, through, RECOVERY_PAGE_EVENTS)
            })
            .map_err(|_| {
                fatal(
                    HostCode::PolicyRecoveryFailed,
                    HostLocation::RecoverPolicyDispatches,
                )
            })?;
        let mut journal = DispatchJournal::default();
        let mut control = control;
        for event in &events {
            apply_dispatch_event(
                &self.store,
                LateReads::Fatal(ledger),
                &mut journal,
                &mut control,
                control_after,
                false,
                event,
            )?;
        }
        journal.prune(None);
        // Workflow #463 U1b fix round 2: the pairs' break-ins, which no dispatch record holds,
        // from their latest value records (a root's second start seeds, so without this its
        // break-ins were lost there and in every record the seeding wrote).
        control.restore_break_ins(recorded_break_ins(ledger)?);
        // A pause lifted by hand: no dispatch record holds a lift; the lifts in memory stay.
        control.keep_lifted_pauses(&mut self.control);
        self.pinned_dispatches = self.pinned_of(&journal.seen)?;
        self.seen_dispatches = journal.seen;
        self.dispatch_order = journal.order;
        self.pruned_pairs = journal.pruned;
        self.control = control;
        Ok(())
    }

    /// Workflow #422 LN-4: re-aligns the dispatch journal and the decision memory with the
    /// ledger without reading its whole history. The decision memory is rebuilt from the value
    /// records the ledger holds as latest; the dispatch events after the records' position are
    /// read, each applied to the journal unless it already is, and each admission and execution
    /// among them to the decision memory. Every dispatch change writes its pair's record under
    /// the guard it was applied under, so a dispatch with an event after the records' position
    /// is open or its pair's latest completed one, which the journal keeps; UNSET-2 (register
    /// §1.296): or a late settlement, which the journal keeps until a value record follows its
    /// completion ([`prune_journal`]). Before the seeding wrote the records, the journal and the
    /// decision memory are rebuilt from every dispatch event.
    fn refresh_dispatch_tail(&mut self, ledger: &GlobalLedger) -> RuntimeHostResult<()> {
        if !self.values_loaded {
            return self.recover_dispatches(ledger, PolicyControlState::default(), 0);
        }
        let after = self.values_through;
        let events = ledger
            .latest_sequence()
            .and_then(|through| {
                read_event_types_after(
                    ledger,
                    &DISPATCH_EVENT_TYPES,
                    after,
                    through,
                    RECOVERY_PAGE_EVENTS,
                )
            })
            .map_err(|_| {
                fatal(
                    HostCode::PolicyRecoveryFailed,
                    HostLocation::RecoverPolicyDispatches,
                )
            })?;
        let mut control = PolicyControlState::default();
        for record in self.recorded_values.values() {
            control.apply_value_record(record)?;
        }
        let mut journal = DispatchJournal {
            seen: self.seen_dispatches.clone(),
            order: self.dispatch_order.clone(),
            pruned: self.pruned_pairs.clone(),
        };
        for event in &events {
            apply_dispatch_event(
                &self.store,
                LateReads::Fatal(ledger),
                &mut journal,
                &mut control,
                self.values_through,
                true,
                event,
            )?;
        }
        journal.prune(Some(self.values_through));
        // A pause lifted by hand: no record holds a lift; the lifts in memory stay.
        control.keep_lifted_pauses(&mut self.control);
        self.pinned_dispatches = self.pinned_of(&journal.seen)?;
        self.seen_dispatches = journal.seen;
        self.dispatch_order = journal.order;
        self.pruned_pairs = journal.pruned;
        self.control = control;
        // Workflow #469 H2 (register §1.398): a paused streak the value records loaded takes its
        // pause cause from its dispatch's execution record, which the journal holds (it keeps a
        // pair's latest admitted dispatches, the paused one among them).
        let seen = &self.seen_dispatches;
        self.control.restore_pause_causes(|decision_id| {
            seen.get(decision_id)
                .and_then(|dispatch| dispatch.execution.as_ref())
        });
        Ok(())
    }

    /// The catalog generation each open dispatch of `seen` pinned.
    fn pinned_of(
        &self,
        seen: &BTreeMap<String, SeenDispatch>,
    ) -> RuntimeHostResult<BTreeMap<String, CatalogGeneration>> {
        let mut pinned_dispatches = BTreeMap::new();
        for (decision_id, dispatch) in seen {
            if matches!(
                dispatch.lifecycle,
                DispatchLifecycle::Intent | DispatchLifecycle::Admitted
            ) {
                let catalog = self
                    .store
                    .load_generation(&dispatch.data.catalog_hash)?
                    .generation
                    .clone();
                pinned_dispatches.insert(decision_id.clone(), catalog);
            }
        }
        Ok(pinned_dispatches)
    }

    /// The planning signals after the State's planning checkpoint, page by page; each page's
    /// commit advances the checkpoint, so a later start reads only after it (#422 LN-TUNE).
    fn recover_planning_signals(&mut self, ledger: &GlobalLedger) -> RuntimeHostResult<()> {
        let latest = ledger
            .latest_sequence()
            .map_err(planning_transaction_error)?;
        let mut after_sequence = self.store.load_planning_checkpoint()?.unwrap_or(0);
        if after_sequence > latest {
            return Err(fatal(
                SharedCode::PolicyPlanningCheckpointAhead,
                HostLocation::RecoverPolicyPlanningSignals,
            ));
        }
        while after_sequence < latest {
            let page = ledger
                .planning_signal_recovery_page(after_sequence, latest)
                .map_err(planning_transaction_error)?;
            #[cfg(test)]
            PLANNING_RECOVERY_READS.with_borrow_mut(|reads| {
                reads.push((page.after_sequence(), page.through_sequence()));
            });
            let prepared = self
                .store
                .state
                .prepare_planning_recovery(page)
                .map_err(planning_state_error)?;
            let mut staged_quota = self.detection_quota.clone();
            for step in prepared.steps() {
                self.stage_planning_signal(
                    &mut staged_quota,
                    step.data(),
                    step.prior_quota(),
                    step.quota_already_projected(),
                )?;
            }
            let through_sequence = prepared.through_sequence();
            prepared.commit().map_err(planning_state_error)?;
            self.detection_quota = staged_quota;
            after_sequence = through_sequence;
        }
        Ok(())
    }
}

#[cfg(test)]
thread_local! {
    /// #422 LN-TUNE, tests: the intervals `(after, through]` of the planning pages the start
    /// recoveries on this thread read, oldest first.
    pub(crate) static PLANNING_RECOVERY_READS: std::cell::RefCell<Vec<(u64, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// One intent event as recovery records it (R1, R2); shared by `recover_dispatches`,
/// `apply_admission_events` (Workflow #191 U5-F1) and the journal's load (Workflow #422 LN-4).
fn seen_intent_of(
    store: &CatalogStore,
    event: &PersistedEvent,
    payload: &actingcommand_contract::PolicyDispatchPayload,
) -> RuntimeHostResult<(String, SeenDispatch)> {
    let data = event_data(payload)?;
    store.load_generation(payload.catalog_hash())?;
    Ok((
        payload.decision_id().to_owned(),
        SeenDispatch {
            data,
            admission: None,
            execution: None,
            completed_run: None,
            run_id: None,
            intent_sequence: event.sequence(),
            admitted_sequence: None,
            rejected_sequence: None,
            completed_sequence: None,
            lifecycle: DispatchLifecycle::Intent,
            failures: None,
            expected_duration_ms: payload.expected_duration_ms(),
            settled_late: false,
        },
    ))
}

/// RR-1 (register §1.221): when `payload` is a rejected immediate rerun its admission refused with
/// `policy_retry_round_ended` (only the immediate-rerun predicate answers that code), ends the
/// round of its pair's accounting group under the catalog its intent pinned. Any other rejection
/// changes nothing. The live admission and every replay of the refusal call it.
fn withdraw_refused_immediate_retry(
    store: &CatalogStore,
    control: &mut PolicyControlState,
    payload: &actingcommand_contract::PolicyDispatchPayload,
) -> RuntimeHostResult<()> {
    if !payload
        .rejection()
        .is_some_and(|rejection| rejection.outcome.is(HostCode::PolicyRetryRoundEnded))
    {
        return Ok(());
    }
    let catalog = store.load_generation(payload.catalog_hash())?;
    control.withdraw_immediate_retry(&catalog.compiled, payload.task_id(), payload.instance_id());
    Ok(())
}

/// Workflow #411 B15 R4 (model-b15 §7.8): how a run of the remedy journal settled, from its
/// execution record (`None` while it runs); `outcome_key` reads the key a success's terminal
/// named. Workflow #429 R-6b (register §1.314, question 3): a stopped run ends the Runtime's own
/// rerun its dispatch served as a failed run does, without being a failure of its task (the
/// decision memory counts none): a remedy retry closes its round and a provider's request is
/// used.
pub(crate) fn remedy_settlement(
    outcome: Option<&PolicyExecutionOutcome>,
    outcome_key: impl FnOnce() -> Option<String>,
) -> RemedySettlement {
    match outcome {
        None => RemedySettlement::InFlight,
        Some(PolicyExecutionOutcome::Succeeded { .. }) => RemedySettlement::Succeeded {
            outcome_key: outcome_key(),
        },
        Some(PolicyExecutionOutcome::Failed { .. } | PolicyExecutionOutcome::Stopped { .. }) => {
            RemedySettlement::Failed
        }
    }
}

/// #503 CYC-3 (register §1.529, ruling 2): the end of the activity window a dispatch was admitted
/// in, for each reader that asks for it: the end its admission record `admission` carries (every
/// admission since 0.12.86, ledger revision 10), else what `read` gives from the dispatch's own
/// catalog generation, for a record written before. The two are one value: the admission resolved
/// the window it records under that generation (the active one, which an admission must find its
/// intent's), at its own time, by the profile it names.
fn recorded_window_end_or(
    admission: &PolicyAdmissionRecord,
    read: impl FnOnce() -> RuntimeHostResult<u64>,
) -> RuntimeHostResult<u64> {
    match admission.activity.window_until_unix_ms {
        Some(end) => Ok(end),
        None => read(),
    }
}

/// Workflow #411 B15 R4 (model-b15 §7.8): the end of the activity window `dispatch` was admitted
/// in, read from its own catalog generation by the activity profile `admission` names. #503 CYC-2
/// (register §1.528, ruling 2): read once per run of the remedy journal
/// ([`PolicyHost::remedy_window_end`]); #503 CYC-3 (register §1.529): only for a run whose
/// admission record carries no window end ([`recorded_window_end_or`]).
fn admitted_window_end(
    store: &CatalogStore,
    dispatch: &SeenDispatch,
    admission: &PolicyAdmissionRecord,
) -> RuntimeHostResult<u64> {
    let catalog = store.load_generation(&dispatch.data.catalog_hash)?;
    let profile = catalog
        .compiled
        .catalog()
        .activity
        .profiles
        .iter()
        .find(|profile| profile.id == admission.activity.profile_id)
        .ok_or_else(|| {
            fatal(
                HostCode::PolicyActivityProfileMissing,
                HostLocation::ResolveActivityWindow,
            )
        })?;
    let window = activity_window_at(profile, admission.activity.admitted_at_unix_ms)
        .map_err(|_| {
            fatal(
                HostCode::PolicyActivityDayOverflow,
                HostLocation::ResolveActivityWindow,
            )
        })?
        .ok_or_else(|| {
            fatal(
                HostCode::PolicyActivityWindowClosed,
                HostLocation::ResolveActivityWindow,
            )
        })?;
    Ok(window.until_unix_ms)
}

/// UNSET-2 (register §1.296): whether `outcome` records a run settled as interrupted
/// (`policy_settlement_interrupted`).
pub(crate) fn settled_as_interrupted(outcome: &PolicyExecutionOutcome) -> bool {
    matches!(
        outcome,
        PolicyExecutionOutcome::Failed { failure }
            if failure.outcome.is(SharedCode::PolicySettlementInterrupted)
    )
}

/// UNSET-2 (register §1.296): when `execution` settles its run as interrupted, the record of an
/// earlier start that refused that run's settlement: the run's (`task_id`, `run_id`) first
/// `policy_settlement_dispatch_unsettled` record through `through`, read by the run's link
/// index, its `runtime.failed` records only. Such a settlement is late: in ledger order it comes
/// after the later runs of its (task, instance) pair, if there are any, so it leaves the decision
/// memory as it was (`PolicyControlState::commit_paced_execution`) and keeps its pair's failure
/// count (`failures_through`). The start that settles the run and every replay of its execution
/// record ask the same records, so they agree.
pub(crate) fn late_settlement_refusal(
    ledger: &GlobalLedger,
    execution: &PolicyExecutionEventData,
    task_id: Option<&TaskId>,
    run_id: Option<&RunId>,
    through: u64,
) -> actingcommand_ledger::GlobalLedgerResult<Option<PersistedEvent>> {
    let (Some(task_id), Some(run_id)) = (task_id, run_id) else {
        return Ok(None);
    };
    if !settled_as_interrupted(&execution.outcome) {
        return Ok(None);
    }
    Ok(crate::recovery_read::read_pages(
        ledger,
        &EventQuery {
            to_sequence: Some(through),
            event_type: Some(EventType::RuntimeFailed),
            task_id: Some(*task_id),
            run_id: Some(*run_id),
            ..EventQuery::default()
        },
        through,
        RECOVERY_PAGE_EVENTS,
    )?
    .into_iter()
    .find(|event| {
        event.event_type() == EventType::RuntimeFailed
            && event.links().task_id() == Some(task_id)
            && event.links().run_id() == Some(run_id)
            && matches!(
                event.payload(),
                EventPayload::Runtime(actingcommand_contract::RuntimePayload::Failed(record))
                    if record.outcome().is(HostCode::PolicySettlementDispatchUnsettled)
            )
    }))
}

/// UNSET-2 (register §1.296): how a replay of dispatch records learns whether an interrupted
/// settlement is late ([`late_settlement_refusal`]), which the decision memory and its pair's
/// failure count depend on.
#[derive(Clone, Copy)]
enum LateReads<'a> {
    /// Read from the ledger; a failed read is fatal (a start, the decision memory's
    /// re-alignment, a test's replay).
    Fatal(&'a GlobalLedger),
    /// Read from the ledger on demand, for a task snapshot at an earlier position: a read the
    /// writer did not answer in time, or stopped at its budget, fails only that request at the
    /// location, as the history read itself does; any other failure is fatal there.
    OnDemand(&'a GlobalLedger, HostLocation),
    /// Not read: a decision page projects each dispatch's lifecycle, which a late settlement does
    /// not change, and never uses the failure counts or the decision memory of its journal.
    Skipped,
}

impl LateReads<'_> {
    /// Whether the execution record `event`, whose data is `data`, is a late settlement.
    fn settled_late(
        self,
        data: &PolicyExecutionEventData,
        event: &PersistedEvent,
    ) -> RuntimeHostResult<bool> {
        let (ledger, on_demand) = match self {
            Self::Fatal(ledger) => (ledger, None),
            Self::OnDemand(ledger, location) => (ledger, Some(location)),
            Self::Skipped => return Ok(false),
        };
        late_settlement_refusal(
            ledger,
            data,
            event.links().task_id(),
            event.links().run_id(),
            event.sequence(),
        )
        .map(|refusal| refusal.is_some())
        .map_err(|error| match on_demand {
            Some(location) => crate::host::tolerant_ledger_read_error(&error, location, || {
                fatal(HostCode::PolicyRecoveryFailed, location)
            }),
            None => fatal(
                HostCode::PolicyRecoveryFailed,
                ContractLocation::RecoverPolicyExecution,
            ),
        })
    }
}

/// One dispatch event applied to `journal` with the checks recovery runs (R1 to R11), and
/// its admission or execution to `control` when it lies after `control_after`. With
/// `applied_skips` an event the journal already holds is not applied to it again. UNSET-2
/// (register §1.296): whether an interrupted settlement is late is read as `reads` says, once
/// where its record is applied to the journal or to `control` ([`late_settlement_refusal`]).
fn apply_dispatch_event(
    store: &CatalogStore,
    reads: LateReads<'_>,
    journal: &mut DispatchJournal,
    control: &mut PolicyControlState,
    control_after: u64,
    applied_skips: bool,
    event: &PersistedEvent,
) -> RuntimeHostResult<()> {
    let EventPayload::Policy(payload) = event.payload() else {
        return Ok(());
    };
    let counts = event.sequence() > control_after;
    match payload {
        PolicyPayload::DispatchIntent(payload) => {
            if applied_skips
                && journal
                    .seen
                    .get(payload.decision_id())
                    .is_some_and(|seen| seen.intent_sequence == event.sequence())
            {
                return Ok(());
            }
            let (decision_id, record) = seen_intent_of(store, event, payload)?;
            insert_seen_intent(
                &mut journal.seen,
                &mut journal.order,
                decision_id,
                record,
                event.sequence(),
            )?;
        }
        PolicyPayload::DispatchAdmitted(payload) => {
            let applied = applied_skips
                && journal
                    .seen
                    .get(payload.decision_id())
                    .is_some_and(|seen| seen.admitted_sequence == Some(event.sequence()));
            if !applied {
                let admission = payload.admission().cloned().ok_or_else(|| {
                    fatal(
                        HostCode::PolicyDispatchAdmissionMissing,
                        HostLocation::RecoverPolicyDispatches,
                    )
                })?;
                let dispatch = transition_dispatch(
                    &mut journal.seen,
                    payload,
                    DispatchLifecycle::Intent,
                    DispatchLifecycle::Admitted,
                    event.sequence(),
                )?;
                dispatch.admission = Some(admission);
            }
            if counts {
                let dispatch = journal.seen.get(payload.decision_id()).ok_or_else(|| {
                    fatal(
                        HostCode::PolicyDispatchIntentMissing,
                        HostLocation::RecoverPolicyDispatches,
                    )
                })?;
                let admission = dispatch.admission.as_ref().ok_or_else(|| {
                    fatal(
                        HostCode::PolicyDispatchAdmissionMissing,
                        HostLocation::RecoverPolicyDispatches,
                    )
                })?;
                let catalog = store.load_generation(&dispatch.data.catalog_hash)?;
                let intent = control_intent(
                    &dispatch.data,
                    dispatch.expected_duration_ms,
                    &catalog.compiled,
                    admission,
                )?;
                control.commit_admission(
                    &catalog.compiled,
                    &intent,
                    admission,
                    dispatch.data.reasons.iter().any(|reason| {
                        reason
                            .0
                            .is(actingcommand_policy::PolicyCode::FailureRetryImmediate)
                    }),
                )?;
            }
        }
        PolicyPayload::DispatchRejected(payload) => {
            let applied = applied_skips
                && journal
                    .seen
                    .get(payload.decision_id())
                    .is_some_and(|seen| seen.rejected_sequence == Some(event.sequence()));
            if !applied {
                transition_dispatch(
                    &mut journal.seen,
                    payload,
                    DispatchLifecycle::Intent,
                    DispatchLifecycle::Rejected,
                    event.sequence(),
                )?;
            }
            // RR-1 (register §1.221): a refused immediate rerun ended its round, as the live
            // admission ended it ([`PolicyHost::apply_admission_events`]).
            if counts {
                withdraw_refused_immediate_retry(store, control, payload)?;
            }
        }
        PolicyPayload::DispatchCompleted(payload) => {
            if applied_skips
                && journal
                    .seen
                    .get(payload.decision_id())
                    .is_some_and(|seen| seen.completed_sequence == Some(event.sequence()))
            {
                return Ok(());
            }
            // Workflow #422 LN-4 (coordinator ruling 2): the pair's failure count through it.
            let failures = journal
                .seen
                .get(payload.decision_id())
                .map_or(0, |dispatch| {
                    failures_through(&journal.seen, payload.decision_id(), dispatch)
                });
            let dispatch = transition_dispatch(
                &mut journal.seen,
                payload,
                DispatchLifecycle::Admitted,
                DispatchLifecycle::Completed,
                event.sequence(),
            )?;
            if dispatch.execution.is_none() || payload.admission() != dispatch.admission.as_ref() {
                return Err(fatal(
                    HostCode::PolicyDispatchCompletionIncomplete,
                    HostLocation::RecoverPolicyDispatches,
                ));
            }
            let execution = dispatch.execution.as_ref().ok_or_else(|| {
                fatal(
                    HostCode::PolicyExecutionOutcomeMissing,
                    HostLocation::RecoverPolicyDispatches,
                )
            })?;
            let catalog = store.load_generation(&dispatch.data.catalog_hash)?;
            let referenced_outcome_keys = catalog
                .compiled()
                .referenced_outcome_keys(&dispatch.data.task_id);
            dispatch.completed_run = if referenced_outcome_keys.is_empty() {
                None
            } else {
                Some(completed_policy_run_identity(
                    event,
                    &dispatch.data,
                    execution,
                    referenced_outcome_keys,
                )?)
            };
            dispatch.run_id = event.links().run_id().copied();
            dispatch.failures = Some(failures);
        }
        PolicyPayload::ExecutionRecorded(payload) => {
            let data = execution_event_data(payload);
            let dispatch = journal.seen.get_mut(payload.decision_id()).ok_or_else(|| {
                fatal(
                    HostCode::PolicyDispatchIntentMissing,
                    ContractLocation::RecoverPolicyExecution,
                )
            })?;
            let applied = applied_skips && dispatch.execution.as_ref() == Some(&data);
            if !applied
                && (dispatch.lifecycle != DispatchLifecycle::Admitted
                    || dispatch.execution.is_some())
            {
                return Err(fatal(
                    HostCode::PolicyExecutionLifecycleInvalid,
                    ContractLocation::RecoverPolicyExecution,
                ));
            }
            // UNSET-2 (register §1.296): a late interrupted settlement replays as it was
            // committed: it leaves the decision memory as it was and keeps its pair's failure
            // count. A record the journal holds already keeps what was read when it was applied.
            let late = if counts || !applied {
                reads.settled_late(&data, event)?
            } else {
                dispatch.settled_late
            };
            if counts {
                let admission = dispatch.admission.as_ref().ok_or_else(|| {
                    fatal(
                        HostCode::PolicyDispatchAdmissionMissing,
                        ContractLocation::RecoverPolicyExecution,
                    )
                })?;
                let catalog = store.load_generation(&dispatch.data.catalog_hash)?;
                let intent = control_intent(
                    &dispatch.data,
                    dispatch.expected_duration_ms,
                    &catalog.compiled,
                    admission,
                )?;
                // #385 P-k (register P6): a record settled on its budget time replays on it.
                control.commit_paced_execution(
                    &catalog.compiled,
                    &intent,
                    admission,
                    &data,
                    payload.budget_elapsed_ms(),
                    late,
                )?;
            }
            if !applied {
                dispatch.execution = Some(data);
                dispatch.settled_late = late;
            }
        }
        // The query reads the dispatch and execution types only; the value records of
        // the decision memory, the fact-refresh transitions (register L7, L14, D1) and the
        // not-run history (Workflow 114-A, §1.236) are never replayed here.
        PolicyPayload::PlanningSignalObserved(_)
        | PolicyPayload::ControlStateRecorded(_)
        | PolicyPayload::ActivityStateRecorded(_)
        | PolicyPayload::FactRefreshTransition(_)
        | PolicyPayload::NotRunChanged(_) => {
            return Err(fatal(
                SharedCode::PolicyRecoveryQueryMismatch,
                HostLocation::RecoverPolicyDispatches,
            ));
        }
    }
    Ok(())
}

impl DetectionQuotaState {
    /// The usage of the window, from the cache, else from the store, counted in `store_reads`,
    /// and cached either way. #503 CYC-1 (register §1.526, ruling 2): a window the store holds no
    /// usage for is cached with none (what every reader of the cache takes a window it does not
    /// hold for), so it is not asked of the store again; this host's next record of usage for it
    /// replaces that (`commit_signal`, `stage_planning_signal`), and no one else records usage.
    fn ensure_loaded(
        &mut self,
        store: &CatalogStore,
        instance_id: &str,
        window_id: &str,
        store_reads: &mut u64,
    ) -> RuntimeHostResult<DetectionQuotaUsage> {
        let key = (instance_id.to_owned(), window_id.to_owned());
        if let Some(usage) = self.windows.get(&key).copied() {
            self.touch(&key);
            return Ok(usage);
        }
        *store_reads = store_reads.saturating_add(1);
        let usage = store
            .load_detection_quota(instance_id, window_id)?
            .map(|(_, usage)| usage)
            .unwrap_or_default();
        self.cache_usage(key, usage)?;
        Ok(usage)
    }

    /// #503 CYC-1: the window in this staged copy of `state`: as it holds it (a reservation staged
    /// earlier in the same preview), else as `state` holds it or reads it
    /// ([`Self::ensure_loaded`]), so what the store answered stays known after the copy is dropped.
    fn ensure_staged(
        &mut self,
        state: &mut Self,
        store: &CatalogStore,
        instance_id: &str,
        window_id: &str,
        store_reads: &mut u64,
    ) -> RuntimeHostResult<()> {
        let key = (instance_id.to_owned(), window_id.to_owned());
        if self.windows.contains_key(&key) {
            self.touch(&key);
            return Ok(());
        }
        let usage = state.ensure_loaded(store, instance_id, window_id, store_reads)?;
        self.cache_usage(key, usage)
    }

    fn preview(
        &mut self,
        profile: &ActivityProfile,
        catalog_hash: &str,
        instance_id: &str,
        now_unix_ms: u64,
    ) -> RuntimeHostResult<(PolicyPlanningSignalKind, PolicyDetectionBudgetRecord)> {
        let (_, window_id) = active_activity_window(profile, now_unix_ms)?;
        let key = (instance_id.to_owned(), window_id.clone());
        let usage = self.windows.get(&key).copied().unwrap_or_default();
        if self.windows.contains_key(&key) {
            self.touch(&key);
        }
        let next_dispatch = usage.dispatch_used.checked_add(1).ok_or_else(|| {
            fatal(
                HostCode::PolicyDetectionBudgetOverflow,
                HostLocation::ReservePolicyDetectionBudget,
            )
        })?;
        let next_runtime = usage
            .runtime_reserved_ms
            .checked_add(profile.detection_budget.expected_duration_ms)
            .ok_or_else(|| {
                fatal(
                    HostCode::PolicyDetectionBudgetOverflow,
                    HostLocation::ReservePolicyDetectionBudget,
                )
            })?;
        let exhausted = next_dispatch > profile.detection_budget.window_dispatch_limit
            || next_runtime > profile.detection_budget.window_runtime_ms;
        Ok((
            if exhausted {
                PolicyPlanningSignalKind::DetectionQuotaExhausted
            } else {
                PolicyPlanningSignalKind::DetectionReserved
            },
            PolicyDetectionBudgetRecord {
                catalog_hash: catalog_hash.to_owned(),
                profile_id: profile.id.clone(),
                window_id,
                dispatch_used: if exhausted {
                    usage.dispatch_used
                } else {
                    next_dispatch
                },
                dispatch_limit: profile.detection_budget.window_dispatch_limit,
                runtime_reserved_ms: if exhausted {
                    usage.runtime_reserved_ms
                } else {
                    next_runtime
                },
                runtime_limit_ms: profile.detection_budget.window_runtime_ms,
                reservation_ms: profile.detection_budget.expected_duration_ms,
            },
        ))
    }

    fn commit_signal(&mut self, data: &PolicyPlanningSignalEventData) -> RuntimeHostResult<()> {
        let detection_kind = matches!(
            data.kind,
            PolicyPlanningSignalKind::DetectionReserved
                | PolicyPlanningSignalKind::DetectionQuotaExhausted
        );
        if !detection_kind {
            return if data.detection_budget.is_none() {
                Ok(())
            } else {
                Err(fatal(
                    SharedCode::PolicyDetectionBudgetUnexpected,
                    HostLocation::CommitPolicyDetectionBudget,
                ))
            };
        }
        let budget = data.detection_budget.as_ref().ok_or_else(|| {
            fatal(
                SharedCode::PolicyDetectionBudgetMissing,
                HostLocation::CommitPolicyDetectionBudget,
            )
        })?;
        let key = (data.instance_id.clone(), budget.window_id.clone());
        let current = self.windows.get(&key).copied().unwrap_or_default();
        if self.windows.contains_key(&key) {
            self.touch(&key);
        }
        match data.kind {
            PolicyPlanningSignalKind::DetectionReserved => {
                let expected_dispatch = current.dispatch_used.checked_add(1).ok_or_else(|| {
                    fatal(
                        HostCode::PolicyDetectionBudgetOverflow,
                        HostLocation::CommitPolicyDetectionBudget,
                    )
                })?;
                let expected_runtime = current
                    .runtime_reserved_ms
                    .checked_add(budget.reservation_ms)
                    .ok_or_else(|| {
                        fatal(
                            HostCode::PolicyDetectionBudgetOverflow,
                            HostLocation::CommitPolicyDetectionBudget,
                        )
                    })?;
                if budget.dispatch_used != expected_dispatch
                    || budget.runtime_reserved_ms != expected_runtime
                    || budget.dispatch_used > budget.dispatch_limit
                    || budget.runtime_reserved_ms > budget.runtime_limit_ms
                {
                    return Err(fatal(
                        HostCode::PolicyDetectionBudgetReceiptMismatch,
                        HostLocation::CommitPolicyDetectionBudget,
                    ));
                }
                self.cache_usage(
                    key,
                    DetectionQuotaUsage {
                        dispatch_used: budget.dispatch_used,
                        runtime_reserved_ms: budget.runtime_reserved_ms,
                    },
                )?;
            }
            PolicyPlanningSignalKind::DetectionQuotaExhausted => {
                if budget.dispatch_used != current.dispatch_used
                    || budget.runtime_reserved_ms != current.runtime_reserved_ms
                    || budget.dispatch_used < budget.dispatch_limit
                        && budget
                            .runtime_reserved_ms
                            .checked_add(budget.reservation_ms)
                            .is_some_and(|next| next <= budget.runtime_limit_ms)
                {
                    return Err(fatal(
                        HostCode::PolicyDetectionBudgetReceiptMismatch,
                        HostLocation::CommitPolicyDetectionBudget,
                    ));
                }
            }
            _ => unreachable!("detection kind checked above"),
        }
        Ok(())
    }

    fn cache_usage(
        &mut self,
        key: (String, String),
        usage: DetectionQuotaUsage,
    ) -> RuntimeHostResult<()> {
        self.windows.insert(key.clone(), usage);
        self.touch(&key);
        while self.windows.len() > MAX_DETECTION_QUOTA_CACHE_WINDOWS {
            let oldest = self.recency.pop_front().ok_or_else(|| {
                fatal(
                    HostCode::PolicyDetectionQuotaCacheInvariant,
                    HostLocation::CachePolicyDetectionQuota,
                )
            })?;
            if self.windows.remove(&oldest).is_none() {
                return Err(fatal(
                    HostCode::PolicyDetectionQuotaCacheInvariant,
                    HostLocation::CachePolicyDetectionQuota,
                ));
            }
        }
        Ok(())
    }

    fn touch(&mut self, key: &(String, String)) {
        if let Some(position) = self.recency.iter().position(|candidate| candidate == key) {
            self.recency.remove(position);
        }
        self.recency.push_back(key.clone());
    }
}

/// The detection planning signals of `evaluation`: per suggestion of a decision on an instance
/// with no ordinary intent, a `planning_fact_unknown` reservation of the instance's detection
/// budget. #455 P2 fix round 1 (register §1.505): none for a key `left_out` covers for the
/// instance (a list a pool's reading is computed from, or a record list left out for its rows):
/// no probe reads it, so no allowance is taken and nothing is written for it.
///
/// #503 CYC-1 (register §1.526, ruling 2): with the number of its reads of the store. It asks the
/// store nothing the host already knows the answer to: a signal id this preview or the last one
/// asked about (`known`, replaced at the end with this preview's answers; an answer that named no
/// signal ends when the host records one of that id, `PolicyHost::note_planning_signal_recorded`),
/// and a quota window `state` holds, one with no usage among them (`ensure_loaded`). The signals it
/// returns, and their order, are what asking the store each time gives.
#[allow(clippy::too_many_arguments)]
fn preview_detection_planning_signals(
    store: &CatalogStore,
    state: &mut DetectionQuotaState,
    known: &mut BTreeMap<String, Option<PolicyPlanningSignalEventData>>,
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    left_out: &actingcommand_policy::LeftOutFacts,
    evaluation: &PolicyEvaluation,
    pending_dispatch_intents: &[DispatchIntent],
    now_unix_ms: u64,
) -> RuntimeHostResult<(Vec<PolicyPlanningSignalEventData>, u64)> {
    if now_unix_ms == 0 {
        return Err(fatal(
            HostCode::PolicyDetectionTimeInvalid,
            HostLocation::PlanPolicyDetection,
        ));
    }
    let ordinary_instances = pending_dispatch_intents
        .iter()
        .map(|intent| intent.instance_id.as_str())
        .collect::<BTreeSet<_>>();
    let mut staged = state.clone();
    let mut emitted_ids = BTreeSet::new();
    let mut signals = Vec::new();
    let mut answers = BTreeMap::new();
    let mut store_reads = 0_u64;
    for decision in &evaluation.decisions {
        let Some(instance_id) = decision.instance_id.as_deref() else {
            continue;
        };
        if decision.detection_suggestions.is_empty() || ordinary_instances.contains(instance_id) {
            continue;
        }
        let instance = facts
            .instances
            .iter()
            .find(|instance| instance.instance_id == instance_id)
            .ok_or_else(|| {
                fatal(
                    HostCode::PolicyDetectionInstanceMissing,
                    HostLocation::PlanPolicyDetection,
                )
            })?;
        let profile = matching_activity_profile(&catalog.catalog().activity.profiles, instance)
            .ok_or_else(|| {
                request(
                    HostCode::PolicyActivityProfileMissing,
                    HostLocation::PlanPolicyDetection,
                )
            })?;
        for suggestion in &decision.detection_suggestions {
            if left_out.covers(instance_id, &suggestion.fact_key) {
                continue;
            }
            let reservation_id = detection_signal_id(
                "reserved",
                &[
                    &facts.fact_snapshot_id,
                    catalog.catalog_hash(),
                    &decision.task_id,
                    instance_id,
                    &scope_identity(&suggestion.scope),
                    &suggestion.fact_key,
                    &suggestion.reason,
                ],
            );
            if detection_signal_answer(
                store,
                known,
                &mut answers,
                &mut store_reads,
                &reservation_id,
            )?
            .is_some()
                || emitted_ids.contains(&reservation_id)
            {
                continue;
            }
            let (_, window_id) = match active_activity_window(profile, now_unix_ms) {
                Ok(window) => window,
                Err(error)
                    if !error.is_fatal()
                        && error.code() == HostCode::PolicyActivityWindowClosed.as_str() =>
                {
                    continue;
                }
                Err(error) => return Err(error),
            };
            staged.ensure_staged(state, store, instance_id, &window_id, &mut store_reads)?;
            let (kind, budget) =
                match staged.preview(profile, catalog.catalog_hash(), instance_id, now_unix_ms) {
                    Ok(value) => value,
                    Err(error) if error.code() == HostCode::PolicyActivityWindowClosed.as_str() => {
                        continue;
                    }
                    Err(error) => return Err(error),
                };
            let signal_id = if kind == PolicyPlanningSignalKind::DetectionQuotaExhausted {
                detection_signal_id(
                    "exhausted",
                    &[
                        instance_id,
                        &budget.catalog_hash,
                        &profile.id,
                        &budget.window_id,
                    ],
                )
            } else {
                reservation_id
            };
            let existing =
                detection_signal_answer(store, known, &mut answers, &mut store_reads, &signal_id)?;
            if kind == PolicyPlanningSignalKind::DetectionQuotaExhausted
                && let Some(existing) = existing.as_ref()
            {
                if emitted_ids.insert(signal_id) {
                    signals.push(existing.clone());
                }
                continue;
            }
            if existing.is_some() || !emitted_ids.insert(signal_id.clone()) {
                continue;
            }
            let signal = PolicyPlanningSignalEventData {
                signal_id,
                instance_id: instance_id.to_owned(),
                task_id: Some(decision.task_id.clone()),
                kind,
                outcome: detection_outcome(suggestion)?,
                observed_at_unix_ms: now_unix_ms,
                detection_budget: Some(budget),
            };
            staged.commit_signal(&signal)?;
            signals.push(signal);
        }
    }
    *known = answers;
    Ok((signals, store_reads))
}

/// #503 CYC-1 (register §1.526, ruling 2): the planning-signal store's answer for `signal_id`, as
/// this preview had it (`answers`), else as the host knew it (`known`), else as the store gives it,
/// counted in `store_reads`; kept in `answers` either way.
fn detection_signal_answer(
    store: &CatalogStore,
    known: &BTreeMap<String, Option<PolicyPlanningSignalEventData>>,
    answers: &mut BTreeMap<String, Option<PolicyPlanningSignalEventData>>,
    store_reads: &mut u64,
    signal_id: &str,
) -> RuntimeHostResult<Option<PolicyPlanningSignalEventData>> {
    if let Some(answer) = answers.get(signal_id) {
        return Ok(answer.clone());
    }
    let answer = match known.get(signal_id) {
        Some(answer) => answer.clone(),
        None => {
            *store_reads = store_reads.saturating_add(1);
            store.load_planning_signal(signal_id)?.map(|(_, data)| data)
        }
    };
    answers.insert(signal_id.to_owned(), answer.clone());
    Ok(answer)
}

/// The outcome of a detection planning signal (Workflow #378 A2-P): `planning_fact_unknown`
/// with the suggestion's fact key and its reason as a token of the vocabulary `unknown_reason`.
/// A reason the vocabulary does not list is a broken invariant of the policy evaluator.
fn detection_outcome(suggestion: &DetectionSuggestion) -> RuntimeHostResult<Outcome> {
    let token = UNKNOWN_REASON_TOKENS
        .iter()
        .copied()
        .find(|token| *token == suggestion.reason)
        .ok_or_else(|| {
            fatal(
                HostCode::PolicyDetectionReasonUnknown,
                HostLocation::PlanPolicyDetection,
            )
        })?;
    Ok(Outcome::new(HostCode::PlanningFactUnknown)
        .fact_key(suggestion.fact_key.as_str())
        .unknown_reason(UnknownReasonToken(token)))
}

/// The tokens of the catalog vocabulary `unknown_reason`.
const UNKNOWN_REASON_TOKENS: [&str; 13] = [
    "fact_missing",
    "fact_expired",
    "fact_stale",
    "fact_low_confidence",
    "fact_not_scalar",
    // The vocabulary token shares the registered code's spelling.
    SharedCode::TypeMismatch.as_str(),
    "field_missing",
    "resource_observation_missing",
    "lookup_miss",
    "dependency_state_missing",
    "outcome_missing",
    "outcome_expired",
    "resource_outcome_missing",
];

/// A token of the catalog vocabulary `unknown_reason`.
#[derive(Clone, Copy)]
struct UnknownReasonToken(&'static str);

impl VocabularyToken for UnknownReasonToken {
    const VOCABULARY: &'static str = "unknown_reason";

    fn token(self) -> &'static str {
        self.0
    }
}

fn matching_activity_profile<'a>(
    profiles: &'a [ActivityProfile],
    instance: &InstanceSnapshot,
) -> Option<&'a ActivityProfile> {
    profiles
        .iter()
        .filter(|profile| match &profile.scope {
            ScopeSelector::Instance { instance_id } => instance_id == &instance.instance_id,
            ScopeSelector::Server { server_id } => server_id == &instance.server_id,
            ScopeSelector::Game { game_id } => game_id == &instance.game_id,
        })
        .max_by(|left, right| {
            scope_specificity(&left.scope)
                .cmp(&scope_specificity(&right.scope))
                .then_with(|| right.id.cmp(&left.id))
        })
}

const fn scope_specificity(scope: &ScopeSelector) -> u8 {
    match scope {
        ScopeSelector::Instance { .. } => 3,
        ScopeSelector::Server { .. } => 2,
        ScopeSelector::Game { .. } => 1,
    }
}

fn scope_identity(scope: &ScopeSelector) -> String {
    match scope {
        ScopeSelector::Instance { instance_id } => format!("instance:{instance_id}"),
        ScopeSelector::Server { server_id } => format!("server:{server_id}"),
        ScopeSelector::Game { game_id } => format!("game:{game_id}"),
    }
}

fn detection_signal_id(kind: &str, components: &[&str]) -> String {
    let mut digest = Sha256::new();
    digest.update(kind.as_bytes());
    for component in components {
        digest.update([0]);
        digest.update(component.as_bytes());
    }
    format!("signal:detection:{kind}:{:x}", digest.finalize())
}

fn event_data(
    payload: &actingcommand_contract::PolicyDispatchPayload,
) -> RuntimeHostResult<PolicyDispatchEventData> {
    {
        let valid = payload
            .procedure_binding_digest()
            .strip_prefix("sha256:")
            .is_some_and(|value| {
                value.len() == 64
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
            });
        if !valid {
            return Err(fatal(
                HostCode::ProcedureBindingEventInvalid,
                HostLocation::RecoverPolicyDispatches,
            ));
        }
    }
    Ok(PolicyDispatchEventData {
        decision_id: payload.decision_id().to_owned(),
        task_id: payload.task_id().to_owned(),
        instance_id: payload.instance_id().to_owned(),
        operation_id: payload.operation_id().to_owned(),
        procedure_binding_digest: payload.procedure_binding_digest().to_owned(),
        reason_chain_id: payload.reason_chain_id().to_owned(),
        reasons: payload.reasons().to_vec(),
        catalog_hash: payload.catalog_hash().to_owned(),
        catalog_version: payload.catalog_version(),
        input_ledger_position: payload.input_ledger_position(),
        fact_snapshot_id: payload.fact_snapshot_id().to_owned(),
        approval_fact_ids: payload.approval_fact_ids().to_vec(),
        urgency_milli: payload.urgency_milli(),
    })
}

/// Workflow #463 V2 fix round 2 (`contracts/package-variables.md`, "The record"): the reasons of
/// `reason_chain` as a policy dispatch event records them, each in its recorded form
/// (`recorded_dispatch_parameters`: a `policy_dispatch_parameters` whose record would pass an
/// outcome record's bound carries, for a value whose text does not fit, its sha256 and length).
/// The one builder of both event data, the one written and the one a replay compares with it.
/// The chain itself is not changed: the run reads its values from it, whole.
pub(crate) fn recorded_reasons(reason_chain: &DecisionReasonChain) -> Vec<PolicyReasonRecord> {
    reason_chain
        .reasons
        .iter()
        .map(|reason| {
            PolicyReasonRecord(actingcommand_policy::recorded_dispatch_parameters(
                &reason.outcome,
            ))
        })
        .collect()
}

fn dispatch_event_data(
    intent: &DispatchIntent,
    reason_chain: &DecisionReasonChain,
) -> RuntimeHostResult<PolicyDispatchEventData> {
    let procedure_binding_digest = intent.procedure_binding_digest.clone().ok_or_else(|| {
        fatal(
            HostCode::ProcedureBindingDigestMissing,
            HostLocation::BuildPolicyDispatchEvent,
        )
    })?;
    Ok(PolicyDispatchEventData {
        decision_id: intent.decision_id.clone(),
        task_id: intent.task_id.clone(),
        instance_id: intent.instance_id.clone(),
        operation_id: intent.operation_id.clone(),
        procedure_binding_digest,
        reason_chain_id: reason_chain.id.clone(),
        reasons: recorded_reasons(reason_chain),
        catalog_hash: intent.catalog_hash.clone(),
        catalog_version: intent.catalog_version,
        input_ledger_position: intent.input_ledger_position,
        fact_snapshot_id: intent.fact_snapshot_id.clone(),
        approval_fact_ids: intent.approval_refs.clone(),
        urgency_milli: intent.prerequisites.urgency_milli,
    })
}

fn transition_dispatch<'a>(
    seen: &'a mut BTreeMap<String, SeenDispatch>,
    payload: &actingcommand_contract::PolicyDispatchPayload,
    expected: DispatchLifecycle,
    next: DispatchLifecycle,
    sequence: u64,
) -> RuntimeHostResult<&'a mut SeenDispatch> {
    let Some(intent) = seen.get_mut(payload.decision_id()) else {
        return Err(fatal(
            HostCode::PolicyDispatchIntentMissing,
            HostLocation::RecoverPolicyDispatches,
        ));
    };
    transition_record(intent, payload, expected, next, sequence)?;
    Ok(intent)
}

/// Moves one recorded dispatch from `expected` to `next` at `sequence` (R5); shared by
/// `recover_dispatches` and `apply_admission_events` (Workflow #191 U5-F1).
fn transition_record(
    intent: &mut SeenDispatch,
    payload: &actingcommand_contract::PolicyDispatchPayload,
    expected: DispatchLifecycle,
    next: DispatchLifecycle,
    sequence: u64,
) -> RuntimeHostResult<()> {
    if intent.data != event_data(payload)?
        || intent.lifecycle != expected
        || sequence <= intent.intent_sequence
    {
        return Err(fatal(
            HostCode::PolicyDispatchLifecycleInvalid,
            HostLocation::RecoverPolicyDispatches,
        ));
    }
    match next {
        DispatchLifecycle::Admitted => intent.admitted_sequence = Some(sequence),
        DispatchLifecycle::Rejected => intent.rejected_sequence = Some(sequence),
        DispatchLifecycle::Completed => intent.completed_sequence = Some(sequence),
        DispatchLifecycle::Intent => {
            return Err(fatal(
                HostCode::PolicyDispatchLifecycleInvalid,
                HostLocation::RecoverPolicyDispatches,
            ));
        }
    }
    intent.lifecycle = next;
    Ok(())
}

/// A new intent must name a decision and a sequence recovery has not seen (R3, R4).
fn check_seen_intent(
    seen: &BTreeMap<String, SeenDispatch>,
    order: &BTreeMap<u64, String>,
    decision_id: &str,
    sequence: u64,
) -> RuntimeHostResult<()> {
    if seen.contains_key(decision_id) {
        return Err(fatal(
            HostCode::PolicyDecisionIdentityConflict,
            HostLocation::RecoverPolicyDispatches,
        ));
    }
    if order.contains_key(&sequence) {
        return Err(fatal(
            HostCode::PolicyDispatchSequenceConflict,
            HostLocation::RecoverPolicyDispatches,
        ));
    }
    Ok(())
}

/// Records a new intent once R3 and R4 pass; shared by `recover_dispatches` and
/// `apply_admission_events` (Workflow #191 U5-F1).
fn insert_seen_intent(
    seen: &mut BTreeMap<String, SeenDispatch>,
    order: &mut BTreeMap<u64, String>,
    decision_id: String,
    record: SeenDispatch,
    sequence: u64,
) -> RuntimeHostResult<()> {
    check_seen_intent(seen, order, &decision_id, sequence)?;
    order.insert(sequence, decision_id.clone());
    seen.insert(decision_id, record);
    Ok(())
}

/// A completed dispatch with its completion event's sequence (Workflow #399).
/// `complete_dispatch` and `transition_record` set the lifecycle and the sequence together.
fn completion_of(dispatch: &SeenDispatch) -> Option<(u64, &SeenDispatch)> {
    match (dispatch.lifecycle, dispatch.completed_sequence) {
        (DispatchLifecycle::Completed, Some(sequence)) => Some((sequence, dispatch)),
        _ => None,
    }
}

fn completed_policy_run_identity(
    event: &PersistedEvent,
    data: &PolicyDispatchEventData,
    execution: &PolicyExecutionEventData,
    referenced_outcome_keys: BTreeSet<String>,
) -> RuntimeHostResult<CompletedPolicyRunIdentity> {
    let EventPayload::Policy(PolicyPayload::DispatchCompleted(payload)) = event.payload() else {
        return Err(fatal(
            HostCode::PolicyDispatchCompletionIncomplete,
            HostLocation::RecoverPolicyDispatches,
        ));
    };
    let admission = payload.admission().ok_or_else(|| {
        fatal(
            HostCode::PolicyDispatchAdmissionMissing,
            HostLocation::RecoverPolicyDispatches,
        )
    })?;
    let links = event.links();
    let (
        Some(instance_id),
        Some(admission_request_id),
        Some(correlation_id),
        Some(task_id),
        Some(run_id),
        Some(lease_id),
    ) = (
        links.instance_id(),
        links.request_id(),
        links.correlation_id(),
        links.task_id(),
        links.run_id(),
        links.lease_id(),
    )
    else {
        return Err(fatal(
            HostCode::PolicyRunIdentityMissing,
            HostLocation::RecoverPolicyDispatches,
        ));
    };
    Ok(CompletedPolicyRunIdentity {
        decision_id: data.decision_id.clone(),
        catalog_task_id: data.task_id.clone(),
        instance_alias: data.instance_id.clone(),
        instance_id: *instance_id,
        admission_request_id: *admission_request_id,
        correlation_id: *correlation_id,
        task_id: *task_id,
        run_id: *run_id,
        lease_id: *lease_id,
        execution_outcome: execution.outcome.clone(),
        completion_sequence: event.sequence(),
        activity_window_id: admission.activity.window_id.clone(),
        referenced_outcome_keys,
    })
}

/// Workflow #372 K5: each id a task of `catalog` declares it continues, with that task's id.
fn accounting_tasks(catalog: &CompiledCatalog) -> BTreeMap<&str, &str> {
    catalog
        .catalog()
        .tasks
        .tasks
        .iter()
        .flat_map(|task| {
            task.continues_from
                .iter()
                .flatten()
                .map(|continued| (continued.as_str(), task.id.as_str()))
        })
        .collect()
}

/// #477 LF-1, #455 RR3c and #455 RR3d (register §1.509, §1.543, §1.548;
/// `contracts/scheduling/README.md`, "Pool lines", "At each evaluation"): the handed runs of the
/// dispatch journal's `dispatches` at the ledger position `through`. Each dispatch admitted at or
/// before it, of a task `accounted` gives an id for (the task's own id in the active catalog, else
/// the one its `continues_from` gives), is noted from its recorded reasons in the order of their
/// admission ([`admission_order`]), so each pair's latest is noted last, with the instant its run
/// ended (its execution's observation, once completed at or before `through`), or none while it
/// has not. RR3d ruling 1: a dispatch whose run failed at its entry by `through`
/// ([`settled_at_entry`]) is passed over, before its pair's latest is chosen and in the sum of
/// what the runs were told; its pair's previous admitted dispatch then stands. Workflow #522
/// BOOK-B4b-4b (`contracts/scheduling/README.md`, "Pool lines", *A run its row covers*): once its run
/// ended, with which run it was, by the text a resource book's row names a run by, and with when it was
/// admitted, the time its pair's task snapshot names, so that a row the host marks may cover it. One of
/// which either is not known is noted without them: no row covers it.
fn handed_runs_of<'d, 'a>(
    dispatches: impl IntoIterator<Item = &'d SeenDispatch>,
    through: u64,
    accounted: impl Fn(&str) -> Option<&'a str>,
) -> actingcommand_policy::HandedRuns {
    let mut admitted = dispatches
        .into_iter()
        .filter_map(|dispatch| {
            let task_id = accounted(dispatch.data.task_id.as_str())?;
            let noted = dispatch
                .admitted_sequence
                .is_some_and(|sequence| sequence <= through)
                && !settled_at_entry(dispatch, through);
            noted.then_some((task_id, dispatch))
        })
        .collect::<Vec<_>>();
    admitted.sort_by_key(|(_, dispatch)| admission_order(dispatch));
    let mut handed = actingcommand_policy::HandedRuns::default();
    for (task_id, dispatch) in admitted {
        let ended_at_unix_ms = dispatch
            .completed_sequence
            .filter(|sequence| *sequence <= through)
            .and(dispatch.execution.as_ref())
            .map(|execution| execution.observed_at_unix_ms);
        let instance_id = dispatch.data.instance_id.as_str();
        let reasons = dispatch.data.reasons.iter().map(|reason| &reason.0);
        let run = ended_at_unix_ms.and(dispatch.run_id.as_ref());
        match (run, dispatch.admission.as_ref()) {
            (Some(run_id), Some(admission)) => handed.note_dispatch_at(
                task_id,
                instance_id,
                &crate::failure_identity::identifier_text(run_id),
                admission.activity.admitted_at_unix_ms,
                ended_at_unix_ms,
                reasons,
            ),
            _ => handed.note_dispatch(task_id, instance_id, ended_at_unix_ms, reasons),
        }
    }
    handed
}

/// #455 RR3d ruling 1 (register §1.548; `contracts/policy-suspension.md`, "A failure at the
/// entry"): whether `dispatch`'s run, completed at or before the ledger position `through`, failed
/// at its entry: its recorded execution is a failure its settlement settled as one its run met at
/// its entry, the mark ENTRY-A writes into the failure identity, read from the record alone
/// ([`crate::policy_control::entry_blocked`]). Its main package executed no step, so it consumed
/// and produced nothing. Every other end (a success, any other failure, a stop, an interrupted
/// settlement) may have done some turns, and nothing the host holds says how many.
fn settled_at_entry(dispatch: &SeenDispatch, through: u64) -> bool {
    dispatch
        .completed_sequence
        .is_some_and(|sequence| sequence <= through)
        && dispatch.execution.as_ref().is_some_and(|execution| {
            matches!(
                &execution.outcome,
                PolicyExecutionOutcome::Failed { failure }
                    if crate::policy_control::entry_blocked(failure)
            )
        })
}

/// The terminal state a completed dispatch's execution shows in its pair's task snapshot, or
/// `None` while it is hidden. Workflow #386 SR-2b-2 (`policy-suspension.md`, "Settlement"):
/// while the rerun a condition termination owes is owed (its window has not ended by the
/// evaluation instant, or no instant is given), its terminal and completed window are hidden, so
/// no `dependency_completed(head, *)` of a chain becomes true; once expired the failure shows
/// again. Workflow #429 R-6b (register §1.314 R6B-6): a stopped run shows `cancelled`, the
/// evaluator's existing word.
fn snapshot_terminal(
    execution: &PolicyExecutionEventData,
    eligibility_as_of_unix_ms: Option<u64>,
) -> Option<TaskTerminalState> {
    let owed = match &execution.outcome {
        PolicyExecutionOutcome::Failed { failure } => failure.condition.is_some_and(|condition| {
            eligibility_as_of_unix_ms.is_none_or(|now| now < condition.expires_at_unix_ms)
        }),
        PolicyExecutionOutcome::Succeeded { .. } | PolicyExecutionOutcome::Stopped { .. } => false,
    };
    if owed {
        return None;
    }
    Some(match execution.outcome {
        PolicyExecutionOutcome::Succeeded { .. } => TaskTerminalState::Succeeded,
        PolicyExecutionOutcome::Failed { .. } => TaskTerminalState::Failed,
        PolicyExecutionOutcome::Stopped { .. } => TaskTerminalState::Cancelled,
    })
}

/// #477 CK-2 (register §1.516; `contracts/scheduling/README.md`, "Clock Sources"): whether a
/// settled dispatch's `outcome` left the clock occurrence it answered owed. Only a failure of a
/// task that is not sensitive does, and one whose run did not report its success
/// (`reported_success`: a run over its runtime budget that did its work): its dispatch settled as
/// interrupted, whether its run had started or not ([`settled_as_interrupted`]), or its failure
/// paused the pair, whatever the failure's class (a screen the package never recorded, a streak
/// at `escalation_threshold`, retries used up under `on_failure` `pause`): a package update lifts
/// such a pause, and the task then runs on that occurrence. Every other settlement served it, as
/// before: a success, a stop, a run a condition ended, a failure scheduled for a retry or
/// continued, and a sensitive task's failure.
fn leaves_clock_owed(outcome: &PolicyExecutionOutcome) -> bool {
    matches!(
        outcome,
        PolicyExecutionOutcome::Failed { failure }
            if !failure.sensitive
                && !failure.reported_success
                && (failure.disposition == PolicyFailureDisposition::PausedTask
                    || settled_as_interrupted(outcome))
    )
}

/// #477 CK-2 (the review's ruling; register §1.516): whether an evaluation at `as_of` is still in
/// the activity day `admission` was counted in: the activity window of its profile open at
/// `as_of` belongs to that local day, or none is open (the day's next window, or the next day's
/// first, has not opened). Without an instant (a projection bound to a ledger position alone) it
/// is, as a hidden condition terminal is ([`snapshot_terminal`]); a profile the active catalog no
/// longer holds has no day, and an occurrence is then served as before.
fn in_admission_day(
    catalog: &CompiledCatalog,
    admission: &PolicyAdmissionRecord,
    as_of: Option<u64>,
) -> RuntimeHostResult<bool> {
    let Some(now) = as_of else {
        return Ok(true);
    };
    let Some(profile) = catalog
        .catalog()
        .activity
        .profiles
        .iter()
        .find(|profile| profile.id == admission.activity.profile_id)
    else {
        return Ok(false);
    };
    let window = activity_window_at(profile, now).map_err(|_| {
        fatal(
            HostCode::PolicyActivityDayOverflow,
            HostLocation::ProjectPolicyTaskState,
        )
    })?;
    Ok(window.is_none_or(|open| open.local_day == admission.activity.local_day))
}

/// #477 CK-2: whether `dispatch` settled through `ledger_position` and its settlement left the
/// clock occurrence it answered owed ([`leaves_clock_owed`]); a dispatch not settled yet serves it,
/// as before.
fn clock_owed_through(dispatch: &SeenDispatch, ledger_position: u64) -> bool {
    dispatch
        .completed_sequence
        .is_some_and(|sequence| sequence <= ledger_position)
        && dispatch
            .execution
            .as_ref()
            .is_some_and(|execution| leaves_clock_owed(&execution.outcome))
}

/// Folds the executed runs among `runs`, in admission order per (task, instance) pair, into
/// each pair's latest settlement (Workflow #308 slice 5b).
fn fold_settlements<'a>(
    runs: impl Iterator<Item = &'a SeenDispatch>,
) -> RuntimeHostResult<BTreeMap<(String, String), PolicySettlement>> {
    fold_settlements_by(runs, &BTreeMap::new())
}

/// `fold_settlements` with each run of an id in `accounting` (a continued id, with the task
/// that continues it) folded as a run of that task (Workflow #372 K5).
///
/// Workflow #422 LN-4 (coordinator ruling 2, 10-26): no fold over all runs. Each key's latest
/// executed run in admission order settles it; its failure streak is the failure count its
/// completion keeps for its own (task, instance) pair, or for an executed run not completed
/// yet, 0 after a success and otherwise one more than the key's latest completed run among
/// `runs`.
///
/// Workflow #429 R-6b (register §1.314 R6B-6; `contracts/runtime-fact-store.md`, the settlement
/// facts): a stopped run is no settlement. The key's latest success or failure settles it, with
/// the failure count that run keeps; a stopped run stays among the completed runs, whose count it
/// carries on unchanged ([`failures_through`]).
fn fold_settlements_by<'a>(
    runs: impl Iterator<Item = &'a SeenDispatch>,
    accounting: &BTreeMap<&str, &str>,
) -> RuntimeHostResult<BTreeMap<(String, String), PolicySettlement>> {
    let mut latest = BTreeMap::<(String, String), &SeenDispatch>::new();
    let mut completed = BTreeMap::<(String, String), &SeenDispatch>::new();
    for dispatch in runs {
        if dispatch.execution.is_none() {
            continue;
        }
        let task_id = accounting
            .get(dispatch.data.task_id.as_str())
            .copied()
            .unwrap_or(dispatch.data.task_id.as_str());
        let key = (task_id.to_owned(), dispatch.data.instance_id.clone());
        let order = (dispatch.admitted_sequence, dispatch.intent_sequence);
        if !is_stopped(dispatch)
            && latest
                .get(&key)
                .is_none_or(|current| (current.admitted_sequence, current.intent_sequence) < order)
        {
            latest.insert(key.clone(), dispatch);
        }
        if dispatch.completed_sequence.is_some()
            && completed
                .get(&key)
                .is_none_or(|current| (current.admitted_sequence, current.intent_sequence) < order)
        {
            completed.insert(key, dispatch);
        }
    }
    let mut settlements = BTreeMap::new();
    for (key, dispatch) in latest {
        let execution = dispatch.execution.as_ref().ok_or_else(|| {
            fatal(
                HostCode::PolicyExecutionOutcomeMissing,
                HostLocation::ProjectPolicySettlement,
            )
        })?;
        let admission = dispatch.admission.as_ref().ok_or_else(|| {
            fatal(
                HostCode::PolicyDispatchAdmissionMissing,
                HostLocation::ProjectPolicySettlement,
            )
        })?;
        let (succeeded, duration_ms) = match &execution.outcome {
            PolicyExecutionOutcome::Succeeded { runtime_ms } => (true, *runtime_ms),
            // The failure's duration is its settlement time minus its admission time.
            PolicyExecutionOutcome::Failed { .. } => (
                false,
                execution
                    .observed_at_unix_ms
                    .saturating_sub(admission.activity.admitted_at_unix_ms),
            ),
            // Never a key's latest (above): a cut-short run is no settlement.
            PolicyExecutionOutcome::Stopped { .. } => continue,
        };
        let failure_streak = match (succeeded, dispatch.completed_sequence) {
            (true, _) => 0,
            (false, Some(_)) => dispatch.failures.ok_or_else(|| {
                fatal(
                    HostCode::PolicyDispatchCompletionIncomplete,
                    HostLocation::ProjectPolicySettlement,
                )
            })?,
            (false, None) => {
                let previous = completed
                    .get(&key)
                    .and_then(|run| run.failures)
                    .unwrap_or(0);
                // UNSET-2 (register §1.296, ruling L2): a late settlement is not a failure of
                // its pair (`failures_through`); MAINT-HOLD: nor a run a maintenance page ended.
                if dispatch.settled_late || settled_by_maintenance(dispatch) {
                    previous
                } else {
                    previous.saturating_add(1)
                }
            }
        };
        settlements.insert(
            key.clone(),
            PolicySettlement {
                catalog_task_id: key.0,
                instance_alias: dispatch.data.instance_id.clone(),
                duration_ms,
                succeeded,
                failure_streak,
                completed_at_unix_ms: execution.observed_at_unix_ms,
            },
        );
    }
    Ok(settlements)
}

fn execution_event_data(
    payload: &actingcommand_contract::PolicyExecutionPayload,
) -> PolicyExecutionEventData {
    PolicyExecutionEventData {
        decision_id: payload.decision_id().to_owned(),
        task_id: payload.task_id().to_owned(),
        instance_id: payload.instance_id().to_owned(),
        observed_at_unix_ms: payload.observed_at_unix_ms(),
        outcome: payload.policy_result().clone(),
    }
}

/// The dispatch intent recovery and replay settle a recorded dispatch under: its record's
/// identity with its pinned catalog's task spec. SCH-M ED-2 (coordinator ruling 10-24 14:1x): its
/// duration is the one its intent record carries (`recorded_duration_ms`), else the spec's
/// declared one, so a dispatch that reserved its expected duration E replays its receipt.
fn control_intent(
    data: &PolicyDispatchEventData,
    recorded_duration_ms: Option<u64>,
    catalog: &CompiledCatalog,
    admission: &PolicyAdmissionRecord,
) -> RuntimeHostResult<DispatchIntent> {
    // Workflow #384 D2-S4: a fact refresh dispatch runs under the Runtime-owned spec.
    let task = catalog.dispatch_task(&data.task_id).ok_or_else(|| {
        fatal(
            HostCode::PolicyTaskMissing,
            HostLocation::RecoverPolicyControl,
        )
    })?;
    Ok(DispatchIntent {
        decision_id: data.decision_id.clone(),
        task_id: data.task_id.clone(),
        instance_id: data.instance_id.clone(),
        operation_id: data.operation_id.clone(),
        procedure_ref: task.procedure_ref.clone(),
        procedure_binding_digest: Some(data.procedure_binding_digest.clone()),
        catalog_hash: data.catalog_hash.clone(),
        catalog_version: data.catalog_version,
        input_ledger_position: data.input_ledger_position,
        fact_snapshot_id: data.fact_snapshot_id.clone(),
        approval_refs: data.approval_fact_ids.clone(),
        reason_chain_id: data.reason_chain_id.clone(),
        expected_duration_ms: recorded_duration_ms.unwrap_or(task.expected_duration_ms),
        yield_points: task.yield_points.clone(),
        load_profile: task.load_profile.clone(),
        prerequisites: DispatchPrerequisites {
            fencing_required: true,
            evaluated_at_unix_ms: admission.activity.admitted_at_unix_ms,
            facts_fresh_until_unix_ms: None,
            activity_profile_id: admission.activity.profile_id.clone(),
            daily_limit: task.daily_limit(),
            window_iteration_limit: task.window_iteration_limit(),
            max_runtime_ms: task.max_runtime_ms(),
            urgency_milli: data.urgency_milli,
        },
    })
}

fn execution_input_matches(outcome: &PolicyExecutionOutcome, input: &PolicyExecutionInput) -> bool {
    match (outcome, input) {
        (PolicyExecutionOutcome::Succeeded { .. }, PolicyExecutionInput::Succeeded) => true,
        (PolicyExecutionOutcome::Failed { failure }, PolicyExecutionInput::Succeeded) => {
            failure.reported_success
        }
        (PolicyExecutionOutcome::Failed { failure }, PolicyExecutionInput::Failed { .. }) => {
            !failure.reported_success && input.names_failure(failure)
        }
        // Workflow #429 R-6b2: a stopped record is the stop of the same terminal code.
        (
            PolicyExecutionOutcome::Stopped {
                outcome: recorded, ..
            },
            PolicyExecutionInput::Stopped { outcome },
        ) => {
            actingcommand_contract::scheduled_failure_code_str(recorded)
                == actingcommand_contract::scheduled_failure_code_str(outcome)
        }
        _ => false,
    }
}

struct CatalogStore {
    root: PathBuf,
    generations: PathBuf,
    legacy_active_pointer: PathBuf,
    state: Arc<RuntimeStateStore>,
    memo: Mutex<CatalogMemo>,
    /// #503 CYC-2 (register §1.528, ruling 1): what the waits for `memo` and the reads of a
    /// generation's files took since the store was opened, for the line of a cycle.
    costs: CatalogCostCounters,
}

/// #503 CYC-2: [`CatalogCosts`] as the store counts them.
#[derive(Default)]
struct CatalogCostCounters {
    memo_wait_micros: AtomicU64,
    read_micros: AtomicU64,
}

/// Bounded least-recently-used memo of verified, compiled generations keyed by
/// catalog hash. A generation directory is immutable once published, so the
/// hash alone identifies its verified content.
struct CatalogMemo {
    // Least recently used first, most recently used last.
    entries: Vec<(String, Arc<LoadedCatalog>)>,
    /// ROUT-L RL-1b: how many generations the memo keeps: `standard_packs.cached_generations`
    /// plus the active one, once the scheduler workbench sets it.
    capacity: usize,
}

impl Default for CatalogMemo {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            capacity: MAX_CATALOG_MEMO_GENERATIONS,
        }
    }
}

impl CatalogMemo {
    /// ROUT-L RL-1b: keeps at most `capacity` generations from now on, dropping the least
    /// recently used ones beyond it.
    fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity.max(1);
        while self.entries.len() > self.capacity {
            self.entries.remove(0);
        }
    }

    fn get(&mut self, hash: &str) -> Option<Arc<LoadedCatalog>> {
        let position = self.entries.iter().position(|(key, _)| key == hash)?;
        let entry = self.entries.remove(position);
        let loaded = Arc::clone(&entry.1);
        self.entries.push(entry);
        Some(loaded)
    }

    fn insert(&mut self, hash: String, loaded: Arc<LoadedCatalog>) {
        if let Some(position) = self.entries.iter().position(|(key, _)| *key == hash) {
            self.entries.remove(position);
        }
        while self.entries.len() >= self.capacity {
            self.entries.remove(0);
        }
        self.entries.push((hash, loaded));
    }
}

/// Workflow #453 S5b fix round 1: the catalog store below `state_root`, by the contract crate's
/// [`actingcommand_contract::CATALOG_STORE_PATH`], the layout the rescue module's check after a
/// placement reads a composed generation's record by.
fn catalog_store_root(state_root: &Path) -> PathBuf {
    actingcommand_contract::CATALOG_STORE_PATH
        .iter()
        .fold(state_root.to_path_buf(), |path, part| path.join(part))
}

impl CatalogStore {
    fn open(state_root: &Path, state: Arc<RuntimeStateStore>) -> RuntimeHostResult<Self> {
        let root = catalog_store_root(state_root);
        let generations = root.join(GENERATIONS_DIR);
        fs::create_dir_all(&generations).map_err(|_| {
            fatal(
                HostCode::CatalogStateCreateFailed,
                HostLocation::OpenCatalogStore,
            )
        })?;
        let store = Self {
            legacy_active_pointer: root.join(ACTIVE_POINTER_FILE),
            root,
            generations,
            state,
            memo: Mutex::new(CatalogMemo::default()),
            costs: CatalogCostCounters::default(),
        };
        Ok(store)
    }

    /// Workflow #361 C3: the same store over an existing state root, read only: no directory
    /// is created and nothing is staged or migrated.
    fn open_read_only(state_root: &Path, state: Arc<RuntimeStateStore>) -> Self {
        let root = catalog_store_root(state_root);
        Self {
            legacy_active_pointer: root.join(ACTIVE_POINTER_FILE),
            generations: root.join(GENERATIONS_DIR),
            root,
            state,
            memo: Mutex::new(CatalogMemo::default()),
            costs: CatalogCostCounters::default(),
        }
    }

    fn stage(&self, sources: &CatalogSources) -> RuntimeHostResult<LoadedCatalog> {
        let compiled = compile_catalog(sources).map_err(|_| {
            request(
                HostCode::CatalogCompileFailed,
                HostLocation::StageCatalogGeneration,
            )
        })?;
        let generation = generation_from(&compiled, sources);
        let path = self.generation_path(&generation.catalog_hash)?;
        if path.exists() {
            return self
                .load_generation(&generation.catalog_hash)
                .map(|loaded| LoadedCatalog::clone(&loaded));
        }
        let temporary = self.generations.join(format!(
            ".tmp-{}-{}",
            std::process::id(),
            NEXT_TEMPORARY_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&temporary).map_err(|_| {
            fatal(
                HostCode::CatalogGenerationCreateFailed,
                HostLocation::StageCatalogGeneration,
            )
        })?;
        let result = (|| {
            write_new_file(&temporary.join("tasks.json"), &sources.tasks.bytes)?;
            write_new_file(&temporary.join("pools.json"), &sources.pools.bytes)?;
            write_new_file(&temporary.join("activity.json"), &sources.activity.bytes)?;
            write_new_file(&temporary.join("timeline.json"), &sources.timeline.bytes)?;
            // The optional fifth document (Workflow #308 slice 4a-2).
            if let Some(selection) = &sources.selection {
                write_new_file(&temporary.join("selection.json"), &selection.bytes)?;
            }
            let manifest = serde_json::to_vec_pretty(&generation).map_err(|_| {
                fatal(
                    HostCode::CatalogManifestEncodeFailed,
                    HostLocation::StageCatalogGeneration,
                )
            })?;
            write_new_file(&temporary.join("manifest.json"), &manifest)?;
            fs::rename(&temporary, &path).map_err(|_| {
                fatal(
                    HostCode::CatalogGenerationPublishFailed,
                    HostLocation::StageCatalogGeneration,
                )
            })?;
            Ok(())
        })();
        if let Err(error) = result {
            remove_directory_if_exists(&temporary)?;
            return Err(error);
        }
        self.load_generation(&generation.catalog_hash)
            .map(|loaded| LoadedCatalog::clone(&loaded))
    }

    /// ROUT-L RL-1b: [`PolicyHost::stage_composed`]. A generation directory already published
    /// under the composed hash is loaded as it is (it is immutable).
    fn stage_composed(
        &self,
        composition: &actingcommand_policy::StandardPackComposition,
        fragments: &BTreeMap<String, Vec<u8>>,
        catalogs: &BTreeMap<String, Vec<u8>>,
        record: &[u8],
    ) -> RuntimeHostResult<LoadedCatalog> {
        let sources = composition.sources();
        let generation = generation_from(composition.compiled(), sources);
        let path = self.generation_path(&generation.catalog_hash)?;
        if path.exists() {
            return self
                .load_generation(&generation.catalog_hash)
                .map(|loaded| LoadedCatalog::clone(&loaded));
        }
        let temporary = self.generations.join(format!(
            ".tmp-{}-{}",
            std::process::id(),
            NEXT_TEMPORARY_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&temporary).map_err(|_| {
            fatal(
                HostCode::CatalogGenerationCreateFailed,
                HostLocation::StageCatalogGeneration,
            )
        })?;
        let result = (|| {
            write_new_file(&temporary.join("tasks.json"), &sources.tasks.bytes)?;
            write_new_file(&temporary.join("pools.json"), &sources.pools.bytes)?;
            write_new_file(&temporary.join("activity.json"), &sources.activity.bytes)?;
            write_new_file(&temporary.join("timeline.json"), &sources.timeline.bytes)?;
            let fragments_dir = temporary.join(FRAGMENTS_DIR);
            fs::create_dir(&fragments_dir).map_err(|_| {
                fatal(
                    HostCode::CatalogGenerationCreateFailed,
                    HostLocation::StageCatalogGeneration,
                )
            })?;
            for (game, bytes) in fragments {
                write_new_file(&fragments_dir.join(format!("{game}.json")), bytes)?;
            }
            // Workflow #477 CV-2: the catalogs of switched files, only when there is one, so a
            // generation without one holds what it held before.
            if !catalogs.is_empty() {
                let catalogs_dir = temporary.join(FRAGMENT_CATALOGS_DIR);
                fs::create_dir(&catalogs_dir).map_err(|_| {
                    fatal(
                        HostCode::CatalogGenerationCreateFailed,
                        HostLocation::StageCatalogGeneration,
                    )
                })?;
                for (game, bytes) in catalogs {
                    write_new_file(&catalogs_dir.join(format!("{game}.json")), bytes)?;
                }
            }
            write_new_file(&temporary.join(COMPOSITION_RECORD_FILE), record)?;
            let manifest = serde_json::to_vec_pretty(&generation).map_err(|_| {
                fatal(
                    HostCode::CatalogManifestEncodeFailed,
                    HostLocation::StageCatalogGeneration,
                )
            })?;
            write_new_file(&temporary.join("manifest.json"), &manifest)?;
            fs::rename(&temporary, &path).map_err(|_| {
                fatal(
                    HostCode::CatalogGenerationPublishFailed,
                    HostLocation::StageCatalogGeneration,
                )
            })?;
            Ok(())
        })();
        if let Err(error) = result {
            remove_directory_if_exists(&temporary)?;
            return Err(error);
        }
        let hash = generation.catalog_hash.clone();
        let loaded = Arc::new(LoadedCatalog {
            generation,
            compiled: Arc::new(composition.compiled().clone()),
            sources: None,
        });
        self.memoise_generation(&hash, Arc::clone(&loaded))?;
        Ok(LoadedCatalog::clone(&loaded))
    }

    /// ROUT-L RL-1b: the file `relative` of the generation `hash`'s directory, `None` when the
    /// directory holds none.
    fn read_composed_file(&self, hash: &str, relative: &str) -> RuntimeHostResult<Option<Vec<u8>>> {
        let path = self.generation_path(hash)?.join(relative);
        if !path.is_file() {
            return Ok(None);
        }
        read_bounded(&path, actingcommand_policy::MAX_CATALOG_BYTES).map(Some)
    }

    fn set_memo_capacity(&self, capacity: usize) -> RuntimeHostResult<()> {
        self.memo
            .lock()
            .map_err(|_| {
                fatal(
                    HostCode::RuntimeStatePoisoned,
                    HostLocation::LoadCatalogGeneration,
                )
            })?
            .set_capacity(capacity);
        Ok(())
    }

    /// The generations the memo holds and their source bytes.
    #[cfg(test)]
    fn memo_residency(&self) -> RuntimeHostResult<(usize, usize)> {
        let memo = self.memo.lock().map_err(|_| {
            fatal(
                HostCode::RuntimeStatePoisoned,
                HostLocation::LoadCatalogGeneration,
            )
        })?;
        Ok((
            memo.entries.len(),
            memo.entries
                .iter()
                .map(|(_, loaded)| loaded.source_bytes())
                .sum(),
        ))
    }

    fn load_active(&self) -> RuntimeHostResult<Option<LoadedCatalog>> {
        let Some(document) = self
            .state
            .read_json_document(ACTIVE_POINTER_STATE_KEY)
            .map_err(|error| RuntimeHostError::state(&error))?
        else {
            return Ok(None);
        };
        if document.schema_version() != CATALOG_STATE_SCHEMA {
            return Err(fatal(
                HostCode::CatalogPointerVersionUnsupported,
                HostLocation::LoadActiveCatalog,
            ));
        }
        let pointer: CatalogPointer = serde_json::from_slice(document.payload()).map_err(|_| {
            fatal(
                HostCode::CatalogPointerInvalid,
                HostLocation::LoadActiveCatalog,
            )
        })?;
        if pointer.schema_version != CATALOG_STATE_SCHEMA {
            return Err(fatal(
                HostCode::CatalogPointerVersionUnsupported,
                HostLocation::LoadActiveCatalog,
            ));
        }
        let loaded = self.load_generation(&pointer.generation.catalog_hash)?;
        if loaded.generation != pointer.generation {
            return Err(fatal(
                HostCode::CatalogPointerGenerationMismatch,
                HostLocation::LoadActiveCatalog,
            ));
        }
        Ok(Some(LoadedCatalog::clone(&loaded)))
    }

    fn load_generation(&self, hash: &str) -> RuntimeHostResult<Arc<LoadedCatalog>> {
        if let Some(loaded) = self.memoised_generation(hash)? {
            return Ok(loaded);
        }
        // #503 CYC-2 (register §1.528, ruling 1): the read of the generation's files, timed for
        // the line of a cycle. Tests: the delay planned for a read is taken here.
        let reading = lap_instant();
        #[cfg(test)]
        delay_cycle_stretch_for_test(CycleStretch::CatalogRead);
        let generation = self.read_generation(hash);
        self.costs
            .read_micros
            .fetch_add(micros_since(reading), Ordering::Relaxed);
        let loaded = Arc::new(generation?);
        self.memoise_generation(hash, Arc::clone(&loaded))?;
        Ok(loaded)
    }

    /// #503 CYC-2 (register §1.528, ruling 1): the memo's lock, its wait timed for the line of a
    /// cycle. Tests: the delay planned for the wait is taken while it is waited for.
    fn lock_memo(&self) -> RuntimeHostResult<std::sync::MutexGuard<'_, CatalogMemo>> {
        let waiting = lap_instant();
        #[cfg(test)]
        delay_cycle_stretch_for_test(CycleStretch::CatalogMemoWait);
        let guard = self.memo.lock().map_err(|_| {
            fatal(
                HostCode::RuntimeStatePoisoned,
                HostLocation::LoadCatalogGeneration,
            )
        })?;
        self.costs
            .memo_wait_micros
            .fetch_add(micros_since(waiting), Ordering::Relaxed);
        Ok(guard)
    }

    /// #503 CYC-2: what the memo's waits and the generations' reads took so far.
    fn cost_totals(&self) -> CatalogCosts {
        CatalogCosts {
            memo_wait_micros: self.costs.memo_wait_micros.load(Ordering::Relaxed),
            read_micros: self.costs.read_micros.load(Ordering::Relaxed),
        }
    }

    fn memoised_generation(&self, hash: &str) -> RuntimeHostResult<Option<Arc<LoadedCatalog>>> {
        let loaded = self.lock_memo()?.get(hash);
        let Some(loaded) = loaded else {
            return Ok(None);
        };
        if loaded.generation.schema_version != CATALOG_STATE_SCHEMA
            || loaded.generation.catalog_hash != hash
        {
            return Err(fatal(
                HostCode::CatalogGenerationIdentityMismatch,
                HostLocation::LoadCatalogGeneration,
            ));
        }
        Ok(Some(loaded))
    }

    fn memoise_generation(&self, hash: &str, loaded: Arc<LoadedCatalog>) -> RuntimeHostResult<()> {
        self.lock_memo()?.insert(hash.to_owned(), loaded);
        Ok(())
    }

    fn read_generation(&self, hash: &str) -> RuntimeHostResult<LoadedCatalog> {
        let path = self.generation_path(hash)?;
        let manifest = read_bounded(&path.join("manifest.json"), MAX_MANIFEST_BYTES)?;
        let generation: CatalogGeneration = serde_json::from_slice(&manifest).map_err(|_| {
            fatal(
                HostCode::CatalogManifestInvalid,
                HostLocation::LoadCatalogGeneration,
            )
        })?;
        if generation.schema_version != CATALOG_STATE_SCHEMA || generation.catalog_hash != hash {
            return Err(fatal(
                HostCode::CatalogGenerationIdentityMismatch,
                HostLocation::LoadCatalogGeneration,
            ));
        }
        // A generation records its selection document only when it has one; its absence is
        // the four-document catalog, never a missing file.
        let selection = if generation
            .sources
            .iter()
            .any(|record| record.kind == "selection")
        {
            Some(self.load_source(
                &path,
                &generation,
                "selection",
                actingcommand_policy::MAX_DOCUMENT_BYTES,
            )?)
        } else {
            None
        };
        // ROUT-L RL-1b (model §3.2 step 4): a composed generation's documents are bounded by the
        // catalog bound, and its source bytes are not kept once it is compiled.
        let composed = generation.catalog_id == actingcommand_policy::STANDARD_PACKS_CATALOG_ID;
        let bound = if composed {
            actingcommand_policy::MAX_CATALOG_BYTES
        } else {
            actingcommand_policy::MAX_DOCUMENT_BYTES
        };
        let sources = CatalogSources {
            tasks: self.load_source(&path, &generation, "tasks", bound)?,
            pools: self.load_source(&path, &generation, "pools", bound)?,
            activity: self.load_source(&path, &generation, "activity", bound)?,
            timeline: self.load_source(&path, &generation, "timeline", bound)?,
            selection,
        };
        let compiled = if composed {
            actingcommand_policy::compile_composed_catalog(&sources)
        } else {
            compile_catalog(&sources)
        }
        .map_err(|_| {
            fatal(
                HostCode::CatalogGenerationInvalid,
                HostLocation::LoadCatalogGeneration,
            )
        })?;
        if compiled.catalog_hash() != generation.catalog_hash
            || compiled.summary().catalog_id != generation.catalog_id
            || compiled.summary().catalog_version != generation.catalog_version
        {
            return Err(fatal(
                HostCode::CatalogGenerationContentMismatch,
                HostLocation::LoadCatalogGeneration,
            ));
        }
        Ok(LoadedCatalog {
            generation,
            compiled: Arc::new(compiled),
            sources: (!composed).then(|| Arc::new(sources)),
        })
    }

    fn load_planning_signal(
        &self,
        signal_id: &str,
    ) -> RuntimeHostResult<Option<(u64, PolicyPlanningSignalEventData)>> {
        self.state
            .load_planning_signal(signal_id)
            .map_err(planning_state_error)
    }

    fn load_detection_quota(
        &self,
        instance_id: &str,
        window_id: &str,
    ) -> RuntimeHostResult<Option<(u64, DetectionQuotaUsage)>> {
        self.state
            .load_detection_quota(instance_id, window_id)
            .map_err(planning_state_error)
    }

    fn load_planning_checkpoint(&self) -> RuntimeHostResult<Option<u64>> {
        self.state
            .load_planning_checkpoint()
            .map_err(planning_state_error)
    }

    fn load_source(
        &self,
        path: &Path,
        generation: &CatalogGeneration,
        kind: &str,
        maximum_bytes: usize,
    ) -> RuntimeHostResult<CatalogDocumentSource> {
        let record = generation
            .sources
            .iter()
            .find(|record| record.kind == kind)
            .ok_or_else(|| {
                fatal(
                    HostCode::CatalogSourceMissing,
                    HostLocation::LoadCatalogGeneration,
                )
            })?;
        let bytes = read_bounded(&path.join(format!("{kind}.json")), maximum_bytes)?;
        if sha256(&bytes) != record.sha256 {
            return Err(fatal(
                HostCode::CatalogSourceHashMismatch,
                HostLocation::LoadCatalogGeneration,
            ));
        }
        Ok(CatalogDocumentSource::new(record.source_uri.clone(), bytes))
    }

    fn generation_path(&self, hash: &str) -> RuntimeHostResult<PathBuf> {
        let digest = hash.strip_prefix("sha256:").ok_or_else(|| {
            request(
                HostCode::CatalogHashInvalid,
                HostLocation::ResolveCatalogGeneration,
            )
        })?;
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            return Err(request(
                HostCode::CatalogHashInvalid,
                HostLocation::ResolveCatalogGeneration,
            ));
        }
        Ok(self.generations.join(digest))
    }
}

fn generation_from(compiled: &CompiledCatalog, sources: &CatalogSources) -> CatalogGeneration {
    let summary = compiled.summary();
    let mut records = vec![
        source_record("tasks", &sources.tasks),
        source_record("pools", &sources.pools),
        source_record("activity", &sources.activity),
        source_record("timeline", &sources.timeline),
    ];
    if let Some(selection) = &sources.selection {
        records.push(source_record("selection", selection));
    }
    CatalogGeneration {
        schema_version: CATALOG_STATE_SCHEMA.to_owned(),
        catalog_id: summary.catalog_id.clone(),
        catalog_version: summary.catalog_version,
        catalog_hash: summary.catalog_hash.clone(),
        sources: records,
    }
}

fn source_record(kind: &str, source: &CatalogDocumentSource) -> CatalogSourceRecord {
    CatalogSourceRecord {
        kind: kind.to_owned(),
        source_uri: source.source_uri.clone(),
        sha256: sha256(&source.bytes),
    }
}

fn sha256(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn write_new_file(path: &Path, bytes: &[u8]) -> RuntimeHostResult<()> {
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|_| {
            fatal(
                HostCode::CatalogFileCreateFailed,
                HostLocation::WriteCatalogState,
            )
        })?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|_| {
            fatal(
                HostCode::CatalogFileWriteFailed,
                HostLocation::WriteCatalogState,
            )
        })
}

fn read_bounded(path: &Path, maximum_bytes: usize) -> RuntimeHostResult<Vec<u8>> {
    let metadata = fs::metadata(path).map_err(|_| {
        fatal(
            HostCode::CatalogFileUnavailable,
            HostLocation::ReadCatalogState,
        )
    })?;
    if metadata.len() > maximum_bytes as u64 {
        return Err(fatal(
            HostCode::CatalogFileTooLarge,
            HostLocation::ReadCatalogState,
        ));
    }
    fs::read(path).map_err(|_| {
        fatal(
            HostCode::CatalogFileReadFailed,
            HostLocation::ReadCatalogState,
        )
    })
}

fn remove_directory_if_exists(path: &Path) -> RuntimeHostResult<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(fatal(
            HostCode::CatalogTemporaryCleanupFailed,
            HostLocation::StageCatalogGeneration,
        )),
    }
}

fn policy_evaluation_cost(
    catalog: &CompiledCatalog,
    facts: &EvaluationFacts,
    resources: &EvaluationResources,
) -> RuntimeHostResult<PolicyEvaluationCost> {
    let counts = catalog.summary().counts;
    let catalog_tasks = count_u64(counts.tasks)?;
    let catalog_records = [
        counts.tasks,
        counts.pools,
        counts.activity_profiles,
        counts.timeline_events,
    ]
    .into_iter()
    .try_fold(0_u64, |total, count| {
        total
            .checked_add(count_u64(count)?)
            .ok_or_else(policy_evaluation_measurement_overflow)
    })?;
    let fact_records = count_u64(facts.facts.len())?;
    let outcome_records = count_u64(facts.outcomes.len())?;
    let task_state_records = count_u64(facts.tasks.len())?;
    let instance_records = count_u64(facts.instances.len())?;
    let resource_records = count_u64(resources.pools.len())?
        .checked_add(count_u64(resources.hosts.len())?)
        .ok_or_else(policy_evaluation_measurement_overflow)?;
    let task_instance_pairs = catalog_tasks
        .checked_mul(instance_records)
        .ok_or_else(policy_evaluation_measurement_overflow)?;
    let work_units = [
        catalog_records,
        fact_records,
        outcome_records,
        task_state_records,
        instance_records,
        resource_records,
        task_instance_pairs,
    ]
    .into_iter()
    .try_fold(0_u64, |total, count| {
        total
            .checked_add(count)
            .ok_or_else(policy_evaluation_measurement_overflow)
    })?;
    Ok(PolicyEvaluationCost {
        catalog_records,
        catalog_tasks,
        fact_records,
        outcome_records,
        task_state_records,
        instance_records,
        resource_records,
        task_instance_pairs,
        work_units,
    })
}

fn count_u64(value: usize) -> RuntimeHostResult<u64> {
    u64::try_from(value).map_err(|_| policy_evaluation_measurement_overflow())
}

fn policy_evaluation_measurement_overflow() -> RuntimeHostError {
    fatal(
        HostCode::PolicyEvaluationMeasurementOverflow,
        HostLocation::MeasurePolicyEvaluation,
    )
}

#[cfg(unix)]
fn sync_directory(path: &Path, operation: impl Into<Location>) -> RuntimeHostResult<()> {
    let operation: Location = operation.into();
    OpenOptions::new()
        .read(true)
        .open(path)
        .and_then(|directory| directory.sync_all())
        .map_err(|_| fatal(HostCode::CatalogDirectorySyncFailed, operation))
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path, _operation: impl Into<Location>) -> RuntimeHostResult<()> {
    // Rust's standard library cannot open Windows directories for fsync without unsafe flags.
    Ok(())
}

fn fatal(code: impl Into<Code>, operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::fatal(code, operation, RuntimeErrorCode::RuntimeHalted)
}

fn request(code: impl Into<Code>, operation: impl Into<Location>) -> RuntimeHostError {
    RuntimeHostError::request(code, operation, RuntimeErrorCode::InvalidRequest)
}

#[cfg(test)]
mod detection_quota_cache_tests {
    use super::*;

    #[test]
    fn detection_quota_cache_evicts_lru_windows_at_the_evaluation_bound() {
        const OVERFLOW: usize = 16;

        let mut state = DetectionQuotaState::default();
        for index in 0..MAX_DETECTION_QUOTA_CACHE_WINDOWS + OVERFLOW {
            state
                .cache_usage(
                    quota_key(index),
                    DetectionQuotaUsage {
                        dispatch_used: 1,
                        runtime_reserved_ms: 1,
                    },
                )
                .expect("cache quota usage");
        }

        assert_eq!(state.windows.len(), MAX_DETECTION_QUOTA_CACHE_WINDOWS);
        assert_eq!(state.recency.len(), MAX_DETECTION_QUOTA_CACHE_WINDOWS);
        for index in 0..OVERFLOW {
            assert!(!state.windows.contains_key(&quota_key(index)));
        }

        let touched = quota_key(OVERFLOW);
        state.touch(&touched);
        state
            .cache_usage(
                quota_key(MAX_DETECTION_QUOTA_CACHE_WINDOWS + OVERFLOW),
                DetectionQuotaUsage {
                    dispatch_used: 2,
                    runtime_reserved_ms: 2,
                },
            )
            .expect("cache next quota usage");

        assert!(state.windows.contains_key(&touched));
        assert!(!state.windows.contains_key(&quota_key(OVERFLOW + 1)));
        assert_eq!(
            state.recency.iter().cloned().collect::<BTreeSet<_>>(),
            state.windows.keys().cloned().collect::<BTreeSet<_>>()
        );
    }

    fn quota_key(index: usize) -> (String, String) {
        (format!("instance-{index}"), format!("window-{index}"))
    }
}
